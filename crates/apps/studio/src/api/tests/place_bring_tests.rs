//! Another map's things placed on the open level (`app::place_bring`): with
//! `place.scatter` and `place.brush`, by a drop and off a palette, over the
//! invented map standing in for `lockout`, and an invented tags tree whose
//! `05a` holds two weapons `lockout` lacks. `workspace::take` tests the build
//! that lays the tags in a map.

use ::tags::repo::store::Manifest;
use ::tags::repo::{Body, LooseTag, Node, TagKey, TagRepo, Tree, Value as TagValue};
use scenario_edit::geometry::Tri;

use super::*;
use crate::app::package_doc;

/// The spare weapon of `fixture::fixture_with_spare_weapon`.
const KIT: &str = "weap:objects\\test\\kit";
const OTHER: &str = "weap:objects\\test\\other";
const GRAIN: &str = "bitm:objects\\test\\grain";

fn floor() -> Vec<Tri> {
    let at = |x: f32, y: f32| [x, y, 0.0];
    let n = [0.0, 0.0, 1.0];
    vec![
        Tri { p: [at(-1e3, -1e3), at(1e3, -1e3), at(1e3, 1e3)], n },
        Tri { p: [at(-1e3, -1e3), at(1e3, 1e3), at(-1e3, 1e3)], n },
    ]
}

pub(super) fn tree(root: &std::path::Path) {
    let k = |t: &str| ::workspace::edits::parse_key(t).unwrap();
    let mut repo = TagRepo::create(root).unwrap();
    for (tag, names) in [(KIT, Some(GRAIN)), (OTHER, Some(GRAIN)), (GRAIN, None)] {
        let fields = names.iter().map(|r| (0, TagValue::Ref(k(r)))).collect();
        let node = Node { bytes: vec![0; 4], count: 1, size: 4, align: 4, fields };
        repo.put(&LooseTag { key: k(tag), body: Body::Tree(Tree { nodes: vec![node], ..Tree::default() }) }).unwrap();
    }
    let all: Vec<(TagKey, Option<String>)> = [KIT, OTHER, GRAIN].iter().map(|t| (k(t), None)).collect();
    for (map, tags) in [("05a", all), ("lockout", Vec::new())] {
        let manifest = Manifest { map: map.into(), name: map.into(), tags, ..Default::default() };
        repo.put_manifest(&manifest, b"header").unwrap();
    }
}

/// The invented map as `lockout`, with room to grow, and `br` the package
/// the level is saved in.
fn level(t: &Temp) -> (Api, App) {
    let app = app(t);
    tree(&app.tags_root());
    let data = app.data_root();
    package_doc::new(&data, "br", "BR").unwrap();
    package_doc::edit_target(&data, Some("br"), false).unwrap();
    opened(t)
}

/// The level opened in a window of its own, with what its package has.
pub(super) fn opened(t: &Temp) -> (Api, App) {
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    app.edits_to_target();
    app.start_index();
    app.wait_index();
    let mut api = Api::new();
    open_map(&mut api, &mut app, t, "lockout.map", fixture::fixture());
    app.set_loaded_map("lockout");
    app.dispatch(Action::SetAllowGrowth(true));
    app.session.set_world_for_tests(floor());
    (api, app)
}

pub(super) fn stroke(items: Value, over: Value) -> Value {
    let mut p = json!({
        "items": items,
        "area": {"stroke": {"points": [[20, 20, 0], [40, 20, 0]], "radius": 4}},
        "count": 12, "spacing": 0.5, "keep_clear": 0, "seed": 5,
    });
    for (k, v) in over.as_object().unwrap() {
        p[k] = v.clone();
    }
    p
}

pub(super) fn item(tag: &str) -> Value {
    json!([{"tag": format!("tag:{tag}")}])
}

/// The path of the tag each weapon row of the level places.
pub(super) fn weapons(app: &App) -> Vec<String> {
    let s = app.session.scenario().unwrap();
    let name = |i| s.object_tag(BlockKind::Weapons, i).and_then(|t| s.tags[&t.id].name.clone()).unwrap_or_default();
    (0..s.block(BlockKind::Weapons).len()).map(name).collect()
}

pub(super) fn takes(app: &App) -> Vec<String> {
    app.patches_read("br").unwrap().into_iter().map(|p| p.tag).collect()
}

#[test]
fn another_maps_thing_is_refused_until_bringing_it_is_asked_for() {
    let t = Temp::new("place-bring-ask");
    let (mut api, mut app) = level(&t);
    let e = api.call(&mut app, m::PLACE_SCATTER, stroke(item(KIT), json!({}))).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("05a") && e.message.contains("bring") && e.message.contains("br"), "{}", e.message);
    // One no palette takes cannot be brought to be placed.
    let e = api.call(&mut app, m::PLACE_SCATTER, stroke(item(GRAIN), json!({"bring": true}))).unwrap_err();
    assert!(e.message.contains("no palette takes a bitm tag"), "{}", e.message);
    assert_eq!(app.brought().count(), 0);
}

