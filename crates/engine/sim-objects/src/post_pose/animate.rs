//! `bdb60 (count: eax, mask: ecx, object: edx, skeleton, block, out)`;
//! `ret c`: the animation's orientations for one object, transcribed from
//! the retail function. `bd090` calls it per animated object, and so does
//! the pose request `bd610`.
//!
//! The frame is the four saved registers, `ebx`, `ebp`, `esi` and `edi` at
//! `entry - 4` down to `entry - 10`, and nothing else. Retail keeps the
//! count in `esi`, the mask in `edi`, the object in `ebx` and the block
//! (stack 1, the animation manager at `body + (i16 [+12a])`) in `ebp`, and
//! reads the skeleton (stack 0) and the orientations `out` (stack 2) from
//! its argument slots before each call.
//!
//! 1. With a mask, the count drops to one past the mask's highest set bit
//!    below the count (`13e530`, [`highest_bit`], run here: it calls
//!    nothing and keeps nothing).
//! 2. A count of 0 stops.
//! 3. A valid block (dword `+68` and dword `+0` not none, word `+6` not
//!    `ffff`): the element `1daea0(edx graph; clip [+4])` of the graph its
//!    tag `[+0]` names, then the base pose `1cd590(block, skeleton, 1.0,
//!    mask, out, 0, object)`.
//! 4. The layers `bd970(object, skeleton, block, mask, count, out)`.
//! 5. The type pose `109050(ebx object; mask, count, out)`.
//! 6. With block byte `+65` set and byte `+67` bit 1 clear, `1d9470(eax
//!    block + 64, ecx out, ebx count as i16; mask, body + (i16 body
//!    [+10e]))`.
//!
//! Each callee is one [`Callout::call`] at retail's `ESP` (below the saved
//! registers, `GuestMem::enter`) with the registers retail has there. A
//! register retail leaves as the last callee left it is unset, so the
//! live call keeps the CPU's. The installed host
//! (`sim_bridge::sim_post_pose::NestedCalls`) runs `109050` as Rust, its
//! kernel `object_update::type_pose`.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::addr::*;
use super::{NONE, sx16};
use crate::callout::Callout;
use crate::fields::Fields;
use crate::kinds::biped::tail;
use crate::scenery::{AnimationBlock, block_tail};
use crate::damage::guest::GuestMem;

/// Bytes of the frame below the entry's `ESP`: the four saved registers.
pub const FRAME_BYTES: u32 = 0x10;

/// The registers at `bdb60`'s first instruction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct In {
    pub count: u32,
    pub mask: u32,
    pub object: u32,
    /// `ebx`, `ebp`, `esi` and `edi`, which retail pushes in that order.
    pub saved: [u32; 4],
}

/// `bdb60`, entered at `entry` (the return address). `eax` at its return.
pub async fn animate<H: Callout>(h: &mut H, entry: u32, r: In) -> u32 {
    let s = entry.wrapping_sub(FRAME_BYTES);
    for (i, v) in r.saved.into_iter().enumerate() {
        h.write_u32(entry.wrapping_sub(4 * (i as u32 + 1)), v);
    }
    h.enter(s);
    let arg = |h: &H, n: u32| h.read_u32(entry.wrapping_add(4 + 4 * n));
    let block = arg(&*h, 1);
    let (mask, object) = (r.mask, r.object);
    let mut count = r.count;
    let mut eax = count;
    if mask != 0 {
        eax = highest_bit(&*h, count, mask);
        if (eax as i32) >= 0 {
            eax = eax.wrapping_add(1);
            if (eax as i32) < (count as i32) {
                count = eax;
            }
        }
    }
    if count == 0 {
        return eax;
    }
    // `or ecx, -1` before the block test; the base pose leaves its own.
    let mut ecx = Some(NONE);
    let tag = h.field(block, AnimationBlock::TAG);
    if h.field(block, AnimationBlock::STATE) != NONE && tag != NONE && h.field(block, AnimationBlock::INDEX) != 0xffff {
        let clip = u32::from(h.field(block, AnimationBlock::KEY_LOW)) | u32::from(h.field(block, AnimationBlock::INDEX)) << 16;
        let graph = h.definition(tag);
        h.call(
            "animate: graph element 1daea0",
            GuestCall::new(GRAPH_ELEMENT)
                .eax((tag & 0xffff) << 4)
                .ecx(clip)
                .edx(graph)
                .ebx(object)
                .esi(count)
                .edi(mask)
                .args([clip]),
        )
        .await;
        let (skeleton, out) = (arg(&*h, 0), arg(&*h, 2));
        // `edx` is as `1daea0` left it.
        let c = GuestCall::new(BASE_POSE).eax(out).ecx(skeleton).ebx(object).esi(count).edi(mask);
        h.call("animate: base pose 1cd590", c.args([block, skeleton, ONE, mask, out, 0, object])).await;
        ecx = None;
    }
    let (skeleton, out) = (arg(&*h, 0), arg(&*h, 2));
    let mut c = GuestCall::new(LAYERS).eax(skeleton).edx(out).ebx(object).esi(count).edi(mask);
    c.ecx = ecx;
    h.call("animate: layers bd970", c.args([object, skeleton, block, mask, count, out])).await;
    let out = arg(&*h, 2);
    // `eax` and `edx` are as `bd970` left them.
    let c = GuestCall::new(TYPE_POSE).ecx(out).ebx(object).esi(count).edi(mask).args([mask, count, out]);
    let eax = h.call("animate: type pose 109050", c).await.eax;
    let on = h.field(block, block_tail::POSE_ON);
    let eax = (eax & !0xff) | u32::from(on);
    if on == 0 || h.field(block, block_tail::POSE_FLAGS) & 2 != 0 {
        return eax;
    }
    let body = h.body(Datum(object));
    let node = sx16(h.field(body, tail::ORIENTATION_OFFSET) as u16).wrapping_add(body);
    let out = arg(&*h, 2);
    let c = GuestCall::new(BLEND)
        .eax(block.wrapping_add(block_tail::BLEND_AT))
        .ecx(out)
        .edx(node)
        .ebx(sx16(count as u16))
        .esi(count)
        .edi(mask)
        .args([mask, node]);
    h.call("animate: blend 1d9470", c).await.eax
}

