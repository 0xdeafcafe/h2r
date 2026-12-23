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
use crate::fields::Fields;
use crate::scenery::AnimationBlock;

guest_layout::layout! {
    /// `bd970`'s frame at `S`, and its arguments above the return address.
    pub struct Frame: 0x64 {
        /// The function's value.
        VALUE value @ 0x10: u32,
        /// The x87 operand: the tick sum, then the frame count.
        OPERAND operand @ 0x14: u32,
        /// The layer's clip.
        CLIP clip @ 0x18: u32,
        /// The layer index, -1 first.
        INDEX index @ 0x24: u16,
        /// The animation channel.
        CHANNEL channel @ 0x28: [u32; 8],
        /// The object (the argument).
        OBJECT object @ 0x4c: u32,
        /// The block.
        BLOCK block @ 0x54: u32,
        /// The mask.
        MASK mask @ 0x58: u32,
        /// The count.
        COUNT count @ 0x5c: u32,
        /// The output.
        OUT out @ 0x60: u32,
    }
}

guest_layout::layout! {
    /// The channel the layers build (`20` bytes).
    pub struct Channel: 0x20 {
        /// The graph tag, -1 first.
        TAG tag @ 0x00: u32,
        /// The clip's low word, then `ffff`; with [`Channel::CLIP_HIGH`] the packed clip.
        PACKED packed @ 0x04: u32,
        CLIP_LOW clip_low @ 0x04: u16,
        /// The clip's graph index.
        CLIP_HIGH clip_high @ 0x06: u16,
        NONE_A none_a @ 0x08: u32,
        NONE_B none_b @ 0x0c: u8,
        NONE_C none_c @ 0x0d: u8,
        NONE_WORD none_word @ 0x0e: u16,
        ZERO_A zero_a @ 0x10: u8,
        ZERO_B zero_b @ 0x11: u8,
        ZERO_WORD zero_word @ 0x12: u16,
        WORD_A word_a @ 0x14: u16,
        WORD_B word_b @ 0x16: u16,
        /// The weight, 1.0.
        WEIGHT weight @ 0x18: u32,
    }
}

guest_layout::layout! {
    /// The block's graph.
    pub struct Graph: 0x4c {
        /// The layer count.
        COUNT count @ 0x44: u32,
        /// The layer records.
        RECORDS records @ 0x48: u32,
    }
}

guest_layout::layout! {
    /// A layer record.
    pub struct Layer: 0x14 {
        /// The clip.
        CLIP clip @ 0x04: u32,
        /// The mode.
        MODE mode @ 0x0a: u16,
        /// The function name.
        NAME name @ 0x0c: u32,
    }
}

guest_layout::layout! {
    /// A clip's element.
    pub struct Element: 0x16 {
        /// The frame count.
        FRAMES frames @ 0x14: u16,
    }
}

guest_layout::layout! {
    /// The game time record.
    pub struct Time: 0xc {
        /// Seconds per tick.
        SECONDS seconds @ 4: u32,
        /// The tick.
        TICK tick @ 8: u32,
    }
}

