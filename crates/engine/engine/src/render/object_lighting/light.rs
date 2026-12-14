//! The light a lighting record draws with (`+0x54`, 0x54 bytes), built
//! from its sample (`+0x1c`): `0x000d4080` and every function under it,
//! instruction for instruction.
//!
//! | Guest | Here | Does |
//! |---|---|---|
//! | `0x000d4080` | [`build`] | the sample's direction and two colours into the light: the light tag's entry for the object's kind when one matches, else the default arm; every channel clamped to 0..1 |
//! | Halo 1 `0x91660` | [`halo1`] | on a converted Halo 1 level ([`halo1_level`]: `h1lm` at the `ltmp`'s `+0x38`), the ambient, primary and secondary Halo 1 builds from the sample, at half range; replaces both arms above |
//! | none (not retail) | [`write_level`] | on a level a game's source lights ([`crate::render::level_light`]), that source's light over the build's, written by the refresh after it |
//! | `0x000d37f0` | `Run::entry` | the light tag's last entry whose flags name the kind (or bit 0): clamped colours, a cone, the tag's four functions; AL false when none matches |
//! | `0x00117c80` | `Run::cone` | a direction pulled inside a cone of the given angle, its planar part renormalised |
//! | `0x00030bf0` | `Run::normalise` | a vector to unit length; one shorter than `[0x0045dbdc]` stays |
//! | `0x00131bb0` | `Run::unpack` | a packed colour's red, green and blue over 255 |
//! | `0x0013b390` | [`crate::function_eval::evaluate`] | a tag function at an input |
//!
//! SSE operations run under the caller's MXCSR ([`Sse`]) and x87 ones
//! under its control word on one stack ([`X87`]), so an 80-bit value the
//! guest keeps in a register stays 80-bit here. Constants are read from
//! the image at their addresses. The guest's frame locals are Rust values:
//! no callee reads them through memory.
use crate::light_constants::{Error, Fpu, Sse, X87};
use guest_layout::memory::GuestMemory;
use x87::abi::arith_op::{ADD, MUL, SUBR};
use x87::abi::unary_op::{ABS, SQRT};

const TAGS: u32 = 0x004e_3b44;
/// The structure's globals: `+0x33c` the light tag's datum.
const STRUCTURE: u32 = 0x004e_0350;
/// The scenario: `+0x184` the light tag's datum when the structure has
/// none.
const SCENARIO: u32 = 0x004e_034c;
/// The default arm's cone angle and rotation angle (degrees).
const CONE: u32 = 0x0046_7484;
const TURN: u32 = 0x0046_7494;
/// The axis both rotations turn about (a pointer to three floats).
const AXIS: u32 = 0x0046_87b0;
const NONE: u32 = u32::MAX;
/// `1.0`, as pushed for `0x0013b390`'s range input.
const ONE_BITS: u32 = 0x3f80_0000;

mod k {
    pub const ONE: u32 = 0x0045_dbc0;
    pub const LEAST: u32 = 0x0045_dbdc;
    pub const DEGREES: u32 = 0x0045_dc54;
    pub const HALF: u32 = 0x0045_dc0c;
    pub const INV_255: u32 = 0x0045_dbb4;
    pub const CONE_FLOOR: u32 = 0x0045_dc7c;
    pub const Z_FLOOR: u32 = 0x0045_dbcc;
    pub const Z_CEILING: u32 = 0x0045_e23c;
    pub const GREY_R: u32 = 0x0044_ae90;
    pub const GREY_G: u32 = 0x0045_e234;
    pub const GREY_B: u32 = 0x0045_e238;
    pub const LUM_R: u32 = 0x0045_dcb4;
    pub const LUM_G: u32 = 0x0045_dcb8;
    pub const LUM_B: u32 = 0x0045_dcbc;
    pub const FADE: u32 = 0x0045_dc68;
    pub const FADE_BASE: u32 = 0x0044_ae8c;
    pub const ENTRY_SCALE: u32 = 0x0045_e230;
    /// f64: the default arm's colour clamp.
    pub const COLOUR_LO: u32 = 0x0045_e2c0;
    pub const COLOUR_HI: u32 = 0x0045_e1d0;
    pub const SMALL_KIND: u32 = 0x0045_e2bc;
    pub const OTHER_KIND: u32 = 0x0045_dc2c;
    pub const SPREAD: u32 = 0x0045_dc1c;
    pub const KIND_BASE: u32 = 0x0045_dd1c;
    pub const BALANCE: u32 = 0x0045_dd30;
}

/// The active lightmap (`ltmp`), whose root `+0x38` holds [`HALO1_MARKER`]
/// on a converted Halo 1 level.
const LIGHTMAP: u32 = 0x004e_0344;
/// What a converted Halo 1 level's `ltmp` root holds at `+0x38`
/// (`h1_convert::structure::LTMP_HALO1_MARKER`): its pages are Halo 1's
/// light at half range. Halo 2 reads the root only at `+0x34`, `+0x80` and
/// `+0x84` (E: every load through `[0x004e0344]`).
pub const HALO1_MARKER: u32 = u32::from_le_bytes(*b"h1lm");

/// Whether the loaded level is a Halo 1 conversion: its active lightmap's
/// root holds [`HALO1_MARKER`]. False when no lightmap is loaded or the
/// reads fail.
pub fn halo1_level(m: &dyn GuestMemory) -> bool {
    let Ok(ltmp) = m.u32(LIGHTMAP) else { return false };
    ltmp != 0 && m.u32(ltmp.wrapping_add(0x38)).is_ok_and(|w| w == HALO1_MARKER)
}

