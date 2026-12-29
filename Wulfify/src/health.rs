// Library health: finds duplicate songs, songs with missing details and songs that will not play.
// The check runs on a copy of the song list in the background; nothing is changed until you choose to.

use crate::library::Track;
use std::collections::HashMap;
use std::path::PathBuf;

pub struct DupGroup {
    pub title: String,
    pub artist: String,
    pub items: Vec<PathBuf>,
    // The copy Wulfify suggests keeping (most complete details).
    pub keep: PathBuf,
}

pub struct Missing {
    pub path: PathBuf,
    pub what: Vec<&'static str>,
}

pub struct Scan {
    pub dups: Vec<DupGroup>,
    pub missing: Vec<Missing>,
    pub broken: Vec<PathBuf>,
    pub songs: usize,
}

impl Scan {
    pub fn issues(&self) -> usize { self.dups.len() + self.missing.len() + self.broken.len() }
}

// Letters and digits only, lower case: "Don't Stop (Live)" and "dont stop live" match.
fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

fn first_artist(s: &str) -> String {
    s.split(|c| c == ',' || c == '&' || c == ';' || c == '/').next().unwrap_or("").trim().to_string()
}

// How complete a copy is; the highest one is suggested to keep.
fn score(t: &Track) -> i32 {
    let mut s = 0;
    if t.cover_path.is_some() { s += 3; }
    if !t.album.trim().is_empty() { s += 2; }
    if !t.year.trim().is_empty() || !t.release.trim().is_empty() { s += 1; }
    if !t.album_artist.trim().is_empty() { s += 1; }
    if t.duration_secs > 1.0 { s += 1; }
    s
}

pub fn scan(tracks: &[Track]) -> Scan {
    // Duplicates: same title and first artist (ignoring case, spaces and punctuation) and lengths
    // within 3 seconds of each other. Different versions (live, remix) usually differ in title or length.
    let mut groups: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (i, t) in tracks.iter().enumerate() {
        let k = (norm(&t.title), norm(&first_artist(&t.artist)));
        if k.0.is_empty() { continue; }
        groups.entry(k).or_default().push(i);
    }
    let mut dups = Vec::new();
    for (_, mut idx) in groups {
        if idx.len() < 2 { continue; }
        idx.sort_by(|a, b| tracks[*a].duration_secs.partial_cmp(&tracks[*b].duration_secs).unwrap_or(std::cmp::Ordering::Equal));
        // Split into runs of similar length.
        let mut run: Vec<usize> = vec![idx[0]];
        let mut runs: Vec<Vec<usize>> = Vec::new();
        for w in idx.windows(2) {
            let (a, b) = (&tracks[w[0]], &tracks[w[1]]);
            let close = a.duration_secs <= 0.0 || b.duration_secs <= 0.0 || (b.duration_secs - a.duration_secs).abs() <= 3.0;
            if close { run.push(w[1]); } else { runs.push(std::mem::take(&mut run)); run.push(w[1]); }
        }
        runs.push(run);
        for r in runs.into_iter().filter(|r| r.len() >= 2) {
            let best = *r.iter().max_by_key(|i| score(&tracks[**i])).unwrap_or(&r[0]);
            dups.push(DupGroup {
                title: tracks[r[0]].title.clone(),
                artist: tracks[r[0]].artist.clone(),
                items: r.iter().map(|i| tracks[*i].path.clone()).collect(),
                keep: tracks[best].path.clone(),
            });
        }
    }
    dups.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));

    let mut missing = Vec::new();
    let mut broken = Vec::new();
    // Songs that were just added on the server, which may still be reading them: judged at a later check.
    // (Not when most of the library is new, right after adding a server.)
    let now = crate::library::now_secs();
    let new = |t: &Track| crate::server::is_remote(&t.path) && now - t.added < 30 * 60;
    let wait = tracks.iter().filter(|t| new(t)).count() * 2 < tracks.len();
    for t in tracks {
        if wait && new(t) { continue; }
        if t.duration_secs <= 0.5 { broken.push(t.path.clone()); continue; }
        let mut what = Vec::new();
        if t.title.trim().is_empty() { what.push("title"); }
        let a = t.artist.trim().to_lowercase();
        if a.is_empty() || a == "unknown artist" || a == "unknown" { what.push("artist"); }
        if t.album.trim().is_empty() { what.push("album"); }
        if t.year.trim().is_empty() && t.release.trim().is_empty() { what.push("year"); }
        if t.cover_path.is_none() { what.push("cover"); }
        if !what.is_empty() { missing.push(Missing { path: t.path.clone(), what }); }
    }
    Scan { dups, missing, broken, songs: tracks.len() }
}
