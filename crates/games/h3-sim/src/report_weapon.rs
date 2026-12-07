//! What `probe.weapon` reads of a unit's Halo 3 grenades
//! (docs/extensions/agent/agent-api.md, "probe"), through the engine's
//! report seam ([`sim_objects::steps::register_report`]), beside the biped's
//! ([`crate::report`]). A unit's grenade state is read under [`GRENADE`]; a
//! new field is added at the end of its list and named in the agent API's
//! doc. A Halo 3 weapon has no state of its own here: Halo 2's update fires
//! it, and `probe.weapon` reads its trigger and barrel bytes from the body.

use std::any::Any;

use sim_objects::steps::Field;

use crate::H3Store;
use crate::grenade::state::{GrenadeState, NO_THROW};

/// The grenade report's name in `probe.weapon`'s `store` object.
pub const GRENADE: &str = "h3_grenade";

/// The unit `handle`'s grenade state in the store `any`, `None` when `any`
/// is not the `H3` store or the unit has taken no grenade (its slots 2 and
/// 3 are 0 then).
pub fn read_grenade(any: &dyn Any, handle: u32) -> Option<Vec<(&'static str, Field)>> {
    Some(grenade_fields(any.downcast_ref::<H3Store>()?.grenade(handle)?))
}

/// One unit's grenade state as named values: the counts of the slots the
/// store keeps (2 and 3), and the slot of a throw in flight (`-1` none).
pub fn grenade_fields(g: &GrenadeState) -> Vec<(&'static str, Field)> {
    vec![
        ("slot2", Field::Int(g.high[0].into())),
        ("slot3", Field::Int(g.high[1].into())),
        ("throwing", Field::Int(if g.throwing == NO_THROW { -1 } else { g.throwing.into() })),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(f: &[(&'static str, Field)], name: &str) -> Field {
        f.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("no field {name}")).1.clone()
    }

    #[test]
    fn a_units_grenades_read_the_store_s_slots_and_the_throw() {
        let mut g = GrenadeState::new(8);
        g.high = [2, 1];
        let f = grenade_fields(&g);
        assert_eq!(field(&f, "slot2"), Field::Int(2));
        assert_eq!(field(&f, "slot3"), Field::Int(1));
        assert_eq!(field(&f, "throwing"), Field::Int(-1));
        g.throwing = 3;
        assert_eq!(field(&grenade_fields(&g), "throwing"), Field::Int(3));
    }

    #[test]
    fn the_report_reads_the_store_by_handle_and_nothing_else() {
        let mut s = H3Store::new();
        s.grenade_mut(0x0002_0004).high = [1, 0];
        assert!(read_grenade(&s, 0x0002_0004).is_some());
        assert!(read_grenade(&s, 0x0001_0003).is_none());
        assert!(read_grenade(&5u32, 0x0002_0004).is_none());
    }
}
