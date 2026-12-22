// Listening history for the Wrapped / stats page.
//
// Every song you listen to for at least 30 seconds (or half of it, for very short songs) is added to
// plays.log in Wulfify's data folder, one line per play:
//   start time (unix seconds) <TAB> seconds listened <TAB> song key <TAB> title <TAB> artist <TAB> album
// Title, artist and album are kept in the line so a song still counts after it leaves the library.
// Skips (under 30 seconds) are not counted. Time spent paused is not counted.
//
// Your Wrapped counts the phone too: each device puts its own plays on the Jellyfin server (one record per
// device per year, "wulfify-plays-<device>-<year>") and reads the other devices' records into
// plays_shared/<device>-<year>.log. Songs are matched across devices by their server item id ("i:<id>"),
// or by title and artist for local files ("t:<title>|<artist>").

use chrono::{Datelike, Local, TimeZone, Timelike};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::PathBuf;

fn log_file() -> Option<PathBuf> {
    directories::ProjectDirs::from("com", "Wulfify", "Wulfify").map(|p| p.data_dir().join("plays.log"))
}

fn clean(s: &str) -> String {
    s.chars().map(|c| if c == '\t' || c == '\n' || c == '\r' { ' ' } else { c }).collect()
}

// The song being listened to right now.
pub struct Listen {
    pub key: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
    pub start: i64,
    pub secs: f64,
    pub last_pos: f64,
}

impl Listen {
    pub fn new(t: &crate::library::Track) -> Self {
        Listen {
            key: t.path.to_string_lossy().to_string(),
            title: t.title.clone(),
            artist: t.artist.clone(),
            album: t.album.clone(),
            duration: t.duration_secs,
            start: crate::library::now_secs(),
            secs: 0.0,
            last_pos: 0.0,
        }
    }
}

// Writes the play to the log when it was long enough to count. Returns true when it was written.
pub fn finish(l: Listen) -> bool {
    let enough = l.secs >= 30.0 || (l.duration > 0.0 && l.secs >= 10.0 && l.secs >= l.duration * 0.5);
    if !enough { return false; }
    let Some(f) = log_file() else { return false };
    if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
    let line = format!("{}\t{:.0}\t{}\t{}\t{}\t{}\n", l.start, l.secs, clean(&l.key), clean(&l.title), clean(&l.artist), clean(&l.album));
    match std::fs::OpenOptions::new().create(true).append(true).open(&f) {
        Ok(mut file) => file.write_all(line.as_bytes()).is_ok(),
        Err(_) => false,
    }
}

#[derive(Clone)]
pub struct Play {
    pub start: i64,
    pub secs: f64,
    pub key: String,
    pub title: String,
    pub artist: String,
    pub album: String,
}

pub fn load() -> Vec<Play> {
    let Some(f) = log_file() else { return Vec::new() };
    let Ok(text) = std::fs::read_to_string(f) else { return Vec::new() };
    text.lines().filter_map(|l| {
        let mut it = l.split('\t');
        let start = it.next()?.parse().ok()?;
        let secs = it.next()?.parse().ok()?;
        let key = it.next()?.to_string();
        Some(Play { start, secs, key, title: it.next().unwrap_or("").to_string(), artist: it.next().unwrap_or("").to_string(), album: it.next().unwrap_or("").to_string() })
    }).collect()
}

