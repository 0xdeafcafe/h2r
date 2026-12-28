//! What a waiting script waits for, in a few words, and what a line's calls
//! last answered.

use std::ops::Range;

use hs::ide::syntax::{self, List, Node};

use crate::phrase::{args, head, is_players, one_line};
use crate::seconds;

/// What the call at `at` waits for: `3 or fewer of e1_cov_inf4`. `None` when
/// it is not a wait.
pub fn waits_for(text: &str, at: usize) -> Option<String> {
    let tree = syntax::parse(text);
    let mut list = tree.items.iter().filter_map(Node::list).find(|l| (l.open..l.end).contains(&at))?;
    let mut found = None;
    loop {
        if matches!(head(text, list), Some("sleep" | "sleep_until" | "sleep_forever")) {
            found = Some(list);
        }
        match list.items.iter().filter_map(Node::list).find(|l| (l.open..l.end).contains(&at)) {
            Some(inner) => list = inner,
            None => break,
        }
    }
    let list = found?;
    Some(match (head(text, list)?, args(list)) {
        ("sleep_forever", _) => "Nothing. It sleeps until it is woken".into(),
        ("sleep", [length, ..]) => match length.atom(text).and_then(|a| a.parse().ok()) {
            Some(n) => seconds(n),
            None => format!("{} ticks", said(text, length)),
        },
        ("sleep_until", [condition, rest @ ..]) => {
            let mut out = short(text, condition);
            if let Some(limit) = rest.get(1) {
                let limit = limit.atom(text).and_then(|a| a.parse().ok()).map_or_else(|| format!("{} ticks", said(text, limit)), seconds);
                out.push_str(", or ");
                out.push_str(&limit);
            }
            capital(&out)
        }
        _ => return None,
    })
}

fn said(text: &str, node: &Node) -> String {
    let (a, b) = node.span();
    one_line(&text[a..b])
}

fn capital(words: &str) -> String {
    // A name the script gives keeps its spelling.
    let first = words.split(' ').next().unwrap_or_default();
    if matches!(first, "a" | "all" | "over" | "any" | "not" | "fewer") {
        let mut out = words[..1].to_uppercase();
        out.push_str(&words[1..]);
        return out;
    }
    words.to_owned()
}

fn short(text: &str, node: &Node) -> String {
    let Some(list) = node.list() else { return format!("{} to be true", said(text, node)) };
    match (head(text, list), args(list)) {
        (Some(join @ ("or" | "and")), all) => {
            let by = if join == "or" { ", or " } else { ", and " };
            all.iter().map(|n| short(text, n)).collect::<Vec<_>>().join(by)
        }
        (Some("not"), [Node::Atom { start, end }]) => format!("{} to be false", &text[*start..*end]),
        (Some("not"), [inner]) => format!("not {}", short(text, inner)),
        (Some("volume_test_objects" | "volume_test_object"), [volume, who]) if is_players(text, who) => {
            format!("a player in {}", said(text, volume))
        }
        (Some("volume_test_objects" | "volume_test_object"), [volume, who]) => format!("{} in {}", said(text, who), said(text, volume)),
        (Some(by @ ("<=" | "<" | ">" | ">=" | "=")), [left, right]) => {
            let (what, n) = (left.list(), said(text, right));
            let counted = what.and_then(|l| match (head(text, l), args(l)) {
                (Some("ai_living_count"), [who]) => Some((said(text, who), true)),
                (Some("ai_spawn_count"), [who]) => Some((said(text, who), false)),
                _ => None,
            });
            match (counted, by, n.as_str()) {
                (Some((who, true)), "<=" | "=", "0") => format!("all of {who} dead"),
                (Some((who, true)), "<=", _) => format!("{n} or fewer of {who}"),
                (Some((who, true)), "<", _) => format!("fewer than {n} of {who}"),
                (Some((who, true)), ">", "0") => format!("any of {who} alive"),
                (Some((who, false)), ">", "0") => format!("{who} to be placed"),
                _ => format!("{} {by} {n}", said(text, left)),
            }
        }
        _ => said(text, node),
    }
}

/// A call on a line whose arguments are all names and numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    /// 0-based.
    pub line: usize,
    pub range: Range<usize>,
    pub name: String,
    pub args: Vec<String>,
}

