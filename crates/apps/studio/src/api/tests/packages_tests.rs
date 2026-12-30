//! `package.*` over invented packages under a temporary data root (no game
//! data): the document's edits, the set file's rules and the checks
//! (docs/apps/studio/agent-api/agent-api.md, "Packages").

use super::*;

fn setup(name: &str) -> (Temp, App, Api) {
    let t = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    (t, app, Api::new())
}

fn new_package(api: &mut Api, app: &mut App, id: &str) {
    call(api, app, m::PACKAGE_NEW, json!({"id": id, "name": id}));
}

fn require(api: &mut Api, app: &mut App, id: &str, requires: &[&str]) -> Reply {
    api.call(
        app,
        m::PACKAGE_SET,
        json!({"id": id, "path": "requires", "value": requires}),
    )
}

fn ids(v: &Value) -> Vec<String> {
    v["packages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_owned())
        .collect()
}

fn message(r: Reply) -> (i64, String) {
    match r {
        Ok(v) => panic!("expected an error, got {v}"),
        Err(e) => (e.code, e.message),
    }
}

#[test]
fn a_new_package_is_listed_read_and_locked() {
    let (t, mut app, mut api) = setup("pkg-new");
    let v = call(
        &mut api,
        &mut app,
        m::PACKAGE_NEW,
        json!({"id": "mine", "name": "Mine"}),
    );
    assert_eq!(v["items"], 0);
    let dir = t.path("data/packages/mine");
    assert!(dir.join("package.toml").is_file());
    assert!(dir.join("package.lock").is_file());

    let list = call(&mut api, &mut app, m::PACKAGE_LIST, json!({}));
    let mine = list["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "mine")
        .unwrap();
    assert_eq!(mine["origin"], "local");
    assert_eq!(mine["editable"], true);
    assert_eq!(mine["on"], true);
    assert_eq!(mine["target"], false);

    let read = call(&mut api, &mut app, m::PACKAGE_READ, json!({"id": "mine"}));
    assert_eq!(read["package"]["name"], "Mine");
    assert_eq!(read["items"], json!([]));
    assert_eq!(read["problems"], json!([]));

    // An id that is taken, malformed or reserved is refused.
    for (id, code) in [
        ("mine", code::REFUSED),
        ("Mine!", code::INVALID_PARAMS),
        ("core", code::REFUSED),
        ("ui", code::REFUSED),
    ] {
        assert_eq!(
            code_of(api.call(&mut app, m::PACKAGE_NEW, json!({"id": id, "name": "x"}))),
            code,
            "{id}"
        );
    }
}

#[test]
fn set_edits_the_header_and_refuses_what_would_not_read() {
    let (t, mut app, mut api) = setup("pkg-set");
    new_package(&mut api, &mut app, "mine");
    call(
        &mut api,
        &mut app,
        m::PACKAGE_SET,
        json!({"id": "mine", "path": "credit.authors", "value": ["Someone"]}),
    );
    call(
        &mut api,
        &mut app,
        m::PACKAGE_SET,
        json!({"id": "mine", "path": "description", "value": "Words."}),
    );
    let read = call(&mut api, &mut app, m::PACKAGE_READ, json!({"id": "mine"}));
    assert_eq!(read["credit"]["authors"], json!(["Someone"]));
    assert_eq!(read["package"]["description"], "Words.");
    // A missing value removes an optional field.
    call(
        &mut api,
        &mut app,
        m::PACKAGE_SET,
        json!({"id": "mine", "path": "description"}),
    );
    let read = call(&mut api, &mut app, m::PACKAGE_READ, json!({"id": "mine"}));
    assert!(read["package"].get("description").is_none(), "{read}");

    let before = std::fs::read_to_string(t.path("data/packages/mine/package.toml")).unwrap();
    for (path, value) in [
        ("id", json!("other")),
        ("format", json!(2)),
        ("nonsense", json!(1)),
        ("name", json!(7)),
        ("name", json!("  ")),
        ("requires", json!(["Not A Slug"])),
        ("requires", json!(["mine"])),
        ("on.the.table", json!(1)),
    ] {
        let r = api.call(
            &mut app,
            m::PACKAGE_SET,
            json!({"id": "mine", "path": path, "value": value}),
        );
        assert!(r.is_err(), "{path} {value}");
    }
    assert_eq!(
        std::fs::read_to_string(t.path("data/packages/mine/package.toml")).unwrap(),
        before
    );
    // A built-in package is read, never written.
    let (c, why) = message(api.call(
        &mut app,
        m::PACKAGE_SET,
        json!({"id": "pogo", "path": "name", "value": "Mine"}),
    ));
    assert_eq!(c, code::REFUSED);
    assert!(why.contains("built in"), "{why}");
}

#[test]
fn a_cycle_through_requires_is_refused_and_the_manifest_stays() {
    let (t, mut app, mut api) = setup("pkg-cycle");
    new_package(&mut api, &mut app, "a");
    new_package(&mut api, &mut app, "b");
    require(&mut api, &mut app, "b", &["a"]).unwrap();
    let before = std::fs::read_to_string(t.path("data/packages/a/package.toml")).unwrap();
    let (c, why) = message(require(&mut api, &mut app, "a", &["b"]));
    assert_eq!(c, code::REFUSED);
    assert!(why.contains("cycle"), "{why}");
    assert_eq!(
        std::fs::read_to_string(t.path("data/packages/a/package.toml")).unwrap(),
        before
    );
}

#[test]
fn always_on_packages_cannot_be_switched_off_by_a_call_or_a_set_file() {
    let (t, mut app, mut api) = setup("pkg-always");
    for id in ["core", "ui"] {
        let (c, why) =
            message(api.call(&mut app, m::PACKAGE_ENABLE, json!({"id": id, "on": false})));
        assert_eq!(c, code::REFUSED);
        assert!(
            why.contains(&format!("{id:?}")) && why.contains("always on"),
            "{why}"
        );
    }
    assert!(!t.path("data/packages/set.toml").exists());

    // A set.toml written by hand that does the same is named by the list.
    std::fs::create_dir_all(t.path("data/packages")).unwrap();
    std::fs::write(t.path("data/packages/set.toml"), "off = [\"core\"]\n").unwrap();
    let list = call(&mut api, &mut app, m::PACKAGE_LIST, json!({}));
    let problems = list["problems"].to_string();
    assert!(
        problems.contains("core") && problems.contains("always on"),
        "{problems}"
    );
    // The same file stops a write that would build on it.
    let (c, why) = message(api.call(&mut app, m::PACKAGE_ORDER, json!({"ids": ["pogo"]})));
    assert_eq!(c, code::REFUSED);
    assert!(why.contains("core"), "{why}");
}

#[test]
fn enable_writes_the_set_file_and_names_what_it_leaves_out() {
    let (t, mut app, mut api) = setup("pkg-enable");
    new_package(&mut api, &mut app, "a");
    new_package(&mut api, &mut app, "b");
    require(&mut api, &mut app, "b", &["a"]).unwrap();
    let v = call(
        &mut api,
        &mut app,
        m::PACKAGE_ENABLE,
        json!({"id": "a", "on": false}),
    );
    assert_eq!(v["off"], json!(["a"]));
    assert_eq!(v["left_out"][0]["package"], "b");
    let list = call(&mut api, &mut app, m::PACKAGE_LIST, json!({}));
    let row = |id: &str| {
        list["packages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(row("a")["on"], false);
    assert_eq!(row("b")["on"], false);
    assert!(row("b")["why"].as_str().unwrap().contains("a"));
    let text = std::fs::read_to_string(t.path("data/packages/set.toml")).unwrap();
    assert!(text.contains("\"a\""), "{text}");

    call(
        &mut api,
        &mut app,
        m::PACKAGE_ENABLE,
        json!({"id": "a", "on": true}),
    );
    let list = call(&mut api, &mut app, m::PACKAGE_LIST, json!({}));
    assert!(
        list["packages"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["id"] != "a" || p["on"] == true)
    );
    assert_eq!(
        code_of(api.call(
            &mut app,
            m::PACKAGE_ENABLE,
            json!({"id": "nothing", "on": true})
        )),
        code::INVALID_PARAMS
    );
}

#[test]
fn an_order_that_breaks_requires_is_refused_naming_both() {
    let (t, mut app, mut api) = setup("pkg-order");
    new_package(&mut api, &mut app, "a");
    new_package(&mut api, &mut app, "b");
    new_package(&mut api, &mut app, "c");
    require(&mut api, &mut app, "b", &["a"]).unwrap();

    let (c, why) = message(api.call(&mut app, m::PACKAGE_ORDER, json!({"ids": ["b", "a"]})));
    assert_eq!(c, code::REFUSED);
    assert!(why.contains("\"b\"") && why.contains("\"a\""), "{why}");
    assert!(!t.path("data/packages/set.toml").exists());

    // Unknown and repeated ids are wrong params.
    for ids in [json!(["a", "nothing"]), json!(["a", "a"])] {
        assert_eq!(
            code_of(api.call(&mut app, m::PACKAGE_ORDER, json!({"ids": ids}))),
            code::INVALID_PARAMS
        );
    }

    // A good order is written and is the load order of the independent ones.
    let v = call(
        &mut api,
        &mut app,
        m::PACKAGE_ORDER,
        json!({"ids": ["c", "a", "b"]}),
    );
    assert_eq!(v["order"], json!(["c", "a", "b"]));
    let list = call(&mut api, &mut app, m::PACKAGE_LIST, json!({}));
    let all = ids(&list);
    let at = |id: &str| all.iter().position(|i| i == id).unwrap();
    assert!(at("c") < at("a") && at("a") < at("b"), "{all:?}");
}

#[test]
fn check_names_a_cache_map_a_bundle_and_a_dataset_folder() {
    let (t, mut app, mut api) = setup("pkg-check");
    new_package(&mut api, &mut app, "bad");
    let dir = t.path("data/packages/bad");
    std::fs::write(dir.join("lockout.map"), b"x").unwrap();
    std::fs::write(dir.join("pack.h2tag"), b"x").unwrap();
    std::fs::create_dir_all(dir.join("voice/dataset")).unwrap();
    std::fs::write(dir.join("voice/dataset/a.wav"), b"x").unwrap();

    let v = call(&mut api, &mut app, m::PACKAGE_CHECK, json!({"id": "bad"}));
    assert_eq!(v["ok"], false);
    let text = v["findings"].to_string();
    for want in [
        "lockout.map: a cache map",
        "pack.h2tag: a .h2tag bundle",
        "voice/dataset: a voice dataset or model weights folder",
    ] {
        assert!(text.contains(want), "{want} in {text}");
    }
    // Read says the same.
    let read = call(&mut api, &mut app, m::PACKAGE_READ, json!({"id": "bad"}));
    assert!(read["problems"].to_string().contains("a cache map"));

    // A clean package is ok.
    new_package(&mut api, &mut app, "clean");
    let v = call(&mut api, &mut app, m::PACKAGE_CHECK, json!({"id": "clean"}));
    assert_eq!(v["ok"], true, "{v}");
}

#[test]
fn check_finds_two_packages_adding_one_tag() {
    let (t, mut app, mut api) = setup("pkg-conflict");
    for id in ["one", "two"] {
        new_package(&mut api, &mut app, id);
        let dir = t.path(&format!("data/packages/{id}"));
        std::fs::write(dir.join("t.jpt!.yaml"), "fields: {}\n").unwrap();
        call(
            &mut api,
            &mut app,
            m::PACKAGE_ITEM_ADD,
            json!({"id": id, "item": {"kind": "tag", "source": "t.jpt!.yaml", "tag": "invented\\dmg"}}),
        );
    }
    let v = call(&mut api, &mut app, m::PACKAGE_CHECK, json!({"id": "two"}));
    assert!(v["findings"].to_string().contains("adds tag"), "{v}");
    assert!(v["findings"].as_array().unwrap().iter().any(|f| f["kind"] == "conflict"), "{v}");
}

#[test]
fn items_are_added_set_and_removed_with_the_lock_following() {
    let (t, mut app, mut api) = setup("pkg-items");
    new_package(&mut api, &mut app, "mine");
    let dir = t.path("data/packages/mine");
    std::fs::write(dir.join("note.txt"), "a note").unwrap();
    let v = call(
        &mut api,
        &mut app,
        m::PACKAGE_ITEM_ADD,
        json!({"id": "mine", "item": {"kind": "data", "source": "note.txt"}}),
    );
    assert_eq!(v["item"], 0);
    assert_eq!(v["asset"], "item:mine:0");
    assert!(
        std::fs::read_to_string(dir.join("package.lock"))
            .unwrap()
            .contains("note.txt")
    );

    call(
        &mut api,
        &mut app,
        m::PACKAGE_ITEM_SET,
        json!({"id": "mine", "index": 0, "path": "maps", "value": ["lockout"]}),
    );
    let read = call(&mut api, &mut app, m::PACKAGE_READ, json!({"id": "mine"}));
    assert_eq!(read["items"][0]["maps"], json!(["lockout"]));
    assert_eq!(read["items"][0]["builder"], "data");
    assert_eq!(read["items"][0]["builds"], json!([]));
    assert_eq!(read["items"][0]["changes_map"], false);

    // Refused: a file that is not there, a path out of the folder, an
    // unknown key, an index past the end. The manifest does not change.
    let before = std::fs::read_to_string(dir.join("package.toml")).unwrap();
    for params in [
        json!({"id": "mine", "item": {"kind": "data", "source": "gone.txt"}}),
        json!({"id": "mine", "item": {"kind": "data", "source": "../note.txt"}}),
        json!({"id": "mine", "item": {"kind": "data", "source": "note.txt", "colour": 1}}),
        json!({"id": "mine", "item": {"kind": "data", "source": "note.txt"}, "at": 9}),
        json!({"id": "mine", "item": {"kind": "map"}}),
    ] {
        assert!(
            api.call(&mut app, m::PACKAGE_ITEM_ADD, params.clone())
                .is_err(),
            "{params}"
        );
    }
    assert_eq!(
        std::fs::read_to_string(dir.join("package.toml")).unwrap(),
        before
    );
    assert_eq!(
        code_of(api.call(
            &mut app,
            m::PACKAGE_ITEM_REMOVE,
            json!({"id": "mine", "index": 4})
        )),
        code::INVALID_PARAMS
    );

    let v = call(
        &mut api,
        &mut app,
        m::PACKAGE_ITEM_REMOVE,
        json!({"id": "mine", "index": 0}),
    );
    assert_eq!(v["items"], 0);
    assert!(dir.join("note.txt").is_file());
    assert!(
        !std::fs::read_to_string(dir.join("package.lock"))
            .unwrap()
            .contains("note.txt")
    );
}

#[test]
fn the_edit_target_is_read_set_cleared_and_the_default_id() {
    let (t, mut app, mut api) = setup("pkg-target");
    new_package(&mut api, &mut app, "mine");
    std::fs::write(t.path("data/packages/mine/note.txt"), "x").unwrap();
    let item = json!({"item": {"kind": "data", "source": "note.txt"}});

    let v = call(&mut api, &mut app, m::PACKAGE_TARGET, json!({}));
    assert_eq!(v["target"], Value::Null);
    // With no id and no target, a call goes to Unsorted (`scratch`), made
    // when it is not there; nothing asks.
    let v = call(&mut api, &mut app, m::PACKAGE_CHECK, json!({}));
    assert_eq!(v["id"], "scratch", "{v}");
    std::fs::write(t.path("data/packages/scratch/note.txt"), "x").unwrap();
    let v = call(&mut api, &mut app, m::PACKAGE_ITEM_ADD, item.clone());
    assert_eq!(v["id"], "scratch", "{v}");
    let read = call(&mut api, &mut app, m::PACKAGE_READ, json!({"id": "scratch"}));
    assert_eq!(read["items"].as_array().unwrap().len(), 1);
    // A built-in package and one that is not there cannot be the target.
    assert_eq!(
        code_of(api.call(&mut app, m::PACKAGE_TARGET, json!({"id": "pogo"}))),
        code::REFUSED
    );
    assert_eq!(
        code_of(api.call(&mut app, m::PACKAGE_TARGET, json!({"id": "nothing"}))),
        code::INVALID_PARAMS
    );

    let v = call(&mut api, &mut app, m::PACKAGE_TARGET, json!({"id": "mine"}));
    assert_eq!(v["target"], "mine");
    let list = call(&mut api, &mut app, m::PACKAGE_LIST, json!({}));
    assert_eq!(list["target"], "mine");
    call(&mut api, &mut app, m::PACKAGE_ITEM_ADD, item);
    let read = call(&mut api, &mut app, m::PACKAGE_READ, json!({"id": "mine"}));
    assert_eq!(read["items"].as_array().unwrap().len(), 1);
    assert_eq!(read["target"], true);

    let v = call(
        &mut api,
        &mut app,
        m::PACKAGE_TARGET,
        json!({"clear": true}),
    );
    assert_eq!(v["target"], Value::Null);
    assert_eq!(call(&mut api, &mut app, m::PACKAGE_CHECK, json!({}))["id"], "scratch");
}

#[test]
fn build_and_play_need_a_source_and_a_pairing() {
    let (_t, mut app, mut api) = setup("pkg-build");
    new_package(&mut api, &mut app, "mine");
    // No source is open.
    assert_eq!(
        code_of(api.call(&mut app, m::PACKAGE_BUILD, json!({"id": "mine"}))),
        code::NO_DOCUMENT
    );
    // No pairing.
    assert_eq!(
        code_of(api.call(
            &mut app,
            m::PACKAGE_PLAY,
            json!({"id": "mine", "map": "example"})
        )),
        code::REFUSED
    );
}

#[test]
fn build_reports_a_row_per_map_the_package_touches() {
    let t = Temp::new("pkg-build-map");
    let mut app = app(&t);
    let mut api = Api::new();
    new_package(&mut api, &mut app, "mine");
    let dir = t.path("data/packages/mine");
    // A package with nothing for the map: the named map answers untouched.
    let v = call(
        &mut api,
        &mut app,
        m::PACKAGE_BUILD,
        json!({"id": "mine", "map": "example"}),
    );
    assert_eq!(v["maps"][0]["map"], "example");
    assert_eq!(v["maps"][0]["touched"], false);
    // With no map named, a map it does not touch is left out.
    let v = call(&mut api, &mut app, m::PACKAGE_BUILD, json!({"id": "mine"}));
    assert_eq!(v["maps"], json!([]));

    // An item for the map: a row, built or with its problem named.
    std::fs::write(dir.join("t.jpt!.yaml"), "fields: {}\n").unwrap();
    call(
        &mut api,
        &mut app,
        m::PACKAGE_ITEM_ADD,
        json!({"id": "mine", "item": {"kind": "tag", "source": "t.jpt!.yaml", "tag": "invented\\dmg"}}),
    );
    let v = call(&mut api, &mut app, m::PACKAGE_BUILD, json!({"id": "mine"}));
    let row = &v["maps"][0];
    assert_eq!(row["map"], "example");
    assert_eq!(row["touched"], true);
    assert!(row["took_ms"].is_u64(), "{row}");
    assert!(row["problems"].is_array());

    // A package that is off is refused with why.
    call(
        &mut api,
        &mut app,
        m::PACKAGE_ENABLE,
        json!({"id": "mine", "on": false}),
    );
    let (c, why) = message(api.call(&mut app, m::PACKAGE_BUILD, json!({"id": "mine"})));
    assert_eq!(c, code::REFUSED);
    assert!(why.contains("off"), "{why}");
}

#[test]
fn the_new_package_command_opens_a_tab_and_sets_the_target() {
    let (_t, mut app, mut api) = setup("pkg-document");
    app.dispatch(crate::app::Action::PackageCommand {
        method: m::PACKAGE_NEW,
        params: json!({"id": "local-kit", "name": "Local kit"}),
    });
    let list = call(&mut api, &mut app, m::PACKAGE_LIST, json!({}));
    assert_eq!(list["target"], "local-kit");
    assert!(ids(&list).iter().any(|id| id == "local-kit"));
    let tabs = call(&mut api, &mut app, m::SHELL_TABS, json!({}));
    let opened = call(
        &mut api, &mut app, m::SHELL_OPEN, json!({"asset": "package:local-kit"}),
    );
    assert_eq!(opened["front"], "package");
    assert_eq!(opened["tab"], tabs["tabs"][0]);
    assert_eq!(opened["tab"]["title"], "Local kit");
    let doc = call(&mut api, &mut app, m::PACKAGE_READ, json!({"id": "local-kit"}));
    assert_eq!(app.package_document.read.as_ref(), Some(&doc));

    let args = json!({"id": "local-kit"});
    app.dispatch(crate::app::Action::PackageCommand {
        method: m::PACKAGE_CHECK,
        params: args.clone(),
    });
    let checked = call(&mut api, &mut app, m::PACKAGE_CHECK, args);
    let (method, result) = app.package_document.result.as_ref().unwrap();
    assert_eq!(*method, m::PACKAGE_CHECK);
    assert_eq!(result.as_ref().unwrap(), &checked);

    let closed = call(&mut api, &mut app, m::SHELL_CLOSE, json!({"doc": "package"}));
    assert_eq!(closed["closed"], true);
    assert!(app.package_document.id().is_none());
}

#[test]
fn package_read_shows_the_saved_fields_and_scope_of_an_imported_patch() {
    let (t, mut app, mut api) = setup("pkg-read-fields");
    new_package(&mut api, &mut app, "mine");
    let tag = "weap:invented\\blaster";
    let edits = json!([{
        "tag": tag, "set": [{"path":"speed","value":2.5}, {"path":"weight","value":42}]
    }]);
    let path = t.path("data/packages/mine/imported.yaml");
    std::fs::write(&path, edits.to_string()).unwrap();
    call(&mut api, &mut app, m::PACKAGE_ITEM_ADD, json!({
        "id":"mine", "item":{"kind":"edits","tag":tag,"source":"imported.yaml","maps":["example"]}
    }));
    let read = call(&mut api, &mut app, m::PACKAGE_READ, json!({"id":"mine"}));
    assert_eq!(read["items"][0]["edits"], edits);
    assert_eq!(read["items"][0]["maps"], json!(["example"]));

    std::fs::write(path, "[").unwrap();
    let read = call(&mut api, &mut app, m::PACKAGE_READ, json!({"id":"mine"}));
    assert!(read["items"][0]["edits_error"].as_str().unwrap().contains("imported.yaml"));
}

#[test]
fn package_export_writes_only_the_manifest_lock_and_named_sources() {
    let (t, mut app, mut api) = setup("pkg-export");
    new_package(&mut api, &mut app, "mine");
    let dir = t.path("data/packages/mine");
    std::fs::write(dir.join("note.txt"), "invented content").unwrap();
    std::fs::write(dir.join("draft.txt"), "unreferenced").unwrap();
    call(
        &mut api, &mut app, m::PACKAGE_ITEM_ADD,
        json!({"id": "mine", "item": {"kind": "data", "source": "note.txt"}}),
    );
    let out = t.path("export");
    let args = json!({"id": "mine", "out": out});
    let exported = call(&mut api, &mut app, m::PACKAGE_EXPORT, args.clone());
    assert_eq!(exported["files"], 3);
    assert!(out.join("package.toml").is_file());
    assert!(out.join("package.lock").is_file());
    assert_eq!(std::fs::read_to_string(out.join("note.txt")).unwrap(), "invented content");
    assert!(!out.join("draft.txt").exists());
    assert!(api.call(&mut app, m::PACKAGE_EXPORT, args).is_err());
    assert!(out.join("note.txt").is_file());
}

/// A `lightmap` item's recipe travels in a `.h2pkg`; a baked bundle or a
/// transport cache in the folder refuses the export by name
/// (docs/engine/native-render/lighting/gpu-lightmaps.md, "Install").
#[test]
fn an_archive_carries_the_lightmap_recipe_and_refuses_a_bundle() {
    let (t, mut a, mut api) = setup("pkg-h2pkg-lightmap");
    new_package(&mut api, &mut a, "relit");
    let dir = t.path("data/packages/relit");
    std::fs::create_dir_all(dir.join("lightmaps")).unwrap();
    std::fs::write(dir.join("lightmaps/lockout.lightmap.yaml"), "density: 4\n").unwrap();
    call(
        &mut api,
        &mut a,
        m::PACKAGE_ITEM_ADD,
        json!({"id": "relit", "item": {"kind": "lightmap", "source": "lightmaps/lockout.lightmap.yaml", "maps": ["lockout"]}}),
    );
    let file = t.path("out/relit.h2pkg");
    call(&mut api, &mut a, m::PACKAGE_EXPORT, json!({"id": "relit", "out": file}));
    let mut b = App::new();
    b.set_data_root(t.path("other"));
    let checked = call(&mut api, &mut b, m::PACKAGE_IMPORT_CHECK, json!({"path": file}));
    assert_eq!(checked["package"]["id"], "relit");
    call(&mut api, &mut b, m::PACKAGE_IMPORT, json!({}));
    assert_eq!(
        std::fs::read_to_string(t.path("other/packages/relit/lightmaps/lockout.lightmap.yaml")).unwrap(),
        "density: 4\n"
    );
    // A bundle baked beside the recipe: the export is refused, by name.
    for (name, what) in [("lightmaps/lockout-bsp0.h2lm", "a lightmap bundle"), ("transport.h2gi", "a light transport cache")] {
        std::fs::write(dir.join(name), b"baked").unwrap();
        let again = t.path("out/relit-again.h2pkg");
        let (c, why) = message(api.call(&mut a, m::PACKAGE_EXPORT, json!({"id": "relit", "out": again})));
        assert_eq!(c, code::REFUSED);
        assert!(why.contains(name) && why.contains(what), "{why}");
        assert!(!again.exists());
        std::fs::remove_file(dir.join(name)).unwrap();
    }
}

#[test]
fn an_archive_goes_between_two_data_roots_by_the_api() {
    let (t, mut a, mut api) = setup("pkg-h2pkg-a");
    new_package(&mut api, &mut a, "mine");
    std::fs::write(t.path("data/packages/mine/note.txt"), "invented content").unwrap();
    call(
        &mut api,
        &mut a,
        m::PACKAGE_ITEM_ADD,
        json!({"id": "mine", "item": {"kind": "data", "source": "note.txt"}}),
    );
    let file = t.path("out/mine.h2pkg");
    let sent = call(&mut api, &mut a, m::PACKAGE_EXPORT, json!({"id": "mine", "out": file}));
    assert!(sent["bytes"].as_u64().unwrap() < 4096, "{sent}");
    assert!(sent["files"].as_u64().unwrap() >= 3, "{sent}");

    // Another data root: the stack names scratch, the archive is read first.
    let mut b = App::new();
    b.set_data_root(t.path("other"));
    let stack = call(&mut api, &mut b, m::PACKAGE_STACK, json!({}));
    assert_eq!(stack["write_target"], "scratch");
    assert_eq!(stack["waiting_count"], 0);
    let checked = call(&mut api, &mut b, m::PACKAGE_IMPORT_CHECK, json!({"path": file}));
    assert_eq!(checked["package"]["id"], "mine");
    assert_eq!(checked["summary"], "no patches");
    assert!(!t.path("other/packages/mine").exists());
    // The question it raised is listed, and closing it is its Cancel.
    let asked = |api: &mut Api, b: &mut App| {
        let rows = call(api, b, m::SHELL_DIALOGS, json!({}))["dialogs"].as_array().unwrap().clone();
        rows.into_iter().find(|d| d["id"] == "package-import").map(|d| d["asks"].clone())
    };
    assert_eq!(asked(&mut api, &mut b), Some(json!("Import mine?")));
    call(&mut api, &mut b, m::SHELL_DIALOG, json!({"id": "package-import", "open": false}));
    assert_eq!(asked(&mut api, &mut b), None);
    assert_eq!(code_of(api.call(&mut b, m::PACKAGE_IMPORT, json!({}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut b, m::SHELL_DIALOG, json!({"id": "package-import"}))), code::REFUSED);
    call(&mut api, &mut b, m::PACKAGE_IMPORT_CHECK, json!({"path": file}));
    let done = call(&mut api, &mut b, m::PACKAGE_IMPORT, json!({}));
    assert_eq!(done["on"], false);
    let list = call(&mut api, &mut b, m::PACKAGE_LIST, json!({}));
    let row = list["packages"].as_array().unwrap().iter().find(|p| p["id"] == "mine").unwrap().clone();
    assert_eq!(row["on"], false);
    assert_eq!(
        std::fs::read_to_string(t.path("other/packages/mine/note.txt")).unwrap(),
        "invented content"
    );
    // The same id again is refused until it replaces.
    let (c, why) = message(api.call(&mut b, m::PACKAGE_IMPORT, json!({"path": file})));
    assert_eq!(c, code::REFUSED);
    assert!(why.contains("already here"), "{why}");
    call(&mut api, &mut b, m::PACKAGE_IMPORT, json!({"path": file, "replace": true}));
    // Ticking it is an ordinary enable, with its effect.
    let on = call(&mut api, &mut b, m::PACKAGE_ENABLE, json!({"id": "mine", "on": true}));
    assert_eq!(on["effect"]["live"], 0);
    // A file that is not an archive, and one that is not there.
    std::fs::write(t.path("out/bad.h2pkg"), b"nope").unwrap();
    assert_eq!(code_of(api.call(&mut b, m::PACKAGE_IMPORT_CHECK, json!({"path": t.path("out/bad.h2pkg")}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut b, m::PACKAGE_IMPORT_CHECK, json!({"path": t.path("out/none.h2pkg")}))), code::REFUSED);
    // Import with nothing read is refused.
    let mut c2 = App::new();
    c2.set_data_root(t.path("third"));
    assert_eq!(code_of(api.call(&mut c2, m::PACKAGE_IMPORT, json!({}))), code::REFUSED);
}

#[test]
fn a_share_is_checked_in_words_and_sent_as_the_signed_in_account() {
    let (_t, mut app, mut api) = setup("pkg-share");
    new_package(&mut api, &mut app, "mine");
    // Everything in the way at once: nothing in it, and no account.
    let found = call(&mut api, &mut app, m::PACKAGE_SHARE_CHECK, json!({"id": "mine"}));
    assert_eq!(found["ready"], false);
    let fixes: Vec<_> = found["said"].as_array().unwrap().iter().filter(|s| s["stops"] == true).collect();
    assert_eq!(fixes.len(), 2, "{found}");
    assert_eq!(fixes[1]["fix"], "sign_in");
    let (c, why) = message(api.call(&mut app, m::PACKAGE_SHARE, json!({"id": "mine"})));
    assert_eq!(c, code::REFUSED);
    assert!(why.contains("nothing in it") && why.contains("Sign in to Live first"), "{why}");

    crate::app::package_share::tests::package(
        &app.data_root(),
        "",
        crate::app::package_share::tests::EDIT_ITEM,
    );
    app.live_account = crate::app::live_account::tests::admin();
    let sent = call(&mut api, &mut app, m::PACKAGE_SHARE, json!({"id": "mine"}));
    assert_eq!(sent["created"], true);
    let on = call(&mut api, &mut app, m::PACKAGE_SHARED, json!({"id": "mine"}));
    assert_eq!((on["on_live"].as_str(), &on["package_id"]), (Some("same"), &sent["package_id"]));

    // Its description alone changed: that is said, and nothing is sent.
    let better = "description = \"Better\"";
    crate::app::package_share::tests::package(&app.data_root(), better, crate::app::package_share::tests::EDIT_ITEM);
    let on = call(&mut api, &mut app, m::PACKAGE_SHARED, json!({"id": "mine"}));
    assert_eq!((on["on_live"].as_str(), &on["newer"]), (Some("words"), &json!(["description"])));
    let (c, why) = message(api.call(&mut app, m::PACKAGE_SHARE, json!({"id": "mine"})));
    assert_eq!(c, code::REFUSED);
    assert!(why.starts_with("Its description is newer here."), "{why}");
    let sent = call(&mut api, &mut app, m::PACKAGE_SHARE_WORDS, json!({"id": "mine"}));
    assert_eq!((&sent["sent"], &sent["package_id"]), (&json!(["description"]), &on["package_id"]));
    let on = call(&mut api, &mut app, m::PACKAGE_SHARED, json!({"id": "mine"}));
    assert_eq!(on["on_live"], "same");
}

#[test]
fn a_package_picture_is_a_file_the_view_or_none() {
    let (t, mut app, mut api) = setup("pkg-picture");
    new_package(&mut api, &mut app, "mine");
    let (c, _) = message(api.call(&mut app, m::PACKAGE_PICTURE, json!({"id": "mine"})));
    assert_eq!(c, code::INVALID_PARAMS);
    let (c, why) = message(api.call(&mut app, m::PACKAGE_PICTURE, json!({"id": "mine", "view": true})));
    assert_eq!(c, code::NO_DOCUMENT, "{why}");
    let file = t.path("shot.png");
    std::fs::write(&file, crate::app::package_share::tests::png()).unwrap();
    call(&mut api, &mut app, m::PACKAGE_PICTURE, json!({"id": "mine", "file": file}));
    let read = call(&mut api, &mut app, m::PACKAGE_READ, json!({"id": "mine"}));
    assert_eq!(read["package"]["image"], "picture.png");
    call(&mut api, &mut app, m::PACKAGE_PICTURE, json!({"id": "mine", "clear": true}));
    let read = call(&mut api, &mut app, m::PACKAGE_READ, json!({"id": "mine"}));
    assert!(read["package"]["image"].is_null());
}
