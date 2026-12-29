// Global hotkey that shows or hides the island, so whatever is underneath it (browser tabs, title
// bars) can be clicked. The key combination is chosen in Settings > Island.

use eframe::egui;

pub const CHOICES: [&str; 5] = ["Off", "Ctrl+Alt+H", "Ctrl+Shift+H", "Ctrl+Alt+I", "Ctrl+Shift+Space"];

#[cfg(windows)]
pub struct Hotkeys {
    mgr: Option<global_hotkey::GlobalHotKeyManager>,
    current: Option<global_hotkey::hotkey::HotKey>,
    rx: std::sync::mpsc::Receiver<u32>,
    applied: Option<usize>,
}

#[cfg(not(windows))]
pub struct Hotkeys;

#[cfg(windows)]
fn hotkey_for(choice: usize) -> Option<global_hotkey::hotkey::HotKey> {
    use global_hotkey::hotkey::{Code, HotKey, Modifiers};
    let (m, k) = match choice {
        1 => (Modifiers::CONTROL | Modifiers::ALT, Code::KeyH),
        2 => (Modifiers::CONTROL | Modifiers::SHIFT, Code::KeyH),
        3 => (Modifiers::CONTROL | Modifiers::ALT, Code::KeyI),
        4 => (Modifiers::CONTROL | Modifiers::SHIFT, Code::Space),
        _ => return None,
    };
    Some(HotKey::new(Some(m), k))
}

impl Hotkeys {
    #[cfg(windows)]
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<u32>();
        let tx = std::sync::Mutex::new(tx);
        global_hotkey::GlobalHotKeyEvent::set_event_handler(Some(move |e: global_hotkey::GlobalHotKeyEvent| {
            if e.state == global_hotkey::HotKeyState::Pressed {
                if let Ok(t) = tx.lock() { let _ = t.send(e.id); }
                ctx.request_repaint();
            }
        }));
        Self { mgr: global_hotkey::GlobalHotKeyManager::new().ok(), current: None, rx, applied: None }
    }

    #[cfg(not(windows))]
    pub fn new(_ctx: egui::Context) -> Self { Self }

    // Registers the chosen combination (only when it changed). Returns false if Windows refused it,
    // which happens when another program already uses that combination.
    #[cfg(windows)]
    pub fn apply(&mut self, choice: usize) -> bool {
        if self.applied == Some(choice) { return true; }
        self.applied = Some(choice);
        let Some(mgr) = &self.mgr else { return false };
        if let Some(old) = self.current.take() { let _ = mgr.unregister(old); }
        match hotkey_for(choice) {
            Some(hk) => {
                if mgr.register(hk).is_ok() { self.current = Some(hk); true } else { false }
            }
            None => true,
        }
    }

    #[cfg(not(windows))]
    pub fn apply(&mut self, _choice: usize) -> bool { true }

    // True once for every press since the last call.
    #[cfg(windows)]
    pub fn pressed(&self) -> bool {
        let mut hit = false;
        while let Ok(id) = self.rx.try_recv() {
            if self.current.map_or(false, |h| h.id == id) { hit = true; }
        }
        hit
    }

    #[cfg(not(windows))]
    pub fn pressed(&self) -> bool { false }
}
