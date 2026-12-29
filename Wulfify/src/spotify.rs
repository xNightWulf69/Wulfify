// Importing a Spotify playlist (YouTube page > Spotify playlist).
//
// 1. The playlist's songs are read from its link (spotlink.rs) and compared with the library: the ones that
//    are there are put aside, the ones that might be there are marked.
// 2. Every other song is looked up on YouTube Music. "Ready" are the ones where the result fits, "Check" the
//    ones that need a look. Nothing is downloaded until it is approved.
// 3. Approved songs download into a folder of their own (<app data>\waiting), not into the library.
// 4. There their details are checked or changed. Saving moves the song into the music folder, and from then
//    on it is in All tracks, Albums and Artists like any other.
//
// import_state.rs keeps all this across restarts and clears it when the playlist is finished.

use super::*;
use crate::spotlink::{self, Have, Key, Want};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[path = "import_state.rs"]
mod import_state;
pub use import_state::Resumed;

const AMBER: egui::Color32 = egui::Color32::from_rgb(255, 196, 110);
const RED: egui::Color32 = egui::Color32::from_rgb(255, 130, 130);

enum St {
    // Already in the library (or waiting for its details).
    Owned,
    Searching,
    Found,
    Missing(String),
    Denied,
    // Approved: the download's id.
    Getting(u64),
    Saved,
    Failed(String),
}

struct Item {
    want: Want,
    key: Key,
    // The details it gets, and whether they were changed by hand.
    meta: Meta,
    edited: bool,
    st: St,
    // YouTube results, best first, and the one chosen.
    hits: Vec<YtResult>,
    pick: usize,
    // Why it needs a look ("" = it doesn't): the result, and a library song that may be the same.
    doubt: String,
    maybe: String,
}

impl Item {
    fn choose(&mut self, k: usize) {
        self.pick = k;
        let Some(h) = self.hits.get(k) else { return };
        self.doubt = spotlink::doubt(&self.key, &h.title, &h.channel, h.duration).to_string();
        if !self.edited { self.meta.album = if self.want.album.is_empty() { h.album.clone() } else { self.want.album.clone() }; }
    }

    fn tab(&self) -> Tab {
        match self.st {
            St::Owned => Tab::Have,
            St::Denied => Tab::Denied,
            St::Getting(_) => Tab::Loading,
            St::Saved => Tab::Done,
            St::Searching => Tab::Looking,
            St::Found if self.doubt.is_empty() && self.maybe.is_empty() => Tab::Ready,
            _ => Tab::Check,
        }
    }
}

// Where a song is shown. Looking and Done have no tab of their own.
#[derive(Clone, Copy, PartialEq, Default)]
enum Tab { #[default] Ready, Check, Loading, Details, Have, Denied, Looking, Done }

// The songs of a playlist after comparing them with the library.
pub struct Compared { name: String, cut: bool, repeats: usize, songs: Vec<(Want, Have, String)> }

// A downloaded song that is waiting for its details.
pub struct WaitSong {
    path: PathBuf,
    meta: Meta,
    // Its cover is only read and kept while its row is on screen.
    tex: Option<egui::TextureHandle>,
    asked: bool,
}

// What the details window is open for: a downloaded song, or one that is still to be downloaded.
#[derive(Clone, PartialEq)]
enum For { File(PathBuf), Song(usize) }

struct WaitEdit {
    of: For,
    meta: Meta,
    folder_for: String,
    folder_cover: Option<PathBuf>,
}

#[derive(Default)]
pub struct Spot {
    pub(super) open: bool,
    link: String,
    loading: bool,
    error: String,
    name: String,
    cut: bool,
    items: Vec<Item>,
    // Goes up with every new playlist, so searches for the one before it stop.
    gen: Arc<AtomicU64>,
    tab: Tab,
    repeats: usize,
    more: Option<usize>,
    again: String,
    waiting: Vec<WaitSong>,
    waiting_read: bool,
    // The waiting folder has been read, and downloads that are on their way from there into the list.
    waiting_ready: bool,
    arriving: usize,
    // For import_state.rs: when to write the import down, and how often it was.
    save_at: Option<Instant>,
    save_seq: u64,
    resume_tried: bool,
    page_seen: bool,
    done_note: String,
    edit: Option<WaitEdit>,
    // Songs being moved into the music folder, and what came of the ones before them.
    saving: HashSet<PathBuf>,
    saved: usize,
    save_err: String,
    changed: Vec<(PathBuf, &'static str)>,
    mine: Mine,
}

// The "do I have this?" search: what is typed, the songs it looks in, and the ones found.
#[derive(Default)]
struct Mine {
    query: String,
    open: bool,
    songs: Vec<MySong>,
    words: Vec<spotlink::Words>,
    found: Vec<usize>,
    // Library and waiting songs when `songs` was made.
    count: (usize, usize),
}

struct MySong { title: String, sub: String, cover: Option<PathBuf>, dur: f64, waiting: bool }

enum Act { Approve(usize), ApproveAll, RetryAll, Edit(usize), Deny(usize), Undo(usize), HaveIt(usize), More(usize), Listen(String), Use(usize, usize), Search(usize, String) }
enum WaitAct { Save(PathBuf), SaveAll, Edit(PathBuf), Remove(PathBuf) }

pub fn waiting_dir() -> PathBuf { data_dir().join("waiting") }

// Where an approved song is kept until its details are saved.
pub fn waiting_path(meta: &Meta, video_id: &str) -> PathBuf {
    let name: String = format!("{} - {}", meta.artist.trim(), meta.title.trim()).chars().take(110).collect();
    waiting_dir().join(format!("{} [{video_id}].m4a", sanitize(&name)))
}

fn embedded_cover(path: &Path) -> Option<Vec<u8>> {
    use lofty::file::TaggedFileExt;
    let tf = lofty::read_from_path(path).ok()?;
    let tag = tf.primary_tag().or_else(|| tf.first_tag())?;
    tag.pictures().first().map(|p| p.data().to_vec())
}

fn read_waiting(path: PathBuf) -> Option<WaitSong> {
    use lofty::file::TaggedFileExt;
    use lofty::tag::{Accessor, ItemKey};
    // Cut off half way (Wulfify or the PC went down): no use, and it is downloaded again.
    if !import_state::whole_file(&path) { let _ = std::fs::remove_file(&path); return None; }
    let tf = lofty::read_from_path(&path).ok()?;
    let mut meta = Meta { title: String::new(), artist: String::new(), album: String::new(), album_artist: String::new(), year: String::new(), track: String::new(), cover: CoverChoice::Thumbnail, sponsorblock: false };
    if let Some(t) = tf.primary_tag().or_else(|| tf.first_tag()) {
        meta.title = t.title().map(|x| x.to_string()).unwrap_or_default();
        meta.artist = t.artist().map(|x| x.to_string()).unwrap_or_default();
        meta.album = t.album().map(|x| x.to_string()).unwrap_or_default();
        meta.album_artist = t.get_string(&ItemKey::AlbumArtist).unwrap_or("").to_string();
        meta.year = t.year().map(|x| x.to_string()).unwrap_or_default();
        meta.track = t.track().map(|x| x.to_string()).unwrap_or_default();
    }
    Some(WaitSong { path, meta, tex: None, asked: false })
}

fn waiting_cover(path: &Path) -> Option<egui::ColorImage> {
    let r = image::load_from_memory(&embedded_cover(path)?).ok()?.thumbnail(128, 128).to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([r.width() as usize, r.height() as usize], r.as_raw()))
}

// Looks a song up: YouTube Music first (studio versions), the rest of YouTube when that has nothing.
fn look_up(k: &Key, query: &str, simple: Option<String>) -> Result<Vec<YtResult>, String> {
    let mut res = search(query.to_string(), true).or_else(|_| search(query.to_string(), false))?;
    let good = |r: &YtResult| spotlink::doubt(k, &r.title, &r.channel, r.duration).is_empty();
    // Nothing that fits: once more with only the first artist and the plain title.
    if let Some(q) = simple {
        if !res.iter().any(good) {
            if let Ok(more) = search(q, true) { for m in more { if !res.iter().any(|r| r.id == m.id) { res.push(m); } } }
        }
    }
    let sc = |r: &YtResult| spotlink::score(k, &r.title, &r.channel, r.duration);
    let mut scored: Vec<(f64, YtResult)> = res.into_iter().map(|r| (sc(&r), r)).collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    Ok(scored.into_iter().take(8).map(|x| x.1).collect())
}

fn query_for(w: &Want) -> String { format!("{} {}", w.artist.replace(',', " "), w.title) }

// First artist and the title up to its first bracket or dash; None when that is what was asked already.
fn simple_query(w: &Want) -> Option<String> {
    let artist = w.artist.split(',').next().unwrap_or("").trim();
    let title = w.title.split(" - ").next().unwrap_or("");
    let title = match title.find(|c| c == '(' || c == '[') { Some(i) if i > 1 => &title[..i], _ => title }.trim();
    let q = format!("{artist} {title}");
    if q == query_for(w) { None } else { Some(q) }
}

// A song on its way from the waiting folder to the music folder.
struct Saving { path: PathBuf, meta: Meta, root: PathBuf, replace: bool }

// Writes the details, and moves the file to <music folder>\\<album>\\<title>.m4a. Returns the new file and the
// album's new cover.png, if one was made.
fn store(j: &Saving) -> Result<(PathBuf, Option<PathBuf>), String> {
    let (path, meta) = (&j.path, &j.meta);
    let dest = dest_path(&j.root, meta);
    if dest.exists() && !j.replace { return Err(format!("\"{}\" is already in your music folder. Open Edit to replace it.", meta.title.trim())); }
    let cover = match &meta.cover {
        CoverChoice::Thumbnail => embedded_cover(path).and_then(|b| image::load_from_memory(&b).ok()),
        other => load_cover(other, ""),
    };
    write_tags(path, meta, cover.as_ref().and_then(jpeg_bytes))?;
    let folder = dest.parent().ok_or("Bad destination folder")?.to_path_buf();
    std::fs::create_dir_all(&folder).map_err(|e| format!("Could not create {}: {e}", folder.display()))?;
    let part = folder.join(format!(".{}.wulfify-part", now_id()));
    std::fs::copy(path, &part).map_err(|e| format!("Could not write into {}: {e}", folder.display()))?;
    if let Err(e) = std::fs::rename(&part, &dest) {
        let _ = std::fs::remove_file(&part);
        return Err(format!("Could not replace {} (is it playing right now?): {e}", dest.display()));
    }
    let _ = std::fs::remove_file(path);
    let mut new_cover = None;
    if let Some(img) = &cover {
        if crate::library::sidecar_cover(&folder).is_none() {
            let p = folder.join("cover.png");
            if img.save_with_format(&p, image::ImageFormat::Png).is_ok() { new_cover = Some(p); }
        }
    }
    Ok((dest, new_cover))
}

impl WaitEdit {
    fn new(of: For, meta: Meta) -> Self { Self { of, meta, folder_for: "\u{0}".into(), folder_cover: None } }
}

impl WulfifyApp {
    pub(super) fn spot_count(&self) -> usize { self.yt.spot.waiting.len() }

