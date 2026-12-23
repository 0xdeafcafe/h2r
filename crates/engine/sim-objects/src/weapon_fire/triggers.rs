//! The trigger and barrel callees `102d60`, `102e10`, `102f10`, `103dd0`,
//! `104030`, `103c40` and `1023d0` of the weapon update as typed kernels
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at their
//! addresses with `h2 disasm`. A trigger's definition record is a
//! [`WeapTriggers`] element, its state a [`TriggerState`] in the body; a
//! barrel's state is a [`BarrelState`], its definition record a
//! [`WeapBarrels`] element. [`global::RATE_RECORD`] points at the record
//! whose word `+2` is the tick rate the delays are scaled by.
//!
//! | Function | In | Does |
//! |---|---|---|
//! | `102d60` arm | `eax` weapon, `ecx` trigger | the trigger's state takes state 2 and the charged time's delay (times the rate, `fistp`); the state setter `1058b0(weapon, trigger + 7, 1)`; `105fa0` (`ebx` weapon; `0xd`) |
//! | `102e10` release | `eax` weapon, `edx` trigger | with a positive spew time the trigger takes state 4 and that delay; else the secondary barrel's state gets flag bit 0 and the trigger clears (state 0, delay 0, flags bits 3 and 4) |
//! | `102f10` dispatch | `eax` weapon, `edx` trigger | by the record's overcharged action: 1 destroys the weapon (`104030`, `esi` weapon); 2 releases (`102e10`) |
//! | `103dd0` barrel clear | `eax` weapon; stack: barrel; `ret 4` | the barrel state's latch, state and rounds fired clear; its flag bit 0 clears unless the record's bit 11 |
//! | `104030` destroy | `esi` weapon | outside game mode 4: starts the definition's detonation effect (`1039a0`), then deletes the weapon (`b8540`) |
//!
//! No caller reads `eax` of these, so the kernels answer the last callee's
//! or zero and the differentials mask it.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::{Weap, WeapBarrels, WeapMagazines, WeapTriggers};

use super::NONE;
use super::slot::fistp;
use super::states::callee::{SET_STATE, START_EFFECT};
use crate::callout::Callout;
use crate::damage::guest::{GAME_MODE_RECORD, GuestMem, IMAGE_ZERO};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::weapon::part::{BarrelState, MagazineState, TriggerState, WeaponPart, barrel_state, magazine_state, trigger_state};

/// The guest functions the kernels call.
pub mod callee {
    /// `(ebx: object; stack: state)`, the overheat state (`OVERHEAT_STATE`).
    pub const OVERHEAT_STATE: u32 = 0x0010_5fa0;
    /// `(esi: object)`, the weapon's destruction (`104030`).
    pub const DESTROY: u32 = 0x0010_4030;
    /// `(stack: object); ret 4`, the object's deletion.
    pub const DELETE: u32 = 0x000b_8540;
    pub use super::super::states::callee::TRIGGER_NOTICE;
    /// `(eax: index; stack: object, skip) -> eax; ret 8`, the magazine total (typed, `WEAPON_AMMO_TOTAL`).
    pub const AMMO_TOTAL: u32 = 0x0010_08f0;
    /// `(eax: object; stack: barrel); ret 4`, the barrel's recovery.
    pub const BARREL_RECOVER: u32 = 0x0010_3e60;
}

/// The guest globals the kernels read.
pub mod global {
    /// The record `[510c54]` points at, its word `+2` the tick rate.
    pub const RATE_RECORD: u32 = 0x0051_0c54;
    /// `[45dbbc]`, the scale of the charge delay.
    pub const CHARGE_SCALE: u32 = 0x0045_dbbc;
}

use callee::*;
use global::*;

/// The weapon definition's detonation effect: the reference after
/// [`Weap::OVERHEATED_DAMAGE_EFFECT`], which no generated field names.
const DETONATION_EFFECT: u32 = 0x180;
/// The game mode in which a destroyed weapon stays.
const MODE_KEEP: u8 = 4;

/// A trigger's overcharged actions [`dispatch`] runs.
const OVERCHARGE_EXPLODE: i32 = 1;
const OVERCHARGE_DISCHARGE: i32 = 2;

/// The trigger states the kernels set.
const TRIGGER_CHARGED: u8 = 2;
const TRIGGER_SPEWING: u8 = 4;
const TRIGGER_CHARGING: u8 = 5;

/// [`WeapBarrels::FLAGS`] bit 11: a cleared barrel keeps its start bit.
const KEEPS_START: u32 = 1 << 11;
/// [`WeapBarrels::FLAGS`] bit 2: the barrel fires with fewer rounds loaded
/// than a shot takes.
const FIRES_SHORT: u32 = 1 << 2;
/// [`WeaponPart::SHOT_FLAGS`] bit 5: a starting magazine is not told to the
/// holder.
const NO_MAGAZINE_NOTICE: u8 = 1 << 5;

