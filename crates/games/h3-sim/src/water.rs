//! The water values of a converted Halo 3 biped, crate, scenery, machine,
//! weapon or equipment: the extension area `h3_convert::object_water` writes
//! past the retail root (`bipd +0x360`, `bloc +0xc4`, `scen +0xc8`, `mach
//! +0x13c`, `weap +0x364`, `eqip +0x140`), the same eight values a vehicle's carry
//! ([`crate::vehicle::Extension`]) behind a `buoyant` bit of their own
//! (docs/games/h3/objects.md, "Buoyancy").

use sim_objects::buoyancy::Floater;
use sim_objects::object_floats::ObjectKind;

/// `h3_water_flags` bit 0: the values are set.
pub const BUOYANT: u32 = 1;

/// `obje +0x0`'s object types of the two item groups that carry an area.
pub const WEAPON_TYPE: u32 = 2;
pub const EQUIPMENT_TYPE: u32 = 3;

/// Where a kind's water area starts: its `h3_water_flags` word. A vehicle's
/// is its `h3_behaviours` word, read by [`crate::vehicle::Extension`]. An
/// item's depends on its group ([`item_area`]), so it has none here.
pub const fn area(kind: ObjectKind) -> Option<u32> {
    match kind {
        ObjectKind::Biped => Some(0x360),
        ObjectKind::Crate => Some(0xc4),
        ObjectKind::Scenery => Some(0xc8),
        ObjectKind::Machine => Some(0x13c),
        ObjectKind::Vehicle | ObjectKind::Item => None,
    }
}

/// Where an item's water area starts, by its `obje` object type (`weap` 2,
/// `eqip` 3); garbage (4) has none.
pub const fn item_area(object_type: u32) -> Option<u32> {
    match object_type {
        WEAPON_TYPE => Some(0x364),
        EQUIPMENT_TYPE => Some(0x140),
        _ => None,
    }
}

/// What a biped, crate, scenery, machine, weapon or equipment floats on, from
/// the area at `area(kind)`'s (an item's, `item_area` of the type at `+0x0`) words;
/// `None` when the bit is clear or the values describe no body that can
/// float ([`Floater::is_valid`]).
pub fn floater(kind: ObjectKind, word: &dyn Fn(u32) -> u32) -> Option<Floater> {
    let at = match kind {
        ObjectKind::Item => item_area(word(0) & 0xffff)?,
        _ => area(kind)?,
    };
    if word(at) & BUOYANT == 0 {
        return None;
    }
    let f = |o: u32| f32::from_bits(word(at + o));
    let three = |o: u32| [f(o), f(o + 4), f(o + 8)];
    let floater = Floater {
        mass: f(0x38),
        density: f(0x4),
        drag: three(0x8),
        min: three(0x14),
        max: three(0x20),
        center_of_mass: three(0x2c),
    };
    floater.is_valid().then_some(floater)
}
