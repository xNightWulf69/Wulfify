// Home, Wrapped (listening stats) and Library health pages, plus the Discord status and the
// SteelSeries output switch that live alongside them.

use crate::{banner_tex, bold, bold_family, cards, discord, glass_shape, health, images, paint_icon, server, sonar, stats, winsys, Browse, WulfifyApp};
use eframe::egui;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page { List, Home, Wrapped, Health }

#[derive(Default)]
pub struct WrappedState {
    pub period: Option<stats::Period>,
    // (what it was built from, the report)
    pub report: Option<(String, stats::Report)>,
    pub show_all: bool,
    // Minutes listened this year, for the Home tile: (number of plays it was counted from, minutes).
    pub home_minutes: Option<(usize, f64)>,
    // Years that have plays: (number of plays it was worked out from, years).
    pub years: Option<(usize, Vec<i32>)>,
}

pub enum DelResult { Done(PathBuf), Failed(PathBuf, String), Finished }

#[derive(Default)]
pub struct HealthState {
    pub scan: Option<health::Scan>,
    pub rx: Option<Receiver<health::Scan>>,
    pub tab: u8,
    pub ticked: HashSet<PathBuf>,
    pub confirm: bool,
    pub msg: String,
    pub del_rx: Option<Receiver<DelResult>>,
    pub deleted: usize,
    pub failed: Vec<String>,
}

#[derive(Default)]
pub struct SonarUi {
    pub open: bool,
    pub installed: Option<bool>,
    pub rx: Option<Receiver<Result<sonar::State, String>>>,
    pub state: Option<Result<sonar::State, String>>,
    pub btn: Option<egui::Rect>,
    pub rect: Option<egui::Rect>,
    pub switching: bool,
    // Without SteelSeries GG: Wulfify's own output devices (names) and the Windows default's name.
    pub devs: Option<(Vec<String>, String)>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn fmt_minutes(m: f64) -> String {
    let m = m.round() as i64;
    if m < 1000 { return format!("{m}"); }
    let s = m.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 { out.push(','); }
        out.push(ch);
    }
    out
}

impl WulfifyApp {
    // Opens a page from the sidebar or Home (closing any list that was open).
    pub(crate) fn open_page(&mut self, p: Page) {
        self.active_playlist = None;
        self.show_lyrics = false;
        self.liked_view = false;
        self.dl_view = false;
        self.yt_view = false;
        self.browse = Browse::None;
        self.page = p;
        self.page_key = format!("{}|{}", self.current_view_key(), self.yt_view);
    }

    // ---------------------------------------------------------------------------------------------
    // Listening history

    // Follows what is playing and adds finished listens to the log (stats.rs).
    pub(crate) fn stats_tick(&mut self, closing: bool) {
        let now = Instant::now();
        let dt = now.duration_since(self.stats_last).as_secs_f64().min(1.0);
        self.stats_last = now;
        let cur = if self.remote_target.is_none() { self.current.and_then(|i| self.library.tracks.get(i)) } else { None };
        let key = cur.map(|t| t.path.to_string_lossy().to_string());
        // The same song starting again (repeat one, or played again) counts as a new listen.
        let restarted = match (&self.listen, &key) {
            (Some(l), Some(k)) => &l.key == k && self.position + 5.0 < l.last_pos && self.position < 3.0,
            _ => false,
        };
        if closing || restarted || self.listen.as_ref().map(|l| &l.key) != key.as_ref() {
            if let Some(l) = self.listen.take() {
                if stats::finish(l) { self.plays_dirty_log = true; }
            }
            if !closing {
                if let Some(t) = cur { self.listen = Some(stats::Listen::new(t)); }
            }
        }
        if let Some(l) = self.listen.as_mut() {
            if self.playing { l.secs += dt; }
            l.last_pos = self.position;
        }
    }

    // The listening log (this PC's plus the other devices' shared ones), read again only after something
    // was added. Other devices' songs get this PC's key where the library has the same song.
    pub(crate) fn plays(&mut self) -> Arc<Vec<stats::Play>> {
        if self.plays_dirty_log || self.plays_cache.is_none() {
            self.plays_dirty_log = false;
            let mut by_item = std::collections::HashMap::new();
            let mut by_name = std::collections::HashMap::new();
            for t in &self.library.tracks {
                let key = t.path.to_string_lossy().to_string();
                let c = stats::canon(&key, &t.title, &t.artist);
                if let Some(id) = c.strip_prefix("i:") { by_item.insert(id.to_string(), key.clone()); }
                by_name.entry(stats::canon("", &t.title, &t.artist)).or_insert(key);
            }
            let mut all = stats::load();
            all.extend(stats::load_shared(&by_item, &by_name));
            all.sort_by_key(|p| p.start);
            self.plays_cache = Some(Arc::new(all));
        }
        self.plays_cache.clone().unwrap_or_default()
    }

    // ---------------------------------------------------------------------------------------------
    // Discord

    pub(crate) fn discord_tick(&mut self) {
        let client = if self.discord_on { self.discord_client.trim().to_string() } else { String::new() };
        let spotify = self.discord_spotify;
        let p = if self.discord_on && self.playing && self.remote_target.is_none() && !client.is_empty() {
            self.current.and_then(|i| self.library.tracks.get(i)).map(|t| {
                let start = now_ms() - (self.position * 1000.0) as i64;
                let dur = if self.duration > 0.0 { self.duration } else { t.duration_secs };
                discord::Presence {
                    title: t.title.clone(),
                    artist: t.artist.clone(),
                    album: t.album.clone(),
                    start_ms: start,
                    end_ms: start + (dur.max(1.0) * 1000.0) as i64,
                    cover: t.cover_path.clone(),
                    spotify,
                }
            })
        } else if self.discord_on && !client.is_empty() && !self.playing && (!self.phone_discord || self.remote_target.is_some()) {
            // Nothing plays here: show what another Wulfify device plays (the phone, or a device this PC
            // controls). Discord has no status for Android apps, so the phone's status comes from the PC.
            let now = now_ms();
            self.devices.iter()
                .filter(|d| d.item_id.is_some() && !d.paused && d.is_audio && !d.title.is_empty())
                .filter(|d| self.remote_target.as_deref().map_or(d.client == "Wulfify", |t| t == d.device_id))
                .next()
                .map(|d| {
                    let start = now - (d.position_now() * 1000.0) as i64;
                    let cover = self.library.tracks.iter()
                        .find(|t| t.title.eq_ignore_ascii_case(&d.title) && t.artist.eq_ignore_ascii_case(&d.artist))
                        .and_then(|t| t.cover_path.clone());
                    discord::Presence {
                        title: d.title.clone(),
                        artist: d.artist.clone(),
                        album: d.album.clone(),
                        start_ms: start,
                        end_ms: start + (d.duration.max(1.0) * 1000.0) as i64,
                        cover,
                        spotify,
                    }
                })
        } else { None };
        let key = self.discord_imgbb.trim().to_string();
        // The next songs, so their covers are ready when they start.
        if let Some(now) = &p {
            if self.playing && self.discord.wants_next(&format!("{}|{}", now.title, now.artist)) {
                let next = self.peek_ahead(discord::AHEAD).into_iter().filter_map(|i| self.library.tracks.get(i)).map(|t| discord::Presence {
                    title: t.title.clone(), artist: t.artist.clone(), album: t.album.clone(), start_ms: 0, end_ms: 0, cover: t.cover_path.clone(), spotify: false,
                }).collect();
                self.discord.next(next);
                // Covers uploaded since the last time go on to the phone, through the server.
                if self.has_jellyfin() && crate::covershare::take_fresh() {
                    self.push_pl(server::PlaylistOp::PushCovers { dev: crate::remote::machine_id() });
                }
            }
        }
        self.discord.update(&client, &key, p);
    }

