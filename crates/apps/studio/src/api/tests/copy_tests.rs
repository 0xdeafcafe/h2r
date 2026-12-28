//! `copy.*` and the change set that comes back from one
//! (docs/apps/studio/agent-api/studio-tools.md, "A copy of its own"): the
//! owner's window and the Studio with no window that has the copy, side by
//! side, with invented levels.

use super::tools_tests::{BLASTER, good, tool, weapon};
use super::*;
use crate::app::assistants::WorksIn;
use crate::app::change_sets::{ChangeSet, Entry};
use crate::app::review::{Kind, State, Target};

/// Has the open level copied, the way the owner's window does it.
fn copied(api: &mut Api, app: &mut App) -> Value {
    api.window = true;
    app.assistants.set_works_in(WorksIn::Copy).unwrap();
    let copy = call(api, app, m::COPY_START, json!({}));
    assert_eq!(copy["works_in"], "copy", "{copy}");
    copy
}

/// What an example of `copy.*` needs there.
pub(super) fn setup(api: &mut Api, app: &mut App, t: &Temp, name: &str) {
    match name {
        m::COPY_OPEN | m::COPY_SET => {
            let copy = copied(api, app);
            api.window = false;
            let dir = t.path("out/copy");
            std::fs::create_dir_all(t.path("out")).unwrap();
            std::fs::rename(copy["dir"].as_str().unwrap(), &dir).unwrap();
            if name == m::COPY_SET {
                call(api, app, m::COPY_OPEN, json!({"dir": dir}));
            }
        }
        m::COPY_READ | m::COPY_TAKE => {
            let edit = json!({"id": "netgame_flags[0]", "position": [7.0, 8.0, 9.0]});
            let (was, now) = (json!([1.0, 1.0, 1.0]), json!([7.0, 8.0, 9.0]));
            let entry = Entry { edit, was, now, stood: Vec::new(), held: None, added: None, take: false, out: false };
            let set = ChangeSet {
                id: "example".into(),
                title: "The flag nearer the wall".into(),
                level: app.loaded_map().unwrap().to_owned(),
                package: "scratch".into(),
                entries: vec![entry],
                left_out: 0,
            };
            app.keep_change_set(&set).unwrap();
            app.review_add(Kind::ChangeSet, &set.title, "", Some(Target::ChangeSet(set.id.clone())), None).unwrap();
        }
        _ => {}
    }
}

/// The owner's Studio and the one that has the copy.
struct Two {
    api: Api,
    app: App,
    theirs: (Api, App),
    dir: PathBuf,
}

impl Drop for Two {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Two {
    /// A copy of what `app` has open. `ready` makes the other Studio read
    /// tags as this one does.
    fn of(mut app: App, ready: impl Fn(&mut App)) -> Self {
        let mut api = Api::new();
        let copy = copied(&mut api, &mut app);
        let dir = PathBuf::from(copy["dir"].as_str().unwrap());
        let mut other = App::new();
        other.set_data_root(copy["data"].as_str().unwrap().into());
        // As `h2studio` does before it opens anything.
        other.edits_to_target();
        ready(&mut other);
        let mut theirs = (Api::new(), other);
        let opened = call(&mut theirs.0, &mut theirs.1, m::COPY_OPEN, json!({"dir": dir}));
        assert_eq!((&opened["id"], &opened["level"]), (&copy["id"], &copy["level"]));
        Two { api, app, theirs, dir }
    }

    fn weapon(t: &Temp) -> Self {
        Self::of(weapon(t), |app| app.tags = crate::app::TagDoc::new(crate::app::tag_tests::registry()))
    }

    /// An assistant's change in the copy.
    fn change(&mut self, edits: Value) -> Value {
        good(&mut self.theirs.0, &mut self.theirs.1, "change", json!({"edits": edits}))
    }

    /// What the copy has goes before the owner.
    fn offer(&mut self) -> Value {
        let made = call(&mut self.theirs.0, &mut self.theirs.1, m::COPY_SET, json!({}));
        let arguments = json!({"do": "offer", "label": "a quicker blaster", "note": "it felt slow"});
        let said = call(&mut self.api, &mut self.app, m::TOOLS_CALL, json!({"name": "history", "arguments": arguments, "set": made["set"]}));
        assert!(said["failed"].is_null(), "{said}");
        said["data"].clone()
    }

