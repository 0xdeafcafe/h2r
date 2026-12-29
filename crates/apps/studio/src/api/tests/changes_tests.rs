//! A package's journal over the API (docs/apps/studio/agent-api/agent-api-workspace.md,
//! "Changes"): each Save into a package is one change, named, listed and
//! read with its rows; a rename; a revert that is a change of its own and
//! is refused when a later change wrote the same field; a move recorded in
//! both packages; an item file's add reverted. Over the Tags tool's
//! invented weapon, no game data.

use super::*;
use crate::app::package_doc;
use crate::app::tag_tests::{app as tags_app, weap_id};

fn weap_ref(app: &App) -> String {
    let t = app.tags.tag(weap_id()).unwrap();
    format!("weap:{}", t.name)
}

/// The weapon open, edits going to package `mine`.
fn open(t: &Temp) -> App {
    let (mut app, _, _) = tags_app(&t.0);
    app.edits_to_target();
    let data = app.data_root();
    package_doc::new(&data, "mine", "Mine").unwrap();
    package_doc::edit_target(&data, Some("mine"), false).unwrap();
    app
}

fn set_speed(api: &mut Api, app: &mut App, v: f64) {
    let tag = weap_ref(app);
    call(api, app, m::TAG_SET, json!({"tag": tag, "path": "speed", "value": v}));
}

fn saved_speed(app: &App, pkg: &str) -> Option<f64> {
    let list = app.patches_read(pkg).unwrap();
    list.iter().flat_map(|p| p.set.iter()).find(|l| l.path == "speed").and_then(|l| l.value.as_f64())
}

#[test]
fn each_save_is_a_named_change_with_its_rows() {
    let t = Temp::new("changes-save");
    let mut app = open(&t);
    let mut api = Api::new();
    let none = call(&mut api, &mut app, m::CHANGE_LIST, json!({}));
    assert_eq!((none["package"].as_str(), none["total"].as_u64()), (Some("mine"), Some(0)), "no journal, no history");

    set_speed(&mut api, &mut app, 4.0);
    let tag = weap_ref(&app);
    let saved = call(&mut api, &mut app, m::TAG_SAVE, json!({"tag": tag}));
    assert_eq!(saved["change"]["id"], "c-0001", "{saved}");
    assert_eq!(saved["change"]["package"], "mine");
    set_speed(&mut api, &mut app, 5.0);
    call(&mut api, &mut app, m::TAG_SAVE, json!({"tag": tag}));

    let list = call(&mut api, &mut app, m::CHANGE_LIST, json!({}));
    let ids: Vec<&str> = list["changes"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["c-0002", "c-0001"], "newest first: {list}");
    let first = &list["changes"][1];
    assert_eq!(first["by"], "owner");
    assert_eq!(first["keys"], json!([tag]));
    assert!(first["name"].as_str().unwrap().contains("speed"), "{first}");
    assert!(first.get("rows").is_none(), "the list leaves rows to change.read");

    let read = call(&mut api, &mut app, m::CHANGE_READ, json!({"id": "c-0002"}));
    let row = &read["change"]["rows"][0];
    assert_eq!((row["kind"].as_str(), row["field"].as_str()), (Some("field"), Some("speed")), "{read}");
    assert_eq!((row["before"].as_f64(), row["after"].as_f64()), (Some(4.0), Some(5.0)));
    assert_eq!(code_of(api.call(&mut app, m::CHANGE_READ, json!({"id": "c-0009"}))), code::INVALID_PARAMS);

    let renamed = call(&mut api, &mut app, m::CHANGE_RENAME, json!({"id": "c-0001", "name": "Faster"}));
    assert_eq!(renamed["change"]["name"], "Faster");
    let list = call(&mut api, &mut app, m::CHANGE_LIST, json!({"by": "agents"}));
    assert_eq!(list["changes"], json!([]), "the owner's changes are not an agent's");
}

