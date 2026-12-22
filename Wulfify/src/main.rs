#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(non_snake_case)]
mod library;
mod lyrics;
mod settings;
mod player;
mod server;
mod remote;
mod analysis;
mod winsys;
mod tray;
mod media;
mod island;
mod youtube;
mod tagedit;
mod hotkey;
mod flow;
mod theme;
mod images;
mod perf;
mod stats;
mod health;
mod discord;
mod sonar;
mod songfade;
mod pages;

use eframe::egui;
use library::{Library, Track};
use settings::Settings;
use std::path::PathBuf;
use std::sync::{atomic::{AtomicU64, Ordering}, Arc};
use player::{AudioCommand, AudioEvent};
use std::{collections::{HashMap, HashSet}, sync::mpsc::{self, Receiver, Sender}, time::{Duration, Instant}};

const BG: egui::Color32 = egui::Color32::from_rgb(8, 8, 10);
const PANEL: egui::Color32 = egui::Color32::from_rgba_premultiplied(12, 12, 14, 215);
// A queue row being dragged: its list (1 = queue, 2 = upcoming), where it started, where it would
// land, and where the row was grabbed (from its top).
#[derive(Clone, Copy, PartialEq)]
struct QDrag { section: u8, from: usize, target: usize, grab_dy: f32 }

const QROW_H: f32 = 54.0;
// Height of a track row (the highlight leaves a small gap above and below).
const ROW_H: f32 = 52.0;

// Width of the like (heart) column between the title and the album.
const HEART_W: f32 = 54.0;

fn main() -> eframe::Result<()> {
    // Windows keeps the folder a program was started from (its working directory) open for as long as it
    // runs, so that folder couldn't be deleted or renamed while Wulfify was open. Nothing is read from it
    // (icons, fonts and pictures are built into the exe), so move to Wulfify's own data folder instead.
    if let Some(p) = directories::ProjectDirs::from("com", "Wulfify", "Wulfify") {
        let d = p.data_dir().to_path_buf();
        let _ = std::fs::create_dir_all(&d);
        let _ = std::env::set_current_dir(&d);
    }
    settings::migrate_old_data();
    let (device, instance_lock) = remote::init_identity();
    server::set_device(&device.id, &device.name);
    let icon = image::load_from_memory(include_bytes!("../assets/icon.webp"))
        .expect("Failed to load application icon")
        .to_rgba8();
    let icon = image::imageops::resize(&icon, 256, 256, image::imageops::FilterType::Lanczos3);
    let (width, height) = icon.dimensions();

    let options = eframe::NativeOptions {
        // egui smooths its own edges, so the GPU's 4x multisampling only added work and memory.
        multisampling: 0,
        // No waiting for the screen's refresh when a frame is shown. NVIDIA's OpenGL driver tends to spin the
        // CPU while it waits, for both windows (main and island), on every frame. Windows' compositor already
        // keeps windowed apps tear-free, and frames are paced by the app itself (about 30 a second at most
        // outside animations), so nothing looks different.
        vsync: false,
        viewport: egui::ViewportBuilder::default()
            .with_icon(std::sync::Arc::new(egui::IconData {
                rgba: icon.into_raw(),
                width,
                height,
            }))
            .with_title("Wulfify")
            // Lets the GL setup support see-through windows, which the island needs. The main
            // window itself stays fully opaque (clear_color below).
            .with_transparent(true)
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([980.0, 650.0]),
        ..Default::default()
    };

    eframe::run_native("Wulfify", options, Box::new(move |cc| {
        theme::set(Settings::load().theme);
        configure_theme(&cc.egui_ctx);
        let hwnd = winsys::root_hwnd(cc);
        Ok(Box::new(WulfifyApp::new(device, instance_lock, cc.egui_ctx.clone(), hwnd)))
    }))
}
// Asks for the next frame after `d`. egui shortens every delayed repaint by its guess of one frame's
// length (1/60 s unless told otherwise), so asking for 33 ms really gave about 17 ms: the flowing
// background ran at 60 frames a second instead of 30, and the 66 ms seek-bar pace at about 20 instead of
// 15. Adding that guess back gives the pace that was meant.
pub(crate) fn repaint_after(ctx: &egui::Context, d: Duration) {
    let guess = ctx.input(|i| i.predicted_dt).clamp(0.0, 0.05);
    ctx.request_repaint_after(d + Duration::from_secs_f32(guess));
}

// Pointing-hand mouse pointer over anything clickable (buttons, sidebar rows, controls, links, bars...).
// egui only does this for its own buttons, and most of Wulfify's controls are drawn by hand, so this
// looks at what the pointer is over: anything that reacts to clicks gets the hand. Text boxes still show
// the text cursor (they set it later in the frame). Large click areas that are only there to clear a
// selection or hold a panel (and song rows, as in Spotify) are marked with no_hand() and keep the arrow.
pub(crate) fn pointer_hand(ctx: &egui::Context) {
    let key = egui::Id::new("wulfify_no_hand");
    let skip: Vec<egui::Id> = ctx.data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<Vec<egui::Id>>(key)));
    let hovered: Vec<egui::Id> = ctx.interaction_snapshot(|s| s.hovered.iter().copied().collect());
    // A panel's own background (the sidebar card, the player, popups and windows) also counts as clickable
    // in egui: an interactable Area registers its whole rect as a click area, with the id
    // layer_id.with("move"). Those are backgrounds, not buttons, so they keep the arrow.
    let hand = hovered.into_iter().filter(|id| !skip.contains(id))
        .any(|id| ctx.read_response(id).map_or(false, |r| {
            r.enabled && r.sense.click && r.layer_id.id != id && r.layer_id.id.with("move") != id
        }));
    if hand { ctx.set_cursor_icon(egui::CursorIcon::PointingHand); }
}

// Marks a click area that should keep the normal arrow pointer (see pointer_hand).
pub(crate) fn no_hand(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<egui::Id>>(egui::Id::new("wulfify_no_hand")).push(id));
}

// Bold text (Inter SemiBold) for titles and other important text.
fn bold_family() -> egui::FontFamily { egui::FontFamily::Name("bold".into()) }
fn bold(size: f32) -> egui::FontId { egui::FontId::new(size, bold_family()) }

// Smooth start and end, for animations.
fn ease_io(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

// Inter (Regular and SemiBold), cut down to Latin characters to keep the app small. The built-in fonts
// stay behind it for anything Inter does not have (other scripts, symbols, emoji).
fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    // Inter is a little wider than the old font; this keeps the spacing close to what it was.
    let tweak = egui::FontTweak { scale: 0.96, ..Default::default() };
    fonts.font_data.insert("inter".into(), egui::FontData::from_static(include_bytes!("../assets/fonts/Inter-Regular.ttf")).tweak(tweak));
    fonts.font_data.insert("inter_semibold".into(), egui::FontData::from_static(include_bytes!("../assets/fonts/Inter-SemiBold.ttf")).tweak(tweak));
    let fallbacks: Vec<String> = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    let mut regular = vec!["inter".to_string()];
    regular.extend(fallbacks.iter().cloned());
    let mut semibold = vec!["inter_semibold".to_string()];
    semibold.extend(fallbacks.iter().cloned());
    fonts.families.insert(egui::FontFamily::Proportional, regular);
    fonts.families.insert(bold_family(), semibold);
    ctx.set_fonts(fonts);
}

fn configure_theme(ctx: &egui::Context) {
    configure_fonts(ctx);
    ctx.tessellation_options_mut(|o| o.feathering_size_in_pixels = 1.5);
    apply_theme(ctx);
}

// Widget colours from the current theme (also called again when the colours change in Settings > Style).
fn apply_theme(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.window_fill = egui::Color32::from_rgb(17, 17, 19);
    v.panel_fill = BG;
    v.extreme_bg_color = egui::Color32::from_rgb(10, 10, 12);
    v.widgets.inactive.bg_fill = crate::theme::controls_dark();
    v.widgets.hovered.bg_fill = crate::theme::controls();
    v.widgets.active.bg_fill = crate::theme::accent();
    v.selection.bg_fill = crate::theme::accent();
    v.selection.stroke = egui::Stroke::new(1.0_f32, crate::theme::accent());
    v.override_text_color = Some(crate::theme::text());
    ctx.set_visuals(v);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(9.0, 7.0);
    style.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
    style.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(15.0));
    style.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(13.0));
    style.text_styles.insert(egui::TextStyle::Heading, egui::FontId::new(20.0, bold_family()));
    style.visuals.widgets.noninteractive.rounding = egui::Rounding::same(12.0);
    style.visuals.widgets.inactive.rounding = egui::Rounding::same(12.0);
    style.visuals.widgets.hovered.rounding = egui::Rounding::same(12.0);
    style.spacing.button_padding = egui::vec2(14.0, 7.0);
    style.spacing.menu_margin = egui::Margin::same(8.0);
    // Menus, dialogs and pop-ups share the look of the main glass panels: same thin light border,
    // rounded corners and a soft shadow.
    style.visuals.menu_rounding = egui::Rounding::same(16.0);
    style.visuals.window_rounding = egui::Rounding::same(20.0);
    style.visuals.window_stroke = egui::Stroke::new(1.5_f32, crate::theme::border(38));
    style.visuals.window_shadow = egui::epaint::Shadow { offset: egui::vec2(0.0, 10.0), blur: 28.0, spread: 0.0, color: egui::Color32::from_black_alpha(120) };
    style.visuals.popup_shadow = egui::epaint::Shadow { offset: egui::vec2(0.0, 6.0), blur: 18.0, spread: 0.0, color: egui::Color32::from_black_alpha(110) };
    style.spacing.window_margin = egui::Margin::same(16.0);
    style.visuals.widgets.active.rounding = egui::Rounding::same(12.0);
    style.visuals.widgets.inactive.rounding = egui::Rounding::same(12.0);
    style.visuals.widgets.hovered.rounding = egui::Rounding::same(12.0);
    style.visuals.widgets.inactive.bg_stroke = egui::Stroke::NONE;
    style.visuals.widgets.hovered.bg_stroke = egui::Stroke::NONE;
    style.visuals.widgets.inactive.weak_bg_fill = crate::theme::controls_dark();
    style.visuals.widgets.hovered.weak_bg_fill = crate::theme::controls();
    ctx.set_style(style);
}

// A track that is being fetched ahead of time so it can be blended in without a gap.
struct Preload {
    path: PathBuf,
    file: Option<PathBuf>,
    ready: bool,
}

enum PreloadMsg {
    Ready { path: PathBuf, file: PathBuf },
    Failed(PathBuf),
}

#[derive(Clone, PartialEq)]
enum Browse {
    None,
    Albums,
    Artists,
    Album(String),
    Artist(String),
}

struct AlbumEntry {
    key: String,
    name: String,
    artist: String,
    tracks: Vec<PathBuf>,
    cover: Option<PathBuf>,
    fallback: Option<PathBuf>,
}

struct ArtistEntry {
    key: String,
    name: String,
    tracks: Vec<PathBuf>,
    fallback: Option<PathBuf>,
}

struct BrowseCache {
    len: usize,
    built: Instant,
    albums: Vec<AlbumEntry>,
    artists: Vec<ArtistEntry>,
}

struct PendingMix {
    path: PathBuf,
    gain: f32,
    fade: Duration,
}

struct WulfifyApp {
    library: Library,
    tx: Sender<AudioCommand>,
    events: Receiver<AudioEvent>,
    selected_paths: HashSet<std::path::PathBuf>,
    last_clicked: Option<usize>,
    current: Option<usize>,
    playing: bool,
    search: String,
    last_search: String,
    volume: f32,
    shuffle: bool,
    repeat: bool,
    repeat_all: bool,
    last_played: Option<PathBuf>,
    status: String,
    position: f64,
    duration: f64,
    active_playlist: Option<usize>,
    playlist_name: String,
    cover_cache: HashMap<String, egui::TextureHandle>,
    // When each cached cover was last drawn; covers not drawn for a while are let go (see trim_covers).
    cover_seen: HashMap<String, Instant>,
    covers_trimmed: Instant,
    // Start of the last frame, for the 60 frames a second cap.
    last_frame_at: Option<Instant>,
    column_widths: [f32; 6],
    column_drag_origin: [f32; 6],
    column_drag_start_x: [f32; 6],
    rename_playlist: bool,
    sort_column: usize,
    sort_ascending: bool,
    show_queue: bool,
    // Playlist order: when it last changed (shared with the phone), and the playlist being dragged in the
    // sidebar (its index and how far the pointer has moved since the last swap).
    pl_order_at: i64,
    pl_drag: Option<usize>,
    show_lyrics: bool,
    lyrics_state: lyrics::State,
    lyrics_for: Option<std::path::PathBuf>,
    lyrics_tx: Sender<(std::path::PathBuf, lyrics::State)>,
    lyrics_rx: Receiver<(std::path::PathBuf, lyrics::State)>,
    lyrics_offset: f64,
    lyrics_font: f32,
    last_lyric_idx: Option<usize>,
    // Synced lyrics: where the view is scrolled to (points from the first line), and until when the
    // user's own scrolling holds it before it follows the song again.
    lyric_scroll: f32,
    lyric_manual_until: Instant,
    // The glide to the current line: from, to and when it started (a fixed-length ease, no long tail).
    lyric_from: f32,
    lyric_to: f32,
    lyric_glide_at: Instant,
    queue: Vec<PathBuf>,
    shuffle_q: Vec<PathBuf>,
    context: Vec<PathBuf>,
    history: Vec<PathBuf>,
    played: HashSet<PathBuf>,
    rng: u64,
    saved: Settings,
    sidebar_width: f32,
    lyrics_offsets: HashMap<String, f64>,
    lyrics_key: String,
    bad_covers: HashSet<String>,
    rename_focus: bool,
    prev_volume: f32,
    sidebar_epoch: u32,
    liked_view: bool,
    dl_view: bool,
    dl_bytes: u64,
    dl_bytes_n: usize,
    servers: Vec<server::Server>,
    sync_tx: Sender<server::SyncMsg>,
    sync_rx: Receiver<server::SyncMsg>,
    syncing: HashSet<String>,
    sync_msgs: HashMap<String, (String, bool)>,
    remote_gen: Arc<AtomicU64>,
    event_tx: Sender<AudioEvent>,
    show_servers: bool,
    form: server::Form,
    // Cross-device control (Jellyfin sessions)
    this_device: remote::Device,
    _instance_lock: Option<std::net::TcpListener>,
    remote_tx: Option<Sender<remote::RemoteCmd>>,
    remote_rx: Receiver<remote::RemoteEvent>,
    remote_ev_tx: Sender<remote::RemoteEvent>,
    remote_server: Option<String>,
    devices: Vec<remote::SessionInfo>,
    remote_target: Option<String>,
    remote_missing: u32,
    remote_hold: Option<Instant>,
    remote_cache: Option<(String, usize, Option<usize>)>,
    remote_seek_pending: Option<f64>,
    remote_volume: f32,
    remote_info: String,
    show_devices: bool,
    devices_btn: egui::Rect,
    devices_rect: egui::Rect,
    follow_block: Option<Instant>,
    handoff_until: Option<Instant>,
    fav_recent: HashMap<PathBuf, Instant>,
    pl_op_tx: Sender<(server::Server, server::PlaylistOp)>,
    pl_rx: Receiver<server::PlaylistMsg>,
    pl_hold_until: Instant,
    last_pl_refresh: Instant,
    dl_tx: Sender<(server::Server, PathBuf, u64)>,
    dl_rx: Receiver<server::DownloadMsg>,
    downloaded: HashSet<String>,
    downloading: HashSet<String>,
    dl_ok: usize,
    dl_err: usize,
    dl_last_err: String,
    table_full: f32,
    dl_w: f32,
    dl_filter: u8,
    dl_drag: (f32, f32),
    retag_tx: Sender<Vec<Track>>,
    retag_rx: Receiver<Vec<Track>>,
    retag_started: bool,
    shown_pos: f64,
    pos_seen: f64,
    pos_seen_at: Instant,
    seek_dragging: bool,
    // Mixing / sound settings
    skip_silence: bool,
    crossfade_on: bool,
    crossfade_secs: f32,
    normalize: bool,
    target_lufs: f32,
    no_split: String,
    analysis: HashMap<String, analysis::Analysis>,
    analysis_tx: Sender<(String, analysis::Analysis)>,
    analysis_rx: Receiver<(String, analysis::Analysis)>,
    analysis_dirty: bool,
    analysis_saved: Instant,
    preload: Option<Preload>,
    preload_tx: Sender<PreloadMsg>,
    preload_rx: Receiver<PreloadMsg>,
    pending_mix: Option<PendingMix>,
    mix_done: bool,
    show_settings: bool,
    settings_tab: usize,
    show_lyrics_settings: bool,
    browse: Browse,
    browse_cache: Option<BrowseCache>,
    artist_images: HashMap<String, server::ArtistImg>,
    artist_tx: Sender<server::ArtistMsg>,
    artist_rx: Receiver<server::ArtistMsg>,
    artist_fetching: bool,
    artist_init_done: bool,
    lyrics_gear: egui::Rect,
    lyrics_settings_rect: egui::Rect,
    initial_follow_done: bool,
    remote_map: Option<(usize, HashMap<String, usize>)>,
    reported: Option<String>,
    report_pos: f64,
    last_report: Instant,
    force_report: bool,
    dl_count: (usize, usize, usize),
    peer_queues: HashMap<String, (String, Vec<String>)>,
    device_seen: HashMap<String, Instant>,
    resume_pending: Option<settings::Resume>,
    resume_saved: Instant,
    search_all: bool,
    qdrag: Option<QDrag>,
    qsec_top: [f32; 3],
    qmove: Option<(u8, usize, usize)>,
    pending_seek: Option<f64>,
    pending_pause: bool,
    last_vol_sent: Instant,
    toast: Option<(String, Instant)>,
    // Island, tray, Windows media controls, YouTube
    island_on: bool,
    island_over_fs: bool,
    flow_bg: bool,
    // Own background picture and playlist banners (Settings > Style, right click a banner)
    bg_image: String,
    banners: HashMap<String, String>,
    // Home, Wrapped and Library health pages (pages.rs). `page_key` is the list view the page was opened
    // over; opening any list (album, artist, playlist...) leaves the page.
    page: pages::Page,
    page_key: String,
    // Listening history (stats.rs): the song being listened to, and the log as last read.
    listen: Option<stats::Listen>,
    stats_last: Instant,
    plays_cache: Option<std::sync::Arc<Vec<stats::Play>>>,
    plays_dirty_log: bool,
    wrapped: pages::WrappedState,
    health: pages::HealthState,
    // Discord status and the SteelSeries output switch.
    discord_on: bool,
    discord_client: String,
    discord_imgbb: String,
    discord_spotify: bool,
    discord: discord::Discord,
    // The phone sets its own Discord status (it says so through the server), so this PC doesn't show it.
    phone_discord: bool,
    // The Discord settings last shared with the phone through the server.
    dc_shared: (String, String),
    sonar_channel: String,
    sonar_enabled: bool,
    output_device: String,
    sonar: pages::SonarUi,
    flow: Option<flow::Flow>,
    island: island::IslandState,
    // Smooth song changes: player bar, queue, lyrics (the island does its own).
    song_fx: [songfade::SongFade; 3],
    close_to_tray: bool,
    quitting: bool,
    in_tray: bool,
    tray_offscreen_check: Instant,
    // Counts down the frames drawn off screen before the window comes back from the tray.
    restore_frames: u8,
    root_hwnd: isize,
    tray: Option<tray::Tray>,
    tray_tried: bool,
    tray_events: tray::TrayEvents,
    media: media::Media,
    music_root: String,
    yt: youtube::YtState,
    yt_view: bool,
    // Edit details, and the follow-up syncs after files in the music folder change
    edit: Option<tagedit::EditState>,
    scan_pending: Vec<PathBuf>,
    resync_at: Option<Instant>,
    // When to quietly re-read the server's song list (after Jellyfin reports library changes, and once
    // shortly after start-up), so new, removed and edited server songs show up without pressing Sync.
    lib_sync_at: Option<Instant>,
    resync_round: u8,
    resync_edit: bool,
    quiet_sync: HashSet<String>,
    // Play history for weighted shuffle, and the list currently on screen (for the play button)
    plays: HashMap<String, (u32, i64)>,
    plays_dirty: bool,
    plays_saved: Instant,
    view_idx: Vec<usize>,
    // What the shown song list was built from, and when (see the song page: it is reused while unchanged).
    view_sig: String,
    view_at: Instant,
    await_ready: bool,
    table_view_key: String,
    // Which list (view key) the current play context came from; empty when unknown.
    context_key: String,
    // Animations: lyrics slide, page fade, sidebar width, search focus, remote position clock
    content_rect: egui::Rect,
    lyrics_t: f32,
    fade_key: String,
    // Page switch: the old page's shapes slide down and out, the new page slides up and in.
    page_shapes: Vec<egui::epaint::ClippedShape>,
    page_anim: Option<(Vec<egui::epaint::ClippedShape>, Instant)>,
    sidebar_anim: Option<(f32, f32, Instant)>,
    focus_search: bool,
    shown_tick: Instant,
    // Previous / play-pause / next buttons on the taskbar preview
    thumbbar: Option<winsys::ThumbBar>,
    thumb_rx: Receiver<u32>,
    hotkeys: hotkey::Hotkeys,
    island_hotkey: usize,
    hotkey_failed: bool,
}

impl WulfifyApp {
    fn new(this_device: remote::Device, instance_lock: Option<std::net::TcpListener>, egui_ctx: egui::Context, root_hwnd: isize) -> Self {
        let (tx, rx) = mpsc::channel();
        // Events from the device-sync threads go through a relay that also wakes the UI, so changes
        // made on another device show up immediately instead of at the next idle repaint.
        let (remote_ev_tx, relay_rx) = mpsc::channel::<remote::RemoteEvent>();
        let (relay_out_tx, remote_rx) = mpsc::channel::<remote::RemoteEvent>();
        {
            let wake = egui_ctx.clone();
            std::thread::spawn(move || {
                while let Ok(ev) = relay_rx.recv() {
                    if relay_out_tx.send(ev).is_err() { break; }
                    wake.request_repaint();
                }
            });
        }
        let (pl_op_tx, pl_op_rx) = mpsc::channel();
        let (pl_msg_tx, pl_rx) = mpsc::channel();
        server::spawn_playlist_worker(pl_op_rx, pl_msg_tx);
        let (dl_tx, dl_job_rx) = mpsc::channel();
        let (dl_done_tx, dl_rx) = mpsc::channel();
        server::spawn_download_workers(dl_job_rx, dl_done_tx, 3);
        let (analysis_tx, analysis_rx) = mpsc::channel();
        let (preload_tx, preload_rx) = mpsc::channel();
        let (artist_tx, artist_rx) = mpsc::channel();
        let (event_tx, events) = mpsc::channel();
        player::start_audio_thread(rx, event_tx.clone());
        let (sync_tx, sync_rx) = mpsc::channel();
        let (retag_tx, retag_rx) = mpsc::channel::<Vec<Track>>();
        let settings = Settings::load();
        let saved_offsets = settings::load_offsets();
        let saved_dl_w = saved_offsets.get("__dl_w").copied().filter(|w| *w >= 36.0 && *w <= 200.0).map(|w| w as f32).unwrap_or(52.0);
        let mut saved_column_widths = [0.0_f32; 6];
        {
            let get = |key: String| saved_offsets.get(&key).copied().filter(|w| *w > 0.0).map(|w| w as f32);
            if (0..6).any(|i| get(format!("__col6_width_{i}")).is_some()) {
                for i in 0..6 { saved_column_widths[i] = get(format!("__col6_width_{i}")).unwrap_or(0.0); }
            } else {
                // Old layout had a separate ARTIST column (index 1). Give its width to the title column.
                let old: Vec<f32> = (0..7).map(|i| get(format!("__column_width_{i}")).unwrap_or(0.0)).collect();
                if old[0] > 0.0 {
                    saved_column_widths = [old[0] + old[1], old[2], old[3], old[4], old[5], old[6]];
                }
            }
        }
        let _ = tx.send(AudioCommand::Volume(settings.volume));
        // Play through the output device picked last time (when it is still there).
        if !settings.output_device.is_empty() && !(settings.sonar_enabled && sonar::installed()) {
            let _ = tx.send(AudioCommand::SetDevice(settings.output_device.clone()));
        }
        let (lyrics_tx, lyrics_rx) = mpsc::channel();
        let tray_events = tray::TrayEvents::new(egui_ctx.clone());
        let media = media::Media::new(root_hwnd, egui_ctx.clone());
        let yt = youtube::YtState::new(egui_ctx.clone());
        let (thumb_tx, thumb_rx) = mpsc::channel::<u32>();
        let thumbbar = {
            let c = egui_ctx.clone();
            let tx = std::sync::Mutex::new(thumb_tx);
            winsys::ThumbBar::new(root_hwnd, Box::new(move |id| {
                if id != 0 { if let Ok(t) = tx.lock() { let _ = t.send(id); } }
                c.request_repaint();
            }))
        };
        tray::set_root(root_hwnd);
        let mut hotkeys = hotkey::Hotkeys::new(egui_ctx.clone());
        let hotkey_failed = !hotkeys.apply(settings.island_hotkey);
        Self {
            library: Library::load(), tx, events, selected_paths: HashSet::new(), last_clicked: None, current: None,
            playing: false, search: String::new(), last_search: String::new(), volume: settings.volume, shuffle: settings.shuffle, repeat: settings.repeat, repeat_all: settings.repeat_all && !settings.repeat, last_played: settings::Resume::load().map(|r| PathBuf::from(r.path)),
            status: "Ready".into(), position: 0.0, duration: 0.0, active_playlist: None,
            playlist_name: String::new(), cover_cache: HashMap::new(), cover_seen: HashMap::new(), covers_trimmed: Instant::now(), last_frame_at: None,
            column_widths: saved_column_widths, column_drag_origin: [0.0; 6], column_drag_start_x: [0.0; 6], rename_playlist: false, sort_column: 0, sort_ascending: true, show_queue: settings.show_queue, pl_order_at: settings.pl_order_at, pl_drag: None,
            show_lyrics: false, lyrics_state: lyrics::State::Idle, lyrics_for: None, lyrics_tx, lyrics_rx, lyrics_offset: 0.0, lyrics_font: settings.lyrics_font, last_lyric_idx: None, lyric_scroll: 0.0, lyric_manual_until: Instant::now(), lyric_from: 0.0, lyric_to: 0.0, lyric_glide_at: Instant::now(),
            queue: Vec::new(), shuffle_q: Vec::new(), context: Vec::new(), history: Vec::new(), played: HashSet::new(),
            rng: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(88172645463325252) | 1,
            saved: settings.clone(), sidebar_width: settings.sidebar_width, lyrics_offsets: saved_offsets, lyrics_key: String::new(),
            bad_covers: HashSet::new(), rename_focus: false, prev_volume: 0.75, sidebar_epoch: 0, liked_view: false, dl_view: false, dl_bytes: 0, dl_bytes_n: usize::MAX,
            servers: server::load_servers(), sync_tx, sync_rx, syncing: HashSet::new(), sync_msgs: HashMap::new(),
            remote_gen: Arc::new(AtomicU64::new(0)), event_tx, show_servers: false, form: server::Form::default(),
            this_device, _instance_lock: instance_lock, remote_tx: None, remote_rx, remote_ev_tx, remote_server: None,
            devices: Vec::new(), remote_target: None, remote_missing: 0, remote_hold: None, remote_cache: None,
            remote_seek_pending: None, remote_volume: 0.75, remote_info: String::new(),
            show_devices: false, devices_btn: egui::Rect::NOTHING, devices_rect: egui::Rect::NOTHING, follow_block: None, handoff_until: None, fav_recent: HashMap::new(), initial_follow_done: false, remote_map: None,
            pl_op_tx, pl_rx, pl_hold_until: Instant::now(), last_pl_refresh: Instant::now(),
            dl_tx, dl_rx, downloaded: server::list_downloads(), downloading: HashSet::new(), dl_ok: 0, dl_err: 0, dl_last_err: String::new(),
            table_full: 0.0, dl_w: saved_dl_w, dl_filter: 0, dl_drag: (0.0, 0.0), retag_tx, retag_rx, retag_started: false, shown_pos: 0.0, pos_seen: 0.0, pos_seen_at: Instant::now(), seek_dragging: false,
            skip_silence: settings.skip_silence, crossfade_on: settings.crossfade, crossfade_secs: settings.crossfade_secs,
            normalize: settings.normalize, target_lufs: settings.target_lufs, no_split: settings.no_split.clone(),
            analysis: analysis::load_cache(), analysis_tx, analysis_rx, analysis_dirty: false, analysis_saved: Instant::now(),
            preload: None, preload_tx, preload_rx, pending_mix: None, mix_done: false,
            show_settings: false, settings_tab: 0, show_lyrics_settings: false,
            browse: Browse::None, browse_cache: None, artist_images: server::load_artist_images(), artist_tx, artist_rx,
            artist_fetching: false, artist_init_done: false,
            lyrics_gear: egui::Rect::NOTHING, lyrics_settings_rect: egui::Rect::NOTHING,
            reported: None, report_pos: 0.0, last_report: Instant::now(), force_report: false, dl_count: (usize::MAX, 0, 0), peer_queues: HashMap::new(), device_seen: HashMap::new(), resume_pending: settings::Resume::load(), resume_saved: Instant::now(), search_all: true, qdrag: None, qsec_top: [0.0; 3], qmove: None,
            pending_seek: None, pending_pause: false, last_vol_sent: Instant::now(), toast: None,
            island_on: settings.island, island_over_fs: settings.island_over_fullscreen, flow_bg: settings.flow_bg, bg_image: settings.bg_image.clone(), banners: settings.banners.clone(),
            page: pages::Page::Home, page_key: String::new(), listen: None, stats_last: Instant::now(), plays_cache: None, plays_dirty_log: true,
            wrapped: pages::WrappedState::default(), health: pages::HealthState::default(),
            discord_on: settings.discord, discord_client: settings.discord_client.clone(), discord_imgbb: settings.discord_imgbb.clone(), discord_spotify: settings.discord_spotify, discord: discord::Discord::new(), phone_discord: false, dc_shared: (String::new(), String::new()),
            sonar_channel: if settings.sonar_channel.is_empty() { "aux".into() } else { settings.sonar_channel.clone() },
            sonar_enabled: settings.sonar_enabled, output_device: settings.output_device.clone(), sonar: pages::SonarUi::default(), flow: None, island: island::IslandState::default(), song_fx: Default::default(),
            close_to_tray: settings.close_to_tray, quitting: false, in_tray: false, tray_offscreen_check: Instant::now(), restore_frames: 0, root_hwnd,
            tray: None, tray_tried: false, tray_events, media, music_root: settings.music_root.clone(),
            yt, yt_view: false,
            edit: None, scan_pending: Vec::new(), resync_at: None, lib_sync_at: Some(Instant::now() + Duration::from_secs(8)), resync_round: 0, resync_edit: false, quiet_sync: HashSet::new(),
            plays: settings::load_plays(), plays_dirty: false, plays_saved: Instant::now(), view_idx: Vec::new(), view_sig: String::new(), view_at: Instant::now(), await_ready: false, table_view_key: String::new(), context_key: String::new(),
            content_rect: egui::Rect::NOTHING, lyrics_t: 0.0, fade_key: String::new(), page_shapes: Vec::new(), page_anim: None, sidebar_anim: None, focus_search: false, shown_tick: Instant::now(),
            thumbbar, thumb_rx,
            hotkeys, island_hotkey: settings.island_hotkey, hotkey_failed,
        }
    }

    fn play_index(&mut self, index: usize) {
        if self.remote_target.is_some() { self.play_index_remote(index); return; }
        let new_path = self.library.tracks.get(index).map(|t| t.path.clone());
        if let Some(prev) = self.current.and_then(|i| self.library.tracks.get(i)).map(|t| t.path.clone()) {
            if Some(&prev) != new_path.as_ref() && self.history.last() != Some(&prev) {
                self.history.push(prev);
                if self.history.len() > 300 { self.history.remove(0); }
            }
        }
        if let Some(p) = new_path {
            let e = self.plays.entry(p.to_string_lossy().to_string()).or_insert((0, 0));
            e.0 = e.0.saturating_add(1);
            e.1 = library::now_secs();
            self.plays_dirty = true;
            self.played.insert(p);
        }
        self.start_index(index);
    }

    fn start_index(&mut self, index: usize) {
        let (path, title, dur) = match self.library.tracks.get(index) {
            Some(t) => (t.path.clone(), t.title.clone(), t.duration_secs),
            None => return,
        };
        let gen = self.remote_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let key = path.to_string_lossy().to_string();
        self.last_played = Some(path.clone());
        // Until the new song reports Ready, any position or "finished" message still belongs to the old
        // one. Acting on those made the player skip through several songs in a row.
        self.await_ready = true;
        self.mix_done = false;
        self.preload = None;
        self.prefetch_lyrics(index);

        // A preloaded track is blended in by the audio engine while the current one fades out.
        if let Some(m) = self.pending_mix.take() {
            let _ = self.tx.send(AudioCommand::Crossfade { path: m.path, fade: m.fade, gain: m.gain });
            self.current = Some(index);
            self.playing = true;
            self.position = 0.0;
            self.duration = dur;
            self.status = format!("Playing \u{b7} {}", title);
            return;
        }

        let do_analysis = (self.normalize || self.skip_silence || self.crossfade_on) && !self.analysis.contains_key(&key);
        let _ = self.tx.send(AudioCommand::NextGain(self.gain_for(&key)));
        // Restoring the last song at start-up (or similar): load it paused so nothing is heard.
        let _ = self.tx.send(AudioCommand::StartPaused(self.pending_pause));
        let ok = if server::is_remote(&path) {
            match server::find(&self.servers, &path).cloned() {
                Some(srv) => {
                    let _ = self.tx.send(AudioCommand::Stop);
                    let (tx, ev, g) = (self.tx.clone(), self.event_tx.clone(), self.remote_gen.clone());
                    let atx = self.analysis_tx.clone();
                    let akey = key.clone();
                    std::thread::spawn(move || match server::fetch_file(&srv, &path) {
                        Ok(f) => {
                            if g.load(Ordering::SeqCst) == gen {
                                let _ = tx.send(AudioCommand::Play(f.clone()));
                                if do_analysis {
                                    if let Some(a) = analysis::analyze(&f) { let _ = atx.send((akey, a)); }
                                }
                            }
                        }
                        Err(e) => { if g.load(Ordering::SeqCst) == gen { let _ = ev.send(AudioEvent::Error(e)); } }
                    });
                    true
                }
                None => { self.status = "Server for this track was removed".into(); false }
            }
        } else {
            if do_analysis {
                let atx = self.analysis_tx.clone();
                let (p2, k2) = (path.clone(), key.clone());
                std::thread::spawn(move || {
                    if let Some(a) = analysis::analyze(&p2) { let _ = atx.send((k2, a)); }
                });
            }
            self.tx.send(AudioCommand::Play(path)).is_ok()
        };
        if ok {
            self.current = Some(index);
            self.playing = !self.pending_pause;
            self.position = 0.0;
            self.duration = dur;
            self.status = format!("Playing \u{b7} {}", title);
        } else {
            self.await_ready = false;
        }
    }

    fn added_at(&self, t: &Track, liked_only: bool) -> i64 {
        let ctx_time = match self.active_playlist.and_then(|p| self.library.playlists.get(p)) {
            Some(pl) => pl.added.get(&t.path).copied(),
            None if liked_only => self.library.liked.get(&t.path).copied(),
            None => None,
        };
        ctx_time.filter(|a| *a > 0).unwrap_or(t.added)
    }

    fn start_sync(&mut self, s: server::Server) {
        if !self.syncing.insert(s.id.clone()) { return; }
        self.status = format!("Syncing {}...", s.name);
        self.sync_msgs.remove(&s.id);
        self.toast(format!("Syncing {}...", s.name));
        server::spawn_sync(s, self.sync_tx.clone());
    }

    // Re-reads the tags of local files in the background so edits made outside the app show up.
    fn poll_retag(&mut self) {
        if !self.retag_started && !self.library.tracks.is_empty() {
            self.retag_started = true;
            let paths: Vec<PathBuf> = self.library.tracks.iter().filter(|t| !server::is_remote(&t.path)).map(|t| t.path.clone()).collect();
            if !paths.is_empty() {
                let tx = self.retag_tx.clone();
                std::thread::spawn(move || { let _ = tx.send(library::reread(paths)); });
            }
        }
        while let Ok(fresh) = self.retag_rx.try_recv() {
            let mut idx: HashMap<PathBuf, usize> = HashMap::new();
            for (i, t) in self.library.tracks.iter().enumerate() { idx.insert(t.path.clone(), i); }
            let mut changed = false;
            for n in fresh {
                let Some(i) = idx.get(&n.path).copied() else { continue };
                let t = &mut self.library.tracks[i];
                if t.title != n.title || t.artist != n.artist || t.album != n.album || t.album_artist != n.album_artist || t.year != n.year || t.release != n.release {
                    t.title = n.title; t.artist = n.artist; t.album = n.album; t.album_artist = n.album_artist; t.year = n.year; t.release = n.release;
                    changed = true;
                }
                if n.duration_secs > 0.0 { t.duration_secs = n.duration_secs; }
                if n.cover_path.is_some() { t.cover_path = n.cover_path; }
            }
            if changed {
                self.library.save();
                self.browse_cache = None;
                self.remote_cache = None;
            }
        }
    }

