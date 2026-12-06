//! The scenario entry counts the engine sizes its state by
//! (docs/rewrites/sim-rewrite.md, "Headroom";
//! docs/rewrites/engine/netgame-equipment.md): a value the code takes, with
//! retail's numbers in [`Limits::RETAIL`] and this engine's in
//! [`Limits::ENGINE`]. The editors refuse an entry past
//! [`Limits::ENGINE`] ([`crate::scenario_layout::BlockDef::max_count`]),
//! and the game allocates its state for the same count.

/// How many entries of a scenario block the engine keeps state for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Netgame equipment entries (`scnr+0x120`): one 8-byte state slot
    /// each, the entry index stored in its object's byte `+0xaf`.
    pub netgame_equipment: usize,
}

/// The most netgame equipment entries any [`Limits`] may hold: an object
/// keeps its entry's index in one byte (`+0xaf`, written `mov [ecx+0AFh],bl`
/// at `0x0015ac15`) and `0xff` there means none (`0x000b7db1`,
/// `0x00159bb9`), so indices run 0 to 254.
pub const NETGAME_EQUIPMENT_MAX: usize = 255;

impl Limits {
    /// Retail: the state array at `[0x4e9ae8]+0x7dc` is cleared for 100
    /// entries (`mov ecx,0C8h; rep stosd`, `0x0015acf4`) and no loop over
    /// it checks the count.
    pub const RETAIL: Limits = Limits { netgame_equipment: 100 };

    /// This engine: as many netgame equipment entries as an object's
    /// index byte can name. A map with retail's counts plays as on retail.
    pub const ENGINE: Limits = Limits { netgame_equipment: NETGAME_EQUIPMENT_MAX };

    /// Whether `index` names a netgame equipment entry the engine keeps
    /// state for.
    pub const fn has_netgame_equipment(self, index: usize) -> bool {
        index < self.netgame_equipment
    }
}

const _: () = assert!(Limits::ENGINE.netgame_equipment <= NETGAME_EQUIPMENT_MAX);
const _: () = assert!(Limits::RETAIL.netgame_equipment <= Limits::ENGINE.netgame_equipment);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retail_holds_a_hundred_and_the_engine_every_byte_index() {
        assert_eq!(Limits::RETAIL.netgame_equipment, 100);
        assert_eq!(Limits::ENGINE.netgame_equipment, 255);
        assert!(Limits::ENGINE.has_netgame_equipment(254));
        assert!(!Limits::ENGINE.has_netgame_equipment(255), "0xff is no entry");
        assert!(!Limits::RETAIL.has_netgame_equipment(100));
    }

    #[test]
    fn ice_fields_fits_the_engine_and_not_retail() {
        // Halo PC's Ice Fields: 106 item and 24 vehicle spawns.
        let need = 106 + 24;
        assert!(need > Limits::RETAIL.netgame_equipment);
        assert!(need <= Limits::ENGINE.netgame_equipment);
    }
}
