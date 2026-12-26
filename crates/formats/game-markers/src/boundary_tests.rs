//! Each kind's boundary as in the game, against the traced heights and the
//! rule that a borrowed boundary says so
//! (docs/formats/game-markers/gametype-marker-forms.md, "Boundaries as in
//! the game").
use super::*;
use crate::kind::SpawnUse;
use crate::mesh::Vec3;

const C: [f32; 3] = [0.2, 0.4, 0.6];

fn floor() -> Place {
    Place::facing([10.0, -4.0, 2.0], 0.0)
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

/// How far each point of a mesh is from the marker, across the floor.
fn reach(mesh: &Mesh) -> (f32, f32) {
    mesh.points().map(|p: Vec3| p[0].hypot(p[1])).fold((f32::INFINITY, 0.0), |(l, h), d| (l.min(d), h.max(d)))
}

/// Halo 2 draws two of them itself; every other one names what it borrows.
#[test]
fn only_a_hill_and_a_bomb_goal_are_the_games_own() {
    let mut own = Vec::new();
    for kind in Kind::samples() {
        let Some(b) = kind.boundary() else {
            assert!(kind.area().is_none(), "{} covers ground and has no boundary", kind.name());
            continue;
        };
        assert!(!b.note.is_empty(), "{}", kind.name());
        match b.source {
            Source::Game => own.push(kind.name()),
            Source::Nearest => assert!(b.note.contains("this is"), "{}: {}", kind.name(), b.note),
        }
    }
    assert_eq!(own, ["bomb_goal", "hill"]);
    assert!(Kind::TeleporterSender.boundary().is_some(), "the portal's ring");
    assert!(Kind::FlagStand.boundary().is_none());
}

/// A goal's strip is 0.4 tall and a hill's 0.8, and a shorter strip's tiles
/// are as much narrower.
#[test]
fn a_boundary_keeps_its_retail_height_and_tiles_by_it() {
    assert_eq!(GOAL_HEIGHT, f32::from_bits(0x3ecc_cccd));
    let area = Area::radius(3.0);
    for (kind, height) in [(Kind::Hill(area.clone()), 0.8), (Kind::BombGoal(area.clone()), 0.4)] {
        let strip = kind.boundary().unwrap().strip(&floor(), C, AreaState::Active);
        assert_eq!(strip.len(), 3 * (2 * 33 - 2));
        let z = |pick: fn(f32, f32) -> f32, start| strip.iter().map(|v| v.position[2]).fold(start, pick);
        assert_eq!(z(f32::min, f32::INFINITY), 2.0);
        assert!(close(z(f32::max, 0.0), 2.0 + height), "{}", kind.name());
        let turns = -strip.iter().map(|v| v.uv[0]).fold(0.0, f32::min);
        let round = Ring::of(&area, &floor()).unwrap().perimeter;
        assert!((turns - hill_strip::tiles_of(round, height) as f32).abs() < 0.01, "{turns}");
    }
    assert!(hill_strip::tiles_of(18.8, 0.4) > hill_strip::tiles(18.8));
}

/// At rest the strip already shows, and each state is at least as bright.
#[test]
fn a_boundary_brightens_from_rest_to_active() {
    let levels = AreaState::ALL.map(intensity);
    assert!(levels[0] >= 0.7 && levels[3] == 1.0);
    assert!(levels.windows(2).all(|w| w[0] <= w[1]));
    let strip = Kind::Territory(Area::default()).boundary().unwrap().strip(&floor(), C, AreaState::Rest);
    assert!(strip.iter().all(|v| v.colour == [C[0], C[1], C[2], levels[0]]));
}

/// Where Halo 2 draws the boundary itself, the strip and its light keep the
/// game's colour and strength in every state: a goal white, a hill nobody
/// holds grey. The edge on the ground says whose it is.
#[test]
fn the_games_own_strips_keep_its_colours() {
    let area = Area::radius(3.0);
    for (kind, own) in [(Kind::BombGoal(area.clone()), [1.0; 3]), (Kind::Hill(area.clone()), [0.5; 3])] {
        let b = kind.boundary().unwrap();
        for state in AreaState::ALL {
            assert!(b.strip(&floor(), C, state).iter().all(|v| v.colour == [own[0], own[1], own[2], 1.0]));
            assert!(b.glow(C, state).tris.iter().chain(&b.wall(C, state).tris).all(|t| t.colours[0][..3] == own));
            assert!(b.edge(C, state).lines.iter().all(|l| l.colour[..3] == C));
        }
    }
    assert_eq!(Kind::FlagReturn(area).boundary().unwrap().paint(C), C);
}

/// The glow lies on the ground both sides of the outline, brightest at it
/// and gone at both far edges, and leaves the middle open.
#[test]
fn the_glow_fades_both_ways_from_the_outline() {
    let b = Kind::Hill(Area::radius(4.0)).boundary().unwrap();
    let glow = b.glow(C, AreaState::Rest);
    assert!(glow.lines.is_empty());
    assert_eq!(glow.tris.len(), 4 * crate::area::SEGMENTS);
    let (inner, outer) = reach(&glow);
    let [width, alpha] = look::BOUNDARY_GLOW[0];
    assert!((inner - (4.0 - width)).abs() < 0.01, "{inner}");
    assert!((outer - (4.0 + width * look::BOUNDARY_SPILL)).abs() < 0.01, "{outer}");
    for t in &glow.tris {
        for (p, c) in t.points.iter().zip(t.colours) {
            assert_eq!(p[2], LIFT);
            let on = (p[0].hypot(p[1]) - 4.0).abs() < 1e-3;
            assert_eq!(c[3], if on { alpha } else { 0.0 });
        }
    }
}

/// A ball stands its strip on the circle of its equator, and a spawn zone
/// draws its inner radius as a fainter second edge.
#[test]
fn a_ball_takes_its_equator_and_a_spawn_zone_two_edges() {
    let ball = Kind::Checkpoint(Area::sphere(1.5)).boundary().unwrap();
    assert_eq!(ball.area.shape, Shape::Radius(1.5));
    assert_eq!(ball.strip(&floor(), C, AreaState::Rest).len(), 3 * 64);
    assert_eq!(ball.edge(C, AreaState::Rest).lines.len(), 32);

    let zone = |inner| Kind::SpawnZone(SpawnUse::Respawn, Area::radius(5.0), inner).boundary().unwrap();
    let edge = zone(2.0).edge(C, AreaState::Rest);
    assert_eq!(edge.lines.len(), 64);
    let (inner, outer) = reach(&edge);
    assert!(close(inner, 2.0) && close(outer, 5.0));
    assert!(edge.lines[32].colour[3] < edge.lines[0].colour[3]);
    assert_eq!(zone(0.0).edge(C, AreaState::Rest).lines.len(), 32, "no inner radius");
}

/// The upright glow stands where the strip would, for a map with no shader.
#[test]
fn the_wall_covers_what_the_strip_covers() {
    let b = Kind::Territory(Area::boxed([3.0, 2.0])).boundary().unwrap();
    let wall = b.wall(C, AreaState::Rest).placed(&floor());
    assert_eq!(wall.tris.len(), 8);
    let (low, high) = wall.bounds().unwrap();
    let strip = b.strip(&floor(), C, AreaState::Rest);
    for k in 0..3 {
        let on = |pick: fn(f32, f32) -> f32, start| strip.iter().map(|v| v.position[k]).fold(start, pick);
        assert!(close(low[k], on(f32::min, f32::INFINITY)) && close(high[k], on(f32::max, f32::NEG_INFINITY)));
    }
}

/// The focused outline is lines alone: the foot full, the strip's top and a
/// spawn zone's inner edge faint.
#[test]
fn a_focused_outline_is_a_firm_foot_and_a_faint_top() {
    let b = Kind::Hill(Area::boxed([3.0, 2.0])).boundary().unwrap();
    let mesh = b.outline(C);
    assert!(mesh.tris.is_empty(), "nothing over the material");
    assert_eq!(mesh.lines.len(), 8);
    assert!(mesh.lines[..4].iter().all(|l| l.colour[3] == 1.0 && l.a[2] == LIFT));
    assert!(mesh.lines[4..].iter().all(|l| l.colour[3] == look::BOUNDARY_TOP && l.a[2] == b.height));
    let zone = Kind::SpawnZone(SpawnUse::Respawn, Area::radius(6.0), 2.0).boundary().unwrap();
    assert_eq!(zone.outline(C).lines.len(), 3 * crate::area::SEGMENTS);
}

/// A selected area shows the heights it reaches past its strip, and no
/// line where the strip already shows them.
#[test]
fn a_reach_shows_only_what_the_strip_does_not() {
    let area = |below, above| Area { below, above, ..Area::boxed([3.0, 2.0]) };
    let lines = |a| Kind::Hill(a).boundary().unwrap().reach(C).lines;
    let both = lines(area(0.5, 1.5));
    assert_eq!(both.len(), 8);
    assert!(both[..4].iter().all(|l| l.a[2] == 1.5) && both[4..].iter().all(|l| l.a[2] == -0.5));
    assert!(both.iter().all(|l| l.colour[3] == look::BOUNDARY_REACH));
    assert!(lines(area(0.0, hill_strip::HEIGHT)).is_empty());
    assert!(lines(Area::sphere(2.0)).is_empty(), "a ball stands as its strip");
}

#[test]
fn a_style_is_named_both_ways() {
    for s in Style::ALL {
        assert_eq!(Style::of_name(s.name()), Some(s));
    }
    assert_eq!(Style::default(), Style::InGame);
    assert_eq!(Style::of_name("plain"), None);
}

/// A goal starts at half a unit and grows, across the floor, to its
/// farthest size flag; its heights follow the lowest and highest.
#[test]
fn a_goal_grows_to_its_size_flags() {
    let at = [1.0, 2.0, 3.0];
    let alone = Area::of_goal(at, &[]);
    assert_eq!(alone, Area { shape: Shape::Radius(0.5), below: 0.1, above: 0.9 });
    // Four units away and two up: the height adds nothing to the radius.
    let grown = Area::of_goal(at, &[[5.0, 2.0, 5.0], [1.0, 2.2, 2.5]]);
    assert_eq!(grown.shape, Shape::Radius(4.0));
    assert!(close(grown.below, 0.6) && close(grown.above, 2.9), "{grown:?}");
    // The ninth flag is not read.
    let mut many = vec![[1.0, 3.0, 3.0]; 8];
    many.push([90.0, 2.0, 3.0]);
    assert_eq!(Area::of_goal(at, &many).shape, Shape::Radius(1.0));
}
