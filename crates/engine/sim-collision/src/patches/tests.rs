use super::*;

const N: usize = SAMPLES * SAMPLES;

fn grid_with(at: [i32; 2], z0: i32, h: impl Fn(usize, usize) -> u16) -> Grid {
    let mut heights = Vec::with_capacity(N);
    for r in 0..SAMPLES {
        for c in 0..SAMPLES {
            heights.push(h(c, r));
        }
    }
    Grid::new(at, z0, heights, [0; 64]).expect("a full grid")
}

/// Every sample `h / 512` wu above `z0 / 512`.
fn flat(at: [i32; 2], z0: i32, h: u16) -> Grid {
    grid_with(at, z0, |_, _| h)
}

/// Rises 0.5 wu for every 0.5 wu along +x: the plane `z = x` for `at[0] = 0`.
fn ramp(at: [i32; 2]) -> Grid {
    grid_with(at, 0, |c, _| (c * 256) as u16)
}

/// Flat at 0 except sample (10, 11) at 1 wu: cell (10, 10) is not planar.
fn bent() -> Grid {
    grid_with([0, 0], 0, |c, r| if (c, r) == (10, 11) { 512 } else { 0 })
}

fn set_of(grids: Vec<Grid>) -> Set {
    Set::new().with(&grids.into_iter().map(Arc::new).collect::<Vec<_>>())
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

#[test]
fn a_grid_refuses_the_wrong_number_of_heights() {
    assert!(Grid::new([0, 0], 0, vec![0; N - 1], [0; 64]).is_err());
    assert!(Grid::new([0, 0], 0, vec![0; N + 1], [0; 64]).is_err());
    assert!(Grid::new([0, 0], 0, Vec::new(), [0; 64]).is_err());
    let g = Grid::new([3, -2], 512, vec![7; N], [0; 64]).unwrap();
    assert_eq!((g.min, g.max), (7, 7));
}

#[test]
fn a_grid_reads_its_samples_holes_and_box() {
    let mut holes = [0u64; 64];
    holes[3] = 1 << 5;
    let g = Grid::new([1, -1], 1024, (0..N).map(|i| i as u16).collect(), holes).unwrap();
    assert!(near(g.z(2, 1), (1024.0 + (65 + 2) as f32) / 512.0));
    assert_eq!(g.corner(2, 1)[..2], [32.0 + 1.0, -32.0 + 0.5]);
    assert!(g.hole(5, 3) && !g.hole(4, 3) && !g.hole(5, 2));
    let (lo, hi) = g.bounds();
    assert_eq!((lo[..2].to_vec(), hi[..2].to_vec()), (vec![32.0, -32.0], vec![64.0, 0.0]));
    assert!(near(lo[2], 1024.0 / 512.0) && near(hi[2], (1024.0 + (N - 1) as f32) / 512.0));
}

#[test]
fn a_cell_splits_one_way_counter_clockwise() {
    let g = bent();
    let [t0, t1] = g.triangles(10, 10);
    assert_eq!([t0[0], t0[1], t0[2]], [g.corner(10, 10), g.corner(11, 10), g.corner(11, 11)]);
    assert_eq!([t1[0], t1[1], t1[2]], [g.corner(10, 10), g.corner(11, 11), g.corner(10, 11)]);
    assert!(!g.planar(10, 10) && g.planar(9, 9) && g.planar(20, 20));
    let n = normal_of(&g.triangles(0, 0)[0]);
    assert_eq!(n, [0.0, 0.0, 1.0]);
}

#[test]
fn a_ray_down_onto_a_flat_patch_hits_at_its_height() {
    let s = set_of(vec![flat([0, 0], 1024, 0)]); // z 2
    let hit = segment(&s, [5.3, 9.1, 12.0], [0.0, 0.0, -20.0], 1.0).expect("it hits");
    assert!(near(hit.fraction, 0.5), "{}", hit.fraction);
    assert_eq!(hit.plane, [0.0, 0.0, 1.0, 2.0]);
}

#[test]
fn a_ray_onto_a_ramp_hits_the_ramps_plane() {
    let s = set_of(vec![ramp([0, 0])]);
    let hit = segment(&s, [10.0, 6.0, 20.0], [0.0, 0.0, -20.0], 1.0).unwrap();
    assert!(near(hit.fraction, 0.5), "z = x = 10: {}", hit.fraction);
    let h = std::f32::consts::FRAC_1_SQRT_2;
    assert!(near(hit.plane[0], -h) && near(hit.plane[1], 0.0) && near(hit.plane[2], h) && near(hit.plane[3], 0.0), "{:?}", hit.plane);
}

#[test]
fn a_ray_through_a_hole_passes_and_one_beside_it_hits() {
    let mut g = flat([0, 0], 0, 0);
    g.holes[10] = 1 << 10; // cell (10, 10): x and y 5.0 to 5.5
    let s = set_of(vec![g]);
    assert_eq!(segment(&s, [5.25, 5.25, 4.0], [0.0, 0.0, -8.0], 1.0), None);
    assert!(segment(&s, [5.75, 5.25, 4.0], [0.0, 0.0, -8.0], 1.0).is_some());
    assert!(segment(&s, [5.25, 4.75, 4.0], [0.0, 0.0, -8.0], 1.0).is_some());
}

#[test]
fn a_segment_from_below_or_pointing_up_hits_nothing() {
    let s = set_of(vec![flat([0, 0], 0, 0)]);
    assert_eq!(segment(&s, [5.0, 5.0, -4.0], [0.0, 0.0, 8.0], 1.0), None, "up through it");
    assert_eq!(segment(&s, [5.0, 5.0, -4.0], [0.0, 0.0, -8.0], 1.0), None, "down, already below");
    assert_eq!(segment(&s, [5.0, 5.0, 4.0], [0.0, 0.0, 8.0], 1.0), None, "away from it");
    assert_eq!(segment(&s, [5.0, 5.0, 4.0], [3.0, 0.0, 0.0], 1.0), None, "level above it");
    assert_eq!(segment(&s, [5.0, 5.0, 4.0], [0.0, 0.0, 0.0], 1.0), None, "no length");
}

#[test]
fn a_ray_across_two_patches_hits_the_second() {
    // The first is at z 0 and the ray is above it; the second is at z 5.
    let s = set_of(vec![flat([0, 0], 0, 0), flat([1, 0], 2560, 0)]);
    let hit = segment(&s, [20.0, 5.0, 12.0], [30.0, 0.0, -10.0], 1.0).expect("the second");
    assert!(near(hit.fraction, 0.7), "{}", hit.fraction);
    assert_eq!(hit.plane[3], 5.0);
    // Lower, it meets the first.
    let hit = segment(&s, [20.0, 5.0, 3.0], [10.0, 0.0, -6.0], 1.0).unwrap();
    assert!(near(hit.fraction, 0.5), "{}", hit.fraction);
    assert_eq!(hit.plane[3], 0.0);
}

#[test]
fn the_limit_bounds_the_fraction() {
    let s = set_of(vec![flat([0, 0], 0, 0)]);
    let ray = |limit| segment(&s, [5.0, 5.0, 10.0], [0.0, 0.0, -20.0], limit);
    assert_eq!(ray(0.4), None);
    assert!(near(ray(0.6).unwrap().fraction, 0.5));
    assert_eq!(ray(0.0), None);
}

#[test]
fn a_segment_from_outside_the_set_walks_in_and_hits() {
    let s = set_of(vec![flat([0, 0], 0, 0)]);
    let hit = segment(&s, [-20.0, 10.0, 3.0], [60.0, 0.0, -6.0], 1.0).expect("it enters the patch");
    assert!(near(hit.fraction, 0.5), "x 10: {}", hit.fraction);
    assert_eq!(segment(&s, [-20.0, 10.0, 3.0], [10.0, 0.0, -6.0], 1.0), None, "stops short");
    assert_eq!(segment(&s, [-20.0, 40.0, 3.0], [60.0, 0.0, -6.0], 1.0), None, "beside it");
    assert_eq!(segment(&s, [500.0, 10.0, 3.0], [-60.0, 0.0, -6.0], 1.0), None, "far off");
    let hit = segment(&s, [500.0, 10.0, 0.98], [-500.0, 0.0, -1.0], 1.0).expect("far off, long enough");
    assert!(near(hit.fraction, 0.98), "{}", hit.fraction);
}

#[test]
fn a_segment_along_a_patch_edge_hits() {
    let s = set_of(vec![flat([0, 0], 0, 0)]);
    // The track lies on the patch's y = 0 edge, going down.
    let hit = segment(&s, [5.0, 0.0, 1.0], [10.0, 0.0, -2.0], 1.0).expect("on the edge");
    assert!(near(hit.fraction, 0.5), "{}", hit.fraction);
    // Along a shared edge between two patches.
    let s = set_of(vec![flat([0, 0], 0, 0), flat([0, 1], 0, 0)]);
    assert!(segment(&s, [5.0, 32.0, 1.0], [0.0, 0.0, -2.0], 1.0).is_some());
    let hit = segment(&s, [5.0, 20.0, 1.0], [0.0, 24.0, -2.0], 1.0).unwrap();
    assert!(near(hit.fraction, 0.5), "{}", hit.fraction);
}

#[test]
fn a_slanted_segment_walks_cells_in_order_to_the_first_hit() {
    // A 45 degree ramp: a flat-ish ray meets it at x = z.
    let s = set_of(vec![ramp([0, 0])]);
    let hit = segment(&s, [0.2, 3.0, 9.0], [20.0, 0.0, -4.0], 1.0).unwrap();
    // z = 9 - 4t, x = 0.2 + 20t: equal at t = 8.8 / 24.
    assert!(near(hit.fraction, 8.8 / 24.0), "{}", hit.fraction);
}

#[test]
fn height_reads_samples_and_both_triangles_of_a_bent_cell() {
    let g = grid_with([0, 0], 1536, |c, r| ((c * 37 + r * 101) % 4000) as u16);
    let s = set_of(vec![g.clone()]);
    for (c, r) in [(0, 0), (10, 10), (63, 2), (1, 63), (32, 32)] {
        let p = g.corner(c, r);
        let got = height(&s, p[0], p[1]).unwrap();
        assert!(near(got.z, p[2]), "sample ({c}, {r}): {} v {}", got.z, p[2]);
        assert_eq!(got.cell, [c, r]);
    }
    assert_eq!(height(&s, 40.0, 5.0), None, "no patch there");
    assert_eq!(height(&s, -0.5, 5.0), None);

    let s = set_of(vec![bent()]);
    // Cell (10, 10) from (5, 5): triangle 0 is z = 0 over its half, triangle 1 is z = v - u.
    let low = height(&s, 5.4, 5.1).unwrap();
    assert!(near(low.z, 0.0), "triangle 0: {}", low.z);
    assert_eq!(low.normal, [0.0, 0.0, 1.0]);
    let high = height(&s, 5.1, 5.4).unwrap();
    assert!(near(high.z, 0.6), "triangle 1: {}", high.z);
    assert!(high.normal[0] > 0.0 && high.normal[1] < 0.0 && high.normal[2] > 0.0, "{:?}", high.normal);
    assert!(near(height(&s, 5.0, 5.5).unwrap().z, 1.0), "the raised sample is the next cell's p00");
}

#[test]
fn height_flags_a_hole() {
    let mut g = flat([0, 0], 0, 0);
    g.holes[0] = 1;
    let s = set_of(vec![g]);
    assert!(height(&s, 0.25, 0.25).unwrap().hole);
    assert!(!height(&s, 0.75, 0.25).unwrap().hole);
}

fn keys(s: &Set, min: [f32; 3], max: [f32; 3], cap: usize) -> (Vec<PatchKey>, usize) {
    let mut out = Vec::new();
    let clipped = in_box(s, min, max, cap, &mut out);
    (out, clipped)
}

#[test]
fn in_box_gives_a_planar_cell_one_key_and_a_bent_cell_two() {
    let s = set_of(vec![flat([0, 0], 0, 0)]);
    let (k, clipped) = keys(&s, [5.1, 5.1, -1.0], [5.2, 5.2, 1.0], 100);
    assert_eq!((k, clipped), (vec![(0, 0, 10 * 64 + 10, 0)], 0));

    let s = set_of(vec![bent()]);
    let (k, _) = keys(&s, [5.1, 5.1, -1.0], [5.2, 5.2, 1.0], 100);
    assert_eq!(k, vec![(0, 0, 10 * 64 + 10, 0), (0, 0, 10 * 64 + 10, 1)]);
}

#[test]
fn in_box_leaves_out_holes_and_rejects_by_z() {
    let mut g = flat([0, 0], 0, 0);
    g.holes[10] = 1 << 10;
    let s = set_of(vec![g]);
    assert_eq!(keys(&s, [5.1, 5.1, -1.0], [5.2, 5.2, 1.0], 100), (vec![], 0));
    let s = set_of(vec![flat([0, 0], 0, 0)]);
    assert_eq!(keys(&s, [5.1, 5.1, 2.0], [5.2, 5.2, 3.0], 100), (vec![], 0), "above");
    assert_eq!(keys(&s, [5.1, 5.1, -3.0], [5.2, 5.2, -2.0], 100), (vec![], 0), "below");
    assert_eq!(keys(&s, [100.0, 5.1, -1.0], [101.0, 5.2, 1.0], 100), (vec![], 0), "beside");
    // A cell on a ramp whose own z range misses the box, in a patch whose range does not.
    let s = set_of(vec![ramp([0, 0])]);
    assert_eq!(keys(&s, [1.1, 5.1, 20.0], [1.2, 5.2, 21.0], 100).0.len(), 0, "the ramp is at z 1 there");
    assert_eq!(keys(&s, [1.1, 5.1, 0.9], [1.2, 5.2, 1.2], 100).0.len(), 1);
}

#[test]
fn in_box_keys_are_ascending_across_patches() {
    let s = set_of(vec![flat([1, 0], 0, 0), bent(), flat([0, 1], 0, 0)]);
    let (k, clipped) = keys(&s, [4.0, 4.0, -1.0], [70.0, 70.0, 1.0], 1_000_000);
    assert_eq!(clipped, 0);
    assert!(k.windows(2).all(|w| w[0] < w[1]), "ascending and unique");
    assert_eq!(k.iter().map(|k| k.0).collect::<std::collections::BTreeSet<_>>().len(), 3, "all three patches");
}

#[test]
fn in_box_returns_the_clipped_count_at_the_cap() {
    let s = set_of(vec![flat([0, 0], 0, 0)]);
    // Cells 10 to 13 on both axes: 16 keys.
    let (all, _) = keys(&s, [5.1, 5.1, -1.0], [6.9, 6.9, 1.0], 100);
    assert_eq!(all.len(), 16);
    let (some, clipped) = keys(&s, [5.1, 5.1, -1.0], [6.9, 6.9, 1.0], 5);
    assert_eq!((some.len(), clipped), (5, 11));
    assert!(some.windows(2).all(|w| w[0] < w[1]));
    assert!(some.iter().all(|k| all.contains(k)));
    let (none, clipped) = keys(&s, [5.1, 5.1, -1.0], [6.9, 6.9, 1.0], 0);
    assert_eq!((none.len(), clipped), (0, 16));
    // The cap is this call's: keys already in `out` stay and do not count.
    let mut out = vec![(9, 9, 9, 9)];
    assert_eq!(in_box(&s, [5.1, 5.1, -1.0], [6.9, 6.9, 1.0], 5, &mut out), 11);
    assert_eq!(out.len(), 6);
    assert_eq!(out[0], (9, 9, 9, 9));
}

#[test]
fn along_gives_only_cells_under_the_track() {
    let s = set_of(vec![flat([0, 0], 0, 0)]);
    let mut out = Vec::new();
    let clipped = along(&s, [1.0, 1.0, 0.0], [9.0, 9.0, 0.0], 0.1, 1000, &mut out);
    assert_eq!(clipped, 0);
    let (_, boxed) = {
        let (k, c) = keys(&s, [1.0, 1.0, -1.0], [9.0, 9.0, 1.0], 10_000);
        (c, k)
    };
    assert!(out.len() < boxed.len() / 3, "{} of {} in the box", out.len(), boxed.len());
    assert!(out.iter().all(|k| {
        let (c, r) = (i32::from(k.2) % 64, i32::from(k.2) / 64);
        (c - r).abs() <= 2
    }), "every cell is near the diagonal");
    assert!(out.contains(&(0, 0, 4 * 64 + 4, 0)), "the cell the track starts over: x 2.0..2.5");
    assert!(out.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn along_skips_by_z_and_holes_and_clips_at_the_cap() {
    let s = set_of(vec![flat([0, 0], 0, 0)]);
    let mut out = Vec::new();
    assert_eq!(along(&s, [1.0, 1.0, 5.0], [9.0, 9.0, 6.0], 0.1, 1000, &mut out), 0);
    assert!(out.is_empty(), "the track is above the patch");
    let clipped = along(&s, [1.0, 1.0, 0.0], [9.0, 1.0, 0.0], 0.0, 4, &mut out);
    assert_eq!(out.len(), 4);
    assert!(clipped > 0, "a level track along a row is many cells");
    let mut full = Vec::new();
    along(&s, [1.0, 1.0, 0.0], [9.0, 1.0, 0.0], 0.0, 1000, &mut full);
    assert_eq!(out.len() + clipped, full.len());

    let mut g = flat([0, 0], 0, 0);
    g.holes[2] = u64::MAX;
    let s = set_of(vec![g]);
    let mut out = Vec::new();
    along(&s, [1.0, 1.25, 0.0], [9.0, 1.25, 0.0], 0.5, 1000, &mut out);
    assert!(out.iter().all(|k| k.2 / 64 != 2), "row 2 is all hole: {out:?}");
    assert!(!out.is_empty());
}

#[test]
fn publish_keeps_a_slot_and_bumps_a_generation_by_arc() {
    let a = Arc::new(flat([0, 0], 0, 0));
    let b = Arc::new(flat([1, 0], 0, 0));
    let s1 = Set::new().with(&[Arc::clone(&a), Arc::clone(&b)]);
    assert_eq!((s1.slot_at([0, 0]), s1.slot_at([1, 0])), (Some(0), Some(1)));
    assert_eq!((s1.generation(0), s1.generation(1)), (0, 0));

    // The same Arcs, in another order: nothing moves.
    let s2 = s1.with(&[Arc::clone(&b), Arc::clone(&a)]);
    assert_eq!((s2.slot_at([0, 0]), s2.slot_at([1, 0])), (Some(0), Some(1)));
    assert_eq!((s2.generation(0), s2.generation(1)), (0, 0));

    // A new Arc in a cell, equal heights or not: same slot, one more generation.
    let a2 = Arc::new(flat([0, 0], 0, 0));
    let s3 = s2.with(&[Arc::clone(&a2), Arc::clone(&b)]);
    assert_eq!((s3.slot_at([0, 0]), s3.generation(0), s3.generation(1)), (Some(0), 1, 0));

    // A cell that went frees its slot and bumps it; a new cell takes the free slot.
    let s4 = s3.with(&[Arc::clone(&b)]);
    assert_eq!((s4.slot_at([0, 0]), s4.grid(0).is_none(), s4.generation(0)), (None, true, 2));
    let c = Arc::new(flat([5, 5], 0, 0));
    let s5 = s4.with(&[Arc::clone(&b), Arc::clone(&c)]);
    assert_eq!((s5.slot_at([5, 5]), s5.generation(0), s5.slot_at([1, 0])), (Some(0), 2, Some(1)));
    assert_eq!(s5.len(), 2);
}

#[test]
fn publish_drops_a_duplicate_cell_and_the_patches_past_the_slots() {
    let s = set_of(vec![flat([0, 0], 0, 0), flat([0, 0], 512, 0)]);
    assert_eq!(s.len(), 1);
    assert_eq!(s.grid(0).unwrap().z0, 0, "the first wins");
    let many: Vec<Arc<Grid>> = (0..MAX_PATCHES as i32 + 3).map(|i| Arc::new(flat([i, 0], 0, 0))).collect();
    let s = Set::new().with(&many);
    assert_eq!(s.len(), MAX_PATCHES);
    assert_eq!(s.slots().count(), MAX_PATCHES);
}

#[test]
fn face_gives_a_quad_for_a_planar_cell_and_triangles_for_a_bent_one() {
    let s = set_of(vec![flat([0, 0], 512, 0)]); // z 1
    let f = face(&s, 0, 0, 10 * 64 + 10, 0).unwrap();
    assert_eq!(f.ring, vec![[5.0, 5.0, 1.0], [5.5, 5.0, 1.0], [5.5, 5.5, 1.0], [5.0, 5.5, 1.0]]);
    assert_eq!(f.plane, [0.0, 0.0, 1.0, 1.0]);
    assert_eq!((f.min, f.max), ([5.0, 5.0, 1.0], [5.5, 5.5, 1.0]));
    assert_eq!(face(&s, 0, 0, 10 * 64 + 10, 1), None, "a planar cell has no second key");

    let s = set_of(vec![bent()]);
    let t0 = face(&s, 0, 0, 10 * 64 + 10, 0).unwrap();
    let t1 = face(&s, 0, 0, 10 * 64 + 10, 1).unwrap();
    assert_eq!((t0.ring.len(), t1.ring.len()), (3, 3));
    assert_eq!(t0.plane, [0.0, 0.0, 1.0, 0.0]);
    assert!(t1.plane[2] > 0.0 && t1.plane[0] > 0.0);
    // Counter-clockwise: the ring's normal is the plane's.
    let (a, b, c) = (t1.ring[0], t1.ring[1], t1.ring[2]);
    let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    assert!(n[0] * t1.plane[0] + n[1] * t1.plane[1] + n[2] * t1.plane[2] > 0.0);
    assert!(t1.ring.iter().all(|p| near(t1.plane[0] * p[0] + t1.plane[1] * p[1] + t1.plane[2] * p[2], t1.plane[3])));
}

#[test]
fn face_refuses_a_stale_generation_an_empty_slot_a_hole_and_a_bad_cell() {
    let a = Arc::new(flat([0, 0], 0, 0));
    let s1 = Set::new().with(&[Arc::clone(&a)]);
    assert!(face(&s1, 0, 0, 0, 0).is_some());
    let s2 = s1.with(&[Arc::new(flat([0, 0], 0, 0))]);
    assert_eq!(face(&s2, 0, 0, 0, 0), None, "the old key");
    assert!(face(&s2, 0, 1, 0, 0).is_some(), "the new key");
    let s3 = s2.with(&[]);
    assert_eq!(face(&s3, 0, 1, 0, 0), None, "the cell went");
    assert_eq!(face(&s2, 1, 0, 0, 0), None, "no such slot");
    assert_eq!(face(&s2, 0, 1, 4096, 0), None, "no such cell");
    assert_eq!(face(&s2, 0, 1, 0, 2), None, "no such triangle");
    let mut g = flat([0, 0], 0, 0);
    g.holes[0] = 1;
    let s = set_of(vec![g]);
    assert_eq!(face(&s, 0, 0, 0, 0), None, "a hole");
    assert!(face(&s, 0, 0, 1, 0).is_some());
}

#[test]
fn a_published_set_is_read_and_a_cleared_one_is_gone() {
    // One test owns the global set.
    assert!(current().is_none() && !any());
    let a = Arc::new(flat([0, 0], 0, 0));
    publish(vec![Arc::clone(&a)]);
    let now = current().expect("published");
    assert!(any() && now.slot_at([0, 0]).is_some());
    assert!(segment(&now, [5.0, 5.0, 4.0], [0.0, 0.0, -8.0], 1.0).is_some());
    publish(vec![Arc::clone(&a)]);
    assert_eq!(current().unwrap().generation(0), 0, "the same Arc keeps its generation");
    publish(Vec::new());
    assert!(current().is_none() && !any());
    publish(vec![Arc::new(flat([0, 0], 0, 0))]);
    let again = current().unwrap();
    assert_eq!(again.generation(0), 1, "a key from before the clear stays stale");
    assert_eq!(face(&again, 0, 0, 0, 0), None);
    publish(Vec::new());
    assert!(!registered());
    register();
    assert!(registered());
}

#[test]
fn the_section_mesh_and_leaves_partition_exactly_the_non_hole_triangles() {
    let mut grid = ramp([-2, 1]);
    grid.holes[0..8].fill(0xff);
    grid.holes[16] = 0x100;
    let grid = Arc::new(grid);
    let section = grid.section();
    assert_eq!(section.positions().len(), N);
    assert_eq!(section.leaves().len(), 63);
    assert_eq!(section.node_count(), 125);
    let mut indexed = section.triangles().chunks_exact(2);
    for r in 0..CELLS {
        for c in 0..CELLS {
            if grid.hole(c, r) {
                continue;
            }
            let pair = indexed.next().unwrap();
            let positions = |tri: [u16; 3]| tri.map(|v| section.positions()[usize::from(v)]);
            assert_eq!([positions(pair[0]), positions(pair[1])], grid.triangles(c, r));
        }
    }
    assert!(indexed.next().is_none());
    let mut from_leaves = Vec::new();
    for leaf in section.leaves() {
        let start = from_leaves.len();
        for tri in section.leaf_triangles(leaf) {
            for index in tri {
                let v = section.positions()[usize::from(index)];
                assert!((0..3).all(|k| leaf.min[k] <= v[k] && v[k] <= leaf.max[k]));
            }
            from_leaves.push(tri);
        }
        assert!((2..=128).contains(&(from_leaves.len() - start)));
    }
    let mut source = section.triangles().to_vec();
    source.sort_unstable();
    from_leaves.sort_unstable();
    assert_eq!(from_leaves, source);
}

#[test]
fn bsp_bounds_ignore_unused_peaks_and_frustum_checks_stop_at_the_first_visible_leaf() {
    let mut grid = grid_with([0, 0], 0, |c, r| if c == 0 && r == 0 { u16::MAX } else { 512 });
    grid.holes.fill(u64::MAX);
    let empty = Arc::new(grid.clone()).section();
    assert!(empty.bounds().is_none() && empty.triangles().is_empty());
    assert_eq!(empty.node_count(), 0);
    assert!(!empty.any_visible(|_, _| true));
    grid.holes[5] ^= 1 << 14;
    let one = Arc::new(grid).section();
    assert_eq!(one.bounds(), Some(([7., 2.5, 1.], [7.5, 3., 1.])));
    assert_eq!((one.leaves().len(), one.node_count(), one.triangles().len()), (1, 1, 2));

    let full = Arc::new(flat([0, 0], 0, 0)).section();
    assert_eq!((full.leaves().len(), full.node_count()), (64, 127));
    let mut checks = 0;
    assert!(full.any_visible(|_, _| { checks += 1; true }));
    assert_eq!(checks, 7);
    let mut visits = 0;
    full.visit_leaves(|lo, _| lo[0] < 4. && lo[1] < 4., |_| visits += 1);
    assert_eq!(visits, 1);
    assert!(!full.any_visible(|lo, hi| lo[2] <= 4. && hi[2] >= 4.));
}

#[test]
fn staged_sections_are_shared_and_replaced_topology_expires_only_its_own_keys() {
    let a = Arc::new(flat([0, 0], 0, 0));
    let b = Arc::new(flat([1, 0], 0, 0));
    let staged = a.section();
    let before = Set::new().with(&[a.clone(), b.clone()]);
    assert!(Arc::ptr_eq(&staged, before.section(0).unwrap()));
    let mut change = (*b).clone();
    change.holes.fill(u64::MAX);
    let after = before.with(&[Arc::new(change), a]);
    assert!(Arc::ptr_eq(before.section(0).unwrap(), after.section(0).unwrap()));
    assert!(!Arc::ptr_eq(before.section(1).unwrap(), after.section(1).unwrap()));
    assert!(after.section(1).unwrap().bounds().is_none());
    assert_eq!((after.generation(0), after.generation(1)), (0, 1));
    assert!(face(&before, 1, 0, 0, 0).is_some());
    assert!(face(&after, 1, 0, 0, 0).is_none());
    assert!(face(&after, 0, 0, 0, 0).is_some());
    let hit = |set: &Set, x| segment_indexed(set, [x, 0.25, 1.], [0., 0., -2.], 1.);
    assert_eq!(hit(&before, 32.).unwrap().0, [1, 0]);
    assert!(hit(&after, 32.).is_none());
    assert_eq!(hit(&after, 31.99).unwrap().0, [0, 0]);
    assert!(height(&after, 32., 0.25).unwrap().hole);
}

#[test]
fn split_plane_rays_and_diagonal_crossings_match_an_exhaustive_surface_walk() {
    let mut g = grid_with([0, 0], -512, |c, r| ((c * 37 + r * 41 + c * r * 7) % 2048) as u16);
    for (r, row) in g.holes.iter_mut().enumerate() {
        *row = 0x0000_0101_0404_1111u64.rotate_left(r as u32);
    }
    // Both sides of the central split have ground. Otherwise an exhaustive
    // triangle test at the exact corner could count a neighbour's edge while
    // the lattice owner of the vertical ray is a hole.
    g.holes[31..=32].fill(0);
    let set = set_of(vec![g]);
    let section = set.section(0).unwrap();
    for (start, delta) in [
        ([0.125, 3.875, 4.], [31.5, 19.5, -8.]),
        ([31.875, 23.375, 4.], [-31.5, -19.5, -8.]),
        ([30., 0.125, 4.], [-25., 31., -7.]),
        ([1., 31.875, 4.], [22., -31., -7.]),
        ([16., 16., 5.], [0., 0., -9.]),
    ] {
        let mut closest = None::<f64>;
        for r in 0..CELLS {
            for c in 0..CELLS {
                if let Some((t, _)) = cell_hit(section, c, r, wide(start), wide(delta), 1.) {
                    closest = Some(closest.map_or(t, |prior| prior.min(t)));
                }
            }
        }
        let first = segment(&set, start, delta, 1.).map(|hit| hit.fraction);
        assert_eq!(first, closest.map(|t| t as f32), "{start:?} {delta:?}");
    }
}

#[test]
fn sparse_leaf_clipping_preserves_the_first_box_and_track_keys() {
    let mut g = flat([0, 0], 0, 0);
    g.holes.fill(u64::MAX);
    for (c, r) in [(0, 0), (16, 0), (63, 0), (0, 32)] {
        g.holes[r] ^= 1u64 << c;
    }
    let set = set_of(vec![g]);
    let expected = vec![(0, 0, 0, 0), (0, 0, 16, 0)];
    let (found, clipped) = keys(&set, [0., 0., -1.], [32., 32., 1.], 2);
    assert_eq!(found, expected);
    assert_eq!(clipped, 2);
    let mut track = Vec::new();
    assert_eq!(along(&set, [31.99, 0.25, 0.], [0., 0.25, 0.], 0.1, 2, &mut track), 1);
    assert_eq!(track, expected);
}

#[test]
fn retiring_a_patch_preserves_edge_contacts_and_invalidates_only_retired_box_keys() {
    let west = Arc::new(flat([0, 0], 0, 0));
    let east = Arc::new(flat([1, 0], 0, 0));
    let before = Set::new().with(&[west.clone(), east]);
    let after = before.with(&[west.clone(), Arc::new(flat([2, 0], 0, 512))]);
    let at = |s: &Set, x| segment_indexed(s, [x, 5.25, 1.], [0., 0., -2.], 1.);
    assert_eq!(at(&before, 32.).unwrap().0, [1, 0]);
    assert_eq!(at(&after, 32.).unwrap().0, [0, 0]);
    assert!(at(&after, 32.01).is_none());
    for (set, slot, c) in [(&before, 1, 0), (&after, 0, 63)] {
        let expected = vec![(slot, 0, 10 * 64 + c, 0)];
        let (found, clipped) = keys(set, [32., 5.25, -1.], [32., 5.25, 1.], 4);
        assert_eq!((found, clipped), (expected.clone(), 0));
        let mut track = Vec::new();
        assert_eq!(along(set, [32., 5.25, 1.], [32., 5.25, -1.], 0., 4, &mut track), 0);
        assert_eq!(track, expected);
        let (found, _) = keys(set, [32., 5.1, -1.], [32.1, 5.2, 1.], 4);
        assert_eq!(found, expected);
    }
    assert!(face(&after, 1, 0, 640, 0).is_none(), "retired key");
    assert!(face(&after, 1, 1, 640, 0).is_some(), "new owner of slot");
    assert!(face(&after, 0, 0, 703, 0).is_some(), "west retained");
    assert_eq!(height(&after, 32., 5.25).unwrap().cell, [63, 10]);
    let hit = segment_indexed(&after, [32., 2., 1.], [0., 6., -2.], 1.).unwrap();
    assert_eq!(hit.0, [0, 0]);
    assert!(near(hit.1.fraction, 0.5));

    let mut hole = flat([1, 0], 0, 0);
    hole.holes[10] = 1;
    let restored = after.with(&[west, Arc::new(hole)]);
    assert!(height(&restored, 32., 5.25).unwrap().hole);
    assert!(at(&restored, 32.).is_none(), "an explicit hole stays open");
    assert!(keys(&restored, [32., 5.1, -1.], [32.1, 5.2, 1.], 4).0.is_empty());
}

#[test]
fn an_exposed_northeast_corner_is_closed_only_at_the_exact_sample() {
    let set = set_of(vec![ramp([-1, -1])]);
    let hit = height(&set, 0., 0.).unwrap();
    assert_eq!((hit.z, hit.cell), (32., [63, 63]));
    assert_eq!(height(&set, 0.01, 0.), None);
    assert_eq!(height(&set, 0., 0.01), None);
    let at = segment_indexed(&set, [0., 0., 33.], [0., 0., -2.], 1.).unwrap();
    assert_eq!(at.0, [-1, -1]);
    assert!(near(at.1.fraction, 0.5));
    assert_eq!(keys(&set, [0., 0., 31.], [0., 0., 33.], 8).0, [(0, 0, 4095, 0)]);
}
