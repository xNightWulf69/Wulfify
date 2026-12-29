// YouTube search and download.
//
// yt-dlp does the searching and downloading (it is kept up to date far better than any built-in
// YouTube code could be). ffmpeg copies the 128 kbps AAC audio into a clean .m4a without
// re-encoding and drops every bit of YouTube metadata; lofty then writes only what you typed in the
// Save box (title, artist, album, album artist, year, track number) plus the cover.
//
// The helper programs live in the app data folder under "tools" and are only downloaded when you
// press the button in Settings > App (or on the YouTube page):
//   yt-dlp.exe  - search and download
//   qjs.exe     - small JavaScript runtime yt-dlp needs for YouTube (QuickJS-NG, about 2 MB)
//   ffmpeg.exe  - only downloaded when ffmpeg is not already on your PATH
//
// Files are saved as  <music folder>\<Album>\<Title>.m4a  and an existing file with the same name is
// replaced (the new file is written next to it first and then swapped in, so nothing old is kept).

use crate::{cards, glass_shape, sidebar_row, winsys, WulfifyApp};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

#[path = "phone.rs"]
mod phone;
#[path = "spotify.rs"]
mod spotify;

const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
// The unpacked ("onedir") Windows build. The single yt-dlp.exe has to unpack a whole Python runtime to a
// temporary folder every time it starts, which adds a second or more to every search and every info
// lookup; the unpacked build starts straight away.
const YTDLP_DIR_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_win.zip";
const QJS_URL: &str = "https://github.com/quickjs-ng/quickjs/releases/latest/download/qjs-windows-x86_64.exe";
// Search results per search: enough to find the right song, few enough to load quickly.
const RESULTS: usize = 15;
const FFMPEG_URL: &str = "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip";

// ---------------------------------------------------------------------------------------------
// Data passed between the UI and the worker threads

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct YtResult {
    pub id: String,
    pub title: String,
    pub channel: String,
    // Known for songs from YouTube Music, else empty.
    pub album: String,
    pub duration: f64,
    // Marked as explicit on YouTube Music.
    #[serde(default)]
    pub explicit: bool,
    // Found on the Songs tab (square cover art) rather than Videos (16:9).
    pub music: bool,
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum CoverChoice { Thumbnail, Folder(PathBuf), File(PathBuf) }

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Meta {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub year: String,
    pub track: String,
    pub cover: CoverChoice,
    pub sponsorblock: bool,
}

struct Job {
    id: u64,
    video_id: String,
    meta: Meta,
    root: PathBuf,
    // From a playlist import: kept in the waiting folder instead of going into the library.
    waiting: bool,
    // Picked on the phone (phone.rs): nobody is at the PC, so it has to work itself out.
    phone: bool,
    // For an import: the song that is wanted, and other results that are the same song.
    want: Option<crate::spotlink::Want>,
    others: Vec<String>,
    // See yt_login in main.rs.
    login: String,
}

#[derive(Default, Clone)]
pub struct Info { title: String, artist: String, album: String, year: String }

pub enum YtMsg {
    InstallProgress(String),
    InstallDone(Result<String, String>),
    Search(u64, Result<Vec<YtResult>, String>),
    // Song details for a video id (asked for by the Save box, or fetched early while hovering a result).
    Info(String, Info),
    Thumb(String, Option<egui::ColorImage>),
    Progress(u64, f32, &'static str),
    Done(u64, PathBuf, Option<PathBuf>),
    Failed(u64, String),
    // Playlist import (spotify.rs): the songs of a playlist, YouTube results for one of them, a download
    // that arrived in the waiting folder, and a song read from that folder.
    SpotList(Result<spotify::Compared, String>),
    SpotHits(u64, usize, Result<Vec<YtResult>, String>),
    Waiting(u64, PathBuf),
    WaitSong(spotify::WaitSong),
    // The waiting folder was read (true), or one new song in it (false). The cover of a waiting song.
    WaitRead(bool),
    WaitCover(PathBuf, Option<egui::ColorImage>),
    // An import from before Wulfify was closed.
    SpotResume(spotify::Resumed),
    // A waiting song was moved into the music folder (or not): its old path, title, new file and new cover.
    WaitSaved(PathBuf, String, Result<(PathBuf, Option<PathBuf>), String>),
}

pub struct JobView {
    id: u64,
    title: String,
    pct: f32,
    stage: &'static str,
}

pub struct Dialog {
    result: YtResult,
    meta: Meta,
    // What was filled in automatically, so later info only replaces fields you have not edited.
    auto: [String; 4],
    info_seq: u64,
    loading_info: bool,
    folder_for: String,
    folder_cover: Option<PathBuf>,
    cover_picked: bool,
}

pub struct YtState {
    tx: Sender<YtMsg>,
    rx: Receiver<YtMsg>,
    job_tx: Sender<Job>,
    thumb_tx: Sender<(u64, String)>,
    // Bumped when the page is left, so queued thumbnail requests from before are skipped.
    thumb_gen: std::sync::Arc<std::sync::atomic::AtomicU64>,
    ctx: egui::Context,
    query: String,
    music: bool,
    searching: bool,
    seq: u64,
    results: Vec<YtResult>,
    error: String,
    thumbs: HashMap<String, egui::TextureHandle>,
    thumb_req: HashSet<String>,
    jobs: Vec<JobView>,
    next_id: u64,
    dialog: Option<Dialog>,
    installing: bool,
    install_msg: String,
    tools_ok: bool,
    focus: bool,
    // Song details already fetched, and the ones being fetched, by video id.
    info_cache: HashMap<String, Info>,
    info_busy: HashSet<String>,
    // The result under the mouse and since when (details are fetched early after a short hover).
    hover: Option<(String, Instant)>,
    // Downloads that were taken back before they started.
    cancelled: std::sync::Arc<std::sync::Mutex<HashSet<u64>>>,
    phone: phone::Phone,
    // The switch to the faster yt-dlp was started this session (it happens once, by itself).
    upgrade_tried: bool,
    spot: spotify::Spot,
}

impl YtState {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, rx) = mpsc::channel();
        let (job_tx, job_rx) = mpsc::channel::<Job>();
        let (thumb_tx, thumb_rx) = mpsc::channel::<(u64, String)>();
        let thumb_gen = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1));
        // Two downloads at a time.
        let job_rx = std::sync::Arc::new(std::sync::Mutex::new(job_rx));
        let cancelled: std::sync::Arc<std::sync::Mutex<HashSet<u64>>> = Default::default();
        for _ in 0..2 {
            let (job_rx, tx, ctx, cancelled) = (job_rx.clone(), tx.clone(), ctx.clone(), cancelled.clone());
            std::thread::spawn(move || download_worker(job_rx, tx, ctx, cancelled));
        }
        {
            let tx = tx.clone();
            let ctx = ctx.clone();
            let gen = thumb_gen.clone();
            std::thread::spawn(move || thumb_worker(thumb_rx, tx, ctx, gen));
        }
        Self {
            cancelled, phone: Default::default(),
            tx, rx, job_tx, thumb_tx, thumb_gen, ctx,
            query: String::new(), music: true, searching: false, seq: 0, results: Vec::new(), error: String::new(),
            thumbs: HashMap::new(), thumb_req: HashSet::new(), jobs: Vec::new(),
            // Counts on from the clock, so files left by an earlier run are never taken for a new download's.
            next_id: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_millis() as u64), dialog: None,
            installing: false, install_msg: String::new(), tools_ok: tools_ready(), focus: true,
            info_cache: HashMap::new(), info_busy: HashSet::new(), hover: None, upgrade_tried: false, spot: spotify::Spot::default(),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Helper programs

fn data_dir() -> PathBuf {
    directories::ProjectDirs::from("com", "Wulfify", "Wulfify").map(|p| p.data_dir().to_path_buf()).unwrap_or_else(std::env::temp_dir)
}
fn tools_dir() -> PathBuf { data_dir().join("tools") }
fn tmp_dir() -> PathBuf { data_dir().join("yt_tmp") }
fn ytdlp_onefile() -> PathBuf { tools_dir().join("yt-dlp.exe") }
fn ytdlp_onedir() -> PathBuf { tools_dir().join("yt-dlp").join("yt-dlp.exe") }
// The fast unpacked build when it is there, else the single-file one.
fn ytdlp_path() -> PathBuf { let d = ytdlp_onedir(); if d.is_file() { d } else { ytdlp_onefile() } }
// Only the slow single-file build is installed (set up before the unpacked build was used).
pub(crate) fn ytdlp_needs_upgrade() -> bool { !ytdlp_onedir().is_file() && ytdlp_onefile().is_file() }
fn qjs_path() -> PathBuf { tools_dir().join("qjs.exe") }

fn ffmpeg_on_path() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join("ffmpeg.exe")).find(|p| p.is_file())
}

fn ffmpeg_path() -> Option<PathBuf> {
    let own = tools_dir().join("ffmpeg.exe");
    if own.is_file() { Some(own) } else { ffmpeg_on_path() }
}

