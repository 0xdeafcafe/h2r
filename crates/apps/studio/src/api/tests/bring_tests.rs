//! `tag.new_from` and `tag.take` over the patch store's invented tree:
//! `lockout` and `midship` (multiplayer) hold the `jpt!` tag as its main
//! content, `05a` and `05b` (campaign) as a variant, `01a` lacks it; `05a`
//! also holds a tag no other map has.

use super::*;
use crate::app::graph::tests::Temp as GraphTemp;
use crate::app::package_doc;
use crate::app::patch_store::tests::{TAG, tree};

/// A tag only the campaign map `05a` holds.
const ONLY: &str = "jpt!:invented\\camp\\only";

fn add_campaign_only(app: &App) {
    use ::tags::defs::{Defs, default_record, encode};
    use ::tags::repo::store::Manifest;
    use ::tags::repo::{Region, TagKey, TagRepo};
    let def = Defs::builtin().group(map::FourCC(*b"jpt!")).unwrap();
    let only = ::workspace::edits::parse_key(ONLY).unwrap();
    let mut repo = TagRepo::open(app.tags_root()).unwrap();
    repo.put(&encode(def, only.clone(), &default_record(def), Region::Metadata).unwrap())
        .unwrap();
    let a: TagKey = ::workspace::edits::parse_key(TAG).unwrap();
    repo.put_manifest(
        &Manifest {
            map: "05a".into(),
            name: "05a".into(),
            cache_type: 0,
            tags: vec![(a, Some("b".to_owned())), (only, None)],
            ..Default::default()
        },
        b"header",
    )
    .unwrap();
}

/// An app over the tree with package `br` as the write target.
fn ready(t: &GraphTemp, campaign_only: bool) -> (App, Api) {
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    tree(&app.tags_root());
    if campaign_only {
        add_campaign_only(&app);
    }
    app.start_index();
    app.wait_index();
    let data = app.data_root();
    package_doc::new(&data, "br", "BR").unwrap();
    package_doc::edit_target(&data, Some("br"), false).unwrap();
    (app, Api::new())
}

#[test]
fn count_in_the_dialog_offers_write_and_cancel_leaves_the_package_alone() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};

    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = GraphTemp::new("bring-count-dialog");
    let (mut app, mut api) = ready(&t, true);
    app.set_loaded_map("lockout");
    call(&mut api, &mut app, m::SHELL_DIALOG, json!({"id":"bring","fields":{"tag":ONLY,"text":"05a"}}));
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    for _ in 0..4 {
        h.frame(&mut app, 1.0 / 60.0).unwrap();
    }
    h.step(&mut app, &Step::Click("Count###bring-ok".into(), Button::Left)).unwrap();
    for _ in 0..3 {
        h.frame(&mut app, 1.0 / 60.0).unwrap();
    }
    let counted = app.patch_state.bring.as_ref().unwrap().preview.as_ref().unwrap();
    assert!(counted.as_ref().unwrap().ok());
    assert!(h.scene.find("Write###bring-ok").is_ok());
    h.step(&mut app, &Step::Click("###bring-cancel".into(), Button::Left)).unwrap();
    assert!(app.patch_state.bring.is_none());
    assert_eq!(call(&mut api, &mut app, m::PATCHES_LIST, json!({}))["patches"], json!([]));
}

#[test]
fn bring_writes_to_the_chosen_package_without_changing_the_working_one() {
    let t = GraphTemp::new("bring-picked-package");
    let (mut app, _) = ready(&t, true);
    package_doc::new(&app.data_root(), "night", "Night").unwrap();
    app.packages_changed();
    app.set_loaded_map("lockout");
    app.patch_state.ask_bring(ONLY, false, Some("05a"));
    app.patch_state.bring.as_mut().unwrap().package = Some("night".into());
    app.bring_count();
    let counted = app.patch_state.bring.as_ref().unwrap().preview.as_ref().unwrap();
    assert_eq!(counted.as_ref().unwrap().destination(), "night");
    app.bring_finish().unwrap();
    assert_eq!(app.patches_read("night").unwrap().len(), 1);
    assert!(app.patches_read("br").unwrap().is_empty());
    assert_eq!(app.edit_target().as_deref(), Some("br"));
}

