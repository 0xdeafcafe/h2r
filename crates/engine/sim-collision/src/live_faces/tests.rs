use super::*;
use crate::hulls::{self, Hull};

/// The box `at..at + size` along x, `0..size` along y and z.
fn cube(at: f32, size: f32) -> Hull {
    Hull {
        planes: vec![
            [1.0, 0.0, 0.0, at + size],
            [-1.0, 0.0, 0.0, -at],
            [0.0, 1.0, 0.0, size],
            [0.0, -1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, size],
            [0.0, 0.0, -1.0, 0.0],
        ],
    }
}

/// A triangular prism: x in `0..2`, y and z above 0, below `y + z = 2`.
fn wedge() -> Hull {
    let s = std::f32::consts::FRAC_1_SQRT_2;
    Hull {
        planes: vec![
            [1.0, 0.0, 0.0, 2.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, -1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 0.0],
            [0.0, s, s, 2.0 * s],
        ],
    }
}

/// A prism of `sides` sides, radius 1, z in `0..1`.
fn prism(sides: usize) -> Hull {
    let mut planes = Vec::new();
    for k in 0..sides {
        let a = std::f32::consts::TAU * k as f32 / sides as f32;
        planes.push([a.cos(), a.sin(), 0.0, 1.0]);
    }
    planes.push([0.0, 0.0, 1.0, 1.0]);
    planes.push([0.0, 0.0, -1.0, 0.0]);
    Hull { planes }
}

