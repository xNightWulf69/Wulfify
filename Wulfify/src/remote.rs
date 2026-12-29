// Cross-device playback control using the Jellyfin Sessions API.
//
// How it works:
//  * Every running copy of the app logs in with its own DeviceId, so the server sees it as a
//    separate "session" (two copies on one PC get different ids).
//  * A worker thread registers the session as remote-controllable, reports what this device is
//    playing (start / progress / stopped) and polls the session list so other devices can be shown.
//  * A WebSocket thread receives Play / Playstate / GeneralCommand messages that other devices
//    send to this session. The UI thread turns them into normal playback actions.
//  * To control another device, the UI sends a Control command and the worker issues the REST call.
//
// This needs a real Jellyfin server. Navidrome's Jellyfin API does not implement remote control.
use crate::server::{self, Server};
use serde_json::{json, Value};
use std::{
    net::TcpListener,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use tungstenite::{client::IntoClientRequest, stream::MaybeTlsStream, Message};

const TICKS: f64 = 10_000_000.0;
const KEEPALIVE: &str = "{\"MessageType\":\"KeepAlive\"}";

// ---------- this device ----------

#[derive(Clone)]
pub struct Device {
    pub id: String,
    pub name: String,
}

fn data_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("com", "Wulfify", "Wulfify").map(|p| p.data_dir().to_path_buf())
}

fn nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(1)
}

// This PC's own name, as Windows shows it.
pub(crate) fn machine_name() -> String {
    let host = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "PC".to_string());
    let host: String = host.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(24).collect();
    if host.is_empty() { "PC".to_string() } else { host }
}

// A random id that is created once per installation and stored in the data folder.
pub(crate) fn machine_id() -> String {
    let file = data_dir().map(|d| d.join("device_id.txt"));
    if let Some(f) = &file {
        if let Ok(s) = std::fs::read_to_string(f) {
            let s: String = s.trim().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
            if s.len() >= 8 {
                return s;
            }
        }
    }
    let id = format!("{:012x}", (nanos() ^ ((std::process::id() as u128) << 40)) & 0xffff_ffff_ffff);
    if let Some(f) = &file {
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(f, &id);
    }
    id
}

// Returns this copy's identity. The returned listener must be kept alive for as long as the
// app runs: it is how several copies on the same PC claim different "slots" (0, 1, 2, ...),
// so each one gets its own DeviceId and shows up as its own device.
pub fn init_identity() -> (Device, Option<TcpListener>) {
    let machine = machine_id();
    let mut slot: u16 = 0;
    let mut lock: Option<TcpListener> = None;
    for n in 0..16u16 {
        if let Ok(l) = TcpListener::bind(("127.0.0.1", 47310 + n)) {
            slot = n;
            lock = Some(l);
            break;
        }
    }
    if lock.is_none() {
        slot = (nanos() % 900) as u16 + 100;
    }
    let host = machine_name();
    let name = if slot == 0 { format!("Wulfify ({host})") } else { format!("Wulfify ({host}) #{}", slot + 1) };
    (Device { id: format!("wulfify-{machine}-{slot}"), name }, lock)
}

// Jellyfin ids may come with or without dashes and in any case.
pub fn norm(id: &str) -> String {
    id.replace('-', "").to_lowercase()
}

// ---------- data passed between the worker and the UI ----------

#[derive(Clone)]
pub struct SessionInfo {
    pub session_id: String,
    pub device_id: String,
    pub device_name: String,
    pub client: String,
    pub item_id: Option<String>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
    pub position: f64,
    pub paused: bool,
    pub volume: Option<f32>,
    pub repeat_one: bool,
    pub repeat_all: bool,
    pub shuffle: bool,
    pub is_audio: bool,
    pub last_playback: String,
    pub queue: Vec<String>,
    pub fetched: Instant,
}

impl SessionInfo {
    // Reported position plus the time since it was fetched (when the device is playing).
    pub fn position_now(&self) -> f64 {
        let mut p = self.position;
        if !self.paused && self.item_id.is_some() {
            p += self.fetched.elapsed().as_secs_f64();
        }
        if self.duration > 0.0 {
            p = p.min(self.duration);
        }
        p.max(0.0)
    }
}

