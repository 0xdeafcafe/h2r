//! `model.*` on the Pogo kit's invented map (`content_kit::fixture`, no game
//! data): the kit's weapons listed and read, a look with its first-person
//! block taken out found by `model.check` and refused by a first-person
//! render (the check that catches a weapon whose first-person view goes
//! black), the view the kit copies from the fixture pistol checked, and a
//! weapon held in its own model checked and drawn. Renders skip
//! their pictures where there is no GPU; refusals answer on any machine.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use map::{Map, TagId};
use map::build::{Block, TagPayload, TagSet};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::super::{Api, Reply};
use crate::App;
use crate::app::Action;

/// Writes `bytes` to `path` and opens it as the source (a lone map).
pub(crate) fn open_court(app: &mut App, path: &Path, bytes: &[u8]) {
    std::fs::write(path, bytes).unwrap();
    app.dispatch(Action::OpenSource(path.to_path_buf()));
}

struct Dir(PathBuf);
impl Dir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-model-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An app with `bytes` open as `court.map`.
fn court(tag: &str, bytes: &[u8]) -> (Dir, App, Api) {
    let d = Dir::new(tag);
    let mut app = App::new();
    app.set_data_root(d.path("data"));
    open_court(&mut app, &d.path("court.map"), bytes);
    (d, app, Api::new())
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

fn refusal(r: Reply) -> (i64, Value) {
    match r {
        Ok(v) => panic!("expected an error, got {v}"),
        Err(e) => (e.code, e.data.unwrap_or(Value::Null)),
    }
}

fn unsc_fixture(edit: impl FnOnce(&mut TagSet, content_kit::kit::Tags)) -> Vec<u8> {
    let mut map = Map::from_reader(Cursor::new(content_kit::fixture::fixture(0))).unwrap();
    let facts =
        content_kit::kit::Facts::read_with_class(&mut map, content_kit::fixture::fixture_class())
            .unwrap();
    let mut set = TagSet::from_map(&mut map).unwrap();
    let looks = content_kit::kit::install_all_with(&mut set, &facts, Some(&content_kit::fixture::atlas())).unwrap();
    let unsc = looks[content_kit::Style::Unsc.index()];
    edit(&mut set, unsc);
    set.build().unwrap().0
}

/// The kit's invented map with the UNSC look's first-person block replaced
/// by `elements` (the model of each, no animations); none leaves it empty.
fn unsc_first_person(models: impl Fn(&content_kit::kit::Tags) -> Vec<TagId>) -> Vec<u8> {
    unsc_fixture(|set, unsc| {
        let models = models(&unsc);
        let entry = set.tag_mut(unsc.weapon).expect("the weap");
        let TagPayload::Built(weap) = &mut entry.payload else {
            panic!("the kit builds its weap");
        };
        weap.fixups.retain(|f| f.offset != 0x2a8);
        if !models.is_empty() {
            let mut block = Block::zeroed(0x10 * models.len());
            for (i, model) in models.iter().enumerate() {
                block.tag_ref(0x10 * i as u32, *model);
            }
            weap.block(0x2a8, models.len() as u32, block);
        }
    })
}

/// The UNSC look held in its own render model: one that loads.
pub(crate) fn with_first_person() -> Vec<u8> {
    unsc_first_person(|unsc| vec![unsc.render])
}

/// The UNSC look with no first-person block: the black first-person
/// screen. (The kit itself copies the fixture pistol's view onto the
/// stick.)
pub(crate) fn without_first_person() -> Vec<u8> {
    unsc_first_person(|_| Vec::new())
}

/// The kit's weapons in a `model.list` reply.
fn pogo_weapons(r: &Value) -> Vec<&Value> {
    r["objects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["name"].as_str().is_some_and(|n| n.contains("pogo")))
        .collect()
}

fn finding<'a>(r: &'a Value, code: &str) -> Option<&'a Value> {
    r["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["code"] == code)
}

#[test]
fn only_unheld_vehicle_components_can_omit_both_models() {
    // Use the same invented tag name in every case. Ownership and authored
    // links determine whether an independent presentation is required.
    for (label, held, first_person, optional) in [
        ("mount-empty", false, None, true),
        ("mount-null", false, Some(false), true),
        ("mount-held", true, Some(false), false),
        ("mount-partial", false, Some(true), false),
    ] {
        let bytes = unsc_fixture(|set, unsc| {
            let TagPayload::Built(weap) = &mut set.tag_mut(unsc.weapon).unwrap().payload else {
                panic!("expected a built object");
            };
            weap.fixups.retain(|f| !matches!(f.offset, 0x34 | 0x2a8));
            weap.tag_ref(0x34, TagId::NULL);
            if let Some(has_model) = first_person {
                let mut view = Block::zeroed(0x10);
                view.tag_ref(0, if has_model { unsc.render } else { TagId::NULL });
                view.tag_ref(8, TagId::NULL);
                weap.block(0x2a8, 1, view);
            }
            for group in [b"vehi", b"bipd"] {
                if group == b"bipd" && !held {
                    continue;
                }
                let group = map::FourCC(*group);
                let mut owner = Block::zeroed(0x300);
                let mut slot = Block::zeroed(8);
                slot.tag_ref(0, unsc.weapon);
                owner.block(0x1c0, 1, slot);
                set.add_group(group, Some(map::FourCC(*b"unit")), Some(map::FourCC(*b"obje")));
                set.add_tag(group, "fixture_owner", TagPayload::Built(owner)).unwrap();
            }
        });
        let (_d, mut app, mut api) = court(label, &bytes);
        let r = call(&mut api, &mut app, m::MODEL_CHECK, json!({"tag": "pogo_unsc", "map": "court"}));
        assert_eq!(finding(&r, "no_model").is_none(), optional, "{label}: {r}");
        assert_eq!(finding(&r, "first_person_no_animations").is_none(), optional, "{label}: {r}");
        assert_eq!(finding(&r, "first_person_no_model").is_some(), held, "{label}: {r}");
        assert!(finding(&r, "no_first_person").is_none(), "{label}: {r}");
    }
}

#[test]
fn imported_profile_requires_a_fixed_mount_and_no_starting_slot() {
    for (label, class, kind, starting, optional) in [
        ("profile-only", "fixed", "gun", false, true),
        ("profile-other", "rifle", "gun", false, false),
        ("profile-class", "fixed", "other", false, false),
        ("profile-start", "fixed", "gun", true, false),
    ] {
        let bytes = unsc_fixture(|set, unsc| {
            let TagPayload::Built(weap) = &mut set.tag_mut(unsc.weapon).unwrap().payload else {
                panic!("expected a built object");
            };
            weap.fixups.retain(|f| !matches!(f.offset, 0x34 | 0x288 | 0x28c | 0x2a8));
            weap.tag_ref(0x34, TagId::NULL);
            weap.string_id(0x288, class).string_id(0x28c, kind);
            let mut row = Block::zeroed(0xcc);
            row.tag_ref(4, unsc.weapon);
            let mut profile = Block::zeroed(0xec);
            profile.block(0xcc, 1, row);
            let group = map::FourCC(*b"char");
            set.add_group(group, None, None);
            set.add_tag(group, "profile", TagPayload::Built(profile)).unwrap();
            if starting {
                let mut slots = Block::zeroed(15 * 8);
                slots.tag_ref(14 * 8, unsc.weapon);
                let mut universal = Block::zeroed(0x70);
                universal.block(0x68, 15, slots);
                let mut globals = Block::zeroed(0x10);
                globals.block(8, 1, universal);
                let group = map::FourCC(*b"mulg");
                set.add_group(group, None, None);
                set.add_tag(group, "starting", TagPayload::Built(globals)).unwrap();
            }
        });
        let (_dir, mut app, mut api) = court(label, &bytes);
        let r = call(&mut api, &mut app, m::MODEL_CHECK, json!({"tag": "pogo_unsc", "map": "court"}));
        assert_eq!(finding(&r, "no_model").is_none(), optional, "{label}: {r}");
        assert_eq!(finding(&r, "no_first_person").is_none(), optional, "{label}: {r}");
    }
}

#[test]
fn list_names_the_kits_weapons_and_their_first_person_entries() {
    let (_d, mut app, mut api) = court("list", &content_kit::fixture::kitted().bytes);
    let r = call(&mut api, &mut app, m::MODEL_LIST, json!({"map": "court", "group": "weap"}));
    assert_eq!(r["map"], "court");
    // The fixture's rifle and pistol, then the kit's three looks.
    let objects = r["objects"].as_array().unwrap();
    assert_eq!(objects.len(), 2 + 3, "{r}");
    for o in objects {
        assert_eq!(o["group"], "weap");
        assert_eq!(o.get("error"), None, "every weapon resolves: {o}");
    }
    let held = content_kit::fixture::FIXTURE_FIRST_PERSON.len();
    let kit = pogo_weapons(&r);
    assert_eq!(kit.len(), 3, "{r}");
    for o in kit {
        assert_eq!(o["first_person"], held, "the stick takes the pistol's first-person view: {o}");
        assert!(o["model"].as_str().is_some_and(|n| n.contains("pogo_")), "{o}");
        assert!(o["render_model"].as_str().is_some(), "{o}");
    }
    // The fixture's own weapons have a first-person view and no model.
    let pistol = objects
        .iter()
        .find(|o| o["name"].as_str().is_some_and(|n| n.ends_with("pistol")))
        .unwrap_or_else(|| panic!("{r}"));
    assert_eq!(pistol["first_person"], held);
    assert_eq!(pistol["model"], Value::Null);
    // The map came with the kit: its weapons are named, nothing was added.
    assert_eq!(r["pogo"]["weapons"].as_array().unwrap().len(), 3);
    assert_eq!(r["pogo"]["costs"], Value::Null);
    assert!(r["tag_memory"]["free"].as_i64().unwrap() > 0);
    // Bipeds by default: the invented map has none.
    let bipeds = call(&mut api, &mut app, m::MODEL_LIST, json!({}));
    assert_eq!(bipeds["objects"], json!([]));
}

/// The check that would have caught the black first-person screen.
#[test]
fn check_finds_the_missing_first_person_block() {
    let (_d, mut app, mut api) = court("check", &without_first_person());
    let r = call(&mut api, &mut app, m::MODEL_CHECK, json!({"tag": "pogo_unsc", "map": "court"}));
    let f = finding(&r, "no_first_person").unwrap_or_else(|| panic!("{r}"));
    assert_eq!(f["severity"], "error");
    assert_eq!(f["path"], "first_person");
    let tag = f["tag"].as_str().unwrap();
    assert!(tag.starts_with("weap:") && tag.ends_with("pogo_unsc"), "{tag}");
    assert!(r["counts"]["error"].as_u64().unwrap() >= 1);
    let memory = finding(&r, "tag_memory").expect("the headroom is a finding");
    assert_eq!(memory["severity"], "note", "{memory}");
    // Nothing else is broken: every link resolves, the model loads.
    for code in ["unresolved_link", "no_model", "model_fails", "no_sections", "render_model_unreadable"] {
        assert!(finding(&r, code).is_none(), "{code}: {r}");
    }
}

/// A view that cannot be drawn says why, before any GPU is asked for.
#[test]
fn a_first_person_render_without_a_first_person_block_is_refused_with_its_reason() {
    let (d, mut app, mut api) = court("fp-refused", &without_first_person());
    let out = d.path("fp.png");
    let (c, data) = refusal(api.call(
        &mut app,
        m::MODEL_RENDER,
        json!({"tag": "pogo_unsc", "map": "court", "view": "first_person", "out": out.display().to_string()}),
    ));
    assert_eq!(c, code::REFUSED);
    assert_eq!(data["reason"], "no_first_person");
    assert_eq!(data["path"], "first_person");
    assert!(!out.exists(), "no empty picture");
    // No player biped in the invented globals: third person says so.
    let (c, data) = refusal(api.call(
        &mut app,
        m::MODEL_RENDER,
        json!({"tag": "pogo_unsc", "view": "third_person", "out": d.path("tp.png").display().to_string()}),
    ));
    assert_eq!(c, code::REFUSED);
    assert_eq!(data["reason"], "no_player_biped");
}

/// The kit holds the stick in the fixture pistol's first-person view; the
/// fixture's invented first-person models do not load, and both the check
/// and a first-person render say so at the element.
#[test]
fn the_kits_copied_first_person_view_is_checked_and_its_failure_named() {
    let (d, mut app, mut api) = court("fp-copied", &content_kit::fixture::kitted().bytes);
    let r = call(&mut api, &mut app, m::MODEL_CHECK, json!({"tag": "pogo_unsc", "map": "court"}));
    assert!(finding(&r, "no_first_person").is_none(), "{r}");
    let f = finding(&r, "first_person_model_fails").unwrap_or_else(|| panic!("{r}"));
    assert_eq!(f["path"], "first_person[0].model");
    assert!(finding(&r, "unresolved_link").is_none(), "{r}");
    let out = d.path("fp.png");
    let (c, data) = refusal(api.call(
        &mut app,
        m::MODEL_RENDER,
        json!({"tag": "pogo_unsc", "view": "first_person", "out": out.display().to_string()}),
    ));
    assert_eq!(c, code::REFUSED);
    assert_eq!(data["reason"], "first_person_model_fails");
    assert!(!out.exists());
}

#[test]
fn a_render_is_refused_in_a_git_checkout() {
    let (d, mut app, mut api) = court("git", &content_kit::fixture::kitted().bytes);
    let repo = d.path("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let (c, _) = refusal(api.call(
        &mut app,
        m::MODEL_RENDER,
        json!({"tag": "pogo_unsc", "map": "court", "out": repo.join("m.png").display().to_string()}),
    ));
    assert_eq!(c, code::REFUSED);
}

