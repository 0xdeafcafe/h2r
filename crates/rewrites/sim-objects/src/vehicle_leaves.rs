//! The vehicle update's callees `efb60`, `f6bd0`, `b77d0` and `ef870`, as
//! typed Rust over the body's working copy (docs/engine/object-update-bodies-units.md,
//! "Slice 10 body"; the update itself is [`crate::vehicle::update`]). Each is
//! read at its address with `h2 disasm` and compared with the lifted original
//! by `sim_bridge::sim_vehicle::body_tests`.
//!
//! None keeps a register across a callout: the body is the state, and every
//! callee is one awaited host call that is handed the body (the live host
//! writes it out before the call and reads it back after).
//!
//! | Callee | Registers in | Stack | Out |
//! |---|---|---|---|
//! | `b7740` | `eax` object, `ecx` the first vector or null | 0 | |
//! | `1c4b00` | `eax` object | the second vector or null, 1 | |
//! | `b9b90` | `dl` 0 | object | |
//! | `b7360`, `bba20` | `eax` object | | |
//! | `ba1d0` | `eax` object, `ecx` the velocity | the angular velocity | the two |

use std::future::Future;

use guest_layout::Off;

use crate::table::ObjectRecord;

const STATE: Off<u8> = Off::new(0x348);
const MODE: Off<u8> = Off::new(0x34d);
const COUNT: Off<u8> = Off::new(0x34e);
const FIRST: Off<u8> = Off::new(0x34c);
const SECOND: Off<u8> = Off::new(0x34f);
const THIRD: Off<u8> = Off::new(0x34b);
const COMPONENT: Off<u32> = Off::new(0xb4);
const AXIS: Off<[f32; 3]> = Off::new(0x70);
const SPIN: Off<[f32; 3]> = Off::new(0x7c);
const HEIGHT: Off<f32> = Off::new(0x84);

const NONE: u32 = u32::MAX;

fn flag(v: u32, bit: u32) -> bool {
    v >> bit & 1 != 0
}

/// `efb60 (object: eax) -> al`: whether any input the definition's flags
/// (`+1ec`) name is live. Bit 0 reads the body's `+354` and the byte `+38b`
/// (a value other than none counts), bit 1 `+35c`, bit 2 `+25c`, bit 3 `+260`
/// and bit 5 `+358`; a float counts when it is not zero (NaN included:
/// `ucomiss` then `jp`).
pub fn inputs_live(body: &ObjectRecord, flags_1ec: u32) -> bool {
    let nonzero = |at: u32| body.field(Off::<f32>::new(at)) != 0.0;
    if flag(flags_1ec, 0) && (nonzero(0x354) || body.field(Off::<u8>::new(0x38b)) != 0xff) {
        return true;
    }
    (flag(flags_1ec, 1) && nonzero(0x35c))
        || (flag(flags_1ec, 2) && nonzero(0x25c))
        || (flag(flags_1ec, 3) && nonzero(0x260))
        || (flag(flags_1ec, 5) && nonzero(0x358))
}

/// What `f6bd0` reads besides the body: the definition's contact counts
/// and the constant, and the contact buffer's flag bytes.
pub trait ContactFlags {
    /// The byte at the buffer's `+110 + a8 * i`.
    fn first_flag(&self, i: u32) -> u8;
    /// The byte at the buffer's `+b90 + d8 * i`.
    fn second_flag(&self, i: u32) -> u8;
    /// The physics record's word `+8c` for the component handle's index.
    fn component_word(&self, component: u32) -> u32;
}

