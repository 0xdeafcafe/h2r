//! Where a name or a word is used across a level's scripts.

use std::ops::Range;

use hs::ide::syntax::{self, List, Node};

use crate::phrase::{head, one_line};

/// What to look for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Find {
    pub case: bool,
    /// Only where it stands as a whole name, not inside a longer one or in a
    /// comment.
    pub whole: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    /// The text it is in, by its place in the list given.
    pub text: usize,
    pub range: Range<usize>,
    /// 0-based, in that text.
    pub line: usize,
    /// The line, without its indent.
    pub words: String,
    /// Where the find is in `words`.
    pub at: Range<usize>,
    /// The call it is an argument of, or the call's own name.
    pub call: Option<String>,
}

/// Every place `texts` has `what`, in order.
pub fn find<'a>(texts: impl IntoIterator<Item = &'a str>, what: &str, how: Find) -> Vec<Use> {
    let mut out = Vec::new();
    if what.is_empty() {
        return out;
    }
    for (n, text) in texts.into_iter().enumerate() {
        // Reading a text costs more than looking through it.
        let ranges = matches(text, what, how);
        if ranges.is_empty() {
            continue;
        }
        let tree = syntax::parse(text);
        for range in ranges {
            let start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
            let end = text[range.start..].find('\n').map_or(text.len(), |i| range.start + i);
            let shown = start + (text[start..end].len() - text[start..end].trim_start().len());
            let words = text[shown..end].trim_end();
            let from = range.start.saturating_sub(shown).min(words.len());
            let call = tree.items.iter().filter_map(Node::list).find_map(|l| around(text, l, range.start)).map(str::to_owned);
            out.push(Use {
                text: n,
                line: text[..range.start].matches('\n').count(),
                words: words.to_owned(),
                at: from..(from + range.len()).min(words.len()),
                call,
                range,
            });
        }
    }
    out
}

fn matches(text: &str, what: &str, how: Find) -> Vec<Range<usize>> {
    let same = |a: &str| if how.case { a == what } else { a.eq_ignore_ascii_case(what) };
    if how.whole {
        let (lexemes, _) = syntax::lex(text);
        return lexemes
            .iter()
            .filter_map(|l| match l.kind {
                syntax::Tok::Atom => Some(l.start..l.end),
                syntax::Tok::Str => Some(l.start + 1..l.end.saturating_sub(1).max(l.start + 1)),
                _ => None,
            })
            .filter_map(|r| {
                let found = text.get(r.clone())?;
                // `squad/spot` names the squad too.
                let first = found.split('/').next().unwrap_or(found);
                if same(found) {
                    Some(r)
                } else if same(first) {
                    Some(r.start..r.start + first.len())
                } else {
                    None
                }
            })
            .collect();
    }
    if how.case {
        return text.match_indices(what).map(|(at, _)| at..at + what.len()).collect();
    }
    // Lowering ASCII alone keeps every byte where it was.
    let (low, want) = (text.to_ascii_lowercase(), what.to_ascii_lowercase());
    low.match_indices(&want).map(|(at, _)| at..at + want.len()).collect()
}

/// The innermost call around `at`.
fn around<'a>(text: &'a str, list: &List, at: usize) -> Option<&'a str> {
    if !(list.open..list.end).contains(&at) {
        return None;
    }
    list.items.iter().filter_map(Node::list).find_map(|l| around(text, l, at)).or_else(|| head(text, list))
}

/// The call `at` is in, by its name: the innermost one, or the one it is the
/// name of.
pub fn call_at(text: &str, at: usize) -> Option<String> {
    let tree = syntax::parse(text);
    tree.items.iter().filter_map(Node::list).find_map(|l| around(text, l, at)).map(str::to_owned)
}

/// A call of `name` in `texts`: which text, where it is and what it says.
/// The shortest of the first few, passing over the one at `not`.
pub fn example<'a>(texts: impl IntoIterator<Item = &'a str>, name: &str, not: Option<(usize, usize)>) -> Option<(usize, Range<usize>, String)> {
    let mut best: Option<(usize, Range<usize>, String)> = None;
    let mut seen = 0;
    for (n, text) in texts.into_iter().enumerate() {
        if !text.contains(name) {
            continue;
        }
        let tree = syntax::parse(text);
        let mut stack: Vec<&List> = tree.items.iter().filter_map(Node::list).collect();
        while let Some(list) = stack.pop() {
            stack.extend(list.items.iter().rev().filter_map(Node::list));
            if head(text, list) != Some(name) || not.is_some_and(|(t, at)| t == n && (list.open..list.end).contains(&at)) {
                continue;
            }
            seen += 1;
            let words = one_line(&text[list.open..list.end]);
            if best.as_ref().is_none_or(|b| words.len() < b.2.len()) {
                best = Some((n, list.open..list.end, words));
            }
            if seen == 8 {
                return best;
            }
        }
    }
    best
}

/// The line each of `texts` starts on (0-based) when they are read one after
/// another with an empty line between.
pub fn line_starts<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<usize> {
    let mut at = 0;
    texts
        .into_iter()
        .map(|t| {
            let start = at;
            at += t.trim_end().matches('\n').count() + 2;
            start
        })
        .collect()
}

/// Every whole use of each name in `names`, counted over `texts`.
pub fn places<'a>(texts: impl IntoIterator<Item = &'a str>, name: &str) -> usize {
    find(texts, name, Find { case: true, whole: true }).len()
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "(script dormant a\n  (begin\n    (ai_place reds)\n    (ai_place reds/one) ; reds again\n    (wake b)))";
    const B: &str = "(script static void b\n  (sleep_until (<= (ai_living_count Reds) 0))\n  (ai_place redshirts))";

    #[test]
    fn a_whole_name_is_not_found_in_a_longer_one_or_a_comment() {
        let all = find([A, B], "reds", Find { case: false, whole: true });
        let said: Vec<_> = all.iter().map(|u| (u.text, u.line, u.words.as_str(), u.call.as_deref())).collect();
        assert_eq!(said, [
            (0, 2, "(ai_place reds)", Some("ai_place")),
            (0, 3, "(ai_place reds/one) ; reds again", Some("ai_place")),
            (1, 1, "(sleep_until (<= (ai_living_count Reds) 0))", Some("ai_living_count")),
        ]);
        assert!(all.iter().all(|u| u.words[u.at.clone()].eq_ignore_ascii_case("reds")));
        assert_eq!(find([A, B], "reds", Find { case: true, whole: true }).len(), 2);
        assert_eq!(find([A, B], "reds", Find::default()).len(), 5);
        assert_eq!(places([A, B], "reds"), 2);
        assert_eq!(call_at(A, A.find("reds").unwrap()).as_deref(), Some("ai_place"));
        assert_eq!(call_at(A, A.len()), None);
        assert!(find([A], "", Find::default()).is_empty());
    }

    #[test]
    fn an_example_is_a_short_call_somewhere_else() {
        let here = A.find("(ai_place reds)").unwrap() + 3;
        assert_eq!(example([A, B], "ai_place", Some((0, here))).unwrap().2, "(ai_place reds/one)");
        assert_eq!(example([A, B], "ai_place", None).unwrap().0, 0);
        assert_eq!(example([A, B], "nothing", None), None);
    }

    #[test]
    fn scripts_read_one_after_another_keep_their_lines_together() {
        assert_eq!(line_starts([A, B, "(global short x 1)\n"]), [0, 6, 10]);
    }
}
