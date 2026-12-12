//! Completion, insertion, colour and problems over an invented scenario's
//! scripts.

use super::*;
use crate::app::external::context;
use crate::app::map_cards_tests::Temp;
use crate::app::scripts::tests::scripted_source;
use crate::app::{Action, App, ToolKind};

fn open(t: &Temp) -> App {
    let map = scripted_source(&t.0, true);
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(map));
    app.dispatch(Action::SetTool(ToolKind::Scripts));
    app
}

fn main_key(l: &Loaded) -> Key {
    Key::of(&l.map, l.entry(Item::Script(1)).unwrap())
}

#[test]
fn a_draft_resolves_the_maps_other_definitions_and_completes_them() {
    let t = Temp::new("scripts-code-complete");
    let app = open(&t);
    let l = app.scripts_loaded().unwrap();
    let language = Language::new(context(l, app.session.scenario()));
    let ahead = language.declarations(l, &main_key(l));
    assert!(
        ahead.contains(" helper ") && ahead.contains(" count "),
        "{ahead}"
    );
    assert!(!ahead.contains(" main "), "{ahead}");

    // The map's own source of the drafted definition checks clean.
    let text = &l.entry(Item::Script(1)).unwrap().source.source;
    let analysis = language.source(&ahead, text).analyse();
    let errors: Vec<_> = analysis
        .problems
        .iter()
        .filter(|p| p.severity == "error")
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(!analysis.spans.is_empty());
    assert!(analysis.spans.iter().all(|s| s.line < text.lines().count()));

    // An unfinished call, completed with another definition's name.
    let draft = "(script startup void main\n  (hel";
    let source = language.source(&ahead, draft);
    let menu = source
        .menu(draft.len(), Some('l'), None)
        .expect("completions");
    let pick = menu
        .choices
        .iter()
        .find(|c| c.label == "helper")
        .expect("helper");
    assert_eq!(pick.edit.text, "(script startup void main\n  (helper");
    assert_eq!(pick.edit.cursor, pick.edit.text.len());
    // A space or a closing parenthesis closes the list.
    assert!(source.menu(draft.len(), Some(')'), Some(&menu)).is_none());
    assert!(source.menu(draft.len(), Some(' '), Some(&menu)).is_none());

    // A problem of the draft is placed in the draft, not after the headers.
    let wrong = "(script static void helper\n  (no_such_call))\n";
    let analysis = language.source(&ahead, wrong).analyse();
    let p = analysis.problems.first().expect("a problem");
    assert_eq!(p.line, 2);
    assert!(wrong[p.start..p.end].contains("no_such_call"), "{p:?}");
}

#[test]
fn insert_offers_scripts_globals_builtins_and_names() {
    let t = Temp::new("scripts-code-insert");
    let app = open(&t);
    let l = app.scripts_loaded().unwrap();
    let language = Language::new(context(l, app.session.scenario()));
    let labels = |q: &str| {
        language
            .insertions(l, q)
            .into_iter()
            .map(|i| i.label)
            .collect::<Vec<_>>()
    };
    assert!(labels("HELP").contains(&"helper".to_owned()));
    assert!(labels("count").contains(&"count".to_owned()));
    assert!(labels("door").contains(&"door".to_owned()));
    assert!(
        labels("invented_")
            .iter()
            .any(|n| n.starts_with("invented_"))
    );
    assert!(labels("nothing of the kind").is_empty());
}

#[test]
fn a_snippet_replaces_the_word_and_selects_its_first_argument() {
    let e = insert("(a\n  sle", 8, "(sleep <short>)");
    assert_eq!(e.text, "(a\n  (sleep <short>)");
    assert_eq!(e.select.map(|(a, b)| &e.text[a..b]), Some("<short>"));
    // After a `(` already typed, and before its `)`: no second pair.
    let e = insert("(sle)", 4, "(sleep <short>)");
    assert_eq!(e.text, "(sleep <short>)");
    // Against a word that ended, a space keeps them apart.
    let e = insert("\"x\"", 3, "door");
    assert_eq!(e.text, "\"x\" door");
    assert_eq!((e.cursor, e.select), (e.text.len(), None));
    // Inside a multi-byte character: the cursor backs up.
    assert_eq!(insert("é", 1, "a").text, "aé");
    assert_eq!(word_start("(ab cd", 6), 4);
    assert_eq!(word_start("(", 1), 1);
}

#[test]
fn a_lines_runs_cover_it_once_with_links_over_tokens() {
    let span = |start, end| Span {
        line: 0,
        start,
        end,
        kind: TokenKind::Function,
    };
    // The line is bytes 10..20; a link at 13..16 sits on a token.
    let runs = runs((10, 20), &[(2, 4), (13, 16)], &[span(0, 2), span(3, 6)]);
    let shape: Vec<_> = runs
        .iter()
        .map(|r| (r.start, r.end, r.link, r.colour.is_some()))
        .collect();
    assert_eq!(
        shape,
        [
            (10, 12, None, true),
            (12, 13, None, false),
            (13, 16, Some(1), false),
            (16, 20, None, false),
        ]
    );
}
