//! `c5eb0 (unit) -> al`: the powered seats, and `ce0c0 (unit)`: the
//! control refresh it calls.

use guest_layout::Datum;

use super::{UnitHost, rec, rec_mut};
use crate::ObjectCore;
use crate::biped_leaves::seconds_to_ticks;
use crate::unit_part::UnitPart;

/// Unit flags bit 1: the unit is driven by its own control.
const SELF_DRIVEN: u32 = 1 << 1;
/// Unit flags bit 25: the control frame's first threshold was passed.
const PASSED_FIRST: u32 = 1 << 25;
/// Unit flags bit 26: the second threshold was passed.
const PASSED_SECOND: u32 = 1 << 26;
/// Unit flags bit 28: the blend restarts with the second pair of weights.
const BLEND_RESET: u32 = 1 << 28;
/// The object damage flags' bit 2: the unit is dead.
const DEAD: u16 = 1 << 2;
/// The state `e68c0` is asked for when the second threshold's flag clears.
pub const STATE_CONTROL_LOST: u32 = 0x1e;
/// The game phase byte under which the flag is left alone.
const PHASE_END: u8 = 4;
/// The game mode in which the second threshold asks `138880` first.
const MODE_ASKS: u32 = 2;

/// What `d1080` gives for a unit: its control frame and the response
/// limits. `scale` is the frame's first word, which the refresh does not
/// read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ControlFrame {
    pub scale: f32,
    /// The frame's forward, left and up axes.
    pub axes: [[f32; 3]; 3],
    pub position: [f32; 3],
    /// The three gains the response along each axis is scaled by.
    pub gains: [f32; 3],
    /// The two thresholds the response's magnitudes are compared with; one
    /// not above 0 is off.
    pub limits: [f32; 2],
}

fn flags_of<H: UnitHost>(h: &H, unit: Datum) -> u32 {
    rec(h.table(), "seats", unit.raw()).unit_field(UnitPart::FLAGS)
}

fn set_flags<H: UnitHost>(h: &mut H, unit: Datum, f: u32) {
    rec_mut(h.table_mut(), "seats", unit.raw()).set_unit_field(UnitPart::FLAGS, f);
}

/// `e4050`: the biped's landing test, with the delay in ticks the image's
/// seconds make at the tick rate.
fn landing<H: UnitHost>(h: &H, unit: Datum) -> bool {
    let (rate, seconds) = (h.tick_rate(), h.landing_seconds());
    rec(h.table(), "refresh", unit.raw()).biped_landing(|| seconds_to_ticks(rate, seconds))
}

/// `c5eb0`: nothing for a definition with its unpowered bit (definition
/// `+bc` bit 11). Else `d0c10` and the control refresh run; a unit whose
/// second threshold was passed, in a game not at its end phase, carried
/// by a parent in a seat, loses the flag and has state
/// [`STATE_CONTROL_LOST`] set (`e68c0`). Then each of the definition's
/// powered seats moves its power by one tick over its time (the tick rate
/// times the seat's seconds) toward 1 when the seat is occupied and the
/// unit alive, else toward 0, clamped; the seat 0 is occupied by its
/// driver or the self-driven flag, the seat 1 by a gunner who is not the
/// driver. The answer is whether any seat moved.
pub async fn seats<H: UnitHost>(h: &mut H, unit: Datum) -> bool {
    let def = rec(h.table(), "seats", unit.raw()).field(ObjectCore::DEFINITION);
    if h.unit_unpowered(def) {
        return false;
    }
    h.control_begin(unit).await;
    refresh(h, unit).await;
    let (flags, parent, seat) = {
        let r = rec(h.table(), "seats", unit.raw());
        (r.unit_field(UnitPart::FLAGS), r.field(ObjectCore::PARENT), r.unit_field(UnitPart::SEAT))
    };
    if flags & PASSED_SECOND != 0 && h.game_phase() != PHASE_END && !parent.is_none() && seat != -1 {
        set_flags(h, unit, flags & !PASSED_SECOND);
        h.state_set(unit, STATE_CONTROL_LOST).await;
    }
    let times = h.powered_seats(def);
    if times.len() > 2 {
        panic!(
            "unit_update::seats: the definition {def:?} has {} powered seats; the unit part holds the power of 2",
            times.len()
        );
    }
    let rate = f32::from(h.tick_rate());
    let mut moved = false;
    for (n, &time) in times.iter().enumerate() {
        let r = rec_mut(h.table_mut(), "seats", unit.raw());
        let occupied = match n {
            0 => !r.unit_field(UnitPart::DRIVER).is_none() || r.unit_field(UnitPart::FLAGS) & SELF_DRIVEN != 0,
            1 => {
                let gunner = r.unit_field(UnitPart::GUNNER);
                !gunner.is_none() && gunner != r.unit_field(UnitPart::DRIVER)
            }
            _ => false,
        };
        let dead = r.field(ObjectCore::DAMAGE_FLAGS) & DEAD != 0;
        let mut power = r.unit_field(UnitPart::SEAT_POWER);
        let p = power[n];
        if !dead && occupied {
            if p == 1.0 {
                continue;
            }
            // `comiss time, 0; jbe`: a time not above 0 sets the power at once.
            let mut p = if time > 0.0 { 1.0 / (rate * time) + p } else { 1.0 };
            // `comiss p, 1; jbe`: stored as is unless above 1.
            if p > 1.0 {
                p = 1.0;
            }
            power[n] = p;
        } else {
            if p == 0.0 {
                continue;
            }
            let mut p = if time > 0.0 { p - 1.0 / (rate * time) } else { 0.0 };
            // `comiss 0, p; jbe`: stored as is unless below 0.
            if !(0.0 <= p || p.is_nan()) {
                p = 0.0;
            }
            power[n] = p;
        }
        r.set_unit_field(UnitPart::SEAT_POWER, power);
        moved = true;
    }
    moved
}

