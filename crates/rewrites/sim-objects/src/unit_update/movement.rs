//! `c60c0 (unit) -> al`: the unit's movement, as the values retail
//! computes. It moves the aim toward the desired aim and the look toward
//! the desired look. A pair whose two definition rates are both zero is
//! copied and clamped ([`clamp`], `cba50`) and its velocity set to the
//! constant vector; otherwise the aim update `c7840` turns it in the unit's
//! frame when the unit's limits record arms it (bit 5 for the aim, 6 for
//! the look), or `11f0d0` turns it in the world. The aim's two fractions of
//! its rate become the bytes at body `+243` and `+1f8`. If any of the six
//! components moved by `small` or more the unit is woken for the post walk
//! (`bba20`) and the answer is 1.
//!
//! The aim update `c7840` is typed ([`super::aim`]), as are the turn
//! `11f0d0`, the unit's frame and the angle and projection the fractions
//! take ([`super::world`]).

use guest_layout::Datum;

use super::clamp::{body_f32, clamp, left_of, limits_at, rebase};
use super::world::{angle, project, turn, unit_frame};
use super::fx::{Fx, jbe};
use super::aim::{AimIn, aim_update};
use super::{UnitHost, rec, rec_mut};
use crate::kinds::unit::clamp_runs;
use crate::{ObjectCore, ObjectRecord, UnitPart};

/// Body offsets of the movement's own words: the velocities the clamp and
/// the turns leave, the aim fractions' bytes, and the byte that scales the
/// rates.
pub(super) const AIM_VELOCITY: usize = 0x174;
pub(super) const LOOK_VELOCITY: usize = 0x198;
const SCALE_BYTE: usize = 0x1bc;
const YAW_BYTE: usize = 0x243;
const PITCH_BYTE: usize = 0x1f8;
/// The definition flags bit that stops the movement, and the damage flags'.
const DEF_STOPS: u32 = 1 << 10;
const DAMAGED: u16 = 1 << 2;

/// Sets the three floats at body offset `at`; outside the body is a named
/// panic.
pub(super) fn set_vec(r: &mut ObjectRecord, at: usize, v: [f32; 3]) {
    let len = r.body.len();
    let slot = r
        .body
        .get_mut(at..at + 12)
        .unwrap_or_else(|| panic!("unit_update::movement: body{at:+#x} is outside the {len:#x}-byte body"));
    for (i, f) in v.iter().enumerate() {
        slot[4 * i..4 * i + 4].copy_from_slice(&f.to_le_bytes());
    }
}

fn set_byte(r: &mut ObjectRecord, at: usize, v: u8) {
    *r.body
        .get_mut(at)
        .unwrap_or_else(|| panic!("unit_update::movement: body{at:+#x} is outside the body")) = v;
}

/// A fraction clamped to 0..1 as retail does: a NaN stays.
fn clamp01(f: f32) -> f32 {
    if 0.0 > f {
        0.0
    } else if f > 1.0 {
        1.0
    } else {
        f
    }
}

/// The frame matrix of an aim or look update: scale 1, forward, left, up,
/// position.
fn frame_of(forward: [f32; 3], left: [f32; 3], up: [f32; 3], position: [f32; 3]) -> [f32; 13] {
    let mut m = [1.0f32; 13];
    m[1..4].copy_from_slice(&forward);
    m[4..7].copy_from_slice(&left);
    m[7..10].copy_from_slice(&up);
    m[10..13].copy_from_slice(&position);
    m
}

/// Whether the limits record's `bit` is set (the record's flag byte).
fn armed(r: &ObjectRecord, limits: i64, bit: u32) -> bool {
    let at = usize::try_from(limits).unwrap_or(usize::MAX);
    let flags = r.body.get(at).copied().unwrap_or_else(|| {
        panic!("unit_update::movement: the limits record at body{limits:+#x} is outside the body")
    });
    u32::from(flags) >> bit & 1 != 0
}

/// `|before - now|` against `small` on the x87: whether the component
/// moved (`jbe`: `small` is not above the difference, unordered included).
fn component_moved(before: f32, now: f32, small: f32) -> bool {
    let mut x = Fx::new();
    x.fld(before);
    x.fsub(now);
    x.fabs();
    x.fld(small);
    jbe(x.fcomip(1))
}

/// The aim update `c7840` over the unit's own vectors: the aim (or the
/// look) turns toward its desired one in `frame`, and its velocity is set.
fn aim<H: UnitHost>(h: &mut H, unit: Datum, look: bool, frame: [f32; 13], tick: f32, yaw: f32, pitch: f32) {
    let u = unit.raw();
    let (desired, current, velocity, first) = if look {
        (UnitPart::DESIRED_LOOK, UnitPart::LOOK, LOOK_VELOCITY, 0x14)
    } else {
        (UnitPart::DESIRED_AIM, UnitPart::AIM, AIM_VELOCITY, 4)
    };
    let (input, constants) = {
        let r = rec(h.table(), "aim", u);
        let at = limits_at(r, "aim") + first;
        let at_v = |o: usize| body_f32(r, "aim", velocity as i64 + o as i64);
        let input = AimIn {
            desired: r.unit_field(desired),
            current: r.unit_field(current),
            velocity: [at_v(0), at_v(4), at_v(8)],
            frame,
            limits: [0, 4, 8, 12].map(|k| body_f32(r, "aim", at + k)),
            tick,
            rate_a: yaw,
            rate_b: pitch,
            zero: h.vector_a4(),
        };
        (input, h.aim_constants())
    };
    let out = aim_update(&constants, &input);
    let r = rec_mut(h.table_mut(), "aim", u);
    r.set_unit_field(current, out.aim);
    set_vec(r, velocity, out.velocity);
}

