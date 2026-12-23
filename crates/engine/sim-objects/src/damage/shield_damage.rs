//! The damage instance's shield step `d9110` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Damage effect
//! callouts"), transcribed from `h2 disasm`. Every callee is a
//! [`Callout`]; none runs below another kernel's frame, so each is made at
//! retail's `ESP`.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `d9110` | stack: object, damage definition, record, the instance's `0x34`-byte frame; `ret 10` | none (`eax` unread) |
//!
//! The frame: `+4` the damage information, `+1c` the amount left, `+20`
//! the shield's share, `+30` flags. The body: `+f0` the shield vitality,
//! `+104` the shield's stun ticks (`7fff` holds them), `+10a` flags. The
//! information: `+94` and `+a0` thresholds, `+98` the stun time, `+a8` the
//! effect, `+cc` a globals row. The frame below the entry `ESP` (`e`) is
//! `0x20` bytes; `d5d80` is handed the dword at `e-8` with its low byte
//! set, and retail leaves the stun time's product and its ticks in the
//! definition's and the record's argument slots (`e+8`, `e+c`).
//!
//! `188690` and `1e4a10` touch no `xmm` register, so the values retail
//! keeps in `xmm1`, `xmm4`, `xmm5` and `xmm6` across them are the kernel's.

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::{HlmtNewDamageInfo as Information, Jpt};

use super::body::{ACTOR_DATA, ActorSlot};
use super::guest::{IMAGE_EPSILON, IMAGE_ONE, TICK_RECORD, TICKS_PER_SECOND, unit_kind};
use super::record::{BLOCK_OFFSET, DamageRecord, InstanceFrame, MaterialRow};
use super::section;
use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::sse::Sse;
use crate::unit_part::UnitPart;

/// The guest functions the kernel calls.
pub mod callee {
    /// `d5d80(eax: object; stack: word)`: the shield's norm (`xmm0`).
    pub const NORM: u32 = 0x000d_5d80;
    /// `188690(stack: material)`: the global material's row.
    pub const ROW: u32 = 0x0018_8690;
    /// `d5bc0(ecx, edx; stack: a, b)`: the effect scale (`xmm0`).
    pub const EFFECT_SCALE: u32 = 0x000d_5bc0;
    /// `d6a70(edi: object)`: the shield-depleted step.
    pub const SHIELD_DEPLETED: u32 = 0x000d_6a70;
    /// `176780(edx: object, ebx: owner, xmm0: 0; effect, 0, 0, 0)`: the effect start.
    pub const RECHARGE_EFFECT: u32 = 0x0017_6780;
    /// `1e4a10(ecx: character)`: the character's definition.
    pub const ACTOR_DEFINITION: u32 = 0x001e_4a10;
    /// `b58c0(stack: entity, flags)`: marks the entity for replication.
    pub const ATTACH: u32 = 0x000b_58c0;
}

pub use callee::*;

/// The guest functions the kernel calls, for the lift's keep list.
pub const CALLS: &[u32] = &[NORM, ROW, EFFECT_SCALE, SHIELD_DEPLETED, RECHARGE_EFFECT, ACTOR_DEFINITION, ATTACH];

/// The actor table's pointer (`+44` its data, `0x888`-byte actors).
pub const ACTORS: u32 = super::body::global::ACTORS;
/// The frame below the entry `ESP`: `sub esp, 10` and four pushes.
pub const SHIELD_FRAME: u32 = 0x20;
/// Where `d5d80`'s word sits in that frame.
const NORM_WORD: u32 = 0x18;
/// The slots retail leaves the stun time's product and its ticks in, above
/// the entry `ESP`.
const STUN_PRODUCT: u32 = 8;
const STUN_TICKS: u32 = 0x0c;
/// A character definition's shield stun time.
const CHARACTER_SHIELD_STUN_TIME: Off<f32> = Off::new(0x48);
/// The `b58c0` flags the entity is marked with.
const ENTITY_DIRTY: u32 = 0x80;
/// The stun ticks that hold the shield stunned.
const STUN_HELD: u16 = 0x7fff;
/// [`Jpt::SIDE_EFFECT`] 3: the damage is an emp.
const SIDE_EFFECT_EMP: u16 = 3;
/// The damage flags (`+10a`): bit 1 the shield's damaged effect has started,
/// bit 3 the shield's depleted effect has, bit 4 the shield is an
/// overshield (nothing is left of the hit), bit 7 the body takes no damage.
const DAMAGED_EFFECT_STARTED: u16 = 1 << 1;
const DEPLETED_EFFECT_STARTED: u16 = 1 << 3;
const OVERSHIELD: u16 = 1 << 4;
const NO_DAMAGE: u16 = 1 << 7;
/// The frame flag a depletion of the shield sets.
const FRAME_SHIELD_DEPLETED: u32 = 8;

