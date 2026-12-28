//! The larger pools travel with the game-state block
//! (docs/engine/pool-sizes/pool-sizes.md, "Outside the block").
//!
//! The original saves, reverts, joins and restores by copying the block. The
//! pools past its sizes are not in it, so [`pool_sizes::outside::pack`]
//! writes them into the block's unused bytes just before each copy is taken,
//! and [`pool_sizes::outside::unpack`] reads them back when a copy has been
//! put in place, before the state callbacks read an array.
//!
//! | The block is | Here |
//! |---|---|
//! | written to a checkpoint slot | before `GAME_STATE_WRITE_SLOT`, from the save (`0x123e81`) |
//! | sent to a joining machine | before `SIM_JOIN_SEND_STATE` |
//! | put back | before `GAME_STATE_FINISH_CALLBACKS`, by its return address ([`Loaded::at`]) |
//!
//! A block that holds no pools, or another build's, is refused: the join and
//! the full restore answer that they failed, as they do for a block cut
//! short, and the log says why. A revert and the load of a saved image have
//! no such answer, so their refusal is logged alone. The film's start points
//! go through the same two calls (`game-theater`, `start_point_state`).
//!
//! With `H2_POOLS=original` no pool is outside the block and each hook finds
//! nothing to do.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use guest_layout::memory::{GuestMemory, MemFault};
use hooks::{BuildError, Builder, Flow, Manifest, SnapshotPolicy, points};
use pool_sizes::outside::{self, Packed};

pub const FEATURE: &str = "larger-pools";

/// `0x2151f0`'s return address in the checkpoint save (`0x123e20`).
const FROM_SAVE: u32 = 0x0012_3e81;
/// Where the join's success byte is above the callbacks' return address:
/// `[esp+14h]` of `0x6aa20` at the call (`0x6aab3`), which it returns in AL.
const JOIN_RESULT: u32 = 0x18;

/// How the block was put in place, when the state callbacks are called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loaded {
    /// A revert to a checkpoint slot (`0x123f60`).
    Revert,
    /// A full restore from a file (`0x124380`).
    Restore,
    /// A load of a saved image (`0x1240b0`).
    Image,
    /// A co-op join (`0x6aa20`).
    Join,
}

impl Loaded {
    /// The load whose call returns to `from`; `None` for another caller, or
    /// when the block did not arrive whole (the caller fails by itself).
    fn at(m: &dyn GuestMemory, esp: u32, eax: u32) -> Result<Option<Self>, MemFault> {
        Ok(match m.u32(esp)? {
            0x0012_4099 => Some(Self::Revert),
            0x0012_445f if eax as u8 == 1 => Some(Self::Restore),
            0x0012_4177 => Some(Self::Image),
            0x0006_aab8 if m.u8(esp + JOIN_RESULT)? == 1 => Some(Self::Join),
            _ => None,
        })
    }

    const fn what(self) -> &'static str {
        match self {
            Self::Revert => "this checkpoint",
            Self::Restore => "this saved game",
            Self::Image => "this saved image",
            Self::Join => "the host's game",
        }
    }
}

/// Reads the pools back after a load. Returns whether a full restore must
/// answer that it failed; a join is told through its own success byte.
fn loaded(m: &mut dyn GuestMemory, esp: u32, eax: u32) -> Result<bool, MemFault> {
    let Some(how) = Loaded::at(m, esp, eax)? else { return Ok(false) };
    let Err(why) = outside::unpack(m) else { return Ok(false) };
    logging::error!(target: "larger_pools", "cannot load {}: {why}", how.what());
    if how == Loaded::Join {
        m.set_u8(esp + JOIN_RESULT, 0)?;
    }
    Ok(how == Loaded::Restore)
}

/// Writes the pools into the block before it is copied for `what`.
fn packing(m: &mut dyn GuestMemory, what: &str) {
    match outside::pack(m) {
        Ok(Packed::KeptHere { bytes, room }) => logging::warn!(
            target: "larger_pools",
            "{what}: the larger pools take {bytes:#x} bytes packed and the block has room for {room:#x}; \
             the copy is good in this game alone, not from a file or on another machine"
        ),
        Ok(_) => {}
        Err(why) => logging::error!(target: "larger_pools", "{what}: the larger pools are not in it: {why}"),
    }
}

fn fault(f: MemFault) -> runtime::GuestFault {
    runtime::GuestFault {
        addr: f.addr,
        len: f.len as usize,
        access: if f.write { runtime::guest::Access::Write } else { runtime::guest::Access::Read },
        reason: runtime::guest::FaultReason::Unmapped,
    }
}

pub struct LargerPools;

