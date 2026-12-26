//! `place.scatter` with `bring`, `place.waiting`, `.settle` and `.unbring`
//! over the invented map standing in for `lockout`, and an invented tags tree
//! whose `05a` holds two weapons `lockout` lacks.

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

fn tree(root: &std::path::Path) {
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
/// edits go to.
fn level(t: &Temp) -> (Api, App) {
    let mut app = app(t);
    tree(&app.tags_root());
    app.start_index();
    app.wait_index();
    let data = app.data_root();
    package_doc::new(&data, "br", "BR").unwrap();
    package_doc::edit_target(&data, Some("br"), false).unwrap();
    opened(&mut app);
    (Api::new(), app)
}

fn opened(app: &mut App) {
    app.set_loaded_map("lockout");
    app.dispatch(Action::SetAllowGrowth(true));
    app.session.set_world_for_tests(floor());
}

fn stroke(items: Value, over: Value) -> Value {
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

fn kit() -> Value {
    json!([{"tag": format!("tag:{KIT}")}])
}

fn weapons(app: &App) -> usize {
    app.session.scenario().unwrap().block(BlockKind::Weapons).len()
}

fn takes(app: &App) -> Vec<String> {
    app.patches_read("br").unwrap().into_iter().map(|p| p.tag).collect()
}

#[test]
fn another_maps_thing_is_refused_until_bringing_it_is_asked_for() {
    let t = Temp::new("place-bring-ask");
    let (mut api, mut app) = level(&t);
    let e = api.call(&mut app, m::PLACE_SCATTER, stroke(kit(), json!({}))).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("05a") && e.message.contains("bring") && e.message.contains("br"), "{}", e.message);
    // One no palette takes cannot be brought to be placed.
    let grain = json!([{"tag": format!("tag:{GRAIN}")}]);
    let e = api.call(&mut app, m::PLACE_SCATTER, stroke(grain, json!({"bring": true}))).unwrap_err();
    assert!(e.message.contains("no palette takes a bitm tag"), "{}", e.message);
    assert!(takes(&app).is_empty());
}

#[test]
fn a_stroke_brings_all_it_needs_in_one_change_and_waits() {
    let t = Temp::new("place-bring-change");
    let (mut api, mut app) = level(&t);
    let before = weapons(&app);
    let items = json!([{"tag": format!("tag:{KIT}")}, {"tag": format!("tag:{OTHER}")}, {"block": "weapons", "palette": 0}]);

    let ask = stroke(items.clone(), json!({"bring": true, "preview": true}));
    let v = call(&mut api, &mut app, m::PLACE_SCATTER, ask);
    let brings = v["brings"].as_array().unwrap();
    assert_eq!(brings.len(), 2, "{v}");
    assert!(brings.iter().all(|b| b["from"] == "05a" && b["ok"] == true && b["adds"] == 2), "{v}");
    assert_eq!((&v["placed"], &v["waiting"]), (&Value::Null, &Value::Null));
    assert!(takes(&app).is_empty() && app.waiting().is_empty(), "a preview writes nothing");

    let v = call(&mut api, &mut app, m::PLACE_SCATTER, stroke(items, json!({"bring": true})));
    assert_eq!(v["placed"], Value::Null, "the level does not hold them yet");
    assert_eq!((&v["waiting"]["id"], &v["waiting"]["package"]), (&json!("stroke-1"), &json!("br")), "{v}");
    assert_eq!(weapons(&app), before);
    assert_eq!(takes(&app), [KIT, OTHER]);
    let changes = app.change_list("br").unwrap();
    assert_eq!(changes.len(), 1, "both came in one change");
    assert_eq!(v["waiting"]["changes"], json!([changes[0].id]));

    let w = call(&mut api, &mut app, m::PLACE_WAITING, json!({}));
    let w = &w["waiting"][0];
    assert_eq!((&w["ready"], &w["lacks"]), (&json!(false), &json!([KIT, OTHER])), "{w}");
    assert_eq!(w["points"].as_array().unwrap().len(), v["points"].as_array().unwrap().len());
}

#[test]
fn a_waiting_stroke_is_placed_as_one_undo_step_once_the_level_holds_its_tags() {
    let t = Temp::new("place-bring-settle");
    let (mut api, mut app) = level(&t);
    let made = call(&mut api, &mut app, m::PLACE_SCATTER, stroke(kit(), json!({"bring": true})));
    let early = call(&mut api, &mut app, m::PLACE_SETTLE, json!({}));
    assert_eq!((&early["settled"][0]["placed"], &early["waiting"]), (&Value::Null, &json!(1)));
    let why = early["settled"][0]["why"].as_str().unwrap();
    assert!(why.contains("kit") && why.contains("br"), "{why}");

    // The level with the package: it holds the weapon.
    open_map(&mut api, &mut app, &t, "with-kit.map", fixture::fixture_with_spare_weapon());
    opened(&mut app);
    let before = weapons(&app);
    let done = call(&mut api, &mut app, m::PLACE_SETTLE, json!({"id": "stroke-1"}));
    let placed = done["settled"][0]["placed"].as_array().unwrap();
    assert_eq!((placed.len(), &done["waiting"]), (12, &json!(0)), "{done}");
    let s = app.session.scenario().unwrap();
    for (entry, point) in placed.iter().zip(made["points"].as_array().unwrap()) {
        let at = s.get(BlockKind::Weapons, entry["index"].as_u64().unwrap() as usize, "position").unwrap();
        let want: Vec<f32> = point["position"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
        assert_eq!(at.as_vec3().unwrap().to_vec(), want);
    }
    app.dispatch(Action::Undo);
    assert_eq!(weapons(&app), before);
}

#[test]
fn taking_a_stroke_back_takes_its_tags_out_unless_another_needs_them() {
    let t = Temp::new("place-bring-back");
    let (mut api, mut app) = level(&t);
    for seed in [1, 2] {
        call(&mut api, &mut app, m::PLACE_SCATTER, stroke(kit(), json!({"bring": true, "seed": seed})));
    }
    assert_eq!(takes(&app), [KIT], "the second finds the take of the first");
    let first = call(&mut api, &mut app, m::PLACE_UNBRING, json!({"id": "stroke-1"}));
    assert_eq!((&first["kept_for_another"], &first["waiting"]), (&json!(true), &json!(1)), "{first}");
    assert_eq!(takes(&app), [KIT]);
    let second = call(&mut api, &mut app, m::PLACE_UNBRING, json!({"id": "stroke-2"}));
    assert_eq!((&second["kept_for_another"], &second["waiting"]), (&json!(false), &json!(0)), "{second}");
    assert!(takes(&app).is_empty());
    let none = api.call(&mut app, m::PLACE_UNBRING, json!({"id": "stroke-2"}));
    assert_eq!(code_of(none), code::REFUSED);
}

#[test]
fn a_copy_of_an_entry_cannot_wait() {
    let t = Temp::new("place-bring-copy");
    let (mut api, mut app) = level(&t);
    let items = json!([{"block": "weapons", "like": 0}, {"tag": format!("tag:{KIT}")}]);
    let e = api.call(&mut app, m::PLACE_SCATTER, stroke(items, json!({"bring": true}))).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("copy"), "{}", e.message);
    assert!(takes(&app).is_empty() && app.waiting().is_empty(), "nothing is half done");
}

#[test]
fn a_waiting_stroke_outlives_the_window() {
    let t = Temp::new("place-bring-kept");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::PLACE_SCATTER, stroke(kit(), json!({"bring": true})));
    let mut again = App::new();
    again.set_data_root(t.path("data"));
    again.set_loaded_map("lockout");
    assert_eq!(again.waiting(), app.waiting());
    again.set_loaded_map("midship");
    assert!(again.waiting().is_empty(), "another level's strokes are not this one's");
}

