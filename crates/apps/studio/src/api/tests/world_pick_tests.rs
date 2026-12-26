//! The World's pick of anything drawn (docs/apps/studio/world-pick.md) on
//! the invented textured map (one BSP, one cluster: a 4 by 4 floor of two
//! triangles drawn with `levels\test\shaders\floor`) and a game whose
//! `world.pick` answer is canned: the floor's cluster seen, a placed light
//! under it. A click selects the cluster as the area and opens its shader
//! in the Inspector, with no tool or page change; a click again takes the
//! light; `world.pick` reads and asks.

use scenario_edit::geometry::Ray;

use super::*;
use crate::app::Selection;
use crate::app::bsp_areas::AreaMode;
use crate::viewport::{GizmoSurface, Pointer, Press, ViewportView};

const FLOOR: &str = "cluster:e1000004:0";
const SHADER: &str = r"levels\test\shaders\floor";

/// The structure is what is worked on: a press may take the floor.
fn plain(t: &Temp) -> (Api, App) {
    let mut app = app(t);
    let mut api = Api::new();
    let map = t.path("textured.map");
    std::fs::write(&map, fixture::fixture_with_textured_bsp()).unwrap();
    call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    app.world.structure = true;
    (api, app)
}

/// Straight down at the floor from 5 above `(2, 1)`, mid-picture.
fn over_floor(app: &App) -> Pointer {
    Pointer {
        camera: *app.session.camera(),
        ray: Ray { origin: [2.0, 1.0, 5.0], dir: [0.0, 0.0, -1.0] },
        uv: [0.5, 0.5],
        aspect: 1.0,
    }
}

/// The game's `world.pick` at the middle of the picture.
fn canned() -> Value {
    json!({
        "frame": 9, "view": "game:0:0", "window": [1280, 960],
        "origin": [2.0, 1.0, 5.0], "direction": [0.0, 0.0, -1.0],
        "hit": {"id": [0x0100_0000u32, 0], "key": "cluster:01000000:00000000", "kind": "cluster",
                "label": "Cluster 0 · bsp 0 · floor shader", "distance": 5.0, "point": [2.0, 1.0, 0.0],
                "bsp": 0, "cluster": 0, "part": 0, "triangle": 1, "shader": SHADER, "tested": "triangles"},
        "under": [{"id": [0x0500_0000u32, 0xe980_0005u32], "key": "light:05000000:e9800005", "kind": "light",
                   "label": "Light · lamp (placed light 3)", "distance": 4.0, "point": [2.0, 1.0, 1.0],
                   "handle": "0xe9800005", "definition": r"levels\test\lights\lamp", "source": "placed",
                   "placement": 3, "tested": "point"}],
    })
}

fn hovered(app: &mut App) {
    let answer: agent_proto_render::WorldPick = serde_json::from_value(canned()).unwrap();
    app.pairing.world_pick.point(Some([0.5, 0.5]));
    app.pairing.world_pick.hover = Some(([0.5, 0.5], answer));
}

fn shader_id(app: &mut App) -> map::TagId {
    app.sync_tags();
    app.tags.tags().iter().find(|t| t.name == SHADER).expect("the floor's shader").id
}

#[test]
fn a_click_on_a_cluster_selects_it_and_opens_its_shader_beside_the_world() {
    let t = Temp::new("world-pick-click");
    let (_api, mut app) = plain(&t);
    let tool = app.tool;
    let mut view = ViewportView::new();
    let pointer = over_floor(&app);
    let linked = Default::default();
    hovered(&mut app);

    let mut actions = Vec::new();
    view.tool_input(&mut app, GizmoSurface::Viewport, &pointer, Press::click(false), &linked, &mut actions);
    assert!(actions.is_empty(), "the game's record takes the empty click: {actions:?}");
    let shader = shader_id(&mut app);
    assert_eq!(app.selection(), Some(Selection::Tag(shader)), "the shader is open in the Inspector");
    assert_eq!(app.areas.selected.map(|t| t.id()).as_deref(), Some(FLOOR), "the cluster is the area");
    assert_eq!((app.areas.mode, app.tool), (AreaMode::Objects, tool), "no mode or tool change");
    let picked = app.world_picked().expect("the pick is shown");
    assert!(picked.source.label.starts_with("Cluster 0 · "), "{}", picked.source.label);
    assert_eq!(picked.under.len(), 1, "the light under it");

    // The same spot again: the next record under it, a light whose `ligh`
    // this map lacks, so the Inspector has its head alone.
    let mut actions = Vec::new();
    view.tool_input(&mut app, GizmoSurface::Viewport, &pointer, Press::click(false), &linked, &mut actions);
    assert!(actions.is_empty(), "{actions:?}");
    let picked = app.world_picked().expect("the light is shown");
    assert_eq!(picked.record.kind, "light");
    assert_eq!(picked.source.label, "Light · lamp (placed light 3)");
    assert_eq!((picked.source.tag, app.selection()), (None, None));
    assert_eq!(app.areas.selected, None);
}