/// The calls of `text` a traced call can be matched to by its name and its
/// arguments: those that ask something and name what they ask of. An argument
/// that is itself a call, such as `(players)`, is `*`.
pub fn calls(text: &str) -> Vec<Call> {
    let tree = syntax::parse(text);
    let mut out = Vec::new();
    let mut stack: Vec<&List> = tree.items.iter().filter_map(Node::list).collect();
    while let Some(list) = stack.pop() {
        stack.extend(list.items.iter().filter_map(Node::list));
        let Some(name) = head(text, list) else { continue };
        let all: Vec<_> = args(list).iter().map(|a| if a.list().is_some() { "*".to_owned() } else { said(text, a) }).collect();
        if !answers(name) || !all.iter().any(|a| a != "*") {
            continue;
        }
        out.push(Call { line: text[..list.open].matches('\n').count(), range: list.open..list.end, name: name.to_owned(), args: all });
    }
    out.sort_by_key(|c| c.range.start);
    out
}

/// Asks the game something, by its name.
fn answers(name: &str) -> bool {
    const ASKS: [&str; 8] = ["_count", "_get", "_test", "_status", "_strength", "_position", "_ticks", "_health"];
    name.starts_with("volume_test") || ASKS.iter().any(|a| name.contains(a))
}

/// A call's answer as a line shows it: `5 alive`.
pub fn answer_words(name: &str, value: &str) -> String {
    match (name, value) {
        ("ai_living_count", n) => format!("{n} alive"),
        ("ai_spawn_count", n) => format!("{n} placed"),
        ("volume_test_objects" | "volume_test_object", "false") => "empty".into(),
        ("volume_test_objects" | "volume_test_object", "true") => "someone in it".into(),
        (_, v) => v.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said_at(text: &str, at: &str) -> Option<String> {
        waits_for(text, text.find(at).unwrap())
    }

    #[test]
    fn a_wait_is_said_in_a_few_words() {
        let one = |body: &str| said_at(&format!("(script dormant x {body})"), body).unwrap();
        assert_eq!(one("(sleep_until (<= (ai_living_count reds) 3))"), "3 or fewer of reds");
        assert_eq!(one("(sleep_until (<= (ai_living_count reds) 0) 15)"), "All of reds dead");
        assert_eq!(one("(sleep_until (volume_test_objects tv_in (players)) 5 900)"), "A player in tv_in, or 30 s");
        assert_eq!(one("(sleep_until started 15)"), "started to be true");
        assert_eq!(one("(sleep_until (not started) 15)"), "started to be false");
        assert_eq!(one("(sleep_until (> (ai_spawn_count reds) 0))"), "reds to be placed");
        assert_eq!(one("(sleep 45)"), "1.5 s");
        assert_eq!(one("(sleep (random_range 1 2))"), "(random_range 1 2) ticks");
        assert_eq!(one("(sleep_until (= (unit_get_shield x) 1))"), "(unit_get_shield x) = 1");
    }

    #[test]
    fn a_place_inside_a_wait_is_that_wait_and_one_outside_is_none() {
        let text = "(script dormant x\n (ai_place reds)\n (sleep_until (or (<= (ai_living_count reds) 3) (volume_test_objects tv (players)))))";
        assert_eq!(said_at(text, "ai_living_count").as_deref(), Some("3 or fewer of reds, or a player in tv"));
        assert_eq!(said_at(text, "ai_place"), None);
        assert_eq!(waits_for("", 0), None);
    }

    #[test]
    fn a_lines_calls_are_the_ones_that_answer() {
        let text = "(script dormant x\n (ai_place reds)\n (sleep_until\n  (or\n   (<= (ai_living_count reds) 3)\n   (volume_test_objects tv (players)))))";
        let all: Vec<_> = calls(text).into_iter().map(|c| (c.line, c.name, c.args.join(" "))).collect();
        assert_eq!(all, [(4, "ai_living_count".into(), "reds".into()), (5, "volume_test_objects".into(), "tv *".into())]);
        assert_eq!(answer_words("ai_living_count", "5"), "5 alive");
        assert_eq!(answer_words("volume_test_objects", "false"), "empty");
        assert_eq!(answer_words("unit_get_health", "0.5"), "0.5");
    }
}
