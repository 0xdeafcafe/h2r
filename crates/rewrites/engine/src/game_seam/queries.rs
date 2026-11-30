//! Row 22's safety queries that are Rust now (docs/rewrites/sim-world/sim-world.md, "The
//! game store"). Retail's `0x226190` asks eight subsystems whether a
//! checkpoint is safe, each told the blocker word `0x4701fc` to write the
//! handle that blocks it (the store's `blocker`). Four of them walk only the
//! objects and the players, which the `World` holds by value, so they are
//! functions over the two tables and the row stores the blocker itself
//! ([`sim_game::rows::save_blocked_by`]): no callout, and no game, objects or
//! players seam around the call.
//!
//! | `save::QUERIES` | Retail | Walk | Blocks when |
//! |---|---|---|---|
//! | 0 | `0xfa9a0` | the object iterator `0xbaeb0`, type mask `0x20`, flag byte 0 | there is such an object: its handle |
//! | 1 | `0x10ca00` | type mask `0x1c`, flag byte 1 | the body's word `+0x12e` is above 0 (`i16`): its handle |
//! | 3 | `0xcc170` | type mask 3, flag byte 1 | see [`unit_blocks`]: its handle |
//! | 5 | `0x14deb0` | the live players, in slot order | the player's unit's body has `+0x10a` bit 3: the unit's handle |
//!
//! The iterator `0xbaeb0` visits the live slots in order whose header flag
//! byte (`+2`) holds the cursor's flag byte and whose type byte (`+3`) has
//! its bit in the cursor's mask, and leaves the handle of the one it stops
//! at (`salt << 16 | slot`) in the cursor: [`walk`] is that over
//! [`ObjectTable::iter`]. The queries not here are the effects' (`0x1778d0`,
//! `sim_effects::safety`, see `super::policy`), the players' (`0x14df40`) and
//! the two after them (`0xf7a60`, `0xf7ca0`), which call further guest
//! functions and are still callouts ([`super::policy::GUEST_QUERIES`]).
//!
//! A body is the object's bytes, as the table holds them; a read past its end
//! means the table and the retail layout disagree, and it panics by name
//! ([`word`]).
//!
//! A world that holds no objects store, or no players store, has none: its
//! queries find nothing (the tests' worlds hold the game store alone).

use std::sync::{Arc, Mutex};

use ::sim_objects::{ObjectRecord, ObjectTable};
use sim_players::PlayersState;
use sim_world::{Access, Handle, StoreId, kind};

/// The answer to query `n` of `save::QUERIES` (0, 1, 3 and 5 have a Rust
/// body): `None` when it is still a guest call, else the blocker word it
/// writes, if it blocks.
pub fn answer(a: &Access<'_>, n: usize) -> Option<Option<u32>> {
    Some(match n {
        0 => with_objects(a, objects),
        1 => with_objects(a, projectiles),
        3 => with_objects(a, units),
        5 => with_players(a, |players| with_objects(a, |table| unit_flagged(players, table))),
        _ => return None,
    })
}

/// The objects table, to read; an empty one for a world with no store.
fn with_objects<R>(a: &Access<'_>, f: impl FnOnce(&ObjectTable) -> R) -> R {
    match a.read(StoreId::Objects).held::<Arc<Mutex<ObjectTable>>>() {
        Some(shared) => f(&shared.lock().unwrap_or_else(|e| e.into_inner())),
        None => f(&ObjectTable::default()),
    }
}

/// The players, to read; an empty set for a world with no store.
fn with_players<R>(a: &Access<'_>, f: impl FnOnce(&PlayersState) -> R) -> R {
    let held = a.read(StoreId::Players).store(kind::PLAYERS).and_then(|s| s.as_any()).and_then(|s| s.downcast_ref::<PlayersState>());
    match held {
        Some(players) => f(players),
        None => f(&PlayersState::default()),
    }
}

/// `0xbaeb0` over `table` from slot 0: the objects of the type mask whose
/// header flag byte holds `flags`, in slot order.
pub fn walk(table: &ObjectTable, mask: u32, flags: u8) -> impl Iterator<Item = (Handle, &ObjectRecord)> + '_ {
    table.iter().filter(move |(_, o)| o.flags & flags == flags && mask & (1u32 << (o.kind & 31)) != 0)
}

