//! `look.*` and the owner's confirmations and Accept
//! (docs/apps/studio/concepts.md, "Slices and proof", Material look) over an
//! invented block-out, a floor plate and a block, whose accepted key concept
//! is a synthetic painting drawn from its own passes. Nothing is written to
//! the package before the owner's Accept; Accept is one undo step of the
//! block-out; the socket can neither confirm nor accept.

use agent_proto::RpcError;
use blockout_build::Document;

use super::*;
use crate::app::look::LookAction;
use crate::app::review::{ReviewAction, State};
use crate::concepts::passes::{self, Eye, Passes};
use crate::concepts::{self as concepts};
use crate::look::tests::{
    BLOCK, COOL, H, LIGHT_TOLERANCE, PLATE, SKY, W, WARM, corner_eye, doc, eye, lit_by, lit_painting, painted, scene, shifted, swatches,
    wall_polygon,
};

const MAP: &str = "yard";
const SET: &str = "set1";

fn yard() -> Document {
    doc(&format!("{PLATE}{BLOCK}"))
}

fn sources(t: &Temp) -> PathBuf {
    t.path("data").join("maps").join(MAP).join("sources").join(MAP)
}

/// The package with `d` as its block-out and an accepted set whose key is
/// `paint` of the passes; the passes.
fn package(t: &Temp, d: &Document, paint: &dyn Fn(&Passes) -> Vec<u8>) -> Passes {
    package_at(t, d, paint, &eye())
}

/// [`package`] with the key painted from `e`.
fn package_at(t: &Temp, d: &Document, paint: &dyn Fn(&Passes) -> Vec<u8>, e: &Eye) -> Passes {
    let src = sources(t);
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("blockout.yaml"), d.to_yaml().unwrap()).unwrap();
    let e = *e;
    let (_, p) = scene(d, &e);
    let png = |rgba: &[u8]| bitmap_edit::encode_png(W, H, rgba).unwrap();
    let files = [
        ("eye/clay.png", png(&p.clay)),
        ("eye/id.png", png(&p.id_rgba())),
        ("eye/legend.json", concepts::yaml_text(&p.legend_json()).into_bytes()),
        ("eye/s1.png", png(&paint(&p))),
    ];
    let dir = src.join("concepts").join(SET);
    std::fs::create_dir_all(dir.join("eye")).unwrap();
    for (rel, bytes) in &files {
        std::fs::write(dir.join(rel), bytes).unwrap();
    }
    let sha = |i: usize| concepts::sha256_hex(&files[i].1);
    let record = json!({
        "set": SET,
        "map": MAP,
        "view": {
            "name": "eye",
            "camera": e.json(),
            "renderer": passes::RECIPE,
            "passes": {
                "clay": {"path": "eye/clay.png", "sha256": sha(0)},
                "id": {"path": "eye/id.png", "sha256": sha(1)},
                "legend": {"path": "eye/legend.json", "sha256": sha(2)},
            },
        },
        "samples": [{"view": "eye", "sample": "s1", "path": "eye/s1.png", "sha256": sha(3)}],
    });
    std::fs::write(dir.join("set.yaml"), concepts::yaml_text(&record)).unwrap();
    let chosen = json!({"set": SET, "key": "eye/s1", "overrides": []});
    std::fs::write(src.join("concepts").join("chosen.yaml"), concepts::yaml_text(&chosen)).unwrap();
    p
}

/// The app in block-out mode on the package, ranking against the painted
/// swatches, its cache under `t`.
fn reopen(t: &Temp, p: &Passes) -> (App, Api) {
    let mut app = app(t);
    let mut api = Api::new();
    app.concepts.set_root(t.path("concepts"));
    app.look.set_swatches(swatches(p, &painted(p)));
    call(&mut api, &mut app, m::BLOCKOUT_MODE, json!({"on": true, "map": MAP}));
    (app, api)
}

fn open(t: &Temp, d: &Document, paint: &dyn Fn(&Passes) -> Vec<u8>) -> (App, Api, Passes) {
    let p = package(t, d, paint);
    let (app, api) = reopen(t, &p);
    (app, api, p)
}

/// Every file under `dir` with its bytes.
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = e.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push((path.clone(), std::fs::read(&path).unwrap()));
            }
        }
    }
    out.sort();
    out
}

