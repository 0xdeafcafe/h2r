//! The tokens of a text with where each starts and ends.

use std::ops::Range;

use rules::lang::lex::{Tok, lex_tolerant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Word,
    Number,
    Time,
    Text,
    Mark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Token {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
    /// It is the first of its line.
    pub first: bool,
}

pub(crate) struct Tokens<'a> {
    pub text: &'a str,
    pub all: Vec<Token>,
}

/// Where the number that starts at `at` ends: digits, and a fraction. `1..5`
/// is two numbers.
fn number_end(bytes: &[u8], at: usize) -> usize {
    let digits = |from: usize| from + bytes[from..].iter().take_while(|b| b.is_ascii_digit()).count();
    let end = digits(at);
    if bytes.get(end) == Some(&b'.') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) { digits(end + 1) } else { end }
}

/// Where the quoted text that starts at `at` ends: past its closing quote, or
/// at the end of its line.
fn text_end(bytes: &[u8], at: usize) -> usize {
    let mut i = at + 1;
    while let Some(b) = bytes.get(i) {
        match b {
            b'\n' => return i,
            b'"' => return i + 1,
            b'\\' if bytes.get(i + 1).is_some_and(|b| b.is_ascii() && *b != b'\n') => i += 2,
            _ => i += 1,
        }
    }
    bytes.len()
}

impl<'a> Tokens<'a> {
    pub fn new(text: &'a str) -> Self {
        let lines: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(n, _)| n + 1)).collect();
        let bytes = text.as_bytes();
        let (tokens, _) = lex_tolerant(text);
        let all = tokens.iter().filter_map(|t| {
            let start = lines.get((t.pos.line as usize).checked_sub(1)?)? + (t.pos.col as usize).checked_sub(1)?;
            let (kind, end) = match &t.tok {
                Tok::Eof => return None,
                Tok::Ident(word) => (Kind::Word, start + word.len()),
                Tok::Punct(mark) => (Kind::Mark, start + mark.len()),
                Tok::Time(_, words) => (Kind::Time, start + words.len()),
                Tok::Int(_) | Tok::Fixed(_) => (Kind::Number, number_end(bytes, start)),
                Tok::Str(_) => (Kind::Text, text_end(bytes, start)),
            };
            Some(Token { kind, start, end, first: t.nl })
        }).collect();
        Self { text, all }
    }

    pub fn of(&self, n: usize) -> &'a str {
        self.all.get(n).map_or("", |t| &self.text[t.start..t.end])
    }

    pub fn is(&self, n: usize, words: &str) -> bool {
        self.of(n) == words
    }

    pub fn kind(&self, n: usize) -> Option<Kind> {
        self.all.get(n).map(|t| t.kind)
    }

    /// The bytes of the tokens `at`.
    pub fn bytes(&self, at: &Range<usize>) -> Range<usize> {
        match (self.all.get(at.start), at.end.checked_sub(1).and_then(|n| self.all.get(n))) {
            (Some(a), Some(b)) if at.start < at.end => a.start..b.end,
            (Some(a), _) => a.start..a.start,
            _ => self.text.len()..self.text.len(),
        }
    }

    /// The bracket that closes the one at `open`.
    pub fn close(&self, open: usize) -> Option<usize> {
        let mut deep = 0usize;
        for n in open..self.all.len() {
            match self.of(n) {
                "{" | "(" | "[" => deep += 1,
                "}" | ")" | "]" => {
                    deep = deep.checked_sub(1)?;
                    if deep == 0 {
                        return Some(n);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// The first token of `at` outside every bracket that `is` says yes to.
    pub fn outside(&self, at: Range<usize>, is: impl Fn(usize) -> bool) -> Option<usize> {
        let mut n = at.start;
        while n < at.end {
            if is(n) {
                return Some(n);
            }
            n = match self.of(n) {
                "(" | "[" | "{" => self.close(n)? + 1,
                _ => n + 1,
            };
        }
        None
    }

    /// `at` in the parts between the words `by` that are outside every
    /// bracket.
    pub fn split(&self, at: Range<usize>, by: &str) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let mut from = at.start;
        while let Some(n) = self.outside(from..at.end, |n| self.is(n, by)) {
            out.push(from..n);
            from = n + 1;
        }
        out.push(from..at.end);
        out
    }

    /// A place with nothing in it: `<player>`.
    pub fn hole(&self, n: usize) -> bool {
        let Some([a, b, c]) = self.all.get(n..n + 3) else { return false };
        self.is(n, "<") && b.kind == Kind::Word && self.is(n + 2, ">") && a.end == b.start && b.end == c.start
    }
}
