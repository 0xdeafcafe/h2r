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
    assert_eq!(v["patch"]["tag"], "jpt!:invented\\dmg\\a_copy");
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

    // The copy needs a path of its own.
    let e = api
        .call(
            &mut app,
            m::TAG_NEW_FROM,
            json!({"tag": TAG, "path": "invented\\dmg\\a", "maps": ["lockout"]}),
        )
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
}