fn tools_ready() -> bool { ytdlp_path().is_file() && ffmpeg_path().is_some() }

fn ytdlp_cmd() -> Command {
    let mut c = Command::new(ytdlp_path());
    winsys::no_console(&mut c);
    c.arg("--ignore-config").arg("--no-warnings");
    if qjs_path().is_file() { c.arg("--js-runtimes").arg(format!("quickjs:{}", qjs_path().display())); }
    if let Some(ff) = ffmpeg_path() { c.arg("--ffmpeg-location").arg(ff); }
    c.stdin(Stdio::null());
    c
}

// Runs a command and returns stdout, or the last lines of stderr as the error.
fn run_capture(mut c: Command) -> Result<String, String> {
    let out = c.stdout(Stdio::piped()).stderr(Stdio::piped()).output().map_err(|e| format!("Could not start helper: {e}"))?;
    if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).to_string()) }
    else { Err(last_lines(&String::from_utf8_lossy(&out.stderr))) }
}

fn last_lines(s: &str) -> String {
    let lines: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
    let n = lines.len();
    let t = lines[n.saturating_sub(3)..].join("\n");
    if t.is_empty() { "Unknown error".into() } else { t }
}

fn fetch_to(url: &str, dest: &Path, label: &str, tx: &Sender<YtMsg>, ctx: &egui::Context) -> Result<(), String> {
    let resp = ureq::get(url).call().map_err(|e| format!("{label}: {e}"))?;
    let total: Option<u64> = resp.header("Content-Length").and_then(|v| v.parse().ok());
    let mut r = resp.into_reader();
    let part = dest.with_extension("part");
    let mut f = std::fs::File::create(&part).map_err(|e| format!("{label}: {e}"))?;
    let mut buf = vec![0u8; 64 * 1024];
    let (mut done, mut last) = (0u64, Instant::now());
    loop {
        let n = r.read(&mut buf).map_err(|e| format!("{label}: {e}"))?;
        if n == 0 { break; }
        f.write_all(&buf[..n]).map_err(|e| format!("{label}: {e}"))?;
        done += n as u64;
        if last.elapsed() > Duration::from_millis(250) {
            last = Instant::now();
            let msg = match total { Some(t) if t > 0 => format!("Downloading {label}... {}%", done * 100 / t), _ => format!("Downloading {label}... {} MB", done / 1_048_576) };
            let _ = tx.send(YtMsg::InstallProgress(msg));
            ctx.request_repaint();
        }
    }
    drop(f);
    std::fs::rename(&part, dest).map_err(|e| format!("{label}: {e}"))?;
    Ok(())
}

fn install_tools(tx: Sender<YtMsg>, ctx: egui::Context) {
    let res = (|| -> Result<String, String> {
        let dir = tools_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut notes: Vec<String> = Vec::new();
        // The unpacked build cannot update itself, so installing and updating both fetch the latest one.
        match install_ytdlp_onedir(&dir, &tx, &ctx) {
            Ok(()) => {
                notes.push("yt-dlp installed (fast-start version)".into());
                let _ = std::fs::remove_file(ytdlp_onefile());
            }
            Err(e) => {
                // Fall back to the single-file build.
                if ytdlp_onefile().is_file() {
                    let mut c = Command::new(ytdlp_onefile());
                    winsys::no_console(&mut c);
                    c.arg("-U");
                    match run_capture(c) { Ok(_) => notes.push(format!("yt-dlp is up to date (fast-start version failed: {e})")), Err(e2) => notes.push(format!("yt-dlp update failed: {e2}")) }
                } else {
                    fetch_to(YTDLP_URL, &ytdlp_onefile(), "yt-dlp", &tx, &ctx)?;
                    notes.push(format!("yt-dlp installed (fast-start version failed: {e})"));
                }
            }
        }
        if !qjs_path().is_file() {
            match fetch_to(QJS_URL, &qjs_path(), "QuickJS", &tx, &ctx) {
                Ok(()) => notes.push("QuickJS installed".into()),
                Err(e) => notes.push(format!("QuickJS could not be downloaded ({e}); if downloads fail, install Deno")),
            }
        }
        if ffmpeg_path().is_none() {
            let zip = dir.join("ffmpeg.zip");
            fetch_to(FFMPEG_URL, &zip, "ffmpeg", &tx, &ctx)?;
            let _ = tx.send(YtMsg::InstallProgress("Unpacking ffmpeg...".into()));
            ctx.request_repaint();
            let x = dir.join("ffmpeg_unpack");
            let _ = std::fs::remove_dir_all(&x);
            std::fs::create_dir_all(&x).map_err(|e| e.to_string())?;
            // tar.exe ships with Windows 10 and 11 and can read zip files.
            let mut c = Command::new("tar");
            winsys::no_console(&mut c);
            c.arg("-xf").arg(&zip).arg("-C").arg(&x);
            let unpacked = run_capture(c);
            let found = walkdir::WalkDir::new(&x).into_iter().filter_map(Result::ok)
                .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case("ffmpeg.exe")).map(|e| e.path().to_path_buf());
            let moved = found.map(|f| std::fs::rename(&f, dir.join("ffmpeg.exe")).is_ok()).unwrap_or(false);
            let _ = std::fs::remove_dir_all(&x);
            let _ = std::fs::remove_file(&zip);
            if !moved { return Err(format!("Could not unpack ffmpeg{}", unpacked.err().map(|e| format!(": {e}")).unwrap_or_default())); }
            notes.push("ffmpeg installed".into());
        }
        Ok(notes.join(", "))
    })();
    let _ = tx.send(YtMsg::InstallDone(res));
    ctx.request_repaint();
}

// Downloads the unpacked yt-dlp build and puts it in tools\yt-dlp (replacing an older one).
fn install_ytdlp_onedir(dir: &Path, tx: &Sender<YtMsg>, ctx: &egui::Context) -> Result<(), String> {
    let zip = dir.join("yt-dlp_win.zip");
    fetch_to(YTDLP_DIR_URL, &zip, "yt-dlp", tx, ctx)?;
    let _ = tx.send(YtMsg::InstallProgress("Unpacking yt-dlp...".into()));
    ctx.request_repaint();
    let x = dir.join("yt-dlp_unpack");
    let _ = std::fs::remove_dir_all(&x);
    std::fs::create_dir_all(&x).map_err(|e| e.to_string())?;
    let mut c = Command::new("tar");
    winsys::no_console(&mut c);
    c.arg("-xf").arg(&zip).arg("-C").arg(&x);
    let unpacked = run_capture(c);
    let _ = std::fs::remove_file(&zip);
    // The folder that holds yt-dlp.exe (and its _internal folder) wherever it is inside the zip.
    let home = walkdir::WalkDir::new(&x).into_iter().filter_map(Result::ok)
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case("yt-dlp.exe"))
        .and_then(|e| e.path().parent().map(|p| p.to_path_buf()));
    let Some(home) = home else {
        let _ = std::fs::remove_dir_all(&x);
        return Err(format!("could not unpack it{}", unpacked.err().map(|e| format!(": {e}")).unwrap_or_default()));
    };
    let target = dir.join("yt-dlp");
    let _ = std::fs::remove_dir_all(&target);
    let moved = std::fs::rename(&home, &target);
    let _ = std::fs::remove_dir_all(&x);
    moved.map_err(|e| e.to_string())?;
    if !ytdlp_onedir().is_file() { return Err("yt-dlp.exe missing after unpacking".into()); }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Search, info and thumbnails

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn json_str(v: &serde_json::Value, keys: &[&str]) -> String {
    for k in keys {
        match v.get(*k) {
            Some(serde_json::Value::String(s)) if !s.trim().is_empty() => return s.trim().to_string(),
            Some(serde_json::Value::Array(a)) if !a.is_empty() => {
                let parts: Vec<String> = a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect();
                if !parts.is_empty() { return parts.join(", "); }
            }
            Some(serde_json::Value::Number(n)) => return n.to_string(),
            _ => {}
        }
    }
    String::new()
}

fn search(query: String, music: bool) -> Result<Vec<YtResult>, String> {
    // Songs: asked from YouTube Music directly, because yt-dlp's list leaves out the artist and length. If
    // that ever stops working, yt-dlp still finds them.
    if music {
        if let Ok(hits) = crate::spotlink::music_search(&query) {
            return Ok(hits.into_iter().take(RESULTS).map(|h| YtResult { id: h.id, title: h.title, channel: h.artist, album: h.album, duration: h.dur, explicit: h.explicit, music: true }).collect());
        }
    }
    let target = if music { format!("https://music.youtube.com/search?q={}#songs", url_encode(&query)) } else { format!("ytsearch{RESULTS}:{query}") };
    let mut c = ytdlp_cmd();
    c.arg("--flat-playlist").arg("-J").arg("--playlist-end").arg(RESULTS.to_string()).arg(target);
    let out = run_capture(c)?;
    let v: serde_json::Value = serde_json::from_str(&out).map_err(|e| format!("Unexpected answer from yt-dlp: {e}"))?;
    let mut res = Vec::new();
    if let Some(entries) = v.get("entries").and_then(|e| e.as_array()) {
        for e in entries {
            let id = json_str(e, &["id"]);
            if id.len() != 11 { continue; }
            let title = json_str(e, &["title", "track"]);
            if title.is_empty() { continue; }
            let channel = json_str(e, &["artists", "artist", "channel", "uploader"]);
            let duration = e.get("duration").and_then(|d| d.as_f64()).unwrap_or(0.0);
            res.push(YtResult { id, title, channel, album: String::new(), duration, explicit: false, music });
        }
    }
    if res.is_empty() { return Err("No results.".into()); }
    Ok(res)
}

