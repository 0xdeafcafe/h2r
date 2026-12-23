//! `bd090 (object: stack 0)`; `ret 4`: the object's node matrices,
//! transcribed from the register-level body
//! (`engine::sim_physics::node_matrices`).
//!
//! The frame is `sub esp, e8` and four saved registers; `S` is `ESP` after
//! them (`entry - f8`). Retail keeps there:
//!
//! | `S+` | What |
//! |---|---|
//! | `11` | the parent is mirrored (its body `+04` bit 10) |
//! | `12` | the object has its own orientation block |
//! | `13` | the animation placed the root (its graph entry `+16` bit 1) |
//! | `14` | the root scale, then the skeleton's definition |
//! | `18` | the orientation block (32-byte records) |
//! | `1c` | the node matrices (`body + (i16 [+116])`, `34` bytes each) |
//! | `20` | the object's definition |
//! | `24` | the node count (`(i16 [+114]) / 34`) |
//! | `28` | the parent's node matrix, or 0 |
//! | `2c` | the motion's out vector, `64` its up out |
//! | `38`, `44`, `50` | the root's up, position and forward |
//! | `5c`, `60` | the body, the model's definition |
//! | `70` | the keep mask, one bit per node |
//! | `90` | the root's local pose matrix |
//! | `c4` | the root transform |
//!
//! The order of the calls:
//!
//! 1. A biped (definition type 0) in state 2 (`+34b`) stops.
//! 2. The mask is cleared. With an active component (`+b4` set and `+c0`
//!    bit 6), `e1670(eax object)` (a biped's root scale, else 0) and
//!    `1d3920(record, &mask, scale)`.
//! 3. Without a model (definition `+38`) or skeleton (model `+4`), the root
//!    transform `bdc40` straight from the body (`+64`, `+70`, `+7c`) into
//!    the matrices, and stop.
//! 4. A parent gets `b8bd0(eax parent; node)` for its node matrix. Unless
//!    body `+04` bit 29, or a biped with `+34b` set: `16d940(skeleton,
//!    orientations)`; with `bf5a0` and not `bfc90`, and an animation
//!    (`+68` of the block at `body + (i16 [+12a])`): the static mask
//!    (`bff10`, its copy from the model's `+a4`, `bfe80`, `bfed0`) when
//!    the object has its own orientations, `bdb60`, `bfe20` (body `+04`
//!    bit 30 from the mask), and `b6780` then `1c6440` for the root bit.
//! 5. A skeleton without nodes takes the default orientation.
//! 6. Unless the mask keeps node 0: the root's pose `1421f0` when the
//!    animation placed it, else the root transform `bdc40` (the motion
//!    `a98b0` and `a9940` overriding the position and basis), the local
//!    pose `1421f0` and the composition `142a60`. Then `1090d0(ebx object;
//!    matrices)`.
//! 7. Each node from 1 the mask does not keep: `1421f0(matrix, record)` and
//!    `142a60(ecx parent's matrix, edx matrix; matrix)`.
//!
//! Every callee is one [`Callout::call`] in retail's order, with retail's
//! registers and stack words, and the walk of step 7 is first offered to
//! the host whole ([`Walk`]). The installed host
//! (`sim_bridge::sim_post_pose::PoseCalls`) answers the pose matrix, the
//! composition, the root transform and the animation callees with leaf
//! ports in Rust, at the `ESP` the call would have, and walks the skeleton
//! in one Rust call (docs/engine/engine/pose-callees.md,
//! docs/engine/engine/skeleton-walk.md); the differential's host makes
//! every callee a guest call and declines the walk.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::addr::*;
use sim_tags::generated::layout::Obje;

use super::NONE;
use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::kinds::biped::{BipedPart, tail};
use crate::object_core::ObjectCore;
use crate::scenery::AnimationBlock;

