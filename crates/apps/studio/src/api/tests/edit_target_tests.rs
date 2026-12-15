//! Edits go to the edit target (docs/apps/studio/studio-redesign.md, "Editing a
//! disc asset"): the window's field row and `tag.set` write the same patch
//! (`patches.yaml`, scoped to the open level), an undo takes it out after a
//! save, and a field can be packaged from a draft. Over the Tags tool's
//! invented weapon, no game data.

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

#[test]
fn a_field_set_in_the_window_and_by_tag_set_write_the_same_patch() {
    let (ta, tb) = (Temp::new("edit-window"), Temp::new("edit-api"));
    let mut window = open(&ta, true);
    let mut apiapp = open(&tb, true);
    window_set_speed(&mut window, 4.0);
    api_set_speed(&mut apiapp, 4.0).unwrap();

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

    // The package holds it as an `edits` item for the map, locked.
    let pkg = package_doc::read(&window.data_root(), "mine").unwrap();
    assert_eq!(pkg["items"][0]["kind"], "edits");
    assert_eq!(pkg["items"][0]["source"], "patches/p-0001.yaml");
}

#[test]
fn an_undo_after_a_save_takes_the_patch_out() {
    let t = Temp::new("edit-undo");
    let mut app = open(&t, true);
    api_set_speed(&mut app, 9.0).unwrap();
    app.dispatch(Action::Save);
    assert!(read(&edits_path(&app)).contains("speed"));

    app.dispatch(Action::Undo);
    assert!(!edits_path(&app).exists(), "the file goes with its last patch");
    assert!(!app.data_root().join("packages/mine/patches/p-0001.yaml").exists());
    let pkg = package_doc::read(&app.data_root(), "mine").unwrap();
    assert_eq!(pkg["items"].as_array().unwrap().len(), 0);

    app.dispatch(Action::Redo);
    assert!(read_after(&app).contains("speed"));
}

fn read_after(app: &App) -> String {
    read(&edits_path(app))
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
fn an_edit_with_no_write_target_goes_to_scratch_and_asks_nothing() {
    let t = Temp::new("scratch-target");
    let mut app = open(&t, false);
    assert!(app.edit_refusal().is_none());
    assert_eq!(app.patch_package(None), "scratch");
    window_set_speed(&mut app, 4.0);
    assert!(app.edits.picker.is_none(), "nothing was asked");
    assert!(app.edit_target().is_none());
    let scratch = app.data_root().join("packages/scratch/patches.yaml");
    let list = ::workspace::patches::parse(&read(&scratch)).unwrap();
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].tag, weap_ref(&app));
    // The guard: the value the file held, so a map that holds another keeps it.
    assert!(list[0].set[0].from.is_some(), "{:?}", list[0].set[0]);
    assert_eq!(list[0].set[0].value.as_f64(), Some(4.0));
    // The API takes the same edit without NO_TARGET.
    api_set_speed(&mut app, 6.0).unwrap();
    let list = ::workspace::patches::parse(&read(&scratch)).unwrap();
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
    let text = read(&edits_path(&app));
    let list = ::workspace::patches::parse(&text).unwrap();
    let tags: Vec<&str> = list.iter().map(|p| p.tag.as_str()).collect();
    assert_eq!(tags.len(), 2, "{text}");
    assert!(tags.contains(&"weap:invented\\other"));
    assert!(tags.contains(&weap_ref(&app).as_str()));
    assert_eq!(list[1].id, "p-0002");
}

