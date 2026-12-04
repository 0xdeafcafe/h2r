//! The weapon range template (content/new-map/range.yaml, `h2 vr --range`):
//! its places agree with each other. No disc.

use blockout_build::Brush;

use crate::template::{Mode, Template};

/// The distance between two weapons on the bench (world units).
const SPACING: f32 = 0.6;

fn range() -> Template {
    Template::named("range").expect("the range template parses")
}

fn brushes(t: &Template) -> Vec<Brush> {
    t.structure.clone().expect("a structure").brushes
}

fn named<'a>(all: &'a [Brush], id: &str) -> &'a Brush {
    all.iter().find(|b| b.id == id).unwrap_or_else(|| panic!("no brush {id}"))
}

/// `[x min, x max, y min, y max]` of the floor plates together.
fn floor(all: &[Brush]) -> [f32; 4] {
    let mut f = [f32::MAX, f32::MIN, f32::MAX, f32::MIN];
    for b in all.iter().filter(|b| b.kind.as_deref() == Some("floor")) {
        let bb = b.bounds();
        f = [f[0].min(bb[0][0]), f[1].max(bb[0][1]), f[2].min(bb[1][0]), f[3].max(bb[1][1])];
    }
    f
}

fn on_floor(f: &[f32; 4], x: [f32; 2], y: [f32; 2]) -> bool {
    x[0] >= f[0] && x[1] <= f[1] && y[0] >= f[2] && y[1] <= f[3]
}

#[test]
fn the_floor_is_about_twenty_wide_and_sixty_long_and_the_plates_meet() {
    let t = range();
    let all = brushes(&t);
    let f = floor(&all);
    assert!((f[3] - f[2] - 20.0).abs() < 1.0, "width {}", f[3] - f[2]);
    assert!((f[1] - f[0] - 60.0).abs() < 2.0, "length {}", f[1] - f[0]);
    let mut plates: Vec<_> = all.iter().filter(|b| b.kind.as_deref() == Some("floor")).collect();
    plates.sort_by(|a, b| a.at[0].total_cmp(&b.at[0]));
    for w in plates.windows(2) {
        assert!((w[0].bounds()[0][1] - w[1].at[0]).abs() < 1e-3, "{} meets {}", w[0].id, w[1].id);
    }
    // The bay's floor covers the lane, so the sun lights every brush.
    let layout = t
        .layout(content_kit::stage::Player { height: 0.7, radius: 0.2 })
        .unwrap();
    let bay = &layout.bays[0];
    let h = layout.floor.size / 2.0;
    assert!(bay.origin[0] - h <= f[0] && bay.origin[0] + h >= f[1]);
    assert!(bay.origin[1] - h <= f[2] && bay.origin[1] + h >= f[3]);
}

#[test]
fn the_structure_builds_on_the_dev_material() {
    let doc = range().structure.expect("a structure");
    let built = blockout_build::build(&doc, &blockout_build::Starter::builtin().unwrap())
        .expect("the range builds on the dev material alone");
    assert!(built.report.problems.is_empty(), "{:?}", built.report.problems);
    assert_eq!(built.report.structure_brushes, doc.brushes.len());
}

#[test]
fn the_player_starts_at_one_end_and_the_bench_is_two_units_ahead() {
    let t = range();
    let all = brushes(&t);
    let f = floor(&all);
    let mp = &t.multiplayer;
    assert_eq!(mp.modes, [Mode::Slayer]);
    assert!(mp.spawns.len() >= 2, "slayer needs two spawns");
    for s in &mp.spawns {
        assert!(on_floor(&f, [s.at[0], s.at[0]], [s.at[1], s.at[1]]), "{:?} is off the floor", s.at);
        assert!(s.at[0] - f[0] < 6.0, "{:?} is at the south end", s.at);
        assert_eq!(s.facing, 0.0, "down the range");
    }
    let bench = named(&all, "bench");
    let b = bench.bounds();
    // 2 u ahead of the spawn at the origin, across the lane's middle.
    assert!((b[0][0] - 2.0).abs() < 1e-3, "bench starts {} ahead", b[0][0]);
    assert!(on_floor(&f, b[0], b[1]));
    assert!(b[1][0] < 0.0 && b[1][1] > 0.0, "the bench is across the player's line");
    // Waist high: about a metre (0.33 u).
    assert!((0.28..=0.4).contains(&b[2][1]), "bench top {}", b[2][1]);
    for s in &mp.spawns {
        assert!(s.at[0] < b[0][0], "{:?} is behind the bench", s.at);
    }
}

