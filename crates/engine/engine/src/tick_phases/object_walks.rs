//! The object phases share one guest adapter between the direct tick path
//! and the ABI entry points. The traversal and update order live in
//! `sim_objects::object_walks`.

use guest_layout::entry::{Cx, EntryResult, GuestCall, Regs, Ret};
use guest_layout::points;
use sim_objects::events::{self, SimEvent};
use sim_objects::object_walks::{self, PreVisit, WalkHost};
use timeline::host::Subsystem;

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

/// Every guest function the entries call; the type slots are indirect and
/// are the type updates' own entries.
pub const GUEST_CALLS: &[u32] =
    &[PRE_OBJECT, EARLY_MOVER, POST_OBJECT, POST_VISIT, DEFERRED_FIRE, DELETE_TREE, DELETE_FINISH, COLLECT];

/// The stack space the tick keeps live while a walk calls the guest.
struct TickFrame {
    record: u32,
    reserve: u32,
}

struct WalkCalls<'a> {
    cx: &'a Cx,
    tick: Option<TickFrame>,
}

impl WalkCalls<'_> {
    async fn call(&self, name: &'static str, mut call: GuestCall) -> Regs {
        let counter = if name == "object type slot" {
            crate::store_stats::callout_at("object_type_", call.target)
        } else {
            crate::store_stats::callout_cached(name)
        };
        let _time = counter.time();
        if let Some(tick) = &self.tick {
            // Only inherit registers the walk hasn't repurposed for the visit.
            let entry = self.cx.entry();
            call.ebx.get_or_insert(tick.record);
            call.esi.get_or_insert(entry.esi);
            call.edi.get_or_insert(entry.edi);
            call = call.reserve(tick.reserve + size_of::<u32>() as u32);
        }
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

/// Run the phase within the tick's stack frame. The tick scatters and
/// imports its stores around the phase so callbacks can see each other's
/// writes in the arena without a table import between object visits.
pub(super) async fn run(cx: &Cx, reserve: u32, record: u32, entry: u32) {
    let subsystem = match entry {
        PRE => Subsystem::ObjectsPrePhysics,
        POST => Subsystem::ObjectsPostPhysics,
        FINALIZE => Subsystem::ObjectsFinalize,
        _ => panic!("object walks: unknown phase {entry:#x}"),
    };
    let _time = match entry {
        PRE => crate::seam_static!("pre walk", "tick", ""),
        POST => crate::seam_static!("post walk", "tick", ""),
        _ => crate::seam_static!("finalize walk", "tick", ""),
    }.time();
    let _span = subsystem.span();
    WalkCalls { cx, tick: Some(TickFrame { record, reserve }) }.run(entry).await;
}

impl WalkHost for WalkCalls<'_> {
    fn batch_reads(&self) -> bool {
        BATCH_READS.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn read<T>(&self, visit: impl FnOnce(&dyn guest_layout::memory::GuestMemory) -> T) -> T {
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
        let ebx = self.tick.as_ref().map_or_else(|| self.cx.entry().ebx, |tick| tick.record);
        self.call("collector bf380", GuestCall::new(COLLECT).ebx(ebx)).await.eax
    }

    fn deleted(&mut self, handle: u32, header: u32) {
        // These reads enrich the deletion event. An unreadable field is
        // recorded as unknown.
        let (kind, definition) = self.cx.read(|m| {
            let kind = m.u8(header.wrapping_add(3)).unwrap_or(u8::MAX);
            let definition = m.u32(header.wrapping_add(8)).and_then(|body| m.u32(body)).unwrap_or(u32::MAX);
            (kind, definition)
        });
        events::push(SimEvent::ObjectDeleted {
            id: guest_layout::Datum(handle),
            kind,
            definition: guest_layout::Datum(definition),
        });
    }

    async fn type_slot(&mut self, target: u32, object: u32) -> u32 {
        self.call("object type slot", GuestCall::new(target).args([object])).await.eax
    }
}

/// `b6f10 ()`; `ret`.
pub async fn pre_entry(cx: Cx) -> EntryResult {
    let eax = WalkCalls { cx: &cx, tick: None }.run(PRE).await;
    Ok(Ret::new(eax, 0))
}

/// `b7060 ()`; `ret`.
pub async fn post_entry(cx: Cx) -> EntryResult {
    let eax = WalkCalls { cx: &cx, tick: None }.run(POST).await;
    Ok(Ret::new(eax, 0))
}

/// `b7150 ()`; its last act is the jump to the collector `bf380`.
pub async fn finalize_entry(cx: Cx) -> EntryResult {
    let eax = WalkCalls { cx: &cx, tick: None }.run(FINALIZE).await;
    Ok(Ret::new(eax, 0))
}

/// `108c60 (object: stack 0) -> al`; `ret 4`.
pub async fn type_update_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let eax = object_walks::type_update(&mut WalkCalls { cx: &cx, tick: None }, object).await;
    Ok(Ret::new(eax, 4))
}

#[cfg(test)]
pub(super) fn idle(g: &mut guest_layout::testing::FakeGuest) {
    const EMPTY_ARRAY: u32 = 0x006a_5000;
    const EMPTY_MOVERS: u32 = 0x006a_6000;
    const STATE: u32 = 0x006a_8000;
    g.map(EMPTY_ARRAY, 0x1000).map(EMPTY_MOVERS, 0x2000).map(STATE, 4);
    g.put_u32(object_walks::OBJECTS, EMPTY_ARRAY)
        .put_u32(object_walks::LIST_OWNER, EMPTY_MOVERS)
        .put_u32(object_walks::PHASE_STATE, STATE);
}