fn fetch_info(id: &str) -> Info {
    let mut c = ytdlp_cmd();
    // Only the song details are needed, not the audio links: skipping YouTube's player script (and the
    // JavaScript work to unscramble the links) saves most of the time. Without links yt-dlp would stop
    // with "no formats", so that is allowed.
    c.arg("-J").arg("--skip-download").arg("--no-playlist").arg("--ignore-no-formats-error")
        .arg("--extractor-args").arg("youtube:player_skip=js")
        .arg(format!("https://www.youtube.com/watch?v={id}"));
    let Ok(out) = run_capture(c) else { return Info::default(); };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&out) else { return Info::default(); };
    let mut year = json_str(&v, &["release_year"]);
    if year.is_empty() { year = json_str(&v, &["release_date"]).chars().take(4).collect(); }
    Info { title: json_str(&v, &["track"]), artist: json_str(&v, &["artists", "artist"]), album: json_str(&v, &["album"]), year }
}

fn get_image(url: &str) -> Option<image::DynamicImage> {
    let resp = ureq::get(url).call().ok()?;
    let mut bytes = Vec::new();
    resp.into_reader().take(8 * 1024 * 1024).read_to_end(&mut bytes).ok()?;
    image::load_from_memory(&bytes).ok()
}

fn thumb_worker(rx: Receiver<(u64, String)>, tx: Sender<YtMsg>, ctx: egui::Context, gen: std::sync::Arc<std::sync::atomic::AtomicU64>) {
    while let Ok((g, id)) = rx.recv() {
        if g != gen.load(std::sync::atomic::Ordering::SeqCst) { continue; }
        let img = get_image(&format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg")).map(|i| {
            let rgba = i.thumbnail(240, 135).to_rgba8();
            egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw())
        });
        if tx.send(YtMsg::Thumb(id, img)).is_err() { break; }
        ctx.request_repaint();
    }
}

// ---------------------------------------------------------------------------------------------
// Download pipeline

pub fn sanitize(name: &str) -> String {
    let mut s: String = name.chars().map(|c| match c {
        '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
        c if (c as u32) < 32 => '_',
        c => c,
    }).collect();
    while s.ends_with('.') || s.ends_with(' ') { s.pop(); }
    let s2 = s.trim().to_string();
    let mut s = if s2.chars().count() > 150 { s2.chars().take(150).collect() } else { s2 };
    let upper = s.to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"];
    if reserved.contains(&upper.as_str()) { s.push('_'); }
    if s.is_empty() { s = "Untitled".into(); }
    s
}

pub fn dest_path(root: &Path, meta: &Meta) -> PathBuf {
    root.join(sanitize(&meta.album)).join(format!("{}.m4a", sanitize(&meta.title)))
}

fn square_crop(img: image::DynamicImage) -> image::DynamicImage {
    let (w, h) = (img.width(), img.height());
    let s = w.min(h);
    img.crop_imm((w - s) / 2, (h - s) / 2, s, s)
}

fn load_cover(choice: &CoverChoice, video_id: &str) -> Option<image::DynamicImage> {
    let img = match choice {
        CoverChoice::Thumbnail => {
            let i = get_image(&format!("https://i.ytimg.com/vi/{video_id}/maxresdefault.jpg"))
                .or_else(|| get_image(&format!("https://i.ytimg.com/vi/{video_id}/mqdefault.jpg")))?;
            square_crop(i)
        }
        CoverChoice::File(p) | CoverChoice::Folder(p) => image::open(p).ok()?,
    };
    Some(if img.width() > 1200 || img.height() > 1200 { img.resize(1200, 1200, image::imageops::FilterType::Lanczos3) } else { img })
}

fn jpeg_bytes(img: &image::DynamicImage) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 90);
    image::DynamicImage::ImageRgb8(img.to_rgb8()).write_with_encoder(enc).ok()?;
    Some(buf)
}

fn write_tags(path: &Path, m: &Meta, cover: Option<Vec<u8>>) -> Result<(), String> {
    use lofty::config::WriteOptions;
    use lofty::picture::{MimeType, Picture, PictureType};
    use lofty::tag::{Accessor, ItemKey, Tag, TagExt, TagType};
    let mut tag = Tag::new(TagType::Mp4Ilst);
    tag.set_title(m.title.trim().to_string());
    if !m.artist.trim().is_empty() { tag.set_artist(m.artist.trim().to_string()); }
    tag.set_album(m.album.trim().to_string());
    if !m.album_artist.trim().is_empty() { tag.insert_text(ItemKey::AlbumArtist, m.album_artist.trim().to_string()); }
    if let Ok(y) = m.year.trim().parse::<u32>() { tag.set_year(y); }
    if let Ok(n) = m.track.trim().parse::<u32>() { if n > 0 { tag.set_track(n); } }
    if let Some(b) = cover { tag.push_picture(Picture::new_unchecked(PictureType::CoverFront, Some(MimeType::Jpeg), None, b)); }
    tag.save_to_path(path, WriteOptions::default()).map_err(|e| format!("Could not write the tags: {e}"))
}

fn clear_tmp(id: u64) {
    if let Ok(rd) = std::fs::read_dir(tmp_dir()) {
        let pre = format!("{id}.");
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(&pre) { let _ = std::fs::remove_file(e.path()); }
        }
    }
}

const NO_NET: &str = "No internet";

fn online() -> bool {
    use std::net::{TcpStream, ToSocketAddrs};
    ("www.youtube.com", 443).to_socket_addrs().map_or(false, |mut a| a.any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(4)).is_ok()))
}

// YouTube won't give this upload to anyone who isn't signed in, or at all.
fn wants_age(e: &str) -> bool { e.contains("confirm your age") || e.contains("inappropriate for some users") }

// Why the download still failed with your sign-in.
fn why_no_login(e: &str) -> &'static str {
    let l = e.to_lowercase();
    if l.contains("could not copy") || l.contains("database is locked") || l.contains("permission denied") { "Your browser has its sign-in locked while it is open. Close it completely and try again, or use Firefox." }
    else if l.contains("decrypt") || l.contains("dpapi") { "This browser doesn't let other programs read its sign-in. Use Firefox or a cookies file (Settings > YouTube)." }
    else if l.contains("could not find") || l.contains("no such file") || l.contains("cookies") && l.contains("netscape") { "No YouTube sign-in was found there. Check Settings > YouTube > Age-restricted songs." }
    else if wants_age(e) { "YouTube still wants an age check. Is that browser signed in to YouTube, and is the account's age confirmed?" }
    else { "The download failed with your YouTube sign-in. Try again later, or press Other to pick another upload." }
}

fn locked(e: &str) -> bool {
    ["confirm your age", "inappropriate for some users", "Video unavailable", "Private video", "not available", "has been removed"].iter().any(|w| e.contains(w))
}

// yt-dlp's errors are written for its own command line.
fn plain_error(e: &str) -> String {
    if e.contains("confirm your age") || e.contains("inappropriate for some users") { return "YouTube wants an age check for this one, and no other upload was found. Press Other to pick one yourself.".into(); }
    if e.contains("not a bot") { return "YouTube is blocking downloads for now because there were a lot of them. Try again in an hour or so.".into(); }
    if locked(e) { return "This upload is not available, and no other one was found. Press Other to pick one yourself.".into(); }
    e.to_string()
}

// The same song elsewhere on YouTube, best first.
fn other_uploads(job: &Job) -> Vec<String> {
    let Some(w) = &job.want else { return Vec::new() };
    let mut out = job.others.clone();
    let mut res = search(format!("{} {}", w.artist.replace(',', " "), w.title), false).unwrap_or_default();
    res.retain(|r| crate::spotlink::same_sound(w, &r.title, &r.channel, r.duration));
    let off = |r: &YtResult| if w.dur > 0.0 && r.duration > 0.0 { (w.dur - r.duration).abs() } else { 5.0 };
    res.sort_by(|a, b| off(a).total_cmp(&off(b)));
    for r in res { if r.id != job.video_id && !out.contains(&r.id) { out.push(r.id); } }
    out.truncate(5);
    out
}

