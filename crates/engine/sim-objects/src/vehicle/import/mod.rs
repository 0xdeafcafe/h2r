//! `f6d10 (object: stack 0, name: stack 1, value out: stack 2, active out:
//! stack 3) -> al`; `ret 10`: the `vehi` level's function import (slot
//! `+4c` of the descriptor), as retail computes it, transcribed from `h2 disasm`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Type function imports").
//!
//! A binary search on the name (signed compares against the string IDs in
//! the instruction bytes, read from the loaded image; five pairs reached by
//! `sub edi` chains, `tree`) picks one case (`cases`, `ratios`). Most
//! values are a ratio `f78b0 (x, y)` (a guest call: `x / y` when `|y|` is
//! above a floor, else zero) of a speed-like quantity (the length `24590`
//! leaves in `st(0)`, a body float's magnitude, or an x87 dot product of
//! body vectors) over a definition limit (a field, or `f78e0`'s by index).
//! A value is clamped to `[0, 1]` (`f785a`) unless its case skips the clamp,
//! stored at `[stack 2]`, and "value above zero, or `bl`" (`bl` set only by
//! the `f709b` names' gate) stored at `[stack 3]`; `eax` is 1. An unknown
//! name stores nothing and answers the tag table pointer with `al` 0.
//!
//! **Frame.** `E` is the entry `ESP`. Retail lowers `ESP` by `18`, pushes
//! `ebx`, `ebp`, `esi`, `edi` (`E-1c`..`E-28`; [`FRAME_BYTES`]), keeps three
//! floats at `E-18`..`E-10` (a cross product; `11d580`'s output at `E-18`)
//! and reuses the object's and the name's argument slots (`E+4`, `E+8`) as
//! scratch floats once read. The kernel writes the same words. Each guest
//! call is made at the `ESP` retail's call gives: below `E-28`, and below
//! the words retail pushed for a later call (`W::push`), each written
//! where retail pushes it. `xmm1` (when retail's is known) and `xmm2` (zero)
//! go with each call as retail holds them, and `xmm3` on the two calls made
//! while it holds the first of two ratios.
//!
//! The float arithmetic is scalar SSE in retail's operand order ([`Sse`]);
//! the x87 steps run on the `x87` model (`fpu`). A step the model does
//! not take logs a gap once and answers `al` 0.

mod cases;
mod fpu;
mod ratios;
mod tree;

use guest_layout::Datum;
use guest_layout::entry::{GuestCall, Regs};

use crate::callout::Callout;
use crate::sse::Sse;
use crate::fields::KIND_PART;
use crate::object_core::ObjectCore;
use crate::vehicle::VehiclePart;
use sim_tags::generated::layout::Vehi;

/// The offsets in the body the kernel reads: the object's vectors and the
/// vehicle part's fields.
pub(super) mod at_body {
    use super::{KIND_PART, ObjectCore, VehiclePart};

    const fn part(offset: u32) -> u32 {
        KIND_PART + offset
    }
    const fn triple(at: u32) -> [u32; 3] {
        [at, at + 4, at + 8]
    }

    pub const BODY_FLAGS: u32 = ObjectCore::BODY_FLAGS.offset;
    pub const FORWARD: [u32; 3] = triple(ObjectCore::FORWARD.offset);
    pub const UP: [u32; 3] = triple(ObjectCore::UP.offset);
    pub const VELOCITY: [u32; 3] = triple(ObjectCore::VELOCITY.offset);
    pub const MODE: u32 = part(VehiclePart::MODE.offset);
    pub const PULL: u32 = part(VehiclePart::PULL.offset);
    pub const STATE: u32 = part(VehiclePart::STATE.offset);
    pub const BLEND_COUNT: u32 = part(VehiclePart::BLEND_COUNT.offset);
    pub const IMPORT_ACTIVE: u32 = part(VehiclePart::IMPORT_ACTIVE.offset);
    pub const SPEED: u32 = part(VehiclePart::SPEED.offset);
    pub const INPUT_358: u32 = part(VehiclePart::INPUT_358.offset);
    pub const STEER: u32 = part(VehiclePart::STEER.offset);
    pub const FRONT_WHEEL_TRAVEL: u32 = part(VehiclePart::FRONT_WHEEL_TRAVEL.offset);
    /// The left and right treads' travel.
    pub const TREADS: [u32; 2] = [part(VehiclePart::TREADS.offset), part(VehiclePart::TREADS.offset) + 4];
    pub const INPUT_370: u32 = part(VehiclePart::INPUT_370.offset);
    pub const INPUT_374: u32 = part(VehiclePart::INPUT_374.offset);
    pub const INPUT_378: u32 = part(VehiclePart::INPUT_378.offset);
    pub const GEAR: u32 = part(VehiclePart::GEAR.offset);
    pub const FLAGGED_SPEED: u32 = part(VehiclePart::FLAGGED_SPEED.offset);
    pub const FLAGGED_VECTOR: u32 = part(VehiclePart::FLAGGED_VECTOR.offset);
    pub const CONTACT_MEAN: u32 = part(VehiclePart::CONTACT_MEAN.offset);
}

