//! Halo 1's object functions, evaluated with Halo 1's own formulas
//! (docs/engine/sim-objects/object-functions-native.md, "Halo 1"), for
//! the outputs Halo 2's function shapes cannot express: a sawtooth of an
//! input, a sum of an input and an output, steps of a wave times an input,
//! a wobble, an accumulator. The converter carries Halo 1's records with the
//! object (`h1_contract::functions`); `sim-objects` hands each marked export
//! to [`Halo1Functions`] once per map (`sim_objects::functions::native`).
//!
//! | Halo 1 (Xbox) | Here |
//! |---|---|
//! | `0x0008bd50`: an object's functions, each tick, in order, into body `+0xe4` (outputs) and the bits of `+0xd3` (active) | [`evaluate`], one function; [`Carried::value`], the object's pass |
//! | `0x00173f20`: the wave of a kind at a phase | [`wave`] |
//! | `0x00173e10`: the map-to table | [`map`] |
//! | `0x00174350`, `0x00174090`, `0x00173d10`, `0x00173c10`: the twelve wave tables and six map tables, built at start-up from seed `0x20f3f660` | [`tables`] |
//! | `0x00180ada` (`fprem`), `0x00019e7b` (floor), `0x0001d150` (truncate) | `%`, `floor`, [`trunc`] |
//!
//! # Arithmetic
//!
//! The executable runs these x87 chains at 53-bit precision (control word
//! `0x027f`): a value between a load and a store is a double, and every
//! dword store rounds to `f32` ([`st`]). The table builder's `fcos` and
//! `fsin` run on `sim-core`'s x87 model ([`X87`]), which rounds them from 64
//! bits as the instruction does.
//!
//! # Cost
//!
//! An object's carried functions are evaluated when a consumer first asks
//! for one of them in a tick (an attachment, a light, a colour): one pass
//! over at most four records, a few dozen double operations and two table
//! reads each, plus the Halo 2 imports the records read. Later asks in the
//! tick read the pass's [`State`]. An object with an accumulator also runs its
//! pass on ticks nothing reads it (`NativeFunction::every_tick`,
//! `Library::tick` at the tick's close), from its first read on, as Halo 1
//! steps it every tick. Nothing else runs for an object no consumer reads,
//! and nothing at all for an object without a carried export.

use std::cmp::Ordering;
use std::sync::{Arc, OnceLock};

use h1_contract::functions::{FUNCTIONS, Input, Program, Record, Source};
use sim_core::det::{St, X87};
use sim_objects::functions::evaluator::Decline;
use sim_objects::functions::native::{self, Host, NativeFunction, NativeFunctions, Output, State};

/// The x87 control word the executable runs under.
const CONTROL: u16 = 0x027f;

/// Image constants, by address.
const SECONDS_PER_TICK: u32 = 0x3d08_8889; // 0x1f0aac, 1/30
const WAVE_SCALE: u32 = 0x41cc_cccd; // 0x1f0c88, 25.6
const MAP_SCALE: u32 = 0x447f_c000; // 0x1f0c84, 1023
const INV_255: u32 = 0x3b80_8081; // 0x1f0a98
const EDGE: u32 = 0x38d1_b717; // 0x1f0b08, 1e-4
const SLIDE_HIGH: f64 = 0.75; // 0x1f0c60
const SLIDE_LOW: f64 = 0.25; // 0x1f0ac0
const STEP: u32 = 0x3cdf_ffff; // 0x1f0db8, the wave builder's x per entry
const WARP_SPAN: u32 = 0x41e0_0000; // 0x1f0db4, 28
const TAU: u32 = 0x40c9_0fdb; // 0x1f0b24
const PI: u32 = 0x4049_0fdb; // 0x1f0b28
const HALF_PI: u32 = 0x3fc9_0fdb; // 0x1f0b74
const JITTER: [u32; 3] = [0x3f65_c8fa, 0x41c9_0fdb, 0x422f_ede0]; // 0x1f0db0, 0x1f0dac, 0x1f0da8
const WARP: [u32; 3] = [0x3d37_7812, 0x3d00_2d4f, 0x3cce_16a7]; // 0x1f0c80, 0x1f0c7c, 0x1f0c78
const INV_65535: u32 = 0x3780_0080; // 0x1f0adc
const MAP_STEP: u32 = 0x3a80_2008; // 0x1f0acc, 1/1023
/// The seed `0x00174350` sets before the waves.
const SEED: u32 = 0x20f3_f660; // 0x0017435c
/// `0x0008bd65`: an object's time leads by its index times this many ticks.
const OBJECT_TICKS: i32 = 0x39;

