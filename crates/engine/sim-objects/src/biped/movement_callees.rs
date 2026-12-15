//! Four callees of the biped's movement input `dc5c0` and movement step
//! `e24f0` as typed kernels (docs/engine/sim-world/sim-world-design.md,
//! slice K3), transcribed from the disassembly. Every guest callee stays
//! one [`Callout`] with the registers and stack arguments retail sets; the
//! frames are retail's. The SSE registers are the caller's [`Xmm`]: a
//! kernel reads and leaves `xmm0..xmm7` as retail does, and hands
//! `xmm3..xmm7` to its own callees and takes them back.
//!
//! | Kernel | In | Out |
//! |---|---|---|
//! | [`crouch_gate`] (`dfa60`) | `eax` object | `xmm0` |
//! | [`vectors`] (`e59e0`) | `eax` object, `ebx` `&look`, `esi` `&position` | the two vectors |
//! | [`crouch_walk`] (`e0c70`) | `ecx` a word, `ebx` object | none |
//! | [`state_record`] (`e2e90`) | `eax` object, `ebx` record, `edi` `&word`, stack: kind, byte, `&out`; `ret 0xc` | the record |
//!
//! `dfa60` is 1 without a crouch record (body `+13c`). Else, with the
//! record's `+17c` less its rounded `+17e` (scaled by the globals' crouch
//! element `+28`) past the rounded ticks of `+20`, the excess over the
//! rounded ticks of `+24` less one, clamped to `[0, 1]`, goes through the
//! curve `17ca10` (a positive answer sets body `+348` bit 4); the gate is
//! `(element+2c - 1) * curve + record+19c`.
//!
//! `e59e0` turns the position into the world (`ba160`'s matrix, scaled by
//! its first word unless that is exactly 1, plus its origin) and the look
//! vector by the same rotation, when `1cdcd0` answers for the animation
//! block; else the position is the origin and the look the zero vector.
//!
//! `e0c70` asks `1d5120` for the crouch walk of the unit's current record
//! (`+18`, below `+74`) with the definition's `+290` table and the tick
//! scaled by `[4407b8]`; on a yes the byte it answers becomes `+3aa` and
//! the object is requested (`1c3770`); else `+134` takes bit 23. Either way
//! `+349` loses bits 5 and 6.
//!
//! `e2e90` names the animation record: state 2 with `1cb920` answering for
//! `06000542`, or state 5 (`050000cb`), writes the record's first word;
//! then a second word of `0400000c` becomes the kind's name (kinds 1 to
//! 11, retail's table at `e2f70`), and a kind other than 0 writes the byte
//! to `out`. Nothing happens at `+34c` 1.

use guest_layout::Datum;
use guest_layout::entry::{GuestCall, Regs};

use super::state1::unit_row;
use crate::callout::Callout;
use crate::xmm::Xmm;

const NONE: u32 = u32::MAX;
const HI: [usize; 5] = [3, 4, 5, 6, 7];

/// Bytes of the frames below the entry's `ESP`: `dfa60` `0x10` of locals and
/// `edi`; `e59e0` `0x34` and `edi`; `e0c70` the pushed `ecx`, `esi` and `edi`.
pub const CROUCH_GATE_FRAME_BYTES: u32 = 0x14;
pub const VECTORS_FRAME_BYTES: u32 = 0x38;
pub const CROUCH_WALK_FRAME_BYTES: u32 = 0x0c;

