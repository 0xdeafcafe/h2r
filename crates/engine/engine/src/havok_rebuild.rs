//! Halo's island deactivation pass `0x001c50c0`, in Rust
//! (docs/engine/havok-world-design.md, slice HV11; docs/engine/sim-havok/havok-step.md,
//! "Save, revert and rebuild"). After a revert rebuilds the objects' bodies
//! (`0x001c2a10`), every island whose entities all belong to objects that
//! are asleep is deactivated at once, so the world does not step them. This
//! is Halo's own call of `0x0030cc60`: the deactivation itself is the
//! shell's stage ([`Shell::deactivation`]), so the lifted function has no
//! caller left and is pruned.
//!
//! The pass, in retail's order (`h2 disasm 0x1c50c0 120`):
//!
//! | # | Retail | Here |
//! |---|---|---|
//! | 0 | world `[0x51e9a4]`, island count `[w + 0xc]`; none: return | [`Rebuild::advance`] |
//! | 1 | island `i` = `[[w + 8] + 4 i]`, its entity count `n` = `[island + 0x40]` | the same reads |
//! | 2 | each entity `e` of `[island + 0x3c]`: its property list `[e + 0x30]` (`[e + 0x34]` pairs of two words) searched for the key `0x2001`; no key reads the value 0 | [`Rebuild::asleep`] |
//! | 3 | a value of -1 is not counted; else its low word indexes the component pool `[0x51e9b8]` (`0xa0` bytes a record at `+0x44`), the record's word at `+8` (low word) indexes the object pool `[0x4e0300]` (12 bytes at `+0x44`), the object's address at `+8`; bit 0 of its byte `+0xc1` counts the entity | the same reads |
//! | 4 | the count equals `n` (also for no entities): `0x30cc60(w, island)`, and the next island is the one that took the slot; else the next index | [`Shell::deactivation`] |
//! | 5 | the world's island count is read again for the loop test | [`Rebuild::test`] |
//!
//! `tests/sim_havok_differential.rs::havok_rebuild_matches_lifted` runs the
//! lifted `0x1c50c0` with the lifted `0x30cc60` and its listener walk beside
//! this pass, the shell's callouts stubbed and logged.

use guest_layout::entry::{Cx, EntryFuture, Ret};
use guest_layout::memory::{GuestMemory, MemFault};

use crate::havok_shell::{FRAME, Next, Shell, WORLD};

/// The pass's entry.
pub const ENTRY: u32 = 0x001c_50c0;

/// The component pool header pointer: the data pointer is `+0x44`, a record
/// `0xa0` bytes with its owner object's handle at `+8`.
const COMPONENTS: u32 = 0x0051_e9b8;
/// The object pool header pointer: the data pointer is `+0x44`, an entry
/// 12 bytes with the object's address at `+8`.
const OBJECTS: u32 = 0x004e_0300;
/// The world's active island array and count.
const W_ISLANDS: u32 = 0x08;
const W_ISLAND_COUNT: u32 = 0x0c;
/// An island's entities (data, count).
const ISLAND_ENTITIES: u32 = 0x3c;
const ISLAND_ENTITY_COUNT: u32 = 0x40;
/// An entity's property list (data, count): pairs of (key, value).
const ENTITY_PROPERTIES: u32 = 0x30;
const ENTITY_PROPERTY_COUNT: u32 = 0x34;
/// The key whose value names the entity's component.
const COMPONENT_KEY: u32 = 0x2001;
/// An object's flag byte; bit 0 is the mark the pass counts.
const OBJECT_FLAGS: u32 = 0xc1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Start,
    /// The island at `index` is next (the loop test passed).
    Island,
    Finished,
}

/// The pass as a sequence of guest calls over guest memory ([`advance`]
/// takes the `eax` of the call it last asked for, the first with 0).
///
/// [`advance`]: Rebuild::advance
#[derive(Clone, Debug)]
pub struct Rebuild {
    block: u32,
    stage: Stage,
    /// Retail's `esi`: the index of the island under test.
    index: u32,
    deactivation: Option<Shell>,
}

impl Rebuild {
    /// A pass whose shell locals ([`FRAME`] bytes) are at `block`.
    pub fn new(block: u32) -> Self {
        Rebuild { block, stage: Stage::Start, index: 0, deactivation: None }
    }

