//! `10f430 (eax flags; stack: object, a1..a6) -> al`, `ret 0x1c`: the
//! animation notice, as a kernel over a [`Callout`] host, transcribed from
//! `h2 disasm` (docs/engine/sim-bridge/lifted-to-rust-map.md, "Unit
//! animation requests"). `A` is the object's animation block (body plus
//! the word at `+12a`), `C` its channels block (body plus the word at
//! `+33e`).
//!
//! The speed `1137b0`, a leaf, runs as Rust
//! ([`crate::biped::notice::speed_of`]), its arguments and return address
//! written below `E-14` as retail's call leaves them. Every other callee is
//! a guest call at retail's `ESP` (`E-14`) and registers. The biped's own callers
//! run the same notice over the biped host ([`crate::biped::notice`]).

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::anim_leaves::{anim_block, channels};
use crate::biped::notice::{PROBE, speed_of};
use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::scenery::block_tail;
use crate::unit_part::UnitPart;

const NONE: u32 = u32::MAX;

/// `10f430`'s frame (`push ecx` and four pushes): its calls are made at
/// the entry `ESP` less this, and the block's earlier name is kept at
/// `E-4`.
pub const FRAME: u32 = 0x14;

/// The image's words and the guest callees, by address.
/// The guest functions.
pub mod callee {
    /// `1cd070 (eax name, ecx block; a1, a2, a3, flags, 3f) -> al`, `ret 0x14`.
    pub const START: u32 = 0x001c_d070;
    /// `113740 (eax object)`: the channels reset.
    pub const RESET: u32 = 0x0011_3740;
    /// `1cc0a0 (esi block) -> al`: whether the block is busy.
    pub const BUSY: u32 = 0x001c_c0a0;
    /// `ba350 (esi object; rate)`, `ret 4`: the object's animation rate.
    pub const RATE: u32 = 0x000b_a350;
    /// `113410 (object)`, `ret 4`: the channels update.
    pub const UPDATE: u32 = 0x0011_3410;
}

/// The guest globals and image constants.
pub mod global {
    /// `[468684 + 8k]` (k < 4): a name, and at `+4` the block name it
    /// stands for.
    pub const NAME_TABLE: u32 = 0x0046_8684;
    /// The split-screen byte that suppresses the second-player flag.
    pub const SPLIT_FLAG: u32 = 0x0051_07f8;
    /// The speed's base, its slow value and the floor it must pass.
    pub const K_BASE: u32 = 0x0044_54e4;
    pub const K_SLOW: u32 = 0x0045_dcd0;
    pub const K_ZERO: u32 = 0x0045_dbd8;
}