/// The guest functions, globals and constants.
pub mod addr {
    /// `17ca10 (ax, xmm0) -> xmm0`: the curve.
    pub const CURVE: u32 = 0x0017_ca10;
    /// `ba160 (object: eax, stack: &matrix)`; `ret 4`.
    pub const WORLD_MATRIX: u32 = 0x000b_a160;
    /// `1cdcd0 (block: edi, stack: &position, &look) -> al`; `ret 8`.
    pub const BLOCK_FRAME: u32 = 0x001c_dcd0;
    /// `1d5120 (eax, stack: unit, record, 9, table, scale, &out) -> al`; `ret 0x18`.
    pub const WALK: u32 = 0x001d_5120;
    pub const REQUEST: u32 = 0x001c_3770;
    /// `1cb920 (block: eax, name: esi) -> al`.
    pub const BLOCK_HAS: u32 = 0x001c_b920;
    /// The crouch records' table pointer (`+44` its rows, `0x21c` each).
    pub const CROUCH_TABLE: u32 = 0x004e_8c24;
    pub const GAME_GLOBALS: u32 = 0x004e_034c;
    /// The tick record's pointer: `+2` the ticks a second (`i16`), `+4` the
    /// tick's seconds.
    pub const CLOCK: u32 = 0x0051_0c54;
    /// The pointer to the zero vector.
    pub const ZERO_VECTOR: u32 = 0x0046_87a4;
    pub const K_ONE: u32 = 0x0045_dbc0;
    pub const K_ZERO: u32 = 0x0045_dbd8;
    pub const K_WALK: u32 = 0x0044_07b8;
}
use addr::*;

/// The names `e2e90` gives the kinds 1 to 11 (retail's table at `e2f70`).
const KIND_NAMES: [u32; 11] =
    [0x0400_000c, 0x0a00_0017, 0x0900_0016, 0x0a00_0014, 0x0900_0015, 0x0d00_0035, 0x0c00_0034, 0x0d00_0032, 0x0c00_0033, 0x0800_001c, 0x0a00_001d];
const STEP_WORD: u32 = 0x0400_000c;
const BLOCK_NAME: u32 = 0x0600_0542;
const STATE5_NAME: u32 = 0x0500_00cb;

/// A guest call that hands the callee `xmm3..xmm7` and takes them and
/// `xmm0` back.
async fn xcall<H: Callout>(h: &mut H, x: &mut Xmm, what: &'static str, c: GuestCall) -> Regs {
    let c = x.pass(c, &HI);
    let r = h.call(what, c).await;
    x.adopt(&r, &HI);
    x.r[0] = f32::from_bits(r.xmm0 as u32);
    r
}

/// `fld dword; fistp dword` under the game's control word (round to
/// nearest even): the integer indefinite past the range or for a NaN.
fn fistp(v: f32) -> u32 {
    let r = v.round_ties_even();
    if r.is_nan() || r >= 2_147_483_648.0 || r < -2_147_483_648.0 { 0x8000_0000 } else { r as i32 as u32 }
}

/// The unit's current record (`+18`) when it is below `+74`, else none:
/// `movsx`, `cmp`, `or eax, -1`.
fn current_record<H: Callout>(h: &H, unit: u32) -> u32 {
    let byte = h.read_u8(unit.wrapping_add(0x18)) as i8;
    if byte < 0 || i32::from(byte) >= h.read_u32(unit.wrapping_add(0x74)) as i32 { NONE } else { i32::from(byte) as u32 }
}

