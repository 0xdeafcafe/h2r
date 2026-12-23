//! `1d3920 (component, mask, scale)`; `ret c`: the physics component's
//! nodes into the node matrices, transcribed from the retail function.
//! `bd090` calls it for an object with an active component (body `+b4`
//! set and `+c0` bit 6), and so does the post update `bc820`.
//!
//! The frame is aligned: `push ebp; mov ebp, esp; and esp, -10; sub esp,
//! 184`, then `ebx`, `esi`, `edi`; `S` is `ESP` after them ([`frame`]).
//! Retail keeps there what the kernel keeps in locals, but for what a
//! callee is handed a pointer to:
//!
//! | `S+` | What |
//! |---|---|
//! | `3c` | the posed nodes and their ancestors, one bit per node (eight words) |
//! | `5c` | the rigid body's local matrix (scale 1.0, then four rows of three) |
//! | `90` | the buffer the shape's `+34` call fills |
//!
//! 1. Flags `+4` bit 9 set, or a node count `+74` at or below 0: stop.
//! 2. The object `+8`'s body, its definition's model `+38`, the model's
//!    node tree `+24` (`T`) and skeleton `+4` (`K`); the local mask
//!    cleared; with an orientation block (body word `+112` not `ffff`) its
//!    count `(i16 [+110]) >> 5` and address.
//! 3. For each rigid body `j` (record `+70`, `60` bytes each) and each of
//!    its nodes `i` (bytes at `+48`, count `+4c`): the node record `T+3c +
//!    90 * i8`; skip one with node `ffff`, one whose shape (`[[+40] +
//!    3c]`) answers 6 to its `+18` call, one the mask keeps, and one under
//!    the rigid body's first node but that node itself. Then `1d08e0(eax
//!    j, ecx record, esi matrix)` writes the node's matrix, its `+30` gains
//!    the scale (`addss`, under the guest's MXCSR), and a node other than
//!    the first composes `142a60` the matrix with the local matrix the
//!    rigid body's `[+40] + c` answers to its `+34` call. The node is set
//!    in the mask, and it and its ancestors in the local mask.
//! 4. With a node posed and a skeleton with nodes (`K+48`), `1d3d20(ecx
//!    record; 0, mask, &local, orientations, count)`.
//!
//! Each callee is one [`Callout::call`] at retail's `ESP` with retail's
//! registers: the shapes' two virtual calls (Havok's), `1d08e0` (the
//! physics component's), the composition `142a60` (a Rust leaf in the
//! installed hosts) and `1d3d20`.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use sim_core::det::Fp;
use sim_tags::generated::layout::Obje;

use super::addr::*;
use super::NONE;
use super::node_matrices::{Model, Skeleton};
use crate::callout::Callout;
use crate::fields::Fields;
use crate::kinds::biped::tail;
use crate::object_core::ObjectCore;

/// The bytes `sub esp` reserves below the aligned `ebp`.
const LOCALS: u32 = 0x184;

/// `S`, `ESP` after the saved registers, for the entry `ESP` `entry`.
pub fn frame(entry: u32) -> u32 {
    (entry.wrapping_sub(4) & !0xf).wrapping_sub(LOCALS).wrapping_sub(12)
}

/// The registers at `1d3920`'s first instruction it saves, and the MXCSR
/// its `addss` runs under.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct In {
    /// `ebp`, `ebx`, `esi` and `edi`, which retail pushes in that order.
    pub saved: [u32; 4],
    pub mxcsr: u32,
}

