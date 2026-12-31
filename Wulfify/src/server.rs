// Remote music servers: Navidrome / Subsonic-compatible and Jellyfin.
// Remote tracks use a virtual path "remote://<server_id>/<item_id>" so the rest of
// the app (playlists, queue, selection) keeps working with PathBuf keys.
use crate::library::Track;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    path::{Path, PathBuf},
    sync::{mpsc::{Receiver, Sender}, Arc, Mutex, OnceLock},
    thread,
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Subsonic,
    Jellyfin,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub url: String,
    pub user: String,
    pub password: String,
    // Session tokens belong to one running copy of the app (each copy has its own device id),
    // so they are kept in memory only and never written to servers.json.
    #[serde(skip)]
    pub token: String,
    #[serde(skip)]
    pub user_id: String,
}

pub struct Form {
    pub name: String,
    pub url: String,
    pub user: String,
    pub pass: String,
    pub jellyfin: bool,
}

impl Default for Form {
    fn default() -> Self {
        Self { name: String::new(), url: String::new(), user: String::new(), pass: String::new(), jellyfin: false }
    }
}

impl Form {
    pub fn build(&self) -> Option<Server> {
        let url = self.url.trim().trim_end_matches('/').to_string();
        if url.is_empty() || self.user.trim().is_empty() {
            return None;
        }
        let url = if url.starts_with("http://") || url.starts_with("https://") { url } else { format!("http://{url}") };
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(1);
        let name = if self.name.trim().is_empty() { url.clone() } else { self.name.trim().to_string() };
        Some(Server {
            id: format!("{:x}", nanos & 0xffff_ffff_ffff),
            name,
            kind: if self.jellyfin { Kind::Jellyfin } else { Kind::Subsonic },
            url,
            user: self.user.trim().to_string(),
            password: self.pass.clone(),
            token: String::new(),
            user_id: String::new(),
        })
    }
}

pub enum SyncMsg {
    Done(Server, Result<Vec<Track>, String>),
}

fn dir() -> Option<PathBuf> {
    ProjectDirs::from("com", "Wulfify", "Wulfify").map(|p| p.data_dir().to_path_buf())
}

pub fn load_servers() -> Vec<Server> {
    dir()
        .and_then(|d| std::fs::read(d.join("servers.json")).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_servers(list: &[Server]) {
    if let Some(d) = dir() {
        let _ = std::fs::create_dir_all(&d);
        if let Ok(j) = serde_json::to_vec_pretty(list) {
            let _ = std::fs::write(d.join("servers.json"), j);
        }
    }
}

pub fn prefix(id: &str) -> String {
    format!("remote://{id}/")
}

pub fn is_remote(p: &Path) -> bool {
    p.to_string_lossy().starts_with("remote://")
}

pub fn split(p: &Path) -> Option<(String, String)> {
    let s = p.to_string_lossy().to_string();
    let rest = s.strip_prefix("remote://")?;
    let (a, b) = rest.split_once('/')?;
    Some((a.to_string(), b.to_string()))
}

pub fn find<'a>(servers: &'a [Server], p: &Path) -> Option<&'a Server> {
    let (sid, _) = split(p)?;
    servers.iter().find(|s| s.id == sid)
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(60))
        .build()
}

// Identity of this running copy of the app, set once at startup (see remote::init_identity).
static DEVICE: OnceLock<(String, String)> = OnceLock::new();
static TOKENS: OnceLock<Mutex<HashMap<String, (String, String)>>> = OnceLock::new();

pub fn set_device(id: &str, name: &str) {
    let _ = DEVICE.set((id.to_string(), name.to_string()));
}

fn header_safe(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric() || " ()#-_.".contains(*c)).collect()
}

pub fn jf_auth_header() -> String {
    let (id, name) = DEVICE.get().cloned().unwrap_or_else(|| ("wulfify-desktop".to_string(), "PC".to_string()));
    format!(
        "MediaBrowser Client=\"Wulfify\", Device=\"{}\", DeviceId=\"{}\", Version=\"0.3.0\"",
        header_safe(&name),
        header_safe(&id)
    )
}

// Value for the standard "Authorization" header. Jellyfin 12 no longer honours the legacy
// X-Emby-Authorization / X-Emby-Token headers; this form also works on Jellyfin 10.x.
pub fn jf_auth_value(token: &str) -> String {
    if token.is_empty() {
        jf_auth_header()
    } else {
        format!("{}, Token=\"{}\"", jf_auth_header(), header_safe(token))
    }
}

// Turns a ureq error into text that includes the server's reply body (it usually says what is wrong).
pub fn http_err(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, resp) => {
            let body: String = resp.into_string().unwrap_or_default().chars().take(300).collect();
            let body = body.trim();
            if body.is_empty() { format!("server replied with status {code}") } else { format!("server replied with status {code}: {body}") }
        }
        other => other.to_string(),
    }
}

fn token_cache() -> &'static Mutex<HashMap<String, (String, String)>> {
    TOKENS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_token(s: &Server) {
    if let Ok(mut m) = token_cache().lock() {
        m.insert(s.id.clone(), (s.token.clone(), s.user_id.clone()));
    }
}

pub fn cached_token(server_id: &str) -> Option<(String, String)> {
    token_cache().lock().ok()?.get(server_id).cloned()
}

// ---------- Subsonic / Navidrome ----------

fn sub_req(s: &Server, endpoint: &str) -> ureq::Request {
    let salt = format!(
        "{:x}",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(7)
    );
    let token = format!("{:x}", md5::compute(format!("{}{}", s.password, salt)));
    agent()
        .get(&format!("{}/rest/{}", s.url, endpoint))
        .query("u", &s.user)
        .query("t", &token)
        .query("s", &salt)
        .query("v", "1.16.1")
        .query("c", "wulfify")
        .query("f", "json")
}

fn sub_check(v: &Value) -> Result<&Value, String> {
    let r = v.get("subsonic-response").ok_or("Not a Subsonic server response")?;
    if r.get("status").and_then(|x| x.as_str()) != Some("ok") {
        let msg = r.pointer("/error/message").and_then(|x| x.as_str()).unwrap_or("request failed");
        return Err(msg.to_string());
    }
    Ok(r)
}

fn sub_release(so: &Value) -> String {
    let d = match so.get("releaseDate").or_else(|| so.get("originalReleaseDate")) { Some(d) => d, None => return String::new() };
    let g = |k: &str| d.get(k).and_then(|x| x.as_i64());
    match (g("year"), g("month"), g("day")) {
        (Some(y), Some(m), Some(dd)) => format!("{y:04}-{m:02}-{dd:02}"),
        (Some(y), Some(m), None) => format!("{y:04}-{m:02}"),
        (Some(y), _, _) => format!("{y:04}"),
        _ => String::new(),
    }
}

fn sub_cover(s: &Server, cover_id: &str) -> Option<PathBuf> {
    let file = cache_file(&s.id, cover_id)?;
    if file.is_file() {
        return Some(file);
    }
    let resp = sub_req(s, "getCoverArt").query("id", cover_id).query("size", "300").call().ok()?;
    save_img(resp, &file)
}

