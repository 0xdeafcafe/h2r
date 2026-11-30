//! The receive side's apply of a state record to a unit (docs/live/netcode-options.md,
//! "Control producer"). A client's record area holds, beside the forwarded
//! controls ([`producer`](crate::producer)), the unit state records that
//! `0x8bf10` stored from the entries `0x8bbd0` stamped with kind 10; the
//! local controls' phase `0x69110` takes each one for a machine's slot and
//! hands it to the apply `0x82980`.
//!
//! | Retail | Here |
//! |---|---|
//! | `0x6ad40`, the view by address (kinds 2 and 4) | [`by_address`] |
//! | `0x69110`'s state loop (the slots of kind 4) | [`apply_states`] |
//! | `0x82980(eax = record, ecx = player)` | [`apply_state`], gate [`gate`] |
//! | `0xa9f70`, the decision | [`correction::choose`](crate::correction::choose), facts from [`Receiver::facts`] |
//! | `0xaa260`, the applier of a decision | [`Receiver::apply`] |
//!
//! The control half of the receive (kind 9) is the producer's
//! [`newest`](crate::producer::newest) and [`unpack`](crate::producer::unpack):
//! `0x69110`'s first loop takes each slot's newest control into the tick
//! record's entries.
//!
//! What stays behind [`Receiver`] is the world's: the entity table's lookup
//! `0xa58d0`, the object facts the gate reads and the applier `0xaa260`
//! (with the set `0xaab40` and the blend `0xaaca0` below it).

use crate::control::{StateRecord, valid_state};
use crate::correction::{self, Facts, Mode, Pass};
use crate::producer::{KIND_CLIENT, NetSlot, PEERS, Peer, SLOTS, State, walk};

/// No id.
pub const NONE: u32 = u32::MAX;

/// A record's fields from its `0x40` bytes (`+0` the id, then five vectors
/// of three floats from `+4`).
pub fn decode(s: &State) -> StateRecord {
    let v = |at: usize| [s.f32(at), s.f32(at + 4), s.f32(at + 8)];
    StateRecord { id: s.u32(0), position: v(4), forward: v(0x10), up: v(0x1c), velocity: v(0x28), angular: v(0x34) }
}

/// What `0x82980` reads of an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    /// The type byte (`+0xaa`).
    pub kind: u8,
    /// The player the object belongs to (`+0x13c`).
    pub player: u32,
    /// Bit 2 of the byte at `+0x10a`.
    pub flag: bool,
    /// The seat's other unit (`+0x248`).
    pub driver: u32,
    /// The parent (`+0x14`).
    pub parent: u32,
}

/// The world the apply reads and writes, per object (handles, `NONE` for
/// none).
pub trait Receiver {
    /// `0xa58d0(handle)`: the object a tied entity id names, `NONE` for none.
    fn tied(&mut self, handle: u32) -> u32;
    /// The object's facts the gate reads; `None` for an object the world
    /// does not hold.
    fn seen(&self, object: u32) -> Option<Seen>;
    /// The facts `0xa9f70` reads of the object, with the host's position
    /// `host` for the delta (the pass is the caller's).
    fn facts(&self, object: u32, host: [f32; 3]) -> Facts;
    /// The ray test at the end of `0xa9f70`: whether the update goes on to a
    /// blend.
    fn blocked(&mut self, object: u32) -> bool;
    /// `0xaa260(mode)` with the record's vectors.
    fn apply(&mut self, object: u32, mode: Mode, record: &StateRecord);
}

/// `0x82980`'s gate: the object a state record is applied to, when its type
/// carries a unit (types 0 and 1) and it is the player's own or sits in a
/// unit that is (the unit's flag, else when its player is not the player's:
/// the unit at `+0x248` is), and it has no parent.
pub fn gate(record: &StateRecord, player: u32, rx: &mut dyn Receiver) -> Option<u32> {
    let object = rx.tied(record.id);
    if object == NONE {
        return None;
    }
    let seen = rx.seen(object)?;
    if 1u32.wrapping_shl(u32::from(seen.kind)) & 3 == 0 {
        return None;
    }
    if seen.player != player || seen.flag {
        if seen.driver == NONE {
            return None;
        }
        if rx.seen(seen.driver)?.player != player {
            return None;
        }
    }
    if seen.parent != NONE {
        return None;
    }
    Some(object)
}

/// `0x82980(eax = record, ecx = player)`: the record, if the gate passes,
/// is decided on (`0xa9f70` with the pass 2, which is [`Pass::Other`]) and
/// applied. Returns the object and the mode it was applied with.
pub fn apply_state(record: &StateRecord, player: u32, rx: &mut dyn Receiver) -> Option<(u32, Mode)> {
    let object = gate(record, player, rx)?;
    let mut facts = rx.facts(object, record.position);
    facts.pass = Pass::Other;
    let mode = correction::choose(&facts, &mut || rx.blocked(object));
    rx.apply(object, mode, record);
    Some((object, mode))
}

/// `0x6ad40`: the first peer of kind 2 or 4 whose address is `address`.
pub fn by_address(peers: &[Option<Peer>; PEERS], address: &[u8; 6]) -> Option<usize> {
    let mut at = 0;
    while let Some(p) = walk(peers, 0x14, &mut at) {
        if peers[p].as_ref().is_some_and(|p| &p.address == address) {
            return Some(p);
        }
    }
    None
}

