//! Search, outline, history and drafts over an invented scenario's scripts.

use super::*;
use crate::app::map_cards_tests::Temp;
use crate::app::scripts::{Loaded, tests::scripted_source};
use crate::app::{Action, App, ScriptAction, ToolKind};

fn open(t: &Temp) -> App {
    let map = scripted_source(&t.0, true);
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(map));
    app.dispatch(Action::SetTool(ToolKind::Scripts));
    app
}

fn loaded(app: &App) -> &Loaded {
    app.scripts_loaded().expect("the scripts read")
}

fn names(l: &Loaded, hits: &[Hit]) -> Vec<String> {
    hits.iter()
        .map(|h| l.entries[h.entry].source.name.clone())
        .collect()
}

#[test]
fn a_name_match_ranks_before_a_source_match_and_says_which_line() {
    let t = Temp::new("scripts-nav-search");
    let app = open(&t);
    let l = loaded(&app);
    // Every definition, in table order.
    let all = search(&l.entries, "  ", Filter::All);
    assert_eq!(names(l, &all), ["count", "helper", "main"]);
    assert!(all.iter().all(|h| h.line.is_none()));
    // `helper` by its name, then `main`, which calls it.
    let hits = search(&l.entries, "HELP", Filter::All);
    assert_eq!(names(l, &hits), ["helper", "main"]);
    assert_eq!(hits[0].line, None);
    let (line, text) = hits[1].line.clone().expect("a source match");
    assert!(text.contains("(helper)"), "{text}");
    let source = &l.entries[hits[1].entry].source.source;
    assert_eq!(source.lines().nth(line).map(str::trim), Some(text.as_str()));
    assert_eq!(
        names(l, &search(&l.entries, "count", Filter::Scripts)),
        ["main"]
    );
    assert_eq!(
        names(l, &search(&l.entries, "count", Filter::Globals)),
        ["count"]
    );
    assert!(search(&l.entries, "nothing of the kind", Filter::All).is_empty());
}

#[test]
fn the_keys_step_through_the_hits_and_stop_at_the_ends() {
    let t = Temp::new("scripts-nav-step");
    let app = open(&t);
    let hits = search(&loaded(&app).entries, "", Filter::All);
    let items: Vec<Item> = hits.iter().map(|h| h.item).collect();
    assert_eq!(step(&hits, None, 1), Some(items[0]));
    assert_eq!(step(&hits, None, -1), Some(items[2]));
    assert_eq!(step(&hits, Some(items[0]), 1), Some(items[1]));
    assert_eq!(step(&hits, Some(items[0]), -1), Some(items[0]));
    assert_eq!(step(&hits, Some(items[2]), 1), Some(items[2]));
    assert_eq!(step(&[], Some(items[0]), 1), None);
}

#[test]
fn a_name_goes_where_its_link_does_in_the_maps_text_and_in_a_draft() {
    let t = Temp::new("scripts-nav-goes");
    let app = open(&t);
    let l = loaded(&app);
    let main = l.entry(Item::Script(1)).unwrap();
    let text = &main.source.source;
    let at = |text: &str, name: &str| text.find(name).unwrap() + 1;
    let link = |name: &str| main.links.iter().position(|k| k.name == name).map(Goes::Link);
    for name in ["helper", "zone", "count"] {
        assert_eq!(goes(l, main, text, at(text, name)), link(name), "{name}");
    }
    assert_eq!(goes(l, main, text, at(text, "startup")), None);
    // Typed over, the offsets are gone and the word is what counts.
    let draft = "(script startup main\n  (begin (helper) (other \"zone\")))";
    assert_eq!(goes(l, main, draft, at(draft, "helper")), link("helper"));
    assert_eq!(goes(l, main, draft, at(draft, "zone")), link("zone"));
    assert_eq!(goes(l, main, draft, at(draft, "other")), None);
    assert_eq!(goes(l, main, draft, draft.find(' ').unwrap()), None);
    assert_eq!(goes(l, main, draft, draft.len() + 4), None);
    // A script the map's text of the entry does not name.
    let helper = l.entry(Item::Script(0)).unwrap();
    assert_eq!(goes(l, helper, "(script static void helper (main))", 29), Some(Goes::Item(Item::Script(1))));
}

#[test]
fn a_new_definition_compiles_and_is_the_one_shown() {
    let t = Temp::new("scripts-nav-new");
    let mut app = open(&t);
    for (kind, name) in [(GLOBAL, "lit"), ("static", "extra"), ("startup", "opening")] {
        let l = loaded(&app);
        assert_eq!(name_refusal(l, kind == GLOBAL, name), None);
        let source = starter(l, kind, name);
        app.dispatch(Action::Script(ScriptAction::Add { source }));
        let l = loaded(&app);
        let on = app.scripts.selected.and_then(|i| l.entry(i)).expect("the new one is shown");
        assert_eq!((on.source.name.as_str(), on.kind.as_str()), (name, kind));
        assert!(name_refusal(l, kind == GLOBAL, name).is_some(), "it is taken");
    }
    let l = loaded(&app);
    for bad in ["", "two words", "a(b", &"x".repeat(32)] {
        assert!(name_refusal(l, false, bad).is_some(), "{bad}");
    }
    assert_eq!(name_refusal(l, true, "helper"), None, "a script has it, no global does");
}

#[test]
fn a_definitions_outline_lists_each_name_once_with_its_first_link() {
    let t = Temp::new("scripts-nav-outline");
    let app = open(&t);
    let l = loaded(&app);
    let main = l.entry(Item::Script(1)).unwrap();
    let outline = references(&main.links);
    let rows: Vec<_> = outline.iter().map(|r| (r.kind, r.count)).collect();
    assert_eq!(rows.iter().map(|r| r.1).sum::<usize>(), main.links.len());
    assert_eq!(outline[0].kind, LinkKind::Script);
    assert_eq!(outline[0].name, "helper");
    for r in &outline {
        assert_eq!(main.links[r.link].name, r.name);
    }
}