/// `1d3920`, entered at `entry` (the return address). `eax` at its return.
pub async fn component_nodes<H: Callout>(h: &mut H, entry: u32, r: In) -> u32 {
    let s = frame(entry);
    let aligned = s.wrapping_add(12);
    h.write_u32(entry.wrapping_sub(4), r.saved[0]);
    for (i, &v) in r.saved[1..].iter().enumerate() {
        h.write_u32(aligned.wrapping_sub(4 * (i as u32 + 1)), v);
    }
    h.enter(s);
    let record = h.read_u32(entry.wrapping_add(4));
    let mask = h.read_u32(entry.wrapping_add(8));
    let scale = h.read_u32(entry.wrapping_add(0xc));
    let flags = h.field(record, Component::FLAGS) >> 9;
    if flags & 1 != 0 {
        return flags;
    }
    let bodies = h.field(record, Component::RIGID_COUNT);
    if bodies as i32 <= 0 {
        return bodies;
    }
    let body = h.body(h.field(record, Component::OBJECT));
    let definition = h.definition(h.read_u32(body));
    let model = h.definition(h.field(definition, Obje::MODEL).0);
    let tree = h.definition(h.field(model, Model::TREE));
    let skeleton = h.definition(h.field(model, Model::SKELETON));
    for k in 0..8 {
        h.write_u32(Frame::LOCAL_MASK.at(s).wrapping_add(4 * k), 0);
    }
    let (mut count, mut orientations) = (0, 0);
    if h.field(body, tail::NODE_WORD) != 0xffff {
        count = sx16(h.field(body, tail::ORIENTATION_BYTES)) >> 5;
        orientations = sx16(h.field(body, tail::NODE_WORD)).wrapping_add(body);
    }
    if h.field(record, Component::RIGID_COUNT) as i32 <= 0 {
        return orientations;
    }
    let mut posed = false;
    let (mut j, mut off) = (0u32, 0u32);
    loop {
        let rigid = h.field(record, Component::RIGIDS).wrapping_add(off);
        let first = sx8(h.read_u8(h.field(rigid, Rigid::NODE_LIST)));
        let root = first.wrapping_mul(TreeNode::SIZE).wrapping_add(h.field(tree, NodeTree::NODES));
        if h.field(rigid, Rigid::NODE_COUNT) as i32 > 0 {
            let mut i = 0u32;
            loop {
                let rigids = h.field(record, Component::RIGIDS);
                let rigid = rigids.wrapping_add(off);
                let nodes = h.field(tree, NodeTree::NODES);
                let at = sx8(h.read_u8(h.field(rigid, Rigid::NODE_LIST).wrapping_add(i)));
                let node = at.wrapping_mul(TreeNode::SIZE).wrapping_add(nodes);
                if let Some(parent) = pose_node(h, Node { record, mask, scale, tree, rigids, rigid, nodes, node, root, j, i, s, mxcsr: r.mxcsr }).await {
                    set_bit(h, mask, sx16(h.field(node, TreeNode::NODE)));
                    posed = true;
                    set_bit(h, Frame::LOCAL_MASK.at(s), sx16(h.field(node, TreeNode::NODE)));
                    let mut p = parent;
                    while p != NONE {
                        set_bit(h, Frame::LOCAL_MASK.at(s), p);
                        p = sx16(h.field(h.field(tree, NodeTree::LINKS).wrapping_add(p.wrapping_mul(Link::SIZE)), Link::PARENT) as u16);
                    }
                }
                i = i.wrapping_add(1);
                let n = h.field(h.field(record, Component::RIGIDS).wrapping_add(off), Rigid::NODE_COUNT);
                if i as i32 >= n as i32 {
                    break;
                }
            }
        }
        j = j.wrapping_add(1);
        off = off.wrapping_add(Rigid::SIZE);
        if j as i32 >= h.field(record, Component::RIGID_COUNT) as i32 {
            break;
        }
    }
    let eax = (j & !0xff) | u32::from(posed);
    if !posed {
        return eax;
    }
    if h.field(skeleton, Skeleton::NODE_COUNT) as i32 <= 0 {
        return skeleton;
    }
    let c = GuestCall::new(NODE_TREE)
        .eax(Frame::LOCAL_MASK.at(s))
        .ecx(record)
        .edx(orientations)
        .ebx(record)
        .edi(tree)
        .args([0, mask, Frame::LOCAL_MASK.at(s), orientations, count]);
    h.call("component nodes: node tree 1d3d20", c).await.eax
}

guest_layout::layout! {
    /// `1d3920`'s frame at `S`.
    pub struct Frame: 0xc0 {
        /// The posed nodes and their ancestors, one bit per node.
        LOCAL_MASK local_mask @ 0x3c: [u32; 8],
        /// The rigid body's local matrix: the scale 1.0, then four rows of three.
        LOCAL_MATRIX local_matrix @ 0x5c: u32,
        /// The buffer the shape's `+34` call fills.
        BUFFER buffer @ 0x90: [u32; 12],
    }
}

