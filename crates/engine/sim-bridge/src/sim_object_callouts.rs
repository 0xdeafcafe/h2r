//! Typed entries for the walks' callouts, marked `replaces_guest`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Walk callouts"). Each
//! runs its kernel in `sim_objects::object_callouts` over [`Host`]; the
//! kernel reserves the frame retail keeps below the entry `ESP` on each
//! guest call, so each callee starts at retail's `ESP`.
//!
//! | Entry | In | Out | Kernel | Guest calls |
//! |---|---|---|---|---|
//! | `a9570` (`OBJECT_REPLICATED_TRANSFORM`) | `eax` object; `ret` | `eax` | `replicated_transform` | `a9640`, `a9820`, `a9a70`, `a9b40`, `a99f0` |
//! | `108a90` (`OBJECT_TYPE_NEW`) | `ebx` object, stack: a, b; `ret 8` | `al` | `type_new` | each ancestor's slot `+2c` |
//! | `fd910` (`WEAPONS_DEFERRED_FIRE`) | `ret` | | `deferred_fire` | `baeb0`, `fd980` |
//! | `bf380` (`OBJECTS_COLLECT`) | `ret` | | `collect` | each pass's `pre` and `main` |
//! | `bf1c0` (`OBJECTS_COLLECT_GATE`) | `eax` mode, `esi` done; `ret` | `al` | `collect_gate` | none |
//! | `bf240` (`OBJECTS_COLLECT_GATHER`) | stack: mode, scratch, size; `ret c` | | `collect_gather` | none |
//! | `bb050` (`OBJECT_SPATIAL_VISIT`) | stack: lists, types, location, centre, radius, out, capacity; `ret 1c` | `ax` | `spatial_visit` | `14a5b0`, `b8940`, `b8a10` |
//! | `bb430` (`OBJECT_CLUSTER_OBJECTS`) | stack: lists, count, clusters, capacity, out; `ret 14` | `ax` | `mark_walks::cluster_objects` | none |
//! | `bec70` (`OBJECT_MARK`) | `eax` object; `ret` | `al` | `mark_walks::mark_object` | none |
//! | `13c5a0` (`OBJECT_MARKER_CHILDREN`) | `esi` object, `eax` name, stack: a, b; `ret 8` | `eax` | `mark_walks::marker_children` | `b8d30`, `b9a90`, `b8ee0` |
//! | `1a54a0` (`AIM_TARGET_CANDIDATES`) | stack: params, cluster, point, direction, a, candidates, b; `ret 1c` | `eax` | `mark_walks::aim_candidates`, with `1a56c0` (each object's candidates, nested for its children) in Rust | `14a6d0`, `1a5910`, `1a5c00` |
//! | `14b6a0` (`PLAYERS_BSP_SWITCH`) | `ret` | `eax` | `mark_walks::players_bsp_switch` | `b9dd0`, `b75a0`, `168f40`, `df5f0`, `6b380`, `1c7e70`, `14e0f0`, `152340` |
//! | `b67c0` (`OBJECTS_INITIALIZE`) | `ret` | `eax` | `storage::initialize` (the ABI) over `object_storage::initialize` (the plan) at `LIMITS`; a raised pool's marks installed (`marks::install`), else `marks::reset` | `1088e0`, `bffa0`, and `d4830`'s table rows that are not `115d10`, `116a10`, `c3a40`; `16b570`, `11c9c0`, `296270` only for an allocator that is not the game-state one or a format `guest_layout::game_state` does not model |
//!
//! `collect` runs `collect_gate` as Rust and calls each pass's `pre`, the
//! second pass's `bf240`, as a guest call; the three read
//! `sim_objects::limits::LIMITS`.
//! The marks readers (`bb050` and the last five) take each object's
//! mark from `sim_objects::marks::current()` (docs/engine/sim-objects/object-update.md,
//! "Visit marks").

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Regs, Ret};
use guest_layout::{Datum, points};
use hooks::Builder;
use sim_objects::callout::Callout;
use sim_objects::damage::guest::GuestMem;
use sim_objects::limits::LIMITS;
use sim_objects::mark_walks::{self, MarkerRegs};
use sim_objects::marks;
use sim_objects::object_callouts;

use crate::callouts::call;
use crate::typed_entries::TypedEntries;

mod storage;

#[cfg(test)]
mod tests;