/// The little-endian word at `at` bytes into `body`; `at` is signed because
/// retail's `movsx` block offsets are.
fn word(body: &[u8], at: isize) -> u16 {
    let bytes = at.try_into().ok().and_then(|at: usize| body.get(at..at.checked_add(2)?));
    match bytes {
        Some(b) => u16::from_le_bytes([b[0], b[1]]),
        None => panic!("game_seam::queries: a body of {} bytes has no word at {at:#x}", body.len()),
    }
}

fn dword(body: &[u8], at: isize) -> u32 {
    u32::from(word(body, at)) | u32::from(word(body, at + 2)) << 16
}

fn byte(body: &[u8], at: isize) -> u8 {
    word(body, at).to_le_bytes()[0]
}

/// `0xfa9a0`: any object of type 5 blocks the save.
pub fn objects(table: &ObjectTable) -> Option<u32> {
    walk(table, 0x20, 0).next().map(|(h, _)| h.raw())
}

/// `0x10ca00`: the first object of types 2 to 4 with a flag byte of 1 whose
/// body word `+0x12e` is above zero.
pub fn projectiles(table: &ObjectTable) -> Option<u32> {
    walk(table, 0x1c, 1).find(|(_, o)| word(&o.body, 0x12e) as i16 > 0).map(|(h, _)| h.raw())
}

/// The word of the unit's animation block (`+0x12a`, a signed offset into
/// the body) that `0xcc170` calls `kind`.
const ANIMATION: isize = 0x12a;
/// The unit's state block's offset (`+0x346`), and the fire block's (`+0x33e`).
const STATE: isize = 0x346;
const FIRE: isize = 0x33e;
/// The two animation kinds `0xcc170` tests the fire block for.
const KINDS: [u32; 2] = [0x0c00_0043, 0x0d00_0042];

/// `0xcc170`'s test of one unit's body: `kind` is the animation block's
/// `+0x7c` word when its `+0x68` and `+0` words are not -1 and its `+6` half
/// is not `0xffff`, else -1. The unit blocks when its state block's `+4` word
/// has bit 22, 26 or 27; or when `kind` is one of [`KINDS`], the fire block's
/// first byte has not bit 2 and the animation block's `+0x6c` byte has not
/// bit 0.
pub fn unit_blocks(body: &[u8]) -> bool {
    let block = isize::from(word(body, ANIMATION) as i16);
    let mut kind = u32::MAX;
    if dword(body, block + 0x68) != u32::MAX && dword(body, block) != u32::MAX && word(body, block + 6) != 0xffff {
        kind = dword(body, block + 0x7c);
    }
    let state = isize::from(word(body, STATE) as i16);
    let bits = dword(body, state + 4);
    if bits >> 22 & 1 != 0 || bits >> 26 & 1 != 0 || bits >> 27 & 1 != 0 {
        return true;
    }
    if KINDS.contains(&kind) {
        let fire = isize::from(word(body, FIRE) as i16);
        if byte(body, fire) >> 2 & 1 != 0 {
            return false;
        }
        return byte(body, block + 0x6c) & 1 == 0;
    }
    false
}

/// `0xcc170`: the first bipedal or vehicle unit (types 0 and 1, flag byte 1)
/// whose body [`unit_blocks`].
pub fn units(table: &ObjectTable) -> Option<u32> {
    walk(table, 3, 1).find(|(_, o)| unit_blocks(&o.body)).map(|(h, _)| h.raw())
}

