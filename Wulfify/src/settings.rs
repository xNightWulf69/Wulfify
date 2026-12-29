use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::PathBuf};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: bool,
    // Repeat the whole list (repeat = repeat the current song).
    pub repeat_all: bool,
    pub lyrics_font: f32,
    pub sidebar_width: f32,
    // Mixing
    pub skip_silence: bool,
    pub crossfade: bool,
    pub crossfade_secs: f32,
    // Sound
    pub normalize: bool,
    pub target_lufs: f32,
    // Library: artist names that contain a comma and must not be split (one per line)
    pub no_split: String,
    // App
    pub close_to_tray: bool,
    pub island: bool,
    pub music_root: String,
    pub yt_login: String,
    pub phone_downloads: bool,
    // Island show/hide hotkey: index into hotkey::CHOICES (0 = off)
    pub island_hotkey: usize,
    // Keep the island over fullscreen and borderless games / apps instead of hiding it
    pub island_over_fullscreen: bool,
    // Where the island sits: 0 = left .. 1 = right; top or bottom edge; at the bottom, inside the taskbar
    // instead of standing on it
    pub island_x: f32,
    pub island_bottom: bool,
    pub island_over_taskbar: bool,
    // Flowing blue / purple background with glass panels instead of the background picture
    pub flow_bg: bool,
    // Colours from Settings > Style
    pub theme: crate::theme::Theme,
    // Own background picture (a copy in the data folder); empty = the built-in one
    pub bg_image: String,
    // Own banner pictures by header ("pl:<name>", "jf:<id>", "liked", "downloaded", "library")
    pub banners: HashMap<String, String>,
    // Discord "Listening to" status, and the Discord application id it shows as
    pub discord: bool,
    pub discord_client: String,
    // ImgBB API key for uploading your own covers for Discord (empty = Deezer covers)
    pub discord_imgbb: String,
    // A "Find on Spotify" button on the Discord status.
    pub discord_spotify: bool,
    // SteelSeries Sonar channel Wulfify plays into ("aux", "media", "game" or "chat")
    pub sonar_channel: String,
    // SteelSeries GG support: the speaker button switches Sonar's device instead of Wulfify's own output
    pub sonar_enabled: bool,
    // Windows output device Wulfify plays through (device name); empty = the Windows default
    pub output_device: String,
    // The queue drawer was open when Wulfify was closed
    pub show_queue: bool,
    // When the playlist order was last changed (ms), on any device; the newest order wins.
    pub pl_order_at: i64,
    // Size and place of the Settings window (width, height, left, top)
    pub settings_win: [f32; 4],
}

impl Default for Settings {
    fn default() -> Self { Self {
            volume: 0.75, shuffle: false, repeat: false, repeat_all: false, lyrics_font: 26.0, sidebar_width: 260.0,
            skip_silence: false, crossfade: false, crossfade_secs: 6.0,
            normalize: true, target_lufs: -14.0,
            no_split: "Tyler, The Creator".to_string(),
            close_to_tray: false, island: true, music_root: "D:\\Music".to_string(), yt_login: String::new(), phone_downloads: true, island_hotkey: 1,
            island_over_fullscreen: false,
            island_x: 0.5, island_bottom: false, island_over_taskbar: false,
            flow_bg: false,
            theme: crate::theme::Theme::DEFAULT,
            bg_image: String::new(),
            banners: HashMap::new(),
            discord: false,
            discord_client: String::new(),
            discord_imgbb: String::new(),
            discord_spotify: true,
            sonar_channel: "aux".into(),
            sonar_enabled: true,
            output_device: String::new(),
            show_queue: false,
            pl_order_at: 0,
            settings_win: [0.0; 4],
        } }
}

fn dir() -> Option<PathBuf> { ProjectDirs::from("com", "Wulfify", "Wulfify").map(|p| p.data_dir().to_path_buf()) }

impl Settings {
    pub fn load() -> Self {
        dir().and_then(|d| std::fs::read(d.join("settings.json")).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn save(&self) {
        if let Some(d) = dir() {
            let _ = std::fs::create_dir_all(&d);
            if let Ok(j) = serde_json::to_vec_pretty(self) { let _ = std::fs::write(d.join("settings.json"), j); }
        }
    }
}

pub fn load_offsets() -> HashMap<String, f64> {
    dir().and_then(|d| std::fs::read(d.join("lyrics_offsets.json")).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_offsets(m: &HashMap<String, f64>) {
    if let Some(d) = dir() {
        let _ = std::fs::create_dir_all(&d);
        if let Ok(j) = serde_json::to_vec_pretty(m) { let _ = std::fs::write(d.join("lyrics_offsets.json"), j); }
    }
}

// How often and when each song was last played (path -> (plays, unix seconds)), used to weight shuffle.
pub fn load_plays() -> HashMap<String, (u32, i64)> {
    dir().and_then(|d| std::fs::read(d.join("plays.json")).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_plays(m: &HashMap<String, (u32, i64)>) {
    if let Some(d) = dir() {
        let _ = std::fs::create_dir_all(&d);
        if let Ok(j) = serde_json::to_vec(m) { let _ = std::fs::write(d.join("plays.json"), j); }
    }
}

// One-time copy of the old "Rustify" data folder (library, settings, lyrics, covers) to "Wulfify".
pub fn migrate_old_data() {
    let (new, old) = match (ProjectDirs::from("com", "Wulfify", "Wulfify"), ProjectDirs::from("com", "Rustify", "Rustify")) {
        (Some(n), Some(o)) => (n.data_dir().to_path_buf(), o.data_dir().to_path_buf()),
        _ => return,
    };
    if new.exists() || !old.is_dir() { return; }
    copy_dir(&old, &new);
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    let _ = std::fs::create_dir_all(to);
    if let Ok(rd) = std::fs::read_dir(from) {
        for e in rd.flatten() {
            let (p, t) = (e.path(), to.join(e.file_name()));
            if p.is_dir() { copy_dir(&p, &t); } else { let _ = std::fs::copy(&p, &t); }
        }
    }
}

// Where the last session stopped, so the app can pick up from there on the next start.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Resume {
    pub path: String,
    pub pos: f64,
    pub queue: Vec<String>,
}

impl Resume {
    pub fn load() -> Option<Self> {
        let r: Resume = dir().and_then(|d| std::fs::read(d.join("resume.json")).ok()).and_then(|b| serde_json::from_slice(&b).ok())?;
        if r.path.is_empty() { None } else { Some(r) }
    }
    pub fn save(&self) {
        if let Some(d) = dir() {
            let _ = std::fs::create_dir_all(&d);
            if let Ok(j) = serde_json::to_vec(self) { let _ = std::fs::write(d.join("resume.json"), j); }
        }
    }
}
