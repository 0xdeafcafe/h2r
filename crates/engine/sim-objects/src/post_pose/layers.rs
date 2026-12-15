//! `bd970 (object, skeleton, block, mask, count, out)`; `ret 18`: the
//! object's animation layers, transcribed from the retail function. The
//! animate `bdb60` calls it after the base pose, and so does the first
//! person's weapon pose (`167841`).
//!
//! `sub esp, 38`, then `ebx`, `ebp`, `esi`, `edi`; `S` is `ESP` after them
//! ([`frame`]), the arguments at `S+4c`. Retail builds an animation channel
//! at `S+28` (`20` bytes: tag -1, clip `ffff:ffff`, -1, `ff ff`, `ffff`,
//! four zero bytes and two zero words, weight 1.0, 0.0) and keeps the layer
//! index as a word at `S+24` (-1 first), the clip at `S+18`, the function
//! value at `S+10` and the x87 operands at `S+14`.
//!
//! For each layer `i` of the block's graph (`[block + 68]`'s definition,
//! count `+44`, `20`-byte records at `+48`; the record's clip `+4`, function
//! name `+c`, mode word `+a`):
//!
//! 1. A clip with a graph index (high word not `ffff`): the preload
//!    `1dd9d0(edx graph; clip)`.
//! 2. No function name, or a block without a graph: the next layer.
//! 3. `1cb410(eax block, ebx 7f; &channel, clip, -1, -1, -1, -1)`; `al` 0:
//!    the next layer.
//! 4. The channel's element (`1daea0(edx graph; clip)` when its clip has
//!    one, else 0) and the function's value `bab40(object, name, &S+10)`.
//! 5. Mode 0: the frame `(i16 [element + 14] - 1) * value` (`cvtsi2ss`,
//!    `mulss`, under the guest's MXCSR) into the channel (`1c6560`), then
//!    `1c6f60(ebx channel; 1.0, mask, count, out)`. Mode 1: the frame
//!    `fmod(((ticks + object) as u32) * seconds * [45dc6c], i16 [element +
//!    14])` on the x87 (`fild`, `fadd` of 2^32 for a negative sum, `fmul`,
//!    `fmul`, `fild`, `_CIfmod`, `fstp dword`) into the channel, then
//!    `1c6f60(ebx channel; value, mask, count, out)`. Another mode: the
//!    next layer.
//!
//! `eax` at the return is the index past the last layer. Every callee is a
//! guest call at retail's `ESP` with retail's registers: they belong to the
//! animation graph and channel code (`1dd9d0`, `1cb410`, `1daea0`,
//! `1c6560`, `1c6f60`), the object functions (`bab40`) and the CRT
//! (`_CIfmod`). The x87 sequences run on the `x87` model under the entry's
//! control word; what they leave in the status word goes out on the call
//! that follows them ([`GuestCall::x87_status`]), and the `mulss` flags on
//! the frame call ([`GuestCall::mxcsr`]).

use guest_layout::entry::GuestCall;
use sim_core::det::{Fp, from_int};
use x87::abi::{self as fp, SW_C1, X87Abi, arith_op, src_kind};

use super::addr::*;
use super::{NONE, sx16};
use crate::callout::Callout;

/// The bytes `sub esp` reserves.
const LOCALS: u32 = 0x38;
/// The channel, in the frame.
pub const CHANNEL: u32 = 0x28;
/// The function value, in the frame.
pub const VALUE: u32 = 0x10;
/// The game time record: `+4` seconds per tick (`f32`), `+8` the tick.
const TIME: u32 = 0x0051_0c54;
/// `[45dbb8]`: 2^32, for a negative `fild`. `[45dc6c]`: the frame rate.
const TWO_32: u32 = 0x0045_dbb8;
const RATE: u32 = 0x0045_dc6c;
/// 1.0, the mode 0 weight; `[45dbc0]` holds the same.
const ONE: u32 = 0x3f80_0000;
/// `ebx` at the calls after `1cb410`'s.
const SEVEN_F: u32 = 0x7f;

/// `S`, `ESP` after the saved registers, for the entry `ESP` `entry`.
pub fn frame(entry: u32) -> u32 {
    entry.wrapping_sub(LOCALS).wrapping_sub(16)
}

/// The registers `bd970` saves, and the float environment it runs under.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct In {
    /// `ebx`, `ebp`, `esi` and `edi`, which retail pushes in that order.
    pub saved: [u32; 4],
    pub mxcsr: u32,
    /// The x87 control word.
    pub control: u16,
}

