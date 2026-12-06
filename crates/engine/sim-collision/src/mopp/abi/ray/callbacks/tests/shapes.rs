//! The sphere `0x002deda0`, box `0x002fe550` and triangle `0x002fcc80`
//! casts, the sweep shape's forward and the abstract shape's `_purecall`.
use super::*;

const SHAPE_VT: u32 = ARENA + 0x4800;
const CHILD: u32 = ARENA + 0x4900;
const CHILD_VT: u32 = ARENA + 0x4980;

/// The ray scene of [`ray_scene`] with retail's cast constants and `SHAPE`
/// given the vtable whose `vt[+0x20]` is `cast`.
fn shape_scene(cast: u32, from: [f32; 3], to: [f32; 3]) -> Guest {
    let mut g = ray_scene(from, to);
    for (at, v) in [
        (layout::ZERO, 0),
        (data::HUNDRED, f(100.0)),
        (data::EDGE_TOLERANCE, f(-1e-4)),
        (SHAPE, SHAPE_VT),
        (SHAPE_VT + 0x20, cast),
        (INPUT + 0x0c, 0),
        (INPUT + 0x1c, 0),
    ] {
        g.set_u32(at, v).unwrap();
    }
    for k in 0..4 {
        g.set_u32(data::ONES + 4 * k, f(1.0)).unwrap();
        g.set_u32(data::SIGNS + 4 * k, 0x8000_0000).unwrap();
    }
    g
}

fn sphere_scene(radius: f32, from: [f32; 3], to: [f32; 3]) -> Guest {
    let mut g = shape_scene(target::SPHERE_CAST, from, to);
    g.set_u32(SHAPE + 0x0c, f(radius)).unwrap();
    g
}

fn box_scene(h: [f32; 3], from: [f32; 3], to: [f32; 3]) -> Guest {
    let mut g = shape_scene(target::BOX_CAST, from, to);
    for (k, v) in h.into_iter().chain([0.0]).enumerate() {
        g.set_u32(SHAPE + 0x10 + 4 * k as u32, f(v)).unwrap();
    }
    g
}

/// The triangle (0,0,0), (1,0,0), (0,1,0), wound about +z.
fn triangle_scene(from: [f32; 3], to: [f32; 3]) -> Guest {
    let mut g = shape_scene(target::TRIANGLE_CAST, from, to);
    for (i, p) in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into_iter().enumerate() {
        for (k, c) in p.into_iter().chain([0.0]).enumerate() {
            g.set_u32(SHAPE + 0x10 * (i as u32 + 1) + 4 * k as u32, f(c)).unwrap();
        }
    }
    g
}

/// The cast through [`convex_cast`] with the hit's `fraction`.
fn run(g: &Guest, control: u16, fraction: f32) -> Result<(Option<Hit>, u16), Bail> {
    let mut fp = Fp::guest(0x1f80);
    let fpu = X87::new(control);
    let precision = Precision::from_control(control)?;
    let hit = convex_cast(g, &mut fp, &fpu, precision, SHAPE, INPUT, f(fraction), STACK - 0x100)?;
    assert!(fp.exact());
    Ok((hit, fpu.flags()))
}

fn collected(g: &Guest) -> (u8, u32, [u32; 3]) {
    let normal = [0x1c, 0x20, 0x24].map(|o| g.u32(RESULT + o).unwrap());
    (g.u8(COLLECTOR + 0x10).unwrap(), g.u32(RESULT + 0x18).unwrap(), normal)
}

fn near(a: u32, b: f32) -> bool {
    (f32::from_bits(a) - b).abs() < 1e-3
}

#[test]
fn a_ray_into_the_sphere_reaches_the_phantom_collector_in_every_precision() {
    for control in [0x027f, 0x007f, 0x037f] {
        let mut g = sphere_scene(1.0, [0.0, 0.0, 3.0], [0.0, 0.0, -1.0]);
        cast(&mut g, control);
        assert_eq!(collected(&g), (1, f(0.5), [0, 0, f(1.0)]), "control {control:#x}");
    }
}

