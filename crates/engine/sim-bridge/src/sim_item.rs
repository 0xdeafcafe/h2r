//! The item update `10b4d0` as a typed entry (docs/engine/sim-objects/object-update.md,
//! "Typed guest callouts"; slice K5 of docs/engine/sim-world/sim-world-design.md).
//!
//! The kernel is `sim_objects::item::update`; [`ItemCalls`] is the live
//! host, on the same body sync as `sim_vehicle::VehicleCalls` (the objects
//! walk is a guest row, so the guest's array is the truth: the body is read
//! into an `ObjectRecord`, the bytes the kernel changed are written before
//! each callout, and the whole body is read again after it).
//!
//! The item update reserves `0xac` bytes and saves four registers. Its
//! [`Scratch`] starts `0xbc` bytes below entry ESP and holds the vector `bc190` makes at `+14`, the
//! origin `sim_objects::world_position` (`b9dd0`) makes at `+28`, the effect record (`d6660`'s bytes, written in Rust) at `+34`
//! (its word `+7c` none at `+b0`), the location `ba300` makes at `+50`
//! and the record's floats at `+3c`, `+58` and `+88` (`+b8`: a byte, 4).
//! The callees' registers are the table in `sim_objects::item`'s docs.
//!
//! Three of the update's callees, and the follow's contact, are Rust
//! kernels as well, each a typed entry (`replaces_guest`) for any guest
//! caller and called directly by its Rust caller at the `ESP` retail's
//! call gives it (from the update, the entry's less `CALL_ESP`, or
//! `ATTACHED_CALL_ESP` for the attached move), over `Rt`:
//!
//! | Entry | In | Out | Kernel |
//! |---|---|---|---|
//! | `10b850` `ITEM_FOLLOW` | stack: object; `ret 4` | `eax` | `item::follow::follow` |
//! | `10d5f0` `ITEM_SPIN` | `eax` object; `ret` | `eax` the body | `item::spin::spin` |
//! | `10d710` `ITEM_ATTACHED_MOVE` | `eax` `&point`, `edi` `&axis`, stack: object, `&out`; `ret 8` | `eax` | `item::attached::attached_move` |
//! | `10c880` `ITEM_CONTACT` | `ecx` `&velocity`, `esi` `&record`, stack: object, `&next`; `ret 8` | `eax` | `item::contact::contact` |
//!
//! The update and the follow call the attached move; the follow calls the
//! contact. No caller reads either's `eax`. Their callees, and the
//! follow's, are guest calls (`GUEST_CALLS` of each). At
//! the rest record's write the follow calls `sim_hit_readers::sites::rest_write`
//! with its frame and the body, as the `ITEM_REST_WRITE` hook does inside
//! the lifted body; the hook stays installed.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Regs, Ret};
use guest_layout::points;
use guest_layout::Datum;
use hooks::Builder;
use sim_effects::damage;
use sim_objects::ObjectRecord;
use sim_objects::callout::Callout;
use sim_objects::damage::guest::GuestMem;
use sim_objects::item::follow::{self, FollowHost};
use sim_objects::item::{attached, contact};
use sim_objects::item::spin;
use sim_objects::item::{self, Constants, Definition, ItemHost};
use sim_objects::world_position;

use crate::callouts::{Scratch, call};
use crate::sim_vehicle::{K_ONE, NONE, VehicleCalls};

/// The label of the entry.
pub const LABEL: &str = "item: typed";
/// The labels of the follow's and the spin's entries.
pub const FOLLOW_LABEL: &str = "item follow: typed";
pub const SPIN_LABEL: &str = "item spin: typed";
/// The labels of the attached move's and the contact's entries.
pub const ATTACHED_LABEL: &str = "item attached move: typed";
pub const CONTACT_LABEL: &str = "item contact: typed";

