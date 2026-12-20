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
    let k = key(0x3_1234, 0x02bc);
    assert_eq!(k >> 29, KEY_TYPE);
    assert_eq!(decode(k), Some((0x3_1234, 0x02bc)));
    assert_eq!(
        decode(key(1, 0x0401)),
        Some((1, 1)),
        "the generation keeps 10 bits"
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
fn the_generation_wraps_at_ten_bits() {
    let mut s = State::new();
    for round in 0..=0x401u32 {
        s.publish(&[Hull {
            planes: vec![[0.0, 0.0, 1.0, round as f32]],
        }]);
    }
    let k = keys(&mut s);
    assert_eq!(k.len(), 1);
    assert_eq!(
        decode(k[0]),
        Some((0, 1)),
        "1026 publishes, 1025 frees: 1023, back to 0, then 1"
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
    s.overlapping([-1.0; 3], [11.0, 3.0, 3.0], &mut both);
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
fn region_edits_keep_box_hits_in_slot_order_across_freed_and_reused_slots() {
    let mut state = State::new();
    let mut hulls: Vec<_> = (0..107).map(|i| cube((i * 13 % 107) as f32 - 40., 1.)).collect();
    for edit in 0..4 {
        match edit {
            1 => hulls.retain(|h| h.planes[0][3] as i32 % 3 == 0),
            2 => hulls.extend((0..40).map(|i| cube(3. * i as f32 - 90., 2.))),
            3 => hulls.clear(),
            _ => {}
        }
        state.publish(&hulls);
        for i in -90..90 {
            for width in [0., 0.125, 4., 180.] {
                let min = [i as f32, 0.5, 1.];
                let max = [i as f32 + width, 1., 2.];
                let mut expected = vec![42];
                for (idx, slot) in state.slots.iter().enumerate() {
                    if let Some(f) = &slot.face
                        && (0..3).all(|a| f.min[a] <= max[a] && f.max[a] >= min[a])
                    {
                        expected.push(key(idx as u32, slot.generation));
                    }
                }
                let mut got = vec![42];
                state.overlapping(min, max, &mut got);
                assert_eq!(got, expected, "edit {edit}, {min:?}..{max:?}");
            }
        }
    }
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
    let over = MAX_FACES + 4_000;
    s.publish(&planes(over, 0.0));
    assert_eq!(s.stats.faces as usize, MAX_FACES);
    assert_eq!(s.stats.dropped as usize, over - MAX_FACES);
    assert_eq!(keys(&mut s).len(), MAX_FACES);
}

/// `n` one-plane hulls, each one face, the first at height `z0`.
fn planes(n: usize, z0: f32) -> Vec<Hull> {
    (0..n).map(|i| Hull { planes: vec![[0.0, 0.0, 1.0, z0 + i as f32]] }).collect()
}

#[test]
fn two_hundred_thousand_faces_are_all_held() {
    let mut s = State::new();
    s.publish(&planes(200_000, 0.0));
    assert_eq!(s.stats.faces, 200_000);
    assert_eq!(s.stats.dropped, 0);
    let all = keys(&mut s);
    assert_eq!(all.len(), 200_000);
    assert!(all.iter().all(|&k| matches!(s.face(k), Lookup::Live(_))));
}

#[test]
fn a_key_round_trips_at_the_last_slot_and_goes_stale_when_the_slot_is_reused() {
    let mut s = State::new();
    s.publish(&planes(MAX_FACES, 0.0));
    let last = key(0x3_ffff, 0);
    assert_eq!(decode(last), Some((0x3_ffff, 0)));
    let Lookup::Live(face) = s.face(last) else { panic!("the last slot holds a face") };
    assert_eq!(face.plane[3], (MAX_FACES - 1) as f32);
    // Every hull goes and new ones take the same slots, one generation on.
    s.publish(&planes(MAX_FACES, 1e6));
    assert_eq!(s.stats.dropped, 0);
    assert_eq!(s.face(last), Lookup::Stale, "the old generation's key");
    assert!(matches!(s.face(key(0x3_ffff, 1)), Lookup::Live(_)));
}

#[test]
fn a_key_that_is_not_ours_is_stale() {
    let mut s = State::new();
    s.publish(&[cube(0.0, 2.0)]);
    assert_eq!(s.face(3 << 29 | 1), Lookup::Stale);
    assert_eq!(s.face(key(0x3_ffff, 0)), Lookup::Stale, "a slot never made");
}

mod patch_keys {
    use super::*;
    use crate::patches::{Grid, MAX_PATCHES, Set};
    use std::sync::Arc;

    /// A patch at lattice cell `at`, every sample `z` wu above 0, no holes.
    fn flat(at: [i32; 2], z: u16) -> Arc<Grid> {
        let heights = vec![z * 512; 65 * 65];
        Arc::new(Grid::new(at, 0, heights, [0; 64]).expect("4,225 samples"))
    }

    /// The same patch with every sample bent by its column, so no cell is planar.
    fn ramp(at: [i32; 2], z0: i32) -> Arc<Grid> {
        let heights = (0..65 * 65).map(|i| ((i % 65) * (i / 65 % 3)) as u16 * 4).collect();
        Arc::new(Grid::new(at, z0, heights, [0; 64]).expect("4,225 samples"))
    }

    fn set_of(grids: &[Arc<Grid>]) -> Set {
        Set::new().with(grids)
    }

    fn is_patch(k: u32) -> bool {
        k & PATCH_BIT != 0
    }

    #[test]
    fn a_patch_key_round_trips_at_its_field_limits() {
        for (slot, generation, cell, triangle) in [
            (0u8, 0u8, 0u16, 0u8),
            (255, 127, 4095, 1),
            (1, 0, 4095, 0),
            (255, 1, 0, 1),
            (0, 127, 2048, 1),
        ] {
            let k = patch_key(slot, generation, cell, triangle);
            assert_eq!(k >> 29, KEY_TYPE);
            assert!(is_patch(k));
            assert_eq!(decode_patch(k), Some((slot, generation, cell, triangle)));
            assert_eq!(decode(k), None, "a patch key is not a hull key");
        }
        assert_eq!(patch_key(0, 0x80, 0, 0), patch_key(0, 0, 0, 0), "the generation keeps 7 bits");
        assert_eq!(patch_key(0, 0, 0x1000, 0), patch_key(0, 0, 0, 0), "the cell keeps 12 bits");
    }

    #[test]
    fn a_hull_key_never_has_bit_28_and_never_decodes_as_a_patch() {
        for (slot, generation) in [(0u32, 0u16), (0x3_ffff, 0x3ff), (0x3_ffff, 0x7ff), (1, 0x400), (0x1_1234, 0x2bc)] {
            let k = key(slot, generation);
            assert_eq!(k & PATCH_BIT, 0, "{k:#x}");
            assert_eq!(k >> 29, KEY_TYPE);
            assert_eq!(decode_patch(k), None);
            assert_eq!(decode(k), Some((slot, generation & 0x3ff)));
        }
        // Every hull key and every patch key differ, over the extremes of both.
        let hulls = [key(0, 0), key(0x3_ffff, 0x3ff), key(0, 0x3ff), key(0x3_ffff, 0)];
        let patches = [patch_key(0, 0, 0, 0), patch_key(255, 127, 4095, 1), patch_key(0, 127, 0, 0)];
        for h in hulls {
            for p in patches {
                assert_ne!(h, p);
                assert!(h < p, "hull keys are below every patch key");
            }
        }
        assert_eq!(decode(5 << 29 | PATCH_BIT), None);
        assert_eq!(decode_patch(5 << 29 | PATCH_BIT), None, "only type 6");
    }

    #[test]
    fn a_patch_over_a_cube_gives_hull_keys_then_patch_keys_ascending() {
        let mut s = State::new();
        s.publish(&[cube(0.0, 2.0)]);
        let set = set_of(&[flat([0, 0], 1)]);
        let mut out = Vec::new();
        s.query(Some(&set), [0.5, 0.5, 0.0], [1.5, 1.5, 2.0], &mut out);
        let hulls = out.iter().filter(|k| !is_patch(**k)).count();
        let patch = out.iter().filter(|k| is_patch(**k)).count();
        assert_eq!(hulls, 2, "the box is inside the cube in x and y: its z = 0 and z = 2 faces");
        assert_eq!(patch, 9, "a 1 wu box meets 3 x 3 planar cells, a key each");
        assert!(out[..hulls].iter().all(|k| !is_patch(*k)), "hull keys first");
        assert!(out[hulls..].windows(2).all(|w| w[0] < w[1]), "patch keys ascending");
        assert_eq!((s.stats.queries, s.stats.keys, s.stats.patch_keys), (1, 11, 9));
    }

    #[test]
    fn a_query_is_capped_with_the_patches_clipped_first() {
        let mut s = State::new();
        s.publish(&[cube(0.0, 2.0)]);
        let set = set_of(&[flat([0, 0], 1)]);
        let mut out = Vec::new();
        s.query(Some(&set), [0.0, 0.0, 0.0], [32.0, 32.0, 2.0], &mut out);
        assert_eq!(out.len(), MAX_QUERY_KEYS);
        assert_eq!(out.iter().filter(|k| !is_patch(**k)).count(), 6, "no hull face is clipped");
        assert_eq!(s.stats.patch_keys as usize, MAX_QUERY_KEYS - 6);
        assert_eq!(s.stats.clipped as usize, 64 * 64 - (MAX_QUERY_KEYS - 6));
    }

    #[test]
    fn a_patch_key_answers_a_face_and_goes_stale_with_its_generation() {
        let mut s = State::new();
        let set = set_of(&[ramp([0, 0], 0)]);
        let mut out = Vec::new();
        s.query(Some(&set), [1.0, 1.0, -1.0], [1.2, 1.2, 100.0], &mut out);
        assert!(!out.is_empty() && out.iter().all(|k| is_patch(*k)));
        for k in &out {
            let Lookup::Live(f) = s.face_in(Some(&set), *k) else { panic!("live") };
            assert_eq!(f.ring.len(), 3, "a bent cell is two triangles");
            assert!(f.plane[2] > 0.0, "normal up");
            check_face(&f);
        }
        // The same cell, other heights: the slot is kept and the generation bumps.
        let next = set.with(&[ramp([0, 0], 512)]);
        for k in &out {
            assert_eq!(s.face_in(Some(&next), *k), Lookup::Stale);
        }
        assert_eq!(s.face_in(None, out[0]), Lookup::Stale, "no set, no patch");
        assert_eq!((s.stats.children as usize, s.stats.stale as usize), (out.len(), out.len() + 1));
    }

    #[test]
    fn a_planar_cell_is_one_quad_key_and_the_second_triangle_is_stale() {
        let mut s = State::new();
        let set = set_of(&[flat([0, 0], 1)]);
        let Lookup::Live(f) = s.face_in(Some(&set), patch_key(0, 0, 0, 0)) else { panic!("live") };
        assert_eq!(f.ring.len(), 4);
        assert_eq!(f.plane, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!((f.min, f.max), ([0.0, 0.0, 1.0], [0.5, 0.5, 1.0]));
        assert_eq!(s.face_in(Some(&set), patch_key(0, 0, 0, 1)), Lookup::Stale);
    }

    #[test]
    fn along_asks_only_the_cells_under_a_diagonal_track() {
        let mut s = State::new();
        let set = set_of(&[flat([0, 0], 1)]);
        let (from, to) = ([2.0, 2.0, 1.0], [22.0, 22.0, 1.0]);
        let mut out = Vec::new();
        s.query_along(Some(&set), from, to, 0.25, &mut out);
        assert!(!out.is_empty() && out.len() < 400, "{} keys", out.len());
        let mut boxed = Vec::new();
        s.query(Some(&set), [1.75, 1.75, 0.75], [22.25, 22.25, 1.25], &mut boxed);
        assert!(boxed.len() > 1600, "the box is {} keys", boxed.len());
        assert!(out.iter().all(|k| boxed.contains(k)));
    }

    #[test]
    fn a_republish_keeps_the_slot_and_bumps_the_generation_in_the_key() {
        let mut s = State::new();
        let a = set_of(&[flat([3, 4], 1)]);
        let b = a.with(&[flat([3, 4], 2)]);
        let (mut ka, mut kb) = (Vec::new(), Vec::new());
        s.query(Some(&a), [96.5, 128.5, 0.0], [96.6, 128.6, 5.0], &mut ka);
        s.query(Some(&b), [96.5, 128.5, 0.0], [96.6, 128.6, 5.0], &mut kb);
        let (da, db) = (decode_patch(ka[0]).unwrap(), decode_patch(kb[0]).unwrap());
        assert_eq!((da.0, da.2), (db.0, db.2), "the same slot and cell");
        assert_eq!(db.1, (da.1 + 1) & 0x7f);
        assert!(MAX_PATCHES > usize::from(da.0));
    }
}

/// `face_into` and `is_live` answer as `face` does, for hull and patch keys,
/// live and stale, into a buffer that held another face, and count the same.
#[test]
fn face_into_and_is_live_agree_with_face() {
    use crate::patches::{Grid, Set};
    use std::sync::Arc;
    let heights = (0..65 * 65).map(|i| ((i % 65) * (i / 65 % 3)) as u16 * 4).collect();
    let flat = vec![512u16; 65 * 65];
    let set = Set::new().with(&[
        Arc::new(Grid::new([0, 0], 0, heights, [0; 64]).expect("4,225 samples")),
        Arc::new(Grid::new([1, 0], 0, flat, [0; 64]).expect("4,225 samples")),
    ]);
    let mut s = State::new();
    s.publish(&[cube(0.0, 2.0), prism(12)]);
    let mut keys = Vec::new();
    s.query(Some(&set), [0.0, 0.0, -1.0], [40.0, 2.0, 100.0], &mut keys);
    s.publish(&[prism(12)]);
    keys.extend([3 << 29 | 1, key(60_000, 0), patch_key(0, 5, 0, 0), patch_key(1, 0, 3, 1)]);
    let mut buffer = Face::empty();
    let (mut live, mut stale) = (0, 0);
    for k in keys {
        let want = s.face_in(Some(&set), k);
        let before = s.stats;
        let got = s.lookup(Some(&set), k, Some(&mut buffer));
        assert_eq!(s.lookup(Some(&set), k, None), got, "{k:#x}");
        assert_eq!((s.stats.children - before.children, s.stats.stale - before.stale), if got { (2, 0) } else { (0, 2) });
        match want {
            Lookup::Live(f) => {
                assert!(got, "{k:#x}");
                assert_eq!(buffer, f, "{k:#x}");
                live += 1;
            }
            Lookup::Stale => {
                assert!(!got, "{k:#x}");
                stale += 1;
            }
        }
    }
    assert!(live > 0 && stale > 4, "{live} live, {stale} stale");
}
