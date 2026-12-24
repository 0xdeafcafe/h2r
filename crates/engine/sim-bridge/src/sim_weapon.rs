//! The weapon update `fdfb0` as a typed entry (docs/engine/sim-objects/object-update.md,
//! "Typed guest callouts"; slice K5 of docs/engine/sim-world/sim-world-design.md).
//!
//! The kernel is `sim_objects::weapon::update`; [`WeaponCalls`] is the live
//! host, on the same body sync as `sim_item::ItemCalls`. The frame the
//! retail function kept below its `ESP` is a [`Scratch`]: the kernel's
//! [`Frame`] (retail's bytes at `S + 0` to `S + 4f`) is copied to
//! `scratch + 0` before each callout that takes a pointer into it and read
//! back after, so a callee's out bytes and words are where retail's were.
//!
//! The x87 sequence of the barrel heat (`fld`, `fadd`, `fmul`, then
//! `_ftol2`) is `f64` arithmetic (the control word `027f` keeps a 53-bit
//! significand, round to nearest) and `sim_objects::weapon_fire::fp::ftol`.
//! The spin's clamp is `f32` against a binary64 bound in the kernel.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use guest_layout::Datum;
use hooks::Builder;
use sim_objects::ObjectRecord;
use sim_objects::weapon::barrels::Barrel;
use sim_objects::weapon::triggers::Trigger;
use sim_objects::weapon::{self, Constants, Definition, FRAME_LEN, Frame, WeaponHost};
use sim_objects::weapon_fire::fp;

use crate::callouts::Scratch;
use crate::sim_vehicle::{NONE, VehicleCalls, fault};

/// The label of the entry.
pub const LABEL: &str = "weapon: typed";

/// Keep the melee scratch below the caller's ESP, after the frame mirror.
/// The chain's six 0x1c-byte locations, three vectors and descriptor fit
/// here. Queued area calls run separately and reuse the same space.
const STEP_CHAIN: u32 = 0x60;
const STEP_VECTORS: u32 = STEP_CHAIN + 0xb0;
const STEP_DESCRIPTOR: u32 = STEP_VECTORS + 0x30;
const FRAME: u32 = STEP_DESCRIPTOR + 0x60;
const _: () = assert!(STEP_CHAIN as usize >= FRAME_LEN);
const _: () = assert!((FRAME - STEP_CHAIN) as usize >= sim_effects::damage::SIZE);

const HEAT_SCALE: u32 = 0x0045_dbb4;
const HEAT_WEIGHT: u32 = 0x0043_fde4;
const HEAT_RANGE: u32 = 0x0045_dc38;
const SPIN_MAX: u32 = 0x0045_dcc0;
const SPIN_MIN: u32 = 0x0045_dbe0;

