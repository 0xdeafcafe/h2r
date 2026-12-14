//! Tick row 3, `ai_update` `0x001c83c0`, as the driver's `World` row (docs/engine/sim-ai/ai-port-plan.md,
//! "The store"; docs/engine/sim-rewrite.md, "AI: the port plan"). The body is
//! [`sim_ai::update::ai_update`] over the `Ai` store: the guard on the globals, the teardown, the
//! first system (`1c81c0`), the countdown, then the squads (`201c80`), the maintenance
//! (`268510`), the actor update (`1e2f50`), the dialogue queues (`20fb30`) and the slot updates
//! (`293830`) in retail's order. Each system is a Rust port where `sim-ai` has one and a guest
//! call where it has not; the guest calls are the declared callees of [`super::callees`].
//!
//! | Step | Where |
//! |---|---|
//! | before the body | [`enter`]: the AI's arrays and blocks and the stream from the guest |
//! | the body | the stores out of the world (the AI, the objects, the players, the stream), an [`AiCx`] over them and a [`RowHost`] |
//! | a callout | the AI, the objects and the stream into the world's seam, the call, the stores out again ([`exchange`]) |
//! | after the body | [`leave`]: the dirty slots and the blocks, the objects and the stream to the guest |
//!
//! The players and the game's engine globals are read only: the players are taken out of the
//! world for the row (no callee names them, so the guest's copy stays the one its functions read),
//! and the engine's globals and the team pair tables (`game_seam::ai_view`) are read from the guest
//! at the row's start.

use std::sync::Arc;

use guest_layout::entry::{EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_ai::entry::{Args, MEMS, Ret, Slot};
use sim_ai::x::{Host, HostFuture, Stores};
use sim_ai::{AiCx, AiTags, Nav};
use sim_objects::ObjectTable;
use sim_objects::store::{ObjectStore, lock_objects, scatter_objects_at};
use sim_players::PlayersState;
use sim_world::{Access, Rng, Tick, World};

use super::callees::TABLE;
use super::ENTRY;
use crate::sim_tick::{Callouts, RowFuture, System, WorldRow};

/// Shared by the world row and the AI entry bridge, including lifted callers.
pub type BehaviourHeld = fn(&dyn GuestMemory, u32) -> bool;
pub static BEHAVIOUR_HELD: std::sync::OnceLock<BehaviourHeld> = std::sync::OnceLock::new();

/// Row 3.
pub const ROW: WorldRow = WorldRow { body, callees: TABLE };

/// The fault the guest's AI arrays gave, as the driver's seam reports it.
fn fault(f: guest_layout::Fault) -> MemFault {
    MemFault { addr: f.addr, len: f.len as _, write: f.write }
}

/// Before the row: what the AI reads from the guest. The AI's arrays and blocks go into the
/// process's store whole, since the guest's other writers (the loader, the scripts' builtins,
/// the units' hooks) leave them between ticks; the shared stream's word into the world. Rows
/// other than this one have nothing to import here.
pub fn enter(row: &System, world: &mut World, m: &dyn GuestMemory) -> Result<(), MemFault> {
    if row.entry != ENTRY {
        return Ok(());
    }
    world.rng = crate::players_seam::read_seed(m)?;
    let _t = crate::seam_static!("ai row enter", "read", "").time();
    match sim_ai::guest::lock(&sim_ai::guest::AI).refresh(m) {
        Ok(()) => Ok(()),
        Err(sim_ai::guest::ImportError::Fault(f)) => Err(fault(f)),
        Err(e) => panic!("ai: the guest's AI arrays are corrupt: {e:?}"),
    }
}

/// After the row: what the guest's remaining readers take from it. The store's dirty slots and
/// its blocks, the objects' dirty slots and the stream's word.
pub fn leave(row: &System, world: &mut World, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    if row.entry != ENTRY {
        return Ok(());
    }
    let _t = crate::seam_static!("ai row leave", "write", "").time();
    sim_ai::guest::lock(&sim_ai::guest::AI).scatter(&mut *m).map_err(fault)?;
    scatter_objects_at(&mut *m, &world.get::<ObjectStore>().0, "ai_update row leave")?;
    crate::players_seam::scatter_seed(&world.rng, m)
}

/// Swaps the AI, the objects and the stream between the system's hands and the world, so the
/// seam of a callout scatters them from where it looks and imports into the same place.
fn exchange(a: &mut Access<'_>, st: &mut Stores<'_>) {
    let world = a.lend();
    std::mem::swap(st.ai, &mut *sim_ai::guest::lock(&sim_ai::guest::AI));
    std::mem::swap(st.objects, &mut *lock_objects(&world.get::<ObjectStore>().0));
    std::mem::swap(st.rng, &mut world.rng);
}

/// The bytes a block of `len` words takes in scratch, each block on a 16-byte boundary.
fn block_bytes(len: u16) -> u32 {
    (u32::from(len) * 4).next_multiple_of(16)
}

/// The AI's guest calls over the row's callouts: the host of the row's [`AiCx`].
struct RowHost<'x, 'y, 'z> {
    a: &'x mut Access<'y>,
    c: &'x Callouts<'z>,
}