/// The offsets in the vehicle definition the kernel reads.
pub(super) mod at_def {
    use super::Vehi;

    pub const VEHICLE_TYPE: u32 = Vehi::VEHICLE_TYPE.offset;
    pub const FORWARD_SPEED: u32 = Vehi::MAXIMUM_FORWARD_SPEED.offset;
    pub const REVERSE_SPEED: u32 = Vehi::MAXIMUM_REVERSE_SPEED.offset;
    pub const LEFT_TURN: u32 = Vehi::MAXIMUM_LEFT_TURN.offset;
    pub const RIGHT_TURN: u32 = Vehi::MAXIMUM_RIGHT_TURN.offset;
    pub const WHEEL_CIRCUMFERENCE: u32 = Vehi::WHEEL_CIRCUMFERENCE.offset;
    pub const LEFT_SLIDE: u32 = Vehi::MAXIMUM_LEFT_SLIDE.offset;
    pub const RIGHT_SLIDE: u32 = Vehi::MAXIMUM_RIGHT_SLIDE.offset;
    pub const ENGINE_MAXIMUM_ANGULAR_VELOCITY: u32 = Vehi::ENGINE_MAXIMUM_ANGULAR_VELOCITY.offset;
}

pub use fpu::{CONTROL_WORD, Refused, Step};
use fpu::X;

/// The guest functions the kernel calls.
pub mod call {
    /// `UNIT_IMPORT_FRACTION`: `(unit: eax) -> xmm0`; `ret`.
    pub const FRACTION: u32 = 0x000d_1210;
    /// `VEHICLE_IMPORT_HOLD`: `(vehicle: eax) -> eax` (0 or 1); `ret`.
    pub const HOLD: u32 = 0x000f_5d70;
    /// `UNIT_STATE_TEST`: `(unit: eax, state: ecx) -> eax` (0 or 1); `ret`.
    pub const STATE: u32 = 0x000e_6fe0;
    /// `VEHICLE_IMPORT_LIMIT`: a limit of the object's definition by index
    /// `(object: eax, index: stack 0) -> xmm0`; `ret 4`.
    pub const LIMIT: u32 = 0x000f_78e0;
    /// `VEHICLE_IMPORT_RATIO`: `(x: stack 0, y: stack 1) -> xmm0`; `ret 8`.
    /// Leaves `eax`, `ecx`, `xmm1`..`xmm3`.
    pub const RATIO: u32 = 0x000f_78b0;
    /// `VECTOR_LENGTH_3D`: `(vector: eax) -> st(0)`; `ret`.
    pub const LENGTH: u32 = 0x0002_4590;
    /// `VEHICLE_IMPORT_FLAG`: a flag word's bit `(bit: ecx, word: stack 0)
    /// -> al`; `ret 4`.
    pub const FLAG: u32 = 0x000f_8070;
    /// `VECTOR_ACROSS_AXIS`: the part of `vector` across `axis`, `(out: esi,
    /// vector: edx, axis: ecx)`; `ret`. Writes `xmm0` and `xmm1`.
    pub const ACROSS: u32 = 0x0011_d580;
}

/// The guest functions [`vehicle_import`] calls, in a call list.
pub const GUEST_CALLS: &[u32] =
    &[call::RATIO, call::FLAG, call::LIMIT, call::LENGTH, call::FRACTION, call::HOLD, call::STATE, call::ACROSS];