const FIRST: u32 = 0x0010_1690;
const CHARGE: u32 = 0x000d_1490;
const OWNER: u32 = 0x0010_1fb0;
const READY: u32 = 0x0010_5e80;
const GRAPH: u32 = 0x001d_aea0;
const ANIMATE: u32 = 0x001c_b710;
const PLAYING: u32 = 0x0010_5740;
const STOPPED: u32 = 0x0010_5800;
const DETACHED: u32 = 0x0010_d4e0;
const FLAGGED: u32 = 0x0010_5840;
const VALUE_STARTED: u32 = 0x0010_39a0;
const OVERHEAT_OWNER: u32 = 0x0010_1f20;
const OVERHEAT_NOTIFY: u32 = 0x000c_86e0;
const OVERHEAT_STATE: u32 = 0x0010_5fa0;
const OVERHEAT_TICKS: u32 = 0x0016_85a6;
const EFFECT_NEW: u32 = 0x0010_3a60;
const EFFECT_STOP: u32 = 0x0017_7610;
const EFFECT_END: u32 = 0x0017_7260;
const ENTRY: u32 = 0x000f_dd50;
const START: u32 = 0x0010_2540;
const STOP: u32 = 0x0010_2f70;
const CAN_FIRE: u32 = 0x0010_3a90;
const FIRE: u32 = 0x0010_3ce0;
const OWNER_FIRE: u32 = 0x0010_3b10;
const OWNER_SPARE: u32 = 0x0010_3bd0;
const OWNER_SET: u32 = 0x0010_3c40;
const WEAPON_TRIGGER_BEGIN_SAFE_TRACKING: u32 = 0x0010_3b70;
const OWNER_TEST: u32 = 0x0010_6280;
const OWNER_LINK: u32 = 0x0010_61c0;
const INPUTS: u32 = 0x0010_27b0;
const WEAPON_TRIGGER_FULLY_CHARGED: u32 = 0x0010_2d60;
const WEAPON_TRIGGER_RELEASE_CHARGE: u32 = 0x0010_2e10;
const WEAPON_TRIGGER_OVERCHARGED: u32 = 0x0010_2f10;
const WEAPON_BARREL_CHECK_FOR_RELOAD: u32 = 0x0010_23d0;
const WEAPON_BARREL_CAN_FIRE_THIS_TICK: u32 = 0x0010_2100;
const WEAPON_BARREL_FIRE: u32 = 0x0010_2fb0;
const WEAPON_BARREL_FINISH_RECOVER: u32 = 0x0010_3f60;
const WEAPON_BARREL_IDLE: u32 = 0x0010_3dd0;
const WEAPON_BARREL_RECOVER: u32 = 0x0010_3e60;
const OVERHEAT_EFFECT: u32 = 0x000b_a7f0;
/// The effect spawn from a descriptor, and the chain point it reads
/// (`sim_objects::projectile_detonate`'s `SPAWN` and `CHAIN_POINT`): the
/// melee clang's effect ([`WeaponHost::step_effect_at`]).
const EFFECT_SPAWN: u32 = 0x0017_5fa0;
const CHAIN_POINT: u32 = sim_objects::vehicle_effects::callee::CHAIN_POINT;
const ONE_BITS: u32 = 0x3f80_0000;
/// The damage data init and the area damage a melee blow's area lands through
/// ([`WeaponHost::step_area_damage`]; the calls the projectile's burst makes).
const DAMAGE_INIT: u32 = 0x000d_6660;
const DAMAGE_AREA: u32 = 0x000d_6c80;

/// Every guest function the typed entry calls that stays lifted. `FIRST`, `OWNER`,
/// `VALUE_STARTED`, `OVERHEAT_OWNER`, `EFFECT_NEW`, `CHARGE`, `PLAYING`, `STOPPED`, `FLAGGED`, `CAN_FIRE`,
/// `OWNER_FIRE`, `OWNER_SPARE`, `WEAPON_TRIGGER_BEGIN_SAFE_TRACKING`, `WEAPON_TRIGGER_FULLY_CHARGED`,
/// `WEAPON_TRIGGER_RELEASE_CHARGE`, `WEAPON_TRIGGER_OVERCHARGED`, `WEAPON_BARREL_IDLE`, `OWNER_SET` and
/// `WEAPON_BARREL_CHECK_FOR_RELOAD`, `OVERHEAT_STATE`, `STOP`, `FIRE`, `OWNER_TEST`, `OWNER_LINK`,
/// `WEAPON_BARREL_FINISH_RECOVER`, `WEAPON_BARREL_RECOVER`, `READY`, `DETACHED`, `START`, `ENTRY`, `INPUTS`,
/// `WEAPON_BARREL_CAN_FIRE_THIS_TICK`, `WEAPON_BARREL_FIRE` and `OVERHEAT_EFFECT` are typed entries
/// (`sim_weapon_fire`), and `EFFECT_STOP` and `EFFECT_END` those of `sim_effect_bodies`, reached through their hooks.
pub const GUEST_CALLS: &[u32] = &[
    GRAPH,
    ANIMATE,
    OVERHEAT_NOTIFY,
    OVERHEAT_TICKS,
    EFFECT_SPAWN,
    CHAIN_POINT,
    DAMAGE_INIT,
    DAMAGE_AREA,
];

