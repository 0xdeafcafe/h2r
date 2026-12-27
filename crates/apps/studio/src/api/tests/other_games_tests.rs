//! `other_games.*` over the invented level `lockout` and a Halo 1 store
//! whose `bloodgulch` holds a pistol and a grunt: listed, taken and placed
//! as references, and one that waits for its disc to convert.

use ::tags::repo::{Body, LooseTag, Node, TagRepo, Tree};

use super::place_bring_tests::{item, opened, stroke, takes, tree, weapons};
use super::*;
use crate::app::content_sources::Found;
use crate::app::package_doc;

const PISTOL: &str = "weap:halo1\\weapons\\pistol\\pistol";
const GRUNT: &str = "char:halo1\\characters\\grunt\\grunt minor";
const DISC: &str = "halo1-xbox";

/// `bloodgulch` converted, with `tags`.
fn store(root: &std::path::Path, tags: &[&str]) {
    let mut repo = TagRepo::open(root).unwrap();
    let dir = root.join("halo1");
    std::fs::create_dir_all(dir.join("levels")).unwrap();
    let mut index = String::new();
    for tag in tags {
        let key = ::workspace::edits::parse_key(tag).unwrap();
        let (group, path) = tag.split_once(':').unwrap();
        index += &format!("{group}\t{path}\t00\tdisc\tbloodgulch\t61\t-\n");
        let node = Node { bytes: vec![0; 4], count: 1, size: 4, align: 4, fields: Vec::new() };
        repo.put(&LooseTag { key, body: Body::Tree(Tree { nodes: vec![node], ..Tree::default() }) }).unwrap();
    }
    std::fs::write(dir.join("index"), index).unwrap();
    std::fs::write(
        dir.join("levels/bloodgulch.toml"),
        "stem = \"bloodgulch\"\nkind = \"multiplayer\"\nsource = \"disc\"\nsandbox = \"halo1\"\nscenario = 'scnr:halo1\\levels\\test\\bloodgulch\\bloodgulch'\n",
    )
    .unwrap();
}

/// `lockout` open, saved in the package `br`, with a store of `tags`.
fn level(t: &Temp, tags: &[&str]) -> (Api, App) {
    let app = app(t);
    tree(&app.tags_root());
    if !tags.is_empty() {
        store(&app.tags_root(), tags);
    }
    let data = app.data_root();
    package_doc::new(&data, "br", "BR").unwrap();
    package_doc::edit_target(&data, Some("br"), false).unwrap();
    opened(t)
}

fn halo1(api: &mut Api, app: &mut App, more: Value) -> Value {
    let mut p = json!({"game": "halo1"});
    for (k, v) in more.as_object().unwrap() {
        p[k] = v.clone();
    }
    call(api, app, m::OTHER_GAMES_LIST, p)
}

#[test]
fn a_halo_1_thing_is_taken_and_placed_as_a_reference() {
    let t = Temp::new("other-games-place");
    let (mut api, mut app) = level(&t, &[PISTOL, GRUNT]);
    assert_eq!(halo1(&mut api, &mut app, json!({}))["reading"], true);
    app.other_games_wait_for_test();
    let v = halo1(&mut api, &mut app, json!({"kind": "weapons"}));
    assert_eq!((&v["total"], &v["reading"], &v["missing"]), (&json!(1), &json!(false), &Value::Null), "{v}");
    let id = format!("tag:{PISTOL}");
    let pistol = &v["things"][0];
    assert_eq!((&pistol["id"], &pistol["state"], &pistol["here"]), (&json!(id), &json!("ready"), &json!(false)), "{v}");
    assert_eq!(pistol["levels"], json!(["bloodgulch"]));

    let took = call(&mut api, &mut app, m::OTHER_GAMES_TAKE, json!({"game": "halo1", "id": id}));
    assert_eq!(took["took"], "in_hand", "{took}");
    assert_eq!(app.world.piece.as_deref(), Some(id.as_str()));

    let before = weapons(&app).len();
    let laid = call(&mut api, &mut app, m::PLACE_SCATTER, stroke(item(PISTOL), json!({"bring": true, "count": 2})));
    assert_eq!(laid["brings"][0]["from"], "halo1_bloodgulch", "{laid}");
    assert!(weapons(&app)[before..].iter().all(|w| w == "halo1\\weapons\\pistol\\pistol"));
    assert_eq!(halo1(&mut api, &mut app, json!({"text": "pistol"}))["things"][0]["here"], true);
    app.dispatch(Action::Save);
    let patches = app.patches_read("br").unwrap();
    assert_eq!(patches.iter().map(|p| p.tag.as_str()).collect::<Vec<_>>(), [PISTOL]);
    assert_eq!(patches[0].take.as_ref().unwrap().from, "halo1_bloodgulch", "the package names where it is from");
}

#[test]
fn a_character_goes_into_the_package_for_squads() {
    let t = Temp::new("other-games-character");
    let (mut api, mut app) = level(&t, &[GRUNT]);
    halo1(&mut api, &mut app, json!({}));
    app.other_games_wait_for_test();
    let ask = json!({"game": "halo1", "id": format!("tag:{GRUNT}")});
    let took = call(&mut api, &mut app, m::OTHER_GAMES_TAKE, ask);
    assert_eq!(took["took"], "brought", "{took}");
    assert_eq!(takes(&app), [GRUNT]);
}

