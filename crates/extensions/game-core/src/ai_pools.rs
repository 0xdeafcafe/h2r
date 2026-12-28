//! The `ai-pools` feature (docs/engine/sim-ai/ai-pools.md): the AI's guest arrays made at the
//! counts `engine::ai_pools` plans, through two `before` hooks on the callees every maker calls,
//! the game-state allocator's `+0` (`0x124700`) and `data_initialize_contiguous` (`0x16b5f0`).
//! Each answers only for a maker [`engine::ai_pools::POOLS`] names by its return address.
//!
//! The counts are the table of sizes' (`pool_sizes::TABLE`), the original's with
//! `H2_POOLS=original`, and a game may add a reservation ([`engine::ai_pools::reserve`]) before
//! this feature is built. A retail plan installs no hook.
//!
//! A row past the block's room lives outside it, in `pool_sizes::outside::CHARACTERS`;
//! [`crate::larger_pools`] carries it with the block.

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
        let limits = limits(pool_sizes::sizes());
        let mut pools = Pools::new(&limits, reservation(), WIDE_ROOM);
        if pools.is_retail() {
            for r in pools.refused() {
                logging::gap!((), "{r}");
            }
            return Ok(());
        }
        pools.settle(pool_sizes::outside::room(pool_sizes::outside::CHARACTERS));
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
                pools.on_make(&mut *guest, c.cpu.esp, c.cpu.ebx, c.cpu.esi).map_err(fault)?
            };
            match answer {
                Answer::Set(_, count) => c.cpu.ebx = count,
                Answer::Outside(_, at, count) => {
                    c.cpu.esi = at;
                    c.cpu.ebx = count;
                }
                _ => {}
            }
            log(&answer);
            Ok(Flow::Continue)
        });
        Ok(())
    }
}

