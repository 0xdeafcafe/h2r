//! Edits go to the edit target at Save (docs/apps/studio/editor-tags.md, "The
//! document"): the window's field row and `tag.set` save the same patch
//! (`patches.yaml`, scoped to the open level); until Save a change is the
//! draft's, kept in a recovery file; Save is verified by the build's
//! receipt; a fresh open reads Saved (the packages' patches). A curve, a
//! flag with an unnamed bit, bytes no field names and a list's adds, moves
//! and removes save and open again. Over the Tags tool's invented weapon,
//! no game data.

use std::path::{Path, PathBuf};

use super::*;
use crate::app::tag_tests::{app as tags_app, weap_id};
use crate::app::package_doc;

fn weap_ref(app: &App) -> String {
    let t = app.tags.tag(weap_id()).unwrap();
    format!("weap:{}", t.name)
}

/// An app with the weapon open, edits going to the target, and package
/// `mine` as the target when `with_target`.
fn open(t: &Temp, with_target: bool) -> App {
    let (mut app, _, _) = tags_app(&t.0);
    app.edits_to_target();
    if with_target {
        let data = app.data_root();
        package_doc::new(&data, "mine", "Mine").unwrap();
        package_doc::edit_target(&data, Some("mine"), false).unwrap();
    }
    app
}

fn edits_path(app: &App) -> PathBuf {
    app.data_root().join("packages/mine/patches.yaml")
}

/// The window's field row writing a float: bytes at the field's address.
fn window_set_speed(app: &mut App, v: f32) {
    let at = app.tags.tag(weap_id()).unwrap().address;
    app.dispatch(crate::fields::write_action(
        weap_id(),
        at,
        v.to_le_bytes().to_vec(),
        "speed",
    ));
    app.dispatch(Action::Tag(crate::app::TagAction::Seal));
}

fn api_set_speed(app: &mut App, v: f64) -> Reply {
    let tag = weap_ref(app);
    Api::new().call(
        app,
        m::TAG_SET,
        json!({"tag": tag, "path": "speed", "value": v}),
    )
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}


/// Save, as File > Save on the map does.
fn save(app: &mut App) {
    app.dispatch(Action::Save);
}

/// Close the map's tags and open them again: the disc, with what the
/// enabled packages give the map folded into Saved.
fn reopen(app: &mut App) {
    app.tags.for_rev = None;
    app.sync_tags();
}

/// The unsaved changes the Changes account counts.
fn unsaved(app: &mut App) -> usize {
    crate::app::tag_changes::Counts::of(&app.tag_records(None, false)).not_clean()
}

fn said(app: &App) -> String {
    app.status().map(|s| s.text().to_owned()).unwrap_or_default()
}

#[test]
fn a_field_set_in_the_window_and_by_tag_set_write_the_same_patch() {
    let (ta, tb) = (Temp::new("edit-window"), Temp::new("edit-api"));
    let mut window = open(&ta, true);
    let mut apiapp = open(&tb, true);
    window_set_speed(&mut window, 4.0);
    api_set_speed(&mut apiapp, 4.0).unwrap();
    // Until Save the change is the draft's: the package has none, the
    // recovery file has the line.
    assert!(!edits_path(&window).exists());
    let draft = read(&crate::app::edit_target::draft_file(&window.data_root(), "example"));
    assert!(draft.contains("speed"), "{draft}");
    assert_eq!(unsaved(&mut window), 1);
    save(&mut window);
    save(&mut apiapp);
    assert_eq!(unsaved(&mut window), 0);
    assert!(!crate::app::edit_target::draft_file(&window.data_root(), "example").exists());

    let (a, b) = (read(&edits_path(&window)), read(&edits_path(&apiapp)));
    assert!(!a.is_empty(), "the window's edit wrote a patch");
    assert_eq!(a, b);
    let list = ::workspace::patches::parse(&a).unwrap();
    assert_eq!(list.len(), 1);
    let patch = &list[0];
    assert_eq!(patch.id, "p-0001");
    assert_eq!(patch.tag, weap_ref(&window));
    // An edit made in an open level is that level's: the scope is on the patch.
    assert_eq!(patch.maps, ::content::package::Maps::Names(vec!["example".into()]));
    assert!(patch.on);
    assert_eq!(patch.set.len(), 1);
    assert_eq!(patch.set[0].path, "speed");
    assert_eq!(patch.set[0].value.as_f64(), Some(4.0));
    let r = window.save_receipt().unwrap();
    assert_eq!((r.applied, r.clean()), (1, true), "{r:?}");

    // The package holds it as an `edits` item for the map, locked.
    let pkg = package_doc::read(&window.data_root(), "mine").unwrap();
    assert_eq!(pkg["items"][0]["kind"], "edits");
    assert_eq!(pkg["items"][0]["source"], "patches/p-0001.yaml");
}

