//! Rows 10 (`b6f10`, `objects_before_physics`), 12 (`b7060`,
//! `objects_after_physics`) and 13 (`b7150`, `objects_final`) as the
//! driver's `World` rows (docs/engine/sim-objects/object-update.md, "The
//! tick's object rows"). Each runs its walk (`sim_objects::object_walks`)
//! and, per object, the update `sim_objects::object_update::pre` or `post`
//! as Rust: no guest call and no register-level body lies between the tick
//! and the per-object update.
//!
//! The driver brackets each row as it did the `Port` row it replaces: the
//! row's stores go out before the body and come back after it
//! (`Seam::bracket_before`, `Seam::bracket_after`), and a callout here has
//! no seam of its own. The ledger counts each callout under its row.
//!
//! | Row | Callees |
//! |---|---|
//! | 10 | `pre`'s seven, the early mover wake `109580` |
//! | 12 | `post`'s six, a type slot, the post list visit `109660`, the deferred fire `fd910` |
//! | 13 | `pre`'s seven, `post`'s six, a type slot, `fd910`, the delete passes `b83b0` and `b8460`, the collector `bf380` |
//!
//! A type slot is the descriptor's function at slot `+44` for a kind with
//! no typed kernel, or whose descriptor holds a function other than
//! retail's (a mod's): a guest call, the one dynamic callee. The biped's and
//! the creature's post updates (`dd990`, `118b80`) run as Rust through
//! [`UNIT_POSTS`], which `sim_bridge::sim_object_update` registers.
//!
//! Each guest call is made with retail's registers at retail's `ESP`: a
//! walk's callee inherits the tick's `EBX` (the record), `ESI` and `EDI`,
//! below the tick's reserve and the walk's frame word; the per-object
//! update's `E` is where retail's `call bc470` / `call bc820` would leave it,
//! with the handle at `E+4`.

use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;

use guest_layout::entry::{Cx, GuestCall, Regs};
use guest_layout::memory::GuestMemory;
use sim_anim::skeleton::compose;
use sim_core::det::Fp;
use sim_core::math::NodeMatrix;
use sim_objects::object_update::{self, UpdateHost};
use sim_objects::object_walks::{self, PreVisit, WalkHost};
use sim_world::{Access, StoreId as S, StoreSet, Tick};

use super::{
    BATCH_READS, COLLECT, DEFERRED_FIRE, DELETE_FINISH, DELETE_TREE, EARLY_MOVER, POST_VISIT, deleted_event,
};
use crate::sim_tick::{Callee, Callouts, GUEST_RESERVE, RowFuture, WorldRow};

/// The guest's MXCSR under which `142a60` runs for the scenery after-root
/// (default rounding, exceptions masked).
const MXCSR: u32 = 0x1f80;

/// The reserve of a walk's guest call: the tick's, and the walk's own
/// frame word.
const WALK_RESERVE: u32 = GUEST_RESERVE + 4;

const fn set(ids: &[S]) -> StoreSet {
    StoreSet::of(ids)
}

/// Row 10's sets (`sim_tick::SYSTEMS`).
const PRE_READS: StoreSet = set(&[S::Physics]);
const PRE_WRITES: StoreSet = set(&[S::Objects, S::Physics]);
/// Row 12's.
const POST_READS: StoreSet = set(&[S::Physics, S::Players, S::Game]);
const POST_WRITES: StoreSet = set(&[S::Objects, S::Effects, S::Lights, S::Rng, S::Physics]);
/// Row 13's.
const FINAL_READS: StoreSet = StoreSet::EMPTY;
const FINAL_WRITES: StoreSet = set(&[S::Objects, S::Effects, S::Lights]);

/// The dynamic callee's name: a descriptor's slot function.
pub const SLOT_NAME: &str = "object type slot";

const fn callee(entry: u32, name: &'static str, reads: StoreSet, writes: StoreSet) -> Callee {
    Callee { entry, name, reads, writes }
}