/// `10f430`. `entry` is the entry `ESP` (the typed entry; `111650`'s
/// call; `10ff40` and `e18d0`, which write retail's call and pushes with
/// [`crate::callout::inline_frame`]): the calls go at `E-14`, and the stack
/// words retail writes (the earlier name at `E-4`, the change byte over
/// `a1` at `E+8`, the speed over `a6` at `E+1c`) are written. `None` writes
/// none and calls at the host's `ESP`. Answers `eax`, whose low
/// byte callers read.
///
/// The block name (`A+7c`) sets bit `20` of the flags when it is `a4` (or
/// `a4` is [`PROBE`]), else bit `40` when the table of four names maps
/// `a4` to it; a link at body `+13c` outside split screen sets `200`. A
/// request that is [`PROBE`] twice over (`a1` and `a4`) answers 1; else
/// `1cd070` starts it and a false answer ends the notice. The change: when
/// the block's earlier name (`A+70`) is `a1` or `a1` is [`PROBE`], the
/// byte `a6`, else always. A change resets the channels (`113740`) and sets
/// bit 1 of `C+0` to `1cc0a0`'s answer; with neither a change nor a move
/// (`a4` the block name or [`PROBE`], and no `a6`) the notice ends. Last
/// the speed (`1137b0`, the change byte its flag, `a5` its floor): above
/// `[45dbd8]` with bit 4 of `A+6c` clear it is the object's rate
/// (`ba350`); then `113410`.
pub async fn notice<H: Callout>(h: &mut H, entry: Option<u32>, flags: u32, object: u32, a: [u32; 6]) -> u32 {
    let [a1, a2, a3, a4, a5, a6] = a;
    let body = h.body(Datum(object));
    let block = anim_block(h, body);
    let c = channels(h, body);
    let name = h.field(block, block_tail::OVERLAY_NAME);
    let before = h.field(block, block_tail::STATE_NAME);
    if let Some(e) = entry {
        h.place(e.wrapping_sub(FRAME));
        h.write_u32(e.wrapping_sub(4), before);
    }
    let mut ebx = flags;
    if name != NONE {
        if name == a4 || a4 == PROBE {
            ebx |= 0x20;
        } else {
            let mapped = (0..4u32)
                .find(|&k| h.read_u32(global::NAME_TABLE.wrapping_add(8 * k)) == a4)
                .map_or(NONE, |k| h.read_u32(global::NAME_TABLE.wrapping_add(8 * k + 4)));
            if name == mapped {
                ebx |= 0x40;
            }
        }
    }
    if h.field(kind_part(body), UnitPart::PLAYER).0 != NONE && h.read_u8(global::SPLIT_FLAG) == 0 {
        ebx |= 0x200;
    }
    if a1 == PROBE && a4 == a1 {
        ebx = (ebx & !0xff) | 1;
    } else {
        let g = GuestCall::new(callee::START)
            .eax(a4)
            .ecx(block)
            .edx(a4)
            .ebx(ebx)
            .esi(block)
            .edi(c)
            .args([a1, a2, a3, ebx, 0x3f]);
        let r = h.call("unit notice start 1cd070", g).await.eax;
        ebx = (ebx & !0xff) | (r & 0xff);
        if r as u8 == 0 {
            return r;
        }
    }
    let a6b = a6 as u8;
    let change = if before == a1 || a1 == PROBE { a6b != 0 } else { true };
    if let Some(e) = entry {
        h.write_u8(e.wrapping_add(8), u8::from(change));
    }
    let moves = !((name == a4 || a4 == PROBE) && a6b == 0);
    if change {
        let g = GuestCall::new(callee::RESET).eax(object).ebx(ebx).esi(block).edi(c);
        let r = h.call("unit notice reset 113740", g).await;
        let g = GuestCall::new(callee::BUSY).eax(r.eax).ebx(ebx).esi(block).edi(c);
        let busy = h.call("unit notice busy 1cc0a0", g).await.eax as u8 != 0;
        let byte = h.read_u8(c);
        h.write_u8(c, if busy { byte | 2 } else { byte & !2 });
    } else if !moves {
        return (a1 & !0xff) | (ebx & 0xff);
    }
    if let Some(e) = entry {
        // `call 1137b0` at `10f574` (`0`, `a5`): the frame it leaves.
        crate::callout::inline_frame(h, e.wrapping_sub(FRAME), 0x0010_f579, &[0, a5], 0, &[]);
    }
    let speed = speed_of(
        h.f32_at(global::K_BASE),
        h.f32_at(global::K_SLOW),
        a4,
        name,
        u8::from(change),
        f32::from_bits(a5),
    );
    if let Some(e) = entry {
        h.write_u32(e.wrapping_add(0x1c), speed.to_bits());
    }
    let mut esi = block;
    let bit4 = u32::from(h.field(block, block_tail::FLAGS)) >> 4;
    if speed > h.f32_at(global::K_ZERO) && bit4 & 1 == 0 {
        let g = GuestCall::new(callee::RATE)
            .eax(a4)
            .ecx(bit4)
            .edx(speed.to_bits())
            .ebx(ebx)
            .esi(object)
            .edi(c)
            .args([speed.to_bits()]);
        h.call("unit notice rate ba350", g).await;
        esi = object;
    }
    let g = GuestCall::new(callee::UPDATE).eax(object).ebx(ebx).esi(esi).edi(c).args([object]);
    let r = h.call("unit notice update 113410", g).await.eax;
    (r & !0xff) | (ebx & 0xff)
}