fn sub_sync(s: &Server) -> Result<Vec<Track>, String> {
    let ping: Value = sub_req(s, "ping").call().map_err(|e| e.to_string())?.into_json().map_err(|e| e.to_string())?;
    sub_check(&ping)?;
    let mut out = Vec::new();
    let mut offset = 0usize;
    loop {
        let v: Value = sub_req(s, "search3")
            .query("query", "")
            .query("artistCount", "0")
            .query("albumCount", "0")
            .query("songCount", "500")
            .query("songOffset", &offset.to_string())
            .call()
            .map_err(|e| e.to_string())?
            .into_json()
            .map_err(|e| e.to_string())?;
        let r = sub_check(&v)?;
        let songs = r.pointer("/searchResult3/song").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        let n = songs.len();
        let mut covers: std::collections::HashMap<String, Option<PathBuf>> = Default::default();
        for so in songs {
            let id = so.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
            if id.is_empty() {
                continue;
            }
            let gs = |k: &str| so.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
            let cover = match so.get("coverArt").and_then(|x| x.as_str()) {
                Some(c) => covers.entry(c.to_string()).or_insert_with(|| sub_cover(s, c)).clone(),
                None => None,
            };
            out.push(Track {
                path: PathBuf::from(format!("{}{}", prefix(&s.id), id)),
                title: gs("title"),
                artist: gs("artist"),
                album: gs("album"),
                album_artist: gs("albumArtist"),
                folder: String::new(),
                release: sub_release(&so),
                added: 0,
                year: so.get("year").and_then(|x| x.as_i64()).map(|y| y.to_string()).unwrap_or_default(),
                duration_secs: so.get("duration").and_then(|x| x.as_f64()).unwrap_or(0.0),
                cover_path: cover,
                file: String::new(),
            });
        }
        if n < 500 {
            break;
        }
        offset += n;
    }
    Ok(out)
}

// ---------- Jellyfin ----------

static LOGIN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

// After a request was refused (401): first try the newest token another part of the app already got, because
// every login replaces the previous token of this device. Only when there is none, log in again.
// Returns true when a newer token was adopted.
pub fn jf_refresh(s: &mut Server) -> Result<bool, String> {
    if let Some((t, u)) = cached_token(&s.id) {
        if !t.is_empty() && t != s.token {
            s.token = t;
            s.user_id = u;
            return Ok(true);
        }
    }
    jf_login(s)?;
    Ok(false)
}

pub fn jf_login(s: &mut Server) -> Result<(), String> {
    let _guard = LOGIN_LOCK.lock();
    let v: Value = agent()
        .post(&format!("{}/Users/AuthenticateByName", s.url))
        .set("Authorization", &jf_auth_value(""))
        .send_json(serde_json::json!({ "Username": s.user, "Pw": s.password }))
        .map_err(http_err)?
        .into_json()
        .map_err(|e| e.to_string())?;
    s.token = v.get("AccessToken").and_then(|x| x.as_str()).ok_or("Login failed")?.to_string();
    s.user_id = v.pointer("/User/Id").and_then(|x| x.as_str()).unwrap_or("").to_string();
    cache_token(s);
    Ok(())
}

fn jf_get(s: &Server, path: &str) -> ureq::Request {
    agent()
        .get(&format!("{}{}", s.url, path))
        .set("Authorization", &jf_auth_value(&s.token))
}

fn jf_cover(s: &Server, album_id: &str) -> Option<PathBuf> {
    let file = cache_file(&s.id, album_id)?;
    if file.is_file() {
        return Some(file);
    }
    let resp = jf_get(s, &format!("/Items/{album_id}/Images/Primary")).query("maxWidth", "300").call().ok()?;
    save_img(resp, &file)
}

fn jf_sync(s: &mut Server) -> Result<Vec<Track>, String> {
    jf_login(s)?;
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut covers: std::collections::HashMap<String, Option<PathBuf>> = Default::default();
    loop {
        let v: Value = jf_get(s, "/Items")
            .query("userId", &s.user_id)
            .query("IncludeItemTypes", "Audio")
            .query("Recursive", "true")
            .query("Fields", "Path")
            .query("StartIndex", &start.to_string())
            .query("Limit", "500")
            .call()
            .map_err(|e| e.to_string())?
            .into_json()
            .map_err(|e| e.to_string())?;
        let items = v.get("Items").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        let n = items.len();
        for it in items {
            let id = it.get("Id").and_then(|x| x.as_str()).unwrap_or("").to_string();
            if id.is_empty() {
                continue;
            }
            let gs = |k: &str| it.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
            let artist = it
                .get("Artists")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))
                .unwrap_or_default();
            let cover = match it.get("AlbumId").and_then(|x| x.as_str()) {
                Some(a) if it.get("AlbumPrimaryImageTag").is_some() => {
                    covers.entry(a.to_string()).or_insert_with(|| jf_cover(s, a)).clone()
                }
                _ => None,
            };
            out.push(Track {
                path: PathBuf::from(format!("{}{}", prefix(&s.id), id)),
                title: gs("Name"),
                artist: if artist.is_empty() { gs("AlbumArtist") } else { artist },
                album: gs("Album"),
                album_artist: gs("AlbumArtist"),
                folder: it.get("Path").and_then(|x| x.as_str()).map(|p| p.trim_end_matches(|c: char| c == '/' || c == '\\').rsplit_once(|c: char| c == '/' || c == '\\').map(|(d, _)| d.to_string()).unwrap_or_default()).unwrap_or_default(),
                added: 0,
                release: it.get("PremiereDate").and_then(|x| x.as_str()).map(|s| s.chars().take(10).collect()).unwrap_or_default(),
                year: it.get("ProductionYear").and_then(|x| x.as_i64()).map(|y| y.to_string()).unwrap_or_default(),
                duration_secs: it.get("RunTimeTicks").and_then(|x| x.as_f64()).unwrap_or(0.0) / 10_000_000.0,
                cover_path: cover,
                file: gs("Path"),
            });
        }
        let total = v.get("TotalRecordCount").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
        start += n;
        if n == 0 || start >= total {
            break;
        }
    }
    Ok(out)
}

// ---------- shared ----------

fn cache_file(server_id: &str, item: &str) -> Option<PathBuf> {
    let d = dir()?.join("covers");
    let _ = std::fs::create_dir_all(&d);
    let safe: String = item.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    Some(d.join(format!("{server_id}_{safe}.img")))
}

fn save_img(resp: ureq::Response, file: &Path) -> Option<PathBuf> {
    let mut buf = Vec::new();
    resp.into_reader().take(8_000_000).read_to_end(&mut buf).ok()?;
    if buf.is_empty() {
        return None;
    }
    std::fs::write(file, buf).ok()?;
    Some(file.to_path_buf())
}

pub fn spawn_sync(mut s: Server, tx: Sender<SyncMsg>) {
    thread::spawn(move || {
        let res = match s.kind {
            Kind::Subsonic => sub_sync(&s),
            Kind::Jellyfin => jf_sync(&mut s),
        };
        let _ = tx.send(SyncMsg::Done(s, res));
    });
}

