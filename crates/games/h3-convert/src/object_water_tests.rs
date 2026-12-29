//! The water values of a biped, crate, scenery, machine, weapon or equipment (docs/games/h3/objects.md,
//! "Buoyancy").

use map::FourCC;
use tags::defs::{self, Defs, Val};

use crate::object_water::{BUOYANT, class_of, cube, write_area};
use crate::vehicles::Unset::{Floats, Sinks};
use crate::vehicles::{WaterBody, water_of};

/// The water's drag `k q e`, then super floater, floater, neutral,
/// sinker and super sinker.
const DRAG: [f32; 8] = [0.1, 0.2, 2.0, 0.25, 0.5, 1.0, 2.0, 4.0];

#[test]
fn the_class_is_the_headers_byte_at_0x1b() {
    let mut b = vec![0u8; 0x40];
    assert_eq!(class_of(&b), 0);
    b[0x1b] = 2;
    assert_eq!(class_of(&b), 2);
    assert_eq!(class_of(&b[..0x10]), 0, "a header too short for it");
}

/// Each class's density, against the water's values; `default` is what the
/// object is.
#[test]
fn each_class_gives_its_density_and_none_gives_no_water() {
    let body = cube(3.0f32.sqrt(), [0.0; 3]);
    let density = |c| water_of(c, Floats, &body, &DRAG).map(|w| w.density);
    assert_eq!(density(0), Some(0.5), "default is a floater");
    assert_eq!(water_of(0, Sinks, &body, &DRAG).map(|w| w.density), Some(4.0), "a vehicle's default is a super sinker");
    assert_eq!(water_of(2, Sinks, &body, &DRAG).map(|w| w.density), Some(0.5), "a class that is set is what it says");
    assert_eq!(density(1), Some(0.25), "super floater");
    assert_eq!(density(2), Some(0.5), "floater");
    assert_eq!(density(3), Some(1.0), "neutral");
    assert_eq!(density(4), Some(2.0), "sinker");
    assert_eq!(density(5), Some(4.0), "super sinker");
    assert_eq!(density(6), None, "none");
}

/// The cube is inscribed in the bounding sphere: half an edge is the radius
/// over the square root of 3, about the sphere's offset, with a mass of 1.
#[test]
fn a_model_with_no_physics_floats_on_the_cube_of_its_bounding_sphere() {
    let b = cube(3.0f32.sqrt(), [1.0, 2.0, 3.0]);
    for k in 0..3 {
        let c = [1.0, 2.0, 3.0][k];
        assert!((b.min[k] - (c - 1.0)).abs() < 1e-6, "{k}");
        assert!((b.max[k] - (c + 1.0)).abs() < 1e-6, "{k}");
    }
    assert_eq!((b.center_of_mass, b.mass), ([1.0, 2.0, 3.0], 1.0));
    // A radius that is no length takes the engine's fallback 0.5.
    let b = cube(0.0, [0.0; 3]);
    assert!((b.max[2] - 0.5 / 3.0f32.sqrt()).abs() < 1e-6);
    let w = water_of(2, Floats, &b, &DRAG).expect("a box with a height and a mass");
    assert_eq!(w.mass, 1.0);
}

/// A physics body's box, centre and mass are the water values, whatever the
/// object.
#[test]
fn a_physics_body_gives_the_box_the_centre_and_the_mass() {
    let body = WaterBody {
        min: [-0.5, -0.5, -0.5],
        max: [0.5, 0.5, 0.5],
        center_of_mass: [0.0, 0.0, 0.1],
        mass: 12.5,
    };
    let w = water_of(1, Floats, &body, &DRAG).unwrap();
    assert_eq!((w.density, w.drag, w.mass), (0.25, [0.1, 0.2, 2.0], 12.5));
    assert!(water_of(2, Floats, &WaterBody { max: body.min, ..body.clone() }, &DRAG).is_none(), "no height");
}

/// A `bloc`, `bipd`, `scen`, `mach`, `weap` and `eqip` carry the values in
/// their extension with the bit, at the offsets the sim reads
/// (`h3_sim::water`).
#[test]
fn the_values_land_in_the_extension_of_each_group_with_an_area() {
    let body = cube(3.0f32.sqrt(), [0.0, 0.0, 1.0]);
    let w = water_of(2, Floats, &body, &DRAG).unwrap();
    for (group, flags_at, size) in [
        (b"bloc", 0xc4u32, 0x100u32),
        (b"bipd", 0x360, 0x39c),
        (b"scen", 0xc8, 0x104),
        (b"mach", 0x13c, 0x178),
        (b"weap", 0x364, 0x3a0),
        (b"eqip", 0x140, 0x1c8),
    ] {
        let d = Defs::builtin().group(FourCC(*group)).unwrap();
        assert_eq!(d.size, size);
        let mut r = defs::default_record(d);
        assert_eq!(r.at("h3_water_flags"), Some(&Val::Flags(0)));
        write_area(&mut r, &w).unwrap();
        assert_eq!(r.at("h3_water_flags"), Some(&Val::Flags(BUOYANT)));
        assert_eq!(r.at("water_density"), Some(&Val::Float(0.5)));
        assert_eq!(r.at("water_drag"), Some(&Val::floats(&[0.1, 0.2, 2.0])));
        assert_eq!(r.at("water_box_min"), Some(&Val::floats(&[-1.0, -1.0, 0.0])));
        assert_eq!(r.at("water_box_max"), Some(&Val::floats(&[1.0, 1.0, 2.0])));
        assert_eq!(r.at("water_center_of_mass"), Some(&Val::floats(&[0.0, 0.0, 1.0])));
        assert_eq!(r.at("water_mass"), Some(&Val::Float(1.0)));
        assert_eq!(d.field("h3_water_flags").unwrap().offset, flags_at, "{}", FourCC(*group));
    }
}

/// A biped of class `default` has no lift and no drag; a body with no mass or
/// no height has no water at all.
#[test]
fn a_biped_s_default_gives_no_lift_and_no_drag() {
    use crate::object_water::{NO_LIFT_DENSITY, no_drag};
    let body = cube(3.0f32.sqrt(), [0.0, 0.0, 1.0]);
    let w = no_drag(&body).expect("a box with a height and a mass");
    assert_eq!((w.density, w.drag, w.mass), (NO_LIFT_DENSITY, [0.0; 3], 1.0));
    assert_eq!((w.min, w.max), (body.min, body.max));
    assert!(no_drag(&WaterBody { max: body.min, ..body.clone() }).is_none(), "no height");
    assert!(no_drag(&WaterBody { mass: 0.0, ..body }).is_none(), "no mass");
}
