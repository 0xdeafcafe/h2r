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
        shape: None,
        environment: None,
        section: None,
        biome: None,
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
        let (crew, defender) = (point("crew"), point("defender"));
        assert_eq!(crew[..2], [p.deck[0] - 16.5, p.deck[1]]);
        assert!((crew[2] - 7.0625).abs() < 0.002);
        assert_eq!(defender, [p.deck[0] - 2., p.deck[1], DECK]);
        let blocked = |posts| {
            p.instances
                .iter()
                .flat_map(|i| &i.hulls)
                .any(|h| pathfind::incursion::obscures_posts(&h.planes, posts))
        };
        assert!(blocked([start, deck]));
        for (i, post) in pathfind::incursion::defenders(defender).into_iter().enumerate() {
            let from = if pathfind::incursion::defender_surface(i) == 4 { below } else { crew };
            assert!(!blocked([from, post]));
            assert!(!blocked([post, from]));
        }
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
    crate::director::site::place_on_chord(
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

#[test]
fn legacy_design_wire_format_and_shape_domain() {
    let legacy = json!({"kind":"freight","side":"north","approach":"split","scale":"compact","exit":"tunnel"});
    let design: Design = serde_json::from_value(legacy.clone()).unwrap();
    assert_eq!(design.shape, None);
    assert_eq!(design.section, None);
    assert_eq!(json!(design), legacy);
    for shape in [
        json!([0, 0, 0, 0, 0, 0, 0]),
        json!([0, 0, 0, 0, -1, 0, 0, 0]),
        json!([0, 0, 0, 0, 0, 0, 0, 256]),
    ] {
        assert!(serde_json::from_value::<Design>(json!({"shape":shape})).is_err());
    }
}

#[test]
fn tunnel_section_requires_three_bytes_and_a_shaped_nonterminal_tunnel() {
    let design = Design {
        shape: Some([128; 8]),
        section: Some([0, 128, 255]),
        ..Design::default()
    };
    let wire = json!(design);
    assert_eq!(wire["section"], json!([0, 128, 255]));
    assert_eq!(
        serde_json::from_value::<Design>(wire.clone()).unwrap(),
        design
    );
    for section in [
        json!([0, 1]),
        json!([0, 1, 2, 3]),
        json!([-1, 1, 2]),
        json!([0, 1, 256]),
    ] {
        let mut bad = wire.clone();
        bad["section"] = section;
        assert!(serde_json::from_value::<Design>(bad).is_err());
    }
    for (index, bad) in [
        (
            1,
            Design {
                shape: None,
                ..design
            },
        ),
        (
            1,
            Design {
                exit: Exit::Pass,
                ..design
            },
        ),
        (MAX_INDEX, design),
    ] {
        assert!(build(index, &bad).unwrap_err().contains("section requires"));
    }
}

#[test]
fn fork_controls_move_distinct_roads_grades_and_skyline_breaks() {
    let layout = |shape| {
        Layout::destination(
            1,
            Design {
                shape: Some(shape),
                ..Design::default()
            },
        )
    };
    let base = layout([0; 8]);
    let vary = |axis: usize| {
        let mut shape = [0; 8];
        shape[axis] = 255;
        layout(shape)
    };
    let inner = base.line(44., false);
    let rim = base.line(44., true);
    assert_eq!(vary(0).line(44., false), inner);
    assert_eq!(vary(1).line(44., true), rim);
    assert!(vary(0).line(44., true)[1] < rim[1] - 8.);
    assert!(vary(1).line(44., false)[1] > inner[1] + 3.);
    for alt in [false, true] {
        assert_ne!(vary(2).line(24., alt)[1], base.line(24., alt)[1]);
        assert_eq!(vary(2).line(44., alt), base.line(44., alt));
        assert_eq!(vary(3).line(44., alt)[..2], base.line(44., alt)[..2]);
    }
    assert!(vary(3).line(44., true)[2] > rim[2] + 1.);
    assert!(vary(3).line(44., false)[2] < inner[2] - 0.9);
    for axis in [4, 5] {
        let other = vary(axis);
        assert!((32..160).any(|x| {
            (base.ground_height(x as f32, 90.) - other.ground_height(x as f32, 90.)).abs() > 5.
        }));
    }
}

#[test]
fn shaped_journey_checks_extremes_joins_and_reversible_cuts() {
    let mut previous = canyon().unwrap();
    for (index, shape, kind, side, approach, scale) in [
        (
            1,
            [0; 8],
            Kind::Freight,
            Side::North,
            Approach::Split,
            Scale::Compact,
        ),
        (
            2,
            [255; 8],
            Kind::Shore,
            Side::South,
            Approach::Switchback,
            Scale::Wide,
        ),
        (
            3,
            [0, 0, 255, 255, 255, 0, 128, 85],
            Kind::Landing,
            Side::North,
            Approach::Split,
            Scale::Wide,
        ),
        (
            4,
            [255, 255, 0, 255, 0, 255, 127, 170],
            Kind::Freight,
            Side::South,
            Approach::Split,
            Scale::Compact,
        ),
    ] {
        let design = Design {
            shape: Some(shape),
            kind,
            side,
            approach,
            scale,
            ..Design::default()
        };
        let mut place = build(index, &design).unwrap_or_else(|e| panic!("{design:?}: {e}"));
        seam(&previous, &place).unwrap();
        assert!(seam(&place, &previous).is_err());
        let edge = &mut place.patches[0].heights[0];
        *edge += 1;
        assert!(seam(&previous, &place).is_err());
        place.patches[0].heights[0] -= 1;
        let checks = &place.report["checks"];
        assert_eq!(checks["exit_sealed"], index < MAX_INDEX);
        assert_eq!(checks["native_corridor"]["return"], json!([3, 2, 1, 0]));
        let grade = checks["max_grade_deg"].as_f64().unwrap();
        assert!(grade > 0. && grade <= 15.);
        if scale == Scale::Compact {
            let cut = &checks["veranda_walk"];
            assert_eq!(cut["reversible"], true);
            assert_eq!(cut["waypoints"][0], cut["dismount"]);
            assert_eq!(
                cut["waypoints"].as_array().unwrap().last().unwrap(),
                &json!(place.to_deck[1])
            );
            assert_eq!(cut["reveal"][0], place.yard[0] - 20.);
        } else {
            assert!(checks.get("veranda_walk").is_none());
        }
        if shape[6] >= 128 {
            let crossing = &checks["crosslink"];
            assert_eq!(crossing["reversible"], true);
            assert!(crossing["max_grade_deg"].as_f64().unwrap() <= 15.);
            let walk: Vec<Point> = serde_json::from_value(crossing["waypoints"].clone()).unwrap();
            let mut ends = [place.waypoints[13], place.alternative[13]];
            ends.sort_by(|a, b| b[2].total_cmp(&a[2]));
            for (p, end) in [walk[0], *walk.last().unwrap()].into_iter().zip(ends) {
                assert_eq!(p[..2], end[..2]);
                assert!((p[2] - end[2]).abs() < 0.002);
            }
            assert!(
                walk.windows(2)
                    .all(|p| p[0][0] == p[1][0] && (p[0][1] - p[1][1]).abs() <= 0.5)
            );
        } else {
            assert!(checks.get("crosslink").is_none());
        }
        previous = place;
    }
}

#[test]
fn shore_channel_respects_the_outside_wheel_on_the_compact_bend() {
    for (index, side, shape) in [
        (1, Side::North, [170, 128, 85, 255, 85, 255, 128, 85]),
        (MAX_INDEX, Side::South, [255; 8]),
    ] {
        let design = Design {
            kind: Kind::Shore,
            side,
            approach: Approach::Switchback,
            shape: Some(shape),
            ..Design::default()
        };
        let place = build(index, &design).unwrap();
        assert_eq!(place.report["checks"]["veranda_walk"]["reversible"], true);
    }
}

#[test]
fn veranda_requires_a_real_blind_turn_and_an_unbroken_floor() {
    let design = Design {
        shape: Some([34, 91, 83, 148, 172, 41, 170, 189]),
        side: Side::South,
        approach: Approach::Switchback,
        ..Design::default()
    };
    let mut place = build(1, &design).unwrap();
    let wide = Layout::destination(
        1,
        Design {
            scale: Scale::Wide,
            ..design
        },
    );
    assert!(place.waypoints[17][1] > wide.line(68., false)[1] + 8.);
    assert_eq!(place.waypoints[13], wide.line(52., false));
    // Break the floor inside the elbow, away from either vehicle line.
    let patch = place.patches.iter().position(|p| p.at == [9, 0]).unwrap();
    let tread = 18 * 65 + 8;
    place.patches[patch].heights[tread] += 256;
    let err = check::verify(&place, &place.alternative).unwrap_err();
    assert!(err.contains("veranda to ramp: route grade"), "{err}");
    place.patches[patch].heights[tread] -= 256;
    place
        .instances
        .retain(|i| !i.id.starts_with("live.1.veranda:"));
    let err = check::verify(&place, &place.alternative).unwrap_err();
    assert!(err.contains("exposes the yard"), "{err}");
}

#[test]
fn link_bit_cuts_real_rock_and_a_broken_tread_refuses_the_place() {
    let mut design = Design {
        shape: Some([0, 0, 0, 255, 0, 0, 127, 255]),
        ..Design::default()
    };
    let closed = Layout::destination(1, design);
    let mut shape = design.shape.unwrap();
    shape[6] = 255;
    design.shape = Some(shape);
    let open = Layout::destination(1, design);
    let x = ground::CROSSING;
    assert!(closed.ground_height(x, -10.) > open.ground_height(x, -10.) + 3.);
    let mut place = open.solve().unwrap();
    // Single interior vertex on the foot cut. Both drives and all patch
    // seams remain intact, so the crosslink check must catch this.
    let patch = place.patches.iter_mut().find(|p| p.at == [8, -1]).unwrap();
    patch.heights[44 * 65 + 40] += 256;
    let err = check::verify(&place, &place.alternative).unwrap_err();
    assert!(err.contains("crosslink to wash: route grade"), "{err}");
}

#[test]
fn compact_forks_close_the_outer_bank_without_moving_wheel_tracks() {
    for side in [Side::North, Side::South] {
        let layout = |scale| {
            Layout::destination(
                1,
                Design {
                    side,
                    scale,
                    shape: Some([128; 8]),
                    ..Design::default()
                },
            )
        };
        let (tight, open) = (layout(Scale::Compact), layout(Scale::Wide));
        let rim = tight.line(48., true)[1];
        let outside = rim - tight.side() * 15.;
        assert!(tight.ground_height(48., outside) > open.ground_height(48., outside) + 8.);
        for alt in [true, false] {
            let y = tight.line(48., alt)[1];
            for dy in [-1., 0., 1.] {
                let delta = tight.ground_height(48., y + dy) - open.ground_height(48., y + dy);
                assert!(delta.abs() < 1e-4);
            }
        }
    }
}

#[test]
fn procedural_sites_bind_distinct_reversible_paths_on_either_bank() {
    for (environment, kind, height) in [
        (Environment::Gorge, Kind::Freight, -0.5),
        (Environment::Island, Kind::Shore, 11.),
        (Environment::Seafront, Kind::Shore, 11.),
        (Environment::Ridge, Kind::Landing, 11.),
    ] {
        for (index, side, byte) in [(1, Side::North, 0), (4, Side::South, 255)] {
            let design = Design {
                environment: Some(environment),
                kind,
                side,
                shape: Some([byte; 8]),
                ..Default::default()
            };
            let site = build(index, &design).unwrap_or_else(|e| panic!("{design:?}: {e}"));
            let route = site.route.as_ref().unwrap();
            assert_eq!(site.deck[2], height);
            assert_eq!(route.outbound, site.to_deck);
            assert_eq!(route.back.first(), Some(&site.deck));
            assert_eq!(route.back.last(), Some(&site.yard));
            assert_ne!(route.back[1], route.outbound[route.outbound.len() - 2]);
            assert_eq!(route.intel.last(), Some(&site.stores_point()));
            assert_eq!(!route.drive.is_empty(), environment.is_coast());
            let checks = &site.report["checks"];
            assert!(checks["native_corridor"]["walk"].is_object());
            assert!(checks["max_walk_grade_deg"].is_number());
            if environment == Environment::Island {
                let sides = usize::from(super::ground::island_sides([byte; 8]));
                assert_eq!(site.patches.len(), 48 + sides * sides);
                let joined = super::ground::peninsula([byte; 8]);
                assert_eq!(checks["sea_drive"]["via"], if joined { "causeway" } else { "seafront" });
                let wet = checks["sea_drive"]["minimum_wet_metres"].as_f64().unwrap();
                assert!((798. ..=805.).contains(&wet), "{wet}");
                let saddle = agent_proto::hot::ISLAND_V - 3.;
                assert_eq!(checks["sea_drive"]["waypoints"][3][1], site.yard[1].signum() * saddle);
                assert!(checks["sea_drive"]["max_grade_deg"].as_f64().unwrap() <= 15.);
                let turn = &checks["sea_drive"]["turnaround"];
                assert_eq!(turn["reverse_to"], 1);
                assert_eq!(turn["waypoints"][0], checks["sea_drive"]["waypoints"][3]);
                assert!(turn["max_grade_deg"].as_f64().unwrap() <= 15.);
                let [x, y, z]: Point = serde_json::from_value(turn["waypoints"][4].clone()).unwrap();
                let walk = &checks["lookout_walk"];
                assert_eq!(walk["waypoints"][0], checks["sea_drive"]["waypoints"][3]);
                assert_eq!(walk["reversible"], true);
                assert!(walk["max_grade_deg"].as_f64().unwrap() <= 15.);
                let mut cut = site;
                // A post beside the arrival line only catches the return.
                let post = crate::director::site::Hull {
                    faces: vec![],
                    planes: vec![
                        [1., 0., 0., x + 0.1], [-1., 0., 0., -x + 0.1],
                        [0., 1., 0., y + 0.1], [0., -1., 0., -y + 0.1],
                        [0., 0., 1., z + 1.], [0., 0., -1., -z],
                    ],
                };
                cut.instances.push(crate::director::site::Instance {
                    id: format!("live.{index}.test_post:0"),
                    hulls: vec![post],
                });
                let why = check::verify(&cut, &cut.alternative).unwrap_err();
                assert!(why.contains("island turnaround"), "{why}");
                cut.instances.pop();
                cut.instances.retain(|i| !i.id.ends_with(".island_access:0"));
                assert!(check::verify(&cut, &cut.alternative).unwrap_err().contains("up to lookout"));
            } else {
                assert_eq!(site.patches.len(), 48);
                assert!(checks.get("sea_drive").is_none());
                assert!(checks.get("lookout_walk").is_none());
            }
        }
    }
}

#[test]
fn a_peninsula_joins_the_same_island_by_a_dry_causeway_both_ways() {
    for (index, side) in [(1, Side::North), (4, Side::South)] {
        for (grassy, size) in [(0, 0), (128, 128), (0, 255)] {
            let mut shape = [90, grassy, 40, size, 170, 60, 30, 200];
            let island = Design {
                environment: Some(Environment::Island),
                kind: Kind::Shore,
                side,
                shape: Some(shape),
                ..Default::default()
            };
            shape[1] |= 64;
            let design = Design { shape: Some(shape), ..island };
            let open = build(index, &island).unwrap_or_else(|e| panic!("{island:?}: {e}"));
            let joined = build(index, &design).unwrap_or_else(|e| panic!("{design:?}: {e}"));
            // The same island landmass and no patch spent on the join.
            // Byte 1 also leans the mainland skyline, so compare offshore.
            assert_eq!(joined.patches.len(), open.patches.len());
            let offshore = |p: &&crate::director::terrain::Patch| !(-3..3).contains(&p.at[1]);
            assert!(
                joined.patches.iter().filter(offshore).zip(open.patches.iter().filter(offshore))
                    .all(|(a, b)| a.at == b.at && a.z0 == b.z0 && a.heights == b.heights)
            );
            let drive = &joined.report["checks"]["sea_drive"];
            assert_eq!(drive["via"], "causeway", "{design:?}");
            assert_eq!(open.report["checks"]["sea_drive"]["via"], "seafront");
            let spit = &drive["causeway"];
            assert_eq!(spit["reversible"], true);
            assert!(spit["lowest_crown"].as_f64().unwrap() > f64::from(agent_proto::hot::SEA_LEVEL) + 0.2);
            assert!(spit["max_grade_deg"].as_f64().unwrap() <= 15.);
            let stones: usize = joined
                .instances
                .iter()
                .filter(|i| i.id.contains(".causeway_stones:"))
                .map(|i| i.hulls.len())
                .sum();
            // A few clusters, not a kerb of evenly spaced boulders.
            assert!((15..=30).contains(&stones), "{stones} stones");
            // The drive follows an S, well off the straight crossing.
            let line: Vec<Point> = serde_json::from_value(spit["waypoints"].clone()).unwrap();
            let [a, b] = [line[1], line[line.len() - 2]];
            let l = (b[0] - a[0]).hypot(b[1] - a[1]);
            let swing = line.iter().map(|p| ((p[0] - a[0]) * (b[1] - a[1]) - (p[1] - a[1]) * (b[0] - a[0])).abs() / l);
            assert!(swing.fold(0f32, f32::max) > 5., "a straight causeway");
            // A boulder rolled onto the crown halfway across stops the drive.
            let [x, y, _]: Point = serde_json::from_value(drive["waypoints"][1].clone()).unwrap();
            let [u, v, _]: Point = serde_json::from_value(drive["waypoints"][2].clone()).unwrap();
            let [cx, cy] = [(x + u) * 0.5, (y + v) * 0.5];
            let mut cut = joined;
            cut.instances.push(crate::director::site::Instance {
                id: format!("live.{index}.test_boulder:0"),
                hulls: vec![crate::director::site::Hull {
                    faces: vec![],
                    planes: vec![
                        [1., 0., 0., cx + 0.5], [-1., 0., 0., -cx + 0.5],
                        [0., 1., 0., cy + 0.5], [0., -1., 0., -cy + 0.5],
                        [0., 0., 1., 2.], [0., 0., -1., 1.],
                    ],
                }],
            });
            let why = check::verify(&cut, &cut.alternative).unwrap_err();
            assert!(why.contains("causeway out"), "{why}");
        }
    }
}

#[test]
fn larger_islands_hold_a_level_camp_with_cover_and_a_trail_and_a_peninsula_guards_its_causeway() {
    use pathfind::incursion::{CAMP_Z, CROSSING_POST, beach_posts, camp_posts};
    let block = |id: String, [x, y, z]: Point| crate::director::site::Instance {
        id,
        hulls: vec![crate::director::site::Hull {
            faces: vec![],
            planes: vec![
                [1., 0., 0., x + 0.5], [-1., 0., 0., -x + 0.5],
                [0., 1., 0., y + 0.5], [0., -1., 0., -y + 0.5],
                [0., 0., 1., z + 2.], [0., 0., -1., -z],
            ],
        }],
    };
    let mut seen = [0; 3];
    for (k, (index, side)) in [(1, Side::North), (2, Side::South), (3, Side::North), (4, Side::South)]
        .into_iter()
        .enumerate()
    {
        for size in [0, 128, 255] {
            for joined in [false, true] {
                // Spread the other bytes, which bend, lift and cut the ground.
                let byte = |a: usize, b: usize| ((a * k + b) % 256) as u8;
                let mut shape = [
                    byte(37, 11), byte(61, 128 * usize::from(size == 255)), byte(83, 5), size,
                    byte(97, 40), byte(53, 200), byte(71, 9), byte(29, 3),
                ];
                shape[1] = (shape[1] & !64) | if joined { 64 } else { 0 };
                let design = Design {
                    environment: Some(Environment::Island),
                    kind: Kind::Shore,
                    side,
                    shape: Some(shape),
                    ..Default::default()
                };
                let mut site = build(index, &design).unwrap_or_else(|e| panic!("{design:?}: {e}"));
                let checks = site.report["checks"].clone();
                let sides = super::ground::island_sides(shape);
                seen[usize::from(sides - 2)] += 1;
                let bank = 56 * site.yard[1].signum() as i32;
                let camp = &checks["island_camp"];
                if sides == 2 {
                    assert!(camp.is_null(), "{design:?}");
                    assert!(!site.instances.iter().any(|i| i.id.contains(".island_camp:")));
                } else {
                    let posts: [Point; 4] = serde_json::from_value(camp["posts"].clone()).unwrap();
                    assert_eq!(posts, camp_posts(index as u8, bank).unwrap());
                    assert!(posts.iter().all(|p| p[2] == CAMP_Z));
                    assert_eq!(camp["cover"], 4);
                    assert_eq!(camp["trail"]["reversible"], true);
                    assert!(camp["trail"]["max_grade_deg"].as_f64().unwrap() <= 15.);
                }
                let guard = &checks["causeway_guard"];
                if joined {
                    let post = beach_posts(index as u8, bank).unwrap()[CROSSING_POST];
                    assert_eq!(serde_json::from_value::<Point>(guard["post"].clone()).unwrap(), post);
                } else {
                    assert!(guard.is_null(), "{design:?}");
                }
                if sides == 2 || joined {
                    continue;
                }
                // A crate on the camp floor, a missing cover bed or a rock
                // on the trail each fail the check.
                let posts = camp_posts(index as u8, bank).unwrap();
                let mid = [0.5 * (posts[0][0] + posts[1][0]), posts[0][1], CAMP_Z];
                site.instances.push(block(format!("live.{index}.test_crate:0"), mid));
                let why = check::verify(&site, &site.alternative).unwrap_err();
                assert!(why.contains("solid across the camp floor"), "{why}");
                site.instances.pop();
                let at = site.instances.iter().position(|i| i.id.ends_with(".island_camp:0")).unwrap();
                let cover = site.instances.remove(at);
                let why = check::verify(&site, &site.alternative).unwrap_err();
                assert!(why.contains("has no cover"), "{why}");
                site.instances.push(cover);
                let on: Point = serde_json::from_value(camp["trail"]["waypoints"][6].clone()).unwrap();
                site.instances.push(block(format!("live.{index}.test_rock:0"), on));
                let why = check::verify(&site, &site.alternative).unwrap_err();
                assert!(why.contains("camp"), "{why}");
            }
        }
    }
    assert_eq!(seen, [8, 8, 8]);
}

#[test]
fn every_terminal_place_offers_a_checked_extraction_on_its_turning_court() {
    use super::{Environment, Kind, Scale, Side};
    let mut seen = 0;
    for environment in [None, Some(Environment::Gorge), Some(Environment::Island), Some(Environment::Seafront), Some(Environment::Ridge)] {
        let kind = match environment {
            Some(Environment::Gorge) => Kind::Freight,
            Some(Environment::Island | Environment::Seafront) => Kind::Shore,
            Some(Environment::Ridge) => Kind::Landing,
            None => Kind::default(),
        };
        for side in [Side::North, Side::South] {
            for scale in [Scale::Compact, Scale::Wide] {
                for shape in [None, Some([128; 8]), Some([40, 200, 90, 220, 10, 170, 60, 250])] {
                    if environment.is_some() && shape.is_none() {
                        continue;
                    }
                    let design = Design { environment, kind, side, scale, shape, ..Design::default() };
                    let place = match build(MAX_INDEX, &design) {
                        Ok(place) => place,
                        Err(e) => {
                            assert!(!e.contains("extraction"), "{design:?}: {e}");
                            continue;
                        }
                    };
                    let pickup = &place.report["checks"]["extraction"];
                    let at: [f32; 3] = serde_json::from_value(pickup["pickup"].clone()).unwrap();
                    let [end, centre, floor] = place.exit;
                    assert!((place.reveal_x..=end + 6.).contains(&at[0]), "{design:?} {at:?}");
                    assert!((at[1] - centre).abs() <= 11. && (at[2] - floor).abs() <= 1.5, "{design:?} {at:?}");
                    assert_eq!(pickup["zone"], 6.);
                    seen += 1;
                }
            }
        }
    }
    assert!(seen >= 20, "{seen}");
    // Nonterminal places end in a portal, not a pickup.
    assert!(build(3, &Design::default()).unwrap().report["checks"]["extraction"].is_null());
}

// An island follows a seafront, often with the same shape (seed 4242's
// legs 2 and 3). Its mainland must not repeat the seafront's: compare the
// two shores' ground and rock in local coordinates, worst case first, the
// very same design.
#[test]
fn an_island_leg_does_not_repeat_the_seafront_before_it() {
    for (byte, side) in [(128, Side::North), (40, Side::South), (220, Side::North)] {
        let design = |environment| Design {
            environment: Some(environment),
            kind: Kind::Shore,
            side,
            shape: Some([byte; 8]),
            ..Design::default()
        };
        let legs = [(2, Environment::Seafront), (3, Environment::Island)].map(|(index, env)| {
            let layout = Layout::destination(index, design(env));
            let place = build(index, &design(env)).unwrap();
            (layout, place)
        });
        // Ground: the mainland strand and its headlands, every two units.
        let (mut cells, mut moved, mut total) = (0, 0, 0.);
        for u in (40..=216).step_by(2) {
            for v in (14..=96).step_by(2) {
                let [a, b] = legs.each_ref().map(|(layout, _)| {
                    layout.ground_height(u as f32, layout.side() * v as f32)
                });
                cells += 1;
                total += (a - b).abs();
                moved += usize::from((a - b).abs() > 0.5);
            }
        }
        let share = moved as f32 / cells as f32;
        assert!(share > 0.12 && total / cells as f32 > 0.4, "{byte}: {share} {}", total / cells as f32);
        // Rock: most of the island leg's shore stones differ from the
        // seafront's, vertex for vertex, and it has more of them.
        let stones = |(layout, place): &(Layout, Place)| -> Vec<Vec<[f32; 2]>> {
            place
                .instances
                .iter()
                .filter(|i| i.id.contains(".shorefront:"))
                .flat_map(|i| &i.hulls)
                .map(|h| h.faces[0].ring.iter().map(|p| [p[0] - layout.x, p[1] * layout.side()]).collect())
                .collect()
        };
        let [sea, island] = legs.each_ref().map(stones);
        let same = island
            .iter()
            .filter(|a| {
                sea.iter().any(|b| {
                    a.len() == b.len() && a.iter().zip(b.iter()).all(|(p, q)| (p[0] - q[0]).hypot(p[1] - q[1]) < 0.1)
                })
            })
            .count();
        assert!(island.len() > sea.len() && 4 * same < island.len(), "{byte}: {same} of {} repeat", island.len());
    }
}

// The yard's margins dress most legs, stay inside one batch and never
// cost a leg its checks.
#[test]
fn margins_rise_beside_the_route_on_most_legs() {
    let mut dressed = Vec::new();
    for (index, environment, kind) in [
        (1, Environment::Gorge, Kind::Freight),
        (2, Environment::Ridge, Kind::Landing),
        (3, Environment::Seafront, Kind::Shore),
        (4, Environment::Island, Kind::Shore),
        (2, Environment::Gorge, Kind::Freight),
        (3, Environment::Ridge, Kind::Landing),
    ] {
        for byte in [40, 200] {
            let design = Design {
                environment: Some(environment),
                kind,
                shape: Some([byte; 8]),
                ..Design::default()
            };
            let place = build(index, &design).unwrap();
            assert!(place.report["checks"]["margin"].is_null(), "{environment:?} {byte}: {}", place.report["checks"]["margin"]);
            let margin = place.instances.iter().find(|i| i.id == format!("live.{index}.margin:0"));
            if let Some(batch) = margin {
                assert!(batch.hulls.len() <= crate::director::site::MAX_HULLS);
            }
            dressed.push((environment, byte, margin.map_or(0, |b| b.hulls.len())));
        }
    }
    assert!(dressed.iter().filter(|d| d.2 > 0).count() * 3 >= dressed.len() * 2, "{dressed:?}");
}

/// Delta destinations on retail ground pass every check the procedural
/// ones do, and the retail ground shows: their surface differs.
#[test]
fn retail_ground_delta_destinations_pass_their_checks() {
    retail_ground_destinations_pass_their_checks(false);
}

/// So do coast destinations on the beach family's ground.
#[test]
fn retail_ground_coast_destinations_pass_their_checks() {
    retail_ground_destinations_pass_their_checks(true);
}

fn retail_ground_destinations_pass_their_checks(coast: bool) {
    use region::retail_field::{Library, with_library};
    // `RETAIL_GROUND_WINDOWS=<h2 playspace terrain --out file>` runs on
    // its Delta windows in place of the synthetic ones.
    let real: Option<Vec<(String, String, pathfind::terrain::Window)>> = std::env::var("RETAIL_GROUND_WINDOWS").ok().map(|path| {
        let sources = region::retail_ground::read_sources(&std::fs::read_to_string(path).unwrap()).unwrap();
        sources.into_iter().filter(|s| s.family == "delta" || s.family == "beach").map(|s| (s.family, s.map, s.window)).collect()
    });
    let library = |style: region::retail_ground::Style, family: &str| {
        if let Some(windows) = &real {
            return Library::new(style, windows.iter().filter(|w| w.0 == family).map(|w| (w.1.clone(), w.2.clone())).collect());
        }
        let windows = (0..8)
            .map(|k| {
                let mut heights = vec![0.; 129 * 129];
                let (fx, fy, amp) = (7. + k as f32 * 1.7, 9. + k as f32 * 2.3, 2. + k as f32 * 0.6);
                for (i, z) in heights.iter_mut().enumerate() {
                    let (x, y) = ((i % 129) as f32 * 0.5, (i / 129) as f32 * 0.5);
                    *z = amp * (x / fx).sin() * (y / fy).cos() + 0.05 * x;
                }
                let w = pathfind::terrain::Window { origin: [k as f32 * 64., 0.], tops: vec![f32::NAN; 129 * 129], heights, ground: vec![3; 129 * 129], fill: 1., inside: 0. };
                (if k % 2 == 0 { "a" } else { "b" }.to_owned(), w)
            })
            .collect();
        Library::new(style, windows)
    };
    let beach = std::sync::Arc::new(library(region::retail_ground::Style::Beach, "beach"));
    let library = std::sync::Arc::new(library(region::retail_ground::Style::Delta, "delta"));
    // With a report asked for, each surface's play-space distance to the
    // nearest fitted retail archetype too, procedural then retail.
    let archetypes: Vec<(String, pathfind::metrics::Profile)> = if std::env::var("RETAIL_GROUND_REPORT").is_ok() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content/incursion/regions/archetypes.json");
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        v["targets"].as_array().unwrap().iter().filter(|t| t["map"].is_null()).filter_map(|t| Some((t["name"].as_str()?.to_owned(), region::fit::read_profile(&json!({"histograms": t["histograms"]["retail"]}))?))).collect()
    } else {
        Vec::new()
    };
    let nearest = |place: &Place| -> String {
        let Some(p) = playspace::profile(place) else { return "-".into() };
        archetypes.iter().map(|(n, a)| (n, pathfind::metrics::distance(&p, a))).min_by(|a, b| a.1.total_cmp(&b.1)).map_or("-".into(), |(n, d)| format!("{n} {d:.3}"))
    };
    let mut failed = Vec::new();
    let (mut changed, mut tested, mut report) = (0, 0, String::new());
    let mut designs = Vec::new();
    for row in if coast { [].as_slice() } else { [
        (1, Kind::Landing, Scale::Compact, Approach::Split, Side::North),
        (1, Kind::Freight, Scale::Wide, Approach::Switchback, Side::South),
        (2, Kind::Shore, Scale::Compact, Approach::Split, Side::South),
        (3, Kind::Landing, Scale::Wide, Approach::Split, Side::North),
    ].as_slice() } {
        let (index, kind, scale, approach, side) = *row;
        for (environment, shape) in [(None, None), (None, Some([96u8; 8])), (Some(Environment::Ridge), Some([160u8; 8])), (Some(Environment::Gorge), Some([64u8; 8]))] {
            designs.push((index, Design { kind, scale, approach, side, environment, shape, biome: Some(Biome::Delta), ..Design::default() }));
        }
    }
    // The coast, on the beach family's windows.
    for (index, side) in if coast { [(1, Side::North), (2, Side::South)].as_slice() } else { [].as_slice() } {
        let (index, side) = (*index, *side);
        for (environment, shape) in [(Environment::Seafront, [0u8; 8]), (Environment::Seafront, [200u8; 8]), (Environment::Island, [0u8; 8]), (Environment::Island, [255u8; 8])] {
            designs.push((index, Design { kind: Kind::Shore, side, environment: Some(environment), shape: Some(shape), ..Design::default() }));
        }
    }
    for (index, design) in designs {
        let Ok(procedural) = build(index, &design) else { continue };
        tested += 1;
        match with_library(library.clone(), || with_library(beach.clone(), || build(index, &design))) {
            Ok(retail) => {
                let (mut moved, mut all) = (0usize, 0usize);
                for (a, b) in retail.patches.iter().zip(&procedural.patches) {
                    all += a.heights.len();
                    moved += a.heights.iter().zip(&b.heights).filter(|(p, q)| p.abs_diff(**q) > 128).count();
                }
                let objects = retail.report["retail_ground"]["objects"].as_array().map_or(0, Vec::len);
                let mut kinds = std::collections::BTreeMap::new();
                for i in &retail.instances {
                    let kind = i.id.split('.').nth(2).unwrap_or("?").split(':').next().unwrap_or("?").to_owned();
                    *kinds.entry(kind).or_insert(0) += 1;
                }
                assert!(objects > 0, "{index} {design:?}: no retail scenery");
                for o in retail.report["retail_ground"]["objects"].as_array().unwrap() {
                    let p = [o["pos"][0].as_f64().unwrap() as f32, o["pos"][1].as_f64().unwrap() as f32];
                    let near = retail.waypoints.iter().chain(&retail.to_deck).map(|q| (q[0] - p[0]).hypot(q[1] - p[1])).fold(f32::INFINITY, f32::min);
                    assert!(near > 9., "{index} {design:?}: scenery {near} wu from the route at {p:?}");
                }
                report += &format!("{index} {:?} {:?} {:?} {:?}: {:.0}% of the surface moved over 0.25 wu; nearest archetype procedural {}, retail {}; {objects} retail objects; instances {} to {} {kinds:?}\n", design.kind, design.scale, design.environment, design.shape.map(|s| s[0]), 100. * moved as f32 / all as f32, nearest(&procedural), nearest(&retail), procedural.instances.len(), retail.instances.len());
                let mut classes = std::collections::BTreeMap::new();
                let mut trees = Vec::new();
                for o in retail.report["retail_ground"]["objects"].as_array().unwrap() {
                    let class = o["class"].as_str().unwrap_or("?").to_owned();
                    if class == "tree" {
                        trees.push([o["pos"][0].as_f64().unwrap() as f32, o["pos"][1].as_f64().unwrap() as f32]);
                    }
                    *classes.entry(class).or_insert(0) += 1;
                }
                // Mean distance from a tree to its nearest tree: retail's
                // median is 8.6 wu (groves), an even scatter is far wider.
                let spacing = trees.iter().enumerate().map(|(i, a)| trees.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, b)| (a[0] - b[0]).hypot(a[1] - b[1])).fold(f32::INFINITY, f32::min)).sum::<f32>() / trees.len().max(1) as f32;
                let seen = trees.iter().filter(|p| retail.waypoints.iter().map(|q| (q[0] - p[0]).hypot(q[1] - p[1])).fold(f32::INFINITY, f32::min) <= 24.).count();
                report += &format!("  scenery {classes:?}, tree spacing {spacing:.1} wu, {seen} trees within 24 wu of the road\n");
                changed += usize::from(moved > 0);
            }
            Err(why) => failed.push(format!("{index} {design:?}: {why}")),
        }
    }
    assert!(failed.is_empty(), "{} failed:\n{}", failed.len(), failed.join("\n"));
    // `RETAIL_GROUND_REPORT=<file>` writes how much of each surface moved.
    if let Ok(path) = std::env::var("RETAIL_GROUND_REPORT") {
        std::fs::write(if coast { format!("{path}.coast") } else { path }, &report).unwrap();
    }
    assert_eq!(changed, tested, "every destination takes retail ground");
}
