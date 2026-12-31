// Discord "Listening to" status.
//
// Talks to the Discord app on this PC through its local connection (a named pipe), so no login is
// needed. Discord shows the name and icon of a Discord application: create one called "Wulfify" at
// https://discord.com/developers/applications and paste its Application ID in Settings > App.
//
// Album covers have to be a public web address that Discord's image service can fetch. With an ImgBB
// API key (free account, Settings > Discord), your own cover (the one Wulfify shows) is shrunk to 256 px and
// uploaded once to ImgBB; the link is remembered in discord_covers.json in the data folder, and shared with your
// phone (covershare.rs). Only without a key is the cover looked up on Deezer. (catbox.moe was tried first:
// its links open in a browser but Discord cannot load them.) Only cover pictures are uploaded.
//
// Covers are found in the background, those of the next 10 songs ahead of time but slowly (Pace). The status waits
// a few seconds for one that is on its way, and is sent again when it comes later; one that failed is tried again.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::covershare;

#[derive(Clone, PartialEq)]
pub struct Presence {
    pub title: String,
    pub artist: String,
    pub album: String,
    // Unix milliseconds when the song started and when it will end (for the progress bar).
    pub start_ms: i64,
    pub end_ms: i64,
    // The cover file Wulfify shows for this song (uploaded once for Discord).
    pub cover: Option<std::path::PathBuf>,
    // Adds a "Find on Spotify" button that searches Spotify for the song.
    pub spotify: bool,
}

pub enum Cmd {
    // None clears the status (paused or stopped).
    Set(Option<Presence>),
    SetClient(String),
    // ImgBB API key for uploading your own covers (empty = Deezer covers).
    SetImgbb(String),
    // The songs after this one, to have their covers ready.
    Next(Vec<Presence>),
    // A cover search is finished: what it was for, and the address (true: your own, worth remembering) or what went wrong.
    Found(String, Result<(String, bool), String>),
}

pub struct Discord {
    tx: Sender<Cmd>,
    last: Option<Presence>,
    client: String,
    imgbb: String,
    sent_at: Instant,
    next_for: String,
    next_at: Instant,
    note: Arc<Mutex<String>>,
}

impl Discord {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let back = tx.clone();
        let note = Arc::new(Mutex::new(String::new()));
        let n = note.clone();
        std::thread::spawn(move || worker(rx, back, n));
        Discord { tx, last: None, client: String::new(), imgbb: String::new(), sent_at: Instant::now() - Duration::from_secs(60), next_for: String::new(), next_at: Instant::now(), note }
    }

    // For every song that starts, and every few seconds: is it time to pass on the ones after it (`next`)?
    pub fn wants_next(&mut self, song: &str) -> bool {
        if self.next_for == song && self.next_at.elapsed() < Duration::from_secs(5) { return false; }
        self.next_for = song.to_string();
        self.next_at = Instant::now();
        true
    }

    pub fn next(&mut self, p: Vec<Presence>) { let _ = self.tx.send(Cmd::Next(p)); }

    // For Settings: where the current song's cover came from, or why there is none.
    pub fn cover_note(&self) -> String { self.note.lock().map(|n| n.clone()).unwrap_or_default() }

    // Called every frame with what is playing; only changes are sent (and the progress is re-sent
    // after seeking, since the start time moves).
    pub fn update(&mut self, client: &str, imgbb: &str, p: Option<Presence>) {
        if imgbb != self.imgbb {
            self.imgbb = imgbb.to_string();
            let _ = self.tx.send(Cmd::SetImgbb(self.imgbb.clone()));
            // Send the status again so the new cover choice shows.
            self.last = None;
        }
        if client != self.client {
            self.client = client.to_string();
            let _ = self.tx.send(Cmd::SetClient(self.client.clone()));
            self.last = None;
            self.sent_at = Instant::now() - Duration::from_secs(60);
        }
        let changed = match (&self.last, &p) {
            (Some(a), Some(b)) => a.title != b.title || a.artist != b.artist || a.album != b.album || a.spotify != b.spotify || a.cover != b.cover || (a.start_ms - b.start_ms).abs() > 3000,
            (None, None) => false,
            _ => true,
        };
        // Discord accepts about one update per 15 seconds; changes inside that are sent a little later.
        if changed && self.sent_at.elapsed() >= Duration::from_secs(2) {
            self.last = p.clone();
            self.sent_at = Instant::now();
            let _ = self.tx.send(Cmd::Set(p));
        }
    }
}