// The last plays, newest first, one per song.
pub fn recent(plays: &[Play], n: usize) -> Vec<Play> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in plays.iter().rev() {
        if seen.insert(p.key.clone()) { out.push(p.clone()); if out.len() >= n { break; } }
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
pub enum Period { Year(i32), Month(i32, u32), AllTime }

impl Period {
    pub fn label(&self) -> String {
        const M: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
        match self {
            Period::Year(y) => format!("{y}"),
            Period::Month(y, m) => format!("{} {y}", M[(*m as usize).clamp(1, 12) - 1]),
            Period::AllTime => "All time".into(),
        }
    }
    fn contains(&self, t: &chrono::DateTime<Local>) -> bool {
        match self {
            Period::Year(y) => t.year() == *y,
            Period::Month(y, m) => t.year() == *y && t.month() == *m,
            Period::AllTime => true,
        }
    }
}

#[derive(Clone)]
pub struct Ranked {
    pub key: String,
    pub title: String,
    pub sub: String,
    pub plays: u32,
    pub minutes: f64,
}

pub struct Report {
    pub period: Period,
    pub plays: u32,
    pub minutes: f64,
    pub songs: usize,
    pub artists_count: usize,
    pub top_songs: Vec<Ranked>,
    pub top_artists: Vec<Ranked>,
    pub top_albums: Vec<Ranked>,
    // Minutes per month (12, for a year), per day (for a month) or per year (for all time), with labels.
    pub timeline: Vec<(String, f64)>,
    pub by_hour: [f64; 24],
    pub best_day: Option<(String, f64)>,
    pub days_listened: usize,
    pub new_artists: Vec<String>,
    pub first_song: Option<(String, String)>,
}

// Separate artists of a song, the same way the Artists page splits them (names listed under Settings >
// Library as not to be split are kept whole).
pub fn split_artists(s: &str, no_split: &[String]) -> Vec<String> {
    let v = crate::split_artists(s, no_split);
    if v.is_empty() && !s.trim().is_empty() { vec![s.trim().to_string()] } else { v }
}

pub fn years(plays: &[Play]) -> Vec<i32> {
    let mut ys: Vec<i32> = plays.iter().filter_map(|p| Local.timestamp_opt(p.start, 0).single()).map(|t| t.year()).collect();
    ys.sort_unstable();
    ys.dedup();
    ys.reverse();
    ys
}

pub fn report(plays: &[Play], period: Period, no_split: &[String]) -> Report {
    const MS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut songs: HashMap<String, Ranked> = HashMap::new();
    let mut artists: HashMap<String, Ranked> = HashMap::new();
    let mut albums: HashMap<String, Ranked> = HashMap::new();
    let mut by_hour = [0.0f64; 24];
    let mut days: HashMap<(i32, u32, u32), f64> = HashMap::new();
    let mut timeline: Vec<(String, f64)> = match period {
        Period::Year(_) => MS.iter().map(|m| (m.to_string(), 0.0)).collect(),
        Period::Month(y, m) => {
            let n = days_in_month(y, m);
            (1..=n).map(|d| (d.to_string(), 0.0)).collect()
        }
        Period::AllTime => Vec::new(),
    };
    let mut year_min: HashMap<i32, f64> = HashMap::new();
    let mut first_seen: HashMap<String, i64> = HashMap::new();
    for p in plays {
        for a in split_artists(&p.artist, no_split) {
            let k = a.to_lowercase();
            let e = first_seen.entry(k).or_insert(p.start);
            if p.start < *e { *e = p.start; }
        }
    }
    let (mut total_plays, mut total_min) = (0u32, 0.0f64);
    let mut first_song: Option<(i64, String, String)> = None;
    let mut in_period_artists: HashSet<String> = HashSet::new();
    let mut period_range: (i64, i64) = (i64::MAX, i64::MIN);
    for p in plays {
        let Some(t) = Local.timestamp_opt(p.start, 0).single() else { continue };
        if !period.contains(&t) { continue; }
        period_range.0 = period_range.0.min(p.start);
        period_range.1 = period_range.1.max(p.start);
        let min = p.secs / 60.0;
        total_plays += 1;
        total_min += min;
        if first_song.as_ref().map_or(true, |f| p.start < f.0) { first_song = Some((p.start, p.title.clone(), p.artist.clone())); }
        let s = songs.entry(p.key.clone()).or_insert_with(|| Ranked { key: p.key.clone(), title: p.title.clone(), sub: p.artist.clone(), plays: 0, minutes: 0.0 });
        s.plays += 1;
        s.minutes += min;
        for a in split_artists(&p.artist, no_split) {
            let k = a.to_lowercase();
            in_period_artists.insert(k.clone());
            let e = artists.entry(k.clone()).or_insert_with(|| Ranked { key: k, title: a.clone(), sub: String::new(), plays: 0, minutes: 0.0 });
            e.plays += 1;
            e.minutes += min;
        }
        if !p.album.is_empty() {
            let first_artist = split_artists(&p.artist, no_split).into_iter().next().unwrap_or_default();
            let k = format!("{}|{}", p.album.to_lowercase(), first_artist.to_lowercase());
            let e = albums.entry(k.clone()).or_insert_with(|| Ranked { key: k, title: p.album.clone(), sub: first_artist, plays: 0, minutes: 0.0 });
            e.plays += 1;
            e.minutes += min;
        }
        by_hour[t.hour() as usize] += min;
        *days.entry((t.year(), t.month(), t.day())).or_insert(0.0) += min;
        match period {
            Period::Year(_) => timeline[t.month0() as usize].1 += min,
            Period::Month(_, _) => { if let Some(d) = timeline.get_mut(t.day0() as usize) { d.1 += min; } }
            Period::AllTime => *year_min.entry(t.year()).or_insert(0.0) += min,
        }
    }
    if period == Period::AllTime {
        let mut ys: Vec<_> = year_min.into_iter().collect();
        ys.sort_by_key(|y| y.0);
        timeline = ys.into_iter().map(|(y, m)| (y.to_string(), m)).collect();
    }
    let rank = |m: HashMap<String, Ranked>| -> Vec<Ranked> {
        let mut v: Vec<Ranked> = m.into_values().collect();
        v.sort_by(|a, b| b.plays.cmp(&a.plays).then(b.minutes.partial_cmp(&a.minutes).unwrap_or(std::cmp::Ordering::Equal)).then(a.title.cmp(&b.title)));
        v
    };
    let n_songs = songs.len();
    let mut top_songs = rank(songs);
    top_songs.truncate(50);
    let n_artists = artists.len();
    let mut top_artists = rank(artists);
    top_artists.truncate(50);
    let mut top_albums = rank(albums);
    top_albums.truncate(50);
    let best_day = days.iter().max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|((y, m, d), min)| (format!("{d} {} {y}", MS[(*m as usize).clamp(1, 12) - 1]), *min));
    // Artists whose very first play is inside this period (not for all time, where every artist is new).
    let mut new_artists: Vec<(i64, String)> = if period == Period::AllTime { Vec::new() } else {
        in_period_artists.iter().filter_map(|k| {
            let f = *first_seen.get(k)?;
            if f >= period_range.0 && f <= period_range.1 { top_artists.iter().find(|a| &a.key == k).map(|a| (f, a.title.clone())) } else { None }
        }).collect()
    };
    new_artists.sort();
    Report {
        period,
        plays: total_plays,
        minutes: total_min,
        songs: n_songs,
        artists_count: n_artists,
        top_songs,
        top_artists,
        top_albums,
        timeline,
        by_hour,
        best_day,
        days_listened: days.len(),
        new_artists: new_artists.into_iter().map(|a| a.1).collect(),
        first_song: first_song.map(|f| (f.1, f.2)),
    }
}