/// The image's globals and constants the kernel reads.
pub mod addr {
    /// The tag entries global; `10`-byte entries, the definition at `+8`.
    pub const TAGS: u32 = guest_layout::points::TAG_ENTRIES.base;
    /// One (f32).
    pub const ONE: u32 = 0x0045_dbc0;
    /// `[45dbbc]`: the mean's factor (f32).
    pub const HALF: u32 = 0x0045_dbbc;
    /// `[45dc54]`: the scale of definition `+204` and `+208` (f32).
    pub const SPEED_SCALE: u32 = 0x0045_dc54;
    /// `[45dc5c]`: the blend weight's step per count of body `+34c` (f32).
    pub const BLEND_SCALE: u32 = 0x0045_dc5c;
    /// `[45dc70]`: the floor `f7380` tests `|definition +1f8|` against (f32).
    pub const FLOOR: u32 = 0x0045_dc70;
    /// `[4407b8]`: the offset `f77ae` subtracts (f32).
    pub const OFFSET: u32 = 0x0044_07b8;
    /// The imm32 of `push imm32` at `f75fb`: the limit of `f75e5`'s ratio.
    pub const PUSH_F75FB: u32 = 0x000f_75fc;
    /// The imm32 of `push imm32` at `f77ae`: the limit of that case's ratio.
    pub const PUSH_F77AE: u32 = 0x000f_77af;
}

/// The string IDs the name is compared with: the imm32 of each `cmp edi,
/// imm32` or `sub edi, imm32`, two bytes into the instruction at the
/// address in its name, and the imm8 of each `sub edi, imm8`.
pub mod name {
    pub const F6D4F: u32 = 0x000f_6d51;
    pub const F6D64: u32 = 0x000f_6d66;
    pub const F6D76: u32 = 0x000f_6d78;
    pub const F6D88: u32 = 0x000f_6d8a;
    pub const F6D92: u32 = 0x000f_6d94;
    pub const F6D9A: u32 = 0x000f_6d9c;
    pub const F6E01: u32 = 0x000f_6e03;
    pub const F6E09: u32 = 0x000f_6e0b;
    pub const F6E56: u32 = 0x000f_6e58;
    pub const F6EEA: u32 = 0x000f_6eec;
    pub const F6F57: u32 = 0x000f_6f59;
    pub const F6F69: u32 = 0x000f_6f6b;
    pub const F6F7B: u32 = 0x000f_6f7d;
    pub const F6F87: u32 = 0x000f_6f89;
    pub const F708F: u32 = 0x000f_7091;
    /// The gate's second compare against `F708F`'s ID, at `f71c0`.
    pub const F71C0: u32 = 0x000f_71c2;
    pub const F721A: u32 = 0x000f_721c;
    pub const F731E: u32 = 0x000f_7320;
    pub const F73E8: u32 = 0x000f_73ea;
    pub const F73FA: u32 = 0x000f_73fc;
    pub const F740C: u32 = 0x000f_740e;
    pub const F756A: u32 = 0x000f_756c;
    pub const F761F: u32 = 0x000f_7621;
    pub const F7732: u32 = 0x000f_7734;
    pub const F776B: u32 = 0x000f_776d;
    pub const F7779: u32 = 0x000f_777b;
    pub const F7787: u32 = 0x000f_7789;
    pub const F778F: u32 = 0x000f_7791;
    pub const F77F6: u32 = 0x000f_77f8;
    pub const F780A: u32 = 0x000f_780c;
    pub const F7821: u32 = 0x000f_7823;
    /// Every `cmp edi, imm32` above, for a test that copies them out of the
    /// image.
    pub const ALL: [u32; 31] = [
        F6D4F, F6D64, F6D76, F6D88, F6D92, F6D9A, F6E01, F6E09, F6E56, F6EEA, F6F57, F6F69, F6F7B, F6F87, F708F,
        F71C0, F721A, F731E, F73E8, F73FA, F740C, F756A, F761F, F7732, F776B, F7779, F7787, F778F, F77F6, F780A,
        F7821,
    ];
    /// The `sub edi` chains: the imm32 of `sub edi, imm32` (the first
    /// name), then the imm8 of the `sub edi, imm8` after it (the second
    /// name's difference from the first, sign-extended).
    pub const CHAINS: [(u32, u32); 5] = [
        (0x000f_6e66, 0x000f_6e6e),
        (0x000f_722e, 0x000f_7236),
        (0x000f_7420, 0x000f_7428),
        (0x000f_7633, 0x000f_763b),
        (0x000f_7816, 0x000f_781e),
    ];
}

/// The bytes retail keeps below the entry `ESP`: `18` of locals and the
/// four pushes.
pub const FRAME_BYTES: u32 = 0x28;

/// The caller's registers retail pushes, written to the frame as it does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    pub ebx: u32,
    pub ebp: u32,
    pub esi: u32,
    pub edi: u32,
}