// What is known about covers' public addresses.
#[derive(Default)]
struct Covers {
    // Found this session, and the own covers uploaded before (discord_covers.json).
    known: HashMap<String, String>,
    uploaded: HashMap<String, String>,
    busy: std::collections::HashSet<String>,
    // How often it failed, when last, and why.
    failed: HashMap<String, (u32, Instant, String)>,
    // Uploads from before that were looked at for sharing with the phone.
    shared: std::collections::HashSet<String>,
}

impl Covers {
    fn get(&self, k: &str) -> Option<&String> { self.known.get(k).or_else(|| self.uploaded.get(k)) }

    // Not known, not being looked for, and not waiting for its next try: after a failure 4 seconds later, 20, a
    // minute, and then every five.
    fn needs(&self, k: &str, now: Instant) -> bool {
        if self.get(k).is_some() || self.busy.contains(k) { return false; }
        let Some((n, at, _)) = self.failed.get(k) else { return true };
        now.saturating_duration_since(*at) >= Duration::from_secs(match n { 1 => 4, 2 => 20, 3 => 60, _ => 300 })
    }

    fn start(&mut self, k: &str, now: Instant) -> bool {
        if !self.needs(k, now) { return false; }
        self.busy.insert(k.to_string());
        true
    }

    // Returns true when the list of uploads changed.
    fn done(&mut self, k: String, r: Result<(String, bool), String>, now: Instant) -> bool {
        self.busy.remove(&k);
        match r {
            Ok((u, own)) => {
                self.failed.remove(&k);
                if own { self.uploaded.insert(k, u); } else { self.known.insert(k, u); }
                own
            }
            Err(why) => { let n = self.failed.get(&k).map_or(0, |f| f.0) + 1; self.failed.insert(k, (n, now, why)); false }
        }
    }
}

// How fast covers may go to ImgBB. It has an upload limit but doesn't say what it is, so: covers for songs further
// ahead go slowly and only so many an hour, and once ImgBB says "Rate limit reached" nothing is sent for half an
// hour (longer each time in a row), because trying again keeps the limit going. The same as on the phone.
#[derive(Default)]
struct Pace { sent: std::collections::VecDeque<Instant>, until: Option<Instant>, strikes: u32 }

impl Pace {
    // How long uploads are still stopped for.
    fn stopped(&self, now: Instant) -> Option<Duration> { self.until.filter(|u| *u > now).map(|u| u - now) }

    // `place`: 0 is the next song. The next two don't wait their turn.
    fn may_ahead(&mut self, place: usize, now: Instant) -> bool {
        while self.sent.front().map_or(false, |t| now.saturating_duration_since(*t) >= Duration::from_secs(3600)) { self.sent.pop_front(); }
        if self.stopped(now).is_some() { return false; }
        place < 2 || (self.sent.len() < 40 && self.sent.back().map_or(true, |t| now.saturating_duration_since(*t) >= Duration::from_secs(20)))
    }

    fn started(&mut self, now: Instant) { self.sent.push_back(now); }

    fn limited(&mut self, now: Instant) {
        if self.stopped(now).is_some() { return; }
        self.strikes += 1;
        self.until = Some(now + Duration::from_secs(1800 * [1, 2, 4, 8][(self.strikes as usize - 1).min(3)]));
    }
}

type SharedPace = Arc<Mutex<Pace>>;

pub const AHEAD: usize = 10;

// With an ImgBB key always your own cover, never Deezer's. Only without a key is Deezer asked. Without an album the
// song counts, or every such song of an artist would get the same picture.
fn cover_key(p: &Presence, imgbb: &str) -> String {
    if !imgbb.trim().is_empty() {
        return format!("imgbb|{}", p.cover.as_ref().filter(|c| c.is_file()).map(|c| c.to_string_lossy().to_string()).unwrap_or_default());
    }
    let of = if p.album.trim().is_empty() { format!("/{}", p.title) } else { p.album.clone() };
    format!("{}|{}", p.artist, of).to_lowercase()
}

