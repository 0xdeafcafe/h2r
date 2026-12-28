//! A change to several scripts as one step: Replace all over the texts, and
//! another name for a script and for a global. Invented map and executable,
//! no game data.
use std::ops::Range;

use super::*;
use crate::app::map_cards_tests::Temp;
use crate::app::scripts::tests as scripts;
use crate::app::{Action, App, ToolKind};

fn open(t: &Temp) -> App {
    let map = scripts::scripted_source(&t.0, true);
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(map));
    app.dispatch(Action::SetTool(ToolKind::Scripts));
    app.sync_scripts();
    app
}

/// The same level with one order, which runs `helper` as it is taken.
fn open_with_order(t: &Temp) -> App {
    use scenario_edit::fixture::{META, SCNR, put, sfile};
    const ORDER: usize = 0x900;
    let map = scripts::scripted_source(&t.0, true);
    let mut b = std::fs::read(&map).unwrap();
    put(&mut b, sfile(0x240), 1);
    put(&mut b, sfile(0x244), META + (SCNR + ORDER) as u32);
    let order = sfile(ORDER);
    b[order..order + 0x7c].fill(0);
    b[order..order + 7].copy_from_slice(b"advance");
    b[order + 0x2c..order + 0x32].copy_from_slice(b"helper");
    std::fs::write(&map, b).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(map));
    app.dispatch(Action::SetTool(ToolKind::Scripts));
    app.sync_scripts();
    app
}

fn key(app: &App, name: &str) -> Key {
    let l = app.scripts_loaded().unwrap();
    Key::of(&l.map, l.entries.iter().find(|e| e.source.name == name).unwrap())
}

/// What stands on the page for `name`: its text, else the level's.
fn text(app: &App, name: &str) -> Option<String> {
    let l = app.scripts_loaded().unwrap();
    let entry = l.entries.iter().find(|e| e.source.name == name)?;
    let drafts = app.scripts.drafts.borrow();
    Some(drafts.get(&Key::of(&l.map, entry)).map_or_else(|| entry.source.source.clone(), |d| d.text.clone()))
}

fn source(app: &App, name: &str) -> Option<String> {
    app.scripts_loaded().unwrap().entries.iter().find(|e| e.source.name == name).map(|e| e.source.source.clone())
}

fn found(text: &str, word: &str) -> Vec<Range<usize>> {
    text.match_indices(word).map(|(at, _)| at..at + word.len()).collect()
}

fn write(app: &App, name: &str, words: &str) {
    let key = key(app, name);
    let mut draft = Draft::new(&source(app, name).unwrap());
    words.clone_into(&mut draft.text);
    app.scripts.drafts.borrow_mut().insert(key, draft);
}

#[test]
fn replace_all_is_one_step_over_every_text() {
    let t = Temp::new("replace-many");
    let mut app = open(&t);
    let was = [text(&app, "helper").unwrap(), text(&app, "main").unwrap()];
    let edits = ["helper", "main"].map(|name| {
        let places = found(&text(&app, name).unwrap(), "invented_");
        (key(&app, name), places.into_iter().map(|r| (r, "made_".to_owned())).collect::<Edits>())
    });
    let places = edits.iter().map(|(_, e)| e.len()).sum();
    let reach = app.scripts_replace(edits.into(), "replace invented_".to_owned()).unwrap();
    assert_eq!(reach, Reach { places, scripts: 2, ..Reach::default() });
    let now = was.clone().map(|text| text.replace("invented_", "made_"));
    assert_eq!([text(&app, "helper").unwrap(), text(&app, "main").unwrap()], now);
    assert_eq!(app.scripts.edit.as_ref().unwrap().titles(false).next(), Some("replace invented_"));

    assert!(app.script_step(false).unwrap());
    assert_eq!([text(&app, "helper").unwrap(), text(&app, "main").unwrap()], was);
    assert!(!app.session.is_dirty());
    assert!(app.script_step(true).unwrap());
    assert_eq!([text(&app, "helper").unwrap(), text(&app, "main").unwrap()], now);
}