/// `pre`'s seven callees with a row's sets.
macro_rules! pre_callees {
    ($r:expr, $w:expr) => {
        [
            callee(object_update::WAKE_FOR_POST, "object_wake_for_post", $r, $w),
            callee(object_update::REPLICATED_TRANSFORM, "object_replicated_transform", $r, $w),
            callee(object_update::ANIMATION_TICK, "object_animation_tick", $r, $w),
            callee(object_update::TYPE_UPDATE, "object_type_update", $r, $w),
            callee(object_update::DAMAGE_UPDATE, "object_damage_update", $r, $w),
            callee(object_update::CHANGE_COLORS, "object_change_colors", $r, $w),
            callee(object_update::COMPONENT_PRE_UPDATE, "physics_component_pre_update", $r, $w),
        ]
    };
}

/// `post`'s six callees and the type slot with a row's sets.
macro_rules! post_callees {
    ($r:expr, $w:expr) => {
        [
            callee(object_update::COMPONENT_TRANSFORM, "object_component_transform", $r, $w),
            callee(object_update::NODE_MATRICES, "object_node_matrices", $r, $w),
            callee(object_update::COMPONENT_NODES, "physics_component_nodes", $r, $w),
            callee(object_update::BOUNDS, "object_bounds", $r, $w),
            callee(object_update::ATTACHMENTS, "object_attachments", $r, $w),
            callee(object_update::NODES_NOTIFY, "object_nodes_notify", $r, $w),
            callee(0, SLOT_NAME, $r, $w),
        ]
    };
}

const PRE_KERNEL: [Callee; 7] = pre_callees!(PRE_READS, PRE_WRITES);
const POST_KERNEL: [Callee; 7] = post_callees!(POST_READS, POST_WRITES);
const FINAL_PRE: [Callee; 7] = pre_callees!(FINAL_READS, FINAL_WRITES);
const FINAL_POST: [Callee; 7] = post_callees!(FINAL_READS, FINAL_WRITES);

/// Row 10's callees.
pub const PRE_CALLEES: &[Callee] = &[
    PRE_KERNEL[0],
    PRE_KERNEL[1],
    PRE_KERNEL[2],
    PRE_KERNEL[3],
    PRE_KERNEL[4],
    PRE_KERNEL[5],
    PRE_KERNEL[6],
    callee(EARLY_MOVER, "early_mover_wake", PRE_READS, PRE_WRITES),
];

/// Row 12's callees.
pub const POST_CALLEES: &[Callee] = &[
    POST_KERNEL[0],
    POST_KERNEL[1],
    POST_KERNEL[2],
    POST_KERNEL[3],
    POST_KERNEL[4],
    POST_KERNEL[5],
    POST_KERNEL[6],
    callee(POST_VISIT, "post_list_visit", POST_READS, POST_WRITES),
    callee(DEFERRED_FIRE, "deferred_fire", POST_READS, POST_WRITES),
];

/// Row 13's callees.
pub const FINAL_CALLEES: &[Callee] = &[
    FINAL_PRE[0],
    FINAL_PRE[1],
    FINAL_PRE[2],
    FINAL_PRE[3],
    FINAL_PRE[4],
    FINAL_PRE[5],
    FINAL_PRE[6],
    FINAL_POST[0],
    FINAL_POST[1],
    FINAL_POST[2],
    FINAL_POST[3],
    FINAL_POST[4],
    FINAL_POST[5],
    FINAL_POST[6],
    callee(DEFERRED_FIRE, "deferred_fire", FINAL_READS, FINAL_WRITES),
    callee(DELETE_TREE, "delete_tree", FINAL_READS, FINAL_WRITES),
    callee(DELETE_FINISH, "delete_finish", FINAL_READS, FINAL_WRITES),
    callee(COLLECT, "collector", FINAL_READS, FINAL_WRITES),
];

/// Row 10.
pub const PRE_ROW: WorldRow = WorldRow { body: pre_body, callees: PRE_CALLEES };
/// Row 12.
pub const POST_ROW: WorldRow = WorldRow { body: post_body, callees: POST_CALLEES };
/// Row 13.
pub const FINAL_ROW: WorldRow = WorldRow { body: final_body, callees: FINAL_CALLEES };