/// Entries of one table.
pub const TABLE: usize = 1024;
pub const WAVES: usize = 12;
pub const MAPS: usize = 6;

fn ld(v: f32) -> f64 {
    f64::from(v)
}

/// A dword store.
fn st(v: f64) -> f32 {
    v as f32
}

fn k(bits: u32) -> f32 {
    f32::from_bits(bits)
}

/// `fistp` under round to nearest; the indefinite for a value out of range.
fn fist(v: f64) -> i32 {
    let r = v.round_ties_even();
    if (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&r) {
        r as i32
    } else {
        i32::MIN
    }
}

/// Halo 1's wave and map tables (`0x00277668`, `0x00277650`), as
/// `0x00174350` builds them.
pub struct Tables {
    pub waves: [[u8; TABLE]; WAVES],
    pub maps: [[u8; TABLE]; MAPS],
}

/// The tables, built once.
pub fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(build)
}

/// `0x00174350`: the seed, the twelve waves (`0x00174090`), then the six
/// maps (`0x00173c10`).
fn build() -> Tables {
    let x = X87::new(CONTROL);
    let mut seed = SEED;
    let mut waves = [[0u8; TABLE]; WAVES];
    for (kind, t) in waves.iter_mut().enumerate() {
        *t = wave_table(&x, kind, &mut seed);
    }
    let mut maps = [[0u8; TABLE]; MAPS];
    for (kind, t) in maps.iter_mut().enumerate() {
        *t = map_table(&x, kind);
    }
    Tables { waves, maps }
}

/// The seed's step (`imul 0x19660d`, `add 0x3c6ef35f`).
fn lcg(seed: u32) -> u32 {
    seed.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f)
}

/// `0x0001d150` on an x87 value: toward zero.
fn trunc(x: &X87, v: St) -> i32 {
    let r = x.fist32(v);
    let ri = x.int(i64::from(r));
    let positive = x.compare(v, x.int(0), true) != Some(Ordering::Less);
    match x.compare(ri, v, true) {
        Some(Ordering::Greater) if positive => r - 1,
        Some(Ordering::Less) if !positive => r + 1,
        _ => r,
    }
}

/// A builder's last step: the value times 255, truncated, clamped to a byte.
fn byte(n: i32) -> u8 {
    n.clamp(0, 255) as u8
}

/// `0x00173d10`: the variable-period forms' warp, 1024 rising times from 0
/// to 1: each step adds `(Σ (cos(i * c_n) + 1) + 0.25) * r + 0.25`, `r` a
/// random fraction (four steps of the seed), and the sums are scaled by the
/// last.
fn warp(x: &X87, seed: &mut u32) -> [f32; TABLE] {
    let one = x.load32(1f32.to_bits());
    let quarter = x.load32(0.25f32.to_bits());
    let mut acc = x.load32(0);
    let mut out = [0f32; TABLE];
    for (i, o) in out.iter_mut().enumerate() {
        *o = k(x.store32(acc));
        let fi = x.int(i as i64);
        let fi32 = x.load32(x.store32(fi));
        for _ in 0..4 {
            *seed = lcg(*seed);
        }
        let c1 = x.add(x.cos(x.mul(fi, x.load32(WARP[0]))), one);
        let c2 = x.add(x.cos(x.mul(fi32, x.load32(WARP[1]))), one);
        let s = x.add(c1, c2);
        let c3 = x.add(x.cos(x.mul(fi32, x.load32(WARP[2]))), one);
        let s = x.add(x.add(s, c3), quarter);
        let r = x.mul(x.int(i64::from(*seed >> 16)), x.load32(INV_65535));
        acc = x.add(x.add(acc, x.mul(s, r)), quarter);
    }
    let inv = x.div(one, acc);
    for o in &mut out {
        *o = k(x.store32(x.mul(inv, x.load32(o.to_bits()))));
    }
    out
}

