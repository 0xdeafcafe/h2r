//! The Inspect tool, the Face lens's Draft and the strip as socket calls
//! (docs/apps/studio/inspect.md, "Pick anything", "A face", "Time") over the
//! invented textured map (one BSP, one cluster: a 4 by 4 floor of two
//! triangles) and a game that answers `render.pick` with a canned row.

use super::*;
use crate::play::inspect::Ask;

fn game_on(app: &mut App) {
    app.pairing.published = Some(json!({"map": "textured"}));
}

/// What `render.pick` answers for a click at the floor's second triangle
/// with an object in front of it.
fn canned_pick() -> Value {
    json!({
        "frame": 9, "view": "game:0:0", "window": [1280, 960],
        "origin": [0.0, 0.0, 5.0], "direction": [0.0, 0.0, -1.0],
        "hits": [
            {"kind": "structure", "distance": 3.0, "point": [1.0, 3.0, 0.0], "cluster": 0, "bsp": 0,
             "material": 0, "part": 0, "triangle": 1, "bary": [0.25, 0.25, 0.5], "vertices": [1, 2, 3],
             "shader": "levels\\test\\shaders\\floor", "tested": "triangles"},
            {"kind": "object", "distance": 4.0, "point": [1.0, 3.0, 1.0], "handle": "0x00010007",
             "id": "0x00010007", "tested": "bounding_sphere"},
        ],
    })
}

fn here(app: &App) -> String {
    app.frame.chain.current().expect("a link").address.to_string()
}

#[test]
fn a_pick_on_the_fake_game_hops_to_the_hits_address_and_leaves_the_rest_as_rows() {
    let t = Temp::new("inspect-pick");
    let (_api, mut app, _) = textured(&t);

    app.land_pick(&canned_pick(), [0.5, 0.25], false);
    assert_eq!(here(&app), "game:face/0/c0/0/1", "the nearest hit, the structure's face");
    assert_eq!(
        app.pairing.inspect.rail,
        [crate::app::places::game_address(0x0001_0007)],
        "the object under it is a rail row"
    );

    // Shift hops to the pixel: the window's 1280 by 960 at (0.5, 0.25).
    app.land_pick(&canned_pick(), [0.5, 0.25], true);
    assert_eq!(here(&app), "game:pixel/game:0:0/640,240@9");
    assert_eq!(app.pairing.inspect.rail.len(), 2, "both hits are rows");

    // A click that meets nothing hops to its pixel, too.
    let none = json!({"frame": 10, "view": "game:0:0", "window": [1280, 960], "hits": []});
    app.land_pick(&none, [1.0, 0.0], false);
    assert_eq!(here(&app), "game:pixel/game:0:0/1280,0@10");
}

#[test]
fn a_pick_beside_an_open_tag_shows_the_level_it_was_made_in() {
    let t = Temp::new("inspect-pick-tag");
    let (_api, mut app, _) = textured(&t);
    app.dispatch(Action::OpenAsset { asset: r"tag:bitm:levels\test\bitmaps\floor".into(), map: None });
    assert!(matches!(app.front_page(), crate::app::shell::Page::Doc(crate::app::Doc::Tag(_))));
    app.land_pick(&canned_pick(), [0.5, 0.25], true);
    assert_eq!(here(&app), "game:pixel/game:0:0/640,240@9");
    assert_eq!(app.front_page(), crate::app::shell::Page::World, "a tag's tab cannot show a pixel");
}

#[test]
fn the_pixel_detail_opens_its_face_in_the_same_pane() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("pick-face-link");
    let (_api, mut app, _) = textured(&t);
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    h.frames(&mut app, 4).unwrap();
    app.land_pick(&canned_pick(), [0.5, 0.25], true);
    h.frames(&mut app, 4).unwrap();
    let page = app.front_page();
    let face = "##inspect-address>###pick-face";
    assert!(h.scene.find(face).is_ok());
    h.step(&mut app, &Step::Click(face.into(), Button::Left)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(here(&app), "game:face/0/c0/0/1");
    assert_eq!(app.front_page(), page, "the inspector keeps the same document");
    h.step(&mut app, &Step::Click("##inspect-address>###inspect-face-more".into(), Button::Left)).unwrap();
    assert!(h.scene.find("##inspect-address>###inspect-copy-face").is_ok());
    assert!(h.scene.find("###pick-face").is_err());
    assert!(h.scene.find("win:##bench-head").is_err());
}