/// Bytes of the frame below the entry's `ESP`.
pub const FRAME_BYTES: u32 = 0xf8;
/// The keep mask's offset in the frame, and the bytes from it to the
/// return address: a node count past that would clear the caller's stack.
const MASK_AT: u32 = 0x70;
const MASK_ROOM: u32 = FRAME_BYTES - MASK_AT;

guest_layout::layout! {
    /// `bd090`'s frame at `S`.
    pub struct Frame: 0xf8 {
        /// The parent is mirrored (its body `+04` bit 10).
        MIRRORED mirrored @ 0x11: u8,
        /// The object has its own orientation block.
        OWN_ORIENTATIONS own_orientations @ 0x12: u8,
        /// The animation placed the root (its graph entry `+16` bit 1).
        PLACED placed @ 0x13: u8,
        /// The root scale, until the skeleton's definition takes the slot.
        SCALE scale @ 0x14: u32,
        /// The skeleton's definition.
        SKELETON skeleton @ 0x14: u32,
        /// The orientation block (32-byte records).
        ORIENTATIONS orientations @ 0x18: u32,
        /// The node matrices (`0x34` bytes each).
        MATRICES matrices @ 0x1c: u32,
        /// The object's definition.
        DEFINITION definition @ 0x20: u32,
        /// The node count.
        COUNT count @ 0x24: u32,
        /// The parent's node matrix, or 0.
        PARENT_MATRIX parent_matrix @ 0x28: u32,
        /// The motion's out vector.
        MOTION motion @ 0x2c: [u32; 3],
        /// The root's up, position and forward.
        UP up @ 0x38: [u32; 3],
        POSITION position @ 0x44: [u32; 3],
        FORWARD forward @ 0x50: [u32; 3],
        /// The body.
        BODY body @ 0x5c: u32,
        /// The model's definition.
        MODEL model @ 0x60: u32,
        /// The motion's up out.
        MOTION_UP motion_up @ 0x64: [u32; 3],
        /// The keep mask, one bit per node.
        MASK mask @ 0x70: [u32; 8],
        /// The root's local pose matrix.
        LOCAL local @ 0x90: [u32; 13],
        /// The root transform.
        ROOT root @ 0xc4: [u32; 13],
    }
}

guest_layout::layout! {
    /// The model definition.
    pub struct Model: 0xac {
        /// The skeleton tag, none without one.
        SKELETON skeleton @ 0x04: u32,
        /// The node tree ([`super::component_nodes::NodeTree`]).
        TREE tree @ 0x24: u32,
        /// The static node mask (eight words).
        STATIC_MASK static_mask @ 0xa4: [u32; 2],
    }
}

guest_layout::layout! {
    /// A skeleton definition.
    pub struct Skeleton: 0x50 {
        /// How many nodes there are.
        NODE_COUNT node_count @ 0x48: u32,
        /// The first node ([`SkeletonNode`]).
        NODES nodes @ 0x4c: u32,
    }
}

guest_layout::layout! {
    /// A skeleton node.
    pub struct SkeletonNode: 0x60 {
        /// The parent node's index, signed.
        PARENT parent @ 0x04: i16,
    }
}

guest_layout::layout! {
    /// An animation channel's graph entry.
    pub struct GraphEntry: 0x17 {
        /// Bit 1: the animation placed the root.
        FLAGS flags @ 0x16: u8,
    }
}

/// The skeleton walk of step 7 as one call, where the host carries it.
pub trait Walk: Callout {
    /// Nodes 1 to the skeleton's count less one at `bd50c`, from retail's
    /// frame at `s` (the skeleton `+14`, the orientations `+18`, the
    /// matrices `+1c`, the keep mask `+70`), writing what the loop of
    /// `1421f0` and `142a60` calls writes: the posed nodes' matrices and the
    /// cutoff the first pose initialises. True when it did; false, with
    /// nothing written, and the kernel makes the calls node by node.
    fn walk(&mut self, s: u32) -> bool;