    /// The next call, or [`Next::Done`].
    pub fn advance(&mut self, m: &mut dyn GuestMemory, eax: u32) -> Result<Next, MemFault> {
        loop {
            if let Some(shell) = self.deactivation.as_mut() {
                match shell.advance(m, eax)? {
                    Next::Call(want) => return Ok(Next::Call(want)),
                    Next::Done => {
                        // The last island took the slot: the same index is next.
                        self.deactivation = None;
                        self.test(m)?;
                        continue;
                    }
                }
            }
            match self.stage {
                Stage::Start => {
                    let world = m.u32(WORLD)?;
                    let count = m.u32(world.wrapping_add(W_ISLAND_COUNT))? as i32;
                    self.index = 0;
                    self.stage = if count <= 0 { Stage::Finished } else { Stage::Island };
                }
                Stage::Island => {
                    let world = m.u32(WORLD)?;
                    let islands = m.u32(world.wrapping_add(W_ISLANDS))?;
                    let island = m.u32(islands.wrapping_add(self.index.wrapping_mul(4)))?;
                    if self.asleep(m, island)? {
                        // `0x30cc60(world, island)`, the world read again.
                        let world = m.u32(WORLD)?;
                        self.deactivation = Some(Shell::deactivation(self.block, world, island));
                        continue;
                    }
                    self.index = self.index.wrapping_add(1);
                    self.test(m)?;
                }
                Stage::Finished => return Ok(Next::Done),
            }
        }
    }

    /// The loop test: the world's island count is read again.
    fn test(&mut self, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
        let world = m.u32(WORLD)?;
        let count = m.u32(world.wrapping_add(W_ISLAND_COUNT))? as i32;
        self.stage = if (self.index as i32) < count { Stage::Island } else { Stage::Finished };
        Ok(())
    }

    /// Whether every entity of `island` belongs to an object with the mark
    /// (an island with no entity does).
    fn asleep(&self, m: &mut dyn GuestMemory, island: u32) -> Result<bool, MemFault> {
        let total = m.u32(island.wrapping_add(ISLAND_ENTITY_COUNT))? as i32;
        let mut counted = 0i32;
        if total > 0 {
            let entities = m.u32(island.wrapping_add(ISLAND_ENTITIES))?;
            for k in 0..total as u32 {
                let entity = m.u32(entities.wrapping_add(k.wrapping_mul(4)))?;
                let n = m.u32(entity.wrapping_add(ENTITY_PROPERTY_COUNT))? as i32;
                let mut value = 0;
                if n > 0 {
                    let list = m.u32(entity.wrapping_add(ENTITY_PROPERTIES))?;
                    for j in 0..n as u32 {
                        let at = list.wrapping_add(j.wrapping_mul(8));
                        if m.u32(at)? == COMPONENT_KEY {
                            value = m.u32(at.wrapping_add(4))?;
                            break;
                        }
                    }
                }
                if value == u32::MAX {
                    continue;
                }
                let pool = m.u32(COMPONENTS)?;
                let records = m.u32(pool.wrapping_add(0x44))?;
                let record = records.wrapping_add((value & 0xffff).wrapping_mul(0xa0));
                let owner = m.u32(record.wrapping_add(8))? & 0xffff;
                let pool = m.u32(OBJECTS)?;
                let objects = m.u32(pool.wrapping_add(0x44))?;
                let object = m.u32(objects.wrapping_add(owner.wrapping_mul(12)).wrapping_add(8))?;
                if m.u8(object.wrapping_add(OBJECT_FLAGS))? & 1 != 0 {
                    counted += 1;
                }
            }
        }
        Ok(counted == total)
    }
}

