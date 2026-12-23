//! `bfa40`, the node pose unwake, and its leaves `b8bd0`, `141f60` and
//! `142360` as typed Rust (docs/engine/sim-objects/object-update-bodies-units.md, "Slice
//! 7a body"). Read at the addresses with `h2 disasm`; the live host is
//! `sim_bridge::sim_biped`, whose differential runs them against the lifted
//! originals.
//!
//! `bfa40 (object: eax; mask: stack 0)`; `ret 4`. An object with a local
//! pose array (`+112`, a word offset in the body; `-1` for none) and a model
//! whose tag names a node block keeps, per node, the node's transform
//! relative to its parent: the object's root transform `bdc40` over its
//! axes, position and scale (composed onto the parent object's node `+18`
//! when it has one) is inverted (`141590`); each node's matrix (the node
//! array at `+116`, `0x34` bytes a node) composed (`142a60`) with the
//! inverse of its parent node (the model block's word `+4` of a `0x5c`
//! record; none uses the root's) is turned into a quaternion, position and
//! scale (`142360`, over `141f60`), written into the pose array's `0x20`
//! byte element. `mask`, a guest address (0 for none), is a bit per node:
//! a node whose bit is clear is skipped.
//!
//! | Callee | Registers in | Stack | Out |
//! |---|---|---|---|
//! | `bdc40` | `eax` `&body + 7c`, `ecx` `&body + 70`, `bl` the parent mirrored | `&body + 64`, scale `+a0`, the flags `(+4 >> 10) & 0xffffff01`, the parent node matrix or 0, the out matrix; `ret 14` | the matrix |
//! | `141590` | `ecx` the matrix, `eax` the out | | the inverse |
//! | `142a60` | `ecx` the parent, `edx` the child | the out; `ret 4` | `parent ∘ child` |

use sim_tags::generated::layout::{Hlmt, HlmtNodes, Obje};
use x87::abi::arith_op;

use super::{BipedHost, NONE};
use crate::ObjectCore;
use crate::kinds::biped::tail;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;

/// The image's `one`, `half` and `quarter` floats `141f60` reads (`45dbc0`,
/// `45dbbc`, `45dc20`).
pub const K_ONE: u32 = 0x0045_dbc0;
pub const K_HALF: u32 = 0x0045_dbbc;
pub const K_QUARTER: u32 = 0x0045_dc20;

/// A thirteen-word node matrix: the scale, three rows and the position.
pub type Frame = [u32; 13];

/// What `bdc40` is handed.
#[derive(Clone, Copy, Debug)]
pub struct RootArgs {
    pub object: u32,
    /// The body's `+a0`.
    pub scale: u32,
    /// `(+4 >> 10) & 0xffffff01`.
    pub flags: u32,
    /// The parent's node matrix, a guest address, or 0.
    pub parent: u32,
    /// Bit 10 of the parent's flags (`bl`).
    pub parent_mirrored: bool,
}

/// The frame guest functions `bfa40` calls.
#[allow(async_fn_in_trait)]
pub trait FrameHost {
    /// `bdc40`.
    async fn root_frame(&mut self, a: RootArgs) -> Frame;
    /// `141590`.
    async fn invert_frame(&mut self, m: Frame) -> Frame;
    /// `142a60`: `parent ∘ child`.
    async fn compose_frame(&mut self, parent: Frame, child: Frame) -> Frame;
}

/// The `quarter`, `half` and `one` floats' bits.
#[derive(Clone, Copy, Debug)]
pub struct QuatK {
    pub one: u32,
    pub half: u32,
    pub quarter: u32,
}