    fn poll_sync(&mut self) {
        while let Ok(server::SyncMsg::Done(s, res)) = self.sync_rx.try_recv() {
            self.syncing.remove(&s.id);
            let quiet = self.quiet_sync.remove(&s.id);
            match res {
                Ok(tracks) => {
                    let cur = self.current.and_then(|i| self.library.tracks.get(i)).map(|t| t.path.clone());
                    let n = self.library.replace_remote(&server::prefix(&s.id), tracks);
                    // Songs that are now on the server replace their local copy, so nothing is listed twice.
                    let moved = if s.kind == server::Kind::Jellyfin { self.merge_server_copies(&s.id) } else { HashMap::new() };
                    let cur = cur.map(|p| moved.get(&p).cloned().unwrap_or(p));
                    self.current = cur.and_then(|p| self.index_of(&p));
                    self.last_clicked = None;
                    self.library.save();
                    self.retag_started = false;
                    self.remote_map = None;
                    self.remote_cache = None;
                    self.browse_cache = None;
                    if s.kind == server::Kind::Jellyfin {
                        self.artist_init_done = false;
                        self.pl_hold_until = Instant::now();
                        self.push_pl(server::PlaylistOp::Refresh);
                    }
                    // The library changed: the health check runs again (not while its page is open, so
                    // ticked choices are not lost).
                    if self.page != pages::Page::Health && self.health.del_rx.is_none() { self.health.scan = None; }
                    self.status = format!("Synced {n} track(s) from {}", s.name);
                    self.sync_msgs.insert(s.id.clone(), (format!("Synced {n} track(s)"), false));
                    if !quiet { self.toast(format!("Synced {n} track(s) from {}", s.name)); }
                    else if !moved.is_empty() { self.toast(format!("{} new song(s) now on {}", moved.len(), s.name)); }
                    let jf = s.kind == server::Kind::Jellyfin;
                    if let Some(x) = self.servers.iter_mut().find(|x| x.id == s.id) { *x = s; }
                    server::save_servers(&self.servers);
                    if jf { self.after_server_sync(); }
                }
                Err(e) => {
                    let mut msg = e.clone();
                    if s.kind == server::Kind::Subsonic && (e.contains("Not a Subsonic") || e.contains("404")) {
                        msg.push_str(" - this does not look like a Navidrome/Subsonic server. If it is Jellyfin, remove it and add it again with the Jellyfin option selected.");
                    } else if s.kind == server::Kind::Jellyfin && e.contains("401") {
                        msg.push_str(" - Jellyfin rejected the username or password.");
                    } else if e.contains("Connection") || e.contains("dns error") || e.contains("timed out") {
                        msg.push_str(" - check the URL and port (Jellyfin is usually http://HOST:8096).");
                    }
                    self.status = format!("Sync failed ({}): {msg}", s.name);
                    self.sync_msgs.insert(s.id.clone(), (format!("Sync failed: {msg}"), true));
                    if !quiet { self.toast(format!("Sync failed ({}). See Music servers for details.", s.name)); }
                }
            }
        }
    }

    // Re-reads the Jellyfin song list quietly when it is due (see lib_sync_at).
    fn lib_sync_tick(&mut self) {
        let Some(at) = self.lib_sync_at else { return };
        if Instant::now() < at { return; }
        let Some(s) = self.servers.iter().find(|s| s.kind == server::Kind::Jellyfin).cloned() else { self.lib_sync_at = None; return };
        if self.syncing.contains(&s.id) { self.lib_sync_at = Some(Instant::now() + Duration::from_secs(10)); return; }
        self.lib_sync_at = None;
        self.quiet_sync.insert(s.id.clone());
        self.syncing.insert(s.id.clone());
        server::spawn_sync(s, self.sync_tx.clone());
    }

    fn remove_server(&mut self, id: &str) {
        let cur = self.current.and_then(|i| self.library.tracks.get(i)).map(|t| t.path.clone());
        self.library.remove_remote(&server::prefix(id));
        self.current = cur.and_then(|p| self.index_of(&p));
        self.last_clicked = None;
        self.servers.retain(|s| s.id != id);
        self.sync_msgs.remove(id);
        self.remote_map = None;
        self.remote_cache = None;
        self.library.save();
        server::save_servers(&self.servers);
        self.status = "Server removed".into();
    }

    fn servers_window(&mut self, ctx: &egui::Context) {
        if !self.show_servers { return; }
        let mut open = true;
        let (mut do_sync, mut do_remove, mut do_add): (Option<String>, Option<String>, bool) = (None, None, false);
        egui::Window::new("Music servers").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            ui.set_min_width(380.0);
            for s in &self.servers {
                ui.horizontal(|ui| {
                    let kind = if s.kind == server::Kind::Jellyfin { "Jellyfin" } else { "Navidrome/Subsonic" };
                    ui.label(egui::RichText::new(format!("{} ({})", s.name, kind)).strong().family(bold_family()));
                    if ui.button("Remove").clicked() { do_remove = Some(s.id.clone()); }
                    let busy = self.syncing.contains(&s.id);
                    if ui.add_enabled(!busy, egui::Button::new(if busy { "Syncing..." } else { "Sync" })).clicked() { do_sync = Some(s.id.clone()); }
                });
                ui.label(egui::RichText::new(&s.url).size(11.0).color(crate::theme::muted()));
                if let Some((msg, is_err)) = self.sync_msgs.get(&s.id) {
                    let color = if *is_err { egui::Color32::from_rgb(255, 120, 120) } else { crate::theme::muted() };
                    ui.scope(|ui| {
                        ui.set_max_width(420.0);
                        ui.label(egui::RichText::new(msg).size(12.0).color(color));
                    });
                }
                ui.add_space(4.0);
            }
            ui.separator();
            ui.label("Add a server");
            ui.horizontal(|ui| {
                ui.radio_value(&mut self.form.jellyfin, false, "Navidrome / Subsonic");
                ui.radio_value(&mut self.form.jellyfin, true, "Jellyfin");
            });
            egui::Grid::new("server_form").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                ui.label("Name"); ui.text_edit_singleline(&mut self.form.name); ui.end_row();
                ui.label("URL"); ui.add(egui::TextEdit::singleline(&mut self.form.url).hint_text("http://192.168.1.10:4533")); ui.end_row();
                ui.label("Username"); ui.text_edit_singleline(&mut self.form.user); ui.end_row();
                ui.label("Password"); ui.add(egui::TextEdit::singleline(&mut self.form.pass).password(true)); ui.end_row();
            });
            if ui.button("Add and sync").clicked() { do_add = true; }
        });
        if !open { self.show_servers = false; }
        if do_add {
            if let Some(s) = self.form.build() {
                self.servers.push(s.clone());
                server::save_servers(&self.servers);
                self.form = server::Form::default();
                self.start_sync(s);
            } else { self.toast("Enter a URL and a username first"); }
        }
        if let Some(id) = do_sync { if let Some(s) = self.servers.iter().find(|s| s.id == id).cloned() { self.start_sync(s); } }
        if let Some(id) = do_remove { self.remove_server(&id); }
    }

    fn play_random(&mut self) {
        let candidates: Vec<usize> = if let Some(p) = self.active_playlist {
            self.library.playlists.get(p).map(|pl| pl.tracks.iter().filter_map(|path| self.library.tracks.iter().position(|t| &t.path == path)).collect()).unwrap_or_default()
        } else { (0..self.library.tracks.len()).collect() };
        if candidates.is_empty() { self.status = "No tracks to play".into(); return; }
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos() as usize).unwrap_or(0);
        self.play_index(candidates[seed % candidates.len()]);
    }

    fn index_of(&self, path: &std::path::Path) -> Option<usize> {
        self.library.tracks.iter().position(|t| t.path == path)
    }

    // Builds the upcoming shuffled order from the current play context, skipping tracks already played.
    fn refill_shuffle(&mut self) {
        if self.context.is_empty() { self.context = self.library.tracks.iter().map(|t| t.path.clone()).collect(); }
        let cur = self.current.and_then(|i| self.library.tracks.get(i)).map(|t| t.path.clone());
        let have: HashSet<PathBuf> = self.library.tracks.iter().map(|t| t.path.clone()).collect();
        let mut pool: Vec<PathBuf> = self.context.iter().filter(|p| have.contains(*p) && !self.played.contains(*p) && Some(*p) != cur.as_ref()).cloned().collect();
        if pool.is_empty() {
            self.played.clear();
            if let Some(c) = &cur { self.played.insert(c.clone()); }
            pool = self.context.iter().filter(|p| have.contains(*p) && Some(*p) != cur.as_ref()).cloned().collect();
        }
        // Weighted random order over the whole list: every song still comes up once per round, but songs
        // played recently or very often tend to come later. Fresh randomness every time.
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
        self.rng ^= nanos.rotate_left(17) | 1;
        let now = library::now_secs();
        let mut keyed: Vec<(f64, PathBuf)> = Vec::with_capacity(pool.len());
        for p in pool {
            let (count, last) = self.plays.get(&p.to_string_lossy().to_string()).copied().unwrap_or((0, 0));
            let hours = if last > 0 { ((now - last).max(0) as f64) / 3600.0 } else { 1.0e6 };
            let recency = (hours / (hours + 12.0)).clamp(0.08, 1.0);
            let often = 1.0 / (1.0 + (count as f64).ln_1p() * 0.35);
            let w = (recency * often).max(0.02);
            let u = self.rand_unit().max(1e-12);
            keyed.push((u.powf(1.0 / w), p));
        }
        keyed.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        self.shuffle_q = keyed.into_iter().map(|(_, p)| p).collect();
    }

    fn rand_unit(&mut self) -> f64 {
        let mut x = self.rng;
        x ^= x << 13; x ^= x >> 7; x ^= x << 17;
        self.rng = x;
        (x >> 11) as f64 / (1u64 << 53) as f64
    }

    fn next_target(&mut self, wrap: bool) -> Option<usize> {
        while !self.queue.is_empty() {
            let p = self.queue.remove(0);
            if let Some(i) = self.index_of(&p) { return Some(i); }
        }
        if self.context.is_empty() { self.context = self.library.tracks.iter().map(|t| t.path.clone()).collect(); }
        if self.context.is_empty() { return None; }
        let cur = self.current.and_then(|i| self.library.tracks.get(i)).map(|t| t.path.clone());
        if self.shuffle {
            if let Some(c) = &cur { self.played.insert(c.clone()); }
            loop {
                if self.shuffle_q.is_empty() {
                    // Every song of the list has played once: without "repeat list" the list ends here
                    // (the Next button still carries on with a fresh shuffle).
                    if !wrap {
                        let left = self.context.iter().any(|p| !self.played.contains(p) && Some(p) != cur.as_ref());
                        if !left { return None; }
                    }
                    self.refill_shuffle();
                }
                if self.shuffle_q.is_empty() { return None; }
                let p = self.shuffle_q.remove(0);
                if let Some(i) = self.index_of(&p) { return Some(i); }
            }
        }
        let pos = cur.as_ref().and_then(|c| self.context.iter().position(|p| p == c));
        let next_pos = match pos {
            Some(p) if p + 1 < self.context.len() => p + 1,
            Some(_) => { if wrap { 0 } else { return None; } }
            None => 0,
        };
        let path = self.context[next_pos].clone();
        self.index_of(&path)
    }

    fn next_track(&mut self) {
        if self.remote_target.is_some() { self.remote_ctl(remote::Action::Next); return; }
        if let Some(i) = self.next_target(true) { self.play_nav(i); }
    }

    fn play_nav(&mut self, i: usize) { self.play_index(i); }

    fn previous_track(&mut self) {
        if self.remote_target.is_some() { self.remote_ctl(remote::Action::Prev); return; }
        if self.position > 3.0 || self.history.is_empty() {
            let _ = self.tx.send(AudioCommand::Seek(Duration::ZERO));
            self.position = 0.0;
            return;
        }
        let cur = self.current.and_then(|i| self.library.tracks.get(i)).map(|t| t.path.clone());
        while let Some(p) = self.history.pop() {
            if let Some(i) = self.index_of(&p) {
                // The song being left goes back to the top of the queue, so Next returns to it (and the
                // queue panel shows it as next up). It stays there like any queued song.
                if let Some(c) = cur { if self.queue.first() != Some(&c) { self.queue.insert(0, c); } }
                self.start_index(i);
                return;
            }
        }
    }

    fn target_list(&self, targets: &HashSet<PathBuf>) -> Vec<PathBuf> {
        self.library.tracks.iter().filter(|t| targets.contains(&t.path)).map(|t| t.path.clone()).collect()
    }

    fn queue_next(&mut self, targets: &HashSet<PathBuf>) {
        if self.remote_target.is_some() { self.remote_queue(targets, "PlayNext"); return; }
        let list = self.target_list(targets);
        self.status = format!("Playing {} track(s) next", list.len());
        for (k, p) in list.into_iter().enumerate() { self.queue.insert(k, p); }
    }

    fn queue_add(&mut self, targets: &HashSet<PathBuf>) {
        if self.remote_target.is_some() { self.remote_queue(targets, "PlayLast"); return; }
        let list = self.target_list(targets);
        self.status = format!("Added {} track(s) to queue", list.len());
        self.queue.extend(list);
    }

    // True when the list on screen is the one that is playing, so its big button shows "pause" while
    // every other playlist shows "play" and starts itself with one click.
    // Looks up the lyrics of the song that starts and of the one after it in the background, so they
    // show at once when the lyrics are opened. Songs that already have saved lyrics cost nothing.
    fn prefetch_lyrics(&self, index: usize) {
        let mut want: Vec<usize> = vec![index];
        let next_path = self.queue.first().cloned()
            .or_else(|| if self.shuffle { self.shuffle_q.first().cloned() } else {
                let cur = self.library.tracks.get(index).map(|t| &t.path);
                cur.and_then(|c| self.context.iter().position(|p| p == c)).and_then(|i| self.context.get(i + 1).cloned())
            });
        if let Some(i) = next_path.and_then(|p| self.index_of(&p)) { want.push(i); }
        for i in want {
            if let Some(t) = self.library.tracks.get(i) { lyrics::prefetch(t.title.clone(), t.artist.clone(), t.duration_secs); }
        }
    }

    // Ctrl+F focuses the search box; Esc in it clears the search and leaves the box.
    fn search_focus_keys(&mut self, r: &egui::Response) {
        if self.focus_search { r.request_focus(); self.focus_search = false; }
        if r.has_focus() && r.ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.search.clear();
            r.surrender_focus();
        }
    }

    // Opens an album or artist page (from the player bar, for example).
    fn open_browse(&mut self, b: Browse) {
        self.active_playlist = None;
        self.liked_view = false;
        self.dl_view = false;
        self.yt_view = false;
        self.show_lyrics = false;
        self.search.clear();
        self.browse = b;
    }

    // The album page a track belongs to (albums are grouped by folder, so the tag may differ).
    fn album_key_of(&mut self, path: &std::path::Path) -> Option<String> {
        self.ensure_browse_cache(false);
        self.browse_cache.as_ref()?.albums.iter().find(|a| a.tracks.iter().any(|p| p == path)).map(|a| a.key.clone())
    }

    // Moves what this frame painted for the page (shapes from `start` on) and draws the old page
    // on its way out. When nothing is animating, keeps a copy of the page for the next switch.
    fn page_slide(&mut self, ctx: &egui::Context, layer: egui::LayerId, area: egui::Rect, start: usize, lyrics: f32) {
        const OUT: f32 = PAGE_OUT;
        const IN_AT: f32 = PAGE_IN_AT;
        const IN: f32 = PAGE_IN;
        let end = ctx.graphics_mut(|g| g.entry(layer).next_idx()).0;
        let t = match &self.page_anim { Some((_, at)) => at.elapsed().as_secs_f32(), None => f32::MAX };
        if t >= IN_AT + IN || lyrics > 0.001 {
            self.page_anim = None;
            if lyrics <= 0.001 {
                self.page_shapes = ctx.graphics_mut(|g| g.entry(layer).all_entries().skip(start).take(end.saturating_sub(start)).cloned().collect());
            }
            return;
        }
        ctx.request_repaint();
        let fade = |cs: &mut egui::epaint::ClippedShape, dy: f32, a: f32| {
            if a <= 0.01 { cs.shape = egui::Shape::Noop; return; }
            cs.shape.translate(egui::vec2(0.0, dy));
            cs.clip_rect = cs.clip_rect.translate(egui::vec2(0.0, dy)).intersect(area);
            if a < 1.0 {
                egui::epaint::shape_transform::adjust_colors(&mut cs.shape, move |c| {
                    if *c != egui::Color32::PLACEHOLDER { *c = c.gamma_multiply(a); }
                });
            }
        };
        // New page: comes up from a little below while fading in.
        let k = ((t - IN_AT) / IN).clamp(0.0, 1.0);
        let e = 1.0 - (1.0 - k).powi(3);
        let (dy, a) = ((1.0 - e) * area.height() * 0.6, e);
        ctx.graphics_mut(|g| {
            let l = g.entry(layer);
            for i in start..end { l.mutate_shape(egui::layers::ShapeIdx(i), |cs| fade(cs, dy, a)); }
        });
        // Keep the new page as it looks right now, so switching again before it has finished coming up
        // drops it from where it is (before, nothing was kept and only the next page's slide-in showed).
        if t >= IN_AT {
            self.page_shapes = ctx.graphics_mut(|g| g.entry(layer).all_entries().skip(start).take(end.saturating_sub(start)).cloned().collect());
        }
        // Old page: drops down out of view while fading out.
        if t < OUT {
            let k = t / OUT;
            let (dy, a) = (k * k * area.height(), 1.0 - k);
            let old: Vec<egui::epaint::ClippedShape> = self.page_anim.as_ref().map(|(o, _)| o.iter().cloned().map(|mut cs| { fade(&mut cs, dy, a); cs }).collect()).unwrap_or_default();
            ctx.graphics_mut(|g| {
                let l = g.entry(layer);
                for cs in old { l.add(cs.clip_rect, cs.shape); }
            });
        }
    }

    // Identifies the list on screen (playlist, album, artist, liked, downloaded or all tracks).
    fn current_view_key(&self) -> String {
        format!("{:?}|{}|{}|{}", self.active_playlist, match &self.browse {
            Browse::None => "-".to_string(), Browse::Albums => "albums".to_string(), Browse::Artists => "artists".to_string(),
            Browse::Album(k) => format!("album:{k}"), Browse::Artist(k) => format!("artist:{k}"),
        }, self.liked_view, self.dl_view)
    }

    // Shuffle as shown: the other device's setting while playing there.
    fn shuffle_active(&self) -> bool {
        match self.remote_dev() { Some(d) if self.remote_target.is_some() => d.shuffle, _ => self.shuffle }
    }

    // The big play button shows pause only for the list that is actually playing.
    fn view_is_playing(&self, visible: &[usize]) -> bool {
        if !self.playing { return false; }
        let Some(cur) = self.current else { return false };
        if !self.context_key.is_empty() { return self.context_key == self.current_view_key(); }
        if self.remote_target.is_some() { return false; }
        let _ = cur;
        if self.context.len() != visible.len() { return false; }
        let ctx: HashSet<&PathBuf> = self.context.iter().collect();
        visible.iter().all(|i| self.library.tracks.get(*i).map_or(false, |t| ctx.contains(&t.path)))
    }

    // A paused song (for example the one restored at start-up) that belongs to this list: the big play
    // button carries on with it instead of starting the list again. After a restart Wulfify does not know
    // which list the song came from, so any list that contains it counts.
    fn view_holds_paused(&self, visible: &[usize]) -> bool {
        if self.playing || self.remote_target.is_some() { return false; }
        let Some(cur) = self.current else { return false };
        if !self.context_key.is_empty() && self.context_key != self.current_view_key() { return false; }
        visible.contains(&cur)
    }

    // Resumes the paused song, with this list (as sorted on screen) as what plays next.
    fn resume_in_view(&mut self, visible: &[usize]) {
        // Paused from this same list: carry on with the same queue and shuffle order (it used to be
        // shuffled again every time play was pressed).
        if !self.context_key.is_empty() && self.context_key == self.current_view_key() && self.context.len() == visible.len() {
            self.toggle_play();
            return;
        }
        self.context = visible.iter().filter_map(|i| self.library.tracks.get(*i)).map(|t| t.path.clone()).collect();
        self.context_key = self.current_view_key();
        self.shuffle_q.clear();
        self.played.clear();
        if let Some(c) = self.current.and_then(|i| self.library.tracks.get(i)).map(|t| t.path.clone()) { self.played.insert(c); }
        self.toggle_play();
    }

    fn play_view(&mut self, visible: &[usize]) {
        if visible.is_empty() { self.status = "No tracks to play".into(); return; }
        self.shuffle_q.clear(); self.context = visible.iter().map(|i| self.library.tracks[*i].path.clone()).collect();
        self.context_key = self.current_view_key();
        self.played.clear();
        // Shuffle off: from the top of the list as it is sorted on screen. Shuffle on: the first song of a
        // fresh weighted shuffle of the whole list.
        let i = if self.shuffle_active() {
            self.refill_shuffle();
            let first = if self.shuffle_q.is_empty() { None } else { Some(self.shuffle_q.remove(0)) };
            first.and_then(|p| self.index_of(&p)).unwrap_or(visible[0])
        } else { visible[0] };
        self.play_index(i);
    }

    fn unique_playlist_name(&self) -> String {
        let mut n = 1;
        loop {
            let name = format!("New playlist {n}");
            if !self.library.playlists.iter().any(|p| p.name.eq_ignore_ascii_case(&name)) { return name; }
            n += 1;
        }
    }

    fn new_playlist_with(&mut self, targets: &HashSet<PathBuf>) {
        let name = self.unique_playlist_name();
        if self.library.create_playlist(name) {
            let pi = self.library.playlists.len() - 1;
            // Naming first: the playlist is created on Jellyfin once it has its name.
            self.active_playlist = Some(pi);
            self.rename_playlist = true;
            self.rename_focus = true;
            if !targets.is_empty() { self.add_paths_to_playlist(pi, targets); }
            self.library.save();
        }
    }

    // 128 px cover for small places (queue rows): far less memory than the 300 px one.
    fn cover_tex_small(&mut self, ctx: &egui::Context, path: &std::path::Path) -> Option<egui::TextureId> {
        let key = format!("{}#s", path.to_string_lossy());
        if !self.cover_cache.contains_key(&key) {
            if self.bad_covers.contains(&key) { return None; }
            let loaded = std::fs::read(path).ok().and_then(|b| image::load_from_memory(&b).ok());
            match loaded {
                Some(img) => {
                    let rgba = img.thumbnail(128, 128).to_rgba8();
                    let dims = [rgba.width() as usize, rgba.height() as usize];
                    let ci = egui::ColorImage::from_rgba_unmultiplied(dims, rgba.as_raw());
                    self.cover_cache.insert(key.clone(), ctx.load_texture(key.clone(), ci, egui::TextureOptions::LINEAR));
                }
                None => { self.bad_covers.insert(key); return None; }
            }
        }
        self.cover_seen.insert(key.clone(), Instant::now());
        self.cover_cache.get(&key).map(|t| t.id())
    }

    // Lets go of covers that have not been drawn for two minutes (checked every 15 s). Scrolling through
    // hundreds of albums or songs used to keep every cover in memory until Wulfify closed.
    fn trim_covers(&mut self) {
        if self.covers_trimmed.elapsed() < Duration::from_secs(15) { return; }
        self.covers_trimmed = Instant::now();
        let old = Duration::from_secs(120);
        let stale: Vec<String> = self.cover_cache.keys()
            .filter(|k| k.as_str() != "__wulfify_placeholder" && self.cover_seen.get(*k).map_or(true, |t| t.elapsed() > old))
            .cloned().collect();
        for k in stale { self.cover_cache.remove(&k); self.cover_seen.remove(&k); }
    }

    // Forgets both cached sizes of a cover (after it was changed).
    pub(crate) fn forget_cover_tex(&mut self, key: &str) {
        self.cover_cache.remove(key);
        self.cover_cache.remove(&format!("{key}#s"));
    }

    fn cover_tex(&mut self, ctx: &egui::Context, path: &std::path::Path) -> Option<egui::TextureId> {
        let key = path.to_string_lossy().to_string();
        if !self.cover_cache.contains_key(&key) {
            if self.bad_covers.contains(&key) { return None; }
            let loaded = std::fs::read(path).ok().and_then(|b| image::load_from_memory(&b).ok());
            match loaded {
                Some(img) => {
                    let rgba = img.thumbnail(300, 300).to_rgba8();
                    let dims = [rgba.width() as usize, rgba.height() as usize];
                    let ci = egui::ColorImage::from_rgba_unmultiplied(dims, rgba.as_raw());
                    self.cover_cache.insert(key.clone(), ctx.load_texture(key.clone(), ci, egui::TextureOptions::LINEAR));
                }
                None => { self.bad_covers.insert(key); return None; }
            }
        }
        self.cover_seen.insert(key.clone(), Instant::now());
        self.cover_cache.get(&key).map(|t| t.id())
    }

    fn paint_playlist_art(&mut self, ctx: &egui::Context, painter: &egui::Painter, rect: egui::Rect, icon: &[PathBuf]) {
        painter.rect_filled(rect, 4.0, crate::theme::controls_dark());
        if icon.is_empty() { paint_icon(painter, rect.center(), "playlist", crate::theme::dimmed()); return; }
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        if icon.len() == 1 {
            if let Some(id) = self.cover_tex(ctx, &icon[0]) { painter.image(id, rect, uv, egui::Color32::WHITE); }
            return;
        }
        let h = rect.size() / 2.0;
        for k in 0..4 {
            let cell = egui::Rect::from_min_size(rect.min + egui::vec2((k % 2) as f32 * h.x, (k / 2) as f32 * h.y), h);
            if let Some(id) = self.cover_tex(ctx, &icon[k % icon.len()]) { painter.image(id, cell, uv, egui::Color32::WHITE); }
        }
    }

    // Draws one queue row's contents (art, title, artist, drag handle on the right) into `rect`.
    fn queue_row_paint(&mut self, ctx: &egui::Context, p: &egui::Painter, rect: egui::Rect, tr: &Track, bg: Option<egui::Color32>, grip: Option<egui::Color32>, right_pad: f32) {
        if let Some(c) = bg { p.rect_filled(rect, 8.0, c); }
        let art = egui::Rect::from_min_size(rect.min + egui::vec2(6.0, 7.0), egui::vec2(40.0, 40.0));
        match tr.cover_path.as_ref().and_then(|c| self.cover_tex_small(ctx, c)) {
            Some(tid) => { p.image(tid, art, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE); }
            None => {
                p.rect_filled(art, 4.0, crate::theme::controls());
                paint_icon(p, art.center(), "music", crate::theme::dimmed());
            }
        }
        let clip = egui::Rect::from_min_max(egui::pos2(art.right() + 10.0, rect.top()), egui::pos2(rect.right() - right_pad, rect.bottom()));
        let tp = p.with_clip_rect(clip.intersect(p.clip_rect()));
        tp.text(egui::pos2(clip.left(), rect.center().y - 8.0), egui::Align2::LEFT_CENTER, &tr.title, egui::FontId::proportional(14.5), crate::theme::text());
        tp.text(egui::pos2(clip.left(), rect.center().y + 9.0), egui::Align2::LEFT_CENTER, &tr.artist, egui::FontId::proportional(12.5), crate::theme::muted());
        if let Some(gc) = grip {
            for k in -1..=1 {
                let y = rect.center().y + k as f32 * 5.0;
                p.line_segment([egui::pos2(rect.right() - 54.0, y), egui::pos2(rect.right() - 42.0, y)], egui::Stroke::new(2.0_f32, gc));
            }
        }
    }

    // One row of the queue. Drag it by the handle on the right: the row follows the mouse and the other
    // rows slide out of the way; it lands where you let go.
    fn queue_row(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, tr: &Track, removable: bool, id: usize, section: u8, n: usize) -> (bool, bool) {
        let can_drag = self.remote_target.is_none();
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), QROW_H), egui::Sense::click());
        let pitch = QROW_H + ui.spacing().item_spacing.y;
        if n == 0 { self.qsec_top[section as usize] = rect.top(); }
        // Drag handle, with the remove (X) button to its right.
        let grip = egui::Rect::from_min_size(egui::pos2(rect.right() - 64.0, rect.top() + 7.0), egui::vec2(32.0, 40.0));
        let gresp = if can_drag { Some(ui.interact(grip, ui.id().with(("qgrip", section, id)), egui::Sense::drag())) } else { None };
        if let Some(g) = gresp.as_ref() {
            if g.drag_started() {
                let grab = g.interact_pointer_pos().map_or(QROW_H / 2.0, |pp| pp.y - rect.top());
                self.qdrag = Some(QDrag { section, from: n, target: n, grab_dy: grab });
            }
            if g.dragged() { ctx.set_cursor_icon(egui::CursorIcon::Grabbing); }
            else if g.hovered() { ctx.set_cursor_icon(egui::CursorIcon::Grab); }
        }
        // While a row of this list is dragged, the rows between its old and new place slide by one row.
        let mut off = 0.0;
        let mut lifted = false;
        if let Some(d) = self.qdrag {
            if d.section == section {
                if n == d.from { lifted = true; }
                else if d.from < d.target && n > d.from && n <= d.target { off = -pitch; }
                else if d.from > d.target && n >= d.target && n < d.from { off = pitch; }
            }
        }
        let off = ctx.animate_value_with_time(ui.id().with(("qoff", section, id)), off, 0.12);
        let draw = rect.translate(egui::vec2(0.0, off));
        let hovered = resp.hovered() && self.qdrag.is_none();
        let right_pad = 70.0;
        let _ = removable;
        let grip_col = if can_drag { Some(if gresp.as_ref().map_or(false, |g| g.hovered()) { crate::theme::text() } else { crate::theme::dimmed() }) } else { None };
        if lifted {
            // Leave the gap empty and draw the row under the mouse, above everything else.
            if let Some(pp) = ctx.input(|i| i.pointer.hover_pos()) {
                let y = pp.y - self.qdrag.map_or(QROW_H / 2.0, |d| d.grab_dy);
                let float = egui::Rect::from_min_size(egui::pos2(rect.left(), y), rect.size());
                let lp = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("queue_drag_row"))).with_clip_rect(ui.clip_rect().expand(4.0));
                lp.rect_filled(float.translate(egui::vec2(0.0, 3.0)), 9.0, egui::Color32::from_rgba_unmultiplied(0, 0, 0, 90));
                self.queue_row_paint(ctx, &lp, float, tr, Some(crate::theme::controls()), Some(crate::theme::text()), right_pad);
            }
            return (false, false);
        }
        let p = ui.painter().clone();
        self.queue_row_paint(ctx, &p, draw, tr, if hovered { Some(crate::theme::row_hover(1.0)) } else { None }, grip_col, right_pad);
        let mut removed = false;
        if can_drag && self.qdrag.is_none() {
            let xr = egui::Rect::from_center_size(egui::pos2(rect.right() - 16.0, draw.center().y), egui::vec2(26.0, 26.0));
            let xresp = ui.interact(xr, ui.id().with(("qx", section, id)), egui::Sense::click());
            if xresp.hovered() { ui.painter().circle_filled(xr.center(), 12.0, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 20)); }
            let xc = if xresp.hovered() { crate::theme::text() } else if hovered { crate::theme::dimmed() } else { crate::theme::dimmed() };
            paint_icon(ui.painter(), xr.center(), "close", xc);
            removed = xresp.on_hover_text("Remove from the queue").clicked();
        }
        (resp.clicked() && !removed && self.qdrag.is_none(), removed)
    }

    fn queue_drawer(&mut self, ctx: &egui::Context, player_h: f32) {
        let screen = ctx.screen_rect();
        let drawer_w = 380.0;
        let drawer_h = (screen.height() - player_h - 24.0).max(240.0);
        let t = ctx.animate_bool(egui::Id::new("queue_drawer_anim"), self.show_queue);
        if t <= 0.001 { return; }
        if self.shuffle && self.shuffle_q.is_empty() { self.refill_shuffle(); }
        let now = self.now_track();
        // One lookup table instead of searching the whole library for every queue row on every frame.
        let by_path: HashMap<&PathBuf, &Track> = self.library.tracks.iter().map(|t| (&t.path, t)).collect();
        let queued: Vec<Track> = self.queue.iter().filter_map(|p| by_path.get(p).map(|t| (*t).clone())).collect();
        let upcoming: Vec<Track> = if self.shuffle {
            self.shuffle_q.iter().take(100).filter_map(|p| by_path.get(p).map(|t| (*t).clone())).collect()
        } else {
            let start = now.as_ref().and_then(|n| self.context.iter().position(|p| p == &n.path)).map(|p| p + 1).unwrap_or(0);
            self.context.iter().skip(start).take(100).filter_map(|p| by_path.get(p).map(|t| (*t).clone())).collect()
        };
        drop(by_path);
        // While mirroring another device, show that device's queue.
        let (queued, upcoming) = if self.remote_target.is_some() {
            self.ensure_remote_map();
            let mut ups: Vec<Track> = Vec::new();
            if let (Some(d), Some(map)) = (self.remote_dev(), self.remote_map.as_ref()) {
                let cur = d.item_id.as_ref().map(|x| remote::norm(x));
                let skip = cur.as_ref().and_then(|c| d.queue.iter().position(|q| &remote::norm(q) == c)).map(|p| p + 1).unwrap_or(0);
                for id in d.queue.iter().skip(skip) {
                    if let Some(&i) = map.1.get(&remote::norm(id)) {
                        if let Some(t) = self.library.tracks.get(i) { ups.push(t.clone()); }
                    }
                }
            }
            (Vec::new(), ups)
        } else { (queued, upcoming) };
        // Dragging in the queue: work out where the row would land; letting go moves it there.
        if let Some(mut d) = self.qdrag {
            let len = if d.section == 1 { queued.len() } else { upcoming.len() };
            let pitch = QROW_H + ctx.style().spacing.item_spacing.y;
            if let Some(pp) = ctx.input(|i| i.pointer.hover_pos()) {
                let top = self.qsec_top[d.section as usize];
                let t = ((pp.y - d.grab_dy + pitch / 2.0 - top) / pitch).floor();
                d.target = (t.max(0.0) as usize).min(len.saturating_sub(1));
            }
            if ctx.input(|i| i.pointer.primary_down()) { self.qdrag = Some(d); }
            else {
                self.qdrag = None;
                if d.target != d.from { self.qmove = Some((d.section, d.from, d.target)); }
                ctx.clear_animations();
            }
            ctx.request_repaint();
        }
        let liked = now.as_ref().map_or(false, |n| self.library.liked.contains_key(&n.path));
        let mut play_path: Option<PathBuf> = None;
        let mut remove_path: Option<PathBuf> = None;
        let mut skip_path: Option<PathBuf> = None;
        let (mut clear, mut like_toggle) = (false, false);
        egui::Area::new("queue_drawer_panel".into()).order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(screen.right() - (drawer_w + 12.0) * t, screen.top() + 12.0)).movable(false).constrain(false)
            .show(ctx, |ui| {
                let (rect, bg_resp) = ui.allocate_exact_size(egui::vec2(drawer_w, drawer_h), egui::Sense::click_and_drag());
                no_hand(ctx, bg_resp.id);
                ui.painter().add(glass_shape(ctx, rect, 20.0));
                let fx_layer = ui.layer_id();
                let fx_start = songfade::SongFade::start(ctx, fx_layer);
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect.shrink(18.0)), |ui| {
                    match &now {
                        Some(tr) => {
                            let side = ui.available_width().min(300.0).min(drawer_h * 0.4);
                            ui.vertical_centered(|ui| { ui.add(self.cover(ctx, tr, side)); });
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.set_max_width(ui.available_width() - 44.0);
                                    ui.add(egui::Label::new(egui::RichText::new(&tr.title).size(20.0).strong().family(bold_family())).truncate());
                                    ui.add(egui::Label::new(egui::RichText::new(&tr.artist).size(14.0).color(crate::theme::muted())).truncate());
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                    let (hr, hresp) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::click());
                                    let hc = if liked { crate::theme::accent() } else if hresp.hovered() { crate::theme::text() } else { crate::theme::muted() };
                                    paint_heart(ui.painter(), hr.center(), 20.0, hc, liked);
                                    if hresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { like_toggle = true; }
                                });
                            });
                        }
                        None => { ui.label(egui::RichText::new("Nothing playing").size(16.0).color(crate::theme::muted())); }
                    }
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Up Next").size(18.0).strong().family(bold_family()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !queued.is_empty() && ui.add(egui::Label::new(egui::RichText::new("Clear").size(13.0).color(crate::theme::muted())).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { clear = true; }
                        });
                    });
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        if !queued.is_empty() {
                            section_label(ui, "NEXT IN QUEUE");
                            for (n, tr) in queued.iter().enumerate() {
                                let (clicked, removed) = self.queue_row(ctx, ui, tr, true, 1000 + n, 1, n);
                                if removed { remove_path = Some(tr.path.clone()); } else if clicked { play_path = Some(tr.path.clone()); }
                            }
                        }
                        if !upcoming.is_empty() {
                            section_label(ui, if self.shuffle { "NEXT FROM SHUFFLE" } else { "NEXT FROM LIST" });
                            for (n, tr) in upcoming.iter().enumerate() {
                                let (clicked, removed) = self.queue_row(ctx, ui, tr, false, 2000 + n, 2, n);
                                if removed { skip_path = Some(tr.path.clone()); } else if clicked { play_path = Some(tr.path.clone()); }
                            }
                        } else if queued.is_empty() {
                            ui.add_space(8.0);
                            ui.label(egui::RichText::new("Nothing coming up. Right-click a track to add it to the queue.").size(12.0).color(crate::theme::muted()));
                        }
                    });
                });
                // Song change: the old cover, title and queue slide left and fade as the new ones come in.
                if self.qdrag.is_none() {
                    let key = now.as_ref().map(|t| t.path.to_string_lossy().into_owned()).unwrap_or_default();
                    self.song_fx[1].finish(ctx, fx_layer, fx_start, &key, egui::vec2(24.0, 0.0));
                }
            });
        if let Some((sec, from, to)) = self.qmove.take() {
            if self.remote_target.is_none() && from != to {
                let list: &Vec<Track> = if sec == 1 { &queued } else { &upcoming };
                if let (Some(fp), Some(tp)) = (list.get(from).map(|t| t.path.clone()), list.get(to).map(|t| t.path.clone())) {
                    let vec: &mut Vec<PathBuf> = if sec == 1 { &mut self.queue } else if self.shuffle { &mut self.shuffle_q } else { &mut self.context };
                    if let (Some(a), Some(b)) = (vec.iter().position(|q| q == &fp), vec.iter().position(|q| q == &tp)) {
                        let item = vec.remove(a);
                        vec.insert(b.min(vec.len()), item);
                        self.force_report = true;
                    }
                }
            }
        }
        if clear { self.queue.clear(); }
        if like_toggle { if let Some(n) = &now { let lp = n.path.clone(); self.library.toggle_like(&lp); self.library.save(); self.push_fav(&lp); } }
        if let Some(p) = remove_path { if let Some(pos) = self.queue.iter().position(|q| q == &p) { self.queue.remove(pos); } }
        // Removing a song from "next from list / shuffle" skips it this time round (the playlist is not changed).
        if let Some(p) = skip_path {
            if self.shuffle { self.shuffle_q.retain(|q| q != &p); self.played.insert(p); }
            else if let Some(pos) = self.context.iter().position(|q| q == &p) { self.context.remove(pos); }
            self.force_report = true;
        }
        if let Some(p) = play_path {
            if self.remote_target.is_some() {
                self.queue_click_remote(&p);
            } else {
                if let Some(pos) = self.queue.iter().position(|q| q == &p) {
                    self.queue.remove(pos);
                } else if self.shuffle {
                    self.shuffle_q.retain(|q| q != &p);
                } else if let Some(cur) = self.current.and_then(|i| self.library.tracks.get(i)).map(|t| t.path.clone()) {
                    // Move the track out of its place in the upcoming list to right after the current
                    // one and play it, so it is not played again later on.
                    if let Some(from) = self.context.iter().position(|q| q == &p) {
                        self.context.remove(from);
                        let at = self.context.iter().position(|q| q == &cur).map(|c| c + 1).unwrap_or(0);
                        let at = at.min(self.context.len());
                        self.context.insert(at, p.clone());
                    }
                }
                if let Some(i) = self.index_of(&p) { self.play_index(i); }
            }
        }
    }

    // Picks up where the last session stopped (paused, at the same place) and keeps that spot saved.
    fn resume_tick(&mut self) {
        if let Some(r) = self.resume_pending.take() {
            if self.library.tracks.is_empty() { self.resume_pending = Some(r); return; }
            let path = PathBuf::from(&r.path);
            if self.current.is_none() && self.remote_target.is_none() {
                if let Some(i) = self.index_of(&path) {
                    self.queue = r.queue.iter().map(PathBuf::from).filter(|p| self.library.tracks.iter().any(|t| &t.path == p)).collect();
                    if self.context.is_empty() { self.context = self.library.tracks.iter().map(|t| t.path.clone()).collect(); }
                    if r.pos > 2.0 { self.pending_seek = Some(r.pos); }
                    self.pending_pause = true;
                    self.start_index(i);
                }
            }
            return;
        }
        if self.resume_saved.elapsed() < Duration::from_secs(5) { return; }
        self.resume_saved = Instant::now();
        if self.remote_target.is_some() { return; }
        if let Some(t) = self.current.and_then(|i| self.library.tracks.get(i)) {
            settings::Resume {
                path: t.path.to_string_lossy().to_string(),
                pos: self.position,
                queue: self.queue.iter().map(|p| p.to_string_lossy().to_string()).collect(),
            }.save();
        }
    }

    fn save_settings_if_changed(&mut self, ctx: &egui::Context) {
        let cur = Settings {
            volume: self.volume, shuffle: self.shuffle, repeat: self.repeat, repeat_all: self.repeat_all, lyrics_font: self.lyrics_font, sidebar_width: self.sidebar_width.round(),
            skip_silence: self.skip_silence, crossfade: self.crossfade_on, crossfade_secs: self.crossfade_secs,
            normalize: self.normalize, target_lufs: self.target_lufs, no_split: self.no_split.clone(),
            close_to_tray: self.close_to_tray, island: self.island_on, music_root: self.music_root.clone(),
            island_hotkey: self.island_hotkey,
            island_over_fullscreen: self.island_over_fs,
            flow_bg: self.flow_bg,
            theme: theme::get(),
            bg_image: self.bg_image.clone(),
            banners: self.banners.clone(),
            discord: self.discord_on,
            discord_client: self.discord_client.clone(),
            discord_imgbb: self.discord_imgbb.clone(),
            discord_spotify: self.discord_spotify,
            sonar_channel: self.sonar_channel.clone(),
            sonar_enabled: self.sonar_enabled,
            output_device: self.output_device.clone(),
            show_queue: self.show_queue,
            pl_order_at: self.pl_order_at,
        };
        if cur != self.saved && !ctx.input(|i| i.pointer.any_down()) { cur.save(); self.saved = cur; }
    }

    fn add_files(&mut self) {
        if let Some(files) = rfd::FileDialog::new().add_filter("Audio files", &["mp3", "flac", "wav", "ogg", "oga", "m4a", "aac", "opus", "aiff", "aif", "wma"]).pick_files() {
            let n = self.library.add_paths(files);
            self.library.save();
            self.status = format!("Added {n} track(s)");
        }
    }

    fn add_folder(&mut self) {
        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
            let n = if let Some(p) = self.active_playlist {
                self.library.add_folder_to_playlist(folder.clone(), p)
            } else {
                self.library.add_folder(folder.clone())
            };
            self.library.save();
            self.status = if n == 0 { format!("No new supported audio files found in {} (including subfolders)", folder.display()) }
                else { format!("Imported/added {n} track(s){}", if self.active_playlist.is_some() { " to this playlist" } else { " to your library" }) };
        }
    }

    fn add_paths_to_playlist(&mut self, playlist: usize, paths: &HashSet<std::path::PathBuf>) {
        if playlist >= self.library.playlists.len() {
            self.status = "Choose a valid playlist first".into();
            return;
        }
        let valid: Vec<std::path::PathBuf> = self.library.tracks.iter()
            .filter(|t| paths.contains(&t.path)).map(|t| t.path.clone()).collect();
        if valid.is_empty() {
            self.status = "No tracks selected. Ctrl-click or Shift-click tracks first.".into();
            return;
        }
        let now = library::now_secs();
        let pl = &mut self.library.playlists[playlist];
        let before = pl.tracks.len();
        let mut newly: Vec<PathBuf> = Vec::new();
        for path in &valid { if !pl.tracks.contains(path) { pl.tracks.push(path.clone()); pl.added.insert(path.clone(), now); newly.push(path.clone()); } }
        let added = pl.tracks.len() - before;
        let name = self.library.playlists[playlist].name.clone();
        self.library.save();
        self.push_playlist_add(playlist, newly);
        self.status = format!("Added {} track(s) to {}", added, name);
    }

    fn add_selected_to_playlist(&mut self, playlist: usize) {
        self.add_paths_to_playlist(playlist, &self.selected_paths.clone());
    }

    fn poll_audio(&mut self) {
        while let Ok(e) = self.events.try_recv() {
            match e {
                AudioEvent::Finished if self.await_ready => {}
                AudioEvent::Position(_) if self.await_ready => {}
                AudioEvent::Finished => {
                    if self.repeat { if let Some(i) = self.current { self.play_nav(i); } }
                    else if let Some(i) = self.next_target(self.repeat_all) { self.play_nav(i); }
                    else { self.playing = false; self.position = self.duration; }
                }
                AudioEvent::Error(s) => { self.await_ready = false; self.playing = false; self.status = s; }
                AudioEvent::Ready(d) => {
                    self.await_ready = false;
                    if d > 0.0 { self.duration = d; }
                    if let Some(p) = self.pending_seek.take() { self.seek_to(p); }
                    if std::mem::take(&mut self.pending_pause) { let _ = self.tx.send(AudioCommand::Pause); self.playing = false; }
                }
                AudioEvent::Position(p) => self.position = p,
            }
        }
    }

    fn remove_selected(&mut self) {
        if self.selected_paths.is_empty() { return; }
        if let Some(p) = self.active_playlist {
            let removed: Vec<PathBuf> = self.selected_paths.iter().cloned().collect();
            if let Some(playlist) = self.library.playlists.get_mut(p) {
                playlist.tracks.retain(|path| !self.selected_paths.contains(path));
            }
            self.push_playlist_remove(p, removed);
            let count = self.selected_paths.len();
            self.selected_paths.clear();
            self.library.save();
            self.status = format!("Removed {count} selected track(s) from playlist");
            return;
        }
        let current_path = self.current.and_then(|i| self.library.tracks.get(i)).map(|t| t.path.clone());
        let removing_current = current_path.as_ref().map(|p| self.selected_paths.contains(p)).unwrap_or(false);
        self.library.tracks.retain(|t| !self.selected_paths.contains(&t.path));
        for playlist in &mut self.library.playlists {
            playlist.tracks.retain(|p| !self.selected_paths.contains(p));
        }
        if removing_current {
            let _ = self.tx.send(AudioCommand::Stop);
            self.current = None; self.playing = false; self.position = 0.0; self.duration = 0.0;
        } else if let Some(path) = current_path {
            self.current = self.library.tracks.iter().position(|t| t.path == path);
        }
        let count = self.selected_paths.len();
        self.selected_paths.clear();
        self.library.save();
        self.status = format!("Removed {count} track(s) from library and playlists");
    }

    fn cover(&mut self, ctx: &egui::Context, track: &Track, size: f32) -> egui::Image {
        if let Some(path) = &track.cover_path {
            // Small row covers get their own 128 px copy (sharp at 200 % scaling) instead of the 600 px one:
            // a 600 px cover uses 1.4 MB, a 128 px one 64 KB.
            let small = size <= 64.0;
            let key = if small { format!("{}#s", path.to_string_lossy()) } else { path.to_string_lossy().to_string() };
            if !self.cover_cache.contains_key(&key) {
                if let Ok(bytes) = std::fs::read(path) {
                    if let Ok(img) = image::load_from_memory(&bytes) {
                        let rgba = if small { img.thumbnail(128, 128) } else { img.thumbnail(600, 600) }.to_rgba8();
                        let dims = [rgba.width() as usize, rgba.height() as usize];
                        let ci = egui::ColorImage::from_rgba_unmultiplied(dims, rgba.as_raw());
                        self.cover_cache.insert(key.clone(), ctx.load_texture(key.clone(), ci, egui::TextureOptions::LINEAR));
                    }
                }
            }
            self.cover_seen.insert(key.clone(), Instant::now());
            if let Some(tex) = self.cover_cache.get(&key) {
                return egui::Image::new((tex.id(), egui::vec2(size, size))).fit_to_exact_size(egui::vec2(size, size));
            }
        }
        let key = "__wulfify_placeholder".to_string();
        if !self.cover_cache.contains_key(&key) {
            let ci = egui::ColorImage::new([8, 8], crate::theme::text_soft());
            self.cover_cache.insert(key.clone(), ctx.load_texture(key.clone(), ci, egui::TextureOptions::LINEAR));
        }
        let tex = self.cover_cache.get(&key).unwrap();
        egui::Image::new((tex.id(), egui::vec2(size, size))).fit_to_exact_size(egui::vec2(size, size))
    }

    fn create_playlist(&mut self) {
        let name = self.playlist_name.trim().to_string();
        if self.library.create_playlist(name) {
            self.active_playlist = Some(self.library.playlists.len() - 1);
            self.playlist_name.clear(); self.library.save();
            let pi = self.library.playlists.len() - 1;
            self.push_playlist_create(pi);
        } else { self.status = "Enter a unique playlist name".into(); }
    }

    fn toggle_play(&mut self) {
        if self.remote_target.is_some() {
            let idle = self.remote_dev().map_or(true, |d| d.item_id.is_none());
            if idle { self.toast("Nothing is playing on that device. Double-click a track to play it there."); return; }
            let paused = self.remote_dev().map_or(false, |d| d.paused);
            self.remote_ctl(if paused { remote::Action::Unpause } else { remote::Action::Pause });
            return;
        }
        self.force_report = true;
        if self.playing { let _ = self.tx.send(AudioCommand::Pause); self.playing = false; }
        else if self.current.is_some() {
            // Pressed while a restored server song is still downloading: it must start playing when it arrives.
            self.pending_pause = false;
            let _ = self.tx.send(AudioCommand::StartPaused(false));
            let _ = self.tx.send(AudioCommand::Resume);
            self.playing = true;
        }
        else { self.play_last_or_random(); }
    }

    // Pressing play with nothing loaded: the song that was playing last, or else a random one from the list.
    fn play_last_or_random(&mut self) {
        let mut idx = self.last_played.clone().and_then(|p| self.index_of(&p));
        // Nothing to resume: play the list on screen (from the top, or shuffled when shuffle is on).
        if idx.is_none() && !self.view_idx.is_empty() {
            let v = self.view_idx.clone();
            self.play_view(&v);
            return;
        }
        if idx.is_none() {
            let pool: Vec<PathBuf> = if self.context.is_empty() { self.library.tracks.iter().map(|t| t.path.clone()).collect() } else { self.context.clone() };
            if !pool.is_empty() {
                let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as usize).unwrap_or(0);
                idx = self.index_of(&pool[n % pool.len()]);
            }
        }
        if let Some(i) = idx { self.play_index(i); }
    }

    fn seek_to(&mut self, secs: f64) {
        if self.remote_target.is_some() {
            let mut p = secs.max(0.0);
            if self.duration > 1.0 { p = p.min(self.duration - 0.5).max(0.0); }
            self.position = p;
            self.remote_ctl(remote::Action::Seek(p));
            return;
        }
        if self.current.is_none() { return; }
        let mut p = secs.max(0.0);
        if self.duration > 1.0 { p = p.min(self.duration - 0.5).max(0.0); }
        self.position = p;
        self.force_report = true;
        // Some decoders refuse to jump back to the very start of a song that has only just begun, so
        // going to the start simply plays the song again from the top.
        if p < 0.75 {
            if let Some(i) = self.current {
                if !self.playing { self.pending_pause = true; }
                self.pending_mix = None;
                self.start_index(i);
                return;
            }
        }
        let _ = self.tx.send(AudioCommand::Seek(Duration::from_secs_f64(p)));
    }


    fn handle_keys(&mut self, ctx: &egui::Context) {
        // Ctrl+F: jump to the search box of the page that is open (works while typing elsewhere too).
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::F)) {
            if self.yt_view { self.yt_focus(); } else { self.show_lyrics = false; self.focus_search = true; }
        }
        if ctx.wants_keyboard_input() { return; }
        use egui::{Key, Modifiers};
        let (c_right, c_left, space, right, left, up, down, l) = ctx.input_mut(|i| (
            i.consume_key(Modifiers::CTRL, Key::ArrowRight),
            i.consume_key(Modifiers::CTRL, Key::ArrowLeft),
            i.consume_key(Modifiers::NONE, Key::Space),
            i.consume_key(Modifiers::NONE, Key::ArrowRight),
            i.consume_key(Modifiers::NONE, Key::ArrowLeft),
            i.consume_key(Modifiers::NONE, Key::ArrowUp),
            i.consume_key(Modifiers::NONE, Key::ArrowDown),
            i.consume_key(Modifiers::NONE, Key::L),
        ));
        if c_right { self.next_track(); }
        if c_left { self.previous_track(); }
        if space { self.toggle_play(); }
        if right { self.seek_to(self.position + 5.0); }
        if left { self.seek_to(self.position - 5.0); }
        if up || down {
            let v = (self.vol() + if up { 0.05 } else { -0.05 }).clamp(0.0, 1.0);
            self.set_vol(v, true);
        }
        if l { self.show_lyrics = !self.show_lyrics; }
    }

    fn poll_lyrics(&mut self) {
        while let Ok((path, state)) = self.lyrics_rx.try_recv() {
            if self.lyrics_for.as_ref() == Some(&path) { self.lyrics_state = state; }
        }
    }

    fn ensure_lyrics(&mut self) {
        if !self.show_lyrics { return; }
        match self.now_track() {
            Some(t) => {
                if self.lyrics_for.as_ref() != Some(&t.path) {
                    self.lyrics_for = Some(t.path.clone());
                    self.lyrics_state = lyrics::State::Loading;
                    self.lyrics_key = lyrics::sync_key(&t.title, &t.artist);
                    // Offsets saved by older versions used a local-only key; they are still found here.
                    let old_key = lyrics::key(&t.title, &t.artist);
                    self.lyrics_offset = self.lyrics_offsets.get(&self.lyrics_key).or_else(|| self.lyrics_offsets.get(&old_key)).copied().unwrap_or(0.0);
                    self.last_lyric_idx = None;
                    lyrics::fetch(t.title.clone(), t.artist.clone(), t.duration_secs, t.path.clone(), self.lyrics_tx.clone());
                }
            }
            None => { self.lyrics_for = None; self.lyrics_state = lyrics::State::Idle; }
        }
    }

}