#[test]
fn a_campaign_only_tag_is_counted_then_taken_into_a_multiplayer_map_and_the_package_checks() {
    let t = GraphTemp::new("bring-take");
    let (mut app, mut api) = ready(&t, true);

    // The count first: nothing is written.
    let ask = json!({"tag": ONLY, "from": "05a", "maps": ["lockout"], "preflight": true});
    let v = call(&mut api, &mut app, m::TAG_TAKE, ask);
    assert_eq!(v["wrote"], false);
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["patch"]["op"], "take");
    assert_eq!(v["resolution"]["summary"], "1 of 1");
    assert_eq!(v["closure"][0]["map"], "lockout");
    assert_eq!(v["closure"][0]["added"], 1);
    assert_eq!(v["closure"][0]["held"], 0);
    assert!(v["text"].as_str().unwrap().contains("adds 1 tag"), "{v}");
    let l = call(&mut api, &mut app, m::PATCHES_LIST, json!({}));
    assert_eq!(l["patches"], json!([]));

    // Then the write: a take patch, its file and its item in the package.
    let v = call(
        &mut api,
        &mut app,
        m::TAG_TAKE,
        json!({"tag": ONLY, "from": "05a", "maps": ["lockout"]}),
    );
    assert_eq!(v["wrote"], true);
    assert_eq!(v["patch"]["id"], "p-0001");
    let dir = app.data_root().join("packages/br");
    assert_eq!(
        std::fs::read_to_string(dir.join("patches/p-0001.jpt!.yaml")).unwrap(),
        "take: '05a'\n"
    );
    assert!(
        std::fs::read_to_string(dir.join("package.toml"))
            .unwrap()
            .contains("patches/p-0001.jpt!.yaml")
    );
    let l = call(&mut api, &mut app, m::PATCHES_LIST, json!({}));
    assert_eq!(l["patches"][0]["op"], "take");
    assert_eq!(l["patches"][0]["effect"], "reload");
    let r = call(&mut api, &mut app, m::PATCHES_RECEIPT, json!({}));
    assert_eq!(r["receipt"]["maps"]["lockout"]["applies"], json!(["p-0001"]));

    // check.run over the package's item finds nothing wrong with it.
    let run = call(&mut api, &mut app, m::CHECK_RUN, json!({"asset": "item:br:0"}));
    assert_eq!(run["counts"]["total"], 0, "{run}");
}