guest_layout::layout! {
    /// A physics component record.
    pub struct Component: 0x78 {
        /// Flags; bit 9 stops the nodes.
        FLAGS flags @ 0x04: u32,
        /// The object the component moves.
        OBJECT object @ 0x08: Datum,
        /// The rigid bodies ([`Rigid`]).
        RIGIDS rigids @ 0x70: u32,
        /// How many rigid bodies there are.
        RIGID_COUNT rigid_count @ 0x74: u32,
    }
}

guest_layout::layout! {
    /// A rigid body of a component.
    pub struct Rigid: 0x60 {
        /// The shape holder ([`ShapeHolder`]).
        SHAPES shapes @ 0x40: u32,
        /// The bytes naming its nodes of the tree.
        NODE_LIST node_list @ 0x48: u32,
        /// How many nodes it has.
        NODE_COUNT node_count @ 0x4c: u32,
    }
}

guest_layout::layout! {
    /// A rigid body's shape holder.
    pub struct ShapeHolder: 0x40 {
        /// The transforms object whose `+34` call answers a node's matrix.
        TRANSFORMS transforms @ 0x0c: u32,
        /// The shape, which has virtual calls.
        SHAPE shape @ 0x3c: u32,
    }
}

guest_layout::layout! {
    /// The model's node tree.
    pub struct NodeTree: 0xd0 {
        /// The node records ([`TreeNode`]).
        NODES nodes @ 0x3c: u32,
        /// The links ([`Link`]), a parent index each.
        LINKS links @ 0xcc: u32,
    }
}

guest_layout::layout! {
    /// A node record of the tree.
    pub struct TreeNode: 0x90 {
        /// The node, `ffff` when unnamed.
        NODE node @ 0x00: u16,
    }
}

guest_layout::layout! {
    /// A link of the tree.
    pub struct Link: 12 {
        /// The parent node's index, signed; none is -1.
        /// The next sibling, signed; none is -1.
        NEXT next @ 0x08: i16,
        /// The first child, signed; none is -1.
        CHILD child @ 0x0a: i16,
        PARENT parent @ 0x06: i16,
    }
}
/// A shape's virtual call that answers its type (6 is skipped).
const SHAPE_TYPE_SLOT: u32 = 0x18;
/// A transforms object's virtual call that answers a node's transform.
const TRANSFORM_SLOT: u32 = 0x34;
/// A node matrix's `+30` float, which gains the scale.
const MATRIX_Z: u32 = 0x30;
/// `[45dbc0]`: 1.0.
const ONE: u32 = 0x0045_dbc0;

/// One node of the inner loop, as retail's registers and frame hold it.
struct Node {
    record: u32,
    mask: u32,
    scale: u32,
    tree: u32,
    /// The rigid bodies `[record + 70]` and this one.
    rigids: u32,
    rigid: u32,
    /// The node records `[tree + 3c]` and this one.
    nodes: u32,
    node: u32,
    /// The rigid body's first node record.
    root: u32,
    j: u32,
    i: u32,
    s: u32,
    mxcsr: u32,
}

