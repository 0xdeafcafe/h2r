//! The function value kernels below `bab40` OBJECT_FUNCTION_VALUE, as
//! retail computes them (docs/engine/sim-objects/object-update.md, "Slice 3:
//! functions and colours"), each over [`Callout`] with its callees kept as
//! guest calls made at the `esp` retail's own call has:
//!
//! | Function | Kernel | Guest calls |
//! |---|---|---|
//! | `108d90` OBJECT_FUNCTION_IMPORT | [`import`] | slot `+4c` of each ancestry level (indirect) |
//! | `ba8c0` OBJECT_FUNCTION_EVALUATE | [`evaluate`] | `10aac0`, `108d90` (twice), `13bb90`, `bab40` |
//! | `be8e0` OBJECT_CHANGE_COLORS | [`change_colors`] | `bab40`, `131c20` |
//! | `bab40` OBJECT_FUNCTION_VALUE | [`value`] | `10aac0`, `108d90`, `ba8c0` (each export of the name), `bab40` (the parent) |
//!
//! [`value`] hands an export marked for a registered game
//! ([`super::native::NATIVE`]) to its host ([`NativeExports`]) in place of
//! `ba8c0`, which would answer it from its Halo 2 header (0).
//!
//! [`evaluate`], [`change_colors`] and [`value`] take their entry `esp` (`e`, the
//! return address's slot). A frame slot a callee writes through a pointer,
//! or a stack argument retail reuses as a local, lives in guest memory where retail keeps it, and the
//! kernel reads it back where retail does; every other local is Rust's. The
//! constants are read from the loaded image at the addresses retail reads
//! them (the handle hash's parameters from the instruction bytes that carry
//! them).

use guest_layout::{Datum, DatumArray, ObjectHeader};
use guest_layout::tags::entry_layout;
use sim_tags::generated::layout::{Obje, ObjeChangeColors, ObjeChangeColorsFunctions, ObjeFunctions};
use guest_layout::entry::GuestCall;

use super::native::NATIVE;
use super::{ExportCursor, ExportStop};
use crate::callout::{Callout, bit};
use crate::object_core::{ObjectCore, header_offset};
use crate::sse::Sse;
use crate::unit_update::fx::Fx;

/// The guest functions the kernels call, and the image data they read.
pub mod addr {
    use guest_layout::points;

    /// `10aac0`: the scripted override `(name, value, out) -> al`, object in `ebx`.
    pub const OVERRIDE: u32 = points::OBJECT_FUNCTION_OVERRIDE.base;
    /// `108d90`: OBJECT_FUNCTION_IMPORT.
    pub const IMPORT: u32 = points::OBJECT_FUNCTION_IMPORT.base;
    /// `bab40`: OBJECT_FUNCTION_VALUE.
    pub const VALUE: u32 = points::OBJECT_FUNCTION_VALUE.base;
    /// `ba8c0`: OBJECT_FUNCTION_EVALUATE.
    pub const EVALUATE: u32 = points::OBJECT_FUNCTION_EVALUATE.base;
    /// The objects array (`+44` its data) and the tag entries (16 bytes
    /// each, `+8` the definition).
    pub const OBJECTS: u32 = points::OBJECTS.base;
    pub const TAGS: u32 = points::TAG_ENTRIES.base;
    /// The imm32s of `bab40`'s `cmp edi, imm` for the built-in names "one"
    /// and "zero".
    pub const NAME_ONE: u32 = 0x000b_abab;
    pub const NAME_ZERO: u32 = 0x000b_abb7;
    /// `13bb90`: a tag function's value `(function: eax, input, range) -> xmm0`.
    pub const FUNCTION: u32 = points::TAG_FUNCTION_SOURCE.base;
    /// `131c20`: the colour between two RGBs `(function: eax, a: ecx, b: esi,
    /// out: edi, weight: xmm5)`.
    pub const INTERPOLATE_RGB: u32 = points::COLOR_INTERPOLATE.base;
    /// The type table: 13 descriptor pointers, by the body's type byte `+aa`.
    pub const TYPES: u32 = 0x0046_8630;
    /// Game time: `+4` seconds per tick (f32), `+8` the tick (i32).
    pub const GAME_TIME: u32 = 0x0051_0c54;
    /// 1.0 and 0.0 (f32).
    pub const ONE: u32 = 0x0045_dbc0;
    pub const ZERO: u32 = 0x0045_dbd8;
    /// The handle hash's scale (f32).
    pub const HASH_SCALE: u32 = 0x0045_dc50;
    /// The imm32s of `imul eax, eax, imm` and `add eax, imm` in `ba8c0`.
    pub const HASH_MUL: u32 = 0x000b_a9e9;
    pub const HASH_ADD: u32 = 0x000b_a9ee;
}