/// An undo after a Save is a change of the draft again: the field is the
/// disc's value, so the next Save takes the patch out.
#[test]
fn an_undo_after_a_save_takes_the_patch_out_at_the_next_save() {
    let t = Temp::new("edit-undo");
    let mut app = open(&t, true);
    api_set_speed(&mut app, 9.0).unwrap();
    save(&mut app);
    assert!(read(&edits_path(&app)).contains("speed"));

    app.dispatch(Action::Undo);
    assert!(read(&edits_path(&app)).contains("speed"), "Undo changes the draft only");
    assert_eq!(unsaved(&mut app), 1);
    save(&mut app);
    assert!(!edits_path(&app).exists(), "the file goes with its last patch");
    assert!(!app.data_root().join("packages/mine/patches/p-0001.yaml").exists());
    let pkg = package_doc::read(&app.data_root(), "mine").unwrap();
    assert_eq!(pkg["items"].as_array().unwrap().len(), 0);

    app.dispatch(Action::Redo);
    save(&mut app);
    assert!(read(&edits_path(&app)).contains("speed"));
}

#[test]
fn field_patch_add_preserves_each_scope_without_an_edit_target() {
    let t = Temp::new("edit-field-package");
    let mut app = open(&t, false);
    let mut api = Api::new();
    let tag = weap_ref(&app);
    let mut params = json!({"tag": tag, "path": "speed", "id": "mine", "maps": "all"});
    window_set_speed(&mut app, 4.0);
    assert!(app.edits.picker.is_none());
    assert!(app.edit_target().is_none());

    params["name"] = json!("Mine");
    let first = call(&mut api, &mut app, m::PACKAGE_PATCH_ADD, params.clone());
    params.as_object_mut().unwrap().remove("name");
    api_set_speed(&mut app, 8.0).unwrap();
    let revised = call(&mut api, &mut app, m::PACKAGE_PATCH_ADD, params.clone());
    assert_eq!(first, revised);
    params["maps"] = json!(["Other", "example"]);
    let second = call(&mut api, &mut app, m::PACKAGE_PATCH_ADD, params.clone());
    assert_ne!(first["source"], second["source"]);
    params["maps"] = json!(["EXAMPLE", "other", "other"]);
    assert_eq!(second, call(&mut api, &mut app, m::PACKAGE_PATCH_ADD, params.clone()));

    let dir = app.data_root().join("packages/mine");
    let pkg = ::workspace::Loaded::from_dir(&dir).unwrap();
    assert_eq!(::workspace::read_lock(&dir).unwrap().unwrap(), pkg.package.lock);
    assert_eq!(pkg.package.manifest.items.len(), 2);
    for (index, maps) in [json!("all"), json!(["example", "other"])].into_iter().enumerate() {
        let item = &pkg.package.manifest.items[index];
        assert_eq!(serde_json::to_value(&item.maps).unwrap(), maps);
        assert_eq!(item.tag.as_deref(), Some(tag.as_str()));
        let text = read(&dir.join(item.source.as_ref().unwrap()));
        let lines = ::workspace::parse_edits(&text).unwrap();
        assert_eq!(lines[0].0.set[0].value.as_f64(), Some(8.0));
    }
    assert!(app.edit_target().is_none());
    assert!(!edits_path(&app).exists());

    params["name"] = json!("Refused");
    params["id"] = json!("refused");
    params["path"] = json!("no-such-field");
    assert_eq!(code_of(api.call(&mut app, m::PACKAGE_PATCH_ADD, params.clone())), code::REFUSED);
    params["path"] = json!("speed");
    params["maps"] = json!([]);
    assert_eq!(code_of(api.call(&mut app, m::PACKAGE_PATCH_ADD, params)), code::INVALID_PARAMS);
    assert!(!app.data_root().join("packages/refused").exists());
}