/// `0x00174090`: wave `kind` over `x1 = i * 0.0273...` (28 cycles in the
/// table) and, for the variable-period forms, `x2 = 28 * warp[i]`;
/// normalised to its minimum and maximum (not the slides, 6 and 7, already
/// 0 to 1), times 255, truncated.
fn wave_table(x: &X87, kind: usize, seed: &mut u32) -> [u8; TABLE] {
    let w = warp(x, seed);
    let mut values = [0f32; TABLE];
    // `+0x1c` and `+0x18`: `-FLT_MAX` and `FLT_MAX`.
    let mut max = f32::from_bits(0xff7f_ffff);
    let mut min = f32::from_bits(0x7f7f_ffff);
    let cos = |v: f32, c: u32| x.cos(x.mul(x.load32(v.to_bits()), x.load32(c)));
    let sin = |v: f32, c: u32| x.sin(x.mul(x.load32(v.to_bits()), x.load32(c)));
    let triangle = |v: f32| {
        let v = ld(v) % 1.0;
        if v >= 0.5 { 1.0 - (v - 0.5) * 2.0 } else { v * 2.0 }
    };
    for (i, out) in values.iter_mut().enumerate() {
        let x1 = st(i as f64 * ld(k(STEP)));
        let x2 = st(ld(w[i]) * ld(k(WARP_SPAN)));
        let v = match kind {
            0 => 1.0,
            1 => 0.0,
            2 => k(x.store32(cos(x1, TAU))),
            3 => k(x.store32(cos(x2, TAU))),
            4 => st(triangle(x1)),
            5 => st(triangle(x2)),
            6 => st(ld(x1) % 1.0),
            7 => st(ld(x2) % 1.0),
            8 => {
                *seed = lcg(*seed);
                st(f64::from(*seed >> 16) * ld(k(INV_65535)))
            }
            // Jitter and wander share one entry (`0x001741e4`).
            9 | 10 => {
                let ab = x.mul(cos(x1, JITTER[0]), cos(x1, JITTER[1]));
                let cd = x.mul(cos(x1, JITTER[2]), sin(x1, HALF_PI));
                let half = x.mul(x.add(ab, cd), x.load32(0.5f32.to_bits()));
                let ef = x.mul(sin(x1, PI), cos(x1, TAU));
                k(x.store32(x.add(half, ef)))
            }
            _ => {
                let v = ld(x2) % 1.0;
                st(v * v)
            }
        };
        if v > max {
            max = v;
        }
        if v < min {
            min = v;
        }
        *out = v;
    }
    let range = if matches!(kind, 6 | 7) { 0.0 } else { ld(max) - ld(min) };
    let mut t = [0u8; TABLE];
    for (b, v) in t.iter_mut().zip(values) {
        let mut v = ld(v);
        if range != 0.0 {
            v = (v - ld(min)) / range;
        }
        *b = byte((v * 255.0).trunc() as i32);
    }
    t
}

/// `0x00173c10`: map `kind` over `x = i / 1023`: linear, `x^0.5`,
/// `x^0.25`, `x^2`, `x^4` (`0x0001d370`), `(sin(πx - π/2) + 1) / 2`;
/// times 255, truncated.
fn map_table(x: &X87, kind: usize) -> [u8; TABLE] {
    let mut t = [0u8; TABLE];
    for (i, b) in t.iter_mut().enumerate() {
        let v = st(i as f64 * ld(k(MAP_STEP)));
        *b = byte(match kind {
            0 => (ld(v) * 255.0).trunc() as i32,
            1..=4 => (ld(v).powf([0.5, 0.25, 2.0, 4.0][kind - 1]) * 255.0).trunc() as i32,
            _ => {
                let a = x.sub(x.mul(x.load32(v.to_bits()), x.load32(PI)), x.load32(HALF_PI));
                let s = x.mul(x.add(x.sin(a), x.load32(1f32.to_bits())), x.load32(0.5f32.to_bits()));
                trunc(x, x.mul(x.load32(255f32.to_bits()), s))
            }
        });
    }
    t
}

