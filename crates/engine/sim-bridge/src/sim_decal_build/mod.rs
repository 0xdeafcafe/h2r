//! The decal builder and store in the game (docs/engine/sim-effects/decal-builder-port.md,
//! "The entry and its hooks"; docs/engine/wide-geometry.md, "Decals").
//!
//! `add_chain` (`0x17ee20`) and the store's lifecycle (`0x17d190..0x17d860`
//! and the pool's two callbacks) are Rust entries that replace the guest:
//! the island under `0x17ee20` and the lifted lifecycle no longer run.
//!
//! | Entry | Kind | Rust |
//! |---|---|---|
//! | `0x17ee20` `add_chain` | async | `decal_build::{setup, frame, gather, emit}` per link |
//! | `0x17d220` init | async | the record array (`sim_objects::pool_setup::make`), the group block, `0x43890` ([`init`]) |
//! | `0x17d690` update | async | `Decals::update`, the pool's stamp and releases in the step |
//! | `0x17d520` flush | async | `Decals::flush` |
//! | `0x17d710` cluster release | async | `Decals::release_permanent` |
//! | `0x17d330` map end | async | `Decals::dispose_map` over the pool |
//! | `0x17d350` place | async | entry A in Rust per record (`sim_collision_bridge::bsp::leaf_at`, the wide BSP on a wide map), then `Decals::place_unclustered` |
//! | `0x17d440` unplace | async | `0x23aa70` in Rust (`entry::scenario_clusters`, `Decals::release_permanent` per cluster), then `Decals::unplace_all`, in one step |
//! | `0x17d190` owners | sync | `Decals::rebuild_owners` |
//! | `0x17d2e0` reset | sync | `Decals::reset` |
//! | `0x17d5f0` flags | sync | `Decals::drop_flags` |
//! | `0x17d810` chain delete | sync | `Decals::delete_chain` |
//! | `0x43820` owner callback | sync | `Decals::allocation_released` |
//! | `0x43850` eviction test | sync | retail's read of the owner's flags |
//!
//! The arena is the store's saved form ([`arena`]): each entry gathers the
//! store, runs, and writes back what changed, so the guest's checkpoint
//! save and revert, the full restore, snapshots and the arena hash carry
//! the store with no hook of their own. The draw reads the store as the
//! last step left it ([`lend`], `scene_extract::decals::install_store`);
//! a revert, a restore, a map load or a snapshot load drops that copy
//! until the next step.
//!
//! Dispose `0x17d2a0` is `engine::native_cache_flush`'s register-level
//! body (`TARGET_HOLD_RELEASE`): the stream released, the array cleared,
//! the pool's record freed through its heap. The vertex pool is a page pool
//! (`sim_effects::page_pool`, the record at `[0x509448]`): a store step
//! reaches it through [`world::GuestPool`], and `add_chain` allocates
//! through the kernel with the store's two callbacks answered in Rust
//! ([`NATIVES`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::{self, Loc, Point, Sig};
use hooks::Builder;
use runtime::{CpuAbi, GuestFault};
use sim_effects::decal_build::ClusterId;
use sim_effects::decal_build::emit::Shade;
use sim_effects::decals::{Allocator, Decals, NONE};
use sim_effects::page_pool::Native;

use crate::typed_entries::TypedEntries;

pub(crate) mod arena;
pub(crate) mod entry;
pub(crate) mod init;
pub mod world;

#[cfg(test)]
mod tests;

pub use entry::Env;
pub use world::{FloodCall, Services, ShadeCall};

/// The label of the entries.
pub const LABEL: &str = "sim.native.decal-build";
const DOC: &str = "docs/engine/sim-effects/decal-builder-port.md";