/// `ce0c0`: the control refresh. The two threshold flags clear; unless the
/// unit is dead (and has no body kind, and `e4050` answers 0) or `d1080`
/// gives no frame, the position's change since the last refresh, and its
/// change since the previous change, each times the tick rate (the
/// velocity, then the acceleration), are taken into the frame's three
/// axes, each scaled by its gain: the response. A response magnitude over
/// the first limit (when it is above 0) sets flag 25; over the second, for
/// a unit carried in a seat (and in game mode 2 only when `138880` answers
/// 0), flag 26. The position and the velocity are kept. Without a frame the
/// response is zero. Last, the smoothed response moves toward the latest
/// one with the host's pair of weights (the second pair, once, when flag 28
/// is set, which it clears).
pub async fn refresh<H: UnitHost>(h: &mut H, unit: Datum) {
    let flags = flags_of(h, unit) & !(PASSED_FIRST | PASSED_SECOND);
    set_flags(h, unit, flags);
    let (dead, kind) = {
        let r = rec(h.table(), "refresh", unit.raw());
        (r.field(ObjectCore::DAMAGE_FLAGS) & DEAD != 0, r.field(ObjectCore::BODY_KIND))
    };
    let skip = dead && (kind != 0 || !landing(h, unit));
    let frame = h.control_frame(unit).await;
    match frame {
        Some(frame) if !skip => respond(h, unit, &frame).await,
        _ => {
            rec_mut(h.table_mut(), "refresh", unit.raw()).set_unit_field(UnitPart::CONTROL_RESPONSE, [0.0; 3]);
        }
    }
    blend(h, unit);
}

async fn respond<H: UnitHost>(h: &mut H, unit: Datum, frame: &ControlFrame) {
    let t = f32::from(h.tick_rate());
    let [f, _, u] = frame.axes;
    let pos = frame.position;
    let (was, was_v) = {
        let r = rec(h.table(), "refresh", unit.raw());
        (r.unit_field(UnitPart::CONTROL_POSITION), r.unit_field(UnitPart::CONTROL_VELOCITY))
    };
    // The third axis is the cross product of forward and up.
    let c0 = f[2] * u[1] - u[2] * f[1];
    let c1 = u[2] * f[0] - f[2] * u[0];
    let c2 = f[1] * u[0] - u[1] * f[0];
    let v = [(pos[0] - was[0]) * t, (pos[1] - was[1]) * t, (pos[2] - was[2]) * t];
    let a = [(v[0] - was_v[0]) * t, (v[1] - was_v[1]) * t, (v[2] - was_v[2]) * t];
    let p0 = ((f[2] * a[2] + f[1] * a[1]) + f[0] * a[0]) * frame.gains[0];
    let p1 = ((c2 * a[2] + c1 * a[1]) + c0 * a[0]) * frame.gains[1];
    let p2 = ((u[2] * a[2] + u[1] * a[1]) + u[0] * a[0]) * frame.gains[2];
    let mags = [p0.abs(), p1.abs(), p2.abs()];
    let [first, second] = frame.limits;
    {
        let r = rec_mut(h.table_mut(), "refresh", unit.raw());
        r.set_unit_field(UnitPart::CONTROL_RESPONSE, [p0, p1, p2]);
        if first > 0.0 && mags.iter().any(|&m| m > first) {
            let f = r.unit_field(UnitPart::FLAGS);
            r.set_unit_field(UnitPart::FLAGS, f | PASSED_FIRST);
        }
    }
    let kept = |h: &mut H| {
        let r = rec_mut(h.table_mut(), "refresh", unit.raw());
        r.set_unit_field(UnitPart::CONTROL_POSITION, pos);
        r.set_unit_field(UnitPart::CONTROL_VELOCITY, v);
    };
    if !(second > 0.0) {
        return kept(h);
    }
    let (parent, seat) = {
        let r = rec(h.table(), "refresh", unit.raw());
        (r.field(ObjectCore::PARENT), r.unit_field(UnitPart::SEAT))
    };
    if parent.is_none() || seat == -1 {
        return kept(h);
    }
    if h.game_mode() == MODE_ASKS && h.view_test(unit).await {
        return kept(h);
    }
    if mags.iter().any(|&m| m > second) {
        let r = rec_mut(h.table_mut(), "refresh", unit.raw());
        let f = r.unit_field(UnitPart::FLAGS);
        r.set_unit_field(UnitPart::FLAGS, f | PASSED_SECOND);
    }
    kept(h)
}

fn blend<H: UnitHost>(h: &mut H, unit: Datum) {
    let reset = flags_of(h, unit) & BLEND_RESET != 0;
    let (w0, w1) = h.blend_weights(reset);
    let r = rec_mut(h.table_mut(), "refresh", unit.raw());
    if reset {
        let f = r.unit_field(UnitPart::FLAGS);
        r.set_unit_field(UnitPart::FLAGS, f & !BLEND_RESET);
    }
    let was = r.unit_field(UnitPart::CONTROL_BLEND);
    let now = r.unit_field(UnitPart::CONTROL_RESPONSE);
    r.set_unit_field(
        UnitPart::CONTROL_BLEND,
        [was[0] * w0 + now[0] * w1, now[1] * w1 + w0 * was[1], was[2] * w0 + now[2] * w1],
    );
}