// The parts of a video that are not music (talking, skits), from SponsorBlock: start and end in seconds. Also
// the length of the video, 0 if not known. Cutting them is done here and not by yt-dlp, which needs ffprobe
// for it: another 100 MB program only to read a length.
fn not_music(id: &str) -> (Vec<(f64, f64)>, f64) {
    let url = format!("https://sponsor.ajay.app/api/skipSegments?videoID={id}&category=music_offtopic");
    for wait in [0, 2, 5] {
        std::thread::sleep(Duration::from_secs(wait));
        match ureq::get(&url).timeout(Duration::from_secs(10)).call() {
            Ok(r) => return r.into_json::<serde_json::Value>().map(|v| read_segments(&v)).unwrap_or_default(),
            // Nothing is known about this video, which goes for most.
            Err(ureq::Error::Status(404, _)) => break,
            Err(_) => {}
        }
    }
    Default::default()
}

fn read_segments(v: &serde_json::Value) -> (Vec<(f64, f64)>, f64) {
    let mut len = 0.0_f64;
    let mut out = Vec::new();
    for s in v.as_array().into_iter().flatten() {
        if s.get("actionType").and_then(|a| a.as_str()).map_or(false, |a| a != "skip") { continue; }
        len = len.max(s.get("videoDuration").and_then(|d| d.as_f64()).unwrap_or(0.0));
        let at = |i: usize| s.pointer(&format!("/segment/{i}")).and_then(|x| x.as_f64());
        if let (Some(a), Some(b)) = (at(0), at(1)) { if b > a { out.push((a, b)); } }
    }
    (out, len)
}

// What is left after taking `cut` out: pieces from .. to, None = to the end.
fn pieces(mut cut: Vec<(f64, f64)>, len: f64) -> Vec<(f64, Option<f64>)> {
    cut.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut at = 0.0;
    for (a, b) in cut {
        // Less than a second in between is not worth keeping.
        if a - at > 1.0 { out.push((at, Some(a))); }
        at = b.max(at);
    }
    if len <= 0.0 || len - at > 1.0 { out.push((at, None)); }
    out
}

fn download_worker(rx: std::sync::Arc<std::sync::Mutex<Receiver<Job>>>, tx: Sender<YtMsg>, ctx: egui::Context, cancelled: std::sync::Arc<std::sync::Mutex<HashSet<u64>>>) {
    loop {
        let job = rx.lock().ok().and_then(|g| g.recv().ok());
        let Some(job) = job else { return };
        let id = job.id;
        if cancelled.lock().map_or(false, |mut c| c.remove(&id)) { continue; }
        let alone = job.waiting || job.phone;
        let mut audio = job.video_id.clone();
        let mut first_error: Option<String> = None;
        let mut others: Option<Vec<String>> = None;
        // Your account is only used for a song that cannot be had without it.
        let mut signed_in = false;
        let mut login_error = "";
        let res = loop {
            let r = run_job(&job, &audio, signed_in, &tx, &ctx);
            clear_tmp(id);
            let Err(e) = &r else { break r };
            // A playlist goes on by itself when the internet is back, instead of failing every song.
            if alone && !online() {
                let _ = tx.send(YtMsg::Progress(id, 0.0, NO_NET));
                ctx.request_repaint();
                while !online() { std::thread::sleep(Duration::from_secs(15)); }
                continue;
            }
            if !signed_in && first_error.is_none() && wants_age(e) && !job.login.is_empty() {
                signed_in = true;
                first_error = Some(e.clone());
                continue;
            }
            if signed_in { login_error = why_no_login(e); signed_in = false; }
            // Age check, region lock or taken down: the same song from another upload.
            if alone && (locked(e) || !login_error.is_empty()) {
                first_error.get_or_insert_with(|| e.clone());
                let list = others.get_or_insert_with(|| other_uploads(&job));
                if !list.is_empty() { audio = list.remove(0); continue; }
            }
            let e = first_error.as_deref().unwrap_or(e);
            break Err(match login_error {
                "" if wants_age(e) && job.login.is_empty() => "YouTube wants an age check for this one. Settings > YouTube can use your own YouTube sign-in for that, or press Other to pick another upload.".into(),
                "" => plain_error(e),
                why => why.to_string(),
            });
        };
        let _ = tx.send(match res { Ok((p, _)) if job.waiting => YtMsg::Waiting(id, p), Ok((p, c)) => YtMsg::Done(id, p, c), Err(e) => YtMsg::Failed(id, e) });
        ctx.request_repaint();
    }
}

// Returns the saved file and, when one was created, the new cover.png of the album folder.
// `audio`: the video the sound comes from; the cover and details always come from the one that was picked.
fn run_job(job: &Job, audio: &str, signed_in: bool, tx: &Sender<YtMsg>, ctx: &egui::Context) -> Result<(PathBuf, Option<PathBuf>), String> {
    let progress = |pct: f32, stage: &'static str| { let _ = tx.send(YtMsg::Progress(job.id, pct, stage)); ctx.request_repaint(); };
    let tmp = tmp_dir();
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    clear_tmp(job.id);
    let ffmpeg = ffmpeg_path().ok_or("ffmpeg is missing. Use Settings > YouTube > Download.")?;

    let mut meta = job.meta.clone();
    if job.phone {
        // A song needs an album for its folder. YouTube Music usually knows it; otherwise it is a single,
        // which goes by its own name.
        if meta.album.trim().is_empty() || meta.year.trim().is_empty() {
            let info = fetch_info(&job.video_id);
            if meta.album.trim().is_empty() { meta.album = info.album; }
            if meta.year.trim().is_empty() { meta.year = info.year; }
        }
        if meta.album.trim().is_empty() { meta.album = meta.title.clone(); }
        // There already: added at the PC in the meantime, or right before Wulfify closed.
        let dest = dest_path(&job.root, &meta);
        if dest.is_file() { return Ok((dest, None)); }
    }

    // 1. Download the audio (format 140 is YouTube's 128 kbps AAC).
    progress(0.0, "Downloading");
    let mut c = ytdlp_cmd();
    c.arg("-f").arg("140/bestaudio[ext=m4a]/bestaudio")
        .arg("--no-playlist").arg("--newline").arg("--no-part").arg("--fixup").arg("never")
        .arg("-o").arg(tmp.join(format!("{}.%(ext)s", job.id)));
    if signed_in {
        let file = Path::new(&job.login);
        if file.is_absolute() {
            // yt-dlp writes to the cookies file it is given, so it gets a copy (deleted with the other leftovers).
            let copy = tmp.join(format!("{}.json", job.id));
            std::fs::copy(file, &copy).map_err(|e| format!("No such file: cookies {e}"))?;
            c.arg("--cookies").arg(copy);
        } else { c.arg("--cookies-from-browser").arg(&job.login); }
    }
    c.arg(format!("https://www.youtube.com/watch?v={audio}"));
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("Could not start yt-dlp: {e}"))?;
    let stderr = child.stderr.take();
    let err_thread = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut e) = stderr { let _ = e.read_to_string(&mut s); }
        s
    });
    if let Some(out) = child.stdout.take() {
        // Every few percent is enough; each step redraws the window.
        let mut shown = 0.0_f32;
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if line.starts_with("[download]") {
                if let Some(pct) = line.split_whitespace().find(|w| w.ends_with('%')).and_then(|w| w.trim_end_matches('%').parse::<f32>().ok()) {
                    if pct - shown >= 4.0 { shown = pct; progress(pct / 100.0 * 0.85, "Downloading"); }
                }
            }
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let err_text = err_thread.join().unwrap_or_default();
    if !status.success() { return Err(last_lines(&err_text)); }
    let pre = format!("{}.", job.id);
    let mut input = std::fs::read_dir(&tmp).map_err(|e| e.to_string())?.flatten()
        .filter(|e| { let n = e.file_name().to_string_lossy().to_string(); n.starts_with(&pre) && !n.ends_with(".json") && !n.ends_with(".jpg") && !n.ends_with(".webp") && !n.contains(".out.") })
        .max_by_key(|e| e.metadata().map(|m| m.len()).unwrap_or(0))
        .map(|e| e.path())
        .ok_or("yt-dlp finished but no audio file was found")?;

    // Parts that are not music are left out while copying: ffmpeg gets a list of the pieces to keep.
    let is_m4a = |p: &Path| p.extension().map_or(false, |e| e.eq_ignore_ascii_case("m4a") || e.eq_ignore_ascii_case("mp4"));
    let mut list = None;
    if job.meta.sponsorblock {
        progress(0.87, "Cutting");
        let (cut, len) = not_music(audio);
        let keep = if cut.is_empty() { Vec::new() } else { pieces(cut, len) };
        // Other formats (rare) can only be cut roughly, to a few seconds: those become AAC first.
        if !keep.is_empty() && !is_m4a(&input) {
            let full = tmp.join(format!("{}.full.m4a", job.id));
            let mut c = Command::new(&ffmpeg);
            winsys::no_console(&mut c);
            c.arg("-hide_banner").arg("-loglevel").arg("error").arg("-y").arg("-i").arg(&input).arg("-map").arg("0:a:0").arg("-vn").arg("-c:a").arg("aac").arg("-b:a").arg("128k").arg(&full);
            run_capture(c).map_err(|e| format!("ffmpeg failed: {e}"))?;
            input = full;
        }
        if let (false, Some(name)) = (keep.is_empty(), input.file_name()) {
            let mut text = String::from("ffconcat version 1.0\n");
            for (from, to) in keep {
                text.push_str(&format!("file '{}'\ninpoint {from:.3}\n", name.to_string_lossy()));
                if let Some(to) = to { text.push_str(&format!("outpoint {to:.3}\n")); }
            }
            let p = tmp.join(format!("{}.pieces.txt", job.id));
            std::fs::write(&p, text).map_err(|e| e.to_string())?;
            list = Some(p);
        }
    }

    // 2. Clean copy: audio only, no metadata, no chapters. AAC is copied as-is; anything else becomes AAC 128 kbps.
    progress(0.9, "Cleaning");
    let is_m4a = is_m4a(&input);
    let clean = tmp.join(format!("{}.out.m4a", job.id));
    let mut c = Command::new(&ffmpeg);
    winsys::no_console(&mut c);
    c.arg("-hide_banner").arg("-loglevel").arg("error").arg("-y");
    match &list { Some(l) => { c.arg("-f").arg("concat").arg("-safe").arg("0").arg("-i").arg(l); } None => { c.arg("-i").arg(&input); } }
    c.arg("-map").arg("0:a:0").arg("-vn");
    if is_m4a { c.arg("-c:a").arg("copy"); } else { c.arg("-c:a").arg("aac").arg("-b:a").arg("128k"); }
    c.arg("-map_metadata").arg("-1").arg("-map_chapters").arg("-1").arg("-fflags").arg("+bitexact").arg("-movflags").arg("+faststart").arg(&clean);
    run_capture(c).map_err(|e| format!("ffmpeg failed: {e}"))?;

    // 3. Cover and tags.
    progress(0.95, "Tagging");
    let cover_img = load_cover(&job.meta.cover, &job.video_id);
    if job.waiting {
        // A playlist import: what YouTube Music knows about the album is filled in, and the song goes to the
        // waiting folder until its details have been looked at.
        if meta.album.trim().is_empty() || meta.year.trim().is_empty() {
            let info = fetch_info(&job.video_id);
            if meta.album.trim().is_empty() { meta.album = info.album; }
            if meta.year.trim().is_empty() { meta.year = info.year; }
        }
        write_tags(&clean, &meta, cover_img.as_ref().and_then(jpeg_bytes))?;
        let dest = spotify::waiting_path(&meta, &job.video_id);
        std::fs::create_dir_all(spotify::waiting_dir()).map_err(|e| e.to_string())?;
        // Under another name until it is complete, so a half-copied song never counts as downloaded.
        let part = tmp.join(format!("{}.copy", job.id));
        std::fs::copy(&clean, &part).and_then(|_| std::fs::rename(&part, &dest)).map_err(|e| format!("Could not write {}: {e}", dest.display()))?;
        progress(1.0, "Done");
        return Ok((dest, None));
    }
    write_tags(&clean, &meta, cover_img.as_ref().and_then(jpeg_bytes))?;

    // 4. Into the album folder, replacing any file with the same name.
    let dest = dest_path(&job.root, &meta);
    let folder = dest.parent().ok_or("Bad destination folder")?.to_path_buf();
    std::fs::create_dir_all(&folder).map_err(|e| format!("Could not create {}: {e}", folder.display()))?;
    let staging = folder.join(format!(".{}.wulfify-part", job.id));
    std::fs::copy(&clean, &staging).map_err(|e| format!("Could not write into {}: {e}", folder.display()))?;
    if let Err(e) = std::fs::rename(&staging, &dest) {
        let _ = std::fs::remove_file(&staging);
        return Err(format!("Could not replace {} (is it playing right now?): {e}", dest.display()));
    }
    let mut new_cover = None;
    if let Some(img) = &cover_img {
        if crate::library::sidecar_cover(&folder).is_none() {
            let p = folder.join("cover.png");
            if img.save_with_format(&p, image::ImageFormat::Png).is_ok() { new_cover = Some(p); }
        }
    }
    progress(1.0, "Done");
    Ok((dest, new_cover))
}