#[test]
fn revert_restores_before_and_refuses_a_field_a_later_change_wrote() {
    let t = Temp::new("changes-revert");
    let mut app = open(&t);
    let mut api = Api::new();
    let tag = weap_ref(&app);
    set_speed(&mut api, &mut app, 4.0);
    call(&mut api, &mut app, m::TAG_SAVE, json!({"tag": tag}));
    set_speed(&mut api, &mut app, 5.0);
    call(&mut api, &mut app, m::TAG_SAVE, json!({"tag": tag}));

    let e = api.call(&mut app, m::CHANGE_REVERT, json!({"id": "c-0001"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("c-0002"), "{}", e.message);
    assert_eq!(saved_speed(&app, "mine"), Some(5.0), "a refused revert writes nothing");

    let r = call(&mut api, &mut app, m::CHANGE_REVERT, json!({"id": "c-0002"}));
    assert_eq!((r["reverted"].as_str(), r["change"]["id"].as_str()), (Some("c-0002"), Some("c-0003")), "{r}");
    assert_eq!(r["change"]["reverts"], "c-0002");
    assert!(r["change"]["name"].as_str().unwrap().starts_with("Reverted \""));
    assert_eq!(saved_speed(&app, "mine"), Some(4.0));
    // c-0001 is now behind two changes of the field; the revert itself
    // reverts (redo).
    assert_eq!(code_of(api.call(&mut app, m::CHANGE_REVERT, json!({"id": "c-0002"}))), code::REFUSED);
    call(&mut api, &mut app, m::CHANGE_REVERT, json!({"id": "c-0003"}));
    assert_eq!(saved_speed(&app, "mine"), Some(5.0));
}

#[test]
fn the_page_is_read_and_set_as_a_person_has_it() {
    use crate::app::patch_store::{SCRATCH, tests::guarded};
    let t = Temp::new("changes-page-api");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    crate::app::patch_store::tests::tree(&app.tags_root());
    app.start_index();
    app.wait_index();
    app.patches_write(SCRATCH, &[guarded("p-0001", Default::default())]).unwrap();
    let mut api = Api::new();
    let page = call(&mut api, &mut app, m::CHANGE_PAGE, json!({"package": SCRATCH, "pick": ["p-0001"]}));
    let row = &page["tags"][0]["rows"][0];
    assert_eq!((page["count"].as_u64(), page["picked"][0].as_str()), (Some(1), Some("p-0001")), "{page}");
    assert_eq!((row["sets"][0]["game"].as_str(), row["sets"][0]["package"].as_str()), (Some("8.0"), Some("10.0")), "{page}");
    assert_eq!(row["skipped"][0]["level"], "05a", "the campaign holds another value: {page}");
    assert_eq!(app.changes_package(), SCRATCH);
    let one = &page["things"][0];
    assert_eq!((page["things"].as_array().map(Vec::len), page["thing"].as_str()), (Some(1), one["thing"].as_str()), "{page}");
    assert_eq!((one["rows"][0].as_str(), one["values"][0]["value"].as_str()), (Some("p-0001"), Some("p-0001/0")), "{page}");
    let page = call(&mut api, &mut app, m::CHANGE_PAGE, json!({"thing": "", "list": true, "view": "files"}));
    assert_eq!((page["picked"].clone(), page["thing"].clone(), page["list"].clone(), page["view"].clone()), (json!([]), Value::Null, json!(true), json!("files")));
    let id = page["things"][0]["thing"].as_str().unwrap().to_owned();
    let page = call(&mut api, &mut app, m::CHANGE_PAGE, json!({"thing": id, "list": false, "comparison": "beside"}));
    assert_eq!(page["comparison"], "beside");
    assert_eq!(app.past.page.way, crate::app::past::Way::Beside);
    assert_eq!((page["picked"].clone(), page["thing"].as_str()), (json!(["p-0001"]), Some(id.as_str())));
    let page = call(&mut api, &mut app, m::CHANGE_PAGE, json!({"view": "sharing"}));
    assert_eq!(page["view"], "sharing");
    assert_eq!(page["comparison"], "beside");
    let page = call(&mut api, &mut app, m::CHANGE_PAGE, json!({"entry": "c-0001"}));
    assert_eq!((page["view"].as_str(), page["entries"][0]["id"].as_str()), (Some("history"), Some("c-0001")), "{page}");
    assert_eq!(app.front_page(), crate::app::shell::Page::Link(crate::app::shell::LinkPage::History));
    assert!(app.past.page.saves_open);
    let page = call(&mut api, &mut app, m::CHANGE_PAGE, json!({"view": "changes", "find": "no such field"}));
    assert_eq!((page["tags"].clone(), page["count"].as_u64()), (json!([]), Some(1)));
    for bad in [json!({"comparison":"split"}), json!({"view": "stack"}), json!({"by": "me"}), json!({"package": "none"}), json!({"pick": ["p-0009"]}), json!({"thing": "nothing"}), json!({"entry": "c-0009"})] {
        assert_eq!(code_of(api.call(&mut app, m::CHANGE_PAGE, bad)), code::INVALID_PARAMS);
    }

    let disc = call(&mut api, &mut app, m::CHANGE_DISC, json!({"package": SCRATCH}));
    let levels: Vec<&str> = disc["levels"].as_array().unwrap().iter().map(|l| l["level"].as_str().unwrap()).collect();
    assert_eq!(levels, ["05a", "05b", "lockout", "midship"], "{disc}");
    let one = call(&mut api, &mut app, m::CHANGE_DISC, json!({"package": SCRATCH, "level": "lockout"}));
    let field = &one["levels"][0]["fields"][0];
    assert_eq!((field["disc"].as_f64(), field["package"].as_f64(), field["row"].as_str()), (Some(8.0), Some(10.0), Some("p-0001")), "{one}");
}

#[test]
fn one_value_of_a_package_goes_back_to_the_games() {
    use crate::app::patch_store::{SCRATCH, tests::guarded};
    let t = Temp::new("changes-value-out");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    crate::app::patch_store::tests::tree(&app.tags_root());
    app.start_index();
    app.wait_index();
    app.patches_write(SCRATCH, &[guarded("p-0001", Default::default()), guarded("p-0002", crate::app::patch_store::tests::names(&["lockout"]))]).unwrap();
    let mut api = Api::new();
    let out = |value: &str| json!({"package": SCRATCH, "value": value});
    assert_eq!(code_of(api.call(&mut app, m::CHANGE_REVERT, out("p-0009/0"))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::CHANGE_REVERT, json!({"value": "p-0001/0", "id": "c-0001"}))), code::INVALID_PARAMS);
    let r = call(&mut api, &mut app, m::CHANGE_REVERT, out("p-0001/0"));
    assert_eq!((r["reverted"].as_str(), r["change"]["id"].as_str()), (Some("p-0001/0"), Some("c-0002")), "{r}");
    let left = app.patches_read(SCRATCH).unwrap();
    assert_eq!(left.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["p-0002"]);
    call(&mut api, &mut app, m::CHANGE_REVERT, json!({"package": SCRATCH, "id": "c-0002"}));
    assert_eq!(app.patches_read(SCRATCH).unwrap().len(), 2, "taking it out is a change like any other");
}

#[test]
fn a_move_is_recorded_in_both_packages() {
    let t = Temp::new("changes-move");
    let mut app = open(&t);
    let mut api = Api::new();
    let tag = weap_ref(&app);
    set_speed(&mut api, &mut app, 4.0);
    call(&mut api, &mut app, m::TAG_SAVE, json!({"tag": tag}));
    package_doc::new(&app.data_root(), "other", "Other").unwrap();
    let r = app.move_changes(&tag, "mine", "other").unwrap();
    assert!(r.clean(), "{r:?}");
    assert_eq!(saved_speed(&app, "mine"), None);
    assert_eq!(saved_speed(&app, "other"), Some(4.0));
    let to = app.change_list("other").unwrap();
    assert_eq!((to[0].name.as_str(), to[0].moved_from.as_deref()), ("Moved 1 row from mine", Some("mine")));
    let from = app.change_list("mine").unwrap();
    let last = from.last().unwrap();
    assert_eq!((last.name.as_str(), last.moved_to.as_deref()), ("Moved 1 row to other", Some("other")));
}

#[test]
fn an_item_file_is_journalled_with_its_bytes_and_its_add_reverts() {
    use ::content::package::{Kind, Maps};
    let t = Temp::new("changes-file");
    let mut app = open(&t);
    let data = app.data_root();
    crate::app::package_journal::as_by("agent:s1", || {
        package_doc::put_item_file(&data, "mine", Kind::Data, "data/notes.yaml", Maps::default(), "a: 1\n").unwrap();
    });
    package_doc::put_item_file(&data, "mine", Kind::Data, "data/notes.yaml", Maps::default(), "a: 2\n").unwrap();
    let list = app.change_list("mine").unwrap();
    assert_eq!(
        list.iter().map(|c| (c.name.as_str(), c.by.as_str())).collect::<Vec<_>>(),
        [("Added data/notes.yaml", "agent:s1"), ("Saved data/notes.yaml", "owner")]
    );
    let file = data.join("packages/mine/data/notes.yaml");
    app.change_revert("mine", "c-0002").unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "a: 1\n");
    // c-0002 wrote the file after c-0001: refused, naming it.
    assert!(app.change_revert("mine", "c-0001").unwrap_err().contains("c-0002"));
    app.change_revert("mine", "c-0003").unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "a: 2\n");
    let items = |data: &std::path::Path| package_doc::read(data, "mine").unwrap()["items"].as_array().unwrap().len();
    assert_eq!(items(&data), 1, "the item is still there");
    // A new file's add, reverted, takes the file and its item out.
    package_doc::put_item_file(&data, "mine", Kind::Data, "data/more.yaml", Maps::default(), "b: 1\n").unwrap();
    assert_eq!(items(&data), 2);
    let id = app.change_list("mine").unwrap().last().unwrap().id.clone();
    app.change_revert("mine", &id).unwrap();
    assert!(!data.join("packages/mine/data/more.yaml").exists());
    assert_eq!(items(&data), 1);
}