pub enum RemoteEvent {
    Status(String),
    Sessions(Vec<SessionInfo>),
    Play { ids: Vec<String>, start_index: usize, start_secs: f64, mode: String },
    State { command: String, seek_secs: f64 },
    SetVolume(f32),
    SetRepeat(bool),
    SetRepeatAll(bool),
    SetShuffle(bool),
    // Something changed on the server that this device shows: true = playlists too, false = likes only.
    DataChanged(bool),
    // Another device changed a lyric timing offset.
    OffsetsChanged,
    // Jellyfin added, removed or changed songs (for example after its library scan).
    LibraryChanged,
    // Another Wulfify device shared the queue it is playing from: (device id, current item, the ids that follow).
    PeerQueue { device: String, item: String, ids: Vec<String> },
}

pub enum Action {
    Play { ids: Vec<String>, start_index: usize, start_secs: f64, mode: &'static str },
    // 0 = off, 1 = whole list, 2 = current song
    Repeat(u8),
    Shuffle(bool),
    Pause,
    Unpause,
    Stop,
    Next,
    Prev,
    Seek(f64),
    Volume(f32),
}

// What this device reports about its own playback.
pub struct Report {
    pub item: String,
    pub position: f64,
    pub paused: bool,
    pub volume: f32,
    pub repeat_one: bool,
    pub repeat_all: bool,
    pub shuffle: bool,
    pub queue: Vec<String>,
}

pub enum RemoteCmd {
    Start(Report),
    Progress(Report),
    Stopped { item: String, position: f64 },
    Control { session: String, action: Action },
    Shutdown,
}

// ---------- HTTP ----------

struct Http {
    agent: ureq::Agent,
    srv: Server,
}

impl Http {
    fn get(&self, path: &str) -> ureq::Request {
        self.agent
            .get(&format!("{}{}", self.srv.url, path))
            .set("Authorization", &server::jf_auth_value(&self.srv.token))
    }

    fn post(&self, path: &str) -> ureq::Request {
        self.agent
            .post(&format!("{}{}", self.srv.url, path))
            .set("Authorization", &server::jf_auth_value(&self.srv.token))
    }

    // Runs a request; if the token was rejected, logs in again and retries once.
    fn call(&mut self, f: &dyn Fn(&Http) -> Result<ureq::Response, ureq::Error>) -> Result<ureq::Response, String> {
        match f(self) {
            Ok(r) => Ok(r),
            Err(ureq::Error::Status(401, _)) => {
                if server::jf_refresh(&mut self.srv)? {
                    match f(self) {
                        Ok(r) => return Ok(r),
                        Err(ureq::Error::Status(401, _)) => server::jf_login(&mut self.srv)?,
                        Err(e) => return Err(e.to_string()),
                    }
                }
                f(self).map_err(|e| e.to_string())
            }
            Err(e) => Err(e.to_string()),
        }
    }

    fn post_capabilities(&mut self) -> Result<(), String> {
        let full = json!({
            "PlayableMediaTypes": ["Audio"],
            "SupportedCommands": ["Play", "PlayState", "SetVolume", "SetRepeatMode", "SetShuffleQueue"],
            "SupportsMediaControl": true,
            "SupportsPersistentIdentifier": false
        });
        if self.call(&|h| h.post("/Sessions/Capabilities/Full").send_json(full.clone())).is_ok() {
            return Ok(());
        }
        // Older servers reject command names they do not know; retry with the minimum.
        let minimal = json!({
            "PlayableMediaTypes": ["Audio"],
            "SupportedCommands": ["SetVolume"],
            "SupportsMediaControl": true,
            "SupportsPersistentIdentifier": false
        });
        self.call(&|h| h.post("/Sessions/Capabilities/Full").send_json(minimal.clone()))?;
        Ok(())
    }

