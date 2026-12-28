//! `colour.*`: sets kept in the package, and many colours of a tag and of
//! the level changed as one step of Undo. The tag is the invented weapon of
//! `api::colours`' tests, with a colour of every form.

use scenario_edit::{Command, Value as Placed};

use super::*;
use crate::app::{ToolKind, colours};
use crate::ui::kit::colour::Colour;
use crate::ui::kit::colour::many::{self, Shift, Told};

/// A set for the calls that change one.
pub(super) fn setup(api: &mut Api, app: &mut App) {
    call(api, app, m::COLOUR_MAKE, json!({"name": "Lamps", "colours": ["#ffffff"]}));
}

fn weapon(t: &Temp) -> (Api, App) {
    let (mut api, mut app) = (Api::new(), app(t));
    super::setup(&mut api, &mut app, t, m::COLOUR_FOUND);
    (api, app)
}

/// The weapon's own bytes, and its list's.
fn bytes(app: &App) -> [Vec<u8>; 2] {
    [(0x1100, 0x4c), (0x1180, 8)].map(|(at, n)| app.tags.read(fixture::id(2), fixture::META + at, n).unwrap())
}

fn found(api: &mut Api, app: &mut App, of: Value) -> Vec<Value> {
    call(api, app, m::COLOUR_FOUND, of)["colours"].as_array().unwrap().clone()
}

fn hexes(all: &[Value]) -> Vec<String> {
    all.iter().map(|c| format!("{} {}", c["hex"].as_str().unwrap(), c["strength"])).collect()
}

#[test]
fn a_set_is_kept_in_the_package_and_changed_there() {
    let t = Temp::new("colour-sets");
    let (mut api, mut app) = (Api::new(), app(&t));
    let made = call(&mut api, &mut app, m::COLOUR_MAKE, json!({"name": "Dusk", "colours": ["#ff9a50", {"hex": "#304878", "strength": 2, "name": "Moon"}]}));
    let id = made["set"]["id"].as_str().unwrap().to_owned();
    assert_eq!(made["set"]["colours"][1], json!({"hex": "#304878", "strength": 2.0, "name": "Moon"}));
    let change = |api: &mut Api, app: &mut App, what: Value| {
        let mut p = json!({"set": id});
        p.as_object_mut().unwrap().extend(what.as_object().unwrap().clone());
        api.call(app, m::COLOUR_CHANGE, p)
    };
    change(&mut api, &mut app, json!({"put": "#203040"})).unwrap();
    change(&mut api, &mut app, json!({"take": 0})).unwrap();
    let named = change(&mut api, &mut app, json!({"name": "Night"})).unwrap();
    assert_eq!((&named["set"]["name"], hexes(named["set"]["colours"].as_array().unwrap())), (&json!("Night"), vec!["#304878 2.0".into(), "#203040 1.0".into()]));

    // Another run of Studio has it.
    let mut again = super::app(&t);
    let own = call(&mut api, &mut again, m::COLOUR_SETS, json!({"from": "own"}));
    assert_eq!(own["sets"], json!([named["set"]]));

    assert_eq!(code_of(change(&mut api, &mut app, json!({"take": 9}))), code::REFUSED);
    assert_eq!(code_of(change(&mut api, &mut app, json!({"take": 0, "name": "x"}))), code::INVALID_PARAMS);
    assert_eq!(code_of(change(&mut api, &mut app, json!({"put": "blue"}))), code::INVALID_PARAMS);
    assert_eq!(change(&mut api, &mut app, json!({"remove": true})).unwrap()["set"], Value::Null);
    let missing = json!({"set": "made-Covenant", "put": "#ffffff"});
    assert_eq!(code_of(api.call(&mut app, m::COLOUR_CHANGE, missing)), code::REFUSED, "only a person's own");
}