#[test]
fn a_package_field_and_an_item_are_journalled_and_revert() {
    let t = Temp::new("changes-manifest");
    let mut app = open(&t);
    let mut api = Api::new();
    let dir = app.data_root().join("packages/mine");
    std::fs::write(dir.join("notes.txt"), "a").unwrap();
    call(&mut api, &mut app, m::PACKAGE_SET, json!({"id": "mine", "path": "credit.release", "value": "2"}));
    call(&mut api, &mut app, m::PACKAGE_ITEM_ADD, json!({"id": "mine", "item": {"kind": "data", "source": "notes.txt"}}));
    call(&mut api, &mut app, m::PACKAGE_ITEM_SET, json!({"id": "mine", "index": 0, "path": "maps", "value": ["example"]}));
    call(&mut api, &mut app, m::PACKAGE_ITEM_REMOVE, json!({"id": "mine", "index": 0}));
    let names = |app: &App| app.change_list("mine").unwrap().into_iter().map(|c| c.name).collect::<Vec<_>>();
    assert_eq!(
        names(&app),
        ["package \u{b7} credit.release \u{2014} \u{2192} 2", "notes.txt \u{b7} item added", "notes.txt \u{b7} item changed", "notes.txt \u{b7} item removed"]
    );
    // The value it had is no change.
    call(&mut api, &mut app, m::PACKAGE_SET, json!({"id": "mine", "path": "credit.release", "value": "2"}));
    assert_eq!(names(&app).len(), 4);

    let read = |app: &App| package_doc::read(&app.data_root(), "mine").unwrap();
    assert!(app.change_revert("mine", "c-0002").unwrap_err().contains("c-0003"), "a later change wrote the item");
    let back = app.change_revert("mine", "c-0004").unwrap();
    assert_eq!((back.reverts.as_deref(), back.rows.len()), (Some("c-0004"), 1));
    assert_eq!(read(&app)["items"][0]["maps"], json!(["example"]), "the item as it was when it went");
    app.change_revert("mine", "c-0001").unwrap();
    assert!(read(&app)["credit"].get("release").is_none(), "{}", read(&app)["credit"]);
}

