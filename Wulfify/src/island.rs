// The island: a small notch hanging from the top edge of the primary monitor.
//
// - Playing: a slim notch with the cover, title, artist and a 3-bar equaliser animation.
// - Paused: nothing is drawn, but a thin invisible strip stays at the top edge so hovering there
//   still opens the controls.
// - Hovered: grows smoothly into the full controls (seek bar, volume, previous / play / next,
//   shuffle, repeat, heart) and shrinks back when the mouse leaves.
// - Hidden while a fullscreen app is in front (unless "keep over fullscreen" is on).
// - Can be moved left or right, and to the bottom edge. There it either stands on the taskbar (the same
//   shape upside down) or sits inside it as a rounded pill, a little lower than the taskbar and centred in
//   its height. When a fullscreen or borderless app covers the taskbar, both change into the flat-edged
//   shape on the edge of the screen, and back again afterwards.
//
// The window itself never changes size: it is always as big as the open notch, and its outline
// (a window region) is set to the notch shape of the moment. That makes the open/close animation
// smooth, and everything outside the shape is neither drawn nor clickable.
//
// The equaliser is drawn in code (three rounded bars moving on sine waves). It is not based on the
// audio, and it only redraws about 12 times a second, so it costs next to nothing.

use crate::{icon_button, paint_heart, format_time, winsys, WulfifyApp};
use eframe::egui;
use std::time::{Duration, Instant};

const TITLE: &str = "Wulfify Island";
// The notch hangs from the top edge: square top, rounded bottom, and small inward-curved "ears"
// where it meets the top of the screen.
const EAR: f32 = 12.0;
// Body sizes (without the ears): width, height, bottom corner radius.
const OPEN: (f32, f32, f32) = (444.0, 160.0, 28.0);
const SLIM: (f32, f32, f32) = (226.0, 28.0, 13.0);
const HIDDEN: (f32, f32, f32) = (220.0, 0.0, 0.0);
const HOTSPOT_H: f32 = 6.0;
// Inside the taskbar: width, and the space left above and below it (the taskbar's border line not counted).
const DOCK_W: f32 = 236.0;
const DOCK_PAD: f32 = 4.0;
// Room for the open island standing on a taskbar.
const WIN: egui::Vec2 = egui::vec2(444.0 + 2.0 * EAR, 160.0 + 90.0);
const MORPH_SECS: f32 = 0.32;
const OPEN_SECS: f32 = 0.30;
const FILL: egui::Color32 = egui::Color32::from_rgb(10, 10, 14);

pub struct IslandState {
    hwnd: isize,
    expanded: bool,
    left_at: Option<Instant>,
    fg_check: Instant,
    fullscreen: bool,
    wulfify_front: bool,
    seek_drag: Option<f32>,
    find_tries: u32,
    shown: bool,
    outline_key: [i32; 9],
    // Hidden with the hotkey, a right-click or the tray menu, until shown again.
    pub(crate) user_hidden: bool,
    // Song change: the song shown (cover, title, artist), the one before it, and when it changed.
    song: Option<(Option<std::path::PathBuf>, String, String, std::path::PathBuf)>,
    prev_song: Option<(Option<std::path::PathBuf>, String, String)>,
    song_at: Option<Instant>,
    // Between songs Wulfify is briefly "not playing" (and for a moment has no song). Shown as is, the
    // island shrank and grew back (or vanished) for a split second: a flash. Those short gaps are
    // bridged: the last song stays shown, and "paused" only counts after a moment.
    last_track: Option<crate::library::Track>,
    no_track_at: Option<Instant>,
    paused_at: Option<Instant>,
    // The taskbar can be seen, its height (pixels), and when that was last looked at.
    taskbar: bool,
    taskbar_px: i32,
    taskbar_check: Instant,
    // The taskbar's colours around the pill and its border line, read in the background now and then.
    look: std::sync::Arc<std::sync::Mutex<Option<winsys::TaskbarLook>>>,
    look_check: Instant,
    // Shown until then even while paused (its place is being changed in Settings).
    pub(crate) peek_until: Option<Instant>,
}

impl Default for IslandState {
    fn default() -> Self {
        Self { hwnd: 0, expanded: false, left_at: None, fg_check: Instant::now() - Duration::from_secs(5), fullscreen: false, wulfify_front: false, seek_drag: None, find_tries: 0, shown: false, outline_key: [-1; 9], user_hidden: false, song: None, prev_song: None, song_at: None, last_track: None, no_track_at: None, paused_at: None, taskbar: false, taskbar_px: 0, taskbar_check: Instant::now() - Duration::from_secs(5), look: Default::default(), look_check: Instant::now() - Duration::from_secs(5), peek_until: None }
    }
}

enum Act { Toggle, Next, Prev, Shuffle, Repeat, Like, Seek(f64), Volume(f32, bool), Mute }

fn lerp(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }

// Smooth start and end.
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

