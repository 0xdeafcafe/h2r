//! The template bank, its roles, `instantiate` and `check`.

use std::collections::BTreeSet;

use serde_json::json;

use super::*;

fn small() -> Template {
    serde_json::from_value(json!({
        "id": "t-small",
        "name": "Small",
        "kind": "region",
        "footprint": {"cells": [2, 1], "relief_wu": 4},
        "terrain": {
            "seed": 3,
            "base": 2,
            "features": [
                {"kind": "pad", "at": [10, 12], "radius": 5, "z": 3},
                {"kind": "hill", "at": [20, 8], "radius": 6, "height": 2},
                {"kind": "road", "points": [[0, 16], [60, 16]], "width": 4, "z": [3, 4]}
            ],
            "materials": {
                "flat": "role:ground.grass", "steep": "role:cliff.rock",
                "road": "role:road.dirt", "peak": "starter/human_wall", "peak_z": 9
            }
        },
        "sites": [{
            "id": "hut", "note": "a hut", "at": [30, 10],
            "materials": {"wall": "role:ground.rock", "floor": "dev", "trim": "dev", "rock": "dev"},
            "parts": [{"kind": "cover", "at": [0, 0], "length": 3, "height": 1.1}]
        }],
        "joins": [{"edge": "w", "at": [0, 16], "z": 3, "kind": "road"}]
    }))
    .unwrap()
}

#[test]
fn the_bank_loads_with_unique_ids() {
    let bank = load();
    assert_eq!(bank.len(), 25);
    let ids: BTreeSet<&str> = bank.iter().map(|(_, t)| t.id.as_str()).collect();
    assert_eq!(ids.len(), bank.len(), "ids are unique across the bank");
    let themes: BTreeSet<&str> = bank.iter().map(|(theme, _)| theme.as_str()).collect();
    assert_eq!(themes.len(), 5);
    assert!(bank.iter().all(|(_, t)| t.terrain.cells.is_empty()));
    assert!(first_message_line().starts_with("templates: 25 in the bank"));
}

#[test]
fn a_template_round_trips_through_json() {
    let t = small();
    let back: Template = serde_json::from_value(serde_json::to_value(&t).unwrap()).unwrap();
    assert_eq!(back, t);
    assert_eq!(t.sites[0].spec.at, [30.0, 10.0]);
}

#[test]
fn instantiate_moves_a_feature_a_site_and_a_height() {
    let t = small();
    let roles = roles_for("nowhere");
    let stamp = instantiate(&t, [2, -1], 5.0, &roles).unwrap();
    assert_eq!(stamp.terrain.cells, vec![[2, -1], [3, -1]]);
    let (dx, dy) = (64.0, -32.0);
    assert_eq!(stamp.terrain.base, 7.0);
    match &stamp.terrain.features[0] {
        Feature::Pad { at, z, .. } => {
            assert_eq!(*at, [10.0 + dx, 12.0 + dy]);
            assert_eq!(*z, 8.0);
        }
        f => panic!("{f:?}"),
    }
    match &stamp.terrain.features[1] {
        Feature::Hill { at, height, .. } => {
            assert_eq!(*at, [20.0 + dx, 8.0 + dy]);
            assert_eq!(*height, 2.0, "a hill's height is relative");
        }
        f => panic!("{f:?}"),
    }
    match &stamp.terrain.features[2] {
        Feature::Road { points, z, .. } => {
            assert_eq!(points[1], [60.0 + dx, 16.0 + dy]);
            assert_eq!(*z, Some([8.0, 9.0]));
        }
        f => panic!("{f:?}"),
    }
    assert_eq!(stamp.terrain.materials.peak_z, Some(14.0));
    assert_eq!(stamp.sites[0].0, "hut");
    assert_eq!(stamp.sites[0].1.at, [30.0 + dx, 10.0 + dy]);
    let m = &stamp.terrain.materials;
    assert_eq!(m.flat, roles.0["ground.grass"]);
    assert_eq!(m.steep, roles.0["cliff.rock"]);
    assert_eq!(m.road.as_deref(), Some(roles.0["road.dirt"].as_str()));
    assert_eq!(m.peak.as_deref(), Some("starter/human_wall"));
    assert_eq!(stamp.sites[0].1.materials.wall, roles.0["ground.rock"]);
    assert_eq!(stamp.sites[0].1.materials.floor, "dev");
}