fn refused(api: &mut Api, app: &mut App, method: &str, params: Value) -> RpcError {
    let e = api.call(app, method, params).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{method}: {}", e.message);
    e
}

/// Suggest, draft and generate: the proposal.
fn propose(api: &mut Api, app: &mut App, swatches: Value) -> Value {
    let s = call(api, app, m::LOOK_SUGGEST, json!({"swatches": swatches}));
    let d = call(api, app, m::LOOK_DRAFT, json!({"look": s["look"]}));
    call(api, app, m::LOOK_GENERATE, json!({"draft": d["draft"]}))
}

/// The owner confirms every outline and accepts in the Review panel.
fn owner_accepts(api: &mut Api, app: &mut App, proposal: &Value) -> u64 {
    let id = proposal["id"].as_str().unwrap().to_owned();
    let item = call(api, app, m::REVIEW_ADD, json!({
        "kind": "look_proposal", "title": "Yard look", "note": "floor and wall from the key",
        "target": {"look_proposal": id},
    }))["id"]
        .as_u64()
        .unwrap();
    for slot in proposal["confirm"].as_array().unwrap() {
        let slot = slot.as_str().unwrap().to_owned();
        app.dispatch(Action::Look(LookAction::Confirm { proposal: id.clone(), slot, on: true }));
    }
    app.dispatch(Action::Review(ReviewAction::Resolve { id: item, verdict: State::Accepted, comment: None }));
    item
}

