//! `markers.list` and `markers.render` over the invented cache (no game
//! data): what each placement block gives, a hill of corners, the
//! volumes, and the sheet of every kind.

use super::*;

/// The `kind` names of a list's rows.
fn kinds(v: &Value) -> Vec<String> {
    v["markers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["kind"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn markers_list_gives_each_placement_block_its_kind_and_team() {
    let t = Temp::new("markers-list");
    let mut app = app(&t);
    let mut api = Api::new();
    let all = call(&mut api, &mut app, m::MARKERS_LIST, json!({}));
    // Two starting locations, a flag of type 2 (a bomb spawn) and one
    // netgame item naming an item collection, all on team 1.
    assert_eq!(all["counts"], json!({"spawn": 2, "bomb_spawn": 1, "weapon_spawn": 1}));
    let spawns = call(&mut api, &mut app, m::MARKERS_LIST, json!({"kind": "spawn"}));
    let rows = spawns["markers"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for (i, r) in rows.iter().enumerate() {
        assert_eq!(r["id"], format!("starting_locations[{i}]"));
        assert_eq!(r["layer"], "spawn_points");
        assert_eq!(r["team"], 1);
        assert_eq!(r["area"], Value::Null);
        // The API counts the floor arrow and its facing tick at rest.
        assert_eq!(r["lines"], 1);
        assert_eq!(r["triangles"], 1);
        // The placed mesh's box holds the placement.
        let at: Vec<f64> = r["position"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
        for k in 0..3 {
            let min = r["bounds"]["min"][k].as_f64().unwrap();
            let max = r["bounds"]["max"][k].as_f64().unwrap();
            // The pad lies a hair over the floor the placement is on.
            assert!(min <= at[k] + 0.05 && at[k] <= max + 1e-3, "axis {k}: {min} {at:?} {max}");
        }
    }
    // The first spawn faces half a radian from +x.
    let facing = rows[0]["facing"].as_array().unwrap();
    assert!((facing[0].as_f64().unwrap() - 0.5_f64.cos()).abs() < 1e-5);
    let flag = call(&mut api, &mut app, m::MARKERS_LIST, json!({"layer": "flags"}));
    assert_eq!(kinds(&flag), ["bomb_spawn"]);
    assert_eq!(flag["markers"][0]["id"], "netgame_flags[0]");
    assert_eq!(flag["markers"][0]["team"], 1);
    // One solid pennant for the bomb spawn.
    assert_eq!(flag["markers"][0]["lines"], 0);
    assert_eq!(flag["markers"][0]["triangles"], 1);
    let items = call(&mut api, &mut app, m::MARKERS_LIST, json!({"layer": "netgame_items"}));
    assert_eq!(kinds(&items), ["weapon_spawn"]);
    assert_eq!(items["markers"][0]["team"], Value::Null);
    // A single wire ring under the item.
    assert_eq!(items["markers"][0]["lines"], 16);
    assert_eq!(items["markers"][0]["triangles"], 0);
    assert_eq!(
        kinds(&call(&mut api, &mut app, m::MARKERS_LIST, json!({"kind": "hill"}))),
        Vec::<String>::new()
    );
    for bad in [json!({"kind": "nope"}), json!({"layer": "structure"})] {
        assert_eq!(code_of(api.call(&mut app, m::MARKERS_LIST, bad)), code::INVALID_PARAMS);
    }
}

#[test]
fn markers_list_has_a_box_a_layer_each_volume_kind() {
    let t = Temp::new("markers-volumes");
    let mut app = app(&t);
    let mut api = Api::new();
    open_map(&mut api, &mut app, &t, "volumes.map", fixture::fixture_with_volumes());
    let mut rows = |layer: &str| {
        call(&mut api, &mut app, m::MARKERS_LIST, json!({"layer": layer}))["markers"]
            .as_array()
            .unwrap()
            .clone()
    };
    // Volume 0 is a trigger and a BSP switch; volume 1 a trigger and a
    // kill trigger.
    assert_eq!(rows("trigger_volumes").len(), 2);
    assert_eq!(rows("kill_volumes").len(), 1);
    assert_eq!(rows("bsp_switches").len(), 1);
    let kill = rows("kill_volumes")[0].clone();
    assert_eq!((kill["id"].clone(), kill["kind"].clone()), (json!("volume[1]"), json!("kill_volume")));
    // Only the four floor edges of the rotated volume draw at rest.
    assert_eq!(kill["lines"], 4);
    assert_eq!(kill["triangles"], 0);
    let (lo, hi) = (&kill["bounds"]["min"], &kill["bounds"]["max"]);
    assert!((hi[1].as_f64().unwrap() - lo[1].as_f64().unwrap() - 6.0).abs() < 1e-3);
    assert!((hi[0].as_f64().unwrap() - lo[0].as_f64().unwrap() - 2.0).abs() < 1e-3);
    assert_eq!(lo[2], hi[2]);
}

#[test]
fn a_hills_corners_list_as_one_hill() {
    let t = Temp::new("markers-hill");
    let mut app = app(&t);
    let mut api = Api::new();
    open_map(&mut api, &mut app, &t, "hill.map", fixture::fixture_at_end());
    app.session.set_allow_growth(true);
    for (field, value) in [("type", 11), ("identifier", 1)] {
        call(&mut api, &mut app, m::SCENARIO_SET, json!({
            "block": "netgame_flags", "index": 0, "field": field, "value": value
        }));
    }
    for at in [[10, 0, 1], [10, 6, 1]] {
        call(&mut api, &mut app, m::SCENARIO_ADD, json!({
            "block": "netgame_flags", "like": 0, "position": at
        }));
    }
    let hills = call(&mut api, &mut app, m::MARKERS_LIST, json!({"kind": "hill"}));
    let rows = hills["markers"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{hills}");
    let hill = &rows[0];
    assert_eq!(hill["members"], json!(["netgame_flags[0]", "netgame_flags[1]", "netgame_flags[2]"]));
    assert_eq!(hill["area_from"], "corners");
    // Three corners contribute three edges of one footprint.
    assert_eq!(hill["area"]["path"]["points"].as_array().unwrap().len(), 3);
    assert_eq!(hill["lines"], 3);
    assert_eq!(hill["triangles"], 0);
    assert_eq!(hill["number"], 1);
}

/// Makes the map's flag 0 a hill flag of hill 1 and, with `corners`, two
/// more beside it.
fn make_hill(api: &mut Api, app: &mut App, corners: bool) {
    for (field, value) in [("type", 11), ("identifier", 1)] {
        call(api, app, m::SCENARIO_SET, json!({
            "block": "netgame_flags", "index": 0, "field": field, "value": value
        }));
    }
    if corners {
        for at in [[10, 0, 1], [10, 6, 1]] {
            call(api, app, m::SCENARIO_ADD, json!({
                "block": "netgame_flags", "like": 0, "position": at
            }));
        }
    }
}

/// A paired game is sent a hill's strip to draw in its own map's shader;
/// the picture's fallback has no strip, and the simple style sends the
/// outline alone.
#[test]
fn a_paired_game_is_sent_a_hills_strip_and_a_simple_one_is_not() {
    use scenario_edit::marker_view::game_markers::{Style, hill_strip::HEIGHT};
    let t = Temp::new("markers-hill-strip");
    let mut app = app(&t);
    let mut api = Api::new();
    open_map(&mut api, &mut app, &t, "strip.map", fixture::fixture_at_end());
    app.session.set_allow_growth(true);
    make_hill(&mut api, &mut app, true);
    app.layers.set_mark(scenario_edit::layers::LayerId::Flags, true);
    let camera = *app.session.camera();
    let mut marks = crate::viewport::picture_marks::PictureMarks::default();
    marks.refresh(&app.desk(), &camera, [640, 480]);
    let sent = marks.placed().expect("the hill is packed").clone();
    assert!(sent.geometry.check().is_ok());
    let [strip] = &sent.geometry.strips[..] else { panic!("one hill, one strip: {:?}", sent.geometry.strips) };
    assert_eq!(strip.vertices.len(), 2 * (3 + 1), "three corners and the first again, floor and top");
    assert_eq!((strip.color, strip.alpha), ([0.5; 3], 1.0), "the game's grey, at its full strength");
    let (floor, top) = (strip.vertices[0], strip.vertices[1]);
    assert!((top[2] - floor[2] - HEIGHT).abs() < 1e-4);
    assert_eq!((floor[4], top[4]), (1.0, 0.0));
    assert!(marks.projected().batches.hill.is_empty(), "the picture's own drawing binds no shader");

    app.layers.area_style = Style::Simple;
    marks.refresh(&app.desk(), &camera, [640, 480]);
    let simple = marks.placed().unwrap();
    assert_ne!(simple.rev, sent.rev);
    assert!(simple.geometry.strips.is_empty() && !simple.geometry.wires.is_empty());
}

#[test]
fn markers_area_set_stores_clears_and_refuses_by_name() {
    let t = Temp::new("markers-area-set");
    let mut app = app(&t);
    let mut api = Api::new();
    open_map(&mut api, &mut app, &t, "area.map", fixture::fixture_at_end());
    make_hill(&mut api, &mut app, false);
    let set = |api: &mut Api, app: &mut App, p: Value| api.call(app, m::MARKERS_AREA_SET, p);
    let r = set(&mut api, &mut app, json!({"id": "netgame_flags[0]", "area": {"radius": 4}})).unwrap();
    assert_eq!(
        r["area"],
        json!({"radius": {"radius": "40800000", "below": "3f000000", "above": "3fc00000"}})
    );
    // The list reports it as stored, not derived, and draws it.
    let hills = call(&mut api, &mut app, m::MARKERS_LIST, json!({"kind": "hill"}));
    let hill = &hills["markers"][0];
    assert_eq!(hill["area"], r["area"]);
    assert_eq!(hill["area_from"], Value::Null);
    // A path is stored too, and one undo step brings the radius back.
    let path = json!({"path": [[-2, -2], [2, -2], [0, 2]], "below": 1, "above": 3});
    let r = set(&mut api, &mut app, json!({"id": "netgame_flags[0]", "area": path})).unwrap();
    assert_eq!(r["area"]["path"]["points"].as_array().unwrap().len(), 3);
    assert!(app.session.undo());
    assert_eq!(app.session.flag_area(0).unwrap().above, 1.5);
    // Clearing gives the derived default back.
    let r = set(&mut api, &mut app, json!({"id": "netgame_flags[0]", "area": null})).unwrap();
    assert_eq!(r["area"], Value::Null);
    let hills = call(&mut api, &mut app, m::MARKERS_LIST, json!({"kind": "hill"}));
    assert_eq!(hills["markers"][0]["area_from"], "default");
    // Refusals: the sentence of `Area::validate`, a bad id, no area.
    let e = set(&mut api, &mut app, json!({"id": "netgame_flags[0]", "area": {"radius": 100}})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert!(e.message.contains("radius"), "{}", e.message);
    for id in ["netgame_flags[9]", "starting_locations[0]", "hill"] {
        let e = set(&mut api, &mut app, json!({"id": id, "area": null})).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{id}");
    }
    let e = set(&mut api, &mut app, json!({"id": "netgame_flags[0]"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}

#[test]
fn markers_area_set_stores_a_box_and_a_sphere_and_lists_them() {
    let t = Temp::new("markers-area-box");
    let mut app = app(&t);
    let mut api = Api::new();
    open_map(&mut api, &mut app, &t, "box.map", fixture::fixture_at_end());
    make_hill(&mut api, &mut app, false);
    let set = |api: &mut Api, app: &mut App, p: Value| api.call(app, m::MARKERS_AREA_SET, p);
    let r = set(&mut api, &mut app, json!({"id": "netgame_flags[0]", "area": {"box": {"half": [2, 1]}, "below": 1}})).unwrap();
    assert_eq!(
        r["area"],
        json!({"box": {"half": ["40000000", "3f800000"], "below": "3f800000", "above": "3fc00000"}})
    );
    let hills = call(&mut api, &mut app, m::MARKERS_LIST, json!({"kind": "hill"}));
    assert_eq!(hills["markers"][0]["area"], r["area"]);
    assert_eq!(hills["markers"][0]["icon"], "crown");
    assert_eq!(hills["markers"][0]["use"], Value::Null);
    // A sphere has no heights: they are stored as zero.
    let r = set(&mut api, &mut app, json!({"id": "netgame_flags[0]", "area": {"sphere": 3}})).unwrap();
    assert_eq!(r["area"], json!({"sphere": {"radius": "40400000"}}));
    // One undo step brings the box back, and the sentences are named.
    assert!(app.session.undo());
    assert!(matches!(
        app.session.flag_area(0).unwrap().shape,
        scenario_edit::marker_view::game_markers::Shape::Box { .. }
    ));
    for bad in [
        json!({"box": {"half": [0.1, 2]}}),
        json!({"box": {"half": [2]}}),
        json!({"sphere": 100}),
        json!({"sphere": 2, "above": 1}),
        json!({"box": {"half": [2, 2]}, "radius": 2}),
    ] {
        let e = set(&mut api, &mut app, json!({"id": "netgame_flags[0]", "area": bad})).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{bad}");
    }
}

/// The scenario's spawn zones are rows of their own, and an area's row says
/// what its boundary is drawn with: here a stand-in, on a map with no hill
/// shader.
#[test]
fn markers_list_gives_the_spawn_zones_and_each_areas_material() {
    let t = Temp::new("markers-zones");
    let mut app = app(&t);
    let mut api = Api::new();
    open_map(&mut api, &mut app, &t, "zones.map", fixture::fixture_with_spawn_zones());
    let all = call(&mut api, &mut app, m::MARKERS_LIST, json!({}));
    assert_eq!(all["counts"]["respawn_zone"], 2);
    assert_eq!(all["counts"]["initial_spawn_zone"], 1);
    let zones = call(&mut api, &mut app, m::MARKERS_LIST, json!({"kind": "respawn_zone"}));
    let zone = &zones["markers"][0];
    assert_eq!((&zone["id"], &zone["team"]), (&json!("respawn_zones[0]"), &json!(1)));
    assert_eq!((&zone["layer"], &zone["area_from"]), (&json!("spawn_points"), &json!("scenario")));
    let material = &zone["material"];
    assert_eq!((&material["shader"], &material["source"]), (&Value::Null, &json!("nearest")));
    let note = material["note"].as_str().unwrap();
    assert!(note.contains("never shows a spawn zone") && note.contains("no hill shader"), "{note}");
    let spawns = call(&mut api, &mut app, m::MARKERS_LIST, json!({"kind": "spawn"}));
    assert_eq!(spawns["markers"][0]["material"], Value::Null);
}

/// `markers.list` names each marker's icon and a spawn's use.
#[test]
fn markers_list_names_the_icon_and_a_spawns_use() {
    let t = Temp::new("markers-icon");
    let mut app = app(&t);
    let mut api = Api::new();
    let all = call(&mut api, &mut app, m::MARKERS_LIST, json!({}));
    for r in all["markers"].as_array().unwrap() {
        let kind = scenario_edit::marker_view::game_markers::Kind::samples()
            .into_iter()
            .find(|k| k.name() == r["kind"].as_str().unwrap())
            .unwrap();
        assert_eq!(r["icon"], json!(kind.icon().map(|i| i.name())), "{r}");
        match r["kind"].as_str().unwrap() {
            "spawn" => assert_eq!(r["use"], "respawn"),
            _ => assert_eq!(r["use"], Value::Null),
        }
    }
}

#[test]
fn a_hills_corner_takes_no_area_and_converting_gives_one_flag_with_the_hull() {
    let t = Temp::new("markers-area-convert");
    let mut app = app(&t);
    let mut api = Api::new();
    open_map(&mut api, &mut app, &t, "convert.map", fixture::fixture_at_end());
    app.session.set_allow_growth(true);
    make_hill(&mut api, &mut app, true);
    let e = api
        .call(&mut app, m::MARKERS_AREA_SET, json!({"id": "netgame_flags[1]", "area": {"radius": 4}}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert_eq!(e.message, "a hill with corners takes no area");
    let r = call(&mut api, &mut app, m::MARKERS_AREA_CONVERT, json!({"id": "netgame_flags[2]"}));
    assert_eq!(r["id"], "netgame_flags[0]");
    assert!(r["area"]["path"]["points"].as_array().unwrap().len() >= 3, "{r}");
    let flags = call(&mut api, &mut app, m::SCENARIO_LIST, json!({"block": "netgame_flags"}));
    assert_eq!(flags.as_array().unwrap().len(), 1);
    let hills = call(&mut api, &mut app, m::MARKERS_LIST, json!({"kind": "hill"}));
    let rows = hills["markers"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["members"], json!(["netgame_flags[0]"]));
    assert_eq!(rows[0]["area_from"], Value::Null);
    // Nothing is left to convert; one undo step brings the corners back.
    let e = api
        .call(&mut app, m::MARKERS_AREA_CONVERT, json!({"id": "netgame_flags[0]"}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(app.session.undo());
    let hills = call(&mut api, &mut app, m::MARKERS_LIST, json!({"kind": "hill"}));
    assert_eq!(hills["markers"][0]["area_from"], "corners");
}

/// `check.run`'s markers area names an overlapping pair of territories,
/// and not two that stand apart.
#[test]
fn the_markers_check_names_an_overlapping_pair() {
    let t = Temp::new("markers-check");
    let mut app = app(&t);
    let mut api = Api::new();
    open_map(&mut api, &mut app, &t, "check.map", fixture::fixture_at_end());
    app.session.set_allow_growth(true);
    call(&mut api, &mut app, m::SCENARIO_SET, json!({
        "block": "netgame_flags", "index": 0, "field": "type", "value": 10
    }));
    let at = call(&mut api, &mut app, m::SCENARIO_GET, json!({"block": "netgame_flags", "index": 0}));
    let p = at["fields"]["position"].as_array().unwrap().clone();
    let near = json!([p[0].as_f64().unwrap() + 1.5, p[1], p[2]]);
    call(&mut api, &mut app, m::SCENARIO_ADD, json!({
        "block": "netgame_flags", "like": 0, "position": near
    }));
    let overlap = |app: &mut App, api: &mut Api| -> Vec<Value> {
        let r = call(api, app, m::CHECK_RUN, json!({"what": "markers"}));
        assert_eq!(r["skipped"], json!([]), "{r}");
        r["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["code"] == "markers.area.overlap")
            .cloned()
            .collect()
    };
    let found = overlap(&mut app, &mut api);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["area"], "markers");
    assert_eq!(found[0]["target"], "netgame_flags[0] and netgame_flags[1]");
    // A radius that no longer reaches the neighbour ends the finding.
    call(&mut api, &mut app, m::MARKERS_AREA_SET, json!({"id": "netgame_flags[0]", "area": {"radius": 0.5}}));
    call(&mut api, &mut app, m::MARKERS_AREA_SET, json!({"id": "netgame_flags[1]", "area": {"radius": 0.5}}));
    assert!(overlap(&mut app, &mut api).is_empty());
}

/// `markers.render` refuses what it cannot draw before it asks for a GPU.
#[test]
fn markers_render_refuses_by_name() {
    let t = Temp::new("markers-refusals");
    let mut app = app(&t);
    let mut api = Api::new();
    let out = t.path("x.png").display().to_string();
    for (params, why) in [
        (json!({"kind": "nope", "out": out}), "kind"),
        (json!({"team": 8, "out": out}), "team"),
        (json!({"view": "side", "out": out}), "view"),
        (json!({"kind": "spawn", "area": {"radius": 3}, "out": out}), "area"),
        (json!({"kind": "hill", "area": {"radius": 100}, "out": out}), "area"),
        (json!({"kind": "hill", "area": {"path": [[0, 0], [1, 1], [2, 2]]}, "out": out}), "area"),
        (json!({"kind": "hill", "area": {}, "out": out}), "area"),
        (json!({"size": [0, 5], "out": out}), "size"),
        (json!({"form": "both", "out": out}), "form"),
        (json!({"areas": "plain", "out": out}), "areas"),
        (json!({"areas": "in_game", "form": "edit", "out": out}), "areas"),
        (json!({"areas": "in_game", "kind": "spawn", "out": out}), "areas"),
        (json!({"areas": "in_game", "state": "lit", "out": out}), "state"),
        (json!({"state": "rest", "out": out}), "state"),
        (json!({"kind": "spawn", "use": "reserve", "out": out}), "use"),
        (json!({"kind": "hill", "use": "start", "out": out}), "use"),
        (json!({"kind": "hill", "area": {"box": {"half": [1]}}, "out": out}), "area"),
        (json!({"kind": "hill", "area": {"box": {"half": [0.1, 2]}}, "out": out}), "area"),
        (json!({"kind": "hill", "area": {"sphere": 100}, "out": out}), "area"),
        (json!({"kind": "hill", "area": {"sphere": 2, "below": 1}, "out": out}), "area"),
        (json!({"kind": "hill", "area": {"sphere": 2, "radius": 2}, "out": out}), "area"),
    ] {
        let e = api.call(&mut app, m::MARKERS_RENDER, params.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{params}");
        assert!(e.message.starts_with(why), "{params}: {}", e.message);
    }
    // The area's sentence is `Area::validate`'s.
    let e = api
        .call(&mut app, m::MARKERS_RENDER, json!({"kind": "hill", "area": {"radius": 100}, "out": out}))
        .unwrap_err();
    assert!(e.message.contains("radius"), "{}", e.message);
    let inside = Path::new(env!("CARGO_MANIFEST_DIR")).join("never-markers.png");
    assert_eq!(
        code_of(api.call(&mut app, m::MARKERS_RENDER, json!({"out": inside}))),
        code::REFUSED
    );
    assert!(!inside.exists());
}

/// The contact sheet draws every kind of `Kind::samples`, and a changed
/// area changes the picture. Needs a GPU.
#[test]
fn markers_render_writes_the_sheet_with_every_kind() {
    let t = Temp::new("markers-sheet");
    let mut app = app(&t);
    let mut api = Api::new();
    let sheet = t.path("sheet.png");
    let v = match api.call(&mut app, m::MARKERS_RENDER, json!({"out": sheet, "size": [640, 360]})) {
        Err(e) if e.code == code::NO_GPU => return,
        Err(e) => panic!("markers.render: {e}"),
        Ok(v) => v,
    };
    assert_eq!((v["width"].clone(), v["height"].clone()), (json!(640), json!(360)));
    assert!(v["covered"].as_u64().unwrap() > 1000, "{v}");
    let drawn: std::collections::BTreeSet<&str> =
        v["kinds"].as_array().unwrap().iter().map(|k| k["kind"].as_str().unwrap()).collect();
    for kind in scenario_edit::marker_view::game_markers::Kind::samples() {
        assert!(drawn.contains(kind.name()), "{} is not on the sheet", kind.name());
    }
    // A kind with a team colour is drawn in red, blue and neutral: a
    // respawn point's three, then a start's.
    let spawns: Vec<_> = v["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|k| k["kind"] == "spawn" && k["form"] == "edit")
        .collect();
    let teams = [json!(0), json!(1), Value::Null];
    assert_eq!(spawns.iter().map(|k| k["team"].clone()).collect::<Vec<_>>(), [teams.clone(), teams].concat());
    use scenario_edit::marker_view::game_markers::{Kind, SpawnUse};
    for (k, using) in spawns.iter().zip([SpawnUse::Respawn; 3].into_iter().chain([SpawnUse::Start; 3])) {
        assert_eq!(k["lines"].as_u64().unwrap(), Kind::Spawn(using).mesh([1.0; 3]).lines.len() as u64);
    }
    assert!(sheet.exists());
    assert_eq!(v["forms"], json!(["edit", "play"]));
    // Every kind is on the sheet in both forms, the play form's rows below
    // the edit form's, and a kind with no play form is an empty cell.
    let rows_of = |form: &str| -> Vec<&Value> {
        v["kinds"].as_array().unwrap().iter().filter(|k| k["form"] == form).collect()
    };
    let (edit, play) = (rows_of("edit"), rows_of("play"));
    assert_eq!(edit.len(), play.len());
    let last_edit = edit.iter().map(|k| k["cell"][1].as_u64().unwrap()).max().unwrap();
    assert!(play.iter().all(|k| k["cell"][1].as_u64().unwrap() > last_edit));
    let volume = |name: &str| name.ends_with("volume") || name == "bsp_switch";
    for k in play.iter().filter(|k| !volume(k["kind"].as_str().unwrap())) {
        let empty = k["lines"] == 0 && k["triangles"] == 0;
        let none = matches!(k["kind"].as_str().unwrap(), "spawn" | "weapon_spawn" | "vehicle_spawn"
            | "equipment_spawn" | "ff_drop" | "ff_base" | "ff_cover" | "siege_line" | "respawn_zone" | "initial_spawn_zone");
        assert_eq!(empty, none, "{}", k["kind"]);
    }
    // A play render of a flag return is its capture plate, and the same
    // mesh of lines and triangles as the plate alone has.
    let ret: Vec<_> = play.iter().filter(|k| k["kind"] == "flag_return").collect();
    assert!(!ret.is_empty() && ret.iter().all(|k| k["lines"].as_u64().unwrap() > 0));
    // Each row names its icon, a volume's null.
    for k in v["kinds"].as_array().unwrap() {
        assert_eq!(k["icon"].is_null(), volume(k["kind"].as_str().unwrap()), "{k}");
    }

    // `form` draws that form alone, and `use` keeps one use of a spawn.
    let one = |api: &mut Api, app: &mut App, name: &str, p: Value| {
        let mut params = json!({"out": t.path(name), "size": [160, 96]});
        params.as_object_mut().unwrap().extend(p.as_object().unwrap().clone());
        call(api, app, m::MARKERS_RENDER, params)
    };
    let alone = one(&mut api, &mut app, "play.png", json!({"kind": "spawn", "form": "play", "use": "start"}));
    assert_eq!(alone["forms"], json!(["play"]));
    let cells = alone["kinds"].as_array().unwrap();
    assert_eq!(cells.len(), 3, "{alone}");
    assert!(cells.iter().all(|k| k["form"] == "play" && k["lines"] == 0 && k["triangles"] == 0));
    assert!(cells.iter().all(|k| k["bounds"].is_null()));
    let ret = one(&mut api, &mut app, "ret.png", json!({"kind": "flag_return", "form": "play", "team": 0}));
    let plate = scenario_edit::marker_view::game_markers::Kind::FlagReturn(
        scenario_edit::marker_view::game_markers::Area::plate(),
    )
    .mesh_in(scenario_edit::marker_view::game_markers::Form::Play, [1.0; 3]);
    assert_eq!(ret["kinds"][0]["lines"].as_u64().unwrap(), plate.lines.len() as u64);
    assert_eq!(ret["kinds"][0]["triangles"].as_u64().unwrap(), plate.tris.len() as u64);
    // A box and a sphere change the picture as a radius does.
    let box_a = one(&mut api, &mut app, "box.png", json!({"kind": "hill", "team": 1, "form": "play", "area": {"box": {"half": [2, 1]}}}));
    let sphere = one(&mut api, &mut app, "sphere.png", json!({"kind": "hill", "team": 1, "form": "play", "area": {"sphere": 2}}));
    assert_ne!(png_pixels(&t.path("box.png")), png_pixels(&t.path("sphere.png")));
    assert!(box_a["kinds"][0]["lines"].as_u64().unwrap() > 0);
    assert!(sphere["kinds"][0]["lines"].as_u64().unwrap() > 0);

    // One kind, one team: the picture is the hill's, and a wider radius
    // is another picture.
    let render = |api: &mut Api, app: &mut App, name: &str, area: Value| {
        let out = t.path(name);
        let mut params = json!({"kind": "hill", "team": 1, "out": out, "size": [96, 96], "view": "top"});
        if !area.is_null() {
            params["area"] = area;
        }
        call(api, app, m::MARKERS_RENDER, params);
        png_pixels(&out)
    };
    let one = render(&mut api, &mut app, "one.png", Value::Null);
    let wide = render(&mut api, &mut app, "wide.png", json!({"radius": 2.5}));
    assert!(one != wide, "the area did not change the picture");
}

/// `areas` draws every kind that covers ground as the level view does, a
/// block of rows a state, and says why the invented map lends no shader.
/// Needs a GPU.
#[test]
fn markers_render_draws_areas_as_the_level_view_does() {
    use scenario_edit::marker_view::game_markers::Kind;
    let t = Temp::new("markers-areas-sheet");
    let mut app = app(&t);
    let mut api = Api::new();
    let mut render = |name: &str, p: Value| {
        let mut params = json!({"out": t.path(name), "size": [640, 480]});
        params.as_object_mut().unwrap().extend(p.as_object().unwrap().clone());
        match api.call(&mut app, m::MARKERS_RENDER, params) {
            Err(e) if e.code == code::NO_GPU => None,
            Err(e) => panic!("markers.render: {e}"),
            Ok(v) => Some(v),
        }
    };
    let Some(sheet) = render("areas.png", json!({"areas": "in_game"})) else { return };
    assert_eq!((&sheet["areas"], &sheet["forms"]), (&json!("in_game"), &json!([])));
    assert_eq!(sheet["states"], json!(["rest", "hover", "selected"]));
    assert_eq!(sheet["material"]["shader"], Value::Null);
    assert!(sheet["material"]["why"].as_str().is_some_and(|why| !why.is_empty()), "{}", sheet["material"]);
    let cells = sheet["kinds"].as_array().unwrap();
    for kind in Kind::samples().iter().filter(|k| k.boundary().is_some()) {
        for state in ["rest", "hover", "selected"] {
            let drawn: Vec<_> = cells.iter().filter(|c| c["kind"] == kind.name() && c["state"] == state).collect();
            assert!(!drawn.is_empty(), "{} {state}", kind.name());
            assert!(drawn.iter().all(|c| c["pixels"].as_u64().unwrap() > 0), "{} {state}: {drawn:?}", kind.name());
            assert!(drawn.iter().all(|c| c["form"].is_null() && c["triangles"].as_u64().unwrap() > 0));
        }
    }
    assert!(cells.iter().all(|c| c["kind"] != "spawn"), "a spawn covers no ground");
    // Nobody owns a hill until it is held: one a state, neutral.
    let hills: Vec<_> = cells.iter().filter(|c| c["kind"] == "hill").collect();
    assert_eq!(hills.len(), 3);
    assert!(hills.iter().all(|c| c["team"].is_null()));

    let game = render("game.png", json!({"areas": "in_game", "kind": "hill", "state": "rest"})).unwrap();
    let simple = render("simple.png", json!({"areas": "simple", "kind": "hill", "state": "rest"})).unwrap();
    assert_eq!((&game["states"], &simple["material"]), (&json!(["rest"]), &Value::Null));
    assert_eq!(simple["kinds"][0]["triangles"], 0, "the simple hill at rest is its outline");
    assert_ne!(png_pixels(&t.path("game.png")), png_pixels(&t.path("simple.png")));
}

/// GO2 (docs/apps/studio/view-gameplay-objects.md, "Slices"): the edit and
/// play form sheets of every team and neutral, on a bright and a dark
/// floor. Every drawn cell changes its picture on both, a team kind is
/// on the sheet once a team and once neutral, and the edit form's spawns
/// carry their team's pips. Needs a GPU; the sheets stay in the temp dir
/// for a look.
#[test]
fn form_sheets_of_every_team_read_on_bright_and_dark() {
    use scenario_edit::marker_view::game_markers::{Kind, Marker, SpawnUse, Tint};
    let t = Temp::new("markers-go2-sheets");
    let mut app = app(&t);
    let mut api = Api::new();
    // Refusals before any GPU.
    let out = t.path("x.png").display().to_string();
    for (params, why) in [
        (json!({"teams": "some", "out": out}), "teams"),
        (json!({"teams": "all", "team": 1, "out": out}), "teams"),
        (json!({"background": "grey", "out": out}), "background"),
    ] {
        let e = api.call(&mut app, m::MARKERS_RENDER, params.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{params}");
        assert!(e.message.starts_with(why), "{params}: {}", e.message);
    }
    let mut pictures = Vec::new();
    for background in ["dark", "bright"] {
        for form in ["edit", "play"] {
            let path = t.path(&format!("sheet_{form}_{background}.png"));
            let params = json!({
                "teams": "all", "form": form, "background": background,
                "size": [1920, 1080], "out": path,
            });
            let v = match api.call(&mut app, m::MARKERS_RENDER, params) {
                Err(e) if e.code == code::NO_GPU => return,
                Err(e) => panic!("markers.render: {e}"),
                Ok(v) => v,
            };
            assert_eq!(v["background"], background);
            let kinds = v["kinds"].as_array().unwrap();
            for kind in Kind::samples() {
                let cells: Vec<&Value> = kinds.iter().filter(|k| k["kind"] == kind.name()).collect();
                if matches!(kind.tint(), Tint::Fixed(_)) {
                    continue;
                }
                // Every team and neutral, for each sample of the kind.
                for team in (0..8).map(Value::from).chain([Value::Null]) {
                    assert!(cells.iter().any(|k| k["team"] == team), "{}: {team}", kind.name());
                }
            }
            for k in kinds {
                let drawn = k["lines"].as_u64().unwrap() + k["triangles"].as_u64().unwrap() > 0;
                let pixels = k["pixels"].as_u64().unwrap();
                assert_eq!(drawn, pixels > 0, "{background} {form}: {k}");
                if drawn {
                    assert!(pixels >= 4, "{background} {form}: hard to see: {k}");
                }
            }
            if form == "edit" {
                // A team's respawn carries team + 1 pips: two faces each.
                for k in kinds.iter().filter(|k| k["kind"] == "spawn") {
                    let team = k["team"].as_u64().map(|t| t as u8);
                    let base = Kind::Spawn(SpawnUse::Respawn).mesh([1.0; 3]).tris.len()
                        + Marker::new(Kind::Spawn(SpawnUse::Respawn), team).pips([1.0; 3]).tris.len();
                    let start = Kind::Spawn(SpawnUse::Start).mesh([1.0; 3]).tris.len()
                        + Marker::new(Kind::Spawn(SpawnUse::Start), team).pips([1.0; 3]).tris.len();
                    let got = k["triangles"].as_u64().unwrap() as usize;
                    assert!(got == base || got == start, "{k}");
                }
            }
            pictures.push(png_pixels(&path));
        }
    }
    // The bright floor is another picture.
    assert_ne!(pictures[0], pictures[2]);
    assert_ne!(pictures[1], pictures[3]);
}

/// A spawn changes the snapshot where its mesh projects, and nowhere else.
#[test]
fn a_spawn_changes_the_snapshot_where_its_mesh_projects() {
    let t = Temp::new("markers-snapshot");
    let mut app = app(&t);
    let mut api = Api::new();
    let size = [256u32, 192];
    let params = json!({
        "out": t.path("view.png"), "size": size,
        "camera": {"target": [-0.5, -1.5, -2.5], "distance": 6, "yaw": -45, "pitch": 55}
    });
    call(&mut api, &mut app, m::VIEW_LAYERS, json!({"preset": "gameplay"}));
    match api.call(&mut app, m::VIEW_SNAPSHOT, params.clone()) {
        Err(e) if e.code == code::NO_GPU => return,
        Err(e) => panic!("view.snapshot: {e}"),
        Ok(_) => {}
    }
    let shown = png_pixels(&t.path("view.png"));
    call(&mut api, &mut app, m::VIEW_LAYERS, json!({"set": {"spawn_points": false}}));
    call(&mut api, &mut app, m::VIEW_SNAPSHOT, params);
    let hidden = png_pixels(&t.path("view.png"));
    // Project each compact arrow separately so a missing spawn or an extra post fails.
    let camera = scenario_edit::geometry::Camera {
        target: [-0.5, -1.5, -2.5],
        distance: 6.0,
        yaw: (-45f32).to_radians(),
        pitch: 55f32.to_radians(),
        ..Default::default()
    };
    let list = call(&mut api, &mut app, m::MARKERS_LIST, json!({"kind": "spawn"}));
    let mut boxes = Vec::new();
    for r in list["markers"].as_array().unwrap() {
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        let (min, max) = (&r["bounds"]["min"], &r["bounds"]["max"]);
        for corner in 0..8 {
            let p = std::array::from_fn(|k| {
                let side = if corner >> k & 1 == 0 { min } else { max };
                side[k].as_f64().unwrap() as f32
            });
            let [u, v] = camera.project(p, size[0] as f32 / size[1] as f32).expect("in front");
            for (k, s) in [u * size[0] as f32, v * size[1] as f32].into_iter().enumerate() {
                lo[k] = lo[k].min(s);
                hi[k] = hi[k].max(s);
            }
        }
        boxes.push((lo, hi));
    }
    assert_eq!(boxes.len(), 2);
    let mut changed = [0; 2];
    for y in 0..size[1] as usize {
        for x in 0..size[0] as usize {
            let at = (y * size[0] as usize + x) * 4;
            if shown[at..at + 3] != hidden[at..at + 3] {
                let (fx, fy) = (x as f32, y as f32);
                let spawn = boxes.iter().position(|(lo, hi)| {
                    fx >= lo[0] - 2.0 && fx <= hi[0] + 2.0 && fy >= lo[1] - 2.0 && fy <= hi[1] + 2.0
                }).unwrap_or_else(|| panic!("pixel {x},{y} outside both spawn glyphs {boxes:?}"));
                changed[spawn] += 1;
            }
        }
    }
    assert!(changed.iter().all(|&n| n >= 4), "visible pixels per arrow: {changed:?}");
}

/// The same two placements drive the GPU picture, picks and evaluated tier
/// totals. A hidden layer has no draws; Solo restores just its two arrows.
#[test]
fn filtered_snapshots_picks_and_tier_counts_agree() {
    use scenario_edit::geometry::Ray;

    let t = Temp::new("go3-filtered-snapshot");
    let mut app = app(&t);
    let mut api = Api::new();
    let out = t.path("filtered.png");
    let size = [256, 192];
    let params = |distance: u32| json!({
        "out": out, "size": size,
        "camera": {"target": [-0.5, -1.5, -2.5], "distance": distance, "yaw": -45, "pitch": 55}
    });
    let overlay = |api: &mut Api, app: &mut App| {
        call(api, app, m::VIEW_STATS, json!({}))["gameplay_overlay"].clone()
    };
    let ray = Ray { origin: [0.0, -1.0, 4.0], dir: [0.0, 0.0, -1.0] };
    let pick = |app: &App| app.session.pick_visible(&ray, &app.layers);
    let spawn = Some((BlockKind::StartingLocations, 0));
    // Keep only the two spawn arrows from the fixture, preserving the world.
    call(&mut api, &mut app, m::VIEW_LAYERS, json!({"preset": "gameplay",
        "set": {"netgame_items": false, "flags": false, "weapons": false, "scenery": false}
    }));
    assert!(overlay(&mut api, &mut app).is_null());
    assert_eq!(pick(&app), spawn);
    match api.call(&mut app, m::VIEW_SNAPSHOT, params(6)) {
        Err(e) if e.code == code::NO_GPU => return,
        Err(e) => panic!("view.snapshot: {e}"),
        Ok(_) => {}
    }
    let near_picture = png_pixels(&out);
    let near = overlay(&mut api, &mut app);
    assert_eq!(near["size"], json!(size));
    assert_eq!(near["tiers"], json!({"near": 2, "middle": 0, "far": 0}));
    assert_eq!(near["visible"], 2);
    assert_eq!(near["classes"], 2);
    assert_eq!(near["draws"], 2);

    call(&mut api, &mut app, m::VIEW_LAYERS, json!({"set": {"spawn_points": false}}));
    assert_eq!(pick(&app), None);
    assert!(overlay(&mut api, &mut app).is_null(), "old frame after filter change");
    call(&mut api, &mut app, m::VIEW_SNAPSHOT, params(6));
    let hidden_picture = png_pixels(&out);
    let hidden = overlay(&mut api, &mut app);
    assert_ne!(hidden_picture, near_picture);
    for counter in ["visible", "clusters", "classes", "draws"] {
        assert_eq!(hidden[counter], 0, "{counter}: {hidden}");
    }

    call(&mut api, &mut app, m::VIEW_LAYERS, json!({"solo": "spawn_points"}));
    assert_eq!(pick(&app), spawn);
    call(&mut api, &mut app, m::VIEW_SNAPSHOT, params(6));
    assert_eq!(png_pixels(&out), near_picture);
    assert_eq!(overlay(&mut api, &mut app)["tiers"], near["tiers"]);

    for (distance, expected, clusters) in [
        (34, json!({"near": 0, "middle": 2, "far": 0}), 0),
        (80, json!({"near": 0, "middle": 0, "far": 2}), 1),
    ] {
        call(&mut api, &mut app, m::VIEW_SNAPSHOT, params(distance));
        let frame = overlay(&mut api, &mut app);
        assert_eq!(frame["tiers"], expected);
        assert_eq!(frame["visible"], 2, "a cluster still counts both members");
        assert_eq!(frame["clusters"], clusters);
        assert!(frame["draws"].as_u64().unwrap() > 0);
    }
    // Exit Solo restores the pre-solo hide.
    call(&mut api, &mut app, m::VIEW_LAYERS, json!({"solo": null}));
    assert_eq!(pick(&app), None);
    call(&mut api, &mut app, m::VIEW_SNAPSHOT, params(6));
    assert_eq!(png_pixels(&out), hidden_picture);
    assert_eq!(overlay(&mut api, &mut app)["visible"], 0);
}
