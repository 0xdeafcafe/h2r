//! The outline and the jumps over real scripts.

use super::*;
use crate::app::rules_edit::{RulesEditor, problems};

#[test]
fn the_outline_of_a_builtin_names_its_parts_where_they_are() {
    let text = rules::builtin::SLAYER;
    let all = items(text);
    assert!(all.len() > 2, "{all:?}");
    assert!(all[0].detail.starts_with("rules, version"), "{:?}", all[0]);
    for s in &all {
        assert!(s.range.0 <= s.at && s.at <= s.range.1, "{s:?}");
        assert!(text.is_char_boundary(s.at));
    }
    assert_eq!(matching(&all, " "), (0..all.len()).collect::<Vec<_>>());
    let target = all
        .iter()
        .position(|s| s.depth == 0 && !s.detail.starts_with("rules"))
        .expect("an item");
    let found = matching(&all, &all[target].name.to_uppercase());
    assert!(found.contains(&target));
    assert_eq!(
        best(&all, &all[target].name).map(|i| all[i].name.clone()),
        Some(all[target].name.clone())
    );
    assert!(matching(&all, "no such symbol anywhere").is_empty());
    // Inside an item the path names it; the header is not part of it.
    assert_eq!(
        path(&all, all[target].range.0).first(),
        Some(&all[target].name.as_str())
    );
    assert!(path(&all, 0).is_empty());
}

#[test]
fn a_member_is_found_with_the_item_it_is_under() {
    let item = |name: &str, depth, range| Item {
        name: name.into(),
        detail: String::new(),
        depth,
        at: 0,
        range,
    };
    let all = vec![
        item("a", 0, (0, 10)),
        item("Colour", 0, (20, 40)),
        item("red", 1, (25, 28)),
    ];
    assert_eq!(matching(&all, "red"), [1, 2]);
    assert_eq!(best(&all, "red"), Some(2));
    assert_eq!(path(&all, 26), ["Colour", "red"]);
    assert_eq!(path(&all, 35), ["Colour"]);
}

#[test]
fn problems_are_stepped_through_in_text_order_and_round() {
    let text = "rules \"x\" 1\ntype slayer\n\non kill(victim, killer) {\n    score(victim, nope)\n    score(killer, also)\n}\n";
    let rows = problems(text, &rules::ide::diagnostics(text));
    let mut at: Vec<usize> = rows.iter().map(|p| p.at).collect();
    at.sort_unstable();
    at.dedup();
    assert!(at.len() >= 2, "{rows:?}");
    assert_eq!(next_problem(&rows, 0, false), Some(at[0]));
    assert_eq!(next_problem(&rows, at[0], false), Some(at[1]));
    assert_eq!(next_problem(&rows, *at.last().unwrap(), false), Some(at[0]));
    assert_eq!(next_problem(&rows, at[0], true), at.last().copied());
    assert_eq!(next_problem(&rows, at[1], true), Some(at[0]));
    assert_eq!(next_problem(&[], 0, false), None);
}

#[test]
fn a_jump_reveals_its_line_and_back_returns() {
    let mut r = RulesEditor::default();
    r.cursor = 3;
    r.jump(20);
    assert_eq!((r.cursor, r.want_cursor, r.reveal), (20, Some(20), true));
    assert!(r.can_jump_back());
    r.jump(20);
    assert!(r.jump_back());
    assert_eq!((r.cursor, r.want_cursor), (3, Some(3)));
    assert!(!r.jump_back());
    // Past the end: clamped to the text.
    r.jump(usize::MAX);
    assert_eq!(r.cursor, r.text.len());
    // Another script has nowhere to go back to.
    r.new_blank();
    assert!(!r.can_jump_back());
}