impl Host for RowHost<'_, '_, '_> {
    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, mut st: Stores<'a>) -> HostFuture<'a> {
        Box::pin(async move {
            assert_eq!(args.regs[6], 0, "sim-ai: callout {addr:#x} needs ebp, which a guest call does not set");
            let Ok(index) = TABLE.binary_search_by_key(&addr, |c| c.entry) else {
                // A named gap: the call is skipped and answers eax 0, st0 0.0; nothing was written.
                return logging::gap!(
                    Ret { eax: 0, float: 0.0 },
                    "sim-ai: callout {addr:#x} is not in engine::ai_update::callees::TABLE"
                );
            };
            let callee = &TABLE[index];
            // The pointer arguments go in scratch below the record, each block on a 16-byte
            // boundary; the call is made below the scratch.
            let total: u32 = args.mem.iter().flatten().map(|m| block_bytes(m.words.len() as u16)).sum();
            let base = self.c.scratch(total);
            let mut regs = args.regs;
            let mut stack = args.stack;
            let mut at = [0u32; MEMS];
            let mut next = 0;
            for (i, m) in args.mem.iter().enumerate() {
                let Some(m) = m else { continue };
                at[i] = base.wrapping_add(next);
                next += block_bytes(m.words.len() as u16);
                match m.at {
                    Slot::Reg(r) => regs[r as usize] = at[i],
                    Slot::Stack(s) => stack[usize::from(s)] = at[i],
                }
            }
            let what = format!("sim-ai callout {addr:#x}");
            self.c
                .write(|mem| -> Result<(), MemFault> {
                    for (i, m) in args.mem.iter().enumerate() {
                        let Some(m) = m else { continue };
                        let bytes: Vec<u8> = m.words.iter().flat_map(|w| w.to_le_bytes()).collect();
                        mem.write(at[i], &bytes)?;
                    }
                    Ok(())
                })
                .unwrap_or_else(|e| panic!("{what}: scratch write: {e:?}"));
            let mut call: GuestCall = self
                .c
                .guest_call_below(callee, total)
                .eax(regs[0])
                .ecx(regs[1])
                .edx(regs[2])
                .ebx(regs[3])
                .esi(regs[4])
                .edi(regs[5])
                .args(stack);
            if args.xmm0 != 0 {
                call = call.xmm0(u128::from(args.xmm0));
            }
            exchange(self.a, &mut st);
            let done = self.c.call(&mut *self.a, callee, call).await;
            exchange(self.a, &mut st);
            let r = done.unwrap_or_else(|e| panic!("{what}: the guest call failed: {e}"));
            self.c
                .read(|mem| -> Result<(), MemFault> {
                    for (i, m) in args.mem.iter_mut().enumerate() {
                        let Some(m) = m else { continue };
                        let mut bytes = vec![0u8; m.words.len() * 4];
                        mem.read(at[i], &mut bytes)?;
                        for (w, c) in m.words.iter_mut().zip(bytes.chunks_exact(4)) {
                            *w = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                        }
                    }
                    Ok(())
                })
                .unwrap_or_else(|e| panic!("{what}: scratch read: {e:?}"));
            let float = match r.st0 {
                Some(v) => sim_objects::x80::f32_from_f80(v),
                None => f32::from_bits(r.xmm0 as u32),
            };
            Ret { eax: r.eax, float }
        })
    }

    /// `b8d30` over the row's own objects: no guest call, no seam ([`super::marker_lookup`]). The
    /// call's frame and records sit in the guest's stack scratch, as the callout's blocks do.
    #[cfg(feature = "runtime-glue")]
    fn marker_lookup(
        &mut self,
        objects: &ObjectTable,
        object: u32,
        name: u32,
        capacity: u32,
        out_at: Option<u32>,
        out: &mut [u8],
    ) -> Option<u32> {
        let counter = crate::store_stats::callout_cached("obj_b8d30");
        let _t = counter.time();
        let out_at = out_at.unwrap_or_else(|| self.c.scratch(out.len() as u32 + 0x100));
        let frame_at = self.c.scratch(out.len() as u32 + 0x2000);
        self.c.read(|m| super::marker_lookup::lookup(m, objects, object, name, capacity, frame_at, out_at, out))
    }

    fn behaviour_held(&mut self, actor: u32) -> bool {
        BEHAVIOUR_HELD.get().is_some_and(|held| self.c.read(|m| held(m, actor)))
    }

    fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
        self.c.read(|m| m.read(addr, out)).unwrap_or_else(|e| panic!("sim-ai: guest read at {addr:#x}: {e:?}"));
    }

    fn write_mem(&mut self, addr: u32, bytes: &[u8]) {
        self.c.write(|m| m.write(addr, bytes)).unwrap_or_else(|e| panic!("sim-ai: guest write at {addr:#x}: {e:?}"));
    }
}