fn find_cover(covers: &mut Covers, p: &Presence, imgbb: &str, pace: &SharedPace, back: &Sender<Cmd>) {
    let k = cover_key(p, imgbb);
    // Without a picture there is nothing to look for (it may still come: covers are loaded from the server).
    if k == "imgbb|" { return; }
    // Uploaded before covers were shared: the other devices can use it too.
    if k.starts_with("imgbb|") && covers.shared.insert(k.clone()) {
        if let (Some(u), Some(path)) = (covers.uploaded.get(&k).cloned(), p.cover.clone()) {
            let (album, title) = (p.album.clone(), p.title.clone());
            std::thread::spawn(move || {
                if covershare::has(&u) { return; }
                if let Some(pr) = small_cover(&path).ok().and_then(|i| print_of(&album, &title, &i)) { covershare::add(&pr, &u); }
            });
        }
    }
    if !covers.start(&k, Instant::now()) { return; }
    let (p, key, back, pace) = (p.clone(), imgbb.trim().to_string(), back.clone(), pace.clone());
    std::thread::spawn(move || {
        let r = match &p.cover {
            Some(c) if k.starts_with("imgbb|") => own_cover(c, &p, &key, &pace).map(|u| (u, true)),
            _ => deezer_cover(&p.artist, &p.album, &p.title).map(|u| (u, false)).ok_or_else(|| "Deezer doesn't have it".to_string()),
        };
        let _ = back.send(Cmd::Found(k, r));
    });
}

fn print_of(album: &str, title: &str, img: &image::RgbImage) -> Option<covershare::Print> {
    covershare::print_of(album, title, img.width() as usize, img.height() as usize, img.as_raw())
}

// The address of your own cover: from another device that uploaded it, or uploaded now.
fn own_cover(path: &std::path::Path, p: &Presence, key: &str, pace: &SharedPace) -> Result<String, String> {
    let img = small_cover(path)?;
    let print = print_of(&p.album, &p.title, &img);
    if let Some(u) = print.as_ref().and_then(covershare::find) { return Ok(u); }
    if let Ok(mut g) = pace.lock() {
        if let Some(left) = g.stopped(Instant::now()) { return Err(format!("ImgBB's upload limit was reached, waiting about {} more minutes", left.as_secs() / 60 + 1)); }
        g.started(Instant::now());
    }
    let r = upload_cover(img, key);
    if let Ok(mut g) = pace.lock() {
        match &r { Ok(_) => g.strikes = 0, Err((_, true)) => g.limited(Instant::now()), _ => {} }
    }
    let u = r.map_err(|e| e.0)?;
    if let Some(pr) = &print { covershare::add(pr, &u); }
    Ok(u)
}