/// `0x14deb0`: the first live player in slot order with a unit whose object's
/// damage flags (`+0x10a`) have bit 3. The word written is the unit's handle
/// as the player holds it (`+0x2c`). A unit whose slot holds no object is not
/// flagged.
pub fn unit_flagged(players: &PlayersState, table: &ObjectTable) -> Option<u32> {
    players.players.iter().find_map(|(_, p)| {
        let unit = p.u32_at(0x2c);
        if unit == u32::MAX {
            return None;
        }
        let (_, object) = table.at_slot_of(unit)?;
        (word(&object.body, 0x10a) >> 3 & 1 != 0).then_some(unit)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body of `len` zero bytes.
    fn body(len: usize) -> Vec<u8> {
        vec![0; len]
    }

    fn put16(b: &mut [u8], at: usize, v: u16) {
        b[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn put32(b: &mut [u8], at: usize, v: u32) {
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn add(table: &mut ObjectTable, flags: u8, kind: u8, body: Vec<u8>) -> u32 {
        let record = ObjectRecord { flags, kind, cluster: 0, body_size: body.len() as u16, body_addr: 0x0100_0000, body };
        table.alloc(record).expect("room in the table").raw()
    }

    /// A unit body with its two blocks in place: the animation block at
    /// `+0x380`, the state block at `+0x3c0`, the fire block at `+0x3e0`,
    /// the animation block's words zero (in use, of kind 0).
    fn unit() -> Vec<u8> {
        let mut b = body(0x400);
        put16(&mut b, 0x12a, 0x380);
        put16(&mut b, 0x346, 0x3c0);
        put16(&mut b, 0x33e, 0x3e0);
        b
    }

    #[test]
    fn an_empty_table_blocks_nothing() {
        let t = ObjectTable::default();
        assert_eq!((objects(&t), projectiles(&t), units(&t)), (None, None, None));
    }

    #[test]
    fn the_object_query_blocks_on_the_first_object_of_type_5_whatever_its_flags() {
        let mut t = ObjectTable::default();
        add(&mut t, 0, 4, body(0x20));
        let first = add(&mut t, 0, 5, body(0x20));
        add(&mut t, 0, 5, body(0x20));
        assert_eq!(objects(&t), Some(first));
    }

    #[test]
    fn the_projectile_query_wants_the_flag_and_a_positive_signed_word() {
        let mut t = ObjectTable::default();
        let mut live = body(0x140);
        put16(&mut live, 0x12e, 1);
        let mut negative = body(0x140);
        put16(&mut negative, 0x12e, 0x8000);
        add(&mut t, 0, 2, live.clone());
        add(&mut t, 1, 2, body(0x140));
        add(&mut t, 1, 3, negative);
        add(&mut t, 1, 5, live.clone());
        assert_eq!(projectiles(&t), None, "no flag, no word, a negative word and a type outside 2 to 4");
        let hit = add(&mut t, 1, 4, live);
        assert_eq!(projectiles(&t), Some(hit));
    }

    #[test]
    fn a_unit_blocks_on_any_of_the_three_state_bits() {
        for bit in [22, 26, 27] {
            let mut b = unit();
            put32(&mut b, 0x3c4, 1 << bit);
            assert!(unit_blocks(&b), "bit {bit}");
        }
        let mut b = unit();
        put32(&mut b, 0x3c4, !(1 << 22 | 1 << 26 | 1 << 27));
        assert!(!unit_blocks(&b));
    }

    #[test]
    fn a_unit_in_a_firing_animation_blocks_unless_it_is_firing_or_holds_the_flag() {
        // The animation block is in use: its `+0x68` and `+0` words are not -1 and its `+6` half is not `0xffff`.
        let mut b = unit();
        put32(&mut b, 0x380 + 0x68, 0);
        put32(&mut b, 0x380, 0);
        put16(&mut b, 0x380 + 6, 0);
        for kind in KINDS {
            put32(&mut b, 0x380 + 0x7c, kind);
            assert!(unit_blocks(&b), "{kind:#x}: the block's flag clear");
            b[0x380 + 0x6c] = 1;
            assert!(!unit_blocks(&b), "{kind:#x}: the block's flag set");
            b[0x380 + 0x6c] = 0;
            b[0x3e0] = 4;
            assert!(!unit_blocks(&b), "{kind:#x}: the fire block's bit 2");
            b[0x3e0] = 0;
        }
        put32(&mut b, 0x380 + 0x7c, 0x0c00_0044);
        assert!(!unit_blocks(&b), "another kind");
        // A block with any of its three words "none" has no kind.
        put32(&mut b, 0x380 + 0x7c, KINDS[0]);
        put16(&mut b, 0x380 + 6, 0xffff);
        assert!(!unit_blocks(&b));
    }

    #[test]
    fn the_unit_query_walks_types_0_and_1_with_the_flag() {
        let mut t = ObjectTable::default();
        let mut blocking = unit();
        put32(&mut blocking, 0x3c4, 1 << 26);
        add(&mut t, 0, 0, blocking.clone());
        add(&mut t, 1, 2, blocking.clone());
        add(&mut t, 1, 1, unit());
        assert_eq!(units(&t), None);
        let hit = add(&mut t, 1, 1, blocking);
        assert_eq!(units(&t), Some(hit));
    }

    #[test]
    #[should_panic(expected = "has no word at")]
    fn a_body_too_short_for_its_offsets_is_named() {
        unit_blocks(&body(0x20));
    }
}
