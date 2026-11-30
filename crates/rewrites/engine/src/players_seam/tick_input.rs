//! The tick's [`TickInput`] from the update record (docs/rewrites/sim-world/sim-world-design.md,
//! P3b). The envelope builds it once, after the build `0x682e0` and the
//! apply `0x683a0` have left the record as the phases see it
//! ([`crate::sim_tick::ENVELOPE`]); rows 1 and 2 read it from the world and
//! never address the record. A run of one row on its own
//! ([`super::run_row`]) builds it from the record before the row.
//!
//! | Record | [`TickInput`] |
//! |---|---|
//! | `R`, the update number | `update` |
//! | `R+8`, the slot mask | `mask` |
//! | `R+0xc + 0x5c * i`, the entries | `entries[i]`, all 16 |
//! | `R+0x5cc`, `R+0x5d0 + 4 * i`, `R+0x610 + 0x7c * i`, the unit controls | `apply.set`, `units`, `controls` |
//! | `R+0xdd0`, `R+0xdd4`, `R+0xdd8`, the player-set change | `apply.change` |
//! | `R+0xe38`, `R+0xe3c + 0xc8 * i`, the events | `apply.events` |
//! | `R+0x403c`, the save flag | `apply.save` |
//!
//! The guest record is still written (by the build, edited by the film and
//! co-op hooks at the edit point `0x683a0`, closed by the driver); the
//! callouts of the apply take pointers into it, and the run flag and the
//! close read it. The apply itself reads [`TickInput`]
//! (`sim_players::apply_input`).

use guest_layout::memory::{GuestMemory, MemFault};
use sim_players::system::entry::{ENTRIES, ENTRY_BASE, ENTRY_SIZE, Entry};
use sim_world::{
    ApplyInput, CONTROL_BYTES, EVENT_BYTES, EVENTS, SetChange, TickInput, PROFILE_BYTES,
};

use super::env::{read_entry, write_entry};

/// `R+8`: the record's slot mask.
const MASK: u32 = 8;
/// `R+0x5cc`: the slots with a unit control; `R+0x5d0`: their unit handles;
/// `R+0x610`: their packets.
const SET: u32 = 0x5cc;
const UNITS: u32 = 0x5d0;
const CONTROLS: u32 = 0x610;
/// `R+0xdd0`: the player-set change's flag, `+0xdd4` its id, `+0xdd8` its data.
pub const CHANGE: u32 = 0xdd0;
/// `R+0xe38`: the event count; `R+0xe3c`: the events.
pub const EVENT_COUNT: u32 = 0xe38;
pub const EVENT_FIRST: u32 = 0xe3c;
/// `R+0x403c`: the save flag.
const SAVE: u32 = 0x403c;

/// The input of the tick whose record is at `record`: the mask and every
/// entry. The sticks of row 2 are derived by [`TickInput::sticks`] under
/// that row's gates ([`super::random::enter`]), and `random` is left unset.
pub fn import(m: &dyn GuestMemory, record: u32) -> Result<TickInput, MemFault> {
    let mut input = TickInput { mask: m.u32(record.wrapping_add(MASK))?, update: m.u32(record)?, ..TickInput::default() };
    for i in 0..ENTRIES as u32 {
        let at = record.wrapping_add(ENTRY_BASE).wrapping_add(ENTRY_SIZE as u32 * i);
        input.entries.push(read_entry(m, at)?.0);
    }
    Ok(input)
}

/// [`import`] and the apply's part, which the driver's apply reads before
/// the rows run. A record that is not a built update (a row run on its own)
/// is [`import`]'s.
pub fn import_full(m: &dyn GuestMemory, record: u32) -> Result<TickInput, MemFault> {
    Ok(TickInput { apply: import_apply(m, record)?, ..import(m, record)? })
}

