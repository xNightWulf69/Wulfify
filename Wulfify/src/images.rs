// Custom pictures chosen in the app: the background (Settings > Style) and playlist banners (right click
// the banner). The chosen file is copied into Wulfify's data folder, so moving or deleting the original
// does not break it.

use eframe::egui;
use std::path::{Path, PathBuf};

pub const BG_MIN: &str = "At least 1920 x 1080 (2560 x 1440 or larger for 1440p / 4K screens). PNG, JPEG or WebP. Other shapes are cropped to fill the window.";
pub const BANNER_MIN: &str = "At least 300 px tall; 3000 x 300 fits wide windows best. PNG, JPEG or WebP. The picture is cropped to fit the banner.";

fn dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("com", "Wulfify", "Wulfify").map(|p| p.data_dir().join("images"))
}

// Asks for a picture and copies it in as `<name>_<time>.<ext>`. Returns the copy's path, or an error message.
pub fn pick_and_import(name: &str) -> Option<Result<String, String>> {
    let src = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "webp"]).pick_file()?;
    Some(import(&src, name))
}

pub fn import(src: &Path, name: &str) -> Result<String, String> {
    let bytes = std::fs::read(src).map_err(|e| format!("Could not read the picture: {e}"))?;
    let img = image::load_from_memory(&bytes).map_err(|_| "That file is not a PNG, JPEG or WebP picture.".to_string())?;
    let _ = (img.width(), img.height());
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("png").to_ascii_lowercase();
    let d = dir().ok_or_else(|| "No data folder".to_string())?;
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    // Remove the old copies of this picture.
    if let Ok(rd) = std::fs::read_dir(&d) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(&format!("{name}_")) { let _ = std::fs::remove_file(e.path()); }
        }
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let dst = d.join(format!("{name}_{stamp}.{ext}"));
    std::fs::write(&dst, &bytes).map_err(|e| format!("Could not save the picture: {e}"))?;
    Ok(dst.display().to_string())
}

// Deletes the copies made for `name` (used by "Use default").
pub fn forget(name: &str) {
    if let Some(d) = dir() {
        if let Ok(rd) = std::fs::read_dir(&d) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().starts_with(&format!("{name}_")) { let _ = std::fs::remove_file(e.path()); }
            }
        }
    }
}

// Safe file name part for a banner key.
pub fn slug(key: &str) -> String {
    let s: String = key.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    let s = s.trim_matches('_').to_string();
    let s = if s.len() > 40 { s[..40].to_string() } else { s };
    format!("banner_{}", if s.is_empty() { "x".to_string() } else { s })
}

// Loads (once) a texture from a picture file; None when the file is missing or unreadable.
// `max` limits the larger side so huge pictures do not use too much memory.
pub fn texture(ctx: &egui::Context, path: &str, max: u32) -> Option<egui::TextureHandle> {
    if path.is_empty() { return None; }
    let id = egui::Id::new(("custom_img", path.to_string()));
    if let Some(t) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)) { return t; }
    let tex = std::fs::read(path).ok().and_then(|b| image::load_from_memory(&b).ok()).map(|img| {
        let img = if img.width().max(img.height()) > max { img.resize(max, max, image::imageops::FilterType::Triangle) } else { img };
        let img = img.to_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        ctx.load_texture(format!("custom_{path}"), egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR)
    });
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

// "Cover" fit: the part of a picture (in 0..1 texture coordinates) that fills `area` keeping its proportions.
// `v_bias` picks where vertical cropping happens (0 top, 0.5 middle, 1 bottom).
pub fn cover_uv(area: egui::Vec2, tex: egui::Vec2, v_bias: f32) -> egui::Rect {
    let a = area.x.max(1.0) / area.y.max(1.0);
    let t = (tex.x / tex.y.max(1.0)).max(0.01);
    let (uf, vf) = if a >= t { (1.0, (t / a).min(1.0)) } else { ((a / t).min(1.0), 1.0) };
    let u0 = (1.0 - uf) * 0.5;
    let v0 = (1.0 - vf) * v_bias;
    egui::Rect::from_min_max(egui::pos2(u0, v0), egui::pos2(u0 + uf, v0 + vf))
}