#[test]
fn read_gives_the_model_its_markers_and_the_first_person_paths() {
    let (_d, mut app, mut api) = court("read", &with_first_person());
    let r = call(&mut api, &mut app, m::MODEL_READ, json!({"tag": "pogo_unsc", "map": "court"}));
    assert_eq!(r["group"], "weap");
    assert_eq!(r["nodes"], 2, "{r}");
    let markers: Vec<&str> = r["markers"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|mk| mk["name"].as_str())
        .collect();
    for spec in &content_kit::source::manifest().markers {
        let name = spec.name.as_str();
        assert!(markers.contains(&name), "{name}: {markers:?}");
    }
    let fp = &r["first_person"][0];
    assert!(fp["model"].as_str().is_some_and(|n| n.ends_with("pogo_unsc")), "{fp}");
    assert_eq!(fp["animations"], Value::Null);
    assert_eq!(fp["paths"]["model"], "first_person[0].model");
    assert_eq!(r["paths"]["first_person"], "first_person");
}

#[test]
fn a_weapon_with_a_first_person_model_passes_and_draws() {
    let (d, mut app, mut api) = court("fp", &with_first_person());
    let r = call(&mut api, &mut app, m::MODEL_CHECK, json!({"tag": "pogo_unsc", "map": "court"}));
    assert!(finding(&r, "no_first_person").is_none(), "{r}");
    assert!(finding(&r, "first_person_model_fails").is_none(), "{r}");
    let f = finding(&r, "first_person_no_animations").expect("no animations named");
    assert_eq!(f["severity"], "warning");
    assert_eq!(f["path"], "first_person[0].animations");
    // The other looks keep the view the kit copied from the fixture's
    // pistol, whose invented models are not models.
    let other = call(&mut api, &mut app, m::MODEL_CHECK, json!({"tag": "pogo_covenant"}));
    assert!(finding(&other, "no_first_person").is_none(), "{other}");
    assert!(finding(&other, "first_person_model_fails").is_some(), "{other}");

    for view in ["ground", "first_person"] {
        let out = d.path(&format!("{view}.png"));
        let r = api.call(
            &mut app,
            m::MODEL_RENDER,
            json!({"tag": "pogo_unsc", "view": view, "size": [96, 64], "out": out.display().to_string()}),
        );
        let r = match r {
            Err(e) if e.code == code::NO_GPU => return,
            Err(e) => panic!("{view}: {e}"),
            Ok(v) => v,
        };
        assert!(out.is_file(), "{view}");
        assert_eq!((r["width"].as_u64(), r["height"].as_u64()), (Some(96), Some(64)));
        assert_eq!(r["view"], view);
        let pieces = r["pieces"].as_array().unwrap();
        assert!(pieces[0]["triangles"].as_u64().unwrap() > 0, "{r}");
        if view == "ground" {
            assert!(r["covered"].as_u64().unwrap() > 0, "the stick is in the picture: {r}");
        }
    }
}

