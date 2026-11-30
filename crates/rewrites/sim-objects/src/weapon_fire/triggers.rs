//! The trigger and barrel callees `102d60`, `102e10`, `102f10`, `103dd0` and
//! `104030` of the weapon update as typed kernels
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at their
//! addresses with `h2 disasm`. A trigger's definition record is `0x40` bytes
//! at `[def + 2cc]`, its body record `0xc` bytes at `+20c`; a barrel's block
//! is `0x34` bytes at `+1a4`, its definition record `0xec` bytes at `[def +
//! 2d4]`. `[510c54]` points at the record whose word `+2` is the tick rate
//! the delays are scaled by.
//!
//! | Function | In | Does |
//! |---|---|---|
//! | `102d60` arm | `eax` weapon, `ecx` trigger | the trigger's body record takes state 2 and the delay (`+20` of its record, times the rate, `fistp`); the state setter `1058b0(weapon, trigger + 7, 1)`; `105fa0` (`ebx` weapon; `0xd`) |
//! | `102e10` release | `eax` weapon, `edx` trigger | with a positive `+2c` the body record takes state 4 and that delay; else the record's barrel block (`+0a`) gets flag bit 0 and the body record clears (state 0, word 0, flags `+4` bits 3 and 4) |
//! | `102f10` dispatch | `eax` weapon, `edx` trigger | by the record's word `+24`: 1 runs `104030` (`esi` weapon); 2 is `102e10` |
//! | `103dd0` barrel clear | `eax` weapon; stack: barrel; `ret 4` | the barrel block's bytes `+0`, `+1` (`+1a5`) and word `+6` clear; its flag bit 0 clears unless the definition's bit 11 |
//! | `104030` destroy | `esi` weapon | outside game mode 4: starts the definition's effect (`+180`, `1039a0`), then deletes the weapon (`b8540`) |
//!
//! No caller reads `eax` of these, so the kernels answer the last callee's
//! or zero and the differentials mask it.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::NONE;
use super::slot::fistp;
use super::states::{SET_STATE, START_EFFECT};
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, MODE_RECORD, ZERO};

/// `(ebx: object; stack: state)`, the overheat state (`OVERHEAT_STATE`).
pub const OVERHEAT_STATE: u32 = 0x0010_5fa0;
/// `(esi: object)`, the weapon's destruction (`104030`).
pub const DESTROY: u32 = 0x0010_4030;
/// `(stack: object); ret 4`, the object's deletion.
pub const DELETE: u32 = 0x000b_8540;
/// The record `[510c54]` points at, its word `+2` the tick rate.
pub const RATE_RECORD: u32 = 0x0051_0c54;
/// The game mode in which a destroyed weapon stays.
const MODE_KEEP: u8 = 4;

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
    h.read_u32(def.wrapping_add(0x2cc)).wrapping_add((trigger as u32) << 6)
}

/// The body's trigger record of `trigger`.
fn body_record<H: GuestMem + ?Sized>(h: &H, weapon: u32, trigger: i32) -> u32 {
    h.body(Datum(weapon)).wrapping_add((trigger as u32).wrapping_mul(12))
}

/// `102d60`: arm the trigger; `eax` is the overheat call's.
pub async fn arm<H: Callout>(h: &mut H, weapon: u32, trigger: u32) -> u32 {
    let trigger = sext16(trigger);
    let delay = fistp(rate(h) * h.f32_at(record(h, weapon, trigger).wrapping_add(0x20)));
    let body = body_record(h, weapon, trigger);
    h.write_u16(body.wrapping_add(0x20e), delay as u16);
    h.write_u8(body.wrapping_add(0x20c), 2);
    h.call("trigger arm state 1058b0", GuestCall::new(SET_STATE).args([weapon, (trigger + 7) as u32, 1])).await;
    h.call("trigger arm overheat 105fa0", GuestCall::new(OVERHEAT_STATE).ebx(weapon).args([0xd])).await.eax
}