#[test]
fn a_take_that_cannot_be_written_is_refused_by_name_and_writes_nothing() {
    let t = GraphTemp::new("bring-refuse");
    let (mut app, mut api) = ready(&t, false);
    // The donor holds only a variant of the tag; the map lacks it.
    let e = api
        .call(&mut app, m::TAG_TAKE, json!({"tag": TAG, "from": "05a", "maps": ["01a"]}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("holds a variant of it"), "{}", e.message);
    // A map that holds it already.
    let e = api
        .call(&mut app, m::TAG_TAKE, json!({"tag": TAG, "from": "lockout", "maps": ["midship"]}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("the map holds it already"), "{}", e.message);
    // No maps named and no level open to default to.
    let e = api
        .call(&mut app, m::TAG_TAKE, json!({"tag": TAG}))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    let l = call(&mut api, &mut app, m::PATCHES_LIST, json!({}));
    assert_eq!(l["patches"], json!([]));
    assert!(!app.data_root().join("packages/br/patches.yaml").exists());
}

#[test]
fn new_from_writes_a_copy_as_a_new_patch_after_counting_its_closure() {
    let t = GraphTemp::new("bring-copy");
    let (mut app, mut api) = ready(&t, false);
    let path = "invented\\dmg\\a_copy";
    let v = call(
        &mut api,
        &mut app,
        m::TAG_NEW_FROM,
        json!({"tag": TAG, "path": path, "maps": ["lockout"], "preflight": true}),
    );
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["patch"]["tag"], "jpt!:halo2\\user\\br-00000001\\invented\\dmg\\a_copy");
    assert_eq!(v["closure"][0]["added"], 1);
    assert_eq!(v["wrote"], false);

    let v = call(
        &mut api,
        &mut app,
        m::TAG_NEW_FROM,
        json!({"tag": TAG, "path": path, "maps": ["lockout"]}),
    );
    assert_eq!(v["wrote"], true);
    let dir = app.data_root().join("packages/br");
    assert_eq!(
        std::fs::read_to_string(dir.join("patches/p-0001.jpt!.yaml")).unwrap(),
        format!("like: '{TAG}'\n")
    );
    let run = call(&mut api, &mut app, m::CHECK_RUN, json!({"asset": "item:br:0"}));
    assert_eq!(run["counts"]["total"], 0, "{run}");

    // A second of the same path would turn the package off for the map.
    let again = api.call(&mut app, m::TAG_NEW_FROM, json!({"tag": TAG, "path": "Invented\\dmg\\a_copy", "maps": ["lockout"]})).unwrap_err();
    assert!(again.code == code::REFUSED && again.message.contains("already"), "{}", again.message);
    assert_eq!(call(&mut api, &mut app, m::PATCHES_LIST, json!({}))["patches"].as_array().unwrap().len(), 1);

    // One called what it is a copy of is another tag, in the package's folder.
    let v = call(&mut api, &mut app, m::TAG_NEW_FROM, json!({"tag": TAG, "path": "invented\\dmg\\a", "maps": ["lockout"]}));
    assert_eq!(v["patch"]["tag"], "jpt!:halo2\\user\\br-00000001\\invented\\dmg\\a");
}

/// A converted Halo 3 level `guardian` in the tree: its lift reads a
/// variant naming a floor (the main file is a stale copy naming nothing),
/// a crate names a tag whose conversion failed, and that tag itself.
const LIFT: &str = "scen:halo3\\objects\\minilift";
const CRATE: &str = "scen:halo3\\objects\\crate";
const BROKEN: &str = "bitm:halo3\\bitmaps\\broken";

fn add_guardian(app: &App) {
    use ::tags::repo::format::encode;
    use ::tags::repo::{Body, LooseTag, Node, TagRepo, Tree, Value as TagValue};
    let k = |t: &str| ::workspace::edits::parse_key(t).unwrap();
    let loose = |key: &str, refs: &[&str]| {
        let size = 4 * refs.len().max(1) as u32;
        LooseTag {
            key: k(key),
            body: Body::Tree(Tree {
                nodes: vec![Node {
                    bytes: vec![0; size as usize],
                    count: 1,
                    size,
                    align: 4,
                    fields: refs
                        .iter()
                        .enumerate()
                        .map(|(i, r)| (4 * i as u32, TagValue::Ref(k(r))))
                        .collect(),
                }],
                ..Tree::default()
            }),
        }
    };
    let floor = "bitm:halo3\\bitmaps\\floor";
    let root = app.tags_root();
    let mut repo = TagRepo::open(&root).unwrap();
    repo.put(&loose(LIFT, &[])).unwrap();
    std::fs::write(repo.path_of(&k(LIFT), Some("v1")), encode(&loose(LIFT, &[floor]))).unwrap();
    for (t, refs) in [(floor, &[][..]), (CRATE, &[BROKEN][..]), (BROKEN, &[][..])] {
        repo.put(&loose(t, refs)).unwrap();
    }
    let store = root.join("halo3");
    std::fs::create_dir_all(store.join("levels")).unwrap();
    std::fs::write(
        store.join("levels/guardian.toml"),
        "stem = \"guardian\"\nkind = \"multiplayer\"\nsource = \"disc\"\nsandbox = \"halo2\"\n\
         scenario = 'scnr:halo3\\levels\\multi\\guardian\\guardian'\n\n[variants]\n\
         'scen:halo3\\objects\\minilift' = \"v1\"\n",
    )
    .unwrap();
    let line = |t: &str, variant: &str| {
        let (g, p) = t.split_once(':').unwrap();
        format!("{g}\t{p}\t00\tdisc\tguardian\t61\t{variant}\n")
    };
    let index = [line(LIFT, "v1"), line(floor, "-"), line(CRATE, "-"), line(BROKEN, "-")];
    std::fs::write(store.join("index"), index.concat()).unwrap();
    std::fs::write(
        store.join("errors.txt"),
        "error\tguardian\tbitm\thalo3\\bitmaps\\broken\tno Halo 2 form\t61\n",
    )
    .unwrap();
    std::fs::write(store.join("revision"), "r1\n").unwrap();
}

/// [`ready`] with the converted level in the tree before the Index.
fn ready_guardian(t: &GraphTemp) -> (App, Api) {
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    tree(&app.tags_root());
    add_guardian(&app);
    app.start_index();
    app.wait_index();
    let data = app.data_root();
    package_doc::new(&data, "br", "BR").unwrap();
    package_doc::edit_target(&data, Some("br"), false).unwrap();
    (app, Api::new())
}

#[test]
fn a_converted_tag_is_counted_from_the_level_copy_then_written_as_a_labelled_take() {
    let t = GraphTemp::new("bring-converted");
    let (mut app, mut api) = ready_guardian(&t);

    // The level by its stem; the preflight is the write's preview.
    let ask = json!({"tag": LIFT, "from": "guardian", "maps": ["lockout"], "preflight": true});
    let v = call(&mut api, &mut app, m::TAG_TAKE, ask);
    assert_eq!((&v["ok"], &v["wrote"]), (&json!(true), &json!(false)), "{v}");
    assert_eq!(v["donor"]["map_name"], "halo3_guardian");
    assert_eq!(v["donor"]["copy"], "v1");
    assert_eq!(v["donor"]["revision"], "r1");
    // The variant names the floor; the stale main file names nothing.
    assert_eq!(v["closure"][0]["added"], 2, "{v}");
    assert_eq!(v["patch"]["label"], "from Halo 3 guardian (disc, converter 61)");
    assert!(!app.data_root().join("packages/br/patches.yaml").exists());

    // With no `from`, the level that holds it cleanly; then the write.
    let v = call(&mut api, &mut app, m::TAG_TAKE, json!({"tag": LIFT, "maps": ["lockout"]}));
    assert_eq!(v["wrote"], true, "{v}");
    let dir = app.data_root().join("packages/br");
    assert_eq!(
        std::fs::read_to_string(dir.join("patches/p-0001.scen.yaml")).unwrap(),
        "take: 'halo3_guardian'\n"
    );
    let l = call(&mut api, &mut app, m::PATCHES_LIST, json!({}));
    assert_eq!(l["patches"][0]["label"], "from Halo 3 guardian (disc, converter 61)");
    let r = call(&mut api, &mut app, m::PATCHES_RECEIPT, json!({}));
    assert_eq!(r["receipt"]["maps"]["lockout"]["applies"], json!(["p-0001"]));
}

#[test]
fn a_converted_take_with_a_named_conversion_error_or_as_a_destination_is_refused() {
    let t = GraphTemp::new("bring-converted-refuse");
    let (mut app, mut api) = ready_guardian(&t);
    // The tag itself did not convert.
    let e = api
        .call(&mut app, m::TAG_TAKE, json!({"tag": BROKEN, "maps": ["lockout"]}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("no Halo 2 form"), "{}", e.message);
    // What it reaches did not.
    let v = call(
        &mut api,
        &mut app,
        m::TAG_TAKE,
        json!({"tag": CRATE, "maps": ["lockout"], "preflight": true}),
    );
    assert_eq!(v["ok"], false, "{v}");
    assert!(v["problems"][0].as_str().unwrap().contains("broken: conversion error"), "{v}");
    let e = api
        .call(&mut app, m::TAG_TAKE, json!({"tag": CRATE, "maps": ["lockout"]}))
        .unwrap_err();
    assert!(e.message.contains("no Halo 2 form"), "{}", e.message);
    // A converted level is a donor only, never a destination.
    let e = api
        .call(&mut app, m::TAG_TAKE, json!({"tag": LIFT, "maps": ["halo3_guardian"]}))
        .unwrap_err();
    assert!(e.message.contains("no map applies"), "{}", e.message);
    assert!(!app.data_root().join("packages/br/patches.yaml").exists());
}

#[test]
fn a_count_made_before_the_store_was_converted_again_is_not_written() {
    let t = GraphTemp::new("bring-converted-stale");
    let (mut app, _) = ready_guardian(&t);
    let key = ::workspace::edits::parse_key(LIFT).unwrap();
    let maps = ::content::package::Maps::Names(vec!["lockout".into()]);
    let preview = app.bring_preview_take("br", &key, "halo3_guardian", maps).unwrap();
    assert!(preview.ok(), "{:?}", preview.problems());
    std::fs::write(app.tags_root().join("halo3/revision"), "r2\n").unwrap();
    let e = app.bring_write(&preview).unwrap_err();
    assert!(e.contains("count again") && e.contains("r1") && e.contains("r2"), "{e}");
    assert!(!app.data_root().join("packages/br/patches.yaml").exists());
}

/// Asked for while the levels' tags are still being read, a copy is neither
/// refused nor lost: the call is held, other calls go on, and it is made
/// once the tags are in.
#[test]
fn a_copy_asked_for_while_the_levels_are_read_is_made_once_they_are() {
    use std::time::{Duration, Instant};

    let t = GraphTemp::new("bring-waits");
    let (mut app, mut api) = ready(&t, false);
    app.invalidate_index();
    app.hold_index_building();
    let sock = t.path("w.sock");
    let (_l, rx) = crate::api::server::listen(&sock).unwrap();
    let ask = |method: &'static str, params: Value| {
        let sock = sock.clone();
        std::thread::spawn(move || studio_proto::cli::connect(&sock).unwrap().call(method, params))
    };
    let until = |api: &mut Api, app: &mut App, done: &dyn Fn(&Api) -> bool| {
        let end = Instant::now() + Duration::from_secs(20);
        while !done(api) {
            app.poll_index();
            api.pump(app, &rx);
            assert!(Instant::now() < end, "it never came");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let copy = json!({"tag": TAG, "path": "invented\\dmg\\late", "maps": ["lockout"]});
    let made = ask(m::TAG_NEW_FROM, copy);
    until(&mut api, &mut app, &|api| api.put_by() == 1);
    let other = ask(m::PATCHES_LIST, json!({}));
    until(&mut api, &mut app, &|_| other.is_finished());
    assert_eq!(other.join().unwrap().unwrap()["patches"], json!([]));
    assert!(!made.is_finished());

    // The reading that was held ends, and the real one is made.
    app.invalidate_index();
    app.start_index();
    until(&mut api, &mut app, &|_| made.is_finished());
    assert_eq!(made.join().unwrap().unwrap()["wrote"], true);
    assert_eq!(api.put_by(), 0);
    assert_eq!(call(&mut api, &mut app, m::PATCHES_LIST, json!({}))["patches"].as_array().unwrap().len(), 1);

    // One that waits while the reading fails is answered with why, and the
    // next at once.
    app.invalidate_index();
    app.hold_index_building();
    let lost = ask(m::TAG_NEW_FROM, json!({"tag": TAG, "path": "invented\\dmg\\lost", "maps": ["lockout"]}));
    until(&mut api, &mut app, &|api| api.put_by() == 1);
    app.end_held_index(Err("lockout.txt: the file ends too soon".to_owned()));
    until(&mut api, &mut app, &|_| lost.is_finished());
    let e = lost.join().unwrap().unwrap_err().to_string();
    assert!(e.contains("did not read: lockout.txt"), "{e}");
    let e = api.call(&mut app, m::TAG_NEW_FROM, json!({"tag": TAG, "path": "invented\\dmg\\never", "maps": ["lockout"]})).unwrap_err();
    assert!(e.message.contains("did not read: lockout.txt"), "{}", e.message);
}

/// Count, pressed while the levels' tags are being read, counts by itself
/// once they are.
#[test]
fn count_waits_for_the_levels_tags() {
    let t = GraphTemp::new("bring-count-waits");
    let (mut app, _) = ready(&t, true);
    app.set_loaded_map("lockout");
    app.invalidate_index();
    app.hold_index_building();
    app.patch_state.ask_bring(ONLY, false, Some("05a"));
    app.bring_count();
    let open = app.patch_state.bring.as_ref().unwrap();
    assert!(open.preview.is_none(), "nothing is refused");
    assert!(open.waits.as_ref().unwrap().contains("still being read"));
    app.bring_wait();
    assert!(app.patch_state.bring.as_ref().unwrap().preview.is_none());

    app.invalidate_index();
    app.start_index();
    app.wait_index();
    app.bring_wait();
    let open = app.patch_state.bring.as_ref().unwrap();
    assert!(open.preview.as_ref().unwrap().as_ref().unwrap().ok());
    assert!(open.waits.is_none());
}
