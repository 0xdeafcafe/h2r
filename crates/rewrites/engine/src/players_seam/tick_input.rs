//! The tick's [`TickInput`] from the update record (docs/engine/sim-world-design.md,
//! P3b). The envelope builds it once, after the build `0x682e0` and the
//! apply `0x683a0` have left the record as the phases see it
//! ([`crate::sim_tick::ENVELOPE`]); rows 1 and 2 read it from the world and
//! never address the record. A run of one row on its own
//! ([`super::run_row`]) builds it from the record before the row.
//!
//! | Record | [`TickInput`] |
//! |---|---|
//! | `R+8`, the slot mask | `mask` |
//! | `R+0xc + 0x5c * i`, the entries | `entries[i]`, all 16 |
//!
//! The guest record is still written (by `682e0`, edited by the film and
//! co-op hooks, applied by `683a0`, closed by `684e0`); the readers that
//! remain are the lifted apply, the run flag and the close.

use guest_layout::memory::{GuestMemory, MemFault};
use sim_players::system::entry::{ENTRIES, ENTRY_BASE, ENTRY_SIZE};
use sim_world::TickInput;

use super::env::read_entry;

/// `R+8`: the record's slot mask.
const MASK: u32 = 8;

/// The input of the tick whose record is at `record`: the mask and every
/// entry. The sticks of row 2 are derived by [`TickInput::sticks`] under
/// that row's gates ([`super::random::enter`]), and `random` is left unset.
pub fn import(m: &dyn GuestMemory, record: u32) -> Result<TickInput, MemFault> {
    let mut input = TickInput { mask: m.u32(record.wrapping_add(MASK))?, ..TickInput::default() };
    for i in 0..ENTRIES as u32 {
        let at = record.wrapping_add(ENTRY_BASE).wrapping_add(ENTRY_SIZE as u32 * i);
        input.entries.push(read_entry(m, at)?.0);
    }
    Ok(input)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const R: u32 = 0x0065_0000;

    /// A guest with a record of `mask` and, per `(slot, offset, word)`, entry words.
    pub(crate) fn record(mask: u32, words: &[(u32, u32, u32)]) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(R, 0x10000);
        g.put_u32(R + MASK, mask);
        for &(slot, offset, word) in words {
            g.put_u32(R + ENTRY_BASE + ENTRY_SIZE as u32 * slot + offset, word);
        }
        g
    }

    /// The mask and the entries are the record's, slot by slot and byte for byte.
    #[test]
    fn the_mask_and_every_entry_are_the_records() {
        let g = record(0b1010, &[(1, 8, 0x3f80_0000), (15, 0x58, 0xdead_beef), (3, 0, 7)]);
        let input = import(&g, R).unwrap();
        assert_eq!(input.mask, 0b1010);
        assert_eq!(input.entries.len(), ENTRIES);
        assert_eq!(input.entries[1][8..12], 0x3f80_0000u32.to_le_bytes());
        assert_eq!(input.entries[15][0x58..], 0xdead_beefu32.to_le_bytes());
        assert_eq!(input.entries[3][..4], 7u32.to_le_bytes());
        assert!(input.entries[0].iter().all(|&b| b == 0));
        assert_eq!(input.random, None);
    }

    /// Each entry is what `env::read_entry` reads at its address: the
    /// import moves the bytes the system read before, unchanged.
    #[test]
    fn the_entries_are_what_the_system_read_from_the_record() {
        let g = record(u32::MAX, &[(0, 4, 1), (5, 0x30, 9), (9, 0x50, 3)]);
        let input = import(&g, R).unwrap();
        for i in 0..ENTRIES as u32 {
            let at = R + ENTRY_BASE + ENTRY_SIZE as u32 * i;
            assert_eq!(input.entries[i as usize], read_entry(&g, at).unwrap().0);
        }
    }

    /// The sticks are the set slots' `+4` and `+8` in slot order, as the
    /// record's `R+0x14 + 0x5c * i` (`y`) and the word before it (`x`).
    #[test]
    fn the_sticks_are_the_set_slots_in_order() {
        let f = |v: f32| v.to_bits();
        let g = record(
            1 | 1 << 3 | 1 << 15,
            &[(0, 4, f(1.0)), (0, 8, f(2.0)), (1, 4, f(9.0)), (3, 4, f(-1.0)), (3, 8, f(-2.0)), (15, 4, f(0.5)), (15, 8, f(0.25))],
        );
        let input = import(&g, R).unwrap();
        assert_eq!(input.sticks(), [(1.0, 2.0), (-1.0, -2.0), (0.5, 0.25)]);
        assert_eq!(TickInput::default().sticks(), Vec::<(f32, f32)>::new());
    }

    /// An unmapped record is a fault, not an empty tick.
    #[test]
    fn an_unmapped_record_faults() {
        assert!(import(&FakeGuest::new(), R).is_err());
    }
}