impl WulfifyApp {
    // Runs once per main frame (also while Wulfify is minimised or in the tray).
    // Returns how soon the island wants the next frame, if it is animating.
    pub(crate) fn island_frame(&mut self, ctx: &egui::Context, root_minimized: bool) -> Option<Duration> {
        if !self.island_on { self.island = IslandState::default(); return None; }
        if self.hotkeys.pressed() { self.toggle_island_hidden(); }

        if self.island.fg_check.elapsed() >= Duration::from_millis(900) {
            self.island.fg_check = Instant::now();
            let (fs, front) = winsys::foreground_state(self.island.hwnd);
            // With "keep over fullscreen" on, a fullscreen window does not hide the island. Games can push
            // themselves to the top, so the island is put back on top now and then (never activated).
            self.island.fullscreen = fs && !self.island_over_fs;
            self.island.wulfify_front = front && !root_minimized;
            if fs && self.island_over_fs && self.island.shown { winsys::keep_on_top(self.island.hwnd); }
        }

        // Where the taskbar is matters only at the bottom. Inside the taskbar, both want to be the topmost
        // window and the taskbar wins when it is clicked, so the island is put back on top right after.
        let bottom = self.island_bottom;
        let inside = bottom && self.island_over_taskbar;
        if bottom && self.island.taskbar_check.elapsed() >= Duration::from_millis(if inside { 110 } else { 250 }) {
            self.island.taskbar_check = Instant::now();
            let tb = winsys::taskbar_height(self.island_x > 0.5);
            self.island.taskbar = tb.is_some();
            if let Some(px) = tb { self.island.taskbar_px = px; }
            if inside && self.island.shown && self.island.taskbar { winsys::keep_on_top(self.island.hwnd); }
        }

        const GAP: Duration = Duration::from_millis(600);
        let track = match self.now_track() {
            Some(t) => { self.island.last_track = Some(t.clone()); self.island.no_track_at = None; Some(t) }
            None => {
                let at = *self.island.no_track_at.get_or_insert_with(Instant::now);
                if at.elapsed() < GAP { self.island.last_track.clone() } else { self.island.last_track = None; None }
            }
        };
        let bridging_track = self.island.no_track_at.map_or(false, |a| a.elapsed() < GAP);
        // Stays up while Wulfify itself is in front too.
        let visible = track.is_some() && !self.island.fullscreen && !self.island.user_hidden;
        if !visible { self.island.expanded = false; self.island.left_at = None; self.island.seek_drag = None; }
        let expanded = self.island.expanded;
        let peek = self.island.peek_until.map_or(false, |t| Instant::now() < t);
        let playing = if self.playing || peek { self.island.paused_at = None; true } else {
            let at = *self.island.paused_at.get_or_insert_with(Instant::now);
            at.elapsed() < Duration::from_millis(350)
        };
        let bridging_pause = !self.playing && playing;

        // Size and visibility stay the same; position, outline and showing are handled below
        // (egui 0.29 compares "visible" against "active" when patching, so it cannot hide a window).
        let builder = egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_taskbar(false)
            .with_active(false)
            .with_window_level(egui::WindowLevel::AlwaysOnTop)
            .with_position(egui::pos2(0.0, 0.0))
            .with_inner_size(WIN)
            .with_visible(false);

        let id = egui::ViewportId::from_hash_of("wulfify_island");
        let mut hovered = false;
        let mut hide_now = false;
        let mut acts: Vec<Act> = Vec::new();
        let mut seek_drag = self.island.seek_drag;
        let mut ppp = 1.0_f32;
        let cur_vol = self.vol();
        let (mut t_open, mut t_play, mut t_bar, mut t_in) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
        let mut place = Place { bottom, x: self.island_x.clamp(0.0, 1.0), lift: 0.0, d: 0.0, dock_h: 40.0, dock_off: DOCK_PAD, win_h: WIN.y, ppp: 1.0 };
        let look = self.island.look.lock().ok().and_then(|l| *l);
        ctx.show_viewport_immediate(id, builder, |ictx, _class| {
            crate::pointer_hand(ictx);
            ppp = ictx.pixels_per_point();
            place.win_h = ictx.screen_rect().height();
            place.ppp = ppp;
            t_open = ictx.animate_bool_with_time(egui::Id::new("island_open"), expanded, OPEN_SECS);
            t_play = ictx.animate_bool_with_time(egui::Id::new("island_playing"), playing, 0.25);
            // How far the taskbar is up, and how far the island is the pill inside it. Everything about its
            // shape and place follows from these, so every change between them is one smooth movement.
            t_bar = ictx.animate_bool_with_time(egui::Id::new("island_taskbar_up"), bottom && self.island.taskbar, MORPH_SECS);
            t_in = ictx.animate_bool_with_time(egui::Id::new("island_inside"), inside, MORPH_SECS);
            if bottom {
                let bar_h = if self.island.taskbar_px > 0 { (self.island.taskbar_px as f32 / ppp).min(88.0) } else { 48.0 };
                let (b, n) = (ease(t_bar), ease(t_in));
                place.lift = bar_h * b * (1.0 - n);
                place.d = b * n;
                // Centred in the part under the taskbar's lighter border line, in whole pixels: half ones
                // would blur its straight sides.
                let line = look.map_or(ppp.round(), |l| l.edge as f32);
                let room = (bar_h * ppp).round() - line;
                let pad = (DOCK_PAD * ppp).round();
                let tall = (room - 2.0 * pad).max((24.0 * ppp).round());
                place.dock_h = tall / ppp;
                place.dock_off = ((room - tall) / 2.0).floor() / ppp;
            }
            if !visible { return; }
            hovered = ictx.input(|i| i.pointer.hover_pos().is_some());
            // Right-click hides it (the hotkey or the tray menu brings it back).
            if hovered && ictx.input(|i| i.pointer.secondary_clicked()) { hide_now = true; }
            // Scrolling over the island changes the volume.
            if hovered {
                let dy = ictx.input(|i| i.smooth_scroll_delta.y);
                if dy.abs() > 0.1 { acts.push(Act::Volume(cur_vol + dy * 0.0015, false)); }
            }
            let Some(t) = track.as_ref() else { return; };
            let (e, ep) = (ease(t_open), ease(t_play));
            let body = shape(e, ep, &place);
            egui::CentralPanel::default().frame(egui::Frame::none()).show(ictx, |ui| {
                if body.h >= 1.0 && place.d * (1.0 - e) > 0.0 { paint_taskbar(ui.painter(), &body, &place, look); }
                if body.h >= 1.0 { paint_body(ui.painter(), &body, &place); }
                // The cover, title, artist and equaliser are the same objects in both states: they move and
                // grow from their slim places into their open places (and back) as the notch opens.
                // Everything else (heart, volume, seek bar, buttons) fades in once there is room for it.
                let slim = shape(0.0, 1.0, &place).rect(&place);
                let panel = shape(1.0, 1.0, &place).rect(&place);
                let shared_a = lerp(ep, 1.0, e);
                if shared_a > 0.01 {
                    ui.scope(|ui| { ui.set_opacity(shared_a); self.island_shared(ictx, ui, t, slim, panel, e, ep, place.d); });
                }
                let open_a = ((e - 0.5) / 0.5).clamp(0.0, 1.0);
                if open_a > 0.01 {
                    ui.scope(|ui| { ui.set_opacity(open_a * open_a); self.island_expanded(ictx, ui, t, panel, &mut acts, &mut seek_drag); });
                }
            });
        });
        self.island.seek_drag = seek_drag;
        if hide_now { self.toggle_island_hidden(); }

        // Window handle: styled once (no focus, no taskbar), then kept at its place.
        if self.island.hwnd == 0 && self.island.find_tries < 600 {
            self.island.find_tries += 1;
            self.island.hwnd = winsys::find_window(TITLE);
            if self.island.hwnd != 0 { winsys::style_island(self.island.hwnd); }
        }
        if visible { winsys::place_island(self.island.hwnd, self.island_x, bottom); }

        // Window outline = the island's shape of this frame (or the thin hover strip when nothing shows).
        let s = shape(ease(t_open), ease(t_play), &place);
        let q = |v: f32| (v * ppp).round() as i32;
        let key = [q(s.left), q(s.w), q(s.h), q(s.far), q(s.near), q(s.ear), q(s.off), (ppp * 100.0) as i32, if bottom { q(place.win_h) } else { 0 }];
        if self.island.hwnd != 0 && key != self.island.outline_key {
            self.island.outline_key = key;
            let pts = if s.h < 2.0 {
                let y = lerp(place.lift, 0.0, place.d);
                vec![egui::pos2(s.left, y), egui::pos2(s.left + s.w, y), egui::pos2(s.left + s.w, y + HOTSPOT_H), egui::pos2(s.left, y + HOTSPOT_H)]
            } else {
                // A window can only be cut along whole pixels, which makes round corners look jagged. So the pill
                // is cut a pixel outside its drawing, and that rim has the taskbar's own colour (paint_taskbar):
                // the pill's smoothed edge then runs into the taskbar. Open, it reaches over other windows,
                // where that colour would show, so the rim goes away as it opens.
                let a = 1.5 / ppp * place.d * (1.0 - ease(t_open));
                outline(&Shape { left: s.left - a, w: s.w + 2.0 * a, h: s.h + 2.0 * a, off: s.off - a, near: if s.near > 0.0 { s.near + a } else { 0.0 }, far: s.far + a, ear: s.ear })
            };
            // The points count from the edge of the screen: down from the top, or up from the bottom.
            let px: Vec<(i32, i32)> = pts.iter().map(|p| (q(p.x), q(if bottom { place.win_h - p.y } else { p.y }))).collect();
            winsys::set_outline(self.island.hwnd, &px);
        }
        // The taskbar's look, read again every few seconds: it changes with the wallpaper, theme and Start.
        if inside && self.island.shown && visible && place.d >= 1.0 && t_open <= 0.0 && self.island.look_check.elapsed() >= Duration::from_millis(1500) {
            self.island.look_check = Instant::now();
            let out = 6.0;
            let (hwnd, l, r, look) = (self.island.hwnd, q(s.left - out), q(s.left + s.w + out), self.island.look.clone());
            std::thread::spawn(move || {
                if let Some(new) = winsys::taskbar_look(hwnd, l, r) { if let Ok(mut g) = look.lock() { *g = Some(new); } }
            });
        }
        if visible != self.island.shown {
            self.island.shown = visible;
            if !winsys::set_shown(self.island.hwnd, visible) {
                ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Visible(visible));
            }
        }

