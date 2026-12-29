// Reading a Spotify playlist (or album) from its link, and working out which YouTube result is the same song.
//
// Spotify's own player for other websites (open.spotify.com/embed/...) carries the list of songs inside the
// page: title, artists and length. No account or key is needed. It only holds the first 100 songs, so for
// longer playlists a CSV file from an exporter (Exportify for example) can be opened instead.

use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Want {
    pub title: String,
    // Comma-separated, like the tags of the library.
    pub artist: String,
    pub album: String,
    pub dur: f64,
}

#[derive(Clone, Debug)]
pub struct List {
    pub name: String,
    pub songs: Vec<Want>,
    // The page stops at 100 songs: there may be more.
    pub cut: bool,
}

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";

// ("playlist" or "album", id) from a link or a spotify: address.
pub fn parse_link(s: &str) -> Option<(&'static str, String)> {
    let s = s.trim();
    for kind in ["playlist", "album"] {
        for mark in [format!("/{kind}/"), format!(":{kind}:")] {
            if let Some(i) = s.find(&mark) {
                let id: String = s[i + mark.len()..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
                if id.len() >= 16 { return Some((kind, id)); }
            }
        }
    }
    None
}

fn get(url: &str) -> Result<ureq::Response, String> {
    ureq::get(url).timeout(Duration::from_secs(20)).set("User-Agent", UA).set("Accept-Language", "en").call().map_err(|e| match e {
        ureq::Error::Status(404, _) => "Spotify can't find that playlist. If it is private, make it public first (3 dots > Make public).".to_string(),
        ureq::Error::Status(c, _) => format!("Spotify answered with error {c}. Try again in a moment."),
        _ => "Could not reach Spotify. Check your internet connection.".to_string(),
    })
}

pub fn fetch(link: &str) -> Result<List, String> {
    let mut found = parse_link(link);
    let l = link.trim();
    // Short share links (spotify.link/..., spotify.app.link/...) lead to the full one.
    if found.is_none() && (l.contains("spotify.link/") || l.contains("spotify.app.link/")) {
        let url = if l.starts_with("http") { l.to_string() } else { format!("https://{l}") };
        let r = get(&url)?;
        found = parse_link(r.get_url());
        if found.is_none() { found = r.into_string().ok().and_then(|b| parse_link(&b)); }
    }
    let Some((kind, id)) = found else { return Err("That isn't a Spotify playlist link. In Spotify, use Share > Copy link to playlist.".into()) };
    let html = get(&format!("https://open.spotify.com/embed/{kind}/{id}"))?.into_string().map_err(|e| e.to_string())?;
    parse_page(&html)
}

fn clean(s: &str) -> String { s.replace('\u{a0}', " ").split_whitespace().collect::<Vec<_>>().join(" ") }

pub fn parse_page(html: &str) -> Result<List, String> {
    let changed = || "Spotify's page looks different now, so the songs could not be read. Open a CSV file of the playlist instead.".to_string();
    let i = html.find("id=\"__NEXT_DATA__\"").ok_or_else(changed)?;
    let a = html[i..].find('>').map(|x| i + x + 1).ok_or_else(changed)?;
    let b = html[a..].find("</script>").map(|x| a + x).ok_or_else(changed)?;
    let v: Value = serde_json::from_str(&html[a..b]).map_err(|_| changed())?;
    let e = v.pointer("/props/pageProps/state/data/entity").ok_or_else(|| "Spotify didn't give any songs for that link. If the playlist is private, make it public first.".to_string())?;
    let text = |v: &Value, k: &str| clean(v.get(k).and_then(|x| x.as_str()).unwrap_or(""));
    let name = { let n = text(e, "name"); if n.is_empty() { text(e, "title") } else { n } };
    let album = if e.get("type").and_then(|x| x.as_str()) == Some("album") { name.clone() } else { String::new() };
    let rows = e.get("trackList").and_then(|x| x.as_array()).ok_or_else(changed)?;
    let songs: Vec<Want> = rows.iter().filter_map(|t| {
        // Podcast episodes can sit in a playlist too.
        if t.get("uri").and_then(|x| x.as_str()).map_or(false, |u| u.contains(":episode:")) { return None; }
        let title = text(t, "title");
        if title.is_empty() { return None; }
        Some(Want { title, artist: text(t, "subtitle"), album: album.clone(), dur: t.get("duration").and_then(|x| x.as_f64()).unwrap_or(0.0) / 1000.0 })
    }).collect();
    if songs.is_empty() { return Err("There are no songs in that playlist.".into()); }
    Ok(List { name, cut: rows.len() >= 100, songs })
}

// ---------- CSV files ----------

fn csv_rows(s: &str) -> Vec<Vec<String>> {
    let sep = if s.lines().next().map_or(false, |l| l.matches(';').count() > l.matches(',').count()) { ';' } else { ',' };
    let mut rows = Vec::new();
    let (mut row, mut cell, mut quoted) = (Vec::new(), String::new(), false);
    let mut it = s.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if quoted && it.peek() == Some(&'"') => { cell.push('"'); it.next(); }
            '"' => quoted = !quoted,
            c if c == sep && !quoted => row.push(std::mem::take(&mut cell)),
            '\r' if !quoted => {}
            '\n' if !quoted => { row.push(std::mem::take(&mut cell)); rows.push(std::mem::take(&mut row)); }
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() { row.push(cell); rows.push(row); }
    rows
}

pub fn parse_csv(name: &str, body: &str) -> Result<List, String> {
    let rows = csv_rows(body);
    let head: Vec<String> = rows.first().map(|r| r.iter().map(|c| c.trim().to_lowercase()).collect()).unwrap_or_default();
    let col = |names: &[&str]| names.iter().find_map(|n| head.iter().position(|h| h == n));
    let title = col(&["track name", "title", "name", "track", "song"]).ok_or("That CSV has no song title column (Track Name).")?;
    let artist = col(&["artist name(s)", "artist name", "artists", "artist"]).ok_or("That CSV has no artist column (Artist Name).")?;
    let album = col(&["album name", "album"]);
    let ms = col(&["duration (ms)", "track duration (ms)", "duration_ms", "duration"]);
    let cell = |r: &Vec<String>, i: Option<usize>| i.and_then(|i| r.get(i)).map(|c| clean(c)).unwrap_or_default();
    let songs: Vec<Want> = rows.iter().skip(1).filter_map(|r| {
        let t = cell(r, Some(title));
        if t.is_empty() { return None; }
        let d = cell(r, ms);
        let dur = match d.split_once(':') {
            Some((m, s)) => m.parse::<f64>().unwrap_or(0.0) * 60.0 + s.parse::<f64>().unwrap_or(0.0),
            None => { let n = d.parse::<f64>().unwrap_or(0.0); if n > 3000.0 { n / 1000.0 } else { n } }
        };
        // Several artists are separated by ; or , depending on the exporter.
        let a = cell(r, Some(artist)).split(';').map(|x| x.trim()).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
        Some(Want { title: t, artist: a, album: cell(r, album), dur })
    }).collect();
    if songs.is_empty() { return Err("There are no songs in that file.".into()); }
    Ok(List { name: name.to_string(), songs, cut: false })
}

// ---------- is it the same song? ----------
//
// Lenient on purpose: brackets, "feat.", "remastered", "tribute", punctuation, accents and starred-out
// swear words don't matter. What does matter is another version of the song (remix, live, part 2...).

// Words that make it another recording or another song.
const VERSIONS: [&str; 26] = ["live", "remix", "rmx", "vip", "bootleg", "flip", "mashup", "acoustic", "unplugged", "instrumental", "karaoke",
    "cover", "sped up", "speed up", "slowed", "reverb", "nightcore", "8d", "orchestral", "demo", "reprise", "interlude", "intro", "outro", "skit", "a cappella"];
// Kept as well when they are in brackets: "Song (Part 2)" is not "Song".
const PARTS: [&str; 5] = ["part", "pt", "vol", "volume", "chapter"];
// Versions nobody means unless they asked for them (YouTube only).
const NOT_MUSIC: [&str; 5] = ["reaction", "tutorial", "1 hour", "one hour", "loop"];

fn fold(c: char) -> char {
    match c {
        '\u{e0}'..='\u{e5}' => 'a', '\u{e8}'..='\u{eb}' => 'e', '\u{ec}'..='\u{ef}' => 'i',
        '\u{f2}'..='\u{f6}' | '\u{f8}' => 'o', '\u{f9}'..='\u{fc}' => 'u', '\u{f1}' => 'n', '\u{e7}' => 'c', c => c,
    }
}

// Lower case words split by single spaces. A * (or # @ $ !) inside a word is kept as "some letters".
fn plain(s: &str) -> String {
    let low: Vec<char> = s.to_lowercase().replace('&', " and ").replace(" + ", " and ").chars().map(fold).collect();
    let letter = |i: Option<usize>| i.and_then(|i| low.get(i)).map_or(false, |c| c.is_alphanumeric());
    let mut out = String::new();
    for (i, &c) in low.iter().enumerate() {
        let (before, after) = (letter(i.checked_sub(1)), letter(Some(i + 1)));
        match c {
            c if c.is_alphanumeric() => out.push(c),
            '*' => out.push('*'),
            '$' if before || after => out.push('s'),
            '@' if before || after => out.push('a'),
            '#' if before && after => out.push('*'),
            '!' if before && after => out.push('i'),
            // Nothing where an apostrophe or a dot was: don't = dont, M.A.A.D = maad.
            '\'' | '\u{2019}' | '\u{2018}' | '`' | '.' => {}
            _ => out.push(' '),
        }
    }
    out.split_whitespace().map(|w| if w == "pt" { "part" } else { w }).collect::<Vec<_>>().join(" ")
}

// A song's words, prepared for typing a search against them.
pub struct Words { title: String, all: String, run: [String; 2] }

impl Words {
    pub fn new(title: &str, artist: &str, album: &str) -> Words {
        let (t, a) = (plain(title), plain(artist));
        Words { all: format!("{t} {a} {}", plain(album)), run: [t.replace(' ', ""), a.replace(' ', "")], title: t }
    }
}

// Does `word` have `typed` in it? Every * in either stands for one letter.
fn typed_in(typed: &str, word: &str) -> bool {
    let (q, w): (Vec<char>, Vec<char>) = (typed.chars().collect(), word.chars().collect());
    if q.len() > w.len() { return false; }
    // A starred word only from its start, or it would fit almost anything.
    let starts = if w.contains(&'*') || q.contains(&'*') { 0 } else { w.len() - q.len() };
    (0..=starts).any(|s| q.iter().zip(&w[s..]).all(|(a, b)| a == b || *a == '*' || *b == '*'))
}

// Finds the songs that have every typed word, whatever the order, punctuation or accents. Best first: the
// title starts with it, the title has it, the rest.
pub fn find_songs(query: &str, songs: &[Words]) -> Vec<usize> {
    let q = plain(query);
    if q.is_empty() { return Vec::new(); }
    let run = q.replace(' ', "");
    let in_all = |text: &str| q.split(' ').all(|t| text.split(' ').any(|w| typed_in(t, w)));
    let mut out: Vec<(u8, usize)> = songs.iter().enumerate().filter_map(|(i, s)| {
        // "jayz" also finds Jay-Z, "uptown" also "up town".
        let joined = run.chars().count() > 3 && s.run.iter().any(|r| r.contains(&run));
        if s.title.starts_with(&q) { Some((0, i)) }
        else if in_all(&s.title) { Some((1, i)) }
        else if joined || in_all(&s.all) { Some((2, i)) }
        else { None }
    }).collect();
    out.sort();
    out.into_iter().map(|x| x.1).collect()
}

fn has_word(plain_text: &str, w: &str) -> bool { format!(" {plain_text} ").contains(&format!(" {w} ")) }

// The versions a title names.
fn versions(s: &str) -> Vec<&'static str> {
    let p = plain(s);
    let mut v: Vec<&'static str> = VERSIONS.iter().filter(|w| has_word(&p, w)).copied().collect();
    if has_word(&p, "speed up") && !v.contains(&"sped up") { v.push("sped up"); }
    v.retain(|w| *w != "speed up");
    if v.contains(&"rmx") && !v.contains(&"remix") { v.push("remix"); }
    v.retain(|w| *w != "rmx");
    v
}