/// `1d3a73`..`1d3c22` for one node: `None` when it is skipped, else its
/// parent index (none -1) once its matrix is written.
async fn pose_node<H: Callout>(h: &mut H, n: Node) -> Option<u32> {
    if h.field(n.node, TreeNode::NODE) == 0xffff {
        return None;
    }
    let shape = h.field(h.field(n.rigid, Rigid::SHAPES), ShapeHolder::SHAPE);
    let table = h.read_u32(shape);
    let target = h.read_u32(table.wrapping_add(SHAPE_TYPE_SLOT));
    let c = GuestCall::new(target).eax(n.rigids).ecx(shape).edx(table).ebx(n.node).esi(n.nodes).edi(n.tree);
    if h.call("component nodes: shape type +18", c).await.eax == 6 {
        return None;
    }
    let index = sx16(h.read_u16(n.node));
    let bit = 1u32 << (index & 31);
    if h.read_u32(word_at(n.mask, index)) & bit != 0 {
        return None;
    }
    // Under the rigid body's first node, only that node itself.
    let root = sx16(h.field(n.root, TreeNode::NODE));
    let links = h.field(n.tree, NodeTree::LINKS);
    let mut c = index;
    loop {
        if c == root {
            if h.field(n.node, TreeNode::NODE) != root as u16 {
                return None;
            }
            break;
        }
        c = sx16(h.field(links.wrapping_add(c.wrapping_mul(Link::SIZE)), Link::PARENT) as u16);
        if c == NONE {
            break;
        }
    }
    let parent = sx16(h.field(h.field(n.tree, NodeTree::LINKS).wrapping_add(index.wrapping_mul(Link::SIZE)), Link::PARENT) as u16);
    let body = h.body(h.field(n.record, Component::OBJECT));
    let matrices = (i32::from(h.field(body, ObjectCore::NODES_OFFSET)) as u32).wrapping_add(body);
    let out = index.wrapping_mul(0x34).wrapping_add(matrices);
    let c = GuestCall::new(RIGID_NODE_MATRIX).eax(n.j).ecx(n.record).edx(matrices).ebx(n.node).esi(out).edi(parent);
    h.call("component nodes: rigid body matrix 1d08e0", c).await;
    let mut fp = Fp::modeled(n.mxcsr);
    let z = fp.add(h.read_u32(out.wrapping_add(MATRIX_Z)), n.scale);
    if !fp.exact() {
        logging::gap!((), "component nodes 1d3920: MXCSR {:#x} unmasks the scale's addss; the guest would trap", n.mxcsr);
    }
    h.write_u32(out.wrapping_add(MATRIX_Z), z);
    if h.field(n.node, TreeNode::NODE) != h.field(n.root, TreeNode::NODE) {
        let rigid = h.field(n.record, Component::RIGIDS).wrapping_add(n.j.wrapping_mul(Rigid::SIZE));
        let this = h.field(h.field(rigid, Rigid::SHAPES), ShapeHolder::TRANSFORMS);
        let table = h.read_u32(this);
        let target = h.read_u32(table.wrapping_add(TRANSFORM_SLOT));
        let c = GuestCall::new(target).eax(table).ecx(this).edx(n.i).ebx(n.node).esi(out).edi(parent);
        let at = h.call("component nodes: rigid body transform +34", c.args([n.i, Frame::BUFFER.at(n.s)])).await.eax;
        let src = at.wrapping_add(0x10);
        h.set_field(n.s, Frame::LOCAL_MATRIX, h.read_u32(ONE));
        for row in 0..4 {
            for k in 0..3 {
                let v = h.read_u32(src.wrapping_add(0x10 * row + 4 * k));
                h.write_u32(Frame::LOCAL_MATRIX.at(n.s).wrapping_add(4 + 12 * row + 4 * k), v);
            }
        }
        let lane = |h: &H, o: u32| u128::from(h.read_u32(src.wrapping_add(o)));
        let mut c = GuestCall::new(COMPOSE).eax(src).ecx(out).edx(Frame::LOCAL_MATRIX.at(n.s)).ebx(n.node).esi(out).edi(parent);
        c.xmm0 = Some(lane(&*h, 0x38));
        c.xmm1 = Some(lane(&*h, 0x34));
        c.xmm2 = Some(lane(&*h, 0x30));
        h.call("component nodes: compose 142a60", c.args([out])).await;
    }
    Some(parent)
}

/// The mask word holding bit `index` (`sar 5`).
fn word_at(mask: u32, index: u32) -> u32 {
    mask.wrapping_add(((index as i32 >> 5) as u32).wrapping_mul(4))
}

fn set_bit<H: Callout>(h: &mut H, mask: u32, index: u32) {
    let at = word_at(mask, index);
    let v = h.read_u32(at) | 1 << (index & 31);
    h.write_u32(at, v);
}

/// A signed half word, sign-extended as `movsx` does.
fn sx16(v: u16) -> u32 {
    v as i16 as i32 as u32
}

/// A signed byte, sign-extended as `movsx` does.
fn sx8(v: u8) -> u32 {
    v as i8 as i32 as u32
}