#[test]
fn a_geometry_save_is_one_change_and_its_revert_takes_the_item_and_files_out() {
    let t = Temp::new("changes-geometry");
    let mut app = open(&t);
    let data = app.data_root();
    let base = content_hash::Sha256::of(b"base");
    let patch = |body: &[u8]| [b"PATCH".as_slice(), body, b"EOF".as_slice()].concat();
    package_doc::put_map_patch(&data, "mine", "lockout", base, &patch(b"")).unwrap();
    package_doc::put_map_patch(&data, "mine", "lockout", base, &patch(b"")).unwrap();
    let list = app.change_list("mine").unwrap();
    assert_eq!(list.len(), 1, "the same patch again writes nothing: {list:?}");
    assert_eq!(list[0].name, "lockout \u{b7} geometry edits");
    assert_eq!(list[0].rows.len(), 3, "the patch, its base file and the item");
    let (file, base_file) = package_doc::mesh_patch_files("lockout");
    let dir = data.join("packages/mine");
    assert!(dir.join(&file).is_file());
    app.change_revert("mine", "c-0001").unwrap();
    assert!(!dir.join(&file).exists() && !dir.join(&base_file).exists());
    assert_eq!(package_doc::read(&data, "mine").unwrap()["items"], json!([]));
    // Reverting the revert is redo.
    app.change_revert("mine", "c-0002").unwrap();
    assert!(dir.join(&file).is_file() && dir.join(&base_file).is_file());
    assert_eq!(package_doc::read(&data, "mine").unwrap()["items"].as_array().unwrap().len(), 1);
}

