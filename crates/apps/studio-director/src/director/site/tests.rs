//! The site builder on invented specs and a scripted game. No game runs.

use serde_json::{Value, json};

use super::*;

#[test]
fn curved_shoal_supports_the_landing_on_both_banks() {
    use agent_proto::hot::{COAST_BOUNDS, ISLAND_HALF, ISLAND_V, SHOAL_Z, island_bed};
    for side in [-1., 1.] {
        let x = 1120.;
        let bed = seabed(x, side, true).unwrap();
        assert_hull("island shoal", &bed);
        assert_hull("beach apron", &seabed(x, side, false).unwrap());
        let supported = |u, v, z| hits(&bed, [x + u, side * v, 1.], [x + u, side * v, z]);
        let near = ISLAND_V - ISLAND_HALF;
        let far = ISLAND_V + ISLAND_HALF;
        for u in [-63., 0., 63.] {
            for v in [COAST_BOUNDS[3], near] {
                assert!(supported(u, v, SHOAL_Z - 0.001));
                assert!(!supported(u, v, SHOAL_Z + 0.001));
            }
        }
        for u in [-ISLAND_HALF, 0., ISLAND_HALF] {
            for v in [near, ISLAND_V, far] {
                assert!(supported(u, v, island_bed(v) - 0.001));
                assert!(!supported(u, v, island_bed(v) + 0.001));
            }
        }
        // Outside the island footprint the corners have already deepened.
        assert!(!supported(63., far, island_bed(far) - 0.1));
    }
}

#[test]
fn causeway_slices_close_crown_the_bends_and_shelve_into_the_sea() {
    // An S through five sections, swelling from 4 to 7 half width.
    let sections: Vec<([f32; 2], f32)> = (0..=8)
        .map(|k| {
            let s = k as f32 * 30.;
            ([1200. + 10. * (s / 240. * std::f32::consts::TAU).sin(), 100. + s], 4. + 3. * (k % 3) as f32 / 2.)
        })
        .collect();
    let spit = causeway(&sections, 0.35, 4.).unwrap();
    assert_eq!(spit.len(), 8);
    let height = |u: f32, v: f32| {
        spit.iter()
            .filter(|h| hits(h, [u, v, 2.], [u, v, -3.]))
            .map(|h| {
                // Bisect for the top of this slice.
                let (mut lo, mut hi) = (-3f32, 2f32);
                for _ in 0..40 {
                    let mid = (lo + hi) * 0.5;
                    if hits(h, [u, v, 2.], [u, v, mid]) { lo = mid } else { hi = mid }
                }
                lo
            })
            .fold(f32::NEG_INFINITY, f32::max)
    };
    for (i, h) in spit.iter().enumerate() {
        assert_hull(&format!("causeway slice {i}"), h);
    }
    for (k, &([u, v], half)) in sections.iter().enumerate() {
        // Across the bisector of the bend at this section.
        let ([a, b], [c, d]) = (sections[k.saturating_sub(1)].0, sections[(k + 1).min(8)].0);
        let l = (c - a).hypot(d - b);
        let across = |o: f32| [u + o * (d - b) / l, v - o * (c - a) / l];
        // The crown is level across its full width, joints included.
        for off in [-half + 0.1, 0., half - 0.1] {
            let [x, y] = across(off);
            let z = height(x, y);
            assert!((z - 0.35).abs() < 0.01, "section {k}: crown {z} at {off}");
        }
        // Then it shelves away at one in four: no kerb.
        let [x, y] = across(half + 2.);
        let z = height(x, y);
        assert!((z + 0.15).abs() < 0.05, "section {k}: side {z}");
    }
    // Past both ends the ramps sink at one in six.
    let [u, v] = sections[0].0;
    assert!((height(u, v - 3.) - (0.35 - 0.5)).abs() < 0.05);
}

fn spec(v: Value) -> Spec {
    serde_json::from_value(v).unwrap()
}

fn one(part: Value) -> Spec {
    spec(json!({"parts": [part]}))
}

