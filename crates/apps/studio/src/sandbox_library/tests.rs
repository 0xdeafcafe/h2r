use serde_json::json;
use tempfile::TempDir;

use super::*;
use crate::api::Api;
use crate::app::package_doc;

fn fixture() -> (TempDir, App) {
    let root = tempfile::tempdir().unwrap();
    let mut app = App::new();
    app.set_data_root(root.path().to_owned());
    package_doc::new(root.path(), "arena", "Arena").unwrap();
    package_doc::edit_target(root.path(), Some("arena"), false).unwrap();
    app.packages_changed();
    (root, app)
}

fn add_item(app: &App, source: &str, kind: Kind) {
    package_doc::put_item_file(
        &app.data_root(),
        "arena",
        kind,
        source,
        Default::default(),
        "fixture",
    )
    .unwrap();
    app.packages_changed();
}

#[test]
fn saves_canonical_ids_in_the_package_and_reloads_them() {
    let (root, mut app) = fixture();
    let id = "mix:campaign=native,gameplay=native,bipeds=native,vehicles=native,weapons=native,hud=halo1";
    let canonical = "mix:hud=halo1,weapons=native,vehicles=native,bipeds=native,gameplay=native,campaign=native";
    save(&mut app, "  Halo HUD  ", id).unwrap();
    save(&mut app, "Map", "native").unwrap();
    let mut reopened = App::new();
    reopened.set_data_root(root.path().to_owned());
    assert_eq!(
        list(&reopened).unwrap(),
        [
            ("Halo HUD".to_owned(), canonical.to_owned()),
            ("Map".to_owned(), "native".to_owned())
        ]
    );
    let loaded = package_doc::loaded(root.path(), "arena").unwrap();
    assert!(loaded.package.lock.files.contains_key(store::FILE));
    let stored: serde_json::Value = serde_json::from_slice(&loaded.files[store::FILE]).unwrap();
    assert_eq!(
        stored,
        json!({"mixes": {"Halo HUD": canonical, "Map": "native"}})
    );
    let count = app.change_list("arena").unwrap().len();
    save(&mut app, "Halo HUD", canonical).unwrap();
    assert_eq!(app.change_list("arena").unwrap().len(), count);
}

#[test]
fn more_specific_bindings_win_and_have_package_undo() {
    let (_root, mut app) = fixture();
    add_item(&app, "variants/arena.h2mapvariant", Kind::MapVariant);
    add_item(&app, "rules/arena.rules", Kind::Rules);
    for (name, id) in [
        ("Package", "halo2"),
        ("Rules", "halo1"),
        ("Variant", "halo3"),
    ] {
        save(&mut app, name, id).unwrap();
    }
    bind(&mut app, "package:arena", Some("Package")).unwrap();
    bind(&mut app, "item:arena:1", Some("Rules")).unwrap();
    bind(&mut app, "item:arena:0", Some("Variant")).unwrap();
    let chosen = |app: &App, variant: Option<&str>, game_type: Option<&str>| {
        selected_for(app, Some("arena"), variant, game_type).unwrap()
    };
    assert_eq!(
        chosen(&app, Some("item:arena:0"), Some("item:arena:1")).as_deref(),
        Some("halo3")
    );
    assert_eq!(
        chosen(&app, None, Some("item:arena:1")).as_deref(),
        Some("halo1")
    );
    assert_eq!(chosen(&app, None, None).as_deref(), Some("halo2"));
    bind(&mut app, "item:arena:0", None).unwrap();
    assert_eq!(
        chosen(&app, Some("item:arena:0"), Some("item:arena:1")).as_deref(),
        Some("halo1")
    );
    let id = app.change_list("arena").unwrap().pop().unwrap().id;
    app.change_revert("arena", &id).unwrap();
    assert_eq!(
        chosen(&app, Some("item:arena:0"), Some("item:arena:1")).as_deref(),
        Some("halo3")
    );
    package_doc::enable(&app.data_root(), "arena", false).unwrap();
    app.packages_changed();
    assert_eq!(
        chosen(&app, Some("item:arena:0"), Some("item:arena:1")),
        None
    );
}