// ---------------------------------------------------------------------------
// Cross-device playback (Jellyfin sessions). See remote.rs for the network side.
// Two roles:
//  * Controlled: another device sends Play / Playstate commands to this one; we play them locally
//    and keep reporting our state to the server.
//  * Controller (remote_target is Some): this device plays no audio. The player bar shows the
//    other device's track and position and every control is sent to it.
// ---------------------------------------------------------------------------
impl WulfifyApp {
    fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    // Volume shown in the UI: the other device's while controlling it, otherwise ours.
    fn vol(&self) -> f32 {
        if self.remote_target.is_some() { self.remote_volume } else { self.volume }
    }

    fn set_vol(&mut self, v: f32, send_now: bool) {
        let v = v.clamp(0.0, 1.0);
        if self.remote_target.is_some() {
            self.remote_volume = v;
            self.remote_hold = Some(Instant::now() + Duration::from_millis(1500));
            if send_now || self.last_vol_sent.elapsed() > Duration::from_millis(100) {
                self.last_vol_sent = Instant::now();
                self.remote_ctl(remote::Action::Volume(v));
            }
        } else {
            self.volume = v;
            let _ = self.tx.send(AudioCommand::Volume(v));
            self.force_report = true;
        }
    }

    fn rcmd(&self, cmd: remote::RemoteCmd) {
        if let Some(tx) = &self.remote_tx { let _ = tx.send(cmd); }
    }

    // Item id of a library path, when it belongs to the Jellyfin server used for device sync.
    fn sync_item(&self, p: &std::path::Path) -> Option<String> {
        let sid = self.remote_server.as_ref()?;
        let s = p.to_string_lossy();
        s.strip_prefix(server::prefix(sid).as_str()).map(|r| r.to_string())
    }

    fn remote_index(&self, item: &str) -> Option<usize> {
        let sid = self.remote_server.as_ref()?;
        let pre = server::prefix(sid);
        let want = remote::norm(item);
        self.library.tracks.iter().position(|t| {
            let s = t.path.to_string_lossy();
            s.strip_prefix(pre.as_str()).map_or(false, |r| r == item || remote::norm(r) == want)
        })
    }

    fn remote_lookup(&self) -> HashMap<String, PathBuf> {
        let mut m = HashMap::new();
        if let Some(sid) = &self.remote_server {
            let pre = server::prefix(sid);
            for t in &self.library.tracks {
                let s = t.path.to_string_lossy();
                if let Some(rest) = s.strip_prefix(pre.as_str()) {
                    m.insert(remote::norm(rest), t.path.clone());
                }
            }
        }
        m
    }

    fn remote_dev(&self) -> Option<&remote::SessionInfo> {
        let id = self.remote_target.as_ref()?;
        self.devices.iter().find(|d| &d.device_id == id)
    }

    // The track to show in the player bar, lyrics and queue: the other device's track while
    // controlling it (taken from the library when present, otherwise built from the session).
    fn now_track(&self) -> Option<Track> {
        if self.remote_target.is_some() {
            let d = self.remote_dev()?;
            let item = d.item_id.as_ref()?;
            if let Some(i) = self.remote_cache.as_ref().filter(|c| &c.0 == item).and_then(|c| c.2) {
                if let Some(t) = self.library.tracks.get(i) { return Some(t.clone()); }
            }
            let sid = self.remote_server.clone().unwrap_or_default();
            return Some(Track {
                path: PathBuf::from(format!("{}{}", server::prefix(&sid), item)),
                title: d.title.clone(),
                artist: d.artist.clone(),
                album: d.album.clone(),
                album_artist: String::new(),
                folder: String::new(),
                year: String::new(),
                release: String::new(),
                file: String::new(),
                added: 0,
                duration_secs: d.duration,
                cover_path: None,
            });
        }
        self.current.and_then(|i| self.library.tracks.get(i)).cloned()
    }

    // Starts, replaces or stops the background session when the first Jellyfin server changes.
    fn ensure_remote(&mut self) {
        let want = self.servers.iter().find(|s| s.kind == server::Kind::Jellyfin).map(|s| s.id.clone());
        if want == self.remote_server { return; }
        if let Some(tx) = self.remote_tx.take() { let _ = tx.send(remote::RemoteCmd::Shutdown); }
        if self.remote_target.take().is_some() {
            self.current = None;
            self.playing = false;
            self.position = 0.0;
        }
        self.devices.clear();
        self.reported = None;
        self.remote_cache = None;
        self.remote_server = want.clone();
        self.remote_info = String::new();
        if let Some(id) = want {
            if let Some(srv) = self.servers.iter().find(|s| s.id == id).cloned() {
                self.remote_tx = Some(remote::start(srv, self.this_device.clone(), self.remote_ev_tx.clone()));
                self.remote_info = "Connecting...".to_string();
                self.last_pl_refresh = Instant::now();
                self.push_pl(server::PlaylistOp::Refresh);
            }
        }
    }

    fn remote_housekeeping(&mut self, closing: bool) {
        // Tell the server we stopped when the app really quits (not when it only goes to the tray).
        if closing {
            if let Some(it) = self.reported.take() {
                self.rcmd(remote::RemoteCmd::Stopped { item: it, position: self.position });
            }
            if let Some(tx) = self.remote_tx.take() { let _ = tx.send(remote::RemoteCmd::Shutdown); }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    // Item ids of what is playing now and what comes next, so other devices can show the queue.
    fn report_queue(&self) -> Vec<String> {
        let mut ids: Vec<String> = Vec::new();
        let cur = self.current.and_then(|i| self.library.tracks.get(i)).map(|t| t.path.clone());
        if let Some(c) = &cur {
            if let Some(x) = self.sync_item(c) { ids.push(x); }
        }
        for p in self.queue.iter().take(30) {
            if let Some(x) = self.sync_item(p) { ids.push(x); }
        }
        if self.shuffle {
            for p in self.shuffle_q.iter().take(40) {
                if let Some(x) = self.sync_item(p) { ids.push(x); }
            }
        } else if let Some(c) = &cur {
            // Same rule as "next": if the song is not in the list (it came from the queue), play continues from the top.
            let start = self.context.iter().position(|p| p == c).map(|p| p + 1).unwrap_or(0);
            for p in self.context.iter().skip(start).take(40) {
                if let Some(x) = self.sync_item(p) { ids.push(x); }
            }
        }
        ids
    }

    fn make_report(&self, item: String) -> remote::Report {
        remote::Report {
            item,
            position: self.position,
            paused: !self.playing,
            volume: self.volume,
            repeat_one: self.repeat,
            repeat_all: self.repeat_all,
            shuffle: self.shuffle,
            queue: self.report_queue(),
        }
    }

    // Reports what this device is playing so other devices can show and control it.
    fn report_playback(&mut self) {
        if self.remote_tx.is_none() || self.remote_target.is_some() { return; }
        // Other devices show this queue, so it has to be worked out even while this window's own queue panel is closed.
        if self.current.is_some() {
            if self.context.is_empty() { self.context = self.library.tracks.iter().map(|t| t.path.clone()).collect(); }
            if self.shuffle && self.shuffle_q.is_empty() { self.refill_shuffle(); }
        }
        let item = self.current.and_then(|i| self.library.tracks.get(i)).and_then(|t| self.sync_item(&t.path));
        let same = self.reported.is_some() && self.reported == item;
        if same {
            if let Some(it) = item {
                self.report_pos = self.position;
                if self.force_report || self.last_report.elapsed() >= Duration::from_millis(2500) {
                    let rep = self.make_report(it);
                    self.rcmd(remote::RemoteCmd::Progress(rep));
                    self.last_report = Instant::now();
                    self.force_report = false;
                }
            }
        } else {
            if let Some(old) = self.reported.take() {
                self.rcmd(remote::RemoteCmd::Stopped { item: old, position: self.report_pos });
            }
            if let Some(it) = item {
                let rep = self.make_report(it.clone());
                self.rcmd(remote::RemoteCmd::Start(rep));
                self.reported = Some(it);
                self.report_pos = 0.0;
                self.last_report = Instant::now();
                self.force_report = false;
            }
        }
    }

    // While controlling another device, mirror its state into the fields the player bar reads.
    fn sync_remote_view(&mut self) {
        let Some(target) = self.remote_target.clone() else { return };
        let (item, pos, dur, paused, vol) = match self.devices.iter().find(|d| d.device_id == target) {
            Some(d) => (d.item_id.clone(), d.position_now(), d.duration, d.paused, d.volume),
            None => return,
        };
        let holding = self.remote_hold.map_or(false, |h| Instant::now() < h);
        if !holding {
            if let Some(v) = vol { self.remote_volume = v; }
        }
        self.playing = item.is_some() && !paused;
        // Just after handing a playing song to this device, the device may still report idle or paused
        // for a moment; keep showing it as playing until it catches up.
        if let Some(h) = self.handoff_until {
            if self.playing {
                self.handoff_until = None;
            } else if Instant::now() < h {
                self.playing = true;
            } else {
                self.handoff_until = None;
            }
        }
        self.position = self.remote_seek_pending.unwrap_or(pos);
        self.duration = dur;
        match item {
            Some(it) => {
                let len = self.library.tracks.len();
                let stale = self.remote_cache.as_ref().map_or(true, |c| c.0 != it || c.1 != len);
                if stale {
                    let idx = self.remote_index(&it);
                    self.remote_cache = Some((it, len, idx));
                }
                self.current = self.remote_cache.as_ref().and_then(|c| c.2);
            }
            None => {
                self.current = None;
                self.remote_cache = None;
            }
        }
    }

    fn poll_remote(&mut self) {
        while let Ok(ev) = self.remote_rx.try_recv() {
            match ev {
                remote::RemoteEvent::Status(s) => self.remote_info = s,
                remote::RemoteEvent::Sessions(mut list) => {
                    if let Some(t) = self.remote_target.clone() {
                        // Right after a command, keep our optimistic view of the target for a moment.
                        if self.remote_hold.map_or(false, |h| Instant::now() < h) {
                            if let (Some(old), Some(new)) = (
                                self.devices.iter().find(|d| d.device_id == t),
                                list.iter_mut().find(|d| d.device_id == t),
                            ) {
                                if old.item_id == new.item_id {
                                    new.paused = old.paused;
                                    new.position = old.position;
                                    new.fetched = old.fetched;
                                }
                            }
                        }
                        if list.iter().any(|d| d.device_id == t) {
                            self.remote_missing = 0;
                        } else {
                            self.remote_missing += 1;
                        }
                    }
                    // A device that blinks out of one list for a moment stays visible for a few seconds, so the
                    // device menu does not flicker or lose the device you are about to pick.
                    let mut list = list;
                    let now_t = Instant::now();
                    for d in list.iter() { self.device_seen.insert(d.device_id.clone(), now_t); }
                    for old in self.devices.iter() {
                        if !list.iter().any(|d| d.device_id == old.device_id)
                            && self.device_seen.get(&old.device_id).map_or(false, |t| t.elapsed() < Duration::from_secs(10)) {
                            list.push(old.clone());
                        }
                    }
                    // Where the server did not pass the queue on, use the one the playing device shared directly.
                    for d in list.iter_mut() {
                        if d.queue.len() >= 2 { continue; }
                        if let (Some(it), Some((pi, ids))) = (d.item_id.as_ref(), self.peer_queues.get(&d.device_id)) {
                            if remote::norm(pi) == remote::norm(it) { d.queue = ids.clone(); }
                        }
                    }
                    self.devices = list;
                    if self.remote_target.is_some() && self.remote_missing >= 3 {
                        self.remote_target = None;
                        self.remote_cache = None;
                        self.current = None;
                        self.playing = false;
                        self.position = 0.0;
                        self.duration = 0.0;
                        self.toast("That device disconnected");
                    }
                    if !self.follow_block.map_or(false, |b| Instant::now() < b) { self.auto_follow(); }
                }
                remote::RemoteEvent::Play { ids, start_index, start_secs, mode } => self.on_remote_play(ids, start_index, start_secs, &mode),
                remote::RemoteEvent::State { command, seek_secs } => self.on_remote_state(&command, seek_secs),
                remote::RemoteEvent::SetVolume(v) => {
                    // Always taken, even while only mirroring, so a device that is about to become the
                    // output already has the volume the other device was using.
                    self.volume = v;
                    let _ = self.tx.send(AudioCommand::Volume(v));
                    self.force_report = true;
                }
                remote::RemoteEvent::SetRepeat(on) => {
                    if self.remote_target.is_none() { self.repeat = on; if on { self.repeat_all = false; } self.force_report = true; }
                }
                remote::RemoteEvent::SetRepeatAll(on) => {
                    if self.remote_target.is_none() { self.repeat_all = on; if on { self.repeat = false; } self.force_report = true; }
                }
                remote::RemoteEvent::DataChanged(all) => {
                    if self.remote_tx.is_some() {
                        self.last_pl_refresh = Instant::now();
                        self.push_pl(if all { server::PlaylistOp::Refresh } else { server::PlaylistOp::RefreshFavs });
                    }
                }
                remote::RemoteEvent::PeerQueue { device, item, ids } => {
                    // Show it straight away on the device that is being mirrored.
                    if let Some(d) = self.devices.iter_mut().find(|d| d.device_id == device) {
                        if d.queue.len() < 2 && d.item_id.as_ref().map_or(false, |x| remote::norm(x) == remote::norm(&item)) { d.queue = ids.clone(); }
                    }
                    self.peer_queues.insert(device, (item, ids));
                }
                remote::RemoteEvent::LibraryChanged => {
                    // Jellyfin sends several of these during one scan: wait until it has been quiet a while.
                    self.lib_sync_at = Some(Instant::now() + Duration::from_secs(20));
                }
                remote::RemoteEvent::OffsetsChanged => {
                    if self.remote_tx.is_some() { self.push_pl(server::PlaylistOp::PullOffsets); }
                }
                remote::RemoteEvent::SetShuffle(on) => {
                    if self.remote_target.is_none() { self.shuffle = on; self.shuffle_q.clear(); self.force_report = true; }
                }
            }
        }
    }

    // Another device asked this one to play something.
    fn on_remote_play(&mut self, ids: Vec<String>, start_index: usize, start_secs: f64, mode: &str) {
        if self.remote_target.is_some() {
            // This device was only mirroring another one. Being asked to play makes it the audio output.
            if mode != "PlayNow" { return; }
            self.remote_target = None;
            self.remote_cache = None;
            self.remote_seek_pending = None;
            self.current = None;
            self.playing = false;
            self.position = 0.0;
            self.duration = 0.0;
        }
        self.follow_block = Some(Instant::now() + Duration::from_secs(4));
        let map = self.remote_lookup();
        let paths: Vec<PathBuf> = ids.iter().filter_map(|id| map.get(&remote::norm(id)).cloned()).collect();
        if paths.is_empty() {
            self.toast("A device asked to play a track that is not in your library. Sync the server first.");
            return;
        }
        match mode {
            "PlayNext" => {
                let set: HashSet<PathBuf> = paths.into_iter().collect();
                self.queue_next(&set);
            }
            "PlayLast" => {
                let set: HashSet<PathBuf> = paths.into_iter().collect();
                self.queue_add(&set);
            }
            _ => {
                let start = start_index.min(ids.len().saturating_sub(1));
                let first = ids.get(start).and_then(|id| map.get(&remote::norm(id)).cloned()).unwrap_or_else(|| paths[start.min(paths.len() - 1)].clone());
                self.shuffle_q.clear();
                self.played.clear();
                self.context = paths;
                self.context_key.clear();
                if let Some(i) = self.index_of(&first) {
                    self.play_index(i);
                    if start_secs > 1.0 { self.pending_seek = Some(start_secs); }
                }
            }
        }
        self.force_report = true;
    }

    // Another device paused, skipped, seeked, ... this one.
    fn on_remote_state(&mut self, cmd: &str, seek: f64) {
        if self.remote_target.is_some() { return; }
        match cmd {
            "Pause" => { if self.playing { self.toggle_play(); } }
            "Unpause" => { if !self.playing { self.toggle_play(); } }
            "PlayPause" => self.toggle_play(),
            "Stop" => {
                self.remote_gen.fetch_add(1, Ordering::SeqCst);
                let _ = self.tx.send(AudioCommand::Stop);
                self.playing = false;
                self.current = None;
                self.position = 0.0;
                self.duration = 0.0;
            }
            "NextTrack" => self.next_track(),
            "PreviousTrack" => self.previous_track(),
            "Seek" => self.seek_to(seek),
            "Rewind" => { let p = self.position - 10.0; self.seek_to(p); }
            "FastForward" => { let p = self.position + 30.0; self.seek_to(p); }
            _ => {}
        }
        self.force_report = true;
    }

    // Sends a control action to the device being controlled and updates the view right away.
    fn remote_ctl(&mut self, action: remote::Action) {
        let Some(target) = self.remote_target.clone() else { return };
        let Some(sess) = self.devices.iter().find(|d| d.device_id == target).map(|d| d.session_id.clone()) else { return };
        self.remote_hold = Some(Instant::now() + Duration::from_millis(1500));
        if let Some(d) = self.devices.iter_mut().find(|d| d.device_id == target) {
            match &action {
                remote::Action::Pause => { d.position = d.position_now(); d.fetched = Instant::now(); d.paused = true; }
                remote::Action::Unpause => { d.position = d.position_now(); d.fetched = Instant::now(); d.paused = false; }
                remote::Action::Seek(s) => { d.position = *s; d.fetched = Instant::now(); }
                remote::Action::Volume(v) => { d.volume = Some(*v); }
                remote::Action::Repeat(m) => { d.repeat_all = *m == 1; d.repeat_one = *m == 2; }
                remote::Action::Shuffle(b) => { d.shuffle = *b; }
                _ => {}
            }
        }
        self.rcmd(remote::RemoteCmd::Control { session: sess, action });
    }

    fn remote_queue(&mut self, targets: &HashSet<PathBuf>, mode: &'static str) {
        let list = self.target_list(targets);
        let ids: Vec<String> = list.iter().filter_map(|p| self.sync_item(p)).collect();
        if ids.is_empty() {
            self.toast("Only tracks from your Jellyfin server can be queued on another device");
            return;
        }
        let Some(sess) = self.remote_dev().map(|d| d.session_id.clone()) else { return };
        self.toast(if mode == "PlayNext" { "Playing next on the other device" } else { "Added to the other device's queue" });
        self.rcmd(remote::RemoteCmd::Control { session: sess, action: remote::Action::Play { ids, start_index: 0, start_secs: 0.0, mode } });
    }

    // play_index while controlling another device: send the track (and what follows it) there.
    fn play_index_remote(&mut self, index: usize) {
        let Some(path) = self.library.tracks.get(index).map(|t| t.path.clone()) else { return };
        let Some(first) = self.sync_item(&path) else {
            self.toast("Only tracks from your Jellyfin server can play on another device");
            return;
        };
        // The whole list goes over (not just the next 100 songs), so shuffle there covers all of it.
        let mut ids = vec![first.clone()];
        let mut start_index = 0usize;
        if self.context.iter().any(|p| *p == path) {
            ids.clear();
            for p in self.context.iter() {
                if *p == path { start_index = ids.len(); }
                if let Some(x) = self.sync_item(p) { ids.push(x); }
            }
            if ids.get(start_index) != Some(&first) { start_index = ids.iter().position(|x| *x == first).unwrap_or(0); }
        }
        if ids.is_empty() { return; }
        let Some(sess) = self.remote_dev().map(|d| d.session_id.clone()) else { return };
        self.remote_hold = None;
        self.rcmd(remote::RemoteCmd::Control { session: sess, action: remote::Action::Play { ids, start_index, start_secs: 0.0, mode: "PlayNow" } });
    }

    // Choose which device plays the audio. This works from any device: whatever is playing (track,
    // position and queue) is handed over to the chosen device and this device mirrors it.
    fn connect_device(&mut self, device_id: &str) {
        if self.remote_target.as_deref() == Some(device_id) { return; }
        let Some(dev) = self.devices.iter().find(|d| d.device_id == device_id).cloned() else { return };
        let mut ids: Vec<String> = Vec::new();
        let mut start_index = 0usize;
        let mut start = 0.0_f64;
        let carry_volume = self.vol();
        let mut was_playing = false;
        if self.remote_target.is_none() {
            // This device is the audio output right now: hand its playback over.
            let cur_path = self.current.and_then(|i| self.library.tracks.get(i)).map(|t| t.path.clone());
            if let Some(cp) = &cur_path {
                if let Some(it) = self.sync_item(cp) {
                    ids.push(it);
                    for p in self.queue.iter() {
                        if let Some(x) = self.sync_item(p) { ids.push(x); }
                    }
                    if let Some(pos) = self.context.iter().position(|p| p == cp) {
                        for p in self.context.iter().skip(pos + 1) {
                            if let Some(x) = self.sync_item(p) { ids.push(x); }
                        }
                    }
                }
            }
            start = self.position;
            was_playing = self.playing;
            if let Some(old) = self.reported.take() {
                self.rcmd(remote::RemoteCmd::Stopped { item: old, position: self.position });
            }
            self.remote_gen.fetch_add(1, Ordering::SeqCst);
            let _ = self.tx.send(AudioCommand::Stop);
            self.playing = false;
            self.current = None;
        } else if let Some(src) = self.remote_dev().cloned() {
            // Another device is the output right now: move its playback to the chosen device.
            if let Some(item) = src.item_id.clone() {
                ids = if src.queue.is_empty() { vec![item.clone()] } else { src.queue.clone() };
                start_index = ids.iter().position(|x| remote::norm(x) == remote::norm(&item)).unwrap_or(0);
                start = src.position_now();
                was_playing = !src.paused;
                self.rcmd(remote::RemoteCmd::Control { session: src.session_id.clone(), action: remote::Action::Stop });
            }
        }
        self.remote_target = Some(device_id.to_string());
        self.remote_missing = 0;
        self.remote_cache = None;
        self.remote_seek_pending = None;
        // The new output takes over the volume you were hearing.
        self.remote_volume = carry_volume;
        self.remote_hold = Some(Instant::now() + Duration::from_millis(1500));
        self.follow_block = Some(Instant::now() + Duration::from_secs(4));
        self.handoff_until = if was_playing && !ids.is_empty() { Some(Instant::now() + Duration::from_secs(5)) } else { None };
        self.rcmd(remote::RemoteCmd::Control { session: dev.session_id.clone(), action: remote::Action::Volume(carry_volume) });
        if !ids.is_empty() {
            self.rcmd(remote::RemoteCmd::Control {
                session: dev.session_id.clone(),
                action: remote::Action::Play { ids, start_index, start_secs: start, mode: "PlayNow" },
            });
        }
        self.toast(format!("Playing on {}", dev.device_name));
    }

    // Make this device the audio output, continuing from where the other device is.
    fn use_this_device(&mut self) {
        let Some(target) = self.remote_target.clone() else { return };
        let carry_vol = self.remote_volume;
        let dev = self.devices.iter().find(|d| d.device_id == target).cloned();
        self.remote_target = None;
        self.remote_cache = None;
        self.remote_seek_pending = None;
        self.follow_block = Some(Instant::now() + Duration::from_secs(4));
        self.current = None;
        self.playing = false;
        self.position = 0.0;
        self.duration = 0.0;
        let Some(d) = dev else { return };
        let Some(item) = d.item_id.clone() else { return };
        let Some(i) = self.remote_index(&item) else {
            self.toast("That track is not in your library, so it cannot continue here");
            return;
        };
        let pos = d.position_now();
        self.rcmd(remote::RemoteCmd::Control { session: d.session_id.clone(), action: remote::Action::Stop });
        // Keep the volume that was being shown.
        self.volume = carry_vol;
        let _ = self.tx.send(AudioCommand::Volume(carry_vol));
        // Bring the queue and the shuffle / repeat settings along.
        let map = self.remote_lookup();
        let queue_paths: Vec<PathBuf> = d.queue.iter().filter_map(|id| map.get(&remote::norm(id)).cloned()).collect();
        let path = self.library.tracks[i].path.clone();
        if queue_paths.contains(&path) { self.context = queue_paths; } else { self.context.clear(); }
        self.context_key.clear();
        self.shuffle_q.clear();
        self.played.clear();
        self.shuffle = d.shuffle;
        self.repeat = d.repeat_one;
        self.repeat_all = d.repeat_all;
        self.play_index(i);
        if pos > 1.0 { self.pending_seek = Some(pos); }
        if d.paused { self.pending_pause = true; }
        self.toast("Playing on this device");
    }

    // Another device is playing audio and this one is not: show it and control it.
    fn follow(&mut self, device_id: String) {
        if self.remote_target.is_none() {
            // Drop any paused or finished local playback; the other device is now the one playing.
            if let Some(old) = self.reported.take() {
                self.rcmd(remote::RemoteCmd::Stopped { item: old, position: self.report_pos });
            }
            self.remote_gen.fetch_add(1, Ordering::SeqCst);
            let _ = self.tx.send(AudioCommand::Stop);
            self.playing = false;
            self.current = None;
            self.position = 0.0;
        }
        self.remote_target = Some(device_id);
        self.remote_missing = 0;
        self.remote_cache = None;
        self.remote_seek_pending = None;
        self.remote_hold = None;
    }

    // Keeps every device in sync: whichever device is actively playing audio is mirrored by the others.
    fn auto_follow(&mut self) {
        let active_best = self.devices.iter()
            .filter(|d| d.item_id.is_some() && d.is_audio && !d.paused)
            .max_by(|a, b| a.last_playback.cmp(&b.last_playback))
            .map(|d| d.device_id.clone());
        // When this window has just opened, also show a device that is paused on a track.
        if !self.initial_follow_done {
            self.initial_follow_done = true;
            if self.remote_target.is_none() && self.current.is_none() && !self.playing {
                let any_best = self.devices.iter()
                    .filter(|d| d.item_id.is_some() && d.is_audio)
                    .max_by(|a, b| (!a.paused, &a.last_playback).cmp(&(!b.paused, &b.last_playback)))
                    .map(|d| d.device_id.clone());
                if let Some(b) = any_best { self.follow(b); return; }
            }
        }
        let Some(best) = active_best else { return };
        match self.remote_target.clone() {
            Some(t) if t == best => {}
            Some(t) => {
                // Mirroring a device that is not playing while another one is: follow the active one.
                let t_playing = self.devices.iter().find(|d| d.device_id == t).map_or(false, |d| d.item_id.is_some() && !d.paused);
                if !t_playing { self.follow(best); }
            }
            None => {
                if !self.playing { self.follow(best); }
            }
        }
    }

    fn toggle_shuffle(&mut self) {
        if self.remote_target.is_some() {
            let on = self.remote_dev().map_or(false, |d| !d.shuffle);
            self.remote_ctl(remote::Action::Shuffle(on));
            return;
        }
        self.shuffle = !self.shuffle;
        self.shuffle_q.clear();
        // Turning shuffle on starts a fresh weighted shuffle of the whole list (only the current song is
        // left out). Turning it off continues down the list from the current song.
        if self.shuffle {
            self.played.clear();
            if let Some(c) = self.current.and_then(|i| self.library.tracks.get(i)).map(|t| t.path.clone()) { self.played.insert(c); }
        }
        self.force_report = true;
    }

    // Off -> repeat the list -> repeat this song -> off.
    fn toggle_repeat(&mut self) {
        let mode = self.repeat_mode();
        let next = (mode + 1) % 3;
        if self.remote_target.is_some() {
            self.remote_ctl(remote::Action::Repeat(next));
            return;
        }
        self.repeat_all = next == 1;
        self.repeat = next == 2;
        self.force_report = true;
    }

    // 0 = off, 1 = whole list, 2 = current song (of the device being controlled, if any).
    fn repeat_mode(&self) -> u8 {
        let (one, all) = match self.remote_dev() { Some(d) => (d.repeat_one, d.repeat_all), None => (self.repeat, self.repeat_all) };
        if one { 2 } else if all { 1 } else { 0 }
    }

    fn repeat_icon(&self) -> (&'static str, bool, &'static str) {
        match self.repeat_mode() {
            1 => ("repeat", true, "Repeat: whole list (click for this song)"),
            2 => ("repeat_one", true, "Repeat: this song (click to turn off)"),
            _ => ("repeat", false, "Repeat: off (click to repeat the list)"),
        }
    }

    // Library index of every Jellyfin track, by normalised item id (rebuilt when the library changes).
    fn ensure_remote_map(&mut self) {
        let len = self.library.tracks.len();
        if self.remote_map.as_ref().map_or(false, |m| m.0 == len) { return; }
        let mut map: HashMap<String, usize> = HashMap::new();
        if let Some(sid) = &self.remote_server {
            let pre = server::prefix(sid);
            for (i, t) in self.library.tracks.iter().enumerate() {
                let s = t.path.to_string_lossy();
                if let Some(rest) = s.strip_prefix(pre.as_str()) { map.insert(remote::norm(rest), i); }
            }
        }
        self.remote_map = Some((len, map));
    }

    fn devices_popup(&mut self, ctx: &egui::Context, bottom_pad: f32) {
        if !self.show_devices { return; }
        let screen = ctx.screen_rect();
        let w = 340.0;
        let row_h = 54.0;
        let h = 52.0 + row_h * (self.devices.len() + 1) as f32 + 40.0;
        let pos = egui::pos2(screen.right() - 14.0 - w, screen.bottom() - bottom_pad - 8.0 - h);
        let rect = egui::Rect::from_min_size(pos, egui::vec2(w, h));
        self.devices_rect = rect;

        // (device id, or None for this device; title; subtitle; selected; playing)
        let mut rows: Vec<(Option<String>, String, String, bool, bool)> = Vec::new();
        rows.push((None, "This device".to_string(), self.this_device.name.clone(), self.remote_target.is_none(), false));
        for d in &self.devices {
            let sub = match &d.item_id {
                Some(_) => format!("{} {} - {}", if d.paused { "Paused:" } else { "Playing:" }, d.title, d.artist),
                None => format!("{} (idle)", d.client),
            };
            let selected = self.remote_target.as_deref() == Some(d.device_id.as_str());
            rows.push((Some(d.device_id.clone()), d.device_name.clone(), sub, selected, d.item_id.is_some() && !d.paused));
        }
        let footer = if self.devices.is_empty() {
            "No other devices found. Open Wulfify or another Jellyfin app as the same user.".to_string()
        } else {
            self.remote_info.clone()
        };

        let mut connect: Option<String> = None;
        let mut use_here = false;
        egui::Area::new("devices_popup".into())
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .movable(false)
            .constrain(false)
            .show(ctx, |ui| {
                let (r, bg_resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click_and_drag());
                no_hand(ctx, bg_resp.id);
                ui.painter().add(glass_shape(ctx, r, 18.0));
                ui.painter().text(egui::pos2(r.left() + 18.0, r.top() + 26.0), egui::Align2::LEFT_CENTER,
                    "Play on a device", egui::FontId::proportional(16.0), crate::theme::text());
                for (i, (id, title, sub, selected, playing)) in rows.iter().enumerate() {
                    let row = egui::Rect::from_min_size(
                        egui::pos2(r.left() + 8.0, r.top() + 52.0 + row_h * i as f32),
                        egui::vec2(w - 16.0, row_h - 4.0),
                    );
                    let resp = ui.interact(row, ui.id().with(("device_row", i)), egui::Sense::click());
                    if resp.hovered() || *selected {
                        ui.painter().rect_filled(row, 10.0, egui::Color32::from_white_alpha(if *selected { 26 } else { 14 }));
                    }
                    let color = if *selected { crate::theme::accent() } else { crate::theme::text() };
                    let tp = ui.painter().with_clip_rect(row.shrink2(egui::vec2(10.0, 0.0)));
                    tp.text(egui::pos2(row.left() + 14.0, row.center().y - 9.0), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(14.5), color);
                    tp.text(egui::pos2(row.left() + 14.0, row.center().y + 10.0), egui::Align2::LEFT_CENTER, sub, egui::FontId::proportional(12.0), crate::theme::muted());
                    if *playing { ui.painter().circle_filled(egui::pos2(row.right() - 16.0, row.center().y), 4.0, crate::theme::accent()); }
                    if resp.clicked() {
                        match id {
                            Some(d) => connect = Some(d.clone()),
                            None => use_here = true,
                        }
                    }
                }
                let fr = egui::Rect::from_min_size(egui::pos2(r.left() + 18.0, r.bottom() - 34.0), egui::vec2(w - 36.0, 28.0));
                ui.painter().with_clip_rect(fr).text(fr.left_center(), egui::Align2::LEFT_CENTER, &footer, egui::FontId::proportional(11.0), crate::theme::muted());
            });

        if let Some(id) = connect {
            if self.remote_target.as_deref() != Some(id.as_str()) { self.connect_device(&id); }
            self.show_devices = false;
        } else if use_here {
            if self.remote_target.is_some() { self.use_this_device(); }
            self.show_devices = false;
        } else if ctx.input(|i| i.pointer.primary_clicked()) {
            if let Some(pp) = ctx.input(|i| i.pointer.interact_pos()) {
                if !rect.contains(pp) && !self.devices_btn.contains(pp) { self.show_devices = false; }
            }
        }
    }

    fn draw_toast(&mut self, ctx: &egui::Context, bottom_pad: f32) {
        let Some((msg, t0)) = self.toast.clone() else { return };
        if t0.elapsed() >= Duration::from_millis(3500) {
            self.toast = None;
            return;
        }
        let screen = ctx.screen_rect();
        let w = 460.0_f32.min(screen.width() - 40.0);
        // Fades and rises in, fades out at the end.
        let el = t0.elapsed().as_secs_f32();
        let a = ease_io((el / 0.18).min(1.0)).min(ease_io(((3.5 - el) / 0.35).clamp(0.0, 1.0)));
        let rise = (1.0 - ease_io((el / 0.18).min(1.0))) * 10.0;
        ctx.request_repaint();
        egui::Area::new("toast".into())
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(screen.center().x - w / 2.0, screen.bottom() - bottom_pad - 46.0 + rise))
            .interactable(false)
            .show(ctx, |ui| {
                ui.multiply_opacity(a);
                let (r, _) = ui.allocate_exact_size(egui::vec2(w, 34.0), egui::Sense::hover());
                ui.painter().add(glass_shape(ctx, r, 17.0));
                ui.painter().with_clip_rect(r.shrink2(egui::vec2(10.0, 0.0))).text(
                    r.center(), egui::Align2::CENTER_CENTER, &msg, egui::FontId::proportional(13.0), crate::theme::text());
            });
    }
}

// ---------------------------------------------------------------------------
// Track table layout, smooth seek bar, offline downloads and Jellyfin playlists.
// ---------------------------------------------------------------------------
impl WulfifyApp {
    // Column widths of the track table: (widths, content width). The last column takes what is left.
    fn table_widths(&mut self, full: f32, number_w: f32) -> ([f32; 6], f32) {
        let content_w = (full - number_w - self.dl_w - HEART_W).max(400.0);
        if self.column_widths.iter().all(|w| *w <= 0.0) {
            self.column_widths = [content_w * 0.40, content_w * 0.20, content_w * 0.10, content_w * 0.11, content_w * 0.10, content_w * 0.09];
        }
        // The user's chosen widths stay the source of truth. Only a temporary copy is scaled to fit a
        // narrow window; the saved widths are never overwritten by a resize.
        let mut widths = self.column_widths;
        let used: f32 = widths[..5].iter().sum();
        if used + 104.0 > content_w {
            let scale = ((content_w - 104.0) / used.max(1.0)).max(0.1);
            for width in &mut widths[..5] { *width *= scale; }
        }
        widths[5] = (content_w - widths[..5].iter().sum::<f32>()).max(104.0);
        (widths, content_w)
    }