fn keys(state: &mut State) -> Vec<u32> {
    let mut out = Vec::new();
    state.overlapping([-1e9; 3], [1e9; 3], &mut out);
    out
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn check_face(f: &Face) {
    let n = f.plane;
    for p in &f.ring {
        let off = n[0] * p[0] + n[1] * p[1] + n[2] * p[2] - n[3];
        assert!(
            off.abs() < 1e-4,
            "corner {p:?} is {off} off its plane {n:?}"
        );
    }
    let c = cross(sub(f.ring[1], f.ring[0]), sub(f.ring[2], f.ring[0]));
    assert!(
        c[0] * n[0] + c[1] * n[1] + c[2] * n[2] > 0.0,
        "wound against its normal {n:?}"
    );
}

#[test]
fn the_key_packs_type_generation_and_slot() {
    let k = key(0x1234, 0x0abc);
    assert_eq!(k >> 29, KEY_TYPE);
    assert_eq!(decode(k), Some((0x1234, 0x0abc)));
    assert_eq!(
        decode(key(1, 0x2001)),
        Some((1, 1)),
        "the generation keeps 13 bits"
    );
    assert_eq!(decode(5 << 29 | 7), None);
    assert_eq!(decode(0), None);
}

#[test]
fn a_cube_gives_six_quads_wound_outward() {
    let faces = hulls::faces(&cube(0.0, 2.0));
    assert_eq!(faces.len(), 6);
    for f in &faces {
        assert_eq!(f.ring.len(), 4);
        check_face(f);
        let size = sub(f.max, f.min);
        assert_eq!(
            size.iter().filter(|s| (**s - 2.0).abs() < 1e-4).count(),
            2,
            "{size:?}"
        );
    }
    let top = faces
        .iter()
        .find(|f| f.plane == [0.0, 0.0, 1.0, 2.0])
        .expect("a top");
    assert_eq!(top.min, [0.0, 0.0, 2.0]);
    assert_eq!(top.max, [2.0, 2.0, 2.0]);
}

#[test]
fn a_wedge_gives_its_five_faces() {
    let faces = hulls::faces(&wedge());
    assert_eq!(faces.len(), 5);
    let mut corners: Vec<usize> = faces.iter().map(|f| f.ring.len()).collect();
    corners.sort();
    assert_eq!(corners, [3, 3, 4, 4, 4]);
    faces.iter().for_each(check_face);
}

#[test]
fn a_plane_with_no_area_is_left_out() {
    let mut h = cube(0.0, 2.0);
    h.planes.push([1.0, 0.0, 0.0, 2.0]);
    h.planes.push([0.0, 0.0, 0.0, 1.0]);
    assert_eq!(
        hulls::faces(&h).len(),
        6,
        "a repeated plane and a zero normal add none"
    );
}

#[test]
fn a_twelve_sided_prisms_caps_are_two_fans_of_at_most_eight() {
    let faces = hulls::faces(&prism(12));
    assert_eq!(faces.len(), 12 + 4);
    let top: Vec<usize> = faces
        .iter()
        .filter(|f| f.plane[2] > 0.0)
        .map(|f| f.ring.len())
        .collect();
    let bottom: Vec<usize> = faces
        .iter()
        .filter(|f| f.plane[2] < 0.0)
        .map(|f| f.ring.len())
        .collect();
    assert_eq!(top, [8, 6]);
    assert_eq!(bottom, [8, 6]);
    for f in &faces {
        assert!(f.ring.len() <= MAX_RING);
        check_face(f);
    }
}

#[test]
fn publishing_the_same_hulls_twice_keeps_every_key() {
    let mut s = State::new();
    s.publish(&[cube(0.0, 2.0), wedge()]);
    let first = keys(&mut s);
    assert_eq!(first.len(), 11);
    s.publish(&[cube(0.0, 2.0), wedge()]);
    assert_eq!(keys(&mut s), first);
    s.publish(&[wedge(), cube(0.0, 2.0)]);
    assert_eq!(keys(&mut s), first, "order does not matter");
    assert_eq!(s.stats.faces, 11);
}

#[test]
fn a_removed_hull_goes_stale_and_the_others_stay_live() {
    let mut s = State::new();
    let (a, b) = (cube(0.0, 2.0), cube(10.0, 2.0));
    s.publish(&[a, b.clone()]);
    let mut gone = Vec::new();
    s.overlapping([0.0; 3], [3.0; 3], &mut gone);
    let mut stays = Vec::new();
    s.overlapping([10.0, 0.0, 0.0], [13.0, 3.0, 3.0], &mut stays);
    assert_eq!((gone.len(), stays.len()), (6, 6));
    s.publish(&[b]);
    for k in &gone {
        assert_eq!(s.face(*k), Lookup::Stale);
    }
    for k in &stays {
        assert!(matches!(s.face(*k), Lookup::Live(_)));
    }
    assert_eq!(keys(&mut s), stays);
    assert_eq!((s.stats.children, s.stats.stale), (6, 6));
}

#[test]
fn a_new_hull_in_a_freed_slot_has_another_generation() {
    let mut s = State::new();
    s.publish(&[cube(0.0, 2.0)]);
    let old = keys(&mut s);
    s.publish(&[]);
    s.publish(&[cube(5.0, 1.0)]);
    let new = keys(&mut s);
    assert_eq!(new.len(), 6);
    let slots = |k: &[u32]| k.iter().map(|k| decode(*k).unwrap().0).collect::<Vec<_>>();
    assert_eq!(slots(&old), slots(&new), "the slots are reused");
    for (o, n) in old.iter().zip(&new) {
        assert_ne!(o, n);
        assert_eq!(s.face(*o), Lookup::Stale);
        assert!(matches!(s.face(*n), Lookup::Live(_)));
    }
}

#[test]
fn the_generation_wraps_at_thirteen_bits() {
    let mut s = State::new();
    for round in 0..=0x2000u32 {
        s.publish(&[Hull {
            planes: vec![[0.0, 0.0, 1.0, round as f32]],
        }]);
    }
    let k = keys(&mut s);
    assert_eq!(k.len(), 1);
    assert_eq!(
        decode(k[0]),
        Some((0, 1)),
        "8193 publishes, 8192 frees, back to 0 then 1"
    );
}

#[test]
fn overlapping_returns_only_the_faces_a_box_touches_ascending() {
    let mut s = State::new();
    s.publish(&[cube(0.0, 2.0), cube(10.0, 2.0)]);
    let mut out = Vec::new();
    s.overlapping([1.9, 0.9, 0.9], [3.0, 1.1, 1.1], &mut out);
    assert_eq!(out.len(), 1, "only the face at x = 2");
    let Lookup::Live(f) = s.face(out[0]) else {
        panic!("live")
    };
    assert_eq!(f.plane, [1.0, 0.0, 0.0, 2.0]);

    let mut both = Vec::new();
    s.overlapping([-1.0; 3], [11.0, 1.0, 1.0], &mut both);
    assert_eq!(
        both.len(),
        12 - 1,
        "a long box meets every face but the far end's x = 12"
    );
    assert!(both.windows(2).all(|w| w[0] < w[1]), "ascending");

    let mut none = vec![7];
    s.overlapping([100.0; 3], [101.0; 3], &mut none);
    assert_eq!(none, [7], "it appends, and nothing met");
    assert_eq!((s.stats.queries, s.stats.keys), (3, 12));
}

#[test]
fn an_empty_publish_makes_overlapping_write_nothing() {
    let mut s = State::new();
    s.publish(&[cube(0.0, 2.0)]);
    s.publish(&[]);
    assert!(keys(&mut s).is_empty());
    assert_eq!(s.stats.faces, 0);
    assert!(keys(&mut State::new()).is_empty());
}

#[test]
fn faces_past_the_limit_are_counted_not_held() {
    let mut s = State::new();
    let hulls: Vec<Hull> = (0..70_000)
        .map(|i| Hull {
            planes: vec![[0.0, 0.0, 1.0, i as f32]],
        })
        .collect();
    s.publish(&hulls);
    assert_eq!(s.stats.faces as usize, MAX_FACES);
    assert_eq!(s.stats.dropped, 70_000 - MAX_FACES as u32);
    assert_eq!(keys(&mut s).len(), MAX_FACES);
}

#[test]
fn a_key_that_is_not_ours_is_stale() {
    let mut s = State::new();
    s.publish(&[cube(0.0, 2.0)]);
    assert_eq!(s.face(3 << 29 | 1), Lookup::Stale);
    assert_eq!(s.face(key(60_000, 0)), Lookup::Stale, "a slot never made");
}
