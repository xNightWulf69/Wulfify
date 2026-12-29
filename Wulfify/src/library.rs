use directories::ProjectDirs;
use lofty::{file::AudioFile, prelude::{Accessor, TaggedFileExt}, probe::Probe, tag::ItemKey};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, path::{Path, PathBuf}};

#[derive(Clone, Serialize, Deserialize)]
pub struct Track {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    #[serde(default)]
    pub album_artist: String,
    // Folder the song is in on the server (Jellyfin), so albums can follow the folders.
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub year: String,
    #[serde(default)]
    pub release: String,
    #[serde(default)]
    pub added: i64,
    #[serde(default)]
    pub duration_secs: f64,
    #[serde(default)]
    pub cover_path: Option<PathBuf>,
    // Full path of the file on the server (Jellyfin), used to match it with the same file on this PC.
    #[serde(default)]
    pub file: String,
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

impl Track {
    // Release date metadata, falling back to the year tag when there is no release date.
    pub fn release_text(&self) -> &str {
        if !self.release.is_empty() { self.release.get(..10).unwrap_or(&self.release) } else { &self.year }
    }
    // Release year only (the column and sorting show a plain YYYY).
    pub fn release_year(&self) -> &str {
        let t = self.release_text();
        match t.get(..4) {
            Some(y) if y.chars().all(|c| c.is_ascii_digit()) => y,
            _ => t,
        }
    }
    pub fn source(&self) -> &'static str {
        if crate::server::is_remote(&self.path) { "Server" } else { "Local" }
    }
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Playlist {
    pub name: String,
    pub tracks: Vec<PathBuf>,
    #[serde(default)]
    pub icon: Vec<PathBuf>,
    #[serde(default)]
    pub added: HashMap<PathBuf, i64>,
    #[serde(skip)]
    pub synced_len: usize,
    // Link to the same playlist on a Jellyfin server (empty when the playlist only exists locally).
    #[serde(default)]
    pub remote_id: String,
    #[serde(default)]
    pub remote_server: String,
    #[serde(default)]
    pub remote_name: String,
}

#[derive(Default, Serialize, Deserialize)]
struct LibraryData {
    tracks: Vec<Track>,
    #[serde(default)]
    playlists: Vec<Playlist>,
    #[serde(default)]
    liked: Vec<PathBuf>,
    #[serde(default)]
    liked_at: HashMap<PathBuf, i64>,
}

#[derive(Default)]
pub struct Library {
    pub tracks: Vec<Track>,
    pub playlists: Vec<Playlist>,
    pub liked: HashMap<PathBuf, i64>,
}

impl Library {
    pub fn load() -> Self {
        let mut library = Self::default();
        if let Some(path) = data_file() {
            if let Ok(bytes) = fs::read(path) {
                if let Ok(data) = serde_json::from_slice::<LibraryData>(&bytes) {
                    // Refresh metadata/artwork on startup so older library entries are not
                    // stuck with the earlier importer's incomplete tag extraction.
                    library.tracks = data.tracks.into_iter().filter(|t| crate::server::is_remote(&t.path) || t.path.exists())
                        .map(|old| {
                            let added = if old.added > 0 { old.added } else { now_secs() };
                            let mut t = if crate::server::is_remote(&old.path) { old } else { track_from_path(old.path) };
                            t.added = added;
                            t
                        }).collect();
                    library.playlists = data.playlists;
                    library.liked = data.liked.into_iter().filter(|p| library.tracks.iter().any(|t| &t.path == p)).map(|p| { let at = data.liked_at.get(&p).copied().unwrap_or(0); (p, at) }).collect();
                    for p in &mut library.playlists { p.tracks.retain(|path| library.tracks.iter().any(|t| &t.path == path)); }
                } else if let Ok(tracks) = serde_json::from_slice::<Vec<Track>>(&bytes) {
                    library.tracks = tracks.into_iter().filter(|t| t.path.exists())
                        .map(|old| track_from_path(old.path)).collect();
                }
            }
        }
        library
    }

    pub fn add_paths(&mut self, paths: Vec<PathBuf>) -> usize {
        let mut added = 0;
        for path in paths {
            if is_audio(&path) && !self.tracks.iter().any(|t| t.path == path) {
                let mut t = track_from_path(path); t.added = now_secs(); self.tracks.push(t); added += 1;
            }
        }
        added
    }

    pub fn add_folder(&mut self, folder: PathBuf) -> usize {
        let paths = walkdir::WalkDir::new(folder).follow_links(true).into_iter().filter_map(Result::ok)
            .filter(|e| e.file_type().is_file()).map(|e| e.path().to_path_buf()).filter(is_audio).collect();
        self.add_paths(paths)
    }