    /// `words` dwords from `from` to `to`, each read then stored in turn
    /// (as retail's `mov` pairs, an overlap included). A host may make the
    /// whole run one memory access.
    fn copy(&mut self, from: u32, to: u32, words: u32) {
        for k in 0..words {
            let v = self.read_u32(from.wrapping_add(4 * k));
            self.write_u32(to.wrapping_add(4 * k), v);
        }
    }
}

/// `bd090`.
pub async fn node_matrices<H: Callout + Walk>(h: &mut H, entry: u32, object: u32) {
    let s = entry.wrapping_sub(FRAME_BYTES);
        h.enter(s);
    let body = h.body(Datum(object));
    let definition = h.definition(h.read_u32(body));
    // `imul 4ec4ec4f` of the sign-extended word, high half `>> 4`.
    let bytes = i32::from(h.field(body, ObjectCore::NODES_SIZE) as i16) as u32;
    let count = ((u64::from(bytes) * 0x4ec4_ec4f) >> 32) as u32 >> 4;
    let matrices = i32::from(h.field(body, ObjectCore::NODES_OFFSET)) as u32;
    let matrices = matrices.wrapping_add(body);
    h.set_field(s, Frame::MATRICES, matrices);
    let flags = h.field(body, ObjectCore::BODY_FLAGS) & 0xbfff_ffff;
    h.set_field(body, ObjectCore::BODY_FLAGS, flags);
    h.set_field(s, Frame::DEFINITION, definition);
    h.set_field(s, Frame::COUNT, count);
    h.set_field(s, Frame::OWN_ORIENTATIONS, 1);
    if biped(h, definition) && h.field(kind_part(body), BipedPart::STATE3_FLAG) == 2 {
        return;
    }

    // `bd128`: clear the mask, a dword per 32 nodes.
    let dwords = (count.wrapping_add(0x1f) as i32 >> 5) as u32;
    let dwords = if dwords.wrapping_mul(4) > MASK_ROOM {
        logging::gap!(
            MASK_ROOM / 4,
            "node matrices bd090: {count} nodes overrun the frame's mask (body {body:#x})"
        )
    } else {
        dwords
    };
    for k in 0..dwords {
        h.write_u32(Frame::MASK.at(s).wrapping_add(4 * k), 0);
    }
    let component = h.field(body, ObjectCore::PHYSICS);
    if component != NONE && (h.field(body, ObjectCore::PHYSICS_FLAGS) >> 6) & 1 != 0 {
        let records = h.read_u32(h.read_u32(COMPONENTS).wrapping_add(0x44));
        let record = ((component & 0xffff).wrapping_mul(5) << 5).wrapping_add(records);
        let scale = if biped(h, definition) {
            h.call("node matrices: root scale e1670", GuestCall::new(ROOT_SCALE).eax(object)).await.xmm0 as u32
        } else {
            0
        };
        h.set_field(s, Frame::SCALE, scale);
        h.call(
            "node matrices: component nodes 1d3920",
            GuestCall::new(COMPONENT_NODES).args([record, Frame::MASK.at(s), scale]),
        )
        .await;
    }

    // `bd1b2`.
    h.set_field(s, Frame::BODY, body);
    let block = h.field(body, tail::NODE_WORD);
    if block == 0xffff {
        h.set_field(s, Frame::ORIENTATIONS, SHARED_ORIENTATIONS);
        h.set_field(s, Frame::OWN_ORIENTATIONS, 0);
    } else {
        h.set_field(s, Frame::ORIENTATIONS, (i32::from(block as i16) as u32).wrapping_add(body));
    }
    let model = h.field(definition, Obje::MODEL).0;
    let skeleton = if model == NONE {
        None
    } else {
        let model = h.definition(model);
        h.set_field(s, Frame::MODEL, model);
        let tag = h.field(model, Model::SKELETON);
        (tag != NONE).then_some(tag)
    };
    let Some(tag) = skeleton else {
        return root_from_body(h, s, body).await;
    };
    let parent = h.field(body, ObjectCore::PARENT).0;
    let skeleton = h.definition(tag);
    h.set_field(s, Frame::SKELETON, skeleton);
    h.set_field(s, Frame::PARENT_MATRIX, 0);
    h.set_field(s, Frame::MIRRORED, 0);
    h.set_field(s, Frame::PLACED, 0);
    if parent != NONE {
        // `push ecx`: the node as a word over the objects array pointer's
        // high half.
        let node = u32::from(h.field(body, ObjectCore::PARENT_NODE) as i16 as u16);
        let word = (h.read_u32(guest_layout::points::OBJECTS.base) & 0xffff_0000) | node;
        let at = h.call("node matrices: parent node b8bd0", GuestCall::new(PARENT_NODE).eax(parent).args([word])).await.eax;
        h.set_field(s, Frame::PARENT_MATRIX, at);
        let mirrored = (h.field(h.body(Datum(parent)), ObjectCore::BODY_FLAGS) >> 10) as u8 & 1;
        h.set_field(s, Frame::MIRRORED, mirrored);
    }
    if (h.field(body, ObjectCore::BODY_FLAGS) >> 29) & 1 == 0
        && !(biped(h, definition) && h.field(kind_part(body), BipedPart::STATE3_FLAG) != 0)
    {
        animate(h, s, object, body, skeleton).await;
    }

    // `bd391`.
    let skeleton = h.field(s, Frame::SKELETON);
    if h.field(skeleton, Skeleton::NODE_COUNT) == 0 {
        let from = h.read_u32(DEFAULT_ORIENTATION);
        let to = h.field(s, Frame::ORIENTATIONS);
        h.copy(from, to, 8);
    }
    if h.read_u8(Frame::MASK.at(s)) & 1 == 0 {
        if h.field(s, Frame::PLACED) != 0 {
            let (out, record) = (h.field(s, Frame::MATRICES), h.field(s, Frame::ORIENTATIONS));
            h.call("node matrices: root pose 1421f0", GuestCall::new(POSE_MATRIX).args([out, record])).await;
        } else {
            root_from_frame(h, s, object, body).await;
        }
        let matrices = h.field(s, Frame::MATRICES);
        h.call("node matrices: after root 1090d0", GuestCall::new(AFTER_ROOT).ebx(object).args([matrices])).await;
    }

    // `bd50c`: the skeleton walk.
    let nodes = h.field(skeleton, Skeleton::NODE_COUNT) as i32;
    if nodes <= 1 || h.walk(s) {
        return;
    }
    let matrices = h.field(s, Frame::MATRICES);
    let records = h.field(s, Frame::ORIENTATIONS);
    let mut i: u32 = 1;
    loop {
        let node = h.field(h.field(s, Frame::SKELETON), Skeleton::NODES).wrapping_add(SkeletonNode::SIZE * i);
        let word = h.read_u32(Frame::MASK.at(s).wrapping_add(((i as i32 >> 5) as u32).wrapping_mul(4)));
        if word & (1 << (i & 31)) == 0 {
            let (matrix, record) = (matrices.wrapping_add(0x34 * i), records.wrapping_add(0x20 * i));
            h.call("node matrices: node pose 1421f0", GuestCall::new(POSE_MATRIX).args([matrix, record])).await;
            let parent = (i32::from(h.field(node, SkeletonNode::PARENT)) as u32).wrapping_mul(0x34).wrapping_add(h.field(s, Frame::MATRICES));
            h.call(
                "node matrices: node compose 142a60",
                GuestCall::new(COMPOSE).ecx(parent).edx(matrix).args([matrix]),
            )
            .await;
        }
        i = i.wrapping_add(1);
        if i as i32 >= h.field(h.field(s, Frame::SKELETON), Skeleton::NODE_COUNT) as i32 {
            return;
        }
    }
}

