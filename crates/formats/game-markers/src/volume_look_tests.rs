//! One look per zone kind and state (docs/formats/game-markers/gametype-marker-forms.md,
//! "Zone states").
use super::*;
use crate::look::set;

const CUBE: Solid = Solid::Box { half: [1.0; 3] };
const EPS: f32 = 1e-5;

fn solids() -> [Solid; 3] {
    [
        CUBE,
        Solid::Cylinder {
            radius: 1.0,
            height: 2.0,
        },
        Solid::Sphere { radius: 1.5 },
    ]
}

#[test]
fn each_kind_has_its_tint_from_the_shared_colours() {
    assert_eq!(Zone::Trigger.tint(), set::SKY_BLUE, "information");
    assert_eq!(Zone::Kill.tint(), set::VERMILION, "danger");
    assert_eq!(Zone::Soft.tint(), set::ORANGE, "a warning");
    assert_eq!(Zone::BspSwitch.tint(), Zone::Trigger.tint(), "a trigger");
    assert_eq!(Zone::Barrier.tint(), look::BARRIER, "a cool neutral");
    let [r, _, b] = look::BARRIER;
    assert!(b > r, "the barrier's grey leans cool");
    // Trigger, kill, soft and barrier stand apart.
    let tints = [Zone::Trigger, Zone::Kill, Zone::Soft, Zone::Barrier].map(Zone::tint);
    for (i, a) in tints.iter().enumerate() {
        for b in &tints[i + 1..] {
            assert_ne!(a, b);
        }
    }
    assert_eq!(Zone::from(Volume::Kill), Zone::Kill);
    assert_eq!(Zone::from(Volume::Soft), Zone::Soft);
    assert_eq!(Zone::from(Volume::Trigger), Zone::Trigger);
    assert_eq!(Zone::from(Volume::BspSwitch), Zone::BspSwitch);
}

#[test]
fn each_state_has_its_edges_and_faces() {
    let c = Zone::Trigger.tint();
    let looks = ZoneState::ALL.map(ZoneState::look);
    for pair in looks.windows(2) {
        assert!(pair[1].edge >= pair[0].edge, "{pair:?}");
        assert!(pair[1].face > pair[0].face, "{pair:?}");
        assert!(pair[1].lift >= pair[0].lift, "{pair:?}");
    }
    // At rest the outline is quieter than Studio's resting wire cap (0.55).
    assert!(ZoneState::Rest.look().edge < 0.55);
    let edges = |s| zone(Zone::Trigger, CUBE, s, c).edges;
    for s in ZoneState::ALL {
        let e = edges(s);
        assert_eq!(e.lines.len(), 12, "{s:?}: a box's twelve edges");
        assert!(e.tris.is_empty());
        let alpha = s.look().edge;
        assert!(e.lines.iter().all(|l| (l.colour[3] - alpha).abs() < EPS), "{s:?}");
    }
    // Rest and filtered keep the tint; hover brightens it; selection is white.
    let colour = |s| {
        let l = edges(s).lines[0].colour;
        [l[0], l[1], l[2]]
    };
    assert_eq!(colour(ZoneState::Rest), c);
    assert_eq!(colour(ZoneState::Filtered), c);
    let hover = colour(ZoneState::Hover);
    assert!(hover.iter().zip(c).all(|(h, c)| *h >= c) && hover != c && hover != [1.0; 3]);
    assert_eq!(colour(ZoneState::Selected), [1.0; 3]);
    // The faces keep the tint, selected too.
    let faces = zone(Zone::Trigger, CUBE, ZoneState::Selected, c).faces;
    assert!(faces.tris.iter().flat_map(|t| t.colours).all(|v| [v[0], v[1], v[2]] == c));
}

#[test]
fn no_state_draws_an_opaque_face() {
    assert!(look::ZONE_FACE_MAX < 0.5 * look::GLYPH_ALPHA);
    for z in Zone::ALL {
        for solid in solids() {
            for s in ZoneState::ALL {
                let m = zone(z, solid, s, z.tint());
                assert!(!m.faces.tris.is_empty(), "{z:?} {solid:?} {s:?}");
                assert!(m.faces.lines.is_empty() && m.hatch.tris.is_empty() && m.edges.tris.is_empty());
                for t in &m.faces.tris {
                    let alphas = t.colours.map(|c| c[3]);
                    assert!(alphas.iter().all(|a| *a <= look::ZONE_FACE_MAX), "{z:?} {s:?} {alphas:?}");
                    // Every face falls to nothing inside its rim.
                    assert!(alphas.contains(&0.0), "{z:?} {solid:?} {s:?}");
                }
            }
        }
    }
}