/// `141f60 (matrix: ecx, out: ebx)`: the quaternion of a rotation. `m` is
/// the nine words (`+4` of a node matrix, three rows); `out` is the four
/// words `x, y, z, w`, of which the path taken writes all. A positive trace
/// gives `w = sqrt(trace + 1) / 2` on the x87 at 53 bits and `0.25 / w` the
/// divisor; else the largest diagonal element `s` picks the axis. A negative
/// `w` negates all four.
pub fn matrix_to_quat(m: &[u32; 9], out: &mut [u32; 4], k: &QuatK) {
    let f = |i: usize| f32::from_bits(m[i]);
    let mut s = Sse::new();
    let quarter = f32::from_bits(k.quarter);
    let trace = {
        let a = s.add(f(4), f(0));
        s.add(a, f(8))
    };
    if s.above(trace, 0.0) {
        let mut x = Fpu::new();
        x.ld(trace.to_bits());
        x.op_mem(arith_op::ADD, k.one);
        x.sqrt();
        x.op_mem(arith_op::MUL, k.half);
        let w = f32::from_bits(x.store(false));
        let r = s.div(quarter, w);
        out[3] = x.store(true);
        let d = s.sub(f(5), f(7));
        out[0] = s.mul(d, r).to_bits();
        let d = s.sub(f(6), f(2));
        out[1] = s.mul(d, r).to_bits();
        let d = s.sub(f(1), f(3));
        out[2] = s.mul(d, r).to_bits();
    } else {
        let mut at = 0;
        if s.above(f(4), f(0)) {
            at = 1;
        }
        if s.above(f(8), f(4 * at)) {
            at = 2;
        }
        let (i1, i2) = ((at + 1) % 3, (at + 2) % 3);
        let mut x = Fpu::new();
        x.ld(m[4 * at]);
        x.op_mem(arith_op::SUB, m[4 * i1]);
        x.op_mem(arith_op::SUB, m[4 * i2]);
        x.op_mem(arith_op::ADD, k.one);
        x.sqrt();
        x.op_mem(arith_op::MUL, k.half);
        let v = f32::from_bits(x.store(false));
        let r = s.div(quarter, v);
        out[at] = x.store(true);
        let d = s.sub(f(3 * i1 + i2), f(3 * i2 + i1));
        out[3] = s.mul(d, r).to_bits();
        let sum = s.add(f(3 * at + i1), f(3 * i1 + at));
        out[i1] = s.mul(sum, r).to_bits();
        let sum = s.add(f(3 * at + i2), f(3 * i2 + at));
        out[i2] = s.mul(sum, r).to_bits();
    }
    if s.above(0.0, f32::from_bits(out[3])) {
        for o in out.iter_mut() {
            let v = f32::from_bits(*o);
            *o = s.sub(0.0, v).to_bits();
        }
    }
}

/// `142360 (frame: esi, out: eax)`: a node matrix as a pose element: the
/// quaternion of its rotation (`141f60`), the position (words `+28`) at
/// `+10` and the scale (`+0`) at `+1c`. `element` is the element's eight
/// words.
pub fn frame_to_element(frame: &Frame, element: &mut [u32; 8], k: &QuatK) {
    let rotation: [u32; 9] = std::array::from_fn(|i| frame[1 + i]);
    let mut q = [element[0], element[1], element[2], element[3]];
    matrix_to_quat(&rotation, &mut q, k);
    element[..4].copy_from_slice(&q);
    element[4..7].copy_from_slice(&frame[10..13]);
    element[7] = frame[0];
}

/// `b8bd0 (object: eax; node: stack 0)`: the guest address of `object`'s
/// node matrix `node` (`body + [body + 116] + node * 0x34`), the node a
/// sign-extended word.
pub fn node_matrix_addr(body_addr: u32, node_array: i16, node: i16) -> u32 {
    body_addr.wrapping_add(i32::from(node_array) as u32).wrapping_add((i32::from(node)).wrapping_mul(0x34) as u32)
}

fn frame_at(body: &[u8], at: usize, what: &str) -> Frame {
    let bytes = body
        .get(at..at + 0x34)
        .unwrap_or_else(|| panic!("local pose: the {what} at body +{at:#x} lies outside the {} byte body", body.len()));
    std::array::from_fn(|i| u32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().expect("four bytes")))
}