/// `dfa60 (object: eax) -> xmm0`. `B` is `ESP` after `edi`: the spill at
/// `B + 4`, the rounded words at `B + 8`, `B + c` and `B + 10`.
pub async fn crouch_gate<H: Callout>(h: &mut H, entry: u32, object: u32, x: &mut Xmm) {
    let b = entry.wrapping_sub(CROUCH_GATE_FRAME_BYTES);
    // `esi` is pushed below `B`.
    h.enter(b.wrapping_sub(4));
    let l = move |o: u32| b.wrapping_add(o);
    x.r[2] = h.f32_at(K_ONE);
    let body = h.body(Datum(object));
    let index = h.read_u32(body.wrapping_add(0x13c));
    x.r[0] = x.r[2];
    if index == NONE {
        return;
    }
    let globals = h.read_u32(GAME_GLOBALS);
    x.r[1] = 0.0;
    let rows = h.read_u32(h.read_u32(CROUCH_TABLE).wrapping_add(0x44));
    let record = (index & 0xffff).wrapping_mul(0x21c).wrapping_add(rows);
    let element = h.read_u32(globals.wrapping_add(0xf4));
    let clock = h.read_u32(CLOCK);
    // Three products spilled to `B + 4` and rounded by the x87.
    let round = |h: &mut H, x: &mut Xmm, v: i16, k: u32, slot: u32| {
        x.r[0] = f32::from(v);
        x.mul(0, h.f32_at(element.wrapping_add(k)));
        h.put_f32(l(4), x.r[0]);
        let n = fistp(h.f32_at(l(4)));
        h.write_u32(l(slot), n);
    };
    let rate = h.read_u16(clock.wrapping_add(2)) as i16;
    round(&mut *h, &mut *x, rate, 0x20, 0xc);
    let rate = h.read_u16(clock.wrapping_add(2)) as i16;
    round(&mut *h, &mut *x, rate, 0x24, 0x10);
    let lag = h.read_u16(record.wrapping_add(0x17e)) as i16;
    round(&mut *h, &mut *x, lag, 0x28, 8);
    let ecx = i32::from(h.read_u16(record.wrapping_add(0x17c)) as i16);
    let edx = h.read_u32(l(8)) as i32;
    x.r[0] = h.f32_at(record.wrapping_add(0x19c));
    let eax = h.read_u32(l(0xc)) as i32;
    let ecx = ecx.wrapping_sub(edx);
    h.put_f32(l(8), x.r[0]);
    if ecx > eax {
        let ecx = ecx.wrapping_sub(eax);
        let eax = (h.read_u32(l(0x10)) as i32).wrapping_sub(1);
        x.r[0] = ecx as f32;
        x.r[3] = eax as f32;
        let d = x.r[3];
        x.div(0, d);
        if x.cmp(x.r[1], x.r[0]).ja() {
            x.r[0] = x.r[1];
        } else if x.cmp(x.r[0], x.r[2]).ja() {
            x.r[0] = x.r[2];
        }
        let c = GuestCall::new(CURVE).eax(1).esi(element).xmm0(u128::from(x.r[0].to_bits()));
        xcall(h, x, "biped crouch gate curve 17ca10", c).await;
        x.r[2] = h.f32_at(K_ONE);
        x.r[1] = x.r[0];
        if x.cmp(x.r[1], h.f32_at(K_ZERO)).ja() {
            h.write_u8(body.wrapping_add(0x348), h.read_u8(body.wrapping_add(0x348)) | 0x10);
        }
    }
    x.r[0] = h.f32_at(element.wrapping_add(0x2c));
    let (one, scale) = (x.r[2], x.r[1]);
    x.sub(0, one);
    x.mul(0, scale);
    x.add(0, h.f32_at(l(8)));
}

