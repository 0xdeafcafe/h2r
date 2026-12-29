//! `terrain.*` over the invented map (docs/apps/studio/ground.md, "In the
//! editor"): a sheet is laid, changed by one step of Undo at a time and kept
//! in the package. There is no game: what one is sent is `play::terrain`'s
//! test, and what each change does to a ground is `ground_edit`'s own.

use super::*;

const GRASS: &str = "shad:scenarios\\test\\grass";
const DIRT: &str = "shad:scenarios\\test\\dirt";


/// Four blocks of level ground round the middle, in grass and dirt.
pub(super) fn setup(api: &mut Api, app: &mut App) {
    call(api, app, m::TERRAIN_NEW, json!({"at": [-1, -1], "blocks": [2, 2], "z": 1, "look": "none"}));

    let paint = json!({"materials": [{"name": GRASS}, {"name": DIRT}]});
    call(api, app, m::TERRAIN_DO, json!({"ops": [{"op": "paint", "paint": paint}], "name": "Layers"}));
}

/// The same with a ramp on it, and the tool that made it in hand.
pub(super) fn ramped(api: &mut Api, app: &mut App) {
    setup(api, app);
    ramped_on(api, app);
}

fn ramped_on(api: &mut Api, app: &mut App) {
    let ramp = json!({"op": "ramp", "path": [[0, 0, 1], [10, 0, 3]], "width": 3, "soft": 1});
    call(api, app, m::TERRAIN_DO, json!({"ops": [ramp], "name": "Ramp"}));
    call(api, app, m::TERRAIN_TOOL, json!({"hand": "ground", "tool": "ramp"}));
}

/// The same with bumps on it, which are from a seed.
pub(super) fn bumpy(api: &mut Api, app: &mut App) {
    setup(api, app);
    let bumps = json!({"op": "stroke", "brush": {"noise": {"by": 1, "scale": 3, "octaves": 3, "seed": 4}}, "path": [[0, 0]], "radius": 6});
    call(api, app, m::TERRAIN_DO, json!({"ops": [bumps], "name": "Bumps"}));
}

fn hill(by: f64) -> Value {
    json!({"op": "stroke", "brush": {"raise": {"by": by}}, "path": [[0, 0]], "radius": 6})
}

fn height(api: &mut Api, app: &mut App) -> f64 {
    call(api, app, m::TERRAIN_AT, json!({"at": [0, 0]}))["z"].as_f64().unwrap()
}

#[test]
fn every_terrain_method_has_a_short_one_line_help() {
    let mut app = App::new();
    let mut api = Api::new();
    let brief = call(&mut api, &mut app, m::METHODS, json!({"prefix": "terrain.", "brief": true}));
    let brief = brief.as_array().unwrap();
    assert_eq!(brief.len(), 14, "{brief:?}");
    for d in brief {
        let help = d["help"].as_str().unwrap();
        assert!(!help.is_empty() && !help.ends_with('\u{2026}') && help.chars().count() <= 100, "{d}");
    }
}

#[test]
fn a_level_has_no_sheet_until_one_is_laid_and_is_not_laid_over() {
    let mut api = Api::new();
    let none = api.call(&mut App::new(), m::TERRAIN_STATE, json!({}));
    assert_eq!(code_of(none), code::NO_DOCUMENT);

    let t = Temp::new("terrain-new");
    let mut app = app(&t);
    assert_eq!(call(&mut api, &mut app, m::TERRAIN_STATE, json!({}))["ground"], Value::Null);
    let refused = api.call(&mut app, m::TERRAIN_DO, json!({"ops": [hill(3.0)]})).unwrap_err();
    assert_eq!(refused.code, code::REFUSED);
    assert!(refused.message.contains("no ground sheet"), "{}", refused.message);

    let laid = call(&mut api, &mut app, m::TERRAIN_NEW, json!({"at": [-1, -1], "blocks": [2, 2], "z": 1}));
    assert_eq!(laid["ground"]["at"], json!([-32.0, -32.0]));
    assert_eq!(laid["ground"]["size"], json!([64.0, 64.0]));
    assert_eq!(code_of(api.call(&mut app, m::TERRAIN_NEW, json!({}))), code::REFUSED, "it would throw the ground away");
    let again = call(&mut api, &mut app, m::TERRAIN_NEW, json!({"at": [0, 0], "blocks": [1, 1], "replace": true}));
    assert_eq!(again["ground"]["blocks"], json!([1, 1]));
}

