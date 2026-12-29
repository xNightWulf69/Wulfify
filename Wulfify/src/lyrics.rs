// Lyrics lookup. Several free services (none of them need an API key) are asked at the same time and
// the best result wins:
//   1. word by word ("karaoke") lyrics from NetEase or Kugou
//   2. line by line synced lyrics from LRCLIB (or NetEase)
//   3. plain lyrics from LRCLIB or lyrics.ovh
// Every service is optional: if one is down or has nothing, the next one is used.
use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use base64::Engine as _;
use directories::ProjectDirs;
use serde_json::{json, Value};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    io::Read,
    path::PathBuf,
    sync::mpsc::Sender,
    thread,
    time::Duration,
};

#[derive(Clone)]
pub struct Word {
    pub t: f64,
    pub d: f64,
    pub text: String,
}

#[derive(Clone)]
pub struct Line {
    pub t: f64,
    pub text: String,
    // Empty when the lyrics are only synced line by line.
    pub words: Vec<Word>,
}

#[derive(Clone)]
pub enum State { Idle, Loading, Synced(Vec<Line>), Plain(String), NotFound, Error(String) }

const APP_UA: &str = "Wulfify/0.3 (local music player)";
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";

fn parse_stamp(tag: &str) -> Option<f64> {
    let (m, s) = tag.split_once(':')?;
    let m: f64 = m.trim().parse().ok()?;
    let s: f64 = s.trim().parse().ok()?;
    Some(m * 60.0 + s)
}

pub fn parse_lrc(src: &str) -> Vec<Line> {
    let mut out = Vec::new();
    for raw in src.lines() {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        while rest.starts_with('[') {
            let end = match rest.find(']') { Some(e) => e, None => break };
            if let Some(t) = parse_stamp(&rest[1..end]) { stamps.push(t); }
            rest = &rest[end + 1..];
        }
        let text = rest.trim().to_string();
        for t in stamps { out.push(Line { t, text: text.clone(), words: Vec::new() }); }
    }
    out.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    out
}

// ---------- word by word formats ----------

// Reads "(ms,ms,x)" or "<ms,ms,x>" at byte `i`. Returns (start secs, length secs, index after the closing bracket).
fn tag_at(b: &[u8], i: usize, open: u8, close: u8) -> Option<(f64, f64, usize)> {
    if b.get(i) != Some(&open) { return None; }
    let mut j = i + 1;
    let mut nums: Vec<f64> = Vec::new();
    let mut cur = String::new();
    while j < b.len() {
        let c = b[j];
        if c == close {
            if cur.is_empty() { return None; }
            nums.push(cur.parse::<f64>().ok()?);
            if nums.len() != 3 { return None; }
            return Some((nums[0] / 1000.0, nums[1] / 1000.0, j + 1));
        } else if c == b',' {
            if cur.is_empty() { return None; }
            nums.push(cur.parse::<f64>().ok()?);
            cur.clear();
        } else if c.is_ascii_digit() || c == b'-' {
            cur.push(c as char);
        } else {
            return None;
        }
        j += 1;
    }
    None
}

// Splits the part of a line after its "[start,length]" header into timed words.
fn parse_words(rest: &str, open: u8, close: u8, base: f64) -> Vec<Word> {
    let b = rest.as_bytes();
    let mut tags: Vec<(usize, usize, f64, f64)> = Vec::new(); // (tag start, text start, time, length)
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == open {
            if let Some((t, d, end)) = tag_at(b, i, open, close) {
                tags.push((i, end, t, d));
                i = end;
                continue;
            }
        }
        i += 1;
    }
    let mut out = Vec::new();
    for k in 0..tags.len() {
        let (_s, text_start, t, d) = tags[k];
        let text_end = if k + 1 < tags.len() { tags[k + 1].0 } else { b.len() };
        if text_start > text_end { continue; }
        let text = &rest[text_start..text_end];
        if text.is_empty() { continue; }
        out.push(Word { t: base + t, d, text: text.to_string() });
    }
    out
}

