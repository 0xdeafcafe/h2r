//! The detached weapon's first tick `10d4e0` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon update callees"), read at
//! its address with `h2 disasm`.
//!
//! `10d4e0 (edx: object)`. While the body's word `+12e` is zero it draws a
//! random timer: the definition's `+114` and `+118` floats blended by a
//! 16-bit draw (`* 19660d + 3c6ef35f`, high half, times `[45dc50]`), the
//! definition's effect `+120` spawned on the object (`176780`, scale 0, the
//! frame's record at `esp - 0xc`: the body's `+c4` and `+c8` words and its
//! `+c2` half word), and the timer the rate times the blend (`fistp`, low
//! half) stored at `+12e`. The `x87` sequences are `f64` arithmetic under
//! the game's 53-bit control word. `eax` leaves as the last callee's.

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::Weap;

use super::callee;
use super::slot::fistp;
use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;

/// The entry's locals and pushes down to the lowest local (`esp - 0x14`).
pub const FRAME: u32 = 0x14;
/// The guest globals the detach reads.
pub mod global {
    /// `[4e7408]`: the pointer to the random state word.
    pub const RNG: u32 = 0x004e_7408;
    /// `[45dc50]`: the scale of a 16-bit draw (`1 / 65536`).
    pub const DRAW_SCALE: u32 = 0x0045_dc50;
    /// `[510c54]`: the clock record; its word `+2` is the tick rate.
    pub const CLOCK: u32 = 0x0051_0c54;
}

use global::*;

guest_layout::layout! {
    /// The detach's locals (`esp - 0x14` once its pushes are done).
    pub struct Frame: 0x14 {
        /// The tick rate, then the timer in ticks.
        TIMER timer @ 0x00: u32,
        /// The random draw, then the delay in seconds, then the delay in
        /// ticks (as floats).
        DRAW draw @ 0x04: u32,
        DELAY delay @ 0x04: f32,
    }
}

guest_layout::layout! {
    /// The damage owner record the effect spawn takes.
    pub struct Owner: 0xc {
        /// The player that owned the weapon's damage.
        PLAYER player @ 0x0: u32,
        /// The object that owned it.
        OBJECT object @ 0x4: u32,
        /// The team that owned it.
        TEAM team @ 0x8: u16,
    }
}

/// Where [`Owner`] sits in [`Frame`].
const OWNER_AT: u32 = 0x8;
/// The weapon part's word past its flags: the ticks until the detonation.
const DETONATION_TIMER: Off<u16> = Off::new(2);

/// `10d4e0`.
pub async fn detached<H: Callout>(h: &mut H, entry_esp: u32, object: u32) {
    let s = entry_esp.wrapping_sub(FRAME);
    h.enter(s);
    let body = h.body(Datum(object));
    if h.field(kind_part(body), DETONATION_TIMER) != 0 {
        return;
    }
    let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    let high = h.element(def, Weap::DETONATION_DELAY, 1);
    let low = h.element(def, Weap::DETONATION_DELAY, 0);
    let cell = h.read_u32(RNG);
    let state = h.read_u32(cell).wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    h.write_u32(cell, state);
    let draw = state >> 16;
    h.set_field(s, Frame::DRAW, draw);
    let blend = f64::from(draw) * f64::from(h.f32_at(DRAW_SCALE));
    let value = (blend * (f64::from(high) - f64::from(low)) + f64::from(low)) as f32;
    let body = h.body(Datum(object));
    let record = s.wrapping_add(OWNER_AT);
    let (x, y, z) = (h.field(body, ObjectCore::DAMAGE_OWNER_PLAYER).0, h.field(body, ObjectCore::DAMAGE_OWNER_OBJECT).0, h.field(body, ObjectCore::DAMAGE_OWNER_TEAM) as u16);
    h.set_field(record, Owner::OBJECT, y);
    h.set_field(record, Owner::PLAYER, x);
    h.set_field(s, Frame::DELAY, value);
    h.set_field(record, Owner::TEAM, z);
    let effect = h.field(def, Weap::DETONATING_EFFECT).0;
    h.call("detached effect spawn 176780", GuestCall::new(callee::EFFECT_SPAWN).edx(object).ebx(record).xmm0(0).args([effect, 0, 0, 0])).await;
    let rate = i32::from(h.read_u16(h.read_u32(CLOCK).wrapping_add(2)) as i16);
    h.set_field(s, Frame::TIMER, rate as u32);
    let product = (f64::from(rate) * f64::from(value)) as f32;
    h.set_field(s, Frame::DELAY, product);
    let timer = fistp(product);
    h.set_field(s, Frame::TIMER, timer);
    h.set_field(kind_part(body), DETONATION_TIMER, timer as u16);
}