#[test]
fn first_person_pose_requires_a_graph_and_checks_a_standalone_mode() {
    let (d, mut app, mut api) = court("fp-graph", &with_first_person());
    let weapon = call(&mut api, &mut app, m::MODEL_READ, json!({"tag": "pogo_unsc", "map": "court"}));
    let mode = format!("mode:{}", weapon["first_person"][0]["model"].as_str().unwrap());
    let checked = call(&mut api, &mut app, m::MODEL_CHECK, json!({"tag": mode}));
    assert_eq!(checked["group"], "mode");
    assert_eq!(checked["counts"]["error"], 0, "{checked}");

    let file = d.path("missing-animation.png");
    let (code, data) = refusal(api.call(&mut app, m::MODEL_RENDER, json!({
        "tag": "pogo_unsc", "view": "first_person", "hands": false,
        "animation": "first_person:idle", "out": file.display().to_string(),
    })));
    assert_eq!(code, code::REFUSED);
    assert_eq!(data["reason"], "no_animation_graph");
    assert!(!file.exists());
}

#[test]
fn pogo_on_a_map_the_kit_cannot_go_into_is_refused_by_name() {
    // The bare invented map has no player animation graphs to take the
    // weapon class from.
    let (_d, mut app, mut api) = court("pogo", &content_kit::fixture::fixture(0));
    let (c, data) = refusal(api.call(
        &mut app,
        m::MODEL_LIST,
        json!({"map": "court", "pogo": true, "group": "weap"}),
    ));
    assert_eq!(c, code::REFUSED);
    assert_eq!(data["reason"], "pogo_refused");
    // Without the kit it reads the map as it is: the fixture's rifle and
    // pistol, each resolving (no model, null references), and no kit.
    let r = call(&mut api, &mut app, m::MODEL_LIST, json!({"map": "court", "pogo": false, "group": "weap"}));
    let objects = r["objects"].as_array().unwrap();
    assert_eq!(objects.len(), 2, "{r}");
    for o in objects {
        assert_eq!(o.get("error"), None, "{o}");
        assert_eq!(o["model"], Value::Null, "{o}");
    }
    assert!(pogo_weapons(&r).is_empty(), "{r}");
    assert_eq!(r["pogo"], Value::Null);
}

