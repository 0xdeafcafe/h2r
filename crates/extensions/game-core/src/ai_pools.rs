//! The `ai-pools` feature (docs/engine/sim-ai/ai-pools.md): the AI's guest arrays made at the
//! counts `engine::ai_pools` plans, through two `before` hooks on the callees every maker calls,
//! the game-state allocator's `+0` (`0x124700`) and `data_initialize_contiguous` (`0x16b5f0`).
//! Each answers only for a maker [`engine::ai_pools::POOLS`] names by its return address.
//!
//! The counts are the game's (retail's) unless `H2_AI_POOLS=wide`, and a game may add a
//! reservation ([`engine::ai_pools::reserve`]) before this feature is built. A retail plan installs
//! no hook.
//!
//! A row past the block's room lives outside it, in memory this feature takes from the hooks
//! arena at build. Its copies follow the guest's checkpoints (`engine::ai_pools::outside::Carry`):
//! kept with the slot a save writes (`GAME_STATE_SAVE`), put back when a revert runs the state
//! callbacks (`GAME_STATE_FINISH_CALLBACKS` from `0x124094`), and carried by a machine snapshot
//! as this feature's section. What cannot follow is a named gap, logged once: a full restore or
//! a load of a saved image (the bytes hold the block only), and a co-op join over retail's
//! synchronous join (`SIM_JOIN_SEND_STATE`, `SIM_STATE_RECEIVED`: it sends the block only).

use std::sync::{Arc, Mutex};

use engine::ai_pools::outside::{AFTER_LOAD_CALLBACKS, AFTER_RESTORE_CALLBACKS, AFTER_REVERT_CALLBACKS, Carry};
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
        // and the record of it, is in the snapshot's RAM. The checkpoint copies of the arrays
        // outside the block are this feature's section (below).
        b.snapshot(SnapshotPolicy::Stateless);
        let limits = limits(std::env::var("H2_AI_POOLS").ok().as_deref());
        let mut pools = Pools::new(&limits, reservation(), WIDE_ROOM);
        if pools.is_retail() {
            for r in pools.refused() {
                logging::gap!((), "{r}");
            }
            return Ok(());
        }
        pools.settle(|len| b.guest_alloc(len, runtime::guest::Permissions::RW).ok());
        for r in pools.refused() {
            logging::gap!((), "{r}");
        }
        if pools.is_retail() {
            return Ok(());
        }
        set_record(b.guest_alloc(RECORD_BYTES, runtime::guest::Permissions::RW)?);
        let carry = Arc::new(Mutex::new(Carry::new(pools.outside_spans())));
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
        if carry.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            return Ok(());
        }
        carry_checkpoints(b, carry);
        Ok(())
    }
}

fn lock(c: &Mutex<Carry>) -> std::sync::MutexGuard<'_, Carry> {
    c.lock().unwrap_or_else(|e| e.into_inner())
}

/// The checkpoint, snapshot and join hooks of the arrays outside the block.
fn carry_checkpoints(b: &mut Builder, carry: Arc<Mutex<Carry>>) {
    let (save, load) = (Arc::clone(&carry), Arc::clone(&carry));
    b.snapshot(SnapshotPolicy::section(
        move || lock(&save).save_section(),
        move |bytes, _| lock(&load).load_section(bytes),
    ));
    let saving = Arc::clone(&carry);
    b.raw()
        .observe_before(&points::GAME_STATE_SAVE, "pool copies saved", move |o| {
            if let Err(e) = lock(&saving).on_save(&*o.guest()) {
                logging::gap!((), "ai-pools gap: a checkpoint save keeps no copy of the arrays outside the block: {e}");
            }
        })
        .optional();
    b.raw()
        .before(&points::GAME_STATE_FINISH_CALLBACKS, "pool copies reverted", move |c| {
            let rt = Arc::clone(c.ctx.runtime());
            let mut guest = rt.memory();
            let from = guest.u32(c.cpu.esp)?;
            let mut carry = lock(&carry);
            match from {
                AFTER_REVERT_CALLBACKS => {
                    if let Err(e) = carry.on_revert(&mut *guest) {
                        logging::gap!((), "ai-pools gap: a checkpoint revert left the arrays outside the block as they were: {e}");
                    }
                }
                AFTER_RESTORE_CALLBACKS if c.cpu.eax as u8 == 1 => {
                    carry.on_full_restore();
                    logging::gap!((), "ai-pools gap: a full restore from a file holds the game-state block only; the AI arrays outside it keep the live state");
                }
                AFTER_LOAD_CALLBACKS => {
                    carry.on_full_restore();
                    logging::gap!((), "ai-pools gap: a load of a saved image holds the game-state block only; the AI arrays outside it keep the live state");
                }
                _ => {}
            }
            Ok(Flow::Continue)
        })
        .optional();
    b.raw()
        .observe_before(&points::SIM_JOIN_SEND_STATE, "pool join send", |_| {
            logging::gap!((), "ai-pools gap: a co-op join sends the game-state block only; the joining machine's AI arrays outside it are its own");
        })
        .optional();
    b.raw()
        .observe_before(&points::SIM_STATE_RECEIVED, "pool join receive", |_| {
            logging::gap!((), "ai-pools gap: a co-op join received the game-state block only; this machine's AI arrays outside it are its own");
        })
        .optional();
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