// ---------------------------------------------------------------------------------------------
// Title clean-up for the first guess in the Save box

fn clean_title(title: &str, channel: &str) -> (String, String) {
    let topic = channel.ends_with(" - Topic");
    let mut artist = channel.trim_end_matches(" - Topic").to_string();
    if artist.ends_with("VEVO") && artist.len() > 4 { artist.truncate(artist.len() - 4); }
    let junk = ["official", "lyric", "audio", "video", "visualizer", "visualiser", " hd", "hd ", "4k", "music video"];
    let mut t = String::new();
    let mut depth = 0usize;
    let mut seg = String::new();
    for ch in title.chars() {
        match ch {
            '(' | '[' => { if depth == 0 { seg.clear(); } else { seg.push(ch); } depth += 1; }
            ')' | ']' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    let low = format!(" {} ", seg.to_lowercase());
                    let open = if ch == ')' { '(' } else { '[' };
                    if !junk.iter().any(|j| low.contains(j)) { t.push(open); t.push_str(&seg); t.push(ch); }
                } else { seg.push(ch); }
            }
            _ => { if depth > 0 { seg.push(ch); } else { t.push(ch); } }
        }
    }
    let mut t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if !topic {
        if let Some((a, rest)) = t.split_once(" - ") {
            if !a.trim().is_empty() && !rest.trim().is_empty() { artist = a.trim().to_string(); t = rest.trim().to_string(); }
        }
    }
    (t, artist)
}

