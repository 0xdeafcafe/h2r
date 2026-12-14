//! Incursion's scenario template (content/new-map/incursion.yaml,
//! docs/apps/studio/notes/2026-12-14-incursion-scenario.md): a start pad,
//! a play volume for live terrain patches and the base's tags the mode
//! draws on. Its places agree with each other. No disc.

use content_kit::stage::kit::{WORLD_MARGIN, world_box};
use map::FourCC;

use crate::build::{self, Request};
use crate::template::{Kind, Mode, Template, Volume, tag_key};
use crate::Error;

/// A lattice cell of live terrain (`world.patch.set`), world units.
const CELL: f32 = 32.0;
/// The relief one patch holds, world units.
const RELIEF: f32 = 128.0;

fn incursion() -> Template {
    Template::named("incursion").expect("the incursion template parses")
}

/// `[x min, x max, y min, y max]` of the pad and its top.
fn pad(t: &Template) -> ([f32; 4], f32) {
    let doc = t.structure.as_ref().expect("a structure");
    assert_eq!(doc.brushes.len(), 1, "the pad is the only brush");
    let b = doc.brushes[0].bounds();
    ([b[0][0], b[0][1], b[1][0], b[1][1]], b[2][1])
}

fn refusal(t: &Template) -> String {
    match t.check() {
        Err(Error::Template(why)) => why,
        other => panic!("not refused as a template: {other:?}"),
    }
}

#[test]
fn the_pad_is_the_only_structure_and_its_top_is_the_origin_plane() {
    let t = incursion();
    let (xy, top) = pad(&t);
    assert!(top.abs() < 1e-4, "the pad's top is at {top}");
    assert!(xy[0] < 0.0 && xy[1] > 0.0 && xy[2] < 0.0 && xy[3] > 0.0, "the pad is under the origin");
    assert!(xy[1] - xy[0] <= 16.0 && xy[3] - xy[2] <= 16.0, "a small pad: {xy:?}");
    assert!(t.pieces.is_empty() && t.crates().is_empty(), "no crates");
    let doc = t.structure.clone().unwrap();
    let built = blockout_build::build(&doc, &blockout_build::Starter::builtin().unwrap())
        .expect("the pad builds on the dev material alone");
    assert!(built.report.problems.is_empty(), "{:?}", built.report.problems);
    assert_eq!(built.report.structure_brushes, 1);
    assert_eq!(built.report.materials, ["dev"]);
}

#[test]
fn the_volume_is_on_the_lattice_and_holds_five_places_and_a_patch_of_relief() {
    let t = incursion();
    let v = t.volume.expect("a play volume");
    for a in 0..2 {
        for edge in [v.min[a], v.max[a]] {
            assert_eq!(edge % CELL, 0.0, "{edge} is on the lattice");
        }
    }
    // Five places of eight by six cells end to end from the pad, with room
    // for one to sit a place's depth to either side, and a cell of margin.
    let (long, deep) = (5.0 * 8.0 * CELL, 6.0 * CELL);
    assert!(v.min[0] <= -CELL && v.max[0] >= long + CELL, "x {} to {}", v.min[0], v.max[0]);
    assert!(v.min[1] <= -deep - CELL && v.max[1] >= deep + CELL, "y {} to {}", v.min[1], v.max[1]);
    // A patch whose lowest sample is the pad's plane has its 128 units of
    // relief and a vehicle's height of air; ground may also drop below it.
    assert!(v.max[2] >= RELIEF + 16.0, "z max {}", v.max[2]);
    assert!(v.min[2] <= -CELL, "z min {}", v.min[2]);
    // The pad is inside it.
    let (xy, top) = pad(&t);
    assert!(v.holds([xy[0], xy[2], top]) && v.holds([xy[1], xy[3], top]));
}

#[test]
fn the_world_box_of_the_built_pad_is_the_volume() {
    let t = incursion();
    let v = t.volume.unwrap();
    let doc = t.structure.clone().unwrap();
    let built = blockout_build::build(&doc, &blockout_build::Starter::builtin().unwrap()).unwrap();
    let faces = built.brushed.mesh.bounds();
    // Without the volume the world box is the pad's faces and a margin:
    // Havok's world would end 64 units past a 12.8 unit pad.
    let alone = world_box(faces, None).unwrap();
    assert!(alone[1] - alone[0] < 16.0 + 2.0 * WORLD_MARGIN, "{alone:?}");
    assert_eq!(world_box(faces, Some(v.bounds())).unwrap(), v.bounds());
}

