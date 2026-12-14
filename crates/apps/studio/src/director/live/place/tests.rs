use super::*;
use std::collections::BTreeSet;

#[test]
fn launch_plate_covers_the_grid_without_burying_spawns_or_adding_an_edge() {
    let p = canyon().unwrap();
    // The static pad spans ±6.4. Check every vertex out to ±6.5 across
    // the four patch seams, including the cells at the negative edges.
    let sample = |x: i32, y: i32| {
        let at = [x.div_euclid(64), y.div_euclid(64)];
        let patch = p.patches.iter().find(|patch| patch.at == at).unwrap();
        let c = x.rem_euclid(64) as usize;
        let r = y.rem_euclid(64) as usize;
        if x.abs().max(y.abs()) <= 13 {
            let cell = r * 64 + c;
            assert_eq!(patch.holes[cell / 8] & (1 << (cell % 8)), 0);
            assert_eq!(patch.materials[3], "starter/forerunner_floor");
            assert_eq!(patch.weights[4 * cell + 3], 255);
        }
        patch.z(c, r)
    };
    for x in -15i32..=15 {
        for y in -15i32..=15 {
            let z = sample(x, y);
            if x.abs().max(y.abs()) <= 13 {
                // A resting biped's origin is only 0.01 above the BSP.
                assert_eq!(z, 4. / crate::director::terrain::Z_UNITS);
                assert!(z < 0.01);
            }
            if x < 15 {
                assert!((sample(x + 1, y) - z).abs() <= 0.10);
            }
            if y < 15 {
                assert!((sample(x, y + 1) - z).abs() <= 0.10);
            }
        }
    }
}

#[test]
fn the_launch_ribs_frame_both_roads_and_leave_a_clear_view_of_the_crown() {
    let p = canyon().unwrap();
    for name in ["apron", "wash", "ridge", "plinth"] {
        let item = p
            .instances
            .iter()
            .find(|i| i.id == format!("live.0.{name}:0"))
            .unwrap();
        let mut flanks = [false; 2];
        for h in &item.hulls {
            for (face, &[a, b, c, d]) in h.faces.iter().zip(&h.planes) {
                for &[x, y, z] in &face.ring {
                    assert!((a * x + b * y + c * z - d).abs() < 0.002);
                    if name == "apron" {
                        flanks[usize::from(y > 0.)] = true;
                        assert!(x > 12. && y.abs() >= 4.);
                        assert!(z > 3.5 || y.abs() >= 6.);
                    }
                }
            }
        }
        if name == "apron" {
            assert!(flanks[0] && flanks[1]);
        }
    }
}

fn shared_port(a: &Place, b: &Place) {
    let col = (a.exit[0] / 32.) as i32;
    let edge = |p: &Place, c: i32, r: i32| -> Vec<f32> {
        let patch = p.patches.iter().find(|p| p.at == [c, r]).unwrap();
        (0..65)
            .map(|j| patch.z(if c == col { 0 } else { 64 }, j))
            .collect()
    };
    for row in -3..3 {
        assert_eq!(edge(a, col - 1, row), edge(b, col, row));
    }
}

#[test]
fn revising_a_destination_keeps_the_port_but_changes_both_approaches_and_the_landmark() {
    let origin = canyon().unwrap();
    let initial = build(1, &Design::default()).unwrap();
    let choice = Design {
        kind: Kind::Shore,
        side: Side::South,
        approach: Approach::Switchback,
        scale: Scale::Wide,
        exit: Exit::Pass,
    };
    let replacement = build(1, &choice).unwrap();
    shared_port(&origin, &initial);
    shared_port(&origin, &replacement);
    assert_eq!(initial.entry, replacement.entry);
    assert_eq!(initial.exit, replacement.exit);
    assert_ne!(initial.waypoints[10], replacement.waypoints[10]);
    assert_ne!(
        initial.report["alternative"][10],
        replacement.report["alternative"][10]
    );
    assert_ne!(initial.deck, replacement.deck);
    assert!(initial.instances.iter().any(|i| i.id.contains(".freight:")));
    assert!(
        replacement
            .instances
            .iter()
            .any(|i| i.id.contains(".pier:"))
    );
    assert!(
        initial
            .instances
            .iter()
            .filter(|i| i.id.contains(".vault."))
            .count()
            > replacement
                .instances
                .iter()
                .filter(|i| i.id.contains(".vault."))
                .count()
    );

    let mut previous = replacement;
    let mut cells = origin.patches.iter().map(|p| p.at).collect::<BTreeSet<_>>();
    let mut ids = origin
        .instances
        .iter()
        .map(|i| i.id.clone())
        .collect::<BTreeSet<_>>();
    for index in 1..=MAX_INDEX {
        if index > 1 {
            let next = build(
                index,
                &Design {
                    kind: Kind::Landing,
                    ..Design::default()
                },
            )
            .unwrap();
            shared_port(&previous, &next);
            previous = next;
        }
        assert_eq!(previous.gate.is_empty(), index == MAX_INDEX);
        assert_eq!(previous.arrivals.len(), 4);
        assert_eq!(previous.to_deck.first(), Some(&previous.yard));
        assert_eq!(previous.to_deck.last(), Some(&previous.deck));
        assert!(previous.patches.iter().all(|p| cells.insert(p.at)));
        assert!(previous.instances.iter().all(|i| ids.insert(i.id.clone())));
    }
    assert_eq!(cells.len(), 240);
    assert!(ids.len() <= 1024);
}

