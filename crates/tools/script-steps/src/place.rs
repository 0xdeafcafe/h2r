//! A place in a script's text as the game counts it, and where a place goes
//! when the text around it changes.

use std::ops::Range;

use hs::ide::syntax::{self, Node};

use crate::phrase::head;

/// The first call that starts on `line` (0-based): where its name is, and
/// which atom of the body that is, as the game's stops count them.
pub fn call_on_line(text: &str, line: usize) -> Option<(usize, u32)> {
    let start = if line == 0 { 0 } else { text.match_indices('\n').nth(line - 1)?.0 + 1 };
    let end = text[start..].find('\n').map_or(text.len(), |n| start + n);
    // The first atom can be a `begin` the compiler adds, which the script's
    // name stands for. No bracket opens before a name, so it is no place.
    let heads = |at: usize| text[..at].trim_end().ends_with('(');
    let (token, at) = hs::atom_spans(text).into_iter().enumerate().find(|(_, at)| (start..end).contains(&at.start) && heads(at.start))?;
    Some((at.start, token as u32))
}

/// Which atom of the body starts at `byte`.
pub fn token_at(text: &str, byte: usize) -> Option<u32> {
    hs::atom_spans(text).iter().position(|at| at.start == byte).map(|n| n as u32)
}

/// Where atom `token` is, and its line (0-based).
pub fn token_place(text: &str, token: u32) -> Option<(Range<usize>, usize)> {
    let at = hs::atom_span(text, token as usize)?;
    let line = text[..at.start].matches('\n').count();
    Some((at, line))
}

/// The lines of the statements a script at `byte` has done: those of its body
/// that end before the one it is in. A body runs in order, so these are the
/// lines that are sure.
pub fn passed(text: &str, byte: usize) -> Range<usize> {
    let line = |at: usize| text[..at].matches('\n').count();
    let tree = syntax::parse(text);
    let Some(mut list) = tree.items.iter().filter_map(Node::list).find(|l| (l.open..l.end).contains(&byte)) else { return 0..0 };
    let first = line(list.open);
    // A `begin` around the whole body is no statement of it.
    if let Some(only) = list.items.last().and_then(Node::list)
        && head(text, only) == Some("begin")
        && (only.open..only.end).contains(&byte)
    {
        list = only;
    }
    let at = list.items.iter().find(|n| (n.span().0..n.span().1).contains(&byte)).map_or(byte, |n| n.span().0);
    first..line(at)
}

/// Where `byte` of `old` is in `new`, when the change between them is not
/// over it.
pub fn moved(old: &str, new: &str, byte: usize) -> Option<usize> {
    let same = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    if byte < same {
        return Some(byte);
    }
    let tail = old[same.min(old.len())..].len().min(new.len() - same);
    let after = old.bytes().rev().zip(new.bytes().rev()).take(tail).take_while(|(a, b)| a == b).count();
    (byte >= old.len() - after).then(|| new.len() - (old.len() - byte))
}

/// Where the word at `at` of `old` starts in `new`, while it is still that
/// whole word there: a longer or a shorter one may be typed over it.
pub fn word_moved(old: &str, new: &str, at: Range<usize>) -> Option<usize> {
    let to = moved(old, new, at.start)?;
    let apart = |c: char| c.is_whitespace() || "();\"".contains(c);
    let rest = new.get(to..)?.strip_prefix(old.get(at)?)?;
    let whole = new[..to].chars().next_back().is_none_or(apart) && rest.chars().next().is_none_or(apart);
    whole.then_some(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "(script dormant a ; notes\n  (begin\n    (ai_place reds) (sleep 1)\n    (sleep_until\n      (volume_test_objects tv (players)))))";

    #[test]
    fn a_line_and_its_call_are_the_same_place_both_ways() {
        let (byte, token) = call_on_line(TEXT, 2).unwrap();
        assert!(TEXT[byte..].starts_with("ai_place"));
        assert_eq!(token_at(TEXT, byte), Some(token));
        let (at, line) = token_place(TEXT, token).unwrap();
        assert_eq!((at.start, line), (byte, 2));
        let (byte, _) = call_on_line(TEXT, 4).unwrap();
        assert!(TEXT[byte..].starts_with("volume_test_objects"));
        assert_eq!(call_on_line(TEXT, 0), None, "the header is no place to stop");
        assert_eq!(call_on_line(TEXT, 9), None);
    }

    #[test]
    fn a_script_has_done_the_statements_before_the_one_it_is_in() {
        let at = |what: &str| passed(TEXT, TEXT.find(what).unwrap());
        assert_eq!(at("volume_test_objects"), 0..3);
        assert_eq!(at("(sleep 1)"), 0..2, "a line two statements share is not done");
        assert_eq!(at("(ai_place"), 0..2);
        assert_eq!(passed("", 0), 0..0);
        assert_eq!(passed("(script dormant a\n (wake b)\n (wake c))", 34), 0..2);
    }

    #[test]
    fn a_place_follows_the_text_around_it() {
        let at = TEXT.find("sleep_until").unwrap();
        let new = TEXT.replace("(sleep 1)", "(sleep 100)\n");
        assert!(new[moved(TEXT, &new, at).unwrap()..].starts_with("sleep_until"));
        let before = TEXT.find("ai_place").unwrap();
        assert_eq!(moved(TEXT, &new, before), Some(before));
        assert_eq!(moved(TEXT, &TEXT.replace("sleep_until", "wake"), at + 3), None);
        assert_eq!(moved(TEXT, TEXT, at), Some(at));
        assert_eq!(moved("ab", "", 1), None);
        let word = at..at + "sleep_until".len();
        assert!(new[word_moved(TEXT, &new, word.clone()).unwrap()..].starts_with("sleep_until"));
        for typed in ["sleep", "sleep_until_x", "x_sleep_until"] {
            assert_eq!(word_moved(TEXT, &TEXT.replace("sleep_until", typed), word.clone()), None, "{typed}");
        }
    }
}
