//! `shader.view` and `shader.edit` over the scenario crate's invented
//! material (`fixture_with_shader_colour`: the floor shader, whose
//! template's one pass reads its one colour), and `shader.graph.*` over
//! the templates (no game data).

use std::path::PathBuf;

use scenario_edit::fixture;

use super::*;
use crate::api::Api;
use crate::app::{Action, tag_tests};

const FLOOR: &str = r"shad:levels\test\shaders\floor";
const GREY: u32 = 0xff80_8080;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("h2s-shadergraph-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_floor(t: &Temp) -> (App, Api) {
    let map = fixture::fixture_with_shader_colour(fixture::LAYERED_LAYER);
    let (app, ..) = tag_tests::app_with_registry(&t.0, map, tags::registry::Registry::builtin());
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

fn refusal(api: &mut Api, app: &mut App, method: &str, params: Value) -> agent_proto::RpcError {
    match api.call(app, method, params.clone()) {
        Ok(v) => panic!("{method} {params} answered {v}"),
        Err(e) => e,
    }
}

#[test]
fn graph_selection_is_validated_and_delivered_once() {
    let t = Temp::new("select");
    let (mut app, mut api) = open_floor(&t);
    let graph = call(&mut api, &mut app, m::SHADER_GRAPH_NEW, json!({"template": "glow_strip"}));
    let id = graph["graph"].as_u64().unwrap();
    let node = 3;
    let selected = json!({"graph": id, "node": node});
    let method = "shader.graph.select";
    assert_eq!(call(&mut api, &mut app, method, selected.clone()), selected);
    let error = refusal(&mut api, &mut app, method, json!({"graph": id, "node": 999}));
    assert_eq!(error.code, code::REFUSED);
    assert_eq!(app.shader_graphs.take_pick(id), Some((NodeId(node), false)));
    assert_eq!(app.shader_graphs.take_pick(id), None);
    assert_eq!(app.shader_graphs.take_above(id), None, "the preview stays where it is");
    call(&mut api, &mut app, method, json!({"graph": id, "node": node, "above": true}));
    assert_eq!(app.shader_graphs.take_above(id), Some(true));
    assert!(!app.shader_graphs.get(id).unwrap().is_changed());
}

/// The colour in the first slot, as the view shows it.
fn colour(view: &Value) -> Value {
    let slot = json!({"slot": {"kind": "colour", "index": 0}});
    let node = view["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == slot);
    node.unwrap_or_else(|| panic!("no colour in {view}"))["fields"][0]["value"].clone()
}

#[test]
fn a_shader_is_read_as_nodes_and_wires() {
    let t = Temp::new("view");
    let (mut app, mut api) = open_floor(&t);
    let r = call(&mut api, &mut app, m::SHADER_VIEW, json!({"tag": FLOOR}));
    assert_eq!(r["no_template"], Value::Null, "{}", r["no_template"]);
    assert_eq!(r["template"], r"levels\test\shaders\layered");
    let nodes = r["nodes"].as_array().unwrap();
    let id = |v: Value| nodes.iter().any(|n| n["id"] == v);
    assert!(
        id(json!("shader")) && id(json!({"pass": {"layer": fixture::LAYERED_LAYER, "pass": 0}})),
        "{r}"
    );
    // The colour feeds the pass and the pass the shader, each to the right
    // of what it reads.
    let wires = r["wires"].as_array().unwrap();
    assert_eq!(wires.len(), 2, "{wires:?}");
    for w in wires {
        let line = w["line"][0].as_array().unwrap();
        assert_eq!(line.len(), 4);
        assert!(
            line[0][0].as_f64().unwrap() < line[3][0].as_f64().unwrap(),
            "{w}"
        );
    }
    assert!(!r["settings"].as_array().unwrap().is_empty());
    assert_eq!(r["curves"], json!([]));

    let e = refusal(&mut api, &mut app, m::SHADER_VIEW, json!({"tag": "scnr"}));
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("is not a shader"), "{e}");
}

#[test]
fn a_shader_edit_is_one_undo_step_of_the_tag() {
    let t = Temp::new("edit");
    let (mut app, mut api) = open_floor(&t);
    app.dispatch(Action::SetAllowGrowth(false));
    let was = call(&mut api, &mut app, m::SHADER_VIEW, json!({"tag": FLOOR}));
    let steps = app.tags.undo_len();
    let edits = |list: Value| json!({"tag": FLOOR, "edits": list});
    let paint = |argb: u32| json!({"edit": "colour", "slot": 0, "argb": argb});
    let r = call(
        &mut api,
        &mut app,
        m::SHADER_EDIT,
        edits(json!([paint(1), {"edit": "softness", "slot": 0, "levels": 1.5}, paint(GREY)])),
    );
    assert_eq!(r["done"].as_array().unwrap().len(), 3);
    assert_eq!(app.tags.undo_len(), steps + 1);
    let now = call(&mut api, &mut app, m::SHADER_VIEW, json!({"tag": FLOOR}));
    assert_ne!(colour(&now), colour(&was));
    // The Shader tab reads the same draft.
    let tab = call(&mut api, &mut app, m::SHADER_READ, json!({"tag": FLOOR}));
    assert_eq!(tab["colours"][0]["hex"], format!("#{GREY:08x}"));

    let e = refusal(
        &mut api,
        &mut app,
        m::SHADER_EDIT,
        edits(json!([paint(2), {"edit": "colour", "slot": 9, "argb": 0}])),
    );
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.starts_with("edit 1: "), "{e}");
    let bad = refusal(
        &mut api,
        &mut app,
        m::SHADER_EDIT,
        edits(json!([{"edit": "fly"}])),
    );
    assert_eq!(bad.code, code::INVALID_PARAMS);
    assert_eq!(
        call(&mut api, &mut app, m::SHADER_VIEW, json!({"tag": FLOOR})),
        now
    );

    // A drag is one more step, whatever it sends.
    for argb in [5, 6, 7] {
        let mut p = edits(json!([paint(argb)]));
        p["run"] = json!(3);
        call(&mut api, &mut app, m::SHADER_EDIT, p);
    }
    assert_eq!(app.tags.undo_len(), steps + 2);
    app.dispatch(Action::Undo);
    assert_eq!(
        call(&mut api, &mut app, m::SHADER_VIEW, json!({"tag": FLOOR})),
        now
    );
    app.dispatch(Action::Undo);
    assert_eq!(
        call(&mut api, &mut app, m::SHADER_VIEW, json!({"tag": FLOOR})),
        was
    );
}