#[test]
fn picking_a_waiting_entry_for_comparison_does_not_decide_it() {
    let mut app = App::new();
    app.past = crate::ui::past_sample::waiting();
    app.past.page.saves_open = true;
    let mut api = Api::new();
    let page = call(&mut api, &mut app, m::CHANGE_TIMELINE, json!({"pick":"outpost","comparison":"line"}));
    assert_eq!(page["picked"], "outpost");
    assert!(!app.past.page.saves_open);
    assert_eq!(page["comparison"], "line");
    assert!(page["entries"].as_array().unwrap().iter().any(|e| e["key"] == "outpost" && e["waiting"] == true));
    assert_eq!(app.past.front().unwrap().0.stands, crate::app::past::Stands::Waiting);
}

fn shown_speed(api: &mut Api, app: &mut App) -> Value {
    let tag = weap_ref(app);
    call(api, app, m::TAG_READ, json!({"tag": tag}))["fields"]["speed"].clone()
}

fn save_weapon(api: &mut Api, app: &mut App) {
    let tag = weap_ref(app);
    call(api, app, m::TAG_SAVE, json!({"tag": tag}));
}

#[test]
fn an_open_level_shows_at_once_what_history_put_back() {
    let t = Temp::new("changes-follow");
    let mut app = open(&t);
    let mut api = Api::new();
    let disc = shown_speed(&mut api, &mut app);
    for v in [4.0, 5.0] {
        set_speed(&mut api, &mut app, v);
        save_weapon(&mut api, &mut app);
    }
    let rev = app.tags.rev();

    app.change_revert("mine", "c-0002").unwrap();
    assert_eq!(shown_speed(&mut api, &mut app), json!(4.0));
    assert!(app.tags.rev() != rev, "what is drawn of it is drawn again");
    assert!(!app.tags.is_changed(weap_id()), "nothing is unsaved for it");
    // The value it had is an edit again, and taking that back is not one.
    app.tags.undo().unwrap();
    assert_eq!(shown_speed(&mut api, &mut app), json!(5.0));
    assert!(app.tags.is_changed(weap_id()));
    app.tags.redo().unwrap();
    assert_eq!(shown_speed(&mut api, &mut app), json!(4.0));
    assert!(!app.tags.is_changed(weap_id()));

    // Undone again, and with the first change gone it is the disc's.
    app.change_revert("mine", "c-0003").unwrap();
    assert_eq!(shown_speed(&mut api, &mut app), json!(5.0));
    app.change_revert("mine", "c-0004").unwrap();
    let value = format!("{}/0", app.patches_read("mine").unwrap()[0].id);
    app.value_out("mine", &value).unwrap();
    assert_eq!(shown_speed(&mut api, &mut app), disc);
    assert!(!app.tags.is_changed(weap_id()) && !app.tags.is_edited(weap_id()));
}