/// `10b4d0` reserves locals and saves EBX, EBP and ESI. The in-world path
/// saves EDI as well, then pops it before the bitmap and follow calls.
const OUTER_FRAME: u32 = 0xac + 3 * 4;
const FRAME: u32 = OUTER_FRAME + 4;
/// Spin pushes the return address. Follow has popped EDI and pushes the item.
const CALL_ESP: u32 = FRAME + 4;
/// Where the follow returns to in `10b4d0`.
const FOLLOW_RETURN: u32 = 0x0010_b83c;
/// How far below the update's entry `ESP` the attached move begins
/// (`10b624`: two arguments more), and where it returns to.
const ATTACHED_CALL_ESP: u32 = CALL_ESP + 8;
const ATTACHED_RETURN: u32 = 0x0010_b629;

/// Slots relative to ESP after the fourth push.
const VECTOR: u32 = 0x14;
const ORIGIN: u32 = 0x28;
const RECORD: u32 = 0x34;
const _: () = assert!(RECORD + damage::SIZE as u32 == FRAME);
const RECORD_NONE: u32 = 0xb0;
const RECORD_KIND: u32 = 0xb8;
const LOCATION: u32 = 0x50;

const SPECIAL_WORD: u32 = 0x0046_86c4;
const FALL_VECTOR: u32 = 0x0046_87bc;
const FALL_SCALE: u32 = 0x0051_e9c4;
const DAMPING: u32 = 0x0045_dc84;

const GROUND_TEST: u32 = 0x0018_4000;
const NODE_MATRICES: u32 = 0x000b_8bd0;
const TRANSFORM: u32 = 0x0014_2570;
const FALL: u32 = 0x0010_cf80;
const BEFORE_DELETE: u32 = 0x000b_c190;
const LOCATION_CALL: u32 = 0x000b_a300;
const EFFECT_NEW: u32 = 0x000d_6c80;
const DELETE_EFFECT: u32 = 0x0017_6780;
const DEFINITION_CALL: u32 = 0x0016_eb20;

/// Every guest function the typed entry calls.
pub const GUEST_CALLS: &[u32] = &[
    GROUND_TEST,
    points::OBJECT_GET_TYPED.base,
    NODE_MATRICES,
    TRANSFORM,
    FALL,
    points::OBJECT_WAKE_FOR_POST.base,
    BEFORE_DELETE,
    LOCATION_CALL,
    EFFECT_NEW,
    DELETE_EFFECT,
    points::OBJECT_DELETE.base,
    DEFINITION_CALL,
];

/// The live host.
pub(crate) struct ItemCalls(pub(crate) VehicleCalls);

impl ItemCalls {
    fn s(&self, offset: u32) -> u32 {
        self.0.s(offset)
    }

    fn words(&self, at: u32) -> [u32; 3] {
        [0, 4, 8].map(|o| self.0.u32_at(at + o))
    }
}

impl ItemHost for ItemCalls {
    fn constants(&self) -> Constants {
        let h = &self.0;
        let time = h.u32_at(points::GAME_TIME.base);
        Constants {
            special: h.u16_at(SPECIAL_WORD),
            step: h.f32_at(time + 4),
            fall_scale: h.f32_at(h.u32_at(FALL_SCALE)),
            fall_vector: h.vector_at(FALL_VECTOR),
            damping: h.f32_at(DAMPING),
        }
    }

    fn definition(&self, datum: Datum) -> Definition {
        let h = &self.0;
        Definition::read(h.definition_address(datum.raw()), |at| h.u32_at(at))
    }

    fn network_mode(&self) -> u8 {
        let g = self.0.u32_at(points::GAME_GLOBALS.base);
        self.0.u8_at(g + 0xc)
    }

    async fn ground_test(&mut self, body: &mut ObjectRecord, a: u8, b: i16) -> bool {
        let call = GuestCall::new(GROUND_TEST).eax(u32::from(a)).ecx(i32::from(b) as u32);
        self.0.on(body, "item ground test 184000", call).await.eax as u8 != 0
    }