fn bare(t: &Temp) -> (App, Api) {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    (app, Api::new())
}

#[test]
fn a_graph_is_made_wired_and_undone() {
    let t = Temp::new("graph");
    let (mut app, mut api) = bare(&t);
    let g = call(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_NEW,
        json!({"name": "Strip"}),
    );
    assert_eq!(
        (&g["name"], &g["changed"], &g["problem"]),
        (&json!("Strip"), &json!(false), &Value::Null)
    );
    assert_eq!(g["nodes"].as_array().unwrap().len(), 1);
    let id = g["graph"].clone();

    let edit = |edits: Value| json!({"graph": id, "edits": edits});
    let r = call(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_EDIT,
        edit(json!([
            {"op": "add", "kind": "colour", "at": [-600, 0]},
            {"op": "add", "kind": "glow", "at": [-300, 0]},
            {"op": "connect", "from": {"node": 1, "port": "colour"}, "to": {"node": 2, "port": "colour"}},
            {"op": "connect", "from": {"node": 2, "port": "colour"}, "to": {"node": 0, "port": "glow"}},
        ])),
    );
    assert_eq!(
        (&r["nodes"], &r["program"], &r["problem"]),
        (&json!([1, 2]), &json!(true), &Value::Null)
    );
    let read =
        |api: &mut Api, app: &mut App| call(api, app, m::SHADER_GRAPH_READ, json!({"graph": id}));
    let now = read(&mut api, &mut app);
    assert_eq!(now["wires"].as_array().unwrap().len(), 2);
    // A wire's line runs from the output's place to the input's.
    let w = &now["wires"][0];
    let end = |e: &Value, side: &str| {
        let node = now["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == e["node"])
            .unwrap();
        let ports = node[side].as_array().unwrap();
        ports.iter().find(|p| p["id"] == e["port"]).unwrap()["at"].clone()
    };
    assert_eq!(
        (&w["line"][0][0], &w["line"][0][3]),
        (&end(&w["from"], "outputs"), &end(&w["to"], "inputs"))
    );

    // A value alone does not change the program.
    let value =
        json!([{"op": "value", "node": 2, "input": "brightness", "value": {"number": 2.0}}]);
    assert_eq!(
        call(&mut api, &mut app, m::SHADER_GRAPH_EDIT, edit(value))["program"],
        false
    );

    let bad = edit(json!([{"op": "remove", "nodes": [1]}, {"op": "remove", "nodes": [0]}]));
    let e = refusal(&mut api, &mut app, m::SHADER_GRAPH_EDIT, bad);
    assert_eq!(
        (e.code, e.message.as_str()),
        (code::REFUSED, "edit 1: a shader keeps its surface")
    );
    assert_eq!(
        read(&mut api, &mut app)["nodes"].as_array().unwrap().len(),
        3
    );

    let clip = call(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_COPY,
        json!({"graph": id, "nodes": [0, 1, 2]}),
    )["clip"]
        .clone();
    assert_eq!(clip["nodes"].as_array().unwrap().len(), 2);
    let paste = json!([{"op": "paste", "clip": clip, "by": [40, 400]}]);
    assert_eq!(
        call(&mut api, &mut app, m::SHADER_GRAPH_EDIT, edit(paste))["nodes"],
        json!([3, 4])
    );
    let tidy = call(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_TIDY,
        json!({"graph": id}),
    );
    assert_eq!(tidy["nodes"].as_array().unwrap().len(), 5);

    for left in (0..4).rev() {
        let r = call(
            &mut api,
            &mut app,
            m::SHADER_GRAPH_UNDO,
            json!({"graph": id}),
        );
        assert_eq!(
            r,
            json!({"done": true, "can_undo": left > 0, "can_redo": true})
        );
    }
    assert_eq!(read(&mut api, &mut app)["nodes"], g["nodes"]);
    let r = call(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_UNDO,
        json!({"graph": id}),
    );
    assert_eq!(r["done"], false);
    let r = call(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_UNDO,
        json!({"graph": id, "redo": true}),
    );
    assert_eq!(r["done"], true);
}

#[test]
fn a_graph_is_saved_and_opened_again() {
    let t = Temp::new("save");
    let (mut app, mut api) = bare(&t);
    let g = call(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_NEW,
        json!({"template": "glow_strip"}),
    );
    let graph = json!({"graph": g["graph"]});
    let e = refusal(&mut api, &mut app, m::SHADER_GRAPH_SAVE, graph.clone());
    assert!(e.message.contains("no file yet"), "{e}");
    let rename = json!([{"op": "rename", "name": "Strip"}]);
    let edit = json!({"graph": g["graph"], "edits": rename});
    call(&mut api, &mut app, m::SHADER_GRAPH_EDIT, edit);
    let g = call(&mut api, &mut app, m::SHADER_GRAPH_READ, graph.clone());
    assert_eq!(g["changed"], true);
    let e = refusal(&mut api, &mut app, m::SHADER_GRAPH_CLOSE, graph.clone());
    assert_eq!(e.code, code::REFUSED);

    let at = |name: &str| t.0.join(name).display().to_string();
    let wrong = json!({"graph": g["graph"], "path": at("strip.json")});
    assert!(
        refusal(&mut api, &mut app, m::SHADER_GRAPH_SAVE, wrong)
            .message
            .contains(".h2shader")
    );
    let path = at("strip.h2shader");
    call(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_SAVE,
        json!({"graph": g["graph"], "path": path}),
    );
    let list = call(&mut api, &mut app, m::SHADER_GRAPH_LIST, json!({}));
    assert_eq!(
        list["graphs"],
        json!([{"graph": g["graph"], "name": g["name"], "path": path, "changed": false}])
    );
    // One that is open is the same graph.
    let same = call(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_OPEN,
        json!({"path": path}),
    );
    assert_eq!(same["graph"], g["graph"]);
    call(&mut api, &mut app, m::SHADER_GRAPH_CLOSE, graph.clone());
    assert_eq!(
        refusal(&mut api, &mut app, m::SHADER_GRAPH_READ, graph).code,
        code::REFUSED
    );

    let again = call(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_OPEN,
        json!({"path": path}),
    );
    assert_ne!(again["graph"], g["graph"]);
    assert_eq!(again["template"], "glow_strip");
    assert_eq!(
        (&again["nodes"], &again["wires"], &again["changed"]),
        (&g["nodes"], &g["wires"], &json!(false))
    );

    let other = at("other.h2shader");
    std::fs::write(&other, "{}").unwrap();
    let e = refusal(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_OPEN,
        json!({"path": other}),
    );
    assert!(e.message.contains("not a shader graph"), "{e}");
}

#[test]
fn a_kind_is_found_and_a_graph_compiles() {
    let t = Temp::new("kinds");
    let (mut app, mut api) = bare(&t);
    let all = call(&mut api, &mut app, m::SHADER_GRAPH_KINDS, json!({}));
    assert_eq!(all["kinds"].as_array().unwrap().len(), Kind::all().len());
    assert_eq!(
        all["templates"].as_array().unwrap().len(),
        Template::ALL.len()
    );
    let to = call(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_KINDS,
        json!({"words": "texture", "gives": "uv"}),
    );
    assert_eq!(
        (&to["kinds"][0]["label"], &to["kinds"][0]["port"]),
        (&json!("Texture"), &json!("uv"))
    );
    let both = json!({"gives": "uv", "takes": "uv"});
    assert_eq!(
        refusal(&mut api, &mut app, m::SHADER_GRAPH_KINDS, both).code,
        code::INVALID_PARAMS
    );

    // Every kind the call lists can be added as it is given.
    let g = call(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_NEW,
        json!({"template": "hologram"}),
    )["graph"]
        .clone();
    let adds: Vec<Value> = all["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| json!({"op": "add", "kind": k["kind"], "at": [0, 0]}))
        .collect();
    call(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_EDIT,
        json!({"graph": g, "edits": adds}),
    );
    call(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_UNDO,
        json!({"graph": g}),
    );

    let whole = call(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_COMPILE,
        json!({"graph": g}),
    );
    assert!(whole["wgsl"].as_str().unwrap().contains("fn "));
    assert_eq!(
        (&whole["glows"], &whole["look"]["cover"]),
        (&json!(true), &json!("add"))
    );
    let edges = json!({"graph": g, "show": {"node": 5, "port": "value"}});
    let alone = call(&mut api, &mut app, m::SHADER_GRAPH_COMPILE, edges);
    assert_ne!(alone["wgsl"], whole["wgsl"]);
    assert_eq!(alone["pictures"], json!([]));
}

#[test]
fn a_graph_is_drawn_on_a_shape() {
    let t = Temp::new("render");
    let (mut app, mut api) = open_floor(&t);
    let made = call(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_NEW,
        json!({"template": "metal"}),
    );
    let g = made["graph"].clone();
    let out = t.0.join("ball.png");
    let ask = json!({"graph": g, "size": [64, 48], "out": out});
    let r = call(&mut api, &mut app, m::SHADER_GRAPH_RENDER, ask);
    assert_eq!(
        (&r["shape"], &r["materials"]),
        (&json!("sphere"), &json!([]))
    );
    // Without a device the answer says so.
    if r["png"].is_null() {
        assert!(
            r["notes"][0].as_str().unwrap().contains("no renderer here"),
            "{r}"
        );
    } else {
        assert!(out.is_file());
        assert_eq!((&r["width"], &r["height"]), (&json!(64), &json!(48)));
        assert!(r["covered"].as_u64().unwrap() > 200, "{r}");
    }

    let e = refusal(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_RENDER,
        json!({"graph": g, "material": 9}),
    );
    assert!(e.message.contains("no part of this shape"), "{e}");
    let e = refusal(
        &mut api,
        &mut app,
        m::SHADER_GRAPH_RENDER,
        json!({"graph": 99}),
    );
    assert_eq!(e.code, code::REFUSED);
}

#[test]
fn a_graph_is_made_from_a_shader_of_the_map() {
    let t = Temp::new("made");
    let (mut app, mut api) = open_floor(&t);
    let new = |p: Value| (m::SHADER_GRAPH_NEW, p);
    let (method, params) = new(json!({"object": "weap:missing", "template":"metal"}));
    assert_eq!(refusal(&mut api, &mut app, method, params).code, code::REFUSED);
    assert!(app.shader_graphs.all().is_empty(), "a missing comparison model leaves no graph");
    let (method, params) = new(json!({"tag": FLOOR}));
    let r = call(&mut api, &mut app, method, params);
    assert_eq!((&r["name"], &r["problem"]), (&json!("floor"), &Value::Null));
    let left = r["left"].to_string();
    assert!(
        left.contains("One colour") && left.contains("layered"),
        "{left}"
    );
    let (method, params) = new(json!({"tag": FLOOR, "template": "metal"}));
    assert_eq!(
        refusal(&mut api, &mut app, method, params).code,
        code::INVALID_PARAMS
    );
}