#[test]
fn only_reviewed_choices_and_reserved_slots_are_available() {
    for bad in [
        json!({"height":20}),
        json!({"kind":"unknown"}),
        json!({"side":[1,2]}),
        json!({"exit":"none"}),
    ] {
        assert!(serde_json::from_value::<Design>(bad).is_err());
    }
    let design: Design = serde_json::from_value(json!({})).unwrap();
    assert_eq!(design, Design::default());
    assert!(build(0, &design).is_err());
    assert!(build(MAX_INDEX + 1, &design).is_err());
}

#[test]
fn invalid_ground_and_obstructed_gates_are_rejected_before_publication() {
    let mut place = build(1, &Design::default()).unwrap();
    let alternative: Vec<Point> =
        serde_json::from_value(place.report["alternative"].clone()).unwrap();
    let height = &mut place.patches[0].heights[64];
    *height += 1;
    assert!(
        check::verify(&place, &alternative)
            .unwrap_err()
            .contains("seam")
    );
    place.patches[0].heights[64] -= 1;
    place.gate.clear();
    assert!(
        check::verify(&place, &alternative)
            .unwrap_err()
            .contains("blocked route")
    );
}

#[test]
fn mirrored_gate_leaves_match_their_collision_and_release_together() {
    let mut p = build(
        1,
        &Design {
            side: Side::South,
            ..Design::default()
        },
    )
    .unwrap();
    assert_eq!(p.gate.len(), 2);
    for leaf in &p.gate {
        let instance = p.instances.iter().find(|i| &i.id == leaf).unwrap();
        assert!(instance.hulls.len() > 1);
        for h in &instance.hulls {
            assert_eq!(h.faces.len(), h.planes.len());
            for (face, &[a, b, c, d]) in h.faces.iter().zip(&h.planes) {
                assert!(
                    face.ring
                        .iter()
                        .all(|&[x, y, z]| (a * x + b * y + c * z - d).abs() < 0.002)
                );
                let [p, q, r, ..] = face.ring[..] else {
                    panic!("degenerate panel")
                };
                let [u, v, w] = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
                let [x, y, z] = [r[0] - p[0], r[1] - p[1], r[2] - p[2]];
                assert!((v * z - w * y) * a + (w * x - u * z) * b + (u * y - v * x) * c > 0.);
            }
        }
    }
    let leaf = p.gate[0].clone();
    let h = &mut p.instances.iter_mut().find(|i| i.id == leaf).unwrap().hulls[0];
    h.planes[0][3] -= 1.;
    let alt: Vec<Point> = serde_json::from_value(p.report["alternative"].clone()).unwrap();
    assert!(
        check::verify(&p, &alt)
            .unwrap_err()
            .contains("convex collision")
    );
}

#[test]
fn native_corridor_crosses_a_patch_and_returns_above_a_separate_floor() {
    for (index, design) in [
        (1, Design::default()),
        (
            MAX_INDEX,
            Design {
                kind: Kind::Shore,
                side: Side::South,
                scale: Scale::Wide,
                ..Design::default()
            },
        ),
    ] {
        let p = build(index, &design).unwrap();
        let c = &p.report["checks"]["native_corridor"];
        assert_eq!(c["scope"], "offline");
        assert_eq!(c["sectors"], 5);
        assert_eq!(c["links"], 17);
        assert_ne!(c["surfaces"][0]["patch"], c["surfaces"][1]["patch"]);
        assert_eq!(c["seam_x"], json!(p.deck[0] - 52.));
        assert_eq!(c["outbound"], json!([0, 1, 2, 3]));
        assert_eq!(c["return"], json!([3, 2, 1, 0]));
        assert_eq!(c["below_sector"], 4);
        let point = |key: &str| serde_json::from_value::<Point>(c[key].clone()).unwrap();
        let (start, deck, below) = (point("start"), point("deck"), point("below"));
        assert!(start[0] < p.deck[0] - 52.);
        assert_eq!(deck[..2], below[..2]);
        assert!(deck[2] >= DECK && deck[2] < DECK + 0.12);
        assert!((below[2] - (BED + 0.03)).abs() < 0.002);
    }
}

#[test]
fn native_corridor_requires_real_support_and_headroom_even_with_unchanged_markers() {
    let mut p = build(1, &Design::default()).unwrap();
    // West copy of the seam at x=288, y=23 in the first destination.
    let patch = p.patches.iter().position(|p| p.at == [8, 0]).unwrap();
    let sample = 46 * 65 + 64;
    p.patches[patch].heights[sample] -= 1;
    assert!(native::verify(&p).unwrap_err().contains("foundation"));
    p.patches[patch].heights[sample] += 1;

    let walk = p
        .instances
        .iter()
        .position(|i| i.id == "live.1.walk:0")
        .unwrap();
    let mut ceiling = p.instances[walk].clone();
    ceiling.id = "obstruction".into();
    crate::director::expedition::crossing::place_on_chord(
        std::slice::from_mut(&mut ceiling),
        [0., 0., 1.],
        [0.; 2],
    );
    p.instances.push(ceiling);
    assert!(native::verify(&p).unwrap_err().contains("obstruction"));
    p.instances.pop();
    p.instances.remove(walk);
    assert!(native::verify(&p).unwrap_err().contains("missing support"));
}