#[test]
fn a_stroke_brings_what_it_lays_and_places_it_at_once() {
    let t = Temp::new("place-bring-stroke");
    let (mut api, mut app) = level(&t);
    let before = weapons(&app).len();
    let items = json!([{"tag": format!("tag:{KIT}")}, {"tag": format!("tag:{OTHER}")}, {"block": "weapons", "palette": 0}]);
    let ask = stroke(items.clone(), json!({"bring": true, "preview": true}));
    let v = call(&mut api, &mut app, m::PLACE_SCATTER, ask);
    let brings = v["brings"].as_array().unwrap();
    assert_eq!(brings.len(), 2, "{v}");
    assert!(brings.iter().all(|b| b["from"] == "05a" && b["ok"] == true && b["adds"] == 2), "{v}");
    assert_eq!((&v["placed"], app.brought().count()), (&Value::Null, 0), "a preview brings nothing");

    let v = call(&mut api, &mut app, m::PLACE_SCATTER, stroke(items, json!({"bring": true})));
    let points = v["points"].as_array().unwrap();
    assert_eq!(v["placed"].as_array().unwrap().len(), points.len(), "{v}");
    let names = weapons(&app);
    assert_eq!(names.len(), before + points.len());
    for (name, point) in names[before..].iter().zip(points) {
        let want = ["objects\\test\\kit", "objects\\test\\other"].get(point["item"].as_u64().unwrap() as usize);
        assert!(want.is_none_or(|w| w == name), "{name}: {point}");
    }
    assert!(takes(&app).is_empty(), "nothing is written before Save");

    // One that is in already is the level's own: it is not asked again.
    let again = call(&mut api, &mut app, m::PLACE_SCATTER, stroke(item(KIT), json!({"seed": 9, "count": 2})));
    assert_eq!(again["brings"], json!([]));
    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert_eq!(weapons(&app).len(), before, "each stroke is one step");
}

#[test]
fn save_takes_what_the_level_places_and_the_level_opens_with_it() {
    let t = Temp::new("place-bring-save");
    let (mut api, mut app) = level(&t);
    let own = weapons(&app).len();
    call(&mut api, &mut app, m::PLACE_SCATTER, stroke(item(KIT), json!({"bring": true, "count": 3})));
    let laid = weapons(&app);
    call(&mut api, &mut app, m::PLACE_SCATTER, stroke(item(OTHER), json!({"bring": true, "seed": 7, "count": 2})));
    app.dispatch(Action::Undo);
    app.dispatch(Action::Save);
    assert!(!app.is_dirty());
    assert_eq!(takes(&app), [KIT], "the undone one is not the level's");
    assert!(app.change_list("br").unwrap().iter().any(|c| c.name.contains("kit")));

    let (_, again) = opened(&t);
    assert_eq!(weapons(&again), laid, "the level opens with its things");
    assert_eq!(again.brought().map(|c| c.from.as_str()).collect::<Vec<_>>(), ["05a"]);
    assert!(!again.is_dirty());

    // Placed no more, its take goes with it.
    app.dispatch(Action::Undo);
    assert_eq!(weapons(&app).len(), own);
    app.dispatch(Action::Save);
    assert!(takes(&app).is_empty());
}

#[test]
fn a_drop_a_brush_and_a_palette_bring_a_thing_too() {
    let t = Temp::new("place-bring-drop");
    let (mut api, mut app) = level(&t);
    let before = weapons(&app).len();
    let drop = json!({"payload": {"tag": format!("tag:{KIT}")}, "target": {"viewport": [3, 4, 5]}});
    let does = call(&mut api, &mut app, m::DROP_CHECK, drop.clone());
    assert!(does.to_string().contains("05a"), "{does}");
    call(&mut api, &mut app, m::DROP_APPLY, drop);
    assert_eq!(weapons(&app)[before..], ["objects\\test\\kit"]);
    assert!(takes(&app).is_empty(), "a drop writes nothing before Save");

    let ask = json!({"items": item(OTHER)});
    assert_eq!(code_of(api.call(&mut app, m::PLACE_BRUSH, ask.clone())), code::REFUSED);
    let v = call(&mut api, &mut app, m::PLACE_BRUSH, json!({"items": item(OTHER), "bring": true}));
    assert_eq!((&v["brings"][0]["from"], &v["lays"][0]["block"]), (&json!("05a"), &json!("weapons")), "{v}");
    assert_eq!(v["problem"], Value::Null, "{v}");

    app.paint_pick(&format!("tag:{OTHER}"), true).unwrap();
    assert!(app.paint_pick("tag:weap:objects\\test\\nowhere", true).is_err());
}

#[test]
fn a_map_whose_changes_are_saved_nowhere_brings_nothing() {
    let t = Temp::new("place-bring-file");
    let mut app = app(&t);
    tree(&app.tags_root());
    app.start_index();
    app.wait_index();
    app.set_loaded_map("lockout");
    app.dispatch(Action::SetAllowGrowth(true));
    app.session.set_world_for_tests(floor());
    let e = Api::new().call(&mut app, m::PLACE_SCATTER, stroke(item(KIT), json!({"bring": true}))).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("saved nowhere"), "{}", e.message);
}

/// What is to come from another map is the open level's alone. A map with a
/// package of its own reads no saved level when it opens, so what the last
/// one brought was still said to be there, under a number the new level had
/// not heard of.
#[test]
fn what_a_level_brought_goes_with_the_level() {
    let t = Temp::new("place-bring-closed");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::PLACE_SCATTER, stroke(item(KIT), json!({"bring": true, "count": 2})));
    assert_eq!(app.brought().count(), 1);
    assert!(app.placing_tag(&format!("tag:{KIT}")).is_ok());

    call(&mut api, &mut app, m::DOC_CLOSE, json!({"doc": "map", "discard": true}));
    assert_eq!(app.brought().count(), 0);
    assert!(app.placing_tag(&format!("tag:{KIT}")).is_err());

    // The next level brings it again, and places it.
    let (mut api, mut app) = opened(&t);
    let v = call(&mut api, &mut app, m::PLACE_SCATTER, stroke(item(KIT), json!({"bring": true, "count": 2})));
    assert_eq!(v["brings"].as_array().unwrap().len(), 1, "{v}");
}