/// `102e10`: release the trigger.
pub fn release<H: GuestMem + ?Sized>(h: &mut H, weapon: u32, trigger: u32) {
    let trigger = sext16(trigger);
    let rec = record(h, weapon, trigger);
    let delay = h.f32_at(rec.wrapping_add(0x2c));
    if delay > h.f32_at(ZERO) {
        let n = fistp(rate(h) * delay);
        let body = body_record(h, weapon, trigger);
        h.write_u16(body.wrapping_add(0x20e), n as u16);
        h.write_u8(body.wrapping_add(0x20c), 4);
        return;
    }
    let barrel = h.read_u16(rec.wrapping_add(0xa));
    let b = h.body(Datum(weapon));
    if barrel != 0xffff {
        let flags = b.wrapping_add(sext16(u32::from(barrel)).wrapping_mul(0x34) as u32).wrapping_add(0x1a8);
        h.write_u8(flags, h.read_u8(flags) | 1);
    }
    let body = body_record(h, weapon, trigger);
    h.write_u8(body.wrapping_add(0x20c), 0);
    h.write_u16(body.wrapping_add(0x20e), 0);
    let word = body.wrapping_add(0x210);
    h.write_u32(word, h.read_u32(word) & !0x18);
}

/// `102f10`: by the record's word `+24`.
pub async fn dispatch<H: Callout>(h: &mut H, weapon: u32, trigger: u32) {
    let rec = record(h, weapon, sext16(trigger));
    match sext16(u32::from(h.read_u16(rec.wrapping_add(0x24)))) {
        1 => {
            h.call("trigger dispatch destroy 104030", GuestCall::new(DESTROY).esi(weapon)).await;
        }
        2 => release(h, weapon, trigger),
        _ => {}
    }
}

/// `103dd0`: clear the barrel's block.
pub fn barrel_clear<H: GuestMem + ?Sized>(h: &mut H, weapon: u32, barrel: u32) {
    let barrel = sext16(barrel);
    let b = h.body(Datum(weapon));
    let def = h.definition(h.read_u32(b));
    let block = h.read_u32(def.wrapping_add(0x2d4)).wrapping_add((barrel as u32).wrapping_mul(0xec));
    let at = b.wrapping_add((barrel as u32).wrapping_mul(0x34));
    h.write_u8(at.wrapping_add(0x1a4), 0);
    h.write_u16(at.wrapping_add(0x1aa), 0);
    h.write_u8(at.wrapping_add(0x1a5), 0);
    if (h.read_u32(block) >> 11) & 1 == 0 {
        let flags = h.body(Datum(weapon)).wrapping_add((barrel as u32).wrapping_mul(0x34)).wrapping_add(0x1a8);
        h.write_u8(flags, h.read_u8(flags) & 0xfe);
    }
}

/// `104030`: destroy the weapon; `eax` is the deletion's, or the mode record.
pub async fn destroy<H: Callout>(h: &mut H, weapon: u32) -> u32 {
    if h.mode() == MODE_KEEP {
        return h.read_u32(MODE_RECORD);
    }
    let def = h.definition(h.read_u32(h.body(Datum(weapon))));
    let effect = h.read_u32(def.wrapping_add(0x180));
    h.call("weapon destroy effect 1039a0", GuestCall::new(START_EFFECT).eax(effect).ecx(weapon).args([NONE, 0, 0])).await;
    h.call("weapon destroy delete b8540", GuestCall::new(DELETE).args([weapon])).await.eax
}

pub use super::states::TRIGGER_NOTICE;
/// `(eax: index; stack: object, skip) -> eax; ret 8`, the magazine total (typed, `WEAPON_AMMO_TOTAL`).
pub const AMMO_TOTAL: u32 = 0x0010_08f0;
/// `(stack: object, magazine); ret 8`, the magazine's change notice.
pub const MAGAZINE_NOTICE: u32 = 0x000f_dc70;
/// `(eax: object; stack: barrel); ret 4`, the barrel's recovery.
pub const BARREL_RECOVER: u32 = 0x0010_3e60;
/// `[45dbbc]`, the scale of the charge delay.
pub const CHARGE_SCALE: u32 = 0x0045_dbbc;

