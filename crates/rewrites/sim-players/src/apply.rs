//! The update record's apply `0x000683a0` as `sim_players::apply_input`
//! (docs/rewrites/sim-world/sim-world-design.md, P3c): the driver runs it before row 1
//! over the tick's [`ApplyInput`]. The body is read from `h2 disasm
//! 0x683a0`; `R` is the record:
//!
//! | Step | Guest | Calls |
//! |---|---|---|
//! | 1 | each slot `i` of `0..16` with bit `i` of `R+0x5cc` set, in slot order: the unit `R+0x5d0+4i` (`badc0`, type mask 3), if it is a unit, takes the packet at `R+0x610+0x7c*i` | `c6de0`: [`unit_control`] |
//! | 2 | the byte `R+0xdd0` set: the player-set change | `14c630(R+0xdd4, R+0xdd8)` |
//! | 3 | each of the `R+0xe38` events, `0xc8` bytes from `R+0xe3c`, by its kind `+0x10`: 0 `84f30(event in eax)`, 1 `84fb0(event)`, 2 `850c0(eax)`, 3 `85140(event)`, 4 `854c0(event)`. A kind above 4, or an event whose call returns false, sets `[0x4cf771]` and ends the walk | the five event applies |
//! | 4 | the byte `R+0x403c` set and the engine type `[[0x4cf77c]+8]` 3 or 5: the four pre-save entries at `0x46e320`, each with 0, then the entry at `0x46e330` with 0 | the save table |
//!
//! Steps 1 and 3 keep the retail order, which is the trick inputs' timing:
//! a slot's control lands in the unit before any event of the update runs,
//! and the controls land before row 1 reads the units. The seams are
//! [`ApplySeams`]; a callee no slice has ported is a seam, and the driver's
//! adapter makes it a counted callout.

use std::future::Future;

use sim_objects::{ObjectRecord, ObjectTable};
use sim_world::{ApplyInput, CONTROL_BYTES, ENTRIES, Handle};

/// Object types the unit lookup accepts: `badc0`'s mask 3, biped and vehicle.
pub const UNIT_TYPES: u32 = 3;
/// The engine types that run the save table: `[[0x4cf77c]+8]` of 3 or 5.
pub const SAVE_ENGINES: [u32; 2] = [3, 5];
/// Entries before the save callback: the pre-save list at `0x46e320`.
pub const PRE_SAVE: usize = 4;

/// The boundary services and remaining guest callees of the apply.
pub trait ApplySeams {
    type Error;

