// "Flowing glass" background: blue and purple light flowing behind glass panels.
//
// The picture is tiny (128 x 72) and drawn on the CPU from a few moving soft blobs, whose positions
// are bent by slow waves (a "domain warp") so the colours swirl and flow like liquid rather than just
// sliding about. It is stretched to the window with smooth filtering, which reads as a heavy blur.
// The glass panels show this same picture (slightly enlarged) under a blue-black filter. Redrawn
// about 30 times a second, only while the window is on screen. The blue is the Wulfify icon's blue; the purple is taken from the background picture.
// Bright overlaps are toned down by their strongest channel, so they stay vivid blue / purple
// instead of washing out towards white.

use eframe::egui;
use std::time::{Duration, Instant};

const W: usize = 128;
const H: usize = 72;
const FRAME: Duration = Duration::from_millis(33);

pub struct Flow {
    tex: Option<egui::TextureHandle>,
    pixels: Vec<egui::Color32>,
    colors: [[f32; 3]; 5],
    base: [f32; 3],
    start: Instant,
    last: Option<Instant>,
    cols_for: ([f32; 3], [f32; 3]),
}

impl Flow {
    pub fn new(_bg_image: &[u8]) -> Self {
        let mut f = Self {
            tex: None,
            pixels: vec![egui::Color32::BLACK; W * H],
            colors: [[0.0; 3]; 5],
            base: [8.0, 12.0, 34.0],
            start: Instant::now(),
            last: None,
            cols_for: ([-1.0; 3], [-1.0; 3]),
        };
        f.set_colors();
        f
    }

    // The blob colours from the two flow colours of the theme (Settings > Style).
    fn set_colors(&mut self) {
        let (a, b) = crate::theme::flow_colors();
        if (a, b) == self.cols_for { return; }
        self.cols_for = (a, b);
        let scale = |c: [f32; 3], k: f32| [c[0] * k, c[1] * k, c[2] * k];
        let mixc = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, (a[2] + b[2]) / 2.0];
        self.colors = [scale(a, 0.95), scale(b, 0.95), scale(a, 0.7), scale(b, 0.75), scale(mixc, 0.85)];
        // A deep version of the two colours behind everything.
        self.base = [mixc[0] * 0.08 + 2.0, mixc[1] * 0.08 + 3.0, mixc[2] * 0.08 + 8.0];
    }

    // The picture as it is now, without moving it on (while the window is hidden).
    pub fn current(&self) -> Option<egui::TextureId> {
        self.tex.as_ref().map(|t| t.id())
    }

    // The background texture for this frame (redrawn when its time is up). Asks for the next frame.
    pub fn texture(&mut self, ctx: &egui::Context) -> egui::TextureId {
        let now = Instant::now();
        let due = self.last.map_or(true, |l| now.duration_since(l) >= FRAME);
        if due || self.tex.is_none() {
            self.last = Some(now);
            self.set_colors();
            self.draw(now.duration_since(self.start).as_secs_f32());
            // Hand the buffer over without copying; a fresh one is made for the next frame.
            let img = egui::ColorImage { size: [W, H], pixels: std::mem::replace(&mut self.pixels, vec![egui::Color32::BLACK; W * H]) };
            match &mut self.tex {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => self.tex = Some(ctx.load_texture("flow_bg", img, egui::TextureOptions::LINEAR)),
            }
        }
        crate::repaint_after(ctx, FRAME);
        self.tex.as_ref().map(|t| t.id()).unwrap_or_default()
    }

    fn draw(&mut self, t: f32) {
        // Blob centres travel on loops of roughly 12 to 25 seconds, across most of the window.
        let blobs: [(f32, f32, f32); 5] = [
            (0.30 + 0.32 * (t * 0.43).sin(), 0.40 + 0.32 * (t * 0.31).cos(), 0.62),
            (0.70 + 0.30 * (t * 0.27 + 1.3).cos(), 0.55 + 0.34 * (t * 0.37 + 0.4).sin(), 0.66),
            (0.50 + 0.42 * (t * 0.23 + 2.1).sin(), 0.75 + 0.25 * (t * 0.41).cos(), 0.58),
            (0.18 + 0.28 * (t * 0.33 + 4.0).cos(), 0.70 + 0.28 * (t * 0.25 + 1.0).sin(), 0.52),
            (0.82 + 0.22 * (t * 0.35 + 3.0).sin(), 0.22 + 0.26 * (t * 0.29 + 2.5).cos(), 0.50),
        ];
        let aspect = W as f32 / H as f32;
        // The warp: each pixel looks up the blobs at a point pushed around by two slow, crossing waves,
        // which makes the colours curl and stream instead of keeping round shapes. The sideways push only
        // depends on the row and the up/down push only on the column, so both are worked out once per
        // row / column instead of four sines per pixel (same picture, much less work).
        let (w1, w2) = (t * 0.55, t * 0.42);
        let mut push_x = [0.0f32; H];
        for (y, v) in push_x.iter_mut().enumerate() {
            let fy0 = (y as f32 + 0.5) / H as f32;
            *v = 0.09 * (fy0 * 5.5 + w1).sin() + 0.05 * (fy0 * 11.0 - w2 * 1.3).sin();
        }
        let mut push_y = [0.0f32; W];
        for (x, v) in push_y.iter_mut().enumerate() {
            let fx0 = (x as f32 + 0.5) / W as f32;
            *v = 0.09 * (fx0 * 4.5 - w2).cos() + 0.05 * (fx0 * 9.0 + w1 * 1.2).cos();
        }
        let inv_r2: [f32; 5] = std::array::from_fn(|i| 1.0 / (blobs[i].2 * blobs[i].2 * aspect));
        for y in 0..H {
            let fy0 = (y as f32 + 0.5) / H as f32;
            for x in 0..W {
                let fx0 = (x as f32 + 0.5) / W as f32;
                let fx = fx0 + push_x[y];
                let fy = fy0 + push_y[x];
                let mut c = self.base;
                for (i, (bx, by, _r)) in blobs.iter().enumerate() {
                    let dx = (fx - bx) * aspect;
                    let dy = fy - by;
                    let d2 = (dx * dx + dy * dy) * inv_r2[i];
                    if d2 < 1.0 {
                        let k = (1.0 - d2) * (1.0 - d2);
                        let col = self.colors[i];
                        c[0] += col[0] * k;
                        c[1] += col[1] * k;
                        c[2] += col[2] * k;
                    }
                }
                // Tone down by the strongest channel (keeps the hue), with a soft roll-off near the top.
                let m = c[0].max(c[1]).max(c[2]).max(1.0);
                let k = (205.0 * (1.0 - (-m / 190.0).exp())) / m;
                let c = [c[0] * k, c[1] * k, c[2] * k];
                self.pixels[y * W + x] = egui::Color32::from_rgb(c[0] as u8, c[1] as u8, c[2] as u8);
            }
        }
    }
}