    fn poll_sessions(&mut self, own_device: &str) -> Result<Vec<SessionInfo>, String> {
        let uid = self.srv.user_id.clone();
        let resp = self.call(&|h| {
            let mut r = h.get("/Sessions");
            if !uid.is_empty() {
                r = r.query("ControllableByUserId", &uid);
            }
            r.call()
        })?;
        let v: Value = resp.into_json().map_err(|e| e.to_string())?;
        Ok(parse_sessions(&v, own_device, ""))
    }
}

// Turns a session list (from /Sessions or pushed over the socket) into the devices this app can control.
// `only_user` limits the list to one user's sessions (used for the pushed list, which is not pre-filtered).
fn parse_sessions(v: &Value, own_device: &str, only_user: &str) -> Vec<SessionInfo> {
    {
        let now = Instant::now();
        let mut out = Vec::new();
        for s in v.as_array().cloned().unwrap_or_default() {
            let device_id = gs(&s, "DeviceId");
            if device_id == own_device {
                continue;
            }
            if !only_user.is_empty() && gs(&s, "UserId").replace('-', "").to_lowercase() != only_user.replace('-', "").to_lowercase() {
                continue;
            }
            if s.get("SupportsRemoteControl").and_then(|x| x.as_bool()) != Some(true) {
                continue;
            }
            let session_id = gs(&s, "Id");
            if session_id.is_empty() {
                continue;
            }
            let ps = s.get("PlayState").cloned().unwrap_or(Value::Null);
            let item = s.get("NowPlayingItem").cloned().unwrap_or(Value::Null);
            let item_id = item.get("Id").and_then(|x| x.as_str()).map(|x| x.to_string()).filter(|x| !x.is_empty());
            let is_audio = gs(&item, "MediaType") == "Audio" || gs(&item, "Type") == "Audio";
            let mut last_playback = gs(&s, "LastPlaybackCheckInDate");
            if last_playback.is_empty() { last_playback = gs(&s, "LastActivityDate"); }
            let queue: Vec<String> = s
                .get("NowPlayingQueue")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|q| q.get("Id").and_then(|x| x.as_str())).map(|x| x.to_string()).collect())
                .unwrap_or_default();
            let artist = item
                .get("Artists")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))
                .filter(|x| !x.is_empty())
                .unwrap_or_else(|| gs(&item, "AlbumArtist"));
            out.push(SessionInfo {
                session_id,
                device_id,
                device_name: gs(&s, "DeviceName"),
                client: gs(&s, "Client"),
                item_id,
                title: gs(&item, "Name"),
                artist,
                album: gs(&item, "Album"),
                duration: item.get("RunTimeTicks").and_then(|x| x.as_f64()).unwrap_or(0.0) / TICKS,
                position: ps.get("PositionTicks").and_then(|x| x.as_f64()).unwrap_or(0.0) / TICKS,
                paused: ps.get("IsPaused").and_then(|x| x.as_bool()).unwrap_or(false),
                volume: ps.get("VolumeLevel").and_then(|x| x.as_f64()).map(|v| (v / 100.0).clamp(0.0, 1.0) as f32),
                repeat_one: gs(&ps, "RepeatMode") == "RepeatOne",
                repeat_all: gs(&ps, "RepeatMode") == "RepeatAll",
                shuffle: gs(&ps, "PlaybackOrder") == "Shuffle" || gs(&ps, "ShuffleMode") == "Shuffle",
                is_audio,
                last_playback,
                queue,
                fetched: now,
            });
        }
        out.sort_by(|a, b| a.device_name.to_lowercase().cmp(&b.device_name.to_lowercase()));
        out
    }
}