#[test]
fn a_click_with_no_answer_yet_is_asked_and_selected_when_the_game_answers() {
    let t = Temp::new("world-pick-later");
    let (_api, mut app) = plain(&t);
    let mut view = ViewportView::new();
    let pointer = over_floor(&app);
    let linked = Default::default();
    app.pairing.world_pick.point(Some([0.5, 0.5]));

    let mut actions = Vec::new();
    view.tool_input(&mut app, GizmoSurface::Viewport, &pointer, Press::click(false), &linked, &mut actions);
    assert_eq!(app.pairing.world_pick.click, Some([0.5, 0.5]), "the click waits for the game");
    let (serial, params) = app.pairing.world_pick.next_call(std::time::Instant::now()).unwrap();
    assert_eq!(params, json!({"x": 0.5, "y": 0.5, "unit": "fraction"}));
    let answer = app.pairing.world_pick.answered(serial, Ok(canned())).expect("a click's answer");
    app.land_world_click(answer);
    let shader = shader_id(&mut app);
    assert_eq!(app.selection(), Some(Selection::Tag(shader)));
    assert_eq!(app.areas.selected.map(|t| t.id()).as_deref(), Some(FLOOR));

    // A placement picked afterwards lets go of it.
    app.drop_world_pick();
    assert!(app.world_picked().is_none());
    assert_eq!(app.areas.selected, None);
}

#[test]
fn a_press_on_the_ground_takes_nothing_of_it_unless_the_structure_is_worked_on() {
    let t = Temp::new("world-pick-ground");
    let (_api, mut app) = plain(&t);
    app.world.structure = false;
    let answer = |v| serde_json::from_value::<agent_proto_render::WorldPick>(v).unwrap();
    // The lamp in front of the floor is taken, not the floor.
    app.land_world_click(answer(canned()));
    assert_eq!(app.world_picked().map(|p| p.record.kind.as_str()), Some("light"));
    let mut bare = canned();
    bare["under"] = json!([]);
    app.land_world_click(answer(bare.clone()));
    assert!(app.world_picked().is_none() && app.selection().is_none() && app.areas.selected.is_none());
    // The pointer says the same: nothing is lit under it, and a press lets go.
    let linked = Default::default();
    let pointer = over_floor(&app);
    app.pairing.world_pick.point(Some([0.5, 0.5]));
    app.pairing.world_pick.hover = Some(([0.5, 0.5], answer(bare)));
    assert!(app.pairing.world_pick.seen_at([0.5, 0.5], false).is_none());
    let mut actions = Vec::new();
    ViewportView::new().tool_input(&mut app, GizmoSurface::Viewport, &pointer, Press::click(false), &linked, &mut actions);
    assert_eq!(actions, [crate::viewport::StageAction::Select(None)]);
}

#[test]
fn world_pick_reads_with_no_game_and_asks_only_of_one() {
    let t = Temp::new("world-pick-api");
    let (mut api, mut app) = plain(&t);
    let v = call(&mut api, &mut app, m::WORLD_PICK, json!({}));
    assert_eq!((v["asked"].clone(), v["picked"].clone(), v["pending"].clone()), (json!(false), Value::Null, json!(false)));
    for params in [json!({"x": 0.5, "y": 0.5}), json!({"x": 0.5, "y": 0.5, "select": true})] {
        assert_eq!(code_of(api.call(&mut app, m::WORLD_PICK, params)), code::REFUSED);
    }
    for params in [json!({"x": 2.0, "y": 0.5}), json!({"x": 0.5}), json!({"select": true})] {
        assert_eq!(code_of(api.call(&mut app, m::WORLD_PICK, params.clone())), code::INVALID_PARAMS, "{params}");
    }
    app.pairing.published = Some(json!({"map": "textured"}));
    let v = call(&mut api, &mut app, m::WORLD_PICK, json!({"x": 0.25, "y": 0.75}));
    assert_eq!((v["asked"].clone(), v["pointer"].clone()), (json!(true), json!([0.25, 0.75])));
    call(&mut api, &mut app, m::WORLD_PICK, json!({"x": 0.5, "y": 0.5, "select": true}));
    assert_eq!(app.pairing.world_pick.click, Some([0.5, 0.5]));

    // A pick made is read back with Studio's source for it.
    hovered(&mut app);
    let record = app.pairing.world_pick.hover.as_ref().unwrap().1.hit.clone().unwrap();
    app.select_world_pick(record, Vec::new());
    let v = call(&mut api, &mut app, m::WORLD_PICK, json!({}));
    assert_eq!(v["picked"]["area"], FLOOR);
    assert_eq!(v["picked"]["record"]["kind"], "cluster");
    assert!(v["picked"]["label"].as_str().unwrap().starts_with("Cluster 0 · "), "{v}");
    assert_eq!(v["hover"]["hit"]["key"], "cluster:01000000:00000000");
}