// Makes the song available as a file on disk and returns its path. A downloaded copy is used first (so
// downloaded tracks also play offline); otherwise the song is streamed to a small cache folder, never held
// in memory. Songs already in the cache are reused, and only the newest few are kept.
pub fn fetch_file(s: &Server, p: &Path) -> Result<PathBuf, String> {
    if let Some(f) = download_file(p) {
        if std::fs::metadata(&f).map_or(false, |m| m.len() > 0) { return Ok(f); }
    }
    let (sid, item) = split(p).ok_or("Bad remote path")?;
    let root = dir().ok_or("No data folder")?.join("stream");
    let _ = std::fs::create_dir_all(&root);
    let dest = root.join(format!("{}_{}.cache", safe_name(&sid), safe_name(&item)));
    if std::fs::metadata(&dest).map_or(false, |m| m.len() > 0) {
        // Touch it so it counts as recently used.
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&dest) { let _ = f.set_modified(std::time::SystemTime::now()); }
        return Ok(dest);
    }
    let resp = match s.kind {
        Kind::Subsonic => sub_req(s, "stream").query("id", &item).call().map_err(|e| format!("Stream failed: {e}"))?,
        Kind::Jellyfin => {
            let mut s2 = s.clone();
            if s2.token.is_empty() {
                match cached_token(&s2.id) {
                    Some((t, u)) => {
                        s2.token = t;
                        s2.user_id = u;
                    }
                    None => jf_login(&mut s2)?,
                }
            }
            let path = format!("/Audio/{item}/stream");
            match jf_get(&s2, &path).query("static", "true").call() {
                Ok(r) => r,
                Err(ureq::Error::Status(401, _)) => {
                    jf_login(&mut s2)?;
                    jf_get(&s2, &path).query("static", "true").call().map_err(|e| format!("Stream failed: {e}"))?
                }
                Err(e) => return Err(format!("Stream failed: {e}")),
            }
        }
    };
    // A name of its own for every fetch: the same song can be asked for twice at once (getting the next song
    // ready while it is also clicked), and two writers in one file left a broken copy that ended at once.
    static PART: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let part = dest.with_extension(format!("{}.part", PART.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    {
        let mut out = std::fs::File::create(&part).map_err(|e| format!("Cache failed: {e}"))?;
        let mut rd = resp.into_reader();
        if let Err(e) = std::io::copy(&mut rd, &mut out) {
            let _ = std::fs::remove_file(&part);
            return Err(format!("Download failed: {e}"));
        }
    }
    if let Err(e) = std::fs::rename(&part, &dest) {
        let _ = std::fs::remove_file(&part);
        // The other fetch of the same song finished first (and may be playing it): use that one.
        if std::fs::metadata(&dest).map_or(true, |m| m.len() == 0) { return Err(format!("Cache failed: {e}")); }
    }
    prune_stream_cache(&root, 6);
    Ok(dest)
}

// Forgets the saved copy of a streamed song (it would not play), so it is fetched again.
pub fn drop_stream_copy(p: &Path) {
    let Some((sid, item)) = split(p) else { return };
    if let Some(d) = dir() { let _ = std::fs::remove_file(d.join("stream").join(format!("{}_{}.cache", safe_name(&sid), safe_name(&item)))); }
}

fn prune_stream_cache(root: &Path, keep: usize) {
    let Ok(rd) = std::fs::read_dir(root) else { return };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = rd.flatten()
        .filter(|e| e.path().extension().map_or(false, |x| x == "cache"))
        .filter_map(|e| e.metadata().ok().and_then(|m| m.modified().ok()).map(|t| (t, e.path())))
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, p) in files.into_iter().skip(keep) { let _ = std::fs::remove_file(p); }
}

// ---------- Jellyfin playlists ----------

#[derive(Clone)]
pub struct RemotePlaylist {
    pub id: String,
    pub name: String,
    pub items: Vec<String>,
}

pub enum PlaylistMsg {
    Remote { server_id: String, playlists: Vec<RemotePlaylist> },
    Favorites { server_id: String, ids: Vec<String> },
    // Lyric offsets (and dc|phone), plus the shared playlist order ("pl|order": time, then one key per line).
    Offsets { map: HashMap<String, f64>, order: Option<String>, devs: Vec<(String, String)>, lyr: HashMap<String, i64>, phones: Vec<(String, i64)>, dc: SharedDiscord },
    // Songs picked on a phone (phone.rs): whether this PC may download them (None = no answer), and a list.
    PhoneHost { ok: Option<bool>, other: String },
    Phone { dev: String, at: i64, body: String },
    // Lyrics added by hand on another device.
    Lyrics { key: String, at: i64, body: String },
    // Another device's plays for one year (for Your Wrapped).
    Plays { dev: String, year: i32, body: String },
    Created { server_id: String, name: String, id: String },
    CreateFailed { name: String, err: String },
    Failed(String),
}

// Identifies a playlist on the server: by id when known, otherwise by the name it was created with.
#[derive(Clone)]
pub struct PlKey {
    pub name: String,
    pub remote_id: String,
}

pub enum PlaylistOp {
    Refresh,
    RefreshFavs,
    PullOffsets,
    PushOffset { key: String, val: f64 },
    // A text value in the shared preferences (the Discord settings for the phone, as dc|...).
    PushPref { key: String, val: String },
    // This device's plays for one year, and its index line ("pd|<device>") in the shared preferences.
    PushPlays { dev: String, year: i32, body: String, index: String },
    PullPlays { dev: String, year: i32 },
    // Lyrics added by hand (ownlyrics.rs).
    PushLyrics { key: String, at: i64, body: String },
    PullLyrics { key: String, at: i64 },
    // Covers uploaded for the Discord status (covershare.rs).
    PushCovers { dev: String },
    PullCovers { dev: String, at: String },
    // phone.rs
    PhoneStatus { me: String, name: String, songs: Value },
    PullPhone { dev: String, at: i64 },
    Fav { item: String, on: bool },
    Create { name: String, items: Vec<String> },
    Add { key: PlKey, items: Vec<String> },
    Remove { key: PlKey, items: Vec<String> },
    Delete { key: PlKey },
    Rename { key: PlKey, new_name: String },
}

fn jf_ready(s: &mut Server) -> Result<(), String> {
    if s.token.is_empty() {
        match cached_token(&s.id) {
            Some((t, u)) => {
                s.token = t;
                s.user_id = u;
            }
            None => jf_login(s)?,
        }
    }
    Ok(())
}

