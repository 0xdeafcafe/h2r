//! One look per area state (docs/formats/game-markers/gametype-marker-forms.md,
//! "Area states").
use super::*;
use crate::kind::Kind;
use crate::look::{AREA_BAND_ACTIVE, AREA_BAND_EDIT, AREA_BAND_FILTERED, AREA_FIRM_EDGE, AREA_REST_EDGE};

const C: [f32; 3] = [0.2, 0.4, 0.6];

fn square(half: f32) -> Vec<[f32; 2]> {
    vec![[-half, -half], [half, -half], [half, half], [-half, half]]
}

/// The alphas of the band's corners on the outline and inside it.
fn band_alphas(m: &Mesh) -> Vec<f32> {
    let mut a: Vec<f32> = m.tris.iter().flat_map(|t| t.colours.map(|c| c[3])).collect();
    a.sort_by(f32::total_cmp);
    a.dedup();
    a
}

#[test]
fn at_rest_an_area_is_one_quiet_hairline_and_no_faces() {
    let area = Area::radius(3.0);
    let k = area.outline().len();
    let rest = floor(&area, AreaState::Rest, C);
    assert_eq!((rest.lines.len(), rest.tris.len()), (k, 0));
    assert!(rest.lines.iter().all(|l| l.colour == [C[0], C[1], C[2], AREA_REST_EDGE]));
    assert!(rest.points().all(|p| p[2] == LIFT));
    // Far lighter than a focused outline, and lighter than Studio's
    // resting wire cap (0.55).
    assert!(AREA_REST_EDGE <= 0.5 * AreaState::Edit.look().edge && AREA_REST_EDGE < 0.55);
    // A resting hill is this floor.
    assert_eq!(Kind::Hill(area).rest_mesh(C), rest);
}

#[test]
fn each_state_has_its_own_outline_and_band() {
    let looks: Vec<AreaLook> = AreaState::ALL.iter().map(|s| s.look()).collect();
    for (i, a) in looks.iter().enumerate() {
        for b in &looks[i + 1..] {
            assert_ne!(a, b, "two states share a look");
        }
    }
    // Firmer and wider from rest to live.
    let edges: Vec<f32> = looks.iter().map(|l| l.edge).collect();
    assert!(edges.windows(2).all(|w| w[0] <= w[1]), "{edges:?}");
    assert_eq!(AreaState::Filtered.look().edge, AREA_FIRM_EDGE);
    let bands = [[0.0, 0.0], AREA_BAND_FILTERED, AREA_BAND_EDIT, AREA_BAND_ACTIVE];
    assert_eq!(looks.iter().map(|l| l.band).collect::<Vec<_>>(), bands);
    assert!(bands.windows(2).all(|w| w[0][0] < w[1][0] && w[0][1] < w[1][1]));
    let names: Vec<&str> = AreaState::ALL.iter().map(|s| s.name()).collect();
    assert_eq!(names, ["rest", "filtered", "edit", "active"]);
}

#[test]
fn the_band_fades_from_the_outline_to_nothing_inside() {
    let area = Area::radius(4.0);
    let k = area.outline().len();
    for state in [AreaState::Filtered, AreaState::Edit, AreaState::Active] {
        let m = floor(&area, state, C);
        let [width, alpha] = state.look().band;
        assert_eq!((m.lines.len(), m.tris.len()), (k, 2 * k), "{state:?}");
        assert_eq!(band_alphas(&m), [0.0, alpha], "{state:?}");
        for t in &m.tris {
            assert!(t.colours.iter().all(|c| c[..3] == C));
            for (p, c) in t.points.iter().zip(t.colours) {
                let r = p[0].hypot(p[1]);
                // On the outline at full band alpha, `width` in at none.
                if c[3] == alpha {
                    assert!((r - 4.0).abs() < 1e-3, "{state:?} {p:?}");
                } else {
                    assert!((r - (4.0 - width)).abs() < 2e-2, "{state:?} {p:?} {r}");
                }
            }
        }
        assert!(m.lines.iter().all(|l| l.colour[3] == state.look().edge));
    }
}