#[test]
fn a_look_is_measured_from_the_accepted_key_and_nothing_is_written() {
    let t = Temp::new("look-measure");
    let (mut app, mut api, _) = open(&t, &yard(), &painted);
    let before = files(&t.path("data"));
    let r = call(&mut api, &mut app, m::LOOK_MEASURE, json!({"map": MAP}));
    assert_eq!((r["set"].clone(), r["key"].clone()), (json!(SET), json!("eye/s1")));
    assert_eq!(r["measured"]["registered"], json!(true), "{}", r["measured"]["frame"]);
    let region = |slot: &str| {
        r["measured"]["regions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| format!("{}/{}", g["brush"].as_str().unwrap(), g["role"].as_str().unwrap()) == slot)
            .cloned()
            .unwrap_or_else(|| panic!("{slot}: {}", r["measured"]))
    };
    assert_eq!(region("floor/floor")["qualified"], json!(true), "{}", region("floor/floor"));
    assert_eq!(region("block/wall")["qualified"], json!(true), "{}", region("block/wall"));
    let floor = r["roles"].as_array().unwrap().iter().find(|e| e["role"] == "floor").unwrap();
    assert_eq!(floor["ranked"][0]["material"], json!("starter/forerunner_floor"), "{floor}");
    assert_eq!(r["swatches"]["from"], json!("given"));

    // The draft is deterministic.
    let s1 = call(&mut api, &mut app, m::LOOK_SUGGEST, json!({}));
    let s2 = call(&mut api, &mut app, m::LOOK_SUGGEST, json!({}));
    assert_eq!(s1, s2);
    assert_eq!(s1["look"]["defaults"]["floor"], json!("starter/forerunner_floor"));
    assert_eq!(s1["look"]["defaults"]["wall"], json!("starter/human_concrete"));
    assert!(s1["unassigned"].as_array().unwrap().contains(&json!("ceiling")));

    // Another set than the chosen one is refused; nothing was written.
    let e = refused(&mut api, &mut app, m::LOOK_MEASURE, json!({"set": "other"}));
    assert_eq!(e.data.unwrap()["error"], json!("look.no_key"));
    assert_eq!(files(&t.path("data")), before);
}

#[test]
fn the_patch_is_exact_and_one_undo_step_and_the_same_input_gives_the_same_proposal() {
    let t = Temp::new("look-patch");
    let d0 = yard();
    let (mut app, mut api, _) = open(&t, &d0, &painted);
    let src = sources(&t);
    let blockout = std::fs::read(src.join("blockout.yaml")).unwrap();
    let s = call(&mut api, &mut app, m::LOOK_SUGGEST, json!({}));
    let d1 = call(&mut api, &mut app, m::LOOK_DRAFT, json!({"look": s["look"]}));
    let d2 = call(&mut api, &mut app, m::LOOK_DRAFT, json!({"look": s["look"]}));
    assert_eq!(d1["draft"], d2["draft"], "the same look is the same draft");
    let g = call(&mut api, &mut app, m::LOOK_GENERATE, json!({"draft": d1["draft"]}));
    assert_eq!(call(&mut api, &mut app, m::LOOK_GENERATE, json!({"draft": d1["draft"]})), g, "stable");
    assert_eq!(g["state"], json!("ready"));
    assert_eq!(
        g["patch"],
        json!([
            {"op": "set", "address": "materials.floor", "before": null, "after": "starter/forerunner_floor"},
            {"op": "set", "address": "materials.wall", "before": null, "after": "starter/human_concrete"},
        ])
    );
    assert_eq!(g["conflicts"], json!([]));
    let wall = g["impacts"].as_array().unwrap().iter().find(|i| i["brush"] == "block" && i["role"] == "wall").unwrap();
    assert_eq!((wall["visible"].as_array().unwrap().len(), wall["hidden"].clone()), (1, json!(3)), "{wall}");
    assert_eq!(g["files"].as_array().unwrap().len(), 3);
    for k in ["before", "after", "painting"] {
        assert!(Path::new(g["renders"][k].as_str().unwrap()).is_file(), "{k}");
    }
    assert!(!g["confirm"].as_array().unwrap().is_empty());
    for (_, path) in g["renders"]["outlines"].as_object().unwrap() {
        assert!(Path::new(path.as_str().unwrap()).is_file());
    }
    // Generating wrote nothing to the package.
    assert_eq!(std::fs::read(src.join("blockout.yaml")).unwrap(), blockout);
    assert!(!src.join("look.yaml").exists());
    let id = g["id"].as_str().unwrap().to_owned();

    // The socket cannot accept; nor can the owner before the outlines.
    let e = refused(&mut api, &mut app, m::LOOK_ACCEPT, json!({"id": id}));
    assert_eq!(e.data.unwrap()["error"], json!("look.owner"));
    let item = call(&mut api, &mut app, m::REVIEW_ADD, json!({
        "kind": "look_proposal", "title": "Yard look", "note": "n", "target": {"look_proposal": id},
    }))["id"]
        .as_u64()
        .unwrap();
    let e = refused(&mut api, &mut app, m::REVIEW_RESOLVE, json!({"id": item, "verdict": "accepted"}));
    assert!(e.message.contains("only the owner"), "{}", e.message);
    assert!(app.look_accept(&id).unwrap_err().contains("confirm the outline"));
    assert!(!src.join("look.yaml").exists());

    // The owner confirms each outline and accepts in the Review panel.
    for slot in g["confirm"].as_array().unwrap() {
        app.dispatch(Action::Look(LookAction::Confirm { proposal: id.clone(), slot: slot.as_str().unwrap().into(), on: true }));
    }
    app.dispatch(Action::Review(ReviewAction::Resolve { id: item, verdict: State::Accepted, comment: None }));
    let r = call(&mut api, &mut app, m::LOOK_RESULT, json!({"id": id}));
    assert_eq!(r["state"], json!("accepted"), "{r}");
    assert_eq!(call(&mut api, &mut app, m::REVIEW_GET, json!({"id": item}))["state"], json!("accepted"));
    let after = Document::parse(&std::fs::read_to_string(src.join("blockout.yaml")).unwrap()).unwrap();
    assert_eq!(after.materials.get("floor").map(String::as_str), Some("starter/forerunner_floor"));
    assert_eq!(after.materials.get("wall").map(String::as_str), Some("starter/human_concrete"));
    assert_eq!(after.materials.len(), 2);
    assert_eq!(after.brushes, d0.brushes, "only the level's materials moved");
    assert_eq!(std::fs::read_to_string(src.join("look.yaml")).unwrap(), g["look"].as_str().unwrap());
    let receipt: Value = serde_json::from_slice(&std::fs::read(src.join("look.receipt.json")).unwrap()).unwrap();
    assert_eq!(
        receipt["addresses"],
        json!({"materials.floor": "starter/forerunner_floor", "materials.wall": "starter/human_concrete"})
    );
    assert_eq!(receipt["proposal"], json!(id));
    // A repeated Accept answers the same receipt.
    assert_eq!(app.look_accept(&id).unwrap(), r["receipt"]);
    // The file digests the proposal named are what was written.
    for f in g["files"].as_array().unwrap() {
        let path = t.path("data").join("maps").join(MAP).join(f["path"].as_str().unwrap());
        assert_eq!(concepts::sha256_hex(&std::fs::read(&path).unwrap()), f["after"].as_str().unwrap(), "{f}");
    }

    // One undo step takes all three back; redo puts them again.
    app.dispatch(Action::Undo);
    assert_eq!(std::fs::read(src.join("blockout.yaml")).unwrap(), blockout);
    assert!(!src.join("look.yaml").exists() && !src.join("look.receipt.json").exists());
    app.dispatch(Action::Redo);
    assert!(src.join("look.yaml").is_file() && src.join("look.receipt.json").is_file());
}

#[test]
fn a_hand_edit_after_a_look_is_kept_after_reopen() {
    let t = Temp::new("look-hand");
    let (mut app, mut api, p) = open(&t, &yard(), &painted);
    let g = propose(&mut api, &mut app, json!([]));
    owner_accepts(&mut api, &mut app, &g);
    let src = sources(&t);
    assert!(src.join("look.receipt.json").is_file());
    drop(app);

    // The owner sets the floor by hand, outside Studio.
    let path = src.join("blockout.yaml");
    let mut d = Document::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
    d.materials.insert("floor".into(), "starter/human_ground".into());
    std::fs::write(&path, d.to_yaml().unwrap()).unwrap();

    let (mut app, mut api) = reopen(&t, &p);
    let g = propose(&mut api, &mut app, json!([]));
    assert_eq!(g["patch"], json!([]), "the wall is the look's already; the floor is kept");
    let c = &g["conflicts"][0];
    assert_eq!((c["address"].clone(), c["kind"].clone()), (json!("materials.floor"), json!("hand_edit")), "{g}");
    assert_eq!(c["current"], json!("starter/human_ground"));
    owner_accepts(&mut api, &mut app, &g);
    let after = Document::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(after.materials["floor"], "starter/human_ground", "the hand edit stands");
    let receipt: Value = serde_json::from_slice(&std::fs::read(src.join("look.receipt.json")).unwrap()).unwrap();
    assert_eq!(receipt["conflicts"][0]["address"], json!("materials.floor"), "{receipt}");
}

#[test]
fn a_manual_swatch_on_a_shifted_painting_is_labelled_and_pinned_in_the_look() {
    let t = Temp::new("look-manual");
    let (dx, dy) = (8, 6);
    let paint = move |p: &Passes| shifted(&painted(p), W, H, dx, dy, SKY);
    let (mut app, mut api, p) = open(&t, &yard(), &paint);
    let poly = wall_polygon(&p, dx, dy);
    let sw = json!([{"brush": "block", "role": "wall", "polygon": poly}]);
    let m = call(&mut api, &mut app, m::LOOK_MEASURE, json!({"swatches": sw}));
    let wall = m["measured"]["regions"].as_array().unwrap().iter().find(|r| r["brush"] == "block" && r["role"] == "wall").unwrap();
    assert_eq!(wall["qualified"], json!(false), "{wall}");
    assert_eq!(wall["manual_swatch"], json!(true));
    let g = propose(&mut api, &mut app, sw);
    let look: Value = serde_json::from_str(g["look"].as_str().unwrap()).unwrap();
    assert_eq!(look["defaults"]["wall"]["material"], json!("starter/human_concrete"), "{look}");
    assert_eq!(look["defaults"]["wall"]["evidence"]["from"][0]["manual"], json!(true));
    let s = &look["swatches"][0];
    assert_eq!((s["manual"].clone(), s["brush"].clone(), s["role"].clone()), (json!(true), json!("block"), json!("wall")));
    let painting = concepts::sha256_hex(&std::fs::read(sources(&t).join("concepts").join(SET).join("eye/s1.png")).unwrap());
    assert_eq!(s["painting_sha256"], json!(painting));
    assert!(s["clay_sha256"].is_string());
    assert!(g["confirm"].as_array().unwrap().contains(&json!("block/wall")), "the manual pairing is confirmed too");
}

#[test]
fn no_key_changed_geometry_later_slices_and_a_changed_source_are_refused() {
    // No accepted key.
    let t = Temp::new("look-nokey");
    let src = sources(&t);
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("blockout.yaml"), yard().to_yaml().unwrap()).unwrap();
    let mut app = app(&t);
    let mut api = Api::new();
    app.concepts.set_root(t.path("concepts"));
    call(&mut api, &mut app, m::BLOCKOUT_MODE, json!({"on": true, "map": MAP}));
    let e = refused(&mut api, &mut app, m::LOOK_SUGGEST, json!({}));
    assert_eq!(e.data.unwrap()["error"], json!("look.no_key"));
    drop(app);

    // The geometry moved since the set: stale. Materials alone do not.
    let t = Temp::new("look-stale");
    let p = package(&t, &yard(), &painted);
    let mut moved = yard();
    moved.brushes[1].at[0] += 0.16;
    std::fs::write(sources(&t).join("blockout.yaml"), moved.to_yaml().unwrap()).unwrap();
    let (mut app, mut api) = reopen(&t, &p);
    let e = refused(&mut api, &mut app, m::LOOK_MEASURE, json!({}));
    assert_eq!(e.data.unwrap()["error"], json!("look.stale"));
    drop(app);
    let t = Temp::new("look-trim");
    let p = package(&t, &yard(), &painted);
    let mut trimmed = yard();
    trimmed.materials.insert("trim".into(), "starter/human_trim".into());
    std::fs::write(sources(&t).join("blockout.yaml"), trimmed.to_yaml().unwrap()).unwrap();
    let (mut app, mut api) = reopen(&t, &p);
    call(&mut api, &mut app, m::LOOK_MEASURE, json!({}));

    // Later slices are refused by row.
    let e = refused(&mut api, &mut app, m::LOOK_DRAFT, json!({"look": {
        "defaults": {"floor": "starter/forerunner_floor"},
        "overrides": [{"brush": "block", "role": "wall", "material": "starter/human_concrete", "view": "eye"}],
        "sun": {"direction": [0, 0, -1]},
    }}));
    let data = e.data.unwrap();
    assert_eq!(data["error"], json!("look.rows"));
    let rows: Vec<&str> = data["rows"].as_array().unwrap().iter().map(|r| r["row"].as_str().unwrap()).collect();
    assert!(rows.contains(&"overrides") && rows.contains(&"sun"), "{rows:?}");
    let e = api.call(&mut app, m::LOOK_GENERATE, json!({"draft": 99})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);

    // A source edited between the proposal and Accept blocks it.
    let g = propose(&mut api, &mut app, json!([]));
    let id = g["id"].as_str().unwrap().to_owned();
    for slot in g["confirm"].as_array().unwrap() {
        app.dispatch(Action::Look(LookAction::Confirm { proposal: id.clone(), slot: slot.as_str().unwrap().into(), on: true }));
    }
    let path = sources(&t).join("blockout.yaml");
    let mut d = Document::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
    d.materials.insert("ceiling".into(), "starter/human_metal".into());
    std::fs::write(&path, d.to_yaml().unwrap()).unwrap();
    let why = app.look_accept(&id).unwrap_err();
    assert!(why.contains("changed"), "{why}");
    assert!(!sources(&t).join("look.yaml").exists());

    // Discard drops a proposal and writes nothing.
    let r = call(&mut api, &mut app, m::LOOK_DISCARD, json!({"id": id}));
    assert_eq!(r["state"], json!("discarded"));
    assert!(app.look_accept(&id).unwrap_err().contains("discarded"));
    assert!(!sources(&t).join("look.yaml").exists());
}