// NetEase "yrc" (word times are absolute) and Kugou "krc" (word times are relative to the line start).
fn parse_word_lines(src: &str, krc: bool) -> Vec<Line> {
    let (open, close) = if krc { (b'<', b'>') } else { (b'(', b')') };
    let mut out = Vec::new();
    for raw in src.lines() {
        let raw = raw.trim_start_matches('\u{feff}').trim();
        if !raw.starts_with('[') { continue; }
        let Some(end) = raw.find(']') else { continue };
        let hdr = &raw[1..end];
        let Some((a, _)) = hdr.split_once(',') else { continue };
        let Ok(ms) = a.trim().parse::<f64>() else { continue };
        let start = ms / 1000.0;
        let words = parse_words(&raw[end + 1..], open, close, if krc { start } else { 0.0 });
        if words.is_empty() { continue; }
        let text: String = words.iter().map(|w| w.text.as_str()).collect::<String>().trim().to_string();
        out.push(Line { t: start, text, words });
    }
    out.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    out
}

// ---------- matching helpers ----------

fn norm(s: &str) -> String { s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect() }

fn strip_brackets(s: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => { if depth > 0 { depth -= 1; } }
            _ => { if depth == 0 { out.push(c); } }
        }
    }
    out.split(" - ").next().unwrap_or("").trim().to_string()
}

fn clean_title(s: &str) -> String { norm(&strip_brackets(s)) }

fn title_matches(want: &str, found: &str) -> bool {
    let t = clean_title(found);
    !t.is_empty() && (t == want || (want.len() >= 4 && (t.contains(want) || want.contains(&t))))
}

// Soft artist match: "Eminem" matches "Eminem, 50 Cent"; multi-artist local tags match if any one artist matches.
fn artist_ok(local: &str, found: &str) -> bool {
    let f = norm(found);
    let l_all = norm(local);
    if l_all.is_empty() || f.is_empty() { return false; }
    if f.contains(&l_all) || l_all.contains(&f) { return true; }
    let lower = local.to_lowercase().replace(" feat.", ",").replace(" feat ", ",").replace(" ft.", ",").replace(" ft ", ",").replace(" and ", ",").replace(" x ", ",");
    lower.split(|c| matches!(c, ',' | ';' | '&' | '/' | '+')).map(norm).any(|p| p.len() >= 2 && f.contains(&p))
}

fn primary_artist(a: &str) -> String {
    let lower = a.to_lowercase();
    let mut cut = a.len();
    for sep in [",", ";", " & ", " feat", " ft.", " ft ", " x ", "/", " and "] {
        if let Some(i) = lower.find(sep) { cut = cut.min(i); }
    }
    if !a.is_char_boundary(cut) { return a.trim().to_string(); }
    a[..cut].trim().to_string()
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') { out.push(b as char); } else { out.push_str(&format!("%{:02X}", b)); }
    }
    out
}

struct Found {
    lines: Vec<Line>,
    word: bool,
}

fn get_text(url: &str, ua: &str, extra: &[(&str, &str)]) -> Result<String, String> {
    let mut req = ureq::get(url).timeout(Duration::from_secs(8)).set("User-Agent", ua);
    for (k, v) in extra { req = req.set(k, v); }
    req.call().map_err(|e| e.to_string())?.into_string().map_err(|e| e.to_string())
}

// ---------- LRCLIB (line synced and plain) ----------

fn lrclib_query(params: &[(&str, &str)]) -> Result<Vec<Value>, String> {
    let mut req = ureq::get("https://lrclib.net/api/search").set("User-Agent", APP_UA).timeout(Duration::from_secs(10));
    for (k, v) in params { req = req.query(k, v); }
    let v: Value = req.call().map_err(|e| e.to_string())?.into_json().map_err(|e| e.to_string())?;
    Ok(v.as_array().cloned().unwrap_or_default())
}