fn gs(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn ticks(secs: f64) -> i64 {
    (secs.max(0.0) * TICKS) as i64
}

fn play_body(r: &Report, psid: &str) -> Value {
    let queue: Vec<Value> = r.queue.iter().map(|id| json!({ "Id": id, "PlaylistItemId": id })).collect();
    json!({
        "ItemId": r.item,
        "MediaSourceId": r.item,
        "PositionTicks": ticks(r.position),
        "IsPaused": r.paused,
        "IsMuted": false,
        "VolumeLevel": (r.volume.clamp(0.0, 1.0) * 100.0).round() as i64,
        "CanSeek": true,
        "PlayMethod": "DirectStream",
        "PlaySessionId": psid,
        "QueueableMediaTypes": ["Audio"],
        "RepeatMode": if r.repeat_one { "RepeatOne" } else if r.repeat_all { "RepeatAll" } else { "RepeatNone" },
        "PlaybackOrder": if r.shuffle { "Shuffle" } else { "Default" },
        "NowPlayingQueue": queue
    })
}

// Sends the queue this device is playing from straight to the other Wulfify devices. The server does not always
// pass the queue on in the device list, so this is a second way for them to learn it.
fn share_queue(http: &mut Http, own_device: &str, rep: &Report) {
    let text = json!({ "d": own_device, "i": rep.item, "q": rep.queue.iter().take(60).collect::<Vec<_>>() }).to_string();
    let uid = http.srv.user_id.clone();
    let list: Value = match http.call(&|h| {
        let mut r = h.get("/Sessions");
        if !uid.is_empty() { r = r.query("ControllableByUserId", &uid); }
        r.call()
    }).and_then(|r| r.into_json::<Value>().map_err(|e| e.to_string())) {
        Ok(v) => v,
        Err(_) => return,
    };
    for s in list.as_array().cloned().unwrap_or_default() {
        if gs(&s, "Client") != "Wulfify" || gs(&s, "DeviceId") == own_device { continue; }
        let id = gs(&s, "Id");
        if id.is_empty() { continue; }
        let path = format!("/Sessions/{id}/Message");
        let body = json!({ "Header": "wulfify-queue", "Text": text, "TimeoutMs": 1 });
        let _ = http.call(&|h| h.post(&path).send_json(body.clone()));
    }
}

fn playstate(http: &mut Http, session: &str, cmd: &str, seek_ticks: Option<i64>) -> Result<ureq::Response, String> {
    let path = format!("/Sessions/{session}/Playing/{cmd}");
    http.call(&|h| {
        let mut r = h.post(&path);
        if let Some(t) = seek_ticks {
            r = r.query("seekPositionTicks", &t.to_string());
        }
        r.send_string("")
    })
}

// True when the session belongs to another copy of Wulfify (which understands the full-queue message).
fn is_wulfify_session(http: &mut Http, session: &str) -> bool {
    let list: Value = match http.call(&|h| h.get("/Sessions").call()).and_then(|r| r.into_json::<Value>().map_err(|e| e.to_string())) {
        Ok(v) => v,
        Err(_) => return false,
    };
    list.as_array().map_or(false, |a| a.iter().any(|s| gs(s, "Id") == session && gs(s, "Client") == "Wulfify"))
}

fn control(http: &mut Http, session: &str, action: Action) -> Result<(), String> {
    let r = match action {
        Action::Play { ids, start_index, start_secs, mode } if ids.len() > 100 && is_wulfify_session(http, session) => {
            // The play command puts the ids in the address, which only fits about 100 of them. Another
            // Wulfify gets the whole list (a full playlist or library) as a message instead.
            let text = json!({ "ids": ids, "s": start_index, "t": start_secs, "m": mode }).to_string();
            let body = json!({ "Header": "wulfify-play", "Text": text, "TimeoutMs": 1 });
            let path = format!("/Sessions/{session}/Message");
            http.call(&|h| h.post(&path).send_json(body.clone()))
        }
        Action::Play { ids, start_index, start_secs, mode } => {
            // Other players: the song asked for and up to 99 after it.
            let (ids, start_index) = if ids.len() > 100 {
                let s0 = start_index.min(ids.len() - 1);
                (ids[s0..(s0 + 100).min(ids.len())].to_vec(), 0usize)
            } else { (ids, start_index) };
            let joined = ids.join(",");
            let start = ticks(start_secs).to_string();
            let index = start_index.to_string();
            let path = format!("/Sessions/{session}/Playing");
            http.call(&|h| {
                let mut r = h
                    .post(&path)
                    .query("playCommand", mode)
                    .query("itemIds", &joined)
                    .query("startPositionTicks", &start);
                if start_index > 0 {
                    r = r.query("startIndex", &index);
                }
                r.send_string("")
            })
        }
        Action::Repeat(mode) => {
            let body = json!({ "Name": "SetRepeatMode", "Arguments": { "RepeatMode": match mode { 1 => "RepeatAll", 2 => "RepeatOne", _ => "RepeatNone" } } });
            let path = format!("/Sessions/{session}/Command");
            http.call(&|h| h.post(&path).send_json(body.clone()))
        }
        Action::Shuffle(on) => {
            let body = json!({ "Name": "SetShuffleQueue", "Arguments": { "ShuffleMode": if on { "Shuffle" } else { "Sorted" } } });
            let path = format!("/Sessions/{session}/Command");
            http.call(&|h| h.post(&path).send_json(body.clone()))
        }
        Action::Pause => playstate(http, session, "Pause", None),
        Action::Unpause => playstate(http, session, "Unpause", None),
        Action::Stop => playstate(http, session, "Stop", None),
        Action::Next => playstate(http, session, "NextTrack", None),
        Action::Prev => playstate(http, session, "PreviousTrack", None),
        Action::Seek(s) => playstate(http, session, "Seek", Some(ticks(s))),
        Action::Volume(v) => {
            let level = (v.clamp(0.0, 1.0) * 100.0).round() as i64;
            let body = json!({ "Name": "SetVolume", "Arguments": { "Volume": level.to_string() } });
            let path = format!("/Sessions/{session}/Command");
            http.call(&|h| h.post(&path).send_json(body.clone()))
        }
    };
    r.map(|_| ())
}

fn new_psid() -> String {
    format!("{:032x}", nanos())
}

// ---------- worker ----------

pub fn start(server: Server, dev: Device, events: Sender<RemoteEvent>) -> Sender<RemoteCmd> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || worker(server, dev, rx, events));
    tx
}

