//! The object phases: the tick's rows 10, 12 and 13 ([`rows`], `World`
//! rows that run the walks and the per-object updates as Rust), the type
//! update's ABI entry `108c60` (`sim_bridge::sim_walks` installs it), and
//! the walks' ABI entries over guest calls to `bc470` and `bc820`, which
//! nothing installs: no guest code calls the walks but the tick, whose rows
//! replace them, so they serve as the lifted differential's drivers
//! (`sim_bridge::sim_walks` tests). The traversal and update order live in
//! `sim_objects::object_walks`.

use guest_layout::entry::{Cx, EntryResult, GuestCall, Regs, Ret};
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use sim_objects::events::{self, SimEvent};
use sim_objects::object_walks::{self, PreVisit, WalkHost};

pub mod rows;

pub use rows::{FINAL_ROW, POST_ROW, PRE_ROW, UNIT_POSTS, UnitPost, UnitPosts, test_idle};

pub static BATCH_READS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub const PRE: u32 = points::OBJECTS_PRE_PHYSICS.base;
pub const POST: u32 = points::OBJECTS_POST_PHYSICS.base;
pub const FINALIZE: u32 = points::OBJECTS_FINALIZE.base;

const PRE_OBJECT: u32 = 0x000b_c470;
const EARLY_MOVER: u32 = 0x0010_9580;
const POST_OBJECT: u32 = 0x000b_c820;
const POST_VISIT: u32 = 0x0010_9660;
const DEFERRED_FIRE: u32 = 0x000f_d910;
const DELETE_TREE: u32 = 0x000b_83b0;
const DELETE_FINISH: u32 = 0x000b_8460;
const COLLECT: u32 = 0x000b_f380;

/// The walks' guest callees the tick's rows call (the type slots are
/// indirect and are the type updates' own entries). Not `bc470` or
/// `bc820`: the rows run their kernels as Rust, and only the uninstalled
/// ABI entries call them.
pub const GUEST_CALLS: &[u32] = &[EARLY_MOVER, POST_VISIT, DEFERRED_FIRE, DELETE_TREE, DELETE_FINISH, COLLECT];

/// Whether `entry` is one of the three object rows: the driver brackets
/// them with the row's own seam (`sim_tick::run_world_row`).
pub const fn is_row(entry: u32) -> bool {
    matches!(entry, PRE | POST | FINALIZE)
}

/// The deletion event of the finalize's delete pass. The reads enrich it;
/// an unreadable field is recorded as unknown.
fn deleted_event(m: &dyn GuestMemory, handle: u32, header: u32) {
    let kind = m.u8(header.wrapping_add(3)).unwrap_or(u8::MAX);
    let definition = m.u32(header.wrapping_add(8)).and_then(|body| m.u32(body)).unwrap_or(u32::MAX);
    events::push(SimEvent::ObjectDeleted { id: guest_layout::Datum(handle), kind, definition: guest_layout::Datum(definition) });
}

/// The walks over an ABI entry's context: each callee inherits the entry's
/// registers.
struct WalkCalls<'a> {
    cx: &'a Cx,
}

impl WalkCalls<'_> {
    async fn call(&self, name: &'static str, call: GuestCall) -> Regs {
        let counter = if name == "object type slot" {
            crate::store_stats::callout_at("object_type_", call.target)
        } else {
            crate::store_stats::callout_cached(name)
        };
        let _time = counter.time();
        self.cx.call_as(name, call).await.unwrap_or_else(|e| panic!("{name}: the guest call failed: {e}"))
    }

    async fn run(&mut self, entry: u32) -> u32 {
        match entry {
            PRE => object_walks::pre_physics(self).await,
            POST => object_walks::post_physics(self).await,
            FINALIZE => object_walks::finalize(self).await,
            _ => panic!("object walks: unknown phase {entry:#x}"),
        }
    }
}

impl WalkHost for WalkCalls<'_> {
    fn batch_reads(&self) -> bool {
        BATCH_READS.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn read<T>(&self, visit: impl FnOnce(&dyn GuestMemory) -> T) -> T {
        self.cx.read(visit)
    }

    fn set_u8(&mut self, at: u32, v: u8) {
        self.cx.write(|m| m.write(at, &[v])).unwrap_or_else(|e| panic!("object walks: write at {at:#x}: {e:?}"));
    }

    async fn pre_object(&mut self, handle: u32, visit: PreVisit) {
        let call = GuestCall::new(PRE_OBJECT).args([handle]);
        let call = match visit {
            // b6f69, b7031 and b723b respectively.
            PreVisit::Mover { list, header } => call.ebx(list).esi(handle).edi(header),
            PreVisit::Live { objects, slot } => call.ebx(1 << (slot & 31)).esi(objects).edi(slot),
            PreVisit::New { slot, header } => call.ebx(slot).esi(header).edi(handle),
        };
        self.call("object pre update bc470", call).await;
    }

    async fn early_mover(&mut self, handle: u32, list: u32) {
        self.call("early mover wake 109580", GuestCall::new(EARLY_MOVER).ebx(list).args([handle])).await;
    }

    async fn post_object(&mut self, handle: u32) {
        self.call("object post update bc820", GuestCall::new(POST_OBJECT).args([handle])).await;
    }

    async fn post_visit(&mut self, handle: u32, index: u32) {
        self.call("post list visit 109660", GuestCall::new(POST_VISIT).eax(handle).ecx(index)).await;
    }

    async fn deferred_fire(&mut self) -> u32 {
        self.call("deferred fire fd910", GuestCall::new(DEFERRED_FIRE)).await.eax
    }

    async fn delete_tree(&mut self, handle: u32) {
        self.call("delete tree b83b0", GuestCall::new(DELETE_TREE).args([handle, 1])).await;
    }

    async fn delete_finish(&mut self, handle: u32) {
        self.call("delete finish b8460", GuestCall::new(DELETE_FINISH).args([handle, 1])).await;
    }

    async fn collect(&mut self) -> u32 {
        // b71e9 restores the phase caller's EBX before the tail jump.
        let ebx = self.cx.entry().ebx;
        self.call("collector bf380", GuestCall::new(COLLECT).ebx(ebx)).await.eax
    }

    fn deleted(&mut self, handle: u32, header: u32) {
        self.cx.read(|m| deleted_event(m, handle, header));
    }

    async fn type_slot(&mut self, target: u32, object: u32) -> u32 {
        self.call("object type slot", GuestCall::new(target).args([object])).await.eax
    }
}

/// `b6f10 ()`; `ret`.
pub async fn pre_entry(cx: Cx) -> EntryResult {
    let eax = WalkCalls { cx: &cx }.run(PRE).await;
    Ok(Ret::new(eax, 0))
}

/// `b7060 ()`; `ret`.
pub async fn post_entry(cx: Cx) -> EntryResult {
    let eax = WalkCalls { cx: &cx }.run(POST).await;
    Ok(Ret::new(eax, 0))
}

/// `b7150 ()`; its last act is the jump to the collector `bf380`.
pub async fn finalize_entry(cx: Cx) -> EntryResult {
    let eax = WalkCalls { cx: &cx }.run(FINALIZE).await;
    Ok(Ret::new(eax, 0))
}

/// `108c60 (object: stack 0) -> al`; `ret 4`.
pub async fn type_update_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let eax = object_walks::type_update(&mut WalkCalls { cx: &cx }, object).await;
    Ok(Ret::new(eax, 4))
}

#[cfg(test)]
pub(super) fn idle(g: &mut guest_layout::testing::FakeGuest) {
    test_idle(g);
}