    fn read(&mut self, offered: &Value) -> Value {
        call(&mut self.api, &mut self.app, m::COPY_READ, json!({"id": offered["set"]}))
    }

    /// The owner's Accept, in the window.
    fn accept(&mut self, offered: &Value) -> Result<String, String> {
        self.app.review_resolve(offered["review"].as_u64().unwrap(), State::Accepted, None)
    }

    /// The owner's own edit of the weapon.
    fn set(&mut self, path: &str, value: Value) {
        call(&mut self.api, &mut self.app, m::TAG_SET, json!({"tag": BLASTER, "path": path, "value": value}));
    }

    fn value(&mut self, path: &str) -> Value {
        good(&mut self.api, &mut self.app, "read", json!({"id": BLASTER, "path": path}))["data"]["value"].clone()
    }
}

#[test]
fn a_copy_has_what_is_unsaved_and_its_edits_come_back_as_one_step() {
    let t = Temp::new("copy-round");
    let mut app = weapon(&t);
    let was = {
        // The owner has moved the flag and not saved it.
        call(&mut Api::new(), &mut app, m::SCENARIO_MOVE, json!({"block": "netgame_flags", "index": 0, "position": [1, 2, 3]}));
        app.edit_steps(true, 9)
    };
    let mut two = Two::of(app, |app| app.tags = crate::app::TagDoc::new(crate::app::tag_tests::registry()));
    assert_eq!(flag_position(&two.theirs.1), [1.0, 2.0, 3.0]);
    assert_eq!(two.app.edit_steps(true, 9), was, "copying is no edit and no save");

    two.change(json!([{"id": BLASTER, "path": "speed", "times": 2}, {"id": "netgame_flags[0]", "position": [7, 8, 9]}]));
    two.change(json!([{"id": BLASTER, "path": "mode", "value": "off"}]));
    // What was taken back in the copy is not offered.
    two.change(json!([{"id": BLASTER, "path": "parts[0].value", "value": 99}]));
    good(&mut two.theirs.0, &mut two.theirs.1, "history", json!({"do": "undo"}));
    assert_eq!((two.value("speed"), flag_position(&two.app)), (json!(2.5), [1.0, 2.0, 3.0]));

    let offered = two.offer();
    assert_eq!((&offered["edits"], &offered["left_out"]), (&json!(3), &json!(0)), "{offered}");
    assert_eq!(offered["not_as_made"], json!([]));
    assert_eq!(two.app.edit_steps(true, 9), was, "nothing is made before the owner says so");
    let read = two.read(&offered);
    assert_eq!((&read["state"], &read["title"]), (&json!("pending"), &json!("a quicker blaster")));
    assert!(read["rows"].as_array().unwrap().iter().all(|row| row["stands"] == "fits"), "{read}");

    let receipt = two.accept(&offered).unwrap();
    assert_eq!(receipt, format!("review {}: accepted; 3 edits are made, not saved yet", offered["review"]));
    assert_eq!((two.value("speed"), two.value("mode")), (json!(5.0), json!("off")));
    assert_eq!(flag_position(&two.app), [7.0, 8.0, 9.0]);
    assert_eq!(two.value("parts[0].value"), 7);
    call(&mut two.api, &mut two.app, m::DOC_UNDO, json!({}));
    assert_eq!((two.value("speed"), two.value("mode"), flag_position(&two.app)), (json!(2.5), json!("auto"), [1.0, 2.0, 3.0]));
}

#[test]
fn a_clash_is_named_field_by_field_and_the_owner_chooses() {
    let t = Temp::new("copy-clash");
    let mut two = Two::weapon(&t);
    two.change(json!([{"id": BLASTER, "path": "speed", "value": 4.0}, {"id": BLASTER, "path": "mode", "value": "off"}, {"id": BLASTER, "path": "parts[1].value", "value": 3}]));
    // Meanwhile the owner makes it quicker too, and makes the same choice
    // of its mode.
    two.set("speed", json!(3.0));
    two.set("mode", json!("off"));
    let offered = two.offer();
    let odd = offered["not_as_made"].as_array().unwrap();
    assert_eq!(odd.len(), 1, "{offered}");
    assert_eq!((&odd[0]["stands"], &odd[0]["path"]), (&json!("clash"), &json!("speed")));
    assert_eq!((&odd[0]["was"], &odd[0]["now"], &odd[0]["owners"]), (&json!(2.5), &json!(4.0), &json!(3.0)));
    let read = two.read(&offered);
    let stands: Vec<&str> = read["rows"].as_array().unwrap().iter().map(|row| row["stands"].as_str().unwrap()).collect();
    assert_eq!(stands, ["clash", "same", "fits"], "{read}");

    // The choice is not an assistant's, however it asks.
    let take = json!({"id": offered["set"], "row": 0, "take": true});
    let said = tool(&mut two.api, &mut two.app, "call", json!({"method": m::COPY_TAKE, "params": take}));
    assert_eq!(said["refused"]["why"], "verdict", "{said}");
    let review = offered["review"].as_u64().unwrap();
    let verdict = two.api.call(&mut two.app, m::REVIEW_RESOLVE, json!({"id": review, "verdict": "accepted"}));
    assert_eq!(code_of(verdict), code::REFUSED);

    call(&mut two.api, &mut two.app, m::COPY_TAKE, take);
    two.accept(&offered).unwrap();
    assert_eq!((two.value("speed"), two.value("parts[1].value")), (json!(4.0), json!(3)));
}

#[test]
fn a_clash_nobody_chose_on_leaves_the_owners_own() {
    let t = Temp::new("copy-keep");
    let mut two = Two::weapon(&t);
    two.change(json!([{"id": BLASTER, "path": "speed", "value": 4.0}, {"id": BLASTER, "path": "mode", "value": "off"}]));
    two.set("speed", json!(3.0));
    let offered = two.offer();
    let line = two.accept(&offered).unwrap();
    assert!(line.contains("1 left as yours are"), "{line}");
    assert_eq!((two.value("speed"), two.value("mode")), (json!(3.0), json!("off")));
    // What was decided is not offered again: the next work is a new copy's.
    let made = call(&mut two.theirs.0, &mut two.theirs.1, m::COPY_SET, json!({}));
    let said = call(&mut two.api, &mut two.app, m::TOOLS_CALL, json!({"name": "history", "arguments": {"do": "offer"}, "set": made["set"]}));
    assert_eq!(said["failed"], true, "{said}");
}

#[test]
fn an_edit_in_a_list_that_changed_is_never_made_on_another_thing() {
    let t = Temp::new("copy-moved");
    let mut two = Two::weapon(&t);
    two.change(json!([{"id": BLASTER, "path": "parts[1].value", "value": 3}, {"id": "netgame_flags[0]", "position": [7, 8, 9]}]));
    call(&mut two.api, &mut two.app, m::TAG_BLOCK_REMOVE, json!({"tag": BLASTER, "path": "parts", "index": 0}));
    let offered = two.offer();
    let odd = offered["not_as_made"].as_array().unwrap();
    assert_eq!((odd.len(), &odd[0]["stands"]), (1, &json!("moved")), "{offered}");
    assert!(odd[0]["why"].as_str().unwrap().contains("had 2"), "{offered}");
    two.accept(&offered).unwrap();
    assert_eq!(two.value("parts[0].value"), 9);
    assert_eq!(flag_position(&two.app), [7.0, 8.0, 9.0]);
}

#[test]
fn a_second_offer_takes_the_place_of_the_first() {
    let t = Temp::new("copy-again");
    let mut two = Two::weapon(&t);
    two.change(json!([{"id": BLASTER, "path": "speed", "value": 4.0}]));
    let first = two.offer();
    two.change(json!([{"id": BLASTER, "path": "speed", "value": 6.0}]));
    let second = two.offer();
    assert_eq!((&first["review"], &first["set"]), (&second["review"], &second["set"]));
    let read = two.read(&second);
    assert_eq!((&read["rows"][0]["was"], &read["rows"][0]["now"]), (&json!(2.5), &json!(6.0)), "{read}");
    assert_eq!(read["edits"], 1);
}

#[test]
fn texts_come_back_as_drafts() {
    const ID: &str = "string:0x08000001";
    let t = Temp::new("copy-texts");
    let map = t.path("texts.map");
    let mut bytes = fixture::fixture_with_string(0x0800_0001, "Hello");
    // Strings lists rows through a unic tag. Point its English span at
    // the one row in the fixture's locale table.
    let (unic, size) = (0x1600, ::tags::localization::Unic::SIZE);
    let mut classes = fixture::CLASSES.to_vec();
    classes.extend([*b"matg", *b"unic"]);
    let mut payloads = fixture::PAYLOADS.to_vec();
    payloads.extend([(0x1300, 0x284), (unic, size)]);
    let mut names = fixture::NAMES.to_vec();
    names.extend_from_slice(b"globals\\locale\0ui\\test\\words\0");
    fixture::tag_names(&mut bytes, &names);
    fixture::tag_index(&mut bytes, &classes, &payloads);
    fixture::put(&mut bytes, fixture::INDEX + 16, fixture::id(4).0);
    let english_count = fixture::META_FILE + unic + 0x12;
    bytes[english_count..][..2].copy_from_slice(&1i16.to_le_bytes());
    std::fs::write(&map, bytes).unwrap();
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    app.dispatch(Action::OpenSource(map));
    let mut two = Two::of(app, |_| {});
    two.change(json!([{"id": ID, "path": "en", "value": "Hello there"}]));
    let offered = two.offer();
    assert_eq!(offered["not_as_made"], json!([]), "{offered}");
    two.accept(&offered).unwrap();
    let read = good(&mut two.api, &mut two.app, "read", json!({"id": ID}));
    assert_eq!(read["data"]["texts"]["en"], "Hello there", "{read}");
    assert_eq!(read["data"]["unsaved"], json!(["en"]), "{read}");
}

#[test]
fn an_assistant_with_a_copy_to_work_in_does_not_edit_the_owners_level() {
    let t = Temp::new("copy-refused");
    let (mut api, mut app) = (Api::new(), weapon(&t));
    let edits = json!({"edits": [{"id": BLASTER, "path": "speed", "value": 4.0}]});
    // Live is how it is until the owner says otherwise.
    api.window = true;
    let live = call(&mut api, &mut app, m::COPY_START, json!({}));
    assert_eq!((&live["works_in"], live["why"].is_string()), (&json!("live"), true));
    good(&mut api, &mut app, "change", edits.clone());

    // The switch is the owner's.
    let said = tool(&mut api, &mut app, "call", json!({"method": m::COPY_SETTING, "params": {"works_in": "copy"}}));
    assert_eq!(said["refused"]["why"], "verdict", "{said}");
    call(&mut api, &mut app, m::COPY_SETTING, json!({"works_in": "copy"}));
    let said = tool(&mut api, &mut app, "change", edits.clone());
    assert_eq!(said["failed"], true, "{said}");
    assert!(said["text"].as_str().unwrap().contains("work in a copy"), "{said}");
    // With no window nobody works beside it.
    api.window = false;
    good(&mut api, &mut app, "change", edits);
}

#[test]
fn what_the_package_adds_is_in_the_copy_once() {
    let t = Temp::new("copy-once");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    app.edits_to_target();
    app.tags = crate::app::TagDoc::new(crate::app::tag_tests::registry());
    let map = t.path("weapon.map");
    std::fs::write(&map, crate::app::tag_tests::map_at_end()).unwrap();
    app.dispatch(Action::OpenSource(map));
    let mut api = Api::new();
    call(&mut api, &mut app, m::TAG_BLOCK_DUPLICATE, json!({"tag": BLASTER, "path": "parts", "index": 0}));
    app.dispatch(Action::Save);
    let parts = |api: &mut Api, app: &mut App| good(api, app, "read", json!({"id": BLASTER, "path": "parts"}))["data"]["total"].clone();
    assert_eq!(parts(&mut api, &mut app), 3);
    let mut two = Two::of(app, |app| app.tags = crate::app::TagDoc::new(crate::app::tag_tests::registry()));
    let (api, app) = &mut two.theirs;
    assert_eq!(parts(api, app), 3);
}