/// Every kind of part, some of them twice.
fn everything() -> Spec {
    spec(json!({
        "seed": 11, "at": [20, -30], "yaw_deg": 25,
        "parts": [
            {"kind": "wall", "from": [0, 0], "to": [9, 3], "height": 3},
            {"kind": "cover", "at": [2, 2], "yaw_deg": 40, "length": 3, "height": 1.1},
            {"kind": "slab", "at": [5, 5], "size": [6, 4], "z": 3},
            {"kind": "room", "at": [0, 12], "yaw_deg": 15, "size": [12, 9], "height": 3.5,
             "doors": [{"side": "s", "offset": -0.25, "width": 2.4}, {"side": "e", "width": 3, "height": 2.6}]},
            {"kind": "room", "at": [30, 12], "size": [6, 6], "height": 4, "roof": false, "floor": false},
            {"kind": "ramp", "from": [-8, 0, 0.5], "to": [-8, 10, 4], "width": 3},
            {"kind": "ramp", "from": [-20, 0, 4], "to": [-14, 0, 0.5], "width": 2},
            {"kind": "ramp", "from": [-20, 5, 2], "to": [-14, 5, 2], "width": 2},
            {"kind": "tower", "at": [-12, 20], "size": [5, 4], "height": 6},
            {"kind": "tower", "at": [12, 20], "size": [3, 3], "height": 3, "legs": false},
            {"kind": "rocks", "at": [10, -10], "radius": 8, "count": 24, "size": [0.5, 6]},
            {"kind": "rocks", "at": [-10, -10], "radius": 2, "count": 1, "size": [3, 3]},
        ],
    }))
}

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn n3(p: &[f32; 4]) -> [f32; 3] {
    [p[0], p[1], p[2]]
}

/// Closed, convex, outward: every ring lies on a plane of the hull whose
/// normal agrees with the ring's winding, and no corner is in front of any
/// plane, while the hull's own middle is behind all of them.
fn assert_hull(what: &str, h: &Hull) {
    assert!((4..=64).contains(&h.faces.len()), "{what}: {} faces", h.faces.len());
    assert!(!h.planes.is_empty() && h.planes.len() <= 64, "{what}: {} planes", h.planes.len());
    let corners: Vec<[f32; 3]> = h.faces.iter().flat_map(|f| f.ring.iter().copied()).collect();
    let mid = {
        let s = corners.iter().fold([0.0f32; 3], |a, p| [a[0] + p[0], a[1] + p[1], a[2] + p[2]]);
        let k = corners.len() as f32;
        [s[0] / k, s[1] / k, s[2] / k]
    };
    for p in &h.planes {
        let n = n3(p);
        assert!((dot3(n, n) - 1.0).abs() < 1e-3, "{what}: plane {p:?} is not a unit normal");
        for c in &corners {
            assert!(dot3(n, *c) - p[3] <= 2e-3, "{what}: corner {c:?} is in front of {p:?}");
        }
        assert!(dot3(n, mid) - p[3] < -1e-3, "{what}: the middle is not behind {p:?}");
    }
    for f in &h.faces {
        assert!((3..=32).contains(&f.ring.len()), "{what}: a ring of {}", f.ring.len());
        // Newell's normal of the ring must be a plane's, so the winding is
        // counter-clockwise seen from outside.
        let mut n = [0.0f64; 3];
        for i in 0..f.ring.len() {
            let (a, b) = (f.ring[i], f.ring[(i + 1) % f.ring.len()]);
            let (a, b) = ([f64::from(a[0]), f64::from(a[1]), f64::from(a[2])], [f64::from(b[0]), f64::from(b[1]), f64::from(b[2])]);
            n[0] += a[1] * b[2] - a[2] * b[1];
            n[1] += a[2] * b[0] - a[0] * b[2];
            n[2] += a[0] * b[1] - a[1] * b[0];
        }
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        assert!(l > 1e-6, "{what}: a ring with no area");
        let n = [(n[0] / l) as f32, (n[1] / l) as f32, (n[2] / l) as f32];
        assert!(
            h.planes.iter().any(|p| dot3(n3(p), n) > 0.999
                && f.ring.iter().all(|c| (dot3(n3(p), *c) - p[3]).abs() < 2e-3)),
            "{what}: a ring wound against its plane, or off it: {:?}",
            f.ring
        );
    }
}

/// Whether the segment `a..b` passes through the hull's inside.
fn hits(h: &Hull, a: [f32; 3], b: [f32; 3]) -> bool {
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    let d = sub3(b, a);
    for p in &h.planes {
        let (dn, dist) = (dot3(n3(p), d), dot3(n3(p), a) - p[3]);
        if dn.abs() < 1e-9 {
            if dist > 0.0 {
                return false;
            }
        } else {
            let t = -dist / dn;
            if dn < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
        }
    }
    t0 < t1 - 1e-5
}

fn any_hit(b: &Built, a: [f32; 3], c: [f32; 3]) -> bool {
    b.instances.iter().flat_map(|i| &i.hulls).any(|h| hits(h, a, c))
}

fn refused(v: Value, what: &str) {
    let s = spec(v);
    let e = build(&s, "t", None).unwrap_err();
    assert!(e.contains(what), "{e} does not say {what}");
}