/// Halo 1's object lighting (`0x91660`, docs/engine/native-render/notes/2026-12-06-h1-object-lighting.md)
/// at half range, for Halo 2's `x2` object pass. Colours before the
/// build's 0..1 clamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Halo1Light {
    /// `0.4 b + 0.015`: Halo 1's `0.4 C + 0.03` with `C = 2 b`.
    pub ambient: [f32; 3],
    /// `b`, Halo 1's light 0 `C` halved.
    pub primary: [f32; 3],
    /// Away from the incident direction (`-I`); `None` when the sample's
    /// vector has no length (the default arm's stays).
    pub primary_direction: Option<[f32; 3]>,
    /// `A × lum(b)`: Halo 1's bounce `A × lum(C)` halved.
    pub secondary: [f32; 3],
    /// Up, the ground's bounce. Halo 1 sends it along the surface normal
    /// under the hit, which Halo 2's sample does not keep.
    pub secondary_direction: [f32; 3],
}

/// [`Halo1Light`] from a sample: `v` its vector (on a converted level the
/// incident direction, stream `0x30`), `a` its base colour, `b` its light.
pub fn halo1(v: [f32; 3], a: [f32; 3], b: [f32; 3]) -> Halo1Light {
    let lum = 0.299 * b[0] + 0.587 * b[1] + 0.114 * b[2];
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    Halo1Light {
        ambient: b.map(|c| 0.4 * c + 0.015),
        primary: b,
        primary_direction: (length > 1e-4).then(|| v.map(|c| -c / length)),
        secondary: a.map(|c| c * lum),
        secondary_direction: [0.0, 0.0, 1.0],
    }
}

/// Writes a level's own light ([`crate::render::level_light`]) as the
/// record's light at `light` (record `+0x54`), every field the build
/// writes: ambient `+0x00`, the shadow's direction `+0xc` (the normalised
/// primary supplied by the level), the sample length `+0x18` (1), the
/// strength `+0x1c` (1, the default arm's), the primary `+0x20`, `+0x2c`
/// and the secondary `+0x38`, `+0x44`; the colours clamped to 0..1 as
/// the build clamps them (`0x000d4691`). Not retail: retail has no level
/// that lights its objects itself.
pub fn write_level(m: &mut dyn GuestMemory, light: u32, l: &crate::render::level_light::ObjectLight) -> Result<(), Error> {
    for (o, v) in level_words(l) {
        m.set_u32(light.wrapping_add(o), v.to_bits())?;
    }
    Ok(())
}

/// The words [`write_level`] writes, each with its offset from the light:
/// what a host with no guest puts in an object's lighting copy
/// (`frame_scene::Lighting`, the light at its `+0x10`;
/// docs/engine/native-render/objects/native-objects-host.md).
pub fn level_words(l: &crate::render::level_light::ObjectLight) -> [(u32, f32); 20] {
    let colour = |c: [f32; 3]| c.map(|x| if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 });
    let unit = |v: [f32; 3], fallback: [f32; 3]| {
        let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if n.is_finite() && n > 1e-6 { v.map(|c| c / n) } else { fallback }
    };
    let down = [0.0f32, 0.0, -1.0];
    let primary_direction = unit(l.primary_direction, down);
    // The level already supplied a direction of travel. Halving its z
    // as for the default sample doubles the cast length on a flat floor.
    let fields: [(u32, [f32; 3]); 6] = [
        (0, colour(l.ambient)),
        (0xc, primary_direction),
        (0x20, colour(l.primary)),
        (0x2c, primary_direction),
        (0x38, colour(l.secondary)),
        (0x44, unit(l.secondary_direction, [0.0, 0.0, 1.0])),
    ];
    // The issue-time light fit also writes these for each visible body.
    let mut words = [(0, 0.0); 20];
    for (dst, (o, [r, g, b])) in words[..18].chunks_exact_mut(3).zip(fields) {
        dst.copy_from_slice(&[(o, r), (o + 4, g), (o + 8, b)]);
    }
    words[18] = (0x18, 1.0);
    words[19] = (0x1c, 1.0);
    words
}

/// `0x000d4080(esi = light, eax = sample, ecx = kind, push flags)`, `ret 4`.
/// `kind` is the owner definition's type word (`movsx`) or -1; `flags`
/// is pushed by `0x0003e306` but the function never reads it.
pub(crate) fn build(
    m: &mut dyn GuestMemory,
    fpu: Fpu,
    light: u32,
    sample: u32,
    kind: u32,
    flags: u32,
) -> Result<(), Error> {
    let _ = flags;
    let mut r = Run {
        m,
        f: Sse { mxcsr: fpu.mxcsr },
        x: X87::new(fpu.x87_control),
        control: fpu.x87_control,
    };
    r.build(light, sample, kind)
}

struct Run<'a> {
    m: &'a mut dyn GuestMemory,
    f: Sse,
    x: X87,
    control: u16,
}

