// Tray icon used when "Close to tray" is on. Left click shows Wulfify; right click opens a small menu.

use eframe::egui;
use std::sync::mpsc::{self, Receiver};

// Id of the tray menu's Quit item. Clicking it also starts a safety timer that ends the app after a
// few seconds, in case the window is slow to react while it is hidden in the tray.
#[cfg(windows)]
static QUIT_ID: std::sync::Mutex<Option<tray_icon::menu::MenuId>> = std::sync::Mutex::new(None);
#[cfg(windows)]
static SHOW_ID: std::sync::Mutex<Option<tray_icon::menu::MenuId>> = std::sync::Mutex::new(None);

// The main window, and whether it is hidden in the tray right now. Every tray click asks the main
// window for a frame at once (poke), so the app reacts without waiting for its next timer. "Show" is
// done by the app itself, so it can draw the page before the window comes back on screen.
static ROOT: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static IN_TRAY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static RESTORED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_root(hwnd: isize) { ROOT.store(hwnd, std::sync::atomic::Ordering::SeqCst); }
pub fn set_in_tray(v: bool) { IN_TRAY.store(v, std::sync::atomic::Ordering::SeqCst); }
// True once after the tray handler already brought the window back.
pub fn take_restored() -> bool { RESTORED.swap(false, std::sync::atomic::Ordering::SeqCst) }

#[cfg(windows)]
#[allow(dead_code)]
fn restore_now() {
    use std::sync::atomic::Ordering;
    let root = ROOT.load(Ordering::SeqCst);
    if root != 0 && IN_TRAY.swap(false, Ordering::SeqCst) {
        crate::winsys::restore_from_tray(root);
        RESTORED.store(true, Ordering::SeqCst);
    }
}

#[cfg(windows)]
fn poke() { crate::winsys::poke(ROOT.load(std::sync::atomic::Ordering::SeqCst)); }

#[derive(Clone, Copy, PartialEq)]
pub enum TrayCmd { Show, PlayPause, Next, Previous, ToggleIsland, Quit }

#[cfg(windows)]
pub struct Tray {
    _icon: tray_icon::TrayIcon,
    ids: [tray_icon::menu::MenuId; 6],
}

#[cfg(not(windows))]
pub struct Tray;

// Events from the tray arrive on other threads; they are forwarded here and wake the UI.
pub struct TrayEvents {
    #[cfg(windows)]
    tray_rx: Receiver<tray_icon::TrayIconEvent>,
    #[cfg(windows)]
    menu_rx: Receiver<tray_icon::menu::MenuEvent>,
    #[cfg(not(windows))]
    _rx: Receiver<()>,
}

impl TrayEvents {
    #[cfg(windows)]
    pub fn new(ctx: egui::Context) -> Self {
        let (ttx, tray_rx) = mpsc::channel();
        let (mtx, menu_rx) = mpsc::channel();
        let c1 = ctx.clone();
        let ttx = std::sync::Mutex::new(ttx);
        tray_icon::TrayIconEvent::set_event_handler(Some(move |e: tray_icon::TrayIconEvent| {
            use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
            // Hovering sends a stream of move events; only clicks matter.
            let click = match &e {
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } => true,
                TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => true,
                _ => false,
            };
            if !click { return; }
            if let Ok(t) = ttx.lock() { let _ = t.send(e); }
            c1.request_repaint();
            poke();
        }));
        let mtx = std::sync::Mutex::new(mtx);
        tray_icon::menu::MenuEvent::set_event_handler(Some(move |e: tray_icon::menu::MenuEvent| {
            let is_quit = QUIT_ID.lock().ok().map_or(false, |q| q.as_ref() == Some(&e.id));
            if is_quit {
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    crate::winsys::kill_now();
                });
            }
            if let Ok(t) = mtx.lock() { let _ = t.send(e); }
            ctx.request_repaint();
            poke();
        }));
        Self { tray_rx, menu_rx }
    }

    #[cfg(not(windows))]
    pub fn new(_ctx: egui::Context) -> Self { let (_tx, _rx) = mpsc::channel(); Self { _rx } }

    #[cfg(windows)]
    pub fn poll(&self, tray: Option<&Tray>) -> Vec<TrayCmd> {
        use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
        let mut out = Vec::new();
        while let Ok(e) = self.tray_rx.try_recv() {
            match e {
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } => out.push(TrayCmd::Show),
                TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => out.push(TrayCmd::Show),
                _ => {}
            }
        }
        while let Ok(e) = self.menu_rx.try_recv() {
            if let Some(t) = tray {
                let cmds = [TrayCmd::Show, TrayCmd::PlayPause, TrayCmd::Next, TrayCmd::Previous, TrayCmd::ToggleIsland, TrayCmd::Quit];
                if let Some(i) = t.ids.iter().position(|id| *id == e.id) { out.push(cmds[i]); }
            }
        }
        out
    }

    #[cfg(not(windows))]
    pub fn poll(&self, _tray: Option<&Tray>) -> Vec<TrayCmd> { Vec::new() }
}

impl Tray {
    #[cfg(windows)]
    pub fn create() -> Option<Self> {
        use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem};
        let img = image::load_from_memory(include_bytes!("../assets/icon.webp")).ok()?;
        let img = img.resize_exact(32, 32, image::imageops::FilterType::Triangle).to_rgba8();
        let icon = tray_icon::Icon::from_rgba(img.into_raw(), 32, 32).ok()?;
        let show = MenuItem::new("Show Wulfify", true, None);
        let play = MenuItem::new("Play / Pause", true, None);
        let next = MenuItem::new("Next", true, None);
        let prev = MenuItem::new("Previous", true, None);
        let island = MenuItem::new("Show / hide island", true, None);
        let quit = MenuItem::new("Quit", true, None);
        let menu = Menu::new();
        let sep1 = PredefinedMenuItem::separator();
        let sep2 = PredefinedMenuItem::separator();
        menu.append_items(&[&show, &sep1, &play, &next, &prev, &island, &sep2, &quit]).ok()?;
        let ids = [show.id().clone(), play.id().clone(), next.id().clone(), prev.id().clone(), island.id().clone(), quit.id().clone()];
        if let Ok(mut q) = QUIT_ID.lock() { *q = Some(quit.id().clone()); }
        if let Ok(mut q) = SHOW_ID.lock() { *q = Some(show.id().clone()); }
        let icon = tray_icon::TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip("Wulfify")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .ok()?;
        Some(Self { _icon: icon, ids })
    }

    #[cfg(not(windows))]
    pub fn create() -> Option<Self> { None }
}