#[test]
fn every_kind_of_part_makes_closed_convex_outward_hulls() {
    let built = build(&everything(), "s", None).unwrap();
    assert_eq!(built.report.parts, 12);
    for i in &built.instances {
        assert!(i.hulls.len() <= 16, "{}: {} hulls", i.id, i.hulls.len());
        for (k, h) in i.hulls.iter().enumerate() {
            assert_hull(&format!("{} hull {k}", i.id), h);
        }
    }
    // Each kind alone, too, so a failure names it.
    for part in &everything().parts {
        let built = build(&Spec { parts: vec![part.clone()], ..Spec::default() }, "k", None).unwrap();
        assert!(!built.instances.is_empty(), "{}", part.name());
    }
    let r = &built.report;
    assert_eq!(r.instances, built.instances.len());
    assert!(r.hulls > r.instances && r.faces >= r.hulls * 4);
    assert!(r.bounds.min[0] < r.bounds.max[0] && r.bounds.min[2] < r.bounds.max[2]);
}

#[test]
fn a_part_of_over_sixteen_hulls_splits_into_instances() {
    let built = build(&everything(), "s", None).unwrap();
    let ids: Vec<&str> = built.instances.iter().map(|i| i.id.as_str()).collect();
    // 24 rocks: 16 and 8.
    assert!(ids.contains(&"s:10.0") && ids.contains(&"s:10.1"), "{ids:?}");
    assert_eq!(built.instances.iter().find(|i| i.id == "s:10.0").unwrap().hulls.len(), 16);
    assert_eq!(built.instances.iter().find(|i| i.id == "s:10.1").unwrap().hulls.len(), 8);
    assert!(ids.contains(&"s:0") && ids.contains(&"s:11"), "{ids:?}");
    // A room with two doors on every side.
    let doors: Vec<Value> = ["n", "e", "s", "w"]
        .iter()
        .flat_map(|s| {
            [json!({"side": s, "offset": -0.25, "width": 2}), json!({"side": s, "offset": 0.25, "width": 2})]
        })
        .collect();
    let big = one(json!({"kind": "room", "at": [0, 0], "size": [40, 40], "height": 4, "doors": doors}));
    let built = build(&big, "b", None).unwrap();
    assert!(built.instances.len() == 2 && built.instances[0].hulls.len() == 16, "{}", built.instances.len());
    assert_eq!(built.instances[1].id, "b:0.1");
}

#[test]
fn a_seed_gives_the_same_build_and_another_gives_other_rocks() {
    let rocks = |seed: u64| spec(json!({"seed": seed, "parts": [{"kind": "rocks", "at": [0, 0], "radius": 10, "count": 6, "size": [1, 4]}]}));
    assert_eq!(build(&rocks(5), "r", None).unwrap(), build(&rocks(5), "r", None).unwrap());
    assert_ne!(build(&rocks(5), "r", None).unwrap(), build(&rocks(6), "r", None).unwrap());
    assert_eq!(build(&everything(), "s", None).unwrap(), build(&everything(), "s", None).unwrap());
    // A rock does not change with its neighbours: the first of 3 and of 6 agree.
    let few = spec(json!({"seed": 5, "parts": [{"kind": "rocks", "at": [0, 0], "radius": 10, "count": 3, "size": [1, 4]}]}));
    let (a, b) = (build(&few, "r", None).unwrap(), build(&rocks(5), "r", None).unwrap());
    assert_eq!(a.instances[0].hulls[..3], b.instances[0].hulls[..3]);
}

#[test]
fn a_rock_has_eight_to_fourteen_faces_and_is_sunk_into_the_ground() {
    let flat = Ground { at: [-30.0, -30.0], step: 1.0, size: [61, 61], z: vec![Some(5.0); 61 * 61] };
    for seed in 0..60u64 {
        let s = spec(json!({"seed": seed, "parts": [{"kind": "rocks", "at": [0, 0], "radius": 12, "count": 12, "size": [1, 5]}]}));
        let built = build(&s, "r", Some(&flat)).unwrap();
        for h in &built.instances[0].hulls {
            assert!((8..=14).contains(&h.faces.len()), "seed {seed}: {} faces", h.faces.len());
            assert_hull("rock", h);
            let zs: Vec<f32> = h.faces.iter().flat_map(|f| f.ring.iter().map(|p| p[2])).collect();
            let (lo, hi) = (zs.iter().copied().fold(f32::MAX, f32::min), zs.iter().copied().fold(f32::MIN, f32::max));
            assert!(lo < 5.0 - 0.05 && hi > 5.0, "seed {seed}: {lo}..{hi} against ground 5");
        }
    }
}