impl Run<'_> {
    fn u32(&self, a: u32) -> Result<u32, Error> {
        Ok(self.m.u32(a)?)
    }
    fn u64(&self, a: u32) -> Result<u64, Error> {
        Ok(u64::from(self.u32(a)?) | u64::from(self.u32(a.wrapping_add(4))?) << 32)
    }
    fn vec3(&self, a: u32) -> Result<[u32; 3], Error> {
        Ok([
            self.u32(a)?,
            self.u32(a.wrapping_add(4))?,
            self.u32(a.wrapping_add(8))?,
        ])
    }
    fn set(&mut self, a: u32, v: u32) -> Result<(), Error> {
        Ok(self.m.set_u32(a, v)?)
    }
    fn set3(&mut self, a: u32, v: [u32; 3]) -> Result<(), Error> {
        for (i, w) in v.into_iter().enumerate() {
            self.set(a.wrapping_add(4 * i as u32), w)?;
        }
        Ok(())
    }
    fn add(&mut self, a: u32, b: u32) -> Result<u32, Error> {
        self.f.add(a, b)
    }
    fn sub(&mut self, a: u32, b: u32) -> Result<u32, Error> {
        self.f.sub(a, b)
    }
    fn mul(&mut self, a: u32, b: u32) -> Result<u32, Error> {
        self.f.mul(a, b)
    }
    fn div(&mut self, a: u32, b: u32) -> Result<u32, Error> {
        self.f.div(a, b)
    }
    /// `comiss a, b; ja`.
    fn above(&mut self, a: u32, b: u32) -> Result<bool, Error> {
        self.f.above(a, b)
    }
    fn clamp(&mut self, v: u32, lo: u32, hi: u32) -> Result<u32, Error> {
        self.f.clamp(v, lo, hi)
    }
    /// `0 - [a]` stored back, three words.
    fn negate3(&mut self, a: u32) -> Result<(), Error> {
        for i in 0..3 {
            let at = a.wrapping_add(4 * i);
            let v = self.sub(0, self.u32(at)?)?;
            self.set(at, v)?;
        }
        Ok(())
    }

    /// `fcomip st, st(1); fstp st(0)`, then `ja`.
    fn comip_above(&mut self) -> Result<bool, Error> {
        let flags = self.x.fcomip(1)?;
        self.x.fstp_st(0)?;
        Ok(flags & 0x41 == 0)
    }
    /// `fabs; fld [0x45dbdc]; fcomip st, st(1); fstp st(0)`: whether the
    /// least length is above `|st0|`, popping it.
    fn tiny(&mut self) -> Result<bool, Error> {
        self.x.unary(ABS)?;
        self.x.fld(self.u32(k::LEAST)?)?;
        self.comip_above()
    }
    /// `fld p2; fld p1; fld p0; fld st; fmul st, st(1); fld st(2);
    /// fmul st, st(3); faddp; fld st(3); fmul st, st(4); faddp; fsqrt;
    /// fstp st(3); fstp st; fstp st`: `sqrt((p0·p0 + p1·p1) + p2·p2)` left
    /// on the stack.
    fn length(&mut self, [p0, p1, p2]: [u32; 3]) -> Result<(), Error> {
        let x = &mut self.x;
        x.fld(p2)?;
        x.fld(p1)?;
        x.fld(p0)?;
        x.fld_st(0)?;
        x.arith_st(MUL, 1)?;
        x.fld_st(2)?;
        x.arith_st(MUL, 3)?;
        x.arith_reg(ADD, 1, 0, true)?;
        x.fld_st(3)?;
        x.arith_st(MUL, 4)?;
        x.arith_reg(ADD, 1, 0, true)?;
        x.unary(SQRT)?;
        x.fstp_st(3)?;
        x.fstp_st(0)?;
        x.fstp_st(0)
    }
    /// `fld a; fmul a; fld b; fmul b; faddp; fld c; fmul c; faddp; fsqrt`:
    /// `sqrt((a·a + b·b) + c·c)` left on the stack.
    fn squares(&mut self, [a, b, c]: [u32; 3]) -> Result<(), Error> {
        let x = &mut self.x;
        x.fld(a)?;
        x.fmul_m(a)?;
        x.fld(b)?;
        x.fmul_m(b)?;
        x.arith_reg(ADD, 1, 0, true)?;
        x.fld(c)?;
        x.fmul_m(c)?;
        x.arith_reg(ADD, 1, 0, true)?;
        x.unary(SQRT)
    }

    /// `0x00131bb0(eax = out, ecx = c)`: each byte `fild`'d (never
    /// negative, so the `jge` add of `[0x45dbb8]` never runs), times
    /// `[0x45dbb4]`, stored as f32.
    fn unpack(&mut self, c: u32) -> Result<[u32; 3], Error> {
        let scale = self.u32(k::INV_255)?;
        let mut out = [0; 3];
        for (lane, shift) in out.iter_mut().zip([16, 8, 0]) {
            self.x.fild(((c >> shift) & 0xff) as i32)?;
            self.x.fmul_m(scale)?;
            *lane = self.x.fstp_m32()?;
        }
        Ok(out)
    }

    /// `0x00030bf0(eax = v)`: `v` to unit length by its rounded length; a
    /// vector whose unrounded length is below `[0x45dbdc]` stays.
    fn normalise(&mut self, at: u32) -> Result<(), Error> {
        self.length(self.vec3(at)?)?;
        let length = self.x.fst_m32()?;
        if self.tiny()? {
            return Ok(());
        }
        let inv = self.div(self.u32(k::ONE)?, length)?;
        let v0 = self.mul(self.u32(at)?, inv)?;
        self.set(at, v0)?;
        let v1 = self.mul(inv, self.u32(at.wrapping_add(4))?)?;
        let v2 = self.mul(inv, self.u32(at.wrapping_add(8))?)?;
        self.set(at.wrapping_add(4), v1)?;
        self.set(at.wrapping_add(8), v2)
    }

    /// `0x00117c80`'s planar length: `sqrt(x·x + y·y)` of `out`'s first
    /// two words, stored (`fst`) and left on the stack.
    fn planar(&mut self, out: u32) -> Result<u32, Error> {
        let [v0, v1, _] = self.vec3(out)?;
        let x = &mut self.x;
        x.fld(v1)?;
        x.fld(v0)?;
        x.fld_st(1)?;
        x.arith_reg(MUL, 2, 0, true)?;
        x.fld_st(0)?;
        x.arith_st(MUL, 1)?;
        x.arith_reg(ADD, 2, 0, true)?;
        x.fxch(1)?;
        x.unary(SQRT)?;
        x.fstp_st(1)?;
        x.fst_m32()
    }

    /// `0x00117c80(eax = out, ecx = dir, push angle)`, `ret 4`: `dir`
    /// copied to `out`; a `z` steeper than `cos(angle)` set to it (signed
    /// as `z`); the `x, y` part renormalised (`1, 0` when both are below
    /// `[0x45dc7c]` or it has no length) and scaled to `sqrt(1 - z·z)`.
    fn cone(&mut self, out: u32, dir: [u32; 3], angle: u32) -> Result<(), Error> {
        self.x.fld(angle)?;
        self.x.fcos()?;
        let cos = self.x.fstp_m32()?;
        self.set3(out, dir)?;
        self.x.fld(dir[2])?;
        self.x.unary(ABS)?;
        self.x.fld(cos)?;
        self.x.fxch(1)?;
        if self.comip_above()? {
            let z = if self.above(0, dir[2])? {
                self.sub(0, cos)?
            } else {
                cos
            };
            self.set(out.wrapping_add(8), z)?;
        }
        let one = self.u32(k::ONE)?;
        let floor = self.u32(k::CONE_FLOOR)?;
        self.x.fld(self.u32(out)?)?;
        self.x.unary(ABS)?;
        self.x.fld(floor)?;
        let mut flat = false;
        if self.comip_above()? {
            self.x.fld(self.u32(out.wrapping_add(4))?)?;
            self.x.unary(ABS)?;
            self.x.fld(floor)?;
            flat = self.comip_above()?;
        }
        if !flat {
            let mut length = self.planar(out)?;
            if self.tiny()? {
                length = 0;
            } else {
                let inv = self.div(one, length)?;
                for i in 0..2 {
                    let at = out.wrapping_add(4 * i);
                    let v = self.mul(self.u32(at)?, inv)?;
                    self.set(at, v)?;
                }
            }
            self.x.fld(length)?;
            flat = self.tiny()?;
        }
        if flat {
            self.set(out, one)?;
            self.set(out.wrapping_add(4), 0)?;
        }
        let length = self.planar(out)?;
        if !self.tiny()? {
            let inv = self.div(one, length)?;
            for i in 0..2 {
                let at = out.wrapping_add(4 * i);
                let v = self.mul(self.u32(at)?, inv)?;
                self.set(at, v)?;
            }
        }
        let z = self.u32(out.wrapping_add(8))?;
        let x = &mut self.x;
        x.fld(z)?;
        x.fld_st(0)?;
        x.arith_reg(MUL, 1, 0, true)?;
        x.arith_m(SUBR, one)?;
        x.unary(SQRT)?;
        x.fld_st(0)?;
        x.fmul_m(self.m.u32(out)?)?;
        let v0 = x.fstp_m32()?;
        self.set(out, v0)?;
        self.x.fmul_m(self.u32(out.wrapping_add(4))?)?;
        let v1 = self.x.fstp_m32()?;
        self.set(out.wrapping_add(4), v1)
    }

    /// `0x0013b390` with EDI `reference` at `x` and range 1, then the
    /// clamped lerp `0x000d3e4b` and its three twins make when the
    /// function's byte `+1` has no high bits: `lo + (hi - lo)·clamp(v)`
    /// with `lo`, `hi` the blob's `+4`, `+8`.
    fn function(&mut self, reference: u32, x: u32) -> Result<u32, Error> {
        let v = crate::function_eval::evaluate(
            &*self.m,
            &mut self.f,
            self.control,
            reference,
            x,
            ONE_BITS,
        )?;
        let blob = self.u32(reference.wrapping_add(4))?;
        if self.m.u8(blob.wrapping_add(1))? & 0xf0 != 0 {
            return Ok(v);
        }
        let lo = self.u32(blob.wrapping_add(4))?;
        let hi = self.u32(blob.wrapping_add(8))?;
        let one = self.u32(k::ONE)?;
        let v = self.clamp(v, 0, one)?;
        let span = self.sub(hi, lo)?;
        let span = self.mul(span, v)?;
        self.add(span, lo)
    }

    /// The rotation `0x000d3b99..0x000d3c9a`: `c` turned about `[AXIS]` by
    /// `degrees · [0x45dc54]` (Rodrigues, the cosine and sine rounded to
    /// f32). Returns nothing; `c` is updated in place.
    fn turn_entry(&mut self, c: u32, degrees: u32) -> Result<(), Error> {
        self.x.fld(degrees)?;
        self.x.fmul_m(self.u32(k::DEGREES)?)?;
        let ax = self.u32(AXIS)?;
        let r = |s: &Self, o: u32| s.u32(ax.wrapping_add(o));
        let cc = |s: &Self, o: u32| s.u32(c.wrapping_add(o));
        let mut x0 = self.mul(r(self, 8)?, cc(self, 8)?)?;
        self.x.fld_st(0)?;
        self.x.fsin()?;
        let mut x1 = self.mul(cc(self, 4)?, r(self, 4)?)?;
        let mut x2 = self.mul(r(self, 8)?, cc(self, 0)?)?;
        let mut x4 = self.mul(cc(self, 4)?, r(self, 0)?)?;
        x0 = self.add(x0, x1)?;
        x1 = self.mul(r(self, 0)?, cc(self, 0)?)?;
        x0 = self.add(x0, x1)?;
        let one = self.u32(k::ONE)?;
        let s = self.x.fstp_m32()?;
        self.x.fcos()?;
        let x3 = self.x.fstp_m32()?;
        x1 = self.sub(one, x3)?;
        x0 = self.mul(x0, x1)?;
        x1 = self.mul(r(self, 0)?, cc(self, 8)?)?;
        x1 = self.sub(x1, x2)?;
        x2 = self.mul(r(self, 4)?, cc(self, 0)?)?;
        x2 = self.sub(x2, x4)?;
        let mut x6 = self.mul(x0, r(self, 0)?)?;
        x4 = self.mul(x3, cc(self, 0)?)?;
        x6 = self.add(x6, x4)?;
        x4 = r(self, 4)?;
        let mut x7 = self.mul(cc(self, 4)?, r(self, 8)?)?;
        x4 = self.mul(x4, cc(self, 8)?)?;
        x7 = self.sub(x7, x4)?;
        x7 = self.mul(x7, s)?;
        x6 = self.sub(x6, x7)?;
        x7 = cc(self, 4)?;
        self.set(c, x6)?;
        x6 = r(self, 4)?;
        x1 = self.mul(x1, s)?;
        x6 = self.mul(x6, x0)?;
        x7 = self.mul(x7, x3)?;
        let x3 = self.mul(x3, cc(self, 8)?)?;
        x6 = self.add(x6, x7)?;
        x6 = self.sub(x6, x1)?;
        self.set(c.wrapping_add(4), x6)?;
        x1 = r(self, 8)?;
        x1 = self.mul(x1, x0)?;
        x1 = self.add(x1, x3)?;
        x2 = self.mul(x2, s)?;
        x1 = self.sub(x1, x2)?;
        self.set(c.wrapping_add(8), x1)
    }

    /// The rotation `0x000d4413..0x000d4515`: [`Self::turn_entry`]'s, its
    /// products and sums in the default arm's order.
    fn turn_default(&mut self, c: u32, degrees: u32) -> Result<(), Error> {
        self.x.fld(degrees)?;
        self.x.fmul_m(self.u32(k::DEGREES)?)?;
        let ax = self.u32(AXIS)?;
        let r = |s: &Self, o: u32| s.u32(ax.wrapping_add(o));
        let cc = |s: &Self, o: u32| s.u32(c.wrapping_add(o));
        let mut x0 = self.mul(r(self, 8)?, cc(self, 8)?)?;
        self.x.fld_st(0)?;
        let mut x1 = r(self, 0)?;
        self.x.fsin()?;
        x1 = self.mul(x1, cc(self, 0)?)?;
        let mut x2 = self.mul(r(self, 8)?, cc(self, 0)?)?;
        let mut x5 = self.mul(r(self, 0)?, cc(self, 4)?)?;
        let mut x7 = self.mul(r(self, 8)?, cc(self, 4)?)?;
        x0 = self.add(x0, x1)?;
        x1 = self.mul(cc(self, 4)?, r(self, 4)?)?;
        x0 = self.add(x0, x1)?;
        x1 = self.mul(r(self, 0)?, cc(self, 8)?)?;
        x1 = self.sub(x1, x2)?;
        x2 = self.mul(cc(self, 0)?, r(self, 4)?)?;
        x2 = self.sub(x2, x5)?;
        x5 = cc(self, 0)?;
        let s = self.x.fstp_m32()?;
        self.x.fcos()?;
        let x3 = self.x.fstp_m32()?;
        let one = self.u32(k::ONE)?;
        let mut x6 = self.sub(one, x3)?;
        x0 = self.mul(x0, x6)?;
        x6 = r(self, 0)?;
        x5 = self.mul(x5, x3)?;
        x6 = self.mul(x6, x0)?;
        x6 = self.add(x6, x5)?;
        x5 = self.mul(cc(self, 8)?, r(self, 4)?)?;
        x7 = self.sub(x7, x5)?;
        x7 = self.mul(x7, s)?;
        x6 = self.sub(x6, x7)?;
        self.set(c, x6)?;
        x6 = self.mul(x0, r(self, 4)?)?;
        x1 = self.mul(x1, s)?;
        x7 = self.mul(x3, cc(self, 4)?)?;
        x6 = self.add(x6, x7)?;
        x6 = self.sub(x6, x1)?;
        self.set(c.wrapping_add(4), x6)?;
        x1 = r(self, 8)?;
        x1 = self.mul(x1, x0)?;
        x0 = self.mul(cc(self, 8)?, x3)?;
        x1 = self.add(x1, x0)?;
        x2 = self.mul(x2, s)?;
        x1 = self.sub(x1, x2)?;
        self.set(c.wrapping_add(8), x1)
    }

    /// `0x000d37f0(eax = tag, ecx = kind, edx = sample, push light, &a,
    /// &b)`, `ret 0xc`: AL, whether an entry matched. `a` and `b` are the
    /// sample's two colours unpacked (`0x000d4080`'s locals `+0x40` and
    /// `+0x34`).
    fn entry(
        &mut self,
        tag: u32,
        kind: u32,
        sample: u32,
        light: u32,
        a: [u32; 3],
        b: [u32; 3],
    ) -> Result<bool, Error> {
        let count = self.u32(tag)? as i32;
        if count <= 0 {
            return Ok(false);
        }
        let bit = 1u32.wrapping_shl(kind.wrapping_add(1));
        let mut at = self.u32(tag.wrapping_add(4))?;
        let mut entry = 0;
        for _ in 0..count {
            let flags = self.u32(at)?;
            if bit & flags != 0 || flags & 1 != 0 {
                entry = at;
            }
            at = at.wrapping_add(0x90);
        }
        if entry == 0 {
            return Ok(false);
        }
        let e = |s: &Self, o: u32| s.u32(entry.wrapping_add(o));
        let one = self.u32(k::ONE)?;
        let half = self.u32(k::HALF)?;
        let add = e(self, 4)?;
        self.length(self.vec3(sample)?)?;
        let distance = self.x.fst_m32()?;
        let d = self.x.fstp_m32()?;
        self.set(light.wrapping_add(0x18), d)?;
        let mut v = self.vec3(sample)?;
        self.squares([v[2], v[1], v[0]])?;
        let n = self.x.fst_m32()?;
        if !self.tiny()? {
            let inv = self.div(one, n)?;
            v[0] = self.mul(inv, v[0])?;
            v[1] = self.mul(v[1], inv)?;
            v[2] = self.mul(v[2], inv)?;
        }
        let c = [
            self.add(b[0], add)?,
            self.add(b[1], add)?,
            self.add(b[2], add)?,
        ];
        let p = [
            self.clamp(c[0], e(self, 0x8)?, e(self, 0x14)?)?,
            self.clamp(c[1], e(self, 0xc)?, e(self, 0x18)?)?,
            self.clamp(c[2], e(self, 0x10)?, e(self, 0x1c)?)?,
        ];
        self.set3(light.wrapping_add(0x20), p)?;
        let angle = self.mul(e(self, 0x20)?, self.u32(k::DEGREES)?)?;
        self.cone(light.wrapping_add(0x2c), v, angle)?;
        self.negate3(light.wrapping_add(0x2c))?;
        let d2 = self.mul(distance, distance)?;
        let q = [
            self.clamp(c[0], e(self, 0x2c)?, e(self, 0x38)?)?,
            self.clamp(c[1], e(self, 0x30)?, e(self, 0x3c)?)?,
            self.clamp(c[2], e(self, 0x34)?, e(self, 0x40)?)?,
        ];
        let a = [
            self.clamp(a[0], e(self, 0x44)?, e(self, 0x50)?)?,
            self.clamp(a[1], e(self, 0x48)?, e(self, 0x54)?)?,
            self.clamp(a[2], e(self, 0x4c)?, e(self, 0x58)?)?,
        ];
        // 0x000d3aee: the cone colour faded in by the squared distance.
        let mut x7 = self.u32(light.wrapping_add(0x20))?;
        let mut x3 = self.mul(a[1], q[1])?;
        let mut x2 = self.mul(a[2], q[2])?;
        let mut x1 = self.mul(a[0], q[0])?;
        x1 = self.mul(x1, d2)?;
        let w = self.sub(one, d2)?;
        x1 = self.mul(x1, half)?;
        x7 = self.mul(x7, w)?;
        let s = self.add(x1, x7)?;
        self.set(light.wrapping_add(0x38), s)?;
        let t = self.mul(self.u32(light.wrapping_add(0x24))?, w)?;
        x3 = self.mul(x3, d2)?;
        x2 = self.mul(x2, d2)?;
        x3 = self.mul(x3, half)?;
        let s = self.add(t, x3)?;
        self.set(light.wrapping_add(0x3c), s)?;
        let t = self.mul(self.u32(light.wrapping_add(0x28))?, w)?;
        x2 = self.mul(x2, half)?;
        let s = self.add(t, x2)?;
        self.set(light.wrapping_add(0x40), s)?;
        let cone = self.vec3(light.wrapping_add(0x2c))?;
        self.set3(light.wrapping_add(0x44), cone)?;
        self.negate3(light.wrapping_add(0x44))?;
        self.turn_entry(light.wrapping_add(0x44), e(self, 0x5c)?)?;
        let s = self.clamp(c[0], e(self, 0x68)?, e(self, 0x74)?)?;
        self.set(light, s)?;
        let s = self.clamp(c[1], e(self, 0x6c)?, e(self, 0x78)?)?;
        self.set(light.wrapping_add(4), s)?;
        let s = self.clamp(c[2], e(self, 0x70)?, e(self, 0x7c)?)?;
        self.set(light.wrapping_add(8), s)?;
        let toward = [self.sub(0, v[0])?, self.sub(0, v[1])?, self.sub(0, v[2])?];
        self.set3(light.wrapping_add(0xc), toward)?;
        let ceiling = self.u32(k::Z_CEILING)?;
        if self.above(toward[2], ceiling)? {
            let z = self.clamp(toward[2], self.u32(k::Z_FLOOR)?, ceiling)?;
            self.set(light.wrapping_add(0x14), z)?;
            let at = light.wrapping_add(0xc);
            self.length(self.vec3(at)?)?;
            let n = self.x.fst_m32()?;
            if !self.tiny()? {
                let inv = self.div(one, n)?;
                let v0 = self.mul(self.u32(at)?, inv)?;
                self.set(at, v0)?;
                let v1 = self.mul(inv, self.u32(at.wrapping_add(4))?)?;
                let v2 = self.mul(inv, self.u32(at.wrapping_add(8))?)?;
                self.set(at.wrapping_add(4), v1)?;
                self.set(at.wrapping_add(8), v2)?;
            }
        }
        // 0x000d3dde: the grey of `b`, clamped, is the first function's input.
        let mut g = self.mul(b[2], self.u32(k::GREY_B)?)?;
        let t = self.mul(b[1], self.u32(k::GREY_G)?)?;
        g = self.add(g, t)?;
        let t = self.mul(b[0], self.u32(k::GREY_R)?)?;
        g = self.add(g, t)?;
        g = self.mul(g, half)?;
        let g = self.clamp(g, 0, one)?;
        let r1 = self.function(entry.wrapping_add(0x88), g)?;
        self.set(light.wrapping_add(0x1c), r1)?;
        let r2 = self.function(entry.wrapping_add(0x24), distance)?;
        let r3 = self.function(entry.wrapping_add(0x60), distance)?;
        for i in 0..3 {
            let at = light.wrapping_add(0x20 + 4 * i);
            let v = self.u32(at)?;
            let v = if i == 0 {
                self.mul(r2, v)?
            } else {
                self.mul(v, r2)?
            };
            self.set(at, v)?;
        }
        for i in 0..3 {
            let at = light.wrapping_add(0x38 + 4 * i);
            let v = self.u32(at)?;
            let v = if i == 0 {
                self.mul(r3, v)?
            } else {
                self.mul(v, r3)?
            };
            self.set(at, v)?;
        }
        let t = self.mul(distance, self.u32(k::FADE)?)?;
        let t = self.add(t, self.u32(k::FADE_BASE)?)?;
        let fade = self.sub(one, t)?;
        let mut l = self.mul(c[2], self.u32(k::LUM_B)?)?;
        let t = self.mul(c[1], self.u32(k::LUM_G)?)?;
        l = self.add(l, t)?;
        let t = self.mul(c[0], self.u32(k::LUM_R)?)?;
        l = self.add(l, t)?;
        let r4 = self.function(entry.wrapping_add(0x80), l)?;
        let gain = self.mul(r4, fade)?;
        let gain = self.mul(gain, self.u32(k::ENTRY_SCALE)?)?;
        for i in 0..3 {
            let at = light.wrapping_add(4 * i);
            let v = self.mul(self.u32(at)?, gain)?;
            self.set(at, v)?;
        }
        Ok(true)
    }

    /// `fld v; fld qword lo; fcomip; fstp` and the `hi` twin, as
    /// `0x000d4218..0x000d4276` clamp a colour channel: `lo` if `lo > v`,
    /// else `hi` if `v > hi`, else `v`, compared at 80 bits, stored f32.
    fn clamp64(&mut self, v: u32) -> Result<u32, Error> {
        let lo = self.u64(k::COLOUR_LO)?;
        let hi = self.u64(k::COLOUR_HI)?;
        self.x.fld(v)?;
        self.x.fld_m64(lo)?;
        if self.comip_above()? {
            self.x.fld_m64(lo)?;
        } else {
            self.x.fld_m64(hi)?;
            self.x.fld(v)?;
            if self.comip_above()? {
                self.x.fld_m64(hi)?;
            } else {
                self.x.fld(v)?;
            }
        }
        self.x.fstp_m32()
    }

    fn build(&mut self, light: u32, sample: u32, kind: u32) -> Result<(), Error> {
        let one = self.u32(k::ONE)?;
        let half = self.u32(k::HALF)?;
        self.length(self.vec3(sample)?)?;
        let l = self.x.fstp_m32()?;
        let small = matches!(kind, 0..=2);
        let mut v = self.vec3(sample)?;
        self.squares([v[0], v[2], v[1]])?;
        let n = self.x.fst_m32()?;
        let n = if self.tiny()? {
            0
        } else {
            let inv = self.div(one, n)?;
            v[0] = self.mul(inv, v[0])?;
            v[1] = self.mul(v[1], inv)?;
            v[2] = self.mul(v[2], inv)?;
            n
        };
        self.set(light.wrapping_add(0x18), n)?;
        let a = self.unpack(self.u32(sample.wrapping_add(0xc))?)?;
        let b = self.unpack(self.u32(sample.wrapping_add(0x10))?)?;
        let mut datum = self.u32(self.u32(STRUCTURE)?.wrapping_add(0x33c))?;
        if datum == NONE {
            datum = self.u32(self.u32(SCENARIO)?.wrapping_add(0x184))?;
        }
        let tag = self.u32(self.u32(TAGS)?.wrapping_add(((datum & 0xffff) << 4) + 8))?;
        if halo1_level(&*self.m) {
            // The default arm's other fields (`+0xc..+0x1c`), then Halo 1's
            // colours and directions over it.
            self.default_light(light, v, l, small, a, b, one, half)?;
            let h = halo1(self.vec3(sample)?.map(f32::from_bits), a.map(f32::from_bits), b.map(f32::from_bits));
            self.set3(light, h.ambient.map(f32::to_bits))?;
            self.set3(light.wrapping_add(0x20), h.primary.map(f32::to_bits))?;
            if let Some(d) = h.primary_direction {
                self.set3(light.wrapping_add(0x2c), d.map(f32::to_bits))?;
            }
            self.set3(light.wrapping_add(0x38), h.secondary.map(f32::to_bits))?;
            self.set3(light.wrapping_add(0x44), h.secondary_direction.map(f32::to_bits))?;
        } else if tag == 0 || !self.entry(tag, kind, sample, light, a, b)? {
            self.default_light(light, v, l, small, a, b, one, half)?;
        }
        // 0x000d4691: every channel into 0..1.
        for o in [0x20, 0x24, 0x28, 0x38, 0x3c, 0x40, 0, 4, 8] {
            let at = light.wrapping_add(o);
            let c = self.clamp(self.u32(at)?, 0, one)?;
            self.set(at, c)?;
        }
        Ok(())
    }

    /// `0x000d41cf..0x000d4687`: the light when no tag entry matched.
    #[allow(clippy::too_many_arguments)]
    fn default_light(
        &mut self,
        light: u32,
        v: [u32; 3],
        l: u32,
        small: bool,
        a: [u32; 3],
        b: [u32; 3],
        one: u32,
        half: u32,
    ) -> Result<(), Error> {
        let at = |o: u32| light.wrapping_add(o);
        self.set3(at(0x20), b)?;
        self.cone(at(0x2c), v, self.u32(CONE)?)?;
        self.negate3(at(0x2c))?;
        let l2 = self.mul(l, l)?;
        let a = [
            self.clamp64(a[0])?,
            self.clamp64(a[1])?,
            self.clamp64(a[2])?,
        ];
        let x0 = self.mul(b[0], a[0])?;
        let x0 = self.mul(x0, half)?;
        let mut x3 = self.clamp(x0, 0, one)?;
        let x0 = self.mul(b[1], a[1])?;
        let x0 = self.mul(x0, half)?;
        self.set(at(0x38), x3)?;
        let mut x1 = self.clamp(x0, 0, one)?;
        let x0 = self.mul(b[2], a[2])?;
        let x0 = self.mul(x0, half)?;
        self.set(at(0x3c), x1)?;
        let x0 = self.clamp(x0, 0, one)?;
        if !self.above(x3, 0)? {
            x3 = 0;
        }
        self.set(at(0x40), x0)?;
        if !self.above(x1, 0)? {
            x1 = 0;
        }
        self.set(at(0x38), x3)?;
        let mut x2 = if self.above(x0, 0)? { x0 } else { 0 };
        self.set(at(0x3c), x1)?;
        // 0x000d4392: faded in by the squared length.
        x1 = self.mul(x1, l2)?;
        x3 = self.mul(x3, l2)?;
        let w = self.sub(one, l2)?;
        let x7 = self.mul(w, self.u32(at(0x20))?)?;
        let x7 = self.add(x7, x3)?;
        self.set(at(0x38), x7)?;
        let t = self.mul(self.u32(at(0x24))?, w)?;
        let t = self.add(t, x1)?;
        self.set(at(0x3c), t)?;
        let t = self.mul(self.u32(at(0x28))?, w)?;
        x2 = self.mul(x2, l2)?;
        let t = self.add(t, x2)?;
        self.set(at(0x40), t)?;
        let cone = self.vec3(at(0x2c))?;
        self.set3(at(0x44), cone)?;
        self.negate3(at(0x44))?;
        self.turn_default(at(0x44), self.u32(TURN)?)?;
        self.set3(light, b)?;
        let toward = [self.sub(0, v[0])?, self.sub(0, v[1])?, self.sub(0, v[2])?];
        self.set3(at(0xc), toward)?;
        let z = self.mul(self.u32(at(0x14))?, half)?;
        self.set(at(0x14), z)?;
        self.normalise(at(0xc))?;
        // 0x000d4564: brightness by the colour's luminance and the kind.
        let mut lum = self.mul(b[2], self.u32(k::LUM_B)?)?;
        let t = self.mul(b[1], self.u32(k::LUM_G)?)?;
        let base = self.u32(if small { k::SMALL_KIND } else { k::OTHER_KIND })?;
        lum = self.add(lum, t)?;
        let t = self.mul(b[0], self.u32(k::LUM_R)?)?;
        lum = self.add(lum, t)?;
        let x5 = self.mul(l, self.u32(k::FADE)?)?;
        let x5 = self.add(x5, self.u32(k::FADE_BASE)?)?;
        let spread = self.mul(l, self.u32(k::SPREAD)?)?;
        let fade = self.sub(one, x5)?;
        let kind_base = self.u32(k::KIND_BASE)?;
        let g = self.sub(base, kind_base)?;
        let g = self.mul(g, lum)?;
        let g = self.add(g, kind_base)?;
        let gain = self.mul(fade, g)?;
        let balance = self.u32(k::BALANCE)?;
        for o in [0, 4, 8] {
            let v = self.mul(self.u32(at(o))?, gain)?;
            self.set(at(o), v)?;
        }
        let up = self.add(spread, balance)?;
        for o in [0x20, 0x24, 0x28] {
            let v = self.u32(at(o))?;
            let v = if o == 0x20 {
                self.mul(up, v)?
            } else {
                self.mul(v, up)?
            };
            self.set(at(o), v)?;
        }
        let down = self.sub(balance, spread)?;
        for o in [0x38, 0x3c, 0x40] {
            let v = self.mul(self.u32(at(o))?, down)?;
            self.set(at(o), v)?;
        }
        self.set(at(0x1c), one)
    }
}

#[cfg(test)]
mod tests;