#[test]
fn an_edit_with_no_write_target_saves_to_scratch_and_asks_nothing() {
    let t = Temp::new("scratch-target");
    let mut app = open(&t, false);
    assert!(app.edit_refusal().is_none());
    assert_eq!(app.patch_package(None), "scratch");
    window_set_speed(&mut app, 4.0);
    assert!(app.edits.picker.is_none(), "nothing was asked");
    save(&mut app);
    assert!(app.edits.picker.is_none(), "Save asked nothing either");
    assert!(app.edit_target().is_none());
    let scratch = app.data_root().join("packages/scratch/patches.yaml");
    let list = ::workspace::patches::parse(&read(&scratch)).unwrap();
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].tag, weap_ref(&app));
    // The guard: the value the disc holds, so a map that holds another keeps it.
    assert!(list[0].set[0].from.is_some(), "{:?}", list[0].set[0]);
    assert_eq!(list[0].set[0].value.as_f64(), Some(4.0));
    // The API's edit goes the same way, into the same patch.
    api_set_speed(&mut app, 6.0).unwrap();
    save(&mut app);
    let list = ::workspace::patches::parse(&read(&scratch)).unwrap();
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].set[0].value.as_f64(), Some(6.0));
    assert!(list[0].set[0].from.is_some());
}

#[test]
fn patches_of_tags_this_session_has_not_changed_stay() {
    use ::workspace::patches::Patch;
    let t = Temp::new("edit-keep");
    let mut app = open(&t, true);
    let line = ::workspace::SetLine::from_json("speed", &json!(1.0)).unwrap();
    let other = Patch::set(
        "p-0001",
        "weap:invented\\other",
        ::content::package::Maps::Names(vec!["example".into()]),
        line,
    );
    app.patches_write("mine", &[other]).unwrap();
    api_set_speed(&mut app, 4.0).unwrap();
    save(&mut app);
    let text = read(&edits_path(&app));
    let list = ::workspace::patches::parse(&text).unwrap();
    let tags: Vec<&str> = list.iter().map(|p| p.tag.as_str()).collect();
    assert_eq!(tags.len(), 2, "{text}");
    assert!(tags.contains(&"weap:invented\\other"));
    assert!(tags.contains(&weap_ref(&app).as_str()));
    assert_eq!(list[1].id, "p-0002");
}

/// Choosing another package before Save moves nothing: the draft stays
/// the draft (the unsaved count is the same), the switch writes no
/// package, and Save files it in the package chosen then, beside what
/// that package had.
#[test]
fn a_package_chosen_before_save_gets_the_whole_draft() {
    use ::workspace::patches::{Patch, parse};
    let t = Temp::new("edit-switch");
    let mut app = open(&t, true);
    api_set_speed(&mut app, 4.0).unwrap();
    assert_eq!(unsaved(&mut app), 1);
    // Package `other` already sets another field of the same tag, on
    // another map.
    let data = app.data_root();
    package_doc::new(&data, "other", "Other").unwrap();
    let mode = ::workspace::SetLine::from_json("mode", &json!("on")).unwrap();
    let there = ::content::package::Maps::Names(vec!["lockout".into()]);
    app.patches_write("other", &[Patch::set("p-0001", &weap_ref(&app), there, mode)]).unwrap();
    let other = |app: &App| parse(&read(&app.data_root().join("packages/other/patches.yaml"))).unwrap();
    let paths = |list: &[Patch]| -> Vec<String> {
        list.iter().flat_map(|p| p.set.iter().map(|l| l.path.clone())).collect()
    };

    app.dispatch(Action::ChooseEditTarget(crate::app::EditChoice::Existing("other".into())));
    assert_eq!(app.edit_target().as_deref(), Some("other"));
    assert_eq!(paths(&other(&app)), ["mode"], "the switch wrote nothing");
    assert!(!edits_path(&app).exists());
    assert_eq!(unsaved(&mut app), 1, "the draft is the same after the switch");

    save(&mut app);
    let list = other(&app);
    assert_eq!(paths(&list), ["mode", "speed"]);
    assert_eq!(list[1].set[0].value.as_f64(), Some(4.0));
    assert!(!edits_path(&app).exists(), "mine got nothing");
    assert_eq!(unsaved(&mut app), 0);
    let s = said(&app);
    assert!(s.contains("saved 1 tag edit in other"), "{s}");
}

