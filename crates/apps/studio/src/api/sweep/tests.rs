//! `check.sweep` over an invented kit (no game data): a two-bone biped
//! (`characters\chief\chief`: a body box, an arm box with a `right_hand`
//! marker, and a graph with `combat:rifle` and `combat:pistol` idles),
//! the same biped naming no hand marker (`characters\handless\handless`),
//! and four weapons: a rifle (`rifle`/`smg`), a pistol (`pistol`/`any`),
//! a launcher whose class (`missile`/`rl`) the graph has no idle for, and
//! one with no model. Built with the Halo 1 converter's writers, as
//! `api/anim/tests.rs` builds its map. Pictures are checked where there
//! is a GPU; every refusal answers on any machine.

use std::path::{Path, PathBuf};

use h1_assets::models::h1;
use map::build::{TagPayload, TagSet};
use map::{FourCC, TagId};
use serde_json::{Value, json};
use studio_proto::{code, method as m};
use tags::defs::{self, Defs, Val};

use crate::App;
use crate::api::Api;
use crate::api::anim::tests::{animation, quad, turn_of};

pub(crate) const BIPED: &str = r"characters\chief\chief";
const HANDLESS: &str = r"characters\handless\handless";
const RIFLE: &str = r"weapons\rifle\rifle";
const PISTOL: &str = r"weapons\pistol\pistol";
const LAUNCHER: &str = r"weapons\launcher\launcher";
const EMPTY: &str = r"weapons\empty\empty";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-sweep-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn node(name: &str, next: i16, child: i16, parent: i16, at: [f32; 3]) -> h1::Node {
    h1::Node {
        name: name.into(),
        next_sibling: next,
        first_child: child,
        parent,
        translation: at,
        rotation: [0.0, 0.0, 0.0, 1.0],
        distance_from_parent: at[0],
    }
}

fn region() -> Vec<h1::Region> {
    vec![h1::Region {
        name: "one".into(),
        permutations: vec![h1::Permutation {
            name: "base".into(),
            flags: 0,
            lods: [0; 5],
        }],
    }]
}

fn model(nodes: Vec<h1::Node>, parts: Vec<h1::Part>, markers: Vec<h1::Marker>) -> h1::Model {
    h1::Model {
        flags: 0,
        node_list_checksum: 1,
        lod_cutoffs: [0.0; 5],
        base_map_scale: [1.0, 1.0],
        markers,
        nodes,
        regions: region(),
        geometries: vec![h1::Geometry { flags: 0, parts }],
        shaders: vec![h1::ShaderRef {
            group: h1_map::Group::new(b"soso"),
            tag: h1_map::TagId(0),
            permutation: 0,
        }],
    }
}

/// The model's `mode`, its `hlmt` (with `graph`), installed as `name`.
fn install_model(set: &mut TagSet, name: &str, model: &h1::Model, graph: Option<TagId>) -> TagId {
    use h1_assets::models::mode;
    let render = mode::convert_model(
        model,
        name,
        &mode::ModelOptions {
            shaders: vec![TagId::NULL],
            strips: false,
        },
    )
    .unwrap()
    .install(set, name)
    .unwrap();
    let hlmt = h1_objects::rebuild::model(&h1_objects::rebuild::Model {
        render,
        collision: None,
        animation: graph,
        physics: None,
        nodes: mode::hlmt_nodes(model),
        regions: vec![h1_objects::rebuild::Region {
            name: "one".into(),
            collision: -1,
            physics: -1,
            permutations: vec![h1_objects::rebuild::Permutation {
                name: "base".into(),
                collision: -1,
                physics: -1,
                not_random: false,
            }],
        }],
        materials: vec![h1_objects::rebuild::ModelMaterial {
            name: "soft_organic_flesh".into(),
            global: "soft_organic_flesh".into(),
            global_index: 0,
        }],
    })
    .unwrap();
    set.add_tag(FourCC(*b"hlmt"), name, TagPayload::Built(hlmt)).unwrap()
}