#[test]
fn a_thing_let_go_of_over_the_level_waits_there_and_stands_once_it_is_opened_again() {
    use crate::app::interact::{Payload, Target};
    let t = Temp::new("place-bring-drop");
    let (mut api, mut app) = level(&t);
    let before = weapons(&app);
    let (payload, target) = (Payload::Tag(format!("tag:{KIT}")), Target::Viewport { at: [3.0, 4.0, 0.0] });
    assert!(app.drop_check(&payload, &target).unwrap().contains("opened again"));
    app.dispatch(Action::Drop { payload, target });
    assert_eq!((weapons(&app), app.waiting_things()), (before, 1));
    assert_eq!(app.waiting()[0].points[0].at, [3.0, 4.0, 0.0]);
    assert_eq!(takes(&app), [KIT]);
    // A press of Place turns it as its options say.
    app.dispatch(Action::StandTag { asset: format!("tag:{KIT}"), at: [5.0, 4.0, 0.0], ypr: [1.0, 0.0, 0.0] });
    assert_eq!(app.waiting_things(), 2);
    assert_eq!(app.settle_ready(), 0, "the level does not hold it yet");

    open_map(&mut api, &mut app, &t, "with-kit.map", fixture::fixture_with_spare_weapon());
    opened(&mut app);
    let before = weapons(&app);
    assert_eq!(app.settle_ready(), 2);
    assert_eq!((weapons(&app), app.waiting_things()), (before + 2, 0));
    assert_eq!(app.settle_ready(), 0, "once for each opening");
}
