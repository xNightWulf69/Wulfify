// Songs picked on the phone (Wulfify Mobile > Add music), downloaded by this PC.
//
// The phone and the PC talk through Jellyfin, so neither has to reach the other and a request waits while
// the PC is off. Each side only writes its own record, so they never overwrite each other:
// - "wulfify-dlq-<phone>": the songs that phone still wants. The shared preferences list it as
//   "dq|<phone>" = the time it last changed.
// - "wulfify-dls": which PC does the downloading, when it was last there, and how each song is doing.
// The phone takes a song off its list when it has seen it is done, and then it is forgotten here too.
//
// Only one PC on the account does this: the one named in wulfify-dls, until it has been away a while.
// What was accepted is kept in <app data>\\phone_downloads.json, so a restart goes on where it was.

use super::*;
use serde::{Deserialize, Serialize};

const BEAT: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Song {
    id: String,
    video: String,
    title: String,
    artist: String,
    album: String,
    album_artist: String,
    year: String,
    track: String,
    // Leave out the parts that are not music.
    cut: bool,
    // What was looked for and other results that are the same song, for when YouTube won't give this one.
    want: Option<crate::spotlink::Want>,
    others: Vec<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Held { dev: String, song: Song, state: String, note: String }

#[derive(Default)]
pub struct Phone {
    loaded: bool,
    // A phone has used this at some point; without one nothing is ever sent.
    used: bool,
    // Is this PC the one that downloads? None = not known yet.
    host: Option<bool>,
    other: String,
    beat: Option<Instant>,
    asked: Option<Instant>,
    send_at: Option<Instant>,
    // Phones and when their list changed: on the server, and the last one read here.
    lists: Vec<(String, i64)>,
    seen: HashMap<String, i64>,
    held: Vec<Held>,
    jobs: HashMap<u64, String>,
    // Finished songs Jellyfin has not been told about yet.
    changed: Vec<(PathBuf, &'static str)>,
    told: Option<Instant>,
}

fn file() -> PathBuf { data_dir().join("phone_downloads.json") }

fn is_video_id(s: &str) -> bool { s.len() == 11 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') }

// The phone's list; None when it can't be read (then nothing is changed here).
fn read_list(body: &str) -> Option<Vec<Song>> {
    if body.trim().is_empty() { return Some(Vec::new()); }
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let songs: Vec<Song> = serde_json::from_value(v.get("songs")?.clone()).ok()?;
    Some(songs.into_iter().filter(|s| !s.id.is_empty()).collect())
}

impl Phone {
    // How the songs are doing, for wulfify-dls.
    fn report(&self) -> serde_json::Value {
        let m: serde_json::Map<String, serde_json::Value> = self.held.iter()
            .map(|h| (h.song.id.clone(), serde_json::json!({ "s": h.state, "e": h.note }))).collect();
        serde_json::Value::Object(m)
    }

    fn write(&self) {
        if self.held.is_empty() { let _ = std::fs::remove_file(file()); return; }
        let _ = std::fs::create_dir_all(data_dir());
        let part = file().with_extension("part");
        if serde_json::to_vec(&self.held).ok().map_or(false, |b| std::fs::write(&part, b).is_ok()) { let _ = std::fs::rename(&part, file()); }
    }

    fn touch(&mut self, within: u64) {
        let at = Instant::now() + Duration::from_millis(within);
        self.send_at = Some(self.send_at.map_or(at, |a| a.min(at)));
    }

    // The phone's list compared with what is held here: (new songs, download jobs that are not wanted any more).
    fn take_list(&mut self, dev: &str, songs: Vec<Song>) -> (Vec<String>, Vec<u64>) {
        let want: HashSet<String> = songs.iter().map(|s| s.id.clone()).collect();
        let gone: HashSet<String> = self.held.iter().filter(|h| h.dev == dev && !want.contains(&h.song.id)).map(|h| h.song.id.clone()).collect();
        self.held.retain(|h| !gone.contains(&h.song.id));
        let stop: Vec<u64> = self.jobs.iter().filter(|(_, s)| gone.contains(*s)).map(|(j, _)| *j).collect();
        let mut new = Vec::new();
        for s in songs {
            if self.held.iter().any(|h| h.song.id == s.id) { continue; }
            new.push(s.id.clone());
            self.held.push(Held { dev: dev.to_string(), song: s, state: "wait".into(), note: String::new() });
        }
        (new, stop)
    }
}

impl WulfifyApp {
    // The phones' entries of the shared preferences, each time those are read.
    pub(crate) fn on_phone_lists(&mut self, lists: Vec<(String, i64)>) {
        if !self.phone_downloads || lists.is_empty() { return; }
        self.yt.phone.used = true;
        self.yt.phone.lists = lists;
        let p = &self.yt.phone;
        if p.host != Some(true) || p.beat.map_or(true, |b| b.elapsed() > BEAT) { self.yt.phone.touch(0); } else { self.pull_phone_lists(); }
    }

    fn pull_phone_lists(&mut self) {
        let ask: Vec<(String, i64)> = self.yt.phone.lists.iter().filter(|(d, at)| self.yt.phone.seen.get(d) != Some(at)).cloned().collect();
        for (dev, at) in ask { self.phone_op(crate::server::PlaylistOp::PullPhone { dev, at }); }
    }

    fn phone_op(&mut self, op: crate::server::PlaylistOp) {
        self.push_pl(op);
        // The answer comes in on a frame, and an idle or hidden window has few of those.
        self.yt.phone.asked = Some(Instant::now());
    }

    // Did this PC get to be the one that downloads? `ok`: None = the server could not be reached.
    pub(crate) fn on_phone_host(&mut self, ok: Option<bool>, other: String) {
        self.yt.phone.asked = None;
        match ok {
            Some(true) => {
                self.yt.phone.host = Some(true);
                self.yt.phone.beat = Some(Instant::now());
                self.pull_phone_lists();
            }
            Some(false) => { self.yt.phone.host = Some(false); self.yt.phone.other = other; }
            None => self.yt.phone.touch(60_000),
        }
    }

    pub(crate) fn on_phone_songs(&mut self, dev: String, at: i64, body: String) {
        self.yt.phone.asked = None;
        if !self.phone_downloads || self.yt.phone.host != Some(true) { return; }
        let Some(songs) = read_list(&body) else { return };
        self.yt.phone.seen.insert(dev.clone(), at);
        let (new, stop) = self.yt.phone.take_list(&dev, songs);
        for j in stop {
            // One that is being downloaded right now is finished; one that waits its turn is dropped.
            if self.yt.jobs.iter().any(|v| v.id == j && v.stage == "Waiting") {
                if let Ok(mut c) = self.yt.cancelled.lock() { c.insert(j); }
                self.yt.jobs.retain(|v| v.id != j);
                self.yt.phone.jobs.remove(&j);
            }
        }
        for id in &new { self.start_phone_song(id); }
        if new.len() == 1 { self.toast("Downloading a song from your phone"); }
        else if new.len() > 1 { self.toast(format!("Downloading {} songs from your phone", new.len())); }
        self.yt.phone.write();
        self.yt.phone.touch(300);
    }

    fn start_phone_song(&mut self, id: &str) {
        let root = PathBuf::from(self.music_root.trim());
        let Some(h) = self.yt.phone.held.iter_mut().find(|h| h.song.id == id) else { return };
        let problem = if !is_video_id(&h.song.video) || h.song.title.trim().is_empty() { "This request could not be read. Remove it and add the song again." }
            else if !tools_ready() { "Your PC is missing its YouTube programs. On the PC: Settings > YouTube > Download." }
            else if !root.is_dir() { "Your PC can't find its music folder. On the PC: Settings > YouTube > Music folder." }
            else { "" };
        if !problem.is_empty() { h.state = "fail".into(); h.note = problem.into(); return; }
        h.state = "wait".into();
        h.note = String::new();
        let s = h.song.clone();
        let meta = Meta { title: s.title.trim().into(), artist: s.artist.trim().into(), album: s.album.trim().into(), album_artist: s.album_artist.trim().into(), year: s.year, track: s.track, cover: CoverChoice::Thumbnail, sponsorblock: s.cut };
        let job = self.yt.next_id;
        self.yt.next_id += 1;
        self.yt.jobs.push(JobView { id: job, title: meta.title.clone(), pct: 0.0, stage: "Waiting" });
        self.yt.phone.jobs.insert(job, id.to_string());
        let others = s.others.into_iter().filter(|o| is_video_id(o)).take(5).collect();
        let _ = self.yt.job_tx.send(Job { id: job, video_id: s.video, meta, root, waiting: false, phone: true, want: s.want, others, login: self.yt_login.clone() });
    }

    // A download has started, finished or failed. Returns true when it was one for the phone.
    pub(super) fn on_phone_started(&mut self, job: u64) {
        let Some(id) = self.yt.phone.jobs.get(&job) else { return };
        if let Some(h) = self.yt.phone.held.iter_mut().find(|h| h.song.id == *id && h.state == "wait") { h.state = "get".into(); self.yt.phone.touch(700); }
    }

    pub(super) fn on_phone_done(&mut self, job: u64, path: &Path, cover: Option<PathBuf>) -> bool {
        let Some(id) = self.yt.phone.jobs.remove(&job) else { return false };
        let (_, on_server, _) = self.add_song_quiet(path, cover);
        self.library.save();
        self.browse_cache = None;
        self.yt.phone.changed.push((path.to_path_buf(), if on_server { "Modified" } else { "Created" }));
        self.phone_state(&id, "done", String::new());
        true
    }

    pub(super) fn on_phone_failed(&mut self, job: u64, e: &str) -> bool {
        let Some(id) = self.yt.phone.jobs.remove(&job) else { return false };
        self.phone_state(&id, "fail", e.lines().last().unwrap_or("").chars().take(300).collect());
        true
    }

    fn phone_state(&mut self, id: &str, state: &str, note: String) {
        if let Some(h) = self.yt.phone.held.iter_mut().find(|h| h.song.id == id) { h.state = state.into(); h.note = note; }
        self.yt.phone.write();
        self.yt.phone.touch(700);
    }

    // Every frame, and cheap when there is nothing to do.
    pub(super) fn phone_tick(&mut self) {
        if !self.phone_downloads { return; }
        if !self.yt.phone.loaded {
            self.yt.phone.loaded = true;
            self.yt.phone.held = std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            // Downloads that were waiting or cut off when Wulfify closed start over.
            let again: Vec<String> = self.yt.phone.held.iter().filter(|h| h.state == "wait" || h.state == "get").map(|h| h.song.id.clone()).collect();
            for id in again { self.start_phone_song(&id); }
        }
        if !self.yt.phone.used { return; }
        let now = Instant::now();
        if self.yt.phone.host == Some(true) && self.yt.phone.send_at.is_none() && self.yt.phone.beat.map_or(false, |b| b.elapsed() >= BEAT) { self.yt.phone.touch(0); }
        if let Some(at) = self.yt.phone.send_at {
            if now >= at {
                self.yt.phone.send_at = None;
                let songs = self.yt.phone.report();
                self.phone_op(crate::server::PlaylistOp::PhoneStatus { me: crate::remote::machine_id(), name: crate::remote::machine_name(), songs });
            } else { self.yt.ctx.request_repaint_after(at - now); }
        }
        if let Some(t) = self.yt.phone.asked {
            if t.elapsed() < Duration::from_secs(20) { self.yt.ctx.request_repaint_after(Duration::from_millis(250)); } else { self.yt.phone.asked = None; }
        }
        // Jellyfin scans the library for new songs: at once for the first, then once a minute while more are
        // coming, and after the last.
        if !self.yt.phone.changed.is_empty() && (self.yt.phone.jobs.is_empty() || self.yt.phone.told.map_or(true, |t| t.elapsed() > Duration::from_secs(60))) {
            self.yt.phone.told = Some(now);
            let l = std::mem::take(&mut self.yt.phone.changed);
            self.toast(if l.len() == 1 { "Added a song from your phone".to_string() } else { format!("Added {} songs from your phone", l.len()) });
            if self.has_jellyfin() { self.notify_server(l); }
        }
    }

    pub(super) fn phone_settings(&mut self, ui: &mut egui::Ui) {
        cards::heading(ui, "Songs from your phone");
        cards::card(ui, |ui| {
            let p = &self.yt.phone;
            let hint = if !self.has_jellyfin() { "Needs a Jellyfin server, which passes the songs on.".to_string() }
                else if !self.phone_downloads { "Off: this PC leaves them alone.".into() }
                else if p.host == Some(false) { format!("{} is doing this right now. This PC takes over when that one is off.", if p.other.is_empty() { "Another PC" } else { &p.other }) }
                else { "Songs you pick in Wulfify Mobile (Home > Add music) are downloaded here, whenever Wulfify is running.".into() };
            let mut on = self.phone_downloads;
            if cards::switch_row(ui, "Download songs picked on my phone", &hint, &mut on) {
                self.phone_downloads = on;
                if on { self.yt.phone.loaded = false; self.push_pl(crate::server::PlaylistOp::PullOffsets); }
            }
        });
    }
}
