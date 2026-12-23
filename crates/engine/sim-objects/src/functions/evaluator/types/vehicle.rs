//! The vehicle level's import handler `f6d10` (docs/engine/sim-objects/object-update.md,
//! "Slice 3 bodies"): 30 names in a binary-search tree of string IDs, five
//! more reached by `sub edi` chains. The kernel `crate::vehicle::import`,
//! which the typed entry (`sim_bridge::sim_vehicle_import`) runs and the
//! lifted differential checks, is the oracle; this is the same arithmetic
//! over Rust-owned data.
//!
//! Most names are a ratio `f78b0 (x, y)` of a speed-like quantity over a
//! limit: `x / y` (a `divss`) when `|y|` is above the floor `[45dc70]`,
//! else zero. The speed is a body vector's length (`24590`: the x87's
//! `sqrt((x*x + y*y) + z*z)`), a body float's magnitude, or an x87 dot
//! product of body vectors; the limit a definition field, or one of
//! `f78e0`'s (index 0 is `|def +1f4|`, index 2 the larger of `|def +1f4|`
//! and `|def +1f8|`; the handler uses no other). Every x87 value is stored
//! as an f32 where retail stores it (`fstp m32`), and the answer is
//! clamped to `[0, 1]` (`f785a`). Its active byte is "value above zero, or
//! `bl`": the names `f709b` answers set `bl`, so those are active at any
//! value.

use super::{Eval, Memory, R, VehicleConstants};
use sim_core::det;
use std::cmp::Ordering;

/// Each tree name's case, by the address its code starts at, in the order
/// of `LevelNames::vehicle`.
const TREE: [u32; 30] = [
    0xf7380, 0xf6f24, 0xf6e3f, 0xf6df4, 0xf6dca, 0xf6da6, 0xf6e32, 0xf6e15, 0xf6ed7, 0xf6ef6,
    0xf71e2, 0xf702b, 0xf709b, 0xf709b, 0xf6f93, 0xf7311, 0xf732a, 0xf7751, 0xf75e5, 0xf74f8,
    0xf7576, 0xf7718, 0xf773e, 0xf779b, 0xf779b, 0xf7835, 0xf7835, 0xf779b, 0xf77ae, 0xf779b,
];

/// The cases of the `sub edi` chains: the first name's, then the second's.
const CHAIN: [[u32; 2]; 5] = [
    [0xf6ea3, 0xf6e75],
    [0xf72af, 0xf723d],
    [0xf74a2, 0xf742f],
    [0xf7655, 0xf7642],
    [0xf7835, 0xf7835],
];

/// The f32 bits of a value an `fstp m32` stored.
type Bits = u32;