/// What a case computes, before the store at `f7874`.
enum Out {
    /// `f785a`: clamped to `[0, 1]` first.
    Clamp(f32),
    /// Stored as it is.
    Value(f32),
    /// `f71db`: `bl` set (active at any value), then clamped.
    Active(f32),
    /// `f7829`: an unknown name.
    Unknown,
}

/// The registers retail keeps across the search.
struct W {
    /// The entry `ESP` (`E`).
    esp: u32,
    object: u32,
    name: u32,
    body: u32,
    /// The body's definition (`ebp`).
    def: u32,
    /// The tag table (`eax` from the entry to the search).
    tags: u32,
    /// `xmm1` as retail holds it at a call, when known.
    xmm1: Option<f32>,
    /// `xmm3` once retail holds the first of `f709b`'s two ratios there.
    xmm3: Option<f32>,
    s: Sse,
    x: X,
}

/// `f6d10`. `esp` is the entry `ESP` (the stack arguments above it);
/// `saved` the caller's registers retail pushes. Answers `eax`.
pub async fn vehicle_import<H: Callout>(h: &mut H, esp: u32, saved: Saved) -> u32 {
    let object = h.read_u32(esp.wrapping_add(4));
    let body = h.body(Datum(object));
    let tags = h.read_u32(addr::TAGS);
    let name = h.read_u32(esp.wrapping_add(8));
    let tag = h.read_u32(ObjectCore::DEFINITION.at(body));
    let def = h.read_u32(guest_layout::tags::entry_layout::data_field(tags, tag));
    h.write_u32(esp.wrapping_sub(0x1c), saved.ebx);
    h.write_u32(esp.wrapping_sub(0x20), saved.ebp);
    h.write_u32(esp.wrapping_sub(0x24), saved.esi);
    h.write_u32(esp.wrapping_sub(0x28), saved.edi);
    let mut w = W { esp, object, name, body, def, tags, xmm1: Some(0.0), xmm3: None, s: Sse::new(), x: X::new() };
    match w.search(h).await {
        Ok(out) => w.finish(h, out),
        Err(r) => {
            logging::gap!(tags & !0xff, "vehicle import f6d10: the x87 model does not take {} ({:#x})", r.step, r.code)
        }
    }
}

impl W {
    /// `f7874` (and `f7829` for an unknown name): the value and the active
    /// byte stored, `eax` answered.
    fn finish<H: Callout>(&mut self, h: &mut H, out: Out) -> u32 {
        let (v, bl) = match out {
            Out::Unknown => return self.tags & !0xff,
            Out::Value(v) => (v, false),
            Out::Clamp(v) => (self.clamp(h, v), false),
            Out::Active(v) => (self.clamp(h, v), true),
        };
        let positive = self.s.above(v, 0.0);
        let value_out = h.read_u32(self.esp.wrapping_add(0xc));
        h.put_f32(value_out, v);
        let active_out = h.read_u32(self.esp.wrapping_add(0x10));
        h.write_u8(active_out, u8::from(positive || bl));
        1
    }

    /// `f785a`: into `[0, 1]` (`xmm2` zero).
    fn clamp<H: Callout>(&mut self, h: &H, v: f32) -> f32 {
        if self.s.above(0.0, v) {
            return 0.0;
        }
        let one = h.f32_at(addr::ONE);
        if self.s.above(v, one) { one } else { v }
    }

    /// The `ESP` retail's pushes start from between calls (`E-28`).
    fn frame(&self) -> u32 {
        self.esp.wrapping_sub(FRAME_BYTES)
    }

    /// The object's argument slot `E+4`, scratch once read.
    fn slot4(&self) -> u32 {
        self.esp.wrapping_add(4)
    }

    /// The name's argument slot `E+8`, scratch once read.
    fn slot8(&self) -> u32 {
        self.esp.wrapping_add(8)
    }

    /// A body float.
    fn b<H: Callout>(&self, h: &H, off: u32) -> f32 {
        h.f32_at(self.body.wrapping_add(off))
    }

    /// A definition float.
    fn d<H: Callout>(&self, h: &H, off: u32) -> f32 {
        h.f32_at(self.def.wrapping_add(off))
    }

    /// One retail `push` for a later call, made at `level`: the word
    /// written where retail pushes it; the level below it.
    fn push<H: Callout>(&self, h: &mut H, level: u32, v: u32) -> u32 {
        let at = level.wrapping_sub(4);
        h.write_u32(at, v);
        at
    }

