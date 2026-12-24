//! The vehicle update's callees `efb60`, `f6bd0`, `b77d0` and `ef870`, as
//! typed Rust over the body's working copy (docs/engine/sim-objects/object-update-bodies-units.md,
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
//! | `b7740` | `eax` object, `ecx` the first vector or null, `edi` the second or null | 0 | |
//! | `1c4b00` | `eax` object | the second vector or null, 1 | |
//! | `b9b90` | `dl` 0 | object | |
//! | `b7360`, `bba20` | `eax` object | | |
//! | `ba1d0` | `eax` object, `ecx` the velocity | the angular velocity | the two |

use std::future::Future;

use guest_layout::Off;
use sim_core::det::Fp;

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

/// `f42f0 (object: eax) -> al`: whether the trick is still running.
/// The mode byte `+350` is none (zero) and the answer false, or the count
/// byte `+351` times the clock's `step` (`[[510c54] + 4]`, in `f32`) is
/// compared with the limit the mode names: `short` (`[4678c0]`) for modes 1
/// and 2, `long` (`[4678bc]`) for mode 3, zero for any other. True when the
/// limit is above it (`comiss`: NaN is false).
pub fn trick_running(body: &ObjectRecord, step: f32, short: f32, long: f32) -> bool {
    let mode = body.field(Off::<u8>::new(0x350));
    if mode == 0 {
        return false;
    }
    let elapsed = f32::from(body.field(Off::<u8>::new(0x351))) * step;
    let limit = match mode {
        1 | 2 => short,
        3 => long,
        _ => 0.0,
    };
    limit > elapsed
}