/// The unit's movement. Answers whether the unit moved enough to be woken
/// for the post walk.
pub async fn movement<H: UnitHost>(h: &mut H, unit: Datum) -> bool {
    let u = unit.raw();
    let (def, damage) = {
        let r = rec(h.table(), "movement", u);
        (r.field(ObjectCore::DEFINITION), r.field(ObjectCore::DAMAGE_FLAGS))
    };
    if h.unit_def_flags(def) & DEF_STOPS != 0 || damage & DAMAGED != 0 {
        return false;
    }
    let (aim0, look0, one, limits) = {
        let r = rec(h.table(), "movement", u);
        let one = r.body.get(SCALE_BYTE).copied().unwrap_or_else(|| {
            panic!("unit_update::movement: a body of {:#x} bytes has no rate byte", r.body.len())
        }) == 1;
        (r.unit_field(UnitPart::AIM), r.unit_field(UnitPart::LOOK), one, limits_at(r, "movement"))
    };
    let rates = h.aim_rates(def);
    let scale = if one { rates[2] } else { 1.0 };
    let (yaw_rate, pitch_rate) = (rates[0] * scale, rates[1] * scale);
    let (look_yaw, look_pitch) = (rates[3] * scale, rates[4] * scale);
    let tick = h.tick_seconds();

    // The aim.
    if yaw_rate != 0.0 || pitch_rate != 0.0 {
        if armed(rec(h.table(), "movement", u), limits, 5) {
            let (forward, up) = unit_frame(h, unit);
            let m = frame_of(forward, left_of(up, forward), up, h.vector_88());
            aim(h, unit, false, m, tick, yaw_rate, pitch_rate);
        } else {
            turn(h, unit, false, tick, yaw_rate, pitch_rate);
        }
    } else {
        let desired = rec(h.table(), "movement", u).unit_field(UnitPart::DESIRED_AIM);
        rec_mut(h.table_mut(), "movement", u).set_unit_field(UnitPart::AIM, desired);
        if clamp_runs(h.table(), unit, |def, seat| h.seat_flags(def, seat)) {
            let (clamped, dir) = clamp(h, unit, desired, false).await;
            if clamped {
                rec_mut(h.table_mut(), "movement", u).set_unit_field(UnitPart::AIM, dir);
            }
        }
        let zero = h.vector_a4();
        set_vec(rec_mut(h.table_mut(), "movement", u), AIM_VELOCITY, zero);
    }
    // The aim's fractions of its rate (`c6347`): none when the definition's
    // first rate is zero.
    let (mut yaw_fraction, mut pitch_fraction) = (0.0f32, 0.0f32);
    if rates[0] != 0.0 {
        let aim = rec(h.table(), "movement", u).unit_field(UnitPart::AIM);
        let step = tick * rates[0];
        let (k, pi) = (h.aim_constants(), h.pi());
        let turned = angle(&k, pi, aim0, aim);
        yaw_fraction = clamp01(turned / step);
        // The two aims flattened to the ground plane.
        let (axis, small) = (h.vector_b0(), h.small());
        let before = project([aim0[0], aim0[1], 0.0], axis, small);
        let after = project([aim[0], aim[1], 0.0], axis, small);
        let slid = angle(&k, pi, after, before);
        pitch_fraction = clamp01(slid / step);
    }
    let byte_scale = h.byte_scale();
    let mut x = Fx::new();
    x.fld(yaw_fraction);
    x.fmul(byte_scale);
    let yaw_byte = x.ftol() as u8;
    x.fld(pitch_fraction);
    x.fmul(byte_scale);
    let pitch_byte = x.ftol() as u8;
    {
        let r = rec_mut(h.table_mut(), "movement", u);
        set_byte(r, YAW_BYTE, yaw_byte);
        set_byte(r, PITCH_BYTE, pitch_byte);
    }

    // The look.
    if look_yaw != 0.0 || look_pitch != 0.0 {
        if armed(rec(h.table(), "movement", u), limits, 6) {
            let (_, up) = unit_frame(h, unit);
            let dir = rec(h.table(), "movement", u).unit_field(UnitPart::AIM);
            let m = frame_of(dir, left_of(up, dir), rebase(up, dir), h.vector_88());
            aim(h, unit, true, m, tick, look_yaw, look_pitch);
        } else {
            turn(h, unit, true, tick, look_yaw, look_pitch);
        }
    } else {
        let desired = rec(h.table(), "movement", u).unit_field(UnitPart::DESIRED_LOOK);
        rec_mut(h.table_mut(), "movement", u).set_unit_field(UnitPart::LOOK, desired);
        let (clamped, dir) = clamp(h, unit, desired, true).await;
        let zero = h.vector_a4();
        let r = rec_mut(h.table_mut(), "movement", u);
        if clamped {
            r.set_unit_field(UnitPart::LOOK, dir);
        }
        set_vec(r, LOOK_VELOCITY, zero);
    }

    // The six moved tests, each on the x87.
    let r = rec(h.table(), "movement", u);
    let (aim, look) = (r.unit_field(UnitPart::AIM), r.unit_field(UnitPart::LOOK));
    let small = h.small();
    let moved = (0..3).any(|i| component_moved(aim0[i], aim[i], small))
        || (0..3).any(|i| component_moved(look0[i], look[i], small));
    if moved {
        h.wake_for_post(unit).await;
    }
    moved
}
