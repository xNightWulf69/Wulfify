// Ctrl+Shift+P shows a small readout in the top right corner: frames per second, and the average and
// worst time spent building a frame (the island window included) over the last second. Off by default,
// not saved. Used to find what keeps the CPU busy.

use eframe::egui;
use std::sync::Mutex;
use std::time::{Duration, Instant};

struct Stats {
    on: bool,
    window_start: Option<Instant>,
    frames: u32,
    busy: Duration,
    worst: Duration,
    shown: (f32, f32, f32),
    // eframe's own measure of the last whole frame: building it plus handing it to the GPU.
    full_ms: f32,
}

static STATS: Mutex<Stats> = Mutex::new(Stats { on: false, window_start: None, frames: 0, busy: Duration::ZERO, worst: Duration::ZERO, shown: (0.0, 0.0, 0.0), full_ms: 0.0 });

pub fn set_full(secs: Option<f32>) {
    if let (Some(v), Ok(mut s)) = (secs, STATS.lock()) { s.full_ms = s.full_ms * 0.9 + v * 1000.0 * 0.1; }
}

pub fn toggle() {
    if let Ok(mut s) = STATS.lock() { s.on = !s.on; }
}

// Times one frame: started at the top of update, finished when it goes out of scope (any return).
pub struct Frame(Instant);

impl Frame {
    pub fn start() -> Self { Frame(Instant::now()) }
}

impl Drop for Frame {
    fn drop(&mut self) {
        let took = self.0.elapsed();
        if let Ok(mut s) = STATS.lock() {
            let now = Instant::now();
            let start = *s.window_start.get_or_insert(now);
            s.frames += 1;
            s.busy += took;
            if took > s.worst { s.worst = took; }
            let span = now.duration_since(start);
            if span >= Duration::from_secs(1) {
                let n = s.frames.max(1) as f32;
                s.shown = (n / span.as_secs_f32(), s.busy.as_secs_f32() * 1000.0 / n, s.worst.as_secs_f32() * 1000.0);
                s.window_start = Some(now);
                s.frames = 0;
                s.busy = Duration::ZERO;
                s.worst = Duration::ZERO;
            }
        }
    }
}

pub fn draw(ctx: &egui::Context) {
    let (on, (fps, avg, worst), full) = match STATS.lock() { Ok(s) => (s.on, s.shown, s.full_ms), Err(_) => return };
    if !on { return; }
    let text = format!("{fps:.0} fps   build avg {avg:.2} ms   worst {worst:.2} ms   whole frame {full:.2} ms   (Ctrl+Shift+P to hide)");
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("perf_readout")));
    let pos = ctx.screen_rect().right_top() + egui::vec2(-12.0, 8.0);
    let galley = p.layout_no_wrap(text, egui::FontId::monospace(12.0), egui::Color32::WHITE);
    let rect = egui::Rect::from_min_size(pos - egui::vec2(galley.size().x, 0.0), galley.size()).expand(6.0);
    p.rect_filled(rect, 6.0, egui::Color32::from_black_alpha(200));
    p.galley(rect.min + egui::vec2(6.0, 6.0), galley, egui::Color32::WHITE);
    crate::repaint_after(ctx, Duration::from_millis(500));
}