    async fn lookup(&mut self, body: &mut ObjectRecord, holder: u32, edx: u32) -> (u32, u32) {
        let call = GuestCall::new(points::OBJECT_GET_TYPED.base).eax(holder).edx(edx).args([NONE]);
        let result = self.0.on(body, "item holder badc0", call).await;
        (result.eax, result.edx)
    }

    async fn node_matrices(&mut self, body: &mut ObjectRecord, holder: u32, node: u32) -> u32 {
        let call = GuestCall::new(NODE_MATRICES).eax(holder).args([node]);
        self.0.on(body, "item node matrices b8bd0", call).await.eax
    }

    async fn transform(&mut self, body: &mut ObjectRecord, matrix: u32) -> u32 {
        let call = GuestCall::new(TRANSFORM)
            .eax(self.0.body_addr.wrapping_add(0x140))
            .edx(self.s(ORIGIN))
            .args([matrix]);
        self.0.on(body, "item transform 142570", call).await.edx
    }

    async fn attached_move(&mut self, body: &mut ObjectRecord, object: u32, edx: u32) {
        // The attached move, in Rust where `10b624` calls it: `push 0;
        // push ebx; call` leaves the return address and the two arguments.
        self.0.flush(body);
        let esp = self.0.cx.entry().esp.wrapping_sub(ATTACHED_CALL_ESP);
        self.0.put(esp, &[ATTACHED_RETURN, object, 0]);
        let axis = self.0.body_addr.wrapping_add(0x158);
        attached::attached_move(&mut Rt::new(&self.0.cx), esp, edx, axis, object, 0).await;
        self.0.reload(body);
    }

    async fn fall(&mut self, body: &mut ObjectRecord, object: u32, vector: [f32; 3]) {
        self.0.put(self.s(VECTOR), &vector.map(f32::to_bits));
        let call = GuestCall::new(FALL).eax(self.s(VECTOR)).args([object, 0]);
        self.0.on(body, "item fall 10cf80", call).await;
    }

    async fn damped(&mut self, body: &mut ObjectRecord, object: u32) {
        // The spin, in Rust where `10b6dc` calls it.
        self.0.flush(body);
        let esp = self.0.cx.entry().esp.wrapping_sub(CALL_ESP);
        spin::spin(&mut Rt::new(&self.0.cx), esp, object);
        self.0.reload(body);
    }

    async fn wake_for_post(&mut self, body: &mut ObjectRecord, object: u32) {
        let call = GuestCall::new(points::OBJECT_WAKE_FOR_POST.base).eax(object);
        self.0.on(body, "wake for post bba20", call).await;
    }

    async fn before_delete(&mut self, body: &mut ObjectRecord, object: u32) -> [u32; 3] {
        let call = GuestCall::new(BEFORE_DELETE).eax(object).ecx(self.s(VECTOR));
        self.0.on(body, "item before delete bc190", call).await;
        self.words(self.s(VECTOR))
    }

    async fn origin(&mut self, body: &mut ObjectRecord, object: u32) -> [u32; 3] {
        self.0.put16(self.s(RECORD_NONE), 0xffff);
        // `b9dd0`, typed: the body the kernel holds is written out first.
        self.0.flush(body);
        let h = &self.0;
        let words = world_position::world_position(
            &|a, n| match n {
                1 => u32::from(h.u8_at(a)),
                2 => u32::from(h.u16_at(a)),
                _ => h.u32_at(a),
            },
            object,
        );
        self.0.put(self.s(ORIGIN), &words);
        words
    }

    async fn effect_record(&mut self, _body: &mut ObjectRecord, link: u32) {
        // `d6660`: the damage record's initial bytes in the frame's slot.
        let h = &self.0;
        let record = damage::initial_record(
            link,
            h.u16_at(damage::INIT_WORD_7C),
            h.u16_at(damage::INIT_WORD_22),
            h.u32_at(damage::INIT_ONE),
        );
        let at = self.s(RECORD);
        crate::sim_vehicle::fault("write", at, h.cx.write(|m| m.write(at, &record)));
    }

