use content::package::{MapScope, Maps};

use super::*;
use crate::app::graph::tests::Temp;
use crate::app::package_doc;
use crate::app::patch_store::tests::{TAG, guarded, names, tree};

/// Unsorted with a change for every level and one for Lockout, and `br`,
/// which loads after it, with one for the same field on Lockout.
fn app(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    tree(&app.tags_root());
    app.start_index();
    app.wait_index();
    package_doc::new(&app.data_root(), "br", "Reach BR").unwrap();
    app.patches_write(SCRATCH, &[guarded("p-0001", Maps::default()), guarded("p-0002", names(&["lockout"]))]).unwrap();
    app.patches_write("br", &[guarded("p-0001", names(&["lockout"]))]).unwrap();
    app
}

fn key(id: &str) -> RowKey {
    RowKey::Patch(id.into())
}

#[test]
fn a_change_has_its_values_its_levels_and_who_else_sets_it() {
    let t = Temp::new("changes-held");
    let mut app = app(&t);
    app.changes_show(SCRATCH).unwrap();
    let held = app.changes_held();
    assert_eq!(held.parts.len(), 1);
    assert_eq!(held.parts[0].tag, TAG);
    let [every, lockout] = &held.parts[0].saved[..] else { panic!("two changes") };
    assert_eq!((every.levels.as_str(), lockout.levels.as_str()), ("every level", "lockout"));
    assert_eq!((lockout.lines[0].game.as_deref(), lockout.lines[0].package.as_deref()), (Some("8.0"), Some("10.0")));
    // The campaign's levels hold 6.0, and the change was made for 8.0.
    let skipped: Vec<&str> = every.skipped.iter().map(|(map, _)| map.as_str()).collect();
    assert_eq!(skipped, ["05a", "05b"]);
    assert!(lockout.skipped.is_empty());
    let [over] = &lockout.over[..] else { panic!("both packages set the field on Lockout") };
    assert_eq!((over.package.as_str(), over.field.as_str()), ("Reach BR", "Damage lower bound"));
    app.changes_show("br").unwrap();
    let theirs = app.changes_held();
    assert!(theirs.parts[0].saved[0].over.iter().all(|o| o.wins != over.wins), "one of them wins");
}

#[test]
fn a_thing_is_picked_with_all_of_its_changes() {
    let mut page = ChangesPage::default();
    page.pick_set(&[key("p-0001"), key("p-0002")]);
    assert_eq!((page.picked().len(), page.lead()), (2, Some(&key("p-0001"))));
    page.pick_set_also(&[key("p-0002"), key("p-0003")]);
    assert_eq!(page.picked().len(), 3, "one of them was not picked yet");
    page.pick_set_also(&[key("p-0002"), key("p-0003")]);
    assert_eq!(page.picked().iter().cloned().collect::<Vec<_>>(), [key("p-0001")]);
    page.pick_set(&[key("p-0004")]);
    assert_eq!(page.picked().len(), 1);
    page.pick_set(&[]);
    assert!(page.picked().is_empty() && page.lead().is_none());
}

/// What History draws of a package is what the package holds: a value taken
/// out leaves the others, and is an entry of its own.
#[test]
fn a_value_of_a_thing_goes_alone_and_can_come_back() {
    let t = Temp::new("changes-things");
    let mut app = app(&t);
    app.changes_show(SCRATCH).unwrap();
    app.holds_follow();
    assert_eq!(app.past.holds.things().len(), 1);
    let rev = app.past.holds.rev();
    app.holds_follow();
    assert_eq!(app.past.holds.rev(), rev, "nothing changed");
    app.changes_page.pick(Some(key("p-0002")));
    assert_eq!(app.changes_front(), Some(0));
    let id = app.past.holds.things()[0].thing.values[1].id.clone();
    assert_eq!(id, "p-0002/0");
    app.holds_undo(&id).unwrap();
    app.holds_follow();
    assert_eq!(app.past.holds.things()[0].thing.values.len(), 1);
    let last = app.change_list(SCRATCH).unwrap().last().unwrap().id.clone();
    app.change_revert(SCRATCH, &last).unwrap();
    app.holds_follow();
    assert_eq!(app.past.holds.things()[0].thing.values.len(), 2);
}

#[test]
fn a_package_shows_what_was_done_to_it_in_history() {
    let t = Temp::new("changes-past");
    let mut app = app(&t);
    app.changes_past("br");
    assert_eq!(app.past.page.filter.package.as_deref(), Some("Reach BR"));
}

