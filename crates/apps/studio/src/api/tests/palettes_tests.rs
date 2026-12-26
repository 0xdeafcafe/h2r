//! `palettes.*` over a catalogue of invented things, written as `h2 palettes
//! list --json` writes it.

use level_palettes::{Catalogue, Entry, Evidence, Kind, Place, Source, Spot};

use super::*;

const ROCK: &str = "tag:scen:objects\\test\\rock";

/// Writes the catalogue: three scenery rocks, the invented map's own weapon,
/// a deer and a loose piece of a level.
pub(super) fn catalogue(t: &Temp) {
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
    let file = t.path("data/studio/palettes.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, serde_json::to_vec_pretty(&all).unwrap()).unwrap();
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
fn with_no_catalogue_the_palettes_say_how_to_make_one() {
    let t = Temp::new("palettes-none");
    let mut app = app(&t);
    let e = Api::new().call(&mut app, m::PALETTES_LIST, json!({})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("h2 palettes list --json"), "{}", e.message);
}

#[test]
fn a_palette_is_listed_a_page_at_a_time_with_how_each_is_placed() {
    let (_t, mut api, mut app) = ready("palettes-list");
    let v = call(&mut api, &mut app, m::PALETTES_LIST, json!({"palette": "rocks", "limit": 2}));
    assert_eq!((&v["total"], v["entries"].as_array().unwrap().len()), (&json!(3), 2), "{v}");
    let rest = call(&mut api, &mut app, m::PALETTES_LIST, json!({"palette": "rocks", "limit": 2, "offset": 2}));
    assert_eq!(rest["entries"].as_array().unwrap().len(), 1);
    assert!(v["entries"].as_array().unwrap().iter().all(|e| e["route"] == "bring" && e["reason"] == Value::Null));

    // The open level holds the weapon, and nothing places a creature.
    let v = call(&mut api, &mut app, m::PALETTES_LIST, json!({"palette": "weapons"}));
    assert_eq!((ids(&v["entries"]), &v["entries"][0]["route"]), (vec!["tag:weap:objects\\test\\blaster"], &json!("here")));
    let v = call(&mut api, &mut app, m::PALETTES_LIST, json!({"palette": "animals"}));
    assert_eq!(v["entries"][0]["route"], "no");
    assert!(v["entries"][0]["reason"].as_str().unwrap().contains("creatures"), "{v}");

    // The counts follow what narrows the list.
    let v = call(&mut api, &mut app, m::PALETTES_LIST, json!({"map": "two"}));
    let rocks = v["palettes"].as_array().unwrap().iter().find(|p| p["id"] == "rocks").unwrap();
    assert_eq!((&v["total"], &rocks["count"], &v["unsorted"]), (&json!(3), &json!(1), &json!(0)), "{v}");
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
    std::fs::write(t.path("data/studio/palettes.json"), r#"{"entries": []}"#).unwrap();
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