#[test]
fn a_new_sheet_wears_ground_until_it_is_told() {
    let t = Temp::new("terrain-worn");
    let (mut api, mut app) = (Api::new(), app(&t));
    let bad = json!({"at": [-1, -1], "blocks": [2, 2], "look": "lava"});
    assert_eq!(code_of(api.call(&mut app, m::TERRAIN_NEW, bad)), code::INVALID_PARAMS);
    call(&mut api, &mut app, m::TERRAIN_NEW, json!({"at": [-1, -1], "blocks": [2, 2], "z": 0}));
    let steep = json!({"op": "stroke", "brush": {"raise": {"by": 8}}, "path": [[0, 0]], "radius": 10, "soft": 0.3});
    call(&mut api, &mut app, m::TERRAIN_DO, json!({"ops": [steep, {"op": "water", "level": 0.5}]}));
    let mut layer = |at: [f64; 2]| call(&mut api, &mut app, m::TERRAIN_AT, json!({"at": at}))["layer"].clone();
    assert_eq!(layer([8.5, 0.0]), json!("ground/coagulation_cliff"), "no one painted it");
    assert_eq!(layer([0.0, 0.0]), json!("ground/coagulation_grass"));
    assert_eq!(layer([30.0, 0.0]), json!("ground/beaver_creek_sand"), "under water");
    let bare = call(&mut api, &mut app, m::TERRAIN_NEW, json!({"at": [-1, -1], "blocks": [2, 2], "look": "none", "replace": true}));
    assert_eq!(bare["ground"]["layers"].as_array().unwrap().len(), 1);
}

#[test]
fn a_floor_plate_is_named_and_taken_and_a_level_without_one_says_so() {
    let t = Temp::new("terrain-plate-call");
    let (mut api, mut app) = (Api::new(), app(&t));
    let refused = api.call(&mut app, m::TERRAIN_NEW, json!({"take_plate": true}));
    assert_eq!(code_of(refused), code::REFUSED);
    let state = call(&mut api, &mut app, m::TERRAIN_STATE, json!({}));
    assert_eq!((&state["ground"], &state["plate"]), (&Value::Null, &json!([])), "nothing was laid");
    assert_eq!(code_of(api.call(&mut app, m::TERRAIN_BUILD, json!({}))), code::NO_DOCUMENT, "the disc's own level");

    app.open_package_for_test("yard");
    let at = ::content::store::maps_dir(&app.data_root()).join("yard").join("sources").join("yard");
    std::fs::create_dir_all(&at).unwrap();
    let floor = "grid: 16\nbrushes:\n  - { id: floor, kind: floor, shape: floor_plate, size: [2048, 2048, 16], at: [-10.24, -10.24, -0.16] }\n";
    std::fs::write(at.join(starter_map::BLOCKOUT_FILE), floor).unwrap();
    assert_eq!(call(&mut api, &mut app, m::TERRAIN_STATE, json!({}))["plate"], json!(["floor"]));
    let laid = call(&mut api, &mut app, m::TERRAIN_NEW, json!({"at": [-1, -1], "blocks": [2, 2], "take_plate": true}));
    assert!((laid["ground"]["z"].as_f64().unwrap() - 0.02).abs() < 1e-4, "{laid}");
    assert_eq!((&laid["plate"], &laid["ground"]["in_map"]), (&json!([]), &json!(false)));
    assert_eq!(code_of(api.call(&mut app, m::TERRAIN_TAKE_PLATE, json!({}))), code::REFUSED, "it is gone");
    assert_eq!(code_of(api.call(&mut app, m::TERRAIN_BUILD, json!({}))), code::REFUSED, "map.new did not make this one");
}

