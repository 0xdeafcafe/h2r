//! Seas round ground made up for them. The water stands at 0.

use std::collections::HashMap;

use super::*;
use crate::{Point, Triangle};

const UP: Point = [0.0, 0.0, 1.0];
const DOWN: Point = [0.0, 0.0, -1.0];

fn quad(p: [Point; 4]) -> [Triangle; 2] {
    [[p[0], p[1], p[2]], [p[0], p[2], p[3]]]
}

fn put(ground: &mut Ground, faces: [Triangle; 2], facing: Point) {
    for face in faces {
        ground.face(face, facing);
    }
}

fn level(ground: &mut Ground, lo: [f32; 2], hi: [f32; 2], z: f32, facing: Point) {
    put(ground, quad([[lo[0], lo[1], z], [hi[0], lo[1], z], [hi[0], hi[1], z], [lo[0], hi[1], z]]), facing);
}

/// The four walls of a box, which face `out`.
fn walls(ground: &mut Ground, lo: Point, hi: Point, out: f32) {
    let wall = |a: [f32; 2], b: [f32; 2]| quad([[a[0], a[1], lo[2]], [b[0], b[1], lo[2]], [b[0], b[1], hi[2]], [a[0], a[1], hi[2]]]);
    put(ground, wall([lo[0], lo[1]], [hi[0], lo[1]]), [0.0, -out, 0.0]);
    put(ground, wall([lo[0], hi[1]], [hi[0], hi[1]]), [0.0, out, 0.0]);
    put(ground, wall([lo[0], lo[1]], [lo[0], hi[1]]), [-out, 0.0, 0.0]);
    put(ground, wall([hi[0], lo[1]], [hi[0], hi[1]]), [out, 0.0, 0.0]);
}

/// An island 40 a side and 3 high on a bed 5 down, with a hall in it whose
/// floor is 2 under the sea and whose walls are 1 thick at the shore.
fn island() -> Ground {
    let mut ground = Ground::default();
    level(&mut ground, [-60.0, -60.0], [60.0, 60.0], -5.0, UP);
    walls(&mut ground, [-20.0, -20.0, -5.0], [20.0, 20.0, 3.0], 1.0);
    level(&mut ground, [-20.0, -20.0], [20.0, 20.0], 3.0, UP);
    walls(&mut ground, [-19.0, -19.0, -2.0], [19.0, 19.0, 2.0], -1.0);
    level(&mut ground, [-19.0, -19.0], [19.0, 19.0], -2.0, UP);
    level(&mut ground, [-19.0, -19.0], [19.0, 19.0], 2.0, DOWN);
    ground
}

fn is_in(reach: &Reach, at: [f32; 2]) -> bool {
    (0..2).all(|k| at[k] >= reach.lo[k] && at[k] <= reach.hi[k])
}

/// Measured on a slanting cut of a face, so the last bits may differ.
fn is_at(height: Option<f32>, want: f32) -> bool {
    height.is_some_and(|z| (z - want).abs() < 1e-4)
}

fn is_drawn(mesh: &Mesh, at: [f32; 2]) -> bool {
    let place = |i: u32| {
        let [x, y] = mesh.corners[i as usize].at;
        [x, y, 0.0]
    };
    mesh.near.iter().chain(&mesh.far).any(|t| crate::height(&t.map(place), at).is_some())
}

#[test]
fn the_sea_is_round_an_island_and_not_in_a_hall_under_its_height() {
    let sea = Sea::of(&island(), 0.0, &[]);
    for at in [[30.0, 0.0], [0.0, -21.0], [59.0, 59.0], [900.0, 0.0]] {
        assert!(sea.is_wet(at), "{at:?}");
    }
    for at in [[0.0, 0.0], [18.5, 18.5], [-10.0, 5.0]] {
        assert!(!sea.is_wet(at), "{at:?} is in the hall");
    }
    let [x, y, z] = sea.middle();
    assert!(sea.is_wet([x, y]) && z == 0.0 && x.abs().max(y.abs()) < 21.0, "beside the island: {x}, {y}");
}