#[test]
fn the_weapons_fit_the_bench_0_6_apart() {
    let t = range();
    let all = brushes(&t);
    let b = named(&all, "bench").bounds();
    let weapons: Vec<_> = t
        .multiplayer
        .items
        .iter()
        .filter(|i| i.tag.starts_with("weap:"))
        .collect();
    assert!(weapons.len() >= 9, "{} weapons", weapons.len());
    let mut seen = std::collections::BTreeSet::new();
    for w in &weapons {
        assert!(seen.insert(&w.tag), "{} is laid twice", w.tag);
        assert!(w.at[0] > b[0][0] && w.at[0] < b[0][1], "{} is across the bench's depth", w.tag);
        assert!(w.at[1] > b[1][0] && w.at[1] < b[1][1], "{} is off the bench's end", w.tag);
        // Just above the top, so it settles on it.
        assert!(w.at[2] > b[2][1] && w.at[2] < b[2][1] + 0.2, "{} is {} up", w.tag, w.at[2]);
    }
    // The row is in order along y with every gap 0.6 u, and centred.
    for pair in weapons.windows(2) {
        let gap = pair[0].at[1] - pair[1].at[1];
        assert!((gap - SPACING).abs() < 1e-3, "{} to {}: {gap}", pair[0].tag, pair[1].tag);
    }
    let (first, last) = (weapons[0].at[1], weapons[weapons.len() - 1].at[1]);
    assert!((first + last).abs() < 1e-3, "centred on the lane");
    // Edge room: no weapon is on the bench's rim.
    assert!(first + 0.3 < b[1][1] && last - 0.3 > b[1][0]);
}

#[test]
fn a_vehicle_stands_at_the_far_end_for_the_census() {
    let t = range();
    let f = floor(&brushes(&t));
    let v: Vec<_> = t
        .multiplayer
        .items
        .iter()
        .filter(|i| i.tag.starts_with("vehi:"))
        .collect();
    assert_eq!(v.len(), 1);
    assert!(v[0].at[0] > 45.0 && v[0].at[0] < f[1]);
}

#[test]
fn target_walls_and_pillars_stand_at_10_25_and_45() {
    let t = range();
    let all = brushes(&t);
    let f = floor(&all);
    for d in [10, 25, 45] {
        let wall = named(&all, &format!("target-{d}")).bounds();
        assert!((wall[0][0] - d as f32).abs() < 1e-3, "target-{d} starts at {}", wall[0][0]);
        assert!(on_floor(&f, wall[0], wall[1]));
        assert!(wall[2][1] >= 1.5, "target-{d} is {} high", wall[2][1]);
        for side in ["left", "right"] {
            let p = named(&all, &format!("pillar-{d}-{side}")).bounds();
            assert!((p[0][0] - d as f32).abs() < 1e-3);
            assert!(on_floor(&f, p[0], p[1]));
            // A pillar stands beside the wall, not in it.
            assert!(p[1][1] <= wall[1][0] || p[1][0] >= wall[1][1], "pillar-{d}-{side} is in the wall");
        }
    }
}

#[test]
fn nothing_stands_in_a_spawn_or_overlaps_another() {
    let t = range();
    let all = brushes(&t);
    let f = floor(&all);
    // The crates and the brushes above the floor, as boxes.
    let mut boxes: Vec<(String, [[f32; 2]; 3])> = all
        .iter()
        .filter(|b| !matches!(b.kind.as_deref(), Some("floor" | "wall")))
        .map(|b| (b.id.clone(), b.bounds()))
        .collect();
    assert!(t.pieces.len() >= 3, "a few cover crates");
    for p in &t.pieces {
        let bb: [[f32; 2]; 3] =
            std::array::from_fn(|a| [p.at[a], p.at[a] + f32::from(p.size[a]) / 100.0]);
        assert!(on_floor(&f, bb[0], bb[1]), "{} is off the floor", p.name);
        boxes.push((p.name.clone(), bb));
    }
    for i in 0..boxes.len() {
        for j in 0..i {
            let inside = (0..3).all(|a| {
                boxes[i].1[a][0] < boxes[j].1[a][1] - 1e-3 && boxes[j].1[a][0] < boxes[i].1[a][1] - 1e-3
            });
            assert!(!inside, "{} and {} overlap", boxes[i].0, boxes[j].0);
        }
    }
    let mp = &t.multiplayer;
    let mut points: Vec<[f32; 3]> = mp.spawns.iter().map(|s| s.at).collect();
    points.push(t.campaign.start.at);
    points.push(t.campaign.ai.squad.at);
    points.extend(mp.items.iter().filter(|i| i.tag.starts_with("vehi:")).map(|i| i.at));
    for p in points {
        assert!(on_floor(&f, [p[0], p[0]], [p[1], p[1]]), "{p:?} is off the floor");
        for (id, b) in &boxes {
            let under = (0..2).all(|a| p[a] > b[a][0] && p[a] < b[a][1]);
            assert!(!(under && p[2] < b[2][1]), "{p:?} is inside {id}");
        }
    }
}
