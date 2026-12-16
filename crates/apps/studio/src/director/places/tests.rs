//! The place banks and the clear check.

use serde_json::json;

use super::*;
use crate::director::terrain::Feature;

fn player(id: u8, alive: bool, pos: Option<[f32; 3]>) -> PlayerObs {
    serde_json::from_value(json!({
        "id": id, "alive": alive, "hp": 1.0, "shield": 1.0, "zone": 1, "zone_wu": 5.0,
        "base_wu": 50.0, "vehicle": null, "weapon": null, "speed": 0.0, "hit_10s": 0.0,
        "deaths": 0, "since_death": 0, "idle": 0, "look_zone": null, "look_at": "away",
        "pos": pos,
    }))
    .unwrap()
}

fn one_cell() -> Spec {
    serde_json::from_value(json!({"cells": [[0, 0]]})).unwrap()
}

#[test]
fn every_built_in_bank_parses_and_validates() {
    let banks = load();
    assert!(!banks.is_empty());
    for (map, places) in &banks {
        assert!(!map.is_empty());
        assert!(!places.is_empty(), "{map}");
        for p in places {
            p.check().unwrap_or_else(|e| panic!("{map}: {e}"));
            // Opened on flat ground, a place applies: it builds no wall
            // `terrain::run` would refuse.
            if !p.spec.allow_walls {
                let built = crate::director::terrain::build(&p.spec, &p.id, None).unwrap();
                assert_eq!(built.wall, None, "{map}: {}", p.id);
            }
        }
    }
}

#[test]
fn coagulation_has_the_knoll() {
    let places = for_map("Coagulation");
    assert_eq!(places.len(), 1);
    let knoll = &places[0];
    assert_eq!(knoll.id, "knoll");
    assert_eq!(knoll.cells(), 2);
    assert_eq!(knoll.spec.seed, 2004);
    assert_eq!(knoll.spec.cells, vec![[2, -4], [3, -4]]);
    assert_eq!(knoll.spec.base, 1.2);
    assert_eq!(knoll.spec.relief.octaves, 4);
    assert_eq!(knoll.spec.features.len(), 3);
    assert!(matches!(knoll.spec.features[2], Feature::Ramp { .. }));
    assert_eq!(knoll.spec.materials.steep_deg, 32.0);
    assert!(knoll.spec.materials.flat.ends_with("coag_ground"));
    assert!(knoll.note.len() <= 120);
}

#[test]
fn a_map_is_found_without_case_and_by_its_last_path_part() {
    assert_eq!(for_map("COAGULATION").len(), 1);
    assert_eq!(for_map("scenarios\\multi\\coagulation\\coagulation").len(), 1);
    assert!(for_map("lockout").is_empty());
    assert!(for_map("").is_empty());
}

#[test]
fn a_bank_with_a_bad_place_is_refused() {
    let spec = json!({"cells": [[0, 0]]});
    for (id, note) in [
        ("", "x"),
        ("Upper", "x"),
        ("has space", "x"),
        (&"a".repeat(33), "x"),
    ] {
        let text = json!({"map": "m", "places": [{"id": id, "note": note, "spec": spec}]});
        assert!(parse(&text.to_string()).is_err(), "{id}");
    }
    let long = "n".repeat(121);
    let text = json!({"map": "m", "places": [{"id": "a", "note": long, "spec": spec}]});
    assert!(parse(&text.to_string()).is_err());
    let text = json!({"map": "m", "places": [{"id": "a", "note": "x", "spec": {"cells": []}}]});
    assert!(parse(&text.to_string()).is_err());
    let twice = json!({"map": "m", "places": [
        {"id": "a", "note": "x", "spec": spec}, {"id": "a", "note": "y", "spec": spec}]});
    assert!(parse(&twice.to_string()).is_err());
    let ok = json!({"map": "m", "places": [{"id": "a-1", "note": "x", "spec": spec}]});
    assert_eq!(parse(&ok.to_string()).unwrap().1.len(), 1);
}

#[test]
fn the_line_names_the_place_and_never_the_spec() {
    let p = &for_map("coagulation")[0];
    assert_eq!(line(p, false), format!("knoll: {} (2 cells, closed)", p.note));
    assert!(line(p, true).ends_with("(2 cells, open)"));
    assert!(!line(p, true).contains("2004"));
}

#[test]
fn distance_is_measured_in_xy_to_the_cell_squares() {
    let s = one_cell();
    assert_eq!(distance(&s, 16.0, 16.0), 0.0);
    assert_eq!(distance(&s, 40.0, 16.0), 8.0);
    assert_eq!(distance(&s, -3.0, -4.0), 5.0);
    let two: Spec = serde_json::from_value(json!({"cells": [[0, 0], [5, 0]]})).unwrap();
    assert_eq!(distance(&two, 150.0, 10.0), 10.0);
}

#[test]
fn clear_refuses_a_live_player_inside_the_range_only() {
    let s = one_cell();
    let near = player(0, true, Some([40.0, 16.0, 0.0]));
    let far = player(1, true, Some([100.0, 16.0, 0.0]));
    assert!(clear(std::slice::from_ref(&far), &s, 12.0).is_ok());
    assert!(clear(&[far.clone(), near.clone()], &s, 12.0).is_err());
    // The range is inclusive: 8 wu away is within 8.
    assert!(clear(std::slice::from_ref(&near), &s, 8.0).is_err());
    assert!(clear(std::slice::from_ref(&near), &s, 7.9).is_ok());
    // A dead player does not count, whatever they stand on.
    let dead = player(2, false, Some([16.0, 16.0, 0.0]));
    assert!(clear(&[dead, far.clone()], &s, 12.0).is_ok());
    let dead_unknown = player(3, false, None);
    assert!(clear(&[dead_unknown], &s, 12.0).is_ok());
}

#[test]
fn clear_refuses_a_live_player_with_no_position_in_a_short_reason() {
    let s = one_cell();
    let why = clear(&[player(2, true, None)], &s, 12.0).unwrap_err();
    assert!(why.contains("player 2"), "{why}");
    assert!(why.len() <= 120);
    let near = clear(&[player(0, true, Some([0.0, 0.0, 0.0]))], &s, 12.0).unwrap_err();
    assert!(near.len() <= 120, "{near}");
}
