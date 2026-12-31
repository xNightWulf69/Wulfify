// The public addresses of covers for the Discord status, shared between your Wulfify devices, so a cover one of
// them uploaded is never uploaded again by another. The phone app has the same rules (CoverShare.kt): keep the
// two alike.
//
// The devices store pictures differently, so a cover is recognised by its album's name and what it looks like:
// the average colour of 4 x 4 fields. One line per cover: "<name> <look> <address>".
//
// Every device keeps its own list and a copy of the others' (shared_covers.json in the data folder), so all of it
// works without the server. On Jellyfin a device writes only its own list ("wulfify-cov-<device>") and names it
// in the shared preferences as "cv|<device>" = "<how many>-<check>". So nothing can be overwritten by another.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

const HOST: &str = "https://i.ibb.co/";
const MAX: usize = 5000;

#[derive(Clone)]
pub struct Print { name: String, look: String }

#[derive(Default)]
pub struct Lists {
    own: Vec<String>,
    // Device -> what the server called its list, and the list.
    others: HashMap<String, (String, Vec<String>)>,
}

// The name counts without spaces, signs and capitals. Without an album the song does.
fn name_key(album: &str, title: &str) -> String {
    let (kind, s) = if album.trim().is_empty() { ("t", title) } else { ("a", album) };
    let low = s.trim().to_lowercase();
    let plain: String = low.chars().filter(|c| c.is_alphanumeric()).collect();
    let k = format!("{kind}:{}", if plain.is_empty() { &low } else { &plain });
    format!("{:x}", md5::compute(k.as_bytes()))[..12].to_string()
}

// `rgb`: three bytes for every point, row by row.
pub fn print_of(album: &str, title: &str, w: usize, h: usize, rgb: &[u8]) -> Option<Print> {
    if w < 4 || h < 4 || rgb.len() < w * h * 3 { return None; }
    let mut look = String::with_capacity(48);
    for cy in 0..4 {
        for cx in 0..4 {
            let mut sum = [0u64; 3];
            let mut n = 0u64;
            for y in cy * h / 4..(cy + 1) * h / 4 {
                for x in cx * w / 4..(cx + 1) * w / 4 {
                    let i = (y * w + x) * 3;
                    for c in 0..3 { sum[c] += rgb[i + c] as u64; }
                    n += 1;
                }
            }
            for s in sum { look.push(char::from_digit((s / n / 16) as u32, 16).unwrap_or('0')); }
        }
    }
    Some(Print { name: name_key(album, title), look })
}

// The same picture, saved or shrunk another way: every value at most one step off.
fn same_look(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.chars().zip(b.chars()).all(|(x, y)| match (x.to_digit(16), y.to_digit(16)) { (Some(x), Some(y)) => x.abs_diff(y) <= 1, _ => false })
}

fn parts(line: &str) -> Option<(&str, &str, &str)> {
    let mut p = line.split(' ');
    let r = (p.next()?, p.next()?, p.next()?);
    let ok = r.0.len() == 12 && r.1.len() == 48 && !r.2.is_empty() && r.2.len() < 200 && r.2.chars().all(|c| c.is_ascii_alphanumeric() || "/._-%".contains(c));
    if ok && p.next().is_none() { Some(r) } else { None }
}

// Only lines that make sense: they come from the server.
fn lines(text: &str) -> Vec<String> { text.lines().filter(|l| parts(l).is_some()).map(|l| l.to_string()).collect() }

fn cut(v: &mut Vec<String>) { if v.len() > MAX { v.drain(..v.len() - MAX); } }

impl Lists {
    pub fn from_json(t: &str) -> Lists {
        let v: Value = serde_json::from_str(t).unwrap_or(Value::Null);
        let others = v["others"].as_object().map(|m| {
            m.iter().map(|(k, o)| (k.clone(), (o["v"].as_str().unwrap_or("").to_string(), lines(o["t"].as_str().unwrap_or(""))))).collect()
        }).unwrap_or_default();
        Lists { own: lines(v["own"].as_str().unwrap_or("")), others }
    }

    pub fn to_json(&self) -> String {
        let others: serde_json::Map<String, Value> = self.others.iter().map(|(k, (v, l))| (k.clone(), json!({ "v": v, "t": l.join("\n") }))).collect();
        json!({ "own": self.own_text(), "others": others }).to_string()
    }

    pub fn own_text(&self) -> String { self.own.join("\n") }

    pub fn index(&self) -> String { format!("{}-{}", self.own.len(), &format!("{:x}", md5::compute(self.own_text().as_bytes()))[..8]) }

    fn all(&self) -> impl Iterator<Item = &String> { self.own.iter().chain(self.others.values().flat_map(|o| o.1.iter())) }

