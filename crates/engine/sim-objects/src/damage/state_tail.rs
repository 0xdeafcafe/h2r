//! Three callees of a section's state change `da110` as typed kernels
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "State change callees"),
//! transcribed from `h2 disasm`: the spawn `d9e70`, the end `d9ff0` and the
//! region draw `da860`. `da110` runs them as Rust, each at the entry `ESP`
//! its call would have given it.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `d9e70` | `esi` owner, `edi` object, `ecx` the byte's word; stack: what, marker, byte; `ret 0c` | none |
//! | `d9ff0` | `eax` object; stack: word; `ret 4` | none |
//! | `da860` | stack: information, entry, word, mask; `ret 10` | none |
//!
//! `d9e70`'s frame is `0x100` bytes below the entry `ESP` (`e`); the area
//! record it builds and hands to `d6660`, `ba300` and `d6c80` is the
//! `0x88` bytes at `e-f8`, `b8d30`'s buffer at `e-70`.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::guest::ONE;
use super::section::draw;
use crate::callout::Callout;

pub const MARKER: u32 = 0x000b_8d30;
pub const DATA_INIT: u32 = 0x000d_6660;
pub const PLACE: u32 = 0x000b_a300;
pub const AREA: u32 = 0x000d_6c80;
pub const DESTROYED: u32 = 0x000d_6bc0;

/// The guest functions the three kernels call, for the lift's keep list.
pub const CALLS: &[u32] = &[MARKER, DATA_INIT, PLACE, AREA, DESTROYED];

/// The frames below the entry `ESP`: `d9e70` `sub esp, f8` and two
/// pushes, `d9ff0` `sub esp, 14` and four, `da860` `sub esp, 8` and four.
pub const SPAWN_FRAME: u32 = 0x100;
pub const END_FRAME: u32 = 0x24;
pub const REGIONS_FRAME: u32 = 0x18;

fn shl(n: u32) -> u32 {
    1u32 << (n & 31)
}

/// `d9e70 (esi: owner, edi: object, ecx: byte's word; stack: what,
/// marker, byte)`, entered at `e`: unless the marker (neither all ones nor
/// 0) is missing on the object (`b8d30` answers 0 in `ax`), an area
/// record at `e-f8` is filled for `what` (`d6660`), given the owner's
/// three words, the byte, a scale of 1.0 and the object's place
/// (`ba300`), and applied around the object by the area pass `d6c80`.
#[allow(clippy::too_many_arguments)]
pub async fn spawn<H: Callout + Send>(h: &mut H, e: u32, owner: u32, object: u32, ecx: u32, what: u32, marker: u32, byte: u8) {
    let f = e.wrapping_sub(SPAWN_FRAME);
    h.enter(f);
    let c = GuestCall::new(MARKER).ecx(ecx & !0xff).ebx(f.wrapping_add(0x90)).args([object, marker, 1]);
    let found = h.call("damage state spawn marker b8d30", c).await.eax as u16;
    if marker != u32::MAX && marker != 0 && found == 0 {
        return;
    }
    let record = f.wrapping_add(8);
    h.write_u16(f.wrapping_add(0x84), 0xffff);
    h.call("damage state spawn data d6660", GuestCall::new(DATA_INIT).edx(record).args([what])).await;
    let (a, c, b) = (h.read_u32(owner), h.read_u32(owner.wrapping_add(8)), h.read_u32(owner.wrapping_add(4)));
    let one = h.read_u32(ONE);
    h.write_u32(f.wrapping_add(0x10), a);
    h.write_u32(f.wrapping_add(0x18), c);
    h.write_u8(f.wrapping_add(0x8c), byte);
    h.write_u32(f.wrapping_add(0x14), b);
    h.write_u32(f.wrapping_add(0x5c), one);
    h.call("damage state spawn place ba300", GuestCall::new(PLACE).eax(f.wrapping_add(0x24)).ecx(object)).await;
    // The place's point and vectors copied where the area pass reads them.
    let (x, y, z) = (h.read_u32(f.wrapping_add(0xf0)), h.read_u32(f.wrapping_add(0xf4)), h.read_u32(f.wrapping_add(0xf8)));
    h.write_u32(f.wrapping_add(0x40), z);
    h.write_u32(f.wrapping_add(0x34), z);
    let w = h.read_u32(f.wrapping_add(0xcc));
    h.write_u32(f.wrapping_add(0x44), w);
    h.write_u32(f.wrapping_add(0x38), x);
    h.write_u32(f.wrapping_add(0x3c), y);
    h.write_u32(f.wrapping_add(0x2c), x);
    let w = h.read_u32(f.wrapping_add(0xd0));
    h.write_u32(f.wrapping_add(0x30), y);
    let v = h.read_u32(f.wrapping_add(0xd4));
    h.write_u32(f.wrapping_add(0x48), w);
    h.write_u32(f.wrapping_add(0x4c), v);
    h.write_u32(f.wrapping_add(0x20), object);
    h.call("damage state spawn area d6c80", GuestCall::new(AREA).args([record, u32::MAX])).await;
}