/// `d9110 (object, definition, record, frame)`, entered at `e`: the
/// amount (`a`, what is left) and the shield's part (`b`) start at the
/// frame's amount; a body with bit 4 of `+10a` leaves nothing, one with
/// bit 7 the amount as it was. Otherwise the shield (`+f0`, at least 0)
/// takes `b` times the row's scale (`d5bc0`) over its norm (`d5d80`); a
/// shield taken to 0 or below gives back what it lacked and runs the
/// depleted step (`d6a70`); the effect (`176780`) and the stun ticks
/// follow the information's thresholds; then the attach (`b58c0`) and `a`
/// back into the frame.
pub async fn shield_damage<H: Callout + Send>(h: &mut H, e: u32, object: u32, def: u32, record: u32, frame: u32) {
    let s = e.wrapping_sub(SHIELD_FRAME);
    h.enter(s);
    let mut sse = Sse::new();
    let header = h.header(Datum(object));
    let body = h.read_u32(header.wrapping_add(8));
    let amount = h.field(frame, InstanceFrame::SCALE);
    let a = amount;
    let mut b = if amount > 0.0 { amount } else { 0.0 };
    let f0 = h.field(body, ObjectCore::SHIELD);
    let shield = if f0 > 0.0 { f0 } else { 0.0 };
    h.set_field(body, ObjectCore::SHIELD, shield);
    if shield == 0.0 {
        b = 0.0;
    }
    let flags = h.field(body, ObjectCore::DAMAGE_FLAGS);
    let left = if flags & OVERSHIELD != 0 {
        0.0
    } else if flags & NO_DAMAGE != 0 {
        amount
    } else {
        step(h, &mut sse, s, object, def, record, frame, body, a, b).await
    };
    let attached = h.field(h.body(Datum(object)), ObjectCore::ENTITY);
    if attached != u32::MAX {
        h.call("damage shield attach b58c0", GuestCall::new(ATTACH).args([attached, ENTITY_DIRTY])).await;
    }
    h.set_field(frame, InstanceFrame::SCALE, left);
}

