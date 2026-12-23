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

use guest_layout::entry::GuestCall;

use super::addr::*;
use sim_tags::generated::layout::Obje;

use super::component_nodes::{Component, Link, NodeTree};
use super::node_matrices::{Model, Skeleton};
use super::{NONE, sx16};
use crate::callout::Callout;
use crate::fields::Fields;
use crate::object_core::ObjectCore;

/// The bytes `sub esp` reserves.
const LOCALS: u32 = 0x80;
/// The return address of the call for a child.
pub const AFTER_CHILD: u32 = 0x001d_3faa;
/// `[45dbc0]`: 1.0.
const ONE: u32 = 0x0045_dbc0;
/// The entry's offset from `S`.
const ENTRY_AT: u32 = 0x90;

guest_layout::layout! {
    /// `1d3d20`'s frame at `S`.
    pub struct Frame: 0x90 {
        /// The skeleton, then the node's default rotation.
        SKELETON skeleton @ 0x10: u32,
        /// The parent, zero-extended.
        PARENT parent @ 0x14: u32,
        /// The node's mask bit.
        BIT bit @ 0x18: u32,
        /// The mask word's offset.
        OFFSET offset @ 0x1c: u32,
        /// The node's link record.
        LINK link @ 0x20: u32,
        /// The node tree.
        TREE tree @ 0x24: u32,
        /// The parent's inverse.
        INVERSE inverse @ 0x28: [u32; 13],
        /// The node relative to its parent.
        RELATIVE relative @ 0x5c: [u32; 13],
    }
}

guest_layout::layout! {
    /// `1d3d20`'s arguments at the entry `ESP` (the return address first).
    pub struct Args: 0x18 {
        /// The node.
        NODE node @ 0x04: u32,
        /// The mask of posed nodes.
        MASK mask @ 0x08: u32,
        /// The mask of posed nodes' ancestors.
        LOCAL local @ 0x0c: u32,
        /// The orientations, or 0.
        ORIENTATIONS orientations @ 0x10: u32,
        /// The count.
        COUNT count @ 0x14: u32,
    }
}

guest_layout::layout! {
    /// A node matrix (`0x34` bytes), as `142a60` and `141e10` take it.
    pub struct NodeMatrix: 0x34 {
        /// The scale.
        SCALE scale @ 0x00: u32,
        /// The rotation basis.
        ROTATION rotation @ 0x04: [u32; 9],
        /// The translation.
        TRANSLATION translation @ 0x28: [u32; 3],
    }
}

guest_layout::layout! {
    /// A node's orientation record (`0x20` bytes).
    pub struct Orientation: 0x20 {
        /// The rotation.
        ROTATION rotation @ 0x00: [u32; 4],
        /// The translation.
        TRANSLATION translation @ 0x10: [u32; 3],
        /// The scale.
        SCALE scale @ 0x1c: u32,
    }
}

guest_layout::layout! {
    /// A skeleton's node record.
    pub struct DefaultNode: 0x60 {
        /// The default translation.
        TRANSLATION translation @ 0x0c: [u32; 3],
        /// The default rotation.
        ROTATION rotation @ 0x18: [u32; 4],
    }
}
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
        let mut first = sx16(h.field(link, Link::CHILD) as u16);
        let mut at = s;
        loop {
            if first != NONE {
                if open.len() >= DEPTH {
                    return logging::gap!(NONE, "node tree 1d3d20: the tree under record {:#x} is deeper than {DEPTH}; the walk stops", r.record);
                }
                let tree = h.field(at, Frame::TREE);
                let child = h.field(tree, NodeTree::LINKS).wrapping_add(first.wrapping_mul(Link::SIZE));
                let args = at.wrapping_add(ENTRY_AT);
                let (mask, local, orientations, count) =
                    (h.field(args, Args::MASK), h.field(args, Args::LOCAL), h.field(args, Args::ORIENTATIONS), h.field(args, Args::COUNT));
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
            first = sx16(h.field(o.child, Link::NEXT) as u16);
        }
    }
}

