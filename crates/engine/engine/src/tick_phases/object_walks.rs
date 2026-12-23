//! The tick runs the object walks as Rust rows. The only installed ABI
//! entry here is the type update. The other entry drivers live with the
//! lifted comparisons in `sim_bridge::sim_walks`.

use guest_layout::entry::{Cx, EntryResult, GuestCall, Ret};
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use sim_objects::events::{self, SimEvent};
use sim_objects::object_walks::{self, TypeHost, WalkRead};

pub mod rows;

pub use rows::{FINAL_ROW, POST_ROW, PRE_ROW, UNIT_POSTS, UnitPost, UnitPosts, test_idle};

pub static BATCH_READS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub const PRE: u32 = points::OBJECTS_PRE_PHYSICS.base;
pub const POST: u32 = points::OBJECTS_POST_PHYSICS.base;
pub const FINALIZE: u32 = points::OBJECTS_FINALIZE.base;

const EARLY_MOVER: u32 = 0x0010_9580;
const POST_VISIT: u32 = 0x0010_9660;
const DEFERRED_FIRE: u32 = 0x000f_d910;
const DELETE_TREE: u32 = 0x000b_83b0;
const DELETE_FINISH: u32 = 0x000b_8460;
const COLLECT: u32 = 0x000b_f380;

/// Direct guest callees used by the live rows.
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

struct TypeCalls<'a>(&'a Cx);

impl WalkRead for TypeCalls<'_> {
    fn read<T>(&self, visit: impl FnOnce(&dyn GuestMemory) -> T) -> T {
        self.0.read(visit)
    }
}

impl TypeHost for TypeCalls<'_> {
    async fn type_slot(&mut self, target: u32, object: u32) -> u32 {
        let counter = crate::store_stats::callout_at("object_type_", target);
        let _time = counter.time();
        let call = GuestCall::new(target).args([object]);
        self.0.call_as("object type slot", call).await
            .unwrap_or_else(|e| panic!("object type slot: the guest call failed: {e}")).eax
    }
}

/// `108c60 (object: stack 0) -> al`; `ret 4`.
pub async fn type_update_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let eax = object_walks::type_update(&mut TypeCalls(&cx), object).await;
    Ok(Ret::new(eax, 4))
}

#[cfg(test)]
pub(super) fn idle(g: &mut guest_layout::testing::FakeGuest) {
    test_idle(g);
}
