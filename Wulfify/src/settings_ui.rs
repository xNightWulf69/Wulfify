// The Settings window: sections on the left, cards of settings on the right.

use crate::{apply_theme, bold, cards, flat_icon_button, hotkey, images, paint_icon, server, theme, WulfifyApp};
use eframe::egui;
use std::time::{Duration, Instant};

const SECTIONS: [(&str, &str); 7] = [
    ("Playback", "play"), ("Library", "folder"), ("Island", "up"), ("YouTube", "download"),
    ("Discord", "artist"), ("App", "settings"), ("Style", "edit"),
];

impl WulfifyApp {
    pub(crate) fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings { return; }
        let mut close = false;
        let before = (self.normalize, self.target_lufs);
        let split_before = self.no_split.clone();
        // Drag it by any empty part, and resize it at its edges and corners. Where it was left is remembered.
        // The section's settings scroll when they don't fit.
        let screen = ctx.screen_rect();
        let most = egui::vec2((screen.width() - 56.0).max(440.0), (screen.height() - 56.0).max(300.0));
        let [w, h, x, y] = self.settings_win;
        let moved = w > 1.0;
        let size = (if moved { egui::vec2(w, h) } else { egui::vec2(790.0, 610.0) }).min(most);
        let pos = if moved { egui::pos2(x, y) } else { screen.center() - (size + egui::vec2(32.0, 32.0)) / 2.0 };
        let mut inner_size = size;
        let shown = egui::Window::new("Settings").title_bar(false).collapsible(false).resizable(true).constrain(true)
            .default_pos(pos).default_size(size).min_size(egui::vec2(600.0, 380.0).min(most)).max_size(most)
            .show(ctx, |ui| {
            inner_size = ui.available_size().min(most);
            let (all, _) = ui.allocate_exact_size(inner_size, egui::Sense::hover());
            let nav_w = 172.0;
            // Sections
            let nav = egui::Rect::from_min_size(all.min, egui::vec2(nav_w, all.height()));
            ui.painter().text(nav.min + egui::vec2(12.0, 18.0), egui::Align2::LEFT_CENTER, "Settings", bold(20.0), theme::text());
            for (i, (name, icon)) in SECTIONS.iter().enumerate() {
                let r = egui::Rect::from_min_size(nav.min + egui::vec2(0.0, 46.0 + i as f32 * 44.0), egui::vec2(nav_w, 40.0));
                let resp = ui.interact(r, egui::Id::new(("settings_nav", i)), egui::Sense::click());
                let on = self.settings_tab == i;
                if on { ui.painter().rect_filled(r, 11.0, theme::row_selected()); }
                else if resp.hovered() { ui.painter().rect_filled(r, 11.0, theme::row_hover(1.0)); }
                let c = if on || resp.hovered() { theme::text() } else { theme::muted() };
                paint_icon(ui.painter(), egui::pos2(r.left() + 22.0, r.center().y), icon, c);
                ui.painter().text(egui::pos2(r.left() + 44.0, r.center().y), egui::Align2::LEFT_CENTER, *name, egui::FontId::proportional(15.0), c);
                if resp.clicked() { self.settings_tab = i; }
            }
            ui.painter().text(egui::pos2(nav.left() + 12.0, nav.bottom() - 10.0), egui::Align2::LEFT_CENTER, concat!("Wulfify ", env!("CARGO_PKG_VERSION")), egui::FontId::proportional(11.5), theme::dimmed());
            ui.painter().vline(nav.right() + 9.0, all.y_range(), egui::Stroke::new(1.0_f32, theme::border(18)));

            // The open section
            let tab = self.settings_tab.min(SECTIONS.len() - 1);
            let body = egui::Rect::from_min_max(egui::pos2(nav.right() + 22.0, all.top()), all.max);
            ui.painter().text(body.min + egui::vec2(2.0, 18.0), egui::Align2::LEFT_CENTER, SECTIONS[tab].0, bold(20.0), theme::text());
            let x = egui::Rect::from_min_size(egui::pos2(body.right() - 30.0, body.top() + 3.0), egui::vec2(30.0, 30.0));
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(x), |ui| {
                if flat_icon_button(ui, "close", 30.0).on_hover_text("Close").clicked() { close = true; }
            });
            let list = egui::Rect::from_min_max(egui::pos2(body.left(), body.top() + 46.0), body.max);
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(list), |ui| {
                egui::ScrollArea::vertical().id_salt(("settings_body", tab)).max_height(list.height()).auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_width(list.width() - 12.0);
                    match tab {
                        0 => self.playback_tab(ui),
                        1 => self.library_tab(ui),
                        2 => self.island_tab(ui),
                        3 => self.youtube_settings(ui),
                        4 => self.discord_tab(ui),
                        5 => self.app_tab(ui),
                        _ => self.style_tab(ctx, ui),
                    }
                    ui.add_space(6.0);
                });
            });
        });
        if let Some(r) = shown {
            let p = r.response.rect.min;
            let now = [inner_size.x.round(), inner_size.y.round(), p.x.round(), p.y.round()];
            // Only kept once it differs from where it opened by itself.
            if moved || (now[0] - size.x).abs() > 2.0 || (now[1] - size.y).abs() > 2.0 || (now[2] - pos.x).abs() > 2.0 || (now[3] - pos.y).abs() > 2.0 { self.settings_win = now; }
        }
        // Escape closes it, unless a text box or a colour picker is using the key.
        if !ctx.wants_keyboard_input() && !ctx.memory(|m| m.any_popup_open()) && ctx.input(|i| i.key_pressed(egui::Key::Escape)) { close = true; }
        if close { self.show_settings = false; }
        if before != (self.normalize, self.target_lufs) { self.apply_gain_now(); }
        if split_before != self.no_split { self.browse_cache = None; }
    }

    fn playback_tab(&mut self, ui: &mut egui::Ui) {
        cards::heading(ui, "Between songs");
        cards::card(ui, |ui| {
            cards::switch_row(ui, "Skip silence at the end of songs", "The next song starts as soon as the part you can hear is over. Each song is checked the first time it plays.", &mut self.skip_silence);
            cards::switch_row(ui, "Crossfade", "The end of a song fades out while the next one fades in. Very short songs get a shorter fade.", &mut self.crossfade_on);
            if self.crossfade_on {
                let shown = format!("{:.1} s", self.crossfade_secs);
                cards::slider_row(ui, "Crossfade length", "", &shown, &mut self.crossfade_secs, 1.0..=12.0, 0.5);
            }
        });
        cards::heading(ui, "Volume");
        cards::card(ui, |ui| {
            cards::switch_row(ui, "Play all songs at the same volume", "Each song is measured once and played louder or quieter to match the others.", &mut self.normalize);
            if self.normalize {
                let shown = format!("{:.0} LUFS", self.target_lufs);
                cards::slider_row(ui, "How loud", "Further right is louder. Very quiet songs may not reach the loudest settings.", &shown, &mut self.target_lufs, -23.0..=-9.0, 1.0);
            }
        });
        self.output_settings(ui);
    }

    fn library_tab(&mut self, ui: &mut egui::Ui) {
        cards::heading(ui, "Artists");
        cards::card(ui, |ui| {
            cards::row(ui, "Names with a comma in them", "One per line. These stay whole instead of being split into separate artists.", 0.0, |_| {});
            ui.add(egui::TextEdit::multiline(&mut self.no_split).desired_rows(4).desired_width(f32::INFINITY));
            ui.add_space(12.0);
            if cards::row(ui, "Artist pictures", "From your server first, then Deezer and TheAudioDB.", 130.0, |ui| ui.add(cards::small_button("Fetch again")).clicked()) {
                self.refresh_artist_images(true);
            }
        });
        self.servers_section(ui);
    }

    // Music servers: the ones added, and adding another.
    fn servers_section(&mut self, ui: &mut egui::Ui) {
        let (mut sync, mut remove, mut add): (Option<String>, Option<String>, bool) = (None, None, false);
        cards::heading(ui, "Music servers");
        cards::card(ui, |ui| {
            if self.servers.is_empty() { cards::note(ui, "None added yet."); }
            for s in &self.servers {
                let kind = if s.kind == server::Kind::Jellyfin { "Jellyfin" } else { "Navidrome / Subsonic" };
                let busy = self.syncing.contains(&s.id);
                let msg = self.sync_msgs.get(&s.id);
                let hint = match msg { Some((m, _)) => format!("{kind}, {}\n{m}", s.url), None => format!("{kind}, {}", s.url) };
                cards::row(ui, &s.name, &hint, 170.0, |ui| {
                    if ui.add(cards::small_button("Remove")).clicked() { remove = Some(s.id.clone()); }
                    if busy { ui.spinner(); } else if ui.add(cards::small_button("Sync")).clicked() { sync = Some(s.id.clone()); }
                });
            }
        });
        cards::heading(ui, "Add a server");
        cards::card(ui, |ui| {
            let names = ["Jellyfin", "Navidrome / Subsonic"];
            let mut kind = !self.form.jellyfin as usize;
            cards::row(ui, "Type", "", cards::width_of_choices(&names), |ui| cards::choice(ui, "server_kind", &mut kind, &names));
            self.form.jellyfin = kind == 0;
            let hint = if kind == 0 { "http://192.168.1.10:8096" } else { "http://192.168.1.10:4533" };
            let f = &mut self.form;
            cards::row(ui, "Name", "Optional", 270.0, |ui| ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(244.0)));
            cards::row(ui, "Address", "", 270.0, |ui| ui.add(egui::TextEdit::singleline(&mut f.url).desired_width(244.0).hint_text(hint)));
            cards::row(ui, "Username", "", 270.0, |ui| ui.add(egui::TextEdit::singleline(&mut f.user).desired_width(244.0)));
            cards::row(ui, "Password", "", 270.0, |ui| ui.add(egui::TextEdit::singleline(&mut f.pass).desired_width(244.0).password(true)));
            cards::row(ui, "", "", 130.0, |ui| if ui.add(cards::main_button("Add and sync")).clicked() { add = true; });
        });
        if add {
            if let Some(s) = self.form.build() {
                self.servers.push(s.clone());
                server::save_servers(&self.servers);
                self.form = server::Form { jellyfin: self.form.jellyfin, ..Default::default() };
                self.start_sync(s);
            } else { self.toast("Enter an address and a username first"); }
        }
        if let Some(id) = sync { if let Some(s) = self.servers.iter().find(|s| s.id == id).cloned() { self.scan_and_sync(s); } }
        if let Some(id) = remove { self.remove_server(&id); }
    }

    fn island_tab(&mut self, ui: &mut egui::Ui) {
        let before = (self.island_x, self.island_bottom, self.island_over_taskbar);
        cards::card(ui, |ui| {
            cards::switch_row(ui, "Show the island", "A small now playing pill on your main monitor. Hover it for controls, scroll on it for volume.", &mut self.island_on);
            if self.island.user_hidden && self.island_on
                && cards::row(ui, "Hidden for now", "With the hotkey or a right-click.", 90.0, |ui| ui.add(cards::small_button("Show")).clicked()) {
                self.toggle_island_hidden();
            }
        });
        if !self.island_on { return; }
        cards::heading(ui, "Position");
        cards::card(ui, |ui| {
            let mut edge = self.island_bottom as usize;
            cards::row(ui, "Edge of the screen", "", cards::width_of_choices(&["Top", "Bottom"]), |ui| cards::choice(ui, "island_edge", &mut edge, &["Top", "Bottom"]));
            // Down there it is meant to stay in games too, on the edge of the screen: that needs this option.
            if edge == 1 && !self.island_bottom { self.island_over_fs = true; }
            self.island_bottom = edge == 1;
            let mut pct = self.island_x * 100.0;
            let shown = if (pct - 50.0).abs() < 0.5 { "Middle".to_string() } else { format!("{pct:.0} %") };
            if cards::slider_row(ui, "Left / right", "", &shown, &mut pct, 0.0..=100.0, 1.0).changed() { self.island_x = pct / 100.0; }
            if (self.island_x - 0.5).abs() > 0.004 && cards::row(ui, "Back to the middle", "", 90.0, |ui| ui.add(cards::small_button("Centre")).clicked()) { self.island_x = 0.5; }
            if self.island_bottom {
                let names = ["Above taskbar", "Inside taskbar"];
                let mut over = self.island_over_taskbar as usize;
                cards::row(ui, "Place", if over == 1 {
                    "A rounded pill in the taskbar. It covers what is under it, so keep it away from your icons and the clock."
                } else {
                    "Stands on top of the taskbar."
                }, cards::width_of_choices(&names), |ui| cards::choice(ui, "island_taskbar", &mut over, &names));
                self.island_over_taskbar = over == 1;
            }
        });
        // Shown while it is being moved, even when nothing plays.
        if before != (self.island_x, self.island_bottom, self.island_over_taskbar) { self.island.peek_until = Some(Instant::now() + Duration::from_secs(3)); }

        cards::heading(ui, "Games and hiding");
        cards::card(ui, |ui| {
            cards::switch_row(ui, "Show over fullscreen apps", if self.island_bottom { "In borderless and fullscreen apps it moves down to the edge of the screen. Off: it hides. Games in exclusive fullscreen cover everything, so use borderless in the game's settings." } else { "Stays on top of borderless and fullscreen windows without taking focus. Games in exclusive fullscreen cover everything, so use borderless in the game's settings." }, &mut self.island_over_fs);
            let before = self.island_hotkey;
            cards::row(ui, "Hide / show hotkey", "Right-clicking the island hides it too.", 190.0, |ui| {
                egui::ComboBox::from_id_salt("island_hotkey").width(170.0).selected_text(hotkey::CHOICES.get(self.island_hotkey).copied().unwrap_or("Off")).show_ui(ui, |ui| {
                    for (i, name) in hotkey::CHOICES.iter().enumerate() { ui.selectable_value(&mut self.island_hotkey, i, *name); }
                });
            });
            if before != self.island_hotkey { self.hotkey_failed = !self.hotkeys.apply(self.island_hotkey); }
            if self.hotkey_failed { cards::note(ui, "That combination is already used by another program. Pick a different one."); }
        });
    }

    fn app_tab(&mut self, ui: &mut egui::Ui) {
        cards::card(ui, |ui| {
            cards::switch_row(ui, "Close to tray", "The close button hides Wulfify and the music keeps playing. Click the tray icon to bring it back, right-click it to quit.", &mut self.close_to_tray);
        });
    }

    // Background, panel see-through amount and every colour, with a reset.
    fn style_tab(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let before = theme::get();
        let mut t = before;
        cards::heading(ui, "Background");
        cards::card(ui, |ui| {
            cards::switch_row(ui, "Flowing glass background", "Moving light in the two flow colours below, instead of a picture. It only moves while Wulfify is on screen.", &mut self.flow_bg);
            if !self.flow_bg {
                let own = !self.bg_image.is_empty();
                // Only the size is needed here, so it is read from the file's header.
                let dim_id = egui::Id::new(("bg_dims", self.bg_image.clone()));
                let dims = if !own { None } else {
                    match ctx.data(|d| d.get_temp::<Option<(u32, u32)>>(dim_id)) {
                        Some(d) => d,
                        None => { let d = image::image_dimensions(&self.bg_image).ok(); ctx.data_mut(|m| m.insert_temp(dim_id, d)); d }
                    }
                };
                let hint = match dims { Some((w, h)) => format!("Your picture, {w} x {h}. {}", images::BG_MIN), None => images::BG_MIN.to_string() };
                let (mut pick, mut reset) = (false, false);
                cards::row(ui, "Picture", &hint, if own { 180.0 } else { 100.0 }, |ui| {
                    if ui.add(cards::small_button("Choose...")).clicked() { pick = true; }
                    if own && ui.add(cards::small_button("Default")).clicked() { reset = true; }
                });
                if pick {
                    match images::pick_and_import("background") {
                        Some(Ok(p)) => { self.bg_image = p; }
                        Some(Err(e)) => self.toast(e),
                        None => {}
                    }
                }
                if reset { images::forget("background"); self.bg_image.clear(); }
            }
            let mut see = 100.0 - t.container_alpha as f32 / 255.0 * 100.0;
            let shown = format!("{see:.0} %");
            if cards::slider_row(ui, "Panel transparency", "0 % is solid, 100 % is clear.", &shown, &mut see, 0.0..=100.0, 1.0).changed() {
                t.container_alpha = ((100.0 - see) / 100.0 * 255.0).round().clamp(0.0, 255.0) as u8;
            }
            if !self.flow_bg {
                let mut frost = t.frost as f32;
                let shown = format!("{frost:.0} %");
                if cards::slider_row(ui, "Frost", "How blurred the picture looks through the panels.", &shown, &mut frost, 0.0..=100.0, 1.0).changed() {
                    t.frost = frost.round().clamp(0.0, 100.0) as u8;
                }
            }
        });

        let color = |ui: &mut egui::Ui, label: &str, hint: &str, c: &mut [u8; 3]| {
            cards::row(ui, label, hint, 60.0, |ui| {
                let mut col = egui::Color32::from_rgb(c[0], c[1], c[2]);
                if egui::color_picker::color_edit_button_srgba(ui, &mut col, egui::color_picker::Alpha::Opaque).changed() { *c = [col.r(), col.g(), col.b()]; }
            });
        };
        // Colours with a see-through amount (the picker shows an extra slider for it).
        let color_a = |ui: &mut egui::Ui, label: &str, hint: &str, c: &mut [u8; 4]| {
            cards::row(ui, label, hint, 60.0, |ui| {
                let mut col = egui::Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
                if egui::color_picker::color_edit_button_srgba(ui, &mut col, egui::color_picker::Alpha::OnlyBlend).changed() { *c = egui::Rgba::from(col).to_srgba_unmultiplied(); }
            });
        };
        cards::heading(ui, "Text and icons");
        cards::card(ui, |ui| {
            color(ui, "Text", "Titles, labels and icons", &mut t.text);
            color(ui, "Muted", "Artists, hints and secondary text", &mut t.muted);
            color(ui, "Dimmed", "Idle icons and the faintest text", &mut t.dimmed);
        });
        cards::heading(ui, "Controls");
        cards::card(ui, |ui| {
            color(ui, "Accent", "Playing song, active buttons, switches", &mut t.accent);
            color(ui, "Highlight", "End of the seek and volume bars", &mut t.highlight);
            color(ui, "Player buttons", "Play, previous, next; shuffle and repeat while off", &mut t.buttons);
            color(ui, "Controls", "Rails, buttons and hover (the greys)", &mut t.controls);
        });
        cards::heading(ui, "Panels and rows");
        cards::card(ui, |ui| {
            color(ui, "Panels", "Colour of the panel tint", &mut t.container);
            color(ui, "Borders", "Thin outline of panels, menus and dialogs", &mut t.border);
            color_a(ui, "Hovered row", "Song under the mouse", &mut t.row_hover);
            color_a(ui, "Selected row", "The playing song uses a lighter version", &mut t.row_selected);
        });
        cards::heading(ui, "Flowing background");
        cards::card(ui, |ui| {
            color(ui, "Flow colour 1", "", &mut t.flow1);
            color(ui, "Flow colour 2", "", &mut t.flow2);
        });
        cards::card(ui, |ui| {
            if cards::row(ui, "Reset style", "Every colour and slider on this page goes back to the default.", 80.0, |ui| ui.add(cards::small_button("Reset")).clicked()) { t = theme::Theme::DEFAULT; }
        });
        if t != before {
            theme::set(t);
            apply_theme(ctx);
            ctx.request_repaint();
        }
    }
}