    pub fn add_folder_to_playlist(&mut self, folder: PathBuf, playlist: usize) -> usize {
        let paths: Vec<PathBuf> = walkdir::WalkDir::new(folder).follow_links(true).into_iter().filter_map(Result::ok)
            .filter(|e| e.file_type().is_file()).map(|e| e.path().to_path_buf()).filter(is_audio).collect();
        self.add_paths(paths.clone());
        let mut linked = 0;
        let now = now_secs();
        if let Some(p) = self.playlists.get_mut(playlist) {
            for path in paths {
                if self.tracks.iter().any(|t| t.path == path) && !p.tracks.contains(&path) {
                    p.added.insert(path.clone(), now);
                    p.tracks.push(path);
                    linked += 1;
                }
            }
        }
        linked
    }

    pub fn replace_remote(&mut self, prefix: &str, new: Vec<Track>) -> usize {
        let old: HashMap<PathBuf, (i64, f64)> = self.tracks.iter().filter(|t| t.path.to_string_lossy().starts_with(prefix)).map(|t| (t.path.clone(), (t.added, t.duration_secs))).collect();
        self.tracks.retain(|t| !t.path.to_string_lossy().starts_with(prefix));
        let now = now_secs();
        let n = new.len();
        self.tracks.extend(new.into_iter().map(|mut t| {
            let (added, secs) = old.get(&t.path).copied().unwrap_or((0, 0.0));
            t.added = if added > 0 { added } else { now };
            // While Jellyfin reads a file again (after its details changed) it has no length for a moment.
            if t.duration_secs <= 0.5 { t.duration_secs = secs; }
            t
        }));
        n
    }

    pub fn remove_remote(&mut self, prefix: &str) {
        self.tracks.retain(|t| !t.path.to_string_lossy().starts_with(prefix));
        for p in &mut self.playlists { p.tracks.retain(|x| !x.to_string_lossy().starts_with(prefix)); }
    }