#[test]
fn an_unsaved_edit_stays_over_what_history_put_back() {
    let t = Temp::new("changes-follow-draft");
    let mut app = open(&t);
    let mut api = Api::new();
    let tag = weap_ref(&app);
    let disc = shown_speed(&mut api, &mut app);
    set_speed(&mut api, &mut app, 4.0);
    save_weapon(&mut api, &mut app);
    // One edit of the same value, and one of another.
    set_speed(&mut api, &mut app, 6.0);
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": tag, "path": "parts[0].value", "value": 9}));

    app.change_revert("mine", "c-0001").unwrap();
    assert_eq!(saved_speed(&app, "mine"), None);
    assert_eq!(shown_speed(&mut api, &mut app), json!(6.0));
    let read = call(&mut api, &mut app, m::TAG_READ, json!({"tag": tag}));
    assert_eq!(read["fields"]["parts"][0]["value"], json!(9));
    assert!(app.log().iter().any(|l| l.status.text().contains("keeps your unsaved change")));
    // Undo takes the edit off what went back, not off what was saved then.
    app.tags.undo().unwrap();
    app.tags.undo().unwrap();
    assert_eq!(shown_speed(&mut api, &mut app), disc);
    assert!(!app.tags.is_changed(weap_id()));
}

#[test]
fn a_list_that_history_put_back_keeps_the_unsaved_edits_beside_it() {
    use crate::app::tag_tests::{app_with_registry, map_at_end, registry};
    let t = Temp::new("changes-follow-list");
    let (mut app, _, _) = app_with_registry(&t.0, map_at_end(), registry());
    app.dispatch(Action::SetAllowGrowth(true));
    app.edits_to_target();
    let data = app.data_root();
    package_doc::new(&data, "mine", "Mine").unwrap();
    package_doc::edit_target(&data, Some("mine"), false).unwrap();
    let mut api = Api::new();
    let tag = weap_ref(&app);
    let entries = |app: &mut App, api: &mut Api| {
        call(api, app, m::TAG_READ, json!({"tag": tag}))["fields"]["parts"].as_array().unwrap().len()
    };
    let had = entries(&mut app, &mut api);
    call(&mut api, &mut app, m::TAG_BLOCK_ADD, json!({"tag": tag, "path": "parts"}));
    save_weapon(&mut api, &mut app);
    set_speed(&mut api, &mut app, 6.0);

    app.change_revert("mine", "c-0001").unwrap();
    assert_eq!(entries(&mut app, &mut api), had);
    assert_eq!(shown_speed(&mut api, &mut app), json!(6.0));
    assert!(app.recovered_draft().is_none(), "nothing is asked about it");
}