/// `e59e0 (object: eax, look: ebx, position: esi)`. `M`, the matrix
/// `ba160` fills, is `ESP` after `edi` plus 4: the scale at `M`, the
/// rotation at `M + 4`, the origin at `M + 28`.
pub async fn vectors<H: Callout>(h: &mut H, entry: u32, object: u32, look: u32, pos: u32, x: &mut Xmm) {
    let a = entry.wrapping_sub(VECTORS_FRAME_BYTES);
    h.enter(a);
    let m = move |o: u32| a.wrapping_add(4).wrapping_add(o);
    let body = h.body(Datum(object));
    let block = body.wrapping_add(h.read_u16(body.wrapping_add(0x12a)) as i16 as i32 as u32);
    xcall(h, x, "biped vectors world matrix ba160", GuestCall::new(WORLD_MATRIX).eax(object).args([m(0)])).await;
    let c = GuestCall::new(BLOCK_FRAME).ebx(look).esi(pos).edi(block).args([pos, look]);
    let r = xcall(h, x, "biped vectors block frame 1cdcd0", c).await;
    if r.eax as u8 == 0 {
        let (o0, o1, o2) = (h.read_u32(m(0x28)), h.read_u32(m(0x2c)), h.read_u32(m(0x30)));
        h.write_u32(pos, o0);
        let zero = h.read_u32(ZERO_VECTOR);
        h.write_u32(pos.wrapping_add(4), o1);
        h.write_u32(pos.wrapping_add(8), o2);
        for i in 0..3 {
            let v = h.read_u32(zero.wrapping_add(4 * i));
            h.write_u32(look.wrapping_add(4 * i), v);
        }
        return;
    }
    let one = h.f32_at(K_ONE);
    x.r[6] = h.f32_at(m(0));
    let scaled = x.ucmp(x.r[6], one).jp();
    x.r[3] = h.f32_at(pos);
    x.r[4] = h.f32_at(pos.wrapping_add(4));
    x.r[5] = h.f32_at(pos.wrapping_add(8));
    if scaled {
        for n in [3, 4, 5] {
            x.r[0] = x.r[6];
            let v = x.r[n];
            x.mul(0, v);
            x.r[n] = x.r[0];
        }
    }
    x.r[0] = h.f32_at(m(0x1c));
    x.r[2] = h.f32_at(m(0x10));
    x.r[7] = h.f32_at(m(0x14));
    let (r3, r4, r5) = (x.r[3], x.r[4], x.r[5]);
    x.mul(2, r4);
    x.r[1] = x.r[0];
    x.mul(1, r5);
    let t = x.r[2];
    x.add(1, t);
    x.r[2] = h.f32_at(m(4));
    x.mul(2, r3);
    let t = x.r[2];
    x.add(1, t);
    x.add(1, h.f32_at(m(0x28)));
    x.mul(7, r4);
    h.put_f32(pos, x.r[1]);
    x.r[1] = h.f32_at(m(0x20));
    x.r[2] = x.r[1];
    x.mul(2, r5);
    let t = x.r[7];
    x.add(2, t);
    x.r[7] = h.f32_at(m(8));
    x.mul(7, r3);
    let t = x.r[7];
    x.add(2, t);
    x.add(2, h.f32_at(m(0x2c)));
    h.put_f32(pos.wrapping_add(4), x.r[2]);
    x.r[2] = h.f32_at(m(0x24));
    x.r[7] = x.r[2];
    x.mul(7, r5);
    x.r[5] = h.f32_at(m(0x18));
    x.mul(5, r4);
    x.r[4] = h.f32_at(m(0xc));
    let t = x.r[5];
    x.add(7, t);
    x.mul(4, r3);
    let t = x.r[4];
    x.add(7, t);
    x.add(7, h.f32_at(m(0x30)));
    h.put_f32(pos.wrapping_add(8), x.r[7]);

    // The look vector by the same rotation.
    x.r[3] = h.f32_at(look);
    x.r[4] = h.f32_at(look.wrapping_add(4));
    x.r[5] = h.f32_at(look.wrapping_add(8));
    if scaled {
        let s = x.r[6];
        x.mul(3, s);
        x.mul(4, s);
        x.mul(5, s);
    }
    let (r3, r4, r5) = (x.r[3], x.r[4], x.r[5]);
    x.r[6] = h.f32_at(m(0x10));
    x.mul(0, r5);
    x.mul(6, r4);
    let t = x.r[6];
    x.add(0, t);
    x.r[6] = h.f32_at(m(4));
    x.mul(6, r3);
    let t = x.r[6];
    x.add(0, t);
    h.put_f32(look, x.r[0]);
    x.r[0] = h.f32_at(m(0x14));
    x.mul(0, r4);
    x.mul(1, r5);
    let t = x.r[0];
    x.add(1, t);
    x.r[0] = h.f32_at(m(8));
    x.mul(0, r3);
    let t = x.r[0];
    x.add(1, t);
    x.r[0] = h.f32_at(m(0x18));
    x.mul(0, r4);
    x.mul(2, r5);
    let t = x.r[0];
    x.add(2, t);
    x.r[0] = h.f32_at(m(0xc));
    x.mul(0, r3);
    let t = x.r[0];
    x.add(2, t);
    h.put_f32(look.wrapping_add(4), x.r[1]);
    h.put_f32(look.wrapping_add(8), x.r[2]);
}