/// `103c40`: the trigger's body record takes state 5 and the charge delay
/// (the rate times `[45dbbc]`, `fistp`); a weapon with a holder tells it
/// (`c86e0`, a tail call with 1). `eax` is the notice's, else the holder
/// handle (none).
pub async fn charge<H: Callout>(h: &mut H, weapon: u32, trigger: u32) -> u32 {
    let b = h.body(Datum(weapon));
    let holder = if h.read_u8(b.wrapping_add(0x12c)) & 1 != 0 { h.read_u32(b.wrapping_add(0x154)) } else { NONE };
    let n = fistp(rate(h) * h.f32_at(CHARGE_SCALE));
    let body = body_record(h, weapon, sext16(trigger));
    h.write_u8(body.wrapping_add(0x20c), 5);
    h.write_u16(body.wrapping_add(0x20e), n as u16);
    if holder == NONE {
        return holder;
    }
    h.call("weapon charge notice c86e0", GuestCall::new(TRIGGER_NOTICE).eax(holder).args([1])).await.eax
}

/// `1023d0 (eax: barrel; stack: object) -> al`: whether the barrel's
/// magazine starts; when it does not, the triggers clear and the barrels
/// that were firing recover (`103e60`).
pub async fn magazine_start<H: Callout>(h: &mut H, barrel: u32, object: u32) -> bool {
    let body = h.body(Datum(object));
    let def = h.definition(h.read_u32(body));
    let rec = h.read_u32(def.wrapping_add(0x2d4)).wrapping_add(barrel.wrapping_mul(0xec));
    let magazine = h.read_u16(rec.wrapping_add(0x28));
    if magazine == 0xffff {
        return false;
    }
    let index = sext16(u32::from(magazine));
    let slot = body.wrapping_add(0x224).wrapping_add((index as u32) << 4);
    let table = h.read_u32(def.wrapping_add(0x2c4)).wrapping_add((index as u32).wrapping_mul(0x5c));
    let rounds = h.read_u16(slot.wrapping_add(8)) as i16;
    let limit = |h: &H, at: u32| h.read_u16(rec.wrapping_add(at)) as i16;
    let gate = rounds >= limit(h, 0x2a) || (h.read_u32(rec) >> 2) & 1 != 0;
    if gate && rounds >= limit(h, 0x2c) && rounds != 0 {
        return false;
    }
    let total = h.call("magazine start total 1008f0", GuestCall::new(AMMO_TOTAL).eax(index as u32).args([object, 0])).await.eax as i32;
    if total > 0 {
        let now = h.read_u16(slot.wrapping_add(8)) as i16;
        if now < h.read_u16(table.wrapping_add(0xa)) as i16 {
            if (h.read_u8(body.wrapping_add(0x16e)) >> 5) & 1 == 0 && h.read_u32(body.wrapping_add(0x14)) != NONE {
                h.call("magazine start notice fdc70", GuestCall::new(MAGAZINE_NOTICE).args([object, u32::from(magazine)])).await;
            }
            return true;
        }
    }
    let triggers = h.read_u32(def.wrapping_add(0x2c8)) as i32;
    for i in 0..triggers {
        let at = h.body(Datum(object)).wrapping_add((sext16(i as u32) as u32).wrapping_mul(12));
        h.write_u8(at.wrapping_add(0x20c), 0);
        h.write_u16(at.wrapping_add(0x20e), 0);
    }
    let barrels = h.read_u32(def.wrapping_add(0x2d0)) as i32;
    for i in 0..barrels {
        if h.read_u8(body.wrapping_add(0x1a5).wrapping_add((i as u32).wrapping_mul(0x34))) == 1 {
            h.call("magazine start recover 103e60", GuestCall::new(BARREL_RECOVER).eax(object).args([i as u32])).await;
        }
    }
    false
}