/// The type table's length; a type byte past it is a gap.
const TYPE_COUNT: i32 = 13;
/// 1.0f32 as the immediate `ba8c0` pushes for `13bb90`'s range.
const ONE_BITS: u32 = 0x3f80_0000;

/// What an entry returns: `eax` (callers read `al`), and `xmm0`'s low lane
/// where retail leaves a value there (`None`: as the last guest call left it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answer {
    pub eax: u32,
    pub xmm0: Option<u32>,
}

/// `108d90 (object: stack 0, name: stack 1, value: ebx, active: edi) -> al`;
/// `ret 8`. Stores 0 to `[value]` and `[active]`, then calls slot `+4c` of
/// each level of the object type's ancestry list (descriptor `+84`, none
/// ended) as `(object, name, value, active)`, `ret 10`, until one answers a
/// non-zero `al`; with no answer it stores the zeroes again. Each call is
/// made with the registers retail's has (`ecx` the handler, `edx` the name,
/// `ebx`, `esi` the list cursor, `edi`, `eax` and `xmm0` as the last call
/// left them) below its two saved registers.
pub async fn import<H: Callout>(h: &mut H, object: Datum, name: u32, value: u32, active: u32) -> Answer {
    let body = h.body(object);
    let kind = h.read_u8(body.wrapping_add(0xaa)) as i8 as i32;
    if !(0..TYPE_COUNT).contains(&kind) {
        logging::gap!((), "function import 108d90: object {:#x} has type byte {kind}, outside the type table", object.raw());
    }
    let descriptor = h.read_u32(addr::TYPES.wrapping_add((kind as u32).wrapping_mul(4)));
    let mut eax = body & !0xff;
    h.write_u32(value, 0);
    h.write_u8(active, 0);
    let mut xmm0 = 0u128;
    let mut cursor = descriptor.wrapping_add(0x84);
    loop {
        let level = h.read_u32(cursor);
        if level == 0 {
            break;
        }
        let handler = h.read_u32(level.wrapping_add(0x4c));
        if handler != 0 {
            let call = GuestCall::new(handler)
                .eax(eax)
                .ecx(handler)
                .edx(name)
                .ebx(value)
                .esi(cursor)
                .edi(active)
                .xmm0(xmm0)
                .args([object.raw(), name, value, active])
                .reserve(8);
            let r = h.call("function import 108d90: a level's import (slot +4c)", call).await;
            eax = r.eax;
            xmm0 = r.xmm0;
        }
        cursor = cursor.wrapping_add(4);
        if eax as u8 != 0 {
            return Answer { eax, xmm0: None };
        }
    }
    // `108df3`: no level answered (`al` is 0).
    h.write_u32(value, 0);
    h.write_u8(active, 0);
    Answer { eax, xmm0: Some(0) }
}

/// `ba8c0`'s frame, from its entry `esp`: the value, the scale (or time)
/// input, the gate's active byte and the object's argument slot, whose low
/// byte is the active flag.
struct Frame {
    value: u32,
    scale: u32,
    gate: u32,
    active: u32,
}

impl Frame {
    fn new(e: u32) -> Self {
        Frame { value: e.wrapping_sub(0x0c), scale: e.wrapping_sub(8), gate: e.wrapping_sub(0x0d), active: e.wrapping_add(4) }
    }
}

/// The handle hash `ba8c0` offsets a time input by: `fild` of the hash
/// (sixteen bits, so retail's `fadd [45dbb8]` for a negative one is never
/// taken), times the scale, plus the time, on the x87 at 53 bits, stored
/// as binary32.
fn hashed_time(hash: u32, scale: f32, time: f32) -> f32 {
    let mut x = Fx::new();
    x.fild(hash as i32);
    x.fmul(scale);
    x.fadd(time);
    x.fstp_f32()
}