/// A Save whose package's build does not apply a line (here an earlier
/// patch holding the field is off) names it as not saved, keeps it in the
/// draft, and leaves the map unsaved.
#[test]
fn save_names_an_edit_the_package_does_not_apply() {
    let t = Temp::new("edit-not-applied");
    let mut app = open(&t, true);
    let line = ::workspace::SetLine::from_json("speed", &json!(3.0)).unwrap();
    let here = ::content::package::Maps::Names(vec!["example".into()]);
    let mut off = ::workspace::patches::Patch::set("p-0001", &weap_ref(&app), here, line);
    off.on = false;
    app.patches_write("mine", &[off]).unwrap();
    api_set_speed(&mut app, 4.0).unwrap();

    save(&mut app);
    let s = said(&app);
    assert!(s.contains("Not saved") && s.contains("p-0001") && s.contains("off"), "{s}");
    assert!(!s.contains("saved 1 tag edit"), "{s}");
    assert!(app.doc_dirty(crate::app::Doc::Map));
    let r = app.save_receipt().unwrap();
    assert_eq!((r.applied, r.skipped.len()), (0, 1), "{r:?}");
    let records = app.tag_records(None, false);
    assert_eq!(records[0].state.word(), "skipped", "{records:?}");
    assert_eq!(unsaved(&mut app), 1);
}

/// Saved is the disc with the enabled packages' patches: a fresh open of a
/// patched field reads the package's value, unchanged and with no unsaved
/// change; the account says which package and patch hold it.
#[test]
fn a_fresh_open_of_a_patched_field_reads_saved() {
    let t = Temp::new("edit-reopen");
    let mut app = open(&t, true);
    api_set_speed(&mut app, 4.0).unwrap();
    save(&mut app);
    reopen(&mut app);
    let at = app.tags.tag(weap_id()).unwrap().address;
    assert_eq!(app.tags.read(weap_id(), at, 4).unwrap(), 4.0f32.to_le_bytes());
    assert!(!app.tags.is_changed(weap_id()));
    assert!(!app.doc_dirty(crate::app::Doc::Map), "what packages give is not an unsaved change");
    assert_eq!(unsaved(&mut app), 0);
    let records = app.tag_records(Some(weap_id()), true);
    assert_eq!(records.len(), 1, "{records:?}");
    let r = &records[0];
    assert_eq!(r.state.word(), "saved");
    assert_eq!((r.package.as_deref(), r.patch.as_deref()), (Some("mine"), Some("p-0001")));
    assert_eq!(r.disc, json!(::workspace::hex_text(&2.5f32.to_le_bytes())));
    // The disc's bytes are still under Saved: the map file's patches say
    // the package's value.
    assert_eq!(app.tags.read_disc(weap_id(), at, 4).unwrap(), 2.5f32.to_le_bytes());
}

/// A level read on the worker, as the window opens it, has what the packages
/// give it too: its tags are read beside it and not by `App::sync_tags`.
#[test]
fn a_background_open_of_a_patched_field_reads_saved() {
    let t = Temp::new("edit-background");
    let mut app = open(&t, true);
    api_set_speed(&mut app, 4.0).unwrap();
    save(&mut app);
    app.loads.background = true;
    app.dispatch(Action::OpenSource(t.0.join("example.map")));
    app.wait_loads();
    let at = app.tags.tag(weap_id()).unwrap().address;
    assert_eq!(app.tags.read(weap_id(), at, 4).unwrap(), 4.0f32.to_le_bytes());
    assert_eq!(app.tags.read_disc(weap_id(), at, 4).unwrap(), 2.5f32.to_le_bytes());
    assert!(!app.doc_dirty(crate::app::Doc::Map));
    assert_eq!(unsaved(&mut app), 0);
}

/// The draft outlives a run that does not end: the next open sets its
/// recovery file aside, and Restore puts the lines back as the draft.
#[test]
fn a_draft_left_by_a_run_is_restored() {
    let t = Temp::new("edit-recover");
    let mut app = open(&t, true);
    api_set_speed(&mut app, 4.0).unwrap();
    let file = crate::app::edit_target::draft_file(&app.data_root(), "example");
    assert!(file.is_file());
    // The run ends without Save: a new document of the map.
    reopen(&mut app);
    assert!(!file.exists(), "set aside");
    assert!(app.recovered_draft().is_some());
    let at = app.tags.tag(weap_id()).unwrap().address;
    assert_eq!(app.tags.read(weap_id(), at, 4).unwrap(), 2.5f32.to_le_bytes());
    assert_eq!(app.restore_draft().unwrap(), 1);
    assert_eq!(app.tags.read(weap_id(), at, 4).unwrap(), 4.0f32.to_le_bytes());
    assert_eq!(unsaved(&mut app), 1);
    assert!(app.recovered_draft().is_none());
}

