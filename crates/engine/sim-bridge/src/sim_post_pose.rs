//! The post-update shell's typed entries (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Post-update shell and node matrices"), replacing the register-level
//! bodies of `engine::sim_objects::{post, pose}`. Three are installed and
//! marked `replaces_guest`. The node matrices' entry (`bd090`) is built and
//! held to its lifted body by the differential, but not installed: its
//! kernel makes two guest calls for each posed node, so in play `bd090`
//! stays the walk kernel `engine::sim_physics::node_matrices`.
//!
//! | Entry | Point | In | Kernel (`sim_objects::post_pose`) |
//! |---|---|---|---|
//! | `bc5e0` | `OBJECT_COMPONENT_TRANSFORM` | stack: object; `ret 4` | `component_transform` |
//! | `bd090` | `OBJECT_NODE_MATRICES` | stack: object; `ret 4` | `node_matrices` |
//! | `be1d0` | `OBJECT_NODES_NOTIFY` | `eax` object; `ret` | `nodes_notify` |
//! | `bef30` | `OBJECT_ATTACHMENTS` | stack: object, lights, lists, recurse, keep; `ret 14` | `attachments` |
//!
//! The kernels transcribe the retail functions over [`Calls`]: guest
//! memory through the entry's [`Cx`], and each callee one guest call made
//! below retail's frame at the `ESP` retail's call has, with the registers
//! retail sets that the callee reads (the live-in table's `own` set), so a
//! callee handed a pointer into the frame finds it where retail had it.
//!
//! The guest calls, with the registers each is given:
//!
//! | Callee | In |
//! |---|---|
//! | `1d1c10` moved | `eax` component index, `esi` record |
//! | `1d1ca0` has transform | `eax` record `+74`, `esi`, `edi` record |
//! | `1d4360` transform | `eax`, `esi`, `edi` record; stack: `&S+34` |
//! | `b91d0` parent relative | `eax` object, `esi` forward, `edi` up |
//! | `b7430` set transform | stack: object, position, forward, up, 0, 0, 0, 0, 1 |
//! | `1d09d0`, `1d0ad0` velocities | `eax` 0, `ecx` out, `edx` record, `esi` object, `edi` 0 |
//! | `b7740` set velocity | `eax` object, `ecx` linear, `edi` angular; stack: 0 |
//! | `1d96d0` settle | `eax` handle, `ebx` as retail leaves it (the object, or the forward pointer once placed) with `bl` "not moved", `esi` the entry's, `edi` body |
//! | `b9ce0` removing | `ecx` object |
//! | `c3220`, `c2d00` light lists | `eax` light; stack: light |
//! | `c1720` object lights | stack: object, lights, lists |
//! | `bef30` child | `ebx` the entry's with `bl` 0; stack: child, lights, lists, 1, 1 |
//! | `b8c00` node matrices | `eax` object; stack: `&count` |
//! | `109140` dispatch | `ebx` object; stack: count, matrices |
//! | `e1670` root scale | `eax` object |
//! | `1d3920` component nodes | stack: record, `&mask`, scale |
//! | `b8bd0` parent node | `eax` parent; stack: node |
//! | `16d940` seed | stack: skeleton, orientations |
//! | `bf5a0`, `bfc90` | `eax`, `ecx` object |
//! | `bff10`, `bfe80`, `bfed0` mask | `ecx` source; `eax` mask; `eax` count, `esi` mask |
//! | `bdb60` animate | `eax` count, `ecx` mask, `edx` object; stack: skeleton, block, orientations |
//! | `bfe20` set flag | `eax` body `+4`, `ecx` `1e`, `edx` set |
//! | `b6780`, `1c6440` | `eax` block; `ecx` block |
//! | `a98b0`, `a9940` motion | `ecx` object, `esi` out (`edi` second out) |
//! | `bdc40` root transform | `eax` up, `ecx` forward, `ebx` with `bl` mirrored; stack: position, scale, flags, parent, out |
//! | `1421f0` pose | stack: out, record |
//! | `142a60` compose | `ecx` parent, `edx` child; stack: out |
//! | `1090d0` after root | `ebx` object; stack: matrices |
//!
//! The lifted C is `/Volumes/Builds/h2recomp/image/src/shard_000bc.c` to
//! `shard_000be.c`.

use guest_layout::Datum;
use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Regs, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::callout::Callout;
use sim_objects::damage::guest::GuestMem;
use sim_objects::post_pose::{addr, attachments, component_transform, node_matrices, nodes_notify};

use crate::callouts::call;
use crate::typed_entries::TypedEntries;

/// The label of the entries.
pub const LABEL: &str = "post-update shell: typed";

/// The points whose register-level bodies these replace.
pub const REPLACED: [&points::Point; 3] = [
    &points::OBJECT_COMPONENT_TRANSFORM,
    &points::OBJECT_NODES_NOTIFY,
    &points::OBJECT_ATTACHMENTS,
];