/// `e0c70 (word: ecx, object: ebx)`. The pushed `ecx` (`entry - 4`) is the
/// byte `1d5120` answers into.
pub async fn crouch_walk<H: Callout>(h: &mut H, entry: u32, word: u32, object: u32, x: &mut Xmm) {
    let out = entry.wrapping_sub(4);
    h.write_u32(out, word);
    h.enter(entry.wrapping_sub(CROUCH_WALK_FRAME_BYTES));
    let body = h.body(Datum(object));
    let def = h.definition(h.read_u32(body));
    let mut walked = false;
    if h.read_u8(body.wrapping_add(0x3aa)) != 0 && h.read_u32(body.wrapping_add(0xb4)) != NONE {
        let unit = unit_row(h, h.read_u32(body.wrapping_add(0xb4)));
        let record = current_record(h, unit);
        if record != NONE {
            x.r[0] = h.f32_at(h.read_u32(CLOCK).wrapping_add(4));
            let table = h.read_u32(def.wrapping_add(0x290)).wrapping_add(0x20);
            x.mul(0, h.f32_at(K_WALK));
            let eax = h.read_u8(body.wrapping_add(0x3aa)) as i8 as i32 as u32;
            let args = [unit, record, 9, table, x.r[0].to_bits(), out];
            let c = GuestCall::new(WALK).eax(eax).ecx(unit).edx(record).ebx(object).esi(body).edi(table).args(args);
            let r = xcall(h, x, "biped crouch walk 1d5120", c).await;
            if r.eax as u8 != 0 {
                let byte = h.read_u8(out);
                h.write_u8(body.wrapping_add(0x3aa), byte);
                h.write_u8(body.wrapping_add(0x349), h.read_u8(body.wrapping_add(0x349)) & 0x9f);
                xcall(h, x, "biped crouch walk request 1c3770", GuestCall::new(REQUEST).args([object, 0])).await;
                walked = true;
            }
        }
    }
    if !walked {
        h.write_u32(body.wrapping_add(0x134), h.read_u32(body.wrapping_add(0x134)) | 0x0080_0000);
    }
    h.write_u8(body.wrapping_add(0x349), h.read_u8(body.wrapping_add(0x349)) & 0x9f);
}

/// `e2e90 (object: eax, record: ebx, word: edi, kind, byte, out: stack)`;
/// `ret 0xc`.
#[allow(clippy::too_many_arguments)]
pub async fn state_record<H: Callout>(h: &mut H, entry: u32, object: u32, record: u32, word: u32, kind: u32, byte: u32, out: u32, x: &mut Xmm) {
    // `ebp`, then `esi` around `1cb920`.
    h.enter(entry.wrapping_sub(8));
    let body = h.body(Datum(object));
    if h.read_u16(body.wrapping_add(0x34c)) == 1 {
        return;
    }
    match h.read_u8(body.wrapping_add(0x3dc)) {
        2 => {
            let block = body.wrapping_add(h.read_u16(body.wrapping_add(0x12a)) as i16 as i32 as u32);
            let c = GuestCall::new(BLOCK_HAS).eax(block).ebx(record).esi(BLOCK_NAME).edi(word);
            if xcall(h, x, "biped state record block 1cb920", c).await.eax as u8 != 0 {
                h.write_u32(record, BLOCK_NAME);
            }
        }
        5 => h.write_u32(record, STATE5_NAME),
        _ => {}
    }
    if h.read_u32(word) != STEP_WORD {
        return;
    }
    if let Some(&name) = KIND_NAMES.get(kind.wrapping_sub(1) as usize) {
        h.write_u32(word, name);
    }
    if kind != 0 {
        h.write_u8(out, byte as u8);
    }
}