/// A draft nobody answered is its own level's: another level does not offer
/// it, and its own offers it again.
#[test]
fn a_draft_not_answered_waits_for_its_own_level() {
    let t = Temp::new("edit-recover-other");
    let mut app = open(&t, true);
    api_set_speed(&mut app, 4.0).unwrap();
    let file = crate::app::edit_target::draft_file(&app.data_root(), "example");
    reopen(&mut app);
    assert!(app.recovered_draft().is_some() && !file.exists());

    let other = t.0.join("other.map");
    std::fs::copy(t.0.join("example.map"), &other).unwrap();
    Api::new().call(&mut app, m::DOC_OPEN, json!({"path": other, "discard": true})).unwrap();
    app.sync_tags();
    assert_eq!(app.session.map_name(), Some("other"));
    assert!(app.recovered_draft().is_none(), "it is not this level's");
    assert!(file.is_file(), "it is its own level's to ask about again");

    Api::new().call(&mut app, m::DOC_OPEN, json!({"path": t.0.join("example.map"), "discard": true})).unwrap();
    app.sync_tags();
    assert!(app.recovered_draft().is_some());
    assert_eq!(app.restore_draft().unwrap(), 1);
}

/// Whoever let the level's changes go has answered: its next open offers
/// nothing, whether a call or the question in the window said so.
#[test]
fn changes_let_go_are_not_offered_when_the_level_opens_again() {
    use crate::app::{Answer, Doc};

    let t = Temp::new("edit-let-go");
    let mut app = open(&t, true);
    let map = t.0.join("example.map");
    let file = crate::app::edit_target::draft_file(&app.data_root(), "example");
    let none_offered = |app: &mut App| {
        assert!(!file.exists(), "the draft's file went with the level");
        app.dispatch(Action::OpenSource(map.clone()));
        app.sync_tags();
        assert!(app.session.is_open() && app.recovered_draft().is_none());
        assert_eq!(unsaved(app), 0);
    };
    let change = |app: &mut App| {
        api_set_speed(app, 4.0).unwrap();
        assert!(file.is_file());
    };

    change(&mut app);
    Api::new().call(&mut app, m::DOC_CLOSE, json!({"doc": "map", "discard": true})).unwrap();
    none_offered(&mut app);

    change(&mut app);
    Api::new().call(&mut app, m::DOC_OPEN, json!({"path": map, "discard": true})).unwrap();
    app.sync_tags();
    assert!(!file.exists() && app.recovered_draft().is_none());

    // Don't save, in the window; Cancel lets go of nothing.
    change(&mut app);
    app.dispatch(Action::CloseDoc(Doc::Map));
    app.resolve(Answer::Cancel);
    assert!(file.is_file());
    app.dispatch(Action::CloseDoc(Doc::Map));
    app.resolve(Answer::Discard);
    none_offered(&mut app);

    change(&mut app);
    app.dispatch(Action::Quit);
    assert!(!app.should_quit() && file.is_file(), "it asks first, and an end without an answer keeps them");
    app.resolve(Answer::Discard);
    assert!(app.should_quit() && !file.exists());
}

/// A draft of a run before that a level's tags were not read over yet is not
/// this level's to remove.
#[test]
fn a_draft_not_offered_yet_outlives_a_close() {
    let t = Temp::new("edit-not-offered");
    let mut app = open(&t, true);
    api_set_speed(&mut app, 4.0).unwrap();
    let file = crate::app::edit_target::draft_file(&app.data_root(), "example");
    app.tags.for_rev = None;
    app.close_tool(crate::ToolKind::Scenario);
    assert!(file.is_file());
}

/// Copy changes: the Saved lines of a tag go to another package, verified
/// there; the first keeps them.
#[test]
fn saved_changes_copy_to_another_package() {
    let t = Temp::new("edit-copy");
    let mut app = open(&t, true);
    api_set_speed(&mut app, 4.0).unwrap();
    save(&mut app);
    package_doc::new(&app.data_root(), "other", "Other").unwrap();
    let tag = weap_ref(&app);
    let r = app.copy_changes(&tag, "mine", "other").unwrap();
    assert_eq!((r.applied, r.clean()), (1, true), "{r:?}");
    let other = read(&app.data_root().join("packages/other/patches.yaml"));
    assert!(other.contains("speed"), "{other}");
    assert!(read(&edits_path(&app)).contains("speed"), "mine keeps it");
    assert!(app.copy_changes(&tag, "mine", "mine").is_err());
}