/// `model.parts` lists the stick's render model's drawn parts, each with
/// its shader and how the preview draws it; an unknown tag is invalid.
#[test]
fn parts_lists_each_drawn_part_with_its_shader_and_how_the_preview_draws_it() {
    let (_d, mut app, mut api) = court("parts", &content_kit::fixture::kitted().bytes);
    let r = call(&mut api, &mut app, m::MODEL_PARTS, json!({"tag": "pogo_unsc", "map": "court"}));
    assert!(r["render_model"].is_string(), "{r}");
    let parts = r["parts"].as_array().unwrap();
    assert!(!parts.is_empty(), "{r}");
    for p in parts {
        assert!(matches!(p["preview"].as_str(), Some("opaque" | "transparent" | "see_through")), "{p}");
        assert!(p["shader"].is_string() || p.get("error").is_some(), "a shader or why not: {p}");
        assert!(p["region"].is_string() || p["region"].is_null());
    }
    // The stick draws: some part of it is solid.
    assert!(parts.iter().any(|p| p["preview"] == "opaque"), "{r}");
    let (c, _) = refusal(api.call(&mut app, m::MODEL_PARTS, json!({"tag": "no_such_thing"})));
    assert_eq!(c, code::INVALID_PARAMS);
}

#[test]
fn an_unknown_tag_or_view_is_invalid() {
    let (_d, mut app, mut api) = court("bad", &content_kit::fixture::kitted().bytes);
    let (c, _) = refusal(api.call(&mut app, m::MODEL_READ, json!({"tag": "no_such_thing", "map": "court"})));
    assert_eq!(c, code::INVALID_PARAMS);
    // Five weapons answer to their group: give one.
    let (c, _) = refusal(api.call(&mut app, m::MODEL_READ, json!({"tag": "weap"})));
    assert_eq!(c, code::INVALID_PARAMS);
    let (c, _) = refusal(api.call(&mut app, m::MODEL_RENDER, json!({"tag": "pogo_unsc", "view": "side"})));
    assert_eq!(c, code::INVALID_PARAMS);
}

