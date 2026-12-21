// Smooth change from one song to the next in the player bar, the queue, the lyrics and the island.
//
// Each section keeps a copy of what it painted last frame. When the song changes, that copy (the old
// song) slides a little and fades out while the new song's shapes slide in from the other side and
// fade in. Same idea as the page slide, but short: every section takes SONG_FADE seconds.
use eframe::egui;
use std::time::Instant;

pub const SONG_FADE: f32 = 0.3;

#[derive(Default)]
pub struct SongFade {
    key: String,
    last: Vec<egui::epaint::ClippedShape>,
    old: Vec<egui::epaint::ClippedShape>,
    at: Option<Instant>,
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn fade(cs: &mut egui::epaint::ClippedShape, d: egui::Vec2, a: f32) {
    if a <= 0.01 {
        cs.shape = egui::Shape::Noop;
        return;
    }
    if d != egui::Vec2::ZERO {
        cs.shape.translate(d);
    }
    if a < 0.999 {
        egui::epaint::shape_transform::adjust_colors(&mut cs.shape, move |c| {
            if *c != egui::Color32::PLACEHOLDER {
                *c = c.gamma_multiply(a);
            }
        });
    }
}

impl SongFade {
    // Where this section's shapes start on its layer (call before painting the section).
    pub fn start(ctx: &egui::Context, layer: egui::LayerId) -> usize {
        ctx.graphics_mut(|g| g.entry(layer).next_idx()).0
    }

    // Call after painting the section. `key` names the song shown; `slide` is how far the new song
    // moves in from (the old one moves the same way out). Returns true while animating.
    pub fn finish(&mut self, ctx: &egui::Context, layer: egui::LayerId, start: usize, key: &str, slide: egui::Vec2) -> bool {
        let end = ctx.graphics_mut(|g| g.entry(layer).next_idx()).0;
        let now: Vec<egui::epaint::ClippedShape> =
            ctx.graphics_mut(|g| g.entry(layer).all_entries().skip(start).take(end.saturating_sub(start)).cloned().collect());
        if key != self.key {
            // Nothing was shown before (start-up, or the section was closed): no animation.
            if !self.key.is_empty() && !self.last.is_empty() {
                self.old = std::mem::take(&mut self.last);
                self.at = Some(Instant::now());
            }
            self.key = key.to_string();
        }
        self.last = now;
        let Some(at) = self.at else { return false };
        let t = at.elapsed().as_secs_f32() / SONG_FADE;
        if t >= 1.0 {
            self.at = None;
            self.old.clear();
            return false;
        }
        let e = ease(t);
        // New song: in from `slide` away, fading in.
        let din = slide * (1.0 - e);
        ctx.graphics_mut(|g| {
            let l = g.entry(layer);
            for i in start..end {
                l.mutate_shape(egui::layers::ShapeIdx(i), |cs| fade(cs, din, e));
            }
        });
        // Old song: out the other way, fading out.
        let dout = -slide * e;
        let old: Vec<egui::epaint::ClippedShape> = self.old.iter().cloned().map(|mut cs| { fade(&mut cs, dout, 1.0 - e); cs }).collect();
        ctx.graphics_mut(|g| {
            let l = g.entry(layer);
            for cs in old {
                l.add(cs.clip_rect, cs.shape);
            }
        });
        ctx.request_repaint();
        true
    }

    pub fn animating(&self) -> bool {
        self.at.map_or(false, |a| a.elapsed().as_secs_f32() < SONG_FADE)
    }
}