/// The key painted under a warm sun and a cool fill from the template's
/// sun direction, seen from the block's corner.
fn warm_key(p: &Passes) -> Vec<u8> {
    let template = crate::viewport::blockout_textured::lights(None).unwrap();
    let sun = blockout_build::mood::Sun { azimuth: template.sun.azimuth, elevation: template.sun.elevation, ..WARM };
    let built = blockout_build::build(&yard(), &blockout_build::Starter::builtin().unwrap()).unwrap();
    lit_painting(p, &built, &lit_by(template, sun, COOL))
}

#[test]
fn the_keys_sun_and_fill_are_proposed_with_the_materials_and_accepted_as_one_undo_step() {
    let t = Temp::new("look-light");
    let p = package_at(&t, &yard(), &warm_key, &corner_eye());
    let (mut app, mut api) = reopen(&t, &p);
    let src = sources(&t);
    let blockout = std::fs::read(src.join("blockout.yaml")).unwrap();

    let m = call(&mut api, &mut app, m::LOOK_MEASURE, json!({}));
    assert_eq!(m["light"]["abstained"], Value::Null, "{}", m["light"]);
    assert_eq!(m["light"]["role"], json!("wall"));
    let s = call(&mut api, &mut app, m::LOOK_SUGGEST, json!({}));
    let sun = &s["look"]["sun"];
    for k in 0..3 {
        let got = sun["color"][k].as_f64().unwrap() as f32;
        assert!((got - WARM.color[k]).abs() <= LIGHT_TOLERANCE, "{sun}");
        let got = s["look"]["fill"]["color"][k].as_f64().unwrap() as f32;
        assert!((got - COOL.color[k]).abs() <= LIGHT_TOLERANCE, "{}", s["look"]["fill"]);
    }
    let fill_intensity = s["look"]["fill"]["intensity"].as_f64().unwrap() as f32;
    assert!((fill_intensity - COOL.intensity).abs() <= LIGHT_TOLERANCE, "{}", s["look"]["fill"]);
    let d = call(&mut api, &mut app, m::LOOK_DRAFT, json!({"look": s["look"]}));
    let g = call(&mut api, &mut app, m::LOOK_GENERATE, json!({"draft": d["draft"]}));
    let addresses: Vec<&str> = g["patch"].as_array().unwrap().iter().map(|c| c["address"].as_str().unwrap()).collect();
    assert!(addresses.contains(&"materials.wall"), "{addresses:?}");
    assert!(addresses.contains(&"mood.sun") && addresses.contains(&"mood.fill"), "{addresses:?}");
    assert!(g["confirm"].as_array().unwrap().contains(&json!("block/wall")), "the light's region is confirmed too");
    assert!(!src.join("look.yaml").exists(), "generating writes nothing to the package");

    owner_accepts(&mut api, &mut app, &g);
    let id = g["id"].as_str().unwrap();
    assert_eq!(call(&mut api, &mut app, m::LOOK_RESULT, json!({"id": id}))["state"], json!("accepted"));
    let after = Document::parse(&std::fs::read_to_string(src.join("blockout.yaml")).unwrap()).unwrap();
    let mood = after.mood.clone().expect("Accept wrote the mood");
    let (wrote_sun, wrote_fill) = (mood.sun.unwrap(), mood.fill.unwrap());
    for k in 0..3 {
        assert!((wrote_sun.color[k] - WARM.color[k]).abs() <= LIGHT_TOLERANCE, "{wrote_sun:?}");
        assert!((wrote_fill.color[k] - COOL.color[k]).abs() <= LIGHT_TOLERANCE, "{wrote_fill:?}");
    }
    assert!(after.materials.contains_key("wall"), "the materials came with it: {:?}", after.materials);
    assert_eq!(after.brushes, yard().brushes);
    let look_yaml = std::fs::read_to_string(src.join("look.yaml")).unwrap();
    assert_eq!(look_yaml, g["look"].as_str().unwrap());
    let look: Value = serde_json::from_str(&look_yaml).unwrap();
    assert!(look["sun"].is_object() && look["fill"].is_object() && look["light"]["role"] == json!("wall"), "{look}");
    let receipt: Value = serde_json::from_slice(&std::fs::read(src.join("look.receipt.json")).unwrap()).unwrap();
    assert!(receipt["addresses"]["mood.sun"].is_string() && receipt["addresses"]["mood.fill"].is_string(), "{receipt}");

    // One undo step takes the materials, the mood and both files back.
    app.dispatch(Action::Undo);
    assert_eq!(std::fs::read(src.join("blockout.yaml")).unwrap(), blockout);
    assert!(!src.join("look.yaml").exists() && !src.join("look.receipt.json").exists());
}