/// The record array's header pointer.
pub(crate) const DECALS: u32 = 0x004e_a950;
/// The group block's pointer.
pub(crate) const GROUPS: u32 = 0x004e_a94c;
/// The owner table, one word an allocation.
pub(crate) const OWNERS: u32 = 0x004c_8798;
/// The vertex pool's allocator.
pub(crate) const GEOMETRY: u32 = 0x0050_9448;
/// The vertex pool's stream header; `+4` the physical base.
pub(crate) const STREAM: u32 = 0x0050_9444;
/// The tag table's pointer.
pub(crate) const TAGS: u32 = 0x004e_3b44;
/// The game time record's pointer.
pub(crate) const TIME: u32 = 0x0051_0c54;
/// `DECAL_CREATE`'s hit position, its site and the present counter.
pub(crate) const HIT_WORDS: u32 = 0x0051_0c80;
pub(crate) const SITE: u32 = 0x0046_dd4c;
pub(crate) const STAMP: u32 = 0x0048_5aa0;
/// The shared random stream's pointer; `+4` the word.
pub(crate) const RNG: u32 = 0x004e_7408;
/// The texture cache's present stamp setup compares an image's with.
pub(crate) const TEXTURE_STAMP: u32 = 0x004e_6488;
pub(crate) use sim_collision::layout::{FLOOD_ACTIVE, FLOOD_EPOCH};
/// The spread's return from the flood.
pub(crate) const FLOOD_RETURN: u32 = 0x0018_0bbd;
/// The structure's collision BSP, the structure, and its index (`0xffff`
/// when none is loaded).
pub(crate) const STRUCTURE_BSP: u32 = 0x004e_033c;
pub(crate) const STRUCTURE: u32 = 0x004e_0348;
pub(crate) const BSP_INDEX: u32 = 0x0046_86c4;

/// The guest functions the entries call.
pub(crate) const TEXTURE_GET: u32 = 0x0012_ccf0;
pub(crate) const TEXTURE_REQUEST: u32 = 0x0012_ce00;

pub const GUEST_CALLS: &[u32] = &[TEXTURE_GET, TEXTURE_REQUEST];

