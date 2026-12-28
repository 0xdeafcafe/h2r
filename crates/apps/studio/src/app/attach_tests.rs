//! The groups of a model's parts, on models written the way the retail
//! vehicles are (invented names for the tags; the marker, region and
//! permutation words are the ones the rules read), and `model.attachments`
//! and `model.render {parts}` over `anim.*`'s invented stickman with two
//! guns to attach.

use std::path::PathBuf;

use map::FourCC;
use serde_json::{Value, json};
use studio_proto::{code, method as m};
use tags::defs::{self, Defs, Record, Val};

use super::*;
use crate::api::Api;
use crate::app::tag_tests;

fn gun(marker: &str, id: u32, name: &str) -> Attached {
    Attached {
        marker: marker.into(),
        child_marker: String::new(),
        object: TagId(id),
        name: name.into(),
    }
}

/// `base`, and `states` its looks when damaged (`-` hides it).
fn base(states: &[&str]) -> Vec<Choice> {
    vec![Choice {
        permutation: Some("base".into()),
        probability: 1.0,
        states: states.iter().map(|s| (*s != "-").then(|| (*s).to_owned())).collect(),
    }]
}

/// A four-wheeled truck: a gun on its turret or a bigger one, or neither;
/// a bumper that falls off, wheels and a windshield that break by
/// themselves, and a hull that is most of its health.
fn truck() -> Authored {
    let wheel = || base(&["blur", "minor", "destroyed"]);
    let regions = [
        ("bumper", base(&["medium", "-"])),
        ("hull", base(&["base", "medium", "destroyed"])),
        ("lb_wheel", wheel()),
        ("lf_wheel", wheel()),
        ("rb_wheel", wheel()),
        ("rf_wheel", wheel()),
        ("windshield", base(&["minor", "medium"])),
    ];
    let variant = |objects: Vec<Attached>| Variant {
        regions: regions.iter().map(|(r, c)| ((*r).to_owned(), c.clone())).collect(),
        objects,
    };
    let share = |region: &str| match region {
        "hull" => 0.5,
        "windshield" | "bumper" => 0.05,
        _ => 0.125,
    };
    Authored {
        regions: regions.iter().map(|(r, _)| ((*r).to_owned(), vec!["base".into(), "destroyed".into()])).collect(),
        variants: vec![
            variant(vec![gun("turret", 1, r"truck\chaingun")]),
            variant(Vec::new()),
            variant(vec![gun("turret", 2, r"truck\gauss")]),
        ],
        shares: regions.iter().map(|(r, _)| ((*r).to_owned(), share(r))).collect(),
    }
}

/// `name kind current [options]` of each group.
fn read(groups: &[Group]) -> Vec<String> {
    groups
        .iter()
        .map(|g| {
            let kind = if g.kind == Kind::Choice { "choice" } else { "switch" };
            format!("{} {kind} {} [{}]", g.name, g.current(), g.options().join(" "))
        })
        .collect()
}

fn asked(v: Value) -> serde_json::Map<String, Value> {
    v.as_object().unwrap().clone()
}

#[test]
fn a_turret_is_one_choice_and_the_wheels_one_switch() {
    let truck = truck();
    assert_eq!(
        read(&truck.groups(Some(0))),
        [
            "turret choice chaingun [chaingun gauss none]",
            "bumper switch on [on off]",
            "wheels switch on [on off]",
            "windshield switch on [on off]",
        ],
        "the hull is the body, no part that comes off"
    );
    assert_eq!(truck.groups(Some(1))[0].current(), "none", "a variant with neither gun");
    assert_eq!(truck.groups(Some(2))[0].current(), "gauss");
}

#[test]
fn guns_that_are_on_together_are_switches_beside_the_choice() {
    // A main gun with a second look, and side guns only one variant has.
    let tank = Authored {
        variants: vec![
            Variant {
                regions: Vec::new(),
                objects: vec![
                    gun("turret", 1, r"tank\mortar"),
                    gun("left_minigun", 2, r"tank\minigun"),
                    gun("right_minigun", 2, r"tank\minigun"),
                ],
            },
            Variant {
                regions: Vec::new(),
                objects: vec![gun("turret", 3, r"tank\mortar_mp")],
            },
        ],
        ..Authored::default()
    };
    assert_eq!(
        read(&tank.groups(Some(0))),
        ["turret choice mortar [mortar mortar_mp none]", "miniguns switch on [on off]"]
    );
    assert_eq!(
        read(&tank.groups(Some(1))),
        ["turret choice mortar_mp [mortar mortar_mp none]", "miniguns switch off [on off]"]
    );
}

#[test]
fn guns_at_two_markers_that_no_variant_has_together_replace_each_other() {
    let with = |objects: Vec<Attached>| Variant { regions: Vec::new(), objects };
    let truck = Authored {
        variants: vec![
            with(vec![gun("turret", 1, r"truck\chaingun")]),
            with(vec![gun("rack", 2, r"truck\rockets")]),
        ],
        ..Authored::default()
    };
    assert_eq!(read(&truck.groups(Some(1))), ["turret choice rockets [chaingun rockets none]"]);
}