/// `f6bd0 (object: eax; contacts: stack 0)`: the contact counters. `kind` is
/// the definition's `+1f0`, `counts` its `+2e8` and `+2f0`, `k` the float
/// `45df14` (used for type 5 only; else zero). Byte `+34c` counts up
/// (saturating) and clears when any of the first `counts.0` flags is set;
/// `+34f` and `+34b` are the second counter's pair, run when the component's
/// word or any of the second `counts.1` flags is set.
pub fn contact_counters(
    body: &mut ObjectRecord,
    kind: i16,
    counts: (i32, i32),
    k: f32,
    contacts: &impl ContactFlags,
) {
    let limit = if kind == 5 { k } else { 0.0 };
    let first = body.field(FIRST);
    if first < 0xff {
        body.set_field(FIRST, first + 1);
    }
    for i in 0..counts.0.max(0) as u32 {
        if contacts.first_flag(i) != 0 {
            body.set_field(FIRST, 0);
            break;
        }
    }
    let touching = (0..counts.1.max(0) as u32).any(|i| contacts.second_flag(i) != 0);
    let component = body.field(COMPONENT);
    let live = (component != NONE && contacts.component_word(component) != 0) || touching;
    if !live {
        body.set_field(SECOND, 0);
        body.set_field(THIRD, 0);
        return;
    }
    let second = body.field(SECOND);
    if second < 0xff {
        body.set_field(SECOND, second + 1);
    }
    body.set_field(FIRST, 0);
    if limit > body.field(HEIGHT) {
        let third = body.field(THIRD);
        if third < 0xff {
            body.set_field(THIRD, third + 1);
        }
    } else {
        body.set_field(THIRD, 0);
    }
}

/// A vector the host put in the frame: where it is, and its value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VecRef {
    pub addr: u32,
    pub v: [f32; 3],
}

