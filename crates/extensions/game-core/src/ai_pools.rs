//! The `ai-pools` feature (docs/engine/sim-ai/ai-pools.md): the AI's guest arrays made at the
//! counts `engine::ai_pools` plans, through two `before` hooks on the callees every maker calls,
//! the game-state allocator's `+0` (`0x124700`) and `data_initialize_contiguous` (`0x16b5f0`).
//! Each answers only for a maker [`engine::ai_pools::POOLS`] names by its return address.
//!
//! The counts are the game's (retail's) unless `H2_AI_POOLS=wide`, and a game may add a
//! reservation ([`engine::ai_pools::reserve`]) before this feature is built. A retail plan installs
//! no hook.

use std::sync::Arc;

use engine::ai_pools::{Answer, Pools, RECORD_BYTES, WIDE_ROOM, limits, reservation, set_record};
use guest_layout::memory::MemFault;
use hooks::{BuildError, Builder, Flow, Manifest, SnapshotPolicy, points};

pub const FEATURE: &str = "ai-pools";

pub struct AiPools;

fn fault(f: MemFault) -> runtime::GuestFault {
    runtime::GuestFault {
        addr: f.addr,
        len: f.len as usize,
        access: if f.write { runtime::guest::Access::Write } else { runtime::guest::Access::Read },
        reason: runtime::guest::FaultReason::Unmapped,
    }
}

fn log(answer: &Answer) {
    if let Answer::Refused(r) = answer {
        logging::gap!((), "{r}");
    }
}

impl hooks::Feature for AiPools {
    fn manifest(&self) -> Manifest {
        Manifest::new(FEATURE, "AI arrays sized from the AI limits").doc("docs/engine/sim-ai/ai-pools.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        // The hooks rewrite an argument at boot from the plan and guest memory; what they made,
        // and the record of it, is in the snapshot's RAM.
        b.snapshot(SnapshotPolicy::Stateless);
        let limits = limits(std::env::var("H2_AI_POOLS").ok().as_deref());
        let pools = Pools::new(&limits, reservation(), WIDE_ROOM);
        for r in pools.refused() {
            logging::gap!((), "{r}");
        }
        if pools.is_retail() {
            return Ok(());
        }
        set_record(b.guest_alloc(RECORD_BYTES, runtime::guest::Permissions::RW)?);
        let pools = Arc::new(pools);
        let p = Arc::clone(&pools);
        b.raw().before(&points::GAME_STATE_ALLOCATE, "pool bytes", move |c| {
            let mut guest = c.ctx.runtime().memory();
            log(&p.on_allocate(&mut *guest, c.cpu.esp).map_err(fault)?);
            Ok(Flow::Continue)
        });
        b.raw().before(&points::DATUM_ARRAY_INITIALIZE_CONTIGUOUS, "pool count", move |c| {
            let answer = {
                let mut guest = c.ctx.runtime().memory();
                pools.on_make(&mut *guest, c.cpu.esp, c.cpu.ebx).map_err(fault)?
            };
            if let Answer::Set(_, count) = answer {
                c.cpu.ebx = count;
            }
            log(&answer);
            Ok(Flow::Continue)
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use engine::ai_pools::{Limits, Pools, Reservation, WIDE_ROOM, limits};

    #[test]
    fn only_wide_widens() {
        assert_eq!(limits(None), Limits::GAME);
        assert_eq!(limits(Some("retail")), Limits::GAME);
        assert_eq!(limits(Some(" Wide ")), Limits::WIDE);
    }

    #[test]
    fn the_game_without_a_reservation_hooks_nothing() {
        assert!(Pools::new(&limits(None), Reservation::NONE, WIDE_ROOM).is_retail());
    }
}