/// `0x00173f20(kind, phase)`: 1 for kind 0; else the table at
/// `25.6 * phase` (its integer part the entry, wrapped to 1024, its
/// fraction the blend to the next); a slide (6, 7) blends across its wrap
/// and folds back below 1. The value is left unrounded on the x87.
pub fn wave(t: &Tables, kind: u16, phase: f32) -> Result<f64, Decline> {
    if kind == 0 {
        return Ok(1.0);
    }
    let table = t.waves.get(usize::from(kind)).ok_or(Decline::Curve)?;
    let p = st(ld(phase) * ld(k(WAVE_SCALE)));
    let r = st(ld(p) % 1.0);
    let i = fist(ld(st(ld(p) - ld(r))));
    let a = f64::from(table[(i & 0x3ff) as usize]) * ld(k(INV_255));
    let mut b = f64::from(table[((i & 0x3ff) + 1) as usize & 0x3ff]) * ld(k(INV_255));
    let slide = (1u32 << (u32::from(kind) & 31)) & 0xc0 != 0;
    if slide && a > SLIDE_HIGH && b < SLIDE_LOW {
        b += 1.0;
    }
    let v = a * (1.0 - ld(r)) + b * ld(r);
    Ok(if slide && v > 1.0 { v - 1.0 } else { v })
}

/// `0x00173e10(kind, x)`: `x` clamped to 0..1, then for a kind past 0 the
/// table at `1023 * x`: the entry is `x * 1023 - 0.5` rounded to nearest
/// (so a whole `1023 * x` past 0 lands on the entry below it), the blend
/// the fraction of `1023 * x`. Unrounded.
pub fn map(t: &Tables, kind: u16, x: f32) -> Result<f64, Decline> {
    let x = if x < 0.0 {
        0.0
    } else if x > 1.0 {
        1.0
    } else {
        x
    };
    if kind == 0 {
        return Ok(ld(x));
    }
    let table = t.maps.get(usize::from(kind)).ok_or(Decline::Curve)?;
    let p = st(ld(x) * ld(k(MAP_SCALE)));
    let r = st(ld(p) % 1.0);
    let i = fist(ld(st(ld(p) - 0.5)));
    if i as u16 == 0x3ff {
        return Ok(f64::from(table[0x3ff]) * ld(k(INV_255)));
    }
    let entry = |n: i32| usize::try_from(n).ok().and_then(|n| table.get(n)).copied().ok_or(Decline::Curve);
    let a = f64::from(entry(i)?) * ld(k(INV_255));
    let b = f64::from(entry(i + 1)?) * ld(k(INV_255));
    Ok(a * (1.0 - ld(r)) + b * ld(r))
}

/// What one function reads of its object: a slot (1 to 4 the inputs A to
/// D, 5 to 8 the outputs A to D, body `+0xd0 + 4 * slot`) and the active
/// bit of function `n` (body `+0xd3`, bit `n & 31` of the byte: none past 7).
pub trait Slots {
    fn slot(&mut self, slot: u16) -> Result<f32, Decline>;
    fn active(&mut self, function: u16) -> Result<bool, Decline>;
}

/// The object's game time in seconds (`0x0008bd5c..0x0008bdac`): its index
/// times `0x39` ticks plus the tick, times 1/30.
pub fn time(handle: u32, tick: i32) -> f32 {
    let ticks = ((handle & 0xffff) as i32).wrapping_mul(OBJECT_TICKS).wrapping_add(tick);
    st(f64::from(ticks) * ld(k(SECONDS_PER_TICK)))
}

