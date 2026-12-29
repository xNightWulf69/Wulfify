// Keeps a playlist import across restarts, and out of memory when it is done.
//
// - Every change is written to <app data>\\import.json shortly after it happens.
// - On the next start the import carries on: songs still being looked for are looked for again, and approved
//   downloads continue. A song that was downloading when Wulfify closed starts over from nothing.
// - What a cut-off download or copy leaves behind is deleted on every start.
// - Once every song has been saved, denied or was there already, the list, covers and file are dropped.

use super::*;
use serde::{Deserialize, Serialize};
use std::io::{Seek, SeekFrom};

#[derive(Serialize, Deserialize)]
struct KeptSong { want: Want, meta: Meta, edited: bool, st: String, note: String, hits: Vec<YtResult>, pick: usize, maybe: String }

#[derive(Serialize, Deserialize)]
struct Kept { name: String, cut: bool, repeats: usize, songs: Vec<KeptSong> }

// An import read back from the last run. `go`: the approved songs that still have to be downloaded.
pub struct Resumed { name: String, cut: bool, repeats: usize, items: Vec<Item>, go: Vec<usize> }

fn kept_path() -> PathBuf { data_dir().join("import.json") }

// Writes the file, or deletes it (None). Saves overlap, so an older one never replaces a newer one.
fn write_kept(seq: u64, k: Option<Kept>) {
    static LAST: Mutex<u64> = Mutex::new(0);
    let Ok(mut last) = LAST.lock() else { return };
    if seq <= *last { return; }
    *last = seq;
    let path = kept_path();
    let Some(k) = k else { let _ = std::fs::remove_file(&path); return };
    let _ = std::fs::create_dir_all(data_dir());
    let part = path.with_extension("part");
    if serde_json::to_vec(&k).ok().map_or(false, |b| std::fs::write(&part, b).is_ok()) { let _ = std::fs::rename(&part, &path); }
}

// Is this .m4a all there? Its parts say how long they are, which has to add up to the size of the file.
pub(super) fn whole_file(path: &Path) -> bool {
    let check = || -> std::io::Result<bool> {
        let mut f = std::fs::File::open(path)?;
        let len = f.metadata()?.len();
        let (mut at, mut index, mut sound) = (0u64, false, false);
        while at < len {
            if len - at < 8 { return Ok(false); }
            f.seek(SeekFrom::Start(at))?;
            let mut h = [0u8; 8];
            f.read_exact(&mut h)?;
            let mut size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
            if size == 1 { let mut big = [0u8; 8]; f.read_exact(&mut big)?; size = u64::from_be_bytes(big); }
            if size == 0 { size = len - at; }
            if size < 8 || size > len - at { return Ok(false); }
            index |= &h[4..] == b"moov";
            sound |= &h[4..] == b"mdat";
            at += size;
        }
        Ok(index && sound)
    };
    check().unwrap_or(false)
}

// The video id in the name of a waiting song.
fn id_of(path: &Path) -> Option<String> {
    let s = path.file_stem()?.to_string_lossy().to_string();
    let s = s.strip_suffix(']')?;
    s.rfind(" [").map(|i| s[i + 2..].to_string())
}

// Leftovers of downloads that were cut off. `first`: the first download of this run; older ones are done for.
// `root`: the music folder, when an import was busy moving songs into it.
fn clean_leftovers(first: u64, root: Option<PathBuf>) {
    for e in std::fs::read_dir(tmp_dir()).into_iter().flatten().flatten() {
        let old = e.file_name().to_string_lossy().split('.').next().and_then(|n| n.parse::<u64>().ok()).map_or(true, |n| n < first);
        if old { let _ = std::fs::remove_file(e.path()); }
    }
    for album in root.iter().filter_map(|r| std::fs::read_dir(r).ok()).flatten().flatten().filter(|e| e.path().is_dir()) {
        for e in std::fs::read_dir(album.path()).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().ends_with(".wulfify-part") { let _ = std::fs::remove_file(e.path()); }
        }
    }
}