fn important(part: &str) -> bool {
    let p = plain(part);
    VERSIONS.iter().chain(PARTS.iter()).any(|w| has_word(&p, w)) && !["with", "feat", "ft", "featuring"].iter().any(|w| p.starts_with(&format!("{w} ")))
}

// Cuts "feat. somebody" (and "prod. by") off the end.
fn no_guests(p: &str) -> &str {
    let cut = [" feat ", " ft ", " featuring ", " prod "].iter().filter_map(|w| p.find(w)).filter(|i| *i > 0).min();
    match cut { Some(i) => &p[..i], None => p }
}

fn squash(p: &str) -> String {
    let p = no_guests(p);
    p.strip_prefix("the ").unwrap_or(p).replace(' ', "")
}

// A title the ways it may be written: with everything, and without brackets and "- extras".
#[derive(Clone, Debug, Default)]
pub struct Title { full: String, short: String, versions: Vec<&'static str> }

impl Title {
    pub fn new(s: &str) -> Title {
        let mut main = String::new();
        let mut part = String::new();
        let mut depth = 0;
        for c in s.chars() {
            match c {
                '(' | '[' | '{' => { if depth > 0 { part.push(' '); } else { main.push(' '); } depth += 1; }
                ')' | ']' | '}' if depth > 0 => {
                    depth -= 1;
                    if depth == 0 { if important(&part) { main.push(' '); main.push_str(&part); } part.clear(); main.push(' '); } else { part.push(' '); }
                }
                _ => if depth > 0 { part.push(c) } else { main.push(c) },
            }
        }
        // A bracket that was never closed.
        if important(&part) { main.push(' '); main.push_str(&part); }
        let dashed = main.replace(" \u{2013} ", " - ").replace(" \u{2014} ", " - ");
        let mut bits = dashed.split(" - ");
        let mut short = bits.next().unwrap_or("").to_string();
        for b in bits { if important(b) { short.push(' '); short.push_str(b); } }
        let full = squash(&plain(s));
        let short = squash(&plain(&short));
        Title { short: if short.is_empty() { full.clone() } else { short }, full, versions: versions(s) }
    }