#[test]
fn inspect_other_hits_shows_the_object_behind_the_picked_face() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("pick-other-hits");
    let (mut api, mut app, _) = textured(&t);
    call(&mut api, &mut app, m::INSPECT_FACE, json!({"address": "game:face/0/c0/0/1", "show": true}));
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    h.frames(&mut app, 4).unwrap();
    app.land_pick(&canned_pick(), [0.5, 0.25], true);
    h.frames(&mut app, 4).unwrap();
    // A pixel's passes are in front at the foot, its other hits a tab beside.
    app.frame.panes.show("world", "inspect-hits", crate::app::panes::Place::Foot);
    h.frames(&mut app, 3).unwrap();
    assert!(h.scene.find("###inspect-hit-0").is_err(), "the selected face is absent");
    let object = "###inspect-hit-1";
    assert!(h.scene.find(object).is_ok(), "the object behind the face remains");
    h.step(&mut app, &Step::Click(object.into(), Button::Left)).unwrap();
    // The running game's objects, at the one picked.
    assert_eq!(here(&app), "game:objects");
    let link = app.frame.chain.current().unwrap();
    assert_eq!(link.selection.as_deref(), Some("game:object/0x00010007"));
}

#[test]
fn inspect_opens_the_matching_hits_material() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::play::testing::fake;
    use crate::script::{Button, Step};
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("pick-material-link");
    let (_api, mut app, _) = textured(&t);
    // The hit is of the game that runs the open level: what is picked before
    // a game comes goes when it does.
    let game = fake::Game::start("pick-material", "textured", agent_proto::sim::SessionKind::Local);
    game.edits.lock().unwrap().checksum = app.session.source_checksum().unwrap();
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    h.frames(&mut app, 4).unwrap();
    fake::pair_for_view(&mut h.studio.play.play, &mut app, &game);
    h.frames(&mut app, 4).unwrap();
    assert_eq!(app.pairing.published.as_ref().unwrap()["matches"], "same");
    app.land_pick(&canned_pick(), [0.5, 0.25], true);
    h.frames(&mut app, 4).unwrap();
    h.step(&mut app, &Step::Click("###inspect-open-material".into(), Button::Left)).unwrap();
    assert!(here(&app).contains("shad:levels\\test\\shaders\\floor"), "the material link opened {}", here(&app));
}

#[test]
fn the_pick_and_the_strip_are_calls_for_the_game_and_refused_without_one() {
    let t = Temp::new("inspect-asks");
    let (mut api, mut app, _) = textured(&t);

    for (method, params) in [
        (m::INSPECT_PICK, json!({"x": 0.5, "y": 0.5})),
        (m::INSPECT_TIME, json!({"speed": 0.5})),
    ] {
        assert_eq!(code_of(api.call(&mut app, method, params)), code::REFUSED, "{method}");
    }
    game_on(&mut app);
    let v = call(&mut api, &mut app, m::INSPECT_PICK, json!({"x": 0.5, "y": 0.25, "shift": true}));
    assert_eq!(v["asked"], true);
    let time = call(&mut api, &mut app, m::INSPECT_TIME, json!({"speed": 0.25, "step": 5}));
    assert_eq!(time["speed"], 1.0, "selection should wait for the game's reply");
    assert_eq!(
        app.pairing.inspect.asks,
        [Ask::Pick { at: [0.5, 0.25], shift: true }, Ask::Speed(2)]
    );
    assert_eq!(app.pairing.inspect.step_ticks(), 5, "the bar's Step takes the strip's size");
    for params in [json!({"speed": 0.3}), json!({"step": 7})] {
        assert_eq!(code_of(api.call(&mut app, m::INSPECT_TIME, params)), code::INVALID_PARAMS);
    }
    assert_eq!(code_of(api.call(&mut app, m::INSPECT_PICK, json!({"x": 2.0, "y": 0.5}))), code::INVALID_PARAMS);
}