#[test]
fn binding_follows_its_authored_source_when_item_indices_change() {
    let (_root, mut app) = fixture();
    add_item(&app, "unrelated.json", Kind::Data);
    add_item(&app, "variants/arena.h2mapvariant", Kind::MapVariant);
    save(&mut app, "Picked", "halo3").unwrap();
    bind(&mut app, "item:arena:1", Some("Picked")).unwrap();
    package_doc::item_remove(&app.data_root(), "arena", 0).unwrap();
    app.packages_changed();
    assert_eq!(
        selected_for(&app, Some("arena"), Some("item:arena:0"), None)
            .unwrap()
            .as_deref(),
        Some("halo3")
    );
}

#[test]
fn current_play_uses_the_package_file_of_the_chosen_game_type() {
    let (_root, mut app) = fixture();
    add_item(&app, "rules/arena.rules", Kind::Rules);
    save(&mut app, "Rules", "halo1").unwrap();
    bind(&mut app, "item:arena:0", Some("Rules")).unwrap();
    app.set_loaded_map("arena-map");
    assert_eq!(selected(&app), None);
    let dir = package_doc::local_dir(&app.data_root(), "arena").unwrap();
    let path = dir.join("rules/arena.rules");
    app.pairing
        .modes
        .set("arena-map", Mode::Script(path.to_str().unwrap().to_owned()));
    assert_eq!(selected(&app).as_deref(), Some("halo1"));
}

#[test]
fn rejects_bad_ids_and_leaves_existing_files_and_items_alone() {
    let (root, mut app) = fixture();
    for id in [
        "custom",
        "sandbox",
        "../native",
        "mix:hud=native",
        "halo1\n",
    ] {
        assert!(save(&mut app, "Invalid", id).is_err());
    }
    assert!(save_in(&app, "../arena", "Bad", "native").is_err());
    assert!(bind(&mut app, "package:arena", Some("Missing")).is_err());
    assert!(list(&app).unwrap().is_empty());
    assert!(app.change_list("arena").unwrap().is_empty());
    let file = root
        .path()
        .join(workspace::PACKAGES_DIR)
        .join("arena")
        .join(store::FILE);
    std::fs::write(&file, "unmanaged file").unwrap();
    assert!(save(&mut app, "Refused", "native").is_err());
    assert_eq!(std::fs::read_to_string(file).unwrap(), "unmanaged file");
}

#[cfg(unix)]
#[test]
fn refuses_to_write_through_a_library_symlink() {
    let (root, mut app) = fixture();
    let external = root.path().join("external.json");
    std::fs::write(&external, "outside the package").unwrap();
    let file = root
        .path()
        .join(workspace::PACKAGES_DIR)
        .join("arena")
        .join(store::FILE);
    std::os::unix::fs::symlink(&external, file).unwrap();
    assert!(save(&mut app, "Refused", "native").is_err());
    assert_eq!(
        std::fs::read_to_string(external).unwrap(),
        "outside the package"
    );
}

#[test]
fn the_agent_methods_save_list_bind_resolve_and_clear() {
    let (_root, mut app) = fixture();
    let mut api = Api::new();
    api.register(Box::new(Library));
    let saved = api
        .call(
            &mut app,
            "sandbox.library.save",
            json!({"name":"Halo HUD","id":"halo1"}),
        )
        .unwrap();
    assert_eq!(
        saved,
        json!({"package":"arena","name":"Halo HUD","id":"halo1"})
    );
    let listed = api
        .call(&mut app, "sandbox.library.list", json!({}))
        .unwrap();
    assert_eq!(listed["mixes"], json!([{"name":"Halo HUD","id":"halo1"}]));
    api.call(
        &mut app,
        "sandbox.library.bind",
        json!({"asset":"package:arena","name":"Halo HUD"}),
    )
    .unwrap();
    let picked = api
        .call(
            &mut app,
            "sandbox.library.selected",
            json!({"package":"arena"}),
        )
        .unwrap();
    assert_eq!(picked, json!({"id":"halo1"}));
    api.call(
        &mut app,
        "sandbox.library.bind",
        json!({"asset":"package:arena"}),
    )
    .unwrap();
    let cleared = api
        .call(
            &mut app,
            "sandbox.library.selected",
            json!({"package":"arena"}),
        )
        .unwrap();
    assert_eq!(cleared, json!({"id":null}));
}