/// `bfa40`.
pub async fn local_pose<H: BipedHost + FrameHost>(h: &mut H, object: u32, mask: u32) {
    let (b112, b116, b110, flags, scale, parent_handle, parent_node, def_datum) = {
        let r = h.rec(object);
        (
            r.field(tail::NODE_WORD) as i16,
            r.field(ObjectCore::NODES_OFFSET),
            r.field(tail::ORIENTATION_BYTES) as i16,
            r.field(ObjectCore::BODY_FLAGS),
            r.field(ObjectCore::SCALE).to_bits(),
            r.field(ObjectCore::PARENT).raw(),
            r.field(ObjectCore::PARENT_NODE),
            r.field(ObjectCore::DEFINITION).raw(),
        )
    };
    if b112 == -1 {
        return;
    }
    let definition = super::tag_view::<Obje>(h, def_datum);
    let model = h.read32(definition.addr_of(Obje::MODEL));
    if model == NONE {
        return;
    }
    let model_def = super::tag_view::<Hlmt>(h, model);
    if h.read32(model_def.addr_of(Hlmt::RENDER_MODEL)) == NONE {
        return;
    }
    // `movsx ecx, word [+110]; shr ecx, 5`: a logical shift of the
    // sign-extended word, compared as signed.
    let count = ((i32::from(b110) as u32) >> 5) as i32;
    let quat_k = QuatK { one: h.read32(K_ONE), half: h.read32(K_HALF), quarter: h.read32(K_QUARTER) };
    // The parent's node matrix (`b8bd0`) and its mirror bit.
    let (parent, mirrored) = if parent_handle != NONE {
        let (addr, node_array, parent_flags) = {
            let p = h.rec(parent_handle);
            (h.body_addr(parent_handle), p.field(ObjectCore::NODES_OFFSET), p.field(ObjectCore::BODY_FLAGS))
        };
        (node_matrix_addr(addr, node_array, i16::from(parent_node)), parent_flags >> 10 & 1 != 0)
    } else {
        (0, false)
    };
    let args = RootArgs { object, scale, flags: (flags >> 10) & 0xffff_ff01, parent, parent_mirrored: mirrored };
    let m1 = h.root_frame(args).await;
    let m2 = h.invert_frame(m1).await;
    let nodes = b116 as isize as usize;
    let poses = b112 as isize as usize;
    let block = h.read32(model_def.addr_of(Hlmt::NODES));
    for i in 0..count.max(0) as u32 {
        if mask != 0 {
            let word = h.read32(mask.wrapping_add(4 * (i >> 5)));
            if word >> (i & 31) & 1 == 0 {
                continue;
            }
        }
        let record = HlmtNodes::at(block.wrapping_add(HlmtNodes::SIZE * i));
        let parent_index = i32::from(h.read16(record.addr_of(HlmtNodes::PARENT_INDEX)) as i16);
        let node = frame_at(&h.rec(object).body, nodes + 0x34 * i as usize, "node matrix");
        let inverse = if parent_index != -1 {
            let at = nodes.wrapping_add((parent_index.wrapping_mul(0x34)) as usize);
            let parent_node = frame_at(&h.rec(object).body, at, "parent node matrix");
            h.invert_frame(parent_node).await
        } else {
            m2
        };
        let local = h.compose_frame(inverse, node).await;
        let at = poses + 0x20 * i as usize;
        let body = &mut h.rec_mut(object).body;
        let slot = body
            .get_mut(at..at + 0x20)
            .unwrap_or_else(|| panic!("local pose: the pose element {i} at body +{at:#x} lies outside the body"));
        let mut element: [u32; 8] =
            std::array::from_fn(|n| u32::from_le_bytes(slot[4 * n..4 * n + 4].try_into().expect("four bytes")));
        frame_to_element(&local, &mut element, &quat_k);
        for (n, w) in element.iter().enumerate() {
            slot[4 * n..4 * n + 4].copy_from_slice(&w.to_le_bytes());
        }
    }
}
