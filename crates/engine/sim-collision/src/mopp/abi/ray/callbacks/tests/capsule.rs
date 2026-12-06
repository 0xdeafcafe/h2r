//! The capsule cast `0x002de1b0`.
use super::*;

const CAPSULE_VT: u32 = ARENA + 0x4400;
const MAP: u32 = ARENA + 0x4500;
const KEYS: u32 = ARENA + 0x4600;
/// The cast's entry ESP the stack sphere's key comes from.
const ENTRY: u32 = ARENA + 0xe000;

/// `SHAPE` as a capsule of `radius` from `a` to `b`, in the ray scene of
/// [`ray_scene`], with retail's constants and an empty property map.
fn capsule_scene(a: [f32; 3], b: [f32; 3], radius: f32, from: [f32; 3], to: [f32; 3]) -> Guest {
    let mut g = ray_scene(from, to);
    for (at, v) in [
        (layout::ZERO, 0),
        (data::ONES, f(1.0)),
        (data::ONES + 4, f(1.0)),
        (data::ONES + 8, f(1.0)),
        (data::ONES + 12, f(1.0)),
        (data::HUNDRED, f(100.0)),
        (0x0041_240c, 0x3400_0000),
        (0x0045_dd4c, 0x3580_0000),
        (0x0048_011c, MAP),
        (MAP + 8, KEYS),
        (MAP + 0x0c, 0),
        (MAP + 0x10, 15),
        (SHAPE, CAPSULE_VT),
        (CAPSULE_VT + 0x20, target::CAPSULE_CAST),
        (SHAPE + 0x0c, f(radius)),
        // `w`, which the end sphere's normal carries over.
        (SHAPE + 0x1c, 0),
        (SHAPE + 0x2c, 0),
        (INPUT + 0x0c, 0),
        (INPUT + 0x1c, 0),
    ] {
        g.set_u32(at, v).unwrap();
    }
    for k in 0..3 {
        g.set_u32(SHAPE + 0x10 + 4 * k, f(a[k as usize])).unwrap();
        g.set_u32(SHAPE + 0x20 + 4 * k, f(b[k as usize])).unwrap();
    }
    g
}

fn capsule(g: &Guest, control: u16, key: Option<u32>) -> Result<(Option<Hit>, u16), Bail> {
    let mut fp = Fp::guest(0x1f80);
    let fpu = X87::new(control);
    let hit = capsule_cast_keyed(g, &mut fp, &fpu, SHAPE, INPUT, key)?;
    Ok((hit, fpu.flags()))
}

fn near(a: u32, b: f32) -> bool {
    (f32::from_bits(a) - b).abs() < 1e-5
}

