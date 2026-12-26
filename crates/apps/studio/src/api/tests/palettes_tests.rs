//! `palettes.*` over a catalogue of invented things, written as `h2 palettes
//! list --json` writes it.

use level_palettes::{Catalogue, Entry, Evidence, Kind, Place, Source, Spot};

use super::*;

const ROCK: &str = "tag:scen:objects\\test\\rock";

/// Writes the catalogue where the editor keeps it.
pub(super) fn catalogue(t: &Temp) {
    let file = t.path("data/studio/palettes.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, serde_json::to_vec_pretty(&things()).unwrap()).unwrap();
}

/// Makes the open level's folder one with a shared map, which is what tells
/// the disc's maps from someone's own. Neither map is a whole one.
pub(super) fn disc(t: &Temp) {
    std::fs::write(t.path("shared.map"), b"no map").unwrap();
}

/// Three scenery rocks, the invented map's own weapon, a deer, a decorator
/// set and a loose piece of a level.
fn things() -> Catalogue {
    let thing = |kind, group: &str, name: &str, map: &str, material: &str, size: f32| Evidence {
        model: true,
        materials: vec![format!("shaders\\{material}")],
        extents: Some([size, size, size]),
        radius: size,
        ..Evidence::new(kind, group, &format!("objects\\test\\{name}"), map)
    };
    let tags = vec![
        thing(Kind::Scenery, "scen", "rock", "one", "rock_cliff", 2.0),
        thing(Kind::Scenery, "scen", "rock_large", "one", "rock_cliff", 6.0),
        thing(Kind::Scenery, "scen", "rock_mossy", "two", "rock_wet", 2.0),
        thing(Kind::Weapon, "weap", "blaster", "two", "metal", 1.0),
        thing(Kind::Creature, "crea", "deer", "two", "fur", 1.0),
        thing(Kind::Decorator, "DECR", "grass", "two", "bush_leaves", 1.0),
    ];
    let names = |paths: &[String]| paths.iter().map(|p| p.rsplit('\\').next().unwrap().replace('_', " ")).collect::<Vec<String>>();
    let mut all = Catalogue::build(tags, Vec::new(), &[], &names);
    let rock = all.get(ROCK).expect("the rock is in the catalogue").clone();
    all.entries.push(Entry {
        name: "Ground (One)".into(),
        kind: Kind::Geometry,
        source: Source::Level(vec![Spot { level: "one".into(), bsp: 0, object: 4, times: 1, first: None }]),
        place: Place::Unsorted,
        ..rock
    });
    all
}

fn ready(name: &str) -> (Temp, Api, App) {
    let t = Temp::new(name);
    let app = app(&t);
    catalogue(&t);
    (t, Api::new(), app)
}

fn ids(v: &Value) -> Vec<&str> {
    v.as_array().unwrap().iter().map(|e| e["id"].as_str().unwrap()).collect()
}

fn blaster(app: &mut App, api: &mut Api) {
    app.dispatch(Action::SetAllowGrowth(true));
    let p = json!({
        "item": {"block": "weapons", "palette": 0}, "ground": false, "count": 2,
        "area": {"box": {"min": [0, 0, 0], "max": [10, 10, 1]}},
    });
    call(api, app, m::PLACE_SCATTER, p);
}

#[test]
fn with_no_disc_the_palettes_ask_for_one() {
    let t = Temp::new("palettes-none");
    let mut app = app(&t);
    let mut api = Api::new();
    for method in [m::PALETTES_LIST, m::PALETTES_SAVED, m::PALETTES_READ] {
        let e = api.call(&mut app, method, json!({})).unwrap_err();
        assert_eq!(e.code, code::REFUSED);
        assert!(e.message.contains("open one") && !e.message.contains("h2 palettes"), "{}", e.message);
    }
}

#[test]
fn the_disc_is_read_in_the_background_once_and_kept() {
    let t = Temp::new("palettes-read");
    let mut app = app(&t);
    let mut api = Api::new();
    let (told, tell) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel::<()>();
    app.palettes_read_for_test(false, move |step| {
        step(0, 5, "");
        step(2, 5, "lockout");
        told.send(()).unwrap();
        wait.recv().unwrap();
        Ok((things(), vec!["two: it did not decode".into()]))
    });
    tell.recv().unwrap();

    // Meanwhile a list is empty and says how far it is, and so does the
    // footer. What needs an entry says to ask again.
    let v = call(&mut api, &mut app, m::PALETTES_LIST, json!({"palette": "rocks"}));
    assert_eq!((&v["total"], &v["entries"]), (&json!(0), &json!([])), "{v}");
    assert_eq!(v["reading"], json!({"done": 2, "total": 5, "map": "lockout"}));
    assert_eq!(call(&mut api, &mut app, m::PALETTES_SAVED, json!({}))["reading"], v["reading"]);
    let task = app.activity().into_iter().find(|task| task.key == "palettes").expect("in the footer");
    assert_eq!((task.step.as_str(), task.amount.text().as_str()), ("lockout", "2 of 5"));
    for method in [m::PALETTES_SIMILAR, m::PALETTES_FAVOURITE] {
        let e = api.call(&mut app, method, json!({"id": ROCK})).unwrap_err();
        assert_eq!(e.code, code::REFUSED);
        assert!(e.message.contains("2 of 5"), "{}", e.message);
    }

    go.send(()).unwrap();
    app.palettes_wait_for_test();
    let v = call(&mut api, &mut app, m::PALETTES_LIST, json!({"palette": "rocks"}));
    assert_eq!((&v["total"], &v["reading"]), (&json!(3), &Value::Null), "{v}");
    assert!(app.activity().iter().all(|task| task.key != "palettes"));

    // Another window finds the file, with no disc of its own.
    let mut other = App::new();
    other.set_data_root(t.path("data"));
    assert_eq!(call(&mut Api::new(), &mut other, m::PALETTES_LIST, json!({"palette": "rocks"}))["total"], 3);
}

#[test]
fn a_disc_that_does_not_read_is_told_once_and_tried_again() {
    let t = Temp::new("palettes-broken");
    let mut app = app(&t);
    let mut api = Api::new();
    app.palettes_read_for_test(false, |_| Err("no map on it reads".into()));
    app.palettes_wait_for_test();
    let e = api.call(&mut app, m::PALETTES_LIST, json!({})).unwrap_err();
    assert!(e.message.contains("no map on it reads"), "{}", e.message);
    // The next call looks for a disc again, and here there is none.
    let e = api.call(&mut app, m::PALETTES_LIST, json!({})).unwrap_err();
    assert!(e.message.contains("open one"), "{}", e.message);
}

#[test]
fn a_catalogue_stays_in_use_while_the_disc_is_read_again() {
    let (t, mut api, mut app) = ready("palettes-again");
    let (go, wait) = std::sync::mpsc::channel::<()>();
    app.palettes_read_for_test(true, move |_| {
        wait.recv().unwrap();
        Ok((Catalogue::default(), Vec::new()))
    });
    let v = call(&mut api, &mut app, m::PALETTES_LIST, json!({"palette": "rocks"}));
    assert_eq!((&v["total"], v["reading"].is_object()), (&json!(3), true), "{v}");
    go.send(()).unwrap();
    app.palettes_wait_for_test();
    let v = call(&mut api, &mut app, m::PALETTES_LIST, json!({"palette": "rocks"}));
    assert_eq!((&v["total"], &v["reading"]), (&json!(0), &Value::Null), "{v}");

    // Another version's file is no catalogue: the disc is read for a new one.
    disc(&t);
    std::fs::write(t.path("data/studio/palettes.json"), r#"{"things": 3}"#).unwrap();
    let v = call(&mut api, &mut app, m::PALETTES_LIST, json!({}));
    assert_eq!((&v["total"], v["reading"].is_object()), (&json!(0), true), "{v}");
}

#[test]
fn a_palette_is_listed_a_page_at_a_time_with_how_each_is_placed() {
    let (_t, mut api, mut app) = ready("palettes-list");
    let v = call(&mut api, &mut app, m::PALETTES_LIST, json!({"palette": "rocks", "limit": 2}));
    assert_eq!((&v["total"], v["entries"].as_array().unwrap().len()), (&json!(3), 2), "{v}");
    let rest = call(&mut api, &mut app, m::PALETTES_LIST, json!({"palette": "rocks", "limit": 2, "offset": 2}));
    assert_eq!(rest["entries"].as_array().unwrap().len(), 1);
    assert!(v["entries"].as_array().unwrap().iter().all(|e| e["route"] == "bring" && e["reason"] == Value::Null));

    // The open level holds the weapon, and an animal is brought as a rock is.
    // So is a decorator set.
    let v = call(&mut api, &mut app, m::PALETTES_LIST, json!({"palette": "weapons"}));
    assert_eq!((ids(&v["entries"]), &v["entries"][0]["route"]), (vec!["tag:weap:objects\\test\\blaster"], &json!("here")));
    let v = call(&mut api, &mut app, m::PALETTES_LIST, json!({"palette": "animals"}));
    assert_eq!((ids(&v["entries"]), &v["entries"][0]["route"]), (vec!["tag:crea:objects\\test\\deer"], &json!("bring")));
    let v = call(&mut api, &mut app, m::PALETTES_LIST, json!({"palette": "plants"}));
    assert_eq!((&v["entries"][0]["route"], &v["entries"][0]["reason"]), (&json!("bring"), &Value::Null), "{v}");

    // The counts follow what narrows the list.
    let v = call(&mut api, &mut app, m::PALETTES_LIST, json!({"map": "two"}));
    let rocks = v["palettes"].as_array().unwrap().iter().find(|p| p["id"] == "rocks").unwrap();
    assert_eq!((&v["total"], &rocks["count"], &v["unsorted"]), (&json!(4), &json!(1), &json!(0)), "{v}");
    for bad in [json!({"palette": "furniture"}), json!({"look": "dwarf"}), json!({"limit": 0})] {
        assert_eq!(code_of(api.call(&mut app, m::PALETTES_LIST, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
}

#[test]
fn more_like_a_rock_is_the_rock_of_its_material_first() {
    let (_t, mut api, mut app) = ready("palettes-similar");
    let v = call(&mut api, &mut app, m::PALETTES_SIMILAR, json!({"id": ROCK}));
    assert_eq!(v["of"]["id"], ROCK);
    assert_eq!(ids(&v["entries"])[0], "tag:scen:objects\\test\\rock_large", "{v}");
    assert!(v["entries"][0]["why_alike"].as_str().unwrap().contains("same materials"), "{v}");
    assert_eq!(code_of(api.call(&mut app, m::PALETTES_SIMILAR, json!({"id": "tag:scen:none"}))), code::REFUSED);
}

#[test]
fn favourites_are_one_persons_for_every_level() {
    let (t, mut api, mut app) = ready("palettes-favourite");
    call(&mut api, &mut app, m::PALETTES_FAVOURITE, json!({"id": ROCK}));
    let v = call(&mut api, &mut app, m::PALETTES_LIST, json!({"text": "rock large"}));
    assert_eq!(v["entries"][0]["favourite"], false);

    // Another window, with no level open.
    let mut other = App::new();
    other.set_data_root(t.path("data"));
    let v = call(&mut Api::new(), &mut other, m::PALETTES_SAVED, json!({}));
    assert_eq!((ids(&v["favourites"]), &v["favourites"][0]["favourite"]), (vec![ROCK], &json!(true)));
    call(&mut Api::new(), &mut other, m::PALETTES_FAVOURITE, json!({"id": ROCK, "on": false}));
    let v = call(&mut Api::new(), &mut other, m::PALETTES_SAVED, json!({}));
    assert_eq!(v["favourites"], json!([]));
    let unknown = api.call(&mut app, m::PALETTES_FAVOURITE, json!({"id": "tag:scen:none"}));
    assert_eq!(code_of(unknown), code::REFUSED);
}

#[test]
fn what_was_placed_last_comes_first() {
    let (_t, mut api, mut app) = ready("palettes-recent");
    blaster(&mut app, &mut api);
    let v = call(&mut api, &mut app, m::PALETTES_SAVED, json!({}));
    assert_eq!(ids(&v["recent"]), ["tag:weap:objects\\test\\blaster"], "{v}");
    assert_eq!(v["missing"], json!([]));
}

#[test]
fn an_id_this_disc_lacks_is_named() {
    let (t, mut api, mut app) = ready("palettes-missing");
    blaster(&mut app, &mut api);
    std::fs::write(t.path("data/studio/palettes.json"), serde_json::to_vec(&Catalogue::default()).unwrap()).unwrap();
    let v = call(&mut api, &mut app, m::PALETTES_SAVED, json!({}));
    assert_eq!((&v["recent"], &v["missing"]), (&json!([]), &json!(["tag:weap:objects\\test\\blaster"])), "{v}");
}

#[test]
fn a_piece_of_a_level_is_not_laid_by_a_brush() {
    let (_t, mut api, mut app) = ready("palettes-level");
    let p = json!({"item": {"tag": "level:one:0:4"}, "area": {"circle": {"center": [0, 0, 0], "radius": 3}}});
    let e = api.call(&mut app, m::PLACE_SCATTER, p).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("Ground (One)"), "{}", e.message);
}

#[test]
fn a_rock_is_laid_to_be_built_in_and_taken_up_again() {
    let (t, mut api, mut app) = ready("palettes-rock");
    let recipe = json!({
        "key": "one-rock-0-4", "name": "Rock 1 (One)", "level": "one", "style": "human", "kind": "rock",
        "ground": 0.0, "cut": [{"centre": [0.0, 0.0, 0.0], "size": [1.0, 1.0, 1.0]}],
    });
    let mut all = things();
    all.entries.last_mut().unwrap().recipe = Some(serde_json::from_value(recipe).unwrap());
    std::fs::write(t.path("data/studio/palettes.json"), serde_json::to_vec(&all).unwrap()).unwrap();
    let p = json!({
        "item": {"tag": "level:one:0:4"}, "ground": false, "count": 2, "spacing": 5,
        "area": {"box": {"min": [0, 0, 0], "max": [20, 20, 1]}},
    });
    let e = api.call(&mut app, m::PLACE_SCATTER, p.clone()).unwrap_err();
    assert!(e.code == code::REFUSED && e.message.contains("New map"), "{}", e.message);

    let dir = t.path("data").join("maps").join("yard");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("report.json"), r#"{"kind":"multiplayer"}"#).unwrap();
    app.open_package_for_test("yard");
    let v = call(&mut api, &mut app, m::PLACE_SCATTER, p);
    assert_eq!((&v["rocks"], &v["block"], &v["placed"]), (&json!(2), &json!("ground"), &json!([])), "{v}");
    let v = call(&mut api, &mut app, m::PLACE_ROCKS, json!({}));
    assert_eq!((v["waiting"].as_array().unwrap().len(), &v["refusal"]), (2, &Value::Null), "{v}");
    // The invented map is no package of its own.
    assert_eq!(code_of(api.call(&mut app, m::PLACE_ROCKS, json!({"build": true}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::PLACE_ROCKS, json!({"build": true, "clear": true}))), code::INVALID_PARAMS);
    let v = call(&mut api, &mut app, m::PLACE_ROCKS, json!({"clear": true}));
    assert_eq!((&v["taken"], &v["waiting"]), (&json!(2), &json!([])), "{v}");
}
