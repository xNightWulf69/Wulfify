// Colours of the app, changeable in Settings > Style and saved with the other settings.
//
// Everything that used to be a fixed colour asks here instead (text, muted and dimmed text, accent,
// highlight, the grey "controls" colour of rails, borders and buttons, the panel tint and how see-
// through panels are, and the two colours of the flowing background).

use eframe::egui::Color32;
use serde::{Deserialize, Serialize};
use std::sync::RwLock;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub text: [u8; 3],
    pub muted: [u8; 3],
    pub dimmed: [u8; 3],
    pub accent: [u8; 3],
    pub highlight: [u8; 3],
    pub controls: [u8; 3],
    pub container: [u8; 3],
    // 0 = panels fully see-through, 255 = solid
    pub container_alpha: u8,
    pub flow1: [u8; 3],
    pub flow2: [u8; 3],
    // Thin outline of panels, dialogs and menus (drawn faint, at the strength each place uses)
    pub border: [u8; 3],
    // Play / pause, previous, next, and shuffle / repeat while off
    pub buttons: [u8; 3],
    // Background of a hovered and of a selected song row (red, green, blue, see-through amount)
    pub row_hover: [u8; 4],
    pub row_selected: [u8; 4],
    // How frosted the panels are over a picture background: 0 clear glass .. 100 very frosted
    pub frost: u8,
}

impl Theme {
    pub const DEFAULT: Theme = Theme {
        text: [255, 255, 255],
        muted: [190, 190, 195],
        dimmed: [150, 150, 156],
        accent: [225, 225, 230],
        highlight: [245, 245, 247],
        controls: [58, 58, 64],
        container: [2, 8, 26],
        container_alpha: 150,
        flow1: [36, 176, 250],
        flow2: [150, 70, 230],
        border: [255, 255, 255],
        buttons: [255, 255, 255],
        row_hover: [255, 255, 255, 14],
        row_selected: [220, 220, 225, 52],
        frost: 80,
    };
}

impl Default for Theme {
    fn default() -> Self { Theme::DEFAULT }
}

static THEME: RwLock<Theme> = RwLock::new(Theme::DEFAULT);

pub fn get() -> Theme { THEME.read().map(|t| *t).unwrap_or(Theme::DEFAULT) }

pub fn set(t: Theme) {
    if let Ok(mut g) = THEME.write() { *g = t; }
}

fn c(a: [u8; 3]) -> Color32 { Color32::from_rgb(a[0], a[1], a[2]) }

fn mix(a: [u8; 3], b: [u8; 3], k: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2]))
}

fn shade(a: [u8; 3], k: f32, add: f32) -> Color32 {
    let m = |x: u8| (x as f32 * k + add).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(m(a[0]), m(a[1]), m(a[2]))
}

// Main text and icons.
pub fn text() -> Color32 { c(get().text) }
// Slightly softer text (between text and muted), for secondary labels and idle icons.
pub fn text_soft() -> Color32 { let t = get(); mix(t.text, t.muted, 0.45) }
pub fn muted() -> Color32 { c(get().muted) }
pub fn dimmed() -> Color32 { c(get().dimmed) }
pub fn accent() -> Color32 { c(get().accent) }
pub fn highlight() -> Color32 { c(get().highlight) }
// Rails, borders, button and hover fills (lighter and darker versions of the same grey).
pub fn controls() -> Color32 { c(get().controls) }
pub fn controls_light() -> Color32 { shade(get().controls, 1.0, 16.0) }
pub fn controls_dark() -> Color32 { shade(get().controls, 0.64, 0.0) }
// Panel tint with its see-through amount; `scale` lowers the alpha (used by the picture background).
pub fn container(scale: f32) -> Color32 {
    let t = get();
    let a = (t.container_alpha as f32 * scale).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(t.container[0], t.container[1], t.container[2], a)
}
// Border colour at the given strength (0..255).
pub fn border(alpha: u8) -> Color32 {
    let b = get().border;
    Color32::from_rgba_unmultiplied(b[0], b[1], b[2], alpha)
}
pub fn buttons() -> Color32 { c(get().buttons) }
fn rgba(a: [u8; 4], k: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(a[0], a[1], a[2], (a[3] as f32 * k).round().clamp(0.0, 255.0) as u8)
}
// Hovered row; `k` (0..1) fades it in.
pub fn row_hover(k: f32) -> Color32 { rgba(get().row_hover, k) }
pub fn row_selected() -> Color32 { rgba(get().row_selected, 1.0) }
// The playing song's row: a lighter version of the selected colour.
pub fn row_current() -> Color32 { rgba(get().row_selected, 0.42) }

pub fn flow_colors() -> ([f32; 3], [f32; 3]) {
    let t = get();
    let f = |a: [u8; 3]| [a[0] as f32, a[1] as f32, a[2] as f32];
    (f(t.flow1), f(t.flow2))
}