    async fn effect_place(&mut self, body: &mut ObjectRecord, object: u32, vector: [u32; 3], origin: [u32; 3]) {
        let h = &self.0;
        h.put(self.s(RECORD + 8), &vector);
        h.put(self.s(RECORD + 0x54), &[h.u32_at(K_ONE)]);
        h.put8(self.s(RECORD_KIND), 4);
        let call = GuestCall::new(LOCATION_CALL).eax(self.s(LOCATION)).ecx(object);
        self.0.on(body, "item location ba300", call).await;
        let h = &self.0;
        h.put(self.s(RECORD + 0x24), &origin);
        h.put(self.s(RECORD + 0x30), &origin);
    }

    async fn effect_new(&mut self, body: &mut ObjectRecord) {
        let call = GuestCall::new(EFFECT_NEW).args([self.s(RECORD), NONE]);
        self.0.on(body, "item effect new d6c80", call).await;
    }

    async fn delete_effect(&mut self, body: &mut ObjectRecord, object: u32, deleted: u32) {
        let call = GuestCall::new(DELETE_EFFECT)
            .edx(object)
            .ebx(self.s(VECTOR))
            .xmm0(0)
            .args([deleted, 0, 0, 0]);
        self.0.on(body, "item delete effect 176780", call).await;
    }

    async fn delete(&mut self, body: &mut ObjectRecord, object: u32) {
        let call = GuestCall::new(points::OBJECT_DELETE.base).args([object]);
        self.0.on(body, "item delete b8540", call).await;
    }

    async fn definition_call(&mut self, body: &mut ObjectRecord, address: u32) {
        self.0.flush(body);
        let bitmap_call = GuestCall::new(DEFINITION_CALL).reserve(OUTER_FRAME).args([address]);
        call(&self.0.cx, "item definition call 16eb20", bitmap_call).await;
        self.0.reload(body);
    }

    async fn follow(&mut self, body: &mut ObjectRecord, object: u32) -> u32 {
        // The follow, in Rust where `10b837` calls it: `push ebx; call`
        // leaves the return address and the handle, which the rest
        // record's hook reads back (`[esp+140]` in its frame).
        self.0.flush(body);
        let esp = self.0.cx.entry().esp.wrapping_sub(CALL_ESP);
        self.0.put(esp, &[FOLLOW_RETURN, object]);
        let mut rt = Rt::new(&self.0.cx);
        let eax = follow::follow(&mut rt, esp, object).await;
        self.0.reload(body);
        eax
    }
}

/// Guest memory over an entry's context for the follow and the spin. A
/// guest call goes at the frame the kernel entered ([`GuestMem::enter`]),
/// the `ESP` retail's call gives it.
pub(crate) struct Rt {
    cx: Cx,
    low: u32,
}

impl Rt {
    pub(crate) fn new(cx: &Cx) -> Self {
        Rt { cx: cx.clone(), low: cx.entry().esp }
    }
}

impl GuestMem for Rt {
    fn read_u8(&self, at: u32) -> u8 {
        crate::sim_vehicle::fault("item: read", at, self.cx.read(|m| m.u8(at)))
    }
    fn read_u16(&self, at: u32) -> u16 {
        crate::sim_vehicle::fault("item: read", at, self.cx.read(|m| m.u16(at)))
    }
    fn read_u32(&self, at: u32) -> u32 {
        crate::sim_vehicle::fault("item: read", at, self.cx.read(|m| m.u32(at)))
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        crate::sim_vehicle::fault("item: write", at, self.cx.write(|m| m.write(at, &[v])));
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        crate::sim_vehicle::fault("item: write", at, self.cx.write(|m| m.write(at, &v.to_le_bytes())));
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        crate::sim_vehicle::fault("item: write", at, self.cx.write(|m| m.write(at, &v.to_le_bytes())));
    }
    fn header(&self, h: Datum) -> u32 {
        let data = self.read_u32(self.read_u32(points::OBJECTS.base).wrapping_add(0x44));
        data.wrapping_add((h.raw() & 0xffff).wrapping_mul(12))
    }
    fn definition(&self, tag: u32) -> u32 {
        self.read_u32(self.read_u32(points::TAG_ENTRIES.base).wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    }
    fn info(&mut self, _h: Datum) -> u32 {
        logging::gap!(0, "item: neither the follow nor the spin asks d5b60")
    }
    fn enter(&mut self, lowest: u32) {
        self.low = lowest;
    }
}

impl Callout for Rt {
    async fn call(&mut self, what: &'static str, c: GuestCall) -> Regs {
        let reserve = self.cx.entry().esp.wrapping_sub(self.low);
        call(&self.cx, what, c.reserve(reserve)).await
    }
}

impl FollowHost for Rt {
    fn rest_write(&mut self, frame: u32, body: u32) {
        self.cx.read(|m| crate::sim_hit_readers::sites::rest_write(m, frame, body));
    }
}

/// `10b850 (object: stack 0) -> eax`; `ret 4`.
pub async fn follow_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let esp = cx.entry().esp;
    let mut rt = Rt::new(&cx);
    let eax = follow::follow(&mut rt, esp, object).await;
    Ok(Ret::new(eax, 4))
}