fn worker(rx: Receiver<Cmd>, back: Sender<Cmd>, note: Arc<Mutex<String>>) {
    let mut client = String::new();
    let mut imgbb = String::new();
    let mut want: Option<Presence> = None;
    // When the song in `want` came in.
    let mut since = Instant::now();
    // When playing stopped. The status is only cleared after two seconds: a moment without a song between two
    // others would use up the few updates Discord allows.
    let mut quiet: Option<Instant> = None;
    let mut ahead: Vec<Presence> = Vec::new();
    let mut dirty = false;
    let mut waiting = false;
    let mut pipe: Option<std::fs::File> = None;
    let mut next_try = Instant::now();
    let mut covers = Covers { uploaded: load_uploads(), ..Default::default() };
    let pace = SharedPace::default();
    // The cover the status was last sent with, when, and how often it was sent again since.
    let mut sent_cover = String::new();
    let mut sent_at = Instant::now();
    let mut repeats = 0;
    loop {
        let mut cmds = Vec::new();
        match rx.recv_timeout(if waiting || quiet.is_some() { Duration::from_millis(250) } else { Duration::from_secs(5) }) {
            Ok(c) => cmds.push(c),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        while let Ok(c) = rx.try_recv() { cmds.push(c); }
        for c in cmds {
            match c {
                Cmd::Set(None) => quiet = Some(quiet.unwrap_or_else(Instant::now)),
                Cmd::Set(p) => {
                    let same = matches!((&want, &p), (Some(a), Some(b)) if a.title == b.title && a.artist == b.artist && a.album == b.album);
                    if !same { since = Instant::now(); repeats = 0; }
                    want = p;
                    quiet = None;
                    dirty = true;
                }
                Cmd::SetClient(c) => { client = c; pipe = None; dirty = true; next_try = Instant::now(); }
                Cmd::SetImgbb(k) => { imgbb = k; dirty = true; }
                Cmd::Next(p) => ahead = p,
                Cmd::Found(k, r) => if covers.done(k, r, Instant::now()) { save_uploads(&covers.uploaded); },
            }
        }
        if quiet.map_or(false, |t| t.elapsed() >= Duration::from_secs(2)) {
            quiet = None;
            if want.take().is_some() { dirty = true; }
        }
        waiting = false;
        if client.trim().is_empty() { pipe = None; continue; }
        // The cover of this song first, then those of the next ones, one at a time.
        let mut cover = String::new();
        if let Some(p) = &want {
            find_cover(&mut covers, p, &imgbb, &pace, &back);
            let k = cover_key(p, &imgbb);
            let own = k.starts_with("imgbb|");
            let stopped = pace.lock().map_or(false, |g| g.stopped(Instant::now()).is_some());
            match covers.get(&k) {
                Some(u) => cover = u.clone(),
                // Your own cover gets a second try in that time too. One that isn't on this PC yet may still come.
                None if k == "imgbb|" => waiting = since.elapsed() < Duration::from_secs(5),
                None => waiting = (covers.busy.contains(&k) || (own && !stopped)) && since.elapsed() < Duration::from_secs(10),
            }
            let says = if !cover.is_empty() {
                (if own { "Cover: your own" } else { "Cover: from Deezer, because there is no ImgBB key" }).to_string()
            } else if k == "imgbb|" { "No cover: this song has no picture on this PC".to_string() }
            else if covers.busy.contains(&k) { "Cover: on its way".to_string() }
            else { format!("No cover: {}. Trying again soon.", covers.failed.get(&k).map_or("not found", |f| f.2.as_str())) };
            if let Ok(mut n) = note.lock() { if *n != says { *n = says; } }
            if covers.busy.is_empty() {
                let now = Instant::now();
                let i = ahead.iter().take(AHEAD).position(|n| { let k = cover_key(n, &imgbb); k != "imgbb|" && covers.needs(&k, now) });
                if let Some(i) = i {
                    if pace.lock().map_or(false, |mut g| g.may_ahead(i, now)) { find_cover(&mut covers, &ahead[i], &imgbb, &pace, &back); }
                }
            }
            if !waiting {
                // It came after the status was sent.
                if !dirty && cover != sent_cover { dirty = true; repeats = 0; }
                // Discord fetches the picture itself, and when that fails it shows the app's logo without telling
                // anyone. So a status with a cover is sent twice more, a little later: Discord then tries again.
                if !dirty && !cover.is_empty() && repeats < 2 && sent_at.elapsed() >= Duration::from_secs(if repeats == 0 { 10 } else { 30 }) {
                    dirty = true;
                    repeats += 1;
                }
            }
        } else if let Ok(mut n) = note.lock() { n.clear(); }
        if pipe.is_none() {
            if want.is_none() || Instant::now() < next_try { waiting = false; continue; }
            pipe = connect(client.trim());
            if pipe.is_none() { waiting = false; next_try = Instant::now() + Duration::from_secs(20); continue; }
            dirty = true;
        }
        // Sent without its cover, Discord would show the logo first.
        if !dirty || waiting { continue; }
        sent_cover = if want.is_some() { cover.clone() } else { String::new() };
        sent_at = Instant::now();
        let activity = want.as_ref().map(|p| {
            let mut assets = serde_json::json!({});
            if !cover.is_empty() {
                assets["large_image"] = serde_json::Value::String(cover);
                if !p.album.is_empty() { assets["large_text"] = serde_json::Value::String(limit(&p.album)); }
            }
            let mut act = serde_json::json!({
                "type": 2,
                // Shows the song title in the status line ("Listening to <song>").
                "status_display_type": 2,
                "details": limit(&p.title),
                "state": limit(if p.artist.is_empty() { "Unknown artist" } else { &p.artist }),
                // A millisecond more each time it is sent again, or Discord could take it for the one it has.
                "timestamps": { "start": p.start_ms + repeats as i64, "end": p.end_ms },
                "assets": assets,
            });
            // Discord shows up to two buttons; this one opens a Spotify search for the song. (Discord
            // doesn't show buttons on your own status, only to other people.)
            if p.spotify {
                act["buttons"] = serde_json::json!([{ "label": "Find on Spotify", "url": spotify_search_url(&p.title, &p.artist) }]);
            }
            act
        });
        let msg = serde_json::json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": std::process::id(), "activity": activity },
            "nonce": format!("{}", crate::library::now_secs()),
        });
        let ok = pipe.as_mut().map_or(false, |f| send(f, 1, &msg.to_string()) && read_frame(f).is_some());
        if ok { dirty = false; } else { pipe = None; next_try = Instant::now() + Duration::from_secs(10); }
    }
}