#[test]
fn the_sphere_cast_takes_the_closest_point_for_a_long_ray_and_ignores_the_hits_fraction() {
    // `|d|^2 r^2 100 < b^2`: the root from the closest point (the origin).
    let g = sphere_scene(1.0, [0.0, 0.0, 30.0], [0.0, 0.0, -10.0]);
    let hit = run(&g, 0x027f, 0.0).unwrap().0.unwrap();
    assert_eq!((hit.key, hit.fraction), (u32::MAX, f(0.725)));
    assert!(near(hit.normal[2], 1.0) && hit.normal[..2] == [0, 0] && hit.normal[3] == 0, "{:x?}", hit.normal);
}

#[test]
fn a_ray_away_from_beside_inside_or_short_of_the_sphere_misses() {
    for (from, to) in [
        // Heading out.
        ([0.0, 0.0, 3.0], [0.0, 0.0, 5.0]),
        // Beside it.
        ([2.0, 0.0, 3.0], [2.0, 0.0, -1.0]),
        // From inside: the root is behind the start.
        ([0.0, 0.0, 0.5], [0.0, 0.0, -3.0]),
        // Far off and shorter than the radius.
        ([0.0, 0.0, 20.0], [0.0, 0.0, 19.5]),
    ] {
        let g = sphere_scene(1.0, from, to);
        assert_eq!(run(&g, 0x027f, 1.0).unwrap().0, None, "{from:?} to {to:?}");
    }
}

#[test]
fn a_ray_into_the_box_reaches_the_phantom_collector_in_every_precision() {
    for control in [0x027f, 0x007f, 0x037f] {
        let mut g = box_scene([1.0, 2.0, 3.0], [0.0, 0.0, 5.0], [0.0, 0.0, -5.0]);
        cast(&mut g, control);
        assert_eq!(collected(&g), (1, f(0.2), [0, 0, f(1.0)]), "control {control:#x}");
    }
}

#[test]
fn the_box_cast_takes_the_last_face_entered_and_the_hits_fraction_as_exit() {
    // Into +z at 1/9, then +x at 0.5: the hit is the x face.
    let g = box_scene([1.0, 2.0, 3.0], [1.5, 0.0, 3.5], [0.5, 0.0, -1.0]);
    let hit = run(&g, 0x027f, 1.0).unwrap().0;
    assert_eq!(hit, Some(Hit { normal: [f(1.0), 0, 0, 0], key: u32::MAX, fraction: f(0.5) }));
    // The -x face from below.
    let g = box_scene([1.0, 2.0, 3.0], [-3.0, 0.0, 0.0], [3.0, 0.0, 0.0]);
    let hit = run(&g, 0x027f, 1.0).unwrap().0.unwrap();
    assert_eq!((hit.normal, hit.fraction), ([f(-1.0), 0, 0, 0], f(1.0 / 3.0)));
    // An exit (the hit's fraction) below the entry misses.
    assert_eq!(run(&g, 0x027f, 0.25).unwrap().0, None);
}

#[test]
fn a_ray_from_inside_past_or_short_of_the_box_misses() {
    for (from, to) in [
        ([0.0, 0.0, 0.0], [0.0, 0.0, 9.0]),
        ([0.0, 0.0, 5.0], [0.0, 0.0, 4.0]),
        ([0.0, 5.0, 5.0], [0.0, 5.0, -5.0]),
        // Leaves through +y before it enters +z.
        ([0.0, 1.0, 4.0], [0.0, 4.0, 2.0]),
    ] {
        let g = box_scene([1.0, 2.0, 3.0], from, to);
        assert_eq!(run(&g, 0x027f, 1.0).unwrap().0, None, "{from:?} to {to:?}");
    }
}

#[test]
fn a_misaligned_box_faults_as_movaps_would() {
    let g = box_scene([1.0, 2.0, 3.0], [0.0, 0.0, 5.0], [0.0, 0.0, -5.0]);
    let mut fp = Fp::guest(0x1f80);
    assert_eq!(box_cast(&g, &mut fp, &X87::new(0x027f), SHAPE + 4, INPUT, f(1.0)), Err(Bail::Fault));
}