    // The covers other devices uploaded for the Discord status, and this PC's for them (covershare.rs).
    pub(crate) fn sync_covers(&mut self, shared: &server::SharedDiscord) {
        let me = crate::remote::machine_id();
        let (send, get) = crate::covershare::compare(&shared.covers, &me);
        for (dev, at) in get { self.push_pl(server::PlaylistOp::PullCovers { dev, at }); }
        if send { self.push_pl(server::PlaylistOp::PushCovers { dev: me }); }
        // The ID and key for the phone went missing on the server (a new one, say): they are sent again.
        if !shared.client || (!shared.imgbb && !self.discord_imgbb.trim().is_empty()) { self.dc_shared = (String::new(), String::new()); }
    }

    // Settings > Discord
    pub(crate) fn discord_tab(&mut self, ui: &mut egui::Ui) {
        cards::card(ui, |ui| {
            cards::switch_row(ui, "Show what I'm listening to", "As your Discord status. Pausing clears it.", &mut self.discord_on);
            cards::switch_row(ui, "Add a \"Find on Spotify\" button", "Other people can click it to look the song up. Discord doesn't show buttons on your own status.", &mut self.discord_spotify);
        });
        cards::heading(ui, "Setup");
        cards::card(ui, |ui| {
            cards::row(ui, "Application ID", "Discord shows the name and icon of this application.", 230.0, |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.discord_client).desired_width(204.0).hint_text("1234567890123456789"));
            });
            cards::note(ui, "To get one: open discord.com/developers/applications, press New Application and name it Wulfify. Copy the Application ID from General Information. \
                You can add the Wulfify icon under App Icon. The Discord app has to be running on this PC, with Share my activity turned on.");
            cards::row(ui, "ImgBB key (optional)", "Your own album covers. Without it they come from Deezer.", 230.0, |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.discord_imgbb).desired_width(204.0).password(true));
            });
            cards::note(ui, "Discord can only show pictures from the internet, so each cover is shrunk and uploaded to ImgBB once, and your phone uses the same ones. Nothing else is uploaded. For a free key, sign up at imgbb.com, then open api.imgbb.com.");
            let now = self.discord.cover_note();
            if self.discord_on && !now.is_empty() { cards::note(ui, &now); }
        });
    }

    // Settings > Playback: what the speaker button next to the volume switches.
    pub(crate) fn output_settings(&mut self, ui: &mut egui::Ui) {
        let installed = self.sonar_available();
        cards::heading(ui, "Output device");
        cards::card(ui, |ui| {
            if !installed {
                cards::note(ui, "The speaker button next to the volume picks which device Wulfify plays through. Other apps aren't affected.");
                return;
            }
            cards::switch_row(ui, "SteelSeries GG (Sonar)", if self.sonar_enabled {
                "The speaker button next to the volume switches the real device (earphones, speakers) behind a Sonar channel."
            } else {
                "Off: the speaker button picks which Windows device Wulfify plays through. Other apps aren't affected."
            }, &mut self.sonar_enabled);
            if self.sonar_enabled {
                let keys = ["aux", "media", "game", "chat"];
                let names = ["Aux", "Media", "Game", "Chat"];
                let mut sel = keys.iter().position(|k| *k == self.sonar_channel).unwrap_or(0);
                if cards::row(ui, "Sonar channel", "The one Wulfify is set to in GG.", cards::width_of_choices(&names), |ui| cards::choice(ui, "sonar", &mut sel, &names)) {
                    self.sonar_channel = keys[sel].to_string();
                }
            }
        });
    }

    // ---------------------------------------------------------------------------------------------
    // SteelSeries output switch

    pub(crate) fn sonar_available(&mut self) -> bool {
        *self.sonar.installed.get_or_insert_with(sonar::installed)
    }

    fn sonar_refresh(&mut self) {
        let (tx, rx) = mpsc::channel();
        let ch = self.sonar_channel.clone();
        let ctx = self.yt_ctx();
        std::thread::spawn(move || { let _ = tx.send(sonar::state(&ch)); ctx.request_repaint(); });
        self.sonar.rx = Some(rx);
    }

    // Sonar mode: GG installed and its support turned on in Settings > App.
    pub(crate) fn sonar_mode(&mut self) -> bool {
        self.sonar_enabled && self.sonar_available()
    }

    // The speaker button in the player bar: Sonar's devices, or Wulfify's own output devices.
    pub(crate) fn output_button(&mut self, ui: &mut egui::Ui) {
        let sonar = self.sonar_mode();
        let tip = if sonar { "Output device (SteelSeries GG)" } else { "Output device" };
        let resp = crate::icon_button(ui, egui::vec2(30.0, 30.0), "speaker", self.sonar.open, false).on_hover_text(tip);
        self.sonar.btn = Some(resp.rect);
        if resp.clicked() {
            self.sonar.open = !self.sonar.open;
            if self.sonar.open {
                if sonar { self.sonar_refresh(); } else { self.sonar.devs = Some(crate::player::output_devices()); }
            }
        }
    }

    pub(crate) fn output_popup(&mut self, ctx: &egui::Context, bottom_pad: f32) {
        let got = self.sonar.rx.as_ref().and_then(|rx| rx.try_recv().ok());
        if let Some(r) = got { self.sonar.state = Some(r); self.sonar.rx = None; self.sonar.switching = false; }
        if !self.sonar.open { return; }
        if !self.sonar_mode() { self.output_devices_popup(ctx, bottom_pad); return; }
        let screen = ctx.screen_rect();
        let w = 340.0;
        let row_h = 44.0;
        let n = match &self.sonar.state { Some(Ok(s)) => s.devices.len().max(1), _ => 1 };
        let h = 56.0 + row_h * n as f32 + 44.0;
        let pos = egui::pos2(screen.right() - 14.0 - w, screen.bottom() - bottom_pad - 8.0 - h);
        let rect = egui::Rect::from_min_size(pos, egui::vec2(w, h));
        self.sonar.rect = Some(rect);
        let ch_name = match self.sonar_channel.as_str() { "media" => "Media", "game" => "Game", "chat" => "Chat", _ => "Aux" };
        let mut pick: Option<String> = None;
        let state = self.sonar.state.as_ref();
        let loading = self.sonar.rx.is_some();
        egui::Area::new("sonar_popup".into()).order(egui::Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
            let (r, bg_resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click_and_drag());
            crate::no_hand(ctx, bg_resp.id);
            ui.painter().add(glass_shape(ctx, r, 18.0));
            let title = match state { Some(Ok(s)) if s.streamer => "Output (Sonar, streamer mode)".to_string(), _ => format!("Output (Sonar {ch_name})") };
            ui.painter().text(egui::pos2(r.left() + 18.0, r.top() + 26.0), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(16.0), crate::theme::text());
            if loading { ui.painter().text(egui::pos2(r.right() - 18.0, r.top() + 26.0), egui::Align2::RIGHT_CENTER, "...", egui::FontId::proportional(16.0), crate::theme::muted()); }
            match state {
                Some(Ok(s)) => {
                    if s.devices.is_empty() {
                        ui.painter().text(egui::pos2(r.left() + 18.0, r.top() + 70.0), egui::Align2::LEFT_CENTER, "No output devices found", egui::FontId::proportional(13.0), crate::theme::muted());
                    }
                    for (i, d) in s.devices.iter().enumerate() {
                        let row = egui::Rect::from_min_size(egui::pos2(r.left() + 8.0, r.top() + 52.0 + row_h * i as f32), egui::vec2(w - 16.0, row_h - 4.0));
                        let resp = ui.interact(row, ui.id().with(("sonar_dev", i)), egui::Sense::click());
                        let cur = d.id == s.current;
                        if resp.hovered() || cur { ui.painter().rect_filled(row, 10.0, crate::theme::row_hover(if cur { 1.6 } else { 1.0 })); }
                        let col = if cur { crate::theme::accent() } else { crate::theme::text() };
                        ui.painter().with_clip_rect(row.shrink2(egui::vec2(10.0, 0.0))).text(egui::pos2(row.left() + 14.0, row.center().y), egui::Align2::LEFT_CENTER, &d.name, egui::FontId::proportional(14.0), col);
                        if cur { ui.painter().circle_filled(egui::pos2(row.right() - 16.0, row.center().y), 4.0, crate::theme::accent()); }
                        if resp.clicked() && !cur { pick = Some(d.id.clone()); }
                    }
                }
                Some(Err(e)) => {
                    ui.painter().with_clip_rect(r.shrink(12.0)).text(egui::pos2(r.left() + 18.0, r.top() + 70.0), egui::Align2::LEFT_CENTER, e, egui::FontId::proportional(13.0), crate::theme::muted());
                }
                None => {}
            }
            let foot = match state {
                Some(Ok(s)) if s.streamer => "Streamer mode: this switches your personal (monitoring) mix.".to_string(),
                _ => format!("Switches the device behind Sonar's {ch_name} channel (Settings > Playback)."),
            };
            let fr = egui::Rect::from_min_size(egui::pos2(r.left() + 18.0, r.bottom() - 34.0), egui::vec2(w - 36.0, 28.0));
            ui.painter().with_clip_rect(fr).text(fr.left_center(), egui::Align2::LEFT_CENTER, foot, egui::FontId::proportional(11.0), crate::theme::muted());
        });
        if let Some(id) = pick {
            let (tx, rx) = mpsc::channel();
            let ch = self.sonar_channel.clone();
            let ctx2 = ctx.clone();
            std::thread::spawn(move || {
                let r = sonar::set(&ch, &id).and_then(|_| sonar::state(&ch));
                let _ = tx.send(r);
                ctx2.request_repaint();
            });
            self.sonar.rx = Some(rx);
            self.sonar.switching = true;
            // Show the choice straight away.
            if let Some(Ok(s)) = self.sonar.state.as_mut() { s.current = String::new(); }
        } else if ctx.input(|i| i.pointer.primary_clicked()) {
            if let Some(pp) = ctx.input(|i| i.pointer.interact_pos()) {
                if !rect.contains(pp) && !self.sonar.btn.map_or(false, |b| b.contains(pp)) { self.sonar.open = false; }
            }
        }
    }

    // Without SteelSeries GG: pick the Windows output device Wulfify plays through.
    fn output_devices_popup(&mut self, ctx: &egui::Context, bottom_pad: f32) {
        let (names, default) = self.sonar.devs.clone().unwrap_or_default();
        let screen = ctx.screen_rect();
        let w = 340.0;
        let row_h = 44.0;
        let n = names.len() + 1;
        let h = 56.0 + row_h * n as f32 + 44.0;
        let pos = egui::pos2(screen.right() - 14.0 - w, screen.bottom() - bottom_pad - 8.0 - h);
        let rect = egui::Rect::from_min_size(pos, egui::vec2(w, h));
        self.sonar.rect = Some(rect);
        // A device that has gone away counts as the default.
        let current = if self.output_device.is_empty() || !names.contains(&self.output_device) { String::new() } else { self.output_device.clone() };
        let mut pick: Option<String> = None;
        egui::Area::new("output_devices_popup".into()).order(egui::Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
            let (r, bg_resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click_and_drag());
            crate::no_hand(ctx, bg_resp.id);
            ui.painter().add(glass_shape(ctx, r, 18.0));
            ui.painter().text(egui::pos2(r.left() + 18.0, r.top() + 26.0), egui::Align2::LEFT_CENTER, "Output device", egui::FontId::proportional(16.0), crate::theme::text());
            let mut rows: Vec<(String, String)> = vec![(String::new(), if default.is_empty() { "Windows default".to_string() } else { format!("Windows default ({default})") })];
            rows.extend(names.iter().map(|d| (d.clone(), d.clone())));
            for (i, (id, label)) in rows.iter().enumerate() {
                let row = egui::Rect::from_min_size(egui::pos2(r.left() + 8.0, r.top() + 52.0 + row_h * i as f32), egui::vec2(w - 16.0, row_h - 4.0));
                let resp = ui.interact(row, ui.id().with(("out_dev", i)), egui::Sense::click());
                let cur = *id == current;
                if resp.hovered() || cur { ui.painter().rect_filled(row, 10.0, crate::theme::row_hover(if cur { 1.6 } else { 1.0 })); }
                let col = if cur { crate::theme::accent() } else { crate::theme::text() };
                ui.painter().with_clip_rect(row.shrink2(egui::vec2(10.0, 0.0)).with_max_x(row.right() - 28.0)).text(egui::pos2(row.left() + 14.0, row.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(14.0), col);
                if cur { ui.painter().circle_filled(egui::pos2(row.right() - 16.0, row.center().y), 4.0, crate::theme::accent()); }
                if resp.clicked() && !cur { pick = Some(id.clone()); }
            }
            let fr = egui::Rect::from_min_size(egui::pos2(r.left() + 18.0, r.bottom() - 34.0), egui::vec2(w - 36.0, 28.0));
            ui.painter().with_clip_rect(fr).text(fr.left_center(), egui::Align2::LEFT_CENTER, "Only Wulfify's sound moves; other apps stay where they are.", egui::FontId::proportional(11.0), crate::theme::muted());
        });
        if let Some(id) = pick {
            self.output_device = id.clone();
            let _ = self.tx.send(crate::player::AudioCommand::SetDevice(id));
        } else if ctx.input(|i| i.pointer.primary_clicked()) {
            if let Some(pp) = ctx.input(|i| i.pointer.interact_pos()) {
                if !rect.contains(pp) && !self.sonar.btn.map_or(false, |b| b.contains(pp)) { self.sonar.open = false; }
            }
        }
    }

    // ---------------------------------------------------------------------------------------------
    // Home

    // One picture tile. Right click to choose its own picture.
    #[allow(clippy::too_many_arguments)]
    fn home_tile(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, rect: egui::Rect, key: &str, title: &str, sub: &str, icon: &str, variant: usize, collage: &[PathBuf], round: bool) -> egui::Response {
        let resp = ui.interact(rect, egui::Id::new(("home_tile", key)), egui::Sense::click());
        let rounding = 16.0;
        let bkey = format!("home:{key}");
        let own = self.banners.get(&bkey).cloned().and_then(|p| images::texture(ctx, &p, 2048));
        if let Some(tex) = own {
            let uv = images::cover_uv(rect.size(), tex.size_vec2(), 0.5);
            egui::Image::new(egui::load::SizedTexture::new(tex.id(), rect.size())).uv(uv).rounding(egui::Rounding::same(rounding)).paint_at(ui, rect);
        } else if !collage.is_empty() {
            // Covers side by side across the tile.
            ui.painter().rect_filled(rect, rounding, crate::theme::controls());
            let side = rect.height();
            let clip = ui.painter().with_clip_rect(rect);
            let mut x = rect.left();
            for p in collage {
                if x >= rect.right() { break; }
                if let Some(id) = self.cover_tex(ctx, p) {
                    let r = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(side, side));
                    if round {
                        let mut shape = egui::epaint::RectShape::filled(r.shrink(6.0), egui::Rounding::same(side / 2.0), egui::Color32::WHITE);
                        shape.fill_texture_id = id;
                        shape.uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                        clip.add(shape);
                    } else {
                        clip.image(id, r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                    }
                    x += side;
                }
            }
        } else {
            let tex = banner_tex(ctx, variant);
            let uv = images::cover_uv(rect.size(), tex.size_vec2(), 0.5);
            egui::Image::new(egui::load::SizedTexture::new(tex.id(), rect.size())).uv(uv).rounding(egui::Rounding::same(rounding)).paint_at(ui, rect);
        }
        // Darker towards the bottom so the text reads on any picture.
        let shade = egui::Rect::from_min_max(egui::pos2(rect.left(), rect.top() + rect.height() * 0.35), rect.max);
        let mut mesh = egui::Mesh::default();
        let (t, b) = (egui::Color32::from_black_alpha(0), egui::Color32::from_black_alpha(if resp.hovered() { 150 } else { 190 }));
        mesh.colored_vertex(shade.left_top(), t);
        mesh.colored_vertex(shade.right_top(), t);
        mesh.colored_vertex(shade.right_bottom(), b);
        mesh.colored_vertex(shade.left_bottom(), b);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        ui.painter().with_clip_rect(rect.shrink(1.0)).add(mesh);
        ui.painter().rect_stroke(rect, rounding, egui::Stroke::new(if resp.hovered() { 1.5_f32 } else { 1.0_f32 }, crate::theme::border(if resp.hovered() { 70 } else { 34 })));
        paint_icon(ui.painter(), egui::pos2(rect.left() + 26.0, rect.bottom() - 46.0), icon, crate::theme::text());
        ui.painter().text(egui::pos2(rect.left() + 44.0, rect.bottom() - 46.0), egui::Align2::LEFT_CENTER, title, bold(20.0), crate::theme::text());
        ui.painter().with_clip_rect(rect).text(egui::pos2(rect.left() + 18.0, rect.bottom() - 20.0), egui::Align2::LEFT_CENTER, sub, egui::FontId::proportional(13.0), crate::theme::text_soft());
        let has_own = self.banners.contains_key(&bkey);
        let mut choose = false;
        let mut reset = false;
        resp.context_menu(|ui| {
            ui.set_min_width(250.0);
            ui.set_max_width(250.0);
            if crate::menu_item(ui, "image", "Choose image...").clicked() { choose = true; ui.close_menu(); }
            if has_own && crate::menu_item(ui, "close", "Use default image").clicked() { reset = true; ui.close_menu(); }
            ui.add(egui::Label::new(egui::RichText::new("PNG, JPEG or WebP, at least 900 x 450. The picture is cropped to fill the tile.").size(11.5).color(crate::theme::muted())).wrap());
        });
        if choose {
            let slug = format!("home_{key}");
            match images::pick_and_import(&slug) {
                Some(Ok(p)) => { self.banners.insert(bkey.clone(), p); }
                Some(Err(e)) => self.toast(e),
                None => {}
            }
        }
        if reset { images::forget(&format!("home_{key}")); self.banners.remove(&bkey); }
        resp
    }

    pub(crate) fn home_page(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        ui.painter().add(glass_shape(ctx, rect, 20.0));
        self.ensure_browse_cache(false);
        let (n_albums, n_artists, album_covers, artist_pics) = match &self.browse_cache {
            Some(c) => {
                let covers: Vec<PathBuf> = c.albums.iter().filter_map(|a| a.cover.clone()).take(12).collect();
                let pics: Vec<PathBuf> = {
                    let mut v: Vec<&crate::ArtistEntry> = c.artists.iter().collect();
                    v.sort_by(|a, b| b.tracks.len().cmp(&a.tracks.len()));
                    v.iter().filter_map(|a| self.artist_image_path(&a.key).or_else(|| a.fallback.clone())).take(12).collect()
                };
                (c.albums.len(), c.artists.len(), covers, pics)
            }
            None => (0, 0, Vec::new(), Vec::new()),
        };
        let plays = self.plays();
        let minutes_year = match self.wrapped.home_minutes {
            Some((n, m)) if n == plays.len() => m,
            _ => {
                let r = stats::report(&plays, stats::now_period_year(), &[]);
                self.wrapped.home_minutes = Some((plays.len(), r.minutes));
                r.minutes
            }
        };
        // The health check runs once in the background so the tile can say whether anything needs a look.
        self.poll_health();
        if self.health.scan.is_none() && self.health.rx.is_none() && !self.library.tracks.is_empty() { self.start_health_scan(); }
        let issues = self.health.scan.as_ref().map(|s| s.issues());
        let recent = stats::recent(&plays, 16);
        let yt_jobs = self.yt_jobs_count();
        let hour = {
            use chrono::Timelike;
            chrono::Local::now().hour()
        };
        let greet = if hour < 5 { "Good night" } else if hour < 12 { "Good morning" } else if hour < 18 { "Good afternoon" } else { "Good evening" };
        let mut go: Option<&'static str> = None;
        let mut play_key: Option<String> = None;
        let inner = rect.shrink2(egui::vec2(26.0, 20.0));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.label(egui::RichText::new(greet).size(30.0).strong().family(bold_family()));
                ui.add_space(14.0);
                let gap = 16.0;
                let w = ui.available_width();
                let cols = if w > 1100.0 { 3 } else { 2 };
                let tw = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor();
                let th = (tw * 0.42).clamp(130.0, 190.0);
                let year = { use chrono::Datelike; chrono::Local::now().year() };
                let tiles: Vec<(&'static str, String, String, &'static str, usize, Vec<PathBuf>, bool)> = vec![
                    ("albums", "Albums".into(), format!("{n_albums} albums"), "album", 0, album_covers.clone(), false),
                    ("artists", "Artists".into(), format!("{n_artists} artists"), "artist", 1, artist_pics.clone(), true),
                    ("wrapped", "Your Wrapped".into(), if minutes_year > 0.5 { format!("{} minutes listened in {year}", fmt_minutes(minutes_year)) } else { "Your listening stats".into() }, "music", 2, Vec::new(), false),
                    ("downloaded", "Downloaded".into(), format!("{} songs on this PC", self.dl_count.2), "downloaded", 3, Vec::new(), false),
                    ("youtube", "YouTube".into(), if yt_jobs > 0 { format!("{yt_jobs} downloading") } else { "Search & download".into() }, "search", 1, Vec::new(), false),
                    ("health", "Library health".into(), match issues { Some(0) => "No problems found".into(), Some(n) => format!("{n} thing(s) to look at"), None => "Duplicates and missing details".into() }, "edit", 0, Vec::new(), false),
                ];
                let rows = (tiles.len() + cols - 1) / cols;
                for r in 0..rows {
                    let (row_rect, _) = ui.allocate_exact_size(egui::vec2(w, th), egui::Sense::hover());
                    for c in 0..cols {
                        let i = r * cols + c;
                        let Some((key, title, sub, icon, variant, collage, round)) = tiles.get(i) else { break };
                        let tr = egui::Rect::from_min_size(egui::pos2(row_rect.left() + c as f32 * (tw + gap), row_rect.top()), egui::vec2(tw, th));
                        if ui.is_rect_visible(tr) && self.home_tile(ctx, ui, tr, key, title, sub, icon, *variant, collage, *round).clicked() { go = Some(*key); }
                    }
                    ui.add_space(gap);
                }
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Recently played").size(20.0).strong().family(bold_family()));
                ui.add_space(8.0);
                if recent.is_empty() {
                    ui.label(egui::RichText::new("Songs you listen to for at least 30 seconds show up here.").color(crate::theme::muted()));
                } else {
                    egui::ScrollArea::horizontal().id_salt("recent_row").auto_shrink([false, true]).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 16.0;
                            for p in &recent {
                                let side = 140.0;
                                let (cr, resp) = ui.allocate_exact_size(egui::vec2(side, side + 44.0), egui::Sense::click());
                                if resp.hovered() { ui.painter().rect_filled(cr.expand(6.0), 12.0, crate::theme::row_hover(1.0)); }
                                let img = egui::Rect::from_min_size(cr.min, egui::vec2(side, side));
                                let cover = self.index_of(std::path::Path::new(&p.key)).and_then(|i| self.library.tracks.get(i)).and_then(|t| t.cover_path.clone());
                                match cover.and_then(|c| self.cover_tex(ctx, &c)) {
                                    Some(id) => { egui::Image::new(egui::load::SizedTexture::new(id, img.size())).rounding(egui::Rounding::same(10.0)).paint_at(ui, img); }
                                    None => {
                                        ui.painter().rect_filled(img, 10.0, crate::theme::controls());
                                        paint_icon(ui.painter(), img.center(), "music", crate::theme::dimmed());
                                    }
                                }
                                let tp = ui.painter().with_clip_rect(cr.expand2(egui::vec2(0.0, 2.0)));
                                tp.text(egui::pos2(cr.left(), img.bottom() + 14.0), egui::Align2::LEFT_CENTER, &p.title, egui::FontId::proportional(14.0), crate::theme::text());
                                tp.text(egui::pos2(cr.left(), img.bottom() + 33.0), egui::Align2::LEFT_CENTER, &p.artist, egui::FontId::proportional(12.5), crate::theme::muted());
                                if resp.clicked() { play_key = Some(p.key.clone()); }
                            }
                        });
                    });
                }
                ui.add_space(20.0);
            });
        });
        if let Some(k) = play_key {
            match self.index_of(std::path::Path::new(&k)) {
                Some(i) => {
                    self.context = recent.iter().map(|p| PathBuf::from(&p.key)).filter(|p| self.index_of(p).is_some()).collect();
                    self.play_index(i);
                }
                None => self.toast("That song is no longer in your library"),
            }
        }
        match go {
            Some("albums") => { self.open_page(Page::List); self.browse = Browse::Albums; self.search.clear(); }
            Some("artists") => { self.open_page(Page::List); self.browse = Browse::Artists; self.search.clear(); }
            Some("downloaded") => { self.open_page(Page::List); self.dl_view = true; }
            Some("youtube") => { self.open_page(Page::List); self.yt_view = true; self.yt_focus(); }
            Some("wrapped") => self.open_page(Page::Wrapped),
            Some("health") => self.open_page(Page::Health),
            _ => {}
        }
    }

    // ---------------------------------------------------------------------------------------------
    // Wrapped

    fn ranked_image(&mut self, kind: u8, r: &stats::Ranked) -> Option<PathBuf> {
        match kind {
            0 => self.index_of(std::path::Path::new(&r.key)).and_then(|i| self.library.tracks.get(i)).and_then(|t| t.cover_path.clone()),
            1 => self.artist_image_path(&r.key).or_else(|| self.browse_cache.as_ref().and_then(|c| c.artists.iter().find(|a| a.key == r.key)).and_then(|a| a.fallback.clone())),
            _ => {
                let (al, ar) = (r.title.to_lowercase(), r.sub.to_lowercase());
                self.browse_cache.as_ref().and_then(|c| {
                    c.albums.iter().find(|a| a.name.to_lowercase() == al && a.artist.to_lowercase() == ar)
                        .or_else(|| c.albums.iter().find(|a| a.name.to_lowercase() == al))
                        .and_then(|a| a.cover.clone().or_else(|| a.fallback.clone()))
                })
            }
        }
    }

    fn ranked_list(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, title: &str, kind: u8, items: &[stats::Ranked], n: usize) {
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(title).size(18.0).strong().family(bold_family()));
            ui.add_space(6.0);
            if items.is_empty() { ui.label(egui::RichText::new("Nothing yet").color(crate::theme::muted())); }
            for (i, r) in items.iter().take(n).enumerate() {
                let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 52.0), egui::Sense::hover());
                let p = ui.painter().with_clip_rect(row);
                p.text(egui::pos2(row.left() + 14.0, row.center().y), egui::Align2::CENTER_CENTER, format!("{}", i + 1), bold(15.0), if i < 3 { crate::theme::accent() } else { crate::theme::muted() });
                let img = egui::Rect::from_min_size(egui::pos2(row.left() + 32.0, row.center().y - 21.0), egui::vec2(42.0, 42.0));
                let round = if kind == 1 { 21.0 } else { 6.0 };
                match self.ranked_image(kind, r).and_then(|pth| self.cover_tex_small(ctx, &pth)) {
                    Some(id) => { egui::Image::new(egui::load::SizedTexture::new(id, img.size())).rounding(egui::Rounding::same(round)).paint_at(ui, img); }
                    None => { ui.painter().rect_filled(img, round, crate::theme::controls()); }
                }
                let tx = img.right() + 12.0;
                let right = format!("{} play{}", r.plays, if r.plays == 1 { "" } else { "s" });
                let tclip = ui.painter().with_clip_rect(egui::Rect::from_min_max(egui::pos2(tx, row.top()), egui::pos2(row.right() - 70.0, row.bottom())));
                tclip.text(egui::pos2(tx, row.center().y - (if r.sub.is_empty() { 0.0 } else { 9.0 })), egui::Align2::LEFT_CENTER, &r.title, egui::FontId::proportional(14.5), crate::theme::text());
                if !r.sub.is_empty() { tclip.text(egui::pos2(tx, row.center().y + 10.0), egui::Align2::LEFT_CENTER, &r.sub, egui::FontId::proportional(12.5), crate::theme::muted()); }
                p.text(egui::pos2(row.right() - 4.0, row.center().y), egui::Align2::RIGHT_CENTER, right, egui::FontId::proportional(12.0), crate::theme::dimmed());
            }
        });
    }

    fn bars(ui: &mut egui::Ui, title: &str, data: &[(String, f64)], label_every: usize, h: f32) {
        ui.label(egui::RichText::new(title).size(18.0).strong().family(bold_family()));
        ui.add_space(6.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h + 22.0), egui::Sense::hover());
        let max = data.iter().map(|d| d.1).fold(0.0f64, f64::max).max(1.0);
        let n = data.len().max(1) as f32;
        let bw = r.width() / n;
        let p = ui.painter();
        for (i, (lab, v)) in data.iter().enumerate() {
            let bh = ((*v / max) as f32 * h).max(if *v > 0.0 { 3.0 } else { 1.0 });
            let x = r.left() + bw * i as f32;
            let bar = egui::Rect::from_min_max(egui::pos2(x + bw * 0.18, r.top() + h - bh), egui::pos2(x + bw * 0.82, r.top() + h));
            p.rect_filled(bar, 3.0, if *v >= max - 0.001 && *v > 0.0 { crate::theme::accent() } else { crate::theme::controls_light() });
            if label_every > 0 && i % label_every == 0 {
                p.text(egui::pos2(x + bw / 2.0, r.top() + h + 11.0), egui::Align2::CENTER_CENTER, lab, egui::FontId::proportional(11.0), crate::theme::muted());
            }
        }
    }

    fn stat_card(ui: &mut egui::Ui, w: f32, big: &str, small: &str) {
        let (r, _) = ui.allocate_exact_size(egui::vec2(w, 84.0), egui::Sense::hover());
        ui.painter().rect_filled(r, 14.0, crate::theme::controls());
        ui.painter().text(egui::pos2(r.left() + 16.0, r.top() + 32.0), egui::Align2::LEFT_CENTER, big, bold(26.0), crate::theme::text());
        ui.painter().text(egui::pos2(r.left() + 16.0, r.top() + 62.0), egui::Align2::LEFT_CENTER, small, egui::FontId::proportional(12.5), crate::theme::muted());
    }

    pub(crate) fn wrapped_page(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        ui.painter().add(glass_shape(ctx, rect, 20.0));
        self.ensure_browse_cache(false);
        let plays = self.plays();
        let period = *self.wrapped.period.get_or_insert_with(stats::now_period_year);
        let protected = self.protected_names();
        let key = format!("{}|{}", period.label(), plays.len());
        if self.wrapped.report.as_ref().map_or(true, |r| r.0 != key) {
            self.wrapped.report = Some((key.clone(), stats::report(&plays, period, &protected)));
        }
        let mut choices: Vec<stats::Period> = vec![stats::now_period_month()];
        if self.wrapped.years.as_ref().map_or(true, |y| y.0 != plays.len()) { self.wrapped.years = Some((plays.len(), stats::years(&plays))); }
        let years = self.wrapped.years.as_ref().map(|y| y.1.clone()).unwrap_or_default();
        let this_year = stats::now_period_year();
        choices.push(this_year);
        for y in years { let p = stats::Period::Year(y); if p != this_year { choices.push(p); } }
        choices.push(stats::Period::AllTime);
        let mut new_period: Option<stats::Period> = None;
        let Some((_, rep)) = self.wrapped.report.take() else { return };
        let inner = rect.shrink2(egui::vec2(26.0, 20.0));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Your Wrapped").size(30.0).strong().family(bold_family()));
                    ui.add_space(12.0);
                    for (i, c) in choices.iter().enumerate() {
                        let label = if i == 0 { "This month".to_string() } else { c.label() };
                        if ui.selectable_label(*c == period, label).clicked() { new_period = Some(*c); }
                    }
                });
                ui.add_space(14.0);
                if rep.plays == 0 {
                    ui.label(egui::RichText::new(format!("Nothing played in {} yet.", rep.period.label())).size(15.0));
                    ui.label(egui::RichText::new("Wulfify counts a play once you have listened to a song for 30 seconds (or half of a short song). Stats start from the version that added this page.").color(crate::theme::muted()));
                    return;
                }
                // Top artist banner.
                if let Some(top) = rep.top_artists.first().cloned() {
                    let (hr, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 190.0), egui::Sense::hover());
                    ui.painter().rect_filled(hr, 18.0, crate::theme::controls());
                    let img = egui::Rect::from_min_size(egui::pos2(hr.left() + 20.0, hr.top() + 15.0), egui::vec2(160.0, 160.0));
                    match self.ranked_image(1, &top).and_then(|p| self.cover_tex(ctx, &p)) {
                        Some(id) => { egui::Image::new(egui::load::SizedTexture::new(id, img.size())).rounding(egui::Rounding::same(80.0)).paint_at(ui, img); }
                        None => { ui.painter().circle_filled(img.center(), 80.0, crate::theme::controls_light()); }
                    }
                    let tx = img.right() + 26.0;
                    let p = ui.painter().with_clip_rect(hr.shrink(4.0));
                    p.text(egui::pos2(tx, hr.top() + 52.0), egui::Align2::LEFT_CENTER, "YOUR TOP ARTIST", egui::FontId::proportional(12.0), crate::theme::muted());
                    p.text(egui::pos2(tx, hr.top() + 92.0), egui::Align2::LEFT_CENTER, &top.title, bold(36.0), crate::theme::text());
                    p.text(egui::pos2(tx, hr.top() + 132.0), egui::Align2::LEFT_CENTER, format!("{} minutes  \u{b7}  {} plays", fmt_minutes(top.minutes), top.plays), egui::FontId::proportional(14.0), crate::theme::text_soft());
                    ui.add_space(14.0);
                }
                // Numbers.
                let gap = 12.0;
                let cw = ((ui.available_width() - gap * 4.0) / 5.0).floor();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    Self::stat_card(ui, cw, &fmt_minutes(rep.minutes), "minutes listened");
                    Self::stat_card(ui, cw, &fmt_minutes(rep.plays as f64), "plays");
                    Self::stat_card(ui, cw, &fmt_minutes(rep.songs as f64), "different songs");
                    Self::stat_card(ui, cw, &fmt_minutes(rep.artists_count as f64), "artists");
                    Self::stat_card(ui, cw, &format!("{}", rep.days_listened), "days you listened");
                });
                ui.add_space(18.0);
                // Top lists side by side.
                let n = if self.wrapped.show_all { 50 } else { 10 };
                let colw = ((ui.available_width() - 2.0 * 24.0) / 3.0).floor();
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 24.0;
                    ui.allocate_ui(egui::vec2(colw, 0.0), |ui| { ui.set_width(colw); self.ranked_list(ctx, ui, "Top songs", 0, &rep.top_songs, n); });
                    ui.allocate_ui(egui::vec2(colw, 0.0), |ui| { ui.set_width(colw); self.ranked_list(ctx, ui, "Top artists", 1, &rep.top_artists, n); });
                    ui.allocate_ui(egui::vec2(colw, 0.0), |ui| { ui.set_width(colw); self.ranked_list(ctx, ui, "Top albums", 2, &rep.top_albums, n); });
                });
                let more = rep.top_songs.len() > 10 || rep.top_artists.len() > 10 || rep.top_albums.len() > 10;
                if more && ui.button(if self.wrapped.show_all { "Show top 10" } else { "Show top 50" }).clicked() { self.wrapped.show_all = !self.wrapped.show_all; }
                ui.add_space(20.0);
                // Charts.
                let tl_title = match rep.period { stats::Period::Year(_) => "Minutes by month", stats::Period::Month(_, _) => "Minutes by day", stats::Period::AllTime => "Minutes by year" };
                let every = match rep.period { stats::Period::Month(_, _) => 5, _ => 1 };
                if !rep.timeline.is_empty() { Self::bars(ui, tl_title, &rep.timeline, every, 120.0); ui.add_space(16.0); }
                let hours: Vec<(String, f64)> = rep.by_hour.iter().enumerate().map(|(h, m)| (match h { 0 => "12am".to_string(), 12 => "12pm".to_string(), h if h < 12 => format!("{h}am"), h => format!("{}pm", h - 12) }, *m)).collect();
                Self::bars(ui, "When you listen", &hours, 3, 90.0);
                if let Some((peak, _)) = rep.by_hour.iter().enumerate().max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal)) {
                    ui.label(egui::RichText::new(format!("You listen most around {}.", hours[peak].0)).color(crate::theme::muted()));
                }
                ui.add_space(16.0);
                // Facts.
                ui.label(egui::RichText::new("Highlights").size(18.0).strong().family(bold_family()));
                ui.add_space(4.0);
                if let Some((d, m)) = &rep.best_day { ui.label(format!("Your biggest day: {d}, with {} minutes.", fmt_minutes(*m))); }
                if let Some((t, a)) = &rep.first_song { ui.label(format!("First song of {}: {t}{}", rep.period.label(), if a.is_empty() { String::new() } else { format!(" by {a}") })); }
                if let Some(s) = rep.top_songs.first() { ui.label(format!("Most played song: {} ({} plays).", s.title, s.plays)); }
                if !rep.new_artists.is_empty() {
                    let names: Vec<&str> = rep.new_artists.iter().take(12).map(|s| s.as_str()).collect();
                    ui.label(format!("New artists you found ({}): {}{}", rep.new_artists.len(), names.join(", "), if rep.new_artists.len() > 12 { "..." } else { "" }));
                }
                ui.add_space(20.0);
            });
        });
        self.wrapped.report = Some((key, rep));
        if let Some(p) = new_period { self.wrapped.period = Some(p); self.wrapped.show_all = false; }
    }

    // ---------------------------------------------------------------------------------------------
    // Library health

    fn start_health_scan(&mut self) {
        let tracks = self.library.tracks.clone();
        let (tx, rx) = mpsc::channel();
        let ctx = self.yt_ctx();
        std::thread::spawn(move || { let _ = tx.send(health::scan(&tracks)); ctx.request_repaint(); });
        self.health.rx = Some(rx);
        self.health.msg.clear();
    }

    // Removes songs from the library and playlists (after they were deleted).
    fn forget_paths(&mut self, gone: &HashSet<PathBuf>) {
        if gone.is_empty() { return; }
        let current_path = self.current.and_then(|i| self.library.tracks.get(i)).map(|t| t.path.clone());
        let removing_current = current_path.as_ref().map_or(false, |p| gone.contains(p));
        self.library.tracks.retain(|t| !gone.contains(&t.path));
        for pl in &mut self.library.playlists { pl.tracks.retain(|p| !gone.contains(p)); }
        self.queue.retain(|p| !gone.contains(p));
        self.context.retain(|p| !gone.contains(p));
        if removing_current {
            let _ = self.tx.send(crate::player::AudioCommand::Stop);
            self.current = None; self.playing = false; self.position = 0.0; self.duration = 0.0;
        } else if let Some(path) = current_path {
            self.current = self.library.tracks.iter().position(|t| t.path == path);
        }
        self.selected_paths.retain(|p| !gone.contains(p));
        self.library.save();
        self.browse_cache = None;
        self.remote_map = None;
        self.remote_cache = None;
    }

    fn start_delete(&mut self, paths: Vec<PathBuf>) {
        let servers = self.servers.clone();
        let (tx, rx) = mpsc::channel();
        let ctx = self.yt_ctx();
        std::thread::spawn(move || {
            for p in paths {
                let r = if server::is_remote(&p) {
                    match (server::find(&servers, &p).cloned(), server::split(&p)) {
                        (Some(s), Some((_, id))) if s.kind == server::Kind::Jellyfin => server::jf_delete_item(s, id),
                        _ => Err("only songs on a Jellyfin server can be deleted from here".into()),
                    }
                } else if winsys::recycle(&p) { Ok(()) } else { Err("could not move the file to the Recycle Bin".into()) };
                let _ = tx.send(match r { Ok(()) => DelResult::Done(p), Err(e) => DelResult::Failed(p, e) });
                ctx.request_repaint();
            }
            let _ = tx.send(DelResult::Finished);
            ctx.request_repaint();
        });
        self.health.del_rx = Some(rx);
        self.health.deleted = 0;
        self.health.failed.clear();
    }

    fn poll_health(&mut self) {
        let got = self.health.rx.as_ref().and_then(|rx| rx.try_recv().ok());
        if let Some(scan) = got {
            // Every copy except the suggested one starts ticked.
            self.health.ticked = scan.dups.iter().flat_map(|g| g.items.iter().filter(|p| **p != g.keep).cloned().collect::<Vec<_>>()).collect();
            self.health.scan = Some(scan);
            self.health.rx = None;
        }
        let mut gone: HashSet<PathBuf> = HashSet::new();
        let mut finished = false;
        if let Some(rx) = &self.health.del_rx {
            while let Ok(m) = rx.try_recv() {
                match m {
                    DelResult::Done(p) => { gone.insert(p); }
                    DelResult::Failed(p, e) => self.health.failed.push(format!("{}: {e}", p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| p.to_string_lossy().to_string()))),
                    DelResult::Finished => finished = true,
                }
            }
        }
        if !gone.is_empty() {
            self.health.deleted += gone.len();
            let any_server = gone.iter().any(|p| server::is_remote(p));
            for p in &gone { self.health.ticked.remove(p); }
            if let Some(s) = self.health.scan.as_mut() {
                for g in &mut s.dups { g.items.retain(|p| !gone.contains(p)); }
                s.dups.retain(|g| g.items.len() >= 2);
                s.missing.retain(|m| !gone.contains(&m.path));
                s.broken.retain(|p| !gone.contains(p));
            }
            self.forget_paths(&gone);
            if any_server { self.lib_sync_at = Some(Instant::now() + Duration::from_secs(5)); }
        }
        if finished {
            self.health.del_rx = None;
            let mut msg = format!("Deleted {} song(s).", self.health.deleted);
            if !self.health.failed.is_empty() { msg.push_str(&format!(" {} could not be deleted: {}", self.health.failed.len(), self.health.failed.join("; "))); }
            self.health.msg = msg;
        }
    }

    pub(crate) fn health_page(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        self.poll_health();
        if self.health.scan.is_none() && self.health.rx.is_none() { self.start_health_scan(); }
        let rect = ui.max_rect();
        ui.painter().add(glass_shape(ctx, rect, 20.0));
        let inner = rect.shrink2(egui::vec2(26.0, 20.0));
        let mut rescan = false;
        let mut edit: Option<PathBuf> = None;
        let mut forget_one: Option<PathBuf> = None;
        let mut ask_delete = false;
        let busy_del = self.health.del_rx.is_some();
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Library health").size(30.0).strong().family(bold_family()));
                ui.add_space(10.0);
                if self.health.rx.is_some() { ui.spinner(); ui.label(egui::RichText::new("Checking...").color(crate::theme::muted())); }
                else if let Some(s) = &self.health.scan { ui.label(egui::RichText::new(format!("{} songs checked", s.songs)).color(crate::theme::muted())); }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_enabled(self.health.rx.is_none() && !busy_del, egui::Button::new("Check again")).clicked() { rescan = true; }
                });
            });
            if !self.health.msg.is_empty() { ui.label(egui::RichText::new(&self.health.msg).color(crate::theme::muted())); }
            ui.add_space(8.0);
            let Some(scan) = self.health.scan.as_ref() else { return };
            let (nd, nm, nb) = (scan.dups.len(), scan.missing.len(), scan.broken.len());
            ui.horizontal(|ui| {
                for (i, label) in [format!("Duplicates ({nd})"), format!("Missing details ({nm})"), format!("Won't play ({nb})")].iter().enumerate() {
                    if ui.selectable_label(self.health.tab == i as u8, label).clicked() { self.health.tab = i as u8; }
                }
            });
            ui.add_space(8.0);
            let by_path: std::collections::HashMap<&PathBuf, &crate::library::Track> = self.library.tracks.iter().map(|t| (&t.path, t)).collect();
            let track_of = |p: &PathBuf| by_path.get(p).copied();
            match self.health.tab {
                0 => {
                    if nd == 0 { ui.label(egui::RichText::new("No duplicates found.").color(crate::theme::muted())); return; }
                    let n_ticked = self.health.ticked.len();
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Ticked copies are deleted. The suggested copy to keep has the most complete details.").size(12.5).color(crate::theme::muted()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add_enabled(n_ticked > 0 && !busy_del, egui::Button::new(format!("Delete {n_ticked} ticked"))).clicked() { ask_delete = true; }
                            if busy_del { ui.spinner(); }
                        });
                    });
                    ui.add_space(6.0);
                    let mut toggles: Vec<PathBuf> = Vec::new();
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        for g in &scan.dups {
                            ui.label(egui::RichText::new(format!("{}  \u{b7}  {}  ({} copies)", g.title, g.artist, g.items.len())).strong().family(bold_family()));
                            for p in &g.items {
                                let Some(t) = track_of(p) else { continue };
                                let mut on = self.health.ticked.contains(p);
                                ui.horizontal(|ui| {
                                    if ui.checkbox(&mut on, "").changed() { toggles.push(p.clone()); }
                                    let src = if server::is_remote(p) { "Server" } else { "This PC" };
                                    let dur = crate::format_time(t.duration_secs);
                                    let year = if t.year.is_empty() { t.release.chars().take(4).collect::<String>() } else { t.year.clone() };
                                    ui.label(egui::RichText::new(src).size(12.0).color(crate::theme::dimmed()));
                                    ui.label(if t.album.is_empty() { "(no album)".to_string() } else { t.album.clone() });
                                    ui.label(egui::RichText::new(format!("{dur}   {year}   {}", if t.cover_path.is_some() { "cover" } else { "no cover" })).size(12.5).color(crate::theme::muted()));
                                    if !server::is_remote(p) { ui.label(egui::RichText::new(p.to_string_lossy()).size(11.5).color(crate::theme::dimmed())); }
                                    if *p == g.keep { ui.label(egui::RichText::new("Suggested to keep").size(12.0).color(crate::theme::accent())); }
                                });
                            }
                            ui.add_space(10.0);
                        }
                    });
                    for p in toggles { if !self.health.ticked.remove(&p) { self.health.ticked.insert(p); } }
                }
                1 => {
                    if nm == 0 { ui.label(egui::RichText::new("Every song has a title, artist, album, year and cover.").color(crate::theme::muted())); return; }
                    ui.label(egui::RichText::new("Edit details opens the tag editor for that song.").size(12.5).color(crate::theme::muted()));
                    ui.add_space(6.0);
                    let rows: Vec<(PathBuf, String, String, String)> = scan.missing.iter().filter_map(|m| track_of(&m.path).map(|t| (m.path.clone(), t.title.clone(), t.artist.clone(), m.what.join(", ")))).collect();
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 30.0, rows.len(), |ui, range| {
                        for (p, title, artist, what) in &rows[range] {
                            ui.horizontal(|ui| {
                                ui.set_height(26.0);
                                if ui.small_button("Edit details").clicked() { edit = Some(p.clone()); }
                                ui.label(if title.is_empty() { "(no title)" } else { title.as_str() });
                                ui.label(egui::RichText::new(artist).color(crate::theme::muted()));
                                ui.label(egui::RichText::new(format!("missing: {what}")).size(12.0).color(crate::theme::accent()));
                            });
                        }
                    });
                }
                _ => {
                    if nb == 0 { ui.label(egui::RichText::new("No broken songs found.").color(crate::theme::muted())); return; }
                    ui.label(egui::RichText::new("These songs report no length, which usually means the file is damaged or missing. Remove from library only takes them off the list in Wulfify.").size(12.5).color(crate::theme::muted()));
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        for p in &scan.broken {
                            let Some(t) = track_of(p) else { continue };
                            ui.horizontal(|ui| {
                                if ui.small_button("Remove from library").clicked() { forget_one = Some(p.clone()); }
                                if ui.small_button("Edit details").clicked() { edit = Some(p.clone()); }
                                ui.label(&t.title);
                                ui.label(egui::RichText::new(&t.artist).color(crate::theme::muted()));
                                if !server::is_remote(p) { ui.label(egui::RichText::new(p.to_string_lossy()).size(11.5).color(crate::theme::dimmed())); }
                            });
                        }
                    });
                }
            }
        });
        if rescan { self.health.scan = None; self.start_health_scan(); }
        if let Some(p) = edit { self.open_edit(p); }
        if let Some(p) = forget_one {
            let mut g = HashSet::new();
            g.insert(p.clone());
            self.forget_paths(&g);
            if let Some(s) = self.health.scan.as_mut() { s.broken.retain(|x| *x != p); }
        }
        if ask_delete { self.health.confirm = true; }
        if self.health.confirm { self.delete_confirm(ctx); }
    }

    fn delete_confirm(&mut self, ctx: &egui::Context) {
        let ticked: Vec<PathBuf> = self.health.ticked.iter().cloned().collect();
        let n_server = ticked.iter().filter(|p| server::is_remote(p)).count();
        let n_local = ticked.len() - n_server;
        let mut go = false;
        let mut cancel = false;
        egui::Window::new("Delete duplicates?").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0)).show(ctx, |ui| {
            ui.set_max_width(420.0);
            if n_server > 0 {
                ui.label(format!("{n_server} song(s) will be deleted from your Jellyfin server. This removes the files from the server's disk for good and cannot be undone."));
                ui.label(egui::RichText::new("Your Jellyfin user needs the \"Allow media deletion\" permission.").size(12.0).color(crate::theme::muted()));
            }
            if n_local > 0 { ui.label(format!("{n_local} file(s) on this PC will be moved to the Recycle Bin (you can restore them from there).")); }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(format!("Delete {}", ticked.len())).clicked() { go = true; }
                if ui.button("Cancel").clicked() { cancel = true; }
            });
        });
        if go { self.health.confirm = false; self.start_delete(ticked); }
        if cancel { self.health.confirm = false; }
    }
}