fn read_back(lib: &[(String, String, f64)]) -> Option<Resumed> {
    let kept: Kept = serde_json::from_slice(&std::fs::read(kept_path()).ok()?).ok()?;
    let (mut here, mut bad): (HashSet<String>, HashSet<String>) = (HashSet::new(), HashSet::new());
    for p in std::fs::read_dir(waiting_dir()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().map_or(false, |x| x == "m4a")) {
        let ok = whole_file(&p);
        if !ok { let _ = std::fs::remove_file(&p); }
        if let Some(id) = id_of(&p) { if ok { here.insert(id); } else { bad.insert(id); } }
    }
    let mut lib_keys: Option<Vec<Key>> = None;
    let mut go = Vec::new();
    let items = kept.songs.into_iter().enumerate().map(|(i, s)| {
        let key = Key::of(&s.want);
        let id = s.hits.get(s.pick).map(|h| h.id.clone()).unwrap_or_default();
        let mut st = match s.st.as_str() {
            "have" => St::Owned,
            "found" if !id.is_empty() => St::Found,
            "missing" => St::Missing(s.note.clone()),
            "denied" => St::Denied,
            // These failed on something an update has fixed since.
            "failed" if !id.is_empty() && (s.note.contains("ffprobe") || s.note.contains("confirm your age")) => { go.push(i); St::Found }
            "failed" if !id.is_empty() => St::Failed(s.note.clone()),
            "get" | "saved" if !id.is_empty() => St::Saved,
            _ => St::Searching,
        };
        // Downloaded, or saved to the library after that? Otherwise it is downloaded (again).
        if matches!(st, St::Saved) && !here.contains(&id) {
            let mine = Key::new(&s.meta.title, &s.meta.artist, s.want.dur);
            let keys = lib_keys.get_or_insert_with(|| lib.iter().map(|(t, a, d)| Key::new(t, a, *d)).collect());
            let there = keys.iter().any(|l| spotlink::have(&key, l) == Have::Yes || spotlink::have(&mine, l) == Have::Yes);
            // Saved before the restart and not here any more: the details were changed a lot, or it was removed.
            if bad.contains(&id) || (!there && s.st == "get") { st = St::Found; go.push(i); }
        }
        let mut it = Item { key, want: s.want, meta: s.meta, edited: s.edited, st, hits: s.hits, pick: s.pick, doubt: String::new(), maybe: s.maybe };
        // Picked by hand means no doubts, which is kept as "ok".
        if s.st == "found" && s.note != "ok" { let (k, e) = (it.pick, it.edited); it.edited = true; it.choose(k); it.edited = e; }
        it
    }).collect();
    Some(Resumed { name: kept.name, cut: kept.cut, repeats: kept.repeats, items, go })
}

impl Item {
    // Settled: only the result that was used is still worth keeping.
    pub(super) fn trim(&mut self) {
        if self.pick < self.hits.len() { let h = self.hits.swap_remove(self.pick); self.hits = vec![h]; } else { self.hits = Vec::new(); }
        self.pick = 0;
        self.maybe = String::new();
    }
}

impl WulfifyApp {
    // Something about the import changed: write it down within this many milliseconds.
    pub(super) fn import_changed(&mut self, within: u64) {
        let at = Instant::now() + Duration::from_millis(within);
        self.yt.spot.save_at = Some(self.yt.spot.save_at.map_or(at, |a| a.min(at)));
    }

    // Writes the import when it is time to (`now`: Wulfify is closing, so right away).
    pub(crate) fn keep_import(&mut self, now: bool) {
        // Songs that moved into the music folder since the library was last written.
        if now && self.yt.spot.saved > 0 { self.library.save_and_wait(); }
        let Some(at) = self.yt.spot.save_at else { return };
        let left = at.saturating_duration_since(Instant::now());
        if !now && !left.is_zero() { self.yt.ctx.request_repaint_after(left); return; }
        self.yt.spot.save_at = None;
        if self.yt.spot.items.is_empty() { return; }
        let s = &mut self.yt.spot;
        let songs = s.items.iter().map(|i| {
            let (st, note) = match &i.st {
                St::Owned => ("have", ""), St::Searching => ("find", ""), St::Denied => ("denied", ""),
                St::Found => ("found", if i.doubt.is_empty() { "ok" } else { "" }),
                St::Missing(e) => ("missing", e.as_str()), St::Failed(e) => ("failed", e.as_str()),
                St::Getting(_) => ("get", ""), St::Saved => ("saved", ""),
            };
            KeptSong { want: i.want.clone(), meta: i.meta.clone(), edited: i.edited, st: st.into(), note: note.into(), hits: i.hits.clone(), pick: i.pick, maybe: i.maybe.clone() }
        }).collect();
        let k = Kept { name: s.name.clone(), cut: s.cut, repeats: s.repeats, songs };
        s.save_seq += 1;
        let seq = s.save_seq;
        if now { write_kept(seq, Some(k)); } else { std::thread::spawn(move || write_kept(seq, Some(k))); }
    }