fn worker(srv: Server, dev: Device, rx: Receiver<RemoteCmd>, events: Sender<RemoteEvent>) {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout_read(Duration::from_secs(10))
        .timeout_write(Duration::from_secs(10))
        .build();
    let mut http = Http { agent, srv };

    loop {
        match server::jf_login(&mut http.srv) {
            Ok(()) => break,
            Err(e) => {
                let _ = events.send(RemoteEvent::Status(format!("Device sync login failed: {e}")));
                match rx.recv_timeout(Duration::from_secs(8)) {
                    Ok(RemoteCmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
                    _ => {}
                }
            }
        }
    }

    if http.post_capabilities().is_err() {
        let _ = events.send(RemoteEvent::Status("Could not register for remote control".to_string()));
    }

    let stop = Arc::new(AtomicBool::new(false));
    let pushed = Arc::new(AtomicU64::new(0));
    {
        let url = http.srv.url.clone();
        let token = http.srv.token.clone();
        let dev_id = dev.id.clone();
        let sid = http.srv.id.clone();
        let stop2 = stop.clone();
        let ev2 = events.clone();
        let push = Push { user_id: http.srv.user_id.clone(), own_device: dev.id.clone(), last: pushed.clone() };
        thread::spawn(move || ws_loop(url, token, sid, dev_id, stop2, ev2, push));
    }
    let _ = events.send(RemoteEvent::Status(format!("Connected as {}", dev.name)));

    let mut next_poll = Instant::now();
    let mut caps_at = Instant::now();
    let mut quick = 0u32;
    let mut psid = String::new();
    let mut cur_item = String::new();
    let mut fails = 0u32;
    let mut shared_key = String::new();
    let mut shared_at = Instant::now();

    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(RemoteCmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
            Ok(RemoteCmd::Start(rep)) => {
                psid = new_psid();
                cur_item = rep.item.clone();
                let body = play_body(&rep, &psid);
                let _ = http.call(&|h| h.post("/Sessions/Playing").send_json(body.clone()));
                shared_key = format!("{}|{}", rep.item, rep.queue.join(","));
                shared_at = Instant::now();
                share_queue(&mut http, &dev.id, &rep);
            }
            Ok(RemoteCmd::Progress(rep)) => {
                // Share the queue when it changed, and now and then so a device that just opened learns it too.
                let key = format!("{}|{}", rep.item, rep.queue.join(","));
                if key != shared_key || shared_at.elapsed() > Duration::from_secs(15) {
                    shared_key = key;
                    shared_at = Instant::now();
                    share_queue(&mut http, &dev.id, &rep);
                }
                if cur_item != rep.item {
                    psid = new_psid();
                    cur_item = rep.item.clone();
                    let body = play_body(&rep, &psid);
                    let _ = http.call(&|h| h.post("/Sessions/Playing").send_json(body.clone()));
                } else {
                    let body = play_body(&rep, &psid);
                    let _ = http.call(&|h| h.post("/Sessions/Playing/Progress").send_json(body.clone()));
                }
            }
            Ok(RemoteCmd::Stopped { item, position }) => {
                let body = json!({
                    "ItemId": item,
                    "MediaSourceId": item,
                    "PositionTicks": ticks(position),
                    "PlaySessionId": psid
                });
                let _ = http.call(&|h| h.post("/Sessions/Playing/Stopped").send_json(body.clone()));
                cur_item.clear();
            }
            Ok(RemoteCmd::Control { session, action }) => {
                if let Err(e) = control(&mut http, &session, action) {
                    let _ = events.send(RemoteEvent::Status(format!("Command failed: {e}")));
                }
                // Look at the other device again soon, so the change shows up quickly.
                next_poll = Instant::now() + Duration::from_millis(250);
                quick = 3;
            }
        }

        // Register again now and then: if the server forgot this device (restart, idle clean-up), the other devices could no longer see it.
        if caps_at.elapsed() > Duration::from_secs(120) {
            caps_at = Instant::now();
            let _ = http.post_capabilities();
        }
        if Instant::now() >= next_poll {
            match http.poll_sessions(&dev.id) {
                Ok(list) => {
                    fails = 0;
                    let _ = events.send(RemoteEvent::Sessions(list));
                }
                Err(e) => {
                    fails += 1;
                    if fails == 3 {
                        let _ = events.send(RemoteEvent::Status(format!("Device list unavailable: {e}")));
                    }
                }
            }
            // Right after a command, look again a few times in quick succession.
            // While the socket is pushing the list, asking again is only a slow safety net.
            let live = now_ms().saturating_sub(pushed.load(Ordering::SeqCst)) < 6000 && pushed.load(Ordering::SeqCst) > 0;
            let wait = if quick > 0 { quick -= 1; 300 } else if live { 30_000 } else { 700 };
            next_poll = Instant::now() + Duration::from_millis(wait);
        }
    }
    stop.store(true, Ordering::SeqCst);
}

