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

use super::addr::*;
use super::{NONE, sx16};
use crate::callout::Callout;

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
    let l = move |o: u32| s.wrapping_add(o);
    let aligned = s.wrapping_add(12);
    h.write_u32(entry.wrapping_sub(4), r.saved[0]);
    for (i, &v) in r.saved[1..].iter().enumerate() {
        h.write_u32(aligned.wrapping_sub(4 * (i as u32 + 1)), v);
    }
    h.enter(s);
    let record = h.read_u32(entry.wrapping_add(4));
    let mask = h.read_u32(entry.wrapping_add(8));
    let scale = h.read_u32(entry.wrapping_add(0xc));
    let flags = h.read_u32(record.wrapping_add(4)) >> 9;
    if flags & 1 != 0 {
        return flags;
    }
    let bodies = h.read_u32(record.wrapping_add(0x74));
    if bodies as i32 <= 0 {
        return bodies;
    }
    let body = h.body(Datum(h.read_u32(record.wrapping_add(8))));
    let definition = h.definition(h.read_u32(body));
    let model = h.definition(h.read_u32(definition.wrapping_add(0x38)));
    let tree = h.definition(h.read_u32(model.wrapping_add(0x24)));
    let skeleton = h.definition(h.read_u32(model.wrapping_add(4)));
    for k in 0..8 {
        h.write_u32(l(LOCAL_MASK + 4 * k), 0);
    }
    let (mut count, mut orientations) = (0, 0);
    if h.read_u16(body.wrapping_add(0x112)) != 0xffff {
        count = sx16(h.read_u16(body.wrapping_add(0x110))) >> 5;
        orientations = sx16(h.read_u16(body.wrapping_add(0x112))).wrapping_add(body);
    }
    if h.read_u32(record.wrapping_add(0x74)) as i32 <= 0 {
        return orientations;
    }
    let mut posed = false;
    let (mut j, mut off) = (0u32, 0u32);
    loop {
        let rigid = h.read_u32(record.wrapping_add(0x70)).wrapping_add(off);
        let first = sx8(h.read_u8(h.read_u32(rigid.wrapping_add(0x48))));
        let root = first.wrapping_mul(0x90).wrapping_add(h.read_u32(tree.wrapping_add(0x3c)));
        if h.read_u32(rigid.wrapping_add(0x4c)) as i32 > 0 {
            let mut i = 0u32;
            loop {
                let rigids = h.read_u32(record.wrapping_add(0x70));
                let rigid = rigids.wrapping_add(off);
                let nodes = h.read_u32(tree.wrapping_add(0x3c));
                let at = sx8(h.read_u8(h.read_u32(rigid.wrapping_add(0x48)).wrapping_add(i)));
                let node = at.wrapping_mul(0x90).wrapping_add(nodes);
                if let Some(parent) = pose_node(h, Node { record, mask, scale, tree, rigids, rigid, nodes, node, root, j, i, s, mxcsr: r.mxcsr }).await {
                    set_bit(h, mask, sx16(h.read_u16(node)));
                    posed = true;
                    set_bit(h, l(LOCAL_MASK), sx16(h.read_u16(node)));
                    let mut p = parent;
                    while p != NONE {
                        set_bit(h, l(LOCAL_MASK), p);
                        p = sx16(h.read_u16(h.read_u32(tree.wrapping_add(0xcc)).wrapping_add(p.wrapping_mul(12)).wrapping_add(6)));
                    }
                }
                i = i.wrapping_add(1);
                let n = h.read_u32(h.read_u32(record.wrapping_add(0x70)).wrapping_add(off).wrapping_add(0x4c));
                if i as i32 >= n as i32 {
                    break;
                }
            }
        }
        j = j.wrapping_add(1);
        off = off.wrapping_add(0x60);
        if j as i32 >= h.read_u32(record.wrapping_add(0x74)) as i32 {
            break;
        }
    }
    let eax = (j & !0xff) | u32::from(posed);
    if !posed {
        return eax;
    }
    if h.read_u32(skeleton.wrapping_add(0x48)) as i32 <= 0 {
        return skeleton;
    }
    let c = GuestCall::new(NODE_TREE)
        .eax(l(LOCAL_MASK))
        .ecx(record)
        .edx(orientations)
        .ebx(record)
        .edi(tree)
        .args([0, mask, l(LOCAL_MASK), orientations, count]);
    h.call("component nodes: node tree 1d3d20", c).await.eax
}

