//! `fefee..ff576`: the barrel loop and the return. For barrel `i` with the
//! definition's record `bd` (`ec` bytes at definition `+2d4`) and its body
//! state at body `+1a4 + i × 34` (`st`; field names L):
//!
//! 1. Two timers at `st+14` and `st+18` fall by `bd+d0` and `bd+cc` × the
//!    tick, floored at 0; the countdown word `st+2` falls by one.
//! 2. The state byte `st+1`: 0 idle (`1023d0(object; eax: i)`, or the paired
//!    barrel's state when `bd+0` bits 9 and 10 ask for it, moves it to 1),
//!    1 firing (`102100(object, &[S+14], &[S+17]; eax: i)`, then `103e60`
//!    to stop, `102fb0(object, i)` to fire, or the shot counter `st+0` up to
//!    `7f`), 2 `103f60(object, i)` and 3 `103dd0` when the countdown is zero.
//! 3. The heat at `st+10`: up by `bd+d4` × the tick when the barrel fired
//!    (`[S+15]`), capped at 1, down by `bd+d8` otherwise; past `bd+18` it
//!    starts or stops the overheat effect `ba7f0(object or its parent, -1,
//!    0, -1 or 0)` (`st+4` bit 3).
//! 4. While hot, body `+175` becomes the x87 `(heat × weight (× bd+14 when
//!    positive) + body +175 × scale) × range` truncated by `_ftol2`: the
//!    host's [`WeaponHost::heat_byte`].
//! 5. The spin at `st+20` (clamped to the binary64 bound above or below) and
//!    the value at `st+1c` (towards 1 while firing, towards 0 otherwise,
//!    blended by the state group's blend between `bd+dc`/`+50` and
//!    `+e0`/`+54`).
//!
//! The function's `eax` is the result byte over the sign-extended index the
//! loop ended on (`0` for no barrels).

use super::*;
use super::part::{BARREL_SIZE, BARREL_STATES, BarrelState, WeaponPart};
use crate::kind_part::in_body;

/// A barrel of the definition (`ec` bytes at `+2d4`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Barrel {
    /// `+0`: bits 9 and 10 pair the barrel with the other.
    pub flags: u32,
    /// `+14`: scales the heat's byte when positive.
    pub heat_scale: f32,
    /// `+18`: the heat the overheat effect starts past.
    pub overheat: f32,
    /// `+50`, `+54`: the value's rates, rising and falling, at full blend.
    pub value_up_blend: f32,
    pub value_down_blend: f32,
    /// `+c4`, `+c8`: the spin's rates, up and down.
    pub spin_up: f32,
    pub spin_down: f32,
    /// `+cc`, `+d0`: how fast the timers at `st+18` and `st+14` fall.
    pub timer_b: f32,
    pub timer_a: f32,
    /// `+d4`, `+d8`: the heat's rates, up and down.
    pub heat_up: f32,
    pub heat_down: f32,
    /// `+dc`, `+e0`: the value's rates, rising and falling, at zero blend.
    pub value_up: f32,
    pub value_down: f32,
}

/// Body `+175`: the byte that follows the heat.
const HEAT_BYTE: u32 = in_body(WeaponPart::HEAT_BYTE).offset;
const FRAME_FIRED: usize = 0x15;
const FRAME_OUT_DOWN: usize = 0x14;
const FRAME_OUT_STOP: usize = 0x17;

pub(super) async fn run<H: WeaponHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    frame: &mut Frame,
    object: u32,
    def: &Definition,
    k: &Constants,
    blend: f32,
) -> u32 {
    if def.barrel_count <= 0 {
        return u32::from(frame.get(Frame::RESULT));
    }
    let mut i = 0u32;
    loop {
        one(host, body, frame, object, def, i, k, blend).await;
        i = i.wrapping_add(1);
        let index = i as u16 as i16 as i32;
        if index >= def.barrel_count {
            return (index as u32 & !0xff) | u32::from(frame.get(Frame::RESULT));
        }
    }
}

/// A timer at `at` falls by `rate` × the tick, floored at 0.
fn fall(body: &mut ObjectRecord, frame: &mut Frame, at: u32, rate: f32, tick: f32) {
    let t = body.bf(at);
    if below_or_equal(t, 0.0) {
        return;
    }
    let t = t - rate * tick;
    body.putf(at, if !below(0.0, t) { 0.0 } else { t });
    frame.set(Frame::RESULT, 1);
}

/// The spin clamped to a binary64 bound, above (`max`) or below: the
/// `fcomip` and `fstp dword` of retail's x87 pair.
pub(super) fn clamp(value: f32, bound: f64, max: bool) -> f32 {
    let at_or_below = below_or_equal_f64(f64::from(value), bound);
    if at_or_below == max { value } else { bound as f32 }
}