/// The pass as an async entry: a `void f()` Halo's rebuild calls. `block` is
/// the frame below the entry's `ESP`, and every guest call keeps it clear.
pub fn entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let block = cx.entry().esp.wrapping_sub(FRAME);
        let mut pass = Rebuild::new(block);
        let mut eax = 0;
        loop {
            let next = cx.write(|m| pass.advance(m, eax));
            crate::havok_timer::stamp(&cx)?;
            match next? {
                Next::Done => return Ok(Ret::new(0, 0)),
                Next::Call(want) => eax = cx.call(want.guest_call_reserving(FRAME)).await?.eax,
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::havok_shell::Want;
    use guest_layout::testing::FakeGuest;

    const BLOCK: u32 = 0x0060_0000;
    const W: u32 = 0x0060_1000;
    const ISLANDS: u32 = 0x0060_2000;
    const ISLAND: u32 = 0x0060_3000;
    const ENTITIES: u32 = 0x0060_4000;
    const ENTITY: u32 = 0x0060_5000;
    const PROPS: u32 = 0x0060_6000;
    const COMPONENT_POOL: u32 = 0x0060_7000;
    const COMPONENT_DATA: u32 = 0x0060_8000;
    const OBJECT_POOL: u32 = 0x0060_9000;
    const OBJECT_DATA: u32 = 0x0060_a000;
    const OBJECT: u32 = 0x0060_b000;
    const INACTIVE: u32 = 0x0060_c000;

    fn guest(flags: u8) -> FakeGuest {
        let mut g = FakeGuest::new();
        for page in [0x0051_e000, 0x004e_0000, BLOCK, W, ISLANDS, ISLAND, ENTITIES, ENTITY, PROPS, COMPONENT_POOL, COMPONENT_DATA, OBJECT_POOL, OBJECT_DATA, OBJECT, INACTIVE] {
            g.map(page, 0x1000);
        }
        g.put_u32(WORLD, W).put_u32(W + W_ISLANDS, ISLANDS).put_u32(W + W_ISLAND_COUNT, 1).put_u32(ISLANDS, ISLAND);
        g.put_u32(W + 0x14, INACTIVE).put_u32(W + 0x14 + 8, 4);
        g.put_u32(ISLAND + 0x24, 0).put_u8(ISLAND + 0x29, 1).put_u32(ISLAND + ISLAND_ENTITIES, ENTITIES).put_u32(ISLAND + ISLAND_ENTITY_COUNT, 1);
        g.put_u32(ENTITIES, ENTITY).put_u32(ENTITY + ENTITY_PROPERTIES, PROPS).put_u32(ENTITY + ENTITY_PROPERTY_COUNT, 2);
        // A key that is not the component's, then the component's value 3.
        g.put_u32(PROPS, 0x1000).put_u32(PROPS + 4, 9).put_u32(PROPS + 8, COMPONENT_KEY).put_u32(PROPS + 12, 3);
        g.put_u32(COMPONENTS, COMPONENT_POOL).put_u32(COMPONENT_POOL + 0x44, COMPONENT_DATA).put_u32(COMPONENT_DATA + 3 * 0xa0 + 8, 0x0007_0002);
        g.put_u32(OBJECTS, OBJECT_POOL).put_u32(OBJECT_POOL + 0x44, OBJECT_DATA).put_u32(OBJECT_DATA + 2 * 12 + 8, OBJECT).put_u8(OBJECT + OBJECT_FLAGS, flags);
        g
    }

    fn run(g: &mut FakeGuest) -> Vec<Want> {
        let mut pass = Rebuild::new(BLOCK);
        let mut calls = Vec::new();
        loop {
            match pass.advance(g, 0).unwrap() {
                Next::Done => return calls,
                Next::Call(want) => calls.push(want),
            }
        }
    }

    #[test]
    fn an_island_of_marked_objects_is_deactivated() {
        let mut g = guest(1);
        run(&mut g);
        assert_eq!((g.u32(W + W_ISLAND_COUNT).unwrap(), g.u32(W + 0x14 + 4).unwrap(), g.u8(ISLAND + 0x29).unwrap()), (0, 1, 0));
        assert_eq!(g.u32(INACTIVE).unwrap(), ISLAND);
    }

    #[test]
    fn an_island_with_an_unmarked_object_is_left_alone() {
        let mut g = guest(0);
        let calls = run(&mut g);
        assert!(calls.is_empty());
        assert_eq!((g.u32(W + W_ISLAND_COUNT).unwrap(), g.u8(ISLAND + 0x29).unwrap()), (1, 1));
    }

    #[test]
    fn an_island_with_no_entity_is_deactivated() {
        let mut g = guest(0);
        g.put_u32(ISLAND + ISLAND_ENTITY_COUNT, 0);
        run(&mut g);
        assert_eq!(g.u32(W + W_ISLAND_COUNT).unwrap(), 0);
    }
}