/// `bd970`, entered at `entry` (the return address). `eax` at its return.
pub async fn layers<H: Callout>(h: &mut H, entry: u32, r: In) -> u32 {
    let s = frame(entry);
    let l = move |o: u32| s.wrapping_add(o);
    // 0.0 at `E-4` before `edi` is pushed, then the registers.
    h.write_u32(entry.wrapping_sub(4), 0);
    for (k, &v) in r.saved.iter().enumerate() {
        h.write_u32(l(0xc - 4 * k as u32), v);
    }
    h.enter(s);
    // The channel, and the layer index -1.
    h.write_u16(l(0x24), 0xffff);
    h.write_u32(l(0x28), NONE);
    h.write_u16(l(0x2c), 0xffff);
    h.write_u16(l(0x2e), 0xffff);
    h.write_u8(l(0x38), 0);
    h.write_u8(l(0x39), 0);
    h.write_u16(l(0x3a), 0);
    h.write_u32(l(0x40), h.read_u32(0x0045_dbc0));
    h.write_u16(l(0x3c), 0);
    h.write_u16(l(0x3e), 0);
    h.write_u32(l(0x30), NONE);
    h.write_u16(l(0x36), 0xffff);
    h.write_u8(l(0x34), 0xff);
    h.write_u8(l(0x35), 0xff);
    loop {
        let block = h.read_u32(l(0x54));
        let graph = h.definition(h.read_u32(block.wrapping_add(0x68)));
        let cx = h.read_u16(l(0x24)).wrapping_add(1);
        let i = sx16(cx);
        if i as i32 >= h.read_u32(graph.wrapping_add(0x44)) as i32 {
            return i;
        }
        h.write_u16(l(0x24), cx);
        let records = h.read_u32(graph.wrapping_add(0x48));
        let record = records.wrapping_add(i.wrapping_mul(20));
        let clip = h.read_u32(record.wrapping_add(4));
        let name = h.read_u32(record.wrapping_add(0xc));
        let mode = h.read_u16(record.wrapping_add(0xa));
        h.write_u32(l(0x18), clip);
        if (clip >> 16) as u16 != 0xffff {
            let c = GuestCall::new(GRAPH_RESOLVE).eax(clip >> 16).ecx(records).edx(graph).ebx(NONE).esi(clip).edi(name);
            h.call("layers: the clip's preload 1dd9d0", c.args([clip])).await;
        }
        if name == 0 {
            continue;
        }
        let block = h.read_u32(l(0x54));
        if h.read_u32(block.wrapping_add(0x68)) == NONE {
            continue;
        }
        let c = GuestCall::new(CHANNEL_SET).eax(block).edx(block).ebx(SEVEN_F).esi(clip).edi(name);
        let set = h.call("layers: the channel's clip 1cb410", c.args([l(CHANNEL), clip, NONE, NONE, NONE, NONE])).await;
        if set.eax as u8 == 0 {
            continue;
        }
        let (mut eax, mut element) = (set.eax, 0);
        if h.read_u16(l(0x2e)) != 0xffff {
            let tag = h.read_u32(l(0x28));
            let graph = h.definition(tag);
            let packed = h.read_u32(l(0x2c));
            let c = GuestCall::new(GRAPH_ELEMENT).eax(packed).ecx((tag & 0xffff) << 4).edx(graph).ebx(SEVEN_F).esi(0).edi(name);
            element = h.call("layers: the channel's element 1daea0", c.args([packed])).await.eax;
            eax = element;
        }
        let object = h.read_u32(l(0x4c));
        let c = GuestCall::new(FUNCTION_VALUE).eax(eax).ecx(l(VALUE)).edx(object).ebx(SEVEN_F).esi(element).edi(name);
        let value = h.call("layers: the function's value bab40", c.args([object, name, l(VALUE)])).await;
        match mode {
            0 => {
                let frames = sx16(h.read_u16(element.wrapping_add(0x14))).wrapping_sub(1);
                let mut f = Fp::modeled(r.mxcsr);
                let frame = f.mul(from_int(frames as i32), h.read_u32(l(VALUE)));
                if !f.exact() {
                    logging::gap!((), "layers bd970: MXCSR {:#x} unmasks the frame's mulss; the guest would trap", r.mxcsr);
                }
                let raised = f.mxcsr().unwrap_or(r.mxcsr) & !r.mxcsr & 0x3f;
                let mut c = GuestCall::new(CHANNEL_FRAME).eax(l(CHANNEL)).ecx(value.ecx).ebx(SEVEN_F).esi(element).edi(name);
                c.mxcsr = Some((u32::MAX, raised));
                h.call("layers: the channel's frame 1c6560", c.args([frame])).await;
                let (mask, count, out) = (h.read_u32(l(0x58)), h.read_u32(l(0x5c)), h.read_u32(l(0x60)));
                let c = GuestCall::new(CHANNEL_EVALUATE).eax(mask).ecx(out).edx(count).ebx(l(CHANNEL)).esi(element).edi(name);
                h.call("layers: the channel's pose 1c6f60", c.args([ONE, mask, count, out])).await;
            }
            1 => {
                if timed_frame(h, s, r, element, name).await.is_none() {
                    return logging::gap!(i, "layers bd970: the x87 model refuses the frame (control {:#x}); the layers stop", r.control);
                }
                let weight = h.read_u32(l(VALUE));
                let (mask, count, out) = (h.read_u32(l(0x58)), h.read_u32(l(0x5c)), h.read_u32(l(0x60)));
                let c = GuestCall::new(CHANNEL_EVALUATE).eax(weight).ecx(count).edx(mask).ebx(l(CHANNEL)).esi(element).edi(name);
                h.call("layers: the channel's pose 1c6f60", c.args([weight, mask, count, out])).await;
            }
            _ => {}
        }
    }
}