impl hooks::Feature for LargerPools {
    fn manifest(&self) -> Manifest {
        Manifest::new(FEATURE, "Pools past the original's sizes, saved and sent with the game state")
            .always_on()
            .doc("docs/engine/pool-sizes/pool-sizes.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        // The pools and the list of them are guest memory. The copies too big
        // for the block are the host's.
        b.snapshot(SnapshotPolicy::section(outside::save_kept, |bytes, _| outside::load_kept(bytes)));
        b.raw()
            .before(&points::GAME_STATE_WRITE_SLOT, "larger pools: into the checkpoint", |c| {
                let mut m = c.ctx.runtime().memory();
                if m.u32(c.cpu.esp)? == FROM_SAVE {
                    packing(&mut *m, "checkpoint");
                }
                Ok(Flow::Continue)
            })
            // The paired checkpoint hashes the block after this
            // (`campaigns::checkpoint::hooks`).
            .first()
            .optional();
        b.raw()
            .before(&points::SIM_JOIN_SEND_STATE, "larger pools: to a joining machine", |c| {
                packing(&mut *c.ctx.runtime().memory(), "co-op join");
                Ok(Flow::Continue)
            })
            .optional();
        let refused = Arc::new(AtomicBool::new(false));
        let set = Arc::clone(&refused);
        b.raw()
            .before(&points::GAME_STATE_FINISH_CALLBACKS, "larger pools: back from the block", move |c| {
                let mut m = c.ctx.runtime().memory();
                if loaded(&mut *m, c.cpu.esp, c.cpu.eax).map_err(fault)? {
                    set.store(true, Ordering::Relaxed);
                }
                Ok(Flow::Continue)
            })
            .optional();
        b.raw()
            .after(&points::GAME_STATE_RESTORE, "larger pools: the restore's answer", move |c| {
                if refused.swap(false, Ordering::Relaxed) {
                    c.cpu.eax &= !0xff;
                }
                Ok(())
            })
            .optional();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::datum::DatumArray;
    use guest_layout::testing::FakeGuest;
    use pool_sizes::Pool;
    use pool_sizes::outside::{CHARACTERS, Entry, REGION};

    const ESP: u32 = 0x00d0_0000;
    const IDLE: u32 = 0x0080_0000;

    /// A game with one larger pool of 300 characters.
    fn game() -> (FakeGuest, DatumArray) {
        let mut m = FakeGuest::new();
        m.map(ESP, 0x40).map(REGION.start, 0x1000).map(CHARACTERS.start, 0x4000).map(IDLE, 0x2000);
        m.put(0x00d1_0000, b"actor\0\0\0");
        let array = DatumArray::at(CHARACTERS.start);
        array.initialize_contiguous(&mut m, 0x00d1_0000, 512, 0x10, 0, 0).unwrap();
        array.make_valid(&mut m).unwrap();
        for _ in 0..300 {
            array.new_datum(&mut m).unwrap().unwrap();
        }
        outside::note(&mut m, Entry { pool: Pool::Actors, at: CHARACTERS.start, len: 0x4000, idle: IDLE, idle_len: 0x2000 }).unwrap();
        (m, array)
    }

    fn live(m: &FakeGuest, a: &DatumArray) -> i32 {
        a.header_field(m, guest_layout::datum::layout::ACTIVE_COUNT).unwrap()
    }

    #[test]
    fn every_load_of_the_block_brings_the_pools_back() {
        for from in [0x0012_4099, 0x0012_445f, 0x0012_4177, 0x0006_aab8] {
            let (mut m, array) = game();
            packing(&mut m, "test");
            array.delete_all(&mut m).unwrap();
            m.put_u32(ESP, from).put_u8(ESP + JOIN_RESULT, 1);
            assert!(!loaded(&mut m, ESP, 1).unwrap());
            assert_eq!(live(&m, &array), 300, "{from:#x}");
        }
    }

    #[test]
    fn a_block_with_no_pools_fails_the_join_and_the_restore() {
        let (mut m, array) = game();
        m.put_u32(ESP, 0x0006_aab8).put_u8(ESP + JOIN_RESULT, 1);
        assert!(!loaded(&mut m, ESP, 0).unwrap());
        assert_eq!(m.u8(ESP + JOIN_RESULT).unwrap(), 0, "the join answers that it failed");
        m.put_u32(ESP, 0x0012_445f);
        assert!(loaded(&mut m, ESP, 1).unwrap(), "so does the restore");
        assert_eq!(live(&m, &array), 300, "the running game's pools are left alone");
    }

    #[test]
    fn another_caller_and_a_block_cut_short_change_nothing() {
        let (mut m, array) = game();
        packing(&mut m, "test");
        array.delete_all(&mut m).unwrap();
        for (from, eax, result) in [(0x0012_445f, 0, 1), (0x0006_aab8, 1, 0), (0x0012_0000, 1, 1)] {
            m.put_u32(ESP, from).put_u8(ESP + JOIN_RESULT, result);
            assert!(!loaded(&mut m, ESP, eax).unwrap());
            assert_eq!(live(&m, &array), 0, "{from:#x}");
        }
    }
}