#[test]
fn a_hand_set_mood_is_kept_out_of_the_looks_patch_as_a_conflict() {
    let t = Temp::new("look-hand-mood");
    let mut d = yard();
    let own = blockout_build::mood::Sun { azimuth: 100.0, elevation: 60.0, color: [1.0, 1.0, 1.0], intensity: 1.0 };
    d.mood = Some(blockout_build::Mood { sun: Some(own), fill: None, sky: None });
    // The key is painted, as above, under the template's direction; the
    // document's own sun is another, so its lit side is another too: the
    // look's sun and fill are given by hand, with a reason.
    let p = package_at(&t, &d, &warm_key, &corner_eye());
    let (mut app, mut api) = reopen(&t, &p);
    let src = sources(&t);
    let blockout = std::fs::read(src.join("blockout.yaml")).unwrap();
    let s = call(&mut api, &mut app, m::LOOK_SUGGEST, json!({}));
    let mut look = s["look"].clone();
    look["sun"] = json!({"azimuth": 215, "elevation": 50, "color": [1, 0.85, 0.6], "intensity": 1, "reason": "the painting's sun is warm"});
    look["fill"] = json!({"color": [0.45, 0.64, 1], "intensity": 0.55, "reason": "the painting's shade is blue"});
    let dr = call(&mut api, &mut app, m::LOOK_DRAFT, json!({"look": look}));
    let g = call(&mut api, &mut app, m::LOOK_GENERATE, json!({"draft": dr["draft"]}));
    let c = g["conflicts"].as_array().unwrap().iter().find(|c| c["address"] == "mood.sun").expect("the hand-set sun is a conflict");
    assert_eq!(c["kind"], json!("authored"), "{c}");
    assert_eq!(c["current"]["azimuth"], json!(100.0));
    let addresses: Vec<&str> = g["patch"].as_array().unwrap().iter().map(|c| c["address"].as_str().unwrap()).collect();
    assert!(!addresses.contains(&"mood.sun") && addresses.contains(&"mood.fill"), "{addresses:?}");
    assert_eq!(std::fs::read(src.join("blockout.yaml")).unwrap(), blockout, "nothing written before Accept");
    owner_accepts(&mut api, &mut app, &g);
    let after = Document::parse(&std::fs::read_to_string(src.join("blockout.yaml")).unwrap()).unwrap();
    let mood = after.mood.unwrap();
    assert_eq!(mood.sun, Some(own), "the hand-set sun stands");
    assert!(mood.fill.is_some());
    let receipt: Value = serde_json::from_slice(&std::fs::read(src.join("look.receipt.json")).unwrap()).unwrap();
    assert!(receipt["conflicts"].as_array().unwrap().iter().any(|c| c["address"] == "mood.sun"), "{receipt}");
}