/// The live host.
///
/// The second field holds the game stores a registered step reads, taken
/// from the process the first time the step asks ([`WeaponHost::step_store`])
/// and given back at the entry's end.
pub(crate) struct WeaponCalls(pub(crate) VehicleCalls, pub(crate) Option<sim_objects::steps::HeldStores>);

impl WeaponCalls {
    fn s(&self, offset: u32) -> u32 {
        self.0.s(offset)
    }

    /// One call with the frame copied to the scratch before it and read
    /// back after, the body flushed before and reloaded after.
    async fn framed(
        &mut self,
        body: &mut ObjectRecord,
        frame: &mut Frame,
        what: &str,
        call: GuestCall,
    ) -> guest_layout::entry::Regs {
        let at = self.s(0);
        fault("write", at, self.0.cx.write(|m| m.write(at, &frame.0)));
        let r = self.0.on(body, what, call).await;
        fault("read", at, self.0.cx.read(|m| m.read(at, &mut frame.0)));
        r
    }

    fn read_f64(&self, at: u32) -> f64 {
        f64::from_bits(u64::from(self.0.u32_at(at)) | u64::from(self.0.u32_at(at + 4)) << 32)
    }
}

impl WeaponHost for WeaponCalls {
    fn step_store(&mut self, kind: u16) -> Option<&mut dyn sim_world::Store> {
        self.1.get_or_insert_with(sim_objects::steps::take_stores).get(kind)
    }

    fn ai_fire_held(&mut self, body: &ObjectRecord, _object: u32) -> bool {
        let holder = body.field(sim_objects::ObjectCore::PARENT).raw();
        holder != u32::MAX
            && self.0.cx.read(|m| crate::sim_seat::ai_fire_held(m, holder, &crate::sim_seat::tag_seat_flags(m)))
    }

    fn step_weapon(&mut self, object: u32) -> Option<std::sync::Arc<sim_tags::generated::Weap>> {
        let (_, record) = VehicleCalls::record(&self.0.cx, object);
        crate::tag_store::record::<sim_tags::generated::Weap>(&self.0.cx, record.field(sim_objects::ObjectCore::DEFINITION))
    }

    fn constants(&self) -> Constants {
        let h = &self.0;
        let time = h.u32_at(points::GAME_TIME.base);
        Constants {
            tick: h.f32_at(time + 4),
            heat_scale: h.f32_at(HEAT_SCALE),
            heat_weight: h.f32_at(HEAT_WEIGHT),
            spin_max: self.read_f64(SPIN_MAX),
            spin_min: self.read_f64(SPIN_MIN),
        }
    }

    fn definition(&self, datum: Datum) -> Definition {
        let h = &self.0;
        let d = h.definition_address(datum.raw());
        let (triggers, barrels) = (h.u32_at(d + 0x2c8) as i32, h.u32_at(d + 0x2d0) as i32);
        let (trigger_at, barrel_at) = (h.u32_at(d + 0x2cc), h.u32_at(d + 0x2d4));
        let triggers_of = (0..triggers.max(0) as u32).map(|i| {
            let t = trigger_at.wrapping_add(0x40 * i);
            Trigger {
                input: h.u16_at(t + 4) as i16,
                idle: h.u16_at(t + 6) as i16,
                first: h.u16_at(t + 8),
                second: h.u16_at(t + 0xa),
                mode: h.u16_at(t + 0x18) as i16,
                arm: h.u16_at(t + 0x1a) as i16,
            }
        });
        let barrels_of = (0..barrels.max(0) as u32).map(|i| {
            let b = barrel_at.wrapping_add(0xec * i);
            Barrel {
                flags: h.u32_at(b),
                heat_scale: h.f32_at(b + 0x14),
                overheat: h.f32_at(b + 0x18),
                value_up_blend: h.f32_at(b + 0x50),
                value_down_blend: h.f32_at(b + 0x54),
                spin_up: h.f32_at(b + 0xc4),
                spin_down: h.f32_at(b + 0xc8),
                timer_b: h.f32_at(b + 0xcc),
                timer_a: h.f32_at(b + 0xd0),
                heat_up: h.f32_at(b + 0xd4),
                heat_down: h.f32_at(b + 0xd8),
                value_up: h.f32_at(b + 0xdc),
                value_down: h.f32_at(b + 0xe0),
            }
        });
        Definition {
            address: d,
            flags_12c: h.u32_at(d + 0x12c),
            heat_floor: h.f32_at(d + 0x150),
            heat_limit: h.f32_at(d + 0x154),
            cool: h.f32_at(d + 0x160),
            cool_overheated: h.f32_at(d + 0x168),
            effect: h.u32_at(d + 0x170),
            value_up_start: h.u32_at(d + 0x248),
            value_down_start: h.u32_at(d + 0x250),
            cool_scale: h.f32_at(d + 0x254),
            kind: h.u16_at(d + 0x292),
            entries: h.u32_at(d + 0x2c0) as i32,
            value_rise: h.f32_at(d + 0x2d8),
            value_fall: h.f32_at(d + 0x2dc),
            trigger_count: triggers,
            triggers: triggers_of.collect(),
            link_38: h.u32_at(d + 0x38),
            barrel_count: barrels,
            barrels: barrels_of.collect(),
        }
    }