/// The calls `b77d0` and `ef870` make.
pub trait ImpulseHost {
    /// Writes the vectors the callees read through their pointers.
    fn place(&mut self, first: Option<&VecRef>, second: Option<&VecRef>);
    /// `b7740(object, first, 0)`; `first` is the pointer or null.
    fn b7740(&mut self, body: &mut ObjectRecord, object: u32, first: u32) -> impl Future<Output = ()> + Send;
    /// `1c4b00(object, second, 1)`; `second` is the pointer or null.
    fn b1c4b00(&mut self, body: &mut ObjectRecord, object: u32, second: u32) -> impl Future<Output = ()> + Send;
    /// `b9b90(object)` with `dl` 0.
    fn b9b90(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    /// `b7360(object)`.
    fn wake(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    /// `bba20(object)`.
    fn wake_for_post(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    /// `ba1d0(object, &velocity, &angular)`: the velocity.
    fn velocity(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = [f32; 3]> + Send;
}

/// Whether the squared length against the wake threshold `45dbdc`.
fn heavy(v: &VecRef, threshold: f32) -> bool {
    let [x, y, z] = v.v;
    x * x + y * y + z * z > threshold
}

/// `b77d0 (object: esi, second: eax; first: stack 0)`: an impulse. The two
/// vectors are optional (null pointers); `threshold` is `45dbdc`. Applies
/// both through `b7740` and `1c4b00`, then when either vector's squared
/// length is over the threshold (the first is tested first) the object is
/// readied: `b9b90`, `b7360`, `bba20`.
pub async fn impulse<H: ImpulseHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    object: u32,
    first: Option<VecRef>,
    second: Option<VecRef>,
    threshold: f32,
) {
    host.place(first.as_ref(), second.as_ref());
    host.b7740(body, object, first.map_or(0, |v| v.addr)).await;
    host.b1c4b00(body, object, second.map_or(0, |v| v.addr)).await;
    let wake = first.as_ref().is_some_and(|v| heavy(v, threshold)) || second.as_ref().is_some_and(|v| heavy(v, threshold));
    if wake {
        host.b9b90(body, object).await;
        host.wake(body, object).await;
        host.wake_for_post(body, object).await;
    }
}

/// What `ef870` reads besides the body: the game time's tick rate (`+2`)
/// and step (`+4`), the definition's `+1f0`, `+23c` and `+240`, and the image's
/// constants `45dc0c`, `45dc84`, `45df10` and the two doubles `45e168` and
/// `45e368` rounded to `f32` by their `fstp dword`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ef870Inputs {
    pub tick_rate: i16,
    pub step: f32,
    pub kind: i16,
    pub low: f32,
    pub high: f32,
    pub k_limit_scale: f32,
    pub k_height: f32,
    pub k_ratio: f32,
    pub k_spin: f32,
    pub k_slide: f32,
    /// `45dbdc`, `b77d0`'s threshold.
    pub k_wake: f32,
}

/// `fistp dword` under round to nearest even: out of range answers the
/// integer indefinite.
fn fist(x: f32) -> i32 {
    let r = f64::from(x).round_ties_even();
    if r.is_nan() || r >= 2147483648.0 || r < -2147483648.0 { i32::MIN } else { r as i32 }
}

/// `ef870 (object: eax) -> al`: a vehicle's tick of scripted impulse. Returns
/// whether it applied one. With bit 6 of `+348`, a mode in `+34d` and fewer
/// than the tick-rate limit's counts in `+34e`, and the height `+84` not over
/// `45dc84`, it takes the root's velocity, builds the impulse (the axis,
/// or the cross of the axis and the spin for modes 3 and 4, then for modes
/// 1 and 2 a correction by their cross again) scaled by the clamped
/// `+84` over the step, projects the velocity on the axis for type 0 and
/// hands both to `b77d0`. Otherwise it clears `+34e`, `+34d` and bit 6.
pub async fn impulse_tick<H: ImpulseHost>(
    host: &mut H,
    body: &mut ObjectRecord,
    object: u32,
    i: &Ef870Inputs,
    first_at: u32,
) -> bool {
    let fail = |body: &mut ObjectRecord| {
        body.set_field(COUNT, 0);
        body.set_field(MODE, 0);
        let state = body.field(STATE);
        body.set_field(STATE, state & 0xbf);
        false
    };
    let mode = body.field(MODE);
    if !flag(u32::from(body.field(STATE)), 6) || mode == 0 {
        return fail(body);
    }
    let limit = fist(f32::from(i.tick_rate) * i.k_limit_scale);
    if i32::from(body.field(COUNT)) >= limit {
        return fail(body);
    }
    // `comiss xmm0,[+84]; jb`: below or unordered.
    if !(i.k_height >= body.field(HEIGHT)) {
        return fail(body);
    }
    let constant: f32 = if mode == 2 || mode == 4 { i.k_spin } else { i.k_slide };
    let mut velocity = host.velocity(body, object).await;

    let mode = body.field(MODE);
    let [a0, a1, a2] = body.field(AXIS);
    let [b0, b1, b2] = body.field(SPIN);
    let (mut x4, mut x5, mut x6);
    if mode == 4 || mode == 3 {
        x4 = b2 * a1 - b1 * a2;
        x5 = b0 * a2 - b2 * a0;
        x6 = a0 * b1 - b0 * a1;
    } else {
        (x4, x5, x6) = (a0, a1, a2);
    }
    let mut t = b2 / i.step * i.k_ratio;
    if i.low > t {
        t = i.low;
    } else if t > i.high {
        t = i.high;
    }
    let scale = t * constant;
    if mode == 2 || mode == 1 {
        let c0 = b2 * a1 - a2 * b1;
        let c1 = a2 * b0 - b2 * a0;
        let c2 = a0 * b1 - a1 * b0;
        let n = 0.0f32 - a2;
        let n5 = c1 * n + x5;
        let n4 = n * c0 + x4;
        let n6 = c2 * n + x6;
        (x4, x5, x6) = (n4, n5, n6);
    }
    let along = [x4 * scale, x5 * scale, x6 * scale];
    if i.kind == 0 {
        let dot = a1 * velocity[1] + a2 * velocity[2] + a0 * velocity[0];
        velocity = [a0 * dot, a1 * dot, a2 * dot];
    }
    let second_at = first_at + 0x18;
    impulse(
        host,
        body,
        object,
        Some(VecRef { addr: first_at, v: velocity }),
        Some(VecRef { addr: second_at, v: along }),
        i.k_wake,
    )
    .await;
    let n = body.field(COUNT);
    body.set_field(COUNT, n.wrapping_add(1));
    true
}