        // Hover opens it; leaving closes it after a short moment (not while dragging the seek bar).
        if visible {
            if hovered { self.island.expanded = true; self.island.left_at = None; }
            else if self.island.expanded && self.island.seek_drag.is_none() {
                let at = *self.island.left_at.get_or_insert_with(Instant::now);
                if at.elapsed() > Duration::from_millis(300) { self.island.expanded = false; self.island.left_at = None; }
            }
        }

        for a in acts {
            match a {
                Act::Toggle => self.toggle_play(),
                Act::Next => self.next_track(),
                Act::Prev => self.previous_track(),
                Act::Shuffle => self.toggle_shuffle(),
                Act::Repeat => self.toggle_repeat(),
                Act::Seek(s) => self.seek_to(s),
                Act::Volume(v, now) => self.set_vol(v, now),
                Act::Mute => {
                    let v = self.vol();
                    if v > 0.0 { self.prev_volume = v; self.set_vol(0.0, true); }
                    else { let back = self.prev_volume.max(0.2); self.set_vol(back, true); }
                }
                Act::Like => {
                    if let Some(t) = &track {
                        let lp = t.path.clone();
                        self.library.toggle_like(&lp);
                        self.library.save();
                        self.push_fav(&lp);
                    }
                }
            }
        }

        if !visible { return None; }
        let song_anim = self.island.song_at.map_or(false, |a| a.elapsed().as_secs_f32() < crate::songfade::SONG_FADE)
            || bridging_track || bridging_pause;
        let moving = |t: f32| t > 0.0 && t < 1.0;
        let animating = moving(t_open) || moving(t_play) || moving(t_bar) || moving(t_in) || song_anim;
        if animating { return Some(Duration::from_millis(16)); }
        if t_open >= 1.0 { return Some(Duration::from_millis(50)); }
        if t_play >= 1.0 { return Some(Duration::from_millis(83)); }
        self.island.left_at.map(|_| Duration::from_millis(100))
    }

    // Hides the island (so what is under it can be clicked) or brings it back.
    // Quitting: take the island off the screen straight away.
    pub(crate) fn hide_island_now(&mut self) {
        if self.island.hwnd != 0 { winsys::set_shown(self.island.hwnd, false); }
    }

    pub(crate) fn toggle_island_hidden(&mut self) {
        self.island.user_hidden = !self.island.user_hidden;
        let key = crate::hotkey::CHOICES.get(self.island_hotkey).copied().unwrap_or("Off");
        if self.island.user_hidden {
            self.toast(if self.island_hotkey == 0 { "Island hidden. Show it again from the tray menu or Settings > Island.".to_string() } else { format!("Island hidden. Press {key} to show it again.") });
        } else {
            self.toast("Island shown");
        }
    }

    // A cover at `a` opacity (used to cross-fade covers on a song change).
    fn island_cover(&mut self, ctx: &egui::Context, ui: &egui::Ui, rect: egui::Rect, rounding: f32, cover: Option<&std::path::Path>, a: f32) {
        if a <= 0.01 { return; }
        let tex = cover.and_then(|c| self.cover_tex(ctx, c));
        match tex {
            Some(id) => egui::Image::new(egui::load::SizedTexture::new(id, rect.size()))
                .rounding(egui::Rounding::same(rounding))
                .tint(egui::Color32::WHITE.gamma_multiply(a))
                .paint_at(ui, rect),
            None => {
                let p = ui.painter();
                p.rect_filled(rect, rounding, crate::theme::controls().gamma_multiply(a));
                p.text(rect.center(), egui::Align2::CENTER_CENTER, "\u{266B}", egui::FontId::proportional(rect.height() * 0.5), crate::theme::text().gamma_multiply(a));
            }
        }
    }

    // Cover, title, artist and equaliser, placed between their slim (e = 0) and open (e = 1) spots.
    // Text sizes move in half-point steps, so only a handful of sizes are ever drawn.
    fn island_shared(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, t: &crate::library::Track, slim: egui::Rect, panel: egui::Rect, e: f32, ep: f32, d: f32) {
        let p = ui.painter().clone();
        let mix = |a: egui::Pos2, b: egui::Pos2| egui::pos2(lerp(a.x, b.x, e), lerp(a.y, b.y, e));
        let size = |a: f32, b: f32| (lerp(a, b, e) * 2.0).round() / 2.0;
        // Slim spots; inside the taskbar (d = 1) there is more height, so everything is a little bigger.
        let cs = lerp(20.0, slim.height() - 10.0, d);
        let s_cover = egui::Rect::from_min_size(egui::pos2(slim.left() + lerp(6.0, 5.0, d), slim.center().y - cs / 2.0), egui::vec2(cs, cs));
        let s_eq = egui::pos2(slim.right() - lerp(12.0, 17.0, d), slim.center().y);
        let s_text = s_cover.right() + lerp(8.0, 9.0, d);
        let s_w = (s_eq.x - 18.0 - s_text).max(10.0);
        // Open spots (the same as the open layout in island_expanded).
        let o_cover = egui::Rect::from_min_size(panel.min + egui::vec2(16.0, 12.0), egui::vec2(64.0, 64.0));
        let heart_left = panel.right() - 26.0 - 15.0;
        let o_eq = egui::pos2(heart_left - 14.0, o_cover.top() + 16.0);
        let o_text = o_cover.right() + 14.0;
        let o_w = (heart_left - 8.0 - if self.playing { 20.0 } else { 0.0 } - o_text).max(10.0);

        // Song change: only the cover, title and artist change (the equaliser and the notch stay as
        // they are). They cross-fade in their current places, whether the island is open or slim.
        if self.island.song.as_ref().map_or(true, |s| s.3 != t.path) {
            if let Some((c, ti, ar, _)) = self.island.song.take() {
                self.island.prev_song = Some((c, ti, ar));
                self.island.song_at = Some(Instant::now());
            }
            self.island.song = Some((t.cover_path.clone(), t.title.clone(), t.artist.clone(), t.path.clone()));
        }
        let k = self.island.song_at.map_or(1.0, |a| (a.elapsed().as_secs_f32() / crate::songfade::SONG_FADE).min(1.0));
        if k >= 1.0 { self.island.song_at = None; self.island.prev_song = None; } else { ctx.request_repaint(); }
        let k = k * k * (3.0 - 2.0 * k);
        let prev = self.island.prev_song.clone();

        let cover = egui::Rect::from_min_max(mix(s_cover.min, o_cover.min), mix(s_cover.max, o_cover.max));
        let rnd = lerp(cs / 2.0, 12.0, e);
        // The old cover stays fully visible underneath while the new one fades in over it, so the cover
        // never dips to half see-through in the middle.
        if let Some((pc, _, _)) = &prev { self.island_cover(ctx, ui, cover, rnd, pc.as_deref(), 1.0); }
        self.island_cover(ctx, ui, cover, rnd, t.cover_path.as_deref(), if prev.is_some() { k } else { 1.0 });
        let eq_at = mix(s_eq, o_eq);
        if ep > 0.01 {
            let mut pe = p.clone();
            pe.multiply_opacity(ep);
            paint_eq(&pe, eq_at, lerp(lerp(11.0, 14.0, d), 12.0, e), ctx.input(|i| i.time), e < 0.5);
        }
        let max_w = lerp(s_w, o_w, e);
        let title_at = mix(egui::pos2(s_text, slim.center().y - lerp(5.5, 7.5, d)), egui::pos2(o_text, o_cover.top() + 14.0));
        let artist_at = mix(egui::pos2(s_text, slim.center().y + lerp(6.5, 8.5, d)), egui::pos2(o_text, o_cover.top() + 35.0));
        // Old text slides up a little and fades out; the new text rises into place.
        let (st, sa) = (lerp(11.5, 13.0, d), lerp(9.0, 11.0, d));
        let lift = lerp(5.0, 7.0, e);
        if let Some((_, pt, pa)) = &prev {
            let up = egui::vec2(0.0, -lift * k);
            let a = 1.0 - k;
            paint_elided(&p, title_at + up, pt, crate::bold(size(st, 16.0)), crate::theme::text().gamma_multiply(a), max_w);
            paint_elided(&p, artist_at + up, pa, egui::FontId::proportional(size(sa, 13.0)), crate::theme::muted().gamma_multiply(a), max_w);
        }
        let down = egui::vec2(0.0, lift * (1.0 - k));
        paint_elided(&p, title_at + down, &t.title, crate::bold(size(st, 16.0)), crate::theme::text().gamma_multiply(k), max_w);
        paint_elided(&p, artist_at + down, &t.artist, egui::FontId::proportional(size(sa, 13.0)), crate::theme::muted().gamma_multiply(k), max_w);
    }

    fn island_expanded(&mut self, _ctx: &egui::Context, ui: &mut egui::Ui, t: &crate::library::Track, panel: egui::Rect, acts: &mut Vec<Act>, seek_drag: &mut Option<f32>) {
        let p = ui.painter().clone();

        // The cover, title, artist and equaliser are drawn by island_shared; this lays out the rest.
        let cover = egui::Rect::from_min_size(panel.min + egui::vec2(16.0, 12.0), egui::vec2(64.0, 64.0));

        // Heart at the top right, equaliser just left of it while playing.
        let heart_c = egui::pos2(panel.right() - 26.0, cover.top() + 16.0);
        let heart_r = egui::Rect::from_center_size(heart_c, egui::vec2(30.0, 30.0));
        let liked = self.library.liked.contains_key(&t.path);
        let hresp = ui.interact(heart_r, egui::Id::new("island_heart"), egui::Sense::click());
        paint_heart(&p, heart_c, if hresp.hovered() { 22.0 } else { 20.0 }, if liked { crate::theme::accent() } else { crate::theme::text_soft() }, liked);
        if hresp.clicked() { acts.push(Act::Like); }
        let text_left = cover.right() + 14.0;

        // Volume: speaker (click to mute) and a slim slider under the artist. Scrolling also works.
        let vy = cover.top() + 56.0;
        let vol = self.vol();
        let spk = egui::Rect::from_center_size(egui::pos2(text_left + 9.0, vy), egui::vec2(22.0, 22.0));
        let sresp_v = ui.interact(spk, egui::Id::new("island_mute"), egui::Sense::click());
        crate::paint_icon(&p, spk.center(), "volume", if sresp_v.hovered() { crate::theme::text() } else if vol <= 0.0 { crate::theme::muted() } else { crate::theme::text_soft() });
        if vol <= 0.0 { p.line_segment([spk.left_top() + egui::vec2(4.0, 4.0), spk.right_bottom() - egui::vec2(4.0, 4.0)], egui::Stroke::new(1.6_f32, crate::theme::text())); }
        if sresp_v.clicked() { acts.push(Act::Mute); }
        let vbar = egui::Rect::from_min_max(egui::pos2(spk.right() + 6.0, vy - 2.0), egui::pos2(panel.right() - 18.0, vy + 2.0));
        let vresp = ui.interact(vbar.expand2(egui::vec2(4.0, 8.0)), egui::Id::new("island_vol"), egui::Sense::click_and_drag());
        let mut shown_vol = vol;
        if let Some(pos) = vresp.interact_pointer_pos() {
            if vresp.dragged() || vresp.clicked() || vresp.drag_stopped() {
                shown_vol = ((pos.x - vbar.left()) / vbar.width()).clamp(0.0, 1.0);
                acts.push(Act::Volume(shown_vol, vresp.clicked() || vresp.drag_stopped()));
            }
        }
        p.rect_filled(vbar, 2.0, crate::theme::controls());
        p.rect_filled(egui::Rect::from_min_max(vbar.min, egui::pos2(vbar.left() + vbar.width() * shown_vol, vbar.bottom())), 2.0, crate::theme::text_soft());
        if vresp.hovered() || vresp.dragged() {
            p.circle_filled(egui::pos2(vbar.left() + vbar.width() * shown_vol, vbar.center().y), 5.5, crate::theme::text());
        }

        // Seek bar with the times underneath.
        let dur = self.duration.max(0.0);
        let bar = egui::Rect::from_min_max(egui::pos2(panel.left() + 16.0, cover.bottom() + 12.0), egui::pos2(panel.right() - 16.0, cover.bottom() + 16.0));
        let hit = bar.expand2(egui::vec2(0.0, 8.0));
        let sresp = ui.interact(hit, egui::Id::new("island_seek"), egui::Sense::click_and_drag());
        let frac_at = |x: f32| ((x - bar.left()) / bar.width()).clamp(0.0, 1.0);
        if sresp.dragged() || sresp.drag_started() {
            if let Some(pos) = sresp.interact_pointer_pos() { *seek_drag = Some(frac_at(pos.x)); }
        }
        if sresp.drag_stopped() {
            if let Some(f) = seek_drag.take() { if dur > 0.0 { acts.push(Act::Seek(f as f64 * dur)); } }
        } else if sresp.clicked() {
            if let Some(pos) = sresp.interact_pointer_pos() { if dur > 0.0 { acts.push(Act::Seek(frac_at(pos.x) as f64 * dur)); } }
        }
        let shown = match *seek_drag { Some(f) => f as f64 * dur, None => self.shown_pos };
        let frac = if dur > 0.0 { (shown / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
        p.rect_filled(bar, 2.0, crate::theme::controls());
        p.rect_filled(egui::Rect::from_min_max(bar.min, egui::pos2(bar.left() + bar.width() * frac, bar.bottom())), 2.0, crate::theme::accent());
        if sresp.hovered() || seek_drag.is_some() {
            p.circle_filled(egui::pos2(bar.left() + bar.width() * frac, bar.center().y), 6.0, crate::theme::text());
        }
        let ty = bar.bottom() + 10.0;
        p.text(egui::pos2(bar.left(), ty), egui::Align2::LEFT_CENTER, format_time(shown), egui::FontId::proportional(11.0), crate::theme::muted());
        p.text(egui::pos2(bar.right(), ty), egui::Align2::RIGHT_CENTER, format_time(dur), egui::FontId::proportional(11.0), crate::theme::muted());

        // Controls row.
        let shuffle_on = match self.remote_dev() { Some(d) => d.shuffle, None => self.shuffle };
        let (repeat_kind, repeat_on, _) = self.repeat_icon();
        let cy = panel.bottom() - 28.0;
        let cx = panel.center().x;
        let buttons: [(&str, f32, bool, bool, f32); 5] = [
            ("shuffle", -112.0, shuffle_on, false, 34.0),
            ("previous", -56.0, false, false, 34.0),
            (if self.playing { "pause" } else { "play" }, 0.0, false, true, 38.0),
            ("next", 56.0, false, false, 34.0),
            (repeat_kind, 112.0, repeat_on, false, 34.0),
        ];
        for (i, (kind, dx, active, primary, s)) in buttons.iter().enumerate() {
            let r = egui::Rect::from_center_size(egui::pos2(cx + dx, cy), egui::vec2(*s, *s));
            let clicked = ui.allocate_new_ui(egui::UiBuilder::new().max_rect(r).id_salt(("island_btn", i)), |ui| {
                icon_button(ui, egui::vec2(*s, *s), kind, *active, *primary).clicked()
            }).inner;
            if clicked {
                acts.push(match i { 0 => Act::Shuffle, 1 => Act::Prev, 2 => Act::Toggle, 3 => Act::Next, _ => Act::Repeat });
            }
        }
    }
}

// Where the island is. `lift`: how far its edge is from the screen's edge (it stands on the taskbar).
// `d`: 0 = flat-edged shape .. 1 = rounded pill inside the taskbar. `dock_h`: that pill's height, `dock_off`: the
// space under it. `ppp`: pixels per point.
// `win_h`: the real height of the island's window. Everything at the bottom is measured up from there; going
// by the height that was asked for cut a few pixels off when Windows made the window a little different.
struct Place { bottom: bool, x: f32, lift: f32, d: f32, dock_h: f32, dock_off: f32, win_h: f32, ppp: f32 }

// The island's body. Distances count from the edge of the screen it belongs to: `off` to its near side,
// which has rounded corners (`near`) or ears (`ear`); the far side always has rounded corners (`far`).
struct Shape { left: f32, w: f32, h: f32, off: f32, near: f32, far: f32, ear: f32 }

impl Shape {
    // As a rectangle in the island's window.
    fn rect(&self, pl: &Place) -> egui::Rect {
        let top = if pl.bottom { pl.win_h - self.off - self.h } else { self.off };
        egui::Rect::from_min_size(egui::pos2(self.left, top), egui::vec2(self.w, self.h))
    }
}

// The shape for the open (e) and playing (ep) amounts, both 0..1 after easing.
fn shape(e: f32, ep: f32, pl: &Place) -> Shape {
    let mix = |a: (f32, f32, f32), b: (f32, f32, f32), t: f32| (lerp(a.0, b.0, t), lerp(a.1, b.1, t), lerp(a.2, b.2, t));
    let d = pl.d;
    let slim = mix(SLIM, (DOCK_W, pl.dock_h, pl.dock_h / 2.0), d);
    let hidden = mix(HIDDEN, (DOCK_W - 16.0, 0.0, 0.0), d);
    let base = mix(hidden, slim, ep);
    let (w, h, r) = mix(base, (OPEN.0, OPEN.1, lerp(OPEN.2, 24.0, d)), e);
    // Inside the taskbar it stays centred in its height while it appears and goes.
    let dock_off = pl.dock_off + (1.0 - e) * (pl.dock_h - base.1) / 2.0;
    let far = r.min(h / 2.0 + h / 2.0 * (1.0 - d)).min(w / 2.0).max(0.0);
    // Left or right: moved so that it can reach the side of the screen however wide it is.
    let mut left = EAR + pl.x * (WIN.x - 2.0 * EAR - w);
    // The resting pill sits on whole pixels.
    if d >= 1.0 && e <= 0.0 && ep >= 1.0 { left = (left * pl.ppp).round() / pl.ppp; }
    // First the ears go in, then the corners become round (and the other way round).
    Shape { left, w, h, off: lerp(pl.lift, dock_off, d), near: far * (2.0 * d - 1.0).max(0.0), far, ear: (EAR * (1.0 - 2.0 * d).max(0.0)).min(h) }
}

fn arc(v: &mut Vec<egui::Pos2>, c: egui::Pos2, rad: f32, a0: f32, a1: f32) {
    let n = 20;
    for k in 0..=n {
        let a = (a0 + (a1 - a0) * k as f32 / n as f32).to_radians();
        v.push(egui::pos2(c.x + rad * a.cos(), c.y + rad * a.sin()));
    }
}

// Outline of the body, with y counting from the edge of the screen.
fn outline(s: &Shape) -> Vec<egui::Pos2> {
    let (l, r, t, b) = (s.left, s.left + s.w, s.off, s.off + s.h);
    let mut v = Vec::new();
    if s.ear > 0.0 { arc(&mut v, egui::pos2(l - s.ear, t + s.ear), s.ear, -90.0, 0.0); }
    else { arc(&mut v, egui::pos2(l + s.near, t + s.near), s.near, -90.0, -180.0); }
    arc(&mut v, egui::pos2(l + s.far, b - s.far), s.far, 180.0, 90.0);
    arc(&mut v, egui::pos2(r - s.far, b - s.far), s.far, 90.0, 0.0);
    if s.ear > 0.0 { arc(&mut v, egui::pos2(r + s.ear, t + s.ear), s.ear, 180.0, 270.0); }
    else { arc(&mut v, egui::pos2(r - s.near, t + s.near), s.near, 0.0, -90.0); }
    v
}

// The taskbar's own colour behind the pill. Only a rim one pixel wide is ever seen of it (see the outline).
fn paint_taskbar(p: &egui::Painter, s: &Shape, pl: &Place, look: Option<winsys::TaskbarLook>) {
    // Until it has been read: the usual dark taskbar.
    let c = look.map_or([[28; 3]; 4], |l| l.colors).map(|c| egui::Color32::from_rgb(c[0], c[1], c[2]));
    let r = s.rect(pl).expand(4.0 / pl.ppp);
    let mut m = egui::Mesh::default();
    for (at, c) in [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()].into_iter().zip(c) { m.colored_vertex(at, c); }
    m.add_triangle(0, 1, 2);
    m.add_triangle(1, 2, 3);
    p.add(egui::Shape::mesh(m));
}

// Paints the body plus its ears.
fn paint_body(p: &egui::Painter, s: &Shape, pl: &Place) {
    let body = s.rect(pl);
    let (edge, dir) = if pl.bottom { (body.bottom(), -1.0) } else { (body.top(), 1.0) };
    if s.ear > 0.0 {
        let ea = s.ear;
        // Ears: filled between the corner at the screen's edge and a quarter circle.
        for (corner_x, centre_x, a0, a1) in [
            (body.left(), body.left() - ea, -90.0_f32, 0.0_f32),
            (body.right(), body.right() + ea, 180.0, 270.0),
        ] {
            let mut m = egui::Mesh::default();
            m.colored_vertex(egui::pos2(corner_x, edge), FILL);
            let n = 12u32;
            for k in 0..=n {
                let a = (a0 + (a1 - a0) * k as f32 / n as f32).to_radians();
                m.colored_vertex(egui::pos2(centre_x + ea * a.cos(), edge + dir * (ea + ea * a.sin())), FILL);
            }
            for k in 1..=n { m.add_triangle(0, k, k + 1); }
            p.add(egui::Shape::mesh(m));
        }
    }
    let (n, f) = (s.near, s.far);
    let rounding = if pl.bottom { egui::Rounding { nw: f, ne: f, sw: n, se: n } } else { egui::Rounding { nw: n, ne: n, sw: f, se: f } };
    p.rect_filled(body, rounding, FILL);
}

// Three bars bouncing on sine waves with different speeds. `x` is the right edge of the group.
fn paint_eq(p: &egui::Painter, right_mid: egui::Pos2, max_h: f32, time: f64, bright: bool) {
    let speeds = [5.3_f64, 7.1, 6.2];
    let phases = [0.0_f64, 1.7, 3.4];
    let w = 3.0;
    let gap = 2.5;
    let col = if bright { crate::theme::text() } else { crate::theme::text_soft() };
    for i in 0..3 {
        let k = 0.5 + 0.5 * ((time * speeds[i] + phases[i]).sin() * 0.6 + (time * speeds[i] * 0.47 + phases[i] * 2.0).sin() * 0.4);
        let h = (max_h * 0.25) + (max_h * 0.75) * k as f32;
        let x = right_mid.x - (2 - i) as f32 * (w + gap) - w;
        let r = egui::Rect::from_min_max(egui::pos2(x, right_mid.y + max_h / 2.0 - h), egui::pos2(x + w, right_mid.y + max_h / 2.0));
        p.rect_filled(r, 1.5, col);
    }
}

// Single line of text cut with "..." when it does not fit. `left_mid` is the left centre point.
fn paint_elided(p: &egui::Painter, left_mid: egui::Pos2, text: &str, font_id: egui::FontId, color: egui::Color32, max_w: f32) {
    let mut job = egui::text::LayoutJob::single_section(text.to_string(), egui::TextFormat { font_id, color, ..Default::default() });
    job.wrap = egui::text::TextWrapping { max_width: max_w, max_rows: 1, break_anywhere: true, overflow_character: Some('\u{2026}') };
    let galley = p.ctx().fonts(|f| f.layout_job(job));
    let pos = egui::pos2(left_mid.x, left_mid.y - galley.size().y / 2.0);
    p.galley(pos, galley, color);
}