fn f(v: u32) -> f32 {
    f32::from_bits(v)
}

/// `ba8c0 (record: eax, object: stack 0, value out: stack 1) -> al`; `ret 8`.
///
/// One export record (`20` bytes): flags `+0` (bit 0 inverts the input,
/// bit 1 a range input, bit 2 forces active, bit 3 offsets a time input by
/// the handle's hash), the input name `+4`, the gate name `+c`, the
/// threshold `+10`, the function `+14`, its kind byte's pointer `+18` (3: a
/// time input), the scale name `+1c`.
///
/// 1. A scripted override (body `+c0` bit 9, `10aac0` on the input name)
///    that answers ends it with `al` 1 and nothing stored.
/// 2. The input import (`108d90`), then the function (`13bb90` with range
///    1.0) on the input, or on the game time; an inactive range input that
///    is not time skips the function.
/// 3. A scale function value (`bab40`), a threshold, the forced flag and a
///    gate import (`108d90`, only its active byte read).
/// 4. The value clamped to `[0, 1]` (0 when inactive) is stored at `[out]`
///    and left in `xmm0`.
pub async fn evaluate<H: Callout>(h: &mut H, e: u32, record: u32, object: Datum, out: u32) -> Answer {
    let fr = Frame::new(e);
    let o = object.raw();
    let not_range = !bit(h.read_u32(record), 1);
    h.write_u8(fr.active, 0);
    h.write_u32(fr.value, 0);
    let time = h.read_u8(h.read_u32(record.wrapping_add(0x18))) == 3;
    let input = h.read_u32(ObjeFunctions::IMPORT_NAME.at(record));
    let body = h.body(object);
    if bit(u32::from(h.read_u16(body.wrapping_add(0xc0))), 9) {
        let call = GuestCall::new(addr::OVERRIDE)
            .eax(out)
            .ecx(input)
            .edx(fr.scale)
            .ebx(o)
            .esi(record)
            .args([input, out, fr.scale])
            .reserve(0x1c);
        let r = h.call("function evaluate ba8c0: the scripted override 10aac0", call).await;
        if r.eax as u8 != 0 {
            return Answer { eax: (r.eax & !0xff) | 1, xmm0: None };
        }
    }
    let call = GuestCall::new(addr::IMPORT)
        .ecx(input)
        .ebx(fr.value)
        .esi(record)
        .edi(fr.active)
        .args([o, input])
        .reserve(0x20);
    h.call("function evaluate ba8c0: the input import 108d90", call).await;

    // `ba94e`: the function on the input, on the time, or neither.
    let active = h.read_u8(fr.active);
    let (al, value) = if active == 0 && !not_range && !time {
        (0, h.read_u32(fr.value))
    } else if time {
        let clock = h.read_u32(addr::GAME_TIME);
        let ticks = h.read_u32(clock.wrapping_add(8)) as i32 as f32;
        let mut t = Sse::new().mul(ticks, f(h.read_u32(clock.wrapping_add(4))));
        if h.read_u8(record) & 8 != 0 {
            let hash = o.wrapping_mul(h.read_u32(addr::HASH_MUL)).wrapping_add(h.read_u32(addr::HASH_ADD)) >> 16;
            t = hashed_time(hash, f(h.read_u32(addr::HASH_SCALE)), t);
        }
        let call = GuestCall::new(addr::FUNCTION)
            .eax(record.wrapping_add(0x14))
            .ecx(t.to_bits())
            .edi(fr.active)
            .args([t.to_bits(), ONE_BITS])
            .reserve(0x20);
        let r = h.call("function evaluate ba8c0: the time function 13bb90", call).await;
        // `baa27`.
        let v = Sse::new().mul(f(r.xmm0 as u32), f(h.read_u32(fr.value))).to_bits();
        h.write_u32(fr.value, v);
        (h.read_u8(fr.active), v)
    } else {
        if h.read_u8(record) & 1 != 0 {
            let v = Sse::new().sub(f(h.read_u32(addr::ONE)), f(h.read_u32(fr.value)));
            h.write_u32(fr.value, v.to_bits());
        }
        let x = h.read_u32(fr.value);
        let call = GuestCall::new(addr::FUNCTION)
            .eax(record.wrapping_add(0x14))
            .edx(x)
            .edi(fr.active)
            .args([x, ONE_BITS])
            .reserve(0x20);
        let r = h.call("function evaluate ba8c0: the input function 13bb90", call).await;
        // `ba991`.
        let v = r.xmm0 as u32;
        h.write_u32(fr.value, v);
        if not_range {
            let a = u8::from(Sse::new().above(f(v), f(h.read_u32(addr::ZERO))));
            h.write_u8(fr.active, a);
            (a, v)
        } else {
            (h.read_u8(fr.active), v)
        }
    };

    // `baa37`: the scale function value, then the threshold.
    let scale = h.read_u32(ObjeFunctions::SCALE_BY.at(record));
    let (mut al, value, threshold) = if scale != 0 {
        let call = GuestCall::new(addr::VALUE).args([o, scale, fr.scale]).reserve(0x20);
        let r = h.call("function evaluate ba8c0: the scale value bab40", call).await;
        // `baa4a`.
        let active = h.read_u8(fr.active);
        let v = Sse::new().mul(f(h.read_u32(fr.scale)), f(h.read_u32(fr.value))).to_bits();
        h.write_u32(fr.value, v);
        let on = active != 0 && r.eax as u8 != 0;
        h.write_u8(fr.active, u8::from(on));
        (u8::from(on), v, on)
    } else {
        (al, value, al != 0)
    };
    if threshold {
        // `baa7c`.
        let t = h.read_u32(ObjeFunctions::MINIMUM_VALUE.at(record));
        let mut s = Sse::new();
        if s.above(f(t), f(h.read_u32(addr::ZERO))) {
            al = u8::from(s.above(f(value), f(t)));
            h.write_u8(fr.active, al);
        }
    }

    // `baa99`: the forced flag, then the gate import.
    if h.read_u8(record) & 4 != 0 {
        al = 1;
        h.write_u8(fr.active, 1);
    }
    let gate = h.read_u32(ObjeFunctions::TURN_OFF_WITH.at(record));
    let value = if gate == 0 {
        value
    } else if al == 0 {
        return store(h, out, 0, 0);
    } else {
        h.write_u32(fr.scale, 0);
        h.write_u8(fr.gate, 0);
        let call = GuestCall::new(addr::IMPORT)
            .ebx(fr.scale)
            .esi(gate)
            .edi(fr.gate)
            .args([o, gate])
            .reserve(0x20);
        h.call("function evaluate ba8c0: the gate import 108d90", call).await;
        // `baacc`.
        if h.read_u8(fr.gate) == 0 {
            return store(h, out, 0, 0);
        }
        al = h.read_u8(fr.active);
        h.read_u32(fr.value)
    };

    // `baaf5`: 0 when inactive, else clamped to `[0, 1]`.
    if al == 0 {
        return store(h, out, 0, 0);
    }
    let mut s = Sse::new();
    let v = if s.above(0.0, f(value)) {
        0
    } else {
        let one = h.read_u32(addr::ONE);
        if s.above(f(value), f(one)) { one } else { value }
    };
    store(h, out, v, al)
}

