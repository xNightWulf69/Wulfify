// What is typed in the search box: words to look for, and "--name" for what to leave out.
//
//   --Eminem --Jessie Reyez        everything without either of them
//   love --Taylor Swift            "love", but nothing by Taylor Swift
//
// A name runs until the next "--", so it can have spaces. A single dash is just part of the text.

#[derive(Debug, PartialEq)]
pub struct Query { pub find: String, pub not: Vec<String> }

impl Query {
    pub fn new(typed: &str) -> Query {
        let low = typed.to_lowercase();
        let b = low.as_bytes();
        // Only at the start or after a space: "a--b" is text.
        let marks: Vec<usize> = (0..b.len().saturating_sub(1)).filter(|&i| b[i] == b'-' && b[i + 1] == b'-' && (i == 0 || b[i - 1] == b' ')).collect();
        // Half way through typing "--": the first dash should not empty the list for a moment.
        let half = |s: &str| if s.trim() == "-" { String::new() } else { s.strip_suffix(" -").unwrap_or(s).to_string() };
        let Some(&first) = marks.first() else { return Query { find: half(&low), not: Vec::new() } };
        let not = marks.iter().enumerate().map(|(k, &i)| {
            let end = marks.get(k + 1).copied().unwrap_or(low.len());
            half(low[i..end].trim_start_matches('-').trim()).trim().to_string()
        }).filter(|s| !s.is_empty()).collect();
        Query { find: low[..first].trim().to_string(), not }
    }

    // Does one of these have something in it that was left out? Whole words only: "--Ye" must not
    // quietly hide "Yesterday" too.
    pub fn hides(&self, texts: &[&str]) -> bool {
        !self.not.is_empty() && texts.iter().any(|t| {
            let t = t.to_lowercase();
            self.not.iter().any(|n| t.match_indices(n.as_str()).any(|(i, _)| {
                let word = |c: Option<char>| c.map_or(false, |c| c.is_alphanumeric());
                !word(t[..i].chars().next_back()) && !word(t[i + n.len()..].chars().next())
            }))
        })
    }
}