    // Reads the waiting folder in the background (once per start; later changes are applied one by one).
    pub(super) fn read_waiting_once(&mut self) {
        if self.yt.spot.waiting_read { return; }
        self.yt.spot.waiting_read = true;
        let (tx, ctx) = (self.yt.tx.clone(), self.yt.ctx.clone());
        std::thread::spawn(move || {
            let mut files: Vec<PathBuf> = std::fs::read_dir(waiting_dir()).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().map_or(false, |x| x == "m4a")).collect()).unwrap_or_default();
            files.sort();
            for f in files {
                if let Some(s) = read_waiting(f) { if tx.send(YtMsg::WaitSong(s)).is_err() { return; } ctx.request_repaint(); }
            }
            let _ = tx.send(YtMsg::WaitRead(true));
            ctx.request_repaint();
        });
    }

    pub(super) fn on_wait_song(&mut self, s: WaitSong) {
        match self.yt.spot.waiting.iter_mut().find(|w| w.path == s.path) {
            Some(w) => *w = s,
            None => self.yt.spot.waiting.push(s),
        }
    }

    // The whole waiting folder was read (`all`), or one song that just arrived in it.
    pub(super) fn on_wait_read(&mut self, all: bool) {
        if all {
            self.yt.spot.waiting_ready = true;
            // Closed right after the last song was saved: nothing is left of the import to go on with.
            if !self.yt_view { self.drop_finished_import(); }
        } else { self.yt.spot.arriving = self.yt.spot.arriving.saturating_sub(1); }
    }

    // Reads the covers of these waiting songs in the background.
    fn ask_wait_covers(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() { return; }
        let (tx, ctx) = (self.yt.tx.clone(), self.yt.ctx.clone());
        std::thread::spawn(move || for p in paths {
            let c = waiting_cover(&p);
            if tx.send(YtMsg::WaitCover(p, c)).is_err() { return; }
            ctx.request_repaint();
        });
    }

    pub(super) fn on_wait_cover(&mut self, path: PathBuf, img: Option<egui::ColorImage>) {
        if !self.yt_view { return; }
        let ctx = self.yt.ctx.clone();
        if let (Some(w), Some(i)) = (self.yt.spot.waiting.iter_mut().find(|w| w.path == path && w.asked), img) {
            w.tex = Some(ctx.load_texture(format!("wait_{}", path.display()), i, egui::TextureOptions::LINEAR));
        }
    }

    // An approved song has arrived in the waiting folder.
    pub(super) fn on_waiting_done(&mut self, id: u64, path: PathBuf) {
        if let Some(it) = self.yt.spot.items.iter_mut().find(|i| matches!(i.st, St::Getting(j) if j == id)) { it.st = St::Saved; it.trim(); }
        self.yt.spot.arriving += 1;
        self.import_changed(2000);
        let (tx, ctx) = (self.yt.tx.clone(), self.yt.ctx.clone());
        std::thread::spawn(move || { if let Some(s) = read_waiting(path) { let _ = tx.send(YtMsg::WaitSong(s)); } let _ = tx.send(YtMsg::WaitRead(false)); ctx.request_repaint(); });
    }

    // Returns true when the failed download belongs to an import (it is shown on its row).
    pub(super) fn on_import_failed(&mut self, id: u64, e: &str) -> bool {
        self.import_changed(2000);
        match self.yt.spot.items.iter_mut().find(|i| matches!(i.st, St::Getting(j) if j == id)) {
            Some(it) => { it.st = St::Failed(e.to_string()); true }
            None => false,
        }
    }

    fn start_import(&mut self) {
        let link = self.yt.spot.link.trim().to_string();
        if link.is_empty() || self.yt.spot.loading { return; }
        self.compare_in_background(move || spotlink::fetch(&link));
    }

    fn open_csv(&mut self) {
        if self.yt.spot.loading { return; }
        let Some(f) = rfd::FileDialog::new().add_filter("Playlist (CSV)", &["csv", "txt"]).pick_file() else { return };
        self.compare_in_background(move || {
            let name = f.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            std::fs::read(&f).map_err(|e| e.to_string()).and_then(|b| spotlink::parse_csv(&name, &String::from_utf8_lossy(&b)))
        });
    }

    // Reads a playlist and compares it with the library, without holding up the window.
    fn compare_in_background(&mut self, read: impl FnOnce() -> Result<spotlink::List, String> + Send + 'static) {
        self.yt.spot.loading = true;
        self.yt.spot.error.clear();
        self.yt.spot.done_note.clear();
        // Right after the start the waiting songs may not have been read yet.
        let read_folder = !self.yt.spot.waiting_ready;
        let mut lib: Vec<(String, String, f64)> = self.library.tracks.iter().map(|t| (t.title.clone(), t.artist.clone(), t.duration_secs)).collect();
        lib.extend(self.yt.spot.waiting.iter().map(|w| (w.meta.title.clone(), w.meta.artist.clone(), 0.0)));
        let (tx, ctx) = (self.yt.tx.clone(), self.yt.ctx.clone());
        std::thread::spawn(move || {
            if read_folder {
                for e in std::fs::read_dir(waiting_dir()).into_iter().flatten().flatten().filter(|e| e.path().extension().map_or(false, |x| x == "m4a")) {
                    if let Some(w) = read_waiting(e.path()) { lib.push((w.meta.title, w.meta.artist, 0.0)); }
                }
            }
            let r = read().map(|list| {
                let keys: Vec<Key> = lib.iter().map(|(t, a, d)| Key::new(t, a, *d)).collect();
                let mut seen: Vec<Key> = Vec::new();
                let mut out = Compared { name: list.name, cut: list.cut, repeats: 0, songs: Vec::new() };
                for w in list.songs {
                    let k = Key::of(&w);
                    // The same song twice in the playlist is needed once.
                    if seen.iter().any(|s| spotlink::have(&k, s) == Have::Yes) { out.repeats += 1; continue; }
                    let (mut found, mut like) = (Have::No, String::new());
                    for (l, (t, a, d)) in keys.iter().zip(&lib) {
                        match spotlink::have(&k, l) {
                            Have::Yes => { found = Have::Yes; break; }
                            Have::Maybe if found == Have::No => {
                                found = Have::Maybe;
                                like = if *d > 0.0 { format!("{t} by {a}, {}", fmt_dur(*d)) } else { format!("{t} by {a}") };
                            }
                            _ => {}
                        }
                    }
                    seen.push(k);
                    out.songs.push((w, found, like));
                }
                out
            });
            let _ = tx.send(YtMsg::SpotList(r));
            ctx.request_repaint();
        });
    }

    pub(super) fn on_spot_list(&mut self, r: Result<Compared, String>) {
        self.yt.spot.loading = false;
        let list = match r { Ok(l) => l, Err(e) => { self.yt.spot.error = e; return } };
        let s = &mut self.yt.spot;
        // Songs that are downloading for the list before this one go on, also when they are in both.
        let mut busy: Vec<Item> = std::mem::take(&mut s.items).into_iter().filter(|i| matches!(i.st, St::Getting(_))).collect();
        s.items = list.songs.into_iter().map(|(want, have, like)| {
            if !busy.is_empty() {
                let k = Key::of(&want);
                if let Some(at) = busy.iter().position(|b| spotlink::have(&k, &b.key) == Have::Yes) { return busy.swap_remove(at); }
            }
            // The names come from Spotify; album and year are filled in from YouTube Music where it knows them.
            let meta = Meta { title: want.title.clone(), artist: want.artist.clone(), album: want.album.clone(), album_artist: String::new(), year: String::new(), track: String::new(), cover: CoverChoice::Thumbnail, sponsorblock: true };
            Item { key: Key::of(&want), want, meta, edited: false, st: if have == Have::Yes { St::Owned } else { St::Searching }, hits: Vec::new(), pick: 0, doubt: String::new(), maybe: if have == Have::Maybe { like } else { String::new() } }
        }).collect();
        s.items.append(&mut busy);
        s.name = list.name;
        s.cut = list.cut;
        s.repeats = list.repeats;
        s.more = None;
        s.tab = Tab::Ready;
        self.look_for_songs();
        self.import_changed(300);
    }

    // Looks up every song that has not been yet.
    fn look_for_songs(&mut self) {
        let s = &mut self.yt.spot;
        let gen = s.gen.fetch_add(1, Ordering::SeqCst) + 1;
        let todo: VecDeque<(usize, Want)> = s.items.iter().enumerate().filter(|(_, i)| matches!(i.st, St::Searching)).map(|(k, i)| (k, i.want.clone())).collect();
        if todo.is_empty() { return; }
        // A few at a time: quick, without YouTube taking it for a robot.
        let todo = Arc::new(Mutex::new(todo));
        for _ in 0..3 {
            let (todo, now, tx, ctx) = (todo.clone(), s.gen.clone(), self.yt.tx.clone(), self.yt.ctx.clone());
            std::thread::spawn(move || loop {
                if now.load(Ordering::SeqCst) != gen { return; }
                let next = todo.lock().ok().and_then(|mut q| q.pop_front());
                let Some((i, w)) = next else { return };
                let r = loop {
                    let r = look_up(&Key::of(&w), &query_for(&w), simple_query(&w));
                    // No internet is not the same as not found: wait for it.
                    if r.is_ok() || online() { break r; }
                    std::thread::sleep(Duration::from_secs(15));
                    if now.load(Ordering::SeqCst) != gen { return; }
                };
                if tx.send(YtMsg::SpotHits(gen, i, r)).is_err() { return; }
                ctx.request_repaint();
            });
        }
    }

    pub(super) fn on_spot_hits(&mut self, gen: u64, i: usize, r: Result<Vec<YtResult>, String>) {
        if gen != self.yt.spot.gen.load(Ordering::SeqCst) { return; }
        let Some(it) = self.yt.spot.items.get_mut(i) else { return };
        if !matches!(it.st, St::Searching) { return; }
        match r {
            Ok(h) => { it.hits = h; it.choose(0); it.st = St::Found; }
            Err(e) => it.st = St::Missing(if e == "No results." { "Nothing found on YouTube".into() } else { e }),
        }
        self.import_changed(8000);
    }

    fn search_one(&mut self, i: usize, query: String) {
        let gen = self.yt.spot.gen.load(Ordering::SeqCst);
        let Some(it) = self.yt.spot.items.get_mut(i) else { return };
        it.st = St::Searching;
        let q = if query.trim().is_empty() { query_for(&it.want) } else { query };
        let (w, tx, ctx) = (it.want.clone(), self.yt.tx.clone(), self.yt.ctx.clone());
        std::thread::spawn(move || { let r = look_up(&Key::of(&w), &q, None); let _ = tx.send(YtMsg::SpotHits(gen, i, r)); ctx.request_repaint(); });
    }

    fn approve(&mut self, i: usize) {
        let id = self.yt.next_id;
        let Some(it) = self.yt.spot.items.get_mut(i) else { return };
        if !matches!(it.st, St::Found | St::Failed(_)) { return; }
        let Some(hit) = it.hits.get(it.pick).cloned() else { return };
        it.st = St::Getting(id);
        let meta = it.meta.clone();
        // Used when YouTube keeps this one behind an age check. An explicit song is only replaced by another
        // explicit one: YouTube Music gives the censored version the same title.
        let others = it.hits.iter().filter(|h| h.id != hit.id && (h.explicit || !hit.explicit) && spotlink::same_sound(&it.want, &h.title, &h.channel, h.duration)).map(|h| h.id.clone()).collect();
        let want = Some(it.want.clone());
        self.yt.next_id += 1;
        self.yt.jobs.push(JobView { id, title: meta.title.clone(), pct: 0.0, stage: "Waiting" });
        let _ = self.yt.job_tx.send(Job { id, video_id: hit.id, meta, root: PathBuf::new(), waiting: true, phone: false, want, others, login: self.yt_login.clone() });
        if self.yt.spot.more == Some(i) { self.yt.spot.more = None; }
        self.import_changed(300);
    }

    // Moves waiting songs into the music folder, one after the other in the background, and from there into
    // the library (on_wait_saved).
    fn save_songs(&mut self, songs: Vec<(PathBuf, Meta)>, replace: bool) {
        let root = PathBuf::from(self.music_root.trim());
        if root.as_os_str().is_empty() { self.toast("Choose a music folder in Settings > YouTube first."); return; }
        let jobs: Vec<Saving> = songs.into_iter()
            .filter(|(p, m)| !self.yt.spot.saving.contains(p) && !m.title.trim().is_empty() && !m.album.trim().is_empty())
            .map(|(path, meta)| Saving { path, meta, root: root.clone(), replace }).collect();
        if jobs.is_empty() { return; }
        for j in &jobs { self.yt.spot.saving.insert(j.path.clone()); }
        let (tx, ctx) = (self.yt.tx.clone(), self.yt.ctx.clone());
        std::thread::spawn(move || for j in jobs {
            let r = store(&j);
            if tx.send(YtMsg::WaitSaved(j.path, j.meta.title.trim().to_string(), r)).is_err() { return; }
            ctx.request_repaint();
        });
    }

    pub(super) fn on_wait_saved(&mut self, path: PathBuf, title: String, r: Result<(PathBuf, Option<PathBuf>), String>) {
        self.yt.spot.saving.remove(&path);
        match r {
            Ok((dest, cover)) => {
                self.yt.spot.waiting.retain(|w| w.path != path);
                let (_, on_server, _) = self.add_song_quiet(&dest, cover);
                self.yt.spot.changed.push((dest, if on_server { "Modified" } else { "Created" }));
                self.yt.spot.saved += 1;
                // Many at once: written now and then, so closing half way loses nothing.
                if self.yt.spot.saved % 20 == 0 { self.library.save(); }
            }
            Err(e) => self.yt.spot.save_err = e,
        }
        // Saved and announced once, after the last one.
        if !self.yt.spot.saving.is_empty() { return; }
        let n = std::mem::take(&mut self.yt.spot.saved);
        let err = std::mem::take(&mut self.yt.spot.save_err);
        let changed = std::mem::take(&mut self.yt.spot.changed);
        if n > 0 {
            self.library.save();
            self.browse_cache = None;
            let server = self.has_jellyfin();
            if server { self.notify_server(changed); }
            let what = if n == 1 { format!("\"{title}\"") } else { format!("{n} songs") };
            let later = if server { ". New songs show up when Jellyfin adds them (usually within a minute or two)" } else { "" };
            self.toast(if err.is_empty() { format!("Saved {what}{later}") } else { format!("Saved {what}. {err}") });
        } else { self.toast(err); }
        self.drop_finished_import();
    }

    // ---------------------------------------------------------------------------------------------
    // The page

    pub(super) fn spotify_page(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let (mut go, mut csv) = (false, false);
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 260.0).max(160.0);
            let te = ui.add(egui::TextEdit::singleline(&mut self.yt.spot.link).hint_text("Paste a Spotify playlist link").desired_width(w));
            if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { go = true; }
            if self.yt.spot.loading { ui.spinner(); }
            else if ui.add(cards::main_button("Find songs")).clicked() { go = true; }
            if ui.add(cards::small_button("Open CSV...")).on_hover_text("For playlists with more than 100 songs, or private ones: export the playlist to a CSV file (Exportify does this) and open it here.").clicked() { csv = true; }
        });
        if go { self.start_import(); }
        if csv { self.open_csv(); }
        if !self.yt.spot.error.is_empty() { ui.label(egui::RichText::new(&self.yt.spot.error).color(RED)); }
        ui.add_space(6.0);
        self.my_songs_search(ctx, ui);
        ui.add_space(8.0);

        let mut acts: Vec<Act> = Vec::new();
        let mut wacts: Vec<WaitAct> = Vec::new();
        egui::ScrollArea::vertical().id_salt("spot_scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(ui.available_width() - 14.0);
            if self.yt.spot.items.is_empty() && self.yt.spot.waiting.is_empty() {
                if !self.yt.spot.done_note.is_empty() { ui.label(egui::RichText::new(&self.yt.spot.done_note).size(15.0).color(crate::theme::text())); ui.add_space(6.0); }
                if !self.yt.spot.loading {
                    ui.label(egui::RichText::new("Wulfify finds the songs you don't have yet on YouTube. You approve or deny each one, and check its details before it joins your library. The playlist has to be public.").color(crate::theme::muted()));
                }
                return;
            }
            self.import_lists(ui, &mut acts, &mut wacts);
        });

        self.yt.spot.page_seen = true;
        if !acts.is_empty() { self.import_changed(300); }
        for a in acts {
            match a {
                Act::Approve(i) => self.approve(i),
                Act::ApproveAll => { let l: Vec<usize> = (0..self.yt.spot.items.len()).filter(|i| self.yt.spot.items[*i].tab() == Tab::Ready).collect(); for i in l { self.approve(i); } }
                Act::RetryAll => { let l: Vec<usize> = (0..self.yt.spot.items.len()).filter(|i| matches!(self.yt.spot.items[*i].st, St::Failed(_))).collect(); for i in l { self.approve(i); } }
                Act::Edit(i) => if let Some(it) = self.yt.spot.items.get(i) { self.yt.spot.edit = Some(WaitEdit::new(For::Song(i), it.meta.clone())); },
                Act::Deny(i) => self.set_state(i, St::Denied),
                Act::HaveIt(i) => self.set_state(i, St::Owned),
                Act::Undo(i) => {
                    let again = match self.yt.spot.items.get_mut(i) {
                        // Denied: back to where it was. "Have" that isn't right: treated as missing from now on.
                        Some(it) => { it.maybe.clear(); if it.hits.is_empty() { true } else { it.st = St::Found; false } }
                        None => false,
                    };
                    if again { self.search_one(i, String::new()); }
                }
                Act::More(i) => {
                    if self.yt.spot.more == Some(i) { self.yt.spot.more = None; }
                    else { self.yt.spot.again = self.yt.spot.items.get(i).map(|it| query_for(&it.want)).unwrap_or_default(); self.yt.spot.more = Some(i); }
                }
                Act::Listen(id) => ctx.open_url(egui::OpenUrl::new_tab(format!("https://www.youtube.com/watch?v={id}"))),
                Act::Use(i, k) => {
                    // Picked by hand: that settles it.
                    if let Some(it) = self.yt.spot.items.get_mut(i) { it.choose(k); it.doubt.clear(); it.maybe.clear(); }
                    self.yt.spot.more = None;
                }
                Act::Search(i, q) => self.search_one(i, q),
            }
        }
        for a in wacts {
            match a {
                WaitAct::Save(p) => {
                    let l: Vec<(PathBuf, Meta)> = self.yt.spot.waiting.iter().filter(|w| w.path == p).map(|w| (w.path.clone(), w.meta.clone())).collect();
                    self.save_songs(l, false);
                }
                WaitAct::SaveAll => {
                    let l: Vec<(PathBuf, Meta)> = self.yt.spot.waiting.iter().map(|w| (w.path.clone(), w.meta.clone())).collect();
                    self.save_songs(l, false);
                }
                WaitAct::Edit(p) => self.edit_waiting(p),
                WaitAct::Remove(p) => {
                    if winsys::recycle(&p) || !p.exists() { self.yt.spot.waiting.retain(|w| w.path != p); self.toast("Moved to the Recycle Bin"); }
                    else { self.toast("Could not remove that file"); }
                }
            }
        }
        self.waiting_window(ctx);
    }

    // Every song there is to search: the library, and the downloads that wait for their details.
    fn list_my_songs(&mut self) {
        let mut seen: HashSet<(String, String, String)> = HashSet::new();
        let (mut songs, mut words) = (Vec::new(), Vec::new());
        for t in &self.library.tracks {
            // The same song on this PC and on the server is one song.
            if !seen.insert((t.title.to_lowercase(), t.artist.to_lowercase(), t.album.to_lowercase())) { continue; }
            words.push(spotlink::Words::new(&t.title, &t.artist, &t.album));
            let sub = if t.album.is_empty() { t.artist.clone() } else { format!("{}  \u{b7}  {}", t.artist, t.album) };
            songs.push(MySong { title: t.title.clone(), sub, cover: t.cover_path.clone(), dur: t.duration_secs, waiting: false });
        }
        for w in &self.yt.spot.waiting {
            words.push(spotlink::Words::new(&w.meta.title, &w.meta.artist, &w.meta.album));
            songs.push(MySong { title: w.meta.title.clone(), sub: w.meta.artist.clone(), cover: None, dur: 0.0, waiting: true });
        }
        let count = (self.library.tracks.len(), self.yt.spot.waiting.len());
        let m = &mut self.yt.spot.mine;
        m.songs = songs;
        m.words = words;
        m.count = count;
    }

    // Type a song's name to see what is in the library already; the matches drop down under the box.
    fn my_songs_search(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let te = ui.add(egui::TextEdit::singleline(&mut self.yt.spot.mine.query).hint_text("Do I have it? Search your songs").desired_width((ui.available_width() - 14.0).min(520.0)));
        if (te.has_focus() || te.lost_focus()) && ctx.input(|i| i.key_pressed(egui::Key::Escape)) { self.yt.spot.mine.query.clear(); te.surrender_focus(); }
        if te.gained_focus() || te.changed() { self.yt.spot.mine.open = true; }
        if self.yt.spot.mine.query.trim().is_empty() { self.yt.spot.mine.open = false; }
        if !self.yt.spot.mine.open { return; }
        let changed = self.yt.spot.mine.count != (self.library.tracks.len(), self.yt.spot.waiting.len());
        if te.gained_focus() || changed || self.yt.spot.mine.songs.is_empty() { self.list_my_songs(); }
        if te.gained_focus() || te.changed() || changed {
            let m = &mut self.yt.spot.mine;
            m.found = spotlink::find_songs(&m.query, &m.words);
        }

        const ROW: f32 = 50.0;
        let m = std::mem::take(&mut self.yt.spot.mine);
        let n = m.found.len();
        let top = te.rect.bottom() + 6.0;
        let room = (ctx.screen_rect().bottom() - top - 110.0).max(ROW * 2.0);
        let list_h = (n as f32 * ROW).min(ROW * 7.0).min(room);
        let size = egui::vec2(te.rect.width().max(300.0), 44.0 + if n > 0 { list_h + 8.0 } else { 0.0 });
        let rect = egui::Rect::from_min_size(egui::pos2(te.rect.left(), top), size);
        egui::Area::new("my_songs_found".into()).order(egui::Order::Foreground).fixed_pos(rect.min).movable(false).show(ctx, |ui| {
            let (r, bg) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
            crate::no_hand(ctx, bg.id);
            ui.painter().add(crate::glass_shape(ctx, r, 14.0));
            let head = match n { 0 => "You don't have a song like that".to_string(), 1 => "1 song you have".to_string(), n => format!("{n} songs you have") };
            ui.painter().text(egui::pos2(r.left() + 14.0, r.top() + 22.0), egui::Align2::LEFT_CENTER, head, egui::FontId::proportional(13.0), crate::theme::muted());
            if n == 0 { return; }
            let list = egui::Rect::from_min_size(r.min + egui::vec2(14.0, 40.0), egui::vec2(size.x - 20.0, list_h));
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(list), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                // A different search starts at the top again.
                egui::ScrollArea::vertical().id_salt(("my_songs", &m.query)).max_height(list_h).auto_shrink([false, false]).show_rows(ui, ROW, n, |ui, rows| {
                    for k in rows {
                        let s = &m.songs[m.found[k]];
                        let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width() - 12.0, ROW), egui::Sense::hover());
                        let c = egui::Rect::from_min_size(egui::pos2(row.left(), row.center().y - 20.0), egui::vec2(40.0, 40.0));
                        match s.cover.as_ref().and_then(|p| self.cover_tex_small(ctx, p)) {
                            Some(id) => egui::Image::new(egui::load::SizedTexture::new(id, c.size())).rounding(egui::Rounding::same(6.0)).paint_at(ui, c),
                            None => { ui.painter().rect_filled(c, 6.0, crate::theme::controls_dark()); }
                        }
                        let inner = egui::Rect::from_min_max(egui::pos2(row.left() + 52.0, row.top()), row.max);
                        song_text(ui, inner, if s.waiting { 90.0 } else { 48.0 }, &s.title, &s.sub, None);
                        let (end, col) = if s.waiting { ("Add details".to_string(), AMBER) } else if s.dur > 0.0 { (fmt_dur(s.dur), crate::theme::muted()) } else { continue };
                        ui.painter().text(egui::pos2(row.right(), row.center().y), egui::Align2::RIGHT_CENTER, end, egui::FontId::proportional(12.0), col);
                    }
                });
            });
        });
        self.yt.spot.mine = m;
        // A click anywhere else closes it; clicking the box opens it again.
        if ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().map_or(false, |p| !rect.contains(p) && !te.rect.contains(p))) { self.yt.spot.mine.open = false; }
    }

    fn set_state(&mut self, i: usize, st: St) {
        if let Some(it) = self.yt.spot.items.get_mut(i) { it.st = st; it.trim(); }
        self.import_changed(300);
        if self.yt.spot.more == Some(i) { self.yt.spot.more = None; }
    }

    // Every song of the playlist is in exactly one of the tabs (or still being looked up).
    fn import_lists(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>, wacts: &mut Vec<WaitAct>) {
        let count = |t: Tab| self.yt.spot.items.iter().filter(|i| i.tab() == t).count();
        let (ready, check, loading, have, denied, looking, done) = (count(Tab::Ready), count(Tab::Check), count(Tab::Loading), count(Tab::Have), count(Tab::Denied), count(Tab::Looking), count(Tab::Done));
        let details = self.yt.spot.waiting.len();
        let total = self.yt.spot.items.len();
        if total > 0 {
            ui.label(egui::RichText::new(if self.yt.spot.name.is_empty() { "Playlist" } else { self.yt.spot.name.as_str() }).size(18.0).family(crate::bold_family()));
            let mut line = format!("{} songs. You have {have}, {} are missing", total + self.yt.spot.repeats, total - have);
            if self.yt.spot.repeats > 0 { line.push_str(&format!(", {} in it twice", self.yt.spot.repeats)); }
            if done > 0 { line.push_str(&format!(", {done} downloaded")); }
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(line).size(13.0).color(crate::theme::muted()));
                if looking > 0 { ui.add(egui::Spinner::new().size(14.0)); ui.label(egui::RichText::new(format!("Finding {looking} on YouTube")).size(13.0).color(crate::theme::text())); }
            });
            if self.yt.spot.cut { ui.label(egui::RichText::new("Spotify only shares the first 100 songs of a playlist this way. For the rest, export it to a CSV file and use Open CSV.").size(13.0).color(AMBER)); }
            ui.add_space(6.0);
        }
        // Tabs that would be empty are left out, except the first two.
        let tabs: Vec<(Tab, String)> = [
            (Tab::Ready, "Ready", ready), (Tab::Check, "Check", check), (Tab::Loading, "Downloading", loading),
            (Tab::Details, "Add details", details), (Tab::Have, "You have", have), (Tab::Denied, "Denied", denied),
        ].into_iter().filter(|(t, _, n)| *n > 0 || (total > 0 && matches!(t, Tab::Ready | Tab::Check))).map(|(t, name, n)| (t, format!("{name} {n}"))).collect();
        let mut sel = tabs.iter().position(|(t, _)| *t == self.yt.spot.tab).unwrap_or_else(|| tabs.iter().position(|(t, _)| *t == Tab::Details).filter(|_| total == 0 || ready + check + looking == 0).unwrap_or(0));
        let names: Vec<&str> = tabs.iter().map(|(_, n)| n.as_str()).collect();
        let was = sel;
        cards::choice(ui, "spot_tabs", &mut sel, &names);
        if was != sel { self.yt.spot.more = None; }
        let tab = tabs.get(sel).map(|(t, _)| *t).unwrap_or_default();
        self.yt.spot.tab = tab;
        ui.add_space(8.0);
        let about = match tab {
            Tab::Ready => "You don't have these, and a match was found. Download them, or press Edit to change the details first.",
            Tab::Check => "You might have these already, or the match may be the wrong one. Have a look before downloading.",
            Tab::Loading => "Two at a time. Finished songs move to Add details.",
            Tab::Details => "Downloaded, but not in All tracks yet. Saving a song moves it to your music folder.",
            Tab::Have => "Already in your library, so there is nothing to do.",
            _ => "You said no to these.",
        };
        ui.horizontal(|ui| {
            if tab == Tab::Ready && ready > 1 && ui.add(cards::main_button(&format!("Download all {ready}"))).clicked() { acts.push(Act::ApproveAll); }
            if tab == Tab::Check {
                let failed = self.yt.spot.items.iter().filter(|i| matches!(i.st, St::Failed(_))).count();
                if failed > 1 && ui.add(cards::main_button(&format!("Try {failed} failed again"))).clicked() { acts.push(Act::RetryAll); }
            }
            if tab == Tab::Details {
                let full = self.yt.spot.waiting.iter().filter(|w| !w.meta.album.trim().is_empty() && !self.yt.spot.saving.contains(&w.path)).count();
                if full > 1 && ui.add(cards::main_button(&format!("Save all {full}"))).on_hover_text("Keeps the details as they are shown here. Songs without an album are left.").clicked() { wacts.push(WaitAct::SaveAll); }
            }
            ui.label(egui::RichText::new(about).size(13.0).color(crate::theme::muted()));
        });
        ui.add_space(8.0);
        if tab == Tab::Details { self.waiting_list(ui, wacts); return; }
        let rows: Vec<usize> = (0..total).filter(|i| self.yt.spot.items[*i].tab() == tab).collect();
        if rows.is_empty() {
            ui.label(egui::RichText::new(if looking > 0 { "Still looking..." } else { "Nothing here." }).color(crate::theme::muted()));
            return;
        }
        cards::card(ui, |ui| for i in rows { self.import_row(ui, i, acts); });
    }

    fn waiting_list(&mut self, ui: &mut egui::Ui, acts: &mut Vec<WaitAct>) {
        let mut ask: Vec<PathBuf> = Vec::new();
        // Rows a little outside the list keep their cover, so scrolling back and forth stays smooth.
        let near = ui.clip_rect().expand(600.0);
        let editing = match &self.yt.spot.edit { Some(WaitEdit { of: For::File(p), .. }) => Some(p.clone()), _ => None };
        cards::card(ui, |ui| for w in &mut self.yt.spot.waiting {
            let (rect, inner) = song_row(ui);
            if !ui.is_rect_visible(rect) {
                if w.asked && !near.intersects(rect) && editing.as_ref() != Some(&w.path) { w.tex = None; w.asked = false; }
                continue;
            }
            if !w.asked { w.asked = true; ask.push(w.path.clone()); }
            paint_cover(ui, rect, w.tex.as_ref());
            let has = !w.meta.album.trim().is_empty();
            let sub = if has { format!("{}  \u{b7}  {}{}", w.meta.artist, w.meta.album, if w.meta.year.is_empty() { String::new() } else { format!(" ({})", w.meta.year) }) } else { w.meta.artist.clone() };
            song_text(ui, inner, 190.0, &w.meta.title, &sub, if has { None } else { Some(("Needs an album", AMBER)) });
            right_side(ui, inner, |ui| {
                if self.yt.spot.saving.contains(&w.path) { ui.spinner(); return; }
                if has && ui.add(cards::main_button("Save")).clicked() { acts.push(WaitAct::Save(w.path.clone())); }
                let b = if has { cards::small_button("Edit") } else { cards::main_button("Edit") };
                if ui.add(b).clicked() { acts.push(WaitAct::Edit(w.path.clone())); }
                if crate::flat_icon_button(ui, "trash", 28.0).on_hover_text("Remove this download").clicked() { acts.push(WaitAct::Remove(w.path.clone())); }
            });
        });
        self.ask_wait_covers(ask);
    }

    fn import_row(&mut self, ui: &mut egui::Ui, i: usize, acts: &mut Vec<Act>) {
        let (rect, inner) = song_row(ui);
        let open = self.yt.spot.more == Some(i);
        if !ui.is_rect_visible(rect) && !open { return; }
        let hit = self.yt.spot.items[i].hits.get(self.yt.spot.items[i].pick).cloned();
        if let Some(h) = &hit { self.want_thumb(&h.id); }
        let it = &self.yt.spot.items[i];
        paint_cover(ui, rect, hit.as_ref().and_then(|h| self.yt.thumbs.get(&h.id)));
        let mut sub = it.meta.artist.clone();
        if !it.meta.album.is_empty() { sub.push_str(&format!("  \u{b7}  {}", it.meta.album)); }
        if it.want.dur > 0.0 { sub.push_str(&format!("  \u{b7}  {}", fmt_dur(it.want.dur))); }
        let muted = crate::theme::muted();
        let extra: Option<(String, egui::Color32)> = match (&it.st, &hit) {
            (St::Found, Some(_)) if !it.maybe.is_empty() => Some((format!("You may have it: {}", it.maybe), AMBER)),
            (St::Found, Some(h)) => {
                let by = h.channel.trim_end_matches(" - Topic").trim();
                let mut found = h.title.clone();
                if !by.is_empty() { found.push_str(&format!(" by {by}")); }
                if h.duration > 0.0 { found.push_str(&format!(", {}", fmt_dur(h.duration))); }
                Some(if it.doubt.is_empty() { (format!("Found: {found}"), muted) } else { (format!("Found: {found} ({})", it.doubt), AMBER) })
            }
            (St::Missing(e), _) => Some((e.lines().last().unwrap_or("").to_string(), AMBER)),
            (St::Failed(e), _) => Some((format!("Download failed: {}", e.lines().last().unwrap_or("")), RED)),
            (St::Getting(id), _) => Some((self.yt.jobs.iter().find(|j| j.id == *id).map(|j| if j.stage == NO_NET { "Waiting for the internet".to_string() } else if j.pct > 0.0 { format!("{} {:.0} %", j.stage, j.pct * 100.0) } else { "Waiting its turn".into() }).unwrap_or_default(), muted)),
            _ => None,
        };
        let tab = it.tab();
        let btn_w = match tab { Tab::Ready => 330.0, Tab::Check => 370.0, Tab::Have | Tab::Denied => 130.0, _ => 20.0 };
        song_text(ui, inner, btn_w, &it.meta.title, &sub, extra.as_ref().map(|(s, c)| (s.as_str(), *c)));
        right_side(ui, inner, |ui| match &it.st {
            St::Found | St::Failed(_) if hit.is_some() => {
                if ui.add(cards::main_button(if matches!(it.st, St::Failed(_)) { "Try again" } else { "Download" })).clicked() { acts.push(Act::Approve(i)); }
                if ui.add(cards::small_button("Edit")).on_hover_text("Change its details before it downloads").clicked() { acts.push(Act::Edit(i)); }
                if !it.maybe.is_empty() && ui.add(cards::small_button("I have it")).clicked() { acts.push(Act::HaveIt(i)); }
                if ui.add(cards::small_button("Other")).on_hover_text("Pick another result, or search with other words").clicked() { acts.push(Act::More(i)); }
                if ui.add(cards::small_button("Deny")).clicked() { acts.push(Act::Deny(i)); }
                if crate::flat_icon_button(ui, "play", 28.0).on_hover_text("Listen on YouTube in your browser").clicked() { if let Some(h) = &hit { acts.push(Act::Listen(h.id.clone())); } }
            }
            St::Found | St::Failed(_) | St::Missing(_) => {
                if ui.add(cards::small_button("Search again")).clicked() { acts.push(Act::More(i)); }
                if ui.add(cards::small_button("Deny")).clicked() { acts.push(Act::Deny(i)); }
            }
            St::Denied => { if ui.add(cards::small_button("Undo")).clicked() { acts.push(Act::Undo(i)); } }
            St::Owned => { if ui.add(cards::small_button("Find anyway")).on_hover_text("If this is a different song or version").clicked() { acts.push(Act::Undo(i)); } }
            _ => {}
        });
        if !open || !matches!(tab, Tab::Ready | Tab::Check) { return; }
        // Other results, and a search with your own words.
        let hits = self.yt.spot.items[i].hits.clone();
        let pick = self.yt.spot.items[i].pick;
        for (k, h) in hits.iter().enumerate() {
            if k == pick { continue; }
            self.want_thumb(&h.id);
            let (r, inn) = song_row(ui);
            let inn = egui::Rect::from_min_max(inn.min + egui::vec2(36.0, 0.0), inn.max);
            paint_cover(ui, r.translate(egui::vec2(36.0, 0.0)), self.yt.thumbs.get(&h.id));
            let mut sub = h.channel.trim_end_matches(" - Topic").to_string();
            if h.duration > 0.0 { sub.push_str(&format!("  \u{b7}  {}", fmt_dur(h.duration))); }
            song_text(ui, inn, 150.0, &h.title, &sub, None);
            right_side(ui, inn, |ui| {
                if ui.add(cards::small_button("Use this")).clicked() { acts.push(Act::Use(i, k)); }
                if crate::flat_icon_button(ui, "play", 28.0).on_hover_text("Listen on YouTube in your browser").clicked() { acts.push(Act::Listen(h.id.clone())); }
            });
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(36.0);
            let te = ui.add(egui::TextEdit::singleline(&mut self.yt.spot.again).desired_width((ui.available_width() - 110.0).max(120.0)));
            let enter = te.lost_focus() && ui.input(|x| x.key_pressed(egui::Key::Enter));
            if ui.add(cards::small_button("Search")).clicked() || enter { acts.push(Act::Search(i, self.yt.spot.again.clone())); }
        });
        ui.add_space(12.0);
    }

    fn want_thumb(&mut self, id: &str) {
        if self.yt.thumbs.contains_key(id) || self.yt.thumb_req.contains(id) { return; }
        // Scrolling through hundreds of songs should not keep all their covers.
        if self.yt.thumbs.len() > 150 { self.yt.thumbs = HashMap::new(); self.yt.thumb_req = HashSet::new(); }
        self.yt.thumb_req.insert(id.to_string());
        let _ = self.yt.thumb_tx.send((self.yt.thumb_gen.load(Ordering::SeqCst), id.to_string()));
    }

    // ---------------------------------------------------------------------------------------------
    // Details of a waiting song

    fn edit_waiting(&mut self, path: PathBuf) {
        if let Some(w) = self.yt.spot.waiting.iter().find(|w| w.path == path) {
            self.yt.spot.edit = Some(WaitEdit::new(For::File(path), w.meta.clone()));
        }
    }

    fn waiting_window(&mut self, ctx: &egui::Context) {
        let Some(mut e) = self.yt.spot.edit.take() else { return };
        let root = PathBuf::from(self.music_root.trim());
        if e.folder_for != e.meta.album {
            e.folder_for = e.meta.album.clone();
            e.folder_cover = if e.meta.album.trim().is_empty() { None } else { crate::library::sidecar_cover(&root.join(sanitize(&e.meta.album))) };
            // An album that is already there keeps its own cover, unless a picture was chosen.
            if !matches!(e.meta.cover, CoverChoice::File(_)) {
                e.meta.cover = match &e.folder_cover { Some(p) => CoverChoice::Folder(p.clone()), None => CoverChoice::Thumbnail };
            }
        }
        // Opened with "Save and next": its row may not be on screen.
        if let For::File(p) = &e.of {
            let mut ask = None;
            if let Some(w) = self.yt.spot.waiting.iter_mut().find(|w| w.path == *p && !w.asked) { w.asked = true; ask = Some(w.path.clone()); }
            self.ask_wait_covers(ask.into_iter().collect());
        }
        // A song that is still to be downloaded has nothing to move yet: its details are only kept.
        let file = match &e.of { For::File(p) => Some(p.clone()), For::Song(_) => None };
        let left = if file.is_some() { self.yt.spot.waiting.iter().filter(|w| !self.yt.spot.saving.contains(&w.path)).count() } else { 0 };
        let thumb: Option<(egui::TextureId, egui::Vec2)> = match &e.of {
            For::File(p) => self.yt.spot.waiting.iter().find(|w| w.path == *p).and_then(|w| w.tex.as_ref()),
            For::Song(i) => self.yt.spot.items.get(*i).and_then(|it| it.hits.get(it.pick)).and_then(|h| self.yt.thumbs.get(&h.id)),
        }.map(|t| (t.id(), t.size_vec2()));
        let mut open = true;
        let (mut save, mut next, mut cancel) = (false, false, false);
        egui::Window::new("Song details").open(&mut open).collapsible(false).resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0)).show(ctx, |ui| {
            ui.set_min_width(560.0);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    let (prev, _) = ui.allocate_exact_size(egui::vec2(160.0, 160.0), egui::Sense::hover());
                    let tex = match &e.meta.cover {
                        CoverChoice::Thumbnail => thumb,
                        CoverChoice::File(p) | CoverChoice::Folder(p) => { let p = p.clone(); self.cover_tex(ctx, &p).map(|id| (id, egui::Vec2::splat(1.0))) }
                    };
                    match tex {
                        Some((id, s)) => {
                            let fw = if s.x > s.y { s.y / s.x } else { 1.0 };
                            let uv = egui::Rect::from_min_max(egui::pos2((1.0 - fw) / 2.0, 0.0), egui::pos2((1.0 + fw) / 2.0, 1.0));
                            egui::Image::new(egui::load::SizedTexture::new(id, prev.size())).uv(uv).rounding(egui::Rounding::same(10.0)).paint_at(ui, prev);
                        }
                        None => { ui.painter().rect_filled(prev, 10.0, crate::theme::controls_dark()); }
                    }
                    ui.add_space(6.0);
                    if ui.radio(e.meta.cover == CoverChoice::Thumbnail, if file.is_some() { "Downloaded picture" } else { "Picture from YouTube" }).clicked() { e.meta.cover = CoverChoice::Thumbnail; }
                    if let Some(fc) = e.folder_cover.clone() {
                        if ui.radio(matches!(e.meta.cover, CoverChoice::Folder(_)), "Album folder cover").clicked() { e.meta.cover = CoverChoice::Folder(fc); }
                    }
                    if ui.button("Choose image...").clicked() {
                        if let Some(f) = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "webp"]).pick_file() { e.meta.cover = CoverChoice::File(f); }
                    }
                });
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    egui::Grid::new("wait_meta").num_columns(2).spacing(egui::vec2(10.0, 8.0)).show(ui, |ui| {
                        let w = 300.0;
                        let m = &mut e.meta;
                        ui.label("Title"); ui.add(egui::TextEdit::singleline(&mut m.title).desired_width(w)); ui.end_row();
                        ui.label("Artist"); ui.add(egui::TextEdit::singleline(&mut m.artist).desired_width(w).hint_text("Separate artists with commas")); ui.end_row();
                        ui.label("Album"); ui.add(egui::TextEdit::singleline(&mut m.album).desired_width(w).hint_text("Also the folder name")); ui.end_row();
                        ui.label("Album artist"); ui.add(egui::TextEdit::singleline(&mut m.album_artist).desired_width(w).hint_text("Optional")); ui.end_row();
                        ui.label("Year"); ui.add(egui::TextEdit::singleline(&mut m.year).desired_width(80.0)); ui.end_row();
                        ui.label("Track no."); ui.add(egui::TextEdit::singleline(&mut m.track).desired_width(80.0).hint_text("Optional")); ui.end_row();
                    });
                });
            });
            ui.add_space(8.0);
            let ok = !e.meta.title.trim().is_empty() && (file.is_none() || !e.meta.album.trim().is_empty());
            let line = if file.is_none() {
                "Used when the song downloads. You can still change them afterwards. Without an album, it is filled in if YouTube Music knows it.".to_string()
            } else if ok {
                let dest = dest_path(&root, &e.meta);
                let exists = dest.exists();
                format!("Saves to {}{}", dest.display(), if exists { "  (replaces the existing file)" } else { "" })
            } else { "Title and album are needed (the album is the folder name).".into() };
            ui.label(egui::RichText::new(line).size(12.0).color(crate::theme::muted()));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if left > 1 && ui.add_enabled(ok, crate::primary_button("Save and next")).clicked() { save = true; next = true; }
                let b = if left > 1 { crate::secondary_button("Save") } else { crate::primary_button("Save") };
                if ui.add_enabled(ok, b).clicked() { save = true; }
                if ui.add(crate::secondary_button("Cancel")).clicked() { cancel = true; }
            });
        });
        if save {
            match e.of {
                For::Song(i) => if let Some(it) = self.yt.spot.items.get_mut(i) { it.meta = e.meta; it.edited = true; self.import_changed(300); },
                For::File(p) => {
                    let at = self.yt.spot.waiting.iter().position(|w| w.path == p).unwrap_or(0);
                    if let Some(w) = self.yt.spot.waiting.get_mut(at) { w.meta = e.meta.clone(); }
                    self.save_songs(vec![(p, e.meta)], true);
                    if next {
                        // The next one down the list that isn't being saved already.
                        let n = self.yt.spot.waiting.len();
                        let p = (1..=n).map(|k| &self.yt.spot.waiting[(at + k) % n]).find(|w| !self.yt.spot.saving.contains(&w.path)).map(|w| w.path.clone());
                        if let Some(p) = p { self.edit_waiting(p); }
                    }
                }
            }
            return;
        }
        if open && !cancel { self.yt.spot.edit = Some(e); }
    }
}