/// One function, `0x0008bdb9..0x0008c08c`: its output and active bit.
/// `previous` is its output last tick (the accumulator adds it).
pub fn evaluate(t: &Tables, r: &Record, time: f32, previous: f32, slots: &mut impl Slots) -> Result<(f32, bool), Decline> {
    // 0x8bdce: the frequency, divided by a positive slot.
    let mut frequency = ld(r.inverse_period);
    if r.scale_period_by != 0 {
        let v = slots.slot(r.scale_period_by)?;
        if v > 0.0 {
            frequency /= ld(v);
        }
    }
    let mut x = st(wave(t, r.function, st(frequency * ld(time)))?);
    if r.scale_function_by != 0 {
        x = st(ld(slots.slot(r.scale_function_by)?) * ld(x));
    }
    if r.flags & 1 != 0 {
        x = st(1.0 - ld(x));
    }
    // 0x8be6a: the wobble, `2 * (wave - 0.5) * magnitude` added.
    if r.wobble_magnitude != 0.0 {
        let w = wave(t, r.wobble_function, st(ld(time) * ld(r.wobble_period)))?;
        x = st((w - 0.5) * ld(r.wobble_magnitude) * 2.0 + ld(x));
    }
    if r.square_threshold != 0.0 {
        x = if x > r.square_threshold { 1.0 } else { 0.0 };
    }
    // 0x8bed2: steps floor `steps * x`, times `1 / (steps - 1)`.
    if r.step_count > 1 {
        x = st((f64::from(r.step_count) * ld(x)).floor() * ld(r.inverse_step));
    }
    // 0x8bf03: the sawtooth wraps by `1 / (count - 1)`.
    if r.inverse_sawtooth > 0.0 {
        x = st(ld(x) % ld(r.inverse_sawtooth));
    }
    // 0x8bf29: a slot added, the sum held to 1.
    if r.add != 0 {
        let sum = ld(slots.slot(r.add)?) + ld(x);
        x = if sum > 1.0 { 1.0 } else { st(sum) };
    }
    if r.scale_result_by != 0 {
        x = st(ld(slots.slot(r.scale_result_by)?) * ld(x));
    }
    x = st(map(t, r.map_to, x)?);
    if r.result_scale > 0.0 {
        x = st(ld(x) * ld(r.result_scale));
    }
    // 0x8bfc8: the bounds. The function is inactive at or under its
    // lower bound plus 1e-4, unless always active.
    let [lo, hi] = r.bounds;
    let always = r.flags & 4 != 0;
    let mut active = true;
    if r.bounds_mode == 2 {
        x = st((ld(hi) - ld(lo)) * ld(x) + ld(lo));
        if ld(lo) + ld(k(EDGE)) >= ld(x) {
            active = always;
        }
    } else {
        if ld(lo) + ld(k(EDGE)) >= ld(x) {
            active = always;
            x = lo;
        }
        if x > hi {
            x = hi;
        }
        if r.bounds_mode == 1 {
            x = st((ld(x) - ld(lo)) * ld(r.inverse_bounds));
        }
    }
    // 0x8c050: off unless the named function is active.
    if r.turn_off_with != -1 && !slots.active(r.turn_off_with as u16)? {
        active = false;
    }
    // 0x8c06d: the accumulator adds last tick's output, wrapped by 1.
    if r.flags & 2 != 0 {
        x = st((ld(x) + ld(previous)) % 1.0);
    }
    Ok((x, active))
}

/// One carried export: the function it answers and the object's functions
/// and inputs ([`Program`]).
pub struct Carried {
    index: usize,
    inputs: [Option<u16>; FUNCTIONS],
    /// Bit `k`: input `k` is a vehicle input export ([`VehicleInput`]),
    /// read as the export's own value.
    native_inputs: u8,
    functions: Vec<Source>,
    /// A carried function accumulates (flags bit 1, `0x0008c06d`): Halo 1
    /// steps it every tick, read or not.
    accumulates: bool,
}

impl From<Program> for Carried {
    fn from(p: Program) -> Carried {
        let accumulates = p.functions.iter().any(|f| matches!(f, Source::Carried(r) if r.flags & 2 != 0));
        Carried {
            index: usize::from(p.index),
            inputs: p.inputs,
            native_inputs: p.native_inputs,
            functions: p.functions,
            accumulates,
        }
    }
}

/// A pass's reads: inputs through the host, carried outputs from the state
/// as the pass leaves it (this tick's for an earlier function, last tick's
/// for a later one, as Halo 1 reads its body), converted outputs through
/// their Halo 2 exports.
struct Reads<'a> {
    carried: &'a Carried,
    host: &'a mut dyn Host,
    state: &'a State,
}

