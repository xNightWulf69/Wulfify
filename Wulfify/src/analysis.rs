// Loudness and trailing-silence analysis of a track, used for volume levelling and for
// cutting silent endings. Results are cached on disk so each track is analysed only once.
use directories::ProjectDirs;
use rodio::{Decoder, Source};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs::File, io::BufReader, path::{Path, PathBuf}};

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Analysis {
    // Integrated loudness in LUFS (EBU R128).
    pub lufs: f32,
    // Highest sample value (0.0 - 1.0).
    pub peak: f32,
    // Where the audible part of the track ends, in seconds. Equal to `dur` when there is no
    // meaningful silence at the end.
    pub end: f64,
    // Length of the decoded audio in seconds.
    pub dur: f64,
}

// Samples quieter than this (about -54 dBFS) count as silence.
const SILENCE: f32 = 0.002;

impl Analysis {
    // Linear gain that brings this track to `target` LUFS without pushing its peaks into clipping.
    pub fn gain(&self, target: f32) -> f32 {
        let mut db = target - self.lufs;
        if self.peak > 0.0 {
            let max_db = -20.0 * self.peak.log10() - 0.3;
            if db > max_db {
                db = max_db;
            }
        }
        db = db.clamp(-24.0, 12.0);
        10f32.powf(db / 20.0)
    }
}

// Reads the song from disk while it is decoded, so the whole file never sits in memory.
pub fn analyze(path: &Path) -> Option<Analysis> {
    let file = File::open(path).ok()?;
    let source = Decoder::new(BufReader::new(file)).ok()?;
    let channels = source.channels().get() as usize;
    let rate = source.sample_rate().get();
    if channels == 0 || rate == 0 {
        return None;
    }
    let mut meter = ebur128::EbuR128::new(channels as u32, rate, ebur128::Mode::I | ebur128::Mode::SAMPLE_PEAK).ok()?;
    let chunk = channels * 8192;
    let mut buf: Vec<f32> = Vec::with_capacity(chunk);
    let mut n: u64 = 0;
    let mut last_loud: u64 = 0;
    for s in source {
        if s.abs() > SILENCE {
            last_loud = n;
        }
        n += 1;
        buf.push(s);
        if buf.len() >= chunk {
            meter.add_frames_f32(&buf).ok()?;
            buf.clear();
        }
    }
    let whole = buf.len() / channels * channels;
    if whole > 0 {
        meter.add_frames_f32(&buf[..whole]).ok()?;
    }
    let frames = n / channels as u64;
    let dur = frames as f64 / rate as f64;
    if dur < 1.0 {
        return None;
    }
    let lufs = meter.loudness_global().ok().map(|v| v as f32).filter(|v| v.is_finite()).unwrap_or(-70.0);
    let mut peak = 0.0_f64;
    for c in 0..channels as u32 {
        if let Ok(p) = meter.sample_peak(c) {
            peak = peak.max(p);
        }
    }
    let loud_secs = (last_loud / channels as u64) as f64 / rate as f64;
    // Keep a short tail so reverb and fade-outs are not chopped.
    let mut end = loud_secs + 0.35;
    if last_loud == 0 || end > dur || dur - end < 1.5 {
        end = dur;
    }
    Some(Analysis { lufs, peak: peak as f32, end, dur })
}

fn dir() -> Option<PathBuf> {
    ProjectDirs::from("com", "Wulfify", "Wulfify").map(|p| p.data_dir().to_path_buf())
}

pub fn load_cache() -> HashMap<String, Analysis> {
    dir()
        .and_then(|d| std::fs::read(d.join("analysis.json")).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_cache(m: &HashMap<String, Analysis>) {
    if let Some(d) = dir() {
        let _ = std::fs::create_dir_all(&d);
        if let Ok(j) = serde_json::to_vec(m) {
            let _ = std::fs::write(d.join("analysis.json"), j);
        }
    }
}