#[test]
fn a_stamp_keeps_the_checked_relief_even_with_warp() {
    let mut t = small();
    t.terrain.features.clear();
    t.terrain.relief.warp = 0.4;
    t.terrain.relief.ridged = true;
    let build = |cell| {
        let stamp = instantiate(&t, cell, 0.0, &roles_for("")).unwrap();
        terrain::build(&stamp.terrain, "test", None).unwrap().patches
    };
    let original = build([0, 0]);
    let moved = build([37, -3]);
    for (a, b) in original.iter().zip(&moved) {
        assert_eq!(a.z0, b.z0);
        assert_eq!(a.heights, b.heights);
    }
    assert!(instantiate(&t, [i32::MAX, 0], 0.0, &roles_for("")).is_err());
}

#[test]
fn a_map_overrides_the_default_roles() {
    let plain = roles_for("somewhere");
    let coag = roles_for("scenarios\\multi\\coagulation\\coagulation");
    assert_eq!(coag.0["ground.grass"], "shad:scenarios\\shaders\\multi\\halo\\coagulation\\coag_ground");
    assert!(coag.0["cliff.rock"].ends_with("blood_cliffs"));
    assert!(coag.0["ground.rock"].ends_with("blood_cliffs"));
    assert_eq!(coag.0["road.dirt"], plain.0["road.dirt"]);
    assert_eq!(roles_for("Coagulation"), coag);
    for role in [
        "ground.grass", "ground.dirt", "ground.sand", "ground.snow", "ground.rock", "cliff.rock",
        "road.dirt",
    ] {
        assert!(plain.0.contains_key(role), "{role}");
    }
}

#[test]
fn incursion_uses_its_kept_shaders_and_defaults_for_missing_roles() {
    let roles = roles_for("scenarios\\multi\\incursion\\Incursion.map");
    let plain = roles_for("");
    let source = starter_map::Template::named("incursion").unwrap();
    for (role, path) in source.multiplayer.roles {
        assert_eq!(roles.0[&role], format!("shad:{path}"));
    }
    assert!(roles.0["ground.rock"].ends_with("coag_rocks"));
    assert_eq!(roles.0["ground.sand"], agent_proto::hot::BEACH_SAND);
    assert_eq!(roles.0["ground.snow"], plain.0["ground.snow"]);
    assert_eq!(roles.0["road.dirt"], plain.0["road.dirt"]);
}

#[test]
fn an_unknown_role_is_refused_naming_it() {
    let mut t = small();
    t.terrain.materials.flat = "role:ground.lava".to_owned();
    let e = instantiate(&t, [0, 0], 0.0, &roles_for("")).unwrap_err();
    assert!(e.contains("ground.lava"), "{e}");
    let c = check(&t, &roles_for(""));
    assert!(c.errors.iter().any(|e| e.contains("ground.lava")), "{:?}", c.errors);
}

#[test]
fn check_reports_a_site_outside_the_footprint() {
    let mut t = small();
    assert_eq!(check(&t, &roles_for("")).errors, Vec::<String>::new());
    t.sites[0].spec.at = [90.0, 10.0];
    let c = check(&t, &roles_for(""));
    assert!(
        c.errors.iter().any(|e| e.contains("sites.hut") && e.contains("outside the footprint")),
        "{:?}",
        c.errors
    );
    assert!(!c.ok());
}

#[test]
fn check_reports_a_feature_and_a_join_off_the_footprint() {
    let mut t = small();
    t.terrain.features.push(Feature::Hole { at: [-5.0, 4.0], radius: 2.0 });
    t.joins[0].edge = "e".to_owned();
    let c = check(&t, &roles_for(""));
    assert!(c.errors.iter().any(|e| e.contains("features[3]")), "{:?}", c.errors);
    assert!(c.errors.iter().any(|e| e.contains("not on the e edge")), "{:?}", c.errors);
    t.footprint.cells = [9, 9];
    let c = check(&t, &roles_for(""));
    assert!(c.errors.iter().any(|e| e.starts_with("footprint")), "{:?}", c.errors);
}

#[test]
fn check_collects_a_builders_error() {
    let mut t = small();
    t.sites[0].spec.parts.clear();
    let c = check(&t, &roles_for(""));
    assert!(c.errors.iter().any(|e| e.starts_with("sites.hut")), "{:?}", c.errors);
    assert!(c.terrain.is_some());
}

#[test]
fn every_template_in_the_bank_checks_clean() {
    let roles = roles_for("");
    let mut bad = Vec::new();
    for (theme, t) in load() {
        let c = check(&t, &roles);
        if !c.ok() {
            eprintln!("{theme}/{}: {:#?}", t.id, c.errors);
            bad.push(t.id.clone());
        }
        assert!(c.terrain.is_some() || !c.ok(), "{}", t.id);
    }
    assert!(bad.is_empty(), "templates with errors: {bad:?}");
}