fn body<'a>(a: &'a mut Access<'_>, t: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        // The engine's globals and the live team pair tables, read before any store leaves the world.
        let game = c.read(|m| crate::game_seam::ai_view(m)).map_err(EntryError::Fault)?;
        // The stores out of the world: the AI (`enter` imported it), the objects, the stream and
        // the players, which the AI reads and no callee names.
        // `enter` read the AI's headers and salts; each record loads through the row's memory
        // the first time a port touches it, while `_reading` is held.
        let _reading = sim_ai::guest::reading(&c.memory());
        let mut ai = std::mem::take(&mut *sim_ai::guest::lock(&sim_ai::guest::AI));
        let mut objects = ObjectTable::default();
        let mut rng = Rng::new(0);
        let mut players = PlayersState::default();
        {
            let world = a.lend();
            std::mem::swap(&mut objects, &mut *lock_objects(&world.get::<ObjectStore>().0));
            std::mem::swap(&mut rng, &mut world.rng);
            std::mem::swap(&mut players, world.get_mut::<PlayersState>());
        }
        // The tags are read at the first tick the AI runs or tears down, and dropped when the
        // map epoch moves (`engine::lifecycle::drop_derived`), not by this row.
        let wanted = ai.globals.enabled() != 0 && (ai.globals.on() != 0 || ai.globals.ran() != 0);
        let tags: Arc<AiTags> = if wanted {
            c.read(|m| sim_ai::guest::tags(m))
        } else {
            Arc::new(AiTags::default())
        };
        let nav = Nav::default();
        {
            let mut host = RowHost { a: &mut *a, c };
            let mut cx = AiCx {
                ai: &mut ai,
                objects: &mut objects,
                players: &players,
                game: &game,
                rng: &mut rng,
                tick: *t,
                tags: &tags,
                nav: &nav,
                host: &mut host,
            };
            sim_ai::update::ai_update(&mut cx).await;
        }
        {
            let world = a.lend();
            std::mem::swap(&mut objects, &mut *lock_objects(&world.get::<ObjectStore>().0));
            std::mem::swap(&mut rng, &mut world.rng);
            std::mem::swap(&mut players, world.get_mut::<PlayersState>());
        }
        *sim_ai::guest::lock(&sim_ai::guest::AI) = ai;
        Ok(())
    })
}