/// `bdaea`..`bdb2a`, mode 1: the frame on the x87, `_CIfmod`, and the
/// channel's frame `1c6560`. `None` when the model refuses an instruction.
async fn timed_frame<H: Callout>(h: &mut H, s: u32, r: In, element: u32, name: u32) -> Option<u32> {
    let l = move |o: u32| s.wrapping_add(o);
    let time = h.read_u32(TIME);
    let sum = h.read_u32(time.wrapping_add(8)).wrapping_add(h.read_u32(l(0x4c)));
    h.write_u32(l(0x14), sum);
    let mut x = model(r.control);
    ok(fp::ld_int(&mut x, i64::from(sum as i32)))?;
    if (sum as i32) < 0 {
        ok(fp::arith(&mut x, arith_op::ADD, 0, src_kind::F32, u64::from(h.read_u32(TWO_32))))?;
    }
    ok(fp::arith(&mut x, arith_op::MUL, 0, src_kind::F32, u64::from(h.read_u32(time.wrapping_add(4)))))?;
    let frames = sx16(h.read_u16(element.wrapping_add(0x14)));
    h.write_u32(l(0x14), frames);
    ok(fp::arith(&mut x, arith_op::MUL, 0, src_kind::F32, u64::from(h.read_u32(RATE))))?;
    ok(fp::ld_int(&mut x, i64::from(frames as i32)))?;
    let (rc, dividend) = fp::st_f80(&x, 1);
    ok(rc)?;
    let (rc, divisor) = fp::st_f80(&x, 0);
    ok(rc)?;
    let mut c = GuestCall::new(FMOD).eax(time).ecx(sum).edx(frames).ebx(SEVEN_F).esi(element).edi(name);
    c = c.st(dividend.value).st(divisor.value);
    c.x87_status = Some(effect(&x));
    let left = h.call("layers: the frame's fmod 373b6a", c).await;
    let Some(st0) = left.st0 else {
        return logging::gap!(None, "layers bd970: _CIfmod left nothing in st(0)");
    };
    // `push ecx; fstp dword [esp]`.
    let mut y = model(r.control);
    ok(fp::ld_f80(&mut y, st0))?;
    let (rc, store) = fp::st_f32(&y, 0);
    ok(rc)?;
    fp::store_commit(&mut y, store.status, true);
    let mut c = GuestCall::new(CHANNEL_FRAME).eax(l(CHANNEL)).ecx(left.ecx).ebx(SEVEN_F).esi(element).edi(name);
    c.x87_status = Some(effect(&y));
    h.call("layers: the channel's frame 1c6560", c.args([store.value])).await;
    Some(store.value)
}

/// A fresh x87 under `control`, its stack empty.
fn model(control: u16) -> X87Abi {
    let mut x = X87Abi::default();
    fp::init(&mut x);
    x.control = control;
    x
}

fn ok(rc: u32) -> Option<()> {
    (rc & fp::status::MASK == fp::status::OK).then_some(())
}

/// What the instructions run on `x` from [`model`] did to the status word,
/// as `(and, or)`: the exception flags added, C1 the last instruction's.
fn effect(x: &X87Abi) -> (u16, u16) {
    (!SW_C1, x.status & (SW_C1 | 0x7f))
}
