//! The HaloScript runtime on the running game: map initialisation
//! (`0x002090a0`) runs in the Rust VM, so the guest never creates a script
//! thread (docs/formats/hs/hs_vm.md, "Guest adapter"; `engine::hs_runtime`).
//! The per-tick update is the tick driver's phase 8 (`engine::hs_update`).

use guest_layout::entry::Ret;
use hooks::{BuildError, Builder, Manifest, SnapshotPolicy, points};

/// The stack the entry keeps below itself for the guest calls it makes.
const RESERVE: u32 = 0x100;
/// Guest memory for the text the engine makes (`engine::hs_runtime::set_text_region`).
const TEXT_BYTES: u32 = 0x4_0000;

pub struct HsRuntime;

impl hooks::Feature for HsRuntime {
    fn manifest(&self) -> Manifest {
        Manifest::new("hs-runtime", "HaloScript map initialisation in the Rust VM")
            .doc("docs/formats/hs/hs_vm.md")
    }

    fn build(&self, b: &mut Builder<'_>) -> Result<(), BuildError> {
        for calls in engine::hs_runtime::guest_calls() {
            b.calls_guest_slice(calls);
        }
        let text = b.guest_alloc(TEXT_BYTES, runtime::guest::Permissions::RW)?;
        engine::hs_runtime::set_text_region(text, TEXT_BYTES);
        // A scenario may hold more syntax nodes than retail's bitmap covers;
        // the guest evaluators read them through the array, so its bitmap
        // covers every slot a datum addresses (engine::hs_syntax). The
        // arena is guest RAM, so snapshots keep it with the array that
        // points at it. The thread records and cells are sized by the load
        // itself (engine::hs_pool, from hs_runtime::initialize).
        let bitmap = b.guest_alloc(engine::hs_syntax::BITMAP_BYTES, runtime::guest::Permissions::RW)?;
        b.raw().before(&points::HS_MAP_ATTACH, "size the script syntax bitmap", move |call| {
            let mut guest = call.ctx.runtime().memory();
            engine::hs_syntax::prepare(&mut *guest, bitmap).map_err(|f| runtime::GuestFault {
                addr: f.addr,
                len: f.len as usize,
                access: if f.write { runtime::guest::Access::Write } else { runtime::guest::Access::Read },
                reason: runtime::guest::FaultReason::Unmapped,
            })?;
            Ok(hooks::Flow::Continue)
        });
        // Vm::execute runs threads for the scheduler, map, console and
        // command paths. Vm::step handles script calls and selects these
        // native evaluators before any call can park in the guest adapter.
        b.replaces_guest_at(engine::hs_update::EXECUTE, "hs_thread_execute");
        for (evaluator, _) in hs::vm::Native::BY_ADDRESS {
            b.replaces_guest_at(evaluator, "hs_vm_native");
        }
        // A builtin with a Rust body never reaches its lifted evaluator: the
        // adapter answers it in the segment, with no fallback and no
        // comparison. The lift may leave those evaluators out
        // (docs/recompiler/emit/lift-pruning.md, "The replaced list").
        for (evaluator, name) in engine::hs_runtime::rust_evaluators() {
            b.replaces_guest_at(evaluator, name);
        }
        b.raw().implement_async(&points::HS_NEW_MAP, "initialise the script VM", |cx| {
            Box::pin(async move {
                engine::hs_runtime::initialize(&cx, RESERVE).await?;
                Ok(Ret::new(0, 0))
            })
        })
            .replaces_guest();
        // Threads the guest used to create itself: the console and value
        // evaluations and the command scripts' threads.
        b.raw().implement_async(&points::HS_EVALUATE_CONSOLE, "evaluate on the script VM", |cx| {
            Box::pin(async move {
                let (expr, inspect) = (cx.arg(0)?, cx.arg(1)? as u8 != 0);
                let value = engine::hs_runtime::evaluate_console(&cx, RESERVE, expr, inspect).await?;
                Ok(Ret::new(value, 8))
            })
        })
            .replaces_guest();
        b.raw().implement_async(&points::HS_EVALUATE_IMMEDIATE, "evaluate a value on the script VM", |cx| {
            Box::pin(async move {
                let value = engine::hs_runtime::evaluate_immediate(&cx, RESERVE, cx.arg(0)?).await?;
                Ok(Ret::new(value, 4))
            })
        })
            .replaces_guest();
        b.raw().implement_async(&points::HS_COMMAND_THREAD_NEW, "make a command thread in the script VM", |cx| {
            Box::pin(async move {
                let script = i32::from(cx.entry().eax as u16 as i16) as u32;
                Ok(Ret::new(engine::hs_runtime::command_thread_new(&cx, script)?, 0))
            })
        })
            .replaces_guest();
        b.raw().implement_async(&points::HS_COMMAND_THREAD_RUN, "run a command thread in the script VM", |cx| {
            Box::pin(async move {
                let thread = cx.entry().eax;
                Ok(Ret::new(engine::hs_runtime::command_thread_run(&cx, RESERVE, thread).await?, 0))
            })
        })
            .replaces_guest();
        // The VM's state is the world's `hs` extension record, so a checkpoint
        // save keeps it with its slot and a revert puts it back
        // (`sim_bridge::sim_ext` moves the slots; this puts the record in the
        // VM once that has run).
        engine::hs_runtime::on_state(|bytes| {
            let mut state = sim_world::ext::global();
            if bytes.is_empty() {
                state.ext.remove(&sim_world::ext::HS);
            } else if let Err(e) = state.ext.set(&sim_world::ext::HS, bytes.to_vec()) {
                logging::info!(target: "hs_runtime", "the script state is not kept with checkpoints: {e}");
            }
        });
        b.raw()
            .observe_after(&points::GAME_STATE_REVERT, "hs-runtime-revert", |o| {
                let saved = sim_world::ext::global().ext.get(&sim_world::ext::HS).map(<[u8]>::to_vec);
                if let Err(e) = engine::hs_runtime::restore(&*o.guest(), &saved.unwrap_or_default()) {
                    logging::info!(target: "hs_runtime", "checkpoint revert: {e}");
                }
            })
            .optional();
        // The VM's threads and cells live outside guest RAM: a machine
        // snapshot carries them as a section and a load rebuilds the VM on
        // the restored map's tables.
        b.snapshot(SnapshotPolicy::section(engine::hs_runtime::save, |bytes, rt| {
            engine::hs_runtime::restore(&*rt.memory(), bytes)
        }));
        Ok(())
    }
}