    // The position shown in the seek bar and time label. Between the (infrequent) position updates it
    // moves forward with the clock, so the bar glides instead of stepping, without ever lagging behind.
    fn update_shown_pos(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.shown_tick).as_secs_f64().min(0.5);
        self.shown_tick = now;
        // Playing on another device: its reports arrive late and unevenly, so following them directly
        // made the bar jump back and forth. Run a local clock instead and steer it gently towards the
        // reported position; only a real jump (seek, new song) moves it at once.
        if self.remote_target.is_some() && !self.seek_dragging {
            let target = self.position;
            let mut clock = self.shown_pos + if self.playing { dt } else { 0.0 };
            let err = target - clock;
            if !self.playing || err.abs() > 2.5 { clock = target; }
            else { clock += err * (dt * 1.2).min(1.0); }
            if self.duration > 0.0 { clock = clock.min(self.duration); }
            self.shown_pos = clock.max(0.0);
            return;
        }
        if (self.position - self.pos_seen).abs() > 1e-4 {
            self.pos_seen = self.position;
            self.pos_seen_at = now;
        }
        if self.seek_dragging {
            self.shown_pos = self.position;
            return;
        }
        let mut est = self.pos_seen;
        if self.playing { est += now.duration_since(self.pos_seen_at).as_secs_f64(); }
        if self.duration > 0.0 { est = est.min(self.duration); }
        let diff = est - self.shown_pos;
        // Small corrections backwards are ignored so the bar never visibly steps back.
        if !(self.playing && diff < 0.0 && diff > -0.35) { self.shown_pos = est; }
    }

    // ----- offline downloads -----

    // Where a track comes from. A server track with an offline copy shows as "Downloaded", because that copy is what plays.
    fn source_of(&self, t: &Track) -> &'static str {
        if self.is_downloaded(&t.path) { "Downloaded" } else { t.source() }
    }

    fn is_downloaded(&self, p: &std::path::Path) -> bool {
        server::download_key(p).map_or(false, |k| self.downloaded.contains(&k))
    }

    fn start_download(&mut self, p: &PathBuf) -> bool {
        let Some(key) = server::download_key(p) else { return false };
        if self.downloaded.contains(&key) || self.downloading.contains(&key) { return false; }
        let Some((sid, _)) = server::split(p) else { return false };
        let Some(srv) = self.servers.iter().find(|s| s.id == sid).cloned() else { return false };
        self.downloading.insert(key);
        let _ = self.dl_tx.send((srv, p.clone(), server::download_gen()));
        true
    }

    // "Stop downloading": drops everything still queued and stops the ones in progress.
    fn stop_downloads(&mut self) {
        server::cancel_downloads();
        let left = self.downloading.len();
        self.downloading.clear();
        let done = self.dl_ok;
        self.dl_ok = 0;
        self.dl_err = 0;
        self.dl_last_err.clear();
        self.toast(if done > 0 { format!("Stopped downloading ({done} done, {left} cancelled)") } else { format!("Stopped downloading ({left} cancelled)") });
    }

    fn toggle_download(&mut self, p: &PathBuf) {
        if self.is_downloaded(p) {
            self.remove_downloads(&[p.clone()]);
        } else if self.start_download(p) {
            self.toast("Downloading for offline use...");
        }
    }

    fn download_paths(&mut self, paths: &[PathBuf]) {
        let mut n = 0;
        for p in paths {
            if self.start_download(p) { n += 1; }
        }
        if n > 0 { self.toast(format!("Downloading {n} track(s) for offline use...")); }
    }

    fn remove_downloads(&mut self, paths: &[PathBuf]) {
        let mut n = 0;
        for p in paths {
            if let Some(k) = server::download_key(p) {
                if self.downloaded.remove(&k) {
                    server::delete_download(p);
                    n += 1;
                }
            }
        }
        if n > 0 { self.toast(format!("Removed {n} download(s)")); }
    }

    fn poll_downloads(&mut self) {
        let mut any = false;
        while let Ok(server::DownloadMsg::Done { key, result, .. }) = self.dl_rx.try_recv() {
            // Finished just as the downloads were stopped: keep the file, but do not count or announce it.
            if !self.downloading.remove(&key) {
                if result.is_ok() { self.downloaded.insert(key); }
                continue;
            }
            any = true;
            match result {
                Ok(_) => {
                    self.downloaded.insert(key);
                    self.dl_ok += 1;
                }
                Err(e) => {
                    self.dl_err += 1;
                    self.dl_last_err = e;
                }
            }
        }
        if any && self.downloading.is_empty() {
            let msg = if self.dl_err == 0 {
                format!("Downloaded {} track(s) for offline use", self.dl_ok)
            } else {
                format!("Downloaded {}, {} failed: {}", self.dl_ok, self.dl_err, self.dl_last_err)
            };
            self.toast(msg);
            self.dl_ok = 0;
            self.dl_err = 0;
            self.dl_last_err.clear();
        }
    }

    // ----- Jellyfin playlists -----

    // Moves a playlist in the sidebar, keeping the open one open.
    fn move_playlist(&mut self, from: usize, to: usize) {
        let n = self.library.playlists.len();
        if from >= n || to >= n || from == to { return; }
        self.library.move_playlist(from, to);
        self.active_playlist = self.active_playlist.map(|a| {
            if a == from { to }
            else if from < to && a > from && a <= to { a - 1 }
            else if from > to && a >= to && a < from { a + 1 }
            else { a }
        });
    }

    // Saves the new order and shares it with the phone (through the server), newest change wins.
    fn playlist_order_changed(&mut self) {
        self.library.save();
        self.pl_order_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
        let mut v = self.pl_order_at.to_string();
        for p in &self.library.playlists { v.push('\n'); v.push_str(&Library::playlist_key(p)); }
        self.push_pl(server::PlaylistOp::PushPref { key: "pl|order".into(), val: v });
    }

    // Your Wrapped counts every device: puts this PC's plays on the server for each year whose count
    // changed, and fetches another device's year when its count differs from the copy kept here.
    fn sync_plays(&mut self, devs: &[(String, String)]) {
        let me = remote::machine_id();
        let own = stats::load();
        let years = stats::own_years(&own);
        let mine: HashMap<i32, usize> = devs.iter().find(|(d, _)| *d == me).map(|(_, v)| stats::parse_index(v).into_iter().collect()).unwrap_or_default();
        let index = stats::index_string("PC", &years);
        for (y, (n, body)) in &years {
            if mine.get(y) != Some(n) {
                self.push_pl(server::PlaylistOp::PushPlays { dev: me.clone(), year: *y, body: body.clone(), index: index.clone() });
            }
        }
        for (dev, v) in devs {
            if *dev == me { continue; }
            for (y, n) in stats::parse_index(v) {
                if stats::shared_count(dev, y) != n { self.push_pl(server::PlaylistOp::PullPlays { dev: dev.clone(), year: y }); }
            }
        }
    }

    fn push_pl(&mut self, op: server::PlaylistOp) {
        // While local changes are on their way to the server, a refreshed list must not overwrite them.
        if !matches!(op, server::PlaylistOp::Refresh | server::PlaylistOp::RefreshFavs | server::PlaylistOp::PullOffsets | server::PlaylistOp::PushOffset { .. } | server::PlaylistOp::PushPref { .. } | server::PlaylistOp::PushPlays { .. } | server::PlaylistOp::PullPlays { .. }) {
            self.pl_hold_until = Instant::now() + Duration::from_secs(8);
        }
        if let Some(s) = self.servers.iter().find(|s| s.kind == server::Kind::Jellyfin).cloned() {
            let _ = self.pl_op_tx.send((s, op));
        }
    }

    // Sends a like or unlike of a server song to Jellyfin so the other devices pick it up.
    fn push_fav(&mut self, path: &std::path::Path) {
        if let Some(item) = self.sync_item(path) {
            let on = self.library.liked.contains_key(path);
            // For a while the server may still answer with the old state; that must not undo this change.
            self.fav_recent.insert(path.to_path_buf(), Instant::now());
            self.push_pl(server::PlaylistOp::Fav { item, on });
        }
    }

    fn pl_items(&self, paths: &[PathBuf]) -> Vec<String> {
        paths.iter().filter_map(|p| self.sync_item(p)).collect()
    }

    fn pl_key(&self, pi: usize) -> Option<server::PlKey> {
        let p = self.library.playlists.get(pi)?;
        if p.remote_server.is_empty() { return None; }
        Some(server::PlKey { name: p.remote_name.clone(), remote_id: p.remote_id.clone() })
    }

    // Creates the playlist on Jellyfin (with the tracks it already has that are on that server).
    fn push_playlist_create(&mut self, pi: usize) {
        let Some(sid) = self.remote_server.clone() else { return };
        let Some(p) = self.library.playlists.get(pi) else { return };
        if !p.remote_server.is_empty() { return; }
        let name = p.name.trim().to_string();
        if name.is_empty() { return; }
        let tracks = p.tracks.clone();
        let items = self.pl_items(&tracks);
        if let Some(p) = self.library.playlists.get_mut(pi) {
            p.remote_server = sid;
            p.remote_name = name.clone();
        }
        self.push_pl(server::PlaylistOp::Create { name, items });
        self.library.save();
    }

    fn push_playlist_add(&mut self, pi: usize, added: Vec<PathBuf>) {
        let linked = self.library.playlists.get(pi).map_or(false, |p| !p.remote_server.is_empty());
        if !linked {
            // A playlist that is still being named is created when the name is confirmed.
            let naming = self.rename_playlist && self.active_playlist == Some(pi);
            if !naming { self.push_playlist_create(pi); }
            return;
        }
        let Some(key) = self.pl_key(pi) else { return };
        let items = self.pl_items(&added);
        if !items.is_empty() { self.push_pl(server::PlaylistOp::Add { key, items }); }
    }

    fn push_playlist_remove(&mut self, pi: usize, removed: Vec<PathBuf>) {
        let Some(key) = self.pl_key(pi) else { return };
        let items = self.pl_items(&removed);
        if !items.is_empty() { self.push_pl(server::PlaylistOp::Remove { key, items }); }
    }

    fn push_playlist_delete(&mut self, pi: usize) {
        let Some(key) = self.pl_key(pi) else { return };
        self.push_pl(server::PlaylistOp::Delete { key });
    }

    fn push_playlist_rename(&mut self, pi: usize) {
        let Some(p) = self.library.playlists.get(pi) else { return };
        let name = p.name.trim().to_string();
        if name.is_empty() { return; }
        if p.remote_server.is_empty() {
            self.push_playlist_create(pi);
            return;
        }
        if name != p.remote_name {
            let key = server::PlKey { name: p.remote_name.clone(), remote_id: p.remote_id.clone() };
            if let Some(p) = self.library.playlists.get_mut(pi) { p.remote_name = name.clone(); }
            self.push_pl(server::PlaylistOp::Rename { key, new_name: name });
            self.library.save();
        }
    }

    fn poll_playlists(&mut self) {
        // Pick up playlists created or changed elsewhere (other devices, the Jellyfin web UI).
        if self.remote_tx.is_some() && self.last_pl_refresh.elapsed() > Duration::from_secs(300) {
            self.last_pl_refresh = Instant::now();
            self.push_pl(server::PlaylistOp::Refresh);
        }
        while let Ok(msg) = self.pl_rx.try_recv() {
            match msg {
                server::PlaylistMsg::Remote { server_id, playlists } => {
                    if Instant::now() < self.pl_hold_until {
                        // Local edits are still being sent; look again shortly.
                        self.last_pl_refresh = Instant::now().checked_sub(Duration::from_secs(296)).unwrap_or_else(Instant::now);
                        continue;
                    }
                    let active = self.active_playlist
                        .and_then(|i| self.library.playlists.get(i))
                        .map(|p| (p.remote_id.clone(), p.name.clone()));
                    let prefix = server::prefix(&server_id);
                    if self.library.merge_remote_playlists(&server_id, &prefix, playlists) {
                        self.active_playlist = active.and_then(|(rid, name)| {
                            self.library.playlists.iter().position(|p| (!rid.is_empty() && p.remote_id == rid) || p.name == name)
                        });
                        self.library.save();
                    }
                }
                server::PlaylistMsg::Offsets { mut map, order, devs } => {
                    self.sync_plays(&devs);
                    // The phone (or another PC) changed the playlist order more recently than this PC.
                    if let Some(o) = order {
                        let mut lines = o.lines();
                        let at = lines.next().and_then(|x| x.trim().parse::<i64>().ok()).unwrap_or(0);
                        if at > self.pl_order_at && self.pl_drag.is_none() {
                            let keys: Vec<String> = lines.map(|x| x.to_string()).filter(|x| !x.is_empty()).collect();
                            let active = self.active_playlist.and_then(|i| self.library.playlists.get(i)).map(Library::playlist_key);
                            if self.library.apply_playlist_order(&keys) {
                                self.active_playlist = active.and_then(|k| self.library.playlists.iter().position(|p| Library::playlist_key(p) == k));
                                self.library.save();
                            }
                            self.pl_order_at = at;
                        }
                    }
                    self.phone_discord = map.remove("dc|phone").map_or(false, |v| v > 0.5);
                    // Share this PC's Discord application ID and ImgBB key with the phone (only when changed).
                    let dc = (self.discord_client.trim().to_string(), self.discord_imgbb.trim().to_string());
                    if dc != self.dc_shared && !dc.0.is_empty() {
                        self.dc_shared = dc.clone();
                        self.push_pl(server::PlaylistOp::PushPref { key: "dc|client".into(), val: dc.0 });
                        self.push_pl(server::PlaylistOp::PushPref { key: "dc|imgbb".into(), val: dc.1 });
                    }
                    // The server's lyric offsets win; ones only this device has are sent up once.
                    let mut changed = false;
                    for (k, v) in &map {
                        if self.lyrics_offsets.get(k).map_or(true, |o| (o - v).abs() > 0.001) {
                            self.lyrics_offsets.insert(k.clone(), *v);
                            changed = true;
                        }
                    }
                    let mine: Vec<(String, f64)> = self.lyrics_offsets.iter()
                        .filter(|(k, v)| k.starts_with("lo|") && !map.contains_key(*k) && v.abs() > 0.001)
                        .map(|(k, v)| (k.clone(), *v)).collect();
                    for (k, v) in mine { self.push_pl(server::PlaylistOp::PushOffset { key: k, val: v }); }
                    if changed {
                        settings::save_offsets(&self.lyrics_offsets);
                        if !self.lyrics_key.is_empty() {
                            if let Some(v) = self.lyrics_offsets.get(&self.lyrics_key) { self.lyrics_offset = *v; }
                        }
                    }
                }
                server::PlaylistMsg::Favorites { server_id, ids } => {
                    if Instant::now() < self.pl_hold_until {
                        self.last_pl_refresh = Instant::now().checked_sub(Duration::from_secs(296)).unwrap_or_else(Instant::now);
                        continue;
                    }
                    let prefix = server::prefix(&server_id);
                    let fav: HashSet<String> = ids.iter().map(|i| remote::norm(i)).collect();
                    let seeded_key = format!("__favs_seeded_{server_id}");
                    let seeded = self.lyrics_offsets.contains_key(&seeded_key);
                    let mut mine: Vec<(PathBuf, String)> = Vec::new();
                    for t in &self.library.tracks {
                        let s = t.path.to_string_lossy();
                        if let Some(rest) = s.strip_prefix(prefix.as_str()) {
                            mine.push((t.path.clone(), rest.to_string()));
                        }
                    }
                    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
                    let mut changed = false;
                    let mut to_push: Vec<String> = Vec::new();
                    self.fav_recent.retain(|_, t| t.elapsed() < Duration::from_secs(90));
                    for (path, item) in mine {
                        if self.fav_recent.get(&path).map_or(false, |t| t.elapsed() < Duration::from_secs(45)) { continue; }
                        let is_fav = fav.contains(&remote::norm(&item));
                        let liked = self.library.liked.contains_key(&path);
                        if is_fav && !liked {
                            self.library.liked.insert(path, stamp);
                            changed = true;
                        } else if !is_fav && liked {
                            if seeded {
                                self.library.liked.remove(&path);
                                changed = true;
                            } else {
                                to_push.push(item);
                            }
                        }
                    }
                    if changed { self.library.save(); }
                    // The first time, likes that only exist here are sent to the server instead of removed.
                    for item in to_push {
                        self.push_pl(server::PlaylistOp::Fav { item, on: true });
                    }
                    if !seeded {
                        self.lyrics_offsets.insert(seeded_key, 1.0);
                        settings::save_offsets(&self.lyrics_offsets);
                    }
                }
                server::PlaylistMsg::Plays { dev, year, body } => {
                    // Another device's plays for a year: kept here, then counted in Your Wrapped.
                    stats::save_shared(&dev, year, &body);
                    self.plays_dirty_log = true;
                }
                server::PlaylistMsg::Created { server_id, name, id } => {
                    if let Some(p) = self.library.playlists.iter_mut().find(|p| p.remote_id.is_empty() && p.remote_name.eq_ignore_ascii_case(&name)) {
                        p.remote_id = id;
                        p.remote_server = server_id;
                    }
                    self.library.save();
                }
                server::PlaylistMsg::CreateFailed { name, err } => {
                    if let Some(p) = self.library.playlists.iter_mut().find(|p| p.remote_id.is_empty() && p.remote_name.eq_ignore_ascii_case(&name)) {
                        p.remote_server.clear();
                        p.remote_name.clear();
                    }
                    self.library.save();
                    self.toast(format!("Could not create the playlist on Jellyfin: {err}"));
                }
                server::PlaylistMsg::Failed(e) => self.toast(format!("Jellyfin playlist update failed: {e}")),
            }
        }
    }

    // Clicking a track in the remote device's queue: play it now and drop it from where it was in the queue.
    fn queue_click_remote(&mut self, p: &PathBuf) {
        let Some(item) = self.sync_item(p) else {
            self.toast("Only tracks from your Jellyfin server can play on another device");
            return;
        };
        let Some(d) = self.remote_dev().cloned() else { return };
        let cur = d.item_id.as_ref().map(|x| remote::norm(x));
        let skip = cur.as_ref().and_then(|c| d.queue.iter().position(|q| &remote::norm(q) == c)).map(|x| x + 1).unwrap_or(0);
        let want = remote::norm(&item);
        let mut ids = vec![item];
        for q in d.queue.iter().skip(skip) {
            if remote::norm(q) != want { ids.push(q.clone()); }
        }
        self.remote_hold = None;
        self.rcmd(remote::RemoteCmd::Control {
            session: d.session_id.clone(),
            action: remote::Action::Play { ids, start_index: 0, start_secs: 0.0, mode: "PlayNow" },
        });
    }
}

// ---------------------------------------------------------------------------
// Mixing (silence skipping, crossfade), loudness levelling, settings and lyrics view.
// ---------------------------------------------------------------------------
impl WulfifyApp {
    // Loudness gain for a track: 1.0 until it has been analysed (or when levelling is off).
    fn gain_for(&self, key: &str) -> f32 {
        if !self.normalize { return 1.0; }
        self.analysis.get(key).map_or(1.0, |a| a.gain(self.target_lufs))
    }

    fn current_key(&self) -> Option<String> {
        self.current.and_then(|i| self.library.tracks.get(i)).map(|t| t.path.to_string_lossy().to_string())
    }

    // Applies the current loudness settings to the track that is playing right now.
    fn apply_gain_now(&mut self) {
        if self.remote_target.is_some() { return; }
        if let Some(k) = self.current_key() {
            let g = self.gain_for(&k);
            let _ = self.tx.send(AudioCommand::Gain(g));
        }
    }

    fn poll_analysis(&mut self) {
        while let Ok((key, a)) = self.analysis_rx.try_recv() {
            self.analysis.insert(key.clone(), a);
            self.analysis_dirty = true;
            if self.remote_target.is_none() && self.current_key().as_deref() == Some(key.as_str()) {
                let g = self.gain_for(&key);
                let _ = self.tx.send(AudioCommand::Gain(g));
            }
        }
        if self.analysis_dirty && self.analysis_saved.elapsed() > Duration::from_secs(10) {
            analysis::save_cache(&self.analysis);
            self.analysis_dirty = false;
            self.analysis_saved = Instant::now();
        }
    }

    fn poll_preload(&mut self) {
        while let Ok(m) = self.preload_rx.try_recv() {
            match m {
                PreloadMsg::Ready { path, file } => {
                    if let Some(p) = self.preload.as_mut() {
                        if p.path == path {
                            p.file = Some(file);
                            p.ready = true;
                        }
                    }
                }
                PreloadMsg::Failed(path) => {
                    // Kept (not ready) so it is not retried over and over; the normal end-of-track flow takes over.
                    if let Some(p) = self.preload.as_mut() {
                        if p.path == path { p.ready = false; }
                    }
                }
            }
        }
    }

    // The track that will play after the current one, without changing any queue state.
    fn peek_next(&mut self) -> Option<usize> {
        for p in self.queue.iter() {
            if let Some(i) = self.index_of(p) { return Some(i); }
        }
        let cur_path = self.current.and_then(|i| self.library.tracks.get(i)).map(|t| t.path.clone())?;
        if self.context.is_empty() {
            let cur = self.current?;
            return if cur + 1 < self.library.tracks.len() { Some(cur + 1) } else { None };
        }
        if self.shuffle {
            self.played.insert(cur_path);
            if self.shuffle_q.is_empty() { self.refill_shuffle(); }
            return self.shuffle_q.iter().find_map(|p| self.index_of(p));
        }
        let pos = self.context.iter().position(|p| *p == cur_path);
        let next_pos = match pos {
            Some(p) if p + 1 < self.context.len() => p + 1,
            Some(_) => return None,
            None => 0,
        };
        let path = self.context[next_pos].clone();
        self.index_of(&path)
    }

    // Downloads (or reads) the next track and analyses it ahead of time.
    fn start_preload(&mut self) {
        let Some(next) = self.peek_next() else { return };
        let Some(path) = self.library.tracks.get(next).map(|t| t.path.clone()) else { return };
        let remote = server::is_remote(&path);
        let srv = if remote { server::find(&self.servers, &path).cloned() } else { None };
        if remote && srv.is_none() { return; }
        let key = path.to_string_lossy().to_string();
        let do_analysis = !self.analysis.contains_key(&key);
        self.preload = Some(Preload { path: path.clone(), file: None, ready: false });
        let (ptx, atx) = (self.preload_tx.clone(), self.analysis_tx.clone());
        std::thread::spawn(move || {
            let file = match &srv {
                Some(s) => server::fetch_file(s, &path),
                None => Ok(path.clone()),
            };
            match file {
                Ok(f) => {
                    if do_analysis {
                        if let Some(a) = analysis::analyze(&f) { let _ = atx.send((key, a)); }
                    }
                    let _ = ptx.send(PreloadMsg::Ready { path, file: f });
                }
                Err(_) => { let _ = ptx.send(PreloadMsg::Failed(path)); }
            }
        });
    }

    // Moves on to the next track at the right moment: where the audible part of the song ends (when
    // silence skipping is on) and, with crossfade on, early enough to blend into the next song.
    fn mix_tick(&mut self) {
        if !(self.crossfade_on || self.skip_silence) { return; }
        if self.remote_target.is_some() || !self.playing || self.repeat || self.mix_done { return; }
        let Some(cur) = self.current else { return };
        let Some(key) = self.library.tracks.get(cur).map(|t| t.path.to_string_lossy().to_string()) else { return };
        if self.await_ready { return; }
        let an = self.analysis.get(&key).copied();
        let dur = if self.duration > 1.0 { self.duration } else { an.map_or(0.0, |a| a.dur) };
        if dur < 8.0 { return; }
        // An analysis that says most of the song is silent is not trusted (it would skip the song at once).
        let end_at = if self.skip_silence { an.map_or(dur, |a| if a.end < dur * 0.5 { dur } else { a.end.min(dur) }) } else { dur };
        let fade = if self.crossfade_on { self.crossfade_secs as f64 } else { 0.08 };
        let fade = fade.min(end_at * 0.4).max(0.05);
        let trigger = end_at - fade;
        let pos = self.shown_pos;
        if pos < 0.5 { return; }

        // Fetch the next track a little ahead of time.
        if self.preload.is_none() && pos >= trigger - 25.0 { self.start_preload(); }
        if pos < trigger { return; }
        if self.preload.is_none() { return; }
        let ready = self.preload.as_ref().map_or(false, |p| p.ready);
        // Still downloading: keep playing and switch without a fade at the end of the audible part.
        if !ready && pos < end_at - 0.05 { return; }

        self.mix_done = true;
        let Some(next) = self.next_target(self.repeat_all) else { return };
        let pre = self.preload.take();
        if let Some(p) = pre {
            if p.ready && self.index_of(&p.path) == Some(next) {
                let nkey = p.path.to_string_lossy().to_string();
                let gain = self.gain_for(&nkey);
                if let Some(file) = p.file {
                    self.pending_mix = Some(PendingMix { path: file, gain, fade: Duration::from_secs_f64(fade) });
                }
            }
        }
        self.play_nav(next);
    }

