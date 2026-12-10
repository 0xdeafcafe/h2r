//! The water area of a converted biped or crate (docs/games/h3/objects.md,
//! "Buoyancy").

use std::collections::HashMap;

use sim_objects::object_floats::ObjectKind;

use crate::water::{BUOYANT, area, floater};

/// The area's words from `at`: flags, density 0.7, drag (0.1, 0.2, 2), the
/// box -0.5..0.5 by -0.5..0.5 by -0.25..0.75, the centre of mass
/// (0, 0, 0.125), mass 80.
fn words(at: u32, flags: u32) -> HashMap<u32, u32> {
    let mut w = HashMap::new();
    w.insert(at, flags);
    for (o, v) in [
        (0x4u32, 0.7f32),
        (0x8, 0.1),
        (0xc, 0.2),
        (0x10, 2.0),
        (0x14, -0.5),
        (0x18, -0.5),
        (0x1c, -0.25),
        (0x20, 0.5),
        (0x24, 0.5),
        (0x28, 0.75),
        (0x2c, 0.0),
        (0x30, 0.0),
        (0x34, 0.125),
        (0x38, 80.0),
    ] {
        w.insert(at + o, v.to_bits());
    }
    w
}

#[test]
fn the_areas_sit_past_each_groups_retail_root() {
    // `bipd` retail 0x314, signature there, the first extension word 0x318;
    // the water area is the last, 0x360..0x39c. `bloc` retail 0xc0, flags 0xc4.
    assert_eq!(area(ObjectKind::Biped), Some(0x360));
    assert_eq!(area(ObjectKind::Crate), Some(0xc4));
    assert_eq!(area(ObjectKind::Vehicle), None, "a vehicle's is its extension's");
}

#[test]
fn a_biped_and_a_crate_float_on_the_values_at_their_area() {
    for kind in [ObjectKind::Biped, ObjectKind::Crate] {
        let at = area(kind).unwrap();
        let w = words(at, BUOYANT);
        let f = floater(kind, &|a| w.get(&a).copied().unwrap_or(0)).expect("the bit and a box");
        assert_eq!(f.density, 0.7, "{kind:?}");
        assert_eq!(f.drag, [0.1, 0.2, 2.0]);
        assert_eq!((f.min, f.max), ([-0.5, -0.5, -0.25], [0.5, 0.5, 0.75]));
        assert_eq!((f.center_of_mass, f.mass), ([0.0, 0.0, 0.125], 80.0));
    }
}

#[test]
fn no_bit_or_no_box_gives_none() {
    for kind in [ObjectKind::Biped, ObjectKind::Crate] {
        let at = area(kind).unwrap();
        let clear = words(at, 0);
        assert!(floater(kind, &|a| clear.get(&a).copied().unwrap_or(0)).is_none(), "{kind:?}: bit clear");
        let mut flat = words(at, BUOYANT);
        flat.insert(at + 0x28, (-0.25f32).to_bits());
        assert!(floater(kind, &|a| flat.get(&a).copied().unwrap_or(0)).is_none(), "{kind:?}: no height");
        let mut massless = words(at, BUOYANT);
        massless.insert(at + 0x38, 0);
        assert!(floater(kind, &|a| massless.get(&a).copied().unwrap_or(0)).is_none(), "{kind:?}: no mass");
        assert!(floater(kind, &|_| 0).is_none(), "{kind:?}: a root with no area");
    }
    assert!(floater(ObjectKind::Vehicle, &|_| u32::MAX).is_none(), "a vehicle reads its own extension");
}