#[test]
fn materials_go_by_role() {
    let s = spec(json!({
        "materials": {"wall": "starter/a", "floor": "starter/b", "trim": "shad:c", "rock": "starter/d"},
        "parts": [
            {"kind": "room", "at": [0, 0], "size": [8, 8], "height": 3, "doors": [{"side": "n", "width": 2}]},
            {"kind": "rocks", "at": [20, 0], "radius": 3, "count": 1, "size": [2, 2]},
        ],
    }));
    let built = build(&s, "m", None).unwrap();
    let names = |i: usize| -> std::collections::BTreeSet<String> {
        built.instances[i].hulls.iter().flat_map(|h| h.faces.iter().map(|f| f.material.clone())).collect()
    };
    let room: Vec<String> = names(0).into_iter().collect();
    assert_eq!(room, ["shad:c", "starter/a", "starter/b"]);
    assert_eq!(names(1).into_iter().collect::<Vec<_>>(), ["starter/d"]);
    assert_eq!(build(&one(json!({"kind": "cover", "at": [0, 0], "length": 2, "height": 1})), "m", None).unwrap().instances[0].hulls[0].faces[0].material, "dev");
}

#[test]
fn a_door_is_a_gap_you_can_walk_through() {
    for (at, yaw) in [([0.0f32, 0.0f32], 0.0f32), ([10.0, -4.0], 37.0), ([-3.0, 8.0], 90.0)] {
        let s = spec(json!({
            "at": at, "yaw_deg": yaw,
            "parts": [{"kind": "room", "at": [0, 0], "size": [10, 8], "height": 3, "wall": 0.4,
                       "doors": [{"side": "n", "width": 2}, {"side": "e", "offset": 0.25, "width": 2}]}],
        }));
        let built = build(&s, "d", None).unwrap();
        let (sn, cs) = yaw.to_radians().sin_cos();
        let world = |x: f32, y: f32, z: f32| [at[0] + x * cs - y * sn, at[1] + x * sn + y * cs, z];
        // Out through the middle of the north door, at head height.
        assert!(!any_hit(&built, world(0.0, 0.0, 0.5), world(0.0, 6.0, 0.5)), "north door, yaw {yaw}");
        // Out through the east door, whose middle is 2 wu north of the room's.
        assert!(!any_hit(&built, world(0.0, 2.0, 0.5), world(7.0, 2.0, 0.5)), "east door, yaw {yaw}");
        // Beside the door, over it and through the closed sides: a hit.
        assert!(any_hit(&built, world(3.0, 0.0, 0.5), world(3.0, 6.0, 0.5)), "north wall, yaw {yaw}");
        assert!(any_hit(&built, world(0.0, 0.0, 2.7), world(0.0, 6.0, 2.7)), "lintel, yaw {yaw}");
        assert!(any_hit(&built, world(0.0, 0.0, 0.5), world(0.0, -6.0, 0.5)), "south wall, yaw {yaw}");
        assert!(any_hit(&built, world(0.0, -2.0, 0.5), world(7.0, -2.0, 0.5)), "east wall, yaw {yaw}");
        // The floor and the roof are there.
        assert!(any_hit(&built, world(1.0, 1.0, 0.5), world(1.0, 1.0, -1.0)), "floor");
        assert!(any_hit(&built, world(1.0, 1.0, 0.5), world(1.0, 1.0, 5.0)), "roof");
    }
    let open = one(json!({"kind": "room", "at": [0, 0], "size": [10, 8], "height": 3, "roof": false, "floor": false}));
    let built = build(&open, "d", None).unwrap();
    assert!(!any_hit(&built, [1.0, 1.0, 1.0], [1.0, 1.0, 5.0]));
    assert!(!any_hit(&built, [1.0, 1.0, 1.0], [1.0, 1.0, -1.0]));
}

#[test]
fn a_tower_has_a_way_up_and_a_ramp_slopes() {
    let t = build(&one(json!({"kind": "tower", "at": [0, 0], "size": [6, 6], "height": 5})), "t", None).unwrap();
    // Through the south-east corner's gap at parapet height: open; elsewhere: shut.
    assert!(!any_hit(&t, [2.0, -2.8, 5.2], [6.0, -2.8, 5.2]), "gap east");
    assert!(any_hit(&t, [0.0, 0.0, 5.2], [6.0, 0.0, 5.2]), "east parapet");
    assert!(any_hit(&t, [0.0, 0.0, 5.2], [0.0, 6.0, 5.2]), "north parapet");
    assert!(any_hit(&t, [0.0, 0.0, 5.2], [-6.0, 0.0, 5.2]), "west parapet");
    assert!(any_hit(&t, [0.0, 0.0, 5.2], [0.0, -6.0, 5.2]), "south parapet");
    // A ramp from z 0 to z 4 over 8 wu: the surface is z = x / 2.
    let r = build(&one(json!({"kind": "ramp", "from": [0, 0, 0], "to": [8, 0, 4], "width": 3})), "r", None).unwrap();
    assert!(any_hit(&r, [4.0, 0.0, 3.0], [4.0, 0.0, 1.9]), "under the surface at x 4");
    assert!(!any_hit(&r, [4.0, 0.0, 3.0], [4.0, 0.0, 2.1]), "above the surface at x 4");
    assert!(any_hit(&r, [4.0, 0.0, 0.5], [4.0, 0.0, -0.2]), "its base");
}

