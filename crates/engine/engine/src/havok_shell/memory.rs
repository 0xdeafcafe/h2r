//! The memory system's virtuals the step's calls reach, answered in Rust
//! (docs/engine/sim-havok/havok-step.md, "Allocator"). The shell's passes
//! read each target from the LIFO's table at the call (`[0x480118]`'s
//! `vt[+0x10]`, `vt[+0x14]`, `vt[+0x24]`, `vt[+0x28]`), so a call whose
//! target is an entry `sim_havok::mem::Call` covers runs that model on a
//! journal over the guest's words, its writes are stored, and the shell
//! goes on with its `eax`. A table that holds another function, and a route
//! the model declines (the overflow pool, a class free over `0x2000` bytes,
//! a foreign pool vtable, an unreadable word), stay the guest's call with
//! nothing written. The storage calls the model has no entry for (the
//! table's `vt[0]` and `vt[+4]`, [`super::Callee::LifoAlloc`] and
//! [`super::Callee::LifoFree`]) are always the guest's.

use guest_layout::memory::{GuestMemory, MemFault};
use sim_havok::mem::{Call, Journal, Returned};

use super::{GuestWords, Want};

/// `want` answered in Rust: `Some(eax)` when its target is a modelled entry
/// and the model covers the route, its writes stored; `None` leaves memory
/// as it was for the guest's call. A free's `eax` is 0: no caller of the
/// step's frees reads it.
pub(super) fn answer(m: &mut dyn GuestMemory, want: &Want) -> Result<Option<u32>, MemFault> {
    let Some(call) = want.ecx.and_then(|this| Call::decode(want.target, this, &want.args)) else {
        return Ok(None);
    };
    let (writes, returned) = {
        let words = GuestWords(&*m);
        let mut journal = Journal::new(&words);
        let Some(returned) = call.run(&mut journal) else { return Ok(None) };
        (journal.finish(), returned)
    };
    for (at, word) in writes {
        m.set_u32(at, word)?;
    }
    Ok(Some(match returned {
        Returned::Eax(eax) => eax,
        Returned::Unread => 0,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::havok_shell::Callee;
    use guest_layout::testing::FakeGuest;
    use sim_havok::layout as l;
    use sim_havok::mem::{ALLOC_SLOT, DISPATCH_ALLOCATE, DISPATCH_FREE, FREE_SLOT, LIFO_ALLOCATE, LIFO_FREE, LIFO_POP_SLOT, LIFO_PUSH_SLOT};

    /// The dispatcher (`[0x480118]`), its table, and the directory pool
    /// mode 1 hands every block from.
    const DISPATCHER: u32 = l::DISPATCH_OBJECT;
    const TABLE: u32 = 0x0045_378c;
    const DIRECTORY: u32 = 0x0060_0000;
    const BLOCKS: u32 = DIRECTORY + l::DIRECTORY_AT;
    /// Another function in a slot (a table a mod or a test put there).
    const OTHER: u32 = 0x0070_0100;

    fn heap() -> FakeGuest {
        let mut g = FakeGuest::new();
        for page in [0x0045_3000, 0x0045_7000, 0x0047_9000, 0x0048_0000] {
            g.map(page, 0x1000);
        }
        g.map(DIRECTORY, l::DIRECTORY_AT + l::DIRECTORY_POOL_BYTES);
        for (slot, entry) in [(ALLOC_SLOT, DISPATCH_ALLOCATE), (FREE_SLOT, DISPATCH_FREE), (LIFO_PUSH_SLOT, LIFO_ALLOCATE), (LIFO_POP_SLOT, LIFO_FREE)] {
            g.put_u32(TABLE + slot, entry);
        }
        for (i, f) in [0x0022_c0a0, 0x0022_c0c0, 0x0022_c0d0, 0x0022_c280, 0x0022_c300, 0x0022_c320].into_iter().enumerate() {
            g.put_u32(l::DIRECTORY_VTABLE + 4 * i as u32, f);
        }
        g.put_u32(DIRECTORY, l::DIRECTORY_VTABLE)
            .put_u32(DIRECTORY + l::DIR_BASE, BLOCKS)
            .put_u32(DIRECTORY + l::DIR_BYTES, l::DIRECTORY_POOL_BYTES)
            .put_u32(DIRECTORY + l::DIR_COUNT, 0);
        g.put_u32(l::POOL_MODE, 1).put_u32(l::DIRECTORY_POOL, DIRECTORY);
        g.put_u32(l::MEMORY_SYSTEM, DISPATCHER).put_u32(DISPATCHER, TABLE);
        // The dispatcher's own descriptor: no room, so a block is an overflow push.
        g.put_u32(DISPATCHER + l::POOL_LIFO_CURSOR, 0x0049_0000).put_u32(DISPATCHER + l::POOL_LIFO_REMAINING, 0);
        g
    }

    fn want(callee: Callee, target: u32, args: &[u32]) -> Want {
        Want::new(callee).ecx(DISPATCHER).args(args).at(target)
    }

    fn count(g: &FakeGuest) -> u32 {
        g.u32(DIRECTORY + l::DIR_COUNT).unwrap()
    }

    fn answered(g: &mut FakeGuest, want: &Want) -> Option<u32> {
        answer(g, want).unwrap()
    }

    /// The words a call of the model could write: the directory's count and
    /// first slots, the descriptor and the first block's header.
    fn touched(g: &FakeGuest) -> Vec<u32> {
        let slots = BLOCKS + l::DIRECTORY_POOL_BYTES - 16;
        let words = [DIRECTORY + l::DIR_COUNT, slots, slots + 4, slots + 8, slots + 12];
        let descriptor = (0..4).map(|i| DISPATCHER + l::POOL_LIFO_CURSOR + 4 * i);
        let header = (0..4).map(|i| BLOCKS + 4 * i);
        words.into_iter().chain(descriptor).chain(header).map(|a| g.u32(a).unwrap()).collect()
    }

    #[test]
    fn storage_of_a_class_comes_from_the_pool_in_rust() {
        let mut g = heap();
        let take = want(Callee::LifoTake, DISPATCH_ALLOCATE, &[0x40, 0x12]);
        assert_eq!(answered(&mut g, &take), Some(BLOCKS));
        assert_eq!(answered(&mut g, &take), Some(BLOCKS + 0x40));
        assert_eq!(count(&g), 2);
        // The storage goes back through the table's free, by its address.
        assert_eq!(answered(&mut g, &want(Callee::LifoGrow, DISPATCH_FREE, &[BLOCKS, 0x40, 0x12])), Some(0));
        assert_eq!(count(&g), 1);
        let slot = BLOCKS + l::DIRECTORY_POOL_BYTES - 8;
        assert_eq!((g.u32(slot).unwrap(), g.u32(slot + 4).unwrap()), (0x40, 0x40), "the later block moved down a slot");
    }

    #[test]
    fn a_block_past_the_descriptor_is_pushed_and_popped_in_rust() {
        let mut g = heap();
        let before = [0x0049_0000, 0, 0, 0];
        let payload = answered(&mut g, &want(Callee::LifoBlock, LIFO_ALLOCATE, &[0x20])).unwrap();
        assert_eq!(payload, BLOCKS + 0x10);
        assert_eq!(g.u32(DISPATCHER + l::POOL_LIFO_PAYLOAD).unwrap(), payload);
        assert_eq!(g.u32(DISPATCHER + l::POOL_LIFO_CURSOR).unwrap(), payload + 0x20);
        assert_eq!(g.u32(BLOCKS).unwrap(), before[0], "the old descriptor in the block's header");
        assert_eq!(count(&g), 1);
        assert_eq!(answered(&mut g, &want(Callee::LifoRelease, LIFO_FREE, &[payload, 0x20])), Some(0));
        let descriptor: Vec<u32> = (0..4).map(|i| g.u32(DISPATCHER + l::POOL_LIFO_CURSOR + 4 * i).unwrap()).collect();
        assert_eq!(descriptor, before);
        assert_eq!(count(&g), 0);
    }

    /// Another function in the slot, a route the model declines and a call
    /// it has no entry for each stay the guest's, with nothing written.
    #[test]
    fn what_the_model_does_not_cover_stays_the_guests_call() {
        let mut g = heap();
        let before = touched(&g);
        assert_eq!(answered(&mut g, &want(Callee::LifoTake, OTHER, &[0x40, 0x12])), None);
        assert_eq!(answered(&mut g, &want(Callee::LifoGrow, DISPATCH_FREE, &[0x0080_0000, 0x40, 0x12])), None, "no pool's range: the overflow pool's");
        assert_eq!(answered(&mut g, &want(Callee::LifoAlloc, OTHER + 4, &[0x40, 1])), None);
        assert_eq!(answered(&mut g, &Want::new(Callee::LifoTake).args(&[0x40, 0x12]).at(DISPATCH_ALLOCATE)), None, "no `this`");
        g.put_u32(DIRECTORY, 0x0045_0000);
        assert_eq!(answered(&mut g, &want(Callee::LifoTake, DISPATCH_ALLOCATE, &[0x40, 0x12])), None, "a foreign pool vtable");
        g.put_u32(DIRECTORY, l::DIRECTORY_VTABLE);
        assert_eq!(touched(&g), before);
    }
}
