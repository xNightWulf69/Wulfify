// Discord "Listening to" status.
//
// Talks to the Discord app on this PC through its local connection (a named pipe), so no login is
// needed. Discord shows the name and icon of a Discord application: create one called "Wulfify" at
// https://discord.com/developers/applications and paste its Application ID in Settings > App.
//
// Album covers have to be a public web address that Discord's image service can fetch. With an ImgBB
// API key (free account, Settings > Discord), your own cover (the one Wulfify shows) is shrunk to 256 px and
// uploaded once to ImgBB; the link is remembered in discord_covers.json in the data folder, so each
// album is uploaded only once, ever. Without a key, or if that fails, the cover is looked up on Deezer
// by artist and album, and failing that the application's icon is shown. (catbox.moe was tried first:
// its links open in a browser but Discord cannot load them.) Only cover pictures are uploaded.
//
// Covers are found in the background, the next song's ahead of time. The status waits a few seconds for one
// that is on its way, and is sent again when it comes later; one that failed is tried again after a while.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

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
    // The song after this one, to have its cover ready.
    Next(Presence),
    // A cover search is finished: what it was for, and the address (true: your own, worth remembering).
    Found(String, Option<(String, bool)>),
}

pub struct Discord {
    tx: Sender<Cmd>,
    last: Option<Presence>,
    client: String,
    imgbb: String,
    sent_at: Instant,
    next_for: String,
}

impl Discord {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let back = tx.clone();
        std::thread::spawn(move || worker(rx, back));
        Discord { tx, last: None, client: String::new(), imgbb: String::new(), sent_at: Instant::now() - Duration::from_secs(60), next_for: String::new() }
    }

    // Once for every song that starts: is it time to pass on the one after it (`next`)?
    pub fn wants_next(&mut self, song: &str) -> bool {
        if self.next_for == song { return false; }
        self.next_for = song.to_string();
        true
    }

    pub fn next(&mut self, p: Presence) { let _ = self.tx.send(Cmd::Next(p)); }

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
    // How often it failed, and when last.
    failed: HashMap<String, (u32, Instant)>,
}

impl Covers {
    fn get(&self, k: &str) -> Option<&String> { self.known.get(k).or_else(|| self.uploaded.get(k)) }

    // Should a search for it start now? After a failure: 15 seconds later, a minute, and then every five.
    fn start(&mut self, k: &str, now: Instant) -> bool {
        if self.get(k).is_some() || self.busy.contains(k) { return false; }
        if let Some((n, at)) = self.failed.get(k) {
            let wait = match n { 1 => 15, 2 => 60, _ => 300 };
            if now.saturating_duration_since(*at) < Duration::from_secs(wait) { return false; }
        }
        self.busy.insert(k.to_string());
        true
    }

    // Returns true when the list of uploads changed.
    fn done(&mut self, k: String, r: Option<(String, bool)>, now: Instant) -> bool {
        self.busy.remove(&k);
        match r {
            Some((u, own)) => {
                self.failed.remove(&k);
                if own { self.uploaded.insert(k, u); } else { self.known.insert(k, u); }
                own
            }
            None => { let n = self.failed.get(&k).map_or(0, |f| f.0) + 1; self.failed.insert(k, (n, now)); false }
        }
    }
}

// Your own cover when there is an ImgBB key, otherwise Deezer's. Without an album the song counts, or every
// such song of an artist would get the same picture.
fn cover_key(p: &Presence, imgbb: &str) -> String {
    if let Some(path) = p.cover.as_ref().filter(|c| c.is_file() && !imgbb.trim().is_empty()) { return format!("imgbb|{}", path.to_string_lossy()); }
    let of = if p.album.trim().is_empty() { format!("/{}", p.title) } else { p.album.clone() };
    format!("{}|{}", p.artist, of).to_lowercase()
}

fn find_cover(covers: &mut Covers, p: &Presence, imgbb: &str, back: &Sender<Cmd>) {
    let k = cover_key(p, imgbb);
    if !covers.start(&k, Instant::now()) { return; }
    let (p, key, back) = (p.clone(), imgbb.trim().to_string(), back.clone());
    std::thread::spawn(move || {
        let own = p.cover.as_ref().filter(|_| k.starts_with("imgbb|")).and_then(|c| upload_cover(c, &key));
        let r = match own { Some(u) => Some((u, true)), None => deezer_cover(&p.artist, &p.album, &p.title).map(|u| (u, false)) };
        let _ = back.send(Cmd::Found(k, r));
    });
}