/// A list's adds, moves and removes are `block` lines: saved, and a
/// fresh open has the element.
#[test]
fn a_list_change_saves_and_reopens() {
    use crate::app::tag_tests::{app_with_registry, map_at_end, registry};
    let t = Temp::new("edit-duplicate");
    let (mut app, _, _) = app_with_registry(&t.0, map_at_end(), registry());
    app.dispatch(Action::SetAllowGrowth(true));
    app.edits_to_target();
    let data = app.data_root();
    package_doc::new(&data, "mine", "Mine").unwrap();
    package_doc::edit_target(&data, Some("mine"), false).unwrap();
    let tag = weap_ref(&app);
    let mut api = Api::new();

    let v = call(&mut api, &mut app, m::TAG_BLOCK_ADD, json!({"tag": tag, "path": "parts"}));
    assert_eq!(v["count"], 3);
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": tag, "path": "parts[2].value", "value": 5}));
    call(&mut api, &mut app, m::TAG_BLOCK_MOVE, json!({"tag": tag, "path": "parts", "from": 2, "to": 0}));
    call(&mut api, &mut app, m::TAG_BLOCK_REMOVE, json!({"tag": tag, "path": "parts", "index": 2}));
    let values = |app: &mut App, api: &mut Api| -> Vec<serde_json::Value> {
        let r = call(api, app, m::TAG_READ, json!({"tag": tag}));
        r["fields"]["parts"].as_array().unwrap().iter().map(|e| e["value"].clone()).collect()
    };
    assert_eq!(values(&mut app, &mut api), [json!(5), json!(7)]);
    save(&mut app);
    let r = app.save_receipt().cloned().unwrap();
    assert!(r.clean() && r.applied > 0, "{r:?}");
    let text = read(&edits_path(&app));
    assert!(text.contains("block") && text.contains("move"), "{text}");
    reopen(&mut app);
    assert_eq!(values(&mut app, &mut api), [json!(5), json!(7)]);
    assert!(!app.tags.is_changed(weap_id()));
}

/// An edit of the weapon's `+0x6` bytes (no field names them) and a flag
/// with no name are lines: saved, and a fresh open reads them.
#[test]
fn an_unnamed_field_and_an_unnamed_bit_save_and_reopen() {
    use crate::app::tag_tests::{app_with_registry, map, partial_registry};
    let t = Temp::new("edit-unnamed");
    let (mut app, _, _) = app_with_registry(&t.0, map(), partial_registry());
    app.edits_to_target();
    let data = app.data_root();
    package_doc::new(&data, "mine", "Mine").unwrap();
    package_doc::edit_target(&data, Some("mine"), false).unwrap();
    let tag = weap_ref(&app);
    let mut api = Api::new();
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": tag, "path": "flags", "value": ["loud", "bit2"]}));
    let at = app.tags.tag(weap_id()).unwrap().address;
    app.dispatch(crate::fields::write_action(weap_id(), at + 6, vec![5, 0], "+0x6"));
    app.dispatch(Action::Tag(crate::app::TagAction::Seal));
    save(&mut app);
    let r = app.save_receipt().cloned().unwrap();
    assert_eq!((r.applied, r.clean()), (2, true), "{r:?}");
    let text = read(&edits_path(&app));
    assert!(text.contains("+0x6") && text.contains("bit2"), "{text}");
    reopen(&mut app);
    assert_eq!(app.tags.read(weap_id(), at + 4, 4).unwrap(), [0b101, 0, 5, 0]);
    assert!(!app.tags.is_changed(weap_id()));
}

/// A curve's payload is a `#data` line: saved, and a fresh open reads it.
#[test]
fn a_curve_saves_and_reopens() {
    use crate::app::tag_tests::{PARTS, app_with_registry, map};
    let t = Temp::new("edit-data-payload");
    let (mut app, _, _) = app_with_registry(&t.0, map(), data_registry());
    app.edits_to_target();
    let data = app.data_root();
    package_doc::new(&data, "mine", "Mine").unwrap();
    package_doc::edit_target(&data, Some("mine"), false).unwrap();
    app.dispatch(crate::fields::write_action(weap_id(), PARTS, vec![0xaa, 0xbb], "curve"));
    app.dispatch(Action::Tag(crate::app::TagAction::Seal));
    assert!(app.doc_dirty(crate::app::Doc::Map));

    save(&mut app);
    let r = app.save_receipt().cloned().unwrap();
    assert_eq!((r.applied, r.clean()), (1, true), "{r:?}");
    assert!(!app.take_export_offer());
    assert!(read(&edits_path(&app)).contains("curve#data"));
    reopen(&mut app);
    assert_eq!(app.tags.read(weap_id(), PARTS, 2).unwrap(), [0xaa, 0xbb]);
    assert!(!app.tags.is_changed(weap_id()));
}