#[test]
fn a_face_is_explained_from_the_level_with_no_game() {
    let t = Temp::new("inspect-face");
    let (mut api, mut app, _) = textured(&t);
    assert!(app.pairing.published.is_none(), "no game");

    // By address, then the same face by the pick's vertices.
    let v = call(&mut api, &mut app, m::INSPECT_FACE, json!({"address": "game:face/0/c0/0/1"}));
    assert_eq!(v["source"], "draft");
    assert!((v["triangle"]["area"].as_f64().unwrap() - 8.0).abs() < 1e-4, "{v}");
    assert_eq!(v["face_normal"][2].as_f64().unwrap().abs(), 1.0);
    let by_vertices = call(
        &mut api,
        &mut app,
        m::INSPECT_FACE,
        json!({"bsp": 0, "cluster": 0, "part": 0, "triangle": 0, "vertices": [1, 2, 3]}),
    );
    assert_eq!(by_vertices["triangle"]["positions"], v["triangle"]["positions"], "the pick's vertices find triangle 1");

    // The two floor triangles share the diagonal and nothing else.
    let shared: Vec<&str> = v["neighbours"].as_array().unwrap().iter().map(|n| n["shared"].as_str().unwrap()).collect();
    assert_eq!(shared.iter().filter(|s| **s == "welded").count(), 1, "{shared:?}");
    assert_eq!(shared.iter().filter(|s| **s == "none").count(), 2, "{shared:?}");
    assert_eq!(v["missing"], json!(["shader", "lightmap.page", "texels_per_unit"]));

    let shown = call(&mut api, &mut app, m::INSPECT_FACE, json!({"address":v["address"],"show":true}));
    assert_eq!(shown, v);
    // It is seen from its front and near, and choosing an edge of it does not
    // move a camera that went elsewhere since.
    let corner = |n: usize, k: usize| v["triangle"]["positions"][n][k].as_f64().unwrap() as f32;
    let camera = *app.session.camera();
    for k in 0..3 {
        assert!((camera.target[k] - (corner(0, k) + corner(1, k) + corner(2, k)) / 3.0).abs() < 1e-3);
    }
    let toward: f32 = (0..3).map(|k| camera.forward()[k] * v["face_normal"][k].as_f64().unwrap() as f32).sum();
    assert!(toward < -0.4, "{toward}");
    app.session.camera_mut().distance = 77.0;
    call(&mut api, &mut app, m::INSPECT_FACE, json!({"address":v["address"],"show":true,"edge":0}));
    assert_eq!(app.session.camera().distance, 77.0);
    assert_eq!(app.world_tool(), crate::app::world_tool::WorldTool::Inspect);
    assert_eq!(app.pairing.inspect.landed.as_ref().unwrap().to_string(), "game:face/0/c0/0/1");
    assert!(app.pairing.inspect.on);
    app.land_pick(&canned_pick(), [0.5, 0.25], true);
    assert_eq!(app.pairing.inspect.lens, 1);
    assert_eq!(app.pairing.inspect.sample.as_ref().unwrap()["frame"], 9);
    assert_eq!(app.explain_face("face/0/c0/0/1").unwrap().bary, Some([0.25, 0.25, 0.5]));
    app.take_world_tool(crate::app::world_tool::WorldTool::Select).unwrap();
    assert!(!app.pairing.inspect.on);

    // Refusals by name.
    assert_eq!(code_of(api.call(&mut app, m::INSPECT_FACE, json!({"address": "game:face/0/c0/0/99"}))), code::FAILED);
    assert_eq!(code_of(api.call(&mut app, m::INSPECT_FACE, json!({"address": "game:face/9/c0/0/0"}))), code::FAILED);
    assert_eq!(code_of(api.call(&mut app, m::INSPECT_FACE, json!({"address": "game:object/x"}))), code::FAILED);
    assert_eq!(code_of(api.call(&mut app, m::INSPECT_FACE, json!({"vertices": [0, 1]}))), code::INVALID_PARAMS);
}

#[test]
fn check_run_geometry_seams_reads_the_whole_level() {
    let t = Temp::new("inspect-seams");
    let (mut api, mut app, _) = textured(&t);

    // The floor is flat: its free edges are the level's own boundary.
    let v = call(&mut api, &mut app, m::CHECK_RUN, json!({"what": "geometry.seams"}));
    assert_eq!(v["counts"]["total"], 0, "{v}");
    assert_eq!(v["ran"][0]["check"], "geometry.seams");
    call(&mut api, &mut app, m::CHECK_RUN, json!({"what": "geometry.seams", "target": "bsp:0"}));
    call(&mut api, &mut app, m::CHECK_RUN, json!({"what": "geometry.seams", "target": "bsp:0/c0"}));
    assert_eq!(
        code_of(api.call(&mut app, m::CHECK_RUN, json!({"what": "geometry.seams", "target": "bsp:9"}))),
        code::NO_DOCUMENT
    );
    assert_eq!(
        code_of(api.call(&mut app, m::CHECK_RUN, json!({"what": "geometry.seams", "target": "everywhere"}))),
        code::INVALID_PARAMS
    );
}

#[test]
fn draft_pixel_and_face_at_the_same_point_share_the_surface_without_a_game() {
    let t = Temp::new("inspect-draft-pixel");
    let (mut api, mut app, _) = textured(&t);
    call(&mut api, &mut app, m::WORLD_TOOL, json!({"tool":"inspect"}));
    call(&mut api, &mut app, m::VIEW_CAMERA, json!({"target":[1,2,0],"pitch":80,"distance":5}));
    let mut request = json!({"source":"draft","x":0.5,"y":0.5,"size":[800,500],"shift":true});
    let pixel = call(&mut api, &mut app, m::INSPECT_PICK, request.clone());
    assert_eq!(pixel["lens"], "Why");
    assert!(pixel["landed"].as_str().unwrap().starts_with("game:pixel/draft/400,250@"));
    assert!(pixel["rail"][0].as_str().unwrap().starts_with("game:face/"));
    request["shift"] = json!(false);
    let face = call(&mut api, &mut app, m::INSPECT_PICK, request);
    assert_eq!(face["lens"], "Face");
    assert_eq!(face["landed"], pixel["rail"][0]);
    assert!(app.pairing.inspect.asks.is_empty());
}
