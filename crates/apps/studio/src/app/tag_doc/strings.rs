//! String ID search and the check on a new one: what the field panel's
//! string ID box suggests ([`crate::fields`], `string_id`) and what
//! `tag.choices` returns for a string ID field. Pure functions over the
//! map's strings and those added; [`super::TagDoc::string_matches`] and
//! [`super::TagDoc::check_new_string`] feed them the open map.
//!
//! See docs/apps/studio/string-ids.md.

/// Suggestions a box shows at most; `tag.choices` takes its own limit.
pub const SHOWN: usize = 8;
/// Close names (a different case or separator, or one letter off) listed
/// above the matches when the text is not a string the map has.
pub const CLOSE: usize = 3;

/// One string of the map (or added) that matches what was typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub text: String,
    /// The string ID's value: index in the low 24 bits, byte length in
    /// the top 8.
    pub value: u32,
    /// Added in this session (not in the map's own table yet).
    pub added: bool,
    /// A near miss of the text typed, not a match of it: the same words
    /// in another case or with other separators, or one letter off.
    pub close: bool,
}

/// What a search found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The best matches, close names first, at most the limit asked.
    pub matches: Vec<Match>,
    /// How many strings matched in all (close names included).
    pub total: usize,
    /// The value of the string exactly as typed, if there is one.
    pub exact: Option<u32>,
}

/// Search `all` (text, value, added) for `query`. Ranked: exact, the same
/// letters in another case, a prefix, a prefix of a word (after `_`,
/// space, `-`, `.` or `/`), inside, then every word of the query inside;
/// shorter first, then by text. A query of only spaces or none lists
/// every string by text. Close names ([`close`]) come first when no
/// string is the query exactly, at most [`CLOSE`] of them.
pub fn find<'a>(all: impl IntoIterator<Item = (&'a str, u32, bool)>, query: &str, limit: usize) -> Found {
    let q = query.trim();
    let words: Vec<&str> = q.split(is_separator).filter(|w| !w.is_empty()).collect();
    let mut exact = None;
    // (close, rank, len, text, value, added)
    let mut hit: Vec<(bool, u8, usize, &str, u32, bool)> = Vec::new();
    for (s, value, added) in all {
        if s == query {
            exact = Some(value);
        }
        if q.is_empty() {
            hit.push((false, 9, 0, s, value, added));
        } else if s != query && same_words(s, q) {
            hit.push((true, 0, s.len(), s, value, added));
        } else if let Some(r) = rank(s, q, &words) {
            hit.push((false, r, s.len(), s, value, added));
        } else if q.chars().count() >= 4 && one_edit(s, q) {
            hit.push((true, 1, s.len(), s, value, added));
        }
    }
    let total = hit.len();
    if exact.is_some() {
        // The text is a string: a near miss is no warning, just a match.
        for h in &mut hit {
            if h.0 {
                *h = (false, 6 + h.1, h.2, h.3, h.4, h.5);
            }
        }
    }
    hit.sort_by(|a, b| {
        let key = |h: &(bool, u8, usize, &str, u32, bool)| (!h.0, h.1, h.2);
        key(a).cmp(&key(b)).then_with(|| a.3.cmp(b.3))
    });
    let mut closes = 0;
    let matches = hit
        .into_iter()
        .filter(|h| {
            if h.0 {
                closes += 1;
                closes <= CLOSE
            } else {
                true
            }
        })
        .take(limit)
        .map(|(close, _, _, text, value, added)| Match { text: text.to_owned(), value, added, close })
        .collect();
    Found { matches, total, exact }
}

fn is_separator(c: char) -> bool {
    matches!(c, '_' | ' ' | '-' | '.' | '/')
}

fn starts_ci(s: &str, q: &str) -> bool {
    s.len() >= q.len() && s.as_bytes()[..q.len()].eq_ignore_ascii_case(q.as_bytes())
}

fn find_ci(s: &str, q: &str) -> Option<usize> {
    let (s, q) = (s.as_bytes(), q.as_bytes());
    if q.is_empty() || q.len() > s.len() {
        return None;
    }
    (0..=s.len() - q.len()).find(|&i| s[i..i + q.len()].eq_ignore_ascii_case(q))
}

fn rank(s: &str, q: &str, words: &[&str]) -> Option<u8> {
    if s == q {
        return Some(0);
    }
    if s.eq_ignore_ascii_case(q) {
        return Some(1);
    }
    if starts_ci(s, q) {
        return Some(2);
    }
    let b = s.as_bytes();
    let word_start =
        (1..b.len()).any(|i| is_separator(b[i - 1] as char) && s.is_char_boundary(i) && starts_ci(&s[i..], q));
    if word_start {
        return Some(3);
    }
    if find_ci(s, q).is_some() {
        return Some(4);
    }
    if words.len() > 1 && words.iter().all(|w| find_ci(s, w).is_some()) {
        return Some(5);
    }
    None
}

/// Whether `s` is a near miss of `q` (neither a match of it): the same
/// letters once case and separators (`_`, space, `-`, `.`, `/`) are set
/// aside, or, from four letters, one letter added, dropped or changed.
pub fn close(s: &str, q: &str) -> bool {
    if s == q {
        return false;
    }
    same_words(s, q) || q.chars().count() >= 4 && one_edit(s, q)
}

/// The same letters once case and separators are set aside.
fn same_words(s: &str, q: &str) -> bool {
    let fold = |t: &str| -> String {
        t.chars().filter(|c| !is_separator(*c)).flat_map(char::to_lowercase).collect()
    };
    let b = fold(q);
    !b.is_empty() && fold(s) == b
}