/// The local mask's offset in the frame.
pub const LOCAL_MASK: u32 = 0x3c;
/// The local matrix's offset in the frame, and the `+34` call's buffer.
pub const LOCAL_MATRIX: u32 = 0x5c;
const BUFFER: u32 = 0x90;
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
    let l = move |o: u32| n.s.wrapping_add(o);
    if h.read_u16(n.node) == 0xffff {
        return None;
    }
    let shape = h.read_u32(h.read_u32(n.rigid.wrapping_add(0x40)).wrapping_add(0x3c));
    let table = h.read_u32(shape);
    let target = h.read_u32(table.wrapping_add(0x18));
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
    let root = sx16(h.read_u16(n.root));
    let links = h.read_u32(n.tree.wrapping_add(0xcc));
    let mut c = index;
    loop {
        if c == root {
            if h.read_u16(n.node) != root as u16 {
                return None;
            }
            break;
        }
        c = sx16(h.read_u16(links.wrapping_add(c.wrapping_mul(12)).wrapping_add(6)));
        if c == NONE {
            break;
        }
    }
    let parent = sx16(h.read_u16(h.read_u32(n.tree.wrapping_add(0xcc)).wrapping_add(index.wrapping_mul(12)).wrapping_add(6)));
    let body = h.body(Datum(h.read_u32(n.record.wrapping_add(8))));
    let matrices = sx16(h.read_u16(body.wrapping_add(0x116))).wrapping_add(body);
    let out = index.wrapping_mul(0x34).wrapping_add(matrices);
    let c = GuestCall::new(RIGID_NODE_MATRIX).eax(n.j).ecx(n.record).edx(matrices).ebx(n.node).esi(out).edi(parent);
    h.call("component nodes: rigid body matrix 1d08e0", c).await;
    let mut fp = Fp::modeled(n.mxcsr);
    let z = fp.add(h.read_u32(out.wrapping_add(0x30)), n.scale);
    if !fp.exact() {
        logging::gap!((), "component nodes 1d3920: MXCSR {:#x} unmasks the scale's addss; the guest would trap", n.mxcsr);
    }
    h.write_u32(out.wrapping_add(0x30), z);
    if h.read_u16(n.node) != h.read_u16(n.root) {
        let rigid = h.read_u32(n.record.wrapping_add(0x70)).wrapping_add(n.j.wrapping_mul(0x60));
        let this = h.read_u32(h.read_u32(rigid.wrapping_add(0x40)).wrapping_add(0xc));
        let table = h.read_u32(this);
        let target = h.read_u32(table.wrapping_add(0x34));
        let c = GuestCall::new(target).eax(table).ecx(this).edx(n.i).ebx(n.node).esi(out).edi(parent);
        let at = h.call("component nodes: rigid body transform +34", c.args([n.i, l(BUFFER)])).await.eax;
        let src = at.wrapping_add(0x10);
        h.write_u32(l(LOCAL_MATRIX), h.read_u32(ONE));
        for row in 0..4 {
            for k in 0..3 {
                let v = h.read_u32(src.wrapping_add(0x10 * row + 4 * k));
                h.write_u32(l(LOCAL_MATRIX + 4 + 12 * row + 4 * k), v);
            }
        }
        let lane = |h: &H, o: u32| u128::from(h.read_u32(src.wrapping_add(o)));
        let mut c = GuestCall::new(COMPOSE).eax(src).ecx(out).edx(l(LOCAL_MATRIX)).ebx(n.node).esi(out).edi(parent);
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

/// A signed byte, sign-extended as `movsx` does.
fn sx8(v: u8) -> u32 {
    v as i8 as i32 as u32
}