/// The bytes `sub esp` reserves.
const LOCALS: u32 = 0x38;
/// The game time record.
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
    h.set_field(s, Frame::INDEX, 0xffff);
    let ch = l(Frame::CHANNEL.offset);
    h.set_field(ch, Channel::TAG, NONE);
    h.set_field(ch, Channel::CLIP_LOW, 0xffff);
    h.set_field(ch, Channel::CLIP_HIGH, 0xffff);
    h.set_field(ch, Channel::ZERO_A, 0);
    h.set_field(ch, Channel::ZERO_B, 0);
    h.set_field(ch, Channel::ZERO_WORD, 0);
    let one = h.read_u32(0x0045_dbc0);
    h.set_field(ch, Channel::WEIGHT, one);
    h.set_field(ch, Channel::WORD_A, 0);
    h.set_field(ch, Channel::WORD_B, 0);
    h.set_field(ch, Channel::NONE_A, NONE);
    h.set_field(ch, Channel::NONE_WORD, 0xffff);
    h.set_field(ch, Channel::NONE_B, 0xff);
    h.set_field(ch, Channel::NONE_C, 0xff);
    loop {
        let block = h.field(s, Frame::BLOCK);
        let graph = h.definition(h.field(block, AnimationBlock::STATE));
        let cx = h.field(s, Frame::INDEX).wrapping_add(1);
        let i = sx16(cx);
        if i as i32 >= h.field(graph, Graph::COUNT) as i32 {
            return i;
        }
        h.set_field(s, Frame::INDEX, cx);
        let records = h.field(graph, Graph::RECORDS);
        let record = records.wrapping_add(i.wrapping_mul(20));
        let clip = h.field(record, Layer::CLIP);
        let name = h.field(record, Layer::NAME);
        let mode = h.field(record, Layer::MODE);
        h.set_field(s, Frame::CLIP, clip);
        if (clip >> 16) as u16 != 0xffff {
            let c = GuestCall::new(GRAPH_RESOLVE).eax(clip >> 16).ecx(records).edx(graph).ebx(NONE).esi(clip).edi(name);
            h.call("layers: the clip's preload 1dd9d0", c.args([clip])).await;
        }
        if name == 0 {
            continue;
        }
        let block = h.field(s, Frame::BLOCK);
        if h.field(block, AnimationBlock::STATE) == NONE {
            continue;
        }
        let c = GuestCall::new(CHANNEL_SET).eax(block).edx(block).ebx(SEVEN_F).esi(clip).edi(name);
        let set = h.call("layers: the channel's clip 1cb410", c.args([l(Frame::CHANNEL.offset), clip, NONE, NONE, NONE, NONE])).await;
        if set.eax as u8 == 0 {
            continue;
        }
        let (mut eax, mut element) = (set.eax, 0);
        if h.field(ch, Channel::CLIP_HIGH) != 0xffff {
            let tag = h.field(ch, Channel::TAG);
            let graph = h.definition(tag);
            let packed = h.field(ch, Channel::PACKED);
            let c = GuestCall::new(GRAPH_ELEMENT).eax(packed).ecx((tag & 0xffff) << 4).edx(graph).ebx(SEVEN_F).esi(0).edi(name);
            element = h.call("layers: the channel's element 1daea0", c.args([packed])).await.eax;
            eax = element;
        }
        let object = h.field(s, Frame::OBJECT);
        let c = GuestCall::new(FUNCTION_VALUE).eax(eax).ecx(l(Frame::VALUE.offset)).edx(object).ebx(SEVEN_F).esi(element).edi(name);
        let value = h.call("layers: the function's value bab40", c.args([object, name, l(Frame::VALUE.offset)])).await;
        match mode {
            0 => {
                let frames = sx16(h.field(element, Element::FRAMES)).wrapping_sub(1);
                let mut f = Fp::modeled(r.mxcsr);
                let frame = f.mul(from_int(frames as i32), h.field(s, Frame::VALUE));
                if !f.exact() {
                    logging::gap!((), "layers bd970: MXCSR {:#x} unmasks the frame's mulss; the guest would trap", r.mxcsr);
                }
                let raised = f.mxcsr().unwrap_or(r.mxcsr) & !r.mxcsr & 0x3f;
                let mut c = GuestCall::new(CHANNEL_FRAME).eax(l(Frame::CHANNEL.offset)).ecx(value.ecx).ebx(SEVEN_F).esi(element).edi(name);
                c.mxcsr = Some((u32::MAX, raised));
                h.call("layers: the channel's frame 1c6560", c.args([frame])).await;
                let (mask, count, out) = (h.field(s, Frame::MASK), h.field(s, Frame::COUNT), h.field(s, Frame::OUT));
                let c = GuestCall::new(CHANNEL_EVALUATE).eax(mask).ecx(out).edx(count).ebx(l(Frame::CHANNEL.offset)).esi(element).edi(name);
                h.call("layers: the channel's pose 1c6f60", c.args([ONE, mask, count, out])).await;
            }
            1 => {
                if timed_frame(h, s, r, element, name).await.is_none() {
                    return logging::gap!(i, "layers bd970: the x87 model refuses the frame (control {:#x}); the layers stop", r.control);
                }
                let weight = h.field(s, Frame::VALUE);
                let (mask, count, out) = (h.field(s, Frame::MASK), h.field(s, Frame::COUNT), h.field(s, Frame::OUT));
                let c = GuestCall::new(CHANNEL_EVALUATE).eax(weight).ecx(count).edx(mask).ebx(l(Frame::CHANNEL.offset)).esi(element).edi(name);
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
    let sum = h.field(time, Time::TICK).wrapping_add(h.field(s, Frame::OBJECT));
    h.set_field(s, Frame::OPERAND, sum);
    let mut x = model(r.control);
    ok(fp::ld_int(&mut x, i64::from(sum as i32)))?;
    if (sum as i32) < 0 {
        ok(fp::arith(&mut x, arith_op::ADD, 0, src_kind::F32, u64::from(h.read_u32(TWO_32))))?;
    }
    ok(fp::arith(&mut x, arith_op::MUL, 0, src_kind::F32, u64::from(h.field(time, Time::SECONDS))))?;
    let frames = sx16(h.field(element, Element::FRAMES));
    h.set_field(s, Frame::OPERAND, frames);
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
    let mut c = GuestCall::new(CHANNEL_FRAME).eax(l(Frame::CHANNEL.offset)).ecx(left.ecx).ebx(SEVEN_F).esi(element).edi(name);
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