/// The label of the entries.
pub const LABEL: &str = "walk callouts: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 13] = [
    &points::OBJECT_REPLICATED_TRANSFORM,
    &points::OBJECT_TYPE_NEW,
    &points::WEAPONS_DEFERRED_FIRE,
    &points::OBJECTS_COLLECT,
    &points::OBJECTS_COLLECT_GATE,
    &points::OBJECTS_COLLECT_GATHER,
    &points::OBJECT_SPATIAL_VISIT,
    &points::OBJECT_CLUSTER_OBJECTS,
    &points::OBJECT_MARK,
    &points::OBJECT_MARKER_CHILDREN,
    &points::AIM_TARGET_CANDIDATES,
    &points::PLAYERS_BSP_SWITCH,
    &points::OBJECTS_INITIALIZE,
];

/// The fixed guest functions the kernels call.
pub const GUEST_CALLS: &[u32] = &object_callouts::GUEST_CALLS;

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries =
    TypedEntries { entries: &[(LABEL, &REPLACED)], calls: &[GUEST_CALLS, &mark_walks::GUEST_CALLS, &storage::GUEST_CALLS], install };

/// The objects array's and a tag entry's data pointer.
const DATA: u32 = 0x44;

/// Guest memory over the entry's context. The kernels set each call's
/// reserve themselves.
pub(crate) struct Host {
    cx: Cx,
}

impl Host {
    fn new(cx: &Cx) -> Self {
        Host { cx: cx.clone() }
    }
}

impl GuestMem for Host {
    fn read_u8(&self, at: u32) -> u8 {
        self.cx.read(|m| m.u8(at)).unwrap_or_else(|e| panic!("walk callouts: read {at:#x}: {e:?}"))
    }
    fn read_u16(&self, at: u32) -> u16 {
        self.cx.read(|m| m.u16(at)).unwrap_or_else(|e| panic!("walk callouts: read {at:#x}: {e:?}"))
    }
    fn read_u32(&self, at: u32) -> u32 {
        self.cx.read(|m| m.u32(at)).unwrap_or_else(|e| panic!("walk callouts: read {at:#x}: {e:?}"))
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.cx.write(|m| m.write(at, &[v])).unwrap_or_else(|e| panic!("walk callouts: write {at:#x}: {e:?}"));
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        self.cx.write(|m| m.write(at, &v.to_le_bytes())).unwrap_or_else(|e| panic!("walk callouts: write {at:#x}: {e:?}"));
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        self.cx.write(|m| m.write(at, &v.to_le_bytes())).unwrap_or_else(|e| panic!("walk callouts: write {at:#x}: {e:?}"));
    }
    fn header(&self, h: Datum) -> u32 {
        let data = self.read_u32(self.read_u32(points::OBJECTS.base).wrapping_add(DATA));
        data.wrapping_add((h.raw() & 0xffff).wrapping_mul(12))
    }
    fn definition(&self, tag: u32) -> u32 {
        self.read_u32(self.read_u32(points::TAG_ENTRIES.base).wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    }
    fn info(&mut self, h: Datum) -> u32 {
        logging::gap!(0, "walk callouts: no kernel here asks d5b60 (object {:#x})", h.raw())
    }
    fn enter(&mut self, _lowest: u32) {}
}

impl Callout for Host {
    async fn call(&mut self, what: &'static str, c: GuestCall) -> Regs {
        call(&self.cx, what, c).await
    }
}

/// `a9570 (object: eax)`; `ret`.
pub async fn replicated_transform_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut host = Host::new(&cx);
    let eax = object_callouts::replicated_transform(&mut host, e.esp, e.ebx, e.eax).await;
    Ok(Ret::new(eax, 0))
}

/// `108a90 (object: ebx, a, b) -> al`; `ret 8`.
pub async fn type_new_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (a, b) = (cx.arg(0)?, cx.arg(1)?);
    let mut host = Host::new(&cx);
    let eax = object_callouts::type_new(&mut host, e.ebx, a, b).await;
    Ok(Ret::new(eax, 8))
}

/// `fd910`; `ret`.
pub async fn deferred_fire_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut host = Host::new(&cx);
    let eax = object_callouts::deferred_fire(&mut host, e.esp).await;
    Ok(Ret::new(eax, 0))
}

/// `bf380`; `ret`.
pub async fn collect_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut host = Host::new(&cx);
    let eax = object_callouts::collect(&mut host, &LIMITS, e.esp, e.ebx, e.ecx).await;
    Ok(Ret::new(eax, 0))
}

/// `bf1c0 (mode: eax, done: esi) -> al`; `ret`. No guest call.
pub async fn collect_gate_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut host = Host::new(&cx);
    let eax = object_callouts::collect_gate(&mut host, &LIMITS, e.esp, e.eax, e.esi, e.edi);
    Ok(Ret::new(eax, 0))
}