fn find(title: &str, artist: &str, dur: f64) -> Result<Option<(bool, String)>, String> {
    let want = clean_title(title);
    let q = format!("{} {}", title, artist);
    let attempts: Vec<Vec<(&str, &str)>> = vec![vec![("track_name", title), ("artist_name", artist)], vec![("q", q.as_str())]];
    let mut best: Option<(f64, String)> = None;
    let mut best_plain: Option<(f64, String)> = None;
    let mut last_err: Option<String> = None;
    let mut any_ok = false;
    for params in attempts.iter() {
        match lrclib_query(params) {
            Ok(list) => {
                any_ok = true;
                for item in list {
                    let synced = item["syncedLyrics"].as_str().unwrap_or("");
                    let plain = item["plainLyrics"].as_str().unwrap_or("");
                    if synced.trim().is_empty() && plain.trim().is_empty() { continue; }
                    if !title_matches(&want, item["trackName"].as_str().unwrap_or("")) { continue; }
                    if !artist_ok(artist, item["artistName"].as_str().unwrap_or("")) { continue; }
                    let d = item["duration"].as_f64().unwrap_or(0.0);
                    let diff = if dur > 0.0 && d > 0.0 { (d - dur).abs() } else { 0.0 };
                    if diff > 10.0 { continue; }
                    if !synced.trim().is_empty() {
                        if best.as_ref().map_or(true, |(b, _)| diff < *b) { best = Some((diff, synced.to_string())); }
                    } else if best_plain.as_ref().map_or(true, |(b, _)| diff < *b) {
                        best_plain = Some((diff, plain.to_string()));
                    }
                }
            }
            Err(e) => last_err = Some(e),
        }
        if best.is_some() { break; }
    }
    if let Some((_, s)) = best { Ok(Some((true, s))) }
    else if let Some((_, s)) = best_plain { Ok(Some((false, s))) }
    else if !any_ok { Err(last_err.unwrap_or_else(|| "could not reach LRCLIB".to_string())) }
    else { Ok(None) }
}

// ---------- NetEase Cloud Music (word by word and line synced) ----------

fn ne_search(title: &str, artist: &str, dur: f64) -> Result<Option<String>, String> {
    let want = clean_title(title);
    let q = format!("{} {}", strip_brackets(title), primary_artist(artist));
    let resp = ureq::post("https://music.163.com/api/search/get/")
        .timeout(Duration::from_secs(8))
        .set("User-Agent", BROWSER_UA)
        .set("Referer", "https://music.163.com/")
        .send_form(&[("s", q.as_str()), ("type", "1"), ("limit", "10"), ("offset", "0")])
        .map_err(|e| e.to_string())?;
    let v: Value = resp.into_json().map_err(|e| e.to_string())?;
    let songs = v.pointer("/result/songs").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let mut best: Option<(f64, String)> = None;
    for s in songs {
        let name = s["name"].as_str().unwrap_or("");
        if !title_matches(&want, name) { continue; }
        let artists = s["artists"].as_array().or_else(|| s["ar"].as_array()).cloned().unwrap_or_default();
        if !artists.iter().any(|a| artist_ok(artist, a["name"].as_str().unwrap_or(""))) { continue; }
        let ms = s["duration"].as_f64().or_else(|| s["dt"].as_f64()).unwrap_or(0.0);
        let diff = if dur > 0.0 && ms > 0.0 { (ms / 1000.0 - dur).abs() } else { 0.0 };
        if diff > 4.0 { continue; }
        let id = match (s["id"].as_u64(), s["id"].as_str()) {
            (Some(n), _) => n.to_string(),
            (None, Some(t)) => t.to_string(),
            _ => continue,
        };
        if best.as_ref().map_or(true, |(b, _)| diff < *b) { best = Some((diff, id)); }
    }
    Ok(best.map(|(_, id)| id))
}