fn sext16(v: u32) -> i32 {
    i32::from(v as u16 as i16)
}

/// The rate word, sign-extended and as an `f32` (`cvtsi2ss`).
fn rate<H: GuestMem + ?Sized>(h: &H) -> f32 {
    f32::from(h.read_u16(h.read_u32(RATE_RECORD).wrapping_add(2)) as i16)
}

/// The definition's trigger record of `trigger`.
fn record<H: GuestMem + ?Sized>(h: &H, weapon: u32, trigger: i32) -> u32 {
    let def = h.definition(h.read_u32(h.body(Datum(weapon))));
    h.field(def, Weap::TRIGGERS).wrapping_add((trigger as u32) << 6)
}

/// The body's trigger state of `trigger`.
fn state_of<H: GuestMem + ?Sized>(h: &H, weapon: u32, trigger: i32) -> u32 {
    trigger_state(h.body(Datum(weapon)), trigger as u32)
}

/// `102d60`: arm the trigger; `eax` is the overheat call's.
pub async fn arm<H: Callout>(h: &mut H, weapon: u32, trigger: u32) -> u32 {
    let trigger = sext16(trigger);
    let delay = fistp(rate(h) * h.field(record(h, weapon, trigger), WeapTriggers::CHARGED_TIME));
    let state = state_of(h, weapon, trigger);
    h.set_field(state, TriggerState::DELAY, delay as u16);
    h.set_field(state, TriggerState::STATE, TRIGGER_CHARGED);
    h.call("trigger arm state 1058b0", GuestCall::new(SET_STATE).args([weapon, (trigger + 7) as u32, 1])).await;
    h.call("trigger arm overheat 105fa0", GuestCall::new(OVERHEAT_STATE).ebx(weapon).args([0xd])).await.eax
}

/// `102e10`: release the trigger.
pub fn release<H: GuestMem + ?Sized>(h: &mut H, weapon: u32, trigger: u32) {
    let trigger = sext16(trigger);
    let rec = record(h, weapon, trigger);
    let spew = h.field(rec, WeapTriggers::SPEW_TIME);
    if spew > h.f32_at(IMAGE_ZERO) {
        let n = fistp(rate(h) * spew);
        let state = state_of(h, weapon, trigger);
        h.set_field(state, TriggerState::DELAY, n as u16);
        h.set_field(state, TriggerState::STATE, TRIGGER_SPEWING);
        return;
    }
    let barrel = h.field(rec, WeapTriggers::SECONDARY_BARREL_INDEX) as u16;
    let b = h.body(Datum(weapon));
    if barrel != 0xffff {
        let barrel = barrel_state(b, sext16(u32::from(barrel)) as u32);
        let flags = h.field(barrel, BarrelState::FLAGS);
        h.set_field(barrel, BarrelState::FLAGS, flags | 1);
    }
    let state = state_of(h, weapon, trigger);
    h.set_field(state, TriggerState::STATE, 0);
    h.set_field(state, TriggerState::DELAY, 0);
    let flags = h.field(state, TriggerState::FLAGS);
    h.set_field(state, TriggerState::FLAGS, flags & !0x18);
}

/// `102f10`: by the record's overcharged action.
pub async fn dispatch<H: Callout>(h: &mut H, weapon: u32, trigger: u32) {
    let rec = record(h, weapon, sext16(trigger));
    let action = i32::from(h.field(rec, WeapTriggers::OVERCHARGED_ACTION) as i16);
    if action == OVERCHARGE_EXPLODE {
        h.call("trigger dispatch destroy 104030", GuestCall::new(DESTROY).esi(weapon)).await;
    } else if action == OVERCHARGE_DISCHARGE {
        release(h, weapon, trigger);
    }
}

/// `103dd0`: clear the barrel's state.
pub fn barrel_clear<H: GuestMem + ?Sized>(h: &mut H, weapon: u32, barrel: u32) {
    let barrel = sext16(barrel) as u32;
    let b = h.body(Datum(weapon));
    let def = h.definition(h.read_u32(b));
    let rec = h.field(def, Weap::BARRELS).wrapping_add(barrel.wrapping_mul(WeapBarrels::SIZE));
    let state = barrel_state(b, barrel);
    h.set_field(state, BarrelState::LATCH, 0);
    h.set_field(state, BarrelState::ROUNDS_FIRED, 0);
    h.set_field(state, BarrelState::STATE, 0);
    if h.field(rec, WeapBarrels::FLAGS) & KEEPS_START == 0 {
        let state = barrel_state(h.body(Datum(weapon)), barrel);
        let flags = h.field(state, BarrelState::FLAGS);
        h.set_field(state, BarrelState::FLAGS, flags & 0xfe);
    }
}