/// `d9ff0 (eax: object; stack: word)`, entered at `e`: the object's
/// definition `+38` names a second definition whose blocks (`+50` many of
/// `0x38` bytes at `+54`) list entries (`+1c` many of `0x10` bytes at
/// `+20`); each entry keyed by `word` with a tag (`+0c`) destroys
/// (`d6bc0`) every child of the object with that tag whose body has bit
/// 26 of `+4`.
pub async fn end<H: Callout + Send>(h: &mut H, e: u32, object: u32, word: u32) {
    h.enter(e.wrapping_sub(END_FRAME));
    let body = h.body(Datum(object));
    let second = h.read_u32(h.definition(h.read_u32(body)).wrapping_add(0x38));
    if second == u32::MAX {
        return;
    }
    let def = h.definition(second);
    let n = h.read_u32(def.wrapping_add(0x50)) as i32;
    for j in 0..n.max(0) as u32 {
        let block = h.read_u32(def.wrapping_add(0x54)).wrapping_add(j.wrapping_mul(0x38));
        let m = h.read_u32(block.wrapping_add(0x1c)) as i32;
        for k in 0..m.max(0) as u32 {
            let at = h.read_u32(block.wrapping_add(0x20)).wrapping_add(k.wrapping_mul(0x10));
            if h.read_u32(at) != word {
                continue;
            }
            let tag = h.read_u32(at.wrapping_add(0x0c));
            if tag == u32::MAX {
                continue;
            }
            let mut child = h.read_u32(body.wrapping_add(0x10));
            while child != u32::MAX {
                let cb = h.body(Datum(child));
                let flags = h.read_u32(cb.wrapping_add(4));
                let next = h.read_u32(cb.wrapping_add(0x0c));
                if (flags >> 26) & 1 != 0 && h.read_u32(cb) == tag {
                    h.call("damage state end destroyed d6bc0", GuestCall::new(DESTROYED).args([child])).await;
                }
                child = next;
            }
        }
    }
}

/// One region's weight: its `+0c` when the word lacks its bit and its key
/// (`+8`) is the state's `+3c`.
fn weight<H: Callout>(h: &H, list: u32, entry: u32, word: u32, i: u32) -> Option<f32> {
    let at = list.wrapping_add(i.wrapping_mul(0x14));
    (word & shl(i) == 0 && h.read_u32(at.wrapping_add(8)) == h.read_u32(entry.wrapping_add(0x3c))).then(|| h.f32_at(at.wrapping_add(0xc)))
}

/// `da860 (information, entry, word, mask)`, entered at `e`: the regions
/// (`+e0` many of `0x14` bytes at `+e4`) open to the state sum their
/// weights; a draw of the shared stream scales the sum, and the first
/// region whose running weight reaches it sets its bit in the mask. The
/// sum runs four regions a step while four remain (`x + sum`), the draw is
/// on the x87 at 53 bits and stored as an `f32` over the information's
/// argument slot.
#[expect(clippy::assign_op_pattern, reason = "Retail adds each weight before the running sum; preserve floating-point operand and NaN payload order.")]
pub fn regions<H: Callout>(h: &mut H, e: u32, info: u32, entry: u32, word: u32, mask: u32) {
    h.enter(e.wrapping_sub(REGIONS_FRAME));
    for (k, v) in [info, entry, word, mask].into_iter().enumerate() {
        h.write_u32(e.wrapping_add(4 + 4 * k as u32), v);
    }
    let word = word & 0xffff;
    let mut sum = 0.0f32;
    let mut i = 0u32;
    let n = h.read_u32(info.wrapping_add(0xe0)) as i32;
    if n >= 4 {
        let list = h.read_u32(info.wrapping_add(0xe4));
        loop {
            for j in i..i + 4 {
                if let Some(x) = weight(h, list, entry, word, j) {
                    sum = x + sum;
                }
            }
            i += 4;
            if !((i as i32) < n - 3) {
                break;
            }
        }
    }
    let n = h.read_u32(info.wrapping_add(0xe0)) as i32;
    if (i as i32) < n {
        let list = h.read_u32(info.wrapping_add(0xe4));
        while (i as i32) < n {
            if let Some(x) = weight(h, list, entry, word, i) {
                sum = x + sum;
            }
            i += 1;
        }
    }
    let goal = (draw(h) * f64::from(sum)) as f32;
    h.put_f32(e.wrapping_add(4), goal);
    let n = h.read_u32(info.wrapping_add(0xe0)) as i32;
    if n <= 0 {
        return;
    }
    let list = h.read_u32(info.wrapping_add(0xe4));
    let mut acc = 0.0f32;
    for c in 0..n as u32 {
        if let Some(x) = weight(h, list, entry, word, c) {
            acc += x;
            if acc >= goal {
                let v = h.read_u16(mask) | shl(c) as u16;
                h.write_u16(mask, v);
                return;
            }
        }
    }
}
