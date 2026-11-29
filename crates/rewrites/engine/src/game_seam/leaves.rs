//! Leaf guest functions the game rows called, as Rust over the guest memory
//! no store holds (docs/engine/sim-world.md, "The game store"). Each is a
//! port of one retail function, registers and order as the guest has them;
//! the row bodies run them through `Callouts::frame`, so the call, its
//! scatter before it and its import after it are gone.
//!
//! | Function | Retail | What |
//! |---|---|---|
//! | `entity_queue` | `0xb58c0` | ORs update flags into a replicated entity's queued word |
//! | `next_player` | `0x19f240` | the player iterator's step |
//! | `bank_scores` | `0x1e97b0` | the results block's players' and teams' score words |
//!
//! The ones that read a store's records (the engine's words, the game's
//! over flag) take them as arguments, from the store, so the guest's copy
//! is not read.

use guest_layout::memory::{GuestMemory, MemFault};

/// The network session pointer; `+4` is the entity table, `+8` the state.
pub const NETWORK: u32 = 0x004c_f77c;
/// The network state in which a host queues entity updates.
const HOSTING: u32 = 4;
/// The entity table's header, before its `0x20`-byte rows.
const ENTITY_ROWS: u32 = 0x2098;
/// The entity table's pointer to each entity's replication row (`8` bytes,
/// byte `+0x44` bit 2: the entity replicates).
const ENTITY_REPLICATION: u32 = 0x20a4;
/// An entity row's queued update word.
const QUEUED: u32 = 0x20;

/// `0xb58c0 (entity, flags)`, `ret 8`: on a host in network state 4, ORs
/// `flags` into the entity's queued update word when the entity is
/// replicated (bit 2 of its row's `+0x44`). In any other state, or for an
/// entity that is not replicated, nothing happens.
pub fn entity_queue(m: &mut dyn GuestMemory, entity: u32, flags: u32) -> Result<(), MemFault> {
    let network = m.u32(NETWORK)?;
    if m.u32(network.wrapping_add(8))? != HOSTING {
        return Ok(());
    }
    let table = m.u32(network.wrapping_add(4))?;
    let replication = m.u32(table.wrapping_add(ENTITY_REPLICATION))?;
    let slot = entity & 0x3ff;
    if m.u8(replication.wrapping_add(slot.wrapping_mul(8)).wrapping_add(0x44))? & 4 == 0 {
        return Ok(());
    }
    let word = table.wrapping_add(ENTITY_ROWS).wrapping_add(slot << 5).wrapping_add(QUEUED);
    let queued = m.u32(word)?;
    m.set_u32(word, queued | flags)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    pub(crate) const NET: u32 = 0x0067_0000;
    pub(crate) const TABLE: u32 = 0x0067_8000;
    pub(crate) const ROWS: u32 = 0x0067_4000;

    /// `g` as a host in network state 4 whose entity `slot` replicates.
    pub(crate) fn host(g: &mut FakeGuest, slot: u32) {
        g.map(NET, 0x100).map(TABLE, 0xb000).map(ROWS, 0x3000);
        g.put_u32(NETWORK, NET).put_u32(NET + 4, TABLE).put_u32(NET + 8, HOSTING);
        g.put_u32(TABLE + ENTITY_REPLICATION, ROWS).put_u8(ROWS + 8 * slot + 0x44, 4);
    }

    /// A guest that is a host ([`host`]).
    pub(crate) fn network(slot: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        host(&mut g, slot);
        g
    }

    /// The queued word of entity `slot`.
    pub(crate) fn queued(g: &FakeGuest, slot: u32) -> u32 {
        g.u32(TABLE + ENTITY_ROWS + (slot << 5) + QUEUED).unwrap()
    }

    #[test]
    fn a_replicated_entity_on_a_host_gets_its_flags_ored_in() {
        let mut g = network(0x77);
        g.put_u32(TABLE + ENTITY_ROWS + (0x77 << 5) + QUEUED, 0x10);
        entity_queue(&mut g, 0xabcd_0077, 2).unwrap();
        entity_queue(&mut g, 0x77, 8).unwrap();
        assert_eq!(queued(&g, 0x77), 0x1a, "the salt is not part of the slot");
    }

    #[test]
    fn nothing_is_queued_off_a_host_or_for_an_entity_that_does_not_replicate() {
        let mut g = network(0x77);
        entity_queue(&mut g, 0x78, 2).unwrap();
        assert_eq!(queued(&g, 0x78), 0);
        for state in [0, 3, 5] {
            g.put_u32(NET + 8, state);
            entity_queue(&mut g, 0x77, 2).unwrap();
            assert_eq!(queued(&g, 0x77), 0, "network state {state}");
        }
    }

    #[test]
    fn the_slot_is_ten_bits() {
        let mut g = network(0x3ff);
        entity_queue(&mut g, 0xffff_ffff, 1).unwrap();
        assert_eq!(queued(&g, 0x3ff), 1);
    }

    #[test]
    fn an_unmapped_session_is_a_fault() {
        assert!(entity_queue(&mut FakeGuest::new(), 1, 1).is_err());
    }
}