#[test]
fn a_thing_on_the_disc_waits_for_its_source_and_is_then_in_hand() {
    use h1_map::testing::{Opts, Spec, build_with_extra_tags, compress, disc_image};
    let t = Temp::new("other-games-wait");
    let (mut api, mut app) = level(&t, &[]);
    let pistol = Spec { group: b"weap", parent: None, name: "weapons\\pistol\\pistol", data: Some(vec![0; 0x10]) };
    let map = compress(&build_with_extra_tags(&Opts::default(), vec![pistol]).file);
    let path = t.path("halo1.iso");
    std::fs::write(&path, disc_image(h1_map::disc::HALO1_TITLE_ID, &[("bloodgulch.map", map)])).unwrap();
    let levels = vec![level_sources::Level { stem: "bloodgulch".into(), mode: level_sources::Mode::Multiplayer }];
    let source = cmd_import::Kind::from_slug(DISC).unwrap().source_id(&path);
    let listing = level_sources::Found { game: "halo1", slug: DISC, edition: "Xbox", path, levels };
    app.set_content_for_shot(Found::for_test(t.path("discs"), cmd_import::Scan::default(), vec![listing]));
    halo1(&mut api, &mut app, json!({}));
    app.other_games_wait_for_test();
    let id = format!("tag:{PISTOL}");
    let ask = json!({"game": "halo1", "id": id});

    // Its conversion runs already, so asking for it starts no other.
    app.install_for_test(&source, None);
    let took = call(&mut api, &mut app, m::OTHER_GAMES_TAKE, ask.clone());
    assert_eq!(took["took"], "converting", "{took}");
    let v = halo1(&mut api, &mut app, json!({}));
    assert_eq!((&v["things"][0]["state"], &v["converting"]["source"]), (&json!("on_disc"), &json!(source)), "{v}");
    assert!(v["wanted"].is_string());
    assert!(app.world.piece.is_none());

    // A conversion that fails says so and waits no more.
    app.install_for_test(&source, Some(Err("the disc was taken out".into())));
    app.poll_content();
    assert_eq!(halo1(&mut api, &mut app, json!({}))["wanted"], Value::Null);
    app.other_games_wait_for_test();

    app.install_for_test(&source, None);
    call(&mut api, &mut app, m::OTHER_GAMES_TAKE, ask);
    store(&app.tags_root(), &[PISTOL]);
    app.install_for_test(&source, Some(Ok(Vec::new())));
    app.poll_content();
    app.poll_jobs();
    app.other_games_wait_for_test();
    assert_eq!(app.world.piece.as_deref(), Some(id.as_str()));
    assert_eq!(halo1(&mut api, &mut app, json!({}))["wanted"], Value::Null);
}

#[test]
fn what_cannot_be_taken_says_why() {
    let t = Temp::new("other-games-refused");
    let (mut api, mut app) = level(&t, &[PISTOL]);
    let take = |id: &str| json!({"game": "halo1", "id": id});
    let id = format!("tag:{PISTOL}");
    assert_eq!(code_of(api.call(&mut app, m::OTHER_GAMES_TAKE, take(&id))), code::REFUSED, "it is being read");
    app.other_games_wait_for_test();
    assert_eq!(code_of(api.call(&mut app, m::OTHER_GAMES_TAKE, take("tag:weap:halo1\\weapons\\none"))), code::REFUSED);
    for wrong in [json!({"game": "halo2"}), json!({"game": "halo1", "kind": "walls"}), json!({"game": "halo1", "state": "lost"})] {
        assert_eq!(code_of(api.call(&mut app, m::OTHER_GAMES_LIST, wrong)), code::INVALID_PARAMS);
    }
}

#[test]
fn a_halo_1_vehicle_runs_its_own_physics_until_halo_2s_are_chosen() {
    const CART: &str = "vehi:halo1\\vehicles\\cart\\cart";
    let t = Temp::new("other-games-physics");
    let (mut api, mut app) = level(&t, &[PISTOL, CART]);
    let id = format!("tag:{CART}");
    let ask = |set: Value| json!({"id": id, "set": set});
    halo1(&mut api, &mut app, json!({}));
    app.other_games_wait_for_test();
    // The invented cart has no movement record, so it has nothing to choose.
    assert_eq!(code_of(api.call(&mut app, m::OTHER_GAMES_PHYSICS, ask(json!("halo2")))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::OTHER_GAMES_PHYSICS, json!({"id": format!("tag:{PISTOL}")}))), code::REFUSED);

    let warthog = ::workspace::edits::parse_key("vehi:v\\warthog").unwrap();
    app.other_games_physics_for_test(h1_store::key::Game::Halo1, &id, &warthog);
    let v = call(&mut api, &mut app, m::OTHER_GAMES_PHYSICS, json!({"id": id}));
    assert_eq!((&v["physics"], &v["as"]), (&json!("own"), &json!("vehi:v\\warthog")), "{v}");
    call(&mut api, &mut app, m::PLACE_SCATTER, stroke(item(CART), json!({"bring": true, "count": 1})));
    let v = call(&mut api, &mut app, m::OTHER_GAMES_PHYSICS, ask(json!("halo2")));
    assert!(v["physics"] == "halo2" && v["said"].as_str().unwrap().contains("Save"), "{v}");
    assert!(takes(&app).is_empty(), "nothing is written before Save");

    let drive = |app: &App| app.patches_read("br").unwrap()[0].take.as_ref().unwrap().drive.clone();
    app.dispatch(Action::Save);
    assert_eq!((takes(&app), drive(&app).as_deref()), (vec![CART.to_owned()], Some("vehi:v\\warthog")));
    // The take is there now, so its file changes at once.
    let v = call(&mut api, &mut app, m::OTHER_GAMES_PHYSICS, ask(json!("own")));
    assert_eq!((&v["physics"], drive(&app)), (&json!("own"), None), "{v}");
    let v = call(&mut api, &mut app, m::OTHER_GAMES_PHYSICS, ask(json!("own")));
    assert_eq!(v["said"], Value::Null, "it was so");
}