    fn eq(&self, o: &Title) -> bool {
        same_text(&self.short, &o.short) || same_text(&self.full, &o.full) || same_text(&self.full, &o.short) || same_text(&self.short, &o.full)
    }

    // Nearly the same: one inside the other, or only a few letters different.
    fn near(&self, o: &Title) -> bool {
        let (a, b) = (&self.short, &o.short);
        let (s, l) = if a.len() <= b.len() { (a, b) } else { (b, a) };
        (s.chars().count() >= 5 && l.contains(s.as_str())) || alike(a, b) >= 0.82
    }
}

// Equal, where a * on either side stands for a few letters (f**k = fuck).
fn same_text(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() { return false; }
    if a == b { return true; }
    if !a.contains('*') && !b.contains('*') { return false; }
    let real = |s: &str| s.chars().filter(|c| *c != '*').count();
    if real(a) < 2 || real(b) < 2 { return false; }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().take(80).collect(), b.chars().take(80).collect());
    // ok[j]: a[..i] and b[..j] can be the same. A star covers any letters, but starred words keep about
    // their length, so the two may not differ by more than three letters.
    if (a.len() as i32 - b.len() as i32).abs() > 3 { return false; }
    let mut ok = vec![false; b.len() + 1];
    ok[0] = true;
    for j in 1..=b.len() { ok[j] = ok[j - 1] && b[j - 1] == '*'; }
    for i in 1..=a.len() {
        let old = ok.clone();
        ok[0] = old[0] && a[i - 1] == '*';
        for j in 1..=b.len() {
            let (x, y) = (a[i - 1], b[j - 1]);
            ok[j] = if x == '*' || y == '*' { old[j - 1] || (x == '*' && old[j]) || (y == '*' && ok[j - 1]) || (x == '*' && ok[j - 1]) || (y == '*' && old[j]) } else { x == y && old[j - 1] };
        }
    }
    ok[b.len()]
}