#[test]
fn a_picture_makes_a_set_named_after_it() {
    let t = Temp::new("colour-picture");
    let (mut api, mut app) = (Api::new(), app(&t));
    let file = t.path("night_sky.png");
    image::RgbaImage::from_pixel(16, 16, image::Rgba([20, 40, 90, 255])).save(&file).unwrap();
    let made = call(&mut api, &mut app, m::COLOUR_MAKE, json!({"picture": file.display().to_string()}));
    assert_eq!((&made["set"]["name"], made["set"]["colours"].as_array().unwrap().len()), (&json!("night sky"), 1));
    let not = json!({"picture": t.path("example.map").display().to_string()});
    assert_eq!(code_of(api.call(&mut app, m::COLOUR_MAKE, not)), code::REFUSED);
}

#[test]
fn the_colours_of_a_tag_shift_as_one_step_and_come_back_to_the_bit() {
    let t = Temp::new("colour-shift");
    let (mut api, mut app) = weapon(&t);
    let of = json!({"tag": "weap"});
    let before = found(&mut api, &mut app, of.clone());
    let was = bytes(&app);
    assert!(before.len() >= 9, "{before:?}");

    let steps = app.tags.undo_len();
    let n = call(&mut api, &mut app, m::COLOUR_SHIFT, json!({"tag": "weap", "hue": 120}))["shifted"].clone();
    assert_eq!(n, json!(before.len()));
    assert_eq!(app.tags.undo_len(), steps + 1, "however many there are");
    let after = found(&mut api, &mut app, of.clone());
    assert_eq!(after[0]["hex"], "#ff4080", "a third of the way round: {} was {}", after[0], before[0]);
    app.dispatch(Action::Undo);
    assert_eq!(bytes(&app), was, "to the bit");

    // Some of them, and no shift at all.
    call(&mut api, &mut app, m::COLOUR_SHIFT, json!({"tag": "weap", "which": [1], "richness": -1}));
    let some = found(&mut api, &mut app, of);
    let moved: Vec<usize> = (0..some.len()).filter(|n| some[*n] != before[*n]).collect();
    assert_eq!(moved, [1]);
    app.dispatch(Action::Undo);
    call(&mut api, &mut app, m::COLOUR_SHIFT, json!({"tag": "weap"}));
    assert_eq!((bytes(&app), app.tags.undo_len()), (was, steps), "nothing was changed");

    for bad in [json!({"tag": "weap", "warmth": 2}), json!({"tag": "weap", "which": "all"}), json!({"tag": "weap", "recipe": {"hue": 9}}), json!({"tag": "weap", "strength": -1})] {
        assert_eq!(code_of(api.call(&mut app, m::COLOUR_SHIFT, bad)), code::INVALID_PARAMS);
    }
    assert_eq!(code_of(api.call(&mut app, m::COLOUR_SHIFT, json!({"tag": "weap", "which": [999]}))), code::REFUSED);
}

#[test]
fn the_level_s_sky_and_water_shift_together_and_any_undo_of_the_map_takes_it_back() {
    let t = Temp::new("colour-level");
    let (mut api, mut app) = (Api::new(), app(&t));
    assert_eq!(code_of(api.call(&mut App::new(), m::COLOUR_FOUND, json!({}))), code::NO_DOCUMENT);
    call(&mut api, &mut app, m::LEVEL_SKY_START, json!({"preset": "golden evening"}));
    let sky = app.level_sky().cloned().unwrap();
    let before = found(&mut api, &mut app, json!({}));
    assert!(before.iter().any(|c| c["group"] == "Sky and weather"), "{before:?}");

    call(&mut api, &mut app, m::COLOUR_SHIFT, json!({"hue": 180, "brightness": -0.5}));
    let changed = app.level_sky().cloned().unwrap();
    assert_ne!(changed, sky);
    let file = t.path("data/packages/scratch/sources/example");
    assert_eq!(starter_map::sky::read(&file).unwrap(), Some(changed.clone()), "it is written when the call answers");

    // A placement moved after it is undone first.
    app.session.apply(Command::set(BlockKind::NetgameFlags, 0, "position", Placed::Vec3([1.0, 3.0, 3.0]))).unwrap();
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_eq!(app.level_sky(), Some(&changed));
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_eq!(app.level_sky(), Some(&sky), "from the World as from the Environment tool");
    app.dispatch(Action::RedoIn(ToolKind::Scenario));
    assert_eq!(app.level_sky(), Some(&changed));
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({}));
    assert_eq!(app.level_sky(), Some(&sky), "it is one step of the sky's own list too");
}