/// The VR grip's Draft: the weapon's own model, side and top, with the
/// grip's marks over it, written by `bench.stage` with no game; an edit
/// changes the picture and the model stays.
#[test]
fn the_vr_grip_draft_draws_the_weapon_model_and_an_edit_changes_it() {
    let (d, mut app, mut api) = court("grip-draft", &with_first_person());
    app.dispatch(Action::OpenAsset { asset: "item:vr:7".into(), map: None });
    let doc = app.front_doc().expect("the grip's tab");
    let mut grip = app.vr_grip(doc).expect("a grip").draft.clone();
    grip.weapon = "pogo_unsc".into();
    grip.barrel.tip = Some([0.25, 0.0, 0.0]);
    app.vr_grip_mut(doc).unwrap().edit(grip.clone(), false);

    let mut draw = |name: &str| -> Option<(Value, Vec<u8>)> {
        let out = d.path(name);
        let r = api.call(
            &mut app,
            m::BENCH_STAGE,
            json!({"view": "draft", "tool": "vr_grip", "map": "court", "out": out.display().to_string()}),
        );
        let r = match r {
            Err(e) if e.code == code::NO_GPU => return None,
            Err(e) => panic!("{e}"),
            Ok(v) => v,
        };
        assert_eq!((r["view"].as_str(), r["started"].as_bool()), (Some("draft"), Some(false)));
        let bytes = std::fs::read(r["draft"]["path"].as_str().unwrap()).unwrap();
        Some((r["draft"].clone(), bytes))
    };
    let Some((first, before)) = draw("before.png") else { return };
    assert_eq!(&before[1..4], b"PNG");
    assert_eq!(first["width"], 960);
    assert_eq!(first["height"], 360);
    assert!(first["model_pixels"].as_u64().unwrap() > 0, "the weapon's model is in the pictures: {first}");
    assert_eq!(draw("again.png").unwrap().1, before);

    grip.grip.p[0] += 0.03;
    // `draw` holds the app and the api: the edit goes between two draws.
    app.vr_grip_mut(doc).unwrap().edit(grip.clone(), false);
    let out = d.path("after.png");
    let r = call(
        &mut api,
        &mut app,
        m::BENCH_STAGE,
        json!({"view": "draft", "tool": "vr_grip", "map": "court", "out": out.display().to_string()}),
    );
    assert_ne!(std::fs::read(&out).unwrap(), before, "an edit changes the picture");
    assert_eq!(r["draft"]["model_pixels"], first["model_pixels"], "the model is the same");
}