#[test]
fn a_small_area_keeps_an_open_middle() {
    let plate = Area::radius(0.5);
    let m = floor(&plate, AreaState::Active, C);
    let inner = m
        .tris
        .iter()
        .flat_map(|t| t.points.into_iter().zip(t.colours))
        .filter(|(_, c)| c[3] == 0.0)
        .map(|(p, _)| p[0].hypot(p[1]))
        .fold(f32::INFINITY, f32::min);
    let held = 0.5 * crate::look::AREA_BAND_MAX;
    assert!(held < AREA_BAND_ACTIVE[0]);
    assert!((inner - (0.5 - held)).abs() < 1e-2, "{inner}");
}

#[test]
fn the_band_of_a_concave_path_stays_inside_it() {
    // A U whose middle lies in its notch.
    let area = Area::path(vec![
        [-2.0, -2.0],
        [2.0, -2.0],
        [2.0, 2.0],
        [1.0, 2.0],
        [1.0, -1.0],
        [-1.0, -1.0],
        [-1.0, 2.0],
        [-2.0, 2.0],
    ]);
    assert_eq!(area.validate(), Ok(()));
    for state in [AreaState::Filtered, AreaState::Edit, AreaState::Active] {
        let m = floor(&area, state, C);
        for p in m.tris.iter().flat_map(|t| t.points) {
            assert!(area.contains([0.0; 3], p), "{state:?}: {p:?} outside");
        }
    }
}

#[test]
fn a_square_moves_in_by_the_width_at_every_corner() {
    let inner = inset(&square(2.0), 0.5);
    for (got, want) in inner.iter().zip(square(1.5)) {
        assert!((got[0] - want[0]).abs() < 1e-5 && (got[1] - want[1]).abs() < 1e-5, "{got:?}");
    }
}

#[test]
fn a_live_area_is_its_wall_and_the_active_floor() {
    let area = Area::default();
    let k = area.outline().len();
    let wall = Kind::wall(&area, C);
    let live = live(&area, C);
    assert_eq!(live.lines.len(), wall.lines.len() + k);
    assert_eq!(live.tris.len(), wall.tris.len() + 2 * k);
    // The wall first, as a game draws it, then the floor.
    assert_eq!(live.lines[..wall.lines.len()], wall.lines[..]);
    assert_eq!(live.tris[..wall.tris.len()], wall.tris[..]);
    let floor_lines = &live.lines[wall.lines.len()..];
    assert!(floor_lines.iter().all(|l| l.a[2] == LIFT && l.colour[3] == crate::LINE_ALPHA));
    // A ball keeps its wall's equator: the floor adds the band alone.
    let ball = Area::sphere(2.0);
    let ball_wall = Kind::wall(&ball, C);
    let ball_live = super::live(&ball, C);
    assert_eq!(ball_live.lines.len(), ball_wall.lines.len());
    assert_eq!(ball_live.tris.len(), ball_wall.tris.len() + 2 * ball.outline().len());
}

#[test]
fn the_edit_form_draws_the_edit_floor_under_its_wall() {
    let area = Area::radius(3.0);
    let edit = Kind::Hill(area.clone()).mesh_in(crate::Form::Edit, C);
    let floor = floor(&area, AreaState::Edit, C);
    assert!(floor.lines.iter().all(|l| edit.lines.contains(l)));
    assert!(floor.tris.iter().all(|t| edit.tris.contains(t)));
    // The play form, what a match draws for the marker, keeps the wall alone.
    let play = Kind::Hill(area.clone()).mesh_in(crate::Form::Play, C);
    assert_eq!(play, Kind::wall(&area, C));
}

#[test]
fn only_a_teams_base_owns_its_area() {
    assert!(Kind::FlagReturn(Area::plate()).area_owned());
    assert!(Kind::BombGoal(Area::plate()).area_owned());
    for kind in [
        Kind::Hill(Area::default()),
        Kind::Territory(Area::default()),
        Kind::Site(Area::default()),
        Kind::Goal(Area::plate()),
        Kind::FlagStand,
    ] {
        assert!(!kind.area_owned(), "{}", kind.name());
    }
}