/// The 1.0 `bdb60` hands the base pose.
const ONE: u32 = 0x3f80_0000;

/// `13e530(eax count, edi mask) -> eax`: the index of the highest bit set
/// in the mask's first `count` bits, or -1. The last word, masked to the
/// count's bits, first; then each word below it.
pub fn highest_bit<H: GuestMem + ?Sized>(h: &H, count: u32, mask: u32) -> u32 {
    let words = (count.wrapping_add(0x1f) as i32 >> 5) as u32;
    let low = count & 0x1f;
    let keep = if low == 0 { u32::MAX } else { u32::MAX >> (32 - low) };
    let last = h.read_u32(mask.wrapping_add(words.wrapping_mul(4)).wrapping_sub(4)) & keep;
    let mut eax = bsr(last);
    if (eax as i32) >= 0 {
        eax = (words << 5).wrapping_add(eax).wrapping_sub(0x20);
    }
    if eax == NONE {
        let mut k = words.wrapping_sub(2);
        let mut base = k << 5;
        while (k as i32) >= 0 {
            eax = bsr(h.read_u32(mask.wrapping_add(k.wrapping_mul(4))));
            if (eax as i32) >= 0 {
                eax = eax.wrapping_add(base);
            }
            k = k.wrapping_sub(1);
            base = base.wrapping_sub(0x20);
            if eax != NONE {
                break;
            }
        }
    }
    eax
}

/// `bsr` as `13e530` uses it: -1 for 0.
fn bsr(w: u32) -> u32 {
    if w == 0 { NONE } else { 31 - w.leading_zeros() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::damage::guest::fake::Mem;

    const M: u32 = 0x1000;

    fn mask(words: &[u32]) -> Mem {
        let mut m = Mem::new();
        for (i, &w) in words.iter().enumerate() {
            m.write_u32(M + 4 * i as u32, w);
        }
        m
    }

    #[test]
    fn the_highest_bit_reads_the_last_word_masked_to_the_count() {
        // 40 bits: word 1 keeps its low 8.
        assert_eq!(highest_bit(&mask(&[0, 0x0000_0180]), 40, M), 32 + 7);
        assert_eq!(highest_bit(&mask(&[0x8000_0001, 0xffff_ff00]), 40, M), 31);
        assert_eq!(highest_bit(&mask(&[0x10, 0x01]), 40, M), 32);
        // A whole word: no bits masked off.
        assert_eq!(highest_bit(&mask(&[0, 0x8000_0000]), 64, M), 63);
        assert_eq!(highest_bit(&mask(&[0x4]), 32, M), 2);
    }

    #[test]
    fn the_highest_bit_walks_down_the_words_below() {
        assert_eq!(highest_bit(&mask(&[0x1, 0, 0]), 96, M), 0);
        assert_eq!(highest_bit(&mask(&[0x1, 0x2, 0]), 96, M), 33);
        assert_eq!(highest_bit(&mask(&[0, 0, 0]), 96, M), NONE);
        // Count 5 reads word 0 masked to five bits, and no word below.
        assert_eq!(highest_bit(&mask(&[0xffff_ffe0]), 5, M), NONE);
        assert_eq!(highest_bit(&mask(&[0x11]), 5, M), 4);
    }
}