// NetEase's own apps ask for lyrics through an encrypted request ("eapi"); it is what returns the
// word by word version.
fn ne_eapi(id: &str) -> Result<Value, String> {
    let path = "/api/song/lyric/v1";
    let id_num: u64 = id.parse().map_err(|_| "bad id".to_string())?;
    let text = json!({
        "id": id_num, "cp": false, "tv": 0, "lv": 0, "rv": 0, "kv": 0, "yv": 0, "ytv": 0, "yrv": 0,
        "header": { "os": "pc", "appver": "3.0.18.203152", "requestId": "0" }
    })
    .to_string();
    let digest = format!("{:x}", md5::compute(format!("nobody{path}use{text}md5forencrypt")));
    let msg = format!("{path}-36cd479b6b5-{text}-36cd479b6b5-{digest}");
    let mut buf = msg.into_bytes();
    let pad = 16 - buf.len() % 16;
    buf.extend(std::iter::repeat(pad as u8).take(pad));
    let cipher = aes::Aes128::new(GenericArray::from_slice(b"e82ckenh8dichen8"));
    for chunk in buf.chunks_mut(16) {
        cipher.encrypt_block(GenericArray::from_mut_slice(chunk));
    }
    let params: String = buf.iter().map(|b| format!("{:02X}", b)).collect();
    let resp = ureq::post("https://interface3.music.163.com/eapi/song/lyric/v1")
        .timeout(Duration::from_secs(8))
        .set("User-Agent", BROWSER_UA)
        .set("Referer", "https://music.163.com/")
        .set("Cookie", "os=pc; appver=3.0.18.203152")
        .send_form(&[("params", params.as_str())])
        .map_err(|e| e.to_string())?;
    resp.into_json::<Value>().map_err(|e| e.to_string())
}

fn netease(title: &str, artist: &str, dur: f64) -> Result<Option<Found>, String> {
    let Some(id) = ne_search(title, artist, dur)? else { return Ok(None) };
    let mut yrc = String::new();
    let mut lrc = String::new();
    match ne_eapi(&id) {
        Ok(v) => {
            yrc = v.pointer("/yrc/lyric").and_then(|x| x.as_str()).unwrap_or("").to_string();
            lrc = v.pointer("/lrc/lyric").and_then(|x| x.as_str()).unwrap_or("").to_string();
        }
        Err(_) => {}
    }
    if lrc.trim().is_empty() && yrc.trim().is_empty() {
        let url = format!("https://music.163.com/api/song/lyric?id={id}&lv=1&kv=1&tv=-1&yv=1");
        let body = get_text(&url, BROWSER_UA, &[("Referer", "https://music.163.com/")])?;
        let v: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        yrc = v.pointer("/yrc/lyric").and_then(|x| x.as_str()).unwrap_or("").to_string();
        lrc = v.pointer("/lrc/lyric").and_then(|x| x.as_str()).unwrap_or("").to_string();
    }
    if !yrc.trim().is_empty() {
        let lines = parse_word_lines(&yrc, false);
        if lines.len() >= 3 { return Ok(Some(Found { lines, word: true })); }
    }
    if !lrc.trim().is_empty() {
        let lines = parse_lrc(&lrc);
        if lines.len() >= 3 { return Ok(Some(Found { lines, word: false })); }
    }
    Ok(None)
}

// ---------- Kugou (word by word) ----------

const KRC_KEY: [u8; 16] = [64, 71, 97, 119, 94, 50, 116, 71, 81, 54, 49, 45, 206, 210, 110, 105];