const fn fn_point(name: &'static str, base: u32, args: &'static [(&'static str, Loc)], ret: Option<Loc>, pop: u16) -> Point {
    Point::new(name, base, Sig::Fn { args, ret, pop }, DOC)
}

pub const ADD_CHAIN: Point = fn_point(
    "DECAL_ADD_CHAIN",
    0x0017_ee20,
    &[
        ("tag", Loc::Ecx),
        ("placement", Loc::Ebx),
        ("bsp", Loc::Stack(0)),
        ("matrix", Loc::Stack(1)),
        ("direction", Loc::Stack(2)),
        ("radius_scale", Loc::Stack(3)),
        ("scenario", Loc::Stack(4)),
        ("sequence", Loc::Stack(5)),
        ("skip_overlap", Loc::Stack(6)),
    ],
    Some(Loc::Al),
    0x1c,
);
const REBUILD_OWNERS: Point = fn_point("DECALS_REBUILD_OWNERS", 0x0017_d190, &[("unused", Loc::Stack(0))], None, 4);
const RESET: Point = fn_point("DECALS_RESET", 0x0017_d2e0, &[], None, 0);
const DISPOSE_MAP: Point = fn_point("DECALS_DISPOSE_FROM_OLD_MAP", 0x0017_d330, &[], None, 0);
const PLACE_UNCLUSTERED: Point = fn_point("DECALS_PLACE_UNCLUSTERED", 0x0017_d350, &[], None, 0);
const UNPLACE_ALL: Point = fn_point("DECALS_UNPLACE_ALL", 0x0017_d440, &[], None, 0);
const FLUSH: Point = fn_point("DECALS_FLUSH", 0x0017_d520, &[], None, 0);
const DROP_FLAGS: Point = fn_point("DECALS_DROP_FLAGS", 0x0017_d5f0, &[("permanent", Loc::Stack(0))], None, 4);
const UPDATE: Point = fn_point("DECALS_UPDATE", 0x0017_d690, &[], None, 0);
const RELEASE_PERMANENT: Point = fn_point("DECALS_RELEASE_PERMANENT", 0x0017_d710, &[("cluster", Loc::Stack(0))], None, 4);
const DELETE_CHAIN: Point = fn_point("DECAL_DELETE_CHAIN", 0x0017_d810, &[("handle", Loc::Eax)], None, 0);
pub(crate) const ALLOCATION_RELEASED: Point =
    fn_point("DECAL_ALLOCATION_RELEASED", 0x0004_3820, &[("allocation", Loc::Stack(0))], None, 4);
pub(crate) const ALLOCATION_LOCKED: Point =
    fn_point("DECAL_ALLOCATION_LOCKED", 0x0004_3850, &[("allocation", Loc::Stack(0))], Some(Loc::Eax), 4);

/// The entries' row: no register-level body of `BODIES` is replaced (the
/// island and the lifecycle are lifted functions, not object bodies).
pub const TYPED: TypedEntries = TypedEntries { entries: &[], calls: &[GUEST_CALLS, init::GUEST_CALLS], install };

/// The game's answers to the flood and the shade.
pub const NATIVE: Services = Services { flood: native_flood, shade: native_shade };

fn install(b: &mut Builder) {
    install_with(b, NATIVE);
}

/// Every entry and hook, with `services` answering the flood and the shade.
pub fn install_with(b: &mut Builder, services: Services) {
    b.raw()
        .implement(&ADD_CHAIN, LABEL, move |cpu, ctx, pc| {
            let env = Env { mxcsr: cpu.mxcsr, x87_control: cpu.x87.control };
            hooks::entry::start_with(cpu, ctx, pc, move |cx| Box::pin(entry::add_chain(cx, env, services)))
        })
        .context_only()
        .replaces_guest();
    b.raw()
        .implement(&UPDATE, LABEL, |cpu, ctx, pc| {
            let env = Env { mxcsr: cpu.mxcsr, x87_control: cpu.x87.control };
            hooks::entry::start_with(cpu, ctx, pc, move |cx| Box::pin(entry::update(cx, env)))
        })
        .context_only()
        .replaces_guest();
    b.raw().implement_async(&points::DECALS_INITIALIZE, LABEL, |cx| Box::pin(init::initialize(cx))).replaces_guest();
    b.raw().implement_async(&FLUSH, LABEL, |cx| Box::pin(entry::flush(cx))).replaces_guest();
    b.raw().implement_async(&RELEASE_PERMANENT, LABEL, |cx| Box::pin(entry::release_permanent(cx))).replaces_guest();
    b.raw().implement_async(&DISPOSE_MAP, LABEL, |cx| Box::pin(entry::dispose_map(cx))).replaces_guest();
    b.raw()
        .implement(&PLACE_UNCLUSTERED, LABEL, |cpu, ctx, pc| {
            let env = Env { mxcsr: cpu.mxcsr, x87_control: cpu.x87.control };
            hooks::entry::start_with(cpu, ctx, pc, move |cx| Box::pin(entry::place_unclustered(cx, env)))
        })
        .context_only()
        .replaces_guest();
    b.raw().implement_async(&UNPLACE_ALL, LABEL, |cx| Box::pin(entry::unplace_all(cx))).replaces_guest();
    sync(b, &REBUILD_OWNERS, rebuild_owners);
    sync(b, &RESET, reset);
    sync(b, &DROP_FLAGS, drop_flags);
    sync(b, &DELETE_CHAIN, delete_chain);
    sync(b, &ALLOCATION_RELEASED, allocation_released);
    sync(b, &ALLOCATION_LOCKED, allocation_locked);
    // The draw's copy is the last step's: a load that rewrites the arena
    // drops it until the next step.
    b.raw().observe_before(&points::CACHE_TAGS_LOAD, "decal store: map load", |_| invalidate());
    b.raw().observe_after(&points::GAME_STATE_REVERT, "decal store: revert", |_| invalidate()).optional();
    b.raw().observe_before(&points::GAME_STATE_FINISH_CALLBACKS, "decal store: restore", |_| invalidate()).optional();
}

pub(crate) fn fault(f: MemFault) -> GuestFault {
    GuestFault {
        addr: f.addr,
        len: f.len as usize,
        access: if f.write { runtime::guest::Access::Write } else { runtime::guest::Access::Read },
        reason: runtime::guest::FaultReason::Unmapped,
    }
}

/// A hook that runs to its return with no guest call: `f` answers the
/// registers and the bytes the function pops.
fn sync(b: &mut Builder, point: &'static Point, f: fn(&mut CpuAbi, &mut dyn GuestMemory) -> Result<u32, MemFault>) {
    b.raw()
        .implement(point, LABEL, move |cpu, ctx, _| {
            let mut mem = ctx.memory();
            let pop = {
                let m: &mut dyn GuestMemory = &mut *mem;
                f(cpu, m).map_err(fault)?
            };
            mem.ret(cpu, pop)
        })
        .context_only()
        .replaces_guest();
}

fn store(m: &mut dyn GuestMemory, f: impl FnOnce(&mut Decals)) -> Result<(), MemFault> {
    entry::with_store(m, false, |d, _, _| f(d)).map(|_| ())
}

/// `0x17d190` (`ret 4`).
fn rebuild_owners(_: &mut CpuAbi, m: &mut dyn GuestMemory) -> Result<u32, MemFault> {
    store(m, Decals::rebuild_owners)?;
    Ok(4)
}

/// `DECALS_RESET` (`0x17d2e0`).
fn reset(_: &mut CpuAbi, m: &mut dyn GuestMemory) -> Result<u32, MemFault> {
    store(m, Decals::reset)?;
    Ok(0)
}

/// `0x17d5f0` (`ret 4`, the byte argument).
fn drop_flags(cpu: &mut CpuAbi, m: &mut dyn GuestMemory) -> Result<u32, MemFault> {
    let permanent = m.u8(cpu.esp + 4)? != 0;
    store(m, |d| d.drop_flags(permanent))?;
    Ok(4)
}

/// Whether a handle's index names a slot of the array; retail would read
/// past it.
fn in_array(d: &Decals, handle: u32, at: &str) -> bool {
    ((handle & 0xffff) as usize) < d.records().len()
        || logging::gap!(false, "decals: {at}: handle {handle:#010x} names a slot past the record array")
}

/// `0x17d810` (`eax` the handle).
fn delete_chain(cpu: &mut CpuAbi, m: &mut dyn GuestMemory) -> Result<u32, MemFault> {
    let handle = cpu.eax;
    store(m, |d| {
        if in_array(d, handle, "0x17d810") {
            d.delete_chain(handle)
        }
    })?;
    Ok(0)
}

/// The pool's two callbacks, answered in Rust when the page pool's kernel
/// calls them (`sim_effects::page_pool`).
pub(crate) const NATIVES: &[(u32, Native)] = &[(ALLOCATION_RELEASED.base, released), (ALLOCATION_LOCKED.base, locked)];

/// `0x43820` (`ret 4`): the owner's chain deleted and the owner cleared.
/// An owner already none (the store released it first) changes nothing.
fn allocation_released(cpu: &mut CpuAbi, m: &mut dyn GuestMemory) -> Result<u32, MemFault> {
    let allocation = m.u32(cpu.esp + 4)?;
    cpu.eax = released(m, allocation)?;
    Ok(4)
}

/// `0x43820`'s body: the owner, `EAX` back.
fn released(m: &mut dyn GuestMemory, allocation: u32) -> Result<u32, MemFault> {
    let owner = m.u32(OWNERS + 4 * (allocation & 0xffff))?;
    if owner != NONE {
        store(m, |d| {
            if in_array(d, owner, "0x43820") {
                d.allocation_released(allocation)
            }
        })?;
    }
    Ok(owner)
}

/// `0x43850` (`ret 4`): EAX 1 when the allocation's owner is kept or
/// permanent (`+2 & 3`), ECX and EDX as retail leaves them.
fn allocation_locked(cpu: &mut CpuAbi, m: &mut dyn GuestMemory) -> Result<u32, MemFault> {
    let allocation = m.u32(cpu.esp + 4)?;
    let (eax, ecx, edx) = locked_words(m, allocation)?;
    (cpu.eax, cpu.ecx, cpu.edx) = (eax, ecx, edx);
    Ok(4)
}

/// `0x43850`'s body: `EAX`, `ECX` and `EDX` as retail leaves them.
fn locked_words(m: &dyn GuestMemory, allocation: u32) -> Result<(u32, u32, u32), MemFault> {
    let header = m.u32(DECALS)?;
    let owner = m.u32(OWNERS + 4 * (allocation & 0xffff))?;
    let at = (owner & 0xffff) << 6;
    let flags = m.u8(m.u32(header + 0x44)?.wrapping_add(at) + 2)?;
    Ok((u32::from(flags & 3 != 0), at, header))
}

/// `0x43850` for the kernel: `EAX`.
fn locked(m: &mut dyn GuestMemory, allocation: u32) -> Result<u32, MemFault> {
    Ok(locked_words(m, allocation)?.0)
}

/// The store as the last step left it, with each live record's allocation
/// placed, for the draw.
struct Lent {
    decals: Decals,
    offsets: Arc<HashMap<u32, usize>>,
}

static LENT: Mutex<Option<Lent>> = Mutex::new(None);

/// Keeps `decals`, just scattered, for the draw.
pub(crate) fn publish(m: &dyn GuestMemory, decals: Decals) {
    let mut offsets = HashMap::new();
    for r in decals.records().iter().filter(|r| r.live()) {
        let a = r.allocation & 0xffff;
        if offsets.contains_key(&a) {
            continue;
        }
        match world::offset_of(m, r.allocation) {
            Ok(Some(o)) => {
                offsets.insert(a, o);
            }
            Ok(None) => {}
            Err(f) => logging::gap!((), "decal draw: allocation {:#x}'s record is unreadable ({f:?})", r.allocation),
        }
    }
    *LENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Lent { decals, offsets: Arc::new(offsets) });
}

/// Drops the draw's copy: the arena changed under it.
pub fn invalidate() {
    *LENT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Runs `f` with the store and the allocator that places its vertices,
/// when a step has left one (`scene_extract::decals::StoreSource`).
pub fn lend(f: &mut dyn FnMut(&Decals, &dyn Allocator)) {
    let lent = LENT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(l) = lent.as_ref() {
        let placed = world::Placed(Arc::clone(&l.offsets));
        f(&l.decals, &placed);
    }
}

/// The flood (`0x14a5b0`) through the collision kernel's Rust body, on the
/// frame [`world::GuestWorld`] wrote.
fn native_flood(m: &mut dyn GuestMemory, call: &FloodCall) -> Option<Vec<ClusterId>> {
    let Some(g) = m.machine_mut() else {
        return logging::gap!(None, "decal spread: the cluster flood needs the runtime's guest memory");
    };
    let mut cpu = CpuAbi { esp: call.esp, mxcsr: call.mxcsr, ..CpuAbi::default() };
    cpu.x87.control = call.x87_control;
    let entry = sim_collision::Entry::ClusterFlood;
    match sim_collision_bridge::clusters::spatial::dispatch(entry, &mut cpu, g, &sim_collision::WORLD) {
        Ok(Some(_)) => {}
        Ok(None) => {
            let why = sim_collision::take_bail();
            return logging::gap!(None, "decal spread: the cluster flood declined ({why:?}); the decal is dropped");
        }
        Err(f) => return logging::gap!(None, "decal spread: the cluster flood faulted ({f:?}); the decal is dropped"),
    }
    // `0x180bbd`: `cmp ax,0x200; jle`, then `movsx` of the count.
    let n = (cpu.eax as u16 as i16).clamp(0, 0x200) as u32;
    let list = call.args[4];
    let m: &dyn GuestMemory = &*m;
    (0..n)
        .map(|i| m.u16(list + 2 * i).map(|c| ClusterId::new(world::widen(c))))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|f| logging::gap!((), "decal spread: the flood's list is unreadable ({f:?})"))
        .ok()
}

/// The shade (`0x0d47d0`) over the lightmap store.
fn native_shade(m: &mut dyn GuestMemory, call: &ShadeCall) -> Shade {
    let unlit = Shade { colour: [0; 3], lit: false };
    let Some(g) = m.machine_mut() else {
        return logging::gap!(unlit, "decal shade: the shade needs the runtime's guest memory");
    };
    let store = match engine::sim_lightmap::ensure(g) {
        Ok(s) => s,
        Err(gap) => {
            engine::sim_lightmap::gap(&gap);
            Arc::new(engine::sim_lightmap::Store::empty())
        }
    };
    let fpu = engine::light_constants::Fpu { mxcsr: call.mxcsr, x87_control: call.x87_control };
    let under = if sim_collision::wide_level::installed() {
        engine::sim_lightmap::decal::Under::Wide { esp: call.esp, placement: call.placement }
    } else {
        engine::sim_lightmap::decal::Under::Retail { esp: call.esp, placement: call.placement }
    };
    engine::sim_lightmap::decal::surface_shade(g, &store, fpu, under)
        .unwrap_or_else(|f| logging::gap!(unlit, "decal shade: the shade faulted ({f:?})"))
}
