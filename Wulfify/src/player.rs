use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use rodio::cpal::traits::{DeviceTrait, HostTrait};
use std::{
    f32::consts::FRAC_PI_2,
    fs::File,
    io::{BufReader, Read, Seek},
    path::PathBuf,
    sync::mpsc::{Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

trait ReadSeek: Read + Seek + Send + Sync {}
impl<T: Read + Seek + Send + Sync> ReadSeek for T {}

pub enum AudioCommand {
    Play(PathBuf),
    // Starts a preloaded track while the current one fades out (equal-power crossfade).
    Crossfade { path: PathBuf, fade: Duration, gain: f32 },
    // Loudness gain for the next track that is started.
    NextGain(f32),
    // New loudness gain for the track that is playing (changed smoothly).
    Gain(f32),
    // Whether the next Play loads the song paused (restoring the last song at start-up).
    StartPaused(bool),
    Pause,
    Resume,
    Stop,
    Volume(f32),
    Seek(Duration),
    // Plays through this Windows output device (by name); empty = the Windows default device.
    // The song that is playing moves over at the same position.
    SetDevice(String),
}

// Names of the output devices Windows offers (for the device picker), and the default one's name.
pub fn output_devices() -> (Vec<String>, String) {
    let host = rodio::cpal::default_host();
    let default = host.default_output_device().and_then(|d| d.description().ok()).map(|d| d.name().to_string()).unwrap_or_default();
    let mut names: Vec<String> = host
        .output_devices()
        .map(|it| it.filter_map(|d| d.description().ok()).map(|d| d.name().to_string()).collect())
        .unwrap_or_default();
    names.retain(|n| !n.is_empty());
    names.dedup();
    (names, default)
}

// Opens the named device (or the default when empty or not found).
fn open_sink(name: &str) -> Result<MixerDeviceSink, String> {
    if !name.is_empty() {
        let host = rodio::cpal::default_host();
        if let Ok(mut devs) = host.output_devices() {
            if let Some(d) = devs.find(|d| d.description().map(|x| x.name() == name).unwrap_or(false)) {
                if let Ok(s) = DeviceSinkBuilder::from_device(d).and_then(|b| b.open_stream()) {
                    return Ok(s);
                }
            }
        }
    }
    DeviceSinkBuilder::open_default_sink().map_err(|e| e.to_string())
}

pub enum AudioEvent {
    Ready(f64),
    Finished,
    Position(f64),
    Error(String),
}

struct Voice {
    player: Player,
    gain: f32,
    target: f32,
}

// Moves the loudness gain towards its target over a fraction of a second, so changes do not click.
fn ramp(v: &mut Voice, dt: f32) {
    let d = v.target - v.gain;
    if d.abs() < 0.0005 {
        v.gain = v.target;
    } else {
        v.gain += d * (1.0 - (-dt / 0.3).exp());
    }
}

pub fn start_audio_thread(
    rx: Receiver<AudioCommand>,
    events: Sender<AudioEvent>,
) {
    thread::spawn(move || {
        let mut stream = match DeviceSinkBuilder::open_default_sink() {
            Ok(stream) => stream,
            Err(e) => {
                let _ = events.send(AudioEvent::Error(format!(
                    "Audio output unavailable: {e}"
                )));
                return;
            }
        };

        let mut volume: f32 = 0.75;
        let mut main: Option<Voice> = None;
        let mut fading: Option<Voice> = None;
        let mut fade_active = false;
        let mut fade_t = 0.0_f32;
        let mut fade_len = 1.0_f32;
        let mut paused = false;
        let mut pending_gain = 1.0_f32;
        let mut start_paused = false;
        let mut finished_sent = false;
        let mut last_position = Duration::ZERO;
        let mut last_tick = Instant::now();
        // The file playing now, so it can be reopened on another output device.
        let mut current_path: Option<PathBuf> = None;

        loop {
            let busy = fade_active
                || main.as_ref().map_or(false, |v| (v.gain - v.target).abs() > 0.0005)
                || fading.as_ref().map_or(false, |v| (v.gain - v.target).abs() > 0.0005);
            let wait = if busy { 20 } else { 100 };

            match rx.recv_timeout(Duration::from_millis(wait)) {
                Ok(command) => match command {
                    c @ AudioCommand::Play(_) => {
                        if let Some(old) = main.take() {
                            old.player.stop();
                        }
                        if let Some(old) = fading.take() {
                            old.player.stop();
                        }
                        fade_active = false;

                        if let AudioCommand::Play(ref p) = c { current_path = Some(p.clone()); }
                        let src: Result<Box<dyn ReadSeek>, String> = match c {
                            AudioCommand::Play(path) => File::open(&path)
                                .map(|f| Box::new(BufReader::new(f)) as Box<dyn ReadSeek>)
                                .map_err(|e| e.to_string()),
                            _ => Err("bad command".to_string()),
                        };
                        match src.and_then(|r| Decoder::new(r).map_err(|e| e.to_string())) {
                            Ok(source) => {
                                let duration = source
                                    .total_duration()
                                    .unwrap_or(Duration::ZERO)
                                    .as_secs_f64();

                                let new_player = Player::connect_new(stream.mixer());
                                new_player.set_volume(volume * pending_gain);
                                if start_paused { new_player.pause(); }
                                new_player.append(source);

                                main = Some(Voice { player: new_player, gain: pending_gain, target: pending_gain });
                                pending_gain = 1.0;
                                paused = std::mem::take(&mut start_paused);
                                finished_sent = false;
                                last_position = Duration::ZERO;

                                let _ = events.send(AudioEvent::Ready(duration));
                            }
                            Err(e) => {
                                let _ = events.send(AudioEvent::Error(format!(
                                    "Could not play file: {e}"
                                )));
                            }
                        }
                    }

                    AudioCommand::Crossfade { path, fade, gain } => {
                        current_path = Some(path.clone());
                        match File::open(&path).map_err(|e| e.to_string()).and_then(|f| Decoder::new(BufReader::new(f)).map_err(|e| e.to_string())) {
                            Ok(source) => {
                                let duration = source
                                    .total_duration()
                                    .unwrap_or(Duration::ZERO)
                                    .as_secs_f64();

                                let new_player = Player::connect_new(stream.mixer());
                                new_player.set_volume(0.0);
                                new_player.append(source);

                                // A fade that is still running is cut short.
                                if let Some(old) = fading.take() {
                                    old.player.stop();
                                }
                                fading = main.take();
                                main = Some(Voice { player: new_player, gain, target: gain });
                                fade_len = fade.as_secs_f32().max(0.02);
                                fade_t = 0.0;
                                fade_active = fading.is_some();
                                pending_gain = 1.0;
                                start_paused = false;
                                paused = false;
                                finished_sent = false;
                                last_position = Duration::ZERO;

                                let _ = events.send(AudioEvent::Ready(duration));
                            }
                            Err(e) => {
                                let _ = events.send(AudioEvent::Error(format!(
                                    "Could not play file: {e}"
                                )));
                            }
                        }
                    }

                    AudioCommand::NextGain(g) => {
                        pending_gain = g.clamp(0.0, 4.0);
                    }

                    AudioCommand::Gain(g) => {
                        if let Some(v) = main.as_mut() {
                            v.target = g.clamp(0.0, 4.0);
                        }
                    }

                    AudioCommand::StartPaused(p) => {
                        start_paused = p;
                    }

                    AudioCommand::Pause => {
                        paused = true;
                        if let Some(v) = &main {
                            v.player.pause();
                        }
                        if let Some(v) = &fading {
                            v.player.pause();
                        }
                    }

                    AudioCommand::Resume => {
                        paused = false;
                        if let Some(v) = &main {
                            v.player.play();
                        }
                        if let Some(v) = &fading {
                            v.player.play();
                        }
                    }

                    AudioCommand::Stop => {
                        if let Some(v) = main.take() {
                            v.player.stop();
                        }
                        if let Some(v) = fading.take() {
                            v.player.stop();
                        }
                        fade_active = false;
                        paused = false;
                        finished_sent = false;
                        last_position = Duration::ZERO;
                    }

                    AudioCommand::Volume(v) => {
                        volume = v.clamp(0.0, 1.0);
                    }

                    AudioCommand::SetDevice(name) => {
                        match open_sink(&name) {
                            Ok(new_stream) => {
                                // Carry the song over: reopen it on the new device at the same place.
                                let resume = main.as_ref().map(|v| (v.player.get_pos(), v.gain, v.target));
                                if let Some(v) = fading.take() { v.player.stop(); }
                                fade_active = false;
                                if let Some(v) = main.take() { v.player.stop(); }
                                stream = new_stream;
                                if let (Some((pos, gain, target)), Some(path)) = (resume, current_path.clone()) {
                                    if let Ok(source) = File::open(&path).map_err(|e| e.to_string()).and_then(|f| Decoder::new(BufReader::new(f)).map_err(|e| e.to_string())) {
                                        let p = Player::connect_new(stream.mixer());
                                        p.set_volume(volume * gain);
                                        if paused { p.pause(); }
                                        p.append(source);
                                        let _ = p.try_seek(pos);
                                        last_position = pos;
                                        main = Some(Voice { player: p, gain, target });
                                    }
                                }
                            }
                            Err(e) => {
                                let _ = events.send(AudioEvent::Error(format!("Could not use that output device: {e}")));
                            }
                        }
                    }

                    AudioCommand::Seek(position) => {
                        if let Some(v) = &main {
                            if v.player.try_seek(position).is_ok() {
                                last_position = position;
                            }
                        }
                        // Seeking ends a crossfade that is still running.
                        if fade_active {
                            fade_active = false;
                            if let Some(v) = fading.take() {
                                v.player.stop();
                            }
                        }
                    }
                },

                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    break;
                }

                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            }

            // Time step for gain ramps and crossfades.
            let now = Instant::now();
            let dt = now.duration_since(last_tick).as_secs_f32().min(0.2);
            last_tick = now;

            if let Some(v) = main.as_mut() {
                ramp(v, dt);
            }
            if let Some(v) = fading.as_mut() {
                ramp(v, dt);
            }
            if fade_active && !paused {
                fade_t += dt;
            }
            let x = if fade_active { (fade_t / fade_len).clamp(0.0, 1.0) } else { 1.0 };
            let in_curve = if fade_active { (x * FRAC_PI_2).sin() } else { 1.0 };
            let out_curve = (x * FRAC_PI_2).cos();

            if let Some(v) = &main {
                v.player.set_volume(volume * v.gain * in_curve);
            }
            if let Some(v) = &fading {
                v.player.set_volume(volume * v.gain * out_curve);
            }
            if fade_active && x >= 1.0 {
                fade_active = false;
                if let Some(v) = fading.take() {
                    v.player.stop();
                }
            }

            if let Some(v) = &main {
                let p = &v.player;
                let pos = p.get_pos();

                if pos.abs_diff(last_position) > Duration::from_millis(150) {
                    last_position = pos;

                    let _ = events.send(AudioEvent::Position(
                        pos.as_secs_f64(),
                    ));
                }

                if p.empty() && !finished_sent {
                    finished_sent = true;
                    let _ = events.send(AudioEvent::Finished);
                }
            }
        }
    });
}