    /// Slot's control: the unit `handle` takes the packet when it is a unit
    /// ([`unit_control`] over the object table).
    fn unit_control(&mut self, handle: u32, packet: &[u8; CONTROL_BYTES]) -> Result<(), Self::Error>;
    /// The slot controls are all in the unit bodies: the driver puts them in
    /// the guest's array here, before anything reads it. Retail's apply wrote
    /// the array itself; a seam that holds the units in Rust must hand them
    /// to the guest at this point, or the next import of the array replaces
    /// the controls with the bodies the guest still holds.
    fn controls_landed(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    /// `14c630(id, record + 0xdd8)`: the player-set change.
    fn set_change(&mut self, id: u32) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// The event apply of `kind` (0 to 4) over event `index`; its result is
    /// the byte it returns.
    fn event(&mut self, index: usize, kind: u32) -> impl Future<Output = Result<bool, Self::Error>> + Send;
    /// `[0x4cf771] = 1`: the update's apply failed.
    fn mark_failed(&mut self) -> Result<(), Self::Error>;
    /// `[[0x4cf77c] + 8]`: the game engine's type.
    fn engine_type(&mut self) -> Result<u32, Self::Error>;
    /// Entry `index` (`0..4`) of the pre-save list, called with 0.
    fn pre_save(&mut self, index: usize) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// The entry at `0x46e330`, called with 0.
    fn save_callback(&mut self) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/// The event kind a record event names, at `+0x10`.
pub fn event_kind(event: &[u8]) -> u32 {
    u32::from_le_bytes(event[0x10..0x14].try_into().expect("four bytes"))
}

/// `0x683a0` over `input`.
pub async fn apply_input<S: ApplySeams>(input: &ApplyInput, seams: &mut S) -> Result<(), S::Error> {
    for slot in 0..ENTRIES {
        if input.set & (1 << slot) == 0 {
            continue;
        }
        let (handle, packet) = match (input.units.get(slot), input.controls.get(slot)) {
            (Some(handle), Some(packet)) => (*handle, packet),
            _ => panic!("apply_input: slot {slot} is set in the update but the input has no unit or control for it"),
        };
        seams.unit_control(handle, packet)?;
    }
    seams.controls_landed()?;
    if let Some(change) = &input.change {
        seams.set_change(change.id).await?;
    }
    for (index, event) in input.events.iter().enumerate() {
        let kind = event_kind(event);
        if kind > 4 || !seams.event(index, kind).await? {
            seams.mark_failed()?;
            break;
        }
    }
    if input.save && SAVE_ENGINES.contains(&seams.engine_type()?) {
        for index in 0..PRE_SAVE {
            seams.pre_save(index).await?;
        }
        seams.save_callback().await?;
    }
    Ok(())
}

/// `badc0(handle, 3)` then `c6de0(unit, packet)`: a live unit or vehicle
/// takes the control, anything else is left alone. Whether it did.
///
/// `c6de0` copies the packet `P` into the unit's body `B` in this order
/// (`h2 disasm 0xc6de0`): `P+0x14` (12 bytes) to `B+0x1b0`; `P+0x20` to
/// `B+0x1c0`; `P+0x24` to `B+0x1c4`; the byte `P+4` to `B+0x1bc`; the word
/// `P+6`, only when it equals `B+0x214`'s word, to the dword `B+0x214`; the
/// byte `P+0xa` to `B+0x23d` unless that word is `0xffff`; the byte `P+0xc`
/// to `B+0x241`; `P+0x10` to `B+0x148`; `P+0x40` (12 bytes) to `B+0x180`;
/// `P+0x34` (12) to `B+0x15c`; `P+0x28` (12) to `B+0x150`; `P` to `B+0x14c`;
/// `P+0x4c` (12) to `B+0x1a4`; `P+0x58` (36 bytes) to `B+0x1c8`. The copies
/// move words and bytes, so no float is touched.
pub fn unit_control(objects: &mut ObjectTable, handle: u32, packet: &[u8; CONTROL_BYTES]) -> bool {
    let is_unit = objects
        .by_raw(handle)
        .is_some_and(|r| !r.body.is_empty() && 1u32.checked_shl(u32::from(r.kind)).is_some_and(|bit| bit & UNIT_TYPES != 0));
    if !is_unit {
        return false;
    }
    let Some(unit) = objects.get_mut(Handle::from_raw(handle)) else { return false };
    let half = |at: usize| u16::from_le_bytes([packet[at], packet[at + 1]]);
    copy(unit, packet, 0x1b0, 0x14, 3);
    copy(unit, packet, 0x1c0, 0x20, 1);
    copy(unit, packet, 0x1c4, 0x24, 1);
    unit.set_body_u8(0x1bc, packet[4]);
    if half(6) == unit.body_u16(0x214) {
        copy(unit, packet, 0x214, 6, 1);
    }
    if half(0xa) != 0xffff {
        unit.set_body_u8(0x23d, packet[0xa]);
    }
    unit.set_body_u8(0x241, packet[0xc]);
    copy(unit, packet, 0x148, 0x10, 1);
    copy(unit, packet, 0x180, 0x40, 3);
    copy(unit, packet, 0x15c, 0x34, 3);
    copy(unit, packet, 0x150, 0x28, 3);
    copy(unit, packet, 0x14c, 0, 1);
    copy(unit, packet, 0x1a4, 0x4c, 3);
    copy(unit, packet, 0x1c8, 0x58, 9);
    true
}

/// `words` dwords of the packet at `from` to the body at `to`.
fn copy(unit: &mut ObjectRecord, packet: &[u8; CONTROL_BYTES], to: usize, from: usize, words: usize) {
    for k in 0..words {
        let at = from + 4 * k;
        unit.set_body_u32(to + 4 * k, u32::from_le_bytes([packet[at], packet[at + 1], packet[at + 2], packet[at + 3]]));
    }
}

#[cfg(test)]
mod tests {
    use std::task::{Context, Poll, Waker};

    use sim_world::{EVENT_BYTES, SetChange};

    use super::*;

    fn block_on<F: Future>(f: F) -> F::Output {
        let mut f = std::pin::pin!(f);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    /// The seams, logging each call in order.
    #[derive(Default)]
    struct Log {
        calls: Vec<String>,
        results: Vec<bool>,
        engine: u32,
    }

    impl ApplySeams for Log {
        type Error = ();
        fn unit_control(&mut self, handle: u32, packet: &[u8; CONTROL_BYTES]) -> Result<(), ()> {
            self.calls.push(format!("control {handle:#x} {}", packet[0]));
            Ok(())
        }
        fn controls_landed(&mut self) -> Result<(), ()> {
            self.calls.push("landed".into());
            Ok(())
        }
        async fn set_change(&mut self, id: u32) -> Result<(), ()> {
            self.calls.push(format!("change {id}"));
            Ok(())
        }
        async fn event(&mut self, index: usize, kind: u32) -> Result<bool, ()> {
            self.calls.push(format!("event {index} kind {kind}"));
            Ok(self.results.get(index).copied().unwrap_or(true))
        }
        fn mark_failed(&mut self) -> Result<(), ()> {
            self.calls.push("failed".into());
            Ok(())
        }
        fn engine_type(&mut self) -> Result<u32, ()> {
            Ok(self.engine)
        }
        async fn pre_save(&mut self, index: usize) -> Result<(), ()> {
            self.calls.push(format!("pre_save {index}"));
            Ok(())
        }
        async fn save_callback(&mut self) -> Result<(), ()> {
            self.calls.push("save".into());
            Ok(())
        }
    }

    fn event(kind: u32) -> [u8; EVENT_BYTES] {
        let mut e = [0; EVENT_BYTES];
        e[0x10..0x14].copy_from_slice(&kind.to_le_bytes());
        e
    }

    fn input() -> ApplyInput {
        ApplyInput {
            set: 0,
            units: (0..16).map(|i| 0x100 + i).collect(),
            controls: (0..16).map(|i| [i as u8; CONTROL_BYTES]).collect(),
            ..ApplyInput::default()
        }
    }

    fn run(input: &ApplyInput, log: &mut Log) -> Vec<String> {
        block_on(apply_input(input, log)).unwrap();
        std::mem::take(&mut log.calls)
    }

    /// The set slots take their controls in slot order, before the change
    /// and the events; the unset slots are skipped.
    #[test]
    fn controls_land_in_slot_order_before_the_change_and_the_events() {
        let mut i = input();
        i.set = 1 << 9 | 1 << 2 | 1 << 15;
        i.change = Some(SetChange { id: 7, data: [0; 0x60] });
        i.events = vec![event(0), event(4)];
        let calls = run(&i, &mut Log::default());
        assert_eq!(
            calls,
            ["control 0x102 2", "control 0x109 9", "control 0x10f 15", "landed", "change 7", "event 0 kind 0", "event 1 kind 4"]
        );
    }

    /// An event that returns false, or a kind above 4, marks the failure and
    /// ends the walk: the events after it are not applied.
    #[test]
    fn a_failed_event_or_an_unknown_kind_ends_the_walk() {
        let mut i = input();
        i.events = vec![event(1), event(2), event(3)];
        let mut log = Log { results: vec![true, false], ..Log::default() };
        assert_eq!(run(&i, &mut log), ["landed", "event 0 kind 1", "event 1 kind 2", "failed"]);
        i.events = vec![event(0), event(5), event(0)];
        assert_eq!(run(&i, &mut Log::default()), ["landed", "event 0 kind 0", "failed"]);
    }

    /// The save table runs only for the engine types 3 and 5, after the
    /// events: the four pre-save entries and then the callback.
    #[test]
    fn the_save_table_runs_for_the_engines_that_have_one() {
        let mut i = input();
        i.save = true;
        i.events = vec![event(0)];
        for engine in [3, 5] {
            let calls = run(&i, &mut Log { engine, ..Log::default() });
            assert_eq!(calls, ["landed", "event 0 kind 0", "pre_save 0", "pre_save 1", "pre_save 2", "pre_save 3", "save"]);
        }
        for engine in [0, 2, 4, 6] {
            assert_eq!(run(&i, &mut Log { engine, ..Log::default() }), ["landed", "event 0 kind 0"]);
        }
        i.save = false;
        assert_eq!(run(&i, &mut Log { engine: 3, ..Log::default() }), ["landed", "event 0 kind 0"]);
    }

    /// A failed walk still reaches the save check, as `6846e` falls into `68475`.
    #[test]
    fn the_save_check_follows_a_failed_walk() {
        let mut i = input();
        i.save = true;
        i.events = vec![event(9)];
        let calls = run(&i, &mut Log { engine: 5, ..Log::default() });
        assert_eq!(calls.get(1).map(String::as_str), Some("failed"));
        assert_eq!(calls.last().map(String::as_str), Some("save"));
    }

    #[test]
    #[should_panic(expected = "slot 1 is set in the update")]
    fn a_set_slot_with_no_control_is_a_named_gap() {
        let mut i = ApplyInput { set: 2, ..ApplyInput::default() };
        i.units = vec![0];
        let _ = run(&i, &mut Log::default());
    }

    fn unit_table(kind: u8) -> (ObjectTable, u32) {
        let mut table = ObjectTable::default();
        let h = table.alloc(ObjectRecord { flags: 1, kind, body: vec![0; 0x400], ..ObjectRecord::default() }).unwrap();
        (table, h.raw())
    }

    fn packet() -> [u8; CONTROL_BYTES] {
        let mut p = [0; CONTROL_BYTES];
        for (i, b) in p.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(7).wrapping_add(1);
        }
        p
    }

    /// The control copies land where `c6de0` puts them, and `P+6` only when
    /// the unit's word equals it.
    #[test]
    fn a_unit_takes_the_packets_words() {
        let (mut table, h) = unit_table(0);
        let p = packet();
        assert!(unit_control(&mut table, h, &p));
        let body = &table.by_raw(h).unwrap().body;
        assert_eq!(body[0x1b0..0x1bc], p[0x14..0x20]);
        assert_eq!(body[0x1c0..0x1c8], p[0x20..0x28]);
        assert_eq!(body[0x1bc], p[4]);
        assert_eq!(body[0x1c8..0x1ec], p[0x58..0x7c]);
        assert_eq!(body[0x14c..0x150], p[0..4]);
        assert_eq!(body[0x214..0x218], [0; 4], "the word at +6 differs from the unit's, so it is not copied");
        let (mut table, h) = unit_table(1);
        let mut p = packet();
        p[6] = 0;
        p[7] = 0;
        assert!(unit_control(&mut table, h, &p));
        assert_eq!(table.by_raw(h).unwrap().body[0x214..0x218], p[6..10]);
        assert_eq!(table.by_raw(h).unwrap().body[0x23d], p[0xa]);
    }

    /// A word of `0xffff` at `P+0xa` leaves the body byte alone.
    #[test]
    fn a_minus_one_word_leaves_the_byte_alone() {
        let (mut table, h) = unit_table(0);
        let mut p = packet();
        p[0xa] = 0xff;
        p[0xb] = 0xff;
        assert!(unit_control(&mut table, h, &p));
        assert_eq!(table.by_raw(h).unwrap().body[0x23d], 0);
    }

    /// Only a live biped or vehicle takes a control.
    #[test]
    fn only_a_live_unit_takes_a_control() {
        let (mut table, h) = unit_table(2);
        assert!(!unit_control(&mut table, h, &packet()));
        assert!(table.by_raw(h).unwrap().body.iter().all(|&b| b == 0));
        let (mut table, h) = unit_table(0);
        assert!(!unit_control(&mut table, h ^ 0x0001_0000, &packet()), "a stale salt");
        assert!(!unit_control(&mut table, 0xffff_ffff, &packet()));
    }
}