/// `input` over the record at `record`: the mask, the entries it holds, the
/// apply's part. The update number is the engine's own and is left. The
/// film and co-op hooks edit a [`TickInput`] ([`import_full`]) and put it
/// back with this at the edit point; the record is still what the callouts
/// of the apply take pointers into.
pub fn export(m: &mut dyn GuestMemory, record: u32, input: &TickInput) -> Result<(), MemFault> {
    export_actions(m, record, input)?;
    export_apply(m, record, &input.apply)
}

/// The mask and the entries of `input` over the record at `record`
/// ([`export`]'s first half).
pub fn export_actions(m: &mut dyn GuestMemory, record: u32, input: &TickInput) -> Result<(), MemFault> {
    let at = |offset: u32| record.wrapping_add(offset);
    assert!(input.entries.len() <= ENTRIES, "a tick input holds {} entries; the record holds {ENTRIES}", input.entries.len());
    m.set_u32(at(MASK), input.mask)?;
    for (i, entry) in input.entries.iter().enumerate() {
        write_entry(m, at(ENTRY_BASE + ENTRY_SIZE as u32 * i as u32), &Entry(*entry))?;
    }
    Ok(())
}

/// `a` over the record at `record` ([`export`]'s second half). A change of
/// `None` clears the flag and leaves the id and data; events past the count
/// are left, as retail's build leaves them.
pub fn export_apply(m: &mut dyn GuestMemory, record: u32, a: &ApplyInput) -> Result<(), MemFault> {
    let at = |offset: u32| record.wrapping_add(offset);
    assert!(a.units.len() <= ENTRIES && a.controls.len() <= ENTRIES, "a tick input holds more units or controls than slots");
    assert!(a.events.len() <= EVENTS, "a tick input holds {} events; the record holds {EVENTS}", a.events.len());
    m.set_u32(at(SET), a.set)?;
    for (i, unit) in a.units.iter().enumerate() {
        m.set_u32(at(UNITS + 4 * i as u32), *unit)?;
    }
    for (i, packet) in a.controls.iter().enumerate() {
        m.write(at(CONTROLS + CONTROL_BYTES as u32 * i as u32), packet)?;
    }
    match &a.change {
        Some(change) => {
            m.set_u8(at(CHANGE), 1)?;
            m.set_u32(at(CHANGE + 4), change.id)?;
            m.write(at(CHANGE + 8), &change.data)?;
        }
        None => m.set_u8(at(CHANGE), 0)?,
    }
    m.set_u32(at(EVENT_COUNT), a.events.len() as u32)?;
    for (i, event) in a.events.iter().enumerate() {
        m.write(at(EVENT_FIRST + EVENT_BYTES as u32 * i as u32), event)?;
    }
    m.set_u8(at(SAVE), u8::from(a.save))
}