fn now_id() -> u128 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0) }

// Space for one song: (the whole row, the part right of the cover).
fn song_row(ui: &mut egui::Ui) -> (egui::Rect, egui::Rect) {
    let y = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), y, egui::Stroke::new(1.0_f32, crate::theme::border(16)));
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 72.0), egui::Sense::hover());
    (rect, egui::Rect::from_min_max(egui::pos2(rect.left() + 66.0, rect.top()), rect.max))
}

fn paint_cover(ui: &egui::Ui, row: egui::Rect, tex: Option<&egui::TextureHandle>) {
    let r = egui::Rect::from_min_size(egui::pos2(row.left(), row.center().y - 26.0), egui::vec2(52.0, 52.0));
    match tex {
        Some(t) => {
            // The middle square of a wide thumbnail.
            let s = t.size_vec2();
            let fw = if s.x > s.y { s.y / s.x } else { 1.0 };
            let uv = egui::Rect::from_min_max(egui::pos2((1.0 - fw) / 2.0, 0.0), egui::pos2((1.0 + fw) / 2.0, 1.0));
            egui::Image::new(egui::load::SizedTexture::new(t.id(), r.size())).uv(uv).rounding(egui::Rounding::same(8.0)).paint_at(ui, r);
        }
        None => { ui.painter().rect_filled(r, 8.0, crate::theme::controls_dark()); }
    }
}

// Title, artist and an optional third line, cut off before the buttons (`btn_w` wide).
fn song_text(ui: &egui::Ui, inner: egui::Rect, btn_w: f32, title: &str, sub: &str, extra: Option<(&str, egui::Color32)>) {
    let clip = egui::Rect::from_min_max(inner.min, egui::pos2((inner.right() - btn_w).max(inner.left() + 60.0), inner.bottom()));
    let p = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
    let c = inner.center().y;
    let (y1, y2) = if extra.is_some() { (c - 19.0, c) } else { (c - 10.0, c + 10.0) };
    p.text(egui::pos2(inner.left(), y1), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(15.0), crate::theme::text());
    p.text(egui::pos2(inner.left(), y2), egui::Align2::LEFT_CENTER, sub, egui::FontId::proportional(13.0), crate::theme::muted());
    if let Some((s, col)) = extra { p.text(egui::pos2(inner.left(), c + 19.0), egui::Align2::LEFT_CENTER, s, egui::FontId::proportional(12.0), col); }
}

fn right_side(ui: &mut egui::Ui, inner: egui::Rect, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| { ui.spacing_mut().item_spacing.x = 7.0; add(ui) });
}