/// A face glows only near its edges: every lit corner of a box's faces
/// lies on one of the box's edges.
#[test]
fn a_box_face_glows_only_round_its_rim() {
    let half = [3.0, 2.0, 1.5];
    let m = zone(Zone::Trigger, Solid::Box { half }, ZoneState::Rest, look::TRIGGER).faces;
    assert_eq!(m.tris.len(), 6 * 8, "eight triangles round each of six faces");
    for t in &m.tris {
        for (p, c) in t.points.iter().zip(t.colours) {
            let on = (0..3).filter(|&k| (p[k].abs() - half[k]).abs() < EPS).count();
            if c[3] > 0.0 {
                assert!(on >= 2, "a lit corner on an edge: {p:?}");
            } else {
                assert_eq!(on, 1, "an unlit corner inside its face: {p:?}");
            }
        }
    }
}

#[test]
fn only_a_kill_zone_is_hatched() {
    for z in Zone::ALL {
        for s in ZoneState::ALL {
            let hatch = zone(z, CUBE, s, z.tint()).hatch;
            assert_eq!(z.hatched(), z == Zone::Kill);
            if z != Zone::Kill {
                assert!(hatch.is_empty(), "{z:?} {s:?}");
                continue;
            }
            // Seven lines on each 2 by 2 face but the bottom.
            assert_eq!(hatch.lines.len(), 5 * 7, "{s:?}");
            let alpha = s.look().hatch * look::ZONE_KILL_MUTE;
            for l in &hatch.lines {
                assert!((l.colour[3] - alpha).abs() < EPS);
                assert!(!(l.a[2] == -1.0 && l.b[2] == -1.0), "no hatch underneath");
                assert!([l.a, l.b].iter().flatten().all(|v| v.abs() <= 1.0 + EPS));
            }
            // On the top, along (1, 1).
            let top: Vec<_> = hatch.lines.iter().filter(|l| l.a[2] == 1.0 && l.b[2] == 1.0).collect();
            assert_eq!(top.len(), 7);
            assert!(top.iter().all(|l| ((l.b[0] - l.a[0]) - (l.b[1] - l.a[1])).abs() < EPS));
        }
    }
    // A big zone's hatch stays bounded.
    assert_eq!(hatch_step(1.0), look::ZONE_HATCH_STEP);
    assert_eq!(hatch_step(480.0), 10.0);
}

#[test]
fn a_kill_zone_is_muted() {
    for s in ZoneState::ALL {
        let face_max = |z: Zone| {
            zone(z, CUBE, s, z.tint())
                .faces
                .tris
                .iter()
                .flat_map(|t| t.colours.map(|c| c[3]))
                .fold(0.0_f32, f32::max)
        };
        assert!((face_max(Zone::Kill) - look::ZONE_KILL_MUTE * face_max(Zone::Trigger)).abs() < EPS);
    }
    let rest = zone(Zone::Kill, CUBE, ZoneState::Rest, look::KILL).edges.lines[0].colour[3];
    assert!((rest - look::ZONE_KILL_MUTE * ZoneState::Rest.look().edge).abs() < EPS);
    let selected = zone(Zone::Kill, CUBE, ZoneState::Selected, look::KILL).edges.lines[0].colour;
    assert_eq!(selected, [1.0, 1.0, 1.0, 1.0], "selected edges are white and full");
}

#[test]
fn a_bsp_switch_carries_its_arrow_and_a_caption_sits_on_top() {
    let switch = zone(Zone::BspSwitch, CUBE, ZoneState::Rest, look::BSP_SWITCH);
    let trigger = zone(Zone::Trigger, CUBE, ZoneState::Rest, look::TRIGGER);
    assert_eq!(switch.edges.lines.len(), trigger.edges.lines.len() + 3);
    assert_eq!(top(CUBE), 1.0);
    assert_eq!(top(Solid::Cylinder { radius: 1.0, height: 2.5 }), 2.5);
    let place = Place::facing([10.0, 0.0, 0.0], 0.0);
    let placed = trigger.placed(&place);
    assert_eq!(placed.mesh().vertex_count(), trigger.mesh().vertex_count());
    assert!(placed.edges.points().all(|p| (p[0] - 10.0).abs() <= 1.0 + EPS));
}
