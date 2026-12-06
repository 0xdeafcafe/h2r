//! `patches.*` over the patch store's invented tree (`app::patch_store::tests`):
//! `lockout` and `midship` (multiplayer) hold the `jpt!` tag at 8.0, `05a`
//! and `05b` (campaign) at 6.0, `01a` (campaign) lacks it.

use super::*;
use crate::app::graph::tests::Temp as GraphTemp;
use crate::app::package_doc;
use crate::app::patch_store::tests::{FIELD, TAG, tree};

/// An app over the tree with package `br` as the write target.
fn ready(t: &GraphTemp, target: bool) -> (App, Api) {
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    tree(&app.tags_root());
    app.start_index();
    app.wait_index();
    if target {
        let data = app.data_root();
        package_doc::new(&data, "br", "BR").unwrap();
        package_doc::edit_target(&data, Some("br"), false).unwrap();
    }
    (app, Api::new())
}

fn add(api: &mut Api, app: &mut App, maps: Value) -> Value {
    call(
        api,
        app,
        m::PATCHES_ADD,
        json!({"tag": TAG, "path": FIELD, "value": 10.0, "from": 8.0, "maps": maps}),
    )
}

#[test]
fn a_patch_added_over_a_class_says_where_it_applies_before_the_build() {
    let t = GraphTemp::new("patches-add");
    let (mut app, mut api) = ready(&t, true);
    let v = add(&mut api, &mut app, json!("multiplayer"));
    assert_eq!(v["package"], "br");
    assert_eq!(v["patch"]["id"], "p-0001");
    assert_eq!(v["patch"]["op"], "set");
    assert_eq!(v["patch"]["maps_text"], "multiplayer");
    assert_eq!(v["patch"]["effect"], "live");
    assert_eq!(v["patch"]["resolution"]["summary"], "2 of 2");
    assert_eq!(v["receipt"]["maps"], 2);
    assert_eq!(v["receipt"]["skips"], 0);

    // The same field of the same maps updates the patch.
    let again = add(&mut api, &mut app, json!("multiplayer"));
    assert_eq!(again["patch"]["id"], "p-0001");
    let l = call(&mut api, &mut app, m::PATCHES_LIST, json!({}));
    assert_eq!(l["patches"].as_array().unwrap().len(), 1, "{l}");
    // Other maps make another patch.
    let other = add(&mut api, &mut app, json!(["lockout"]));
    assert_eq!(other["patch"]["id"], "p-0002");
}

#[test]
fn the_picker_counts_variants_skips_and_missing_tags_per_scope() {
    let t = GraphTemp::new("patches-picker");
    let (mut app, mut api) = ready(&t, true);
    add(&mut api, &mut app, json!("multiplayer"));
    let v = call(&mut api, &mut app, m::PATCHES_PICKER, json!({"tag": TAG}));
    let row = |k: &str| {
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["key"] == k)
            .unwrap_or_else(|| panic!("no row {k}: {v}"))
            .clone()
    };
    // No level is open, so there is no "this level" row.
    assert!(v["rows"].as_array().unwrap().iter().all(|r| r["key"] != "level"), "{v}");
    assert_eq!(row("all")["summary"], "2 of 4, 2 variants, skipped 05a, 05b: was 6");
    assert_eq!(row("all")["variants"], 2);
    assert_eq!(row("multiplayer")["summary"], "2 of 2");
    assert_eq!(row("campaign")["summary"], "0 of 2, skipped 05a, 05b: was 6, not in 1 map");
    assert_eq!(row("campaign")["lacks"], json!(["01a"]));
    assert_eq!(row("campaign")["skipped"][0]["map"], "05a");
    assert_eq!(row("campaign")["skipped"][0]["why"], "was 6");
    assert_eq!(v["chosen"], "multiplayer");
    assert_eq!(v["patch"], "p-0001");
    let variants = v["variants"].as_array().unwrap();
    assert_eq!(variants.len(), 2, "{v}");
    assert_eq!(variants[0]["count"], 2);
    // A list of maps is its own row.
    let v = call(
        &mut api,
        &mut app,
        m::PATCHES_PICKER,
        json!({"tag": TAG, "maps": ["lockout", "nowhere"]}),
    );
    let choose = v["rows"].as_array().unwrap().iter().find(|r| r["key"] == "choose").unwrap();
    assert_eq!(choose["summary"], "1 of 1, not in 1 map");
    // Nothing was written by asking.
    let l = call(&mut api, &mut app, m::PATCHES_LIST, json!({}));
    assert_eq!(l["patches"][0]["maps_text"], "multiplayer");
}