#[test]
fn a_call_is_one_step_and_none_of_it_goes_in_when_a_part_cannot() {
    let t = Temp::new("terrain-do");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app);
    let done = call(&mut api, &mut app, m::TERRAIN_DO, json!({"ops": [hill(3.0), {"op": "water", "level": 0.5}], "name": "Hill and lake"}));
    assert_eq!((&done["ground"]["steps"], &done["ground"]["last"]), (&json!(2), &json!("Hill and lake")));
    assert_eq!(done["ground"]["water"], json!(0.5));
    assert!((height(&mut api, &mut app) - 4.0).abs() < 0.05);

    // The second has no brush there is.
    let bad = json!({"ops": [hill(3.0), {"op": "stroke", "brush": {"melt": {}}, "path": [[0, 0]], "radius": 6}]});
    assert_eq!(code_of(api.call(&mut app, m::TERRAIN_DO, bad)), code::INVALID_PARAMS);
    let wide = json!({"ops": [hill(3.0), {"op": "stroke", "brush": {"raise": {"by": 1}}, "path": [[0, 0]], "radius": 6000}]});
    assert_eq!(code_of(api.call(&mut app, m::TERRAIN_DO, wide)), code::INVALID_PARAMS);
    assert!((height(&mut api, &mut app) - 4.0).abs() < 0.05, "the first of them was taken back");

    let undone = call(&mut api, &mut app, m::TERRAIN_UNDO, json!({}));
    assert_eq!((&undone["ground"]["steps"], &undone["ground"]["water"]), (&json!(1), &Value::Null));
    call(&mut api, &mut app, m::TERRAIN_UNDO, json!({"redo": true}));
    assert_eq!(code_of(api.call(&mut app, m::TERRAIN_UNDO, json!({"redo": true}))), code::REFUSED);
    assert!((height(&mut api, &mut app) - 4.0).abs() < 0.05);
}

#[test]
fn a_mirror_says_what_it_stood_on_the_other_half() {
    let t = Temp::new("terrain-things");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app);
    let refused = api.call(&mut app, m::TERRAIN_DO, json!({"ops": [hill(3.0)], "things": true})).unwrap_err();
    assert!(refused.message.contains("only a mirror"), "{}", refused.message);
    let weapons = |app: &crate::App| app.session.scenario().unwrap().block(scenario_edit::BlockKind::Weapons).len();
    let was = weapons(&app);
    // Both weapons are on the right of this line, and go.
    let line = json!({"op": "mirror", "line": [[-1.0, -30.0], [-1.0, 30.0]]});
    let done = call(&mut api, &mut app, m::TERRAIN_DO, json!({"ops": [hill(3.0), line], "things": true, "swap_teams": false}));
    assert_eq!(done["things"]["left_out"], json!(0));
    assert_eq!((&done["things"]["water"], &done["things"]["stays"]), (&json!({"copied": 0, "taken": 0}), &json!([])));
    assert!(done["things"]["taken"].as_u64().unwrap() >= was as u64 && was > 0);
    assert_eq!(weapons(&app), 0);
    call(&mut api, &mut app, m::TERRAIN_UNDO, json!({}));
    assert_eq!(weapons(&app), was);
}