#[test]
fn the_review_outline_can_be_checked_and_withdrawn_without_accepting() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};

    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("look-review-outline");
    let (mut app, mut api, _) = open(&t, &yard(), &painted);
    let g = propose(&mut api, &mut app, json!([]));
    let id = g["id"].as_str().unwrap();
    let slot = g["confirm"][0].as_str().unwrap();
    let before = std::fs::read(sources(&t).join("blockout.yaml")).unwrap();
    let item = call(&mut api, &mut app, m::REVIEW_ADD, json!({
        "kind":"look_proposal", "title":"Yard", "note":"Check the wall",
        "target":{"look_proposal":id}
    }));
    call(&mut api, &mut app, m::REVIEW_GET, json!({"id":item["id"],"open":true}));
    call(&mut api, &mut app, m::LAYOUT_SET, json!({"drawer":"review","drawer_height":660}));
    let mut h = Headless::new([1440.0, 1100.0], 1.0).unwrap();
    h.frames(&mut app, 4).unwrap();
    let control = format!("###look-confirm-{slot}");
    for on in [true, false] {
        h.step(&mut app, &Step::Click(control.clone(), Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.look.proposal(id).unwrap().confirmed.contains(slot), on);
        assert!(h.scene.find(&control).is_ok());
        assert_eq!(std::fs::read(sources(&t).join("blockout.yaml")).unwrap(), before);
        assert!(!sources(&t).join("look.yaml").exists());
    }
    let fold = format!("###look-{id}-Outlines");
    h.step(&mut app, &Step::Click(fold, Button::Left)).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert!(h.scene.find(&control).is_err());
    assert!(h.scene.find(&format!("###look-{id}-Patch")).is_ok());
}
