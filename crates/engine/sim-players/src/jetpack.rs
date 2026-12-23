//! The classic jetpack cheat's controls: holding both triggers (the
//! actions RT fire, `k7`, and LT grenade, `k6`, on B in the Boxer layout)
//! while on foot asks the biped's jetpack for thrust instead of firing and
//! throwing (`sim_objects::biped::post::jetpack` flies it).
//!
//! The original debug build changes the action's held flags in its
//! controller read, which here runs before the tick, outside the cheats'
//! scope (`sim_game::cheats`). Row 1 makes the same change on its copy of
//! the player's entry ([`crate::system::before`], with
//! `BeforeSeams::jetpack`), ahead of every reader of the copy:
//!
//! | Reader | What it makes of the flags (entry `+0`) |
//! |---|---|
//! | `14f6f0` (`system::entry::apply_flags`) | bits of `0x16100074` (bit 26 among them) to presses this tick, the held ones to the player's `+0x38` |
//! | `14f820` | a grenade throw on bit 26's press |
//! | `1505f0` | the unit's control packet, its `+0x10` the word unchanged; `c6de0` puts it at unit `+0x148` |
//!
//! So the held pair is tested before `14f6f0` turns bit 26 into a press, as
//! the debug build tests it.

use sim_objects::{ObjectCore, ObjectTable};

/// The two held actions in the entry's flags: bit 26, LT's grenade (which
/// `185be0` sets only when not dual wielding), and bit 16, RT's fire.
pub const PAIR: u32 = 0x0401_0000;
/// What the pair gives way to: both its bits and bit 21, which LT sets
/// (with bit 17) as the left gun's fire.
pub const CLEARS: u32 = 0x0421_0000;

/// The flags under the jetpack cheat: with both of [`PAIR`] held,
/// [`CLEARS`] off and the thrust bit
/// (`sim_objects::biped::post::jetpack::THRUST`) on; otherwise unchanged.
pub fn flags(flags: u32) -> u32 {
    if flags & PAIR != PAIR {
        return flags;
    }
    flags & !CLEARS | sim_objects::biped::post::jetpack::THRUST
}

/// [`flags`] for a player's entry flags when `unit`, the player's unit, is
/// live and has no parent (on foot, in no seat), as the debug build asks;
/// otherwise, a stale or missing unit included, `held` unchanged.
pub fn entry_flags(objects: &ObjectTable, unit: u32, held: u32) -> u32 {
    match objects.by_raw(unit) {
        Some(r) if r.body.len() >= sim_objects::unit_part::BODY_OFFSET && r.field(ObjectCore::PARENT).raw() == u32::MAX => {
            flags(held)
        }
        _ => held,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_objects::ObjectRecord;

    /// A table with one biped, its parent `parent`.
    fn table(parent: u32) -> (ObjectTable, u32) {
        let mut table = ObjectTable::default();
        let mut body = vec![0u8; 0x400];
        body[0x14..0x18].copy_from_slice(&parent.to_le_bytes());
        let h = table.alloc(ObjectRecord { flags: 1, kind: 0, body, ..ObjectRecord::default() }).unwrap();
        (table, h.raw())
    }

    #[test]
    fn both_triggers_become_thrust_and_neither_fires() {
        assert_eq!(flags(0x0421_0043), 0x0000_0443, "the pair and bit 21 go, thrust comes, the rest stay");
        assert_eq!(flags(0x0400_0002), 0x0400_0002, "LT alone throws");
        assert_eq!(flags(0x0001_0040), 0x0001_0040, "RT alone fires");
        assert_eq!(flags(0x0021_0000), 0x0021_0000);
        assert_eq!(flags(flags(0x0401_0000)), 0x0000_0400, "a second pass changes nothing");
    }

    #[test]
    fn only_a_live_unit_on_foot_takes_it() {
        let (t, unit) = table(u32::MAX);
        assert_eq!(entry_flags(&t, unit, PAIR), 0x400);
        let (t, unit) = table(0xe300_0001);
        assert_eq!(entry_flags(&t, unit, PAIR), PAIR, "in a seat");
        let (t, unit) = table(u32::MAX);
        assert_eq!(entry_flags(&t, unit ^ 0x0001_0000, PAIR), PAIR, "a stale salt");
        assert_eq!(entry_flags(&t, u32::MAX, PAIR), PAIR, "no unit");
    }
}