#[test]
fn a_region_with_two_looks_undamaged_is_a_choice() {
    let two = |hidden: bool| {
        let mut choices = base(&["broken"]);
        choices.push(Choice {
            permutation: Some("tall".into()),
            probability: 0.5,
            states: Vec::new(),
        });
        if hidden {
            choices.push(Choice::default());
        }
        Authored {
            regions: vec![("crest".into(), vec!["base".into(), "broken".into(), "tall".into()])],
            variants: vec![Variant {
                regions: vec![("crest".into(), choices)],
                objects: Vec::new(),
            }],
            shares: BTreeMap::new(),
        }
    };
    assert_eq!(read(&two(false).groups(Some(0))), ["crest choice base [base tall]"]);
    assert_eq!(read(&two(true).groups(Some(0))), ["crest choice base [base tall none]"]);
}

#[test]
fn a_model_that_says_nothing_of_its_parts_has_no_group() {
    let plain = Authored {
        regions: vec![("body".into(), vec!["base".into()])],
        ..Authored::default()
    };
    assert!(plain.groups(None).is_empty());
}

#[test]
fn a_group_is_set_by_its_options_and_one_wheel_by_its_name() {
    let truck = truck();
    let mut groups = truck.groups(Some(0));
    choose(&mut groups, &asked(json!({"turret": "gauss", "wheels": "off", "lf_wheel": true, "windshield": false}))).unwrap();
    let (picks, objects) = drawn(&groups);
    assert_eq!(objects.iter().map(|o| o.object).collect::<Vec<_>>(), [TagId(2)], "one gun, not both");
    let pick = |region: &str| picks.iter().find(|(r, _)| r == region).map(|(_, p)| p.as_deref());
    assert_eq!(pick("lf_wheel"), Some(Some("base")));
    assert_eq!(pick("rf_wheel"), Some(None), "the others are off");
    assert_eq!(pick("windshield"), Some(None));
    assert_eq!(pick("hull"), None, "the body is the variant's");
    assert_eq!(groups[2].current(), "some");

    choose(&mut groups, &asked(json!({"turret": "none"}))).unwrap();
    assert!(drawn(&groups).1.is_empty());
    let why = choose(&mut groups, &asked(json!({"turret": "rockets"}))).unwrap_err();
    assert!(why.contains("chaingun, gauss, none"), "{why}");
    let why = choose(&mut groups, &asked(json!({"wings": "off"}))).unwrap_err();
    assert!(why.contains("turret, bumper, wheels, windshield"), "{why}");
    assert!(choose(&mut groups, &asked(json!({"wheels": "gauss"}))).is_err());
}

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-attach-{tag}-{}", std::process::id()));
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

/// The stickman with `chaingun` on its turret, and a variant `gauss` with
/// the other gun.
fn open(t: &Temp) -> (crate::App, Api) {
    let map = crate::api::anim::tests::anim_map_parts(true, true, &["chaingun", "gauss"], &|r: &mut Record, guns: &[TagId]| {
        let d = Defs::builtin().group(FourCC(*b"hlmt")).unwrap();
        let holds = |gun: TagId| {
            let mut o = defs::default_record(d.child("variants.objects").unwrap());
            o.set("parent_marker", Val::text("turret")).unwrap();
            o.set("object", Val::tag(FourCC(*b"bipd"), gun)).unwrap();
            Val::Block(vec![o])
        };
        let Some(Val::Block(variants)) = r.get_mut("variants") else {
            panic!("the fixture's variant");
        };
        let mut gauss = variants[0].clone();
        gauss.set("name", Val::text("gauss")).unwrap();
        gauss.set("objects", holds(guns[1])).unwrap();
        variants[0].set("objects", holds(guns[0])).unwrap();
        variants.push(gauss);
    });
    let (app, ..) = tag_tests::app_with_registry(&t.0, map, tags::registry::Registry::builtin());
    (app, Api::new())
}

const BIPED: &str = r"bipd:invented\stickman";

#[test]
fn the_groups_are_read_from_the_tags() {
    let t = Temp::new("read");
    let (mut app, mut api) = open(&t);
    let mut ask = |params: Value| api.call(&mut app, m::MODEL_ATTACHMENTS, params);
    let r = ask(json!({"tag": BIPED})).unwrap();
    let turret = &r["groups"][0];
    assert_eq!(turret["name"], "turret");
    assert_eq!(turret["kind"], "choice");
    assert_eq!(turret["options"], json!(["chaingun", "gauss", "none"]));
    assert_eq!(turret["current"], "chaingun");
    assert_eq!(turret["parts"][1]["object"], r"invented\gauss");
    let r = ask(json!({"tag": BIPED, "variant": "gauss"})).unwrap();
    assert_eq!(r["variant"], "gauss");
    assert_eq!(r["groups"][0]["current"], "gauss");
    assert_eq!(ask(json!({"tag": BIPED, "variant": "rockets"})).unwrap_err().code, code::INVALID_PARAMS);
}