/// `ba8c0`'s exit that stores `xmm0` through the out pointer.
fn store<H: Callout>(h: &mut H, out: u32, v: u32, al: u8) -> Answer {
    h.write_u32(out, v);
    Answer { eax: u32::from(al), xmm0: Some(v) }
}

/// `be8e0 (object: stack 0) -> al`; `ret 4`.
///
/// When the definition's byte `+1c` has bit 0 set, each change colour of
/// the body (`+124` the bytes, `24` per colour: `+126` the offset of the
/// base RGBs, the current RGBs after them, `0c` bytes each) starts from its
/// base RGB, takes every permutation function of its definition block
/// (`+b0`, `10` bytes per colour: `+8` count, `+c` records of `28` bytes)
/// whose name `+24` is set (`bab40`, 0 when it answers false, then `131c20`
/// interpolates the record's colours `+8`, `+14` at that weight into the
/// current RGB), then every scale function whose name `+20` is set (`bab40`,
/// 0 when false, times each channel), and clamps each channel to `[0, 1]`.
/// `al` is 1 after one or more colours, else 0. The calls are made below
/// retail's `34`-byte frame; the two values `bab40` stores are at `e - 14`
/// and `e - c`.
pub async fn change_colors<H: Callout>(h: &mut H, e: u32, object: Datum) -> Answer {
    let o = object.raw();
    let body = h.body(object);
    let definition = h.definition(h.read_u32(ObjectCore::DEFINITION.at(body)));
    if h.read_u8(Obje::RUNTIME_OBJECT_FLAGS.at(definition)) & 1 == 0 {
        return Answer { eax: body & !0xff, xmm0: None };
    }
    let bytes = h.read_u16(body.wrapping_add(0x124)) as i16;
    let offset = h.read_u16(body.wrapping_add(0x126)) as i16 as i32 as u32;
    if bytes < 0 {
        return logging::gap!(
            Answer { eax: 0, xmm0: None },
            "change colours be8e0: object {o:#x} has {bytes} change colour bytes"
        );
    }
    // `mul aaaaaaab`, `shr 3`, `cdq`, `sub`, `sar 1`: the bytes over 24.
    let count = bytes as u32 / 24;
    if count == 0 {
        return Answer { eax: 0, xmm0: None };
    }
    let permutation_at = e.wrapping_sub(0x14);
    let scale_at = e.wrapping_sub(0x0c);
    let mut src = body.wrapping_add(offset);
    let mut dst = src.wrapping_add(count * 12);
    let mut block_offset = 0u32;
    for _ in 0..count {
        let block = h.read_u32(Obje::CHANGE_COLORS.at(definition)).wrapping_add(block_offset);
        for k in [0, 4, 8] {
            let v = h.read_u32(src.wrapping_add(k));
            h.write_u32(dst.wrapping_add(k), v);
        }
        let mut index = 0u32;
        let mut record_offset = 0u32;
        while (index as i32) < h.read_u32(ObjeChangeColors::FUNCTIONS_COUNT.at(block)) as i32 {
            let record = h.read_u32(ObjeChangeColors::FUNCTIONS.at(block)).wrapping_add(record_offset);
            let name = h.read_u32(ObjeChangeColorsFunctions::SCALE_BY.at(record));
            if name != 0 {
                let call = GuestCall::new(addr::VALUE).args([o, name, permutation_at]).reserve(0x34);
                let r = h.call("change colours be8e0: a permutation value bab40", call).await;
                if r.eax as u8 == 0 {
                    h.write_u32(permutation_at, 0);
                }
                let weight = h.read_u32(permutation_at);
                let call = GuestCall::new(addr::INTERPOLATE_RGB)
                    .eax(h.read_u32(ObjeChangeColorsFunctions::SCALE_FLAGS.at(record)))
                    .ecx(ObjeChangeColorsFunctions::COLOR_LOWER_BOUND.at(record))
                    .ebx(dst)
                    .esi(ObjeChangeColorsFunctions::COLOR_UPPER_BOUND.at(record))
                    .edi(dst)
                    .xmm(5, u128::from(weight))
                    .reserve(0x34);
                h.call("change colours be8e0: the colour interpolation 131c20", call).await;
            }
            index = index.wrapping_add(1);
            record_offset = record_offset.wrapping_add(ObjeChangeColorsFunctions::SIZE);
        }
        let mut index = 0u32;
        let mut record_offset = 0u32;
        let mut records = h.read_u32(ObjeChangeColors::FUNCTIONS_COUNT.at(block));
        while (index as i32) < records as i32 {
            let record = h.read_u32(ObjeChangeColors::FUNCTIONS.at(block)).wrapping_add(record_offset);
            let name = h.read_u32(ObjeChangeColorsFunctions::DARKEN_BY.at(record));
            if name != 0 {
                let call = GuestCall::new(addr::VALUE).args([o, name, scale_at]).reserve(0x34);
                let r = h.call("change colours be8e0: a scale value bab40", call).await;
                let scale = if r.eax as u8 == 0 {
                    h.write_u32(scale_at, 0);
                    0.0
                } else {
                    f(h.read_u32(scale_at))
                };
                let mut s = Sse::new();
                for k in [0, 4, 8] {
                    let at = dst.wrapping_add(k);
                    let v = f(h.read_u32(at));
                    // `mulss xmm0, [ebx]` for red, `mulss xmm1, xmm0` after.
                    let scaled = if k == 0 { s.mul(scale, v) } else { s.mul(v, scale) };
                    h.write_u32(at, scaled.to_bits());
                }
            }
            records = h.read_u32(ObjeChangeColors::FUNCTIONS_COUNT.at(block));
            index = index.wrapping_add(1);
            record_offset = record_offset.wrapping_add(ObjeChangeColorsFunctions::SIZE);
        }
        // `bea73`: each channel clamped to `[0, 1]`.
        let one = h.read_u32(addr::ONE);
        let mut s = Sse::new();
        for k in [0, 4, 8] {
            let at = dst.wrapping_add(k);
            let v = h.read_u32(at);
            let c = if s.above(0.0, f(v)) {
                0
            } else if s.above(f(v), f(one)) {
                one
            } else {
                v
            };
            h.write_u32(at, c);
        }
        block_offset = block_offset.wrapping_add(ObjeChangeColors::SIZE);
        src = src.wrapping_add(12);
        dst = dst.wrapping_add(12);
    }
    Answer { eax: 1, xmm0: None }
}