fn below_or_equal_f64(a: f64, b: f64) -> bool {
    !(a > b)
}

/// Who the overheat effect plays on: the object, or its parent when it is
/// a child (header flag `10`), body `+04` bit 0 is set, or the definition has
/// no `+38`.
fn effect_owner(body: &ObjectRecord, object: u32, def: &Definition) -> u32 {
    let child = body.flags & 0x10 != 0;
    if child || body.b8(4) & 1 != 0 || def.link_38 == NONE {
        let parent = body.field(ObjectCore::PARENT).raw();
        if parent != NONE {
            return parent;
        }
    }
    object
}

#[allow(clippy::too_many_arguments)]
async fn one<H: WeaponHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    frame: &mut Frame,
    object: u32,
    def: &Definition,
    i: u32,
    k: &Constants,
    blend: f32,
) {
    let bd = &def.barrels[i as usize];
    let st = BARREL_STATES.wrapping_add(i.wrapping_mul(BARREL_SIZE));
    frame.set(FRAME_FIRED, 0);
    fall(body, frame, st + BarrelState::EJECTION.offset, bd.timer_a, k.tick);
    fall(body, frame, st + BarrelState::ILLUMINATION.offset, bd.timer_b, k.tick);
    let cd = body.b16(st + BarrelState::COOLDOWN.offset);
    if (cd as i16) > 0 {
        body.put16(st + 2, cd.wrapping_sub(1));
        frame.set(Frame::RESULT, 1);
    }
    let state = body.b8(st + 1) as i8 as i32 as u32;
    if state == 0 {
        idle(host, body, frame, object, def, bd, i, st).await;
        if body.b8(st + 1) == 1 {
            firing(host, body, frame, object, i, st).await;
        }
    } else if state == 1 {
        firing(host, body, frame, object, i, st).await;
    } else if state == 2 {
        if body.b16(st + 2) == 0 {
            host.weapon_barrel_finish_recover(body, object, i).await;
        }
    } else if state == 3 && body.b16(st + 2) == 0 {
        host.weapon_barrel_idle(body, object, i).await;
    }
    // `ff224`.
    if body.b8(st + 1) != 0 || (body.b16(st + 2) as i16) > 0 {
        frame.set(Frame::RESULT, 1);
    }
    heat(host, body, frame, object, def, bd, st, k).await;
    spin(body, frame, bd, st, k, blend);
}

/// State 0 (`ff0c3`): waits to be started, alone or beside the other.
#[allow(clippy::too_many_arguments)]
async fn idle<H: WeaponHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    frame: &mut Frame,
    object: u32,
    def: &Definition,
    bd: &Barrel,
    i: u32,
    st: u32,
) {
    if frame.get(Frame::NOT_READY) != 0 {
        body.put8(st + BarrelState::FLAGS.offset, body.b8(st + BarrelState::FLAGS.offset) & 0xfe);
        return;
    }
    if body.b8(st + BarrelState::FLAGS.offset) & 1 == 0 {
        // `ff14c`: `eax` still holds the loop's barrel index.
        if host.weapon_barrel_check_for_reload(body, object, i).await != 0 {
            frame.set(Frame::RESULT, 1);
        }
        return;
    }
    let (bit9, bit10) = (bd.flags >> 9 & 1 != 0, bd.flags >> 10 & 1 != 0);
    let mut wait = false;
    if (bit9 || bit10) && def.barrel_count > 1 {
        let other = if i as u16 == 0 { 1 } else { 0 };
        let other = body.b8(BARREL_STATES + other * BARREL_SIZE + BarrelState::STATE.offset);
        let mut held = false;
        if other == 1 && bit9 {
            held = true;
        }
        if other == 3 {
            wait = bit10;
        }
        if !wait {
            wait = held;
        }
    }
    if !wait {
        body.put8(st + 1, 1);
    }
    frame.set(Frame::RESULT, 1);
}