/// The definition's type byte is 0 (`1 << type` tested with 1; `shl`
/// takes the count mod 32).
fn biped<H: Callout>(h: &H, definition: u32) -> bool {
    h.read_u8(definition) & 31 == 0
}

/// `bd26d`..`bd38d`: the orientations and the animation.
async fn animate<H: Walk>(h: &mut H, s: u32, object: u32, body: u32, skeleton: u32) {
        let orientations = h.field(s, Frame::ORIENTATIONS);
    h.call(
        "node matrices: seed orientations 16d940",
        GuestCall::new(SEED_ORIENTATIONS).args([skeleton, orientations]),
    )
    .await;
    if h.call("node matrices: has animation bf5a0", GuestCall::new(HAS_ANIMATION).eax(object)).await.eax as u8 == 0 {
        return;
    }
    if h.call("node matrices: attached bfc90", GuestCall::new(ATTACHED).ecx(object)).await.eax as u8 != 0 {
        return;
    }
    let block = (i32::from(h.field(body, ObjectCore::ANIMATION_MANAGER)) as u32).wrapping_add(body);
    if h.field(block, AnimationBlock::STATE) == NONE {
        return;
    }
    if h.read_u8(MASK_INIT) & 1 == 0 {
        let v = h.read_u32(MASK_INIT) | 1;
        h.write_u32(MASK_INIT, v);
    }
    let mut mask = 0;
    if h.field(s, Frame::OWN_ORIENTATIONS) != 0 {
        let source = Model::STATIC_MASK.at(h.field(s, Frame::MODEL));
        let empty = h.call("node matrices: mask empty bff10", GuestCall::new(MASK_EMPTY).ecx(source)).await.eax as u8;
        if empty == 0 {
            h.copy(source, MASK, 8);
            h.call("node matrices: mask invert bfe80", GuestCall::new(MASK_INVERT).eax(MASK)).await;
            let count = h.field(s, Frame::COUNT);
            h.call("node matrices: mask trim bfed0", GuestCall::new(MASK_TRIM).eax(count).esi(MASK)).await;
            mask = MASK;
        }
    }
    let (count, skeleton, orientations) = (h.field(s, Frame::COUNT), h.field(s, Frame::SKELETON), h.field(s, Frame::ORIENTATIONS));
    h.call(
        "node matrices: animate bdb60",
        GuestCall::new(ANIMATE).eax(count).ecx(mask).edx(object).args([skeleton, block, orientations]),
    )
    .await;
    // `setnz dl`: the callee reads `dl`.
    h.call(
        "node matrices: set flag bfe20",
        GuestCall::new(SET_FLAG).eax(body.wrapping_add(4)).ecx(0x1e).edx(u32::from(mask != 0)),
    )
    .await;
    if h.field(block, AnimationBlock::STATE) == NONE {
        return;
    }
    if h.call("node matrices: animation valid b6780", GuestCall::new(ANIMATION_VALID).eax(block)).await.eax as u8 == 0 {
        return;
    }
    let graph = h.call("node matrices: animation graph 1c6440", GuestCall::new(ANIMATION_GRAPH).ecx(block)).await.eax;
    let placed = (h.field(graph, GraphEntry::FLAGS) >> 1) & 1;
    h.set_field(s, Frame::PLACED, placed);
}