// Discord limits these texts to 128 characters (and needs at least 2).
fn limit(s: &str) -> String {
    let mut t: String = s.chars().take(120).collect();
    while t.chars().count() < 2 { t.push(' '); }
    t
}

fn connect(client: &str) -> Option<std::fs::File> {
    for i in 0..10 {
        let name = if cfg!(windows) { format!(r"\\.\pipe\discord-ipc-{i}") } else {
            let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
            format!("{dir}/discord-ipc-{i}")
        };
        let Ok(mut f) = std::fs::OpenOptions::new().read(true).write(true).open(&name) else { continue };
        let hello = serde_json::json!({ "v": 1, "client_id": client }).to_string();
        if send(&mut f, 0, &hello) && read_frame(&mut f).is_some() { return Some(f); }
    }
    None
}

fn send(f: &mut std::fs::File, op: u32, body: &str) -> bool {
    let mut buf = Vec::with_capacity(8 + body.len());
    buf.extend_from_slice(&op.to_le_bytes());
    buf.extend_from_slice(&(body.len() as u32).to_le_bytes());
    buf.extend_from_slice(body.as_bytes());
    f.write_all(&buf).is_ok() && f.flush().is_ok()
}

fn read_frame(f: &mut std::fs::File) -> Option<(u32, String)> {
    let mut head = [0u8; 8];
    f.read_exact(&mut head).ok()?;
    let op = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    if len > 1 << 20 { return None; }
    let mut body = vec![0u8; len];
    f.read_exact(&mut body).ok()?;
    // op 2 = Discord closed the connection (for example a wrong Application ID).
    if op == 2 { return None; }
    Some((op, String::from_utf8_lossy(&body).to_string()))
}

fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { o.push(b as char); } else { o.push_str(&format!("%{b:02X}")); }
    }
    o
}

fn uploads_file() -> Option<std::path::PathBuf> {
    directories::ProjectDirs::from("com", "Wulfify", "Wulfify").map(|p| p.data_dir().join("discord_covers.json"))
}

fn load_uploads() -> HashMap<String, String> {
    uploads_file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save_uploads(m: &HashMap<String, String>) {
    if let (Some(f), Ok(t)) = (uploads_file(), serde_json::to_string(m)) {
        if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
        let _ = std::fs::write(f, t);
    }
}

// Discord shows covers small, so 256 px is plenty, and a small picture is up in a moment.
fn small_cover(path: &std::path::Path) -> Result<image::RgbImage, String> {
    let raw = std::fs::read(path).map_err(|_| "the picture could not be loaded".to_string())?;
    let img = image::load_from_memory(&raw).map_err(|_| "the picture could not be read".to_string())?;
    Ok(if img.width() > 256 || img.height() > 256 { img.thumbnail(256, 256).to_rgb8() } else { img.to_rgb8() })
}

// Uploads it to ImgBB; returns its direct address, or what went wrong and whether that is ImgBB's upload limit.
fn upload_cover(img: image::RgbImage, key: &str) -> Result<String, (String, bool)> {
    let mut jpg = Vec::new();
    let jenc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 85);
    image::DynamicImage::ImageRgb8(img).write_with_encoder(jenc).map_err(|_| ("the picture could not be made smaller".to_string(), false))?;
    // multipart/form-data by hand: the picture in the "image" field.
    let boundary = format!("----wulfify{}", crate::library::now_secs());
    let mut body: Vec<u8> = Vec::with_capacity(jpg.len() + 300);
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"image\"; filename=\"cover.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n").as_bytes());
    body.extend_from_slice(&jpg);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let url = format!("https://api.imgbb.com/1/upload?key={}", enc(key));
    let (code, answer) = match ureq::AgentBuilder::new().timeout(Duration::from_secs(30)).build()
        .post(&url)
        .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
        .send_bytes(&body)
    {
        Ok(r) | Err(ureq::Error::Status(_, r)) => (r.status(), r.into_string().unwrap_or_default()),
        Err(_) => return Err(("ImgBB could not be reached".to_string(), false)),
    };
    let u = imgbb_answer(code, &answer)?;
    // Discord fetches the picture as soon as it gets the address, and keeps showing the logo if that is too early.
    for _ in 0..4 {
        if ureq::get(&u).timeout(Duration::from_secs(8)).call().is_ok() { break; }
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(u)
}