#[test]
fn choosing_another_package_keeps_the_edits_it_has() {
    use ::workspace::patches::{Patch, parse};
    let t = Temp::new("edit-switch");
    let mut app = open(&t, true);
    api_set_speed(&mut app, 4.0).unwrap();
    // Package `other` already sets another field of the same tag here.
    let data = app.data_root();
    package_doc::new(&data, "other", "Other").unwrap();
    let mode = ::workspace::SetLine::from_json("mode", &json!("on")).unwrap();
    let here = ::content::package::Maps::Names(vec!["example".into()]);
    app.patches_write("other", &[Patch::set("p-0001", &weap_ref(&app), here, mode)]).unwrap();
    let other = |app: &App| parse(&read(&app.data_root().join("packages/other/patches.yaml"))).unwrap();
    let paths = |list: &[Patch]| -> Vec<String> {
        list.iter().flat_map(|p| p.set.iter().map(|l| l.path.clone())).collect()
    };

    // The switch writes nothing: other keeps its line and gets none of mine's.
    app.dispatch(Action::ChooseEditTarget(crate::app::EditChoice::Existing("other".into())));
    assert_eq!(app.edit_target().as_deref(), Some("other"));
    assert_eq!(paths(&other(&app)), ["mode"]);
    assert!(read(&edits_path(&app)).contains("speed"), "mine keeps its edit");

    // A later edit of the same tag goes to other beside its own line.
    api_set_speed(&mut app, 6.0).unwrap();
    let list = other(&app);
    assert_eq!(paths(&list), ["mode", "speed"]);
    assert_eq!(list[1].set[0].value.as_f64(), Some(6.0));
    let mine = parse(&read(&edits_path(&app))).unwrap();
    assert_eq!(mine[0].set[0].value.as_f64(), Some(4.0), "mine is not rewritten");

    // Undoing that edit takes out only the line the window wrote to other.
    app.dispatch(Action::Undo);
    assert_eq!(paths(&other(&app)), ["mode"]);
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

/// A curve edit changes the bytes its data reference points at and keeps
/// the pair. No edit line says that, so Save leaves the map unsaved, says
/// so and offers Export map...; it never reports the package as holding it.
#[test]
fn save_keeps_a_data_payload_edit_unsaved() {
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

    app.dispatch(Action::Save);
    assert!(app.doc_dirty(crate::app::Doc::Map), "Save wrote nothing, so the map stays unsaved");
    let said = app.status().map(|s| s.text().to_owned()).unwrap_or_default();
    assert!(said.contains("Not saved") && said.contains("curve"), "{said}");
    assert!(app.take_export_offer());
    assert!(!read(&edits_path(&app)).contains("curve"));
}

/// Save counts what the package's build applies on the map, not the lines
/// asked for: an edit whose patch does not apply (here it is off; on a
/// tree, its guard can skip it) is named as not saved and the map stays
/// unsaved.
#[test]
fn save_names_an_edit_the_package_does_not_apply() {
    let t = Temp::new("edit-not-applied");
    let mut app = open(&t, true);
    api_set_speed(&mut app, 4.0).unwrap();
    let mut list = app.patches_read("mine").unwrap();
    ::workspace::patches::toggle(&mut list, "p-0001", false).unwrap();
    app.patches_write("mine", &list).unwrap();

    app.dispatch(Action::Save);
    let said = app.status().map(|s| s.text().to_owned()).unwrap_or_default();
    assert!(said.contains("Not saved") && said.contains("p-0001") && said.contains("off"), "{said}");
    assert!(!said.contains("saved 1 tag edit"), "{said}");
    assert!(app.doc_dirty(crate::app::Doc::Map));
}

/// Choosing another package writes nothing, so Save after the switch
/// names the package the earlier edit went to, never the new target as
/// holding it; and with that edit gone from it, the edit is not saved.
#[test]
fn save_after_a_switch_names_where_earlier_edits_are() {
    let switch = |app: &mut App| {
        package_doc::new(&app.data_root(), "other", "Other").unwrap();
        app.dispatch(Action::ChooseEditTarget(crate::app::EditChoice::Existing("other".into())));
        assert_eq!(app.edit_target().as_deref(), Some("other"));
    };
    let said = |app: &App| app.status().map(|s| s.text().to_owned()).unwrap_or_default();

    let t = Temp::new("edit-switch-save");
    let mut app = open(&t, true);
    api_set_speed(&mut app, 4.0).unwrap();
    switch(&mut app);
    app.dispatch(Action::Save);
    let s = said(&app);
    assert!(s.contains("mine holds 1 tag edit") && !s.contains("other holds every edit"), "{s}");
    assert!(!app.doc_dirty(crate::app::Doc::Map), "{s}");
    assert!(!read(&app.data_root().join("packages/other/patches.yaml")).contains("speed"));

    // The earlier package no longer holds the edit: Save says so.
    let t = Temp::new("edit-switch-lost");
    let mut app = open(&t, true);
    api_set_speed(&mut app, 4.0).unwrap();
    switch(&mut app);
    app.patches_write("mine", &[]).unwrap();
    app.dispatch(Action::Save);
    let s = said(&app);
    assert!(s.contains("Not saved") && s.contains("speed"), "{s}");
    assert!(app.doc_dirty(crate::app::Doc::Map), "{s}");
}

/// A list change no edit line can say (a duplicate that grows the list) is
/// done: the journal's notice says the package does not hold it, and the
/// command answers as done with the list's real count, never as refused.
/// So a retry is a second duplicate the caller asked for, not a hidden
/// one after a refusal.
#[test]
fn a_list_change_no_line_can_say_is_answered_as_done() {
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
    let add = json!({"tag": tag, "path": "parts", "like": 0});

    let v = call(&mut api, &mut app, m::TAG_BLOCK_ADD, add.clone());
    assert_eq!(v["count"], 3);
    let read = call(&mut api, &mut app, m::TAG_READ, json!({"tag": tag}));
    assert_eq!(read["fields"]["parts"].as_array().unwrap().len(), 3);
    assert!(
        app.log().iter().any(|l| l.notice && l.status.text().contains("not recorded as an edit line")),
        "the journal says the package does not hold it"
    );
    let v = call(&mut api, &mut app, m::TAG_BLOCK_ADD, add);
    assert_eq!(v["count"], 4);
}