/// `bd3d0`..`bd4fb`: the root transform from the body's position and
/// basis (the motion's where it answers), the root's local pose and the
/// composition.
async fn root_from_frame<H: Walk>(h: &mut H, s: u32, object: u32, body: u32) {
        copy3(h, ObjectCore::POSITION.at(body), Frame::POSITION.at(s));
    copy3(h, ObjectCore::FORWARD.at(body), Frame::FORWARD.at(s));
    copy3(h, ObjectCore::UP.at(body), Frame::UP.at(s));
    if h.field(body, ObjectCore::ENTITY) != NONE && h.field(body, ObjectCore::REPLICATION) & 1 != 0 {
        let position = h
            .call("node matrices: motion position a98b0", GuestCall::new(MOTION_POSITION).ecx(object).esi(Frame::MOTION.at(s)))
            .await
            .eax as u8;
        if position != 0 {
            copy3(h, Frame::MOTION.at(s), Frame::POSITION.at(s));
        }
        let basis = h
            .call(
                "node matrices: motion basis a9940",
                GuestCall::new(MOTION_BASIS).ecx(object).esi(Frame::MOTION_UP.at(s)).edi(Frame::MOTION.at(s)),
            )
            .await
            .eax as u8;
        if basis != 0 {
            copy3(h, Frame::MOTION.at(s), Frame::FORWARD.at(s));
            copy3(h, Frame::MOTION_UP.at(s), Frame::UP.at(s));
        }
    }
    let flags = (h.field(body, ObjectCore::BODY_FLAGS) >> 10) & 0xffff_ff01;
    let mirrored = u32::from(h.field(s, Frame::MIRRORED));
    let (scale, parent) = (h.field(body, ObjectCore::SCALE).to_bits(), h.field(s, Frame::PARENT_MATRIX));
    h.call(
        "node matrices: root transform bdc40",
        GuestCall::new(ROOT_TRANSFORM)
            .eax(Frame::UP.at(s))
            .ecx(Frame::FORWARD.at(s))
            .ebx((body & !0xff) | mirrored)
            .args([Frame::POSITION.at(s), scale, flags, parent, Frame::ROOT.at(s)]),
    )
    .await;
    let orientations = h.field(s, Frame::ORIENTATIONS);
    h.call("node matrices: root local pose 1421f0", GuestCall::new(POSE_MATRIX).args([Frame::LOCAL.at(s), orientations])).await;
    let matrices = h.field(s, Frame::MATRICES);
    h.call(
        "node matrices: root compose 142a60",
        GuestCall::new(COMPOSE).ecx(Frame::ROOT.at(s)).edx(Frame::LOCAL.at(s)).args([matrices]),
    )
    .await;
}