#[test]
fn colours_are_tinted_as_a_picture_is() {
    let t = Temp::new("colour-tint");
    let (mut api, mut app) = weapon(&t);
    let tint = json!({"tint": {"colour": [0.0, 0.0, 1.0], "how_far": 1.0, "keep_brightness": false}});
    call(&mut api, &mut app, m::COLOUR_SHIFT, json!({"tag": "weap", "which": [0], "recipe": tint}));
    assert_eq!(found(&mut api, &mut app, json!({"tag": "weap"}))[0]["hex"], "#0000ff");
}

/// The bars say the colours and the pictures as they move, and Keep makes
/// them one step though two histories have it.
#[test]
fn the_level_s_colours_and_pictures_kept_together_are_one_step_of_undo() {
    let t = Temp::new("colour-together");
    let (mut api, mut app) = (Api::new(), app(&t));
    let map = t.path("textured.map");
    std::fs::write(&map, fixture::fixture_with_textured_bsp()).unwrap();
    call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    app.edits_to_target();
    call(&mut api, &mut app, m::LEVEL_SKY_START, json!({"preset": "golden evening"}));
    let sky = app.level_sky().cloned().unwrap();
    let floor = app.resolve_bitmap("floor").unwrap();
    let blue = Colour::plain([0.1, 0.2, 0.9]);
    let now = || Told::Now { to: vec![("0".into(), blue)], back: Vec::new(), pictures: vec![(format!("p{}", floor.0), Shift { hue: 40.0, ..Shift::default() })] };

    app.dispatch(Action::LevelColours);
    assert!(app.level_colours_open());
    many::say(now());
    colours::serve(&mut app);
    assert_ne!(app.level_sky(), Some(&sky), "the level follows");
    assert!(app.recolours_kept().is_empty(), "a picture is a draft until it is kept");
    many::say(Told::Back);
    colours::serve(&mut app);
    assert_eq!(app.level_sky(), Some(&sky));

    app.dispatch(Action::LevelColours);
    many::say(now());
    many::say(Told::Keep);
    colours::serve(&mut app);
    many::close();
    let changed = app.level_sky().cloned().unwrap();
    assert_ne!(changed, sky);
    assert_eq!(app.recolours_kept().iter().map(|(tag, how)| (*tag, how.hue)).collect::<Vec<_>>(), [(floor, 40.0)]);
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_eq!((app.level_sky(), app.recolours_kept().len()), (Some(&sky), 0), "both at once");
    app.dispatch(Action::RedoIn(ToolKind::Scenario));
    assert_eq!((app.level_sky(), app.recolours_kept().len()), (Some(&changed), 1));
}

#[test]
fn the_sets_have_the_level_s_colours_and_the_game_s_need_a_disc() {
    let t = Temp::new("colour-level-set");
    let (mut api, mut app) = (Api::new(), app(&t));
    call(&mut api, &mut app, m::LEVEL_SKY_START, json!({"preset": "clear day"}));
    let sets = call(&mut api, &mut app, m::COLOUR_SETS, json!({}));
    let of = |source: &str| sets["sets"].as_array().unwrap().iter().filter(|s| s["source"] == source).cloned().collect::<Vec<_>>();
    assert!(!of("level")[0]["colours"].as_array().unwrap().is_empty());
    assert!(of("tag")[0]["colours"].as_array().unwrap().is_empty() && of("game").is_empty());
    assert_eq!(code_of(api.call(&mut app, m::COLOUR_READ_GAME, json!({}))), code::REFUSED);
}