#[test]
fn the_site_is_placed_and_turned() {
    let s = spec(json!({
        "at": [100, 50], "yaw_deg": 90,
        "parts": [{"kind": "wall", "from": [0, 0], "to": [4, 0], "height": 2, "thick": 0.4}],
    }));
    let b = build(&s, "w", None).unwrap().report.bounds;
    let near = |a: f32, e: f32| assert!((a - e).abs() < 1e-3, "{a} vs {e}");
    near(b.min[0], 99.8);
    near(b.max[0], 100.2);
    near(b.min[1], 50.0);
    near(b.max[1], 54.0);
    near(b.min[2], -0.15);
    near(b.max[2], 2.0);
}

#[test]
fn a_ground_read_sets_each_parts_base() {
    // The ground rises along x: z = x / 2, from -10 to 10 wu in x.
    let mut z = Vec::new();
    for _ in 0..21 {
        for c in 0..41 {
            z.push(Some(c as f32 * 0.5 - 10.0));
        }
    }
    let ground = Ground { at: [-20.0, -10.0], step: 1.0, size: [41, 21], z };
    let s = spec(json!({
        "sink": 0.5,
        "parts": [
            {"kind": "cover", "at": [0, 0], "length": 4, "height": 1},
            {"kind": "slab", "at": [8, 0], "size": [2, 2], "z": 2, "thick": 0.5},
        ],
    }));
    let b = build(&s, "g", Some(&ground)).unwrap();
    let range = |i: usize| {
        let zs: Vec<f32> = b.instances[i].hulls[0].faces.iter().flat_map(|f| f.ring.iter().map(|p| p[2])).collect();
        (zs.iter().copied().fold(f32::MAX, f32::min), zs.iter().copied().fold(f32::MIN, f32::max))
    };
    // The cover spans x -2..2: lowest ground -1 there.
    let (lo, hi) = range(0);
    assert!((lo - -1.5).abs() < 1e-3 && (hi - 0.0).abs() < 1e-3, "{lo}..{hi}");
    // The slab's top is 2 over the ground at its centre (4): 6.
    let (lo, hi) = range(1);
    assert!((hi - 6.0).abs() < 1e-3 && (lo - 5.5).abs() < 1e-3, "{lo}..{hi}");
    // No ground: base 0.
    let b = build(&s, "g", None).unwrap();
    assert!((b.report.bounds.min[2] - -0.5).abs() < 1e-3);
    // No ground under a part: refused, naming it.
    let mut holey = ground.clone();
    holey.z = vec![None; holey.z.len()];
    let e = build(&s, "g", Some(&holey)).unwrap_err();
    assert!(e.contains("parts[0] (cover)") && e.contains("no ground"), "{e}");
}