fn krc_decode(b64: &str) -> Result<String, String> {
    let raw = base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|e| e.to_string())?;
    if raw.len() <= 4 { return Err("empty lyrics".to_string()); }
    let data: Vec<u8> = raw[4..].iter().enumerate().map(|(i, b)| b ^ KRC_KEY[i % 16]).collect();
    let mut out = String::new();
    flate2::read::ZlibDecoder::new(&data[..]).read_to_string(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

fn kugou(title: &str, artist: &str, dur: f64) -> Result<Option<Found>, String> {
    let want = clean_title(title);
    let kw = format!("{} - {}", primary_artist(artist), strip_brackets(title));
    let ms = if dur > 0.0 { format!("{}", (dur * 1000.0) as u64) } else { String::new() };
    let url = format!("https://lyrics.kugou.com/search?ver=1&man=yes&client=pc&keyword={}&duration={}&hash=", enc(&kw), ms);
    let body = get_text(&url, BROWSER_UA, &[])?;
    let v: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let cands = v["candidates"].as_array().cloned().unwrap_or_default();
    let mut best: Option<(f64, String, String)> = None;
    for c in cands {
        let song = c["song"].as_str().unwrap_or("");
        let singer = c["singer"].as_str().unwrap_or("");
        if !title_matches(&want, song) { continue; }
        if !singer.is_empty() && !artist_ok(artist, singer) { continue; }
        let d = c["duration"].as_f64().unwrap_or(0.0);
        let diff = if dur > 0.0 && d > 0.0 { (d / 1000.0 - dur).abs() } else { 0.0 };
        if diff > 4.0 { continue; }
        let id = match (c["id"].as_str(), c["id"].as_u64()) {
            (Some(s), _) => s.to_string(),
            (None, Some(n)) => n.to_string(),
            _ => continue,
        };
        let key = c["accesskey"].as_str().unwrap_or("").to_string();
        if key.is_empty() { continue; }
        if best.as_ref().map_or(true, |(b, _, _)| diff < *b) { best = Some((diff, id, key)); }
    }
    let Some((_, id, key)) = best else { return Ok(None) };
    let url = format!("https://lyrics.kugou.com/download?ver=1&client=pc&id={}&accesskey={}&fmt=krc&charset=utf8", enc(&id), enc(&key));
    let body = get_text(&url, BROWSER_UA, &[])?;
    let v: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let content = v["content"].as_str().unwrap_or("");
    if content.is_empty() { return Ok(None); }
    let text = krc_decode(content)?;
    let lines = parse_word_lines(&text, true);
    if lines.len() >= 3 { Ok(Some(Found { lines, word: true })) } else { Ok(None) }
}

// ---------- lyrics.ovh (plain text fallback) ----------

fn ovh(title: &str, artist: &str) -> Result<Option<String>, String> {
    let url = format!("https://api.lyrics.ovh/v1/{}/{}", enc(&primary_artist(artist)), enc(&strip_brackets(title)));
    let body = match get_text(&url, APP_UA, &[]) {
        Ok(b) => b,
        Err(e) if e.contains("404") => return Ok(None),
        Err(e) => return Err(e),
    };
    let v: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let txt = v["lyrics"].as_str().unwrap_or("").replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<&str> = txt.lines().collect();
    if lines.first().map_or(false, |l| l.starts_with("Paroles de la chanson")) { lines.remove(0); }
    let out = lines.join("\n").trim().to_string();
    Ok(if out.len() > 20 { Some(out) } else { None })
}

// ---------- cache and entry point ----------

// A key that means the same song on every device (the hash below is only for the local cache).
pub fn sync_key(title: &str, artist: &str) -> String {
    format!("lo|{}|{}", clean_title(title), norm(artist))
}

pub fn key(title: &str, artist: &str) -> String {
    let mut h = DefaultHasher::new();
    clean_title(title).hash(&mut h);
    norm(artist).hash(&mut h);
    format!("{:016x}", h.finish())
}

fn cache_path(title: &str, artist: &str) -> Option<PathBuf> {
    ProjectDirs::from("com", "Wulfify", "Wulfify").map(|p| p.data_dir().join("lyrics").join(format!("{}.json", key(title, artist))))
}

fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

// Removes what is saved for a song (Retry uses this so it really looks again).
pub fn forget(title: &str, artist: &str) {
    if let Some(p) = cache_path(title, artist) { let _ = std::fs::remove_file(p); }
}

fn read_cache(title: &str, artist: &str) -> Option<State> {
    let p = cache_path(title, artist)?;
    let v: Value = serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
    // "Nothing found" is remembered for three days, so songs without lyrics do not wait on every
    // service each time they play.
    if v["none"].as_bool() == Some(true) {
        let at = v["at"].as_i64().unwrap_or(0);
        return if now_secs() - at < 3 * 24 * 3600 { Some(State::NotFound) } else { None };
    }
    if v["synced"].as_bool() == Some(true) {
        let lines: Vec<Line> = v["lines"]
            .as_array()?
            .iter()
            .map(|l| Line {
                t: l["t"].as_f64().unwrap_or(0.0),
                text: l["x"].as_str().unwrap_or("").to_string(),
                words: l["w"]
                    .as_array()
                    .map(|ws| {
                        ws.iter()
                            .filter_map(|w| Some(Word { t: w[0].as_f64()?, d: w[1].as_f64()?, text: w[2].as_str()?.to_string() }))
                            .collect()
                    })
                    .unwrap_or_default(),
            })
            .collect();
        if lines.is_empty() { None } else { Some(State::Synced(lines)) }
    } else {
        let t = v["text"].as_str()?;
        if t.trim().is_empty() { None } else { Some(State::Plain(t.to_string())) }
    }
}

fn write_cache(title: &str, artist: &str, st: &State) {
    let Some(p) = cache_path(title, artist) else { return };
    let v = match st {
        State::Synced(lines) => json!({
            "synced": true,
            "lines": lines.iter().map(|l| json!({
                "t": l.t,
                "x": l.text,
                "w": l.words.iter().map(|w| json!([w.t, w.d, w.text])).collect::<Vec<_>>()
            })).collect::<Vec<_>>()
        }),
        State::Plain(t) => json!({ "synced": false, "text": t }),
        State::NotFound => json!({ "none": true, "at": now_secs() }),
        _ => return,
    };
    if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); }
    let _ = std::fs::write(p, v.to_string());
}