fn worker(rx: Receiver<Cmd>, back: Sender<Cmd>) {
    let mut client = String::new();
    let mut imgbb = String::new();
    let mut want: Option<Presence> = None;
    // When the song in `want` came in.
    let mut since = Instant::now();
    let mut next: Option<Presence> = None;
    let mut dirty = false;
    let mut waiting = false;
    let mut pipe: Option<std::fs::File> = None;
    let mut next_try = Instant::now();
    let mut covers = Covers { uploaded: load_uploads(), ..Default::default() };
    // The cover the status was last sent with.
    let mut sent_cover = String::new();
    loop {
        let mut cmds = Vec::new();
        match rx.recv_timeout(if waiting { Duration::from_millis(250) } else { Duration::from_secs(5) }) {
            Ok(c) => cmds.push(c),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        while let Ok(c) = rx.try_recv() { cmds.push(c); }
        for c in cmds {
            match c {
                Cmd::Set(p) => {
                    let same = matches!((&want, &p), (Some(a), Some(b)) if a.title == b.title && a.artist == b.artist && a.album == b.album);
                    if !same { since = Instant::now(); }
                    want = p;
                    dirty = true;
                }
                Cmd::SetClient(c) => { client = c; pipe = None; dirty = true; next_try = Instant::now(); }
                Cmd::SetImgbb(k) => { imgbb = k; dirty = true; }
                Cmd::Next(p) => next = Some(p),
                Cmd::Found(k, r) => if covers.done(k, r, Instant::now()) { save_uploads(&covers.uploaded); },
            }
        }
        waiting = false;
        if client.trim().is_empty() { pipe = None; continue; }
        // The cover of this song first, then the next one's.
        let mut cover = String::new();
        if let Some(p) = &want {
            find_cover(&mut covers, p, &imgbb, &back);
            let k = cover_key(p, &imgbb);
            match covers.get(&k) {
                Some(u) => cover = u.clone(),
                None => waiting = covers.busy.contains(&k) && since.elapsed() < Duration::from_secs(6),
            }
            if !waiting {
                if let Some(n) = next.take() { find_cover(&mut covers, &n, &imgbb, &back); }
                // It came after the status was sent.
                if !dirty && cover != sent_cover { dirty = true; }
            }
        }
        if pipe.is_none() {
            if want.is_none() || Instant::now() < next_try { waiting = false; continue; }
            pipe = connect(client.trim());
            if pipe.is_none() { waiting = false; next_try = Instant::now() + Duration::from_secs(20); continue; }
            dirty = true;
        }
        // Sent without its cover, Discord would show the logo first.
        if !dirty || waiting { continue; }
        sent_cover = if want.is_some() { cover.clone() } else { String::new() };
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
                "timestamps": { "start": p.start_ms, "end": p.end_ms },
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

// Shrinks the cover to 256 px and uploads it to ImgBB; returns its direct address. Discord shows covers small,
// so that is plenty, and a small picture is up in a moment.
fn upload_cover(path: &std::path::Path, key: &str) -> Option<String> {
    let img = image::load_from_memory(&std::fs::read(path).ok()?).ok()?;
    let img = img.thumbnail(256, 256);
    let mut jpg = Vec::new();
    let jenc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 85);
    image::DynamicImage::ImageRgb8(img.to_rgb8()).write_with_encoder(jenc).ok()?;
    // multipart/form-data by hand: the picture in the "image" field.
    let boundary = format!("----wulfify{}", crate::library::now_secs());
    let mut body: Vec<u8> = Vec::with_capacity(jpg.len() + 300);
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"image\"; filename=\"cover.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n").as_bytes());
    body.extend_from_slice(&jpg);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let url = format!("https://api.imgbb.com/1/upload?key={}", enc(key));
    let v: serde_json::Value = ureq::AgentBuilder::new().timeout(Duration::from_secs(30)).build()
        .post(&url)
        .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
        .send_bytes(&body).ok()?
        .into_json().ok()?;
    let data = v.get("data")?;
    let u = data.get("image").and_then(|i| i.get("url")).or_else(|| data.get("url"))?.as_str()?.to_string();
    if !u.starts_with("https://") { return None; }
    // Discord fetches the picture as soon as it gets the address, and keeps showing the logo if that is too early.
    for _ in 0..4 {
        if ureq::get(&u).timeout(Duration::from_secs(8)).call().is_ok() { break; }
        std::thread::sleep(Duration::from_millis(500));
    }
    Some(u)
}

// A public cover address from Deezer for the album (or the song when the album is not found).
fn deezer_cover(artist: &str, album: &str, title: &str) -> Option<String> {
    let artist1 = artist.split(',').next().unwrap_or("").trim();
    let get = |q: String, album_search: bool| -> Option<String> {
        let url = format!("https://api.deezer.com/search{}?q={}&limit=1", if album_search { "/album" } else { "" }, enc(&q));
        let v: serde_json::Value = ureq::AgentBuilder::new().timeout(Duration::from_secs(8)).build().get(&url).call().ok()?.into_json().ok()?;
        let first = v.get("data")?.get(0)?;
        let c = if album_search { first.get("cover_big") } else { first.get("album")?.get("cover_big") };
        c?.as_str().map(|s| s.to_string()).filter(|s| s.starts_with("https://"))
    };
    if !album.trim().is_empty() {
        if let Some(c) = get(format!("artist:\"{artist1}\" album:\"{album}\""), true) { return Some(c); }
    }
    get(format!("artist:\"{artist1}\" track:\"{title}\""), false)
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