/// A unit post update as Rust, entered at `entry` (its return address;
/// `object` at `entry+4`), over the row's memory handle.
pub type UnitPost = fn(Cx, u32, u32) -> Pin<Box<dyn Future<Output = ()> + Send>>;

/// The biped's (`dd990`) and the creature's (`118b80`) post updates, whose
/// hosts are the bridge's (`sim_bridge::sim_object_update` sets them).
#[derive(Clone, Copy)]
pub struct UnitPosts {
    pub biped: UnitPost,
    pub creature: UnitPost,
}

/// Set once by the bridge. With none, a biped's or a creature's post update
/// is a gap: logged once and skipped.
pub static UNIT_POSTS: OnceLock<UnitPosts> = OnceLock::new();

fn pre_body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        let _time = crate::seam_static!("pre walk", "tick", "").time();
        let _span = timeline::host::Subsystem::ObjectsPrePhysics.span();
        object_walks::pre_physics(&mut RowWalk::new(a, c, PRE_CALLEES)).await;
        Ok(())
    })
}

fn post_body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        let _time = crate::seam_static!("post walk", "tick", "").time();
        let _span = timeline::host::Subsystem::ObjectsPostPhysics.span();
        object_walks::post_physics(&mut RowWalk::new(a, c, POST_CALLEES)).await;
        Ok(())
    })
}

fn final_body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        let _time = crate::seam_static!("finalize walk", "tick", "").time();
        let _span = timeline::host::Subsystem::ObjectsFinalize.span();
        object_walks::finalize(&mut RowWalk::new(a, c, FINAL_CALLEES)).await;
        Ok(())
    })
}

/// The callee of `callees` at `target`, or the type slot.
fn callee_at(callees: &'static [Callee], target: u32) -> &'static Callee {
    callees
        .iter()
        .find(|c| c.entry == target)
        .or_else(|| callees.iter().find(|c| c.entry == 0 && c.name == SLOT_NAME))
        .unwrap_or_else(|| panic!("object rows: {target:#x} is no callee of the row"))
}

/// Calls `call` as `callee`; a failed call ends the process as the guest's
/// fault would (`sim_bridge::callouts::failed`'s convention).
async fn call_out(a: &mut Access<'_>, c: &Callouts<'_>, callee: &Callee, call: GuestCall) -> Regs {
    c.call(a, callee, call).await.unwrap_or_else(|e| panic!("object rows: {}: the guest call failed: {e}", callee.name))
}

/// The walk host of a row: memory through the row's handle, each guest
/// call a declared callout.
struct RowWalk<'r, 'w, 'c> {
    a: &'r mut Access<'w>,
    c: &'c Callouts<'c>,
    callees: &'static [Callee],
    /// The tick's registers every walk callee inherits.
    record: u32,
    esi: u32,
    edi: u32,
}

impl<'r, 'w, 'c> RowWalk<'r, 'w, 'c> {
    fn new(a: &'r mut Access<'w>, c: &'c Callouts<'c>, callees: &'static [Callee]) -> Self {
        let entry = c.memory().entry();
        Self { a, c, callees, record: c.record(), esi: entry.esi, edi: entry.edi }
    }

    /// A walk callee at retail's `ESP`, with the registers the walk has not
    /// set inherited from the tick.
    async fn walk_call(&mut self, mut call: GuestCall) -> Regs {
        call.ebx.get_or_insert(self.record);
        call.esi.get_or_insert(self.esi);
        call.edi.get_or_insert(self.edi);
        let callee = callee_at(self.callees, call.target);
        call_out(&mut *self.a, self.c, callee, call.reserve(WALK_RESERVE)).await
    }