    // Settings > Style: background, panel see-through amount and every colour, with a reset.
    fn style_tab(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let before = theme::get();
        let mut t = before;
        ui.checkbox(&mut self.flow_bg, "Flowing glass background");
        ui.label(egui::RichText::new("Swaps the background picture for flowing light in the two colours below, with the panels as see-through glass over it. Light on the computer: it only moves while Wulfify is on screen.").size(12.0).color(theme::muted()));
        ui.add_space(10.0);
        ui.label(egui::RichText::new("Background picture").strong().family(bold_family()));
        ui.label(egui::RichText::new(format!("Used when the flowing background is off. {}", images::BG_MIN)).size(12.0).color(theme::muted()));
        ui.horizontal(|ui| {
            if ui.button("Choose picture...").clicked() {
                match images::pick_and_import("background") {
                    Some(Ok(p)) => { self.bg_image = p; }
                    Some(Err(e)) => self.toast(e),
                    None => {}
                }
            }
            if !self.bg_image.is_empty() {
                if ui.button("Use default picture").clicked() { images::forget("background"); self.bg_image.clear(); }
                // Only the size is needed here, so read it from the file's header (loading the picture
                // again just for this kept a second full-size copy in graphics memory).
                let dim_id = egui::Id::new(("bg_dims", self.bg_image.clone()));
                let dims = match ctx.data(|d| d.get_temp::<Option<(u32, u32)>>(dim_id)) {
                    Some(d) => d,
                    None => { let d = image::image_dimensions(&self.bg_image).ok(); ctx.data_mut(|m| m.insert_temp(dim_id, d)); d }
                };
                if let Some((w, h)) = dims {
                    ui.label(egui::RichText::new(format!("{w} x {h}")).size(12.0).color(theme::dimmed()));
                }
            }
        });
        ui.add_space(10.0);
        let mut see_through = 100.0 - t.container_alpha as f32 / 255.0 * 100.0;
        ui.add(egui::Slider::new(&mut see_through, 0.0..=100.0).step_by(1.0).suffix(" %").text("Panel transparency"));
        t.container_alpha = ((100.0 - see_through) / 100.0 * 255.0).round().clamp(0.0, 255.0) as u8;
        ui.label(egui::RichText::new("How much of the background shows through the panels: 0 % is solid, 100 % is clear.").size(12.0).color(theme::muted()));
        ui.add_space(6.0);
        let mut frost = t.frost as f32;
        ui.add(egui::Slider::new(&mut frost, 0.0..=100.0).step_by(1.0).suffix(" %").text("Frost"));
        t.frost = frost.round().clamp(0.0, 100.0) as u8;
        ui.label(egui::RichText::new("How blurred the picture background looks through the panels: 0 % is clear glass (the picture stays sharp), 100 % is heavily frosted. Only used with a picture background, not the flowing one.").size(12.0).color(theme::muted()));
        ui.add_space(10.0);
        ui.label(egui::RichText::new("Colours").strong().family(bold_family()));
        let row = |ui: &mut egui::Ui, label: &str, hint: &str, c: &mut [u8; 3]| {
            ui.horizontal(|ui| {
                let mut col = egui::Color32::from_rgb(c[0], c[1], c[2]);
                if egui::color_picker::color_edit_button_srgba(ui, &mut col, egui::color_picker::Alpha::Opaque).changed() {
                    *c = [col.r(), col.g(), col.b()];
                }
                ui.label(label);
                ui.label(egui::RichText::new(hint).size(11.5).color(theme::muted()));
            });
        };
        // Colours with a see-through amount (the picker shows an extra slider for it).
        let row_a = |ui: &mut egui::Ui, label: &str, hint: &str, c: &mut [u8; 4]| {
            ui.horizontal(|ui| {
                let mut col = egui::Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
                if egui::color_picker::color_edit_button_srgba(ui, &mut col, egui::color_picker::Alpha::OnlyBlend).changed() {
                    *c = egui::Rgba::from(col).to_srgba_unmultiplied();
                }
                ui.label(label);
                ui.label(egui::RichText::new(hint).size(11.5).color(theme::muted()));
            });
        };
        egui::Grid::new("style_colours").num_columns(1).spacing([8.0, 6.0]).show(ui, |ui| {
            row(ui, "Text", "titles, labels and icons", &mut t.text); ui.end_row();
            row(ui, "Muted", "artists, hints and secondary text", &mut t.muted); ui.end_row();
            row(ui, "Dimmed", "idle icons and the faintest text", &mut t.dimmed); ui.end_row();
            row(ui, "Accent", "playing song, active buttons, selection", &mut t.accent); ui.end_row();
            row(ui, "Highlight", "end of the seek and volume bars", &mut t.highlight); ui.end_row();
            row(ui, "Controls", "rails, borders, buttons and hover (the greys)", &mut t.controls); ui.end_row();
            row(ui, "Panels", "colour of the panel tint", &mut t.container); ui.end_row();
            row(ui, "Borders", "thin outline of panels, menus and dialogs", &mut t.border); ui.end_row();
            row(ui, "Player buttons", "play / pause, previous, next; shuffle and repeat while off", &mut t.buttons); ui.end_row();
            row_a(ui, "Hovered row", "song under the mouse (also sidebar and queue)", &mut t.row_hover); ui.end_row();
            row_a(ui, "Selected row", "selected songs; the playing song uses a lighter version", &mut t.row_selected); ui.end_row();
            row(ui, "Flow colour 1", "flowing background", &mut t.flow1); ui.end_row();
            row(ui, "Flow colour 2", "flowing background", &mut t.flow2); ui.end_row();
        });
        ui.add_space(8.0);
        if ui.button("Reset style to defaults").clicked() { t = theme::Theme::DEFAULT; }
        if t != before {
            theme::set(t);
            apply_theme(ctx);
            ctx.request_repaint();
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings { return; }
        let mut open = true;
        let before = (self.normalize, self.target_lufs);
        let split_before = self.no_split.clone();
        let mut refresh_artists = false;
        // Fits any window size: never taller or wider than the window, and the tab's contents scroll
        // when they don't fit (the tabs stay at the top).
        let screen = ctx.screen_rect();
        let max_w = (screen.width() - 32.0).max(200.0);
        let max_h = (screen.height() - 48.0).max(160.0);
        let win_w = 460.0_f32.min(max_w);
        egui::Window::new("Settings").open(&mut open).collapsible(false).resizable(false)
            .constrain(true)
            .default_width(win_w)
            .max_width(max_w)
            .max_height(max_h)
            .show(ctx, |ui| {
            ui.set_width(win_w - 16.0);
            egui::ScrollArea::horizontal().id_salt("settings_tabs").auto_shrink([false, true]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, name) in ["Mixing", "Sound", "Library", "App", "Style"].iter().enumerate() {
                        if ui.selectable_label(self.settings_tab == i, *name).clicked() { self.settings_tab = i; }
                    }
                });
            });
            ui.separator();
            ui.add_space(4.0);
            // Room left under the window's title bar and the tabs.
            let body_h = (max_h - 80.0).max(80.0);
            egui::ScrollArea::vertical().id_salt(("settings_body", self.settings_tab)).max_height(body_h).auto_shrink([false, true]).show(ui, |ui| {
            ui.set_width(ui.available_width() - 8.0);
            match self.settings_tab {
                0 => {
                    ui.checkbox(&mut self.skip_silence, "Skip silence at the end of songs");
                    ui.label(egui::RichText::new("The next song starts as soon as the audible part of a song is over. Each song is analysed the first time it plays.").size(12.0).color(crate::theme::muted()));
                    ui.add_space(12.0);
                    ui.checkbox(&mut self.crossfade_on, "Crossfade between songs");
                    ui.add_enabled(self.crossfade_on, egui::Slider::new(&mut self.crossfade_secs, 1.0..=12.0).step_by(0.5).suffix(" s").text("Crossfade length"));
                    ui.label(egui::RichText::new("The end of a song fades out while the next one fades in. Long songs and short songs are both handled; very short songs get a shorter fade.").size(12.0).color(crate::theme::muted()));
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("Beat-matched DJ-style mixing is not included: it needs tempo detection and time-stretching, which this audio setup does not provide.").size(11.0).color(crate::theme::muted()));
                }
                1 => {
                    ui.checkbox(&mut self.normalize, "Play all songs at the same volume");
                    ui.add_enabled(self.normalize, egui::Slider::new(&mut self.target_lufs, -23.0..=-9.0).step_by(1.0).suffix(" LUFS").text("Target loudness"));
                    ui.label(egui::RichText::new("Each song is measured once (EBU R128 loudness) and played louder or quieter to match the target. Louder targets leave less headroom, so very quiet songs may not reach it. A higher number means louder overall.").size(12.0).color(crate::theme::muted()));
                }
                2 => {
                    ui.label("Artist names that contain a comma (one per line). These are not split into separate artists:");
                    ui.add(egui::TextEdit::multiline(&mut self.no_split).desired_rows(4).desired_width(f32::INFINITY));
                    ui.label(egui::RichText::new("Artists in the tags are separated by commas, for example \"Eminem, Dr Dre, 50 Cent\".").size(12.0).color(crate::theme::muted()));
                    ui.add_space(10.0);
                    if ui.button("Fetch artist images again").clicked() { refresh_artists = true; }
                }
                4 => { self.style_tab(ctx, ui); }
                _ => {
                    ui.checkbox(&mut self.close_to_tray, "Close to tray instead of quitting");
                    ui.label(egui::RichText::new("The close button hides Wulfify in the tray and the music keeps playing. Click the tray icon to bring it back; right-click it to quit.").size(12.0).color(crate::theme::muted()));
                    ui.add_space(10.0);
                    ui.checkbox(&mut self.island_on, "Show the island at the top of the screen");
                    ui.label(egui::RichText::new("A small now-playing pill on the primary monitor. Hover it for controls. It hides while paused and while a fullscreen app is in front.").size(12.0).color(crate::theme::muted()));
                    ui.add_space(6.0);
                    ui.checkbox(&mut self.island_over_fs, "Keep the island over fullscreen games and apps");
                    ui.label(egui::RichText::new("Stays on top of borderless and fullscreen windows without taking focus from them, so the game keeps running as the active app. Games in exclusive fullscreen draw over everything, so it cannot show there; use borderless (or windowed fullscreen) in the game's settings. The hotkey and right-click still hide it.").size(12.0).color(crate::theme::muted()));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label("Hide / show hotkey");
                        let before = self.island_hotkey;
                        egui::ComboBox::from_id_salt("island_hotkey").selected_text(hotkey::CHOICES.get(self.island_hotkey).copied().unwrap_or("Off")).show_ui(ui, |ui| {
                            for (i, name) in hotkey::CHOICES.iter().enumerate() { ui.selectable_value(&mut self.island_hotkey, i, *name); }
                        });
                        if before != self.island_hotkey { self.hotkey_failed = !self.hotkeys.apply(self.island_hotkey); }
                        if self.island.user_hidden && ui.button("Show island").clicked() { self.toggle_island_hidden(); }
                    });
                    if self.hotkey_failed { ui.label(egui::RichText::new("That combination is already used by another program. Pick a different one.").size(12.0).color(egui::Color32::from_rgb(255, 120, 120))); }
                    ui.label(egui::RichText::new("Right-clicking the island also hides it, so you can click whatever is underneath (browser tabs and so on).").size(12.0).color(crate::theme::muted()));
                    ui.add_space(14.0);
                    self.integrations_settings(ui);
                    self.youtube_settings(ui);
                }
            }
            });
        });
        if !open { self.show_settings = false; }
        if before != (self.normalize, self.target_lufs) { self.apply_gain_now(); }
        if split_before != self.no_split { self.browse_cache = None; }
        if refresh_artists { self.refresh_artist_images(true); }
    }

    // Lyrics fill the page like any other page: in the same rounded container, between the sidebar and the queue.
    fn lyrics_view(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        ui.painter().add(glass_shape(ctx, rect, 20.0));
        let state = self.lyrics_state.clone();
        let (pos, offset, font) = (self.shown_pos, self.lyrics_offset, self.lyrics_font);
        let mut seek: Option<f64> = None;
        let (mut retry, mut close, mut toggle_settings) = (false, false, false);
        let mut last_idx = self.last_lyric_idx;
        let mut gear_rect = self.lyrics_gear;
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(36.0, 22.0))), |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("X").on_hover_text("Close lyrics").clicked() { close = true; }
                    ui.add_space(6.0);
                    let g = flat_icon_button(ui, "settings", 30.0).on_hover_text("Lyrics settings");
                    gear_rect = g.rect;
                    if g.clicked() { toggle_settings = true; }
                });
            });
            ui.add_space(8.0);
            match &state {
                lyrics::State::Idle => { ui.label(egui::RichText::new("Play a track to see its lyrics.").color(crate::theme::muted())); }
                lyrics::State::Loading => { ui.label(egui::RichText::new("Searching for lyrics...").color(crate::theme::muted())); }
                lyrics::State::NotFound => {
                    ui.label(egui::RichText::new("No lyrics found for this track.").color(crate::theme::muted()));
                    if ui.button("Retry").clicked() { retry = true; }
                }
                lyrics::State::Error(e) => {
                    ui.label(egui::RichText::new(format!("Lyrics lookup failed: {e}")).color(crate::theme::muted()));
                    if ui.button("Retry").clicked() { retry = true; }
                }
                lyrics::State::Plain(text) => {
                    ui.label(egui::RichText::new("Synced lyrics not available, showing plain lyrics.").size(11.0).color(crate::theme::muted()));
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                            ui.add_space(16.0);
                            for line in text.lines() {
                                if line.trim().is_empty() { ui.add_space(font * 0.8); continue; }
                                ui.add(egui::Label::new(egui::RichText::new(line).size(font).color(crate::theme::text())).halign(egui::Align::Center));
                                ui.add_space(font * 0.25);
                            }
                            ui.add_space(200.0);
                        });
                    });
                }
                lyrics::State::Synced(lines) => {
                    // Drawn by hand so it moves smoothly:
                    // - every line has a fixed slot (tall enough for its enlarged size), so a line growing or
                    //   shrinking never pushes the others around;
                    // - text is always laid out at the large size and scaled down as a picture, so the size
                    //   change is perfectly smooth instead of stepping through font sizes;
                    // - the view glides to the current line in a fixed 0.55 s ease (no creeping tail), and
                    //   lines are placed at fractions of a pixel so the motion has no pixel steps.
                    let cur = lines.iter().rposition(|l| l.t + offset <= pos);
                    let area = ui.available_rect_before_wrap();
                    let resp = ui.allocate_rect(area, egui::Sense::hover());
                    let painter = ui.painter_at(area);
                    let fam = bold_family();
                    let big = font * 1.18;
                    let gap = font * 0.6;
                    let wrap_w = (area.width() - 48.0).max(120.0);
                    let layout = |text: &str, color: egui::Color32| {
                        let mut job = egui::text::LayoutJob::single_section(text.to_string(), egui::TextFormat { font_id: egui::FontId::new(big, fam.clone()), color, ..Default::default() });
                        job.halign = egui::Align::Center;
                        job.wrap.max_width = wrap_w;
                        ctx.fonts(|f| f.layout_job(job))
                    };
                    let text_of = |l: &lyrics::Line| if l.text.is_empty() { "...".to_string() } else { l.text.clone() };
                    let mut slots: Vec<(f32, f32)> = Vec::with_capacity(lines.len());
                    let mut y = 0.0_f32;
                    for l in lines.iter() {
                        let h = layout(&text_of(l), egui::Color32::WHITE).size().y;
                        slots.push((y, h));
                        y += h + gap;
                    }
                    let anchor = area.top() + area.height() * 0.38;
                    let target = cur.map(|c| slots[c].0 + slots[c].1 / 2.0).unwrap_or(0.0);
                    let now = Instant::now();
                    const GLIDE: f32 = 0.55;
                    if resp.hovered() {
                        let dy = ctx.input(|i| i.smooth_scroll_delta.y);
                        if dy.abs() > 0.1 {
                            self.lyric_scroll = (self.lyric_scroll - dy).clamp(0.0, y.max(0.0));
                            self.lyric_from = self.lyric_scroll;
                            self.lyric_to = self.lyric_scroll;
                            self.lyric_manual_until = now + Duration::from_secs(3);
                        }
                    }
                    let mut animating = false;
                    if now >= self.lyric_manual_until {
                        if (target - self.lyric_to).abs() > 0.5 {
                            // A new line (or a seek): glide from where the view is now.
                            self.lyric_from = self.lyric_scroll;
                            self.lyric_to = target;
                            self.lyric_glide_at = now;
                            if (target - self.lyric_from).abs() > area.height() * 1.5 { self.lyric_from = target; }
                        }
                        let k = (now.duration_since(self.lyric_glide_at).as_secs_f32() / GLIDE).min(1.0);
                        let e = if k < 0.5 { 4.0 * k * k * k } else { 1.0 - (-2.0 * k + 2.0).powi(3) / 2.0 };
                        self.lyric_scroll = self.lyric_from + (self.lyric_to - self.lyric_from) * e;
                        if k < 1.0 { animating = true; }
                    }
                    let ppp = ctx.pixels_per_point();
                    let mut opts = ctx.tessellation_options(|o| *o);
                    opts.round_text_to_pixels = false;
                    let mut tess = egui::epaint::Tessellator::new(ppp, opts, ctx.fonts(|f| f.font_image_size()), Vec::new());
                    let mut word_sync = false;
                    for (i, l) in lines.iter().enumerate() {
                        let (top, h) = slots[i];
                        let cy = anchor + (top + h / 2.0 - self.lyric_scroll);
                        let is_cur = Some(i) == cur;
                        if cy + h < area.top() - 40.0 || cy - h > area.bottom() + 40.0 {
                            ctx.animate_value_with_time(egui::Id::new(("lyric_ease", i)), if is_cur { 1.0 } else { 0.0 }, 0.0);
                            continue;
                        }
                        let lin = ctx.animate_value_with_time(egui::Id::new(("lyric_ease", i)), if is_cur { 1.0 } else { 0.0 }, 0.45);
                        if lin > 0.001 && lin < 0.999 { animating = true; }
                        let e = lin * lin * (3.0 - 2.0 * lin);
                        let scale = (font + (big - font) * e) / big;
                        let edge = ((cy - area.top()) / 70.0).min((area.bottom() - cy) / 70.0).clamp(0.0, 1.0);
                        let mix = |k: f32| {
                            let c = |m: u8| (m as f32 + (255.0 - m as f32) * k) as u8;
                            egui::Color32::from_rgb(c(crate::theme::muted().r()), c(crate::theme::muted().g()), c(crate::theme::muted().b())).gamma_multiply(0.35 + 0.65 * edge)
                        };
                        let galley = if is_cur && !l.words.is_empty() {
                            word_sync = true;
                            let mut job = egui::text::LayoutJob::default();
                            job.halign = egui::Align::Center;
                            job.wrap.max_width = wrap_w;
                            for w in &l.words {
                                let k = ((pos - (w.t + offset)) / w.d.max(0.12)).clamp(0.0, 1.0) as f32;
                                job.append(&w.text, 0.0, egui::TextFormat { font_id: egui::FontId::new(big, fam.clone()), color: mix(0.35 * e + 0.65 * k), ..Default::default() });
                            }
                            ctx.fonts(|f| f.layout_job(job))
                        } else {
                            layout(&text_of(l), mix(e))
                        };
                        let gsize = galley.size();
                        let hit = egui::Rect::from_center_size(egui::pos2(area.center().x, cy), egui::vec2((gsize.x * scale).max(40.0), h + gap * 0.5)).intersect(area);
                        let lr = ui.interact(hit, egui::Id::new(("lyric_line", i)), egui::Sense::click());
                        if lr.hovered() && !is_cur { painter.rect_filled(hit.expand2(egui::vec2(10.0, 0.0)), 10.0, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 8)); }
                        if lr.clicked() { seek = Some(l.t + offset); self.lyric_manual_until = now; }
                        // Large text as a picture, scaled around the line's centre.
                        let centre = egui::pos2(area.center().x, cy);
                        let shape = egui::epaint::TextShape::new(egui::pos2(centre.x, cy - gsize.y / 2.0), galley, egui::Color32::WHITE);
                        let mut mesh = egui::Mesh::default();
                        tess.tessellate_text(&shape, &mut mesh);
                        if (scale - 1.0).abs() > 0.0005 {
                            for v in mesh.vertices.iter_mut() { v.pos = centre + (v.pos - centre) * scale; }
                        }
                        painter.add(egui::Shape::mesh(mesh));
                    }
                    if animating { repaint_after(ctx, Duration::from_millis(16)); }
                    else if word_sync && self.playing { repaint_after(ctx, Duration::from_millis(33)); }
                    last_idx = cur;
                }
            }
        });
        self.last_lyric_idx = last_idx;
        self.lyrics_gear = gear_rect;
        if toggle_settings { self.show_lyrics_settings = !self.show_lyrics_settings; }
        if close { self.show_lyrics = false; }
        if retry {
            if let Some(t) = self.now_track() { lyrics::forget(&t.title, &t.artist); }
            self.lyrics_for = None;
        }

        // Sync and text size live behind the gear.
        if self.show_lyrics_settings {
            let (w, h) = (300.0_f32, 170.0_f32);
            let pos_p = egui::pos2((gear_rect.right() - w).max(rect.left() + 8.0), gear_rect.bottom() + 8.0);
            let prect = egui::Rect::from_min_size(pos_p, egui::vec2(w, h));
            self.lyrics_settings_rect = prect;
            let mut off = self.lyrics_offset;
            let mut fsize = self.lyrics_font;
            let mut off_done = false;
            egui::Area::new("lyrics_settings".into()).order(egui::Order::Foreground).fixed_pos(pos_p).movable(false).show(ctx, |ui| {
                let (r, bg_resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click_and_drag());
                no_hand(ctx, bg_resp.id);
                ui.painter().add(glass_shape(ctx, r, 16.0));
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(r.shrink(16.0)), |ui| {
                    ui.label(egui::RichText::new("Lyrics settings").strong().family(bold_family()).size(15.0));
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("Sync (negative shows lyrics earlier)").size(12.0).color(crate::theme::muted()));
                    let r1 = ui.add(egui::Slider::new(&mut off, -10.0..=10.0).step_by(0.1).suffix(" s"));
                    if r1.drag_stopped() || (r1.changed() && !r1.dragged()) { off_done = true; }
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("Text size").size(12.0).color(crate::theme::muted()));
                    ui.add(egui::Slider::new(&mut fsize, 12.0..=64.0).step_by(1.0));
                });
            });
            self.lyrics_offset = off;
            self.lyrics_font = fsize;
            if off_done && !self.lyrics_key.is_empty() {
                self.lyrics_offsets.insert(self.lyrics_key.clone(), self.lyrics_offset);
                settings::save_offsets(&self.lyrics_offsets);
                self.push_pl(server::PlaylistOp::PushOffset { key: self.lyrics_key.clone(), val: self.lyrics_offset });
            }
            if ctx.input(|i| i.pointer.primary_clicked()) {
                if let Some(pp) = ctx.input(|i| i.pointer.interact_pos()) {
                    if !prect.contains(pp) && !gear_rect.contains(pp) { self.show_lyrics_settings = false; }
                }
            }
        }
        if let Some(t) = seek { self.seek_to(t); }
    }
}

// ---------------------------------------------------------------------------
// Albums and artists
// ---------------------------------------------------------------------------

// Splits an artist tag such as "Eminem, Dr Dre, 50 Cent" into its artists. Names listed in
// `protected` (for example "Tyler, The Creator") contain a comma and are kept whole.
fn split_artists(s: &str, protected: &[String]) -> Vec<String> {
    let mut work = s.to_string();
    let lower = s.to_ascii_lowercase();
    for p in protected {
        let pl = p.to_ascii_lowercase();
        if pl.is_empty() { continue; }
        let mut from = 0usize;
        while from < lower.len() {
            let Some(i) = lower[from..].find(&pl) else { break };
            let a = from + i;
            let b = a + pl.len();
            let seg = work[a..b].replace(',', "\u{1}");
            work.replace_range(a..b, &seg);
            from = b;
        }
    }
    let mut out: Vec<String> = Vec::new();
    for part in work.split(',') {
        let name = part.trim().replace('\u{1}', ",");
        if name.is_empty() { continue; }
        if !out.iter().any(|x| x.eq_ignore_ascii_case(&name)) { out.push(name); }
    }
    out
}

impl WulfifyApp {
    fn protected_names(&self) -> Vec<String> {
        self.no_split.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
    }

    fn build_browse(&self) -> BrowseCache {
        let protected = self.protected_names();
        let mut albums: HashMap<String, AlbumEntry> = HashMap::new();
        let mut artists: HashMap<String, ArtistEntry> = HashMap::new();
        let mut dir_cover: HashMap<PathBuf, Option<PathBuf>> = HashMap::new();
        let mut folder_owner: HashMap<String, HashMap<String, usize>> = HashMap::new();
        // Album tags seen in each album group: the album is named after its tag, not its folder (folder
        // names cannot hold characters such as : or ?).
        let mut tag_counts: HashMap<String, HashMap<String, usize>> = HashMap::new();
        // Albums are grouped by name and a single owner. The owner is the primary artist, so a track that
        // only differs by featured artists (or by a longer album-artist tag) stays in the same album.
        let primary_of = |t: &Track| -> String {
            let aa = split_artists(t.album_artist.trim(), &protected);
            let src = if !aa.is_empty() { aa } else { split_artists(&t.artist, &protected) };
            src.first().cloned().unwrap_or_default()
        };
        let mut owner_counts: HashMap<String, HashMap<String, (usize, String)>> = HashMap::new();
        for t in &self.library.tracks {
            let album = t.album.trim().to_lowercase();
            if album.is_empty() { continue; }
            let p = primary_of(t);
            if p.is_empty() { continue; }
            let e = owner_counts.entry(album).or_default().entry(p.to_lowercase()).or_insert((0, p.clone()));
            e.0 += 1;
        }
        for t in &self.library.tracks {
            let names = split_artists(&t.artist, &protected);
            for n in &names {
                let k = n.to_lowercase();
                let e = artists.entry(k.clone()).or_insert_with(|| ArtistEntry { key: k, name: n.clone(), tracks: Vec::new(), fallback: None });
                e.tracks.push(t.path.clone());
                if e.fallback.is_none() { e.fallback = t.cover_path.clone(); }
            }
            // Local files: the folder is the album. Server tracks are grouped by album name and primary artist.
            let local_dir = if server::is_remote(&t.path) { None } else { t.path.parent().map(|p| p.to_path_buf()) };
            // Server songs that report their folder are grouped by that folder too.
            let server_dir: Option<&str> = if local_dir.is_none() && !t.folder.trim().is_empty() { Some(t.folder.trim()) } else { None };
            let album_tag = t.album.trim();
            let album_owned: String = match (&local_dir, server_dir) {
                (Some(d), _) => d.file_name().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).map(|s| s.to_string()).unwrap_or_else(|| album_tag.to_string()),
                (None, Some(f)) => f.rsplit(|c: char| c == '/' || c == '\\').find(|x| !x.is_empty()).map(|s| s.to_string()).unwrap_or_else(|| album_tag.to_string()),
                _ => album_tag.to_string(),
            };
            let album = album_owned.as_str();
            if album.is_empty() { continue; }
            let own = primary_of(t);
            let mut involved: HashSet<String> = names.iter().map(|n| n.to_lowercase()).collect();
            for n in split_artists(t.album_artist.trim(), &protected) { involved.insert(n.to_lowercase()); }
            let owner = owner_counts.get(&album.to_lowercase()).and_then(|cands| {
                let mut v: Vec<&(usize, String)> = cands.iter().filter(|(k, _)| involved.contains(*k)).map(|(_, x)| x).collect();
                v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
                v.first().map(|x| x.1.clone())
            }).unwrap_or(own);
            let key = match (&local_dir, server_dir) {
                (Some(d), _) => format!("dir\u{1}{}", d.to_string_lossy().to_lowercase()),
                (None, Some(f)) => format!("dir\u{1}{}", f.to_lowercase()),
                _ => format!("{}\u{1}{}", album.to_lowercase(), owner.to_lowercase()),
            };
            *folder_owner.entry(key.clone()).or_default().entry(primary_of(t)).or_insert(0) += 1;
            if !album_tag.is_empty() { *tag_counts.entry(key.clone()).or_default().entry(album_tag.to_string()).or_insert(0) += 1; }
            let e = albums.entry(key.clone()).or_insert_with(|| AlbumEntry {
                key, name: album.to_string(), artist: owner, tracks: Vec::new(), cover: None, fallback: None,
            });
            e.tracks.push(t.path.clone());
            // The cover.png (or similar) inside the album folder wins over embedded artwork.
            if e.cover.is_none() && !server::is_remote(&t.path) {
                if let Some(dir) = t.path.parent() {
                    let found = dir_cover.entry(dir.to_path_buf()).or_insert_with(|| library::sidecar_cover(dir)).clone();
                    if found.is_some() { e.cover = found; }
                }
            }
            if e.fallback.is_none() { e.fallback = t.cover_path.clone(); }
        }
        let mut albums: Vec<AlbumEntry> = albums.into_values().collect();
        for a in albums.iter_mut() {
            a.cover = a.cover.take().or_else(|| a.fallback.clone());
            if let Some(best) = tag_counts.get(&a.key).and_then(|m| m.iter().max_by(|x, y| x.1.cmp(y.1).then(y.0.cmp(x.0)))) {
                a.name = best.0.clone();
            }
            if a.key.starts_with("dir\u{1}") {
                if let Some(best) = folder_owner.get(&a.key).and_then(|m| m.iter().max_by(|x, y| x.1.cmp(y.1).then(y.0.cmp(x.0)))) {
                    if !best.0.is_empty() { a.artist = best.0.clone(); }
                }
            }
        }
        albums.sort_by(|a, b| (a.name.to_lowercase(), a.artist.to_lowercase()).cmp(&(b.name.to_lowercase(), b.artist.to_lowercase())));
        let mut artists: Vec<ArtistEntry> = artists.into_values().collect();
        artists.sort_by(|a, b| a.key.cmp(&b.key));
        BrowseCache { len: self.library.tracks.len(), built: Instant::now(), albums, artists }
    }

    fn ensure_browse_cache(&mut self, active: bool) {
        let len = self.library.tracks.len();
        let stale = match &self.browse_cache {
            None => true,
            Some(c) => c.len != len || (active && c.built.elapsed() > Duration::from_secs(20)),
        };
        if stale {
            let c = self.build_browse();
            self.browse_cache = Some(c);
        }
    }

    // Tracks of the album or artist being viewed (None when not in such a view).
    fn browse_allowed(&mut self) -> Option<HashSet<PathBuf>> {
        if !matches!(self.browse, Browse::Album(_) | Browse::Artist(_)) { return None; }
        self.ensure_browse_cache(true);
        let c = self.browse_cache.as_ref()?;
        let found: Option<HashSet<PathBuf>> = match &self.browse {
            Browse::Album(k) => c.albums.iter().find(|a| &a.key == k).map(|a| a.tracks.iter().cloned().collect()),
            Browse::Artist(k) => c.artists.iter().find(|a| &a.key == k).map(|a| a.tracks.iter().cloned().collect()),
            _ => None,
        };
        Some(found.unwrap_or_default())
    }

    fn artist_image_path(&self, key: &str) -> Option<PathBuf> {
        self.artist_images.get(key).filter(|i| !i.file.is_empty()).map(|i| PathBuf::from(&i.file))
    }

    // (label, title, picture, round picture) for the header of an album or artist page.
    fn browse_meta(&mut self) -> Option<(String, String, Option<PathBuf>, bool)> {
        if !matches!(self.browse, Browse::Album(_) | Browse::Artist(_)) { return None; }
        self.ensure_browse_cache(true);
        let c = self.browse_cache.as_ref()?;
        match &self.browse {
            Browse::Album(k) => c.albums.iter().find(|a| &a.key == k).map(|a| ("ALBUM".to_string(), a.name.clone(), a.cover.clone(), false)),
            Browse::Artist(k) => {
                let e = c.artists.iter().find(|a| &a.key == k)?;
                Some(("ARTIST".to_string(), e.name.clone(), self.artist_image_path(k).or_else(|| e.fallback.clone()), true))
            }
            _ => None,
        }
    }

    // Fetches missing artist pictures from the Jellyfin server in the background.
    fn refresh_artist_images(&mut self, force: bool) {
        if self.artist_fetching { return; }
        let Some(srv) = self.servers.iter().find(|s| s.kind == server::Kind::Jellyfin).cloned() else { return };
        self.ensure_browse_cache(false);
        let now = library::now_secs();
        let mut names: Vec<(String, String)> = Vec::new();
        if let Some(c) = &self.browse_cache {
            for a in &c.artists {
                let known = self.artist_images.get(&a.key);
                let have = known.map_or(false, |i| !i.file.is_empty() && std::path::Path::new(&i.file).exists());
                let recent = known.map_or(false, |i| now - i.tried < 30 * 60);
                if have || (recent && !force) { continue; }
                names.push((a.key.clone(), a.name.clone()));
            }
        }
        if names.is_empty() {
            if force { self.toast("All artists already have pictures, or the server has none"); }
            return;
        }
        if force { self.toast(format!("Fetching pictures for {} artist(s)...", names.len())); }
        self.artist_fetching = true;
        server::spawn_artist_fetch(srv, names, self.artist_tx.clone());
    }

    fn poll_artists(&mut self) {
        let mut changed = false;
        while let Ok(m) = self.artist_rx.try_recv() {
            match m {
                server::ArtistMsg::Image { key, img } => {
                    self.artist_images.insert(key, img);
                    changed = true;
                }
                server::ArtistMsg::Info(s) => { self.toast(s); }
                server::ArtistMsg::Done => {
                    self.artist_fetching = false;
                    server::save_artist_images(&self.artist_images);
                    changed = false;
                }
            }
        }
        let _ = changed;
        if !self.artist_init_done && self.remote_tx.is_some() && !self.library.tracks.is_empty() {
            self.artist_init_done = true;
            self.refresh_artist_images(false);
        }
    }

    // Picture for the header of an album or artist page.
    fn paint_browse_art(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, rect: egui::Rect, path: Option<&std::path::Path>, round: bool, name: &str) {
        let rounding = if round { rect.width() / 2.0 } else { 14.0 };
        if let Some(p) = path {
            if let Some(id) = self.cover_tex(ctx, p) {
                egui::Image::new(egui::load::SizedTexture::new(id, rect.size())).rounding(egui::Rounding::same(rounding)).paint_at(ui, rect);
                return;
            }
        }
        ui.painter().rect_filled(rect, rounding, crate::theme::controls_light());
        let glyph = if round { name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default() } else { "\u{266B}".to_string() };
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(52.0), crate::theme::text());
    }

    // The Albums and Artists pages: a grid of covers or round pictures.
    fn browse_page(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        self.ensure_browse_cache(true);
        let rect = ui.max_rect();
        ui.painter().add(glass_shape(ctx, rect, 20.0));
        let is_albums = self.browse == Browse::Albums;
        let q = self.search.to_lowercase();
        struct Card { key: String, title: String, sub: String, img: Option<PathBuf> }
        let mut cards: Vec<Card> = Vec::new();
        if let Some(c) = &self.browse_cache {
            if is_albums {
                for a in &c.albums {
                    if !q.is_empty() && !a.name.to_lowercase().contains(&q) && !a.artist.to_lowercase().contains(&q) { continue; }
                    cards.push(Card { key: a.key.clone(), title: a.name.clone(), sub: a.artist.clone(), img: a.cover.clone() });
                }
            } else {
                for a in &c.artists {
                    if !q.is_empty() && !a.key.contains(&q) { continue; }
                    let n = a.tracks.len();
                    cards.push(Card { key: a.key.clone(), title: a.name.clone(), sub: format!("{} song{}", n, if n == 1 { "" } else { "s" }), img: self.artist_image_path(&a.key).or_else(|| a.fallback.clone()) });
                }
            }
        }
        let mut open_card: Option<usize> = None;
        let inner = rect.shrink2(egui::vec2(26.0, 20.0));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(if is_albums { "Albums" } else { "Artists" }).size(30.0).strong().family(bold_family()));
                ui.label(egui::RichText::new(format!("{}", cards.len())).size(13.0).color(crate::theme::muted()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut self.search).id(egui::Id::new("wulfify_search_box_browse")).hint_text("Search  (Ctrl+F)").desired_width(240.0));
                    self.search_focus_keys(&r);
                });
            });
            ui.add_space(12.0);
            let gap = 18.0_f32;
            let img_w = 164.0_f32;
            let card_h = img_w + 48.0;
            let cols = (((ui.available_width() + gap) / (img_w + gap)).floor() as usize).max(1);
            let rows = (cards.len() + cols - 1) / cols;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, card_h, rows, |ui, range| {
                for r in range {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for ci in (r * cols)..((r + 1) * cols).min(cards.len()) {
                            let card = &cards[ci];
                            let (cr, resp) = ui.allocate_exact_size(egui::vec2(img_w, card_h), egui::Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(cr.expand(6.0), 14.0, egui::Color32::from_white_alpha(14));
                            }
                            let img_rect = egui::Rect::from_min_size(cr.min, egui::vec2(img_w, img_w));
                            let rounding = if is_albums { 10.0 } else { img_w / 2.0 };
                            let mut drawn = false;
                            if let Some(p) = &card.img {
                                if let Some(id) = self.cover_tex(ctx, p) {
                                    egui::Image::new(egui::load::SizedTexture::new(id, img_rect.size())).rounding(egui::Rounding::same(rounding)).paint_at(ui, img_rect);
                                    drawn = true;
                                }
                            }
                            if !drawn {
                                ui.painter().rect_filled(img_rect, rounding, crate::theme::controls());
                                let glyph = if is_albums { "\u{266B}".to_string() } else { card.title.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default() };
                                ui.painter().text(img_rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(44.0), crate::theme::text_soft());
                            }
                            let clip = egui::Rect::from_min_max(egui::pos2(cr.left(), img_rect.bottom() + 4.0), egui::pos2(cr.right(), cr.bottom()));
                            let tp = ui.painter().with_clip_rect(clip);
                            tp.text(egui::pos2(cr.left() + 2.0, img_rect.bottom() + 14.0), egui::Align2::LEFT_CENTER, &card.title, bold(14.0), crate::theme::text());
                            tp.text(egui::pos2(cr.left() + 2.0, img_rect.bottom() + 33.0), egui::Align2::LEFT_CENTER, &card.sub, egui::FontId::proportional(12.0), crate::theme::muted());
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { open_card = Some(ci); }
                        }
                    });
                }
            });
        });
        if let Some(ci) = open_card {
            let key = cards[ci].key.clone();
            self.browse = if is_albums { Browse::Album(key) } else { Browse::Artist(key) };
            self.search.clear();
            self.sort_column = 0;
            self.sort_ascending = true;
            self.selected_paths.clear();
        }
    }
}