#[test]
fn the_models_picture_has_what_the_look_carries() {
    let t = Temp::new("sample");
    let (mut app, mut api) = open(&t);
    let out = t.0.join("out").join("s.png").display().to_string();
    let mut draw = |more: Value| {
        let mut p = json!({"tag": BIPED, "shading": "shaded", "size": [64, 48], "out": out});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        api.call(&mut app, m::ANIM_SAMPLE, p).unwrap()
    };
    let at = |r: &Value| -> Vec<String> { r["fitted"].as_array().unwrap().iter().map(|f| f["marker"].as_str().unwrap().to_owned()).collect() };
    let own = draw(json!({}));
    assert_eq!(at(&own), ["turret"], "{}", own["notes"]);
    assert_eq!(at(&draw(json!({"variant": 1}))), ["turret"], "the other look's");
    let bare = draw(json!({"fitted": false}));
    assert!(at(&bare).is_empty());
    // It is no part of the model's own count, and it is drawn.
    assert_eq!(own["triangles"], bare["triangles"]);
    assert_ne!(own["covered"], bare["covered"]);

    assert!(app.model_view.state.fitted, "one picture's own choice is not kept");
}

#[test]
fn the_default_attachment_and_marker_show_in_the_thumbnail() {
    let t = Temp::new("thumb");
    let (app, _) = open(&t);
    let mut map = app.open_shown_map_edited().unwrap();
    let mut files = app.shown_raw_files().unwrap();
    let ctx = Context::read(&mut map).unwrap();
    let body = crate::app::tag_api::find_tag(app.shown_tags(), BIPED).unwrap();
    let mut notes = Vec::new();
    let pieces = object_at_rest(&mut map, &ctx, &mut files, body, None, &mut notes).unwrap();
    let [(body_piece, _), (child_piece, mount)] = pieces.as_slice() else {
        panic!("the body and its default child: {notes:?}");
    };
    let name = |piece: &Piece| ctx.catalog.get(piece.model.object).and_then(|tag| tag.name.as_deref()).unwrap();
    assert_eq!((name(body_piece), name(child_piece)), (r"invented\stickman", r"invented\chaingun"));
    let markers = preview::markers(&ctx, body_piece.mode).unwrap();
    let turret = markers.iter().find(|m| m.name == "turret").unwrap();
    assert_eq!(*mount, preview::marker_frame(body_piece, turret));
    let render = |map: &mut _, files: &mut _, pieces: &[_]| {
        crate::app::object_pictures::thumbnail_assembly(map, files, pieces, false, [64, 48]).unwrap()
    };
    assert_ne!(
        render(&mut map, &mut files, &pieces).rgba,
        render(&mut map, &mut files, &pieces[..1]).rgba,
        "the child changes the thumbnail"
    );
}

#[test]
fn a_render_draws_the_option_chosen() {
    let t = Temp::new("render");
    let (mut app, mut api) = open(&t);
    let out = t.0.join("out").join("p.png").display().to_string();
    let mut draw = |params: Value| {
        let mut p = params;
        p["tag"] = json!(BIPED);
        p["out"] = json!(out);
        p["size"] = json!([64, 48]);
        api.call(&mut app, m::MODEL_RENDER, p)
    };
    // What cannot be asked is refused on any machine.
    let e = draw(json!({"parts": {"turret": "rockets"}})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert!(e.message.contains("chaingun, gauss, none"), "{}", e.message);
    assert_eq!(draw(json!({"parts": {}, "view": "third_person"})).unwrap_err().code, code::INVALID_PARAMS);
    let own = match draw(json!({"parts": {}})) {
        Ok(r) => r,
        Err(e) if e.code == code::NO_GPU => return,
        Err(e) => panic!("{e}"),
    };
    let names = |r: &Value| -> Vec<String> {
        r["pieces"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(names(&own), [r"invented\stickman", r"invented\chaingun"], "{}", own["notes"]);
    let gauss = draw(json!({"parts": {"turret": "gauss"}})).unwrap();
    assert_eq!(names(&gauss), [r"invented\stickman", r"invented\gauss"]);
    assert_eq!(gauss["groups"][0]["current"], "gauss");
    let bare = draw(json!({"parts": {"turret": "none"}})).unwrap();
    assert_eq!(names(&bare), [r"invented\stickman"]);
    let default = draw(json!({})).unwrap();
    assert_eq!(names(&default), names(&own));
    assert!(default.get("groups").is_none());
    let other = draw(json!({"variant": "gauss"})).unwrap();
    assert_eq!(names(&other), names(&gauss));
}
