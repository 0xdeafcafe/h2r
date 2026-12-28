//! A command index. The editor keeps actions elsewhere, in insertion order.
//! Posting lists for letters and byte pairs let even a miss skip most of the library.

use std::{cmp::Reverse, ops::Range};

/// Larger recent values come first. Smaller class values put an object
/// before its model when the names are the same.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bias {
    pub recent: u8,
    pub current: bool,
    pub class: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Quality {
    Whole,
    Prefix,
    Word,
    Inside,
    Initials,
    Alias,
    Correction,
}

/// Comparable across indices, so a live list can join a stable library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rank(Quality, Reverse<u8>, Reverse<bool>, usize, u8);

impl Rank {
    pub fn corrected(self) -> bool {
        self.0 == Quality::Correction
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hit {
    pub rank: Rank,
    pub row: usize,
}

struct Name {
    // All offsets are into the folded spelling, including for non-ASCII names.
    lower: String,
    starts: Vec<usize>,
    initials: String,
    alias: String,
    bias: Bias,
}

fn boundaries(name: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let mut previous = ' ';
    let mut chars = name.char_indices().peekable();
    std::iter::from_fn(move || {
        while let Some((at, c)) = chars.next() {
            let start = !previous.is_alphanumeric()
                || c.is_uppercase() && (previous.is_lowercase()
                    || chars.peek().is_some_and(|(_, next)| next.is_lowercase()));
            previous = c;
            if start && c.is_alphanumeric() {
                return Some((at, c));
            }
        }
        None
    })
}

fn fold(name: &str) -> String {
    name.to_lowercase().replace('/', "\\")
}

impl Name {
    fn new(name: &str, alias: &str, bias: Bias) -> Self {
        let mut starts = Vec::new();
        let mut initials = String::new();
        for (at, c) in boundaries(name) {
            starts.push(if name.is_ascii() { at } else { name[..at].to_lowercase().len() });
            initials.extend(c.to_lowercase());
        }
        Self { lower: fold(name), starts, initials, alias: fold(alias), bias }
    }

    fn quality(&self, word: &str) -> Option<Quality> {
        if self.lower.starts_with(word) {
            return Some(if self.lower.len() == word.len() { Quality::Whole } else { Quality::Prefix });
        }
        if self.starts.iter().any(|&i| self.lower[i..].starts_with(word)) {
            return Some(Quality::Word);
        }
        if self.lower.contains(word) {
            return Some(Quality::Inside);
        }
        if word.len() > 1 && self.initials.contains(word) {
            return Some(Quality::Initials);
        }
        self.alias.contains(word).then_some(Quality::Alias)
    }

    fn near(&self, word: &str) -> bool {
        self.starts.iter().enumerate().any(|(i, &at)| {
            let end = self.starts.get(i + 1).copied().unwrap_or(self.lower.len());
            let name = self.lower[at..end].trim_end_matches(|c: char| !c.is_alphanumeric());
            one_edit(word, name)
        }) || self.alias.split_whitespace().any(|a| one_edit(word, a))
    }
}

/// One substitution, omitted letter or adjacent transposition, on a
/// complete word. Never extend a partial match into an arbitrary prefix.
fn one_edit(typed: &str, word: &str) -> bool {
    fn check<T: PartialEq>(a: &[T], b: &[T]) -> bool {
        if !(a.len()..=a.len() + 1).contains(&b.len()) {
            return false;
        }
        let i = a.iter().zip(b).take_while(|(l, r)| l == r).count();
        if b.len() > a.len() {
            return a[i..] == b[i + 1..];
        }
        i < a.len() && (a[i + 1..] == b[i + 1..]
            || i + 1 < a.len() && a[i] == b[i + 1] && a[i + 1] == b[i] && a[i + 2..] == b[i + 2..])
    }
    if typed.is_ascii() && word.is_ascii() {
        check(typed.as_bytes(), word.as_bytes())
    } else {
        check(&typed.chars().collect::<Vec<_>>(), &word.chars().collect::<Vec<_>>())
    }
}

// Collisions cost a comparison and never change which rows match.
fn pair(a: u8, b: u8) -> usize {
    ((a as usize & 63) << 6) | (b as usize & 63)
}

#[derive(Default)]
pub struct Index {
    names: Vec<Name>,
    pairs: Vec<Vec<u32>>,
    letters: Vec<Vec<u32>>,
}

impl Index {
    pub fn push(&mut self, label: &str, aliases: &str, bias: Bias) {
        let row = u32::try_from(self.names.len()).expect("command index is full");
        let name = Name::new(label, aliases, bias);
        if self.pairs.is_empty() {
            self.pairs.resize_with(4096, Vec::new);
            self.letters.resize_with(128, Vec::new);
        }
        for text in [&name.lower, &name.initials, &name.alias] {
            // Single ASCII letters have no pair. Do not scan the whole
            // library on the first keystroke.
            for byte in text.bytes().filter(u8::is_ascii) {
                let list = &mut self.letters[byte as usize];
                if list.last() != Some(&row) {
                    list.push(row);
                }
            }
            for bytes in text.as_bytes().windows(2) {
                let list = &mut self.pairs[pair(bytes[0], bytes[1])];
                if list.last() != Some(&row) {
                    list.push(row);
                }
            }
        }
        self.names.push(name);
    }

    pub fn bias_mut(&mut self, row: usize) -> &mut Bias {
        &mut self.names[row].bias
    }

    /// The best eligible rows. A restrictive predicate (a particular
    /// level, for instance) applies before the cap and spelling fallback.
    pub fn search(&self, text: &str, limit: usize, allow: Option<&dyn Fn(usize) -> bool>) -> Vec<Hit> {
        let mut hits = Vec::new();
        if limit == 0 || self.names.is_empty() {
            return hits;
        }
        let text = fold(text);
        let terms: Vec<_> = text.split_whitespace().collect();
        let pair_list = |s: &[u8]| &self.pairs[pair(s[0], s[1])];
        let visit = |row: usize, correction: bool, hits: &mut Vec<Hit>| {
            let name = &self.names[row];
            let mut quality = Quality::Whole;
            for &term in &terms {
                match name.quality(term) {
                    Some(q) => quality = quality.max(q),
                    None if correction && quality != Quality::Correction && term.chars().count() >= 5 && name.near(term) => {
                        quality = Quality::Correction;
                    }
                    None => return,
                }
            }
            if allow.is_some_and(|f| !f(row)) {
                return;
            }
            if terms.len() > 1 && name.lower == text {
                quality = Quality::Whole;
            }
            let Bias { recent, current, class } = name.bias;
            let rank = Rank(quality, Reverse(recent), Reverse(current), name.lower.len(), class);
            hits.push(Hit { rank, row });
        };
        let letters = terms.iter().filter(|term| term.len() == 1)
            .map(|term| &self.letters[term.as_bytes()[0] as usize]);
        let smallest = terms.iter().flat_map(|term| term.as_bytes().windows(2))
            .map(pair_list).chain(letters).min_by_key(|v| v.len());
        if let Some(rows) = smallest {
            for &row in rows {
                visit(row as usize, false, &mut hits);
            }
        } else {
            for row in 0..self.names.len() {
                visit(row, false, &mut hits);
            }
        }
        if hits.is_empty() && let Some(term) = terms.iter().find(|t| t.chars().count() >= 5) {
            // Even a transposition leaves the first or the last pair of
            // a five-letter word intact. Visit their sorted union once.
            let bytes = term.as_bytes();
            let mut left = pair_list(bytes).iter().copied().peekable();
            let mut right = pair_list(&bytes[bytes.len()-2..]).iter().copied().peekable();
            while let Some(row) = left.peek().into_iter().chain(right.peek()).min().copied() {
                left.next_if_eq(&row);
                right.next_if_eq(&row);
                visit(row as usize, true, &mut hits);
            }
        }
        if hits.len() > limit {
            hits.select_nth_unstable(limit);
            hits.truncate(limit);
        }
        hits.sort_unstable();
        hits
    }
}

/// Byte ranges in the original label, including consecutive initials.
pub fn highlights(name: &str, text: &str) -> Vec<Range<usize>> {
    let lower = fold(name);
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let starts: Vec<_> = boundaries(name).collect();
    let initials: String = starts.iter().map(|(_, c)| c.to_ascii_lowercase()).collect();
    for term in fold(text).split_whitespace() {
        if let Some(at) = lower.find(term) {
            let mut offset = 0;
            for (i, c) in name.char_indices() {
                let next = offset + c.to_lowercase().map(char::len_utf8).sum::<usize>();
                if next > at && offset < at + term.len() {
                    ranges.push(i..i + c.len_utf8());
                }
                offset = next;
            }
        } else if term.len() > 1 && let Some(at) = initials.find(term) {
            let from = initials[..at].chars().count();
            for &(i, c) in starts.iter().skip(from).take(term.chars().count()) {
                ranges.push(i..i + c.len_utf8());
            }
        }
    }
    ranges.sort_unstable_by_key(|r| r.start);
    let mut joined: Vec<Range<usize>> = Vec::new();
    for range in ranges {
        if let Some(last) = joined.last_mut().filter(|last| range.start <= last.end) {
            last.end = last.end.max(range.end);
        } else {
            joined.push(range);
        }
    }
    joined
}

#[cfg(test)]
mod tests;