/// The invented weapon with a data reference `curve` where its parts list
/// is: two bytes at the parts' place, inside the tag.
fn data_registry() -> &'static ::tags::registry::Registry {
    static R: std::sync::OnceLock<::tags::registry::Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = ::tags::schema::Schema::parse(
            "group scnr 0x10 align 4\ngroup weap 0x10 align 4\n  0x8 block 0x1 align 1\n",
        )
        .unwrap();
        let mut defs = ::tags::defs::Defs::default();
        defs.parse_into(
            "test",
            "\
group weap 0x10
  0x0 f32 speed
  0x4 flags16 flags bits=loud|quiet
  0x6 enum16 mode values=off|on|auto
  0x8 data curve
",
        )
        .unwrap();
        ::tags::registry::Registry::build(&schema, &defs)
    })
}

/// **Put in the package** saves the tag it is asked of, and has nothing to
/// do once that is saved.
#[test]
fn a_tag_is_put_in_the_package_on_its_own() {
    let t = Temp::new("edit-put");
    let mut app = open(&t, true);
    assert_eq!(app.put_refusal(weap_id()), Some("The tag has no unsaved change"));
    app.put_in_package(weap_id());
    assert!(!edits_path(&app).exists(), "nothing was written");
    api_set_speed(&mut app, 4.0).unwrap();
    assert_eq!(app.put_refusal(weap_id()), None);
    app.put_in_package(weap_id());
    assert!(read(&edits_path(&app)).contains("speed"));
    assert_eq!(app.save_receipt().map(|r| (r.package.as_str(), r.applied, r.clean())), Some(("mine", 1, true)));
    assert_eq!(unsaved(&mut app), 0);
}

/// A changed tag is a warning of Problems until a package holds the change,
/// and the row's link puts that tag in the package edits go to.
#[test]
fn a_changed_tag_is_a_problem_until_its_link_adds_it_to_the_package() {
    let t = Temp::new("edit-problem");
    let mut app = open(&t, true);
    let of_tags = |app: &App| -> Vec<_> { app.problems.rows.iter().filter(|p| p.area == "tags.unpackaged").cloned().collect() };
    app.refresh_problems_over(Some("check"), &[]);
    assert!(of_tags(&app).is_empty());
    api_set_speed(&mut app, 4.0).unwrap();
    app.refresh_problems_over(Some("check"), &[]);
    let rows = of_tags(&app);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].message.ends_with(" is changed and not in a package"), "{}", rows[0].message);
    assert_eq!(rows[0].asset, Some(format!("tag:{}", weap_ref(&app))));
    app.dispatch(crate::app::Action::RepairProblem(rows[0].clone()));
    assert!(read(&edits_path(&app)).contains("speed"));
    assert!(of_tags(&app).is_empty(), "the list drops what is saved");
}

/// The API's account and Save of one tag: tag.changes counts what the
/// write chip counts, tag.save answers the verified receipt, and the
/// change is then a saved row held by the package's patch.
#[test]
fn tag_changes_and_tag_save_over_the_api() {
    let t = Temp::new("edit-api-save");
    let mut app = open(&t, true);
    let mut api = Api::new();
    let tag = weap_ref(&app);
    api_set_speed(&mut app, 4.0).unwrap();
    let v = call(&mut api, &mut app, m::TAG_CHANGES, json!({"tag": tag}));
    assert_eq!(v["unsaved"], 1, "{v}");
    assert_eq!(v["changes"][0]["path"], "speed");
    assert_eq!(v["changes"][0]["state"], "unsaved");
    let o = call(&mut api, &mut app, m::TAG_OWNERS, json!({"tag": tag, "path": "speed"}));
    assert_eq!(o["owners"], json!([tag]));
    assert_eq!(o["shared"], false);

    let r = call(&mut api, &mut app, m::TAG_SAVE, json!({"tag": tag, "reach": "all"}));
    assert_eq!((r["applied"].clone(), r["clean"].clone()), (json!(1), json!(true)), "{r}");
    assert_eq!(r["package"], "mine");
    assert_eq!(r["reach"], "every map");
    let v = call(&mut api, &mut app, m::TAG_CHANGES, json!({"tag": tag, "state": "saved"}));
    assert_eq!(v["unsaved"], 0, "{v}");
    assert_eq!(v["changes"][0]["patch"], "p-0001");
    assert_eq!(v["changes"][0]["package"], "mine");
}