#[test]
fn everyone_starts_on_the_pad() {
    let t = incursion();
    let (xy, top) = pad(&t);
    let on = |p: [f32; 3]| p[0] > xy[0] && p[0] < xy[1] && p[1] > xy[2] && p[1] < xy[3] && p[2] > top && p[2] < top + 0.2;
    let mp = &t.multiplayer;
    assert_eq!(mp.modes, [Mode::Slayer]);
    assert!(mp.flags.is_empty(), "no netgame flags");
    assert!(mp.spawns.len() >= 2, "slayer needs two spawns");
    for team in [0, 1] {
        assert!(mp.spawns.iter().any(|s| s.team == Some(team)), "a spawn of team {team}");
    }
    for s in &mp.spawns {
        assert!(on(s.at), "spawn {:?} is off the pad", s.at);
    }
    for it in &mp.items {
        assert!(on(it.at), "{} at {:?} is off the pad", it.tag, it.at);
    }
    // No two of them share a place.
    let mut places: Vec<[f32; 3]> = mp.spawns.iter().map(|s| s.at).collect();
    places.extend(mp.items.iter().map(|i| i.at));
    for (i, a) in places.iter().enumerate() {
        for b in &places[i + 1..] {
            let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
            assert!(d >= 1.0, "{a:?} and {b:?} are {d} apart");
        }
    }
    let c = &t.campaign;
    assert!(on(c.start.at) && on(c.ai.squad.at));
    for p in &c.ai.zone.firing_positions {
        assert!(on(*p), "firing position {p:?} is off the pad");
    }
}

#[test]
fn the_recipe_places_the_spawns_and_the_equipment_and_no_crate() {
    let t = incursion();
    let req = Request::new("Front", Kind::Multiplayer).unwrap();
    let r = build::recipe(&t, &req).unwrap();
    let count = |block: &str| r.place.iter().filter(|p| p.block == block).count();
    assert_eq!(count("crates"), 0);
    assert_eq!(count("starting_locations"), t.multiplayer.spawns.len());
    assert_eq!(count("netgame_flags"), 0);
    assert_eq!(count("netgame_equipment"), t.multiplayer.items.len());
    let req = Request::new("Front", Kind::Campaign).unwrap();
    let r = build::recipe(&t, &req).unwrap();
    assert_eq!(r.place.len(), 1, "the player's start");
}

#[test]
fn the_kept_tags_are_the_vehicles_the_sky_and_the_role_shaders() {
    let t = incursion();
    let mp = &t.multiplayer;
    let kept = t.kept(Kind::Multiplayer).unwrap();
    assert_eq!(kept.len(), mp.keep.len() + mp.roles.len(), "each once");
    let has = |group: &[u8; 4], end: &str| kept.iter().any(|k| k.group == FourCC(*group) && k.path.ends_with(end));
    assert!(has(b"vehi", "\\ghost"));
    assert!(has(b"vehi", "\\scorpion"));
    let sky = t.sky_for(Kind::Multiplayer).unwrap();
    assert_eq!(sky.group, FourCC(*b"sky "));
    assert!(sky.path.ends_with("\\coagulation"));
    assert!(!kept.contains(&sky), "the active sky is already a build root");
    assert!(t.sky_for(Kind::Campaign).is_none());
    // The Warthog is placed, so it is a root without being kept.
    assert!(mp.items.iter().any(|i| i.tag.ends_with("\\warthog")));
    assert!(!mp.keep.iter().any(|k| mp.items.iter().any(|i| &i.tag == k)), "a placed tag is not kept too");

    // Every role is one of the ground roles and names a kept shader.
    const ROLES: [&str; 7] =
        ["ground.grass", "ground.dirt", "ground.sand", "ground.snow", "ground.rock", "cliff.rock", "road.dirt"];
    assert!(!mp.roles.is_empty());
    for (role, path) in &mp.roles {
        assert!(ROLES.contains(&role.as_str()), "{role} is not a ground role");
        assert!(kept.iter().any(|k| k.group == FourCC(*b"shad") && &k.path == path), "{role}'s shader is kept");
        assert_eq!(mp.role(role), Some(path.as_str()));
    }
    assert!(mp.role("ground.grass").is_some());
    assert_eq!(mp.role("ground.snow"), None, "the base has no snow");

    // A campaign map keeps none: its base is another map.
    assert!(t.kept(Kind::Campaign).unwrap().is_empty());
}

