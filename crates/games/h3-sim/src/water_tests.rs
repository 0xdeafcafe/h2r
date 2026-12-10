//! The water area of a converted biped, crate, scenery, machine, weapon or
//! equipment (docs/games/h3/objects.md, "Buoyancy").

use std::collections::HashMap;

use sim_objects::object_floats::ObjectKind;

use crate::water::{BUOYANT, EQUIPMENT_TYPE, WEAPON_TYPE, area, floater, item_area};

const FIXED: [ObjectKind; 4] = [ObjectKind::Biped, ObjectKind::Crate, ObjectKind::Scenery, ObjectKind::Machine];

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
    // `scen` retail 0xc4 (signature there), `mach` retail 0x134 and its
    // device flags 0x138; `weap` retail 0x31c, extension to 0x364; `eqip`
    // retail 0x13c.
    assert_eq!(area(ObjectKind::Scenery), Some(0xc8));
    assert_eq!(area(ObjectKind::Machine), Some(0x13c));
    assert_eq!(area(ObjectKind::Vehicle), None, "a vehicle's is its extension's");
    assert_eq!(area(ObjectKind::Item), None, "an item's depends on its group");
    assert_eq!((item_area(WEAPON_TYPE), item_area(EQUIPMENT_TYPE)), (Some(0x364), Some(0x140)));
    assert_eq!(item_area(4), None, "garbage has no area");
}

#[test]
fn a_biped_and_a_crate_float_on_the_values_at_their_area() {
    for kind in FIXED {
        let at = area(kind).unwrap();
        let w = words(at, BUOYANT);
        let f = floater(kind, &|a| w.get(&a).copied().unwrap_or(0)).expect("the bit and a box");
        assert_eq!(f.density, 0.7, "{kind:?}");
        assert_eq!(f.drag, [0.1, 0.2, 2.0]);
        assert_eq!((f.min, f.max), ([-0.5, -0.5, -0.25], [0.5, 0.5, 0.75]));
        assert_eq!((f.center_of_mass, f.mass), ([0.0, 0.0, 0.125], 80.0));
    }
}

/// A weapon and an equipment read their own area by the object type at
/// `+0x0`; garbage and a type with no area give none.
#[test]
fn a_weapon_and_an_equipment_float_on_their_own_area() {
    for (ty, at) in [(WEAPON_TYPE, 0x364u32), (EQUIPMENT_TYPE, 0x140)] {
        let mut w = words(at, BUOYANT);
        w.insert(0, ty | 0xabcd_0000);
        let read = |a: u32| w.get(&a).copied().unwrap_or(0);
        let f = floater(ObjectKind::Item, &read).expect("the bit and a box");
        assert_eq!((f.density, f.mass), (0.7, 80.0), "type {ty}");
        // The other group's area holds nothing here.
        w.insert(0, if ty == WEAPON_TYPE { EQUIPMENT_TYPE } else { WEAPON_TYPE });
        let other = |a: u32| w.get(&a).copied().unwrap_or(0);
        assert!(floater(ObjectKind::Item, &other).is_none(), "type {ty}: the other group's area is clear");
        w.insert(0, 4);
        let garbage = |a: u32| w.get(&a).copied().unwrap_or(0);
        assert!(floater(ObjectKind::Item, &garbage).is_none(), "garbage");
    }
}

/// The Halo 3 source lists every kind with an area.
#[test]
fn the_halo_3_source_lists_item_scenery_and_machine() {
    use sim_objects::object_floats::FloaterSource;
    let kinds = crate::seam::Halo3Floats.kinds();
    for kind in [ObjectKind::Vehicle, ObjectKind::Biped, ObjectKind::Crate, ObjectKind::Item, ObjectKind::Scenery, ObjectKind::Machine] {
        assert!(kinds.contains(&kind), "{kind:?}");
    }
}

#[test]
fn no_bit_or_no_box_gives_none() {
    for kind in FIXED {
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