// 1 = the same letters in the same order, 0 = nothing alike.
fn alike(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().take(60).collect(), b.chars().take(60).collect());
    let n = a.len().max(b.len());
    if n < 5 || (a.len() as i32 - b.len() as i32).unsigned_abs() as usize * 5 > n { return 0.0; }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut diag = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let up = row[j];
            row[j] = if a[i - 1] == b[j - 1] || a[i - 1] == '*' || b[j - 1] == '*' { diag } else { 1 + diag.min(up).min(row[j - 1]) };
            diag = up;
        }
    }
    1.0 - row[b.len()] as f64 / n as f64
}

// Every artist of a tag on its own, and the whole tag (for names such as "Tyler, The Creator").
pub fn artists(s: &str) -> Vec<String> {
    let l = s.to_lowercase().replace(" - topic", "").replace("vevo", "").replace(" feat. ", ",").replace(" feat ", ",").replace(" featuring ", ",").replace(" ft. ", ",").replace(" ft ", ",").replace(" x ", ",").replace(" with ", ",").replace(" and ", ",").replace(" vs. ", ",").replace(" vs ", ",");
    let key = |p: &str| { let t = plain(p); t.strip_prefix("the ").unwrap_or(&t).replace(' ', "") };
    let mut v: Vec<String> = l.split(|c| matches!(c, ',' | ';' | '&' | '/' | '+' | '|')).map(key).filter(|x| !x.is_empty()).collect();
    let whole = key(s);
    if !whole.is_empty() && !v.contains(&whole) { v.push(whole); }
    v
}