#[test]
fn a_spec_is_read_with_its_defaults_and_refuses_what_it_does_not_know() {
    let s = spec(json!({
        "parts": [
            {"kind": "wall", "from": [0, 0], "to": [4, 0], "height": 3},
            {"kind": "room", "at": [0, 0], "size": [8, 8], "height": 3, "doors": [{"side": "w", "width": 2}]},
        ],
    }));
    assert_eq!((s.sink, s.seed, s.materials.wall.as_str()), (0.15, 0, "dev"));
    match &s.parts[0] {
        Part::Wall { thick, .. } => assert_eq!(*thick, 0.15),
        p => panic!("{p:?}"),
    }
    match &s.parts[1] {
        Part::Room { roof, floor, wall, doors, .. } => {
            assert!(*roof && *floor);
            assert_eq!(*wall, 0.15);
            assert_eq!((doors[0].offset, doors[0].height), (0.0, None));
        }
        p => panic!("{p:?}"),
    }
    for bad in [
        json!({"parts": [], "bogus": 1}),
        json!({"parts": [{"kind": "lake"}]}),
        json!({"parts": [{"kind": "cover", "at": [0, 0], "length": 2, "height": 1, "z": 1}]}),
        json!({"parts": [{"kind": "room", "at": [0, 0], "size": [8, 8], "height": 3, "doors": [{"side": "up", "width": 2}]}]}),
        json!({"materials": {"glass": "dev"}}),
    ] {
        assert!(serde_json::from_value::<Spec>(bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn a_spec_that_cannot_be_built_says_which_field() {
    let wall = |extra: Value| {
        let mut p = json!({"kind": "wall", "from": [0, 0], "to": [4, 0], "height": 3});
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        json!({"parts": [p]})
    };
    refused(json!({}), "parts: name at least one");
    refused(json!({"parts": vec![json!({"kind": "wall", "from": [0, 0], "to": [4, 0], "height": 3}); 33]}), "parts: 33");
    refused(json!({"sink": 4, "parts": [{"kind": "cover", "at": [0, 0], "length": 2, "height": 1}]}), "sink");
    refused(json!({"at": [2e5, 0], "parts": [{"kind": "cover", "at": [0, 0], "length": 2, "height": 1}]}), "at:");
    refused(
        json!({"materials": {"wall": ""}, "parts": [{"kind": "cover", "at": [0, 0], "length": 2, "height": 1}]}),
        "materials.wall",
    );
    refused(wall(json!({"height": 0.15})), "parts[0] (wall): height");
    refused(wall(json!({"height": 12.5})), "height");
    refused(wall(json!({"thick": 0.05})), "thick");
    refused(wall(json!({"thick": 2.5})), "thick");
    refused(wall(json!({"to": [0.1, 0]})), "from and to");
    refused(wall(json!({"to": [2000, 0]})), "to");
    let c = |k: &str, v: f64| json!({"parts": [{"kind": "cover", "at": [0, 0], "length": 2, "height": 1, k: v}]});
    refused(c("length", 0.4), "length");
    refused(c("length", 8.5), "length");
    refused(c("height", 0.2), "height");
    refused(c("height", 1.7), "height");
    let slab = |k: &str, v: Value| {
        let mut p = json!({"kind": "slab", "at": [0, 0], "size": [4, 4], "z": 1});
        p[k] = v;
        json!({"parts": [p]})
    };
    refused(slab("size", json!([0.4, 4])), "size");
    refused(slab("size", json!([4, 41])), "size");
    refused(slab("z", json!(31)), "z");
    refused(slab("z", json!(-1)), "z");
    refused(slab("thick", json!(2.5)), "thick");
    let room = |k: &str, v: Value| {
        let mut p = json!({"kind": "room", "at": [0, 0], "size": [10, 10], "height": 3});
        p[k] = v;
        json!({"parts": [p]})
    };
    refused(room("size", json!([1.9, 10])), "size");
    refused(room("size", json!([10, 41])), "size");
    refused(room("height", json!(0.9)), "height");
    refused(room("height", json!(8.5)), "height");
    refused(room("wall", json!(0.05)), "wall");
    refused(room("wall", json!(2.4)), "wall");
    // A wall over a quarter of the smaller side.
    refused(json!({"parts": [{"kind": "room", "at": [0, 0], "size": [4, 4], "height": 3, "wall": 1.2}]}), "wall");
}

#[test]
fn doors_must_fit_the_wall_and_each_other() {
    let room = |doors: Value| json!({"parts": [{"kind": "room", "at": [0, 0], "size": [10, 8], "height": 3, "doors": doors}]});
    refused(room(json!([{"side": "n", "width": 0.4}])), "doors[0].width");
    refused(room(json!([{"side": "n", "width": 8.5}])), "doors[0].width");
    refused(room(json!([{"side": "n", "width": 2, "offset": 0.6}])), "doors[0].offset");
    refused(room(json!([{"side": "n", "width": 2, "height": 0.7}])), "doors[0].height");
    refused(room(json!([{"side": "n", "width": 2, "height": 2.95}])), "doors[0].height");
    // 10 wide north wall: a door of 8 at offset 0.2 runs past the end.
    refused(room(json!([{"side": "n", "width": 8, "offset": 0.2}])), "doors[0]: does not fit");
    // The east wall is 8 - 2 * 0.15 = 7.7 wu between the corners.
    refused(room(json!([{"side": "e", "width": 7.8}])), "doors[0]: does not fit");
    refused(
        room(json!([{"side": "n", "width": 3, "offset": -0.1}, {"side": "n", "width": 3, "offset": 0.1}])),
        "two on side n",
    );
    refused(room(json!(vec![json!({"side": "n", "width": 1.5}); 9])), "doors: 9");
    // Two doors on one side and one on each other, each clear of the next.
    let ok = room(json!([
        {"side": "n", "width": 2, "offset": -0.3}, {"side": "n", "width": 2, "offset": 0.3},
        {"side": "s", "width": 2}, {"side": "e", "width": 2}, {"side": "w", "width": 2, "height": 2}
    ]));
    assert!(build(&spec(ok), "t", None).is_ok());
    // A door's default height clears the room's lintel in the lowest room.
    let low = json!({"parts": [{"kind": "room", "at": [0, 0], "size": [8, 8], "height": 1, "doors": [{"side": "n", "width": 2}]}]});
    assert!(build(&spec(low), "t", None).is_ok());
}

#[test]
fn the_other_parts_check_their_limits() {
    let ramp = |from: Value, to: Value, width: f64| json!({"parts": [{"kind": "ramp", "from": from, "to": to, "width": width}]});
    refused(ramp(json!([0, 0, 0]), json!([8, 0, 4]), 0.5), "width");
    refused(ramp(json!([0, 0, 0]), json!([8, 0, 4]), 10.5), "width");
    refused(ramp(json!([0, 0, 0]), json!([0.4, 0, 4]), 3.0), "from and to");
    refused(ramp(json!([0, 0, 0]), json!([90, 0, 4]), 3.0), "from and to");
    refused(ramp(json!([0, 0, 40]), json!([8, 0, 4]), 3.0), "from z");
    // Its low end is under its own base.
    refused(ramp(json!([0, 0, -2]), json!([8, 0, 4]), 3.0), "0.05 wu above");
    let tower = |k: &str, v: Value| {
        let mut p = json!({"kind": "tower", "at": [0, 0], "size": [6, 6], "height": 5});
        p[k] = v;
        json!({"parts": [p]})
    };
    refused(tower("size", json!([1.1, 6])), "size");
    refused(tower("size", json!([6, 21])), "size");
    refused(tower("height", json!(0.9)), "height");
    refused(tower("height", json!(14.5)), "height");
    let rocks = |k: &str, v: Value| {
        let mut p = json!({"kind": "rocks", "at": [0, 0], "radius": 5, "count": 4, "size": [1, 2]});
        p[k] = v;
        json!({"parts": [p]})
    };
    refused(rocks("radius", json!(0.9)), "radius");
    refused(rocks("radius", json!(41)), "radius");
    refused(rocks("count", json!(0)), "count");
    refused(rocks("count", json!(25)), "count");
    refused(rocks("size", json!([0.1, 2])), "size");
    refused(rocks("size", json!([1, 6.5])), "size");
    refused(rocks("size", json!([3, 2])), "min at most max");
    // The limits themselves are fine.
    let edge = json!({"parts": [
        {"kind": "rocks", "at": [0, 0], "radius": 40, "count": 24, "size": [0.2, 6]},
        {"kind": "tower", "at": [30, 0], "size": [20, 20], "height": 14},
        {"kind": "ramp", "from": [0, 0, 0], "to": [80, 0, 30], "width": 10},
        {"kind": "room", "at": [0, 60], "size": [40, 40], "height": 8, "wall": 2},
    ]});
    assert!(build(&spec(edge), "t", None).is_ok());
}

#[test]
fn a_prefix_is_printable_and_short() {
    let s = one(json!({"kind": "cover", "at": [0, 0], "length": 2, "height": 1}));
    let long = "x".repeat(41);
    for bad in ["", "\u{e9}", long.as_str()] {
        assert!(validate(&s, bad).unwrap_err().contains("prefix"));
    }
    assert!(validate(&s, &"x".repeat(40)).is_ok());
}

/// A scripted game: what it lists, the ground it has, what it holds.
struct Game {
    lists: Vec<&'static str>,
    ground: f32,
    held: Vec<&'static str>,
    calls: Vec<(String, Value)>,
}

impl Game {
    fn new(ground: f32) -> Game {
        Game {
            lists: vec!["edit.map", "world.ground", "world.instance.set", "world.instances", "world.instance.remove"],
            ground,
            held: Vec::new(),
            calls: Vec::new(),
        }
    }

    fn named(&self, method: &str) -> Vec<&Value> {
        self.calls.iter().filter(|c| c.0 == method).map(|c| &c.1).collect()
    }
}

impl GameLink for Game {
    fn has(&self, method: &str) -> bool {
        self.lists.contains(&method)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.calls.push((method.to_owned(), params.clone()));
        match method {
            "edit.map" => Ok(json!({"epoch": 9})),
            "world.ground" => {
                let (w, h) = (params["size"][0].as_u64().unwrap() as usize, params["size"][1].as_u64().unwrap() as usize);
                assert!((1..=4225).contains(&(w * h)), "{w} x {h}");
                assert_eq!(params["live"], true);
                Ok(json!({
                    "at": params["at"], "size": [w, h], "step": params["step"],
                    "z": vec![json!(self.ground); w * h],
                }))
            }
            "world.instances" => Ok(json!({"instances": self.held.iter().map(|id| json!({"id": id})).collect::<Vec<_>>()})),
            "world.instance.remove" => Ok(json!({"removed": params["ids"].as_array().unwrap().len()})),
            "world.instance.set" => Ok(json!({"set": params["instances"].as_array().unwrap().len()})),
            _ => Err(format!("{method}: no")),
        }
    }
}

#[test]
fn without_apply_nothing_is_asked_of_a_game() {
    let v = run(None, &everything(), "s").unwrap();
    assert_eq!(v["report"]["parts"], 12);
    assert_eq!(v["instances"][0]["id"], "s:0");
    assert!(v["instances"][0]["hulls"].as_u64().unwrap() >= 1);
    assert!(v.get("applied").is_none());
    assert!(matches!(run(None, &Spec::default(), "s"), Err(Fail::Invalid(_))));
}

#[test]
fn applying_clears_the_old_reads_the_ground_in_tiles_then_sends_in_chunks() {
    // A long wall: 100 wu, so the ground read takes more than one tile.
    let mut parts = vec![json!({"kind": "wall", "from": [0, 0], "to": [100, 0], "height": 3})];
    for i in 0..20 {
        parts.push(json!({"kind": "cover", "at": [i * 4, 5], "length": 2, "height": 1}));
    }
    let s = spec(json!({"parts": parts}));
    let mut game = Game::new(5.0);
    game.held = vec!["t:0", "t:1.2", "other:1", "tt:3"];
    let v = run(Some(&mut game), &s, "t").unwrap();
    let names: Vec<&str> = game.calls.iter().map(|c| c.0.as_str()).collect();
    assert_eq!(&names[..3], ["edit.map", "world.instances", "world.instance.remove"], "{names:?}");
    assert!(names.iter().filter(|n| **n == "world.ground").count() >= 2, "{names:?}");
    assert_eq!(game.named("world.instance.remove")[0]["ids"], json!(["t:0", "t:1.2"]));
    assert_eq!(game.named("world.instance.remove")[0]["epoch"], 9);
    let sets = game.named("world.instance.set");
    assert_eq!(sets.len(), 2);
    assert_eq!(sets[0]["instances"].as_array().unwrap().len(), 16);
    assert_eq!(sets[1]["instances"].as_array().unwrap().len(), 5);
    assert_eq!(sets[0]["epoch"], 9);
    assert_eq!(v["applied"], 21);
    assert_eq!(v["removed"], 2);
    assert_eq!(v["ground"], true);
    assert_eq!(v["game"].as_array().unwrap().len(), 2);
    // The wire is the spec's wire: id, hulls, faces with rings and materials, planes.
    let first = &sets[0]["instances"][0];
    assert_eq!(first["id"], "t:0");
    let hull = &first["hulls"][0];
    assert!(hull["faces"][0]["ring"][0].as_array().unwrap().len() == 3);
    assert_eq!(hull["faces"][0]["material"], "dev");
    assert!(hull["planes"][0].as_array().unwrap().len() == 4);
    // Grounded on 5: the wall's base is 4.85.
    let z = hull["faces"][0]["ring"][0][2].as_f64().unwrap();
    assert!(z > 4.6 && z < 8.1, "{z}");
    assert!((v["report"]["bounds"]["min"][2].as_f64().unwrap() - 4.85).abs() < 1e-3);
}

#[test]
fn a_game_without_the_ground_or_the_instance_list_still_gets_the_site() {
    let s = one(json!({"kind": "cover", "at": [0, 0], "length": 2, "height": 1}));
    let mut game = Game::new(5.0);
    game.lists = vec!["edit.map", "world.instance.set"];
    let v = run(Some(&mut game), &s, "t").unwrap();
    assert_eq!((v["ground"].clone(), v["removed"].clone(), v["applied"].clone()), (json!(false), json!(0), json!(1)));
    assert_eq!(game.calls.len(), 2);

    let mut dumb = Game::new(0.0);
    dumb.lists = vec!["edit.map"];
    assert!(matches!(run(Some(&mut dumb), &s, "t"), Err(Fail::Game(e)) if e.contains("world.instance.set")));
    // A spec that cannot be built is refused before any game is asked.
    let mut game = Game::new(0.0);
    assert!(matches!(run(Some(&mut game), &Spec::default(), "t"), Err(Fail::Invalid(_))));
    assert!(game.calls.is_empty());
}

#[test]
fn a_ground_read_that_is_too_big_is_refused() {
    // 32 parts a kilometre apart need more than 262,144 samples.
    let mut parts = Vec::new();
    for i in 0..2 {
        parts.push(json!({"kind": "cover", "at": [i as f64 * 900.0, i as f64 * 900.0], "length": 2, "height": 1}));
    }
    let wide = spec(json!({"parts": parts}));
    let mut game = Game::new(0.0);
    let e = run(Some(&mut game), &wide, "t").unwrap_err();
    assert!(matches!(e, Fail::Invalid(m) if m.contains("ground samples")));
}

#[test]
fn the_docs_outpost_example_parses_and_builds() {
    let doc = include_str!("../../../../../../docs/apps/studio/director.md");
    let from = doc.find("director.site '").expect("the outpost example") + "director.site '".len();
    let body = &doc[from..];
    let call: Value = serde_json::from_str(&body[..body.find("}}'").unwrap() + 2]).unwrap();
    assert_eq!(call["prefix"], "outpost");
    let built = build(&spec(call["spec"].clone()), "outpost", None).unwrap();
    assert_eq!(built.report.parts, 5);
    for i in &built.instances {
        for (k, h) in i.hulls.iter().enumerate() {
            assert_hull(&format!("{} hull {k}", i.id), h);
        }
    }
}