    /// The per-object update's entry `ESP`: under the walk's frame word,
    /// the handle and the return address, as retail's `push; call` leaves
    /// it. The handle is written at `E+4`.
    fn update_entry(&self, handle: u32) -> u32 {
        let e = self.c.entry_esp().wrapping_sub(WALK_RESERVE).wrapping_sub(8);
        self.c
            .write(|m| m.set_u32(e.wrapping_add(4), handle))
            .unwrap_or_else(|f| panic!("object rows: the update's argument at {:#x}: {f:?}", e.wrapping_add(4)));
        e
    }

    fn update(&mut self) -> RowUpdate<'_, 'w, 'c> {
        RowUpdate { a: &mut *self.a, c: self.c, callees: self.callees }
    }
}

impl WalkHost for RowWalk<'_, '_, '_> {
    fn batch_reads(&self) -> bool {
        BATCH_READS.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn read<T>(&self, visit: impl FnOnce(&dyn GuestMemory) -> T) -> T {
        self.c.read(visit)
    }

    fn set_u8(&mut self, at: u32, v: u8) {
        self.c.write(|m| m.write(at, &[v])).unwrap_or_else(|e| panic!("object rows: write at {at:#x}: {e:?}"));
    }

    async fn pre_object(&mut self, handle: u32, visit: PreVisit) {
        // b6f69, b7031 and b723b: the walk's `ebx` at the call.
        let ebx = match visit {
            PreVisit::Mover { list, .. } => list,
            PreVisit::Live { slot, .. } => 1 << (slot & 31),
            PreVisit::New { slot, .. } => slot,
        };
        let e = self.update_entry(handle);
        // `edx` is the walk's leftover, passed as unknown: `bc470` passes it
        // (with `dl` the body's `+c0 >> 2`) only to `bba20` and `a9570`,
        // before its own `mov edx` at `bc4f3`, and no callee reads it
        // before writing it. Checked by disassembly: `a9570` writes it at
        // `a9576`; `bba20` never touches it and calls `baf80` (writes at
        // `baf8d` or returns at `baf86` without it), `b7360` (writes at
        // `b7361`) and `bc7b0` (writes at `bc7b4`).
        object_update::pre(&mut self.update(), e, ebx, None, handle).await;
    }

    async fn early_mover(&mut self, handle: u32, list: u32) {
        self.walk_call(GuestCall::new(EARLY_MOVER).ebx(list).args([handle])).await;
    }

    async fn post_object(&mut self, handle: u32) {
        let e = self.update_entry(handle);
        let record = self.record;
        object_update::post(&mut self.update(), e, record, handle).await;
    }

    async fn post_visit(&mut self, handle: u32, index: u32) {
        self.walk_call(GuestCall::new(POST_VISIT).eax(handle).ecx(index)).await;
    }

    async fn deferred_fire(&mut self) -> u32 {
        self.walk_call(GuestCall::new(DEFERRED_FIRE)).await.eax
    }

    async fn delete_tree(&mut self, handle: u32) {
        self.walk_call(GuestCall::new(DELETE_TREE).args([handle, 1])).await;
    }

    async fn delete_finish(&mut self, handle: u32) {
        self.walk_call(GuestCall::new(DELETE_FINISH).args([handle, 1])).await;
    }

    async fn collect(&mut self) -> u32 {
        // b71e9 restores the phase caller's EBX (the record) before the tail jump.
        let record = self.record;
        self.walk_call(GuestCall::new(COLLECT).ebx(record)).await.eax
    }

    fn deleted(&mut self, handle: u32, header: u32) {
        self.c.read(|m| deleted_event(m, handle, header));
    }

    async fn type_slot(&mut self, target: u32, object: u32) -> u32 {
        self.walk_call(GuestCall::new(target).args([object])).await.eax
    }
}

/// The registered unit post update `pick` names, entered at `entry`.
async fn unit_post(c: &Callouts<'_>, which: &str, pick: fn(&UnitPosts) -> UnitPost, entry: u32, object: u32) {
    match UNIT_POSTS.get() {
        Some(posts) => pick(posts)(c.memory(), entry, object).await,
        None => logging::gap!((), "object rows: no {which} post update is registered; object {object:#x} skips it"),
    }
}