// Tray, Windows media controls.
impl WulfifyApp {
    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        if self.root_hwnd != 0 { winsys::hide_to_tray(self.root_hwnd); }
        else { ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)); }
        self.in_tray = true;
        tray::set_in_tray(self.root_hwnd != 0);
        // Album art is only needed while the window is visible; it is loaded again when it comes back.
        self.cover_cache.clear();
    }

    fn show_from_tray(&mut self, ctx: &egui::Context) {
        tray::set_in_tray(false);
        let _ = tray::take_restored();
        if self.root_hwnd != 0 {
            if self.in_tray {
                // The page is drawn for a few frames while the window is still out of sight, and only then
                // does it come back, so it never shows a half-drawn page (just the background) first.
                self.in_tray = false;
                self.restore_frames = 3;
                ctx.request_repaint();
                return;
            }
            winsys::bring_front(self.root_hwnd);
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        self.in_tray = false;
        ctx.request_repaint();
    }

    fn tray_tick(&mut self, ctx: &egui::Context) {
        if self.close_to_tray {
            if self.tray.is_none() && !self.tray_tried { self.tray_tried = true; self.tray = tray::Tray::create(); }
        } else {
            self.tray_tried = false;
            if self.tray.is_some() { self.tray = None; }
            if self.in_tray { self.show_from_tray(ctx); }
        }
        for c in self.tray_events.poll(self.tray.as_ref()) {
            match c {
                tray::TrayCmd::Show => self.show_from_tray(ctx),
                tray::TrayCmd::PlayPause => self.toggle_play(),
                tray::TrayCmd::Next => self.next_track(),
                tray::TrayCmd::Previous => self.previous_track(),
                tray::TrayCmd::ToggleIsland => { if !self.island_on { self.island_on = true; } else { self.toggle_island_hidden(); } }
                tray::TrayCmd::Quit => self.quit_now(ctx),
            }
        }
    }

    // Quit from the tray. The window is hidden there, so asking it to close does not reliably end the
    // app (the island and the music kept going). Save everything, remove the tray icon and exit.
    fn quit_now(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        if let Some(l) = self.listen.take() { stats::finish(l); }
        // Silence and hide first, so it looks closed at once; then save.
        let _ = self.tx.send(AudioCommand::Stop);
        self.hide_island_now();
        self.tray = None;
        if self.resume_pending.is_none() && self.remote_target.is_none() {
            if let Some(t) = self.current.and_then(|i| self.library.tracks.get(i)) {
                settings::Resume {
                    path: t.path.to_string_lossy().to_string(),
                    pos: self.position,
                    queue: self.queue.iter().map(|p| p.to_string_lossy().to_string()).collect(),
                }.save();
            }
        }
        self.remote_housekeeping(true);
        self.save_settings_if_changed(ctx);
        if self.plays_dirty { settings::save_plays(&self.plays); self.plays_dirty = false; }
        if self.library.sync_icons() { self.library.save(); }
        winsys::kill_now();
    }

    fn media_tick(&mut self) {
        for c in self.media.poll() {
            match c {
                media::MediaCmd::Toggle => self.toggle_play(),
                media::MediaCmd::Play => if !self.playing { self.toggle_play(); },
                media::MediaCmd::Pause | media::MediaCmd::Stop => if self.playing { self.toggle_play(); },
                media::MediaCmd::Next => self.next_track(),
                media::MediaCmd::Previous => self.previous_track(),
                media::MediaCmd::SeekTo(s) => self.seek_to(s),
                media::MediaCmd::SeekBy(d) => { let p = self.shown_pos + d; self.seek_to(p); }
            }
        }
        let now = self.now_track();
        self.media.update(now.as_ref(), self.playing, self.shown_pos);
        while let Ok(id) = self.thumb_rx.try_recv() {
            match id { 1 => self.previous_track(), 2 => self.toggle_play(), 3 => self.next_track(), _ => {} }
        }
        let playing = self.playing;
        let in_tray = self.in_tray;
        if let Some(tb) = self.thumbbar.as_mut() { tb.update(playing, in_tray); }
    }
}