/// One letter added, dropped or changed (ASCII case aside).
fn one_edit(s: &str, q: &str) -> bool {
    let a: Vec<char> = s.chars().map(|c| c.to_ascii_lowercase()).collect();
    let b: Vec<char> = q.chars().map(|c| c.to_ascii_lowercase()).collect();
    let (long, short) = if a.len() >= b.len() { (&a, &b) } else { (&b, &a) };
    if long.len() - short.len() > 1 {
        return false;
    }
    let mut i = 0;
    while i < short.len() && long[i] == short[i] {
        i += 1;
    }
    if long.len() == short.len() {
        i == long.len() || long[i + 1..] == short[i + 1..]
    } else {
        long[i + 1..] == short[i..]
    }
}

/// Why `text` cannot be a new string ID, if it cannot: empty, a NUL or
/// other control character, a space at either end, or too long for the
/// table's fixed slot (`slot` bytes with its NUL).
pub fn new_text_problem(text: &str, slot: usize) -> Option<String> {
    if text.is_empty() {
        return Some("a new string ID needs text".into());
    }
    if text.chars().any(char::is_control) {
        return Some("a string ID has no NUL, tab, newline or other control character".into());
    }
    if text.trim() != text {
        return Some("a string ID does not start or end with a space".into());
    }
    if text.len() >= slot {
        return Some(format!("a string ID is under {slot} bytes; this is {}", text.len()));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Vec<(&'static str, u32, bool)> {
        [
            "plasma_rifle",
            "plasma_pistol",
            "rifle",
            "Rifle_Ammo",
            "battle rifle",
            "default",
            "fire",
            "fired",
            "brute_shot",
        ]
        .iter()
        .enumerate()
        .map(|(i, s)| (*s, i as u32 | (s.len() as u32) << 24, i == 8))
        .collect()
    }

    fn texts(f: &Found) -> Vec<&str> {
        f.matches.iter().map(|m| m.text.as_str()).collect()
    }

    #[test]
    fn ranks_exact_then_prefix_then_word_then_inside() {
        let f = find(table(), "rifle", 10);
        assert_eq!(texts(&f), ["rifle", "Rifle_Ammo", "battle rifle", "plasma_rifle"]);
        assert_eq!(f.exact, Some(2 | 5 << 24));
        assert_eq!(f.total, 4);
    }

    #[test]
    fn every_word_of_the_query_matches_anywhere() {
        let f = find(table(), "rifle plasma", 10);
        assert_eq!(texts(&f), ["plasma_rifle"]);
        assert_eq!(f.exact, None);
    }

    #[test]
    fn a_limit_keeps_the_best_and_counts_all() {
        let f = find(table(), "i", 2);
        assert_eq!(f.matches.len(), 2);
        assert!(f.total > 2);
    }

    #[test]
    fn no_text_lists_every_string_by_text() {
        let f = find(table(), "", 100);
        assert_eq!(f.total, 9);
        assert_eq!(f.matches[0].text, "Rifle_Ammo");
        assert_eq!(f.exact, None);
    }

    #[test]
    fn an_added_string_says_so() {
        let f = find(table(), "brute", 10);
        assert_eq!(f.matches, [Match {
            text: "brute_shot".into(),
            value: 8 | 10 << 24,
            added: true,
            close: false
        }]);
    }

    #[test]
    fn near_misses_lead_when_the_text_is_new() {
        // Another separator, and a typo, are flagged before a new string.
        let f = find(table(), "brute-shot", 10);
        assert_eq!(f.exact, None);
        assert!(f.matches[0].close, "{f:?}");
        assert_eq!(f.matches[0].text, "brute_shot");
        let f = find(table(), "defualt", 10);
        assert!(f.matches.is_empty(), "a swap is two edits: {f:?}");
        let f = find(table(), "defaul", 10);
        assert_eq!(texts(&f), ["default"]);
        assert!(!f.matches[0].close, "a prefix is a match");
        let f = find(table(), "dfault", 10);
        assert_eq!(texts(&f), ["default"]);
        assert!(f.matches[0].close);
    }

    #[test]
    fn short_text_is_never_one_letter_off() {
        // `fire` and `fired` both exist: `fir` is a prefix, not a typo.
        assert!(!close("fire", "fir"));
        assert!(!close("fire", "fire"));
        assert!(close("fired", "fire_d"));
        assert!(!close("plasma_rifle", "plasma_rifel"), "a swap is two edits");
        assert!(close("plasma_rifle", "plasma_rifl"));
    }

    #[test]
    fn exact_text_drops_the_near_misses() {
        // `fire` exists; `fired` is one letter off but is a prefix match.
        let f = find(table(), "fire", 10);
        assert_eq!(texts(&f), ["fire", "fired"]);
        assert!(f.matches.iter().all(|m| !m.close));
        // Another case of a string the map has is a near miss.
        let f = find(table(), "Plasma_Rifle", 10);
        assert_eq!(f.exact, None);
        assert_eq!(texts(&f)[0], "plasma_rifle");
        assert!(f.matches[0].close);
    }

    #[test]
    fn new_text_is_checked_before_it_is_added() {
        assert!(new_text_problem("", 0x80).is_some());
        assert!(new_text_problem("a\0b", 0x80).is_some());
        assert!(new_text_problem("a\tb", 0x80).is_some());
        assert!(new_text_problem(" padded", 0x80).is_some());
        assert!(new_text_problem("padded ", 0x80).is_some());
        assert!(new_text_problem(&"x".repeat(0x80), 0x80).is_some());
        assert_eq!(new_text_problem(&"x".repeat(0x7f), 0x80), None);
        assert_eq!(new_text_problem("two words", 0x80), None);
    }
}