// Looks the lyrics up in the background and saves them, without showing anything. Used when a song
// starts (and for the song after it), so opening the lyrics is instant.
pub fn prefetch(title: String, artist: String, dur: f64) {
    if title.trim().is_empty() || crate::ownlyrics::text_for(&title, &artist).is_some() { return; }
    if cache_path(&title, &artist).map_or(true, |p| p.exists()) { return; }
    thread::spawn(move || { let _ = lookup(title, artist, dur); });
}

pub fn fetch(title: String, artist: String, dur: f64, path: PathBuf, tx: Sender<(PathBuf, State)>) {
    thread::spawn(move || {
        // Lyrics you added yourself come first.
        if let Some(st) = crate::ownlyrics::state_for(&title, &artist) {
            let _ = tx.send((path, st));
            return;
        }
        if let Some(st) = read_cache(&title, &artist) {
            let _ = tx.send((path, st));
            return;
        }
        let state = lookup(title, artist, dur);
        let _ = tx.send((path, state));
    });
}

// Asks the lyrics services and saves what was found (or that nothing was found).
fn lookup(title: String, artist: String, dur: f64) -> State {
    {
        // Ask every service at once so the wait is only as long as the slowest one.
        let (t1, a1) = (title.clone(), artist.clone());
        let h_ne = thread::spawn(move || netease(&t1, &a1, dur));
        let (t2, a2) = (title.clone(), artist.clone());
        let h_kg = thread::spawn(move || kugou(&t2, &a2, dur));
        let lr = find(&title, &artist, dur);
        let ne = h_ne.join().unwrap_or_else(|_| Err("lookup failed".to_string()));
        let kg = h_kg.join().unwrap_or_else(|_| Err("lookup failed".to_string()));

        let mut chosen: Option<State> = None;
        // 1. word by word
        if let Ok(Some(f)) = &ne { if f.word { chosen = Some(State::Synced(f.lines.clone())); } }
        if chosen.is_none() { if let Ok(Some(f)) = &kg { if f.word { chosen = Some(State::Synced(f.lines.clone())); } } }
        // 2. line by line
        if chosen.is_none() {
            if let Ok(Some((true, txt))) = &lr {
                let l = parse_lrc(txt);
                if !l.is_empty() { chosen = Some(State::Synced(l)); }
            }
        }
        if chosen.is_none() { if let Ok(Some(f)) = &ne { chosen = Some(State::Synced(f.lines.clone())); } }
        // 3. plain text
        if chosen.is_none() { if let Ok(Some((false, txt))) = &lr { chosen = Some(State::Plain(txt.clone())); } }
        let mut ovh_err: Option<String> = None;
        if chosen.is_none() {
            match ovh(&title, &artist) {
                Ok(Some(txt)) => chosen = Some(State::Plain(txt)),
                Ok(None) => {}
                Err(e) => ovh_err = Some(e),
            }
        }
        match chosen {
            Some(st) => {
                write_cache(&title, &artist, &st);
                st
            }
            None => {
                if ne.is_err() && kg.is_err() && lr.is_err() && ovh_err.is_some() {
                    State::Error(lr.err().unwrap_or_else(|| "could not reach any lyrics service".to_string()))
                } else {
                    write_cache(&title, &artist, &State::NotFound);
                    State::NotFound
                }
            }
        }
    }
}