impl eframe::App for WulfifyApp {
    // The window supports see-through pixels (for the island), so clear to the solid background.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [8.0 / 255.0, 8.0 / 255.0, 10.0 / 255.0, 1.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        pointer_hand(ctx);
        // At most 60 frames a second (moving the mouse over the window used to redraw up to the mouse's rate).
        if let Some(prev) = self.last_frame_at {
            let min = Duration::from_micros(16_667);
            let el = prev.elapsed();
            if el < min { std::thread::sleep(min - el); }
        }
        self.last_frame_at = Some(Instant::now());
        self.trim_covers();
        // Ctrl+Shift+P: small readout of frames per second and how long each frame takes to build.
        let _perf = perf::Frame::start();
        if ctx.input(|i| i.key_pressed(egui::Key::P) && i.modifiers.command && i.modifiers.shift) { perf::toggle(); }
        perf::set_full(_frame.info().cpu_usage);
        perf::draw(ctx);
        {
            let r = ctx.screen_rect();
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("bg_image_path"), self.bg_image.clone()));
            let p = ctx.layer_painter(egui::LayerId::background());
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            // Flowing glass: the moving picture behind everything, and glass_shape samples it too.
            let hidden = self.in_tray || ctx.input(|i| i.viewport().minimized).unwrap_or(false);
            let flow_tex = if self.flow_bg {
                let f = self.flow.get_or_insert_with(|| flow::Flow::new(include_bytes!("../assets/bg.webp")));
                Some(match (hidden, f.current()) { (true, Some(id)) => id, _ => f.texture(ctx) })
            } else {
                self.flow = None;
                None
            };
            // The flowing background doesn't use the picture: free it (it reloads if the picture comes back).
            if flow_tex.is_some() {
                ctx.data_mut(|d| {
                    d.remove::<(String, egui::TextureHandle)>(egui::Id::new("bg_tex_sharp"));
                    d.remove::<(String, egui::TextureHandle)>(egui::Id::new("bg_tex_blur"));
                });
            }
            // Only the darkened glass copy is used for panels (never the bright background itself).
        let glass_tex = flow_tex;
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("glass_flow_tex"), glass_tex));
            match flow_tex {
                Some(id) => { p.image(id, r, uv, egui::Color32::WHITE); }
                None => {
                    let tex = bg_tex(ctx, false);
                    p.image(tex.id(), r, images::cover_uv(r.size(), tex.size_vec2(), 0.5), egui::Color32::WHITE);
                }
            }
        }
        // Close button: to the tray when that option is on, otherwise quit.
        let close_req = ctx.input(|i| i.viewport().close_requested());
        let to_tray = close_req && self.close_to_tray && !self.quitting;
        if to_tray {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide_to_tray(ctx);
        }
        let really_closing = close_req && !to_tray;
        self.poll_audio();
        self.poll_sync();
        self.ensure_remote();
        self.poll_remote();
        self.sync_remote_view();
        self.poll_playlists();
        self.poll_downloads();
        self.update_shown_pos();
        self.poll_analysis();
        self.poll_preload();
        self.poll_artists();
        self.poll_retag();
        self.mix_tick();
        self.servers_window(ctx);
        self.settings_window(ctx);
        self.edit_window(ctx);
        self.resync_tick();
        self.lib_sync_tick();
        self.stats_tick(really_closing);
        self.discord_tick();
        if self.active_playlist.is_some() { self.liked_view = false; self.dl_view = false; self.browse = Browse::None; self.yt_view = false; }
        self.poll_lyrics();
        self.handle_keys(ctx);
        self.ensure_lyrics();
        self.report_playback();
        self.resume_tick();
        self.tray_tick(ctx);
        self.media_tick();
        self.poll_youtube();
        self.remote_housekeeping(really_closing);
        if self.library.sync_icons() { self.library.save(); }
        self.save_settings_if_changed(ctx);
        if self.plays_dirty && (really_closing || self.plays_saved.elapsed() > Duration::from_secs(30)) {
            settings::save_plays(&self.plays);
            self.plays_dirty = false;
            self.plays_saved = Instant::now();
        }
        // Repaint often while playing so the seek bar and time move smoothly.
        // Fast only where something animates smoothly (karaoke lyrics); the seek bar needs far less.
        // In the tray the window is open but off screen (see winsys::hide_to_tray): treated like minimised.
        if self.restore_frames > 0 {
            self.restore_frames -= 1;
            if self.restore_frames == 0 { winsys::restore_from_tray(self.root_hwnd); }
            ctx.request_repaint();
        }
        let minimized = ctx.input(|i| i.viewport().minimized).unwrap_or(false) || self.in_tray;
        if self.in_tray && self.tray_offscreen_check.elapsed() > Duration::from_secs(2) {
            self.tray_offscreen_check = Instant::now();
            winsys::keep_off_screen(self.root_hwnd);
        }
        let ms = if self.in_tray { 250 } else if minimized { 500 } else if !self.playing { 180 } else if self.show_lyrics { 25 } else { 66 };
        repaint_after(ctx, Duration::from_millis(ms));
        if let Some(d) = self.island_frame(ctx, minimized) { repaint_after(ctx, d); }
        // Nothing of the main window is visible while minimised or in the tray, so skip building it.
        if minimized { return; }

        let compact = self.sidebar_width < 150.0;
        let mut toggle_sidebar = false;
        // Collapsing or expanding the sidebar slides its width instead of jumping.
        let sidebar_width = match self.sidebar_anim {
            Some((from, to, at)) => {
                let k = (at.elapsed().as_secs_f32() / 0.22).min(1.0);
                if k >= 1.0 { self.sidebar_anim = None; to } else { ctx.request_repaint(); from + (to - from) * ease_io(k) }
            }
            None => self.sidebar_width,
        }.clamp(60.0, 420.0);
        let sidebar_card = egui::Rect::from_min_max(
            egui::pos2(ctx.screen_rect().left() + 12.0, ctx.screen_rect().top() + 12.0),
            egui::pos2(
                ctx.screen_rect().left() + 12.0 + sidebar_width,
                ctx.screen_rect().bottom() - 128.0,
            ),
        );

        // Standalone sidebar: its card, content area and resize edge all use
        // the same measured rectangle. No SidePanel margins or clipping are involved.
        let sidebar = egui::Area::new(egui::Id::new(("sidebar_area", self.sidebar_epoch)))
            .order(egui::Order::Middle)
            .fixed_pos(sidebar_card.min)
            .movable(false)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_min_size(sidebar_card.size());
                ui.set_max_size(sidebar_card.size());
                ui.set_width(sidebar_card.width());

                ui.painter().add(glass_shape(ctx, sidebar_card, 20.0));

                egui::Frame::default()
                    .fill(egui::Color32::TRANSPARENT)
                    .inner_margin(egui::Margin::same(if compact { 4.0 } else { 14.0 }))
                    .show(ui, |ui| {
                        ui.set_min_size(egui::vec2(
                            (sidebar_card.width() - if compact { 8.0 } else { 28.0 }).max(1.0),
                            (sidebar_card.height() - if compact { 8.0 } else { 28.0 }).max(1.0),
                        ));
                        ui.set_max_width(
                            (sidebar_card.width() - if compact { 8.0 } else { 28.0 }).max(1.0)
                        );
                ui.set_min_width(60.0);
                ui.add_space(4.0);

                if compact {
                    ui.vertical_centered(|ui| {
                        if flat_icon_button(ui, "chevron_right", 28.0)
                            .on_hover_text("Expand sidebar")
                            .clicked()
                        {
                            toggle_sidebar = true;
                        }
                        if flat_icon_button(ui, "settings", 28.0).on_hover_text("Settings").clicked() {
                            self.show_settings = !self.show_settings;
                        }
                    });
                } else {
                    let header_width = ui.available_width();
                    let (header_rect, _) = ui.allocate_exact_size(
                        egui::vec2(header_width, 32.0),
                        egui::Sense::hover(),
                    );
                    let painter = ui.painter().with_clip_rect(header_rect);

                    {
                        let itex = icon_tex(ctx);
                        let irect = egui::Rect::from_min_size(
                            egui::pos2(
                                header_rect.left(),
                                header_rect.center().y - 15.0,
                            ),
                            egui::vec2(30.0, 30.0),
                        );
                        egui::Image::new(
                            egui::load::SizedTexture::new(itex.id(), irect.size())
                        )
                        .rounding(egui::Rounding::same(8.0))
                        .paint_at(ui, irect);
                    }

                    painter.text(
                        egui::pos2(header_rect.left() + 40.0, header_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        "WULFIFY",
                        egui::FontId::proportional(22.0),
                        crate::theme::text(),
                    );

                    let button_rect = egui::Rect::from_min_size(
                        egui::pos2(
                            header_rect.right() - 28.0,
                            header_rect.top() + 2.0,
                        ),
                        egui::vec2(28.0, 28.0),
                    );

                    ui.allocate_ui_at_rect(button_rect, |ui| {
                        if flat_icon_button(ui, "chevron_left", 28.0)
                            .on_hover_text("Collapse sidebar")
                            .clicked()
                        {
                            toggle_sidebar = true;
                        }
                    });
                    let gear_rect = button_rect.translate(egui::vec2(-32.0, 0.0));
                    ui.allocate_ui_at_rect(gear_rect, |ui| {
                        if flat_icon_button(ui, "settings", 28.0).on_hover_text("Settings").clicked() {
                            self.show_settings = !self.show_settings;
                        }
                    });
                }

                ui.add_space(20.0);
                // Home holds Albums, Artists, Downloaded, YouTube, Wrapped and Library health.
                let home_sel = self.active_playlist.is_none() && (self.page != pages::Page::List
                    || self.yt_view || self.dl_view || matches!(self.browse, Browse::Albums | Browse::Artists | Browse::Album(_) | Browse::Artist(_)));
                if sidebar_row(ui, "home", "Home", "Albums, artists, stats and more", home_sel, compact).clicked() {
                    self.open_page(pages::Page::Home);
                }
                ui.add_space(4.0);
                let all_sub = format!("{} tracks", self.library.tracks.len());
                if sidebar_row(
                    ui,
                    "music_library",
                    "All tracks",
                    &all_sub,
                    self.page == pages::Page::List && self.active_playlist.is_none() && !self.liked_view && !self.dl_view && !self.yt_view && self.browse == Browse::None,
                    compact,
                ).clicked() {
                    self.active_playlist = None;
                    self.liked_view = false; self.dl_view = false; self.yt_view = false;
                    self.browse = Browse::None;
                    self.page = pages::Page::List;
                }

                ui.add_space(4.0);
                let liked_sub = format!("{} tracks", self.library.liked.len());
                if sidebar_row(
                    ui,
                    "heart",
                    "Liked songs",
                    &liked_sub,
                    self.page == pages::Page::List && self.active_playlist.is_none() && self.liked_view && !self.yt_view && self.browse == Browse::None,
                    compact,
                ).clicked() {
                    self.active_playlist = None;
                    self.liked_view = true; self.dl_view = false; self.yt_view = false;
                    self.browse = Browse::None;
                    self.page = pages::Page::List;
                }

                // Only songs that are in the library and really on disk are counted (shown on Home).
                if self.dl_count.0 != self.downloaded.len() || self.dl_count.1 != self.library.tracks.len() {
                    let n = self.library.tracks.iter().filter(|t| self.is_downloaded(&t.path)).count();
                    self.dl_count = (self.downloaded.len(), self.library.tracks.len(), n);
                }
                // YouTube lives on Home; its row only shows here while songs are downloading (with progress).
                if !self.yt_jobs_empty() {
                    ui.add_space(4.0);
                    self.youtube_sidebar(ui, compact);
                }

                ui.add_space(14.0);
                if compact {
                    ui.vertical_centered(|ui| {
                        if flat_icon_button(ui, "plus", 24.0)
                            .on_hover_text("New playlist")
                            .clicked()
                        {
                            self.new_playlist_with(&HashSet::new());
                        }
                    });
                } else {
                    let header_height = 28.0;
                    let header_rect = ui.allocate_space(egui::vec2(ui.available_width(), header_height)).1;
                    let label_rect = egui::Rect::from_min_size(
                        egui::pos2(header_rect.left(), header_rect.center().y - 10.0),
                        egui::vec2((header_rect.width() - 34.0).max(0.0), 20.0),
                    );
                    ui.painter().text(
                        label_rect.left_center(),
                        egui::Align2::LEFT_CENTER,
                        "PLAYLISTS",
                        egui::FontId::proportional(13.0),
                        crate::theme::text(),
                    );
                    let plus_rect = egui::Rect::from_center_size(
                        egui::pos2(header_rect.right() - 12.0, header_rect.center().y),
                        egui::vec2(24.0, 24.0),
                    );
                    let mut add_clicked = false;
                    ui.allocate_ui_at_rect(plus_rect, |ui| {
                        add_clicked = flat_icon_button(ui, "plus", 24.0)
                            .on_hover_text("New playlist")
                            .clicked();
                    });
                    if add_clicked {
                        self.new_playlist_with(&HashSet::new());
                    }
                }

                ui.add_space(4.0);
                let avail = (
                    ctx.screen_rect().bottom() - 116.0 - ui.cursor().top()
                ).max(80.0);
                let mut delete_playlist: Option<usize> = None;
                let mut rename_pl: Option<usize> = None;
                let mut move_pl: Option<(usize, usize)> = None;
                let mut drag_done = false;

                egui::ScrollArea::vertical()
                    .max_height(avail)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for i in 0..self.library.playlists.len() {
                            let name = self.library.playlists[i].name.clone();
                            let count = self.library.playlists[i].tracks.len();
                            let icon = self.library.playlists[i].icon.clone();
                            let selected = self.active_playlist == Some(i);

                            // The row's id follows the playlist (not its place), so a drag carries on after
                            // the playlist moves to another place.
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 58.0), egui::Sense::hover());
                            let row_id = egui::Id::new(("sidebar_pl", Library::playlist_key(&self.library.playlists[i])));
                            let resp = ui.interact(rect, row_id, egui::Sense::click_and_drag());
                            // Drag a playlist up or down to reorder it; it swaps with its neighbour once the
                            // pointer is past the middle of that row.
                            if resp.drag_started() { self.pl_drag = Some(i); }
                            let dragging = self.pl_drag == Some(i) && resp.dragged();
                            if dragging {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                if let Some(py) = ui.ctx().pointer_interact_pos().map(|p| p.y) {
                                    let n = self.library.playlists.len();
                                    if py < rect.top() - 4.0 && i > 0 && move_pl.is_none() { move_pl = Some((i, i - 1)); }
                                    else if py > rect.bottom() + 4.0 && i + 1 < n && move_pl.is_none() { move_pl = Some((i, i + 1)); }
                                    // Near the top or bottom of the list, scroll so it can reach further rows.
                                    let clip = ui.clip_rect();
                                    if py < clip.top() + 24.0 { ui.scroll_with_delta(egui::vec2(0.0, 6.0)); }
                                    else if py > clip.bottom() - 24.0 { ui.scroll_with_delta(egui::vec2(0.0, -6.0)); }
                                }
                            }
                            if self.pl_drag == Some(i) && resp.drag_stopped() { drag_done = true; }

                            if dragging {
                                ui.painter().rect_filled(rect, 12.0, crate::theme::row_selected());
                                ui.painter().rect_stroke(rect.shrink(0.5), 12.0, egui::Stroke::new(1.0, crate::theme::accent()));
                            } else if selected {
                                ui.painter().rect_filled(
                                    rect,
                                    12.0,
                                    crate::theme::row_selected(),
                                );
                            } else if resp.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    8.0,
                                    crate::theme::row_hover(1.0),
                                );
                            }

                            let art_x = if compact {
                                rect.center().x - 23.0
                            } else {
                                rect.left() + 7.0
                            };
                            let art = egui::Rect::from_min_size(
                                egui::pos2(art_x, rect.center().y - 23.0),
                                egui::vec2(46.0, 46.0),
                            );
                            self.paint_playlist_art(ctx, ui.painter(), art, &icon);

                            if !compact {
                                let clip = egui::Rect::from_min_max(
                                    egui::pos2(art.right() + 10.0, rect.top()),
                                    egui::pos2(rect.right() - 6.0, rect.bottom()),
                                );
                                let p = ui.painter().with_clip_rect(clip);
                                p.text(
                                    egui::pos2(clip.left(), rect.center().y - 8.0),
                                    egui::Align2::LEFT_CENTER,
                                    &name,
                                    egui::FontId::proportional(13.5),
                                    if selected {
                                        crate::theme::text()
                                    } else {
                                        crate::theme::text()
                                    },
                                );
                                p.text(
                                    egui::pos2(clip.left(), rect.center().y + 9.0),
                                    egui::Align2::LEFT_CENTER,
                                    format!("{} tracks", count),
                                    egui::FontId::proportional(12.5),
                                    crate::theme::muted(),
                                );
                            }

                            let resp = if compact {
                                resp.on_hover_text(name.clone())
                            } else {
                                resp
                            };
                            if resp.clicked() {
                                self.active_playlist = Some(i);
                            }
                            let n_pl = self.library.playlists.len();
                            resp.context_menu(|ui| {
                                ui.set_min_width(190.0);
                                if menu_item(ui, "edit", "Rename").clicked() {
                                    rename_pl = Some(i);
                                    ui.close_menu();
                                }
                                if i > 0 && menu_item(ui, "up", "Move up").clicked() {
                                    move_pl = Some((i, i - 1)); drag_done = true;
                                    ui.close_menu();
                                }
                                if i + 1 < n_pl && menu_item(ui, "down", "Move down").clicked() {
                                    move_pl = Some((i, i + 1)); drag_done = true;
                                    ui.close_menu();
                                }
                                if menu_item(ui, "trash", "Delete playlist").clicked() {
                                    delete_playlist = Some(i);
                                    ui.close_menu();
                                }
                            });
                        }
                    });

                if let Some((from, to)) = move_pl {
                    self.move_playlist(from, to);
                    if self.pl_drag == Some(from) { self.pl_drag = Some(to); }
                }
                // A drag ended (or Move up / down was used): save and share the order once.
                if drag_done || (self.pl_drag.is_some() && !ctx.input(|i| i.pointer.any_down())) {
                    if self.pl_drag.take().is_some() || drag_done { self.playlist_order_changed(); }
                }
                if let Some(i) = rename_pl {
                    self.active_playlist = Some(i);
                    self.rename_playlist = true;
                    self.rename_focus = true;
                }
                if let Some(i) = delete_playlist {
                    self.push_playlist_delete(i);
                    self.library.playlists.remove(i);
                    self.active_playlist = match self.active_playlist {
                        Some(a) if a == i => None,
                        Some(a) if a > i => Some(a - 1),
                        other => other,
                    };
                    self.library.save();
                }
                    });
            });

        // Resize handle sits directly on the visible card's right edge.
        {
            let right = sidebar_card.right();
            let top = sidebar_card.top() + 22.0;
            let bottom = sidebar_card.bottom() - 22.0;
            let handle = egui::Rect::from_min_max(
                egui::pos2(right - 6.0, top),
                egui::pos2(right + 6.0, bottom.max(top + 20.0)),
            );

            egui::Area::new("sidebar_resize".into())
                .order(egui::Order::Foreground)
                .fixed_pos(handle.min)
                .movable(false)
                .show(ctx, |ui| {
                    let (_, resp) = ui.allocate_exact_size(handle.size(), egui::Sense::drag());
                    let resp = resp.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                    if resp.dragged() {
                        self.sidebar_width = (self.sidebar_width + resp.drag_delta().x)
                            .clamp(60.0, 420.0);
                    }
                    if resp.hovered() || resp.dragged() {
                        ui.painter().line_segment(
                            [
                                egui::pos2(handle.min.x + 6.0, handle.min.y),
                                egui::pos2(handle.min.x + 6.0, handle.max.y),
                            ],
                            egui::Stroke::new(2.0_f32, crate::theme::accent()),
                        );
                    }
                });
        }

        if ctx.input(|i| i.pointer.primary_clicked())
            && ctx.input(|i| i.pointer.interact_pos())
                .map_or(false, |p| sidebar_card.contains(p))
        {
            self.selected_paths.clear();
            self.last_clicked = None;
        }

        if toggle_sidebar {
            let to = if compact { 260.0 } else { 84.0 };
            self.sidebar_anim = Some((sidebar_width, to, Instant::now()));
            self.sidebar_width = to;
            self.sidebar_epoch += 1;
        }

        // Fixed, full-viewport player. All three content zones use absolute positions
        // so changing track metadata or duration cannot move the controls.
        let screen = ctx.screen_rect().shrink(12.0);
        let player_h = 104.0;
        let player_w = screen.width();
        // The seek bar sits on the panel's top edge. The area starts LIFT higher (see-through) so the
        // half of the bar above the panel can be clicked too; the panel itself is drawn where it was.
        const LIFT: f32 = 10.0;
        egui::Area::new("full_width_player".into())
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(screen.left(), screen.bottom() - player_h - LIFT))
            .default_size(egui::vec2(player_w, player_h + LIFT))
            .movable(false)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(egui::vec2(player_w, player_h + LIFT));
                ui.set_max_size(egui::vec2(player_w, player_h + LIFT));
                ui.set_width(player_w);
                ui.painter().add(glass_shape(ctx, egui::Rect::from_min_size(egui::pos2(screen.left(), screen.bottom() - player_h), egui::vec2(player_w, player_h)), 20.0));
                egui::Frame::default()
                    .fill(egui::Color32::TRANSPARENT)
                    .rounding(egui::Rounding::same(20.0))
                    .inner_margin(egui::Margin::same(0.0))
                    .show(ui, |ui| {
                        ui.set_min_size(egui::vec2(player_w, player_h + LIFT));
                        ui.set_max_size(egui::vec2(player_w, player_h + LIFT));

                        // Blank space in the player deselects tracks (registered first, so controls win).
                        let player_bg = ui.interact(egui::Rect::from_min_size(ui.min_rect().min + egui::vec2(0.0, LIFT), egui::vec2(player_w, player_h)), ui.id().with("player_bg"), egui::Sense::click());
                        no_hand(ctx, player_bg.id);
                        if player_bg.clicked() { self.selected_paths.clear(); self.last_clicked = None; }

                        // Full-viewport seek rail: draw and interact against the actual window width.
                        let (seek_alloc, _) = ui.allocate_exact_size(egui::vec2(player_w, 20.0 + LIFT), egui::Sense::hover());
                        let rail_y = seek_alloc.top() + LIFT;
                        let rail = egui::Rect::from_min_max(
                            egui::pos2(seek_alloc.left() + 24.0, rail_y - 4.0),
                            egui::pos2(seek_alloc.right() - 24.0, rail_y + 4.0),
                        );
                        // Clickable band centred on the bar (10 px above and below it), not hanging below it.
                        let seek_hit = egui::Rect::from_min_max(egui::pos2(rail.left() - 10.0, rail_y - 10.0), egui::pos2(rail.right() + 10.0, rail_y + 10.0));
                        let seek_response = ui.interact(seek_hit, ui.id().with("seek_rail"), egui::Sense::click_and_drag());
                        let fraction = if self.duration > 0.0 { (self.shown_pos / self.duration).clamp(0.0, 1.0) as f32 } else { 0.0 };
                        paint_gradient_bar(ui.painter(), rail, fraction, crate::theme::accent(), crate::theme::highlight());
                        let knob_x = rail.left() + rail.width() * fraction;
                        ui.painter().circle_filled(egui::pos2(knob_x, rail_y), if seek_response.hovered() || seek_response.dragged() { 11.0 } else { 9.0 }, crate::theme::text());
                        if (seek_response.clicked() || seek_response.dragged()) && self.duration > 0.0 {
                            if let Some(pointer) = seek_response.interact_pointer_pos() {
                                let next = (((pointer.x - rail.left()) / rail.width().max(1.0)).clamp(0.0, 1.0) as f64) * self.duration;
                                self.position = next;
                                if self.remote_target.is_some() { self.remote_seek_pending = Some(next); }
                                else { self.force_report = true; let _ = self.tx.send(AudioCommand::Seek(Duration::from_secs_f64(next))); }
                            }
                        }
                        if self.remote_target.is_some() && (seek_response.clicked() || seek_response.drag_stopped()) {
                            if let Some(p) = self.remote_seek_pending.take() { self.seek_to(p); }
                        }
                        self.seek_dragging = seek_response.dragged();

                        // Left: artwork and metadata sit directly beside one another.
                        let now_t = self.now_track();
                        let shuffle_on = match self.remote_dev() { Some(d) => d.shuffle, None => self.shuffle };
                        let (repeat_kind, repeat_on, repeat_tip) = self.repeat_icon();
                        let on_dev = self.remote_dev().map(|d| d.device_name.clone());
                        let left_rect = egui::Rect::from_min_size(
                            ui.min_rect().min + egui::vec2(14.0, 25.0 + LIFT),
                            egui::vec2((player_w * 0.36).min(650.0), 72.0),
                        );
                        let fx_layer = ui.layer_id();
                        let fx_start = songfade::SongFade::start(ctx, fx_layer);
                        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(left_rect), |ui| {
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                if let Some(t) = now_t.clone() {
                                    // Cover with where the song comes from (Local, Jellyfin...) centred underneath it.
                                    let src_line = self.source_of(&t).to_string();
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 3.0;
                                        ui.add(self.cover(ctx, &t, 52.0));
                                        ui.allocate_ui_with_layout(egui::vec2(52.0, 13.0), egui::Layout::top_down(egui::Align::Center), |ui| {
                                            ui.set_max_width(52.0);
                                            ui.add(egui::Label::new(egui::RichText::new(&src_line).size(10.0).color(crate::theme::muted())).truncate()).on_hover_text(&src_line);
                                        });
                                    });
                                    // Title, then album, then artists. Album and each artist open their page.
                                    let max_w = (left_rect.width() - 112.0).max(100.0);
                                    let mut go: Option<Browse> = None;
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 1.0;
                                        ui.set_max_width(max_w);
                                        ui.add(egui::Label::new(egui::RichText::new(&t.title).size(16.5).family(bold_family())).truncate());
                                        if !t.album.trim().is_empty() {
                                            if link_line(ui, &[t.album.trim().to_string()], egui::FontId::proportional(13.0), crate::theme::muted(), max_w, egui::Id::new("pb_album")).is_some() {
                                                if let Some(k) = self.album_key_of(&t.path) { go = Some(Browse::Album(k)); }
                                            }
                                        }
                                        let names = split_artists(&t.artist, &self.protected_names());
                                        if !names.is_empty() {
                                            if let Some(i) = link_line(ui, &names, egui::FontId::proportional(13.0), crate::theme::muted(), max_w, egui::Id::new("pb_artists")) {
                                                go = Some(Browse::Artist(names[i].to_lowercase()));
                                            }
                                        }
                                    });
                                    if let Some(b) = go { self.open_browse(b); }
                                    let liked = self.library.liked.contains_key(&t.path);
                                    let mut toggle_like = false;
                                    ui.vertical(|ui| {
                                        ui.add_space(12.0);
                                        let (hr, hresp) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::click());
                                        let hc = if liked { crate::theme::accent() } else if hresp.hovered() { crate::theme::text() } else { crate::theme::muted() };
                                        paint_heart(ui.painter(), hr.center(), 20.0, hc, liked);
                                        let hresp = hresp.on_hover_text(if liked { "Remove from Liked songs" } else { "Add to Liked songs" }).on_hover_cursor(egui::CursorIcon::PointingHand);
                                        if hresp.clicked() { toggle_like = true; }
                                    });
                                    if toggle_like { let lp = t.path.clone(); self.library.toggle_like(&lp); self.library.save(); self.push_fav(&lp); }
                                } else {
                                    ui.label(egui::RichText::new("\u{266B}").size(48.0).color(crate::theme::accent()));
                                    let idle = match &on_dev { Some(n) => format!("Nothing playing on {n}"), None => "Nothing playing".to_string() };
                                    ui.label(egui::RichText::new(idle).color(crate::theme::muted()));
                                }
                            });
                        });

                        // The old song's cover and text slide up and fade out as the new one comes in.
                        let fx_key = now_t.as_ref().map(|t| t.path.to_string_lossy().into_owned()).unwrap_or_default();
                        self.song_fx[0].finish(ctx, fx_layer, fx_start, &fx_key, egui::vec2(0.0, 12.0));

                        // Centre: fixed to the actual window centre, independent of duration.
                        let center_x = screen.center().x;
                        // Keep the button cluster slightly right of centre while the time readout
                        // is independently centred just left of it, matching the reference layout.
                        let center_rect = egui::Rect::from_min_size(
                            egui::pos2(center_x - 170.0 + 39.0, screen.bottom() - player_h + 20.0),
                            egui::vec2(340.0, 48.0),
                        );
                        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(center_rect), |ui| {
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 9.0;
                                if icon_button(ui, egui::vec2(44.0, 44.0), "shuffle", shuffle_on, false).on_hover_text("Shuffle").clicked() { self.toggle_shuffle(); }
                                if icon_button(ui, egui::vec2(44.0, 44.0), "previous", false, false).on_hover_text("Previous track").clicked() { self.previous_track(); }
                                if icon_button(ui, egui::vec2(44.0, 44.0), if self.playing { "pause" } else { "play" }, false, true).on_hover_text(if self.playing { "Pause" } else { "Play" }).clicked() {
                                    self.toggle_play();
                                }
                                if icon_button(ui, egui::vec2(44.0, 44.0), "next", false, false).on_hover_text("Next track").clicked() { self.next_track(); }
                                if icon_button(ui, egui::vec2(44.0, 44.0), repeat_kind, repeat_on, false).on_hover_text(repeat_tip).clicked() { self.toggle_repeat(); }
                            });
                        });
                        let time_rect = egui::Rect::from_min_size(
                            egui::pos2(center_x - 170.0, screen.bottom() - player_h + 69.0),
                            egui::vec2(340.0, 20.0),
                        );
                        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(time_rect), |ui| {
                            let time_text = format!("{} / {}", format_time(self.shown_pos), format_time(self.duration));
                            ui.add_sized([340.0, 20.0], egui::Label::new(egui::RichText::new(time_text).size(15.0).color(crate::theme::muted())).halign(egui::Align::Center));
                        });

                        // Right: volume is anchored to the far-right edge of the window.
                        let right_rect = egui::Rect::from_min_size(
                            egui::pos2(screen.right() - 340.0, screen.bottom() - player_h + 31.0),
                            egui::vec2(334.0, 42.0),
                        );
                        let has_devices_btn = self.remote_tx.is_some();
                        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let shown_vol = self.vol();
                                let vol_icon = icon_button(ui, egui::vec2(28.0, 30.0), "volume", false, false);
                                if vol_icon.on_hover_text(format!("Volume: {}%", (shown_vol * 100.0).round() as u32)).clicked() {
                                    if shown_vol > 0.0 { self.prev_volume = shown_vol; self.set_vol(0.0, true); }
                                    else { let v = self.prev_volume.max(0.2); self.set_vol(v, true); }
                                }
                                let (vrect, response) = ui.allocate_exact_size(egui::vec2(110.0, 22.0), egui::Sense::click_and_drag());
                                let vrail = egui::Rect::from_center_size(vrect.center(), egui::vec2(vrect.width() - 14.0, 5.0));
                                if response.clicked() || response.dragged() {
                                    if let Some(pp) = response.interact_pointer_pos() {
                                        let v = ((pp.x - vrail.left()) / vrail.width().max(1.0)).clamp(0.0, 1.0);
                                        self.set_vol(v, response.clicked());
                                    }
                                }
                                if self.remote_target.is_some() && response.drag_stopped() {
                                    let v = self.remote_volume;
                                    self.set_vol(v, true);
                                }
                                let vol_now = self.vol();
                                paint_gradient_bar(ui.painter(), vrail, vol_now, crate::theme::accent(), crate::theme::highlight());
                                ui.painter().circle_filled(egui::pos2(vrail.left() + vrail.width() * vol_now, vrail.center().y), if response.hovered() || response.dragged() { 8.0 } else { 6.5 }, crate::theme::text());
                                if icon_button(ui, egui::vec2(30.0, 30.0), "queue", self.show_queue, false).on_hover_text("Upcoming queue").clicked() { self.show_queue = !self.show_queue; }
                                if icon_button(ui, egui::vec2(30.0, 30.0), "lyrics", self.show_lyrics, false).on_hover_text("Lyrics (L)").clicked() { self.show_lyrics = !self.show_lyrics; }
                                self.output_button(ui);
                                if has_devices_btn {
                                    let dev_resp = icon_button(ui, egui::vec2(30.0, 30.0), "devices", self.remote_target.is_some() || self.show_devices, false).on_hover_text("Play on a device");
                                    self.devices_btn = dev_resp.rect;
                                    if dev_resp.clicked() { self.show_devices = !self.show_devices; }
                                }
                                if response.hovered() || response.dragged() {
                                    ui.painter().text(response.rect.center_top() - egui::vec2(0.0, 9.0), egui::Align2::CENTER_BOTTOM,
                                        format!("{}%", (vol_now * 100.0).round() as u32), egui::FontId::proportional(10.0), crate::theme::text());
                                }
                            });
                        });
                    });
            });

        self.queue_drawer(ctx, player_h + 12.0);
        self.devices_popup(ctx, player_h + 12.0);
        self.output_popup(ctx, player_h + 12.0);
        self.draw_toast(ctx, player_h + 12.0);

        let drawer_reserve = 392.0 * ctx.animate_bool(egui::Id::new("queue_drawer_anim"), self.show_queue);
        egui::CentralPanel::default().frame(
            egui::Frame::default()
                .fill(egui::Color32::TRANSPARENT)
                .inner_margin(egui::Margin {
                    // Reserve the sidebar's full width so the main content
                    // is laid out to its right instead of being clipped beneath it.
                    left: 12.0 + sidebar_width + 14.0,
                    right: 14.0 + drawer_reserve,
                    top: 14.0,
                    bottom: 128.0,
                })
        ).show(ctx, |ui| {
            // Lyrics slide up over the list (same size as it) and back down when closed.
            self.content_rect = ui.max_rect();
            let lt = ease_io(ctx.animate_bool_with_time(egui::Id::new("lyrics_slide"), self.show_lyrics, 0.32));
            self.lyrics_t = lt;
            if lt >= 0.999 {
                // Song change: the old lyrics fade out as the new ones rise in.
                let fx_layer = ui.layer_id();
                let fx_start = songfade::SongFade::start(ctx, fx_layer);
                self.lyrics_view(ctx, ui);
                let key = self.now_track().map(|t| t.path.to_string_lossy().into_owned()).unwrap_or_default();
                self.song_fx[2].finish(ctx, fx_layer, fx_start, &key, egui::vec2(0.0, 30.0));
                return;
            }
            if lt <= 0.001 {
                self.last_lyric_idx = None;
                self.show_lyrics_settings = false;
            }
            // Switching page or list: the old page slides down and fades out, then the new one slides up.
            let fk = format!("{}|{}|{:?}", self.current_view_key(), self.yt_view, self.page);
            if fk != self.fade_key {
                let first = self.fade_key.is_empty();
                self.fade_key = fk;
                if !first && lt <= 0.001 {
                    // While the old page is still dropping out, let it finish; the newest page simply
                    // comes up after it. Once a new page is coming up, that page drops out instead.
                    let dropping = self.page_anim.as_ref().map_or(false, |(_, at)| at.elapsed().as_secs_f32() < PAGE_IN_AT);
                    if !dropping { self.page_anim = Some((std::mem::take(&mut self.page_shapes), Instant::now())); }
                }
            }
            let page_layer = ui.layer_id();
            let page_area = ui.max_rect().expand(10.0).intersect(ui.clip_rect());
            let page_start = ctx.graphics_mut(|g| g.entry(page_layer).next_idx()).0;
            // Opening any list from a page (an album, artist, playlist...) leaves the page.
            if self.page_key.is_empty() { self.page_key = format!("{}|{}", self.current_view_key(), self.yt_view); }
            if self.page != pages::Page::List && self.page_key != format!("{}|{}", self.current_view_key(), self.yt_view) {
                self.page = pages::Page::List;
            }
            if self.page != pages::Page::List {
                match self.page {
                    pages::Page::Home => self.home_page(ctx, ui),
                    pages::Page::Wrapped => self.wrapped_page(ctx, ui),
                    pages::Page::Health => self.health_page(ctx, ui),
                    pages::Page::List => {}
                }
            } else if self.yt_view && self.active_playlist.is_none() {
                self.youtube_page(ctx, ui);
            } else if matches!(self.browse, Browse::Albums | Browse::Artists) && self.active_playlist.is_none() {
                self.browse_page(ctx, ui);
            } else {
            // Background click target sits underneath the actual controls and rows.
            let background_click = ui.interact(ui.max_rect(), ui.id().with("clear_track_selection"), egui::Sense::click());
            no_hand(ctx, background_click.id);
            let search_changed = self.search != self.last_search;
            if search_changed { self.last_search = self.search.clone(); }
            let query = self.search.to_lowercase();
            let liked_only = self.liked_view && self.active_playlist.is_none();
            let dl_filter = self.dl_filter;
            // With "All" on, a search looks through the whole library, not just the page that is open.
            let global = self.search_all && !query.is_empty();
            // Filtering and sorting the whole library (lower-casing every title for each comparison) on
            // every frame was the biggest cost while the flowing background redraws 30 times a second.
            // The list is now rebuilt only when something it depends on changes, and at least every second
            // (so tag edits and synced changes still show).
            let pl_len = self.active_playlist.and_then(|p| self.library.playlists.get(p)).map_or(0, |p| p.tracks.len());
            let sig = format!(
                "{query}|{:?}|{pl_len}|{liked_only}|{}|{dl_filter}|{}|{global}|{}|{}|{}|{}|{}",
                self.active_playlist, self.dl_view, self.current_view_key(), self.sort_column, self.sort_ascending,
                self.library.tracks.len(), self.library.liked.len(), self.downloaded.len(),
            );
            let rebuild = sig != self.view_sig || self.view_at.elapsed() >= Duration::from_secs(1);
            let mut visible: Vec<usize> = if !rebuild { self.view_idx.clone() } else {
            self.view_sig = sig;
            self.view_at = Instant::now();
            let allowed: HashSet<std::path::PathBuf> = self.active_playlist.and_then(|p| self.library.playlists.get(p)).map(|p| p.tracks.iter().cloned().collect()).unwrap_or_default();
            let browse_allowed = self.browse_allowed();
            let mut visible: Vec<usize> = self.library.tracks.iter().enumerate().filter(|(_, t)| {
                let dl_ok = if global { true } else if self.dl_view { self.is_downloaded(&t.path) } else { match dl_filter { 1 => self.is_downloaded(&t.path), 2 => !self.is_downloaded(&t.path), _ => true } };
                if !dl_ok { return false; }
                let in_browse = global || browse_allowed.as_ref().map_or(true, |s| s.contains(&t.path));
                let in_playlist = global || (in_browse && (self.active_playlist.is_none() || allowed.contains(&t.path)) && (!liked_only || self.library.liked.contains_key(&t.path)));
                let matches = query.is_empty() || t.title.to_lowercase().contains(&query) || t.artist.to_lowercase().contains(&query) || t.album.to_lowercase().contains(&query) || (!server::is_remote(&t.path) && t.path.to_string_lossy().to_lowercase().contains(&query));
                in_playlist && matches
            }).map(|(i, _)| i).collect();
            visible.sort_by(|a, b| {
                let ta = &self.library.tracks[*a]; let tb = &self.library.tracks[*b];
                let order = match self.sort_column {
                    0 => ta.title.to_lowercase().cmp(&tb.title.to_lowercase()),
                    1 => ta.album.to_lowercase().cmp(&tb.album.to_lowercase()),
                    2 => ta.release_text().cmp(tb.release_text()),
                    3 => self.added_at(ta, liked_only).cmp(&self.added_at(tb, liked_only)),
                    5 => self.source_of(ta).cmp(self.source_of(tb)),
                    6 => self.library.liked.contains_key(&tb.path).cmp(&self.library.liked.contains_key(&ta.path))
                        .then_with(|| ta.title.to_lowercase().cmp(&tb.title.to_lowercase())),
                    _ => ta.duration_secs.partial_cmp(&tb.duration_secs).unwrap_or(std::cmp::Ordering::Equal),
                };
                if self.sort_ascending { order } else { order.reverse() }
            });
            visible
            };
            if self.view_idx != visible {
                self.view_idx = visible.clone();
                // Re-sorting the list that is playing (title A-Z, album, date...) changes what plays next
                // when shuffle is off. A search that hides songs does not.
                if !self.context_key.is_empty() && self.context_key == self.current_view_key() && visible.len() == self.context.len() {
                    let same = visible.iter().zip(self.context.iter()).all(|(i, p)| &self.library.tracks[*i].path == p);
                    if !same {
                        let set: HashSet<&PathBuf> = self.context.iter().collect();
                        if visible.iter().all(|i| set.contains(&self.library.tracks[*i].path)) {
                            self.context = visible.iter().map(|i| self.library.tracks[*i].path.clone()).collect();
                        }
                    }
                }
            }
            let (hdr_kind, hdr_title, hdr_icon): (&str, String, Vec<PathBuf>) = match self.active_playlist.and_then(|p| self.library.playlists.get(p)) {
                Some(pl) => ("PLAYLIST", pl.name.clone(), pl.icon.clone()),
                None => if liked_only { ("PLAYLIST", "Liked songs".to_string(), Vec::new()) } else if self.dl_view { ("LIBRARY", "Downloaded songs".to_string(), Vec::new()) } else { ("LIBRARY", "Your music".to_string(), Vec::new()) },
            };
            let browse_meta = if global { None } else { self.browse_meta() };
            let (hdr_kind, hdr_title) = if global { ("SEARCH", format!("Results for \"{}\"", self.search.trim())) } else { (hdr_kind, hdr_title) };
            let (hdr_kind, hdr_title) = match &browse_meta {
                Some((k, t, _, _)) => (k.as_str(), t.clone()),
                None => (hdr_kind, hdr_title),
            };
            let total_secs: f64 = visible.iter().map(|i| self.library.tracks[*i].duration_secs).sum();
            if self.dl_view && self.dl_bytes_n != self.downloaded.len() {
                self.dl_bytes = server::downloads_size();
                self.dl_bytes_n = self.downloaded.len();
            }
            let hdr_sub = if self.dl_view {
                format!("{} tracks \u{b7} {} \u{b7} {} on disk", visible.len(), format_total(total_secs), format_bytes(self.dl_bytes))
            } else {
                format!("{} tracks \u{b7} {}", visible.len(), format_total(total_secs))
            };
            let (hdr, hdr_resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 176.0), egui::Sense::click());
            no_hand(ctx, hdr_resp.id); // the banner: right-click to change its picture, not a button
            // Which banner this header uses, so an own picture can be chosen for it (album / artist pages and
            // search results keep the built-in banners).
            let banner_key: Option<String> = if global || browse_meta.is_some() { None } else {
                Some(match self.active_playlist.and_then(|p| self.library.playlists.get(p)) {
                    Some(pl) => if pl.remote_id.is_empty() { format!("pl:{}", pl.name) } else { format!("jf:{}", pl.remote_id) },
                    None => (if liked_only { "liked" } else if self.dl_view { "downloaded" } else { "library" }).to_string(),
                })
            };
            {
                let variant = self.active_playlist.map(|p| (p + 1) % 4).unwrap_or(if liked_only { 1 } else if self.dl_view { 2 } else { 0 });
                let own = banner_key.as_ref().and_then(|k| self.banners.get(k)).and_then(|p| images::texture(ctx, p, 4096));
                let tex = own.unwrap_or_else(|| banner_tex(ctx, variant));
                // "Cover" fit: the picture keeps its proportions and the overflow is cropped, vertically when the
                // header is wider than the picture and horizontally when it is narrower.
                let uv = images::cover_uv(hdr.size(), tex.size_vec2(), 0.7);
                egui::Image::new(egui::load::SizedTexture::new(tex.id(), hdr.size())).uv(uv).rounding(egui::Rounding::same(20.0)).paint_at(ui, hdr);
                ui.painter().rect_stroke(hdr, 20.0, egui::Stroke::new(1.5_f32, crate::theme::border(30)));
            }
            if let Some(key) = banner_key.clone() {
                let has_own = self.banners.contains_key(&key);
                let mut choose = false;
                let mut reset = false;
                hdr_resp.context_menu(|ui| {
                    ui.set_min_width(260.0);
                    ui.set_max_width(260.0);
                    if menu_item(ui, "edit", "Choose banner image...").clicked() { choose = true; ui.close_menu(); }
                    if has_own && menu_item(ui, "close", "Use default banner").clicked() { reset = true; ui.close_menu(); }
                    ui.add_space(2.0);
                    ui.add(egui::Label::new(egui::RichText::new(images::BANNER_MIN).size(11.5).color(theme::muted())).wrap());
                });
                if choose {
                    match images::pick_and_import(&images::slug(&key)) {
                        Some(Ok(p)) => { self.banners.insert(key.clone(), p); }
                        Some(Err(e)) => self.toast(e),
                        None => {}
                    }
                }
                if reset {
                    images::forget(&images::slug(&key));
                    self.banners.remove(&key);
                }
            }
            let art_rect = egui::Rect::from_min_size(hdr.min + egui::vec2(18.0, 18.0), egui::vec2(120.0, 120.0));
            if let Some((_, _, art, round)) = browse_meta.clone() { self.paint_browse_art(ctx, ui, art_rect, art.as_deref(), round, &hdr_title); }
            else if self.active_playlist.is_some() { self.paint_playlist_art(ctx, ui.painter(), art_rect, &hdr_icon); }
            else {
                ui.painter().rect_filled(art_rect, 14.0, crate::theme::controls_light());
                if liked_only { paint_heart(ui.painter(), art_rect.center(), 64.0, crate::theme::text(), true); }
                else { ui.painter().text(art_rect.center(), egui::Align2::CENTER_CENTER, "\u{266B}", egui::FontId::proportional(56.0), crate::theme::text()); }
            }
            let text_rect = egui::Rect::from_min_max(egui::pos2(art_rect.right() + 20.0, hdr.top() + 18.0), egui::pos2(hdr.right() - 10.0, hdr.bottom() - 10.0));
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(text_rect), |ui| {
                ui.add_space(16.0);
                ui.label(egui::RichText::new(hdr_kind).size(11.0).strong().family(bold_family()).color(crate::theme::text_soft()));
                let mut renamed = false;
                if self.rename_playlist && self.active_playlist.is_some() {
                    let pi = self.active_playlist.unwrap_or(0);
                    if let Some(pl) = self.library.playlists.get_mut(pi) {
                        let old_name = pl.name.clone();
                        let r = ui.add(egui::TextEdit::singleline(&mut pl.name).font(egui::TextStyle::Heading).desired_width(360.0));
                        // A local playlist's own banner follows its name.
                        if pl.remote_id.is_empty() && pl.name != old_name {
                            if let Some(b) = self.banners.remove(&format!("pl:{old_name}")) { self.banners.insert(format!("pl:{}", pl.name), b); }
                        }
                        if self.rename_focus { r.request_focus(); self.rename_focus = false; }
                        if r.lost_focus() { self.rename_playlist = false; renamed = true; }
                    }
                } else if self.active_playlist.is_some() {
                    if ui.add(egui::Label::new(egui::RichText::new(&hdr_title).size(34.0).strong().family(bold_family())).sense(egui::Sense::click())).on_hover_text("Click to rename").clicked() {
                        self.rename_playlist = true; self.rename_focus = true;
                    }
                } else { ui.label(egui::RichText::new(&hdr_title).size(34.0).strong().family(bold_family())); }
                if renamed {
                    self.library.save();
                    if let Some(pi) = self.active_playlist { self.push_playlist_rename(pi); }
                }
                ui.label(egui::RichText::new(&hdr_sub).size(12.0).color(crate::theme::text_soft()));
            });
            let mut remove_after_render = false;
            let band = egui::Rect::from_min_size(egui::pos2(hdr.left(), hdr.bottom() + 26.0), egui::vec2(hdr.width(), 60.0));
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(band).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let here = self.view_is_playing(&visible);
                let pr = icon_button(ui, egui::vec2(50.0, 50.0), if here { "pause" } else { "play" }, false, true)
                    .on_hover_text(if here { "Pause" } else { "Play\nHold to shuffle the list again" });
                // Hold the button for half a second: start the list again with shuffle on and a fresh order.
                let held_id = ui.id().with("play_hold");
                let fired = ui.ctx().data(|d| d.get_temp::<bool>(held_id)).unwrap_or(false);
                if pr.is_pointer_button_down_on() {
                    let held = ui.ctx().input(|i| i.pointer.press_start_time().map_or(0.0, |t| i.time - t));
                    if !fired && held > 0.5 && !visible.is_empty() {
                        ui.ctx().data_mut(|d| d.insert_temp(held_id, true));
                        if !self.shuffle_active() { self.toggle_shuffle(); }
                        self.play_view(&visible);
                        self.status = "Shuffled the list again".into();
                    }
                    ui.ctx().request_repaint();
                } else if fired && !ui.ctx().input(|i| i.pointer.any_down()) {
                    ui.ctx().data_mut(|d| d.remove::<bool>(held_id));
                }
                if pr.clicked() && !fired {
                    if here { self.toggle_play(); }
                    else if self.view_holds_paused(&visible) { self.resume_in_view(&visible); }
                    else { self.play_view(&visible); }
                }
                if self.browse != Browse::None {
                    let is_album = matches!(self.browse, Browse::Album(_));
                    if pill_button(ui, "chevron_left", if is_album { "Albums" } else { "Artists" }, false).clicked() {
                        self.browse = if is_album { Browse::Albums } else { Browse::Artists };
                        self.search.clear();
                    }
                    if !self.downloading.is_empty() && pill_button(ui, "close", "Stop downloading", false).on_hover_text(format!("{} left. Stops every download", self.downloading.len())).clicked() {
                        self.stop_downloads();
                    }
                } else {
                    if pill_button(ui, "add", "Add music", false).clicked() { self.add_files(); }
                    if pill_button(ui, "folder", "Import folder", false).clicked() { self.add_folder(); }
                    if pill_button(ui, "add", "Server", false).clicked() { self.show_servers = !self.show_servers; }
                    if self.active_playlist.is_some() || liked_only {
                        let remote_paths: Vec<PathBuf> = visible.iter().map(|i| self.library.tracks[*i].path.clone()).filter(|p| server::is_remote(p)).collect();
                        if !self.downloading.is_empty() {
                            if pill_button(ui, "close", "Stop downloading", false).on_hover_text(format!("{} left. Stops every download", self.downloading.len())).clicked() {
                                self.stop_downloads();
                            }
                        } else if !remote_paths.is_empty() {
                            let all_done = remote_paths.iter().all(|p| self.is_downloaded(p));
                            let label = if all_done { "Remove downloads" } else { "Download" };
                            if pill_button(ui, if all_done { "downloaded" } else { "download" }, label, false).on_hover_text(if all_done { "Remove the offline copies of this playlist" } else { "Download every track of this playlist for offline use" }).clicked() {
                                if all_done { self.remove_downloads(&remote_paths); } else { self.download_paths(&remote_paths); }
                            }
                        }
                    }
                }
                if !self.selected_paths.is_empty() {
                    ui.label(egui::RichText::new(format!("{} selected", self.selected_paths.len())).size(12.0).color(crate::theme::muted()));
                    let remove_label = if self.active_playlist.is_some() { "Remove from playlist" } else { "Remove from library" };
                    if pill_button(ui, "trash", remove_label, false).clicked() {
                        remove_after_render = true;
                    }
                    let playlists: Vec<(usize, String)> = self.library.playlists.iter().enumerate().map(|(i, p)| (i, p.name.clone())).collect();
                    ui.menu_button("Add to playlist", |ui| {
                        ui.set_min_width(220.0);
                        if playlists.is_empty() { ui.label(egui::RichText::new("No playlists yet").color(crate::theme::muted())); }
                        for (i, name) in playlists {
                            if menu_item(ui, "playlist", &name).clicked() { self.add_selected_to_playlist(i); ui.close_menu(); }
                        }
                        ui.separator();
                        if menu_item(ui, "plus", "New playlist").clicked() { let sel = self.selected_paths.clone(); self.new_playlist_with(&sel); ui.close_menu(); }
                    });
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
    let (pill, _) = ui.allocate_exact_size(egui::vec2(320.0, 36.0), egui::Sense::hover());
    ui.painter().add(glass_shape(ctx, pill, 18.0));
    // Clicking the magnifying glass clears the search.
    let mag = egui::Rect::from_center_size(egui::pos2(pill.left() + 22.0, pill.center().y), egui::vec2(30.0, 30.0));
    let mresp = ui.interact(mag, ui.id().with("search_clear"), egui::Sense::click());
    let has_text = !self.search.is_empty();
    if has_text && mresp.hovered() { ui.painter().circle_filled(mag.center(), 14.0, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 18)); }
    paint_icon(ui.painter(), mag.center(), "search", if has_text && mresp.hovered() { crate::theme::text() } else { crate::theme::muted() });
    if has_text {
        let mresp = mresp.on_hover_text("Clear search").on_hover_cursor(egui::CursorIcon::PointingHand);
        if mresp.clicked() { self.search.clear(); }
    }
    // The All / Here switch sits at the right end of the search bar.
    let tog_rect = egui::Rect::from_min_max(egui::pos2(pill.right() - 58.0, pill.top() + 4.0), egui::pos2(pill.right() - 8.0, pill.bottom() - 4.0));
    let inner = egui::Rect::from_min_max(pill.left_top() + egui::vec2(42.0, 0.0), pill.right_bottom() - egui::vec2(62.0, 0.0));
    let isz = inner.size();
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
        // A fixed id: the buttons before the search bar change with the results (for example when nothing
        // matches), and an automatic id would then change too, which took the typing focus away.
        let r = ui.add_sized(isz, egui::TextEdit::singleline(&mut self.search)
            .id(egui::Id::new("wulfify_search_box"))
            .frame(false)
            .hint_text("Search tracks, artists, albums  (Ctrl+F)")
            .vertical_align(egui::Align::Center));
        self.search_focus_keys(&r);
    });
    let all_on = self.search_all;
    let tog = ui.interact(tog_rect, ui.id().with("search_scope"), egui::Sense::click());
    if tog.hovered() { ui.painter().rect_filled(tog_rect, 14.0, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 14)); }
    ui.painter().text(tog_rect.center(), egui::Align2::CENTER_CENTER, if all_on { "All" } else { "Here" }, egui::FontId::proportional(13.0), if all_on { crate::theme::accent() } else { crate::theme::muted() });
    let tog = tog
        .on_hover_text(if all_on { "Searching your whole library (click to search only this page)" } else { "Searching only this page (click to search the whole library)" })
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if tog.clicked() { self.search_all = !self.search_all; }
});
            });
            ui.add_space(10.0);

            ui.add_space(8.0);

            {
                let need = band.bottom() + 14.0 - ui.cursor().top();
                if need > 0.0 { ui.allocate_exact_size(egui::vec2(1.0, need), egui::Sense::hover()); }
            }
            let list_slot = ui.painter().add(egui::Shape::Noop);
            let list_out = egui::Frame::default().fill(egui::Color32::TRANSPARENT).rounding(egui::Rounding::same(20.0)).inner_margin(egui::Margin { left: 12.0, right: 12.0, top: 16.0, bottom: 16.0 }).show(ui, |ui| {
              // Column labels stay fixed above the scrolling rows.
              let number_w = 38.0_f32;
              let artwork_w = 48.0_f32;
              let hfull = if self.table_full > 1.0 { self.table_full.min(ui.available_width()) } else { ui.available_width() - 16.0 };
              let (widths, content_w) = self.table_widths(hfull, number_w);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_sized([number_w, 28.0], egui::Label::new(egui::RichText::new("#").size(14.0).strong().color(crate::theme::text())));
                    let labels = ["TITLE", "ALBUM", "RELEASE", "DATE ADDED", "DURATION", "SOURCE"];
                    for col in 0..6 {
                        let cell = ui.allocate_exact_size(egui::vec2(widths[col], 28.0), egui::Sense::hover()).0;
                        let label_pos = egui::pos2(cell.left() + if col == 0 { artwork_w + 12.0 } else { 8.0 }, cell.center().y);
                        let lr = ui.painter().with_clip_rect(cell).text(label_pos, egui::Align2::LEFT_CENTER, labels[col], egui::FontId::proportional(14.0), crate::theme::text());
                        if self.sort_column == col {
                            let ax = lr.right() + 10.0;
                            let ay = cell.center().y;
                            let pts = if self.sort_ascending { [egui::pos2(ax-4.0, ay+3.0), egui::pos2(ax+4.0, ay+3.0), egui::pos2(ax, ay-3.0)] } else { [egui::pos2(ax-4.0, ay-3.0), egui::pos2(ax+4.0, ay-3.0), egui::pos2(ax, ay+3.0)] };
                            ui.painter().add(egui::Shape::convex_polygon(pts.to_vec(), crate::theme::accent(), egui::Stroke::NONE));
                        }
                        let click_rect = egui::Rect::from_min_max(cell.min, egui::pos2(cell.right() - 7.0, cell.bottom()));
                        let click = ui.interact(click_rect, ui.id().with(("sort_col", col)), egui::Sense::click());
                        if click.clicked() {
                            if self.sort_column == col { self.sort_ascending = !self.sort_ascending; }
                            else { self.sort_column = col; self.sort_ascending = true; }
                        }
                        if col < 5 {
                            let grip_rect = egui::Rect::from_center_size(egui::pos2(cell.right(), cell.center().y), egui::vec2(12.0, 34.0));
                            let grip = ui.interact(grip_rect, ui.id().with(("resize_col", col)), egui::Sense::click_and_drag());
                            if grip.drag_started() {
                                self.column_drag_origin[col] = widths[col];
                                self.column_drag_start_x[col] = grip.interact_pointer_pos().map(|p| p.x).unwrap_or(cell.right());
                            }
                            if grip.dragged() {
                                let pointer_x = grip.interact_pointer_pos().map(|p| p.x).unwrap_or(self.column_drag_start_x[col]);
                                let delta = pointer_x - self.column_drag_start_x[col];
                                let min_width = if col == 0 { artwork_w + 52.0 } else { 70.0 };
                                let others: f32 = (0..5).filter(|c| *c != col).map(|c| widths[c]).sum();
                                let max_w = (content_w - others - 104.0).max(min_width);
                                let rendered = (self.column_drag_origin[col] + delta).max(min_width).min(max_w);
                                let base_total: f32 = self.column_widths[..5].iter().sum();
                                let scale = if base_total + 104.0 > content_w {
                                    ((content_w - 104.0) / base_total.max(1.0)).max(0.1)
                                } else { 1.0 };
                                self.column_widths[col] = rendered / scale;
                                ui.ctx().request_repaint();
                            }
                            if grip.drag_stopped() {
                                for i in 0..6 {
                                    self.lyrics_offsets.insert(format!("__col6_width_{i}"), self.column_widths[i] as f64);
                                }
                                settings::save_offsets(&self.lyrics_offsets);
                            }
                            if grip.hovered() || grip.dragged() {
                                ui.painter().line_segment([egui::pos2(cell.right(), cell.top() + 3.0), egui::pos2(cell.right(), cell.bottom() - 3.0)], egui::Stroke::new(2.0_f32, crate::theme::accent()));
                            }
                        }
                        // Like column, right after the title. Click to sort liked songs first.
                        if col == 0 {
                            let hcell = ui.allocate_exact_size(egui::vec2(HEART_W, 28.0), egui::Sense::hover()).0;
                            let hclick = ui.interact(hcell, ui.id().with("sort_liked"), egui::Sense::click());
                            let on = self.sort_column == 6;
                            let hc = if on { crate::theme::accent() } else if hclick.hovered() { crate::theme::text() } else { crate::theme::text() };
                            paint_heart(ui.painter(), hcell.center(), 16.0, hc, on);
                            if hclick.clicked() {
                                if on { self.sort_ascending = !self.sort_ascending; } else { self.sort_column = 6; self.sort_ascending = true; }
                            }
                            let _ = hclick.on_hover_text("Liked. Click to sort liked songs first");
                        }
                    }
                    // Download column: the icon is the label, a click cycles the filter (all / downloaded / not downloaded).
                    {
                        let dl_cell = ui.allocate_exact_size(egui::vec2(self.dl_w, 28.0), egui::Sense::hover()).0;
                        let active = self.dl_filter != 0;
                        let click = ui.interact(dl_cell, ui.id().with("dl_filter_col"), egui::Sense::click());
                        let col = if active { crate::theme::accent() } else if click.hovered() { crate::theme::text() } else { crate::theme::text() };
                        paint_icon(ui.painter(), dl_cell.center(), if self.dl_filter == 1 { "downloaded" } else { "download" }, col);
                        if click.clicked() { self.dl_filter = (self.dl_filter + 1) % 3; }
                        let _ = click.on_hover_text(match self.dl_filter { 1 => "Showing downloaded only. Click to show not downloaded", 2 => "Showing not downloaded only. Click to show all", _ => "Click to filter by downloaded" });
                        let grip_rect = egui::Rect::from_center_size(egui::pos2(dl_cell.left(), dl_cell.center().y), egui::vec2(12.0, 34.0));
                        let grip = ui.interact(grip_rect, ui.id().with("resize_dl"), egui::Sense::click_and_drag());
                        if grip.drag_started() {
                            self.dl_drag = (self.dl_w, grip.interact_pointer_pos().map(|p| p.x).unwrap_or(dl_cell.left()));
                        }
                        if grip.dragged() {
                            let x = grip.interact_pointer_pos().map(|p| p.x).unwrap_or(self.dl_drag.1);
                            self.dl_w = (self.dl_drag.0 - (x - self.dl_drag.1)).clamp(36.0, 200.0);
                            ui.ctx().request_repaint();
                        }
                        if grip.drag_stopped() {
                            self.lyrics_offsets.insert("__dl_w".to_string(), self.dl_w as f64);
                            settings::save_offsets(&self.lyrics_offsets);
                        }
                        if grip.hovered() || grip.dragged() {
                            ui.painter().line_segment([egui::pos2(dl_cell.left(), dl_cell.top() + 3.0), egui::pos2(dl_cell.left(), dl_cell.bottom() - 3.0)], egui::Stroke::new(2.0_f32, crate::theme::accent()));
                        }
                    }
                });
                ui.separator();
              let mut track_scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
              // Opening another playlist, album, artist or list always starts at the top.
              let view_key = self.current_view_key();
              let view_changed = view_key != self.table_view_key;
              if view_changed { self.table_view_key = view_key; }
              if search_changed || view_changed {
                  track_scroll = track_scroll.scroll_offset(egui::vec2(0.0, 0.0));
              }
              track_scroll.show(ui, |ui| {
                let full = ui.available_width();
                self.table_full = full;
                let number_w = 38.0_f32;
                let artwork_w = 48.0_f32;
                let (widths, _content_w) = self.table_widths(full, number_w);
                let title_w = (widths[0] - artwork_w - 12.0).max(24.0);
                // Ctrl+A selects all visible tracks. Selection is performed with row clicks:
                // Ctrl toggles an individual row; Shift selects the inclusive range.
                let select_all = ui.input(|i| i.key_pressed(egui::Key::A) && i.modifiers.command);
                if select_all {
                    for index in &visible { self.selected_paths.insert(self.library.tracks[*index].path.clone()); }
                }
                for (row, index) in visible.iter().enumerate() {
    let (row_rect, _) = ui.allocate_exact_size(
        egui::vec2(full, ROW_H),
        egui::Sense::hover(),
    );
    // Rows scrolled out of view only take their space: nothing is laid out, loaded or drawn for them.
    // (Before, every song in the list was built on every frame, even with thousands of songs.)
    if !ui.is_rect_visible(row_rect) { continue; }
    let t = self.library.tracks[*index].clone();
    let is_current = self.current == Some(*index);
    let selected = self.selected_paths.contains(&t.path);

    // Shorter selection and hover background, leaving a gap between rows.
    let background_rect = row_rect.shrink2(egui::vec2(0.0, 4.0));

    if selected {
        ui.painter().rect_filled(
            background_rect,
            10.0,
            crate::theme::row_selected(),
        );
    } else if is_current {
        ui.painter().rect_filled(
            background_rect,
            10.0,
            crate::theme::row_current(),
        );
    } else {
        let hv = ui.ctx().animate_bool_with_time(ui.id().with(("row_hover", *index)), ui.rect_contains_pointer(row_rect), 0.12);
        if hv > 0.01 {
            ui.painter().rect_filled(
                background_rect,
                10.0,
                crate::theme::row_hover(hv),
            );
        }
    }

    let mut x = row_rect.left();

    let number_rect = egui::Rect::from_min_size(
        egui::pos2(x, row_rect.top()),
        egui::vec2(number_w, ROW_H),
    );

    ui.painter().text(
        number_rect.center(),
        egui::Align2::CENTER_CENTER,
        if is_current { "\u{266B}".to_string() } else { (row + 1).to_string() },
        egui::FontId::proportional(12.0),
        if is_current { crate::theme::accent() } else { crate::theme::muted() },
    );

    x += number_w;

    let art_rect = egui::Rect::from_min_size(
        egui::pos2(x + 3.0, row_rect.center().y - 20.0),
        egui::vec2(40.0, 40.0),
    );

    ui.allocate_new_ui(
        egui::UiBuilder::new().max_rect(art_rect),
        |ui| { ui.add(self.cover(ctx, &t, 40.0)); },
    );

    x += artwork_w + 12.0;

    let title_rect = egui::Rect::from_min_size(
        egui::pos2(x, row_rect.top()),
        egui::vec2(title_w, ROW_H),
    );

    // Title on the first line, artist in a muted colour underneath it.
    let title_color = if is_current { crate::theme::accent() } else { crate::theme::text() };
    let title_font = if is_current { bold(14.0) } else { egui::FontId::proportional(14.0) };
    let title_clip = egui::Rect::from_min_max(title_rect.min, egui::pos2((title_rect.right() - 6.0).max(title_rect.left() + 24.0), title_rect.bottom()));
    let title_painter = ui.painter().with_clip_rect(title_clip);
    if t.artist.is_empty() {
        title_painter.text(
            egui::pos2(title_rect.left() + 2.0, title_rect.center().y),
            egui::Align2::LEFT_CENTER,
            &t.title,
            title_font.clone(),
            title_color,
        );
    } else {
        title_painter.text(
            egui::pos2(title_rect.left() + 2.0, title_rect.center().y - 9.0),
            egui::Align2::LEFT_CENTER,
            &t.title,
            title_font.clone(),
            title_color,
        );
        title_painter.text(
            egui::pos2(title_rect.left() + 2.0, title_rect.center().y + 9.0),
            egui::Align2::LEFT_CENTER,
            &t.artist,
            egui::FontId::proportional(12.0),
            crate::theme::muted(),
        );
    }

    x = row_rect.left() + number_w + widths[0];
    let heart_cell = egui::Rect::from_min_size(egui::pos2(x, row_rect.top()), egui::vec2(HEART_W, ROW_H));
    x += HEART_W;

    let album_rect = egui::Rect::from_min_size(
        egui::pos2(x, row_rect.top()),
        egui::vec2(widths[1], ROW_H),
    );

    ui.painter().with_clip_rect(album_rect).text(
        egui::pos2(album_rect.left() + 8.0, album_rect.center().y),
        egui::Align2::LEFT_CENTER,
        &t.album,
        egui::FontId::proportional(12.0),
        crate::theme::muted(),
    );

    x += widths[1];

    let year_rect = egui::Rect::from_min_size(
        egui::pos2(x, row_rect.top()),
        egui::vec2(widths[2], ROW_H),
    );

    ui.painter().text(
        egui::pos2(year_rect.left() + 20.0, year_rect.center().y),
        egui::Align2::LEFT_CENTER,
        if t.release_year().is_empty() { "\u{2014}" } else { t.release_year() },
        egui::FontId::proportional(12.0),
        crate::theme::muted(),
    );

    x += widths[2];

    let added_rect = egui::Rect::from_min_size(
        egui::pos2(x, row_rect.top()),
        egui::vec2(widths[3], ROW_H),
    );

    let added_txt = format_date(self.added_at(&t, liked_only));
    ui.painter().with_clip_rect(added_rect).text(
        egui::pos2(added_rect.left() + 20.0, added_rect.center().y),
        egui::Align2::LEFT_CENTER,
        added_txt,
        egui::FontId::proportional(12.0),
        crate::theme::muted(),
    );

    x += widths[3];

    let time_rect = egui::Rect::from_min_size(
        egui::pos2(x, row_rect.top()),
        egui::vec2(widths[4], ROW_H),
    );

    ui.painter().text(
        egui::pos2(time_rect.left() + 30.0, time_rect.center().y),
        egui::Align2::LEFT_CENTER,
        format_time(t.duration_secs),
        egui::FontId::proportional(12.0),
        crate::theme::muted(),
    );

    x += widths[4];

    let source_rect = egui::Rect::from_min_size(
        egui::pos2(x, row_rect.top()),
        egui::vec2(widths[5], ROW_H),
    );

    ui.painter().with_clip_rect(egui::Rect::from_min_max(source_rect.min, egui::pos2(source_rect.right() - 6.0, source_rect.bottom()))).text(
        egui::pos2(source_rect.left() + 16.0, source_rect.center().y),
        egui::Align2::LEFT_CENTER,
        self.source_of(&t),
        egui::FontId::proportional(12.0),
        crate::theme::muted(),
    );

    let row_response = ui.interact(
        row_rect,
        ui.id().with(("track_row", *index)),
        egui::Sense::click(),
    );
    // Song rows keep the arrow (as in Spotify); their heart, download and links still get the hand.
    no_hand(ui.ctx(), row_response.id);

    // Like / unlike heart in its own column.
    {
        let heart_rect = egui::Rect::from_center_size(heart_cell.center(), egui::vec2(28.0, 28.0));
        let hresp = ui.interact(heart_rect, ui.id().with(("track_like", *index)), egui::Sense::click());
        let is_liked = self.library.liked.contains_key(&t.path);
        let hcol = if is_liked { crate::theme::accent() } else if hresp.hovered() { crate::theme::text() } else { crate::theme::dimmed() };
        paint_heart(ui.painter(), heart_rect.center(), 18.0, hcol, is_liked);
        if hresp.clicked() {
            let lp = t.path.clone();
            self.library.toggle_like(&lp);
            self.library.save();
            self.push_fav(&lp);
        }
        let _ = hresp.on_hover_text(if is_liked { "Remove from Liked songs" } else { "Add to Liked songs" }).on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    if server::is_remote(&t.path) {
        let dl_key = server::download_key(&t.path);
        let is_dl = dl_key.as_ref().map_or(false, |k| self.downloaded.contains(k));
        let is_busy = dl_key.as_ref().map_or(false, |k| self.downloading.contains(k));
        let dl_rect = egui::Rect::from_center_size(egui::pos2(row_rect.right() - self.dl_w / 2.0, row_rect.center().y), egui::vec2(28.0, 28.0));
        let dl_resp = ui.interact(dl_rect, ui.id().with(("track_dl", *index)), egui::Sense::click());
        let pulse = (150.0 + 100.0 * (ui.input(|i| i.time) * 6.0).sin()) as u8;
        let dl_color = if is_dl { crate::theme::accent() }
            else if is_busy { egui::Color32::from_rgba_unmultiplied(225, 225, 230, pulse) }
            else if dl_resp.hovered() { crate::theme::text() }
            else { crate::theme::muted() };
        paint_icon(ui.painter(), dl_rect.center(), if is_dl { "downloaded" } else { "download" }, dl_color);
        if dl_resp.clicked() { self.toggle_download(&t.path); }
        let _ = dl_resp.on_hover_text(if is_dl { "Downloaded for offline use. Click to remove" } else if is_busy { "Downloading..." } else { "Download for offline use" });
    }
    if row_response.clicked() {
    let modifiers = ui.input(|i| i.modifiers);

    if modifiers.shift {
        if let Some(anchor) = self.last_clicked {
            if let Some(anchor_row) = visible.iter().position(|v| *v == anchor) {
                let lo = anchor_row.min(row);
                let hi = anchor_row.max(row);

                // Add the whole range without clearing existing selections.
                for idx in &visible[lo..=hi] {
                    self.selected_paths.insert(
                        self.library.tracks[*idx].path.clone()
                    );
                }
            } else {
                // Anchor is no longer visible, so just add this track.
                self.selected_paths.insert(t.path.clone());
            }
        } else {
            self.selected_paths.insert(t.path.clone());
            self.last_clicked = Some(*index);
        }

        // Don't move the anchor when shift-clicking.
    } else if modifiers.command || modifiers.ctrl {
        // Ctrl-click toggles this track without affecting other selections.
        if !self.selected_paths.remove(&t.path) {
            self.selected_paths.insert(t.path.clone());
        }

        // This becomes the starting point for the next shift-click range.
        self.last_clicked = Some(*index);
    } else {
        // Normal click resets selection.
        self.selected_paths.clear();
        self.selected_paths.insert(t.path.clone());
        self.last_clicked = Some(*index);

    }
}
if row_response.double_clicked() && !ui.input(|i| i.modifiers.shift || i.modifiers.command || i.modifiers.ctrl) {
    self.selected_paths.clear();
    self.selected_paths.insert(t.path.clone());
    self.last_clicked = Some(*index);
    self.shuffle_q.clear();
    self.context = visible.iter().map(|i| self.library.tracks[*i].path.clone()).collect();
    self.context_key = self.current_view_key();
    self.played.clear();
    self.play_index(*index);
}
                    row_response.context_menu(|ui| {
                        ui.set_min_width(220.0);
                        let targets: HashSet<PathBuf> = if self.selected_paths.contains(&t.path) { self.selected_paths.clone() } else { [t.path.clone()].into_iter().collect() };
                        if menu_item(ui, "play", "Play").clicked() {
                            self.shuffle_q.clear(); self.context = visible.iter().map(|i| self.library.tracks[*i].path.clone()).collect();
                            self.context_key = self.current_view_key();
                            self.played.clear();
                            self.play_index(*index);
                            ui.close_menu();
                        }
                        if menu_item(ui, "queue_next", "Play next").clicked() { self.queue_next(&targets); ui.close_menu(); }
                        if menu_item(ui, "queue_add", "Add to queue").clicked() { self.queue_add(&targets); ui.close_menu(); }
                        if menu_item(ui, "edit", "Edit details").clicked() { self.open_edit(t.path.clone()); ui.close_menu(); }
                        {
                            let remote_targets: Vec<PathBuf> = targets.iter().filter(|p| server::is_remote(p)).cloned().collect();
                            if !remote_targets.is_empty() {
                                let any_missing = remote_targets.iter().any(|p| !self.is_downloaded(p));
                                if any_missing {
                                    if menu_item(ui, "download", "Download for offline use").clicked() { self.download_paths(&remote_targets); ui.close_menu(); }
                                } else if menu_item(ui, "downloaded", "Remove download").clicked() {
                                    self.remove_downloads(&remote_targets);
                                    ui.close_menu();
                                }
                            }
                        }
                        ui.add_space(4.0);
                        ui.separator();
                        ui.label(egui::RichText::new("ADD TO PLAYLIST").size(10.0).strong().family(bold_family()).color(crate::theme::muted()));
                        let playlists: Vec<(usize, String)> = self.library.playlists.iter().enumerate().map(|(i, p)| (i, p.name.clone())).collect();
                        if playlists.is_empty() { ui.label(egui::RichText::new("No playlists yet").size(12.0).color(crate::theme::muted())); }
                        egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                            for (pi, name) in playlists {
                                if menu_item(ui, "playlist", &name).clicked() { self.add_paths_to_playlist(pi, &targets); ui.close_menu(); }
                            }
                        });
                        if menu_item(ui, "plus", "New playlist from selection").clicked() { self.new_playlist_with(&targets); ui.close_menu(); }
                        ui.add_space(4.0);
                        ui.separator();
                        if let Some(pi) = self.active_playlist {
                            if menu_item(ui, "trash", "Remove from this playlist").clicked() {
                                if let Some(pl) = self.library.playlists.get_mut(pi) { pl.tracks.retain(|path| !targets.contains(path)); }
                                let removed: Vec<PathBuf> = targets.iter().cloned().collect();
                                self.push_playlist_remove(pi, removed);
                                self.selected_paths.clear(); self.library.save(); ui.close_menu();
                            }
                        } else if menu_item(ui, "trash", "Remove from library").clicked() {
                            self.selected_paths = targets.clone();
                            remove_after_render = true;
                            ui.close_menu();
                        }
                    });
                }
                // Empty space under short lists (click to clear the selection). Based on the list's own
                // height, not on the scroll position, so the list does not keep growing at the bottom.
                let rest_h = (ui.clip_rect().height() - ui.min_rect().height()).max(24.0);
                let (_, rest) = ui.allocate_exact_size(egui::vec2(ui.available_width(), rest_h), egui::Sense::click());
                no_hand(ctx, rest.id);
                if rest.clicked() { self.selected_paths.clear(); self.last_clicked = None; }
              });
            });
            ui.painter().set(list_slot, glass_shape(ctx, list_out.response.rect, 20.0));
            if remove_after_render {
                self.remove_selected();
            }
            if background_click.clicked() {
                self.selected_paths.clear();
                self.last_clicked = None;
            }
            }
            self.page_slide(ctx, page_layer, page_area, page_start, lt);
        });
        if self.lyrics_t > 0.001 && self.lyrics_t < 0.999 {
            let cr = self.content_rect;
            let r = cr.translate(egui::vec2(0.0, (1.0 - self.lyrics_t) * (cr.height() + 30.0)));
            egui::Area::new("lyrics_slide".into()).order(egui::Order::Middle).fixed_pos(r.min).movable(false).constrain(false).show(ctx, |ui| {
                ui.set_clip_rect(cr);
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(r), |ui| self.lyrics_view(ctx, ui));
            });
        }
    }
}

