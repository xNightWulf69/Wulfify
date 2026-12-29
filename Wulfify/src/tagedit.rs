// Editing a song's details (right-click > Edit details), and keeping Jellyfin in step with files that
// Wulfify saves or changes in the music folder.
//
// - Songs saved from YouTube or edited here are announced to Jellyfin, then Wulfify syncs again a few
//   times until the server has them (asking for a full library scan if the quick update was not enough).
// - When the server has a song that is also in the library as a local file in the music folder, the
//   local entry is replaced by the server one, so each song is listed once. Likes, playlists and the
//   queue move over to the server copy. The file itself is not touched.

use crate::library::Track;
use crate::{server, youtube, WulfifyApp};
use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub struct EditState {
    path: PathBuf,
    file: PathBuf,
    // The song's file is not reachable from this PC: only Jellyfin's details are changed.
    server_only: bool,
    title: String,
    artist: String,
    album: String,
    album_artist: String,
    year: String,
    track_no: String,
    orig: (String, String),
    new_cover: Option<PathBuf>,
    cover_png: bool,
    preview: Option<PathBuf>,
    error: String,
}

// Where the server's copy of a song would be in the local music folder: <music folder>\<album folder>\<file>.
pub fn server_local_path(root: &Path, t: &Track) -> Option<PathBuf> {
    let parts: Vec<&str> = t.file.split(|c| c == '/' || c == '\\').filter(|s| !s.is_empty()).collect();
    if parts.len() < 2 { return None; }
    Some(root.join(parts[parts.len() - 2]).join(parts[parts.len() - 1]))
}

fn lower(p: &Path) -> String { p.to_string_lossy().to_lowercase() }

impl WulfifyApp {
    fn music_root_path(&self) -> PathBuf { PathBuf::from(self.music_root.trim()) }

    pub(crate) fn has_jellyfin(&self) -> bool { self.servers.iter().any(|s| s.kind == server::Kind::Jellyfin) }

    // Local paths (lower case) of every server song whose file is in the music folder.
    fn server_files(&self) -> std::collections::HashSet<String> {
        let root = self.music_root_path();
        self.library.tracks.iter()
            .filter(|t| server::is_remote(&t.path) && !t.file.is_empty())
            .filter_map(|t| server_local_path(&root, t))
            .map(|p| lower(&p))
            .collect()
    }

    pub(crate) fn server_has_file(&self, p: &Path) -> bool { self.server_files().contains(&lower(p)) }

    fn jellyfin(&self) -> Option<server::Server> {
        self.servers.iter().find(|s| s.kind == server::Kind::Jellyfin).cloned()
    }

    // The server's own path for the music folder (for example /data/music or D:\Music), worked out from
    // a server song whose file also exists locally.
    fn server_root(&self) -> Option<(String, char)> {
        let root = self.music_root_path();
        for t in self.library.tracks.iter().filter(|t| server::is_remote(&t.path) && !t.file.is_empty()).take(400) {
            let Some(lp) = server_local_path(&root, t) else { continue };
            if !lp.is_file() { continue; }
            let sep = if t.file.contains('\\') && !t.file.contains('/') { '\\' } else { '/' };
            let trimmed = t.file.trim_end_matches(|c| c == '/' || c == '\\');
            let cut1 = trimmed.rfind(|c| c == '/' || c == '\\')?;
            let cut2 = trimmed[..cut1].rfind(|c| c == '/' || c == '\\')?;
            return Some((trimmed[..cut2].to_string(), sep));
        }
        None
    }