    // Once per start: cleans up after a download that was cut off, and picks up an unfinished import.
    pub(crate) fn resume_import_once(&mut self) {
        if self.yt.spot.resume_tried { return; }
        self.yt.spot.resume_tried = true;
        let first = self.yt.next_id;
        let kept = kept_path().is_file();
        let root = Some(PathBuf::from(self.music_root.trim())).filter(|r| kept && !r.as_os_str().is_empty());
        let lib: Vec<(String, String, f64)> = if kept { self.library.tracks.iter().map(|t| (t.title.clone(), t.artist.clone(), t.duration_secs)).collect() } else { Vec::new() };
        let (tx, ctx) = (self.yt.tx.clone(), self.yt.ctx.clone());
        std::thread::spawn(move || {
            clean_leftovers(first, root);
            if let Some(r) = read_back(&lib) { let _ = tx.send(YtMsg::SpotResume(r)); ctx.request_repaint(); }
        });
    }

    pub(crate) fn on_spot_resume(&mut self, r: Resumed) {
        // Another playlist was opened already.
        if !self.yt.spot.items.is_empty() || self.yt.spot.loading { return; }
        let left = r.go.len();
        let s = &mut self.yt.spot;
        s.items = r.items;
        s.name = r.name;
        s.cut = r.cut;
        s.repeats = r.repeats;
        s.tab = if left > 0 { Tab::Loading } else { Tab::Ready };
        self.read_waiting_once();
        self.look_for_songs();
        for i in r.go { self.approve(i); }
        if left > 0 { self.toast(format!("Carrying on with your playlist: {left} {} left to download", if left == 1 { "song" } else { "songs" })); }
    }

    fn import_finished(&self) -> bool {
        let s = &self.yt.spot;
        !s.items.is_empty() && !s.loading && s.waiting_ready && s.arriving == 0 && s.waiting.is_empty() && s.saving.is_empty() && s.edit.is_none()
            && s.items.iter().all(|i| matches!(i.st, St::Owned | St::Denied | St::Saved))
    }

    // Every song is dealt with: lets go of the whole import (the list, results, covers and the file).
    pub(super) fn drop_finished_import(&mut self) {
        if !self.import_finished() { return; }
        let s = &mut self.yt.spot;
        let n = s.items.iter().filter(|i| matches!(i.st, St::Saved)).count();
        s.done_note = match n { 0 => String::new(), 1 => "All done: 1 song from the playlist was dealt with.".into(), n => format!("All done: {n} songs from the playlist were dealt with.") };
        s.gen.fetch_add(1, Ordering::SeqCst);
        s.save_seq += 1;
        s.save_at = None;
        let seq = s.save_seq;
        std::thread::spawn(move || write_kept(seq, None));
        s.items = Vec::new();
        s.waiting = Vec::new();
        s.saving = HashSet::new();
        s.changed = Vec::new();
        s.name = String::new();
        s.link = String::new();
        s.again = String::new();
        s.more = None;
        s.cut = false;
        s.repeats = 0;
        s.mine = Mine::default();
        if s.open { self.yt.thumbs = HashMap::new(); self.yt.thumb_req = HashSet::new(); }
    }

    // The YouTube page is not showing: its covers and the search list are not needed.
    pub(crate) fn import_page_left(&mut self) {
        if !std::mem::take(&mut self.yt.spot.page_seen) { return; }
        self.yt.spot.mine = Mine::default();
        self.yt.spot.done_note = String::new();
        for w in &mut self.yt.spot.waiting { w.tex = None; w.asked = false; }
        self.drop_finished_import();
    }
}