    // Merges the playlists of a Jellyfin server into the library. The server is the source of truth for
    // linked playlists (name and tracks); tracks that are not on that server are kept at the end.
    pub fn merge_remote_playlists(&mut self, server_id: &str, prefix: &str, remote: Vec<crate::server::RemotePlaylist>) -> bool {
        let mut changed = false;
        let known: std::collections::HashSet<&str> = remote.iter().map(|r| r.id.as_str()).collect();
        let before = self.playlists.len();
        self.playlists.retain(|p| p.remote_server != server_id || p.remote_id.is_empty() || known.contains(p.remote_id.as_str()));
        if self.playlists.len() != before { changed = true; }
        let have: std::collections::HashSet<PathBuf> = self.tracks.iter().map(|t| t.path.clone()).collect();
        let now = now_secs();
        for rp in &remote {
            let remote_tracks: Vec<PathBuf> = rp.items.iter()
                .map(|id| PathBuf::from(format!("{prefix}{id}")))
                .filter(|p| have.contains(p))
                .collect();
            let idx = self.playlists.iter().position(|p| p.remote_server == server_id && p.remote_id == rp.id)
                .or_else(|| self.playlists.iter().position(|p| p.remote_id.is_empty() && p.name.eq_ignore_ascii_case(&rp.name)));
            match idx {
                Some(i) => {
                    let p = &mut self.playlists[i];
                    let mut tracks = remote_tracks;
                    for e in p.tracks.iter().filter(|t| !t.to_string_lossy().starts_with(prefix)) {
                        if !tracks.contains(e) { tracks.push(e.clone()); }
                    }
                    if p.tracks != tracks || p.name != rp.name || p.remote_id != rp.id { changed = true; }
                    for t in &tracks { p.added.entry(t.clone()).or_insert(now); }
                    p.tracks = tracks;
                    p.name = rp.name.clone();
                    p.remote_id = rp.id.clone();
                    p.remote_server = server_id.to_string();
                    p.remote_name = rp.name.clone();
                }
                None => {
                    let mut p = Playlist {
                        name: rp.name.clone(),
                        tracks: remote_tracks.clone(),
                        remote_id: rp.id.clone(),
                        remote_server: server_id.to_string(),
                        remote_name: rp.name.clone(),
                        ..Default::default()
                    };
                    for t in &remote_tracks { p.added.insert(t.clone(), now); }
                    self.playlists.push(p);
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn toggle_like(&mut self, path: &Path) {
        if self.liked.remove(path).is_none() { self.liked.insert(path.to_path_buf(), now_secs()); }
    }

    // The key a playlist has in the order shared with the phone: its server id, or its name when local.
    pub fn playlist_key(p: &Playlist) -> String {
        if !p.remote_id.is_empty() { p.remote_id.clone() } else { format!("n:{}", p.name.to_lowercase()) }
    }

    pub fn move_playlist(&mut self, from: usize, to: usize) {
        if from >= self.playlists.len() || to >= self.playlists.len() || from == to { return; }
        let p = self.playlists.remove(from);
        self.playlists.insert(to, p);
    }

    // Puts the playlists in the order another device saved. Playlists it doesn't know (only on this PC)
    // keep their place; the others fill the remaining places in that order. Returns true if anything moved.
    pub fn apply_playlist_order(&mut self, keys: &[String]) -> bool {
        let pos: HashMap<&str, usize> = keys.iter().enumerate().map(|(i, k)| (k.as_str(), i)).collect();
        let slots: Vec<usize> = (0..self.playlists.len())
            .filter(|&i| pos.contains_key(Self::playlist_key(&self.playlists[i]).as_str()))
            .collect();
        let mut known: Vec<Playlist> = slots.iter().map(|&i| self.playlists[i].clone()).collect();
        known.sort_by_key(|p| pos.get(Self::playlist_key(p).as_str()).copied().unwrap_or(usize::MAX));
        let mut changed = false;
        for (slot, p) in slots.into_iter().zip(known.into_iter()) {
            if Self::playlist_key(&self.playlists[slot]) != Self::playlist_key(&p) { changed = true; }
            self.playlists[slot] = p;
        }
        changed
    }

    pub fn remove_track(&mut self, index: usize) {
        if index >= self.tracks.len() { return; }
        let path = self.tracks.remove(index).path;
        for playlist in &mut self.playlists { playlist.tracks.retain(|p| p != &path); }
    }

    pub fn create_playlist(&mut self, name: String) -> bool {
        let name = name.trim();
        if name.is_empty() || self.playlists.iter().any(|p| p.name.eq_ignore_ascii_case(name)) { return false; }
        self.playlists.push(Playlist { name: name.to_string(), ..Default::default() }); true
    }

    pub fn add_to_playlist(&mut self, playlist: usize, track: usize) {
        if let (Some(p), Some(t)) = (self.playlists.get_mut(playlist), self.tracks.get(track)) {
            if !p.tracks.contains(&t.path) { p.tracks.push(t.path.clone()); p.added.insert(t.path.clone(), now_secs()); }
        }
    }

    // Playlist art: up to 4 distinct covers (by image content). Only recomputed when tracks are removed,
    // or the first time the playlist has any art. Returns true if an icon changed.
    pub fn sync_icons(&mut self) -> bool {
        let mut changed = false;
        for pi in 0..self.playlists.len() {
            let len = self.playlists[pi].tracks.len();
            let prev = self.playlists[pi].synced_len;
            let need = len < prev || (self.playlists[pi].icon.is_empty() && len > 0 && len != prev);
            if need {
                let mut seen: Vec<u64> = Vec::new();
                let mut icon: Vec<PathBuf> = Vec::new();
                for path in self.playlists[pi].tracks.iter() {
                    if icon.len() >= 4 { break; }
                    let cover = match self.tracks.iter().find(|t| &t.path == path).and_then(|t| t.cover_path.clone()) { Some(c) => c, None => continue };
                    let bytes = match fs::read(&cover) { Ok(b) => b, Err(_) => continue };
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    std::hash::Hash::hash(&bytes, &mut h);
                    let key = std::hash::Hasher::finish(&h);
                    if seen.contains(&key) { continue; }
                    seen.push(key);
                    icon.push(cover);
                }
                if icon != self.playlists[pi].icon { self.playlists[pi].icon = icon; changed = true; }
            }
            self.playlists[pi].synced_len = len;
        }
        changed
    }

    pub fn save(&self) { let _ = self.start_save(); }

    // Waits until it is written: for when Wulfify is closing.
    pub fn save_and_wait(&self) { if let Some(t) = self.start_save() { let _ = t.join(); } }

    fn start_save(&self) -> Option<std::thread::JoinHandle<()>> {
        if let Some(path) = data_file() {
            if let Some(parent) = path.parent() { let _ = fs::create_dir_all(parent); }
            let data = LibraryData { tracks: self.tracks.clone(), playlists: self.playlists.clone(), liked: self.liked.keys().cloned().collect(), liked_at: self.liked.clone() };
            // Serialise and write off the UI thread, compact JSON (smaller and faster).
            // Writes go to a temp file first so a crash cannot leave a half-written library.
            return Some(std::thread::spawn(move || {
                static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
                let _g = LOCK.lock();
                if let Ok(bytes) = serde_json::to_vec(&data) {
                    let tmp = path.with_extension("json.tmp");
                    if fs::write(&tmp, bytes).is_ok() { let _ = fs::rename(&tmp, &path); }
                }
            }));
        }
        None
    }
}

fn data_file() -> Option<PathBuf> { ProjectDirs::from("com", "Wulfify", "Wulfify").map(|p| p.data_dir().join("library.json")) }
fn is_audio(path: &PathBuf) -> bool {
    path.extension().and_then(|s| s.to_str()).map(|s| matches!(s.to_ascii_lowercase().as_str(), "mp3"|"flac"|"wav"|"ogg"|"oga"|"m4a"|"aac"|"opus"|"aiff"|"aif"|"wma")).unwrap_or(false)
}

// Re-reads the tags of local files (used to pick up edits made outside the app).
pub fn reread(paths: Vec<PathBuf>) -> Vec<Track> {
    paths.into_iter().filter(|p| p.exists()).map(track_from_path).collect()
}

fn track_from_path(path: PathBuf) -> Track {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Unknown track");
    let (fallback_artist, fallback_title) = stem.split_once(" - ")
        .map(|(a, t)| (a.trim().to_string(), t.trim().to_string()))
        .unwrap_or_else(|| ("Unknown artist".into(), stem.to_string()));
    let mut track = Track {
        album: path.parent().and_then(|p| p.file_name()).and_then(|s| s.to_str()).unwrap_or("Local files").to_string(),
        path: path.clone(), title: fallback_title, artist: fallback_artist,
        album_artist: String::new(), folder: String::new(), year: String::new(), release: String::new(), added: 0, duration_secs: 0.0, cover_path: None, file: String::new(),
    };

    if let Ok(tagged) = Probe::open(&path).and_then(|p| p.read()) {
        // Read the primary tag first, then any additional tag formats. Some files contain
        // a sparse primary tag while the artist/album/artwork is stored in another tag.
        let tags = tagged.tags();
        for tag in tags {
            if let Some(v) = tag.title() { track.title = v.to_string(); }
            if let Some(v) = tag.artist() { track.artist = v.to_string(); }
            if let Some(v) = tag.album() { track.album = v.to_string(); }
            if track.album_artist.is_empty() {
                if let Some(v) = tag.get_string(&ItemKey::AlbumArtist) { track.album_artist = v.to_string(); }
            }
            if track.release.is_empty() {
                if let Some(v) = tag.get_string(&ItemKey::ReleaseDate) { track.release = v.to_string(); }
            }
            if track.year.is_empty() {
                if let Some(v) = tag.year() { track.year = v.to_string(); }
            }
            if track.cover_path.is_none() {
                if let Some(pic) = tag.pictures().iter().find(|p| !p.data().is_empty()) {
                    if let Some(parent) = path.parent() {
                        let _ = fs::remove_file(parent.join(format!(".rustify-cover-{}.img", short_hash(&path))));
                        let cover = parent.join(format!(".wulfify-cover-{}.img", short_hash(&path)));
                        if cover.exists() || fs::write(&cover, pic.data()).is_ok() { track.cover_path = Some(cover); }
                    }
                }
            }
        }
        track.duration_secs = tagged.properties().duration().as_secs_f64();
    }

    // A lot of local libraries keep artwork as a sidecar image rather than embedding it.
    if track.cover_path.is_none() {
        if let Some(parent) = path.parent() {
            track.cover_path = sidecar_cover(parent);
        }
    }
    track
}

// An album-art image kept next to the music files (for example cover.png).
pub fn sidecar_cover(dir: &Path) -> Option<PathBuf> {
    for name in ["cover.png", "cover.jpg", "cover.jpeg", "folder.jpg", "folder.png", "front.jpg", "front.png", "AlbumArt.jpg"] {
        let candidate = dir.join(name);
        if candidate.is_file() { return Some(candidate); }
    }
    None
}

// Deletes the hidden copy of a file's embedded artwork so it is extracted again (used after a file
// is replaced with new tags). Returns where that copy lives, so the UI can drop it from its cache.
pub fn forget_cover(path: &Path) -> Option<PathBuf> {
    let p = path.to_path_buf();
    let cover = p.parent()?.join(format!(".wulfify-cover-{}.img", short_hash(&p)));
    let _ = fs::remove_file(&cover);
    Some(cover)
}

fn short_hash(path: &PathBuf) -> u64 {
    use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new(); path.hash(&mut h); h.finish()
}