    // Tells Jellyfin about saved or changed files and plans the follow-up syncs.
    // `changes` are local paths with "Created", "Modified" or "Deleted".
    pub(crate) fn notify_server(&mut self, changes: Vec<(PathBuf, &'static str)>) {
        if !self.has_jellyfin() { return; }
        let root = self.music_root_path();
        let changes: Vec<(PathBuf, &'static str)> = changes.into_iter().filter(|(p, _)| p.starts_with(&root)).collect();
        if changes.is_empty() { return; }
        let mut updates: Vec<(String, &'static str)> = Vec::new();
        if let Some((sroot, sep)) = self.server_root() {
            for (p, kind) in &changes {
                let Ok(rel) = p.strip_prefix(&root) else { continue };
                let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
                updates.push((format!("{sroot}{sep}{}", parts.join(&sep.to_string())), *kind));
            }
        }
        for (p, kind) in &changes {
            match *kind {
                // New files are waited for until the server lists them.
                "Created" => { if !self.scan_pending.contains(p) { self.scan_pending.push(p.clone()); } }
                // Changed files the server already has just need the follow-up syncs.
                "Modified" => self.resync_edit = true,
                _ => {}
            }
        }
        // Songs saved right after each other go in one scan.
        self.scan_updates.extend(updates);
        self.scan_at = Some(Instant::now() + Duration::from_millis(1500));
    }

    // Sync button: Jellyfin looks at the music folder first, or a sync only shows what it knew already.
    pub(crate) fn scan_and_sync(&mut self, s: server::Server) {
        if s.kind == server::Kind::Jellyfin { self.resync_edit = true; self.scan_at = Some(Instant::now()); }
        self.start_sync(s);
    }

    fn scan_tick(&mut self) {
        let Some(at) = self.scan_at else { return };
        let left = at.saturating_duration_since(Instant::now());
        if !left.is_zero() { self.yt_ctx().request_repaint_after(left); return; }
        self.scan_at = None;
        let updates = std::mem::take(&mut self.scan_updates);
        let Some(s) = self.jellyfin() else { return };
        std::thread::spawn(move || { let _ = server::jf_scan_music(s, updates); });
        self.resync_round = 0;
        self.resync_at = Some(Instant::now() + Duration::from_secs(5));
    }

    // Starts the planned sync when it is due.
    pub(crate) fn resync_tick(&mut self) {
        self.scan_tick();
        let Some(at) = self.resync_at else { return };
        if Instant::now() < at { return; }
        let Some(s) = self.jellyfin() else { self.resync_at = None; self.scan_pending.clear(); return };
        if self.syncing.contains(&s.id) { return; }
        self.resync_at = None;
        self.resync_round += 1;
        self.quiet_sync.insert(s.id.clone());
        self.syncing.insert(s.id.clone());
        server::spawn_sync(s, self.sync_tx.clone());
    }

    // After a Jellyfin sync: songs still not on the server get another try later. The music library is
    // scanned right away, so they are usually there within seconds; the later checks are for big libraries,
    // and for servers where that scan is not allowed (their quick update takes Jellyfin a minute).
    pub(crate) fn after_server_sync(&mut self) {
        let on_server = self.server_files();
        let before = self.scan_pending.len();
        self.scan_pending.retain(|p| p.exists() && !on_server.contains(&lower(p)));
        let arrived = before - self.scan_pending.len();
        if arrived > 0 { self.toast(format!("{arrived} new song(s) are now on your server")); }
        if self.resync_round == 0 { return; }
        let waiting = !self.scan_pending.is_empty();
        let mut done = false;
        match (self.resync_round, waiting) {
            (1, _) => self.resync_at = Some(Instant::now() + Duration::from_secs(8)),
            (2, _) => self.resync_at = Some(Instant::now() + Duration::from_secs(15)),
            (3, true) => self.resync_at = Some(Instant::now() + Duration::from_secs(40)),
            // Changed details can take the server a little longer to read.
            (3, false) if self.resync_edit => self.resync_at = Some(Instant::now() + Duration::from_secs(40)),
            (4, true) => {
                // Not enough: ask for a full library scan and check again later.
                if let Some(s) = self.jellyfin() { std::thread::spawn(move || { let _ = server::jf_scan(s, Vec::new(), true); }); }
                self.resync_at = Some(Instant::now() + Duration::from_secs(60));
            }
            (5, true) => self.resync_at = Some(Instant::now() + Duration::from_secs(60)),
            (r, true) if r >= 6 => {
                let n = self.scan_pending.len();
                self.scan_pending.clear();
                self.toast(format!("Jellyfin has not picked up {n} new song(s) yet. Sync again later; if it never shows up, check that the Jellyfin account is an administrator and that its music library includes {}.", self.music_root.trim()));
                done = true;
            }
            _ => done = true,
        }
        if done { self.resync_round = 0; self.resync_edit = false; self.resync_at = None; }
    }

    // Replaces local entries by the server copy of the same file. Returns old path -> new path.
    pub(crate) fn merge_server_copies(&mut self, server_id: &str) -> HashMap<PathBuf, PathBuf> {
        let root = self.music_root_path();
        let pre = server::prefix(server_id);
        let mut by_local: HashMap<String, PathBuf> = HashMap::new();
        for t in &self.library.tracks {
            if t.file.is_empty() || !t.path.to_string_lossy().starts_with(&pre) { continue; }
            if let Some(lp) = server_local_path(&root, t) { by_local.insert(lower(&lp), t.path.clone()); }
        }
        let mut map: HashMap<PathBuf, PathBuf> = HashMap::new();
        if by_local.is_empty() { return map; }
        for t in &self.library.tracks {
            if server::is_remote(&t.path) || !t.path.starts_with(&root) { continue; }
            if let Some(sp) = by_local.get(&lower(&t.path)) { map.insert(t.path.clone(), sp.clone()); }
        }
        if map.is_empty() { return map; }
        // The server may not have worked out the length yet; the local copy knows it.
        let secs: HashMap<PathBuf, f64> = self.library.tracks.iter().filter_map(|t| map.get(&t.path).map(|n| (n.clone(), t.duration_secs))).collect();
        for t in &mut self.library.tracks {
            if t.duration_secs <= 0.5 { if let Some(s) = secs.get(&t.path) { t.duration_secs = *s; } }
        }
        let liked_moved: Vec<PathBuf> = map.iter().filter(|(o, _)| self.library.liked.contains_key(*o)).map(|(_, n)| n.clone()).collect();
        self.library.tracks.retain(|t| !map.contains_key(&t.path));
        self.scan_pending.retain(|p| !map.contains_key(p));
        self.migrate_paths(&map);
        // A like on the local copy becomes a favourite on the server copy.
        for p in liked_moved { self.push_fav(&p); }
        map
    }

    // Moves likes, playlist entries and the queue from old paths to new ones.
    pub(crate) fn migrate_paths(&mut self, map: &HashMap<PathBuf, PathBuf>) {
        let m = |p: &PathBuf| map.get(p).cloned().unwrap_or_else(|| p.clone());
        for (old, new) in map {
            if let Some(at) = self.library.liked.remove(old) { self.library.liked.entry(new.clone()).or_insert(at); }
        }
        for pl in &mut self.library.playlists {
            let mut seen = std::collections::HashSet::new();
            pl.tracks = pl.tracks.iter().map(m).filter(|p| seen.insert(p.clone())).collect();
            pl.icon = pl.icon.iter().map(m).collect();
            let added: Vec<(PathBuf, i64)> = pl.added.drain().collect();
            for (p, a) in added { pl.added.entry(m(&p)).or_insert(a); }
        }
        self.queue = self.queue.iter().map(m).collect();
        self.shuffle_q = self.shuffle_q.iter().map(m).collect();
        self.context = self.context.iter().map(m).collect();
        self.history = self.history.iter().map(m).collect();
        self.played = self.played.iter().map(m).collect();
        if let Some(lp) = self.last_played.clone() { self.last_played = Some(m(&lp)); }
        self.selected_paths.clear();
        self.last_clicked = None;
        self.remote_map = None;
        self.remote_cache = None;
        self.browse_cache = None;
    }

    // ---------------------------------------------------------------------------------------------
    // Edit details

    pub(crate) fn open_edit(&mut self, path: PathBuf) {
        let Some(t) = self.library.tracks.iter().find(|t| t.path == path).cloned() else { return };
        let file = if server::is_remote(&t.path) {
            server_local_path(&self.music_root_path(), &t).filter(|p| p.is_file())
        } else if t.path.is_file() { Some(t.path.clone()) } else { None };
        let jellyfin_song = server::find(&self.servers, &t.path).map_or(false, |s| s.kind == server::Kind::Jellyfin);
        let server_only = file.is_none();
        if server_only && !jellyfin_song {
            self.toast("This song's file is not in your music folder on this PC, so it cannot be edited here.");
            return;
        }
        let file = file.unwrap_or_default();
        let mut track_no = String::new();
        let mut album_artist = t.album_artist.clone();
        {
            use lofty::file::TaggedFileExt;
            use lofty::tag::{Accessor, ItemKey};
            let tagged = if server_only { None } else { lofty::read_from_path(&file).ok() };
            if let Some(tf) = tagged {
                if let Some(tag) = tf.primary_tag().or_else(|| tf.first_tag()) {
                    if let Some(n) = tag.track() { track_no = n.to_string(); }
                    if album_artist.is_empty() { if let Some(a) = tag.get_string(&ItemKey::AlbumArtist) { album_artist = a.to_string(); } }
                }
            }
        }
        let folder_audio = file.parent().map(|d| std::fs::read_dir(d).map(|rd| rd.flatten().filter(|e| {
            let n = e.file_name().to_string_lossy().to_lowercase();
            !n.starts_with('.') && [".m4a", ".mp3", ".flac", ".ogg", ".opus", ".wav", ".aac", ".wma", ".aiff"].iter().any(|x| n.ends_with(x))
        }).count()).unwrap_or(0)).unwrap_or(0);
        self.edit = Some(EditState {
            path: t.path.clone(), file, server_only,
            title: t.title.clone(), artist: t.artist.clone(), album: t.album.clone(), album_artist,
            year: t.release_year().to_string(), track_no,
            orig: (t.title.clone(), t.album.clone()),
            new_cover: None, cover_png: folder_audio <= 1, preview: t.cover_path.clone(), error: String::new(),
        });
    }

    pub(crate) fn edit_window(&mut self, ctx: &egui::Context) {
        let Some(mut e) = self.edit.take() else { return };
        let mut open = true;
        let (mut save, mut cancel) = (false, false);
        egui::Window::new("Edit details").open(&mut open).collapsible(false).resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0)).show(ctx, |ui| {
            ui.set_min_width(540.0);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    let (prev, _) = ui.allocate_exact_size(egui::vec2(150.0, 150.0), egui::Sense::hover());
                    let shown = e.new_cover.clone().or_else(|| e.preview.clone());
                    let tex = shown.and_then(|p| self.cover_tex(ctx, &p));
                    match tex {
                        Some(id) => egui::Image::new(egui::load::SizedTexture::new(id, prev.size())).rounding(egui::Rounding::same(10.0)).paint_at(ui, prev),
                        None => { ui.painter().rect_filled(prev, 10.0, crate::theme::controls_dark()); }
                    }
                    ui.add_space(6.0);
                    if ui.button("Choose image...").clicked() {
                        if let Some(f) = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "webp"]).pick_file() { e.new_cover = Some(f); }
                    }
                    if e.new_cover.is_some() && !e.server_only {
                        ui.checkbox(&mut e.cover_png, "Also use for the album (cover.png)");
                        if ui.small_button("Keep current cover").clicked() { e.new_cover = None; }
                    }
                });
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    egui::Grid::new("edit_meta").num_columns(2).spacing(egui::vec2(10.0, 8.0)).show(ui, |ui| {
                        let w = 290.0;
                        ui.label("Title"); ui.add(egui::TextEdit::singleline(&mut e.title).desired_width(w)); ui.end_row();
                        ui.label("Artist"); ui.add(egui::TextEdit::singleline(&mut e.artist).desired_width(w).hint_text("Separate artists with commas")); ui.end_row();
                        ui.label("Album"); ui.add(egui::TextEdit::singleline(&mut e.album).desired_width(w)); ui.end_row();
                        ui.label("Album artist"); ui.add(egui::TextEdit::singleline(&mut e.album_artist).desired_width(w).hint_text("Optional")); ui.end_row();
                        ui.label("Year"); ui.add(egui::TextEdit::singleline(&mut e.year).desired_width(80.0)); ui.end_row();
                        ui.label("Track no."); ui.add(egui::TextEdit::singleline(&mut e.track_no).desired_width(80.0).hint_text("Optional")); ui.end_row();
                    });
                    ui.add_space(4.0);
                    if e.server_only {
                        ui.label(egui::RichText::new("The file is not reachable from this PC, so only the details on your Jellyfin server are changed (needs an administrator account). Set Settings > YouTube > Music folder to the server's music folder to edit the file itself.").size(11.0).color(crate::theme::muted()));
                    } else {
                        ui.label(egui::RichText::new(e.file.display().to_string()).size(11.0).color(crate::theme::muted()));
                    }
                });
            });
            if !e.error.is_empty() { ui.colored_label(egui::Color32::from_rgb(255, 120, 120), &e.error); }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(!e.title.trim().is_empty() && !e.album.trim().is_empty(), crate::primary_button("Save")).clicked() { save = true; }
                if ui.add(crate::secondary_button("Cancel")).clicked() { cancel = true; }
            });
        });
        if save {
            match self.apply_edit(&e) {
                Ok(()) => return,
                Err(err) => e.error = err,
            }
        }
        if open && !cancel { self.edit = Some(e); }
    }

    // Shows the new details in the library straight away (the next sync confirms them).
    fn show_edit_now(&mut self, e: &EditState) {
        if let Some(t) = self.library.tracks.iter_mut().find(|t| t.path == e.path) {
            t.title = e.title.trim().to_string();
            t.artist = e.artist.trim().to_string();
            t.album = e.album.trim().to_string();
            t.album_artist = e.album_artist.trim().to_string();
            if let Ok(y) = e.year.trim().parse::<u32>() { t.year = y.to_string(); }
        }
        self.browse_cache = None;
    }

    fn apply_server_only_edit(&mut self, e: &EditState) -> Result<(), String> {
        let s = server::find(&self.servers, &e.path).cloned().ok_or("Server not found")?;
        let (_, item) = server::split(&e.path).ok_or("Not a server song")?;
        let cover = match &e.new_cover {
            Some(p) => {
                let img = image::open(p).map_err(|err| format!("Could not open the image: {err}"))?;
                let img = if img.width() > 1200 || img.height() > 1200 { img.resize(1200, 1200, image::imageops::FilterType::Lanczos3) } else { img };
                let mut buf = Vec::new();
                let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 90);
                image::DynamicImage::ImageRgb8(img.to_rgb8()).write_with_encoder(enc).map_err(|err| err.to_string())?;
                Some(buf)
            }
            None => None,
        };
        let protected = self.protected_names();
        let edit = server::ItemEdit {
            title: e.title.trim().to_string(),
            artists: crate::split_artists(e.artist.trim(), &protected),
            album: e.album.trim().to_string(),
            album_artist: e.album_artist.trim().to_string(),
            year: e.year.trim().parse().ok(),
            track: e.track_no.trim().parse().ok().filter(|n: &i32| *n > 0),
        };
        if cover.is_some() {
            if let Some(c) = self.library.tracks.iter().find(|t| t.path == e.path).and_then(|t| t.cover_path.clone()) {
                let _ = std::fs::remove_file(&c);
                self.forget_cover_tex(&c.to_string_lossy().to_string());
            }
        }
        std::thread::spawn(move || { let _ = server::jf_update_item(s, item, edit, cover); });
        self.show_edit_now(e);
        self.library.save();
        self.resync_edit = true;
        self.resync_round = 0;
        self.resync_at = Some(Instant::now() + Duration::from_secs(5));
        self.toast(format!("Saved \"{}\" on the server", e.title.trim()));
        Ok(())
    }

    fn apply_edit(&mut self, e: &EditState) -> Result<(), String> {
        if e.server_only { return self.apply_server_only_edit(e); }
        let local = !server::is_remote(&e.path);
        if local && self.current.and_then(|i| self.library.tracks.get(i)).map_or(false, |t| t.path == e.path) && self.playing {
            return Err("This song is playing. Skip to another song first, then save.".into());
        }
        // 1. Tags (other tags in the file are kept).
        let cover_img = match &e.new_cover {
            Some(p) => {
                let img = image::open(p).map_err(|err| format!("Could not open the image: {err}"))?;
                Some(if img.width() > 1200 || img.height() > 1200 { img.resize(1200, 1200, image::imageops::FilterType::Lanczos3) } else { img })
            }
            None => None,
        };
        {
            use lofty::config::WriteOptions;
            use lofty::file::{AudioFile, TaggedFileExt};
            use lofty::picture::{MimeType, Picture, PictureType};
            use lofty::tag::{Accessor, ItemKey, Tag};
            let mut tf = lofty::read_from_path(&e.file).map_err(|err| format!("Could not read the file: {err}"))?;
            if tf.primary_tag_mut().is_none() {
                let tt = tf.primary_tag_type();
                tf.insert_tag(Tag::new(tt));
            }
            let tag = tf.primary_tag_mut().ok_or("This file type cannot hold tags")?;
            tag.set_title(e.title.trim().to_string());
            if e.artist.trim().is_empty() { tag.remove_artist(); } else { tag.set_artist(e.artist.trim().to_string()); }
            tag.set_album(e.album.trim().to_string());
            if e.album_artist.trim().is_empty() { tag.remove_key(&ItemKey::AlbumArtist); } else { tag.insert_text(ItemKey::AlbumArtist, e.album_artist.trim().to_string()); }
            match e.year.trim().parse::<u32>() { Ok(y) => tag.set_year(y), Err(_) => tag.remove_year() }
            match e.track_no.trim().parse::<u32>() { Ok(n) if n > 0 => tag.set_track(n), _ => tag.remove_track() }
            if let Some(img) = &cover_img {
                let mut buf = Vec::new();
                let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 90);
                image::DynamicImage::ImageRgb8(img.to_rgb8()).write_with_encoder(enc).map_err(|err| err.to_string())?;
                tag.remove_picture_type(PictureType::CoverFront);
                tag.push_picture(Picture::new_unchecked(PictureType::CoverFront, Some(MimeType::Jpeg), None, buf));
            }
            tf.save_to_path(&e.file, WriteOptions::default()).map_err(|err| format!("Could not save the tags: {err}"))?;
        }

        // 2. Files that follow the <album>\<title> naming move along when the title or album changes.
        let root = self.music_root_path();
        let ext = e.file.extension().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "m4a".into());
        let conv = |title: &str, album: &str| root.join(youtube::sanitize(album)).join(format!("{}.{ext}", youtube::sanitize(title)));
        let mut new_file = e.file.clone();
        let changed_name = e.orig.0.trim() != e.title.trim() || e.orig.1.trim() != e.album.trim();
        if changed_name && lower(&e.file) == lower(&conv(&e.orig.0, &e.orig.1)) {
            let target = conv(&e.title, &e.album);
            if lower(&target) != lower(&e.file) {
                if target.exists() { return Err(format!("{} already exists. The tags were saved but the file was not renamed.", target.display())); }
                if let Some(d) = target.parent() { std::fs::create_dir_all(d).map_err(|err| err.to_string())?; }
                std::fs::rename(&e.file, &target).map_err(|err| format!("Tags saved, but the file could not be renamed: {err}"))?;
                new_file = target;
            } else if target != e.file {
                // Only the letter case differs.
                let _ = std::fs::rename(&e.file, &target);
                new_file = target;
            }
        }

        // 3. Album cover.png
        if let (Some(img), true) = (&cover_img, e.cover_png) {
            if let Some(d) = new_file.parent() {
                let p = d.join("cover.png");
                if img.save_with_format(&p, image::ImageFormat::Png).is_ok() {
                    let k = p.to_string_lossy().to_string();
                    self.forget_cover_tex(&k);
                    self.bad_covers.remove(&k);
                }
            }
        }

        // 4. Library
        if local {
            if let Some(h) = crate::library::forget_cover(&e.file) { let k = h.to_string_lossy().to_string(); self.forget_cover_tex(&k); self.bad_covers.remove(&k); }
            if let Some(i) = self.library.tracks.iter().position(|t| t.path == e.path) {
                let added = self.library.tracks[i].added;
                if let Some(mut nt) = crate::library::reread(vec![new_file.clone()]).pop() { nt.added = added; self.library.tracks[i] = nt; }
            }
            if new_file != e.path {
                let map: HashMap<PathBuf, PathBuf> = [(e.path.clone(), new_file.clone())].into_iter().collect();
                self.migrate_paths(&map);
            }
        } else if cover_img.is_some() {
            // The server cover is cached; drop it so the next sync fetches the new one.
            if let Some(c) = self.library.tracks.iter().find(|t| t.path == e.path).and_then(|t| t.cover_path.clone()) {
                let _ = std::fs::remove_file(&c);
                let k = c.to_string_lossy().to_string();
                self.forget_cover_tex(&k);
            }
        }
        if !local { self.show_edit_now(e); }
        self.library.save();
        self.browse_cache = None;

        // 5. Server. When the server already has this file, ask it to re-read the tags of that item
        // directly (a scan alone often keeps the old artist, album and so on).
        if new_file == e.file {
            let target = if !local { Some(e.path.clone()) } else {
                let root = self.music_root_path();
                let want = lower(&e.file);
                self.library.tracks.iter().find(|t| server::is_remote(&t.path) && server_local_path(&root, t).map_or(false, |p| lower(&p) == want)).map(|t| t.path.clone())
            };
            if let Some(tp) = target {
                if let (Some(s), Some((_, item))) = (server::find(&self.servers, &tp).filter(|s| s.kind == server::Kind::Jellyfin).cloned(), server::split(&tp)) {
                    let images = cover_img.is_some();
                    std::thread::spawn(move || { let _ = server::jf_refresh_item(s, item, images); });
                }
            }
        }
        let mut changes = vec![(new_file.clone(), if new_file == e.file { "Modified" } else { "Created" })];
        if new_file != e.file { changes.push((e.file.clone(), "Deleted")); }
        self.notify_server(changes);
        self.toast(format!("Saved \"{}\"", e.title.trim()));
        Ok(())
    }
}