/// The per-object update's host: each call is made with `ESP` at the
/// kernel's `low` (the reserve below the row's entry), as a declared
/// callout.
struct RowUpdate<'r, 'w, 'c> {
    a: &'r mut Access<'w>,
    c: &'c Callouts<'c>,
    callees: &'static [Callee],
}

impl RowUpdate<'_, '_, '_> {
    fn matrix_at(&self, at: u32) -> NodeMatrix {
        let mut bytes = [0u8; 0x34];
        self.c
            .read(|m| m.read(at, &mut bytes))
            .unwrap_or_else(|e| panic!("object rows: the matrix at {at:#x}: {e:?}"));
        NodeMatrix::from_bytes(&bytes)
    }
}

impl UpdateHost for RowUpdate<'_, '_, '_> {
    fn read_u8(&self, at: u32) -> u8 {
        self.c.read(|m| m.u8(at)).unwrap_or_else(|e| panic!("object rows: read {at:#x}: {e:?}"))
    }
    fn read_u16(&self, at: u32) -> u16 {
        self.c.read(|m| m.u16(at)).unwrap_or_else(|e| panic!("object rows: read {at:#x}: {e:?}"))
    }
    fn read_u32(&self, at: u32) -> u32 {
        self.c.read(|m| m.u32(at)).unwrap_or_else(|e| panic!("object rows: read {at:#x}: {e:?}"))
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.c.write(|m| m.write(at, &[v])).unwrap_or_else(|e| panic!("object rows: write {at:#x}: {e:?}"));
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        self.c.write(|m| m.write(at, &v.to_le_bytes())).unwrap_or_else(|e| panic!("object rows: write {at:#x}: {e:?}"));
    }
    async fn call(&mut self, _what: &'static str, low: u32, c: GuestCall) -> Regs {
        let reserve = self.c.entry_esp().wrapping_sub(low);
        let callee = callee_at(self.callees, c.target);
        call_out(&mut *self.a, self.c, callee, c.reserve(reserve)).await
    }
    fn compose(&mut self, parent: u32, matrix: u32) {
        let a = self.matrix_at(parent);
        let b = self.matrix_at(matrix);
        let (out, _) = compose(&mut Fp::guest(MXCSR), &a, &b);
        self.c
            .write(|m| m.write(matrix, &out.to_bytes()))
            .unwrap_or_else(|e| panic!("object rows: the matrix at {matrix:#x}: {e:?}"));
    }
    async fn creature_post_update(&mut self, entry: u32, object: u32) {
        unit_post(self.c, "creature", |p| p.creature, entry, object).await;
    }
    async fn biped_post_update(&mut self, entry: u32, object: u32) {
        unit_post(self.c, "biped", |p| p.biped, entry, object).await;
    }
}

/// Lays out an empty object pool: the walks find nothing to visit. For the
/// tests of a whole tick on a sparse guest (the engine's, the bridge's and
/// the differential's).
pub fn test_idle(g: &mut guest_layout::testing::FakeGuest) {
    const EMPTY_ARRAY: u32 = 0x006a_5000;
    const EMPTY_MOVERS: u32 = 0x006a_6000;
    const STATE: u32 = 0x006a_8000;
    g.map(EMPTY_ARRAY, 0x1000).map(EMPTY_MOVERS, 0x2000).map(STATE, 4);
    // A retail datum array of 16 twelve-byte headers, none made, so a
    // store import reads it as an empty table.
    let (data, bitmap) = (EMPTY_ARRAY + 0x100, EMPTY_ARRAY + 0x400);
    g.put_u32(EMPTY_ARRAY + 0x20, 16).put_u32(EMPTY_ARRAY + 0x24, 12).put_u16(EMPTY_ARRAY + 0x40, 0x8000);
    g.put_u32(EMPTY_ARRAY + 0x44, data).put_u32(EMPTY_ARRAY + 0x48, bitmap);
    g.put_u32(object_walks::OBJECTS, EMPTY_ARRAY)
        .put_u32(object_walks::LIST_OWNER, EMPTY_MOVERS)
        .put_u32(object_walks::PHASE_STATE, STATE);
}