/// What answers an export a registered game evaluates
/// ([`super::native`]) where `bab40` would call `ba8c0` for it.
pub trait NativeExports {
    /// Export `index` of the definition at `definition` (its record's
    /// flags carry [`NATIVE`]) evaluated on `object`, whose body is `body`:
    /// the value `ba8c0` would store and its `al`. `None` when no
    /// registered game answers it: `ba8c0` does, from its Halo 2 header.
    fn native_export(&mut self, object: u32, body: u32, definition: u32, index: u32) -> Option<(u32, u8)>;
}

/// `bab40 (object: stack 0, name: stack 1, value out: stack 2) -> al`;
/// `ret c`.
///
/// Retail saves `ecx`, `ebx`, `ebp`, `esi` and `edi` (`P = e - 14` after
/// them) and keeps the result byte in the saved `ecx`'s top byte (`e - 1`,
/// the import's active byte too); it reuses the out argument's slot
/// (`e + c`) for the body once it reaches the exports, and rereads the
/// object and name from their slots (`e + 4`, `e + 8`) for each export.
///
/// 1. `0` is stored at `[out]` and the result byte cleared.
/// 2. A scripted override (body `+c0` bit 9, `10aac0`) that answers ends it
///    with `al` 1.
/// 3. Name 0 or "one" stores 1.0 (`al` 1, `xmm0` 1.0); "zero" stores 0;
///    the null handle answers the result byte.
/// 4. The import (`108d90`, active byte at `e - 1`): an answer ends it with
///    the result byte.
/// 5. Every export of the definition (`+64` count, `+68` records) with this
///    name: `ba8c0(eax record; object, out)`, or the host for a marked one
///    ([`NativeExports`]); its `al` is the result byte. One or more ends it
///    with the last's.
/// 6. The parent's value (`bab40` on body `+14`) when body `+4` bit 26 is
///    set and there is a parent; else `0` stored (`al` 0, `xmm0` 0).
///
/// The callees are made at retail's `esp`, `e - 14` less their stack
/// words, with the registers retail has at each.
pub async fn value<H: Callout + NativeExports>(h: &mut H, e: u32, object: u32, name: u32, out: u32) -> Answer {
    let result = e.wrapping_sub(1);
    let out_slot = e.wrapping_add(0x0c);
    let index = header_offset(object);
    let objects = h.read_u32(addr::OBJECTS);
    h.write_u32(out, 0);
    let data = h.read_u32(DatumArray::DATA.at(objects));
    h.write_u8(result, 0);
    let body = h.read_u32(ObjectHeader::BODY.at(data.wrapping_add(index)));
    let mut eax = u32::from(h.read_u16(body.wrapping_add(0xc0))) >> 9;
    if eax & 1 != 0 {
        let call = GuestCall::new(addr::OVERRIDE)
            .eax(eax)
            .ecx(out_slot)
            .edx(body)
            .ebx(object)
            .esi(index)
            .edi(name)
            .args([name, out, out_slot])
            .reserve(0x14);
        let r = h.call("function value bab40: the scripted override 10aac0", call).await;
        if r.eax as u8 != 0 {
            return Answer { eax: (r.eax & !0xff) | 1, xmm0: None };
        }
        eax = r.eax;
    }

    // `baba1`: the built-in names.
    if name == 0 || name == h.read_u32(addr::NAME_ONE) {
        let one = h.read_u32(addr::ONE);
        h.write_u32(out, one);
        return Answer { eax: (eax & !0xff) | 1, xmm0: Some(one) };
    }
    if name == h.read_u32(addr::NAME_ZERO) {
        // `babbd`: `xmm4`, zero, stored; `xmm0` as it came.
        h.write_u32(out, 0);
        return Answer { eax: eax & !0xff, xmm0: None };
    }
    if object == NONE_HANDLE {
        return Answer { eax: (eax & !0xff) | u32::from(h.read_u8(result)), xmm0: None };
    }
    let call = GuestCall::new(addr::IMPORT).ebx(out).esi(index).edi(result).args([object, name]).reserve(0x14);
    let r = h.call("function value bab40: the import 108d90", call).await;
    eax = r.eax;
    if eax as u8 != 0 {
        return Answer { eax: (eax & !0xff) | u32::from(h.read_u8(result)), xmm0: None };
    }

    // `babea`: the definition's exports with this name.
    let objects = h.read_u32(addr::OBJECTS);
    let body = h.read_u32(ObjectHeader::BODY.at(h.read_u32(DatumArray::DATA.at(objects)).wrapping_add(index)));
    let tag = h.read_u32(ObjectCore::DEFINITION.at(body));
    let tags = h.read_u32(addr::TAGS);
    let definition = h.read_u32(entry_layout::data_field(tags, tag));
    let count = h.read_u32(Obje::FUNCTIONS_COUNT.at(definition));
    h.write_u32(out_slot, body);
    let mut xmm0 = None;
    let parent_of = if count as i32 <= 0 {
        body
    } else {
        let mut cursor = ExportCursor { index: 0, offset: 0 };
        loop {
            let found = cursor.find(definition, e.wrapping_add(8), |at| Ok::<u32, std::convert::Infallible>(h.read_u32(at)));
            let (record, record_name) = match found {
                Ok(ExportStop::Evaluate { record, name }) => (record, name),
                Ok(ExportStop::End { .. }) => break,
                Err(never) => match never {},
            };
            let native = if h.read_u32(record) & NATIVE != 0 {
                h.native_export(h.read_u32(e.wrapping_add(4)), body, definition, cursor.index)
            } else {
                None
            };
            let al = match native {
                Some((v, al)) => {
                    h.write_u32(out, v);
                    xmm0 = Some(v);
                    al
                }
                None => {
                    let call = GuestCall::new(addr::EVALUATE)
                        .eax(record)
                        .ecx(record)
                        .edx(record_name)
                        .ebx(cursor.offset)
                        .esi(cursor.index)
                        .edi(definition)
                        .args([h.read_u32(e.wrapping_add(4)), out])
                        .reserve(0x14);
                    let r = h.call("function value bab40: an export ba8c0", call).await;
                    xmm0 = None;
                    r.eax as u8
                }
            };
            // `bac3c`: the result byte, and `al` 1 for the exit test.
            h.write_u8(result, al);
            eax = (eax & !0xff) | 1;
            let count = h.read_u32(Obje::FUNCTIONS_COUNT.at(definition));
            cursor.advance();
            if cursor.index as i32 >= count as i32 {
                break;
            }
        }
        if eax as u8 != 0 {
            return Answer { eax: (eax & !0xff) | u32::from(h.read_u8(result)), xmm0 };
        }
        h.read_u32(out_slot)
    };

    // `bac55`: the parent's value.
    if (h.read_u32(ObjectCore::BODY_FLAGS.at(parent_of)) >> 26) & 1 != 0 {
        eax = h.read_u32(ObjectCore::PARENT.at(parent_of));
        if eax != NONE_HANDLE {
            let name = h.read_u32(e.wrapping_add(8));
            let call = GuestCall::new(addr::VALUE).args([eax, name, out]).reserve(0x14);
            let r = h.call("function value bab40: the parent's value bab40", call).await;
            return Answer { eax: r.eax, xmm0: None };
        }
    }
    // `bac7c`.
    h.write_u32(out, 0);
    Answer { eax: eax & !0xff, xmm0: Some(0) }
}

/// The null datum handle.
const NONE_HANDLE: u32 = u32::MAX;