#[test]
fn a_kept_tag_is_a_group_and_a_path_named_once() {
    let key = tag_key("keep", "sky:scenarios\\skies\\x").unwrap();
    assert_eq!((key.group, key.path.as_str()), (FourCC(*b"sky "), "scenarios\\skies\\x"));
    assert_eq!(tag_key("keep", "vehi:objects\\v").unwrap().group, FourCC(*b"vehi"));
    for bad in ["objects\\v", ":objects\\v", "vehic:objects\\v", "vehi:", "vehi:objects/v"] {
        assert!(matches!(tag_key("keep", bad), Err(Error::Template(_))), "{bad}");
    }

    let mut t = incursion();
    t.multiplayer.sky = Some("not/a/tag".into());
    assert!(refusal(&t).contains("sky"));

    let mut t = incursion();
    let twice = t.multiplayer.keep[0].clone();
    t.multiplayer.keep.push(twice);
    assert!(refusal(&t).contains("twice"));

    let mut t = incursion();
    t.multiplayer.keep.push("ghost".into());
    assert!(refusal(&t).contains("<group>:<path>"));

    let mut t = incursion();
    t.multiplayer.roles.insert("Ground Grass".into(), "shaders\\x".into());
    assert!(refusal(&t).contains("role"));

    // A role may draw with a shader `keep` names: it is kept once.
    let mut t = incursion();
    let before = t.kept(Kind::Multiplayer).unwrap().len();
    let path = t.multiplayer.roles["ground.grass"].clone();
    t.multiplayer.keep.push(format!("shad:{path}"));
    t.check().unwrap();
    assert_eq!(t.kept(Kind::Multiplayer).unwrap().len(), before);
}

#[test]
fn a_place_outside_the_volume_and_a_volume_that_is_no_box_are_refused() {
    let mut t = incursion();
    t.multiplayer.spawns[0].at = [-40.0, 0.0, 0.05];
    let why = refusal(&t);
    assert!(why.contains("multiplayer spawn 0") && why.contains("outside"), "{why}");

    let mut t = incursion();
    t.campaign.ai.squad.at[2] = 200.0;
    assert!(refusal(&t).contains("campaign squad"));

    let v = incursion().volume.unwrap();
    for (min, max, word) in [
        ([v.max[0], v.min[1], v.min[2]], v.max, "not under"),
        ([v.min[0], v.min[1], v.max[2]], v.max, "not under"),
        ([f32::NAN, v.min[1], v.min[2]], v.max, "finite"),
        (v.min, [2.0e4, v.max[1], v.max[2]], "finite"),
    ] {
        let mut t = incursion();
        t.volume = Some(Volume { min, max });
        let why = refusal(&t);
        assert!(why.contains("volume") && why.contains(word), "{why}");
    }
}

/// The other templates have no volume, keep nothing and name no role, and
/// their text in the build key (`build::build_key`) holds none of the three
/// fields: a map built from one keys and builds as it did without them.
#[test]
fn the_other_templates_have_no_volume_and_keep_nothing() {
    for (name, _) in crate::TEMPLATES {
        let t = Template::named(name).unwrap();
        let text = serde_json::to_string(&t).unwrap();
        let fields = ["\"volume\":", "\"keep\":", "\"roles\":"];
        if name == "incursion" {
            for f in fields {
                assert!(text.contains(f), "incursion's key holds {f}");
            }
            continue;
        }
        assert_eq!(t.volume, None, "{name}");
        assert!(t.multiplayer.keep.is_empty() && t.multiplayer.roles.is_empty(), "{name}");
        assert!(t.kept(Kind::Multiplayer).unwrap().is_empty(), "{name}");
        for f in fields {
            assert!(!text.contains(f), "{name}: the build key's template text holds {f}");
        }
    }
}
