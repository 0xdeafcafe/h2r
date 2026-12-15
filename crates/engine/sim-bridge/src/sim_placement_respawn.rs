//! The placement re-create pass `d5640` as a typed entry
//! (docs/engine/sim-objects/object-update.md, "Typed guest callouts";
//! docs/tools/scenario-edit/scenario-editor.md section 6), over
//! `sim_objects::placement_respawn`: its placed-object mask is laid out by
//! [`Limits::RETAIL`] and the scenario's block counts, so a block past
//! retail's per-type limit (`0x44074c`) keeps its own bits, and a map
//! within them gets retail's layout bit for bit. The entry never runs the
//! lifted body.
//!
//! | Callee | Registers in | Out |
//! |---|---|---|
//! | `bf380` collect | none | none |
//! | `18e470` compact | `edi` `[4de2ec]` | none |
//! | `bf0f0` create | `eax` record; stack: type, index, palette block, 1, 1 | none read |
//!
//! `d58a0`, `d5990` and `d59f0` are typed entries (`crate::sim_damage_leaves`)
//! and run here as functions. Retail's frame is `0x2f8` bytes below the
//! entry's `ESP` and no callee takes a pointer into it, so the callouts go
//! below it only to keep retail's stack depth.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use hooks::Builder;
use map::limits::Limits;
use sim_objects::placement_respawn::{self as respawn, RespawnHost, addr};

use crate::sim_damage_appliers::callees::Rt;

/// The label of the entry.
pub const LABEL: &str = "placement respawn: typed";

/// The points whose lifted bodies this replaces.
pub const REPLACED: [&points::Point; 1] = [&points::OBJECT_PLACEMENTS_RESPAWN];

impl RespawnHost for Rt {
    async fn collect(&mut self) {
        self.go("placement respawn collect bf380", GuestCall::new(addr::COLLECT)).await;
    }

    async fn compact(&mut self, pool: u32) {
        self.go("placement respawn compact 18e470", GuestCall::new(addr::COMPACT).edi(pool)).await;
    }

    async fn create(&mut self, record: u32, object_type: u32, index: u32, palette: u32) {
        let c = GuestCall::new(addr::CREATE).eax(record).args([object_type, index, palette, 1, 1]);
        self.go("placement respawn create bf0f0", c).await;
    }

    fn palette_entry(&mut self, record: u32, base: u32) -> u32 {
        crate::sim_damage_leaves::section_of(self.cx(), "d58a0", record, base)
    }

    fn kind_live(&mut self, kind: u8, tag: u32) -> bool {
        // `mov eax, [eax+4]; movsx ecx, byte [esi+2e]; mov edx, eax`.
        crate::sim_damage_leaves::kind_live_of(self.cx(), "d5990", tag, kind, tag) as u8 != 0
    }

    fn ready(&mut self, record: u32) -> bool {
        crate::sim_damage_leaves::ready_of(self.cx(), record) as u8 != 0
    }
}

/// `d5640 ()`; `ret`. `eax` is the last block's count, as retail leaves it.
pub async fn respawn_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(respawn::FRAME_BYTES));
    let eax = respawn::respawn(&mut rt, &Limits::RETAIL).await;
    Ok(Ret::new(eax, 0))
}

/// The registry row: no table body is replaced (`d5640` is not one); the
/// entry's guest calls are declared before it installs.
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[],
    calls: &[respawn::GUEST_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::OBJECT_PLACEMENTS_RESPAWN, LABEL, |cx| -> EntryFuture { Box::pin(respawn_entry(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