#[test]
fn a_mirror_takes_water_along_and_volumes_only_with_things() {
    let t = Temp::new("terrain-water-along");
    let (mut api, mut app) = (Api::new(), app(&t));
    app.dispatch(Action::SetAllowGrowth(true));
    setup(&mut api, &mut app);
    let pond = json!({"id": "pond", "look": "sea", "shape": {"rectangle": {"at": [12, 0], "size": [4, 4], "z": 1.2}}});
    call(&mut api, &mut app, m::LEVEL_WATER_DO, json!({"ops": [{"op": "put", "body": pond}]}));
    let line = json!({"op": "mirror", "line": [[0.0, 30.0], [0.0, -30.0]]});
    let alone = json!({"ops": [line], "volumes": true});
    assert_eq!(code_of(api.call(&mut app, m::TERRAIN_DO, alone)), code::INVALID_PARAMS);
    let ponds = |app: &crate::App| app.level_water().unwrap().bodies.iter().map(|b| b.id.clone()).collect::<Vec<_>>();
    assert_eq!(ponds(&app), ["pond"]);
    let done = call(&mut api, &mut app, m::TERRAIN_DO, json!({"ops": [line], "things": true, "volumes": true, "squads": true}));
    assert_eq!(done["things"]["water"], json!({"copied": 1, "taken": 0}));
    assert_eq!(ponds(&app), ["pond", "pond-b"]);
    call(&mut api, &mut app, m::TERRAIN_UNDO, json!({}));
    assert_eq!(ponds(&app), ["pond"]);
}

#[test]
fn the_last_step_is_changed_by_its_handles_and_stays_one_step() {
    let t = Temp::new("terrain-adjust");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app);
    let none = api.call(&mut app, m::TERRAIN_ADJUST, json!({"handle": "end", "to": [0, 0, 0]})).unwrap_err();
    assert!(none.code == code::REFUSED && none.message.contains("no handles"), "{}", none.message);
    ramped_on(&mut api, &mut app);
    let state = call(&mut api, &mut app, m::TERRAIN_STATE, json!({}));
    let ids: Vec<&str> = state["handles"].as_array().unwrap().iter().map(|h| h["handle"].as_str().unwrap()).collect();
    assert_eq!(ids, ["start", "start_height", "end", "end_height"]);
    let steps = state["ground"]["steps"].clone();
    let higher = call(&mut api, &mut app, m::TERRAIN_ADJUST, json!({"handle": "end_height", "to": [0, 0, 7]}));
    assert_eq!(higher["ground"]["steps"], steps);
    let middle = |api: &mut Api, app: &mut App| call(api, app, m::TERRAIN_AT, json!({"at": [5, 0]}))["z"].as_f64().unwrap();
    assert!((middle(&mut api, &mut app) - 4.0).abs() < 0.05);
    call(&mut api, &mut app, m::TERRAIN_ADJUST, json!({"handle": "end", "to": [0, 10, 0]}));
    assert!((middle(&mut api, &mut app) - 1.0).abs() < 0.05, "it runs the other way");
    assert_eq!(code_of(api.call(&mut app, m::TERRAIN_ADJUST, json!({"handle": "turn", "to": [0, 0, 0]}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::TERRAIN_ADJUST, json!({"handle": "nose", "to": [0, 0, 0]}))), code::INVALID_PARAMS);
    let undone = call(&mut api, &mut app, m::TERRAIN_UNDO, json!({}));
    assert_eq!((&undone["ground"]["last"], &undone["handles"]), (&json!("Layers"), &json!([])));
}