#[test]
fn standalone_mode_is_checkable_and_missing_pose_is_refused() {
    let (d, mut app, mut api) = court("fp-graph", &with_first_person());
    let weapon = call(
        &mut api,
        &mut app,
        m::MODEL_READ,
        json!({"tag":"pogo_unsc","map":"court"}),
    );
    let mode = format!(
        "mode:{}",
        weapon["first_person"][0]["model"].as_str().unwrap()
    );
    let r = call(&mut api, &mut app, m::MODEL_CHECK, json!({"tag":mode}));
    assert_eq!(r["group"], "mode");
    assert_eq!(r["counts"]["error"], 0);
    let r = call(
        &mut api,
        &mut app,
        m::CHECK_RUN,
        json!({"what":"models","target":mode}),
    );
    assert!(r["skipped"].as_array().unwrap().is_empty(), "{r}");
    assert_eq!(r["counts"]["error"], 0);
    let (code, data) = refusal(api.call(
        &mut app,
        m::MODEL_RENDER,
        json!({
            "tag":"pogo_unsc","view":"first_person","hands_model":mode,"animation":"idle","frame":0,
            "out": d.path("missing.png").display().to_string()
        }),
    ));
    assert_eq!(code, code::REFUSED);
    assert_eq!(data["reason"], "no_animation_graph");
}

