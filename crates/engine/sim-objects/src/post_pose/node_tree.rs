//! `1d3d20 (ecx record; node, mask, local, orientations, count)`; `ret 14`:
//! the physics component's node tree under a node, transcribed from the
//! retail function. The component nodes `1d3920` call it from the root
//! (node 0) once a rigid body posed a node, and it calls itself for each
//! child; the kernel walks the same tree with an explicit stack of retail's
//! frames, so the frames, saved registers and the calls' stack words lie
//! where retail's recursion leaves them.
//!
//! Each call: `sub esp, 80`, then `ebx`, `ebp`, `esi`, `edi` pushed; `S` is
//! `ESP` after them ([`frame`]), and the arguments are at `S+94`.
//!
//! | `S+` | What |
//! |---|---|
//! | `10` | the skeleton (`[model + 4]`), then the node's default rotation |
//! | `14` | the parent (`[[tree + cc] + 12 * node + 6]`, zero-extended) |
//! | `18`, `1c` | the node's mask bit and its word's offset |
//! | `20` | the node's link record (`[tree + cc] + 12 * node`) |
//! | `24` | the node tree (`[model + 24]`) |
//! | `28` | the parent's inverse (`141590`) |
//! | `5c` | the node relative to its parent (`142a60`) |
//!
//! For a node with a parent:
//!
//! 1. In the mask (a posed node): with orientations, the parent's matrix
//!    inverted (`141590`), composed with the node's (`142a60`) and turned
//!    into the node's orientation (`142360`, at `orientations + 20 *
//!    node`).
//! 2. Else in the local mask (an ancestor of a posed node): the node's
//!    matrix from its default rotation (`141e10`, skeleton node record `60
//!    * node`, the rotation at `+18`), scale 1.0 and its default
//!    translation `+c`, composed in place with the parent's (`142a60`); the
//!      node set in the mask; with orientations, the default rotation,
//!      translation and scale 1.0 copied into the node's orientation.
//!
//! Then each child (`+a` the first, `+8` the next sibling) in turn. `eax`
//! is -1 at the return.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::addr::*;
use super::{NONE, sx16};
use crate::callout::Callout;

/// The bytes `sub esp` reserves.
const LOCALS: u32 = 0x80;
/// The return address of the call for a child.
pub const AFTER_CHILD: u32 = 0x001d_3faa;
/// `[45dbc0]`: 1.0.
const ONE: u32 = 0x0045_dbc0;
/// The parent's inverse and the relative matrix, in the frame.
pub const INVERSE: u32 = 0x28;
pub const RELATIVE: u32 = 0x5c;
/// Deeper than this, the walk stops: a gap (retail would overrun its
/// stack on a looping tree).
pub const DEPTH: usize = 256;

/// `S`, `ESP` after the saved registers, for the entry `ESP` `entry`.
pub fn frame(entry: u32) -> u32 {
    entry.wrapping_sub(LOCALS).wrapping_sub(16)
}

/// The registers at `1d3d20`'s first instruction it saves or reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct In {
    pub record: u32,
    /// `ebx`, `ebp`, `esi` and `edi`, which retail pushes in that order.
    pub saved: [u32; 4],
}

/// One call's frame on the walk: `S`, and the link record of the child it
/// called last.
struct Open {
    s: u32,
    child: u32,
}

/// `1d3d20`, entered at `entry` (the return address). `eax` at its return.
pub async fn node_tree<H: Callout>(h: &mut H, entry: u32, r: In) -> u32 {
    let mut open: Vec<Open> = Vec::new();
    let (mut entry, mut saved) = (entry, r.saved);
    'call: loop {
        let s = frame(entry);
        let link = node(h, entry, r.record, saved).await;
        let mut first = sx16(h.read_u16(link.wrapping_add(0xa)));
        let mut at = s;
        loop {
            if first != NONE {
                if open.len() >= DEPTH {
                    return logging::gap!(NONE, "node tree 1d3d20: the tree under record {:#x} is deeper than {DEPTH}; the walk stops", r.record);
                }
                let tree = h.read_u32(at.wrapping_add(0x24));
                let child = h.read_u32(tree.wrapping_add(0xcc)).wrapping_add(first.wrapping_mul(12));
                let a = |o: u32| h.read_u32(at.wrapping_add(o));
                let (mask, local, orientations, count) = (a(0x98), a(0x9c), a(0xa0), a(0xa4));
                for (k, v) in [first, mask, local, orientations, count].into_iter().enumerate() {
                    h.write_u32(at.wrapping_sub(0x14).wrapping_add(4 * k as u32), v);
                }
                h.write_u32(at.wrapping_sub(0x18), AFTER_CHILD);
                open.push(Open { s: at, child });
                entry = at.wrapping_sub(0x18);
                saved = [local, r.record, child, count];
                continue 'call;
            }
            // This call returns; its caller reads the next sibling.
            let Some(o) = open.pop() else {
                return NONE;
            };
            h.enter(o.s);
            at = o.s;
            first = sx16(h.read_u16(o.child.wrapping_add(8)));
        }
    }
}