// Page switch timing (seconds): the old page slides down and fades out, the new one starts once the
// old one is gone and slides up while fading in (1 s in all).
const PAGE_OUT: f32 = 0.45;
const PAGE_IN_AT: f32 = 0.5;
const PAGE_IN: f32 = 0.5;

// A line of clickable names ("Eminem, Dr Dre, 50 Cent"). Each name underlines on hover; returns the
// index of the one clicked. Names that do not fit are cut off at the edge.
fn link_line(ui: &mut egui::Ui, names: &[String], font: egui::FontId, color: egui::Color32, max_w: f32, id: egui::Id) -> Option<usize> {
    let h = ui.fonts(|f| f.row_height(&font));
    let sep = ui.fonts(|f| f.layout_no_wrap(", ".to_string(), font.clone(), color));
    // Only as wide as the names need (up to max_w), so whatever comes after it sits close by.
    let total: f32 = names.iter().map(|n| ui.fonts(|f| f.layout_no_wrap(n.clone(), font.clone(), color).size().x)).sum::<f32>()
        + sep.size().x * names.len().saturating_sub(1) as f32;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(total.min(max_w).max(1.0), h), egui::Sense::hover());
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let mut x = rect.left();
    let mut clicked = None;
    for (i, n) in names.iter().enumerate() {
        if x >= rect.right() { break; }
        let probe = ui.fonts(|f| f.layout_no_wrap(n.clone(), font.clone(), color));
        let w = probe.size().x;
        let r = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(w.min(rect.right() - x), h));
        let resp = ui.interact(r, id.with(i), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let c = if resp.hovered() { crate::theme::text() } else { color };
        let g = ui.fonts(|f| f.layout_no_wrap(n.clone(), font.clone(), c));
        p.galley(r.min, g, c);
        if resp.hovered() { p.line_segment([egui::pos2(r.left(), r.bottom() - 1.0), egui::pos2(r.right(), r.bottom() - 1.0)], egui::Stroke::new(1.0_f32, c)); }
        if resp.clicked() { clicked = Some(i); }
        x += w;
        if i + 1 < names.len() {
            let sw = sep.size().x;
            p.galley(egui::pos2(x, rect.top()), sep.clone(), color);
            x += sw;
        }
    }
    clicked
}

// Buttons used in dialogs: the main action is white with black text, the other dark with white text.
fn primary_button(label: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(label.to_string()).color(egui::Color32::BLACK).family(bold_family()))
        .fill(crate::theme::text()).rounding(egui::Rounding::same(16.0)).min_size(egui::vec2(88.0, 32.0))
}

fn secondary_button(label: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(label.to_string()).color(crate::theme::text()))
        .fill(crate::theme::controls()).stroke(egui::Stroke::new(1.0_f32, crate::theme::controls_light()))
        .rounding(egui::Rounding::same(16.0)).min_size(egui::vec2(88.0, 32.0))
}

fn draw_small_icon(ui: &mut egui::Ui, kind: &str) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
    paint_icon(ui.painter(), rect.center(), kind, crate::theme::dimmed());
}

fn icon_tex(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::new("app_icon_tex");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) { return t; }
    let img = image::load_from_memory(include_bytes!("../assets/icon.webp")).expect("icon").to_rgba8();
    let img = image::imageops::resize(&img, 96, 96, image::imageops::FilterType::Lanczos3);
    let size = [img.width() as usize, img.height() as usize];
    let tex = ctx.load_texture("app_icon", egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

fn bg_tex(ctx: &egui::Context, blurred: bool) -> egui::TextureHandle {
    // An own picture from Settings > Style, or the built-in one (also when the file cannot be read).
    let custom: String = ctx.data(|d| d.get_temp::<String>(egui::Id::new("bg_image_path"))).unwrap_or_default();
    // One slot per kind: a new picture replaces the old one, so the old picture's graphics memory is
    // freed (before, every picture used stayed loaded until Wulfify was closed).
    let id = egui::Id::new(if blurred { "bg_tex_blur" } else { "bg_tex_sharp" });
    if let Some((k, t)) = ctx.data(|d| d.get_temp::<(String, egui::TextureHandle)>(id)) {
        if k == custom { return t; }
    }
    let own = if custom.is_empty() { None } else {
        std::fs::read(&custom).ok().and_then(|b| image::load_from_memory(&b).ok()).map(|i| {
            let i = if i.width().max(i.height()) > 3840 { i.resize(3840, 3840, image::imageops::FilterType::Triangle) } else { i };
            i.to_rgba8()
        })
    };
    let img = own.unwrap_or_else(|| image::load_from_memory(include_bytes!("../assets/bg.webp")).expect("bg").to_rgba8());
    let img = if blurred {
        // Small and soft, keeping the picture's proportions so it lines up with the sharp one.
        let h = ((96.0 * img.height() as f32 / img.width().max(1) as f32).round() as u32).max(1);
        let small = image::imageops::resize(&img, 96, h, image::imageops::FilterType::Triangle);
        image::imageops::blur(&small, 2.0)
    } else { img };
    let size = [img.width() as usize, img.height() as usize];
    let tex = ctx.load_texture(if blurred { "bg_blur" } else { "bg_sharp" }, egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, (custom, tex.clone())));
    tex
}

// The picture background as seen through the panels, at the Frost amount from Settings > Style.
// 0 is the sharp picture itself. Otherwise a 640 px copy of the picture (made once per picture) is
// shrunk and blurred: the smaller and softer, the more frosted, and stretching it back up over the
// panel does the rest. Only the current amount is kept; moving the slider rebuilds it in a few ms.
fn bg_frost_tex(ctx: &egui::Context, frost: u8) -> egui::TextureHandle {
    if frost == 0 { return bg_tex(ctx, false); }
    let custom: String = ctx.data(|d| d.get_temp::<String>(egui::Id::new("bg_image_path"))).unwrap_or_default();
    let key = format!("{custom}|{frost}");
    let slot = egui::Id::new("bg_frost_slot");
    if let Some((k, t)) = ctx.data(|d| d.get_temp::<(String, egui::TextureHandle)>(slot)) {
        if k == key { return t; }
    }
    // The 640 px copy, kept per picture (about 1 MB) so the slider never decodes the full picture again.
    let mid_id = egui::Id::new(("bg_mid", custom.clone()));
    let mid: std::sync::Arc<image::RgbaImage> = match ctx.data(|d| d.get_temp::<std::sync::Arc<image::RgbaImage>>(mid_id)) {
        Some(m) => m,
        None => {
            let full = if custom.is_empty() { None } else { std::fs::read(&custom).ok().and_then(|b| image::load_from_memory(&b).ok()) }
                .unwrap_or_else(|| image::load_from_memory(include_bytes!("../assets/bg.webp")).expect("bg"));
            let m = std::sync::Arc::new(full.resize(640, 640, image::imageops::FilterType::Triangle).to_rgba8());
            ctx.data_mut(|d| d.insert_temp(mid_id, m.clone()));
            m
        }
    };
    let f = frost as f32 / 100.0;
    // 1 % ~ 600 px wide and barely soft, 80 % (the default, the old look) ~ 100 px, 100 % = 64 px and softest.
    let w = ((640.0 * 0.1f32.powf(f)).round() as u32).clamp(32, mid.width().max(32));
    let h = ((w as f32 * mid.height() as f32 / mid.width().max(1) as f32).round() as u32).max(1);
    let small = image::imageops::resize(mid.as_ref(), w, h, image::imageops::FilterType::Triangle);
    let img = image::imageops::blur(&small, 0.4 + 1.6 * f);
    let size = [img.width() as usize, img.height() as usize];
    let tex = ctx.load_texture("bg_frost", egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(slot, (key, tex.clone())));
    tex
}

// Frosted glass: a blurred copy of the window background (aligned to the screen) with a dark tint and a light border.
fn glass_shape(ctx: &egui::Context, rect: egui::Rect, rounding: f32) -> egui::Shape {
    let screen = ctx.screen_rect();
    // Flowing glass on: the same moving picture as behind it, lifted a little, with a brighter edge.
    let flow = ctx.data(|d| d.get_temp::<Option<egui::TextureId>>(egui::Id::new("glass_flow_tex"))).flatten();
    if let Some(id) = flow {
        // Dark glass: the moving background seen through the pane, enlarged very slightly (like a lens)
        // and already soft, under a see-through blue-black filter, with a faint rim. The panes use the
        // very same picture as the background, so they can only ever be darker than what is around them.
        let to_uv = |p: egui::Pos2| egui::pos2((p.x - screen.min.x) / screen.width().max(1.0), (p.y - screen.min.y) / screen.height().max(1.0));
        let lens = rect.shrink2(rect.size() * 0.02);
        let uv = egui::Rect::from_min_max(to_uv(lens.min), to_uv(lens.max));
        let r = egui::Rounding::same(rounding);
        let mut seen = egui::epaint::RectShape::filled(rect, r, egui::Color32::WHITE);
        seen.fill_texture_id = id;
        seen.uv = uv;
        let filter = egui::Shape::rect_filled(rect, r, crate::theme::container(1.0));
        let rim = egui::Shape::rect_stroke(rect, r, egui::Stroke::new(1.0_f32, crate::theme::border(26)));
        return egui::Shape::Vec(vec![egui::Shape::Rect(seen), filter, rim]);
    }
    let tex = bg_frost_tex(ctx, crate::theme::get().frost);
    // The part of the (cropped to fill) background picture that is behind this panel.
    let full = images::cover_uv(screen.size(), tex.size_vec2(), 0.5);
    let to_uv = |p: egui::Pos2| egui::pos2(
        full.min.x + (p.x - screen.min.x) / screen.width().max(1.0) * full.width(),
        full.min.y + (p.y - screen.min.y) / screen.height().max(1.0) * full.height(),
    );
    let uv = egui::Rect::from_min_max(to_uv(rect.min), to_uv(rect.max));
    let r = egui::Rounding::same(rounding);
    let mut blur = egui::epaint::RectShape::filled(rect, r, egui::Color32::WHITE);
    blur.fill_texture_id = tex.id();
    blur.uv = uv;
    // Picture background: the same panel colour, at about half the strength.
    let tint = egui::Shape::rect_filled(rect, r, crate::theme::container(0.48));
    let border = egui::Shape::rect_stroke(rect, r, egui::Stroke::new(1.5_f32, crate::theme::border(38)));
    egui::Shape::Vec(vec![egui::Shape::Rect(blur), tint, border])
}

fn lerp_c(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    egui::Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

// Rounded bar with a left-to-right colour gradient up to `frac`.
fn paint_gradient_bar(p: &egui::Painter, rail: egui::Rect, frac: f32, c1: egui::Color32, c2: egui::Color32) {
    let h = rail.height();
    p.rect_filled(rail, h / 2.0, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 34));
    let frac = frac.clamp(0.0, 1.0);
    if frac <= 0.0 { return; }
    let x1 = rail.left() + rail.width() * frac;
    let end = lerp_c(c1, c2, frac);
    let mut m = egui::epaint::Mesh::default();
    m.colored_vertex(egui::pos2(rail.left(), rail.top()), c1);
    m.colored_vertex(egui::pos2(x1, rail.top()), end);
    m.colored_vertex(egui::pos2(x1, rail.bottom()), end);
    m.colored_vertex(egui::pos2(rail.left(), rail.bottom()), c1);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(m));
    p.circle_filled(egui::pos2(rail.left(), rail.center().y), h / 2.0, c1);
    p.circle_filled(egui::pos2(x1, rail.center().y), h / 2.0, end);
}

fn paint_glow(p: &egui::Painter, c: egui::Pos2, radius: f32, col: egui::Color32) {
    let n = 40usize;
    let mut mesh = egui::epaint::Mesh::default();
    mesh.colored_vertex(c, col);
    for i in 0..n {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        mesh.colored_vertex(c + egui::vec2(a.cos(), a.sin()) * radius, egui::Color32::TRANSPARENT);
    }
    for i in 0..n { mesh.add_triangle(0, (1 + i) as u32, (1 + (i + 1) % n) as u32); }
    p.add(egui::Shape::mesh(mesh));
}

fn format_bytes(b: u64) -> String {
    if b >= 1_000_000_000 { format!("{:.1} GB", b as f64 / 1e9) }
    else if b >= 1_000_000 { format!("{:.0} MB", b as f64 / 1e6) }
    else { format!("{:.0} KB", b as f64 / 1e3) }
}

fn format_total(secs: f64) -> String {
    let mins = (secs / 60.0).round() as u64;
    let (h, m) = (mins / 60, mins % 60);
    if h == 0 { return format!("{} minute{}", m, if m == 1 { "" } else { "s" }); }
    let hs = format!("{} hour{}", h, if h == 1 { "" } else { "s" });
    if m == 0 { hs } else { format!("{} {} minute{}", hs, m, if m == 1 { "" } else { "s" }) }
}

fn banner_tex(ctx: &egui::Context, variant: usize) -> egui::TextureHandle {
    let v = variant % 4;
    let id = egui::Id::new(("banner_tex", v));
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) { return t; }
    let bytes: &[u8] = match v {
        0 => include_bytes!("../assets/banner_0.webp"),
        1 => include_bytes!("../assets/banner_1.webp"),
        2 => include_bytes!("../assets/banner_2.webp"),
        _ => include_bytes!("../assets/banner_3.webp"),
    };
    let img = image::load_from_memory(bytes).expect("banner").to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let tex = ctx.load_texture(format!("banner_{v}"), egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

fn heart_tex(ctx: &egui::Context, filled: bool) -> egui::TextureHandle {
    let id = egui::Id::new(if filled { "heart_fill_tex" } else { "heart_line_tex" });
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) { return t; }
    let bytes: &[u8] = if filled { include_bytes!("../assets/heart_fill.webp") } else { include_bytes!("../assets/heart_line.webp") };
    let img = image::load_from_memory(bytes).expect("heart texture").to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let tex = ctx.load_texture(if filled { "heart_fill" } else { "heart_line" }, egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

fn paint_heart(p: &egui::Painter, m: egui::Pos2, s: f32, c: egui::Color32, filled: bool) {
    let tex = heart_tex(p.ctx(), filled);
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    p.image(tex.id(), egui::Rect::from_center_size(m, egui::vec2(s, s)), uv, c);
}

fn paint_icon(p: &egui::Painter, m: egui::Pos2, kind: &str, c: egui::Color32) {
    let stroke = egui::Stroke::new(1.6_f32, c);
    let v = |x: f32, y: f32| m + egui::vec2(x, y);
    let seg = |a: (f32, f32), b: (f32, f32)| { p.line_segment([v(a.0, a.1), v(b.0, b.1)], stroke); };
    match kind {
        "music" => {
            seg((3.0, -6.0), (3.0, 4.0));
            seg((3.0, -6.0), (7.0, -7.0));
            p.circle_filled(v(-1.0, 5.0), 2.5, c);
            p.circle_filled(v(5.0, 3.0), 2.5, c);
        }
        "music_library" => {
            p.text(m, egui::Align2::CENTER_CENTER, "\u{266B}", egui::FontId::proportional(30.0), c);
        }
        "album" => {
            p.circle_stroke(m, 9.0, stroke);
            p.circle_stroke(m, 3.0, stroke);
        }
        "artist" => {
            p.circle_stroke(v(0.0, -4.5), 4.0, stroke);
            seg((-8.0, 9.0), (-6.0, 3.0));
            seg((-6.0, 3.0), (6.0, 3.0));
            seg((6.0, 3.0), (8.0, 9.0));
        }
        "settings" => {
            p.circle_stroke(m, 3.5, stroke);
            p.circle_stroke(m, 6.5, stroke);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let (sn, cs) = a.sin_cos();
                seg((cs * 6.5, sn * 6.5), (cs * 9.0, sn * 9.0));
            }
        }
        "download" => {
            seg((0.0, -7.0), (0.0, 3.0));
            seg((0.0, 3.0), (-4.0, -1.0));
            seg((0.0, 3.0), (4.0, -1.0));
            seg((-6.0, 7.0), (6.0, 7.0));
        }
        "downloaded" => {
            p.circle_stroke(m, 8.0, stroke);
            seg((-4.0, 0.0), (-1.0, 3.0));
            seg((-1.0, 3.0), (4.0, -3.5));
        }
        "add" => {
            p.rect_stroke(egui::Rect::from_center_size(m, egui::vec2(12.0, 12.0)), 2.0, stroke);
            seg((0.0, -4.0), (0.0, 4.0));
            seg((-4.0, 0.0), (4.0, 0.0));
        }
        "plus" => { seg((0.0, -6.0), (0.0, 6.0)); seg((-6.0, 0.0), (6.0, 0.0)); }
        "folder" => {
            let r = egui::Rect::from_min_max(v(-7.0, -4.0), v(7.0, 5.0));
            p.rect_stroke(r, 1.5, stroke);
            p.line_segment([r.left_top(), r.left_top() + egui::vec2(4.0, 0.0)], stroke);
        }
        "playlist" => {
            for y in [-5.0, 0.0, 5.0] { seg((-6.0, y), (6.0, y)); p.circle_filled(v(-9.0, y), 1.4, c); }
        }
        "heart" => paint_heart(p, m, 26.0, c, true),
        "heart_outline" => paint_heart(p, m, 26.0, c, false),
        "search" => {
            p.circle_stroke(v(-2.0, -2.0), 4.5, stroke);
            seg((1.5, 1.5), (6.0, 6.0));
        }
        "trash" => {
            seg((-6.0, -4.0), (6.0, -4.0));
            seg((-2.0, -4.0), (-2.0, -6.5)); seg((-2.0, -6.5), (2.0, -6.5)); seg((2.0, -6.5), (2.0, -4.0));
            seg((-5.0, -4.0), (-4.0, 6.0)); seg((-4.0, 6.0), (4.0, 6.0)); seg((4.0, 6.0), (5.0, -4.0));
            seg((-1.5, -1.0), (-1.5, 3.5)); seg((1.5, -1.0), (1.5, 3.5));
        }
        "edit" => {
            p.line_segment([v(-4.0, 4.0), v(5.0, -5.0)], egui::Stroke::new(3.0_f32, c));
            seg((-7.0, 7.0), (0.0, 7.0));
        }
        "play" => { p.add(egui::Shape::convex_polygon(vec![v(-4.0, -6.0), v(-4.0, 6.0), v(6.0, 0.0)], c, egui::Stroke::NONE)); }
        "queue_next" => {
            seg((-9.0, -5.0), (3.0, -5.0)); seg((-9.0, 0.0), (3.0, 0.0));
            p.add(egui::Shape::convex_polygon(vec![v(-9.0, 3.0), v(-9.0, 9.0), v(-4.0, 6.0)], c, egui::Stroke::NONE));
            seg((-2.0, 6.0), (3.0, 6.0));
        }
        "queue_add" => {
            for y in [-5.0, 0.0, 5.0] { seg((-9.0, y), (1.0, y)); }
            seg((7.0, -1.0), (7.0, 7.0)); seg((3.0, 3.0), (11.0, 3.0));
        }
        "close" => { seg((-5.0, -5.0), (5.0, 5.0)); seg((-5.0, 5.0), (5.0, -5.0)); }
        "chevron_left" => { seg((3.0, -6.0), (-3.0, 0.0)); seg((-3.0, 0.0), (3.0, 6.0)); }
        "chevron_right" => { seg((-3.0, -6.0), (3.0, 0.0)); seg((3.0, 0.0), (-3.0, 6.0)); }
        "up" => { seg((0.0, 7.0), (0.0, -7.0)); seg((-5.0, -2.0), (0.0, -7.0)); seg((0.0, -7.0), (5.0, -2.0)); }
        "down" => { seg((0.0, -7.0), (0.0, 7.0)); seg((-5.0, 2.0), (0.0, 7.0)); seg((0.0, 7.0), (5.0, 2.0)); }
        "home" => {
            seg((-8.0, -1.0), (0.0, -8.0)); seg((0.0, -8.0), (8.0, -1.0));
            seg((-6.0, -2.5), (-6.0, 7.0)); seg((-6.0, 7.0), (6.0, 7.0)); seg((6.0, 7.0), (6.0, -2.5));
            seg((-2.0, 7.0), (-2.0, 2.0)); seg((-2.0, 2.0), (2.0, 2.0)); seg((2.0, 2.0), (2.0, 7.0));
        }
        "image" => {
            let r = egui::Rect::from_min_max(v(-7.0, -6.0), v(7.0, 6.0));
            p.rect_stroke(r, 2.0, stroke);
            seg((-6.0, 5.0), (-2.0, 0.0)); seg((-2.0, 0.0), (1.0, 3.0)); seg((1.0, 3.0), (3.0, 1.0)); seg((3.0, 1.0), (6.0, 5.0));
            p.circle_filled(v(3.0, -2.5), 1.4, c);
        }
        _ => {}
    }
}

fn pill_button(ui: &mut egui::Ui, icon: &str, label: &str, primary: bool) -> egui::Response {
    let fg = if primary { egui::Color32::BLACK } else { crate::theme::text() };
    let galley = ui.painter().layout_no_wrap(label.to_string(), egui::FontId::proportional(13.0), fg);
    let icon_w = if icon.is_empty() { 0.0 } else { 24.0 };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(32.0 + icon_w + galley.size().x, 34.0), egui::Sense::click());
    let bg = if primary { if resp.hovered() { crate::theme::highlight() } else { crate::theme::accent() } }
        else if resp.hovered() { crate::theme::controls_light() } else { crate::theme::controls() };
    ui.painter().rect_filled(rect, 17.0, bg);
    let mut x = rect.left() + 16.0;
    if !icon.is_empty() { paint_icon(ui.painter(), egui::pos2(x + 8.0, rect.center().y), icon, fg); x += icon_w; }
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn menu_item(ui: &mut egui::Ui, icon: &str, label: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(220.0, 30.0), egui::Sense::click());
    if resp.hovered() { ui.painter().rect_filled(rect, 6.0, crate::theme::controls()); }
    paint_icon(ui.painter(), egui::pos2(rect.left() + 18.0, rect.center().y), icon, crate::theme::text_soft());
    ui.painter().text(egui::pos2(rect.left() + 38.0, rect.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(13.0), crate::theme::text());
    resp
}

fn flat_icon_button(ui: &mut egui::Ui, kind: &str, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    if resp.hovered() { ui.painter().rect_filled(rect, 6.0, crate::theme::controls()); }
    paint_icon(ui.painter(), rect.center(), kind, if resp.hovered() { crate::theme::text() } else { crate::theme::dimmed() });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn sidebar_row(ui: &mut egui::Ui, icon: &str, label: &str, sub: &str, selected: bool, compact: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 58.0), egui::Sense::click());
    if selected { ui.painter().rect_filled(rect, 12.0, crate::theme::row_selected()); }
    else if resp.hovered() { ui.painter().rect_filled(rect, 8.0, crate::theme::row_hover(1.0)); }
    let art_x = if compact { rect.center().x - 23.0 } else { rect.left() + 7.0 };
    let art = egui::Rect::from_min_size(egui::pos2(art_x, rect.center().y - 23.0), egui::vec2(46.0, 46.0));
    ui.painter().rect_filled(art, 4.0, crate::theme::controls());
    paint_icon(ui.painter(), art.center(), icon, crate::theme::text());
    if !compact {
        let clip = egui::Rect::from_min_max(egui::pos2(art.right() + 10.0, rect.top()), egui::pos2(rect.right() - 6.0, rect.bottom()));
        let p = ui.painter().with_clip_rect(clip);
        p.text(egui::pos2(clip.left(), rect.center().y - 8.0), egui::Align2::LEFT_CENTER, label, if selected { bold(15.0) } else { egui::FontId::proportional(15.0) }, crate::theme::text());
        p.text(egui::pos2(clip.left(), rect.center().y + 9.0), egui::Align2::LEFT_CENTER, sub, egui::FontId::proportional(11.0), crate::theme::muted());
    }
    let resp = if compact { resp.on_hover_text(label) } else { resp };
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(10.0);
    ui.label(egui::RichText::new(text).size(10.0).strong().family(bold_family()).color(crate::theme::muted()));
    ui.add_space(4.0);
}

fn icon_button(ui: &mut egui::Ui, size: egui::Vec2, kind: &str, active: bool, primary: bool) -> egui::Response {
let fill = if primary {
    crate::theme::buttons()
} else if active && kind != "shuffle" && kind != "repeat" && kind != "repeat_one" {
    egui::Color32::from_rgba_unmultiplied(220, 220, 225, 18)
} else {
    egui::Color32::TRANSPARENT
};

    let response = ui.add_sized(
    size,
    egui::Button::new(egui::RichText::new(" "))
        .fill(fill)
        .stroke(egui::Stroke::NONE)
        .rounding(egui::Rounding::same(if primary {
            size.x.min(size.y) / 2.0
        } else {
            8.0
        }))
);

    let r = response.rect;
    let p = ui.painter();
    // The play button's symbol is dark or light, whichever reads on the button colour.
    let c = if primary {
        let b = crate::theme::buttons();
        if (b.r() as u32 * 3 + b.g() as u32 * 6 + b.b() as u32) / 10 > 140 { egui::Color32::BLACK } else { egui::Color32::WHITE }
    } else if active {
        crate::theme::accent()
    } else {
        crate::theme::buttons()
    };

    let mid = r.center();
    let stroke = egui::Stroke::new(1.8_f32, c);

    let tri = |points: [egui::Pos2; 3]| {
        p.add(egui::Shape::convex_polygon(
            points.to_vec(),
            c,
            egui::Stroke::NONE,
        ));
    };

    match kind {
        "play" => {
            tri([
                mid + egui::vec2(-5.0, -8.0),
                mid + egui::vec2(-5.0, 8.0),
                mid + egui::vec2(8.0, 0.0),
            ]);
        }

        "pause" => {
            p.rect_filled(
                egui::Rect::from_center_size(
                    mid + egui::vec2(-4.0, 0.0),
                    egui::vec2(4.0, 16.0),
                ),
                1.0,
                c,
            );
            p.rect_filled(
                egui::Rect::from_center_size(
                    mid + egui::vec2(4.0, 0.0),
                    egui::vec2(4.0, 16.0),
                ),
                1.0,
                c,
            );
        }

        "previous" => {
            p.line_segment([
                mid + egui::vec2(-8.0, -8.0),
                mid + egui::vec2(-8.0, 8.0),
            ], stroke);

            tri([
                mid + egui::vec2(5.0, -8.0),
                mid + egui::vec2(5.0, 8.0),
                mid + egui::vec2(-5.0, 0.0),
            ]);
        }

        "next" => {
            p.line_segment([
                mid + egui::vec2(8.0, -8.0),
                mid + egui::vec2(8.0, 8.0),
            ], stroke);

            tri([
                mid + egui::vec2(-5.0, -8.0),
                mid + egui::vec2(-5.0, 8.0),
                mid + egui::vec2(5.0, 0.0),
            ]);
        }

        "shuffle" => {
            let pl = |pts: &[(f32, f32)]| { p.add(egui::Shape::line(pts.iter().map(|(x, y)| mid + egui::vec2(*x, *y)).collect(), stroke)); };
            pl(&[(-10.0, 5.0), (-5.0, 5.0), (3.0, -5.0), (7.0, -5.0)]);
            pl(&[(-10.0, -5.0), (-5.0, -5.0), (-2.2, -1.5)]);
            pl(&[(0.2, 1.5), (3.0, 5.0), (7.0, 5.0)]);
            tri([mid + egui::vec2(7.0, -8.5), mid + egui::vec2(7.0, -1.5), mid + egui::vec2(11.0, -5.0)]);
            tri([mid + egui::vec2(7.0, 1.5), mid + egui::vec2(7.0, 8.5), mid + egui::vec2(11.0, 5.0)]);
            if active { p.circle_filled(egui::pos2(mid.x, r.bottom() - 4.0), 2.0, crate::theme::accent()); }
        }

        "repeat" | "repeat_one" => {
            let pl = |pts: &[(f32, f32)]| { p.add(egui::Shape::line(pts.iter().map(|(x, y)| mid + egui::vec2(*x, *y)).collect(), stroke)); };
            pl(&[(-9.0, 1.0), (-9.0, -3.0), (-7.0, -6.0), (5.0, -6.0)]);
            pl(&[(9.0, -1.0), (9.0, 3.0), (7.0, 6.0), (-5.0, 6.0)]);
            tri([mid + egui::vec2(5.0, -9.5), mid + egui::vec2(5.0, -2.5), mid + egui::vec2(10.0, -6.0)]);
            tri([mid + egui::vec2(-5.0, 2.5), mid + egui::vec2(-5.0, 9.5), mid + egui::vec2(-10.0, 6.0)]);
            if kind == "repeat_one" {
                // A small "1" in the middle: repeat this song.
                p.line_segment([mid + egui::vec2(0.5, -3.0), mid + egui::vec2(0.5, 3.0)], egui::Stroke::new(1.6_f32, stroke.color));
                p.line_segment([mid + egui::vec2(0.5, -3.0), mid + egui::vec2(-1.5, -1.5)], egui::Stroke::new(1.6_f32, stroke.color));
            }
            if active { p.circle_filled(egui::pos2(mid.x, r.bottom() - 4.0), 2.0, crate::theme::accent()); }
        }

        "queue" => {
            for y in [-6.0, 0.0, 6.0] {
                p.line_segment([
                    mid + egui::vec2(-9.0, y),
                    mid + egui::vec2(3.0, y),
                ], stroke);
            }

            tri([
                mid + egui::vec2(5.0, -5.0),
                mid + egui::vec2(5.0, 5.0),
                mid + egui::vec2(11.0, 0.0),
            ]);
        }

        "speaker" => {
            // A speaker box with a woofer and a tweeter.
            let body = egui::Rect::from_center_size(mid, egui::vec2(13.0, 19.0));
            p.rect_stroke(body, 2.5, stroke);
            p.circle_stroke(mid + egui::vec2(0.0, 3.5), 3.4, stroke);
            p.circle_filled(mid + egui::vec2(0.0, -5.0), 1.5, c);
        }
        "devices" => {
            let monitor = egui::Rect::from_center_size(mid + egui::vec2(0.0, -2.0), egui::vec2(20.0, 13.0));
            p.rect_stroke(monitor, 2.0, stroke);
            p.line_segment([mid + egui::vec2(-5.0, 8.0), mid + egui::vec2(5.0, 8.0)], stroke);
            p.line_segment([mid + egui::vec2(0.0, 4.5), mid + egui::vec2(0.0, 8.0)], stroke);
        }

        "lyrics" => {
            for (y, x2) in [(-6.0, 9.0), (0.0, 4.0), (6.0, 9.0)] {
                p.line_segment([mid + egui::vec2(-9.0, y), mid + egui::vec2(x2, y)], stroke);
            }
        }

        "volume" => {
            // Speaker housing: proper outlined rectangular body
            let speaker = [
                mid + egui::vec2(-10.0, -4.0),
                mid + egui::vec2(-6.0, -4.0),
                mid + egui::vec2(-1.0, -8.0),
                mid + egui::vec2(-1.0, 8.0),
                mid + egui::vec2(-6.0, 4.0),
                mid + egui::vec2(-10.0, 4.0),
            ];

            p.add(egui::Shape::closed_line(
                speaker.to_vec(),
                stroke,
            ));

            // Inner sound waves
            let wave = |radius: f32| -> Vec<egui::Pos2> {
                (0..=20).map(|i| {
                    let a = -0.85_f32
                        + 1.70_f32 * (i as f32 / 20.0);

                    mid + egui::vec2(
                        a.cos() * radius,
                        a.sin() * radius,
                    )
                }).collect()
            };

            p.add(egui::Shape::line(wave(8.0), stroke));
            p.add(egui::Shape::line(wave(12.0), stroke));
        }

        _ => {}
    }

    response
}


fn format_date(secs: i64) -> String {
    if secs <= 0 { return "\u{2014}".to_string(); }
    let z = secs.div_euclid(86400) + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{d:02}/{m:02}/{y}")
}

fn format_time(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 { return "0:00".into(); }
    let total = seconds as u64;
    format!("{}:{:02}", total / 60, total % 60)
}
