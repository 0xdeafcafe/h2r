//! The item update `10b4d0` as a typed entry (docs/engine/sim-objects/object-update.md,
//! "Typed guest callouts"; slice K5 of docs/engine/sim-world/sim-world-design.md),
//! replacing the register-level body of `engine::sim_objects::item`.
//!
//! The kernel is `sim_objects::item::update`; [`ItemCalls`] is the live
//! host, on the same body sync as `sim_vehicle::VehicleCalls` (the objects
//! walk is a guest row, so the guest's array is the truth: the body is read
//! into an `ObjectRecord`, the bytes the kernel changed are written before
//! each callout, and the whole body is read again after it).
//!
//! The frame the retail function made below its `ESP` (`c0` bytes) is a
//! [`Scratch`] at retail's offsets: the vector `bc190` makes at `+14`, the
//! origin `sim_objects::world_position` (`b9dd0`) makes at `+28`, the effect record (`d6660`'s bytes, written in Rust) at `+34`
//! (its word `+7c` none at `+b0`), the location `ba300` makes at `+50`
//! and the record's floats at `+3c`, `+58` and `+88` (`+b8`: a byte, 4).
//! The callees' registers are the table in `sim_objects::item`'s docs.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use guest_layout::Datum;
use hooks::Builder;
use sim_effects::damage;
use sim_objects::ObjectRecord;
use sim_objects::item::{self, Constants, Definition, ItemHost};
use sim_objects::world_position;

use crate::callouts::Scratch;
use crate::sim_vehicle::{K_ONE, NONE, VehicleCalls};

/// The label of the entry.
pub const LABEL: &str = "item: typed";

/// `10b4d0`'s frame, and where its slots sit in it.
const FRAME: u32 = 0xc0;
const VECTOR: u32 = 0x14;
const ORIGIN: u32 = 0x28;
const RECORD: u32 = 0x34;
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
const ATTACHED_MOVE: u32 = 0x0010_d710;
const FALL: u32 = 0x0010_cf80;
const DAMPED: u32 = 0x0010_d5f0;
const BEFORE_DELETE: u32 = 0x000b_c190;
const LOCATION_CALL: u32 = 0x000b_a300;
const EFFECT_NEW: u32 = 0x000d_6c80;
const DELETE_EFFECT: u32 = 0x0017_6780;
const DEFINITION_CALL: u32 = 0x0016_eb20;
const FOLLOW: u32 = 0x0010_b850;

/// Every guest function the typed entry calls.
pub const GUEST_CALLS: &[u32] = &[
    GROUND_TEST,
    points::OBJECT_GET_TYPED.base,
    NODE_MATRICES,
    TRANSFORM,
    ATTACHED_MOVE,
    FALL,
    DAMPED,
    points::OBJECT_WAKE_FOR_POST.base,
    BEFORE_DELETE,
    LOCATION_CALL,
    EFFECT_NEW,
    DELETE_EFFECT,
    points::OBJECT_DELETE.base,
    DEFINITION_CALL,
    FOLLOW,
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
        let d = h.definition_address(datum.raw());
        Definition {
            address: d,
            flags_bc: h.u32_at(d + 0xbc),
            weight: h.u32_at(d + 0x104) as i32,
            effect: h.u32_at(d + 0x110),
            deleted: h.u32_at(d + 0x128),
        }
    }

    fn network_mode(&self) -> u8 {
        let g = self.0.u32_at(points::GAME_GLOBALS.base);
        self.0.u8_at(g + 0xc)
    }

    async fn ground_test(&mut self, body: &mut ObjectRecord, a: u8, b: i16) -> bool {
        let call = GuestCall::new(GROUND_TEST).eax(u32::from(a)).ecx(i32::from(b) as u32);
        self.0.on(body, "item ground test 184000", call).await.eax as u8 != 0
    }

    async fn lookup(&mut self, body: &mut ObjectRecord, holder: u32) -> u32 {
        let call = GuestCall::new(points::OBJECT_GET_TYPED.base).eax(holder).args([NONE]);
        self.0.on(body, "item holder badc0", call).await.eax
    }

    async fn node_matrices(&mut self, body: &mut ObjectRecord, holder: u32, node: u8) -> u32 {
        let call = GuestCall::new(NODE_MATRICES).eax(holder).args([u32::from(node)]);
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
        let call = GuestCall::new(ATTACHED_MOVE).eax(edx).edi(self.0.body_addr.wrapping_add(0x158)).args([object, 0]);
        self.0.on(body, "item attached move 10d710", call).await;
    }

    async fn fall(&mut self, body: &mut ObjectRecord, object: u32, vector: [f32; 3]) {
        self.0.put(self.s(VECTOR), &vector.map(f32::to_bits));
        let call = GuestCall::new(FALL).eax(self.s(VECTOR)).args([object, 0]);
        self.0.on(body, "item fall 10cf80", call).await;
    }

    async fn damped(&mut self, body: &mut ObjectRecord, object: u32) {
        self.0.on(body, "item damped 10d5f0", GuestCall::new(DAMPED).eax(object)).await;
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
        self.0.on(body, "item definition call 16eb20", GuestCall::new(DEFINITION_CALL).args([address])).await;
    }

    async fn follow(&mut self, body: &mut ObjectRecord, object: u32) -> u32 {
        self.0.on(body, "item follow 10b850", GuestCall::new(FOLLOW).args([object])).await.eax
    }
}

/// `10b4d0 (object: stack 0) -> al`; `ret 4`.
pub async fn update_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let (body_addr, mut body) = VehicleCalls::record(&cx, object);
    let scratch = Scratch::new(&cx, FRAME);
    let equipment = cx.clone();
    let kind = body.kind;
    let mut host = ItemCalls(VehicleCalls { cx, scratch, body_addr, synced: body.body.clone(), record: 0 });
    let eax = item::update(&mut host, &mut body, object).await;
    host.0.flush(&body);
    // A deployed equipment item asks its step for the tick's actions
    // (docs/games/h3/equipment.md); the registry is empty for Halo 2.
    crate::sim_equipment::tick(&equipment, object, kind, FRAME).await;
    Ok(Ret::new(eax, 4))
}

/// The points whose register-level bodies this replaces.
pub const REPLACED: [&points::Point; 1] = [&points::ITEM_UPDATE];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::ITEM_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(update_entry(cx)) })
        .replaces_guest();
}