/// A door in the shore wall lets it in.
#[test]
fn a_hall_with_a_way_to_the_sea_is_flooded() {
    let mut ground = Ground::default();
    level(&mut ground, [-60.0, -60.0], [60.0, 60.0], -5.0, UP);
    // Three walls: the side to the east is open.
    for (a, b, facing) in [([-9.0, -9.0], [9.0, -9.0], [0.0, -1.0, 0.0]), ([-9.0, 9.0], [9.0, 9.0], [0.0, 1.0, 0.0]), ([-9.0, -9.0], [-9.0, 9.0], [-1.0, 0.0, 0.0])] {
        put(&mut ground, quad([[a[0], a[1], -5.0], [b[0], b[1], -5.0], [b[0], b[1], 4.0], [a[0], a[1], 4.0]]), facing);
    }
    assert!(Sea::of(&ground, 0.0, &[]).is_wet([0.0, 0.0]));
}

#[test]
fn a_sea_the_level_shuts_in_is_found_from_a_mark_on_it() {
    let mut ground = Ground::default();
    level(&mut ground, [-30.0, -30.0], [30.0, 30.0], -5.0, UP);
    walls(&mut ground, [-30.0, -30.0, -5.0], [30.0, 30.0, 9.0], -1.0);
    assert!(!Sea::of(&ground, 0.0, &[]).is_wet([0.0, 0.0]));
    assert!(Sea::of(&ground, 0.0, &[[4.0, 4.0]]).is_wet([0.0, 0.0]));
}

#[test]
fn boxes_go_down_to_the_bed_out_to_the_horizon_and_not_in_the_hall() {
    let sea = Sea::of(&island(), 0.0, &[]);
    let boxes = sea.boxes(48);
    assert!(boxes.len() <= 48);
    for at in [[30.0, 0.0], [-30.0, 7.0], [0.0, -21.5], [59.0, 59.0], [900.0, 0.0], [0.0, -900.0]] {
        assert!(boxes.iter().any(|b| is_in(b, at)), "{at:?}");
    }
    for at in [[0.0, 0.0], [18.5, 18.5], [-18.5, 5.0]] {
        assert!(!boxes.iter().any(|b| is_in(b, at)), "{at:?} is in the hall");
    }
    assert!(boxes.iter().all(|b| is_at(b.bed, -5.0) && b.roof.is_none()), "{boxes:?}");
}

/// A post in the water, and a tunnel under its bed.
#[test]
fn a_post_is_no_hole_in_a_box_and_a_tunnel_is_under_it() {
    let mut ground = Ground::default();
    level(&mut ground, [-60.0, -60.0], [60.0, 60.0], -5.0, UP);
    walls(&mut ground, [-1.0, -1.0, -5.0], [1.0, 1.0, 2.0], 1.0);
    level(&mut ground, [-1.0, -1.0], [1.0, 1.0], 2.0, UP);
    assert_eq!(Sea::of(&ground, 0.0, &[]).boxes(48).len(), 1);
    level(&mut ground, [20.0, -60.0], [24.0, 60.0], -6.0, DOWN);
    level(&mut ground, [20.0, -60.0], [24.0, 60.0], -8.0, UP);
    let boxes = Sea::of(&ground, 0.0, &[]).boxes(48);
    let over = boxes.iter().find(|b| is_in(b, [22.0, 0.0])).expect("the sea over the tunnel");
    assert!(is_at(over.bed, -5.0) && is_at(over.roof, -6.0), "{over:?}");
}