/// `bd593`: no model or no skeleton: the root transform from the body
/// straight into the matrices, under the parent's node matrix.
async fn root_from_body<H: Walk>(h: &mut H, s: u32, body: u32) {
    let parent = h.field(body, ObjectCore::PARENT).0;
    // `edx`: the body with `dl` 0, or the parent's flags `>> 10` with `dl`
    // its mirror bit.
    let (at, edx) = if parent == NONE {
        (0, body & !0xff)
    } else {
        let pbody = h.body(Datum(parent));
        let node = h.field(body, ObjectCore::PARENT_NODE) as i32 as u32;
        let base = node.wrapping_mul(0x34).wrapping_add(pbody);
        let at = (i32::from(h.field(pbody, ObjectCore::NODES_OFFSET)) as u32).wrapping_add(base);
        let e = h.field(pbody, ObjectCore::BODY_FLAGS) >> 10;
        (at, (e & !0xff) | (e & 1))
    };
    let out = h.field(s, Frame::MATRICES);
    let scale = h.field(body, ObjectCore::SCALE).to_bits();
    let flags = (h.field(body, ObjectCore::BODY_FLAGS) >> 10) & 0xffff_ff01;
    let ebx = (ObjectCore::POSITION.at(body) & !0xff) | (edx & 0xff);
    h.call(
        "node matrices: root transform bdc40",
        GuestCall::new(ROOT_TRANSFORM)
            .eax(ObjectCore::UP.at(body))
            .ecx(ObjectCore::FORWARD.at(body))
            .ebx(ebx)
            .args([ObjectCore::POSITION.at(body), scale, flags, at, out]),
    )
    .await;
}

fn copy3<H: Walk>(h: &mut H, from: u32, to: u32) {
    h.copy(from, to, 3);
}