#[test]
fn a_cave_is_dug_changed_and_filled_in() {
    let t = Temp::new("terrain-cave");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app);
    let short = api.call(&mut app, m::TERRAIN_CAVE, json!({"path": [[0, -20], [0, -16]]})).unwrap_err();
    assert!(short.code == code::INVALID_PARAMS && short.message.contains("further in"), "{}", short.message);
    let dug = call(&mut api, &mut app, m::TERRAIN_CAVE, json!({"path": [[0, -20], [0, 8]], "width": 4, "end": "wall"}));
    let cave = &dug["ground"]["caves"][0];
    assert_eq!((&cave["id"], &cave["width"], &cave["in_map"]), (&json!("cave-1"), &json!(4.0), &json!(false)));
    assert_eq!((cave["openings"].as_array().unwrap().len(), &cave["roof_gone"]), (1, &Value::Null));
    assert!((cave["length"].as_f64().unwrap() - 28.0).abs() < 1.0, "{cave}");
    assert_eq!(dug["handles"], json!([]), "Cave is not in hand");
    let held = call(&mut api, &mut app, m::TERRAIN_TOOL, json!({"hand": "ground", "tool": "cave"}));
    let handles = held["handles"].as_array().unwrap();
    let of = |id: &str| handles.iter().find(|h| h["handle"] == json!(id)).map(|h| h["at"].clone());
    assert!(["start", "end", "width", "depth", "height"].iter().all(|id| of(id).is_some()) && of("room").is_none(), "{handles:?}");
    let high = of("height").unwrap();
    let to = json!([high[0], high[1], high[2].as_f64().unwrap() + 1.0]);
    let higher = call(&mut api, &mut app, m::TERRAIN_ADJUST, json!({"handle": "height", "to": to}));
    assert_eq!((&higher["ground"]["caves"][0]["height"], &higher["ground"]["steps"]), (&json!(3.0), &dug["ground"]["steps"]));

    for bad in [json!({"path": [[0, 0]]}), json!({"path": [[0, -20], [0, 8]], "end": "door"}), json!({"fill": true}), json!({"fill": true, "id": "den"})] {
        assert_eq!(code_of(api.call(&mut app, m::TERRAIN_CAVE, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    let none = call(&mut api, &mut app, m::TERRAIN_CAVE, json!({"fill": true, "id": "cave-1"}));
    assert_eq!((&none["ground"]["caves"], &none["ground"]["last"]), (&json!([]), &json!("Fill in a cave")));
}

#[test]
fn the_ground_is_made_larger_and_smaller() {
    let t = Temp::new("terrain-resize");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app);
    let out = call(&mut api, &mut app, m::TERRAIN_RESIZE, json!({"west": 1, "north": 2, "dry_run": true}));
    assert_eq!((&out["at"], &out["blocks"], &out["size"]), (&json!([-64.0, -32.0]), &json!([3, 4]), &json!([96.0, 128.0])));
    assert_eq!(out["loses"], json!({"blocks": 0, "caves": [], "openings": [], "things": 0}));
    let ground = |api: &mut Api, app: &mut App| call(api, app, m::TERRAIN_STATE, json!({}))["ground"].clone();
    assert_eq!(ground(&mut api, &mut app)["blocks"], json!([2, 2]), "it was only asked");

    call(&mut api, &mut app, m::TERRAIN_RESIZE, json!({"west": 1, "north": 2}));
    let larger = ground(&mut api, &mut app);
    assert_eq!((&larger["at"], &larger["blocks"], &larger["last"]), (&json!([-64.0, -32.0]), &json!([3, 4]), &json!("Larger ground")));
    let out = call(&mut api, &mut app, m::TERRAIN_RESIZE, json!({"west": -2}));
    assert_eq!((&out["blocks"], &out["loses"]["blocks"], &out["running"]), (&json!([1, 4]), &json!(8), &Value::Null));
    call(&mut api, &mut app, m::TERRAIN_UNDO, json!({}));
    assert_eq!(ground(&mut api, &mut app)["blocks"], json!([3, 4]));

    for bad in [json!({}), json!({"west": 0}), json!({"west": -3}), json!({"east": 0.5}), json!({"north": 200}), json!({"west": -3, "east": 9})] {
        assert_eq!(code_of(api.call(&mut app, m::TERRAIN_RESIZE, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
}

#[test]
fn another_one_is_in_the_last_ones_place() {
    let t = Temp::new("terrain-another");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app);
    assert_eq!(code_of(api.call(&mut app, m::TERRAIN_AGAIN, json!({}))), code::REFUSED, "layers have no seed");
    let ground = json!({"op": "regenerate", "area": {"circle": {"at": [0, 0], "radius": 12}}, "style": "hills", "seed": 7});
    call(&mut api, &mut app, m::TERRAIN_DO, json!({"ops": [ground]}));
    call(&mut api, &mut app, m::TERRAIN_STOP, json!({}));
    let first = height(&mut api, &mut app);
    let again = call(&mut api, &mut app, m::TERRAIN_AGAIN, json!({}));
    assert_eq!(again["running"]["name"], json!("New ground"));
    call(&mut api, &mut app, m::TERRAIN_STOP, json!({"keep": false}));
    let state = call(&mut api, &mut app, m::TERRAIN_STATE, json!({}));
    assert_eq!((&state["ground"]["steps"], height(&mut api, &mut app)), (&json!(2), first));
}

#[test]
fn weather_goes_alone_and_can_be_stopped() {
    let t = Temp::new("terrain-weather");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app);
    let ground = json!({"op": "regenerate", "area": "all", "style": "hills", "seed": 7});
    let both = api.call(&mut app, m::TERRAIN_DO, json!({"ops": [hill(1.0), ground]}));
    assert_eq!(code_of(both), code::INVALID_PARAMS);
    let running = call(&mut api, &mut app, m::TERRAIN_DO, json!({"ops": [ground]}));
    assert_eq!(running["running"]["name"], json!("New ground"));
    assert_eq!(code_of(api.call(&mut app, m::TERRAIN_DO, json!({"ops": [hill(1.0)]}))), code::REFUSED);
    assert_eq!(call(&mut api, &mut app, m::TERRAIN_STOP, json!({}))["stopped"], json!(true));
    assert_eq!(call(&mut api, &mut app, m::TERRAIN_STOP, json!({}))["stopped"], json!(false));
    assert_eq!(call(&mut api, &mut app, m::TERRAIN_STATE, json!({}))["ground"]["last"], json!("New ground"));
    let steps = call(&mut api, &mut app, m::TERRAIN_DO, json!({"ops": [{"op": "erode", "area": "all"}]}))["ground"]["steps"].clone();
    assert_eq!(call(&mut api, &mut app, m::TERRAIN_STOP, json!({"keep": false}))["stopped"], json!(true));
    let after = call(&mut api, &mut app, m::TERRAIN_STATE, json!({}));
    assert_eq!((&after["ground"]["steps"], &after["running"]), (&steps, &Value::Null), "it was given up");
}

#[test]
fn weather_is_called_what_the_call_says_also_when_it_is_done_again() {
    let t = Temp::new("terrain-weather-name");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app);
    call(&mut api, &mut app, m::TERRAIN_DO, json!({"ops": [hill(6.0)]}));
    let rain = json!({"name": "Wear", "ops": [{"op": "erode", "area": "all", "time": 3}]});
    assert_eq!(call(&mut api, &mut app, m::TERRAIN_DO, rain)["running"]["name"], json!("Wear"));
    let end = |app: &mut App| {
        for _ in 0..8 {
            app.desk_mut().terrain_tick();
        }
    };
    end(&mut app);
    let state = call(&mut api, &mut app, m::TERRAIN_STATE, json!({}));
    assert_eq!((&state["running"], &state["ground"]["last"]), (&Value::Null, &json!("Wear")));
    let again = call(&mut api, &mut app, m::TERRAIN_AGAIN, json!({}));
    assert_eq!(again["running"]["name"], json!("Wear"));
    end(&mut app);
    let after = call(&mut api, &mut app, m::TERRAIN_STATE, json!({}));
    assert_eq!((&after["ground"]["last"], &after["ground"]["steps"]), (&json!("Wear"), &state["ground"]["steps"]));
    let nameless = json!({"name": " ", "ops": [{"op": "erode", "area": "all"}]});
    assert_eq!(code_of(api.call(&mut app, m::TERRAIN_DO, nameless)), code::INVALID_PARAMS);
}

#[test]
fn a_look_lays_the_ground_of_a_country_whatever_level_is_open() {
    let t = Temp::new("terrain-look");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app);
    let offers = call(&mut api, &mut app, m::TERRAIN_STATE, json!({"offers": true}));
    let first = json!({"material": "ground/coagulation_grass", "title": "Coagulation grass", "kind": "grass", "from": "coagulation"});
    assert_eq!(offers["offers"][0], first);
    for (look, bottom, top) in [("grass_and_rock", "coagulation_grass", "coagulation_cliff"), ("snow", "sentinel_snow", "sentinel_rock")] {
        let dressed = call(&mut api, &mut app, m::TERRAIN_LOOK, json!({"look": look}));
        assert_eq!(dressed["missing"], json!([]));
        let names: Vec<&str> = dressed["layers"].as_array().unwrap().iter().map(|l| l["material"].as_str().unwrap()).collect();
        assert_eq!((names[0], names[names.len() - 1]), (&*format!("ground/{bottom}"), &*format!("ground/{top}")));
    }
    assert_eq!(code_of(api.call(&mut app, m::TERRAIN_LOOK, json!({"look": "lava"}))), code::INVALID_PARAMS);
}

#[test]
fn the_tool_is_taken_and_set_and_a_refusal_changes_nothing() {
    let t = Temp::new("terrain-tool");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app);
    let v = call(&mut api, &mut app, m::TERRAIN_TOOL, json!({"hand": "ground", "tool": "pull_up", "size": 9, "strength": 0.5}));
    assert_eq!((&v["tool"]["hand"], &v["tool"]["tool"], &v["tool"]["size"]), (&json!("ground"), &json!("pull_up"), &json!(9.0)));
    for bad in [json!({"tool": "melt"}), json!({"size": 0}), json!({"soft": 2}), json!({"layer": 9}), json!({"hand": "sky"})] {
        assert_eq!(code_of(api.call(&mut app, m::TERRAIN_TOOL, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    let v = call(&mut api, &mut app, m::TERRAIN_TOOL, json!({"hand": "paint", "layer": 1, "tool": "fill"}));
    assert_eq!((&v["tool"]["tool"], &v["tool"]["layer"], &v["tool"]["things"]), (&json!("fill"), &json!(1), &json!(false)));
    let v = call(&mut api, &mut app, m::TERRAIN_TOOL, json!({"hand": "ground"}));
    assert_eq!(v["tool"]["tool"], json!("pull_up"), "each hand keeps its own");
    assert_eq!(v["tool"]["size"], json!(9.0));
}

#[test]
fn paint_lays_the_things_it_was_given() {
    let t = Temp::new("terrain-things");
    let (mut api, mut app) = (Api::new(), app(&t));
    app.sync_tags();
    let listed = app.session.scenario().unwrap().block(BlockKind::Weapons).palette[0].id;
    let id = format!("tag:weap:{}", app.tags.tag(listed).unwrap().name);
    let v = call(&mut api, &mut app, m::TERRAIN_TOOL, json!({"hand": "paint", "things": true, "picked": [id]}));
    assert_eq!(v["tool"]["picked"], json!([id]));
    assert_eq!(app.place_tools.scatter.brush.pieces.len(), 1);
    let bad = api.call(&mut app, m::TERRAIN_TOOL, json!({"picked": ["tag:weap:objects\\nothing"]}));
    assert_eq!(code_of(bad), code::INVALID_PARAMS);
    assert_eq!(app.terrain.picked.ids, [id], "what was picked stays");
    call(&mut api, &mut app, m::TERRAIN_TOOL, json!({"hand": "paint", "picked": []}));
    assert!(app.place_tools.scatter.brush.pieces.is_empty());
}