#[cfg(test)]
mod tests {
    //! One tick's object rows over a biped, a vehicle and a weapon: the walks
    //! and both per-object updates run as Rust, and the only guest calls are
    //! the callees the walks and the kernels list (`object_update::GUEST_CALLS`,
    //! the walks' leaves) and the weapon's type slot.

    use std::sync::Mutex;

    use guest_layout::entry::{self, EntryFuture, Ret};
    use guest_layout::object::header;
    use guest_layout::points;
    use guest_layout::testing::FakeGuest;
    use sim_objects::kind_state::Kind;

    use super::*;
    use crate::tick_phases::object_walks::{FINALIZE, POST, PRE};

    const STACK: u32 = 0x0030_0000;
    const ARRAY: u32 = 0x0060_0000;
    const DATA_AT: u32 = 0x0060_0100;
    const BITMAP: u32 = 0x0060_0200;
    const BODIES: u32 = 0x0061_0000;
    const DESCS: u32 = 0x0062_0000;
    const LEVELS: u32 = 0x0063_0000;
    const GLOBALS: u32 = 0x0064_0000;
    /// The weapon level's post slot: a function no typed kernel claims.
    const WEAPON_SLOT: u32 = 0x0012_3450;
    const KINDS: [Kind; 3] = [Kind::Biped, Kind::Vehicle, Kind::Weapon];

    /// The biped post updates the row ran, with the argument at `entry+4`.
    static BIPED_POSTS: Mutex<Vec<(u32, u32, u32)>> = Mutex::new(Vec::new());