/// `1d3d26`..`1d3f55`, one node at `entry` with its saved registers: the
/// node's link record.
async fn node<H: Callout>(h: &mut H, entry: u32, record: u32, saved: [u32; 4]) -> u32 {
    let s = frame(entry);
    let l = move |o: u32| s.wrapping_add(o);
    for (k, &v) in saved.iter().enumerate() {
        h.write_u32(l(0xc - 4 * k as u32), v);
    }
    h.enter(s);
    let body = h.body(Datum(h.read_u32(record.wrapping_add(8))));
    let definition = h.definition(h.read_u32(body));
    let model = h.definition(h.read_u32(definition.wrapping_add(0x38)));
    let tree = h.definition(h.read_u32(model.wrapping_add(0x24)));
    let skeleton = h.definition(h.read_u32(model.wrapping_add(4)));
    let node = h.read_u32(entry.wrapping_add(4));
    h.write_u32(l(0x24), tree);
    let link = h.read_u32(tree.wrapping_add(0xcc)).wrapping_add(node.wrapping_mul(12));
    let parent = u32::from(h.read_u16(link.wrapping_add(6)));
    h.write_u32(l(0x20), link);
    h.write_u32(l(0x10), skeleton);
    h.write_u32(l(0x14), parent);
    if parent == 0xffff {
        return link;
    }
    let bit = 1u32 << (node & 31);
    let off = ((node as i32 >> 5) as u32) << 2;
    let mask = h.read_u32(entry.wrapping_add(8));
    let posed = h.read_u32(off.wrapping_add(mask)) & bit != 0;
    h.write_u32(l(0x18), bit);
    h.write_u32(l(0x1c), off);
    let sxp = sx16(parent as u16);
    let sxn = sx16(node as u16);
    if posed {
        let orientations = h.read_u32(entry.wrapping_add(0x10));
        if orientations == 0 {
            return link;
        }
        let body = h.body(Datum(h.read_u32(record.wrapping_add(8))));
        let matrices = sx16(h.read_u16(body.wrapping_add(0x116))).wrapping_add(body);
        let edx = sxp.wrapping_mul(0x34).wrapping_add(body);
        let parent_matrix = sx16(h.read_u16(body.wrapping_add(0x116))).wrapping_add(edx);
        let c = GuestCall::new(INVERT).eax(l(INVERSE)).ecx(parent_matrix).edx(edx).ebx(parent).esi(node).edi(matrices);
        h.call("node tree: the parent's inverse 141590", c).await;
        let child = sxn.wrapping_mul(0x34).wrapping_add(matrices);
        let c = GuestCall::new(COMPOSE).eax(l(RELATIVE)).ecx(l(INVERSE)).edx(child).ebx(parent).esi(node).edi(matrices);
        let left = h.call("node tree: relative compose 142a60", c.args([l(RELATIVE)])).await;
        let orientations = h.read_u32(entry.wrapping_add(0x10));
        let out = (node << 5).wrapping_add(orientations);
        let c = GuestCall::new(TO_ORIENTATION)
            .eax(out)
            .ecx(orientations)
            .edx(left.edx)
            .ebx(parent)
            .esi(l(RELATIVE))
            .edi(matrices);
        h.call("node tree: the node's orientation 142360", c).await;
        return link;
    }
    let local = h.read_u32(entry.wrapping_add(0xc));
    if h.read_u32(off.wrapping_add(local)) & bit == 0 {
        return link;
    }
    let defaults = node.wrapping_mul(0x60).wrapping_add(h.read_u32(skeleton.wrapping_add(0x4c)));
    let body = h.body(Datum(h.read_u32(record.wrapping_add(8))));
    let matrices = sx16(h.read_u16(body.wrapping_add(0x116))).wrapping_add(body);
    let out = sxn.wrapping_mul(0x34).wrapping_add(matrices);
    let rotation = defaults.wrapping_add(0x18);
    h.write_u32(l(0x10), rotation);
    let c = GuestCall::new(TO_BASIS).eax(out.wrapping_add(4)).ecx(rotation).edx(out).ebx(matrices).esi(node).edi(defaults);
    h.call("node tree: the default rotation's basis 141e10", c).await;
    for k in 0..3 {
        h.write_u32(out.wrapping_add(0x28 + 4 * k), 0);
    }
    let one = h.read_u32(ONE);
    h.write_u32(out, one);
    let translation = defaults.wrapping_add(0xc);
    h.write_u32(out.wrapping_add(0x28), h.read_u32(translation));
    h.write_u32(out.wrapping_add(0x2c), h.read_u32(translation.wrapping_add(4)));
    let z = h.read_u32(translation.wrapping_add(8));
    let parent_matrix = sx16(h.read_u16(l(0x14))).wrapping_mul(0x34).wrapping_add(matrices);
    h.write_u32(out.wrapping_add(0x30), z);
    let mut c = GuestCall::new(COMPOSE).eax(z).ecx(parent_matrix).edx(out).ebx(matrices).esi(node).edi(translation);
    c.xmm0 = Some(u128::from(one));
    h.call("node tree: in-place compose 142a60", c.args([out])).await;
    let off = h.read_u32(l(0x1c));
    let mask = h.read_u32(entry.wrapping_add(8));
    let word = h.read_u32(off.wrapping_add(mask)) | h.read_u32(l(0x18));
    h.write_u32(off.wrapping_add(mask), word);
    let orientations = h.read_u32(entry.wrapping_add(0x10));
    if orientations == 0 {
        return link;
    }
    let one = h.read_u32(ONE);
    let to = (node << 5).wrapping_add(orientations);
    let from = h.read_u32(l(0x10));
    for k in 0..4 {
        h.write_u32(to.wrapping_add(4 * k), h.read_u32(from.wrapping_add(4 * k)));
    }
    for k in 0..3 {
        h.write_u32(to.wrapping_add(0x10 + 4 * k), h.read_u32(translation.wrapping_add(4 * k)));
    }
    h.write_u32(to.wrapping_add(0x1c), one);
    link
}