/// A multiplayer game's Chief and Elite (representations 2 and 3) draw a
/// weapon's first-person entries 0 and 1, as the engine makes them in game
/// mode 2 (`weapon_model_index`), so the Elite's first person is read from
/// entry 1; the campaign's representations 0 and 1 are their own entries.
#[test]
fn a_multiplayer_representation_draws_the_entry_the_engine_gives_it() {
    assert_eq!([0, 1, 2, 3].map(super::weapon_entry), [0, 1, 0, 1]);
}

/// `model.parts` on the disc's containment door (04b_floodlab), the one
/// the Pose page's preview drew with a black slab: prints each part, its
/// shader, template and first-pass blend, and holds that the shield's own
/// shader (`...\shaders\door_tron_lg_containment_shield`) is left out of
/// the preview, not drawn solid.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_model_parts_of_the_containment_shield() {
    let disc = std::env::var_os("H2_DISC").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"),
        PathBuf::from,
    );
    let d = Dir::new("parts-disc");
    let mut app = App::new();
    app.set_data_root(d.path("data"));
    app.dispatch(Action::OpenSource(disc));
    let mut api = Api::new();
    let r = call(&mut api, &mut app, m::MODEL_PARTS, json!({"tag": "door_tron_lg_containment_shield", "map": "04b_floodlab"}));
    // The runner swallows what a passing test prints: the table goes to a
    // file too.
    let table = super::parts_table(&r);
    eprint!("{table}");
    let out = std::env::temp_dir().join("model-parts-containment-shield.txt");
    std::fs::write(&out, &table).unwrap();
    eprintln!("wrote {}", out.display());
    let shield: Vec<&Value> = r["parts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["shader_name"].as_str().is_some_and(|n| n.ends_with("shaders\\door_tron_lg_containment_shield")))
        .collect();
    assert!(!shield.is_empty(), "the shield's shader draws a part: {r}");
    assert!(shield.iter().all(|p| p["preview"] != "opaque"), "the shield is left out of the preview: {shield:?}");
}