/// The guest functions the kernels call.
pub const GUEST_CALLS: &[u32] = &[
    addr::COMPONENT_MOVED,
    addr::COMPONENT_HAS_TRANSFORM,
    addr::COMPONENT_TRANSFORM,
    addr::PARENT_RELATIVE,
    addr::SET_TRANSFORM,
    addr::RIGID_LINEAR,
    addr::RIGID_ANGULAR,
    addr::SET_VELOCITY,
    addr::COMPONENT_SETTLE,
    addr::REMOVING,
    addr::LIGHT_UNLINK,
    addr::LIGHT_LINK,
    addr::OBJECT_LIGHTS,
    addr::ATTACHMENTS,
    addr::NODE_MATRICES_OF,
    addr::NODES_DISPATCH,
    addr::ROOT_SCALE,
    addr::COMPONENT_NODES,
    addr::PARENT_NODE,
    addr::SEED_ORIENTATIONS,
    addr::HAS_ANIMATION,
    addr::ATTACHED,
    addr::MASK_EMPTY,
    addr::MASK_INVERT,
    addr::MASK_TRIM,
    addr::ANIMATE,
    addr::SET_FLAG,
    addr::ANIMATION_VALID,
    addr::ANIMATION_GRAPH,
    addr::MOTION_POSITION,
    addr::MOTION_BASIS,
    addr::ROOT_TRANSFORM,
    addr::POSE_MATRIX,
    addr::COMPOSE,
    addr::AFTER_ROOT,
];

/// The live host: guest memory through the entry's `Cx`, the guest calls
/// made below `low`, the lowest address of the frame the kernel is in.
pub struct Calls {
    cx: Cx,
    low: u32,
}

impl Calls {
    pub fn new(cx: &Cx) -> Self {
        Calls { cx: cx.clone(), low: cx.entry().esp }
    }

    fn word(&self, at: u32) -> u32 {
        self.cx.read(|m| m.u32(at)).unwrap_or_else(|e| panic!("post-update shell: read {at:#x}: {e:?}"))
    }
}

impl GuestMem for Calls {
    fn read_u8(&self, at: u32) -> u8 {
        self.cx.read(|m| m.u8(at)).unwrap_or_else(|e| panic!("post-update shell: read {at:#x}: {e:?}"))
    }
    fn read_u16(&self, at: u32) -> u16 {
        self.cx.read(|m| m.u16(at)).unwrap_or_else(|e| panic!("post-update shell: read {at:#x}: {e:?}"))
    }
    fn read_u32(&self, at: u32) -> u32 {
        self.word(at)
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.cx.write(|m| m.write(at, &[v])).unwrap_or_else(|e| panic!("post-update shell: write {at:#x}: {e:?}"));
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        self.cx
            .write(|m| m.write(at, &v.to_le_bytes()))
            .unwrap_or_else(|e| panic!("post-update shell: write {at:#x}: {e:?}"));
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        self.cx
            .write(|m| m.write(at, &v.to_le_bytes()))
            .unwrap_or_else(|e| panic!("post-update shell: write {at:#x}: {e:?}"));
    }
    fn header(&self, h: Datum) -> u32 {
        let data = self.word(self.word(points::OBJECTS.base).wrapping_add(DATA));
        data.wrapping_add((h.raw() & 0xffff).wrapping_mul(12))
    }
    fn definition(&self, tag: u32) -> u32 {
        self.word(self.word(points::TAG_ENTRIES.base).wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    }
    fn info(&mut self, h: Datum) -> u32 {
        logging::gap!(0, "post-update shell: no kernel here asks d5b60 (object {:#x})", h.raw())
    }
    /// The frame the kernel is in now: unlike the min-only hosts, `bc5e0`
    /// pops two registers before its last call, which retail makes higher.
    fn enter(&mut self, lowest: u32) {
        self.low = lowest;
    }
}

impl Callout for Calls {
    async fn call(&mut self, what: &'static str, c: GuestCall) -> Regs {
        let reserve = self.cx.entry().esp.wrapping_sub(self.low);
        call(&self.cx, what, c.reserve(reserve)).await
    }
}

/// `bc5e0 (object: stack 0)`; `ret 4`.
pub async fn component_transform_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let mut h = Calls::new(&cx);
    component_transform::component_transform(&mut h, e.esp, object, e.esi).await;
    Ok(Ret::new(e.eax, 4))
}

/// `bd090 (object: stack 0)`; `ret 4`. Not installed (module docs).
pub async fn node_matrices_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let mut h = Calls::new(&cx);
    node_matrices::node_matrices(&mut h, e.esp, object).await;
    Ok(Ret::new(e.eax, 4))
}

/// `be1d0 (object: eax)`; `ret`.
pub async fn nodes_notify_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut h = Calls::new(&cx);
    nodes_notify::nodes_notify(&mut h, e.esp, e.eax, e.ecx).await;
    Ok(Ret::new(e.eax, 0))
}

/// `bef30 (object, lights, lists, recurse, keep)`; `ret 14`.
pub async fn attachments_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut h = Calls::new(&cx);
    attachments::attachments(&mut h, e.esp, e.ebx).await;
    Ok(Ret::new(e.eax, 0x14))
}

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries { entries: &[(LABEL, &REPLACED)], calls: &[GUEST_CALLS], install };

/// The three run no guest body (docs/recompiler/emit/lift-pruning.md, "The
/// replaced list").
pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::OBJECT_COMPONENT_TRANSFORM, LABEL, |cx| -> EntryFuture {
            Box::pin(component_transform_entry(cx))
        })
        .replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_NODES_NOTIFY, LABEL, |cx| -> EntryFuture { Box::pin(nodes_notify_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_ATTACHMENTS, LABEL, |cx| -> EntryFuture { Box::pin(attachments_entry(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
