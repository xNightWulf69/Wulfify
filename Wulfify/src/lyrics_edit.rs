// The "Your lyrics" window: paste lyrics or load a file for the song (opened from the lyrics settings).

use crate::{cards, ownlyrics, primary_button, secondary_button, server, theme, WulfifyApp};
use crate::lyrics::State;
use eframe::egui;

pub struct LyricsEdit { title: String, artist: String, text: String, had: bool, focus: bool }

impl WulfifyApp {
    pub(crate) fn open_lyrics_edit(&mut self, text: Option<String>) {
        let Some(t) = self.now_track() else { self.toast("Play a song first"); return };
        let own = ownlyrics::text_for(&t.title, &t.artist);
        self.lyrics_edit = Some(LyricsEdit { had: own.is_some(), text: text.or(own).unwrap_or_default(), title: t.title, artist: t.artist, focus: true });
        self.show_lyrics_settings = false;
    }

    // Asks for a .lrc or .txt file. None when cancelled.
    pub(crate) fn pick_lyrics_file(&mut self) -> Option<String> {
        let f = rfd::FileDialog::new().add_filter("Lyrics", &["lrc", "txt"]).pick_file()?;
        match std::fs::read(&f) {
            Ok(b) => {
                let t = ownlyrics::tidy(&ownlyrics::decode(&b));
                if t.is_empty() { self.toast("That file is empty"); None } else { Some(t) }
            }
            Err(e) => { self.toast(format!("Could not read that file: {e}")); None }
        }
    }

    pub(crate) fn has_own_lyrics(&self) -> bool {
        self.now_track().map_or(false, |t| ownlyrics::text_for(&t.title, &t.artist).is_some())
    }

    // Saves (or, with an empty text, removes) the lyrics of a song and shares the change.
    pub(crate) fn save_own_lyrics(&mut self, title: &str, artist: &str, text: &str) {
        let key = ownlyrics::key_of(title, artist);
        let at = ownlyrics::now_ms();
        if let Err(e) = ownlyrics::save(&key, at, text) { self.toast(format!("Could not save the lyrics: {e}")); return; }
        self.push_pl(server::PlaylistOp::PushLyrics { key: key.clone(), at, body: text.to_string() });
        // A timing change made for the old lyrics doesn't belong to these.
        let ok = format!("lo|{key}");
        if self.lyrics_offsets.get(&ok).map_or(false, |v| v.abs() > 0.001) {
            self.lyrics_offsets.insert(ok.clone(), 0.0);
            crate::settings::save_offsets(&self.lyrics_offsets);
            self.push_pl(server::PlaylistOp::PushOffset { key: ok, val: 0.0 });
        }
        self.lyrics_for = None;
        self.toast(if text.is_empty() { "Your lyrics were removed" } else { "Lyrics saved" });
    }

    pub(crate) fn lyrics_edit_window(&mut self, ctx: &egui::Context) {
        let Some(mut e) = self.lyrics_edit.take() else { return };
        let mut open = true;
        let (mut save, mut cancel, mut remove, mut load) = (false, false, false, false);
        egui::Window::new("Your lyrics").open(&mut open).collapsible(false).resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0)).show(ctx, |ui| {
            ui.set_width(560.0_f32.min(ctx.screen_rect().width() - 80.0));
            ui.label(egui::RichText::new(format!("{}  \u{b7}  {}", e.title, e.artist)).color(theme::muted()));
            ui.add_space(4.0);
            let h = 340.0_f32.min(ctx.screen_rect().height() - 300.0).max(120.0);
            egui::ScrollArea::vertical().id_salt("own_lyrics").max_height(h).auto_shrink([false, false]).show(ui, |ui| {
                let te = ui.add(egui::TextEdit::multiline(&mut e.text).desired_width(f32::INFINITY).desired_rows(16)
                    .hint_text("Paste the lyrics here.\n\nFor synced lyrics, each line starts with its time:\n[00:12.50] First line\n[00:16.80] Second line"));
                if e.focus { te.request_focus(); e.focus = false; }
            });
            ui.add_space(6.0);
            let tidy = ownlyrics::tidy(&e.text);
            let kind = if tidy.is_empty() { "Nothing here yet".to_string() } else {
                match ownlyrics::to_state(&tidy) {
                    State::Synced(l) => format!("Synced lyrics, {} lines", l.len()),
                    _ => "Static lyrics (no line times found)".to_string(),
                }
            };
            ui.label(egui::RichText::new(kind).size(13.0).color(theme::muted()));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(!tidy.is_empty(), primary_button("Save")).clicked() { save = true; }
                if ui.add(secondary_button("Load file...")).clicked() { load = true; }
                if ui.add(secondary_button("Cancel")).clicked() { cancel = true; }
                if e.had && ui.add(cards::small_button("Remove mine")).on_hover_text("Goes back to the lyrics found online").clicked() { remove = true; }
            });
        });
        if load { if let Some(t) = self.pick_lyrics_file() { e.text = t; } }
        if save || remove {
            let text = if remove { String::new() } else { ownlyrics::tidy(&e.text) };
            self.save_own_lyrics(&e.title, &e.artist, &text);
            return;
        }
        if open && !cancel { self.lyrics_edit = Some(e); }
    }
}