/// `104030`: destroy the weapon; `eax` is the deletion's, or the mode record.
pub async fn destroy<H: Callout>(h: &mut H, weapon: u32) -> u32 {
    if h.mode() == MODE_KEEP {
        return h.read_u32(GAME_MODE_RECORD);
    }
    let def = h.definition(h.read_u32(h.body(Datum(weapon))));
    let effect = h.read_u32(def.wrapping_add(DETONATION_EFFECT));
    h.call("weapon destroy effect 1039a0", GuestCall::new(START_EFFECT).eax(effect).ecx(weapon).args([NONE, 0, 0])).await;
    h.call("weapon destroy delete b8540", GuestCall::new(DELETE).args([weapon])).await.eax
}

/// `103c40`: the trigger's state takes state 5 and the charge delay (the
/// rate times [`global::CHARGE_SCALE`], `fistp`); a weapon with a holder
/// tells it (`c86e0`, a tail call with 1). `eax` is the notice's, else the
/// holder handle (none).
pub async fn charge<H: Callout>(h: &mut H, weapon: u32, trigger: u32) -> u32 {
    let part = kind_part(h.body(Datum(weapon)));
    let holder = if h.read_u8(WeaponPart::FLAGS.at(part)) & 1 != 0 { h.field(part, WeaponPart::HOLDER) } else { NONE };
    let n = fistp(rate(h) * h.f32_at(CHARGE_SCALE));
    let state = state_of(h, weapon, sext16(trigger));
    h.set_field(state, TriggerState::STATE, TRIGGER_CHARGING);
    h.set_field(state, TriggerState::DELAY, n as u16);
    if holder == NONE {
        return holder;
    }
    h.call("weapon charge notice c86e0", GuestCall::new(TRIGGER_NOTICE).eax(holder).args([1])).await.eax
}

/// `1023d0 (eax: barrel; stack: object) -> al`: whether the barrel's
/// magazine starts; when it does not, the triggers clear and the barrels
/// that were firing recover (`103e60`). A starting magazine of a weapon
/// with a parent is told to its holder (`fdc70`, the kernel
/// `magazine::notice`).
pub async fn magazine_start<H: Callout>(h: &mut H, barrel: u32, object: u32) -> bool {
    let body = h.body(Datum(object));
    let def = h.definition(h.read_u32(body));
    let rec = h.field(def, Weap::BARRELS).wrapping_add(barrel.wrapping_mul(WeapBarrels::SIZE));
    let magazine = h.field(rec, WeapBarrels::MAGAZINE_INDEX) as u16;
    if magazine == 0xffff {
        return false;
    }
    let index = sext16(u32::from(magazine)) as u32;
    let slot = magazine_state(body, index);
    let table = h.field(def, Weap::MAGAZINES).wrapping_add(index.wrapping_mul(WeapMagazines::SIZE));
    let rounds = h.field(slot, MagazineState::ROUNDS_LOADED) as i16;
    let enough = rounds >= h.field(rec, WeapBarrels::ROUNDS_PER_SHOT) || h.field(rec, WeapBarrels::FLAGS) & FIRES_SHORT != 0;
    if enough && rounds >= h.field(rec, WeapBarrels::MINIMUM_ROUNDS_LOADED) && rounds != 0 {
        return false;
    }
    let total = h.call("magazine start total 1008f0", GuestCall::new(AMMO_TOTAL).eax(index).args([object, 0])).await.eax as i32;
    if total > 0 {
        let now = h.field(slot, MagazineState::ROUNDS_LOADED) as i16;
        if now < h.field(table, WeapMagazines::ROUNDS_LOADED_MAXIMUM) {
            if h.field(kind_part(body), WeaponPart::SHOT_FLAGS) & NO_MAGAZINE_NOTICE == 0
                && !h.field(body, ObjectCore::PARENT).is_none()
            {
                super::magazine::notice(h, object, u32::from(magazine)).await;
            }
            return true;
        }
    }
    let triggers = h.field(def, Weap::TRIGGERS_COUNT);
    for i in 0..triggers {
        let state = trigger_state(h.body(Datum(object)), sext16(i as u32) as u32);
        h.set_field(state, TriggerState::STATE, 0);
        h.set_field(state, TriggerState::DELAY, 0);
    }
    let barrels = h.field(def, Weap::BARRELS_COUNT);
    for i in 0..barrels {
        if h.field(barrel_state(body, i as u32), BarrelState::STATE) == 1 {
            h.call("magazine start recover 103e60", GuestCall::new(BARREL_RECOVER).eax(object).args([i as u32])).await;
        }
    }
    false
}