fn artists_meet(x: &[String], y: &[String]) -> bool {
    x.iter().any(|p| y.iter().any(|q| same_text(p, q) || (p.len() >= 4 && q.contains(p.as_str())) || (q.len() >= 4 && p.contains(q.as_str())) || (p.len() >= 6 && alike(p, q) >= 0.85)))
}

// A song prepared for comparing (a big library is compared with a big playlist).
#[derive(Clone, Debug)]
pub struct Key { title: Title, artists: Vec<String>, dur: f64 }

impl Key {
    pub fn new(title: &str, artist: &str, dur: f64) -> Key { Key { title: Title::new(title), artists: artists(artist), dur } }
    pub fn of(w: &Want) -> Key { Key::new(&w.title, &w.artist, w.dur) }
    fn off(&self, o: &Key) -> Option<f64> { if self.dur > 1.0 && o.dur > 1.0 { Some((self.dur - o.dur).abs()) } else { None } }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Have { Yes, Maybe, No }

// Is this library song the wanted one?
pub fn have(w: &Key, lib: &Key) -> Have {
    let eq = w.title.eq(&lib.title);
    if !eq && !w.title.near(&lib.title) { return Have::No; }
    // A remix or live version is another song.
    if w.title.versions != lib.title.versions { return Have::No; }
    let off = w.off(lib);
    let artist = artists_meet(&w.artists, &lib.artists);
    match (eq, artist) {
        (true, true) if off.map_or(true, |d| d <= 20.0) => Have::Yes,
        (true, true) => Have::Maybe,
        // The same title and length under another artist name.
        (true, false) if off.map_or(false, |d| d <= 2.0) => Have::Maybe,
        (false, true) if off.map_or(false, |d| d <= 4.0) => Have::Maybe,
        _ => Have::No,
    }
}

// What speaks against a YouTube result being the wanted song. Empty = it is good.
// Is `part` somewhere in `all`? A * stands for one letter, but most of it has to be real letters.
fn holds(all: &str, part: &str) -> bool {
    if all.contains(part) { return true; }
    let (a, p): (Vec<char>, Vec<char>) = (all.chars().collect(), part.chars().collect());
    if p.len() < 4 || !(all.contains('*') || part.contains('*')) { return false; }
    a.windows(p.len()).any(|w| w.iter().zip(&p).all(|(x, y)| x == y || *x == '*' || *y == '*') && w.iter().zip(&p).filter(|(x, y)| x == y && **x != '*').count() * 2 >= p.len())
}

pub fn doubt(w: &Key, title: &str, channel: &str, dur: f64) -> &'static str {
    let g = Key::new(title, channel, dur);
    // Regular videos are often called "Artist - Title" or "Title by Artist".
    let p = plain(title);
    let named = w.artists.iter().any(|a| a.len() >= 3 && p.replace(' ', "").contains(a.as_str()));
    let eq = w.title.eq(&g.title) || (named && w.title.short.len() >= 2 && holds(&g.title.full, &w.title.short));
    let artist = named || artists_meet(&w.artists, &g.artists);
    // Without any artist to go by, the title decides (the search was for the artist too).
    let no_artist = channel.trim().is_empty() || w.artists.is_empty();
    let off = w.off(&g);
    if NOT_MUSIC.iter().any(|v| has_word(&p, v)) && !w.title.eq(&g.title) { return "might not be the song itself"; }
    if g.title.versions.iter().any(|v| !w.title.versions.contains(v)) { return "looks like another version"; }
    if w.title.versions.iter().any(|v| !g.title.versions.contains(v)) { return "may not be the right version"; }
    if !(eq || (w.title.near(&g.title) && artist && off.map_or(true, |d| d <= 5.0))) { return "the title is different"; }
    if !artist && !no_artist && !off.map_or(false, |d| d <= 1.5) { return "the artist is different"; }
    if off.map_or(false, |d| d > 25.0) { return "the length is different"; }
    ""
}