    fn read16(&self, address: u32) -> u16 {
        self.0.u16_at(address)
    }

    fn holder_of(&self, handle: u32) -> u32 {
        let body = self.0.u32_at(self.0.header(handle) + 8);
        self.0.u32_at(body.wrapping_add(0x13c))
    }

    async fn first(&mut self, body: &mut ObjectRecord, object: u32) -> u8 {
        self.0.on(body, "weapon first 101690", GuestCall::new(FIRST).args([object])).await.eax as u8
    }

    async fn charge(&mut self, body: &mut ObjectRecord, handle: u32, object: u32) -> f32 {
        let call = GuestCall::new(CHARGE).eax(handle).esi(object);
        f32::from_bits(self.0.on(body, "weapon charge d1490", call).await.xmm0 as u32)
    }

    async fn owner(&mut self, body: &mut ObjectRecord, object: u32) -> u32 {
        self.0.on(body, "weapon owner 101fb0", GuestCall::new(OWNER).eax(object)).await.eax
    }

    async fn lookup(&mut self, body: &mut ObjectRecord, handle: u32) -> u32 {
        let call = GuestCall::new(points::OBJECT_GET_TYPED.base).eax(handle).args([NONE]);
        self.0.on(body, "weapon lookup badc0", call).await.eax
    }

    async fn ready(&mut self, body: &mut ObjectRecord, object: u32) -> u8 {
        self.0.on(body, "weapon ready 105e80", GuestCall::new(READY).args([object])).await.eax as u8
    }

    async fn graph(&mut self, body: &mut ObjectRecord, datum: u32, arg: u32) -> u32 {
        let call = GuestCall::new(GRAPH).edx(self.0.definition_address(datum)).args([arg]);
        self.0.on(body, "weapon graph 1daea0", call).await.eax
    }

    async fn animate(&mut self, body: &mut ObjectRecord, object: u32, block: u32) {
        let esi = self.0.body_addr.wrapping_add(block);
        let call = GuestCall::new(ANIMATE).esi(esi).args([0x000b_f600, object, 0, 0, 0]);
        self.0.on(body, "weapon animate 1cb710", call).await;
    }

    async fn playing(&mut self, body: &mut ObjectRecord, object: u32) {
        self.0.on(body, "weapon playing 105740", GuestCall::new(PLAYING).eax(object)).await;
    }

    async fn stopped(&mut self, body: &mut ObjectRecord, object: u32) {
        self.0.on(body, "weapon stopped 105800", GuestCall::new(STOPPED).ecx(object)).await;
    }

    async fn detached(&mut self, body: &mut ObjectRecord, object: u32) {
        self.0.on(body, "weapon detached 10d4e0", GuestCall::new(DETACHED).edx(object)).await;
    }

    async fn flagged(&mut self, body: &mut ObjectRecord, object: u32) {
        self.0.on(body, "weapon flagged 105840", GuestCall::new(FLAGGED).ecx(object)).await;
    }