    fn biped_post(cx: Cx, entry: u32, object: u32) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        let arg = cx.read(|m| m.u32(entry.wrapping_add(4))).unwrap();
        BIPED_POSTS.lock().unwrap().push((entry, object, arg));
        Box::pin(async {})
    }

    fn creature_post(_: Cx, entry: u32, object: u32) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        panic!("no creature in the world ({entry:#x}, {object:#x})");
    }

    fn handle(i: u32) -> u32 {
        (0xe001 + i) << 16 | i
    }

    /// Slots 0, 1 and 2: a biped, a vehicle and a weapon, live, awake and due
    /// a post update, with no child, no physics component and no animation.
    /// Each descriptor's ancestry is its kind's levels, retail's slots in the
    /// unit and biped levels and [`WEAPON_SLOT`] in the weapon's.
    fn world() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x8000, 0x10000);
        test_idle(&mut g);
        g.put_u32(points::OBJECTS.base, ARRAY);
        g.put_u32(ARRAY + 0x20, 3).put_u32(ARRAY + 0x24, 12).put_u32(ARRAY + 0x38, 3);
        g.put_u32(ARRAY + 0x44, DATA_AT).put_u32(ARRAY + 0x48, BITMAP).put_u32(BITMAP, 0b111);
        g.map(GLOBALS, 0x100).put_u32(points::GAME_GLOBALS.base, GLOBALS);
        for (i, kind) in KINDS.into_iter().enumerate() {
            let i = i as u32;
            let (at, body, desc) = (DATA_AT + 12 * i, BODIES + 0x400 * i, DESCS + 0x100 * i);
            g.put_u16(at, 0xe001 + i as u16).put_u8(at + 2, header::ACTIVE | header::AWAKE | header::POST);
            g.put_u8(at + 3, kind.type_byte()).put_u32(at + 8, body);
            g.map(body, 0x400).put_u8(body + 0xaa, kind.type_byte());
            g.put_u32(body + 0xc, u32::MAX).put_u32(body + 0x10, u32::MAX).put_u32(body + 0xb4, u32::MAX).put_u16(body + 0x12a, 0xffff);
            g.put_u32(sim_objects::object_walks::DESCRIPTORS + 4 * u32::from(kind.type_byte()), desc);
            for (n, level) in kind.ancestry().iter().enumerate() {
                let level_at = LEVELS + 0x1000 * i + 0x100 * n as u32;
                g.map(level_at, 0x100).put_u32(desc + 0x84 + 4 * n as u32, level_at);
                for &(l, off, function, _) in &object_update::RETAIL_SLOTS {
                    if l == *level {
                        g.put_u32(level_at + off, function);
                    }
                }
                if kind == Kind::Weapon && n == 2 {
                    g.put_u32(level_at + 0x44, WEAPON_SLOT);
                }
            }
            g.put_u32(desc + 0x84 + 4 * kind.ancestry().len() as u32, 0);
        }
        g
    }

    #[test]
    fn a_tick_runs_the_per_object_updates_with_no_guest_body() {
        UNIT_POSTS.get_or_init(|| UnitPosts { biped: biped_post, creature: creature_post });
        let f = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                for row in [PRE, POST, FINALIZE] {
                    crate::sim_tick::run_row_alone(&cx, row, &Tick::new(1, 30)).await?;
                }
                Ok(Ret::new(0, 0))
            })
        };
        // The type update stands for `bba20`: it marks the object due its post
        // update, so the post walk visits all three.
        let callee = |c: &GuestCall, m: &mut dyn GuestMemory| {
            if c.target == object_update::TYPE_UPDATE {
                let at = DATA_AT + 12 * (c.args[0] & 0xffff) + 2;
                let flags = m.u8(at).unwrap();
                m.write(at, &[flags | header::POST]).unwrap();
            }
            Regs::default()
        };
        let r = entry::testing::run(&f, world(), Regs { esp: STACK, ..Default::default() }, callee);
        assert_eq!(r.result, Ok(Ret::new(0, 0)));
        let targets: Vec<u32> = r.calls.iter().map(|c| c.target).collect();
        let listed = |t: &u32| {
            object_update::GUEST_CALLS.contains(t)
                || [EARLY_MOVER, POST_VISIT, DEFERRED_FIRE, DELETE_TREE, DELETE_FINISH, COLLECT].contains(t)
                || *t == WEAPON_SLOT
        };
        assert!(targets.iter().all(listed), "a guest call outside the kernels' callees: {targets:x?}");
        for body in [
            points::OBJECT_PRE_UPDATE.base,
            points::OBJECT_POST_UPDATE.base,
            points::OBJECT_TYPE_POST_UPDATE.base,
            points::BIPED_POST_UPDATE.base,
            points::SIM_UNIT_POSE.base,
            points::VEHICLE_POSE.base,
        ] {
            assert!(!targets.contains(&body), "{body:#x} is Rust in the row");
        }
        let count = |t: u32| targets.iter().filter(|&&x| x == t).count();
        // Pre: each object's type, damage and colour updates. Post: each
        // object's node matrices, bounds and notify.
        for t in [object_update::TYPE_UPDATE, object_update::DAMAGE_UPDATE, object_update::CHANGE_COLORS] {
            assert_eq!(count(t), 3, "{t:#x}");
        }
        for t in [object_update::NODE_MATRICES, object_update::BOUNDS, object_update::NODES_NOTIFY] {
            assert_eq!(count(t), 3, "{t:#x}");
        }
        // The weapon's slot is the one type slot call, made with the weapon.
        let slot: Vec<&GuestCall> = r.calls.iter().filter(|c| c.target == WEAPON_SLOT).collect();
        assert_eq!(slot.iter().map(|c| c.args.clone()).collect::<Vec<_>>(), [vec![handle(2)]]);
        // The biped's post update ran as Rust once, with its argument where
        // retail's slot call pushes it.
        let posts = std::mem::take(&mut *BIPED_POSTS.lock().unwrap());
        assert_eq!(posts.iter().map(|p| (p.1, p.2)).collect::<Vec<_>>(), [(handle(0), handle(0))]);
        // The walks' leaves: the post and final walks' deferred fires, and
        // the collector.
        assert_eq!((count(DEFERRED_FIRE), count(COLLECT)), (2, 1));
    }
}