/// `1d3d26`..`1d3f55`, one node at `entry` with its saved registers: the
/// node's link record.
async fn node<H: Callout>(h: &mut H, entry: u32, record: u32, saved: [u32; 4]) -> u32 {
    let s = frame(entry);
    for (k, &v) in saved.iter().enumerate() {
        h.write_u32(s.wrapping_add(0xc - 4 * k as u32), v);
    }
    h.enter(s);
    let body = h.body(h.field(record, Component::OBJECT));
    let definition = h.definition(h.read_u32(body));
    let model = h.definition(h.field(definition, Obje::MODEL).0);
    let tree = h.definition(h.field(model, Model::TREE));
    let skeleton = h.definition(h.field(model, Model::SKELETON));
    let node = h.field(entry, Args::NODE);
    h.set_field(s, Frame::TREE, tree);
    let link = h.field(tree, NodeTree::LINKS).wrapping_add(node.wrapping_mul(Link::SIZE));
    let parent = u32::from(h.field(link, Link::PARENT) as u16);
    h.set_field(s, Frame::LINK, link);
    h.set_field(s, Frame::SKELETON, skeleton);
    h.set_field(s, Frame::PARENT, parent);
    if parent == 0xffff {
        return link;
    }
    let bit = 1u32 << (node & 31);
    let off = ((node as i32 >> 5) as u32) << 2;
    let mask = h.field(entry, Args::MASK);
    let posed = h.read_u32(off.wrapping_add(mask)) & bit != 0;
    h.set_field(s, Frame::BIT, bit);
    h.set_field(s, Frame::OFFSET, off);
    let sxp = sx16(parent as u16);
    let sxn = sx16(node as u16);
    if posed {
        let orientations = h.field(entry, Args::ORIENTATIONS);
        if orientations == 0 {
            return link;
        }
        let body = h.body(h.field(record, Component::OBJECT));
        let matrices = sx16(h.field(body, ObjectCore::NODES_OFFSET) as u16).wrapping_add(body);
        let edx = sxp.wrapping_mul(0x34).wrapping_add(body);
        let parent_matrix = sx16(h.field(body, ObjectCore::NODES_OFFSET) as u16).wrapping_add(edx);
        let c = GuestCall::new(INVERT).eax(Frame::INVERSE.at(s)).ecx(parent_matrix).edx(edx).ebx(parent).esi(node).edi(matrices);
        h.call("node tree: the parent's inverse 141590", c).await;
        let child = sxn.wrapping_mul(0x34).wrapping_add(matrices);
        let c = GuestCall::new(COMPOSE).eax(Frame::RELATIVE.at(s)).ecx(Frame::INVERSE.at(s)).edx(child).ebx(parent).esi(node).edi(matrices);
        let left = h.call("node tree: relative compose 142a60", c.args([Frame::RELATIVE.at(s)])).await;
        let orientations = h.field(entry, Args::ORIENTATIONS);
        let out = (node << 5).wrapping_add(orientations);
        let c = GuestCall::new(TO_ORIENTATION)
            .eax(out)
            .ecx(orientations)
            .edx(left.edx)
            .ebx(parent)
            .esi(Frame::RELATIVE.at(s))
            .edi(matrices);
        h.call("node tree: the node's orientation 142360", c).await;
        return link;
    }
    let local = h.field(entry, Args::LOCAL);
    if h.read_u32(off.wrapping_add(local)) & bit == 0 {
        return link;
    }
    let defaults = node.wrapping_mul(DefaultNode::SIZE).wrapping_add(h.field(skeleton, Skeleton::NODES));
    let body = h.body(h.field(record, Component::OBJECT));
    let matrices = sx16(h.field(body, ObjectCore::NODES_OFFSET) as u16).wrapping_add(body);
    let out = sxn.wrapping_mul(0x34).wrapping_add(matrices);
    let rotation = DefaultNode::ROTATION.at(defaults);
    h.set_field(s, Frame::SKELETON, rotation);
    let c = GuestCall::new(TO_BASIS).eax(NodeMatrix::ROTATION.at(out)).ecx(rotation).edx(out).ebx(matrices).esi(node).edi(defaults);
    h.call("node tree: the default rotation's basis 141e10", c).await;
    for k in 0..3 {
        h.set_element(out, NodeMatrix::TRANSLATION, k, 0);
    }
    let one = h.read_u32(ONE);
    h.set_field(out, NodeMatrix::SCALE, one);
    let translation = DefaultNode::TRANSLATION.at(defaults);
    h.set_element(out, NodeMatrix::TRANSLATION, 0, h.read_u32(translation));
    h.set_element(out, NodeMatrix::TRANSLATION, 1, h.read_u32(translation.wrapping_add(4)));
    let z = h.read_u32(translation.wrapping_add(8));
    let parent_matrix = sx16(h.field(s, Frame::PARENT) as u16).wrapping_mul(0x34).wrapping_add(matrices);
    h.set_element(out, NodeMatrix::TRANSLATION, 2, z);
    let mut c = GuestCall::new(COMPOSE).eax(z).ecx(parent_matrix).edx(out).ebx(matrices).esi(node).edi(translation);
    c.xmm0 = Some(u128::from(one));
    h.call("node tree: in-place compose 142a60", c.args([out])).await;
    let off = h.field(s, Frame::OFFSET);
    let mask = h.field(entry, Args::MASK);
    let word = h.read_u32(off.wrapping_add(mask)) | h.field(s, Frame::BIT);
    h.write_u32(off.wrapping_add(mask), word);
    let orientations = h.field(entry, Args::ORIENTATIONS);
    if orientations == 0 {
        return link;
    }
    let one = h.read_u32(ONE);
    let to = node.wrapping_mul(Orientation::SIZE).wrapping_add(orientations);
    let from = h.field(s, Frame::SKELETON);
    for k in 0..4 {
        h.write_u32(to.wrapping_add(4 * k), h.read_u32(from.wrapping_add(4 * k)));
    }
    for k in 0..3 {
        h.set_element(to, Orientation::TRANSLATION, k, h.read_u32(translation.wrapping_add(4 * k)));
    }
    h.set_field(to, Orientation::SCALE, one);
    link
}