    async fn value_started(&mut self, body: &mut ObjectRecord, start: u32, object: u32) {
        let call = GuestCall::new(VALUE_STARTED).eax(start).ecx(object).args([NONE, 0, 0]);
        self.0.on(body, "weapon value started 1039a0", call).await;
    }

    async fn overheat_owner(&mut self, body: &mut ObjectRecord, object: u32) -> u32 {
        self.0.on(body, "weapon overheat owner 101f20", GuestCall::new(OVERHEAT_OWNER).eax(object)).await.eax
    }

    async fn overheat_notify(&mut self, body: &mut ObjectRecord, handle: u32) {
        let call = GuestCall::new(OVERHEAT_NOTIFY).eax(handle).args([0]);
        self.0.on(body, "weapon overheat notify c86e0", call).await;
    }

    async fn overheat_state(&mut self, body: &mut ObjectRecord, object: u32, state: u32) {
        let call = GuestCall::new(OVERHEAT_STATE).ebx(object).args([state]);
        self.0.on(body, "weapon overheat state 105fa0", call).await;
    }

    async fn overheat_ticks(&mut self, body: &mut ObjectRecord, object: u32) -> u32 {
        let call = GuestCall::new(OVERHEAT_TICKS).ecx(object).args([0x0800_0071, 1]);
        self.0.on(body, "weapon overheat ticks 1685a6", call).await.eax
    }

    async fn effect_new(&mut self, body: &mut ObjectRecord, object: u32, effect: u32) -> u32 {
        self.0.on(body, "weapon effect new 103a60", GuestCall::new(EFFECT_NEW).eax(object).esi(effect)).await.eax
    }

    async fn step_effect_at(&mut self, body: &mut ObjectRecord, effect: u32, position: [f32; 3], forward: [f32; 3]) {
        // The projectile's effect descriptor (`sim_objects::projectile_detonate::material_effects`'
        // chain-point loop): the chain point `1763a0` made from the position
        // and the forward, then the `0x60`-byte descriptor `175fa0` spawns
        // from: flags 0 (the effect is not the surface's), the effect at
        // `+4`, no object, marker or node, the chain point at `+1c`, the
        // two colours, full intensity and lift. Scratch above the frame
        // and the callees' own.
        let (chain, vectors, descriptor) = (self.s(STEP_CHAIN), self.s(STEP_VECTORS), self.s(STEP_DESCRIPTOR));
        // The midpoint has no world surface. Face the contact back toward
        // the striker along the line between the two units.
        let (words, call) = crate::sim_vehicle::effect_chain(chain, vectors, position, forward, forward.map(|v| -v));
        self.0.put(vectors, words.as_flattened());
        self.0.on(body, "weapon clang chain point 1763a0", call).await;
        let mut d = [0u32; 0x18];
        d[1] = effect;
        d[2] = NONE;
        d[3] = NONE;
        d[4] = NONE;
        // `+14` and `+18` are halfwords, both `0xffff`.
        d[5] = 0x0000_ffff;
        d[6] = 0x0000_ffff;
        d[7] = chain;
        d[8] = 6;
        d[0x10] = ONE_BITS;
        d[0x11] = ONE_BITS;
        d[0x15] = 0xff80_8080;
        d[0x16] = 0xff80_8080;
        self.0.put(descriptor, &d);
        self.0.on(body, "weapon clang effect 175fa0", GuestCall::new(EFFECT_SPAWN).args([descriptor])).await;
    }

    async fn step_area_damage(&mut self, body: &mut ObjectRecord, area: sim_objects::melee_hook::PendingArea) {
        // The projectile burst's order (`projectile_detonate`, the area
        // damage of the attachment's effect): `d6660(edx: record; effect)`
        // clears and fills the record, the owner, positions and directions
        // go over it (the layout of `sim_effects::damage::record`), then
        // `d6c80(record, except)`.
        let record = self.s(STEP_CHAIN);
        let call = GuestCall::new(DAMAGE_INIT).edx(record).args([area.damage]);
        self.0.on(body, "weapon area damage init d6660", call).await;
        let bits = |v: [f32; 3]| v.map(f32::to_bits);
        self.0.put(record + 0x08, &[area.owner[0], area.owner[1], area.owner[2] & 0xffff]);
        self.0.put(record + 0x24, &bits(area.position));
        self.0.put(record + 0x30, &bits(area.position));
        self.0.put(record + 0x3c, &bits(area.direction));
        self.0.put(record + 0x6c, &bits(area.direction));
        let call = GuestCall::new(DAMAGE_AREA).args([record, area.except]);
        self.0.on(body, "weapon area damage d6c80", call).await;
    }