#[test]
fn the_mesh_has_no_crack_and_is_fine_at_the_shore_and_wide_far_out() {
    let sea = Sea::of(&island(), 0.0, &[]);
    let mesh = sea.mesh(512.0);
    assert!(mesh.near.len() + mesh.far.len() <= MOST);
    let at = |i: u32| mesh.corners[i as usize].at;
    let mut edges: HashMap<(u32, u32), usize> = HashMap::new();
    let (mut by_shore, mut widest) = (0.0f32, 0.0f32);
    for &[a, b, c] in mesh.near.iter().chain(&mesh.far) {
        let (p, q, r) = (at(a), at(b), at(c));
        assert!((q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]) > 0.0, "it faces up");
        let long = (q[0] - r[0]).hypot(q[1] - r[1]);
        widest = widest.max(long);
        if q.iter().all(|v| v.abs() < 40.0) {
            by_shore = by_shore.max(long);
        }
        for (a, b) in [(a, b), (b, c), (c, a)] {
            *edges.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    assert!(by_shore <= FINE && widest >= 64.0, "{by_shore} at the shore, {widest} far out");
    // An edge with one triangle is at the shore or past the horizon.
    for ((a, b), n) in edges {
        assert!(n <= 2);
        let is_end = [a, b].iter().all(|&i| mesh.corners[i as usize].shows < 0.2);
        let by_island = [a, b].iter().all(|&i| at(i).iter().all(|v| v.abs() <= 21.0));
        assert!(n == 2 || is_end || by_island, "a crack at {:?}, {:?}", at(a), at(b));
    }
}

#[test]
fn it_is_drawn_from_the_shore_to_the_horizon_and_not_in_the_hall() {
    let sea = Sea::of(&island(), 0.0, &[]);
    let mesh = sea.mesh(512.0);
    for at in [[20.6, 0.3], [0.3, -20.6], [45.1, 45.2], [500.3, 1.1], [-3.7, 900.2]] {
        assert!(is_drawn(&mesh, at), "{at:?}");
    }
    for at in [[0.1, 0.1], [18.1, 18.2], [-18.1, 5.1]] {
        assert!(!is_drawn(&mesh, at), "{at:?} is in the hall");
    }
    let shows = |at: [f32; 2]| mesh.corners.iter().min_by(|a, b| {
        let far = |c: &Corner| (c.at[0] - at[0]).hypot(c.at[1] - at[1]);
        far(a).total_cmp(&far(b))
    });
    let (here, edge) = (shows([22.0, 0.0]).unwrap(), mesh.corners.iter().map(|c| c.shows).fold(1.0, f32::min));
    assert_eq!((here.waves, here.shows, edge), (1.0, 1.0, 0.0));
    assert!(mesh.near.iter().flatten().all(|&i| mesh.corners[i as usize].shows == 1.0), "it fades past the level alone");
    assert_eq!(mesh, Sea::of(&island(), 0.0, &[]).mesh(512.0), "the same on every machine");
}

/// A level so wide that small squares all over it would be far too many.
#[test]
fn a_wide_level_s_sea_keeps_to_its_triangles() {
    let mut ground = Ground::default();
    level(&mut ground, [-900.0, -900.0], [900.0, 900.0], -5.0, UP);
    for i in 0..64 {
        let at = [(i % 8) as f32 * 200.0 - 700.0, (i / 8) as f32 * 200.0 - 700.0];
        walls(&mut ground, [at[0], at[1], -5.0], [at[0] + 20.0, at[1] + 20.0, 3.0], 1.0);
        level(&mut ground, at, at.map(|v| v + 20.0), 3.0, UP);
    }
    let mesh = Sea::of(&ground, 0.0, &[]).mesh(256.0);
    let count = mesh.near.len() + mesh.far.len();
    assert!((MOST / 8..=MOST).contains(&count), "{count}");
}

/// The strip Halo 2 blends the beach with lies on the water.
#[test]
fn what_lies_on_the_water_is_no_ground() {
    let mut ground = island();
    level(&mut ground, [20.0, -30.0], [30.0, 30.0], 0.02, UP);
    assert!(Sea::of(&ground, 0.0, &[]).is_wet([25.0, 0.0]));
}

#[test]
fn a_click_meets_it_everywhere_but_in_the_hall_and_once() {
    let cover = Sea::of(&island(), 0.0, &[]).cover();
    let hits = |at: [f32; 2]| cover.iter().filter(|[lo, hi]| (0..2).all(|k| at[k] > lo[k] && at[k] < hi[k])).count();
    for at in [[30.1, 0.1], [-59.1, 40.1], [900.1, 900.1], [0.1, -2_000.1]] {
        assert_eq!(hits(at), 1, "{at:?}");
    }
    assert_eq!(hits([0.1, 0.1]), 0);
}

#[test]
fn a_level_with_no_ground_is_all_sea() {
    let sea = Sea::of(&Ground::default(), 3.0, &[]);
    assert!(sea.is_wet([0.0, 0.0]));
    assert_eq!((sea.boxes(48).len(), sea.boxes(48)[0].bed), (1, None));
    assert!(!sea.mesh(512.0).far.is_empty());
}