// ---------- WebSocket (commands from other devices) ----------

// Where the socket is told to push the session list, and what is needed to read it.
struct Push {
    user_id: String,
    own_device: String,
    // Milliseconds since the socket last delivered a session list (0 = never).
    last: Arc<AtomicU64>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn ws_loop(url: String, first_token: String, server_id: String, dev_id: String, stop: Arc<AtomicBool>, events: Sender<RemoteEvent>, push: Push) {
    let base = if let Some(r) = url.strip_prefix("https://") {
        format!("wss://{r}")
    } else if let Some(r) = url.strip_prefix("http://") {
        format!("ws://{r}")
    } else {
        format!("ws://{url}")
    };
    let plain = format!("{base}/socket?deviceId={dev_id}");
    let mut wait: u64 = 2;
    // Some servers only accept one way of presenting the token on the socket, so when a connection
    // is refused (401/403) the next attempt tries a different way. 0 = header, 1 = header and
    // query key, 2 = query key and legacy headers only.
    let mut variant: usize = 0;
    while !stop.load(Ordering::SeqCst) {
        let started = Instant::now();
        // Jellyfin replaces the access token whenever this device logs in again (a library sync,
        // or the worker recovering from a 401), so always use the newest one on each attempt.
        let token = server::cached_token(&server_id).map(|t| t.0).filter(|t| !t.is_empty()).unwrap_or_else(|| first_token.clone());
        let with_key = format!("{plain}&api_key={token}");
        let auth = server::jf_auth_value(&token);
        let (url, use_hdr, legacy) = match variant {
            0 => (&plain, true, false),
            1 => (&with_key, true, false),
            _ => (&with_key, false, true),
        };
        if let Err(e) = ws_session(url, &auth, &token, use_hdr, legacy, &stop, &events, &push) {
            if e.contains("403") || e.contains("401") {
                variant = (variant + 1) % 3;
            }
            let _ = events.send(RemoteEvent::Status(format!("Remote control link lost: {e}")));
        }
        wait = if started.elapsed() > Duration::from_secs(30) { 2 } else { (wait * 2).min(30) };
        for _ in 0..(wait * 10) {
            if stop.load(Ordering::SeqCst) {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn ws_session(
    url: &str,
    auth: &str,
    token: &str,
    use_hdr: bool,
    legacy: bool,
    stop: &AtomicBool,
    events: &Sender<RemoteEvent>,
    push: &Push,
) -> Result<(), String> {
    let mut req = url.into_client_request().map_err(|e| e.to_string())?;
    if let Ok(ua) = tungstenite::http::HeaderValue::from_str("Wulfify/0.3.0") {
        req.headers_mut().insert("User-Agent", ua);
    }
    if use_hdr {
        let hv = tungstenite::http::HeaderValue::from_str(auth).map_err(|e| e.to_string())?;
        req.headers_mut().insert("Authorization", hv);
    }
    if legacy {
        if let Ok(hv) = tungstenite::http::HeaderValue::from_str(auth) {
            req.headers_mut().insert("X-Emby-Authorization", hv);
        }
        if let Ok(hv) = tungstenite::http::HeaderValue::from_str(token) {
            req.headers_mut().insert("X-Emby-Token", hv);
        }
    }
    let (mut socket, _resp) = tungstenite::connect(req).map_err(|e| match e {
        tungstenite::Error::Http(resp) => {
            let body = resp
                .body()
                .as_ref()
                .map(|b| String::from_utf8_lossy(b).chars().take(160).collect::<String>())
                .unwrap_or_default();
            if body.trim().is_empty() {
                format!("HTTP error: {}", resp.status())
            } else {
                format!("HTTP error: {} ({})", resp.status(), body.trim())
            }
        }
        other => other.to_string(),
    })?;
    // A short read timeout lets this loop send keep-alives and notice the stop flag.
    match socket.get_mut() {
        MaybeTlsStream::Plain(s) => {
            let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
        }
        MaybeTlsStream::NativeTls(s) => {
            let _ = s.get_mut().set_read_timeout(Some(Duration::from_secs(1)));
        }
        _ => {}
    }
    let mut every = Duration::from_secs(20);
    let mut last = Instant::now();
    let _ = socket.send(Message::Text(KEEPALIVE.to_string()));
    // Ask the server to push the device list about once a second, instead of this app asking for it.
    let _ = socket.send(Message::Text("{\"MessageType\":\"SessionsStart\",\"Data\":\"0,1000\"}".to_string()));
    loop {
        if stop.load(Ordering::SeqCst) {
            let _ = socket.close(None);
            return Ok(());
        }
        if last.elapsed() >= every {
            socket.send(Message::Text(KEEPALIVE.to_string())).map_err(|e| e.to_string())?;
            last = Instant::now();
        }
        match socket.read() {
            Ok(Message::Text(t)) => {
                if let Some(secs) = handle_ws(&t, events, push) {
                    every = Duration::from_secs((secs / 2).max(5));
                    socket.send(Message::Text(KEEPALIVE.to_string())).map_err(|e| e.to_string())?;
                    last = Instant::now();
                }
            }
            Ok(Message::Close(_)) => return Ok(()),
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
}

// Parses one server message. Returns Some(seconds) for ForceKeepAlive.
fn handle_ws(text: &str, events: &Sender<RemoteEvent>, push: &Push) -> Option<u64> {
    let v: Value = serde_json::from_str(text).ok()?;
    let data = v.get("Data").cloned().unwrap_or(Value::Null);
    match v.get("MessageType").and_then(|x| x.as_str())? {
        "ForceKeepAlive" => return data.as_u64(),
        "Sessions" => {
            let list = parse_sessions(&data, &push.own_device, &push.user_id);
            // If the user filter dropped everything that could be controlled, do not trust this push; polling covers it.
            if list.is_empty() && !parse_sessions(&data, &push.own_device, "").is_empty() { return None; }
            push.last.store(now_ms(), Ordering::SeqCst);
            let _ = events.send(RemoteEvent::Sessions(list));
        }
        "Play" => {
            let ids: Vec<String> = data
                .get("ItemIds")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str()).map(|x| x.to_string()).collect())
                .unwrap_or_default();
            if !ids.is_empty() {
                let _ = events.send(RemoteEvent::Play {
                    ids,
                    start_index: data.get("StartIndex").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
                    start_secs: data.get("StartPositionTicks").and_then(|x| x.as_f64()).unwrap_or(0.0) / TICKS,
                    mode: data.get("PlayCommand").and_then(|x| x.as_str()).unwrap_or("PlayNow").to_string(),
                });
            }
        }
        "Playstate" => {
            let _ = events.send(RemoteEvent::State {
                command: data.get("Command").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                seek_secs: data.get("SeekPositionTicks").and_then(|x| x.as_f64()).unwrap_or(0.0) / TICKS,
            });
        }
        "GeneralCommand" => {
            let arg = |k: &str| data.get("Arguments").and_then(|a| a.get(k)).and_then(|x| x.as_str()).unwrap_or("").to_string();
            match data.get("Name").and_then(|x| x.as_str()).unwrap_or("") {
                "SetVolume" => {
                    let vol = data
                        .pointer("/Arguments/Volume")
                        .and_then(|x| x.as_f64().or_else(|| x.as_str().and_then(|s| s.parse::<f64>().ok())));
                    if let Some(v) = vol {
                        let _ = events.send(RemoteEvent::SetVolume((v / 100.0).clamp(0.0, 1.0) as f32));
                    }
                }
                "SetRepeatMode" => {
                    let mode = arg("RepeatMode");
                    let _ = events.send(RemoteEvent::SetRepeat(mode == "RepeatOne"));
                    let _ = events.send(RemoteEvent::SetRepeatAll(mode == "RepeatAll"));
                }
                "SetShuffleQueue" => {
                    let _ = events.send(RemoteEvent::SetShuffle(arg("ShuffleMode") == "Shuffle"));
                }
                "SetPlaybackOrder" => {
                    let _ = events.send(RemoteEvent::SetShuffle(arg("PlaybackOrder") == "Shuffle"));
                }
                // Another Wulfify device changed likes or playlists and is telling this one to look again.
                "DisplayMessage" => {
                    if arg("Header") == "wulfify-queue" {
                        if let Ok(v) = serde_json::from_str::<Value>(&arg("Text")) {
                            let ids: Vec<String> = v.get("q").and_then(|x| x.as_array())
                                .map(|a| a.iter().filter_map(|x| x.as_str()).map(|x| x.to_string()).collect()).unwrap_or_default();
                            let _ = events.send(RemoteEvent::PeerQueue { device: gs(&v, "d"), item: gs(&v, "i"), ids });
                        }
                    }
                    if arg("Header") == "wulfify-play" {
                        if let Ok(v) = serde_json::from_str::<Value>(&arg("Text")) {
                            let ids: Vec<String> = v.get("ids").and_then(|x| x.as_array())
                                .map(|a| a.iter().filter_map(|x| x.as_str()).map(|x| x.to_string()).collect()).unwrap_or_default();
                            if !ids.is_empty() {
                                let _ = events.send(RemoteEvent::Play {
                                    ids,
                                    start_index: v.get("s").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
                                    start_secs: v.get("t").and_then(|x| x.as_f64()).unwrap_or(0.0),
                                    mode: { let m = gs(&v, "m"); if m.is_empty() { "PlayNow".to_string() } else { m } },
                                });
                            }
                        }
                    }
                    if arg("Header") == "wulfify-sync" {
                        match arg("Text").as_str() {
                            "offsets" => { let _ = events.send(RemoteEvent::OffsetsChanged); }
                            t => { let _ = events.send(RemoteEvent::DataChanged(t != "favs")); }
                        }
                    }
                }
                _ => {}
            }
        }
        // Jellyfin itself tells us when a like changed (for example in its web page).
        "UserDataChanged" => {
            let _ = events.send(RemoteEvent::DataChanged(false));
        }
        "LibraryChanged" => {
            let _ = events.send(RemoteEvent::DataChanged(true));
            let _ = events.send(RemoteEvent::LibraryChanged);
        }
        _ => {}
    }
    None
}