    async fn effect_stop(&mut self, body: &mut ObjectRecord, effect: u32) {
        self.0.on(body, "weapon effect stop 177610", GuestCall::new(EFFECT_STOP).eax(effect)).await;
    }

    async fn effect_end(&mut self, body: &mut ObjectRecord, effect: u32) {
        self.0.on(body, "weapon effect end 177260", GuestCall::new(EFFECT_END).edi(effect).args([1])).await;
    }

    async fn entry(&mut self, body: &mut ObjectRecord, object: u32, index: u32) -> u8 {
        let call = GuestCall::new(ENTRY).args([object, index]);
        self.0.on(body, "weapon entry fdd50", call).await.eax as u8
    }

    async fn start(&mut self, body: &mut ObjectRecord, object: u32, barrel: u32) -> bool {
        let call = GuestCall::new(START).args([object, barrel, 0]);
        self.0.on(body, "weapon start 102540", call).await.eax as u8 != 0
    }

    async fn stop(&mut self, body: &mut ObjectRecord, object: u32, barrel: u16) {
        let call = GuestCall::new(STOP).eax(object).ecx(u32::from(barrel));
        self.0.on(body, "weapon stop 102f70", call).await;
    }

    async fn can_fire(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) -> bool {
        let call = GuestCall::new(CAN_FIRE).eax(object).args([trigger]);
        self.0.on(body, "weapon can fire 103a90", call).await.eax as u8 != 0
    }

    async fn fire(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) {
        self.0.on(body, "weapon fire 103ce0", GuestCall::new(FIRE).ecx(object).args([trigger])).await;
    }

    async fn owner_fire(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) {
        self.0.on(body, "weapon owner fire 103b10", GuestCall::new(OWNER_FIRE).eax(object).args([trigger])).await;
    }

    async fn owner_spare(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) {
        self.0.on(body, "weapon owner spare 103bd0", GuestCall::new(OWNER_SPARE).eax(object).args([trigger])).await;
    }

    async fn owner_set(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) {
        self.0.on(body, "weapon owner set 103c40", GuestCall::new(OWNER_SET).eax(object).args([trigger])).await;
    }

    async fn weapon_trigger_begin_safe_tracking(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) {
        self.0.on(body, "weapon 103b70", GuestCall::new(WEAPON_TRIGGER_BEGIN_SAFE_TRACKING).eax(object).args([trigger])).await;
    }

    async fn owner_test(
        &mut self,
        body: &mut ObjectRecord,
        frame: &mut Frame,
        object: u32,
        word: usize,
        byte: usize,
    ) -> bool {
        let call = GuestCall::new(OWNER_TEST).eax(object).args([self.s(word as u32), self.s(byte as u32)]);
        self.framed(body, frame, "weapon owner test 106280", call).await.eax as u8 != 0
    }

    async fn owner_link(&mut self, body: &mut ObjectRecord, frame: &mut Frame, handle: u32) -> bool {
        let call = GuestCall::new(OWNER_LINK).eax(handle).args([self.s(0x40), self.s(0x1b)]);
        self.framed(body, frame, "weapon owner link 1061c0", call).await.eax as u8 != 0
    }

    async fn inputs(&mut self, body: &mut ObjectRecord, frame: &mut Frame, object: u32, trigger: u32) {
        let call = GuestCall::new(INPUTS).eax(trigger).ecx(object).args([self.s(0x18), self.s(0x19), self.s(0x1a)]);
        self.framed(body, frame, "weapon inputs 1027b0", call).await;
    }

    async fn weapon_trigger_fully_charged(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) {
        self.0.on(body, "weapon 102d60", GuestCall::new(WEAPON_TRIGGER_FULLY_CHARGED).eax(object).ecx(trigger)).await;
    }

