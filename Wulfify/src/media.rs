// Windows media controls (SMTC): media keys, the volume flyout, the lock screen and apps such as
// PixelPerch all see what Wulfify is playing and can control it. This replaces the old global hotkeys.

use eframe::egui;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
pub enum MediaCmd { Toggle, Play, Pause, Next, Previous, Stop, SeekTo(f64), SeekBy(f64) }

pub struct Media {
    #[cfg(windows)]
    controls: Option<souvlaki::MediaControls>,
    rx: Receiver<MediaCmd>,
    shown_key: String,
    shown_state: Option<bool>,
    last_pos_sent: f64,
    last_pos_at: Instant,
}

impl Media {
    pub fn new(hwnd: isize, ctx: egui::Context) -> Self {
        let (tx, rx) = mpsc::channel::<MediaCmd>();
        #[cfg(windows)]
        let controls = {
            let mut c = None;
            if hwnd != 0 {
                let cfg = souvlaki::PlatformConfig { display_name: "Wulfify", dbus_name: "wulfify", hwnd: Some(hwnd as *mut std::ffi::c_void) };
                if let Ok(mut mc) = souvlaki::MediaControls::new(cfg) {
                    let tx = std::sync::Mutex::new(tx);
                    let attached = mc.attach(move |e: souvlaki::MediaControlEvent| {
                        use souvlaki::{MediaControlEvent as E, SeekDirection};
                        let cmd = match e {
                            E::Toggle => Some(MediaCmd::Toggle),
                            E::Play => Some(MediaCmd::Play),
                            E::Pause => Some(MediaCmd::Pause),
                            E::Next => Some(MediaCmd::Next),
                            E::Previous => Some(MediaCmd::Previous),
                            E::Stop => Some(MediaCmd::Stop),
                            E::SetPosition(p) => Some(MediaCmd::SeekTo(p.0.as_secs_f64())),
                            E::Seek(SeekDirection::Forward) => Some(MediaCmd::SeekBy(10.0)),
                            E::Seek(SeekDirection::Backward) => Some(MediaCmd::SeekBy(-10.0)),
                            E::SeekBy(SeekDirection::Forward, d) => Some(MediaCmd::SeekBy(d.as_secs_f64())),
                            E::SeekBy(SeekDirection::Backward, d) => Some(MediaCmd::SeekBy(-d.as_secs_f64())),
                            _ => None,
                        };
                        if let Some(c) = cmd {
                            if let Ok(t) = tx.lock() { let _ = t.send(c); }
                            ctx.request_repaint();
                        }
                    });
                    if attached.is_ok() { c = Some(mc); }
                }
            }
            c
        };
        #[cfg(not(windows))]
        let _ = (hwnd, ctx, tx);
        Self {
            #[cfg(windows)]
            controls,
            rx, shown_key: String::new(), shown_state: None, last_pos_sent: -10.0, last_pos_at: Instant::now(),
        }
    }

    pub fn poll(&self) -> Vec<MediaCmd> {
        let mut v = Vec::new();
        while let Ok(c) = self.rx.try_recv() { v.push(c); }
        v
    }

    // Called every frame; only talks to Windows when something actually changed.
    #[allow(unused_variables)]
    pub fn update(&mut self, track: Option<&crate::library::Track>, playing: bool, pos: f64) {
        #[cfg(windows)]
        {
            let Some(mc) = self.controls.as_mut() else { return; };
            let key = track.map(|t| t.path.to_string_lossy().to_string()).unwrap_or_default();
            if key != self.shown_key {
                self.shown_key = key;
                self.shown_state = None;
                match track {
                    Some(t) => {
                        let cover = t.cover_path.as_ref().filter(|p| p.is_file()).map(|p| format!("file://{}", p.display()));
                        let dur = if t.duration_secs > 0.0 { Some(Duration::from_secs_f64(t.duration_secs)) } else { None };
                        let mut meta = souvlaki::MediaMetadata {
                            title: Some(t.title.as_str()), artist: Some(t.artist.as_str()), album: Some(t.album.as_str()),
                            cover_url: cover.as_deref(), duration: dur,
                        };
                        // A cover Windows cannot open would make the whole update fail, so retry without it.
                        if mc.set_metadata(meta.clone()).is_err() { meta.cover_url = None; let _ = mc.set_metadata(meta); }
                    }
                    None => { let _ = mc.set_playback(souvlaki::MediaPlayback::Stopped); }
                }
            }
            if track.is_none() { return; }
            // Position: on play/pause changes, after a jump (seek) and every 5 seconds otherwise.
            let expected = self.last_pos_sent + if self.shown_state == Some(true) { self.last_pos_at.elapsed().as_secs_f64() } else { 0.0 };
            let jumped = (pos - expected).abs() > 2.0;
            if self.shown_state != Some(playing) || jumped || self.last_pos_at.elapsed() > Duration::from_secs(5) {
                let progress = Some(souvlaki::MediaPosition(Duration::from_secs_f64(pos.max(0.0))));
                let state = if playing { souvlaki::MediaPlayback::Playing { progress } } else { souvlaki::MediaPlayback::Paused { progress } };
                let _ = mc.set_playback(state);
                self.shown_state = Some(playing);
                self.last_pos_sent = pos;
                self.last_pos_at = Instant::now();
            }
        }
    }
}