// Which of several results fits best, higher is better.
// Another upload to take the sound from, when YouTube does not give out the one that was picked: the same song,
// about as long, and not a censored version.
pub fn same_sound(w: &Want, title: &str, channel: &str, dur: f64) -> bool {
    let (p, want) = (plain(title), plain(&w.title));
    let cut = ["clean", "censored", "radio edit", "edited"].iter().any(|c| has_word(&p, c) && !has_word(&want, c));
    !cut && doubt(&Key::of(w), title, channel, dur).is_empty() && (w.dur <= 0.0 || dur <= 0.0 || (w.dur - dur).abs() <= 10.0)
}

pub fn score(w: &Key, title: &str, channel: &str, dur: f64) -> f64 {
    let g = Key::new(title, channel, dur);
    let mut s = if w.title.eq(&g.title) { 40.0 } else if w.title.near(&g.title) { 26.0 } else { 0.0 };
    if artists_meet(&w.artists, &g.artists) { s += 30.0; }
    s += match w.off(&g) { Some(d) if d <= 2.0 => 30.0, Some(d) if d <= 6.0 => 24.0, Some(d) if d <= 20.0 => 12.0, Some(d) => -(d.min(120.0) / 4.0), None => 0.0 };
    if doubt(w, title, channel, dur).is_empty() { s += 40.0; }
    s
}

// ---------- YouTube Music search ----------