// Tells Jellyfin that files changed so it picks them up without waiting for its next scheduled scan.
// With known server paths only those files are looked at; otherwise (or when `full`) the whole
// library is scanned. Both need an administrator account on the server.
pub fn jf_scan(mut s: Server, updates: Vec<(String, &'static str)>, full: bool) -> Result<(), String> {
    if !updates.is_empty() {
        let body = serde_json::json!({ "Updates": updates.iter().map(|(p, kind)| serde_json::json!({ "Path": p, "UpdateType": kind })).collect::<Vec<_>>() });
        let r = jf_send(&mut s, &|s| jf_req(s, "POST", "/Library/Media/Updated").send_json(body.clone()));
        if r.is_ok() && !full { return Ok(()); }
    }
    jf_send(&mut s, &|s| jf_req(s, "POST", "/Library/Refresh").call()).map(|_| ())
}

// Scans the music libraries right now. The quick update in jf_scan names the exact files, but Jellyfin sits
// on those for a minute (its LibraryMonitorDelay) before it looks. It is still sent, as a second chance.
pub fn jf_scan_music(mut s: Server, updates: Vec<(String, &'static str)>) -> Result<(), String> {
    let list = jf_send(&mut s, &|s| jf_req(s, "GET", "/Library/VirtualFolders").call()).and_then(|r| r.into_json::<Value>().map_err(|e| e.to_string()));
    let mut started = false;
    for id in music_folders(&list.unwrap_or_default()) {
        let path = format!("/Items/{id}/Refresh?Recursive=true&MetadataRefreshMode=Default&ImageRefreshMode=Default&ReplaceAllMetadata=false&ReplaceAllImages=false");
        started |= jf_send(&mut s, &|s| jf_req(s, "POST", &path).call()).is_ok();
    }
    if started && updates.is_empty() { return Ok(()); }
    let full = !started && updates.is_empty();
    jf_scan(s, updates, full)
}

fn music_folders(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten()
        .filter(|f| gstr(f, "CollectionType").eq_ignore_ascii_case("music"))
        .map(|f| gstr(f, "ItemId")).filter(|id| !id.is_empty()).collect()
}

// Makes Jellyfin read a song's tags (and cover) from its file again, replacing what it had stored.
// A plain library scan does not always pick up changed tags of a file it already knows.
pub fn jf_refresh_item(mut s: Server, item_id: String, images: bool) -> Result<(), String> {
    let path = format!(
        "/Items/{item_id}/Refresh?Recursive=false&MetadataRefreshMode=FullRefresh&ImageRefreshMode={}&ReplaceAllMetadata=true&ReplaceAllImages={}",
        if images { "FullRefresh" } else { "Default" },
        images,
    );
    jf_send(&mut s, &|s| jf_req(s, "POST", &path).call()).map(|_| ())
}

// New details for a song, written straight into Jellyfin's library (used when the file itself cannot
// be reached from this PC). Needs an administrator account.
pub struct ItemEdit {
    pub title: String,
    pub artists: Vec<String>,
    pub album: String,
    pub album_artist: String,
    pub year: Option<i32>,
    pub track: Option<i32>,
}

pub fn jf_update_item(mut s: Server, item_id: String, e: ItemEdit, cover_jpeg: Option<Vec<u8>>) -> Result<(), String> {
    jf_ready(&mut s)?;
    let get = format!("/Users/{}/Items/{}", s.user_id, item_id);
    let mut v: Value = jf_send(&mut s, &|s| jf_req(s, "GET", &get).call())?.into_json().map_err(|err| err.to_string())?;
    let album_artist = if e.album_artist.trim().is_empty() { e.artists.first().cloned().unwrap_or_default() } else { e.album_artist.clone() };
    v["Name"] = serde_json::json!(e.title);
    v["Album"] = serde_json::json!(e.album);
    v["Artists"] = serde_json::json!(e.artists);
    v["ArtistItems"] = serde_json::json!(e.artists.iter().map(|a| serde_json::json!({ "Name": a })).collect::<Vec<_>>());
    v["AlbumArtist"] = serde_json::json!(album_artist);
    v["AlbumArtists"] = serde_json::json!([{ "Name": album_artist }]);
    v["ProductionYear"] = e.year.map_or(Value::Null, |y| serde_json::json!(y));
    v["IndexNumber"] = e.track.map_or(Value::Null, |n| serde_json::json!(n));
    let post = format!("/Items/{item_id}");
    jf_send(&mut s, &|s| jf_req(s, "POST", &post).send_json(v.clone()))?;
    if let Some(bytes) = cover_jpeg {
        use base64::Engine as _;
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        let img = format!("/Items/{item_id}/Images/Primary");
        jf_send(&mut s, &|s| jf_req(s, "POST", &img).set("Content-Type", "image/jpeg").send_string(&b64))?;
    }
    Ok(())
}

// Deletes a song from the Jellyfin server. This removes the file from the server's disk for good, and
// needs the "Allow media deletion" permission for this user in Jellyfin.
pub fn jf_delete_item(mut s: Server, item_id: String) -> Result<(), String> {
    let path = format!("/Items/{item_id}");
    jf_send(&mut s, &|s| jf_req(s, "DELETE", &path).call()).map(|_| ()).map_err(|e| {
        if e.contains("401") || e.contains("403") { format!("{e} - this Jellyfin user is not allowed to delete media (Dashboard > Users > Allow media deletion)") } else { e }
    })
}

fn jf_req(s: &Server, method: &str, path: &str) -> ureq::Request {
    agent()
        .request(method, &format!("{}{}", s.url, path))
        .set("Authorization", &jf_auth_value(&s.token))
}

// Runs a request, logging in first if needed and once more if the token was rejected.
fn jf_send(s: &mut Server, f: &dyn Fn(&Server) -> Result<ureq::Response, ureq::Error>) -> Result<ureq::Response, String> {
    jf_ready(s)?;
    match f(s) {
        Ok(r) => Ok(r),
        Err(ureq::Error::Status(401, _)) => {
            if jf_refresh(s)? {
                // A newer token existed; if that one is refused too, log in properly.
                match f(s) {
                    Ok(r) => return Ok(r),
                    Err(ureq::Error::Status(401, _)) => jf_login(s)?,
                    Err(e) => return Err(http_err(e)),
                }
            }
            f(s).map_err(http_err)
        }
        Err(e) => Err(http_err(e)),
    }
}

fn gstr(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

// Pages through a playlist: (item id, playlist entry id) for every entry.
fn jf_playlist_entries(s: &mut Server, id: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let path = format!("/Playlists/{id}/Items");
    loop {
        let page: Value = jf_send(s, &|s| {
            jf_req(s, "GET", &path)
                .query("userId", &s.user_id)
                .query("StartIndex", &start.to_string())
                .query("Limit", "500")
                .call()
        })?
        .into_json()
        .map_err(|e| e.to_string())?;
        let arr = page.get("Items").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        let n = arr.len();
        for x in arr {
            let item = gstr(&x, "Id");
            if !item.is_empty() {
                out.push((item, gstr(&x, "PlaylistItemId")));
            }
        }
        let total = page.get("TotalRecordCount").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
        start += n;
        if n == 0 || start >= total {
            break;
        }
    }
    Ok(out)
}

fn jf_playlists(s: &mut Server) -> Result<Vec<RemotePlaylist>, String> {
    let v: Value = jf_send(s, &|s| {
        jf_req(s, "GET", "/Items")
            .query("userId", &s.user_id)
            .query("IncludeItemTypes", "Playlist")
            .query("Recursive", "true")
            .call()
    })?
    .into_json()
    .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for it in v.get("Items").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
        let id = gstr(&it, "Id");
        if id.is_empty() {
            continue;
        }
        let items = jf_playlist_entries(s, &id)?.into_iter().map(|(i, _)| i).collect();
        out.push(RemotePlaylist { id, name: gstr(&it, "Name"), items });
    }
    Ok(out)
}

// Ids of the songs this user has marked as a favourite on the server.
fn jf_favorites(s: &mut Server) -> Result<Vec<String>, String> {
    let v: Value = jf_send(s, &|s| {
        jf_req(s, "GET", "/Items")
            .query("userId", &s.user_id)
            .query("IncludeItemTypes", "Audio")
            .query("Recursive", "true")
            .query("Filters", "IsFavorite")
            .query("Limit", "20000")
            .call()
    })?
    .into_json()
    .map_err(|e| e.to_string())?;
    Ok(v.get("Items").and_then(|x| x.as_array()).cloned().unwrap_or_default().iter().map(|x| gstr(x, "Id")).filter(|x| !x.is_empty()).collect())
}

// Lyric timing offsets are kept in the user's Jellyfin display preferences, so every device sees the same ones.
const OFFSETS_ID: &str = "wulfify-lyrics";

fn jf_offsets_doc(s: &mut Server) -> Result<Value, String> {
    let path = format!("/DisplayPreferences/{OFFSETS_ID}");
    jf_send(s, &|s| jf_req(s, "GET", &path).query("userId", &s.user_id).query("client", "wulfify").call())?
        .into_json::<Value>()
        .map_err(|e| e.to_string())
}

// What the other devices put in the shared preferences for the Discord status: their lists of uploaded covers
// (covershare.rs), and whether this PC's application ID and ImgBB key are there for the phone.
#[derive(Default)]
pub struct SharedDiscord { pub covers: HashMap<String, String>, pub client: bool, pub imgbb: bool }

type Shared = (HashMap<String, f64>, Option<String>, Vec<(String, String)>, HashMap<String, i64>, Vec<(String, i64)>, SharedDiscord);

fn jf_offsets(s: &mut Server) -> Result<Shared, String> {
    let doc = jf_offsets_doc(s)?;
    let mut out = HashMap::new();
    let order = doc.get("CustomPrefs").and_then(|m| m.get("pl|order")).and_then(|v| v.as_str()).map(|v| v.to_string());
    // Devices sharing their plays: "pd|<device>" -> "label|year:count,...".
    let devs: Vec<(String, String)> = doc.get("CustomPrefs").and_then(|x| x.as_object()).map(|m| {
        m.iter().filter_map(|(k, v)| Some((k.strip_prefix("pd|")?.to_string(), v.as_str()?.to_string()))).collect()
    }).unwrap_or_default();
    if let Some(m) = doc.get("CustomPrefs").and_then(|x| x.as_object()) {
        for (k, v) in m {
            // Lyric offsets, plus dc|phone: 1 while the phone sets its own Discord status.
            if !k.starts_with("lo|") && k != "dc|phone" { continue; }
            if let Some(f) = v.as_str().and_then(|x| x.parse::<f64>().ok()) { out.insert(k.clone(), f); }
        }
    }
    let lyr = doc.get("CustomPrefs").and_then(|x| x.as_object()).map(crate::ownlyrics::index).unwrap_or_default();
    // Phones with songs to download: "dq|<device>" -> when that list last changed.
    let phones = doc.get("CustomPrefs").and_then(|x| x.as_object()).map(|m| {
        m.iter().filter_map(|(k, v)| Some((k.strip_prefix("dq|")?.to_string(), v.as_str()?.trim().parse().ok()?))).collect()
    }).unwrap_or_default();
    let dc = doc.get("CustomPrefs").and_then(|x| x.as_object()).map(|m| {
        let there = |k: &str| m.get(k).and_then(|v| v.as_str()).map_or(false, |v| !v.is_empty());
        SharedDiscord { covers: crate::covershare::listed(m), client: there("dc|client"), imgbb: there("dc|imgbb") }
    }).unwrap_or_default();
    Ok((out, order, devs, lyr, phones, dc))
}

fn jf_set_offset(s: &mut Server, key: &str, val: f64) -> Result<(), String> {
    let mut doc = jf_offsets_doc(s)?;
    if !doc.is_object() { doc = serde_json::json!({}); }
    let prefs = doc.as_object_mut().unwrap().entry("CustomPrefs").or_insert_with(|| serde_json::json!({}));
    if let Some(m) = prefs.as_object_mut() { m.insert(key.to_string(), Value::String(format!("{:.1}", val))); }
    doc["Id"] = Value::String(OFFSETS_ID.to_string());
    doc["Client"] = Value::String("wulfify".to_string());
    let path = format!("/DisplayPreferences/{OFFSETS_ID}");
    jf_send(s, &|s| jf_req(s, "POST", &path).query("userId", &s.user_id).query("client", "wulfify").send_json(doc.clone()))?;
    Ok(())
}

// A device's plays for one year live in their own preferences record, so the shared one stays small.
fn plays_doc_id(dev: &str, year: i32) -> String {
    let dev: String = dev.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    format!("wulfify-plays-{dev}-{year}")
}

// One text in a preferences record of its own.
fn jf_put_text(s: &mut Server, id: &str, body: &str) -> Result<(), String> {
    let doc = serde_json::json!({ "Id": id, "Client": "wulfify", "CustomPrefs": { "p": body } });
    let path = format!("/DisplayPreferences/{id}");
    jf_send(s, &|s| jf_req(s, "POST", &path).query("userId", &s.user_id).query("client", "wulfify").send_json(doc.clone()))?;
    Ok(())
}

fn jf_get_text(s: &mut Server, id: &str) -> Result<String, String> {
    let path = format!("/DisplayPreferences/{id}");
    let doc = jf_send(s, &|s| jf_req(s, "GET", &path).query("userId", &s.user_id).query("client", "wulfify").call())?
        .into_json::<Value>().map_err(|e| e.to_string())?;
    Ok(doc.get("CustomPrefs").and_then(|m| m.get("p")).and_then(|v| v.as_str()).unwrap_or("").to_string())
}

fn jf_set_pref(s: &mut Server, key: &str, val: &str) -> Result<(), String> {
    let mut doc = jf_offsets_doc(s)?;
    if !doc.is_object() { doc = serde_json::json!({}); }
    let prefs = doc.as_object_mut().unwrap().entry("CustomPrefs").or_insert_with(|| serde_json::json!({}));
    if let Some(m) = prefs.as_object_mut() {
        if m.get(key).and_then(|x| x.as_str()) == Some(val) { return Ok(()); }
        m.insert(key.to_string(), Value::String(val.to_string()));
    }
    doc["Id"] = Value::String(OFFSETS_ID.to_string());
    doc["Client"] = Value::String("wulfify".to_string());
    let path = format!("/DisplayPreferences/{OFFSETS_ID}");
    jf_send(s, &|s| jf_req(s, "POST", &path).query("userId", &s.user_id).query("client", "wulfify").send_json(doc.clone()))?;
    Ok(())
}

const PHONE_STATUS: &str = "wulfify-dls";
// A PC that has not been heard from for this long has made way (it reports every 5 minutes).
const PHONE_HOST_MS: i64 = 12 * 60 * 1000;

// The other PC that is downloading for the phone, if there is one: (id, name).
fn phone_host(body: &str, me: &str, now: i64) -> Option<(String, String)> {
    let v: Value = serde_json::from_str(body).ok()?;
    let (host, at) = (gstr(&v, "host"), v.get("at").and_then(|x| x.as_i64()).unwrap_or(0));
    if host.is_empty() || host == me || now - at > PHONE_HOST_MS { return None; }
    Some((host, gstr(&v, "name")))
}

// Reports how the phone's songs are doing. Some(name) when another PC is already doing the downloading.
fn phone_status(s: &mut Server, me: &str, name: &str, songs: Value) -> Result<Option<String>, String> {
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    let old = jf_get_text(s, PHONE_STATUS)?;
    if let Some((_, other)) = phone_host(&old, me, now()) { return Ok(Some(other)); }
    let mine = serde_json::from_str::<Value>(&old).map_or(false, |v| gstr(&v, "host") == me);
    jf_put_text(s, PHONE_STATUS, &serde_json::json!({ "v": 1, "host": me, "name": name, "at": now(), "songs": songs }).to_string())?;
    if !mine {
        // Two PCs may have taken this at the same moment: the last one to write has it.
        thread::sleep(std::time::Duration::from_secs(2));
        if let Some((_, other)) = phone_host(&jf_get_text(s, PHONE_STATUS)?, me, now()) { return Ok(Some(other)); }
    }
    Ok(None)
}

fn resolve_pl(key: &PlKey, created: &HashMap<String, String>) -> Result<String, String> {
    if !key.remote_id.is_empty() {
        return Ok(key.remote_id.clone());
    }
    created.get(&key.name.to_lowercase()).cloned().ok_or_else(|| "the playlist is not on Jellyfin yet".to_string())
}

fn run_playlist_op(s: &mut Server, op: PlaylistOp, created: &mut HashMap<String, String>, tx: &Sender<PlaylistMsg>) -> Result<(), String> {
    match op {
        PlaylistOp::Refresh => {
            let playlists = jf_playlists(s)?;
            let _ = tx.send(PlaylistMsg::Remote { server_id: s.id.clone(), playlists });
            if let Ok(ids) = jf_favorites(s) {
                let _ = tx.send(PlaylistMsg::Favorites { server_id: s.id.clone(), ids });
            }
            if let Ok((map, order, devs, lyr, phones, dc)) = jf_offsets(s) { let _ = tx.send(PlaylistMsg::Offsets { map, order, devs, lyr, phones, dc }); }
        }
        PlaylistOp::PullOffsets => {
            if let Ok((map, order, devs, lyr, phones, dc)) = jf_offsets(s) { let _ = tx.send(PlaylistMsg::Offsets { map, order, devs, lyr, phones, dc }); }
        }
        PlaylistOp::PushOffset { key, val } => { jf_set_offset(s, &key, val)?; }
        PlaylistOp::PushPref { key, val } => { jf_set_pref(s, &key, &val)?; }
        PlaylistOp::PushPlays { dev, year, body, index } => {
            jf_put_text(s, &plays_doc_id(&dev, year), &body)?;
            jf_set_pref(s, &format!("pd|{dev}"), &index)?;
        }
        PlaylistOp::PullPlays { dev, year } => {
            let body = jf_get_text(s, &plays_doc_id(&dev, year))?;
            let _ = tx.send(PlaylistMsg::Plays { dev, year, body });
        }
        PlaylistOp::PushLyrics { key, at, body } => {
            jf_put_text(s, &crate::ownlyrics::doc_id(&key), &body)?;
            jf_set_pref(s, &format!("ly|{key}"), &at.to_string())?;
        }
        // Sharing covers is never worth an error message: it is tried again the next time the server answers.
        PlaylistOp::PushCovers { dev } => {
            let id = crate::covershare::doc_id(&dev);
            if let Ok(old) = jf_get_text(s, &id) {
                let (text, index) = crate::covershare::own_with(&old);
                if jf_put_text(s, &id, &text).is_ok() { let _ = jf_set_pref(s, &format!("cv|{dev}"), &index); }
            }
        }
        PlaylistOp::PullCovers { dev, at } => {
            if let Ok(text) = jf_get_text(s, &crate::covershare::doc_id(&dev)) { crate::covershare::set_other(&dev, &at, &text); }
        }
        PlaylistOp::PullLyrics { key, at } => {
            let body = jf_get_text(s, &crate::ownlyrics::doc_id(&key))?;
            let _ = tx.send(PlaylistMsg::Lyrics { key, at, body });
        }
        PlaylistOp::PhoneStatus { me, name, songs } => {
            let r = phone_status(s, &me, &name, songs);
            let _ = tx.send(match r {
                Ok(other) => PlaylistMsg::PhoneHost { ok: Some(other.is_none()), other: other.unwrap_or_default() },
                Err(_) => PlaylistMsg::PhoneHost { ok: None, other: String::new() },
            });
        }
        PlaylistOp::PullPhone { dev, at } => {
            // Not reached: it is asked for again the next time the preferences are read.
            if let Ok(body) = jf_get_text(s, &format!("wulfify-dlq-{dev}")) { let _ = tx.send(PlaylistMsg::Phone { dev, at, body }); }
        }
        PlaylistOp::RefreshFavs => {
            if let Ok(ids) = jf_favorites(s) {
                let _ = tx.send(PlaylistMsg::Favorites { server_id: s.id.clone(), ids });
            }
        }
        PlaylistOp::Fav { item, on } => {
            jf_ready(s)?;
            let uid = s.user_id.clone();
            let method = if on { "POST" } else { "DELETE" };
            let path = format!("/UserFavoriteItems/{item}");
            let first = jf_send(s, &|s| jf_req(s, method, &path).query("userId", &s.user_id).send_string(""));
            if first.is_err() {
                let old = format!("/Users/{uid}/FavoriteItems/{item}");
                jf_send(s, &|s| jf_req(s, method, &old).send_string(""))?;
            }
        }
        PlaylistOp::Create { name, items } => {
            let r = jf_send(s, &|s| {
                jf_req(s, "POST", "/Playlists").send_json(serde_json::json!({
                    "Name": name,
                    "Ids": items,
                    "UserId": s.user_id,
                    "MediaType": "Audio"
                }))
            })
            .and_then(|resp| resp.into_json::<Value>().map_err(|e| e.to_string()));
            match r {
                Ok(v) => {
                    let id = gstr(&v, "Id");
                    if id.is_empty() {
                        let _ = tx.send(PlaylistMsg::CreateFailed { name, err: "Jellyfin did not return a playlist id".to_string() });
                    } else {
                        created.insert(name.to_lowercase(), id.clone());
                        let _ = tx.send(PlaylistMsg::Created { server_id: s.id.clone(), name, id });
                    }
                }
                Err(err) => {
                    let _ = tx.send(PlaylistMsg::CreateFailed { name, err });
                }
            }
        }
        PlaylistOp::Add { key, items } => {
            let id = resolve_pl(&key, created)?;
            let ids = items.join(",");
            let path = format!("/Playlists/{id}/Items");
            jf_send(s, &|s| jf_req(s, "POST", &path).query("ids", &ids).query("userId", &s.user_id).send_string(""))?;
        }
        PlaylistOp::Remove { key, items } => {
            let id = resolve_pl(&key, created)?;
            let want: HashSet<String> = items.iter().map(|x| x.replace('-', "").to_lowercase()).collect();
            let entries: Vec<String> = jf_playlist_entries(s, &id)?
                .into_iter()
                .filter(|(item, entry)| !entry.is_empty() && want.contains(&item.replace('-', "").to_lowercase()))
                .map(|(_, entry)| entry)
                .collect();
            if !entries.is_empty() {
                let joined = entries.join(",");
                let path = format!("/Playlists/{id}/Items");
                jf_send(s, &|s| jf_req(s, "DELETE", &path).query("entryIds", &joined).call())?;
            }
        }
        PlaylistOp::Delete { key } => {
            let id = resolve_pl(&key, created)?;
            let path = format!("/Items/{id}");
            jf_send(s, &|s| jf_req(s, "DELETE", &path).call())?;
            created.remove(&key.name.to_lowercase());
        }
        PlaylistOp::Rename { key, new_name } => {
            let id = resolve_pl(&key, created)?;
            let path = format!("/Playlists/{id}");
            jf_send(s, &|s| jf_req(s, "POST", &path).send_json(serde_json::json!({ "Name": new_name })))?;
            created.remove(&key.name.to_lowercase());
            created.insert(new_name.to_lowercase(), id);
        }
    }
    Ok(())
}

// Tells the other Wulfify devices on this account to look at likes / playlists again, so a change shows
// up there at once instead of at their next check. Other apps (the Jellyfin web page, for example) are left alone.
fn ping_others(s: &mut Server, text: &str) {
    let me = DEVICE.get().map(|d| d.0.clone()).unwrap_or_default();
    let list: Value = match jf_send(s, &|s| jf_req(s, "GET", "/Sessions").query("ControllableByUserId", &s.user_id).call())
        .and_then(|r| r.into_json::<Value>().map_err(|e| e.to_string()))
    {
        Ok(v) => v,
        Err(_) => return,
    };
    for it in list.as_array().cloned().unwrap_or_default() {
        if gstr(&it, "Client") != "Wulfify" || gstr(&it, "DeviceId") == me { continue; }
        let id = gstr(&it, "Id");
        if id.is_empty() { continue; }
        let path = format!("/Sessions/{id}/Message");
        let _ = jf_send(s, &|s| {
            jf_req(s, "POST", &path).send_json(serde_json::json!({ "Header": "wulfify-sync", "Text": text, "TimeoutMs": 1 }))
        });
    }
}

// One background thread runs playlist changes in order, so a playlist that is created and then
// changed straight away is handled correctly.
pub fn spawn_playlist_worker(rx: Receiver<(Server, PlaylistOp)>, tx: Sender<PlaylistMsg>) {
    thread::spawn(move || {
        let mut created: HashMap<String, String> = HashMap::new();
        while let Ok((mut s, op)) = rx.recv() {
            if s.kind != Kind::Jellyfin {
                continue;
            }
            let kind = match &op {
                PlaylistOp::Refresh | PlaylistOp::RefreshFavs | PlaylistOp::PullOffsets | PlaylistOp::PullPlays { .. } | PlaylistOp::PullLyrics { .. } | PlaylistOp::PullCovers { .. } | PlaylistOp::PhoneStatus { .. } | PlaylistOp::PullPhone { .. } => None,
                PlaylistOp::PushOffset { .. } | PlaylistOp::PushPref { .. } | PlaylistOp::PushPlays { .. } | PlaylistOp::PushLyrics { .. } | PlaylistOp::PushCovers { .. } => Some("offsets"),
                PlaylistOp::Fav { .. } => Some("favs"),
                _ => Some("playlists"),
            };
            match run_playlist_op(&mut s, op, &mut created, &tx) {
                Ok(()) => {
                    if let Some(k) = kind { ping_others(&mut s, k); }
                }
                Err(e) => {
                    let _ = tx.send(PlaylistMsg::Failed(e));
                }
            }
        }
    });
}

// ---------- offline downloads ----------

// Offline copies are re-encoded by the server at a low bitrate to save disk space.
const DOWNLOAD_KBPS: u32 = 96;

pub enum DownloadMsg {
    Done { path: PathBuf, key: String, result: Result<u64, String> },
}

fn safe_name(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect()
}

// Identifier of a downloaded track: "<server folder>/<file stem>".
pub fn download_key(p: &Path) -> Option<String> {
    let (sid, item) = split(p)?;
    Some(format!("{}/{}", safe_name(&sid), safe_name(&item)))
}

pub fn download_file(p: &Path) -> Option<PathBuf> {
    let (sid, item) = split(p)?;
    Some(dir()?.join("downloads").join(safe_name(&sid)).join(format!("{}.dl", safe_name(&item))))
}

// Total size of the offline copies on disk.
pub fn downloads_size() -> u64 {
    let mut total = 0u64;
    let Some(root) = dir().map(|d| d.join("downloads")) else { return 0 };
    if let Ok(servers) = std::fs::read_dir(&root) {
        for sv in servers.flatten() {
            if let Ok(files) = std::fs::read_dir(sv.path()) {
                for f in files.flatten() {
                    if f.path().extension().and_then(|e| e.to_str()) == Some("dl") {
                        total += f.metadata().map(|m| m.len()).unwrap_or(0);
                    }
                }
            }
        }
    }
    total
}

pub fn list_downloads() -> HashSet<String> {
    let mut out = HashSet::new();
    let Some(root) = dir().map(|d| d.join("downloads")) else { return out };
    if let Ok(servers) = std::fs::read_dir(&root) {
        for sv in servers.flatten() {
            let sname = sv.file_name().to_string_lossy().to_string();
            if let Ok(files) = std::fs::read_dir(sv.path()) {
                for f in files.flatten() {
                    let fp = f.path();
                    if fp.extension().and_then(|e| e.to_str()) == Some("dl") {
                        if let Some(stem) = fp.file_stem().and_then(|x| x.to_str()) {
                            out.insert(format!("{sname}/{stem}"));
                        }
                    }
                }
            }
        }
    }
    out
}

pub fn delete_download(p: &Path) -> bool {
    download_file(p).map_or(false, |f| std::fs::remove_file(f).is_ok())
}

fn read_limited(resp: ureq::Response, max: u64) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    resp.into_reader().take(max).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

// Raised by "Stop downloading": queued jobs from before are dropped and running ones stop reading.
static DL_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn download_gen() -> u64 {
    DL_GEN.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn cancel_downloads() {
    DL_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

fn cancelled(gen: u64) -> bool {
    download_gen() != gen
}

// Like read_limited, but gives up as soon as the downloads are stopped.
fn read_dl(resp: ureq::Response, max: u64, gen: u64) -> Result<Vec<u8>, String> {
    let mut r = resp.into_reader().take(max);
    let mut buf = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        if cancelled(gen) { return Err("Cancelled".to_string()); }
        let n = r.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 { break; }
        buf.extend_from_slice(&chunk[..n]);
    }
    Ok(buf)
}

fn download_bytes(s: &Server, item: &str, gen: u64) -> Result<Vec<u8>, String> {
    match s.kind {
        Kind::Jellyfin => {
            let mut s2 = s.clone();
            let path = format!("/Audio/{item}/stream");
            let rate = (DOWNLOAD_KBPS * 1000).to_string();
            // Smallest option first: Ogg Vorbis re-encoded by the server.
            if let Ok(r) = jf_send(&mut s2, &|s| {
                jf_get(s, &path)
                    .query("container", "ogg")
                    .query("audioCodec", "vorbis")
                    .query("audioBitRate", &rate)
                    .query("maxAudioChannels", "2")
                    .query("static", "false")
                    .call()
            }) {
                if let Ok(b) = read_dl(r, 300_000_000, gen) {
                    if b.len() > 8192 && b.starts_with(b"OggS") {
                        return Ok(b);
                    }
                }
            }
            if cancelled(gen) { return Err("Cancelled".to_string()); }
            // Otherwise the original file.
            let r = jf_send(&mut s2, &|s| jf_get(s, &path).query("static", "true").call())?;
            read_dl(r, 600_000_000, gen)
        }
        Kind::Subsonic => {
            let rate = DOWNLOAD_KBPS.to_string();
            if let Ok(r) = sub_req(s, "stream").query("id", item).query("format", "mp3").query("maxBitRate", &rate).call() {
                if let Ok(b) = read_dl(r, 300_000_000, gen) {
                    if b.len() > 8192 && !matches!(b[0], b'<' | b'{') {
                        return Ok(b);
                    }
                }
            }
            if cancelled(gen) { return Err("Cancelled".to_string()); }
            let r = sub_req(s, "stream").query("id", item).call().map_err(|e| format!("Download failed: {e}"))?;
            read_dl(r, 600_000_000, gen)
        }
    }
}

fn download_one(s: &Server, p: &Path, gen: u64) -> Result<u64, String> {
    let (_, item) = split(p).ok_or("Bad remote path")?;
    let dest = download_file(p).ok_or("No data folder")?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let bytes = download_bytes(s, &item, gen)?;
    if bytes.is_empty() {
        return Err("The server sent an empty file".to_string());
    }
    let tmp = dest.with_extension("part");
    std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
    Ok(bytes.len() as u64)
}

// A few background threads work through the download queue.
pub fn spawn_download_workers(rx: Receiver<(Server, PathBuf, u64)>, tx: Sender<DownloadMsg>, threads: usize) {
    let rx = Arc::new(Mutex::new(rx));
    for _ in 0..threads {
        let rx = rx.clone();
        let tx = tx.clone();
        thread::spawn(move || loop {
            let job = rx.lock().ok().and_then(|g| g.recv().ok());
            let Some((s, p, gen)) = job else { return };
            // Queued before "Stop downloading": skip it.
            if cancelled(gen) { continue; }
            let key = download_key(&p).unwrap_or_default();
            let result = download_one(&s, &p, gen);
            if result.is_err() && cancelled(gen) { continue; }
            let _ = tx.send(DownloadMsg::Done { path: p, key, result });
        });
    }
}

// ---------- artist images (Jellyfin) ----------

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct ArtistImg {
    // Path of the downloaded picture; empty when the server has none.
    pub file: String,
    // When the server was last asked (seconds since 1970).
    pub tried: i64,
}

pub enum ArtistMsg {
    Image { key: String, img: ArtistImg },
    Info(String),
    Done,
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn artist_dir() -> Option<PathBuf> {
    Some(dir()?.join("artists"))
}

pub fn load_artist_images() -> HashMap<String, ArtistImg> {
    dir()
        .and_then(|d| std::fs::read(d.join("artist_images.json")).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_artist_images(m: &HashMap<String, ArtistImg>) {
    if let Some(d) = dir() {
        let _ = std::fs::create_dir_all(&d);
        // Failed lookups are not stored, so they are retried the next time the app starts.
        let keep: HashMap<&String, &ArtistImg> = m.iter().filter(|(_, v)| !v.file.is_empty()).collect();
        if let Ok(j) = serde_json::to_vec(&keep) {
            let _ = std::fs::write(d.join("artist_images.json"), j);
        }
    }
}

fn url_enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{:02X}", b));
        }
    }
    o
}

// (item id, primary image tag) of a Jellyfin item, when it has a picture.
fn item_image(v: &Value) -> Option<(String, String)> {
    let id = gstr(v, "Id");
    let tag = v.pointer("/ImageTags/Primary").and_then(|x| x.as_str()).unwrap_or("").to_string();
    if id.is_empty() || tag.is_empty() { None } else { Some((id, tag)) }
}

// Name used to compare artists: lowercase letters and digits only, with look-alike symbols folded
// (so "P!nk" and "P1nk" match, and punctuation or spacing differences are ignored).
fn norm_name(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            '\u{e0}'..='\u{e5}' => 'a', '\u{e8}'..='\u{eb}' => 'e', '\u{ec}'..='\u{ef}' => 'i',
            '\u{f2}'..='\u{f6}' => 'o', '\u{f9}'..='\u{fc}' => 'u', '\u{f1}' => 'n', '\u{e7}' => 'c',
            '!' | '1' | '|' => 'i', '$' => 's', '0' => 'o', '@' => 'a', c => c })
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn ext_get(url: &str) -> Option<ureq::Response> {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(15))
        .build()
        .get(url)
        .set("User-Agent", "Wulfify/0.3")
        .call()
        .ok()
}

fn ext_download(url: &str) -> Option<Vec<u8>> {
    if !url.starts_with("http") { return None; }
    let b = read_limited(ext_get(url)?, 10_000_000).ok()?;
    if b.len() > 1000 { Some(b) } else { None }
}

// Public artist pictures for artists the Jellyfin server has no picture for.
fn external_artist_image(name: &str) -> Option<Vec<u8>> {
    let want = norm_name(name);
    // Deezer: no key needed.
    if let Some(v) = ext_get(&format!("https://api.deezer.com/search/artist?q={}&limit=8", url_enc(name))).and_then(|r| r.into_json::<Value>().ok()) {
        if let Some(arr) = v.get("data").and_then(|x| x.as_array()) {
            let pick = arr.iter().find(|it| norm_name(&gstr(it, "name")) == want);
            if let Some(it) = pick {
                for k in ["picture_xl", "picture_big", "picture_medium"] {
                    let u = gstr(it, k);
                    // Deezer serves a grey placeholder for artists without a picture; its url has no artist id folder.
                    if u.contains("/artist/") && !u.contains("/artist//") {
                        if let Some(b) = ext_download(&u) { return Some(b); }
                    }
                }
            }
        }
    }
    // TheAudioDB: free public test key.
    if let Some(v) = ext_get(&format!("https://www.theaudiodb.com/api/v1/json/2/search.php?s={}", url_enc(name))).and_then(|r| r.into_json::<Value>().ok()) {
        if let Some(arr) = v.get("artists").and_then(|x| x.as_array()) {
            if let Some(it) = arr.iter().find(|it| norm_name(&gstr(it, "strArtist")) == want).or_else(|| arr.first().filter(|it| norm_name(&gstr(it, "strArtist")) == want)) {
                for k in ["strArtistThumb", "strArtistFanart"] {
                    if let Some(b) = ext_download(&gstr(it, k)) { return Some(b); }
                }
            }
        }
    }
    None
}

fn artist_image_bytes(s: &mut Server, id: &str, tag: &str) -> Option<Vec<u8>> {
    let path = format!("/Items/{id}/Images/Primary");
    let r = jf_send(s, &|s| {
        jf_get(s, &path).query("maxWidth", "400").query("quality", "90").query("tag", tag).call()
    })
    .ok()?;
    let b = read_limited(r, 20_000_000).ok()?;
    if b.len() > 200 { Some(b) } else { None }
}

// Looks up each artist on the Jellyfin server and downloads its picture. `names` holds
// (lowercase key, display name) pairs.
pub fn spawn_artist_fetch(mut s: Server, names: Vec<(String, String)>, tx: Sender<ArtistMsg>) {
    thread::spawn(move || {
        let now = unix_now();
        // Every artist the server already knows, with its picture.
        let mut known: HashMap<String, (String, String)> = HashMap::new();
        let mut known_norm: HashMap<String, (String, String)> = HashMap::new();
        let mut start = 0usize;
        loop {
            let page = jf_send(&mut s, &|s| {
                jf_req(s, "GET", "/Artists")
                    .query("userId", &s.user_id)
                    .query("StartIndex", &start.to_string())
                    .query("Limit", "500")
                    .query("EnableImages", "true")
                    .query("ImageTypeLimit", "1")
                    .call()
            })
            .ok()
            .and_then(|r| r.into_json::<Value>().ok());
            let Some(page) = page else { break };
            let arr = page.get("Items").and_then(|x| x.as_array()).cloned().unwrap_or_default();
            let n = arr.len();
            for it in &arr {
                if let Some(f) = item_image(it) {
                    known_norm.insert(norm_name(&gstr(it, "Name")), f.clone());
                    known.insert(gstr(it, "Name").to_lowercase(), f);
                }
            }
            let total = page.get("TotalRecordCount").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
            start += n;
            if n == 0 || start >= total { break; }
        }
        let total_asked = names.len();
        let _ = tx.send(ArtistMsg::Info(format!("Server has {} artist picture(s); looking up {} artist(s)", known.len(), names.len())));
        let mut found_n = 0usize;
        let mut ext_n = 0usize;
        for (key, name) in names {
            let mut hit = known.get(&key).cloned().or_else(|| known_norm.get(&norm_name(&name)).cloned());
            if hit.is_none() {
                // Not in the list: search the server for the name and accept a close match.
                let want = norm_name(&name);
                let found = jf_send(&mut s, &|s| jf_req(s, "GET", "/Artists").query("userId", &s.user_id).query("SearchTerm", &name).query("Limit", "30").query("EnableImages", "true").query("ImageTypeLimit", "1").call())
                    .ok()
                    .and_then(|r| r.into_json::<Value>().ok());
                if let Some(v) = found {
                    if let Some(arr) = v.get("Items").and_then(|x| x.as_array()) {
                        hit = arr.iter().filter(|it| norm_name(&gstr(it, "Name")) == want).find_map(item_image);
                    }
                }
            }
            if hit.is_none() {
                // Last try: ask for the artist directly by name.
                let path = format!("/Artists/{}", url_enc(&name));
                if let Ok(r) = jf_send(&mut s, &|s| jf_req(s, "GET", &path).query("userId", &s.user_id).call()) {
                    if let Ok(v) = r.into_json::<Value>() {
                        hit = item_image(&v);
                    }
                }
            }
            let mut file = String::new();
            let mut bytes: Option<Vec<u8>> = hit.and_then(|(id, tag)| artist_image_bytes(&mut s, &id, &tag));
            if bytes.is_none() {
                // The server has no picture: try public sources (Deezer, then TheAudioDB).
                bytes = external_artist_image(&name);
                if bytes.is_some() { ext_n += 1; }
            }
            if let Some(bytes) = bytes {
                if let Some(d) = artist_dir() {
                    let _ = std::fs::create_dir_all(&d);
                    let f = d.join(format!("{:x}.img", md5::compute(key.as_bytes())));
                    if std::fs::write(&f, &bytes).is_ok() {
                        file = f.to_string_lossy().to_string();
                    }
                }
            }
            if !file.is_empty() { found_n += 1; }
            let _ = tx.send(ArtistMsg::Image { key, img: ArtistImg { file, tried: now } });
        }
        let _ = tx.send(ArtistMsg::Info(format!("Artist pictures: found {found_n} ({ext_n} from Deezer/TheAudioDB), {} not found", total_asked - found_n)));
        let _ = tx.send(ArtistMsg::Done);
    });
}