impl Slots for Reads<'_> {
    fn slot(&mut self, slot: u16) -> Result<f32, Decline> {
        match slot {
            1..=4 => {
                let k = usize::from(slot - 1);
                match self.carried.inputs[k] {
                    // A vehicle input: the export's own value (Halo 1's
                    // `0x35a70`), not its import's.
                    Some(i) if self.carried.native_inputs >> k & 1 != 0 => Ok(self.host.export(i)?.value),
                    Some(i) => self.host.import(i),
                    None => Ok(0.0),
                }
            }
            5..=8 => {
                let j = usize::from(slot - 5);
                match self.carried.functions.get(j) {
                    Some(Source::Carried(_)) => Ok(self.state.outputs[j]),
                    Some(Source::Export(i)) => Ok(self.host.export(*i)?.value),
                    Some(Source::None) | None => Ok(0.0),
                }
            }
            _ => Err(Decline::Fault),
        }
    }

    fn active(&mut self, function: u16) -> Result<bool, Decline> {
        let j = usize::from(function & 31);
        if j >= 8 {
            return Ok(false);
        }
        match self.carried.functions.get(j) {
            Some(Source::Carried(_)) => Ok(self.state.active >> j & 1 != 0),
            Some(Source::Export(i)) => Ok(self.host.export(*i)?.active),
            Some(Source::None) | None => Ok(false),
        }
    }
}

impl NativeFunction for Carried {
    /// The object's carried functions run once a tick, in order, on the
    /// first ask; the answer is this export's output and active bit.
    fn value(&self, host: &mut dyn Host) -> Result<Output, Decline> {
        let tick = host.tick()?;
        let before = host.state();
        let mut s = before;
        if s.tick != Some(tick) {
            // Marked done while the pass runs: an ask from inside it (an
            // export the pass reads, scaled by one of these) reads the
            // outputs as stored, as Halo 1 reads its body.
            host.set_state(State { tick: Some(tick), ..before });
            let t = time(host.handle(), tick);
            for (k, f) in self.functions.iter().enumerate() {
                let Source::Carried(r) = f else { continue };
                let previous = s.outputs[k];
                let got = {
                    let mut reads = Reads { carried: self, host: &mut *host, state: &s };
                    evaluate(tables(), r, t, previous, &mut reads)
                };
                let (x, on) = match got {
                    Ok(v) => v,
                    Err(why) => {
                        host.set_state(before);
                        return Err(why);
                    }
                };
                s.outputs[k] = x;
                if on {
                    s.active |= 1 << k;
                } else {
                    s.active &= !(1 << k);
                }
            }
            s.tick = Some(tick);
            host.set_state(s);
        }
        Ok(Output {
            value: s.outputs[self.index],
            active: s.active >> self.index & 1 != 0,
        })
    }

    /// An object with an accumulator runs its pass every tick
    /// (`Library::tick`), as Halo 1's `0x0008bd50` runs every object's.
    fn every_tick(&self) -> bool {
        self.accumulates
    }
}

/// A vehicle input export (`h1_contract::functions::Input`): Halo 1's
/// vehicle function export `0x35a70` for input `slot`, the value it writes
/// at object `+0xd4 + 4 * slot`, as the vehicle's registered step publishes
/// it ([`crate::outputs::read`]). Active when above 0, as Halo 2's handlers
/// answer their names. An object the step has not published reads 0.
pub struct VehicleInput {
    slot: usize,
}

impl NativeFunction for VehicleInput {
    fn value(&self, host: &mut dyn Host) -> Result<Output, Decline> {
        let value = crate::outputs::read(host.handle()).map_or(0.0, |o| o.inputs[self.slot]);
        Ok(Output { value, active: value > 0.0 })
    }
}

/// The decoder `sim-objects` asks for each marked export.
pub struct Halo1Functions;

impl NativeFunctions for Halo1Functions {
    fn name(&self) -> &'static str {
        "halo1"
    }

    fn decode(&self, data: &[u8]) -> Option<Arc<dyn NativeFunction>> {
        if let Some(input) = Input::decode(data) {
            return Some(Arc::new(VehicleInput { slot: usize::from(input.slot) }));
        }
        let p = Program::decode(data)?;
        // Built at the map's first decode, not inside a frame's first ask.
        tables();
        Some(Arc::new(Carried::from(p)))
    }
}

/// Registers the decoder in the process's registry
/// ([`sim_objects::functions::native::register`]).
pub fn register() {
    native::register(Arc::new(Halo1Functions));
}

#[cfg(test)]
mod tests;