/// A map browsed in the Tags tool is edited as the open map is: `tag.set`
/// stages a pending edit of that map (the Changes account and the
/// unsaved-edits list hold it), Save files it in the edit target as a
/// patch over that map alone, the map file and its Disc value stay as
/// shipped, a fresh browse reads it as Saved, and setting the disc's
/// value back takes it out of the package.
#[test]
fn a_browsed_maps_edit_is_pending_then_saved_over_it_and_the_disc_is_kept() {
    let t = Temp::new("edit-browsed");
    let mut app = open(&t, true);
    // A sibling of the loose map stands in for the disc's shared.map.
    let shared = t.0.join("shared.map");
    std::fs::write(&shared, crate::app::tag_tests::map()).unwrap();
    let shipped = std::fs::read(&shared).unwrap();
    let mut api = Api::new();
    api.call(&mut app, m::TAG_BROWSE, json!({"map": "shared"})).unwrap();
    assert_eq!(app.browsing(), Some("shared"));
    let tag = weap_ref(&app);
    let speed = |app: &App| crate::app::tag_api::read_tag(app.shown_tags(), weap_id()).unwrap()["fields"]["speed"].clone();
    let disc = |app: &App| {
        let doc = app.shown_tags();
        let at = doc.tag(weap_id()).unwrap().address;
        doc.read_disc(weap_id(), at, 4).unwrap()
    };

    api.call(&mut app, m::TAG_SET, json!({"tag": tag, "path": "speed", "value": 4.0})).unwrap();
    assert_eq!(speed(&app), json!(4.0));
    // Pending: the Changes account and the unsaved-edits list hold it, and
    // nothing is written yet.
    let changes = api.call(&mut app, m::TAG_CHANGES, json!({"tag": tag})).unwrap();
    assert_eq!(changes["unsaved"], json!(1), "{changes}");
    let row = &changes["changes"][0];
    assert_eq!((row["state"].as_str(), row["path"].as_str()), (Some("unsaved"), Some("speed")), "{row}");
    assert_eq!((&row["disc"], &row["draft"]), (&json!(2.5), &json!(4.0)), "{row}");
    assert!(app.tool_dirty(crate::app::ToolKind::Tags));
    let rows = app.unsaved_rows();
    assert!(
        rows.iter().any(|(e, label)| *e == crate::app::pending_edits::PendingEdit::Tool(crate::app::ToolKind::Tags) && label.contains("shared")),
        "{rows:?}"
    );
    assert!(!edits_path(&app).exists());
    // The open map has none of it.
    assert_eq!(crate::app::tag_api::read_tag(&app.tags, weap_id()).unwrap()["fields"]["speed"], json!(2.5));

    save(&mut app);
    // Saved to the overlay: one patch, over shared alone.
    let list = ::workspace::patches::parse(&read(&edits_path(&app))).unwrap();
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].tag, tag);
    assert_eq!(list[0].maps, ::content::package::Maps::Names(vec!["shared".into()]));
    assert_eq!((list[0].set[0].path.as_str(), list[0].set[0].value.as_f64()), ("speed", Some(4.0)));
    assert_eq!(app.save_receipt().map(|r| r.applied), Some(1));
    assert_eq!(unsaved(&mut app), 0);
    assert!(!app.tool_dirty(crate::app::ToolKind::Tags));
    // The disc is untouched: the map file and the Disc value.
    assert_eq!(std::fs::read(&shared).unwrap(), shipped);
    assert_eq!(disc(&app), 2.5f32.to_le_bytes());

    // A fresh browse reads the package's edit as Saved, over the disc.
    api.call(&mut app, m::TAG_BROWSE, json!({})).unwrap();
    assert!(app.browse_kept.is_empty(), "a saved browse is not kept");
    api.call(&mut app, m::TAG_BROWSE, json!({"map": "shared"})).unwrap();
    assert_eq!(speed(&app), json!(4.0));
    assert_eq!(disc(&app), 2.5f32.to_le_bytes());
    assert_eq!(unsaved(&mut app), 0);

    // The disc's value again: Save takes the line out of the package.
    api.call(&mut app, m::TAG_SET, json!({"tag": tag, "path": "speed", "value": 2.5})).unwrap();
    save(&mut app);
    let list = ::workspace::patches::parse(&read(&edits_path(&app))).unwrap_or_default();
    assert!(list.iter().all(|p| p.set.iter().all(|l| l.path != "speed")), "{list:?}");
    assert_eq!(std::fs::read(&shared).unwrap(), shipped);
}