#[test]
fn a_ray_across_the_side_reaches_the_phantom_collector_in_every_precision() {
    for control in [0x027f, 0x007f, 0x037f] {
        let mut g = capsule_scene([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.5, [0.25, 0.0, 2.0], [0.25, 0.0, -2.0]);
        cast(&mut g, control);
        assert_eq!(g.u8(COLLECTOR + 0x10).unwrap(), 1, "control {control:#x}: the hit byte");
        assert_eq!(g.u32(RESULT + 0x18).unwrap(), f(0.375), "control {control:#x}");
        let normal = [0x1c, 0x20, 0x24].map(|o| g.u32(RESULT + o).unwrap());
        assert_eq!(normal[..2], [0, 0], "control {control:#x}");
        assert!(near(normal[2], 1.0), "control {control:#x}: {normal:x?}");
    }
}

#[test]
fn a_ray_along_the_axis_hits_the_end_sphere() {
    let g = capsule_scene([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.5, [3.0, 0.0, 0.0], [-3.0, 0.0, 0.0]);
    let (hit, _) = capsule(&g, 0x027f, None).unwrap();
    let hit = hit.unwrap();
    assert_eq!((hit.key, hit.fraction), (u32::MAX, f(0.25)));
    assert_eq!(hit.normal, [f(1.0), 0, 0, 0]);
    // From the other end, the near sphere is the first one.
    let g = capsule_scene([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.5, [-3.0, 0.0, 0.0], [3.0, 0.0, 0.0]);
    let hit = capsule(&g, 0x027f, None).unwrap().0.unwrap();
    assert_eq!((hit.fraction, hit.normal), (f(0.25), [f(-1.0), 0, 0, 0]));
}

#[test]
fn a_point_capsule_is_a_sphere() {
    let g = capsule_scene([0.0, 1.0, 0.0], [0.0, 1.0, 0.0], 0.5, [0.0, 1.0, 2.0], [0.0, 1.0, -2.0]);
    let hit = capsule(&g, 0x027f, None).unwrap().0.unwrap();
    assert_eq!((hit.fraction, hit.normal), (f(0.375), [0, 0, f(1.0), 0]));
}

#[test]
fn a_ray_from_inside_past_short_or_away_misses() {
    for (from, to) in [
        // From inside the side and inside a cap.
        ([0.0, 0.0, 0.25], [0.0, 0.0, 3.0]),
        ([1.25, 0.0, 0.0], [3.0, 0.0, 0.0]),
        // Past the radius.
        ([0.0, 1.0, 2.0], [0.0, 1.0, -2.0]),
        // Short of the side, and heading away from it.
        ([0.0, 0.0, 3.0], [0.0, 0.0, 2.0]),
        ([0.0, 0.0, 2.0], [0.0, 0.0, 4.0]),
        // Past the end, beside the cap.
        ([3.0, 0.0, 2.0], [3.0, 0.0, -2.0]),
    ] {
        let g = capsule_scene([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.5, from, to);
        assert_eq!(capsule(&g, 0x027f, None).unwrap().0, None, "{from:?} to {to:?}");
    }
}

#[test]
fn a_misaligned_axis_faults_as_movaps_would() {
    let g = capsule_scene([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.5, [0.25, 0.0, 2.0], [0.25, 0.0, -2.0]);
    let mut fp = Fp::guest(0x1f80);
    assert_eq!(capsule_cast_keyed(&g, &mut fp, &X87::new(0x027f), SHAPE + 4, INPUT, None), Err(Bail::Fault));
}

/// A cap cast whose start is off the axis in `z`, so the destructor's flag
/// word (the low half of `(z - foot.z)^2`) has bit 15 set.
fn flagged_cap_scene() -> Guest {
    let z = 0.1f32;
    assert_ne!((z * z).to_bits() & 0x8000, 0);
    capsule_scene([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.5, [3.0, 0.0, z], [-3.0, 0.0, z])
}

#[test]
fn the_stack_spheres_destructor_looks_it_up_in_the_property_map() {
    let key = sphere_key(ENTRY);
    assert_eq!(key, ((ENTRY - 4) & !0xf) - 0xa0);
    let mut g = flagged_cap_scene();
    // An empty map: no entry, whether or not the key is known.
    assert!(capsule(&g, 0x027f, None).unwrap().0.is_some());
    assert!(capsule(&g, 0x027f, Some(key)).unwrap().0.is_some());
    // Another object's entry: the probe passes over it.
    let slot = ((key >> 4).wrapping_mul(0x9e37_79b1)) & 15;
    g.set_u32(MAP + 0x0c, 1).unwrap();
    g.set_u32(KEYS + 4 * slot, key + 0x10).unwrap();
    assert!(capsule(&g, 0x027f, Some(key)).unwrap().0.is_some());
    // Without the key, a non-empty map cannot be searched.
    assert_eq!(capsule(&g, 0x027f, None), Err(Bail::Data));
    // The sphere's own entry would be freed.
    g.set_u32(KEYS + 4 * ((slot + 1) & 15), key).unwrap();
    assert_eq!(capsule(&g, 0x027f, Some(key)), Err(Bail::Data));
}

#[test]
fn a_cylinder_hit_never_reaches_the_destructor() {
    let mut g = capsule_scene([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.5, [0.25, 0.1, 2.0], [0.25, 0.1, -2.0]);
    g.set_u32(MAP + 0x0c, 1).unwrap();
    assert!(capsule(&g, 0x027f, None).unwrap().0.is_some());
}