fn imgbb_answer(code: u16, answer: &str) -> Result<String, (String, bool)> {
    let v: serde_json::Value = serde_json::from_str(answer).unwrap_or(serde_json::Value::Null);
    let Some(data) = v.get("data").filter(|d| d.is_object()) else {
        let why = v["error"]["message"].as_str().filter(|m| !m.is_empty()).map(|m| m.to_string()).unwrap_or_else(|| format!("error {code}"));
        let limit = code == 429 || why.to_lowercase().contains("rate limit");
        return Err((format!("ImgBB said: {why}"), limit));
    };
    let u = data["image"]["url"].as_str().or_else(|| data["url"].as_str()).unwrap_or("");
    if u.starts_with("https://") { Ok(u.to_string()) } else { Err(("ImgBB gave no address".to_string(), false)) }
}

// A public cover address from Deezer. Its strict search only finds names written exactly the same way, so after that
// a loose one is tried, and its results are compared like songs are everywhere else in the app. As on the phone.
fn deezer_cover(artist: &str, album: &str, title: &str) -> Option<String> {
    deezer_find(artist, album, title, &|url| {
        ureq::AgentBuilder::new().timeout(Duration::from_secs(8)).build().get(url).call().ok()?.into_json().ok()
    })
}

fn deezer_find(artist: &str, album: &str, title: &str, ask: &dyn Fn(&str) -> Option<serde_json::Value>) -> Option<String> {
    let a = artist.split(|c| c == ',' || c == ';').next().unwrap_or("").trim();
    let rows = |path: &str, q: String, n: usize| -> Vec<serde_json::Value> {
        ask(&format!("https://api.deezer.com/search{path}?q={}&limit={n}", enc(&q))).and_then(|v| v["data"].as_array().cloned()).unwrap_or_default()
    };
    let pic = |v: &serde_json::Value| v["cover_big"].as_str().filter(|s| s.starts_with("https://")).map(|s| s.to_string());
    let same = |x: &str, y: &str, who: &serde_json::Value| {
        let k = crate::spotlink::Key::new(y, who["artist"]["name"].as_str().unwrap_or(""), 0.0);
        matches!(crate::spotlink::have(&crate::spotlink::Key::new(x, artist, 0.0), &k), crate::spotlink::Have::Yes)
    };
    let before = |s: &str| s.split(':').next().unwrap_or("").to_string();
    if !album.trim().is_empty() {
        if let Some(c) = rows("/album", format!("artist:\"{a}\" album:\"{album}\""), 1).first().and_then(pic) { return Some(c); }
        // "Curtain Call" is "Curtain Call: The Hits" too, but two albums with different words after the colon differ.
        let hit = rows("/album", format!("{a} {}", bare(album)), 8).into_iter().find(|v| {
            let b = v["title"].as_str().unwrap_or("");
            same(album, b, v) || (album.contains(':') != b.contains(':') && same(&before(album), &before(b), v))
        });
        if let Some(c) = hit.as_ref().and_then(pic) { return Some(c); }
    }
    if let Some(c) = rows("", format!("artist:\"{a}\" track:\"{title}\""), 1).first().and_then(|v| pic(&v["album"])) { return Some(c); }
    rows("", format!("{a} {}", bare(title)), 10).into_iter().find(|v| same(title, v["title"].as_str().unwrap_or(""), v)).and_then(|v| pic(&v["album"]))
}

// Up to the first bracket or " - ": the extras are what makes a search come up empty.
fn bare(s: &str) -> String {
    let t = s.split(" - ").next().unwrap_or("");
    match t.find(|c| c == '(' || c == '[') { Some(i) if i > 1 => t[..i].trim().to_string(), _ => t.trim().to_string() }
}

// A Spotify search for the song: its title and first artist (Spotify's own links open the app if it's
// installed). Kept under Discord's 512-character button limit.
pub fn spotify_search_url(title: &str, artist: &str) -> String {
    let first = artist.split(|c| c == ',' || c == ';' || c == '&').next().unwrap_or("").trim();
    let q = if first.is_empty() { title.trim().to_string() } else { format!("{} {}", title.trim(), first) };
    let mut out = String::from("https://open.spotify.com/search/");
    for b in q.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
        if out.len() > 500 { break; }
    }
    out
}