fn days_in_month(y: i32, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    let a = chrono::NaiveDate::from_ymd_opt(y, m, 1);
    let b = chrono::NaiveDate::from_ymd_opt(ny, nm, 1);
    match (a, b) { (Some(a), Some(b)) => (b - a).num_days() as u32, _ => 31 }
}

pub fn now_period_year() -> Period { Period::Year(Local::now().year()) }
pub fn now_period_month() -> Period { let n = Local::now(); Period::Month(n.year(), n.month()) }

// ---- sharing plays between devices (see the top of this file) ----

fn shared_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("com", "Wulfify", "Wulfify").map(|p| p.data_dir().join("plays_shared"))
}

// The name a song has on every device: its server item id, or its title and artist.
pub fn canon(key: &str, title: &str, artist: &str) -> String {
    if let Some(rest) = key.strip_prefix("remote://") {
        if let Some(id) = rest.rsplit('/').next().filter(|x| !x.is_empty()) { return format!("i:{id}"); }
    }
    format!("t:{}|{}", title.trim().to_lowercase(), artist.trim().to_lowercase())
}

fn year_of(start: i64) -> i32 {
    Local.timestamp_opt(start, 0).single().map(|d| d.year()).unwrap_or(1970)
}

// This device's plays per year: how many, and the lines to share (with every song named by canon()).
pub fn own_years(plays: &[Play]) -> std::collections::BTreeMap<i32, (usize, String)> {
    let mut out: std::collections::BTreeMap<i32, (usize, String)> = std::collections::BTreeMap::new();
    for p in plays {
        let e = out.entry(year_of(p.start)).or_insert((0, String::new()));
        e.0 += 1;
        e.1.push_str(&format!("{}\t{:.0}\t{}\t{}\t{}\t{}\n", p.start, p.secs, clean(&canon(&p.key, &p.title, &p.artist)), clean(&p.title), clean(&p.artist), clean(&p.album)));
    }
    out
}

