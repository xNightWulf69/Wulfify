// Building blocks of the Settings window (and the import page): cards with rows in them, on / off
// switches, "this or that" buttons and full-width sliders. Colours come from the theme.

use eframe::egui;

const ROW_MIN: f32 = 32.0;

pub fn fill() -> egui::Color32 { egui::Color32::from_rgba_unmultiplied(255, 255, 255, 9) }

// A small heading above a card.
pub fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(13.0).color(crate::theme::muted()));
    ui.add_space(5.0);
}

pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let r = egui::Frame::none()
        .fill(fill())
        .rounding(egui::Rounding::same(14.0))
        .stroke(egui::Stroke::new(1.0_f32, crate::theme::border(20)))
        .inner_margin(egui::Margin::symmetric(16.0, 3.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui)
        });
    ui.add_space(14.0);
    r.inner
}

// Thin line between two rows of a card (nothing above the first one).
fn divider(ui: &mut egui::Ui) {
    if ui.min_rect().height() < 1.0 { return; }
    let y = ui.cursor().top();
    let x = ui.max_rect().x_range();
    ui.painter().hline(x, y, egui::Stroke::new(1.0_f32, crate::theme::border(16)));
}

// One setting: its name (and a line about it) on the left, `control` in the `ctl_w` wide space on the right.
pub fn row<R>(ui: &mut egui::Ui, title: &str, hint: &str, ctl_w: f32, control: impl FnOnce(&mut egui::Ui) -> R) -> R {
    divider(ui);
    let full = ui.available_width();
    let text_w = (full - ctl_w - 14.0).max(80.0);
    let t = ui.painter().layout(title.to_string(), egui::FontId::proportional(15.0), crate::theme::text(), text_w);
    let h = if hint.is_empty() { None } else { Some(ui.painter().layout(hint.to_string(), egui::FontId::proportional(12.0), crate::theme::muted(), text_w)) };
    let text_h = t.size().y + h.as_ref().map_or(0.0, |g| g.size().y + 2.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(full, text_h.max(ROW_MIN) + 16.0), egui::Sense::hover());
    let mut y = rect.center().y - text_h / 2.0;
    let th = t.size().y;
    ui.painter().galley(egui::pos2(rect.left(), y), t, crate::theme::text());
    y += th + 2.0;
    if let Some(g) = h { ui.painter().galley(egui::pos2(rect.left(), y), g, crate::theme::muted()); }
    let c = egui::Rect::from_min_max(egui::pos2(rect.right() - ctl_w, rect.top()), rect.max);
    let layout = egui::Layout::right_to_left(egui::Align::Center);
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(c).layout(layout), control).inner
}

// A setting that is on or off. The whole row can be clicked. Returns true when it was changed.
pub fn switch_row(ui: &mut egui::Ui, title: &str, hint: &str, on: &mut bool) -> bool {
    let top = ui.cursor().top();
    let left = ui.max_rect().left();
    row(ui, title, hint, 46.0, |ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(42.0, 24.0), egui::Sense::hover());
        paint_switch(ui, r, *on, egui::Id::new(("switch", title)));
    });
    let whole = egui::Rect::from_min_max(egui::pos2(left, top), egui::pos2(ui.max_rect().right(), ui.cursor().top()));
    let resp = ui.interact(whole, ui.id().with(("switch_row", title)), egui::Sense::click());
    if resp.clicked() { *on = !*on; return true; }
    false
}

fn paint_switch(ui: &egui::Ui, r: egui::Rect, on: bool, id: egui::Id) {
    let k = ui.ctx().animate_bool_with_time(id, on, 0.12);
    let off = crate::theme::controls_light();
    let track = if k > 0.5 { crate::theme::accent() } else { off };
    let p = ui.painter();
    p.rect_filled(r, r.height() / 2.0, track);
    let x = egui::lerp((r.left() + 12.0)..=(r.right() - 12.0), k);
    // The knob is dark on a light accent (the default accent is nearly white) and white otherwise.
    let light = track.r() as u32 + track.g() as u32 + track.b() as u32 > 480;
    p.circle_filled(egui::pos2(x, r.center().y), 8.5, if light { egui::Color32::from_rgb(20, 20, 24) } else { egui::Color32::WHITE });
}

// Two or more choices next to each other. Returns true when another one was picked.
pub fn choice(ui: &mut egui::Ui, id: &str, sel: &mut usize, names: &[&str]) -> bool {
    let font = egui::FontId::proportional(13.5);
    let widths: Vec<f32> = names.iter().map(|n| ui.painter().layout_no_wrap(n.to_string(), font.clone(), crate::theme::text()).size().x + 24.0).collect();
    let total: f32 = widths.iter().sum::<f32>() + 6.0;
    let (r, _) = ui.allocate_exact_size(egui::vec2(total, 32.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 10.0, egui::Color32::from_black_alpha(90));
    let mut x = r.left() + 3.0;
    let before = *sel;
    for (i, n) in names.iter().enumerate() {
        let b = egui::Rect::from_min_size(egui::pos2(x, r.top() + 3.0), egui::vec2(widths[i], 26.0));
        x += widths[i];
        let resp = ui.interact(b, egui::Id::new(("choice", id, i)), egui::Sense::click());
        if *sel == i { ui.painter().rect_filled(b, 8.0, crate::theme::controls_light()); }
        else if resp.hovered() { ui.painter().rect_filled(b, 8.0, crate::theme::row_hover(1.0)); }
        ui.painter().text(b.center(), egui::Align2::CENTER_CENTER, *n, font.clone(), if *sel == i { crate::theme::text() } else { crate::theme::muted() });
        if resp.clicked() { *sel = i; }
    }
    before != *sel
}

pub fn width_of_choices(names: &[&str]) -> f32 { names.iter().map(|n| n.chars().count() as f32 * 8.5 + 24.0).sum::<f32>() + 10.0 }

// A slider over the full width of the card, with its name and value above it. Returns the slider's response.
pub fn slider_row(ui: &mut egui::Ui, title: &str, hint: &str, shown: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, step: f64) -> egui::Response {
    row(ui, title, hint, 74.0, |ui| { ui.label(egui::RichText::new(shown).size(13.5).color(crate::theme::muted())); });
    let w = ui.available_width();
    ui.spacing_mut().slider_width = w;
    let r = ui.add(egui::Slider::new(v, range).step_by(step).show_value(false).trailing_fill(true));
    ui.add_space(12.0);
    r
}

// A line of small text inside a card.
pub fn note(ui: &mut egui::Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(egui::RichText::new(text).size(12.0).color(crate::theme::muted()));
    ui.add_space(8.0);
}

pub fn small_button(label: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(label.to_string()).size(13.5).color(crate::theme::text()))
        .fill(crate::theme::controls()).rounding(egui::Rounding::same(13.0)).min_size(egui::vec2(0.0, 28.0))
}

pub fn main_button(label: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(label.to_string()).size(13.5).color(egui::Color32::BLACK))
        .fill(crate::theme::accent()).rounding(egui::Rounding::same(13.0)).min_size(egui::vec2(0.0, 28.0))
}