    pub fn find(&self, p: &Print) -> Option<String> {
        self.all().filter_map(|l| parts(l)).find(|(n, look, _)| *n == p.name && same_look(look, &p.look)).map(|(_, _, u)| format!("{HOST}{u}"))
    }

    pub fn has(&self, url: &str) -> bool {
        let Some(u) = url.strip_prefix(HOST) else { return true };
        self.all().any(|l| l.ends_with(u) && parts(l).map_or(false, |p| p.2 == u))
    }

    // Returns false when it can't be shared, or already is.
    pub fn add(&mut self, p: &Print, url: &str) -> bool {
        let line = format!("{} {} {}", p.name, p.look, url.strip_prefix(HOST).unwrap_or(""));
        if parts(&line).is_none() || self.find(p).is_some() { return false; }
        self.own.push(line);
        cut(&mut self.own);
        true
    }

    // This device's list as the server has it: kept too, in case the data folder was emptied.
    pub fn merge_own(&mut self, text: &str) {
        let here: std::collections::HashSet<&String> = self.own.iter().collect();
        let mut all: Vec<String> = lines(text).into_iter().filter(|l| !here.contains(l)).collect();
        all.append(&mut self.own);
        cut(&mut all);
        self.own = all;
    }

    // Must this device's list be sent, and which lists have to be fetched?
    pub fn compare(&self, server: &HashMap<String, String>, me: &str) -> (bool, Vec<(String, String)>) {
        let send = match server.get(me) { Some(v) => *v != self.index(), None => !self.own.is_empty() };
        let get = server.iter().filter(|(d, v)| *d != me && self.others.get(*d).map_or(true, |o| o.0 != **v)).map(|(d, v)| (d.clone(), v.clone())).collect();
        (send, get)
    }

    pub fn set_other(&mut self, dev: &str, v: &str, text: &str) {
        let mut l = lines(text);
        cut(&mut l);
        self.others.insert(dev.to_string(), (v.to_string(), l));
    }
}

pub fn doc_id(dev: &str) -> String {
    let dev: String = dev.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    format!("wulfify-cov-{dev}")
}

// "cv|<device>" entries of the shared preferences.
pub fn listed(prefs: &serde_json::Map<String, Value>) -> HashMap<String, String> {
    prefs.iter().filter_map(|(k, v)| Some((k.strip_prefix("cv|")?.to_string(), v.as_str()?.to_string()))).collect()
}

static LISTS: Mutex<Option<Lists>> = Mutex::new(None);
// Something was added here that has not been sent. On its own, so asking never waits for the lists.
static FRESH: AtomicBool = AtomicBool::new(false);

fn file() -> Option<std::path::PathBuf> {
    directories::ProjectDirs::from("com", "Wulfify", "Wulfify").map(|p| p.data_dir().join("shared_covers.json"))
}

fn open() -> MutexGuard<'static, Option<Lists>> {
    let mut g = LISTS.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() { *g = Some(file().and_then(|f| std::fs::read_to_string(f).ok()).map(|t| Lists::from_json(&t)).unwrap_or_default()); }
    g
}

// Looks at or changes the lists; `f` returns true when they have to be saved.
fn with<R>(f: impl FnOnce(&mut Lists) -> (R, bool)) -> R {
    let mut g = open();
    let l = g.get_or_insert_with(Lists::default);
    let (r, save) = f(l);
    if save {
        if let Some(p) = file() {
            if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); }
            let tmp = p.with_extension("tmp");
            if std::fs::write(&tmp, l.to_json()).is_ok() { let _ = std::fs::rename(&tmp, &p); }
        }
    }
    r
}

pub fn find(p: &Print) -> Option<String> { with(|l| (l.find(p), false)) }
pub fn has(url: &str) -> bool { with(|l| (l.has(url), false)) }
pub fn add(p: &Print, url: &str) {
    if with(|l| { let new = l.add(p, url); (new, new) }) { FRESH.store(true, Ordering::Relaxed); }
}
// Was something added since the last time? Asked before sending.
pub fn take_fresh() -> bool { FRESH.swap(false, Ordering::Relaxed) }
pub fn compare(server: &HashMap<String, String>, me: &str) -> (bool, Vec<(String, String)>) { with(|l| (l.compare(server, me), false)) }
pub fn set_other(dev: &str, v: &str, text: &str) { with(|l| (l.set_other(dev, v, text), true)) }
// Adds what the server has for this device; returns the whole list and its name.
pub fn own_with(text: &str) -> (String, String) { with(|l| { l.merge_own(text); ((l.own_text(), l.index()), true) }) }