    async fn weapon_trigger_release_charge(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) {
        self.0.on(body, "weapon 102e10", GuestCall::new(WEAPON_TRIGGER_RELEASE_CHARGE).eax(object).edx(trigger)).await;
    }

    async fn weapon_trigger_overcharged(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) {
        self.0.on(body, "weapon 102f10", GuestCall::new(WEAPON_TRIGGER_OVERCHARGED).eax(object).edx(trigger)).await;
    }

    async fn weapon_barrel_check_for_reload(&mut self, body: &mut ObjectRecord, object: u32, barrel: u32) -> u8 {
        self.0.on(body, "weapon 1023d0", GuestCall::new(WEAPON_BARREL_CHECK_FOR_RELOAD).eax(barrel).args([object])).await.eax as u8
    }

    async fn weapon_barrel_can_fire_this_tick(&mut self, body: &mut ObjectRecord, frame: &mut Frame, object: u32, barrel: u32) -> bool {
        let call = GuestCall::new(WEAPON_BARREL_CAN_FIRE_THIS_TICK).eax(barrel).args([object, self.s(0x14), self.s(0x17)]);
        self.framed(body, frame, "weapon 102100", call).await.eax as u8 != 0
    }

    async fn weapon_barrel_fire(&mut self, body: &mut ObjectRecord, object: u32, barrel: u32) {
        self.0.on(body, "weapon 102fb0", GuestCall::new(WEAPON_BARREL_FIRE).args([object, barrel])).await;
    }

    async fn weapon_barrel_finish_recover(&mut self, body: &mut ObjectRecord, object: u32, barrel: u32) {
        self.0.on(body, "weapon 103f60", GuestCall::new(WEAPON_BARREL_FINISH_RECOVER).args([object, barrel])).await;
    }

    async fn weapon_barrel_idle(&mut self, body: &mut ObjectRecord, object: u32, barrel: u32) {
        self.0.on(body, "weapon 103dd0", GuestCall::new(WEAPON_BARREL_IDLE).eax(object).args([barrel])).await;
    }

    async fn weapon_barrel_recover(&mut self, body: &mut ObjectRecord, object: u32, barrel: u32) {
        self.0.on(body, "weapon 103e60", GuestCall::new(WEAPON_BARREL_RECOVER).eax(object).args([barrel])).await;
    }

    async fn overheat_effect(&mut self, body: &mut ObjectRecord, owner: u32, args: [u32; 3]) {
        let call = GuestCall::new(OVERHEAT_EFFECT).args([owner, args[0], args[1], args[2]]);
        self.0.on(body, "weapon overheat effect ba7f0", call).await;
    }

    async fn heat_byte(&mut self, _: &mut ObjectRecord, weighted: f32, scaled: f32) -> u8 {
        // `fld`, `fadd`, `fmul` at the 53-bit control word are `f64` operations; `_ftol2` is `fp::ftol`.
        let range = f64::from(f32::from_bits(self.0.u32_at(HEAT_RANGE)));
        let value = (f64::from(weighted) + f64::from(scaled)) * range;
        assert!(value.is_finite(), "weapon: the heat's x87 sequence raised");
        fp::ftol(value) as u8
    }
}

/// `fdfb0 (object: stack 0) -> al`; `ret 4`.
pub async fn update_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let (body_addr, mut body) = VehicleCalls::record(&cx, object);
    let scratch = Scratch::new(&cx, FRAME);
    let mut host = WeaponCalls(VehicleCalls { cx, scratch, body_addr, synced: body.body.clone(), record: 0 }, None);
    let eax = weapon::update(&mut host, &mut body, object).await;
    host.0.flush(&body);
    if let Some(stores) = host.1.take() {
        sim_objects::steps::put_stores(stores);
    }
    Ok(Ret::new(eax, 4))
}

/// The points this replaces.
pub const REPLACED: [&points::Point; 1] = [&points::WEAPON_UPDATE];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::WEAPON_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(update_entry(cx)) })
        .replaces_guest();
}