// One song of a YouTube Music search. yt-dlp's list of results only has the titles; the artist, album and
// length, which are needed to tell whether it is the right song, are in the answer itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit { pub id: String, pub title: String, pub artist: String, pub album: String, pub dur: f64, pub explicit: bool }

pub fn music_search(query: &str) -> Result<Vec<Hit>, String> {
    let body = serde_json::json!({
        "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": "1.20260601.01.00", "hl": "en" } },
        "query": query,
        // Songs only.
        "params": "EgWKAQIIAWoMEA4QChADEAQQCRAF",
    });
    let v: Value = ureq::post("https://music.youtube.com/youtubei/v1/search?prettyPrint=false&alt=json")
        .timeout(Duration::from_secs(12))
        .set("User-Agent", UA).set("Origin", "https://music.youtube.com").set("Referer", "https://music.youtube.com/").set("Cookie", "SOCS=CAI")
        .send_json(body).map_err(|e| e.to_string())?.into_json().map_err(|e| e.to_string())?;
    let hits = parse_music(&v);
    if hits.is_empty() { Err("No results.".into()) } else { Ok(hits) }
}

fn find_all<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(m) => for (k, x) in m { if k == key { out.push(x); } else { find_all(x, key, out); } },
        Value::Array(a) => for x in a { find_all(x, key, out); },
        _ => {}
    }
}

fn clock(s: &str) -> Option<f64> {
    let p: Vec<&str> = s.trim().split(':').collect();
    if p.len() < 2 || p.len() > 3 || !p.iter().all(|x| !x.is_empty() && x.len() <= 2 && x.chars().all(|c| c.is_ascii_digit())) { return None; }
    Some(p.iter().fold(0.0, |t, x| t * 60.0 + x.parse::<f64>().unwrap_or(0.0)))
}

pub fn parse_music(v: &Value) -> Vec<Hit> {
    let mut rows = Vec::new();
    find_all(v, "musicResponsiveListItemRenderer", &mut rows);
    let mut out: Vec<Hit> = Vec::new();
    for r in rows {
        let runs = |i: usize| r.pointer(&format!("/flexColumns/{i}/musicResponsiveListItemFlexColumnRenderer/text/runs")).and_then(|x| x.as_array()).cloned().unwrap_or_default();
        let text = |x: &Value| x.get("text").and_then(|t| t.as_str()).unwrap_or("").to_string();
        let name = runs(0);
        let title = clean(&name.iter().map(text).collect::<String>());
        let id = r.pointer("/playlistItemData/videoId").or_else(|| name.first().and_then(|x| x.pointer("/navigationEndpoint/watchEndpoint/videoId"))).and_then(|x| x.as_str()).unwrap_or("").to_string();
        if id.len() != 11 || title.is_empty() || out.iter().any(|h| h.id == id) { continue; }
        let (mut artist, mut album, mut dur) = (Vec::new(), String::new(), 0.0);
        let mut groups: Vec<String> = vec![String::new()];
        for x in runs(1) {
            let t = text(&x);
            if t.trim() == "\u{2022}" { groups.push(String::new()); continue; }
            if let Some(g) = groups.last_mut() { g.push_str(&t); }
            let page = x.pointer("/navigationEndpoint/browseEndpoint/browseId").and_then(|b| b.as_str()).unwrap_or("");
            if page.starts_with("UC") { artist.push(clean(&t)); } else if page.starts_with("MPRE") { album = clean(&t); }
            if let Some(d) = clock(&t) { dur = d; }
        }
        // Artists without a page of their own have no link: the first group that isn't "Song" or the length.
        if artist.is_empty() {
            if let Some(g) = groups.iter().map(|g| clean(g)).find(|g| !g.is_empty() && g != "Song" && g != "Video" && clock(g).is_none()) { artist.push(g); }
        }
        let explicit = r.get("badges").map_or(false, |b| b.to_string().contains("EXPLICIT"));
        out.push(Hit { id, title, artist: artist.join(", "), album, dur, explicit });
    }
    out
}