/// The arm held out with no turn: the pistol's idle, against the rifle's
/// turning one.
fn arm_out() -> h1::Transform {
    h1::Transform {
        rotation: [0.0, 0.0, 0.0, 1.0],
        translation: [1.0, 0.0, 0.2],
        scale: 1.0,
    }
}

/// The invented kit (module docs).
pub(crate) fn sweep_map() -> Vec<u8> {
    use h1_assets::models::jmad;

    let mut set = TagSet::new(map::CacheType::Multiplayer, "court", r"invented\court");
    for group in [b"scnr", b"matg", b"mode", b"jmad", b"hlmt"] {
        set.add_group(FourCC(*group), None, None);
    }
    set.add_group(FourCC(*b"bipd"), Some(FourCC(*b"unit")), Some(FourCC(*b"obje")));
    set.add_group(FourCC(*b"weap"), Some(FourCC(*b"item")), Some(FourCC(*b"obje")));
    let mut names = map::build::Block::zeroed(0xb4);
    names.string_id(0, "soft_organic_flesh");
    let mut globals = map::build::Block::zeroed(0x284);
    globals.block(0x150, 1, names);
    set.globals = set
        .add_tag(FourCC(*b"matg"), r"globals\globals", TagPayload::Built(globals))
        .unwrap();
    set.scenario = set
        .add_tag(
            FourCC(*b"scnr"),
            r"invented\court",
            TagPayload::Built(map::build::Block::zeroed(0x3e0)),
        )
        .unwrap();

    // The biped: a body and an arm, the hand marker at the arm's end.
    let body = model(
        vec![node("body", -1, 1, -1, [0.0; 3]), node("arm", -1, -1, 0, [1.0, 0.0, 0.0])],
        vec![
            quad([-0.1; 3], [0.1; 3], 0),
            quad([0.9, -0.05, -0.05], [1.6, 0.05, 0.05], 1),
        ],
        vec![h1::Marker {
            name: "right_hand".into(),
            instances: vec![h1::MarkerInstance {
                region: -1,
                permutation: -1,
                node: 1,
                translation: [0.6, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
            }],
        }],
    );
    let anim_node = |name: &str, next: i16, child: i16, parent: i16| h1::AnimNode {
        name: name.into(),
        next_sibling: next,
        first_child: child,
        parent,
        joint_flags: 0,
        base_vector: [0.0; 3],
        vector_range: 0.0,
    };
    let graph = h1::Graph {
        nodes: vec![anim_node("body", -1, 1, -1), anim_node("arm", -1, -1, 0)],
        animations: vec![
            animation("stand rifle idle", h1::AnimType::Base, (0..3).map(|f| turn_of(f + 1)).collect()),
            animation("stand pistol idle", h1::AnimType::Base, (0..3).map(|_| arm_out()).collect()),
        ],
        unit_count: 0,
        weapon_count: 0,
        vehicle_count: 0,
        units: vec![],
        damage_slots: vec![],
        first_person_slots: vec![],
        vehicle: None,
        objects: vec![],
    };
    let graph = jmad::convert_graph(&graph, None)
        .unwrap()
        .0
        .install(&mut set, BIPED)
        .unwrap();
    let body_hlmt = install_model(&mut set, BIPED, &body, Some(graph));
    let bipd = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
    for (name, hand) in [(BIPED, "right_hand"), (HANDLESS, "")] {
        let mut r = defs::default_record(bipd);
        // obje +0: the object type the tag class must carry (`tags::object::OBJECT_TYPES`: bipd 0).
        r.set("unit.obje.object_type", Val::Enum(0)).unwrap();
        r.set("unit.obje.model", Val::tag(FourCC(*b"hlmt"), body_hlmt)).unwrap();
        r.set("unit.right_hand_node", Val::text(hand)).unwrap();
        let root = defs::to_built(bipd, &r, &mut |_| None).unwrap();
        set.add_tag(FourCC(*b"bipd"), name, TagPayload::Built(root)).unwrap();
    }

    // The weapons: one gun model, four weapon tags.
    let gun = model(
        vec![node("gun", -1, -1, -1, [0.0; 3])],
        vec![quad([-0.1, -0.03, -0.03], [0.4, 0.03, 0.03], 0)],
        vec![],
    );
    let gun = install_model(&mut set, r"weapons\gun\gun", &gun, None);
    let weap = Defs::builtin().group(FourCC(*b"weap")).unwrap();
    for (name, class, kind, has_model) in [
        (RIFLE, "rifle", "smg", true),
        (PISTOL, "pistol", "", true),
        (LAUNCHER, "missile", "rl", true),
        (EMPTY, "rifle", "", false),
    ] {
        let mut r = defs::default_record(weap);
        // obje +0: weap is object type 2 (`tags::object::OBJECT_TYPES`).
        r.set("item.obje.object_type", Val::Enum(2)).unwrap();
        if has_model {
            r.set("item.obje.model", Val::tag(FourCC(*b"hlmt"), gun)).unwrap();
        }
        r.set("weapon_class", Val::text(class)).unwrap();
        r.set("weapon_name", Val::text(kind)).unwrap();
        let root = defs::to_built(weap, &r, &mut |_| None).unwrap();
        set.add_tag(FourCC(*b"weap"), name, TagPayload::Built(root)).unwrap();
    }
    set.build().unwrap().0
}

/// Writes the kit to `path` and opens it as the source (`map: "court"`).
pub(crate) fn open_sweep_map(app: &mut App, path: &Path) {
    super::super::models::tests::open_court(app, path, &sweep_map());
}

fn court(tag: &str) -> (Temp, App, Api) {
    let t = Temp::new(tag);
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    open_sweep_map(&mut app, &t.path("court.map"));
    (t, app, Api::new())
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

/// Starts a sweep and waits for it to finish.
fn sweep(api: &mut Api, app: &mut App, mut params: Value) -> Value {
    params["kind"] = json!("held-weapons");
    params["tier"] = json!("draft");
    params["map"] = json!("court");
    let started = call(api, app, m::CHECK_SWEEP, params);
    let done = call(api, app, m::CHECK_SWEEP_RESULT, json!({"id": started["id"], "wait_ms": 120_000}));
    assert_eq!(done["done"], true, "{done}");
    assert_eq!(done["total"], started["total"]);
    done
}

fn row<'a>(r: &'a Value, item: &str) -> &'a Value {
    r["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["item"] == item)
        .unwrap_or_else(|| panic!("no row {item}: {r}"))
}

/// Drawn, or (with no renderer here) refused only for the GPU.
fn drawn_or_no_gpu(r: &Value) -> bool {
    match r["failure"].as_str() {
        None => {
            assert_eq!(r["ok"], true, "{r}");
            true
        }
        Some(f) => {
            assert_eq!(f, "no_gpu", "{r}");
            false
        }
    }
}

#[test]
fn every_weapon_is_a_row_and_each_failure_is_named() {
    let (t, mut app, mut api) = court("rows");
    let out = t.path("out");
    let r = sweep(&mut api, &mut app, json!({"subject": "chief", "out": out.display().to_string()}));
    // N weapons, N rows, in model.list's order.
    let listed = call(&mut api, &mut app, m::MODEL_LIST, json!({"map": "court", "group": "weap"}));
    let names: Vec<&Value> = listed["objects"].as_array().unwrap().iter().map(|o| &o["name"]).collect();
    let items: Vec<&Value> = r["rows"].as_array().unwrap().iter().map(|x| &x["item"]).collect();
    assert_eq!(names.len(), 4);
    assert_eq!(items, names);
    assert_eq!(r["total"], 4);
    assert_eq!(r["views"], json!(["hold"]));
    assert_eq!(r["ok"].as_u64().unwrap() + r["failed"].as_u64().unwrap(), 4);

    // No model: the model's own refusal.
    let empty = row(&r, EMPTY);
    assert_eq!((empty["ok"].as_bool(), empty["failure"].as_str()), (Some(false), Some("model_fails")), "{empty}");
    assert!(empty["images"].as_array().unwrap().is_empty());
    // No idle for the launcher's class: the label it asked for.
    let launcher = row(&r, LAUNCHER);
    assert_eq!(launcher["failure"], "no_animation_for_weapon_class", "{launcher}");
    let why = launcher["why"].as_str().unwrap();
    assert!(why.contains("combat:missile:rl:idle"), "{why}");
    // The rifle and pistol find their class's idle and are drawn.
    let gpu = drawn_or_no_gpu(row(&r, RIFLE));
    assert_eq!(drawn_or_no_gpu(row(&r, PISTOL)), gpu);
    if !gpu {
        return;
    }
    let rifle = row(&r, RIFLE);
    let notes = rifle["notes"].to_string();
    assert!(notes.contains("combat:rifle:any:idle"), "the type smg falls back to any: {notes}");
    let pistol = row(&r, PISTOL);
    assert!(pistol["notes"].to_string().contains("combat:pistol:any:idle"), "{pistol}");
    for x in [rifle, pistol] {
        let path = x["images"][0]["path"].as_str().unwrap();
        assert!(Path::new(path).starts_with(&out), "{path}");
        assert_eq!(&std::fs::read(path).unwrap()[1..4], b"PNG");
    }
    // The two idles pose the arm differently: the pictures differ.
    assert_ne!(
        std::fs::read(rifle["images"][0]["path"].as_str().unwrap()).unwrap(),
        std::fs::read(pistol["images"][0]["path"].as_str().unwrap()).unwrap()
    );
    let sheet = r["sheet"].as_str().expect("a sheet once done");
    assert_eq!(&std::fs::read(sheet).unwrap()[1..4], b"PNG");
    assert!(Path::new(sheet).starts_with(&out));
}

#[test]
fn a_biped_without_the_hand_marker_fails_every_row() {
    let (t, mut app, mut api) = court("handless");
    let r = sweep(
        &mut api,
        &mut app,
        json!({
            "subject": HANDLESS,
            "over": [RIFLE, PISTOL, LAUNCHER],
            "views": ["hold", "rest"],
            "out": t.path("out").display().to_string(),
        }),
    );
    assert_eq!(r["total"], 3);
    assert_eq!(r["ok"], 0);
    for x in r["rows"].as_array().unwrap() {
        assert_eq!(x["failure"], "hand_marker_missing", "{x}");
        assert!(x["images"].as_array().unwrap().is_empty(), "{x}");
    }
    // Every cell of the sheet is a failure box: the sheet is still written.
    assert_eq!(&std::fs::read(r["sheet"].as_str().unwrap()).unwrap()[1..4], b"PNG");
}

#[test]
fn a_tag_that_is_not_a_weapon_is_named() {
    let (t, mut app, mut api) = court("not-weapon");
    let r = sweep(
        &mut api,
        &mut app,
        json!({"subject": "chief", "over": "bipd", "views": ["rest"], "out": t.path("out").display().to_string()}),
    );
    assert_eq!(r["total"], 2);
    for x in r["rows"].as_array().unwrap() {
        assert_eq!(x["failure"], "not_a_weapon", "{x}");
    }
}

#[test]
fn the_rest_view_needs_no_clip() {
    let (t, mut app, mut api) = court("rest");
    let r = sweep(
        &mut api,
        &mut app,
        json!({"subject": "chief", "over": [LAUNCHER], "views": ["rest"], "out": t.path("out").display().to_string()}),
    );
    drawn_or_no_gpu(row(&r, LAUNCHER));
}

#[test]
fn pictures_go_under_the_cache_by_default_and_never_into_a_checkout() {
    let (t, mut app, mut api) = court("cache");
    let started = call(
        &mut api,
        &mut app,
        m::CHECK_SWEEP,
        json!({"kind": "held-weapons", "subject": "chief", "tier": "draft", "map": "court", "over": [PISTOL]}),
    );
    let dir = PathBuf::from(started["dir"].as_str().unwrap());
    let r = call(&mut api, &mut app, m::CHECK_SWEEP_RESULT, json!({"id": started["id"], "wait_ms": 120_000}));
    let under = dir.starts_with(studio_proto::output_dir().join("sweep"));
    let paths: Vec<String> = r["rows"][0]["images"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["path"].as_str().unwrap().to_owned())
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(under, "{}", dir.display());
    for p in paths {
        assert!(Path::new(&p).starts_with(&dir), "{p}");
    }
    // A Git checkout is refused before anything is drawn.
    let repo = t.path("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let e = api
        .call(
            &mut app,
            m::CHECK_SWEEP,
            json!({"kind": "held-weapons", "subject": "chief", "tier": "draft", "map": "court", "out": repo.join("sweep").display().to_string()}),
        )
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
}

#[test]
fn a_bad_request_is_refused_before_a_job_starts() {
    let (_t, mut app, mut api) = court("bad");
    let base = json!({"kind": "held-weapons", "subject": "chief", "tier": "draft", "map": "court"});
    for (key, value) in [
        ("kind", json!("no-such-kind")),
        ("tier", json!("game")),
        ("views", json!(["side"])),
        ("views", json!([])),
        ("workers", json!(0)),
        ("subject", json!(PISTOL)),
        ("subject", json!("no_such_biped")),
        ("over", json!(7)),
    ] {
        let mut p = base.clone();
        p[key] = value.clone();
        let e = api.call(&mut app, m::CHECK_SWEEP, p).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{key} {value}: {e}");
    }
    let e = api.call(&mut app, m::CHECK_SWEEP_RESULT, json!({"id": 99})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
}

#[test]
fn the_kinds_list_their_views_and_failures() {
    let (_t, mut app, mut api) = court("kinds");
    let r = call(&mut api, &mut app, m::CHECK_SWEEP_KINDS, json!({}));
    let held = r["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["kind"] == "held-weapons")
        .expect("held-weapons");
    assert_eq!(held["default_views"], json!(["hold"]));
    for f in ["hand_marker_missing", "model_fails", "not_a_weapon", "no_animation_for_weapon_class"] {
        assert!(held["failures"].as_array().unwrap().iter().any(|x| x == f), "{f}");
    }
    assert_eq!(r["tiers"], json!(["draft"]));
}

#[test]
fn the_loop_advances_a_sweep_between_calls() {
    let (t, mut app, mut api) = court("loop");
    let started = call(
        &mut api,
        &mut app,
        m::CHECK_SWEEP,
        json!({"kind": "held-weapons", "subject": "chief", "tier": "draft", "map": "court", "workers": 2, "out": t.path("out").display().to_string()}),
    );
    let id = started["id"].clone();
    let first = call(&mut api, &mut app, m::CHECK_SWEEP_RESULT, json!({"id": id}));
    assert_eq!((first["drawn"].as_u64(), first["done"].as_bool()), (Some(0), Some(false)));
    assert_eq!(first["sheet"], Value::Null);
    api.settle_waits(&mut app);
    let second = call(&mut api, &mut app, m::CHECK_SWEEP_RESULT, json!({"id": id}));
    assert_eq!(second["drawn"], 2, "workers items a turn");
    api.settle_waits(&mut app);
    let third = call(&mut api, &mut app, m::CHECK_SWEEP_RESULT, json!({"id": id}));
    assert_eq!((third["drawn"].as_u64(), third["done"].as_bool()), (Some(4), Some(true)));
    assert!(third["sheet"].is_string(), "{third}");
}