#[test]
fn rescope_toggle_and_revert_rewrite_the_list_and_the_package_behind() {
    let t = GraphTemp::new("patches-rescope");
    let (mut app, mut api) = ready(&t, true);
    add(&mut api, &mut app, json!("multiplayer"));
    let dir = app.data_root().join("packages/br");

    let v = call(&mut api, &mut app, m::PATCHES_RESCOPE, json!({"id": "p-0001", "maps": ["lockout"]}));
    assert_eq!(v["patch"]["maps"], json!(["lockout"]));
    assert_eq!(v["patch"]["resolution"]["summary"], "1 of 1");
    let r = call(&mut api, &mut app, m::PATCHES_RECEIPT, json!({}));
    assert_eq!(r["counts"]["maps"], 1);
    assert_eq!(r["receipt"]["maps"]["lockout"]["applies"], json!(["p-0001"]));
    assert!(r["receipt"]["maps"].get("midship").is_none(), "{r}");

    let v = call(&mut api, &mut app, m::PATCHES_TOGGLE, json!({"id": "p-0001", "on": false}));
    assert_eq!(v["patch"]["on"], false);
    assert_eq!(v["receipt"]["off"], json!(["p-0001"]));
    assert!(std::fs::read_to_string(dir.join("package.toml")).unwrap().find("patches/p-0001").is_none());

    call(&mut api, &mut app, m::PATCHES_TOGGLE, json!({"id": "p-0001", "on": true}));
    assert!(std::fs::read_to_string(dir.join("package.toml")).unwrap().contains("patches/p-0001"));

    let v = call(&mut api, &mut app, m::PATCHES_REVERT, json!({"id": "p-0001"}));
    assert_eq!(v["reverted"]["id"], "p-0001");
    assert_eq!(v["left"], 0);
    assert!(!dir.join("patches.yaml").exists());
    assert!(!std::fs::read_to_string(dir.join("package.toml")).unwrap().contains("patches/"));
}

#[test]
fn a_patch_with_no_target_goes_to_scratch_and_bad_calls_are_refused_by_name() {
    let t = GraphTemp::new("patches-refuse");
    let (mut app, mut api) = ready(&t, false);
    let v = add(&mut api, &mut app, json!(["lockout"]));
    assert_eq!(v["package"], "scratch");
    assert!(app.data_root().join("packages/scratch/patches.yaml").is_file());

    for (method, params, want) in [
        (m::PATCHES_RESCOPE, json!({"id": "p-9", "maps": "all"}), code::REFUSED),
        (m::PATCHES_REVERT, json!({"id": "p-9"}), code::REFUSED),
        (m::PATCHES_TOGGLE, json!({"id": "p-0001"}), code::INVALID_PARAMS),
        (m::PATCHES_RESCOPE, json!({"id": "p-0001", "maps": []}), code::INVALID_PARAMS),
        (m::PATCHES_RESCOPE, json!({"id": "p-0001", "maps": "everywhere"}), code::INVALID_PARAMS),
        (m::PATCHES_ADD, json!({"tag": TAG, "path": "no_such_field", "value": 1}), code::INVALID_PARAMS),
        (m::PATCHES_ADD, json!({"tag": "nonsense", "path": FIELD, "value": 1}), code::INVALID_PARAMS),
        (m::PATCHES_PICKER, json!({"tag": TAG, "patch": "p-9"}), code::INVALID_PARAMS),
    ] {
        assert_eq!(code_of(api.call(&mut app, method, params.clone())), want, "{method} {params}");
    }
}

#[test]
fn the_bench_and_the_peek_carry_what_is_edited() {
    let t = GraphTemp::new("patches-peek");
    let (mut app, mut api) = ready(&t, true);
    add(&mut api, &mut app, json!("multiplayer"));
    let address = format!("tag:{TAG}");
    let v = call(&mut api, &mut app, m::NODE_PEEK, json!({"address": address, "from": "repository"}));
    assert_eq!(v["changed_by"], json!(["br (multiplayer)"]), "{v}");
    assert!(v["edit_strip"]["text"].as_str().unwrap().starts_with("Edited in"), "{v}");
    assert_eq!(v["edit_strip"]["edited"][0]["id"], "p-0001");
    call(&mut api, &mut app, m::CHAIN_OPEN, json!({"address": address, "scope": "repository"}));
    let g = call(&mut api, &mut app, m::CHAIN_GET, json!({}));
    assert_eq!(g["bench"]["chip"]["changed_by"], json!(["br (multiplayer)"]), "{g}");
    assert_eq!(g["bench"]["edit_strip"]["live"], 1);
}