    /// `c` made at `level` (the `ESP` before its arguments are pushed),
    /// with retail's `xmm1`, `xmm2` and `xmm3`.
    async fn call<H: Callout>(&mut self, h: &mut H, what: &'static str, level: u32, c: GuestCall) -> Regs {
        let mut c = c.reserve(self.esp.wrapping_sub(level)).xmm2(0);
        if let Some(v) = self.xmm1 {
            c = c.xmm1(u128::from(v.to_bits()));
        }
        if let Some(v) = self.xmm3 {
            c = c.xmm(3, u128::from(v.to_bits()));
        }
        h.call(what, c).await
    }

    /// `f78b0 (x, y)` at `level`: its `xmm0`.
    async fn ratio<H: Callout>(&mut self, h: &mut H, level: u32, x: u32, y: u32) -> f32 {
        let c = GuestCall::new(call::RATIO).args([x, y]);
        let r = self.call(h, "vehicle import f6d10: the ratio f78b0", level, c).await;
        f32::from_bits(r.xmm0 as u32)
    }

    /// `f78e0 (object, index)` at `level`: its `xmm0`.
    async fn limit<H: Callout>(&mut self, h: &mut H, level: u32, index: u32) -> f32 {
        let c = GuestCall::new(call::LIMIT).eax(self.object).args([index]);
        let r = self.call(h, "vehicle import f6d10: the limit f78e0", level, c).await;
        f32::from_bits(r.xmm0 as u32)
    }

    /// `24590 (vector)` at `level`, then `fstp dword`: its length, rounded
    /// to binary32 as retail stores it.
    async fn length<H: Callout>(&mut self, h: &mut H, level: u32, vector: u32) -> Step<f32> {
        let c = GuestCall::new(call::LENGTH).eax(vector);
        let r = self.call(h, "vehicle import f6d10: the length 24590", level, c).await;
        let Some(st0) = r.st0 else {
            return Err(Refused { step: "24590's st(0), which it did not leave", code: 0 });
        };
        self.x.fld_f80(st0)?;
        self.x.fstp()
    }

    /// `f8070 (7, body +348)`: bit 7 of the body's flag word.
    async fn flag<H: Callout>(&mut self, h: &mut H) -> bool {
        let c = GuestCall::new(call::FLAG).ecx(7).args([self.body.wrapping_add(at_body::STATE)]);
        let level = self.frame();
        self.call(h, "vehicle import f6d10: the flag f8070", level, c).await.eax as u8 != 0
    }

    /// The larger of `|definition +a|` and `|definition +b|` (the first when
    /// above the second, else the second), through `E+4` and `E+8`:
    /// `fld [d+a]; fabs; fstp [E+4]; fld [d+b]; movss xmm0, [E+4]; fabs;
    /// fst [E+8]; fld [E+4]; fcomip; fstp st; ja +; movss xmm0, [E+8]`.
    fn wider<H: Callout>(&mut self, h: &mut H, a: u32, b: u32) -> Step<f32> {
        let (first, second) = (self.slot4(), self.slot8());
        self.x.fld(self.d(h, a))?;
        self.x.fabs()?;
        let v = self.x.fstp()?;
        h.put_f32(first, v);
        self.x.fld(self.d(h, b))?;
        let mut xmm0 = h.f32_at(first);
        self.x.fabs()?;
        let v = self.x.fst()?;
        h.put_f32(second, v);
        self.x.fld(h.f32_at(first))?;
        let ja = self.x.fcomip()?;
        self.x.fpop()?;
        if !ja {
            xmm0 = h.f32_at(second);
        }
        Ok(xmm0)
    }

    /// `f7844` and `f784f`: `fabs` on what the case left in `st(0)`, stored
    /// as the ratio's `x` over `y` (`f78e0`'s limit or a field), clamped.
    async fn abs_ratio<H: Callout>(&mut self, h: &mut H, y: u32) -> Step<Out> {
        self.x.fabs()?;
        self.stored_ratio(h, y).await
    }

    /// `f784f`: `fstp dword [esp]` as the ratio's `x` over `y`, then
    /// `f7857`: clamped.
    async fn stored_ratio<H: Callout>(&mut self, h: &mut H, y: u32) -> Step<Out> {
        let x = self.x.fstp()?;
        let level = self.frame();
        Ok(Out::Clamp(self.ratio(h, level, x.to_bits(), y).await))
    }
}

/// `sub edi, imm8`'s sign-extended immediate.
fn step<H: Callout>(h: &H, at: u32) -> u32 {
    h.read_u8(at) as i8 as i32 as u32
}

/// A string ID, for the signed compares.
fn id<H: Callout>(h: &H, at: u32) -> i32 {
    h.read_u32(at) as i32
}