// "label|2025:812,2026:1440": a device's name and how many plays it shared for each year.
pub fn index_string(label: &str, years: &std::collections::BTreeMap<i32, (usize, String)>) -> String {
    let y: Vec<String> = years.iter().map(|(y, (n, _))| format!("{y}:{n}")).collect();
    format!("{}|{}", label.replace('|', " "), y.join(","))
}

pub fn parse_index(v: &str) -> Vec<(i32, usize)> {
    v.split_once('|').map(|(_, y)| y).unwrap_or("").split(',')
        .filter_map(|p| { let (a, b) = p.split_once(':')?; Some((a.trim().parse().ok()?, b.trim().parse().ok()?)) })
        .collect()
}

fn shared_file(dev: &str, year: i32) -> Option<PathBuf> {
    let dev: String = dev.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    shared_dir().map(|d| d.join(format!("{dev}-{year}.log")))
}

// How many plays the copy kept here of another device's year has (to know when it changed).
pub fn shared_count(dev: &str, year: i32) -> usize {
    shared_file(dev, year).and_then(|f| std::fs::read_to_string(f).ok()).map_or(0, |t| t.lines().filter(|l| !l.trim().is_empty()).count())
}

pub fn save_shared(dev: &str, year: i32, body: &str) {
    if let Some(f) = shared_file(dev, year) {
        if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
        let _ = std::fs::write(f, body);
    }
}

// The other devices' plays, with each song given this PC's own key where the library has it (so covers
// and playing from Wrapped work), otherwise its shared name.
pub fn load_shared(by_item: &HashMap<String, String>, by_name: &HashMap<String, String>) -> Vec<Play> {
    let Some(dir) = shared_dir() else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
        for l in text.lines() {
            let mut it = l.split('\t');
            let (Some(st), Some(se), Some(k)) = (it.next(), it.next(), it.next()) else { continue };
            let (Ok(start), Ok(secs)) = (st.parse::<i64>(), se.parse::<f64>()) else { continue };
            let title = it.next().unwrap_or("").to_string();
            let artist = it.next().unwrap_or("").to_string();
            let album = it.next().unwrap_or("").to_string();
            let key = if let Some(id) = k.strip_prefix("i:") { by_item.get(id).cloned() } else { by_name.get(k).cloned() }
                .unwrap_or_else(|| k.to_string());
            out.push(Play { start, secs, key, title, artist, album });
        }
    }
    out
}
