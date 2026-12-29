// Lyrics added by hand (from a .lrc or .txt file, or pasted). They win over anything found online and are
// kept in <app data>\own_lyrics, one file per song. With a Jellyfin server they are shared with the other
// Wulfify devices: the text sits in a preferences record of its own ("wulfify-ly-<md5 of the song's key>"),
// and the shared preferences list each one as "ly|<key>" = the time it was last changed (ms). The newest
// change wins; removing them is a change to an empty text.

use crate::lyrics::{parse_lrc, State};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;

const MAX: usize = 200_000;

pub struct Own { pub key: String, pub at: i64, pub text: String }

// The same song has the same key on every device.
pub fn key_of(title: &str, artist: &str) -> String {
    let k = crate::lyrics::sync_key(title, artist);
    k.strip_prefix("lo|").unwrap_or(&k).to_string()
}

pub fn doc_id(key: &str) -> String { format!("wulfify-ly-{:x}", md5::compute(key.as_bytes())) }

fn dir() -> Option<PathBuf> { directories::ProjectDirs::from("com", "Wulfify", "Wulfify").map(|p| p.data_dir().join("own_lyrics")) }
fn file(key: &str) -> Option<PathBuf> { dir().map(|d| d.join(format!("{:x}.json", md5::compute(key.as_bytes())))) }

fn read(p: PathBuf) -> Option<Own> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
    Some(Own { key: v["key"].as_str()?.to_string(), at: v["at"].as_i64()?, text: v["text"].as_str()?.to_string() })
}

// The text added for this song, if there is any.
pub fn text_for(title: &str, artist: &str) -> Option<String> {
    read(file(&key_of(title, artist))?).map(|o| o.text).filter(|t| !t.trim().is_empty())
}

pub fn state_for(title: &str, artist: &str) -> Option<State> { text_for(title, artist).map(|t| to_state(&t)) }

pub fn all() -> Vec<Own> {
    dir().and_then(|d| std::fs::read_dir(d).ok()).map(|rd| rd.flatten().filter_map(|e| read(e.path())).collect()).unwrap_or_default()
}

pub fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0) }

pub fn save(key: &str, at: i64, text: &str) -> Result<(), String> {
    let (Some(d), Some(f)) = (dir(), file(key)) else { return Err("No data folder".into()) };
    std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    std::fs::write(f, json!({ "key": key, "at": at, "text": text }).to_string()).map_err(|e| e.to_string())
}

// Tidies pasted text or a file: line ends, a byte-order mark, and a sensible limit.
pub fn tidy(s: &str) -> String {
    let t = s.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    t.trim().chars().take(MAX).collect()
}

// Text files are usually UTF-8, but Windows programs also write UTF-16.
pub fn decode(b: &[u8]) -> String {
    let wide = |le: bool| -> String {
        let u: Vec<u16> = b[2..].chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
        String::from_utf16_lossy(&u)
    };
    if b.starts_with(&[0xff, 0xfe]) { wide(true) } else if b.starts_with(&[0xfe, 0xff]) { wide(false) } else { String::from_utf8_lossy(b).to_string() }
}

// Times inside a line (<00:12.34>, word by word files) are left out: the line's own time is used.
fn no_word_times(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        let Some(j) = rest[i..].find('>') else { break };
        let inside = &rest[i + 1..i + j];
        out.push_str(&rest[..i]);
        if inside.is_empty() || !inside.chars().all(|c| c.is_ascii_digit() || c == ':' || c == '.') { out.push_str(&rest[i..=i + j]); }
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

// Lines that start with a time like [01:23.45] make synced lyrics; anything else is shown as plain text.
pub fn to_state(text: &str) -> State {
    let mut lines = parse_lrc(text);
    if lines.len() >= 2 {
        // [offset:500] in the file: every line half a second earlier.
        let off = text.lines().find_map(|l| l.trim().strip_prefix("[offset:")?.strip_suffix(']')?.trim().parse::<f64>().ok()).unwrap_or(0.0) / 1000.0;
        for l in &mut lines { l.t = (l.t - off).max(0.0); l.text = no_word_times(&l.text); }
        return State::Synced(lines);
    }
    State::Plain(text.to_string())
}

// "ly|<key>" = "<ms>" entries of the shared preferences.
pub fn index(prefs: &serde_json::Map<String, Value>) -> HashMap<String, i64> {
    prefs.iter().filter_map(|(k, v)| Some((k.strip_prefix("ly|")?.to_string(), v.as_str()?.trim().parse().ok()?))).collect()
}

// What has to go to the server and what has to come from it.
pub fn compare(server: &HashMap<String, i64>) -> (Vec<Own>, Vec<(String, i64)>) {
    let mine: HashMap<String, Own> = all().into_iter().map(|o| (o.key.clone(), o)).collect();
    let pull = server.iter().filter(|(k, at)| mine.get(*k).map_or(true, |o| o.at < **at)).map(|(k, at)| (k.clone(), *at)).collect();
    let push = mine.into_values().filter(|o| server.get(&o.key).map_or(!o.text.is_empty(), |at| o.at > *at)).collect();
    (push, pull)
}