impl<M: Memory> Eval<'_, M> {
    /// `f6d10`: `Some((value, active))` for a name it answers, `None` for
    /// one it does not.
    pub(in super::super) fn vehicle(&mut self, body: u32, name: u32) -> R<Option<(u32, u8)>> {
        let n = self.k().levels;
        let case = match n.vehicle.iter().position(|&v| v == name) {
            Some(at) => TREE[at],
            None => {
                let mut found = None;
                for (chain, cases) in n.vehicle_chain.iter().zip(CHAIN) {
                    let [first, step] = *chain;
                    if name == first {
                        found = Some(cases[0]);
                    } else if name == first.wrapping_add(step) {
                        found = Some(cases[1]);
                    }
                }
                match found {
                    Some(case) => case,
                    None => return Ok(None),
                }
            }
        };
        let c = n.vehicle_k;
        let one = self.k().one;
        let def = self.definition(body)?;
        let f = |off: u32| body.wrapping_add(off);
        let answer = match case {
            // `f6da6`: one while body `+148` bit 12 is set; else the unit's
            // import fraction (`d1210`).
            0xf6da6 => {
                if self.w(f(0x148))? & 0x1000 != 0 {
                    self.given(one)
                } else {
                    let v = self.import_fraction(body)?;
                    self.given_clamped(v)
                }
            }
            // `f6dca`: one when `f5d70` answers, body `+148` bit 1 or body
            // `+348` bit 5 is set; else nothing.
            0xf6dca => {
                let set = self.vehicle_hold(body)?
                    || self.b(f(0x148))? & 2 != 0
                    || (self.b(f(0x348))? >> 5) & 1 != 0;
                self.given(if set { one } else { 0 })
            }
            // `f6e15`: one when `e6fe0` finds bit `0x32`: the word at `+8`
            // of the block the signed word at body `+346` offsets to.
            0xf6e15 => {
                let offset = i32::from(self.h(f(0x346))? as i16) as u32;
                let word = self.w(body.wrapping_add(offset).wrapping_add(8))?;
                self.given(if (word >> (0x32 & 31)) & 1 != 0 { one } else { 0 })
            }
            // Body floats, clamped: `+370`, `+374`, `+3fc`.
            0xf6df4 => return self.given_field(body, 0x370),
            0xf6e32 => return self.given_field(body, 0x374),
            0xf7311 => return self.given_field(body, 0x3fc),
            // `body +a / definition +b`.
            0xf6ed7 => self.vehicle_ratio_field(body, 0x378, def, 0x264)?,
            0xf7642 => self.vehicle_ratio_field(body, 0x368, def, 0x20c)?,
            0xf773e => self.vehicle_ratio_field(body, 0x36c, def, 0x20c)?,
            0xf779b => self.vehicle_ratio_field(body, 0x360, def, 0x20c)?,
            // `|body +35c|` over `|def +204| * k` (`f6e3f`) or `|def +208| *
            // k` (`f6ea3`).
            0xf6e3f | 0xf6ea3 => {
                let at = if case == 0xf6e3f { 0x204 } else { 0x208 };
                let limit = self.scaled_abs(def.wrapping_add(at), c)?;
                let x = self.abs_at(f(0x35c))?;
                let v = self.ratio(x, limit);
                self.given_clamped(v)
            }
            // `|body +358|` over `|def +22c|` (`f6e75`) or `|def +230|`
            // (`f6ef6`).
            0xf6e75 | 0xf6ef6 => {
                let at = if case == 0xf6e75 { 0x22c } else { 0x230 };
                let limit = self.abs_at(def.wrapping_add(at))?;
                let x = self.abs_at(f(0x358))?;
                let v = self.ratio(x, limit);
                self.given_clamped(v)
            }
            // `f72af`: `|body +35c|` over the larger of `|def +204| * k` and
            // `|def +208| * k`.
            0xf72af => {
                let a = self.scaled_abs(def.wrapping_add(0x204), c)?;
                let b = self.scaled_abs(def.wrapping_add(0x208), c)?;
                let limit = if self.above(a, b) { a } else { b };
                let x = self.abs_at(f(0x35c))?;
                let v = self.ratio(x, limit);
                self.given_clamped(v)
            }
            // `|body +354|` over limit 2 (`f732a`, `f7835`).
            0xf732a | 0xf7835 => {
                let limit = self.axis(def, 2)?;
                let x = self.abs_at(f(0x354))?;
                let v = self.ratio(x, limit);
                self.given_clamped(v)
            }
            // `f74a2`: `|body +358|` over the larger of `|def +22c|` and
            // `|def +230|`.
            0xf74a2 => {
                let limit = self.wider(def, 0x22c, 0x230)?;
                let x = self.abs_at(f(0x358))?;
                let v = self.ratio(x, limit);
                self.given_clamped(v)
            }
            // `f6f24`: `|body +90 * +84 + +8c * +80 + +7c * +88|` over limit 2.
            0xf6f24 => {
                let limit = self.axis(def, 2)?;
                let p = self.precision()?;
                let a = p.round(self.load32(f(0x90))? * self.load32(f(0x84))?);
                let b = p.round(self.load32(f(0x8c))? * self.load32(f(0x80))?);
                let s = p.round(a + b);
                let c3 = p.round(self.load32(f(0x7c))? * self.load32(f(0x88))?);
                let s = p.round(s + c3);
                let x = self.store32(s.abs());
                let v = self.ratio(x, limit);
                self.given_clamped(v)
            }
            // `f723d`: the dot of the cross product of body `+70` and `+7c`
            // (each component stored as an f32) with body `+88`, over limit 2.
            0xf723d => {
                let limit = self.axis(def, 2)?;
                let p = self.precision()?;
                let cross = |s: &mut Self, a: u32, b: u32, c1: u32, d: u32| -> R<u32> {
                    let l = p.round(s.load32(f(a))? * s.load32(f(b))?);
                    let r = p.round(s.load32(f(c1))? * s.load32(f(d))?);
                    Ok(s.store32(p.round(l - r)))
                };
                let c0 = cross(self, 0x78, 0x80, 0x74, 0x84)?;
                let c1 = cross(self, 0x70, 0x84, 0x7c, 0x78)?;
                let c2 = cross(self, 0x7c, 0x74, 0x70, 0x80)?;
                let term = |s: &mut Self, v: u32, off: u32| -> R<f64> {
                    let v = s.load32_bits(v);
                    Ok(p.round(v * s.load32(f(off))?))
                };
                let t2 = term(self, c2, 0x90)?;
                let t1 = term(self, c1, 0x8c)?;
                let s = p.round(t2 + t1);
                let t0 = term(self, c0, 0x88)?;
                let s = p.round(s + t0);
                let x = self.store32(s.abs());
                let v = self.ratio(x, limit);
                self.given_clamped(v)
            }
            // `f7751`: `|body +35c + body +354|` over limit 2; `f7718`:
            // `|body +354 - body +35c|`.
            0xf7751 | 0xf7718 => {
                let limit = self.axis(def, 2)?;
                let p = self.precision()?;
                let s = if case == 0xf7751 {
                    let a = self.load32(f(0x35c))?;
                    p.round(a + self.load32(f(0x354))?)
                } else {
                    let a = self.load32(f(0x354))?;
                    p.round(a - self.load32(f(0x35c))?)
                };
                let x = self.store32(s.abs());
                let v = self.ratio(x, limit);
                self.given_clamped(v)
            }
            // `f7576`: `|body +78 * +90 + +74 * +8c + +88 * +70|` over the
            // larger of `|def +1f4|` and `|def +1f8|`.
            0xf7576 => {
                let limit = self.wider(def, 0x1f4, 0x1f8)?;
                let p = self.precision()?;
                let a = p.round(self.load32(f(0x78))? * self.load32(f(0x90))?);
                let b = p.round(self.load32(f(0x74))? * self.load32(f(0x8c))?);
                let s = p.round(a + b);
                let c3 = p.round(self.load32(f(0x88))? * self.load32(f(0x70))?);
                let s = p.round(s + c3);
                let x = self.store32(s.abs());
                let v = self.ratio(x, limit);
                self.given_clamped(v)
            }
            // The length of body `+88` over the larger of `|def +1f4|` and
            // `|def +1f8|`: `f702b` always; `f742f` when body `+4` has a bit
            // of `0c`; `f74f8` when body `+34f` is not zero (else nothing).
            0xf702b | 0xf742f | 0xf74f8 => {
                let on = match case {
                    0xf742f => self.b(f(4))? & 0x0c != 0,
                    0xf74f8 => self.b(f(0x34f))? != 0,
                    _ => true,
                };
                if !on {
                    return Ok(self.given(0));
                }
                let limit = self.wider(def, 0x1f4, 0x1f8)?;
                let length = self.length_at(f(0x88))?;
                let x = self.store32(length);
                let v = self.ratio(x, limit);
                self.given_clamped(v)
            }
            // `f6f93`: nothing when body `+38b` is `fe` or `ff`; else the
            // mean of `|body +358|` over the larger of `|def +22c|` and
            // `|def +230|`, and `body +378` over `def +264`.
            0xf6f93 => {
                let mark = self.b(f(0x38b))?;
                if mark == 0xfe || mark == 0xff {
                    return Ok(self.given(0));
                }
                let limit = self.wider(def, 0x22c, 0x230)?;
                let x = self.abs_at(f(0x358))?;
                let r1 = self.ratio(x, limit);
                let (x, y) = (self.w(f(0x378))?, self.w(def.wrapping_add(0x264))?);
                let r2 = self.ratio(x, y);
                let sum = self.fp.add(r1, r2);
                let v = self.fp.mul(sum, c.half);
                self.given_clamped(v)
            }
            // `f7655`: the larger of `|body +354|` over the larger of
            // `|def +1f4|` and `|def +1f8|`, and `|body +358|` over the
            // larger of `|def +22c|` and `|def +230|`.
            0xf7655 => {
                let limit = self.wider(def, 0x1f4, 0x1f8)?;
                let x = self.abs_at(f(0x354))?;
                let r1 = self.ratio(x, limit);
                let limit = self.wider(def, 0x22c, 0x230)?;
                let x = self.abs_at(f(0x358))?;
                let r2 = self.ratio(x, limit);
                let larger = if self.above(r1, r2) { r1 } else { r2 };
                self.given_clamped(larger)
            }
            // `f75e5`: the part of body `+88` across body `+70` (`11d580`),
            // its length over `[f75fb]`, squared.
            0xf75e5 => {
                let a = [self.w(f(0x88))?, self.w(f(0x8c))?, self.w(f(0x90))?];
                let u = [self.w(f(0x70))?, self.w(f(0x74))?, self.w(f(0x78))?];
                let y = self.fp.mul(a[1], u[1]);
                let z = self.fp.mul(u[2], a[2]);
                let s = self.fp.add(y, z);
                let x = self.fp.mul(a[0], u[0]);
                let d = self.fp.add(s, x);
                let mut out = [0; 3];
                for i in 0..3 {
                    let along = self.fp.mul(u[i], d);
                    out[i] = self.fp.sub(a[i], along);
                }
                let length = self.length(out)?;
                let x = self.store32(length);
                let r = self.ratio(x, c.side_limit);
                let v = self.fp.mul(r, r);
                self.given_clamped(v)
            }
            // `f71e2`: `max(body +354, 0)` over limit 0.
            0xf71e2 => {
                let m = self.w(f(0x354))?;
                let x = if self.above(0, m) { 0 } else { m };
                let limit = self.axis(def, 0)?;
                let v = self.ratio(x, limit);
                self.given_clamped(v)
            }
            // `f7380`: `|min(body +354, 0)| / |def +1f8|` (an x87 division),
            // nothing while `|def +1f8|` is not above the floor.
            0xf7380 => {
                let m = self.w(f(0x354))?;
                let x = if self.above(m, 0) { 0 } else { m };
                let d = self.abs_at(def.wrapping_add(0x1f8))?;
                let mut v = 0;
                if self.above(d, c.floor) {
                    let p = self.precision()?;
                    let top = self.load32_bits(x).abs();
                    v = self.store32(p.round(top / f64::from(f32::from_bits(d))));
                }
                self.given_clamped(v)
            }
            // `f77ae`: the length of body `+88` over limit 0, times body
            // `+374`, less `[4407b8]`, over `[f77af]`.
            0xf77ae => {
                let limit = self.axis(def, 0)?;
                let length = self.length_at(f(0x88))?;
                let x = self.store32(length);
                let r = self.ratio(x, limit);
                let t = self.w(f(0x374))?;
                let v = self.fp.mul(r, t);
                let x = self.fp.sub(v, c.offset);
                let v = self.ratio(x, c.forward_limit);
                self.given_clamped(v)
            }
            // `f709b`: `f708f`'s name (`0c0005a5`) and `f6f7b`'s.
            _ => return self.vehicle_speed(body, def, name == n.vehicle[12]),
        };
        Ok(answer)
    }

    /// `f709b`: with the definition's word `+1f0` 0 or 1, `body +378` over
    /// `def +264`; otherwise a blend of two ratios (over limits 2 and 0) of
    /// the speed along a vector and of the speed, weighted by body `+34c`.
    /// The names are active at any value; `gated` (`f708f`'s) answers
    /// nothing while body `+25c` is not above zero.
    fn vehicle_speed(&mut self, body: u32, def: u32, gated: bool) -> R<Option<(u32, u8)>> {
        let n = self.k().levels.vehicle_k;
        let one = self.k().one;
        let f = |off: u32| body.wrapping_add(off);
        let kind = self.h(def.wrapping_add(0x1f0))?;
        let value = if kind == 0 || kind == 1 {
            let (x, y) = (self.w(f(0x378))?, self.w(def.wrapping_add(0x264))?);
            self.ratio(x, y)
        } else {
            // `f8070`: bit 7 of the word at body `+348`.
            let held = self.h(f(0x348))? & 0x80 != 0;
            let (vector, speed) = if held { (0x3f0, 0x3dc) } else { (0x88, 0x354) };
            let speed = self.w(f(speed))?;
            let limit = self.axis(def, 2)?;
            let p = self.precision()?;
            let v = f(vector);
            let a = p.round(self.load32(f(0x78))? * self.load32(v.wrapping_add(8))?);
            let b = p.round(self.load32(f(0x74))? * self.load32(v.wrapping_add(4))?);
            let s = p.round(a + b);
            let c3 = p.round(self.load32(f(0x70))? * self.load32(v)?);
            let s = p.round(s + c3);
            let x = self.store32(s.abs());
            let r1 = self.ratio(x, limit);
            let limit = self.axis(def, 0)?;
            self.fp.check(speed);
            let r2 = self.ratio(speed & 0x7fff_ffff, limit);
            // `cvtsi2ss`, `mulss`, `addss`, `mulss`, then clamped.
            let steps = det::from_int(i32::from(self.b(f(0x34c))?));
            let w = self.fp.mul(steps, n.blend_scale);
            let w = self.fp.add(w, one);
            let w = self.fp.mul(w, n.half);
            let w = if self.above(0, w) {
                0
            } else if self.above(w, one) {
                one
            } else {
                w
            };
            let rest = self.fp.sub(one, w);
            let near = self.fp.mul(w, r2);
            let far = self.fp.mul(rest, r1);
            self.fp.add(far, near)
        };
        if gated {
            // `comiss xmm2, [esi+25c]; jb`: not taken, nothing and inactive.
            let m = self.w(f(0x25c))?;
            if !matches!(self.fp.comiss(0, m), Some(Ordering::Less) | None) {
                return Ok(self.given(0));
            }
        }
        let value = self.clamp(value);
        Ok(Some((value, 1)))
    }

    /// `f5d70`: false while body `+384` is zero; else true when that byte,
    /// in seconds of the tick, is below `[45dbbc]`, or body `+148` bit 1 is
    /// set.
    fn vehicle_hold(&mut self, body: u32) -> R<bool> {
        let half = self.k().levels.vehicle_k.half;
        let count = self.b(body.wrapping_add(0x384))?;
        if count == 0 {
            return Ok(false);
        }
        let clock = self.w(self.k().globals.game_time)?;
        let seconds = self.w(clock.wrapping_add(4))?;
        let elapsed = self.fp.mul(det::from_int(i32::from(count)), seconds);
        Ok(self.above(half, elapsed) || self.b(body.wrapping_add(0x148))? & 2 != 0)
    }

    /// `body +a / def +b` through `f78b0`, clamped.
    fn vehicle_ratio_field(&mut self, body: u32, a: u32, def: u32, b: u32) -> R<Option<(u32, u8)>> {
        let (x, y) = (self.w(body.wrapping_add(a))?, self.w(def.wrapping_add(b))?);
        let v = self.ratio(x, y);
        Ok(self.given_clamped(v))
    }

    /// `f78b0 (x, y)`: `x / y` when `|y|` is above the floor, else zero.
    fn ratio(&mut self, x: Bits, y: Bits) -> Bits {
        let floor = self.k().levels.vehicle_k.floor;
        if self.above(y & 0x7fff_ffff, floor) {
            self.fp.div(x, y)
        } else {
            0
        }
    }

    /// `fld m32; fabs; fstp m32`: the magnitude of the word at `at`.
    fn abs_at(&mut self, at: u32) -> R<Bits> {
        let bits = self.w(at)?;
        self.fp.check(bits);
        Ok(bits & 0x7fff_ffff)
    }

    /// `fld m32; fmul [45dc54]; fabs; fstp m32`.
    fn scaled_abs(&mut self, at: u32, c: VehicleConstants) -> R<Bits> {
        let p = self.precision()?;
        let x = self.load32(at)?;
        let k = self.load32_bits(c.speed_scale);
        Ok(self.store32(p.round(x * k).abs()))
    }

    /// A word as the x87 loads it (`fld m32`).
    fn load32_bits(&mut self, bits: u32) -> f64 {
        self.fp.check(bits);
        f64::from(f32::from_bits(bits))
    }

    /// The larger of `|def +a|` and `|def +b|`: the first when above the
    /// second, else the second.
    fn wider(&mut self, def: u32, a: u32, b: u32) -> R<Bits> {
        let a = self.abs_at(def.wrapping_add(a))?;
        let b = self.abs_at(def.wrapping_add(b))?;
        Ok(if self.above(a, b) { a } else { b })
    }

    /// `f78e0 (index)`: index 0 is `|def +1f4|`, index 2 the larger of it
    /// and `|def +1f8|`.
    fn axis(&mut self, def: u32, index: u32) -> R<Bits> {
        match index {
            0 => self.abs_at(def.wrapping_add(0x1f4)),
            _ => self.wider(def, 0x1f4, 0x1f8),
        }
    }

    /// `24590` over the vector at `at`.
    fn length_at(&mut self, at: u32) -> R<f64> {
        let v = [self.w(at)?, self.w(at.wrapping_add(4))?, self.w(at.wrapping_add(8))?];
        self.length(v)
    }

    /// `24590`: `sqrt((x*x + y*y) + z*z)`, each step rounded to the
    /// precision.
    fn length(&mut self, v: [u32; 3]) -> R<f64> {
        let p = self.precision()?;
        let [x, y, z] = v.map(|b| self.load32_bits(b));
        let s = p.round(p.round(x * x) + p.round(y * y));
        let s = p.round(s + p.round(z * z));
        Ok(p.round(s.sqrt()))
    }
}