#[test]
fn back_returns_through_the_definitions_shown() {
    let (a, b, c) = (Item::Script(0), Item::Script(1), Item::Global(0));
    let mut h = History::default();
    h.note(None);
    h.note(Some(a));
    assert_eq!(h.last(), None);
    h.note(Some(a));
    h.note(Some(b));
    h.note(Some(c));
    assert_eq!(h.back(), Some(b));
    // Showing where Back went adds no step.
    h.note(Some(b));
    assert_eq!(h.back(), Some(a));
    h.note(Some(a));
    assert_eq!(h.back(), None);
}

#[test]
fn a_draft_follows_the_map_until_it_has_changes_of_its_own() {
    let mut d = Draft::new("(a)");
    d.follow("(a)", false);
    assert!(!d.changed() && !d.conflict);
    // Untouched: the map's new version replaces it.
    d.follow("(b)", false);
    assert_eq!(
        (d.text.as_str(), d.base.as_str(), d.conflict),
        ("(b)", "(b)", false)
    );
    // Changed, and the map's version too: the text stays, and says so.
    d.replace("(mine)");
    d.follow("(c)", false);
    assert_eq!((d.text.as_str(), d.conflict), ("(mine)", true));
    d.keep("(c)");
    assert!(d.changed() && !d.conflict);
    d.follow("(d)", false);
    d.take_map("(d)");
    assert_eq!(
        (d.text.as_str(), d.conflict, d.changed()),
        ("(d)", false, false)
    );
}

#[test]
fn a_saved_draft_takes_the_compilers_print_of_it() {
    let mut d = Draft::new("(a)");
    d.replace("(b)  ; a comment");
    d.asked = Some(Asked {
        compile: 1,
        revision: d.revision,
        apply: true,
    });
    d.follow("(b)\n", true);
    assert_eq!(
        (d.text.as_str(), d.conflict, d.changed()),
        ("(b)\n", false, false)
    );
    // Typed past what was saved: a change of the map's is a conflict.
    let mut d = Draft::new("(a)");
    d.replace("(b)");
    d.asked = Some(Asked {
        compile: 1,
        revision: d.revision,
        apply: true,
    });
    d.replace("(b c)");
    d.follow("(b)\n", true);
    assert_eq!((d.text.as_str(), d.conflict), ("(b c)", true));
}

#[test]
fn an_edit_and_a_selection_reach_the_widget_and_a_replaced_draft_forgets_them() {
    let mut d = Draft::new("(a b)");
    d.apply(crate::app::rules_edit::Edit::to("(ab b)".into(), 3));
    assert_eq!(
        (d.text.as_str(), d.revision, d.caret.at, d.caret.reveal),
        ("(ab b)", 1, 3, true)
    );
    assert!(d.caret.edit.is_some() && d.changed());
    d.select(1, 99);
    assert_eq!(d.caret.edit.as_ref().and_then(|e| e.select), Some((1, 6)));
    d.take_map("(c)");
    assert!(d.caret.edit.is_none() && d.caret.at == 0);
}

#[test]
fn project_history_holds_a_draft_until_it_is_saved_or_reverted() {
    let t = Temp::new("scripts-nav-history-drafts");
    let mut app = open(&t);
    let (key, source) = {
        let l = loaded(&app);
        let e = l.entry(Item::Script(0)).unwrap();
        (Key::of(&l.map, e), e.source.source.clone())
    };
    let held = |app: &App| {
        app.history_drafts()
            .iter()
            .any(|t| t.contains("HaloScript"))
    };
    app.scripts
        .drafts
        .borrow_mut()
        .insert(key.clone(), Draft::new(&source));
    assert!(!held(&app), "an untouched draft holds nothing");
    let mine = format!("{source} ; mine");
    app.scripts
        .drafts
        .borrow_mut()
        .get_mut(&key)
        .unwrap()
        .replace(&mine);
    // Hidden behind another tool.
    app.dispatch(Action::SetTool(ToolKind::Scenario));
    assert!(held(&app), "{:?}", app.history_drafts());
    app.scripts
        .drafts
        .borrow_mut()
        .get_mut(&key)
        .unwrap()
        .take_map(&source);
    assert!(!held(&app), "reverted");
    // Sent to be saved, but no compile wrote it.
    {
        let mut drafts = app.scripts.drafts.borrow_mut();
        let d = drafts.get_mut(&key).unwrap();
        d.replace(&mine);
        d.asked = Some(Asked {
            compile: app.scripts.compiles,
            revision: d.revision,
            apply: true,
        });
    }
    app.scripts.compile = None;
    assert!(held(&app), "no compile wrote it");
    // Typed back to what the map has.
    app.scripts
        .drafts
        .borrow_mut()
        .get_mut(&key)
        .unwrap()
        .replace(&source);
    assert!(!held(&app));
    // A draft of a map that is not open is still held.
    let other = Key {
        map: "another".to_owned(),
        ..key
    };
    let mut d = Draft::new("(a)");
    d.replace("(b)");
    app.scripts.drafts.borrow_mut().insert(other, d);
    assert!(held(&app));
}

#[test]
fn a_draft_is_unsaved_only_with_text_the_map_does_not_hold() {
    let mut d = Draft::new("(a)");
    assert!(!d.unsaved(Some("(b)")) && !d.unsaved(None));
    d.replace("(b)");
    assert!(d.unsaved(Some("(a)")) && d.unsaved(None));
    assert!(!d.unsaved(Some("(b)")));
}