/// `0x69110`'s state loop over the machine slots (the `slots` the entries
/// use, `kinds` their `+8`): each slot in use whose kind is 4 and whose peer
/// (by the slot's address) holds a state record for it takes the record (the
/// bit cleared) and, when `0xab9f0` accepts it, `apply` is called with it and
/// the slot's player (retail's `0x82980`, [`apply_state`]). Returns how many
/// `apply` answered true for.
pub fn apply_states(
    slots: &[NetSlot; SLOTS],
    kinds: &[u32; SLOTS],
    peers: &mut [Option<Peer>; PEERS],
    apply: &mut dyn FnMut(&StateRecord, u32) -> bool,
) -> u32 {
    let mut applied = 0;
    for (slot, &kind) in slots.iter().zip(kinds) {
        if slot.index == NONE || kind != u32::from(KIND_CLIENT) {
            continue;
        }
        let Some(p) = by_address(peers, &slot.address) else { continue };
        let Some(area) = peers[p].as_mut().and_then(|p| p.area.as_mut()) else { continue };
        let Some(state) = area.take_state(slot.index) else { continue };
        let record = decode(&state);
        if valid_state(&record) && apply(&record, slot.player) {
            applied += 1;
        }
    }
    applied
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct World {
        tied: HashMap<u32, u32>,
        seen: HashMap<u32, Seen>,
        applied: Vec<(u32, Mode)>,
    }

    impl Receiver for World {
        fn tied(&mut self, handle: u32) -> u32 {
            self.tied.get(&handle).copied().unwrap_or(NONE)
        }
        fn seen(&self, object: u32) -> Option<Seen> {
            self.seen.get(&object).copied()
        }
        fn facts(&self, _: u32, host: [f32; 3]) -> Facts {
            Facts {
                pass: Pass::Local,
                kind: 0,
                flags: 0,
                local: false,
                unattached: true,
                slot_kind: 5,
                delta: Some(host),
                session_mode_4: true,
            }
        }
        fn blocked(&mut self, _: u32) -> bool {
            false
        }
        fn apply(&mut self, object: u32, mode: Mode, _: &StateRecord) {
            self.applied.push((object, mode));
        }
    }

    fn seen(player: u32) -> Seen {
        Seen { kind: 0, player, flag: false, driver: NONE, parent: NONE }
    }

    fn record(id: u32, x: f32) -> StateRecord {
        StateRecord { id, position: [x, 0.0, 0.0], ..StateRecord::default() }
    }

    #[test]
    fn the_players_own_unit_takes_the_record() {
        let mut w = World::default();
        w.tied.insert(7, 100);
        w.seen.insert(100, seen(3));
        let got = apply_state(&record(7, 9.0), 3, &mut w);
        // The pass is 2: a miss of the wide margin (2) keeps the local state.
        assert_eq!(got, Some((100, Mode::Keep)));
        assert_eq!(w.applied, [(100, Mode::Keep)]);
    }

    #[test]
    fn a_unit_of_another_player_is_refused_unless_it_rides_the_players() {
        let mut w = World::default();
        w.tied.insert(7, 100);
        w.seen.insert(100, seen(4));
        assert_eq!(gate(&record(7, 0.0), 3, &mut w), None);
        w.seen.insert(100, Seen { driver: 101, ..seen(4) });
        assert_eq!(gate(&record(7, 0.0), 3, &mut w), None, "the driver is missing");
        w.seen.insert(101, seen(3));
        assert_eq!(gate(&record(7, 0.0), 3, &mut w), Some(100));
        w.seen.insert(100, Seen { parent: 5, ..Seen { driver: 101, ..seen(4) } });
        assert_eq!(gate(&record(7, 0.0), 3, &mut w), None, "a parent stops it");
    }

    #[test]
    fn a_type_without_units_and_an_unknown_id_are_refused() {
        let mut w = World::default();
        w.tied.insert(7, 100);
        w.seen.insert(100, Seen { kind: 2, ..seen(3) });
        assert_eq!(gate(&record(7, 0.0), 3, &mut w), None);
        assert_eq!(gate(&record(8, 0.0), 3, &mut w), None);
    }

    #[test]
    fn the_flag_sends_the_gate_to_the_unit_it_rides() {
        let mut w = World::default();
        w.tied.insert(7, 100);
        w.seen.insert(100, Seen { flag: true, ..seen(3) });
        assert_eq!(gate(&record(7, 0.0), 3, &mut w), None, "no other unit");
    }

    #[test]
    fn a_taken_state_is_applied_once() {
        let mut w = World::default();
        w.tied.insert(7, 100);
        w.seen.insert(100, seen(3));
        let mut peers: [Option<Peer>; PEERS] = Default::default();
        let mut area = crate::producer::Area::default();
        area.states_received = 1 << 2;
        let r = record(7, 9.0);
        let at = &mut area.states[2];
        at.set_u32(0, r.id);
        at.set_u32(4, r.position[0].to_bits());
        at.set_u32(0x10, 1.0f32.to_bits());
        at.set_u32(0x20, 1.0f32.to_bits());
        peers[1] = Some(Peer { kind: KIND_CLIENT, address: [5; 6], area: Some(area) });
        let mut slots = [NetSlot::default(); SLOTS];
        slots[0] = NetSlot { index: 2, player: 3, address: [5; 6] };
        let kinds = [4; SLOTS];
        let first = apply_states(&slots, &kinds, &mut peers, &mut |r, p| apply_state(r, p, &mut w).is_some());
        let second = apply_states(&slots, &kinds, &mut peers, &mut |r, p| apply_state(r, p, &mut w).is_some());
        assert_eq!((first, second), (1, 0));
        assert_eq!(peers[1].as_ref().unwrap().area.as_ref().unwrap().states_received, 0);
    }
}