/// `205510 (ecx: out, edx: record) -> al`: the early mover's displacement.
/// The record's dword `+4c` is a count and `+50` the address of its first
/// element. With no count, or without bit 0 of the element's byte `+3c`,
/// nothing is written and the answer is false. Otherwise the element's six
/// words from `+48` are the out block's, and the answer true. `read32` and
/// `read8` read guest memory.
pub fn early_mover(read32: impl Fn(u32) -> u32, read8: impl Fn(u32) -> u8, record: u32) -> Option<[u32; 6]> {
    if read32(record.wrapping_add(0x4c)) == 0 {
        return None;
    }
    let element = read32(record.wrapping_add(0x50));
    if read8(element.wrapping_add(0x3c)) & 1 == 0 {
        return None;
    }
    Some(std::array::from_fn(|i| read32(element.wrapping_add(0x48 + 4 * i as u32))))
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
    /// `b7740(object, first: ecx, second: edi, 0)`; each is a pointer or null (`b77d0` hands its `eax` on in `edi`).
    fn object_set_velocities_internal(
        &mut self,
        body: &mut ObjectRecord,
        object: u32,
        first: u32,
        second: u32,
    ) -> impl Future<Output = ()> + Send;
    /// `1c4b00(object: eax, first: ebx; second, 1)`; each vector is the pointer or null (`b77d0` keeps its stack argument in `ebx`).
    fn havok_object_set_velocities(
        &mut self,
        body: &mut ObjectRecord,
        object: u32,
        first: u32,
        second: u32,
    ) -> impl Future<Output = ()> + Send;
    /// `b9b90(object)` with `dl` 0.
    fn object_set_at_rest(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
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
    host.object_set_velocities_internal(body, object, first.map_or(0, |v| v.addr), second.map_or(0, |v| v.addr)).await;
    host.havok_object_set_velocities(body, object, first.map_or(0, |v| v.addr), second.map_or(0, |v| v.addr)).await;
    let wake = first.as_ref().is_some_and(|v| heavy(v, threshold)) || second.as_ref().is_some_and(|v| heavy(v, threshold));
    if wake {
        host.object_set_at_rest(body, object).await;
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
    // The step may be 0: `0/0` and `inf * 0` are SSE's invalid operations,
    // whose NaN is the default one (`0xffc00000`), not the host's; the
    // modelled `divss` and `mulss` give it ([`Fp::guest`] at `0x1f80`, the
    // game's MXCSR).
    let mut fp = Fp::guest(0x1f80);
    let quotient = fp.div(b2.to_bits(), i.step.to_bits());
    let mut t = f32::from_bits(fp.mul(quotient, i.k_ratio.to_bits()));
    if i.low > t {
        t = i.low;
    } else if t > i.high {
        t = i.high;
    }
    let scale = f32::from_bits(fp.mul(t.to_bits(), constant.to_bits()));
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
    let along = [x4, x5, x6].map(|x| f32::from_bits(fp.mul(x.to_bits(), scale.to_bits())));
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

const F12A: Off<i16> = Off::new(0x12a);

/// `ba3d0 (object: eax)`: bytes `+0`, `+1` and `+3` of the record at the
/// body's `+12a` offset plus `0x64` are cleared, then `b7360` wakes the
/// object (a tail call: its answer is the function's).
pub async fn clear_marks<H: ImpulseHost>(host: &mut H, body: &mut ObjectRecord, object: u32) {
    let at = usize::try_from(i32::from(body.field(F12A)) + 0x64)
        .unwrap_or_else(|_| panic!("vehicle ba3d0: the record offset {:#x} is negative", body.field(F12A)));
    assert!(at + 4 <= body.body.len(), "vehicle ba3d0: the record at {at:#x} is outside the body");
    for n in [1, 0, 3] {
        body.body[at + n] = 0;
    }
    host.wake(body, object).await;
}

const F148: Off<u32> = Off::new(0x148);
const F1B0: Off<f32> = Off::new(0x1b0);
const F334: Off<f32> = Off::new(0x334);
const F338: Off<f32> = Off::new(0x338);
const F350: Off<u8> = Off::new(0x350);
const F354: Off<f32> = Off::new(0x354);
const F358: Off<f32> = Off::new(0x358);
const F3DC: Off<f32> = Off::new(0x3dc);
const F3E0: Off<f32> = Off::new(0x3e0);
const F3E4: Off<[u32; 3]> = Off::new(0x3e4);
const F3F0: Off<[f32; 3]> = Off::new(0x3f0);
const F116: Off<i16> = Off::new(0x116);

/// What `ef4f0` reads besides the body: the definition's `+1f0`, `+1f2`,
/// `+1ec`, `+bc`, `+22c`, `+230`, `+1f4` and `+1f8`, the step, the float
/// `4678d4` and the three vectors the globals `4687a8`, `4687ac` and
/// `4687b8` point at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AttachInputs {
    pub kind: i16,
    pub style: i16,
    pub flags_1ec: u32,
    pub flags_bc: u32,
    pub d22c: f32,
    pub d230: f32,
    pub d1f4: f32,
    pub d1f8: f32,
    pub step: f32,
    pub k_limit: f32,
    pub vector_a: [u32; 3],
    pub vector_b: [u32; 3],
    pub vector_c: [u32; 3],
}

/// The calls `ef4f0` makes.
pub trait AttachHost {
    /// Stores the float the caller's cell holds.
    fn cell(&mut self, v: f32);
    /// `f42f0(object) -> al`.
    fn vehicle_is_running_trick(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = bool> + Send;
    /// `eec90(object, &cell)`.
    fn vehicle_update_control_classic(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    /// `ef070(object)`.
    fn vehicle_update_control_tank(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    /// `2053c0(direction, step)` with `ecx` the body's `+3dc` and `edx` the
    /// definition's `+1f4`: [`slide`] over them; the live host calls no guest function.
    fn slide(&mut self, body: &mut ObjectRecord, direction: f32, step: f32) -> impl Future<Output = ()> + Send;
}

fn set_vector(body: &mut ObjectRecord, v: [u32; 3]) {
    body.set_field(Off::<[u32; 3]>::new(0x1b0), v);
}

/// The definition's `+1f4` words `2053c0` reads: the lean's upper limit,
/// the negative of its lower limit, and the two rates.
pub type SlideRates = [f32; 4];

/// `2053c0 (direction: stack 0, step: stack 1)`, `ecx` the lean (`+3dc`),
/// `edx` the definition's `+1f4` ([`SlideRates`]); `ret 8`. The lean moves
/// by the direction's size times the rates and the step: nothing for a
/// direction of exactly zero. Both amounts are x87 products (53-bit
/// precision) stored as `f32`: `u` with the third rate, `v` with the
/// fourth.
///
/// A positive direction raises the lean: `l + v` when `-v` is not under the
/// lean; else, under zero (or not a number), `(l / v + one) * u`, and `l + u`
/// otherwise; capped at the first rate. Any other direction lowers it:
/// `l - v` when the lean is not under `v`; else, over zero (or not a number),
/// `(l / v - one) * u`, and `l - u` otherwise; floored at the negated second
/// rate (a not-a-number lean is floored too).
pub fn slide(lean: f32, rates: SlideRates, one: f32, direction: f32, step: f32) -> f32 {
    if direction == 0.0 {
        return lean;
    }
    let size = f64::from(direction).abs();
    let u = (size * f64::from(rates[2]) * f64::from(step)) as f32;
    let v = (size * f64::from(rates[3]) * f64::from(step)) as f32;
    let mut l = lean;
    if direction > 0.0 {
        if 0.0 - v >= l {
            l += v;
        } else if !(l >= 0.0) {
            l = ((l / v) + one) * u;
        } else {
            l += u;
        }
        if l > rates[0] {
            l = rates[0];
        }
    } else {
        if l >= v {
            l -= v;
        } else if !(0.0 >= l) {
            l = ((l / v) - one) * u;
        } else {
            l -= u;
        }
        let floor = 0.0 - rates[1];
        if !(l > floor) {
            l = floor;
        }
    }
    l
}

/// `ef4f0 (object: stack 0, cell: stack 1)`; `ret 8`: a vehicle's attach
/// state. `found` (`f42f0`'s answer) or bit 11 of `+148` holds the vehicle
/// (`dl`); the state byte `+348` follows the signs of `+1b0` and `+354`
/// and the flags; a held vehicle with the definition's flag takes the
/// globals' vectors (`4687a8`, then by `+350` `4687ac` or `4687b8`); the
/// type calls `eec90` (style 0) or `ef070` (style 2); with bit 7 of the
/// state the lean `+3e0` slides `+3dc` (`2053c0`) and the animation
/// block's first vector moves into `+3e4`, its change into `+3f0`.
pub async fn attach<H: AttachHost>(host: &mut H, body: &mut ObjectRecord, object: u32, i: &AttachInputs) {
    let found = host.vehicle_is_running_trick(body, object).await;
    let held = found || flag(body.field(F148), 11);
    if i.kind == 5 {
        // `ef545`..`ef595`: a value within `0..=k` is set to `k`.
        let v = body.field(F1B0);
        let clamped = if 0.0 > v {
            0.0
        } else if v > i.k_limit {
            i.k_limit
        } else {
            v
        };
        if clamped == v {
            body.set_field(F1B0, i.k_limit);
        }
    }
    host.cell(0.0);
    // `ef59d`..`ef5e6`: the sign of `+1b0` opposes the sign of `+354`.
    let v = body.field(F1B0);
    let t = body.field(F354);
    let opposed = flag(body.field(F148), 1)
        || (flag(i.flags_1ec, 4) && ((v > 0.0 && 0.0 > t) || (0.0 > v && t > 0.0)));
    let mut state = body.field(STATE);
    if opposed {
        state |= 0x08;
    } else {
        state &= 0xf7;
    }
    if flag(i.flags_1ec, 17) {
        if flag(body.field(F148), 11) {
            state |= 0x20;
        } else {
            state &= 0xdf;
        }
    }
    state &= 0xef;
    body.set_field(STATE, state);
    'tail: {
        if !flag(i.flags_bc, 28) {
            break 'tail;
        }
        if !held && !(body.field(F334) > 0.0) {
            break 'tail;
        }
        let mut state = body.field(STATE);
        if body.field(F334) > body.field(F338) {
            state |= 0x10;
        } else {
            state &= 0xef;
        }
        body.set_field(STATE, state);
        if !held {
            break 'tail;
        }
        set_vector(body, i.vector_a);
        if !found {
            break 'tail;
        }
        match body.field(F350) {
            1 => {
                set_vector(body, i.vector_b);
                let d = i.d22c;
                body.set_field(F358, if d >= 0.0 { d } else { 0.0 - d });
            }
            2 => {
                set_vector(body, i.vector_c);
                let d = i.d230;
                let x = if d >= 0.0 { d } else { 0.0 - d };
                body.set_field(F358, 0.0 - x);
            }
            _ => {}
        }
    }
    match i.style {
        0 => host.vehicle_update_control_classic(body, object).await,
        2 => host.vehicle_update_control_tank(body, object).await,
        _ => {}
    }
    if !flag(u32::from(body.field(STATE)), 7) {
        return;
    }
    // `ef785`: the animation block's vector is read at `+116 + 0x28`, the
    // target is the definition's rate by the lean.
    let step = i.step;
    let lean = body.field(F3E0);
    let anim = (i32::from(body.field(F116)) + 0x28) as usize;
    let rate = if 0.0 > lean { i.d1f8 } else { i.d1f4 };
    let target = rate * lean;
    let current = body.field(F3DC);
    if current > target {
        host.slide(body, -1.0, step).await;
        if target >= body.field(F3DC) {
            body.set_field(F3DC, target);
        }
    } else if target > body.field(F3DC) {
        host.slide(body, 1.0, step).await;
        if body.field(F3DC) >= target {
            body.set_field(F3DC, target);
        }
    }
    let words: [u32; 3] = std::array::from_fn(|n| {
        let at = anim + 4 * n;
        u32::from_le_bytes(body.body[at..at + 4].try_into().expect("four bytes"))
    });
    let old = body.field(F3E4);
    let delta = [0, 1, 2].map(|n| f32::from_bits(words[n]) - f32::from_bits(old[n]));
    body.set_field(F3F0, delta);
    body.set_field(F3E4, words);
}

#[cfg(test)]
mod slide_tests {
    use super::slide;

    /// The limits `1` and `0.5`, the rates `2` and `4`; a direction of `0.5`
    /// over a step of one makes `u` 1 and `v` 2.
    const RATES: [f32; 4] = [1.0, 0.5, 2.0, 4.0];

    #[test]
    fn a_raise_adds_the_small_rate_scales_near_the_middle_and_caps() {
        assert_eq!(slide(-4.0, RATES, 1.0, 0.5, 1.0), -2.0, "-v is not under the lean");
        assert_eq!(slide(-1.0, RATES, 1.0, 0.5, 1.0), 0.5, "(l / v + 1) * u under zero");
        assert_eq!(slide(0.0, RATES, 1.0, 0.5, 1.0), 1.0, "l + u, capped at the first rate");
        assert_eq!(slide(0.75, RATES, 1.0, 0.5, 1.0), 1.0);
    }

    #[test]
    fn a_lowering_subtracts_scales_and_floors_at_the_negated_second_rate() {
        assert_eq!(slide(3.0, RATES, 1.0, -0.5, 1.0), 1.0);
        assert_eq!(slide(1.0, RATES, 1.0, -0.5, 1.0), -0.5, "(l / v - 1) * u, at the floor");
        assert_eq!(slide(-1.0, RATES, 1.0, -0.5, 1.0), -0.5, "l - u, floored");
    }

    #[test]
    fn no_direction_leaves_the_lean_and_a_not_a_number_lean_goes_to_the_floor_when_lowered() {
        assert_eq!(slide(0.3, RATES, 1.0, 0.0, 1.0), 0.3);
        assert!(slide(f32::NAN, RATES, 1.0, 0.5, 1.0).is_nan());
        assert_eq!(slide(f32::NAN, RATES, 1.0, -0.5, 1.0), -0.5);
    }
}