#[test]
fn a_step_over_a_text_changed_since_says_which_text() {
    let t = Temp::new("replace-changed");
    let mut app = open(&t);
    let places = found(&text(&app, "helper").unwrap(), "door");
    let edits = vec![(key(&app, "helper"), places.into_iter().map(|r| (r, "gate".to_owned())).collect())];
    app.scripts_replace(edits, "replace door".to_owned()).unwrap();
    app.scripts.drafts.borrow_mut().get_mut(&key(&app, "helper")).unwrap().text.push_str("\n; mine");
    let why = format!("{:?}", app.script_step(false).unwrap_err());
    assert!(why.contains("helper"), "{why}");
    assert!(text(&app, "helper").unwrap().ends_with("; mine"));
}

#[test]
fn a_script_takes_another_name_with_every_use_and_undo_gives_it_back() {
    let t = Temp::new("rename-script");
    let mut app = open(&t);
    let item = app.scripts_loaded().unwrap().find("helper").unwrap();
    // A text being written keeps what was written in it.
    let mine = format!("{}\n; helper is mine", source(&app, "main").unwrap());
    write(&app, "main", &mine);
    assert_eq!(app.preview_definition_rename(item, "assist"), Ok(Reach { places: 1, scripts: 1, ..Reach::default() }));
    assert!(app.preview_definition_rename(item, "main").is_err(), "another script has that name");
    app.rename_definition(item, "assist").unwrap();
    assert_eq!(source(&app, "helper"), None);
    assert!(source(&app, "main").unwrap().contains("(assist)"));
    let now = text(&app, "main").unwrap();
    assert!(now.contains("(assist)") && now.ends_with("; helper is mine"), "{now}");

    assert!(app.script_step(false).unwrap());
    assert_eq!(source(&app, "assist"), None);
    assert_eq!(text(&app, "main").unwrap(), mine);
    assert!(app.script_step(true).unwrap());
    assert_eq!(text(&app, "main").unwrap(), now);
}

#[test]
fn a_global_takes_another_name_where_it_is_read() {
    let t = Temp::new("rename-global");
    let mut app = open(&t);
    let item = app.scripts_loaded().unwrap().find("count").unwrap();
    assert_eq!(app.rename_definition(item, "waves").unwrap(), Reach { places: 1, scripts: 1, ..Reach::default() });
    assert!(source(&app, "waves").unwrap().contains("waves"));
    assert!(source(&app, "main").unwrap().contains("waves"));
    assert!(app.script_step(false).unwrap());
    assert!(source(&app, "main").unwrap().contains("count"));
}

#[test]
fn an_order_takes_its_scripts_new_name_in_the_same_step() {
    let t = Temp::new("rename-in-level");
    let mut app = open_with_order(&t);
    let runs = |app: &App, name: &str| app.session.encounters().unwrap().now.script_uses(name).orders;
    let item = app.scripts_loaded().unwrap().find("helper").unwrap();
    let mine = format!("{}\n; helper is mine", source(&app, "main").unwrap());
    write(&app, "main", &mine);
    let reach = Reach { places: 1, scripts: 1, level: ScriptUses { orders: 1, ..ScriptUses::default() } };
    assert_eq!(app.preview_definition_rename(item, "assist"), Ok(reach));
    assert_eq!(runs(&app, "helper"), 1, "looking changes nothing");
    assert_eq!(app.rename_definition(item, "assist"), Ok(reach));
    let renamed = |app: &App| {
        assert_eq!([runs(app, "helper"), runs(app, "assist")], [0, 1]);
        assert_eq!(source(app, "helper"), None);
        assert!(text(app, "main").unwrap().contains("(assist)"));
    };
    let as_it_was = |app: &App| {
        assert_eq!([runs(app, "helper"), runs(app, "assist")], [1, 0]);
        assert_eq!(source(app, "assist"), None);
        assert_eq!(text(app, "main").unwrap(), mine);
    };
    renamed(&app);
    // From the scripts' page, and from the level's.
    assert!(app.script_step(false).unwrap());
    as_it_was(&app);
    assert!(app.script_step(true).unwrap());
    renamed(&app);
    assert!(app.map_step(true));
    as_it_was(&app);
    assert!(app.map_step(false));
    renamed(&app);

    // Written in since, it is left as it is and says so.
    write(&app, "main", "; other");
    app.script_step(false).unwrap();
    assert_eq!(runs(&app, "assist"), 1);
}