/// State 1 (`ff165`): firing.
async fn firing<H: WeaponHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    frame: &mut Frame,
    object: u32,
    i: u32,
    st: u32,
) {
    let not_ready = frame.get(Frame::NOT_READY) != 0;
    frame.set(FRAME_OUT_DOWN, 0);
    frame.set(FRAME_OUT_STOP, 0);
    if not_ready {
        return host.weapon_barrel_recover(body, object, i).await;
    }
    let fire = host.weapon_barrel_can_fire_this_tick(body, frame, object, i).await;
    let released = frame.get(FRAME_OUT_DOWN) != 0 && body.b8(st + BarrelState::FLAGS.offset) & 1 == 0;
    if fire {
        if released {
            return host.weapon_barrel_recover(body, object, i).await;
        }
        body.put8(st + BarrelState::FLAGS.offset, body.b8(st + BarrelState::FLAGS.offset) & 0xfe);
        // `ff1b8`: `mov byte [esp+1d], 1` after two pushes is `[S+15]`.
        frame.set(FRAME_FIRED, 1);
        return host.weapon_barrel_fire(body, object, i).await;
    }
    if frame.get(FRAME_OUT_STOP) != 0 || released {
        return host.weapon_barrel_recover(body, object, i).await;
    }
    // `ff1ee`: one more shot, up to `7f`.
    let shots = i32::from(body.b8(st) as i8) + 1;
    frame.set(FRAME_FIRED, 1);
    body.put8(st + BarrelState::LATCH.offset, shots.min(0x7f) as u8);
}

/// `ff237..ff419`: the heat, the overheat effect and body `+175`.
#[allow(clippy::too_many_arguments)]
async fn heat<H: WeaponHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    frame: &mut Frame,
    object: u32,
    def: &Definition,
    bd: &Barrel,
    st: u32,
    k: &Constants,
) {
    if frame.get(FRAME_FIRED) != 0 {
        let heat = bd.heat_up * k.tick + body.bf(st + BarrelState::FIRING.offset);
        body.putf(st + BarrelState::FIRING.offset, if heat > 1.0 { 1.0 } else { heat });
        let past = !(bd.overheat == 0.0) && body.b8(st + BarrelState::FLAGS.offset) & 8 == 0 && !below_or_equal(body.bf(st + BarrelState::FIRING.offset), bd.overheat);
        if past {
            let owner = effect_owner(body, object, def);
            host.overheat_effect(body, owner, [NONE, 0, NONE]).await;
            body.put8(st + BarrelState::FLAGS.offset, body.b8(st + BarrelState::FLAGS.offset) | 8);
        }
    } else {
        let heat = body.bf(st + BarrelState::FIRING.offset);
        if !below_or_equal(heat, 0.0) {
            let heat = heat - bd.heat_down * k.tick;
            body.putf(st + BarrelState::FIRING.offset, if 0.0 > heat { 0.0 } else { heat });
            frame.set(Frame::RESULT, 1);
        }
        if body.b8(st + BarrelState::FLAGS.offset) & 8 != 0 && !below_or_equal(bd.overheat, body.bf(st + BarrelState::FIRING.offset)) {
            let owner = effect_owner(body, object, def);
            host.overheat_effect(body, owner, [NONE, 0, 0]).await;
            body.put8(st + BarrelState::FLAGS.offset, body.b8(st + BarrelState::FLAGS.offset) & 0xf7);
        }
    }
    // `ff3ab`: the byte at body `+175` follows the heat.
    let heat = body.bf(st + BarrelState::FIRING.offset);
    if below_or_equal(heat, 0.0) {
        return;
    }
    let scaled = f32::from(body.b8(HEAT_BYTE)) * k.heat_scale;
    let mut weighted = heat * k.heat_weight;
    if !below_or_equal(bd.heat_scale, 0.0) {
        weighted *= bd.heat_scale;
    }
    let byte = host.heat_byte(body, weighted, scaled).await;
    body.put8(HEAT_BYTE, byte);
}

/// `ff419..ff551`: the spin and the value.
fn spin(body: &mut ObjectRecord, frame: &mut Frame, bd: &Barrel, st: u32, k: &Constants, blend: f32) {
    if frame.get(FRAME_FIRED) != 0 {
        let spun = bd.spin_up * k.tick + body.bf(st + BarrelState::ANGLE_CHANGE.offset);
        body.putf(st + BarrelState::ANGLE_CHANGE.offset, clamp(spun, k.spin_max, true));
        let rate = (1.0 - blend) * bd.value_up + bd.value_up_blend * blend;
        let value = rate * k.tick + body.bf(st + BarrelState::ERROR.offset);
        body.putf(st + BarrelState::ERROR.offset, if value > 1.0 { 1.0 } else { value });
        frame.set(Frame::RESULT, 1);
        return;
    }
    let value = body.bf(st + BarrelState::ERROR.offset);
    if below_or_equal(value, 0.0) {
        return;
    }
    let spun = body.bf(st + BarrelState::ANGLE_CHANGE.offset) - bd.spin_down * k.tick;
    body.putf(st + BarrelState::ANGLE_CHANGE.offset, clamp(spun, k.spin_min, false));
    let rate = (1.0 - blend) * bd.value_down + bd.value_down_blend * blend;
    let value = value - rate * k.tick;
    body.putf(st + BarrelState::ERROR.offset, if below_or_equal(value, 0.0) { 0.0 } else { value });
    frame.set(Frame::RESULT, 1);
}