/// The apply's part of the record. A count above the record's room is a
/// named panic: the apply would read past the events into the save flag.
pub fn import_apply(m: &dyn GuestMemory, record: u32) -> Result<ApplyInput, MemFault> {
    let at = |offset: u32| record.wrapping_add(offset);
    let mut apply = ApplyInput { set: m.u32(at(SET))?, save: m.u8(at(SAVE))? != 0, ..ApplyInput::default() };
    for i in 0..ENTRIES as u32 {
        apply.units.push(m.u32(at(UNITS + 4 * i))?);
        let packet = m.bytes(at(CONTROLS + CONTROL_BYTES as u32 * i), CONTROL_BYTES)?;
        apply.controls.push(packet.try_into().expect("a control packet"));
    }
    if m.u8(at(CHANGE))? != 0 {
        let data = m.bytes(at(CHANGE + 8), PROFILE_BYTES)?;
        apply.change = Some(SetChange { id: m.u32(at(CHANGE + 4))?, data: data.try_into().expect("the change data") });
    }
    // The walk's test is signed: a count of zero or less applies none.
    let count = m.i32(at(EVENT_COUNT))?.max(0) as usize;
    assert!(count <= EVENTS, "the update record names {count} events; it holds {EVENTS}");
    for i in 0..count as u32 {
        let event = m.bytes(at(EVENT_FIRST + EVENT_BYTES as u32 * i), EVENT_BYTES)?;
        apply.events.push(event.try_into().expect("an event"));
    }
    Ok(apply)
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

    /// The apply's part: the controls by slot, the change, the events up to
    /// the count (a negative count is none) and the save flag.
    #[test]
    fn the_apply_part_is_the_records() {
        let mut g = record(0, &[]);
        g.put_u32(R, 41).put_u32(R + SET, 0b110).put_u32(R + UNITS + 4, 0xe001).put_u32(R + CONTROLS + 0x7c + 4, 9);
        g.put_u32(R + CHANGE, 1).put_u32(R + CHANGE + 4, 55).put_u32(R + CHANGE + 8, 0xaabb);
        g.put_u32(R + EVENT_COUNT, 2).put_u32(R + EVENT_FIRST + 0x10, 3).put_u32(R + EVENT_FIRST + 0xc8 + 0x10, 4);
        g.put_u32(R + EVENT_FIRST + 0xc8 * 2 + 0x10, 7);
        g.put_u32(R + SAVE, 1);
        let input = import_full(&g, R).unwrap();
        assert_eq!((input.update, input.apply.set, input.apply.units[1], input.apply.units.len()), (41, 6, 0xe001, 16));
        assert_eq!(input.apply.controls[1][4..8], 9u32.to_le_bytes());
        let change = input.apply.change.as_ref().unwrap();
        assert_eq!((change.id, change.data[..4].to_vec()), (55, 0xaabbu32.to_le_bytes().to_vec()));
        assert_eq!(input.apply.events.len(), 2, "the third event is past the count");
        assert_eq!(sim_players::apply::event_kind(&input.apply.events[1]), 4);
        assert!(input.apply.save);
        g.put_u32(R + EVENT_COUNT, u32::MAX);
        g.put_u32(R + CHANGE, 0);
        let input = import_full(&g, R).unwrap();
        assert!(input.apply.events.is_empty() && input.apply.change.is_none());
    }

    /// What [`export`] writes, [`import_full`] reads back, and the bytes
    /// outside the input are left.
    #[test]
    fn an_exported_input_imports_as_it_was() {
        let mut g = record(0, &[]);
        g.put_u32(R, 41).put_u32(R + 0x4040, 0xfeed);
        let mut input = import_full(&g, R).unwrap();
        input.mask = 0b1001;
        input.entries[3][4..8].copy_from_slice(&1.5f32.to_le_bytes());
        input.apply.set = 0b11;
        input.apply.units[2] = 0xe002;
        input.apply.controls[1][8] = 0x5a;
        input.apply.change = Some(SetChange { id: 12, data: [4; PROFILE_BYTES] });
        input.apply.events = vec![[6; EVENT_BYTES], [8; EVENT_BYTES]];
        input.apply.save = true;
        export(&mut g, R, &input).unwrap();
        assert_eq!(import_full(&g, R).unwrap(), input);
        assert_eq!((g.u32(R), g.u32(R + 0x4040)), (Ok(41), Ok(0xfeed)), "the update number and the stamp are the engine's");
        input.apply.change = None;
        input.apply.events.clear();
        input.apply.save = false;
        export(&mut g, R, &input).unwrap();
        assert_eq!(import_full(&g, R).unwrap(), input);
    }

    /// More events than the record holds is a named gap.
    #[test]
    #[should_panic(expected = "names 65 events")]
    fn a_count_past_the_room_is_a_named_gap() {
        let mut g = record(0, &[]);
        g.put_u32(R + EVENT_COUNT, 65);
        let _ = import_full(&g, R);
    }

    /// An unmapped record is a fault, not an empty tick.
    #[test]
    fn an_unmapped_record_faults() {
        assert!(import(&FakeGuest::new(), R).is_err());
    }
}