/// `10d5f0 (object: eax)`; `ret`. Nothing reads its `eax`, the body.
pub async fn spin_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let eax = spin::spin(&mut Rt::new(&cx), e.esp, e.eax);
    Ok(Ret::new(eax, 0))
}

/// `10d710 (point: eax, axis: edi, object: stack 0, out: stack 1) -> eax`;
/// `ret 8`. Nothing reads its `eax`.
pub async fn attached_move_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, out) = (cx.arg(0)?, cx.arg(1)?);
    let eax = attached::attached_move(&mut Rt::new(&cx), e.esp, e.eax, e.edi, object, out).await;
    Ok(Ret::new(eax, 8))
}

/// `10c880 (velocity: ecx, record: esi, object: stack 0, next: stack 1) ->
/// eax`; `ret 8`. Nothing reads its `eax`.
pub async fn contact_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, next) = (cx.arg(0)?, cx.arg(1)?);
    let eax = contact::contact(&mut Rt::new(&cx), e.esp, e.ecx, e.esi, object, next).await;
    Ok(Ret::new(eax, 8))
}

/// `10b4d0 (object: stack 0) -> al`; `ret 4`.
pub async fn update_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let (body_addr, mut body) = VehicleCalls::record(&cx, object);
    // Scratch::new rounds to 16 bytes, shifting every pointer into this frame.
    let scratch = Scratch { base: cx.entry().esp.wrapping_sub(FRAME), bytes: FRAME };
    let equipment = cx.clone();
    let kind = body.kind;
    let mut host = ItemCalls(VehicleCalls { cx, scratch, body_addr, synced: body.body.clone(), record: 0 });
    let eax = item::update(&mut host, &mut body, object).await;
    host.0.flush(&body);
    // A deployed equipment item asks its step for the tick's actions
    // (docs/games/h3/equipment.md); the registry is empty for Halo 2.
    crate::sim_equipment::tick(&equipment, object, kind, CALL_ESP).await;
    Ok(Ret::new(eax, 4))
}

/// The points this replaces.
pub const REPLACED: [&points::Point; 1] = [&points::ITEM_UPDATE];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS, follow::GUEST_CALLS, attached::GUEST_CALLS, contact::GUEST_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::ITEM_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(update_entry(cx)) })
        .replaces_guest();
    // Not in `REPLACED`, so `typed_entries::label` does not name these.
    b.raw()
        .implement_async(&points::ITEM_FOLLOW, FOLLOW_LABEL, |cx| -> EntryFuture { Box::pin(follow_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::ITEM_SPIN, SPIN_LABEL, |cx| -> EntryFuture { Box::pin(spin_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::ITEM_ATTACHED_MOVE, ATTACHED_LABEL, |cx| -> EntryFuture { Box::pin(attached_move_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::ITEM_CONTACT, CONTACT_LABEL, |cx| -> EntryFuture { Box::pin(contact_entry(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