#[test]
fn the_search_keeps_a_whole_tag_by_its_name_and_a_change_by_its_level() {
    let t = Temp::new("changes-found");
    let mut app = app(&t);
    app.changes_show(SCRATCH).unwrap();
    let held = app.changes_held();
    let count = |find: &str| held.found(find).keys().len();
    assert_eq!(count(""), 2);
    assert_eq!(count("invented"), 2, "the tag's path");
    assert_eq!(count("LOCKOUT"), 1);
    assert_eq!(count("damage lower"), 2);
    assert_eq!(count("nothing"), 0);
}

#[test]
fn what_is_picked_is_let_go_with_its_package_and_with_the_change() {
    let t = Temp::new("changes-pick");
    let mut app = app(&t);
    app.changes_show(SCRATCH).unwrap();
    let all = app.changes_held().keys();
    let page = &mut app.changes_page;
    page.pick(Some(all[0].clone()));
    page.pick_to(all[1].clone(), &all);
    assert_eq!(page.picked().len(), 2);
    assert_eq!(page.lead(), Some(&all[0]), "Shift picks from the last one picked");
    page.pick_also(all[0].clone());
    assert_eq!(page.lead(), Some(&all[1]));
    app.revert_rows(SCRATCH, &[key("p-0002")]).unwrap();
    app.changes_held();
    assert!(app.changes_page.picked().is_empty(), "it is gone");
    app.changes_page.pick(Some(key("p-0001")));
    app.changes_show("br").unwrap();
    assert!(app.changes_page.lead().is_none(), "the other package's p-0001 is another change");
    assert!(app.changes_show("none").is_err());
}

#[test]
fn an_address_shows_its_package_and_its_lens_the_entry_once() {
    let t = Temp::new("changes-address");
    let mut app = app(&t);
    app.open_page("packages").unwrap();
    app.changes_follow();
    assert_eq!((app.changes_package().as_str(), app.changes_page.view), (SCRATCH, View::Changes));
    app.open_change("br", "c-0001");
    assert_eq!((app.changes_package().as_str(), app.changes_page.view), ("br", View::History));
    assert_eq!(app.changes_entry().unwrap().change.id, "c-0001");
    app.changes_page.view = View::Levels;
    app.changes_follow();
    assert_eq!(app.changes_page.view, View::Levels, "it is followed once");
    app.open_change("br", "c-0001");
    assert_eq!(app.changes_page.view, View::History, "asked for again, it opens again");
    app.changes_show(SCRATCH).unwrap();
    app.changes_follow();
    assert_eq!(app.changes_package(), SCRATCH, "the address goes along");
}

#[test]
fn the_history_is_newest_first_and_narrows_to_who_made_it() {
    let t = Temp::new("changes-by");
    let mut app = app(&t);
    app.changes_show("br").unwrap();
    crate::app::package_journal::as_by("chat", || app.patches_write("br", &[guarded("p-0001", Maps::Scope(MapScope::Multiplayer))])).unwrap();
    let ids = |app: &mut App| -> Vec<String> {
        let all = app.changes_history();
        let all = all.as_ref().as_ref().unwrap();
        app.changes_entries().iter().map(|n| all[*n].change.id.clone()).collect()
    };
    assert_eq!(ids(&mut app), ["c-0002", "c-0001"]);
    app.changes_page.by = By::Agents;
    assert_eq!(ids(&mut app), ["c-0002"]);
    app.changes_page.by = By::You;
    assert_eq!(ids(&mut app), ["c-0001"]);
    app.changes_page.find = "no such thing".into();
    assert!(ids(&mut app).is_empty());
    app.changes_enter("c-0002");
    let entry = app.changes_entry().unwrap();
    let rows = app.changes_diff(&entry.change);
    assert!(!rows.is_empty(), "what it did");
    assert_eq!(entry.levels, "lockout, multiplayer levels", "where it was and where it went");
}

#[test]
fn a_change_opens_its_tag_on_a_level_that_has_it() {
    let t = Temp::new("changes-opens");
    let mut app = app(&t);
    app.changes_show(SCRATCH).unwrap();
    let opened = |app: &mut App, id: &str| match &app.changes_opens(&key(id))[..] {
        [Action::OpenAsset { asset, map }] => (asset.clone(), map.clone()),
        _ => panic!("it opens the tag"),
    };
    assert_eq!(opened(&mut app, "p-0001"), (format!("tag:{TAG}"), None));
    assert_eq!(opened(&mut app, "p-0002").1.as_deref(), Some("lockout"));
    app.set_loaded_map("lockout");
    assert_eq!(opened(&mut app, "p-0002").1, None, "it is open");
}