fn fmt_dur(s: f64) -> String {
    if s <= 0.0 { return String::new(); }
    let s = s.round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

// ---------------------------------------------------------------------------------------------
// UI

impl WulfifyApp {
    pub(crate) fn poll_youtube(&mut self) {
        self.resume_import_once();
        let mut done: Vec<(String, PathBuf, Option<PathBuf>)> = Vec::new();
        while let Ok(m) = self.yt.rx.try_recv() {
            match m {
                YtMsg::InstallProgress(s) => self.yt.install_msg = s,
                YtMsg::InstallDone(r) => {
                    self.yt.installing = false;
                    self.yt.tools_ok = tools_ready();
                    self.yt.install_msg = match r { Ok(s) => s, Err(e) => format!("Failed: {e}") };
                }
                YtMsg::Search(seq, r) => {
                    if seq == self.yt.seq && self.yt_view {
                        self.yt.searching = false;
                        match r { Ok(v) => { self.yt.results = v; self.yt.error.clear(); } Err(e) => { self.yt.results.clear(); self.yt.error = e; } }
                    }
                }
                YtMsg::Info(id, info) => {
                    self.yt.info_busy.remove(&id);
                    self.yt.info_cache.insert(id.clone(), info.clone());
                    if let Some(d) = self.yt.dialog.as_mut() {
                        if d.result.id == id && d.loading_info {
                            d.loading_info = false;
                            let fields: [(&mut String, String); 4] = [
                                (&mut d.meta.title, info.title), (&mut d.meta.artist, info.artist),
                                (&mut d.meta.album, info.album), (&mut d.meta.year, info.year),
                            ];
                            for (k, (cur, new)) in fields.into_iter().enumerate() {
                                if !new.is_empty() && *cur == d.auto[k] { *cur = new.clone(); d.auto[k] = new; }
                            }
                        }
                    }
                }
                YtMsg::Thumb(id, img) => {
                    if self.yt_view || self.yt.dialog.is_some() {
                        if let Some(ci) = img {
                            let tex = self.yt.ctx.load_texture(format!("yt_{id}"), ci, egui::TextureOptions::LINEAR);
                            self.yt.thumbs.insert(id, tex);
                        }
                    } else {
                        self.yt.thumb_req.remove(&id);
                    }
                }
                YtMsg::Progress(id, pct, stage) => {
                    if let Some(j) = self.yt.jobs.iter_mut().find(|j| j.id == id) { j.pct = pct; j.stage = stage; }
                    if stage != NO_NET { self.on_phone_started(id); }
                }
                YtMsg::Done(id, path, cover) => {
                    let title = self.yt.jobs.iter().find(|j| j.id == id).map(|j| j.title.clone()).unwrap_or_default();
                    self.yt.jobs.retain(|j| j.id != id);
                    if !self.on_phone_done(id, &path, cover.clone()) { done.push((title, path, cover)); }
                }
                YtMsg::Failed(id, e) => {
                    let title = self.yt.jobs.iter().find(|j| j.id == id).map(|j| j.title.clone()).unwrap_or_default();
                    self.yt.jobs.retain(|j| j.id != id);
                    if !self.on_phone_failed(id, &e) && !self.on_import_failed(id, &e) { self.toast(format!("Could not save \"{title}\": {e}")); }
                }
                YtMsg::SpotList(r) => self.on_spot_list(r),
                YtMsg::SpotHits(gen, i, r) => self.on_spot_hits(gen, i, r),
                YtMsg::Waiting(id, path) => {
                    self.yt.jobs.retain(|j| j.id != id);
                    self.on_waiting_done(id, path);
                }
                YtMsg::WaitSong(s) => self.on_wait_song(s),
                YtMsg::WaitRead(all) => self.on_wait_read(all),
                YtMsg::WaitCover(p, c) => self.on_wait_cover(p, c),
                YtMsg::SpotResume(r) => self.on_spot_resume(r),
                YtMsg::WaitSaved(p, t, r) => self.on_wait_saved(p, t, r),
            }
        }
        for (title, path, cover) in done { self.add_downloaded_song(&title, path, cover); }
        self.keep_import(false);
        self.phone_tick();
        if !self.yt_view { self.import_page_left(); }
        // The page is cleared when you leave it: results, thumbnails and the search box. Downloads carry on.
        if !self.yt_view && self.yt.dialog.is_none() && (!self.yt.thumbs.is_empty() || !self.yt.results.is_empty() || !self.yt.query.is_empty() || self.yt.searching) {
            self.yt.thumbs = HashMap::new();
            self.yt.thumb_req = HashSet::new();
            self.yt.results = Vec::new();
            self.yt.query = String::new();
            self.yt.error = String::new();
            self.yt.searching = false;
            self.yt.seq += 1;
            self.yt.thumb_gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    // A finished download goes straight into the library, so All tracks, Albums and Artists update.
    fn add_downloaded_song(&mut self, title: &str, path: PathBuf, new_cover: Option<PathBuf>) {
        let (server_mode, on_server, added_new) = self.add_song_quiet(&path, new_cover);
        self.library.save();
        self.browse_cache = None;
        if server_mode {
            self.toast(if on_server { format!("Updated \"{title}\". The server copy refreshes shortly.") } else { format!("Saved \"{title}\". It shows up when Jellyfin adds it (usually within a minute or two).") });
            self.notify_server(vec![(path, if on_server { "Modified" } else { "Created" })]);
        } else {
            self.toast(if added_new { format!("Saved \"{title}\" to your library") } else { format!("Updated \"{title}\"") });
        }
    }

    // The library part of the above, without saving the library or telling anyone (for many songs at once).
    // Returns (with a Jellyfin server, the server has this file already, new in the library).
    fn add_song_quiet(&mut self, path: &Path, new_cover: Option<PathBuf>) -> (bool, bool, bool) {
        let path = path.to_path_buf();
        if let Some(hidden) = crate::library::forget_cover(&path) {
            let k = hidden.to_string_lossy().to_string();
            self.forget_cover_tex(&k);
            self.bad_covers.remove(&k);
        }
        let folder = path.parent().map(|p| p.to_path_buf());
        let mut refresh: Vec<PathBuf> = vec![path.clone()];
        if let (Some(c), Some(f)) = (&new_cover, &folder) {
            let k = c.to_string_lossy().to_string();
            self.forget_cover_tex(&k);
            self.bad_covers.remove(&k);
            // Songs already in that folder can now use the new cover.png too.
            for t in &self.library.tracks {
                if t.path != path && t.path.parent() == Some(f.as_path()) { refresh.push(t.path.clone()); }
            }
        }
        // With a Jellyfin server the song is only listed once the server has it (no local entry); without
        // one it is added to the library as a local file straight away.
        let server_mode = self.has_jellyfin();
        let mut added_new = false;
        for p in refresh {
            if let Some(i) = self.library.tracks.iter().position(|t| t.path == p) {
                let added = self.library.tracks[i].added;
                if let Some(mut nt) = crate::library::reread(vec![p.clone()]).pop() { nt.added = added; self.library.tracks[i] = nt; }
            } else if p == path && !server_mode {
                added_new = self.library.add_paths(vec![p]) > 0;
            }
        }
        let on_server = server_mode && self.server_has_file(&path);
        (server_mode, on_server, added_new)
    }

    // Ctrl+F on the YouTube page.
    pub(crate) fn yt_focus(&mut self) { self.yt.spot.open = false; self.yt.focus = true; }

    pub(crate) fn start_tools_install(&mut self) {
        if self.yt.installing { return; }
        self.yt.installing = true;
        self.yt.install_msg = "Starting...".into();
        let (tx, ctx) = (self.yt.tx.clone(), self.yt.ctx.clone());
        std::thread::spawn(move || install_tools(tx, ctx));
    }

    // Settings > YouTube
    pub(crate) fn youtube_settings(&mut self, ui: &mut egui::Ui) {
        cards::heading(ui, "Where songs go");
        cards::card(ui, |ui| {
            let mut pick = false;
            cards::row(ui, "Music folder", "Songs are saved in a folder per album.", 330.0, |ui| {
                if ui.add(cards::small_button("Browse...")).clicked() { pick = true; }
                ui.add(egui::TextEdit::singleline(&mut self.music_root).desired_width(200.0));
            });
            if pick { if let Some(f) = rfd::FileDialog::new().pick_folder() { self.music_root = f.display().to_string(); } }
        });
        self.phone_settings(ui);
        cards::heading(ui, "Age-restricted songs");
        cards::card(ui, |ui| {
            const FROM: [&str; 4] = ["Off", "Firefox", "Vivaldi", "Cookies file"];
            let was = match self.yt_login.as_str() { "" => 0, "firefox" => 1, "vivaldi" => 2, _ => 3 };
            let mut sel = was;
            cards::row(ui, "Use my YouTube sign-in", "Only for songs YouTube asks an age check for. Everything else downloads without it.", cards::width_of_choices(&FROM), |ui| cards::choice(ui, "yt_login", &mut sel, &FROM));
            let mut pick = false;
            if sel != was {
                match sel { 0 => self.yt_login.clear(), 1 => self.yt_login = "firefox".into(), 2 => self.yt_login = "vivaldi".into(), _ => pick = true }
            }
            match sel {
                0 => {}
                1 => cards::note(ui, "Sign in to YouTube once in Firefox on this PC, with an account whose age is confirmed. This is the one that works most reliably."),
                2 => cards::note(ui, "Vivaldi has to be fully closed while such a song downloads, and it may not let other programs read its sign-in at all. If it doesn't work, use Firefox."),
                _ => { cards::row(ui, "Cookies file", if sel == was { self.yt_login.as_str() } else { "" }, 130.0, |ui| if ui.add(cards::small_button("Choose...")).clicked() { pick = true; }); }
            }
            if sel > 0 { cards::note(ui, "YouTube can block accounts that download a lot, so a spare account is safer. Wulfify doesn't store or send your sign-in anywhere else."); }
            if pick { if let Some(f) = rfd::FileDialog::new().add_filter("Cookies (cookies.txt)", &["txt"]).pick_file() { self.yt_login = f.display().to_string(); } }
        });
        cards::heading(ui, "Helper programs");
        cards::card(ui, |ui| {
            let have_yt = ytdlp_path().is_file();
            let ff = ffmpeg_path();
            let state = |ok: bool| if ok { "Installed" } else { "Missing" };
            let val = |ui: &mut egui::Ui, s: &str| { ui.label(egui::RichText::new(s).size(13.5).color(crate::theme::muted())); };
            cards::row(ui, "yt-dlp", "Searches and downloads", 130.0, |ui| val(ui, state(have_yt)));
            cards::row(ui, "QuickJS", "Needed by yt-dlp for YouTube", 130.0, |ui| val(ui, state(qjs_path().is_file())));
            cards::row(ui, "ffmpeg", "Cleans up the audio file", 130.0, |ui| val(ui, match &ff { Some(p) if !p.starts_with(tools_dir()) => "Found on this PC", x => state(x.is_some()) }));
            let ready = have_yt && ff.is_some();
            let hint = if !self.yt.install_msg.is_empty() { self.yt.install_msg.clone() }
                else if ready { "If searches or downloads stop working, updating usually fixes it.".to_string() }
                else { "About 30 MB, plus 130 MB for ffmpeg if you don't have it.".to_string() };
            let busy = self.yt.installing;
            if cards::row(ui, if ready { "Update yt-dlp" } else { "Download them" }, &hint, 120.0, |ui| {
                if busy { ui.spinner(); false } else { ui.add(cards::small_button(if ready { "Update" } else { "Download" })).clicked() }
            }) { self.start_tools_install(); }
        });
    }

    // Sidebar row plus the download queue under it (only while something is downloading).
    pub(crate) fn yt_jobs_empty(&self) -> bool { self.yt.jobs.is_empty() }
    // A handle to the window, for background threads that need to wake it.
    pub(crate) fn yt_ctx(&self) -> egui::Context { self.yt.ctx.clone() }
    pub(crate) fn yt_jobs_count(&self) -> usize { self.yt.jobs.len() }

    pub(crate) fn youtube_sidebar(&mut self, ui: &mut egui::Ui, compact: bool) {
        let sub = if self.yt.jobs.is_empty() { "Search & download".to_string() } else { format!("{} downloading", self.yt.jobs.len()) };
        if sidebar_row(ui, "search", "YouTube", &sub, self.active_playlist.is_none() && self.yt_view, compact).clicked() {
            self.active_playlist = None;
            self.show_lyrics = false;
            self.liked_view = false;
            self.dl_view = false;
            self.browse = crate::Browse::None;
            self.yt_view = true;
            self.yt.focus = true;
            self.page = crate::pages::Page::List;
        }
        if compact || self.yt.jobs.is_empty() { return; }
        ui.add_space(2.0);
        // The first few; an import can have hundreds waiting.
        for j in self.yt.jobs.iter().take(4) {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::hover());
            let p = ui.painter().with_clip_rect(rect);
            p.text(egui::pos2(rect.left() + 10.0, rect.top() + 9.0), egui::Align2::LEFT_CENTER, &j.title, egui::FontId::proportional(12.5), crate::theme::text());
            p.text(egui::pos2(rect.right() - 6.0, rect.top() + 9.0), egui::Align2::RIGHT_CENTER, j.stage, egui::FontId::proportional(11.0), crate::theme::muted());
            let bar = egui::Rect::from_min_max(egui::pos2(rect.left() + 10.0, rect.top() + 21.0), egui::pos2(rect.right() - 6.0, rect.top() + 25.0));
            p.rect_filled(bar, 2.0, crate::theme::controls());
            p.rect_filled(egui::Rect::from_min_max(bar.min, egui::pos2(bar.left() + bar.width() * j.pct.clamp(0.0, 1.0), bar.bottom())), 2.0, crate::theme::accent());
        }
        if self.yt.jobs.len() > 4 { ui.label(egui::RichText::new(format!("   and {} more", self.yt.jobs.len() - 4)).size(12.0).color(crate::theme::muted())); }
    }

    fn start_search(&mut self) {
        let q = self.yt.query.trim().to_string();
        if q.is_empty() || !self.yt.tools_ok { return; }
        self.yt.seq += 1;
        self.yt.searching = true;
        self.yt.error.clear();
        let (seq, music, tx, ctx) = (self.yt.seq, self.yt.music, self.yt.tx.clone(), self.yt.ctx.clone());
        std::thread::spawn(move || {
            let r = search(q, music);
            let _ = tx.send(YtMsg::Search(seq, r));
            ctx.request_repaint();
        });
    }

    fn open_save_dialog(&mut self, r: YtResult) {
        // A YouTube Music song comes with proper names; a video's title has to be taken apart.
        let (title, artist) = if r.music && !r.channel.is_empty() { (r.title.clone(), r.channel.clone()) } else { clean_title(&r.title, &r.channel) };
        let album = r.album.clone();
        self.yt.seq += 1;
        let seq = self.yt.seq;
        let meta = Meta { title: title.clone(), artist: artist.clone(), album: album.clone(), album_artist: String::new(), year: String::new(), track: String::new(), cover: CoverChoice::Thumbnail, sponsorblock: true };
        let id = r.id.clone();
        self.yt.dialog = Some(Dialog { result: r, meta, auto: [title, artist, album, String::new()], info_seq: seq, loading_info: true, folder_for: "\u{0}".into(), folder_cover: None, cover_picked: false });
        // Already fetched (while hovering, or opened before): fill it in straight away.
        if let Some(info) = self.yt.info_cache.get(&id).cloned() {
            let _ = self.yt.tx.send(YtMsg::Info(id, info));
            self.yt.ctx.request_repaint();
        } else {
            self.fetch_info_bg(id);
        }
    }

    // Starts fetching a video's song details in the background (once per video).
    fn fetch_info_bg(&mut self, id: String) {
        if self.yt.info_cache.contains_key(&id) || !self.yt.info_busy.insert(id.clone()) { return; }
        let (tx, ctx) = (self.yt.tx.clone(), self.yt.ctx.clone());
        std::thread::spawn(move || {
            let info = fetch_info(&id);
            let _ = tx.send(YtMsg::Info(id, info));
            ctx.request_repaint();
        });
    }

    pub(crate) fn youtube_page(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        // Set up before the faster yt-dlp was used: switch to it once, in the background. Searching keeps
        // working with the old one until the new one is in place.
        if ytdlp_needs_upgrade() && !self.yt.installing && !self.yt.upgrade_tried {
            self.yt.upgrade_tried = true;
            self.start_tools_install();
        }
        self.read_waiting_once();
        let rect = ui.max_rect();
        ui.painter().add(glass_shape(ctx, rect, 20.0));
        let mut to_open: Option<YtResult> = None;
        let mut do_search = false;
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(26.0, 20.0))), |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("YouTube").size(26.0).strong().family(crate::bold_family()));
                ui.add_space(16.0);
                let importing = self.yt.spot.open;
                if !importing {
                    let te = ui.add(egui::TextEdit::singleline(&mut self.yt.query).hint_text("Search songs, artists, albums...  (Ctrl+F)").desired_width((ui.available_width() - 430.0).max(120.0)));
                    if self.yt.focus { te.request_focus(); self.yt.focus = false; }
                    if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { do_search = true; }
                }
                // Active tab: white with black text. Inactive: dark with white text.
                let tab = |label: &str, active: bool| {
                    let (fill, text) = if active { (crate::theme::text(), egui::Color32::BLACK) } else { (egui::Color32::from_rgb(18, 18, 22), crate::theme::text()) };
                    egui::Button::new(egui::RichText::new(label).color(text)).fill(fill).stroke(egui::Stroke::new(1.0_f32, crate::theme::controls_light())).rounding(egui::Rounding::same(14.0))
                };
                if ui.add(tab("Songs", self.yt.music && !importing)).on_hover_text("YouTube Music: studio versions").clicked() { self.yt.spot.open = false; if !self.yt.music { self.yt.music = true; do_search = true; } }
                if ui.add(tab("Videos", !self.yt.music && !importing)).on_hover_text("Regular YouTube").clicked() { self.yt.spot.open = false; if self.yt.music { self.yt.music = false; do_search = true; } }
                let waiting = self.spot_count();
                let label = if waiting > 0 { format!("Spotify playlist ({waiting})") } else { "Spotify playlist".to_string() };
                if ui.add(tab(&label, importing)).on_hover_text("Find the songs of a Spotify playlist that you don't have yet").clicked() { self.yt.spot.open = true; }
                if !importing && ui.add_enabled(self.yt.tools_ok && !self.yt.searching, egui::Button::new("Search")).clicked() { do_search = true; }
            });
            ui.add_space(10.0);
            if !self.yt.tools_ok {
                ui.label("YouTube search needs a few small helper programs (yt-dlp, QuickJS and, if you do not have it yet, ffmpeg).");
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.yt.installing, egui::Button::new("Download YouTube tools")).clicked() { self.start_tools_install(); }
                    if self.yt.installing { ui.spinner(); }
                });
                if !self.yt.install_msg.is_empty() { ui.label(egui::RichText::new(&self.yt.install_msg).color(crate::theme::muted())); }
                return;
            }
            if self.yt.spot.open { self.spotify_page(ctx, ui); return; }
            if self.yt.searching { ui.horizontal(|ui| { ui.spinner(); ui.label(egui::RichText::new("Searching...").color(crate::theme::muted())); }); }
            if !self.yt.error.is_empty() { ui.label(egui::RichText::new(&self.yt.error).color(crate::theme::muted())); }
            if self.yt.results.is_empty() && !self.yt.searching && self.yt.error.is_empty() {
                ui.label(egui::RichText::new("Search for a song, then press Download to choose its details and save it to your music folder.").color(crate::theme::muted()));
            }
            let results = self.yt.results.clone();
            let n_results = results.len();
            let mut hovered_id: Option<String> = None;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for (ri, r) in results.iter().enumerate() {
                    let (row, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 76.0), egui::Sense::click());
                    if !ui.is_rect_visible(row) { continue; }
                    if resp.hovered() {
                        ui.painter().rect_filled(row.shrink2(egui::vec2(0.0, 2.0)), 10.0, crate::theme::controls_dark());
                        hovered_id = Some(r.id.clone());
                    }
                    if ri + 1 < n_results {
                        ui.painter().line_segment([egui::pos2(row.left() + 8.0, row.bottom()), egui::pos2(row.right() - 8.0, row.bottom())], egui::Stroke::new(1.0_f32, crate::theme::controls_light()));
                    }
                    // Songs show square cover art (cropped from the middle of the thumbnail); videos stay 16:9.
                    let tsize = if r.music { egui::vec2(60.0, 60.0) } else { egui::vec2(107.0, 60.0) };
                    let thumb = egui::Rect::from_min_size(egui::pos2(row.left() + 8.0, row.center().y - 30.0), tsize);
                    match self.yt.thumbs.get(&r.id) {
                        Some(t) => {
                            let uv = if r.music {
                                let s = t.size_vec2();
                                let fw = if s.x > s.y { s.y / s.x } else { 1.0 };
                                egui::Rect::from_min_max(egui::pos2((1.0 - fw) / 2.0, 0.0), egui::pos2((1.0 + fw) / 2.0, 1.0))
                            } else { egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)) };
                            egui::Image::new(egui::load::SizedTexture::new(t.id(), thumb.size())).uv(uv).rounding(egui::Rounding::same(6.0)).paint_at(ui, thumb);
                        }
                        None => {
                            ui.painter().rect_filled(thumb, 6.0, crate::theme::controls_dark());
                            if self.yt.thumb_req.insert(r.id.clone()) { let _ = self.yt.thumb_tx.send((self.yt.thumb_gen.load(std::sync::atomic::Ordering::SeqCst), r.id.clone())); }
                        }
                    }
                    let btn = egui::Rect::from_min_size(egui::pos2(row.right() - 120.0, row.center().y - 16.0), egui::vec2(110.0, 32.0));
                    let open_r = egui::Rect::from_min_size(egui::pos2(btn.left() - 82.0, row.center().y - 16.0), egui::vec2(72.0, 32.0));
                    let text_left = thumb.right() + 14.0;
                    let clip = egui::Rect::from_min_max(egui::pos2(text_left, row.top()), egui::pos2(open_r.left() - 10.0, row.bottom()));
                    let p = ui.painter().with_clip_rect(clip);
                    p.text(egui::pos2(text_left, row.center().y - 10.0), egui::Align2::LEFT_CENTER, &r.title, egui::FontId::proportional(15.0), crate::theme::text());
                    let sub = if r.duration > 0.0 { format!("{}  \u{b7}  {}", r.channel, fmt_dur(r.duration)) } else { r.channel.clone() };
                    p.text(egui::pos2(text_left, row.center().y + 12.0), egui::Align2::LEFT_CENTER, sub, egui::FontId::proportional(13.0), crate::theme::muted());
                    let open_btn = egui::Button::new(egui::RichText::new("Open").color(crate::theme::text()))
                        .fill(crate::theme::controls())
                        .stroke(egui::Stroke::new(1.0_f32, crate::theme::controls_light()))
                        .rounding(egui::Rounding::same(16.0));
                    if ui.put(open_r, open_btn).on_hover_text("Watch on YouTube in your browser").clicked() {
                        ctx.open_url(egui::OpenUrl::new_tab(format!("https://www.youtube.com/watch?v={}", r.id)));
                    }
                    let dl_btn = egui::Button::new(egui::RichText::new("Download").color(egui::Color32::BLACK))
                        .fill(crate::theme::accent())
                        .rounding(egui::Rounding::same(16.0));
                    if ui.put(btn, dl_btn).on_hover_text("Choose the details and save the audio").clicked() || resp.double_clicked() {
                        to_open = Some(r.clone());
                    }
                }
                ui.add_space(20.0);
            });
            // Resting on a result for a moment fetches its song details early, so the Save box opens filled in.
            match hovered_id {
                Some(id) => {
                    let since = match &self.yt.hover { Some((h, t)) if *h == id => *t, _ => { self.yt.hover = Some((id.clone(), Instant::now())); Instant::now() } };
                    if since.elapsed() >= Duration::from_millis(350) { self.fetch_info_bg(id); }
                    else { crate::repaint_after(ctx, Duration::from_millis(360)); }
                }
                None => self.yt.hover = None,
            }
        });
        if do_search { self.start_search(); }
        if let Some(r) = to_open { self.open_save_dialog(r); }
        self.save_dialog(ctx);
    }

    fn save_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.yt.dialog.take() else { return; };
        let root = PathBuf::from(self.music_root.trim());
        // Cover already in the album folder (checked again whenever the album name changes).
        if d.folder_for != d.meta.album {
            d.folder_for = d.meta.album.clone();
            d.folder_cover = if d.meta.album.trim().is_empty() { None } else { crate::library::sidecar_cover(&root.join(sanitize(&d.meta.album))) };
            if !d.cover_picked {
                d.meta.cover = match &d.folder_cover { Some(p) => CoverChoice::Folder(p.clone()), None => CoverChoice::Thumbnail };
            } else if matches!(d.meta.cover, CoverChoice::Folder(_)) && d.folder_cover.is_none() {
                d.meta.cover = CoverChoice::Thumbnail;
            }
        }
        let mut open = true;
        let (mut save, mut cancel) = (false, false);
        egui::Window::new("Save song").open(&mut open).collapsible(false).resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0)).show(ctx, |ui| {
            ui.set_min_width(560.0);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    let (prev, _) = ui.allocate_exact_size(egui::vec2(160.0, 160.0), egui::Sense::hover());
                    let mut drawn = false;
                    match &d.meta.cover {
                        CoverChoice::Thumbnail => {
                            if let Some(t) = self.yt.thumbs.get(&d.result.id) {
                                let s = t.size_vec2();
                                let fw = if s.x > s.y { s.y / s.x } else { 1.0 };
                                let uv = egui::Rect::from_min_max(egui::pos2((1.0 - fw) / 2.0, 0.0), egui::pos2((1.0 + fw) / 2.0, 1.0));
                                egui::Image::new(egui::load::SizedTexture::new(t.id(), prev.size())).uv(uv).rounding(egui::Rounding::same(10.0)).paint_at(ui, prev);
                                drawn = true;
                            }
                        }
                        CoverChoice::File(p) | CoverChoice::Folder(p) => {
                            let p = p.clone();
                            if let Some(id) = self.cover_tex(ctx, &p) {
                                egui::Image::new(egui::load::SizedTexture::new(id, prev.size())).rounding(egui::Rounding::same(10.0)).paint_at(ui, prev);
                                drawn = true;
                            }
                        }
                    }
                    if !drawn { ui.painter().rect_filled(prev, 10.0, crate::theme::controls_dark()); }
                    ui.add_space(6.0);
                    if ui.radio(d.meta.cover == CoverChoice::Thumbnail, "Video thumbnail").clicked() { d.meta.cover = CoverChoice::Thumbnail; d.cover_picked = true; }
                    if let Some(fc) = d.folder_cover.clone() {
                        if ui.radio(matches!(d.meta.cover, CoverChoice::Folder(_)), "Album folder cover").clicked() { d.meta.cover = CoverChoice::Folder(fc); d.cover_picked = true; }
                    }
                    if ui.button("Choose image...").clicked() {
                        if let Some(f) = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "webp"]).pick_file() {
                            d.meta.cover = CoverChoice::File(f);
                            d.cover_picked = true;
                        }
                    }
                    if let CoverChoice::File(f) = &d.meta.cover {
                        ui.label(egui::RichText::new(f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()).size(11.0).color(crate::theme::muted()));
                    }
                });
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    egui::Grid::new("yt_meta").num_columns(2).spacing(egui::vec2(10.0, 8.0)).show(ui, |ui| {
                        let w = 300.0;
                        ui.label("Title"); ui.add(egui::TextEdit::singleline(&mut d.meta.title).desired_width(w)); ui.end_row();
                        ui.label("Artist"); ui.add(egui::TextEdit::singleline(&mut d.meta.artist).desired_width(w).hint_text("Separate artists with commas")); ui.end_row();
                        ui.label("Album"); ui.add(egui::TextEdit::singleline(&mut d.meta.album).desired_width(w).hint_text("Also the folder name")); ui.end_row();
                        ui.label("Album artist"); ui.add(egui::TextEdit::singleline(&mut d.meta.album_artist).desired_width(w).hint_text("Optional")); ui.end_row();
                        ui.label("Year"); ui.add(egui::TextEdit::singleline(&mut d.meta.year).desired_width(80.0)); ui.end_row();
                        ui.label("Track no."); ui.add(egui::TextEdit::singleline(&mut d.meta.track).desired_width(80.0).hint_text("Optional")); ui.end_row();
                    });
                    if d.loading_info {
                        ui.horizontal(|ui| { ui.spinner(); ui.label(egui::RichText::new("Looking up song details...").size(12.0).color(crate::theme::muted())); });
                    }
                    ui.add_space(4.0);
                    ui.checkbox(&mut d.meta.sponsorblock, "Cut non-music parts (intros, skits) using SponsorBlock");
                });
            });
            ui.add_space(8.0);
            let ok = !d.meta.title.trim().is_empty() && !d.meta.album.trim().is_empty() && !root.as_os_str().is_empty();
            if ok {
                let dest = dest_path(&root, &d.meta);
                let exists = dest.exists();
                ui.label(egui::RichText::new(format!("Saves to {}{}", dest.display(), if exists { "  (replaces the existing file)" } else { "" })).size(12.0).color(crate::theme::muted()));
            } else {
                ui.label(egui::RichText::new("Title and album are needed (the album is the folder name).").size(12.0).color(crate::theme::muted()));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(ok, crate::primary_button("Save")).clicked() { save = true; }
                if ui.add(crate::secondary_button("Cancel")).clicked() { cancel = true; }
            });
        });
        if save {
            let id = self.yt.next_id;
            self.yt.next_id += 1;
            self.yt.jobs.push(JobView { id, title: d.meta.title.trim().to_string(), pct: 0.0, stage: "Waiting" });
            let _ = self.yt.job_tx.send(Job { id, video_id: d.result.id.clone(), meta: d.meta.clone(), root, waiting: false, phone: false, want: None, others: Vec::new(), login: self.yt_login.clone() });
            return;
        }
        if open && !cancel { self.yt.dialog = Some(d); }
    }
}