/// `d91a7..d9447`: the shield's part taken; `a` after it.
#[allow(clippy::too_many_arguments)]
async fn step<H: Callout + Send>(h: &mut H, sse: &mut Sse, s: u32, object: u32, def: u32, record: u32, frame: u32, body: u32, mut a: f32, b: f32) -> f32 {
    let e = s.wrapping_add(SHIELD_FRAME);
    let jpt = def.wrapping_sub(BLOCK_OFFSET);
    let byte = u8::from(h.field(jpt, Jpt::CATEGORY) == 1);
    let word = (h.read_u32(s.wrapping_add(NORM_WORD)) & !0xff) | u32::from(byte);
    let norm = f32::from_bits(h.call("damage shield norm d5d80", GuestCall::new(NORM).eax(object).args([word])).await.xmm0 as u32);
    let one = h.f32_at(IMAGE_ONE);
    let inv = if norm > 0.0 { sse.div(one, norm) } else { 0.0 };
    let info = h.field(frame, InstanceFrame::INFO);
    let index = u32::from(h.field(info, Information::SHIELD_GLOBAL_MATERIAL_INDEX) as u16);
    let row = h.call("damage shield row 188690", GuestCall::new(ROW).args([index])).await.eax;
    let mut factor = one;
    if h.field(record, DamageRecord::EMP) == 0 {
        a = sse.sub(a, b);
    }
    if b > 0.0 && row != 0 {
        let (r10, r14) = (h.field(row, MaterialRow::FIRST), h.field(row, MaterialRow::SECOND));
        let (ecx, edx) = (h.field(jpt, Jpt::GENERAL_DAMAGE), h.field(jpt, Jpt::SPECIFIC_DAMAGE));
        let r = h.call("damage shield effect scale d5bc0", GuestCall::new(EFFECT_SCALE).ecx(ecx).edx(edx).args([r10, r14])).await;
        factor = f32::from_bits(r.xmm0 as u32);
    }
    let part = sse.mul(factor, b);
    let share = sse.mul(inv, part);
    h.set_field(frame, InstanceFrame::SHIELD_TAKEN, share);
    let f0 = sse.sub(h.field(body, ObjectCore::SHIELD), share);
    h.set_field(body, ObjectCore::SHIELD, f0);
    let emp = h.field(jpt, Jpt::SIDE_EFFECT) == SIDE_EFFECT_EMP;
    if f0 > 0.0 && emp && h.field(record, DamageRecord::EMP) != 0 {
        h.set_field(body, ObjectCore::SHIELD, 0.0);
    }
    let f0 = h.field(body, ObjectCore::SHIELD);
    if !(0.0 < f0 || f0.is_nan()) {
        if 0.0 > f0 {
            let over = sse.sub(0.0, f0);
            let over = sse.mul(over, norm);
            if over > 0.0 && factor > h.f32_at(IMAGE_EPSILON) {
                let back = sse.div(one, factor);
                let back = sse.mul(back, over);
                a = sse.add(back, a);
            }
            h.set_field(body, ObjectCore::SHIELD, 0.0);
        }
        if h.field(body, ObjectCore::DAMAGE_FLAGS) & DEPLETED_EFFECT_STARTED == 0 {
            h.call("damage shield depleted d6a70", GuestCall::new(SHIELD_DEPLETED).edi(object)).await;
            let f = h.field(frame, InstanceFrame::FLAGS) | FRAME_SHIELD_DEPLETED;
            h.set_field(frame, InstanceFrame::FLAGS, f);
        }
    }
    if h.field(body, ObjectCore::DAMAGE_FLAGS) & DAMAGED_EFFECT_STARTED == 0 {
        let info = h.field(frame, InstanceFrame::INFO);
        if h.field(info, Information::SHIELD_DAMAGED_THRESHOLD) > h.field(body, ObjectCore::SHIELD) {
            let effect = h.field(info, Information::SHIELD_DAMAGED_EFFECT).0;
            let c = GuestCall::new(RECHARGE_EFFECT).edx(object).ebx(DamageRecord::OWNER_PLAYER.at(record)).xmm0(0).args([effect, 0, 0, 0]);
            h.call("damage shield effect 176780", c).await;
            let at = ObjectCore::DAMAGE_FLAGS.at(body);
            let v = h.read_u8(at) | DAMAGED_EFFECT_STARTED as u8;
            h.write_u8(at, v);
        }
    }
    let info = h.field(frame, InstanceFrame::INFO);
    let stun = part > h.field(info, Information::SHIELD_MINIMUM_STUN_DAMAGE)
        || (h.field(body, ObjectCore::SHIELD) == 0.0 && a > h.f32_at(IMAGE_EPSILON))
        || (kind_three_now(h, jpt) && h.field(record, DamageRecord::EMP) != 0);
    if stun {
        let mut t = h.field(info, Information::SHIELD_STUN_TIME);
        if unit_kind(h.field(body, ObjectCore::BODY_KIND)) {
            let actor = h.field(kind_part(body), UnitPart::ACTOR).0;
            if actor != u32::MAX {
                let data = h.field(h.read_u32(ACTORS), ACTOR_DATA);
                let slot = (actor & 0xffff).wrapping_mul(ActorSlot::SIZE).wrapping_add(data);
                let ecx = h.field(slot, ActorSlot::CHARACTER);
                let found = h.call("damage shield actor definition 1e4a10", GuestCall::new(ACTOR_DEFINITION).ecx(ecx)).await.eax;
                if found != 0 {
                    t = h.field(found, CHARACTER_SHIELD_STUN_TIME);
                }
            }
        }
        if h.field(body, ObjectCore::SHIELD_STUN) != STUN_HELD {
            let rate = f32::from(h.field(h.read_u32(TICK_RECORD), TICKS_PER_SECOND));
            h.put_f32(e.wrapping_add(STUN_PRODUCT), sse.mul(rate, t));
            let n = section::ticks(h, t);
            h.write_u32(e.wrapping_add(STUN_TICKS), n as u32);
            h.set_field(body, ObjectCore::SHIELD_STUN, n as u16);
        }
    }
    a
}

/// The definition's side effect is an emp (read again where retail reads it).
fn kind_three_now<H: Callout>(h: &H, jpt: u32) -> bool {
    h.field(jpt, Jpt::SIDE_EFFECT) == SIDE_EFFECT_EMP
}
