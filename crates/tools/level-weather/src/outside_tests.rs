use super::*;

/// A flat rectangle at a height, facing up or down.
pub(crate) fn flat([x0, x1, y0, y1]: [f32; 4], z: f32, up: bool) -> Face {
    let mut ring = vec![[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]];
    if !up {
        ring.reverse();
    }
    Face::of(ring)
}

/// A slab: its top and its underside.
pub(crate) fn slab(at: [f32; 4], z: [f32; 2]) -> [Face; 2] {
    [flat(at, z[1], true), flat(at, z[0], false)]
}

pub(crate) const GROUND: [f32; 4] = [-20.0, 20.0, -20.0, 20.0];

pub(crate) fn sky(bounds: [f32; 6]) -> Cluster {
    Cluster { bounds, sky: true }
}

pub(crate) const FIELD: [f32; 6] = [-20.0, 20.0, -20.0, 20.0, 0.0, 8.0];

fn covered(level: &Level, at: [f32; 2]) -> Option<Covered> {
    let near = |i: &usize| (0..2).map(|a| (level.at(*i)[a] - at[a]).abs()).fold(0.0, f32::max);
    let n = (0..level.covered.len()).min_by(|a, b| near(a).total_cmp(&near(b))).unwrap();
    level.covered[n]
}

#[test]
fn only_what_is_under_the_roof_is_covered() {
    let mut faces = vec![flat(GROUND, 0.0, true)];
    faces.extend(slab([-5.0, 5.0, -5.0, 5.0], [3.0, 3.5]));
    let level = Level::new(&faces, &[sky(FIELD)]);
    assert_eq!(covered(&level, [0.0, 0.0]), Some(Covered { floor: 0.0, top: 3.0, ceiling: true }));
    assert_eq!(covered(&level, [10.0, 0.0]), None);
}

/// From above a rock over the ground and a sheet over a floor are the same,
/// so its inside counts, with no ceiling.
#[test]
fn a_rock_may_be_a_roof() {
    let mut faces = vec![flat(GROUND, 0.0, true)];
    faces.extend(slab([-5.0, 5.0, -5.0, 5.0], [-1.0, 3.0]));
    let level = Level::new(&faces, &[sky(FIELD)]);
    assert_eq!(covered(&level, [0.0, 0.0]).map(|c| c.ceiling), Some(false));
}

#[test]
fn a_room_with_a_sky_and_a_roof_is_inside() {
    let mut faces = vec![flat(GROUND, 0.0, true)];
    faces.extend(slab([-5.0, 5.0, -5.0, 5.0], [3.0, 3.2]));
    let room = sky([-5.0, 5.0, -5.0, 5.0, 0.0, 3.0]);
    let cave = Cluster { bounds: FIELD, sky: false };
    let level = Level::new(&faces, &[sky(FIELD), room, cave]);
    assert_eq!(level.outside(), [true, false, false]);
}

#[test]
fn a_level_with_no_sky_has_nothing_outside() {
    let level = Level::new(&[flat(GROUND, 0.0, true)], &[Cluster { bounds: FIELD, sky: false }]);
    assert_eq!((level.outside(), level.dry(&[]).places.len()), (vec![false], 0));
}

#[test]
fn a_surface_faces_the_way_it_is_said_to() {
    let ring = vec![[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0]];
    let back: Vec<_> = ring.iter().rev().copied().collect();
    assert_eq!(Face::new(back, [0.0, 0.0, 1.0]), Face::new(ring.clone(), [0.0, 0.0, 1.0]));
    assert_eq!(Face::new(ring.clone(), [0.0, 0.0, -1.0]).up, -1.0);
    // Turned over about x.
    assert_eq!(Face::of(ring).placed(|[x, y, z]| [x, -y, -z]).up, -1.0);
}

/// Coagulation is closed by one face far over it that looks down.
#[test]
fn the_lid_over_a_level_is_not_a_roof() {
    let mut faces = vec![flat(GROUND, 0.0, true), flat(GROUND, 40.0, false)];
    faces.extend(slab([-5.0, 5.0, -5.0, 5.0], [3.0, 3.5]));
    let level = Level::new(&faces, &[sky(FIELD)]);
    assert_eq!(level.outside(), [true]);
    assert_eq!(covered(&level, [10.0, 0.0]), None);
    assert!(covered(&level, [0.0, 0.0]).is_some());
}