/// `bf240 (mode, scratch, size)`; `ret c`. No guest call.
pub async fn collect_gather_entry(cx: Cx) -> EntryResult {
    let scratch = cx.arg(1)?;
    let mut host = Host::new(&cx);
    let eax = object_callouts::collect_gather(&mut host, &LIMITS, scratch);
    Ok(Ret::new(eax, 12))
}

/// `bb050 (lists, types, location, centre, radius, out, capacity) -> ax`;
/// `ret 1c`.
pub async fn spatial_visit_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut host = Host::new(&cx);
    let eax = object_callouts::spatial_visit(&mut host, &marks::current(), e.esp).await;
    Ok(Ret::new(eax, 28))
}

/// `bb430 (lists, count, clusters, capacity, out) -> ax`; `ret 14`. No
/// guest call.
pub async fn cluster_objects_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut host = Host::new(&cx);
    let eax = mark_walks::cluster_objects(&mut host, &marks::current(), e.esp);
    Ok(Ret::new(eax, 20))
}

/// `bec70 (object: eax) -> al`; `ret`. No guest call.
pub async fn mark_object_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut host = Host::new(&cx);
    let eax = mark_walks::mark_object(&mut host, &marks::current(), e.eax);
    Ok(Ret::new(eax, 0))
}

/// `13c5a0 (object: esi, name: eax, a, b) -> eax`; `ret 8`.
pub async fn marker_children_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut host = Host::new(&cx);
    let regs = MarkerRegs { object: e.esi, name: e.eax, ecx: e.ecx };
    let eax = mark_walks::marker_children(&mut host, &marks::current(), e.esp, regs).await;
    Ok(Ret::new(eax, 8))
}

/// `1a54a0 (params, cluster, point, direction, a, candidates, b) -> eax`;
/// `ret 1c`.
pub async fn aim_candidates_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut host = Host::new(&cx);
    let eax = mark_walks::aim_candidates(&mut host, &marks::current(), e.esp, e.ecx).await;
    Ok(Ret::new(eax, 28))
}

/// `14b6a0`; `ret`.
pub async fn players_bsp_switch_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut host = Host::new(&cx);
    let eax = mark_walks::players_bsp_switch(&mut host, &marks::current(), e.esp).await;
    Ok(Ret::new(eax, 0))
}

/// `b67c0`; `ret`: the pool at [`LIMITS`]. A raised pool's marks are
/// installed; retail's pool uses retail's array.
pub async fn objects_initialize_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut host = Host::new(&cx);
    let made = storage::initialize(&mut host, &LIMITS, e.esp, e.ecx).await;
    match made.marks {
        Some(m) => {
            if let Err(why) = marks::install(m) {
                logging::gap!((), "objects initialize b67c0: the raised pool's marks did not install ({why:?})");
            }
        }
        None => marks::reset(),
    }
    Ok(Ret::new(made.eax, 0))
}

/// The thirteen run no guest body.
fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::OBJECT_REPLICATED_TRANSFORM, LABEL, |cx| -> EntryFuture { Box::pin(replicated_transform_entry(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::OBJECT_TYPE_NEW, LABEL, |cx| -> EntryFuture { Box::pin(type_new_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::WEAPONS_DEFERRED_FIRE, LABEL, |cx| -> EntryFuture { Box::pin(deferred_fire_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::OBJECTS_COLLECT, LABEL, |cx| -> EntryFuture { Box::pin(collect_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::OBJECTS_COLLECT_GATE, LABEL, |cx| -> EntryFuture { Box::pin(collect_gate_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::OBJECTS_COLLECT_GATHER, LABEL, |cx| -> EntryFuture { Box::pin(collect_gather_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::OBJECT_SPATIAL_VISIT, LABEL, |cx| -> EntryFuture { Box::pin(spatial_visit_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::OBJECT_CLUSTER_OBJECTS, LABEL, |cx| -> EntryFuture { Box::pin(cluster_objects_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::OBJECT_MARK, LABEL, |cx| -> EntryFuture { Box::pin(mark_object_entry(cx)) }).replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_MARKER_CHILDREN, LABEL, |cx| -> EntryFuture { Box::pin(marker_children_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::AIM_TARGET_CANDIDATES, LABEL, |cx| -> EntryFuture { Box::pin(aim_candidates_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::PLAYERS_BSP_SWITCH, LABEL, |cx| -> EntryFuture { Box::pin(players_bsp_switch_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::OBJECTS_INITIALIZE, LABEL, |cx| -> EntryFuture { Box::pin(objects_initialize_entry(cx)) })
        .replaces_guest();
}