#[test]
fn a_ray_through_the_triangle_reaches_the_phantom_collector_in_every_precision() {
    for control in [0x027f, 0x007f, 0x037f] {
        let mut g = triangle_scene([0.25, 0.25, 1.0], [0.25, 0.25, -1.0]);
        cast(&mut g, control);
        let (byte, fraction, normal) = collected(&g);
        assert_eq!((byte, fraction, normal[..2].to_vec()), (1, f(0.5), vec![0, 0]), "control {control:#x}");
        assert!(near(normal[2], 1.0), "control {control:#x}: {normal:x?}");
    }
}

#[test]
fn the_triangle_faces_the_start_and_needs_a_crossing_below_the_hits_fraction() {
    // From behind, the normal turns to the start's side.
    let g = triangle_scene([0.25, 0.25, -1.0], [0.25, 0.25, 1.0]);
    let hit = run(&g, 0x027f, 1.0).unwrap().0.unwrap();
    assert_eq!((hit.key, hit.fraction), (u32::MAX, f(0.5)));
    assert!(near(hit.normal[2], -1.0), "{:x?}", hit.normal);
    // A start on the plane enters at zero.
    let g = triangle_scene([0.25, 0.25, 0.0], [0.25, 0.25, -1.0]);
    let hit = run(&g, 0x027f, 1.0).unwrap().0.unwrap();
    assert_eq!(hit.fraction, 0);
    assert!(near(hit.normal[2], -1.0), "{:x?}", hit.normal);
    // At or past the hit's fraction.
    let g = triangle_scene([0.25, 0.25, 1.0], [0.25, 0.25, -1.0]);
    assert_eq!(run(&g, 0x027f, 0.5).unwrap().0, None);
}

#[test]
fn a_ray_beside_along_or_short_of_the_triangle_misses() {
    for (from, to) in [
        ([2.0, 2.0, 1.0], [2.0, 2.0, -1.0]),
        ([0.25, 0.25, 1.0], [0.25, 0.25, 0.5]),
        ([0.25, 0.25, 0.0], [0.5, 0.25, 0.0]),
    ] {
        let g = triangle_scene(from, to);
        assert_eq!(run(&g, 0x027f, 1.0).unwrap().0, None, "{from:?} to {to:?}");
    }
}

#[test]
fn a_sweep_shape_casts_its_child() {
    let mut g = sphere_scene(1.0, [0.0, 0.0, 3.0], [0.0, 0.0, -1.0]);
    // The sphere moves to `CHILD`; `SHAPE` becomes the sweep over it.
    g.set_u32(CHILD, CHILD_VT).unwrap();
    g.set_u32(CHILD_VT + 0x20, target::SPHERE_CAST).unwrap();
    g.set_u32(CHILD + 0x0c, f(1.0)).unwrap();
    g.set_u32(SHAPE_VT + 0x20, target::SWEEP_CAST).unwrap();
    g.set_u32(SHAPE + 0x30, CHILD).unwrap();
    let before = world().stats().convex_casts;
    cast(&mut g, 0x027f);
    assert_eq!(collected(&g), (1, f(0.5), [0, 0, f(1.0)]));
    // `collision.stats` counts the sphere, swept.
    let after = world().stats().convex_casts;
    assert_eq!((after[2] - before[2], after[6] - before[6], after[3] - before[3]), (1, 1, 0));
}

#[test]
fn a_sweep_shape_over_itself_is_refused() {
    let mut g = sphere_scene(1.0, [0.0, 0.0, 3.0], [0.0, 0.0, -1.0]);
    g.set_u32(SHAPE_VT + 0x20, target::SWEEP_CAST).unwrap();
    g.set_u32(SHAPE + 0x30, SHAPE).unwrap();
    assert_eq!(run(&g, 0x027f, 1.0), Err(Bail::Data));
}

#[test]
fn the_abstract_convex_shapes_pure_call_is_refused_by_name() {
    let g = shape_scene(target::PURE_CALL, [0.0, 0.0, 3.0], [0.0, 0.0, -1.0]);
    assert_eq!(run(&g, 0x027f, 1.0), Err(Bail::Data));
}
