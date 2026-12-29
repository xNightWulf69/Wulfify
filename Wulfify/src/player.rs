use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use rodio::cpal::traits::{DeviceTrait, HostTrait};
use std::{
    f32::consts::FRAC_PI_2,
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    sync::{mpsc::{self, Receiver, Sender}, Arc},
    thread,
    time::{Duration, Instant},
};

// Opens a song so that it can be moved through in both directions. The decoder has to be told how long the
// file is for that (Decoder::try_from does it). Without it, going back in an .m4a file silently left the
// decoder at the end of the song, so clicking the seek bar skipped to the next one; other formats refused.
fn open_song(path: &Path) -> Result<Decoder<BufReader<File>>, String> {
    File::open(path).map_err(|e| e.to_string()).and_then(|f| Decoder::try_from(f).map_err(|e| e.to_string()))
}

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
    player: Arc<Player>,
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

// Moves a player to `pos`. The audio device answers this, so with a device that has gone away (unplugged,
// asleep) the answer never comes: the wait has a limit instead of freezing playback for good.
fn seek_player(p: &Arc<Player>, pos: Duration) -> bool {
    let (tx, rx) = mpsc::channel();
    let p = p.clone();
    thread::spawn(move || { let _ = tx.send(p.try_seek(pos).is_ok()); });
    rx.recv_timeout(Duration::from_millis(1200)).unwrap_or(false)
}

// Starts a song at `pos` on this output.
fn start_at(stream: &MixerDeviceSink, path: &Path, pos: Duration, volume: f32, paused: bool) -> Option<Arc<Player>> {
    let mut source = open_song(path).ok()?;
    if pos > Duration::ZERO { let _ = source.try_seek(pos); }
    let p = Arc::new(Player::connect_new(stream.mixer()));
    p.set_volume(volume);
    if paused { p.pause(); }
    p.append(source);
    Some(p)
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
        let mut device_name = String::new();
        // Length of the song, where it was started from (the player counts from 0 after a restart in the
        // middle), and the place a song that stopped too early was already restarted at.
        let mut length = 0.0_f64;
        let mut base = Duration::ZERO;
        let mut restarted_at: Option<Duration> = None;
        // Last time the position moved, to notice an output device that stopped answering.
        let mut moved_at = Instant::now();
        let mut was_at = Duration::ZERO;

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

                        let AudioCommand::Play(path) = c else { continue };
                        current_path = Some(path.clone());
                        match open_song(&path) {
                            Ok(source) => {
                                let duration = source
                                    .total_duration()
                                    .unwrap_or(Duration::ZERO)
                                    .as_secs_f64();

                                let new_player = Arc::new(Player::connect_new(stream.mixer()));
                                new_player.set_volume(volume * pending_gain);
                                if start_paused { new_player.pause(); }
                                new_player.append(source);

                                main = Some(Voice { player: new_player, gain: pending_gain, target: pending_gain });
                                pending_gain = 1.0;
                                paused = std::mem::take(&mut start_paused);
                                finished_sent = false;
                                last_position = Duration::ZERO;
                                length = duration;
                                base = Duration::ZERO;
                                restarted_at = None;
                                moved_at = Instant::now();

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
                        match open_song(&path) {
                            Ok(source) => {
                                current_path = Some(path.clone());
                                let duration = source
                                    .total_duration()
                                    .unwrap_or(Duration::ZERO)
                                    .as_secs_f64();

                                let new_player = Arc::new(Player::connect_new(stream.mixer()));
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
                                length = duration;
                                base = Duration::ZERO;
                                restarted_at = None;
                                moved_at = Instant::now();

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
                        moved_at = Instant::now();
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
                        device_name = name.clone();
                        match open_sink(&name) {
                            Ok(new_stream) => {
                                // Carry the song over: reopen it on the new device at the same place.
                                let resume = main.as_ref().map(|v| (base + v.player.get_pos(), v.gain, v.target));
                                if let Some(v) = fading.take() { v.player.stop(); }
                                fade_active = false;
                                if let Some(v) = main.take() { v.player.stop(); }
                                stream = new_stream;
                                if let (Some((pos, gain, target)), Some(path)) = (resume, current_path.clone()) {
                                    if let Some(p) = start_at(&stream, &path, pos, volume * gain, paused) {
                                        base = pos;
                                        last_position = pos;
                                        moved_at = Instant::now();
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
                        // Not past the very end, so a click there still plays the last moment.
                        let position = if length > 1.0 { position.min(Duration::from_secs_f64(length - 0.3)) } else { position };
                        restarted_at = None;
                        if let Some(v) = main.as_mut() {
                            // A song that was restarted part-way, has just ended, or refuses to move is opened
                            // again at the new place.
                            let direct = base == Duration::ZERO && !v.player.empty() && seek_player(&v.player, position);
                            if !direct {
                                if let Some(p) = current_path.as_ref().and_then(|c| start_at(&stream, c, position, volume * v.gain, paused)) {
                                    v.player.stop();
                                    v.player = p;
                                    base = position;
                                }
                            }
                            last_position = position;
                            finished_sent = false;
                            moved_at = Instant::now();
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

            let mut reopen_device = false;
            if let Some(v) = main.as_mut() {
                let pos = base + v.player.get_pos();

                if pos.abs_diff(last_position) > Duration::from_millis(150) {
                    last_position = pos;

                    let _ = events.send(AudioEvent::Position(
                        pos.as_secs_f64(),
                    ));
                }

                if v.player.empty() && !finished_sent {
                    // A song that stops well before its end (a bad spot in the file, or a jump that went
                    // wrong) is opened again at that place once, instead of being taken as finished.
                    let early = length > 10.0 && last_position.as_secs_f64() < length - 5.0;
                    let tried = restarted_at.map_or(false, |r| last_position < r + Duration::from_secs(3));
                    let mut again = false;
                    if early && !tried {
                        restarted_at = Some(last_position);
                        if let Some(p) = current_path.as_ref().and_then(|c| start_at(&stream, c, last_position, volume * v.gain, paused)) {
                            v.player = p;
                            base = last_position;
                            moved_at = now;
                            again = true;
                        }
                    }
                    if !again {
                        finished_sent = true;
                        let _ = events.send(AudioEvent::Finished);
                    }
                }

                // Playing, but nothing has moved for a few seconds: the output device went away (sleep, a
                // Bluetooth or USB device switching off, SteelSeries restarting). Open it again.
                if pos != was_at || paused || v.player.empty() { was_at = pos; moved_at = now; }
                else if now.duration_since(moved_at) > Duration::from_secs(3) { reopen_device = true; }
            }
            if reopen_device {
                moved_at = now;
                if let (Ok(new_stream), Some(path)) = (open_sink(&device_name), current_path.clone()) {
                    if let Some(v) = fading.take() { v.player.stop(); }
                    fade_active = false;
                    if let Some(old) = main.take() {
                        old.player.stop();
                        stream = new_stream;
                        if let Some(p) = start_at(&stream, &path, last_position, volume * old.gain, paused) {
                            base = last_position;
                            main = Some(Voice { player: p, gain: old.gain, target: old.target });
                        }
                    }
                }
            }
        }
    });
}
