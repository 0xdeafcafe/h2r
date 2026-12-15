//! The post-update shell's typed entries (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Post-update shell and node matrices"), replacing the register-level
//! bodies of `engine::sim_objects::{post, pose}` and the lifted `bdb60`, `bd970`, `1d3920`,
//! `1d3d20`, `a9820`, `a98b0` and `a9940`. All are installed and marked
//! `replaces_guest` but the motion query `a9820`, whose lifted callers keep
//! its body.
//!
//! | Entry | Point | In | Kernel (`sim_objects::post_pose`) |
//! |---|---|---|---|
//! | `bc5e0` | `OBJECT_COMPONENT_TRANSFORM` | stack: object; `ret 4` | `component_transform` |
//! | `bd090` | `OBJECT_NODE_MATRICES` | stack: object; `ret 4` | `node_matrices` |
//! | `bdb60` | `OBJECT_ANIMATE` | `eax` count, `ecx` mask, `edx` object; stack: skeleton, block, out; `ret c` | `animate` |
//! | `bd970` | `OBJECT_ANIMATION_LAYERS` | stack: object, skeleton, block, mask, count, out; `ret 18` | `layers` |
//! | `be1d0` | `OBJECT_NODES_NOTIFY` | `eax` object; `ret` | `nodes_notify` |
//! | `bef30` | `OBJECT_ATTACHMENTS` | stack: object, lights, lists, recurse, keep; `ret 14` | `attachments` |
//! | `1d3920` | `PHYSICS_COMPONENT_NODES` | stack: record, mask, scale; `ret c` | `component_nodes` |
//! | `1d3d20` | `PHYSICS_COMPONENT_NODE_TREE` | `ecx` record; stack: node, mask, local, orientations, count; `ret 14` | `node_tree` |
//! | `a9820` | `OBJECT_REPLICATED_READ` | `ecx` object; stack: record; `ret 4` | `motion::query` |
//! | `a98b0` | `OBJECT_MOTION_POSITION` | `ecx` object, `esi` out; `ret` | `motion::position` |
//! | `a9940` | `OBJECT_MOTION_BASIS` | `ecx` object, `esi` up, `edi` forward; `ret` | `motion::basis` |
//!
//! The kernels transcribe the retail functions over [`Calls`]: guest
//! memory through the entry's [`Cx`], and each callee one call made below
//! retail's frame at the `ESP` retail's call has, with the registers
//! retail sets that the callee reads (the live-in table's `own` set), so a
//! callee handed a pointer into the frame finds it where retail had it.
//!
//! For `bd090` the host answers the callees that are Rust without a guest
//! call ([`Leaves::Pose`]): the pose matrix `1421f0`, the composition
//! `142a60` and the root transform `bdc40` always (`engine::sim_native`'s
//! exact ports), and the animation callees `16d940`, `e1670`, `a98b0`,
//! `a9940`, `1c6440` and `1d3920` through their leaf ports
//! (`engine::sim_native::pose_callees`, `impl.sim.pose-callees`) where a
//! port takes the call; a port that declines leaves the guest call, but
//! for `1d3920`, `a98b0` and `a9940` (their kernels, below) and `1c6440`, whose declined calls (the preload on) run
//! [`Calls::graph_element`]: the element and the preload `1dd9d0` in Rust,
//! each cache request `1236f0` a guest call. Each leaf runs on a CPU of its own entered at the call's `ESP`, with the call's
//! registers and stack words and the return address below them, under the
//! guest's MXCSR at the entry ([`Cx::mxcsr`]; one that unmasks an exception
//! keeps every callee a guest call, a gap). The eight getters `b8bd0`,
//! `bf5a0`, `bfc90`, `bff10`, `bfe80`, `bfed0`, `bfe20` and `b6780` run
//! their kernels (`sim_objects::object_getters`, as their typed entries in
//! `sim_wake_getters` do), and the after-root dispatcher `1090d0` its
//! kernel (`object_update::type_after_root`, its type slots guest calls).
//! The component nodes `1d3920` run their kernel
//! (`sim_objects::post_pose::component_nodes`) in place over [`NestedCalls`]
//! where the leaf port declines or the ports are off: its virtual calls and
//! `1d08e0` guest calls, the composition a Rust leaf, and the node tree
//! `1d3d20` its kernel (`sim_objects::post_pose::node_tree`) over
//! [`LeafCalls`], its inverse `141590`, basis `141e10` and orientation
//! `142360` guest calls.
//! The motion `a98b0` and `a9940` run their kernels
//! (`sim_objects::post_pose::motion`) in place over [`NestedCalls`] where
//! the leaf port declines (the motion record is live): the query `a9820`
//! in Rust, the record class's `+88` a guest call.
//! The animate `bdb60` runs its kernel in place over [`NestedCalls`]:
//! the count trim `13e530` and the type pose `109050` (its kernel
//! `object_update::type_pose`) in Rust, the element `1daea0`, the base
//! pose `1cd590`, the layers `bd970` (a guest call its typed entry
//! answers, [`layers_entry`]) and the blend `1d9470` guest calls.
//! A fault in any of them is a gap, and the call goes to its entry. The
//! skeleton walk is one call of `engine::sim_anim::skeleton::walk` from
//! retail's frame
//! (docs/engine/engine/skeleton-walk.md); when it declines the kernel poses
//! node by node through the two leaves. So a call of `bd090` makes no guest
//! call per node, and per object only the animate's four callees, the type
//! slots `1090d0` and `109050` reach, and a port's declined call. The kernel's dword runs
//! (`Walk::copy`) are one memory access each.
//!
//! The guest calls, with the registers each is given (for `bd090`, the ones
//! its installed host makes when a Rust callee declines, or all of them
//! under [`Calls::new`]):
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
//! | `e1670` root scale (port off) | `eax` object |
//! | `1d3920` component nodes (under [`Calls::new`]) | stack: record, `&mask`, scale |
//! | shape `+18`, rigid body `+34` (`1d3920`, virtual) | `ecx` this, `eax`, `edx`, `ebx` node, `esi`, `edi` as retail; `+34` stack: index, buffer |
//! | `1d08e0` rigid body matrix (`1d3920`) | `eax` rigid body, `ecx` record, `edx` matrices, `ebx` node, `esi` out, `edi` parent |
//! | `1d3d20` node tree (`1d3920`) | `eax` `&local`, `ecx`, `ebx` record, `edx` orientations, `edi` tree; stack: 0, mask, `&local`, orientations, count (under [`Calls::new`]) |
//! | `141590` inverse (`1d3d20`) | `eax` `&S+28`, `ecx` the parent's matrix, `edx` the parent's matrix less the block offset, `ebx` parent, `esi` node, `edi` matrices |
//! | `141e10` basis (`1d3d20`) | `eax` the node's matrix `+4`, `ecx` the default rotation, `edx` the node's matrix, `ebx` matrices, `esi` node, `edi` the default record |
//! | `142360` orientation (`1d3d20`) | `eax` the orientation, `ecx` orientations, `edx` as `142a60` left it, `ebx` parent, `esi` `&S+5c`, `edi` matrices |
//! | `b8bd0` parent node | `eax` parent; stack: node |
//! | `16d940` seed (port off) | stack: skeleton, orientations |
//! | `bf5a0`, `bfc90` | `eax`, `ecx` object |
//! | `bff10`, `bfe80`, `bfed0` mask | `ecx` source; `eax` mask; `eax` count, `esi` mask |
//! | `bdb60` animate (under [`Calls::new`]) | `eax` count, `ecx` mask, `edx` object; stack: skeleton, block, orientations |
//! | `bfe20` set flag | `eax` body `+4`, `ecx` `1e`, `edx` set |
//! | `b6780`, `1c6440` (port declined and its dry pass faulted) | `eax` block; `ecx` block |
//! | `1236f0` request (`1c6440`'s preload) | `eax` resource, `ecx` table with `cl` 1, `ebx` clip, `esi` element, `edi` graph (`edx` graph until a request returns) |
//! | `a98b0`, `a9940` motion (ports off, or under [`Calls::new`]) | `ecx` object, `esi` out (`edi` second out) |
//! | the motion record class's `+88` (`a9820`, virtual) | `ecx` this, `eax` record `+18`, `edx` table, `ebx` with `bl` 0, `esi` record `+1c`; stack: record `+18`, `+1c`, out |
//! | `1090d0` after root | `ebx` object; stack: matrices |
//! | `1daea0` element (`bdb60`) | `eax` tag index `<< 4`, `ecx` clip, `edx` graph, `ebx` object, `esi` count, `edi` mask; stack: clip |
//! | `1cd590` base pose (`bdb60`) | `eax` out, `ecx` skeleton, `ebx`, `esi`, `edi`; stack: block, skeleton, 1.0, mask, out, 0, object |
//! | `bd970` layers (`bdb60`) | `eax` skeleton, `ecx` -1 when no base pose ran, `edx` out, `ebx`, `esi`, `edi`; stack: object, skeleton, block, mask, count, out |
//! | `1dd9d0` preload (`bd970`) | `eax` clip `>> 16`, `ecx` layers, `edx` graph, `ebx` -1, `esi` clip, `edi` name; stack: clip |
//! | `1cb410` channel (`bd970`) | `eax`, `edx` block, `ebx` `7f`, `esi` clip, `edi` name; stack: `&S+28`, clip, -1, -1, -1, -1 |
//! | `1daea0` element (`bd970`) | `eax` clip, `ecx` tag index `<< 4`, `edx` graph, `ebx` `7f`, `esi` 0, `edi` name; stack: clip |
//! | `bab40` function value (`bd970`) | `eax` as the last call left it, `ecx` `&S+10`, `edx` object, `ebx` `7f`, `esi` element, `edi` name; stack: object, name, `&S+10` |
//! | `1c6560` frame (`bd970`) | `eax` `&S+28`, `ecx` as the last call left it, `ebx` `7f`, `esi` element, `edi` name; stack: frame; the frame's MXCSR or x87 status effect |
//! | `1c6f60` pose (`bd970`) | `eax`, `ecx`, `edx` as retail loads them, `ebx` `&S+28`, `esi` element, `edi` name; stack: weight, mask, count, out |
//! | `373b6a` `_CIfmod` (`bd970`) | `st(1)` the timed frame, `st(0)` the frame count; `eax` time, `ecx` tick sum, `edx` frames, `ebx` `7f`, `esi`, `edi`; the x87 status effect |
//! | `109050` type pose (`bdb60`, [`NestedCalls`] without `rust`) | `ecx` out, `ebx` object, `esi` count, `edi` mask; stack: mask, count, out |
//! | `1d9470` blend (`bdb60`) | `eax` block `+64`, `ecx` out, `edx` node, `ebx` count as i16, `esi`, `edi`; stack: mask, node |
//!
//! The lifted C is `/Volumes/Builds/h2recomp/image/src/shard_000bc.c` to
//! `shard_000be.c`; `13e530` is in `shard_0013e.c`.

use engine::sim_native::pose_callees as callees;
use engine::sim_native::{self as leaves, Memory};
use guest_layout::Datum;
use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Regs, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use hooks::Builder;
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, GuestFault};
use sim_objects::callout::Callout;
use sim_objects::damage::guest::GuestMem;
use sim_objects::object_getters::{self as getters, TrimStack};
use sim_objects::object_update;
use sim_objects::post_pose::node_matrices::Walk;
use sim_objects::post_pose::{addr, animate, attachments, component_nodes, component_transform, layers, motion, node_matrices, node_tree, nodes_notify};

use crate::callouts::call;
use crate::typed_entries::TypedEntries;

/// The label of the entries.
pub const LABEL: &str = "post-update shell: typed";

/// The points whose register-level bodies these replace.
pub const REPLACED: [&points::Point; 11] = [
    &points::OBJECT_ANIMATION_LAYERS,
    &points::PHYSICS_COMPONENT_NODES,
    &points::PHYSICS_COMPONENT_NODE_TREE,
    &points::OBJECT_REPLICATED_READ,
    &points::OBJECT_MOTION_POSITION,
    &points::OBJECT_MOTION_BASIS,
    &points::OBJECT_COMPONENT_TRANSFORM,
    &points::OBJECT_NODE_MATRICES,
    &points::OBJECT_ANIMATE,
    &points::OBJECT_NODES_NOTIFY,
    &points::OBJECT_ATTACHMENTS,
];

/// The guest functions the kernels call. `bd090`'s pose matrix,
/// composition and root transform are always Rust ([`Leaves::Pose`]); its
/// six animation callees stay here for the calls their ports decline.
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
    addr::AFTER_ROOT,
    addr::GRAPH_ELEMENT,
    addr::BASE_POSE,
    addr::LAYERS,
    addr::TYPE_POSE,
    addr::BLEND,
    addr::RESOURCE_REQUEST,
    addr::RIGID_NODE_MATRIX,
    addr::NODE_TREE,
    addr::INVERT,
    addr::TO_BASIS,
    addr::TO_ORIENTATION,
    addr::GRAPH_RESOLVE,
    addr::CHANNEL_SET,
    addr::FUNCTION_VALUE,
    addr::CHANNEL_FRAME,
    addr::CHANNEL_EVALUATE,
    addr::FMOD,
];

/// The MXCSR a host runs its Rust leaves under when its entry carries none
/// (a harness's `Cx`): the game thread's (every exception masked, round
/// to nearest, no flush; precision already raised). In play the leaves run
/// under the guest's own, read at the entry ([`Cx::mxcsr`]).
pub const MXCSR: u32 = 0x1fa0;

/// The exception mask bits: the leaves and the walk assume all six set (an
/// unmasked exception would trap in the guest and panic in `simd`).
const MASKED: u32 = 0x1f80;

/// What a host answers in Rust in place of a guest call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leaves {
    /// Nothing: every callee is a guest call, and `bd090`'s walk declines.
    Guest,
    /// `bd090`'s: the pose matrix, the composition, the root transform and
    /// the skeleton walk, and the animation callees' ports when `ports`.
    Pose { ports: bool },
}

/// The live host: guest memory through the entry's `Cx`, the guest calls
/// made below `low`, the lowest address of the frame the kernel is in.
pub struct Calls {
    cx: Cx,
    low: u32,
    leaves: Leaves,
    /// The MXCSR the Rust leaves and the walk run under.
    mxcsr: u32,
}

impl Calls {
    pub fn new(cx: &Cx) -> Self {
        Calls { cx: cx.clone(), low: cx.entry().esp, leaves: Leaves::Guest, mxcsr: MXCSR }
    }

    /// The host of the installed `bd090`: its Rust callees answered in
    /// place ([`Leaves::Pose`]), the animation callees' ports when `ports`,
    /// under the guest's MXCSR at the entry.
    pub fn pose(cx: &Cx, ports: bool) -> Self {
        let mxcsr = match cx.mxcsr() {
            Some(m) => m,
            None => logging::gap!(MXCSR, "node matrices bd090: the entry carries no MXCSR; the Rust leaves run under {MXCSR:#x}"),
        };
        Self::pose_under(cx, ports, mxcsr)
    }

    /// [`Self::pose`] under `mxcsr`. One that unmasks an exception keeps
    /// every callee a guest call and declines the walk, a gap.
    pub fn pose_under(cx: &Cx, ports: bool, mxcsr: u32) -> Self {
        let leaves = if mxcsr & MASKED == MASKED {
            Leaves::Pose { ports }
        } else {
            logging::gap!(
                Leaves::Guest,
                "node matrices bd090: MXCSR {mxcsr:#x} unmasks an exception; its Rust callees are guest calls"
            )
        };
        Calls { leaves, mxcsr, ..Calls::new(cx) }
    }

    fn word(&self, at: u32) -> u32 {
        self.cx.read(|m| m.u32(at)).unwrap_or_else(|e| panic!("post-update shell: read {at:#x}: {e:?}"))
    }

    /// `c` answered by its Rust leaf, when the host has one that takes it.
    /// `c` carries its reserve: its `ESP` is retail's.
    fn rust(&self, c: &GuestCall) -> Option<Regs> {
        let Leaves::Pose { ports } = self.leaves else {
            return None;
        };
        let (eax, ecx, edx) = (c.eax.unwrap_or(0), c.ecx.unwrap_or(0), c.edx.unwrap_or(0));
        let (ebx, esi, edi) = (c.ebx.unwrap_or(0), c.esi.unwrap_or(0), c.edi.unwrap_or(0));
        match c.target {
            addr::POSE_MATRIX => self.leaf(c, |c, g| leaves::pose_matrix(c, g).map(Some)),
            addr::COMPOSE => self.leaf(c, |c, g| leaves::compose(c, g).map(Some)),
            addr::ROOT_TRANSFORM => self.leaf(c, |c, g| leaves::root::transform(c, g).map(Some)),
            // The getters' kernels, as their typed entries
            // (`sim_wake_getters`) run them.
            addr::PARENT_NODE => self.getter(c, |m, esp| getters::node_matrix(&*m, eax, esp)),
            addr::HAS_ANIMATION => self.getter(c, |m, _| getters::has_animation(&*m, eax)),
            addr::ATTACHED => self.getter(c, |m, _| getters::attached(&*m, ecx, eax)),
            addr::MASK_EMPTY => self.getter(c, |m, _| getters::mask_empty(&*m, ecx)),
            addr::MASK_INVERT => self.getter(c, |m, _| getters::mask_invert(m, eax).map(|()| eax)),
            addr::MASK_TRIM => self.getter(c, |m, esp| getters::mask_trim(m, eax, esi, TrimStack { esp, ebx, edi })),
            addr::SET_FLAG => self.getter(c, |m, _| getters::mask_set(m, eax, ecx as u8, edx as u8 != 0).map(|()| eax)),
            addr::ANIMATION_VALID => self.getter(c, |m, _| getters::animation_valid(&*m, eax).map(u32::from)),
            t if ports => {
                let answered = match t {
                    addr::SEED_ORIENTATIONS => self.leaf(c, |c, g| callees::seed_orientations(c, g).map(Some)),
                    addr::ROOT_SCALE => self.leaf(c, |c, g| callees::root_scale(c, g).map(Some)),
                    addr::MOTION_POSITION => self.leaf(c, |c, g| callees::motion_position(c, g)),
                    addr::MOTION_BASIS => self.leaf(c, |c, g| callees::motion_basis(c, g)),
                    addr::ANIMATION_GRAPH => self.leaf(c, |c, g| callees::animation_graph(c, g)),
                    addr::COMPONENT_NODES => self.leaf(c, |c, g| callees::component_nodes(c, g)),
                    _ => return None,
                };
                callees::count(t, answered.is_some());
                answered
            }
            _ => None,
        }
    }

    /// Writes the return address and `c`'s stack words at its `ESP`, as the
    /// call would, inside the memory access `then` runs in.
    fn framed<T>(&self, c: &GuestCall, then: impl FnOnce(&mut dyn GuestMemory, u32) -> Result<T, MemFault>) -> Result<T, MemFault> {
        let esp = c.esp(self.cx.entry().esp);
        self.cx.write(|m| {
            m.write(esp, &RETURN.to_le_bytes())?;
            for (i, &a) in c.args.iter().enumerate() {
                m.write(esp.wrapping_add(4 + 4 * i as u32), &a.to_le_bytes())?;
            }
            then(m, esp)
        })
    }

    /// Runs a getter's kernel (`sim_objects::object_getters`) as the callee
    /// of `c`, entered at its `ESP`: its `eax`, the one register its callers
    /// read. A fault is a gap, and the call goes to the getter's typed
    /// entry, which reports it.
    fn getter(&self, c: &GuestCall, run: impl FnOnce(&mut dyn GuestMemory, u32) -> Result<u32, MemFault>) -> Option<Regs> {
        match self.framed(c, run) {
            Ok(eax) => Some(Regs { eax, ..Regs::default() }),
            Err(f) => logging::gap!(
                None,
                "node matrices bd090: the getter {:#x} faulted at {:#x}; the call goes to its entry",
                c.target,
                f.addr
            ),
        }
    }

    /// A type dispatcher as Rust: the after-root `1090d0`
    /// (`object_update::type_after_root`) or the type pose `109050`
    /// (`object_update::type_pose`), entered at the call's `ESP` over the
    /// dispatchers' host, whose slot calls stay guest calls (or run their
    /// Rust slots). `None` (a gap) when its frame does not write.
    async fn dispatcher(&self, c: &GuestCall) -> Option<Regs> {
        let esp = match self.framed(c, |_, esp| Ok(esp)) {
            Ok(esp) => esp,
            Err(f) => {
                return logging::gap!(
                    None,
                    "post-update shell: the frame of the dispatcher {:#x} faulted at {:#x}; it is a guest call",
                    c.target,
                    f.addr
                );
            }
        };
        let mut host = crate::sim_object_update::Host::new(self.cx.clone());
        let object = c.ebx.unwrap_or(0);
        let out = if c.target == addr::TYPE_POSE {
            object_update::type_pose(&mut host, esp, object).await
        } else {
            object_update::type_after_root(&mut host, esp, object).await
        };
        Some(Regs { eax: out.eax, ..Regs::default() })
    }

    /// `bdb60`, the animate, as Rust from the installed `bd090`: its kernel
    /// (`sim_objects::post_pose::animate`) entered at the call's `ESP` over
    /// [`NestedCalls`], the return address and stack words written as the
    /// call would. The saved registers it pushes are the call's, or the
    /// CPU's as the entry has them for the ones the call leaves. `None` (a
    /// gap) when its frame does not write.
    async fn animate(&self, c: &GuestCall) -> Option<Regs> {
        let esp = match self.framed(c, |_, esp| Ok(esp)) {
            Ok(esp) => esp,
            Err(f) => {
                return logging::gap!(None, "node matrices bd090: the animate frame faulted at {:#x}; bdb60 is a guest call", f.addr);
            }
        };
        let e = self.cx.entry();
        let r = animate::In {
            count: c.eax.unwrap_or(e.eax),
            mask: c.ecx.unwrap_or(e.ecx),
            object: c.edx.unwrap_or(e.edx),
            saved: [c.ebx.unwrap_or(e.ebx), e.ebp, c.esi.unwrap_or(e.esi), c.edi.unwrap_or(e.edi)],
        };
        let inner = Calls { cx: self.cx.clone(), low: self.low, leaves: self.leaves, mxcsr: self.mxcsr };
        let mut h = NestedCalls { calls: inner, rust: true };
        let eax = animate::animate(&mut h, esp, r).await;
        Some(Regs { eax, ..Regs::default() })
    }

    /// `1d3920`, the component nodes, as Rust from the installed `bd090`
    /// (where its leaf port declines, or with the ports off): its kernel
    /// (`sim_objects::post_pose::component_nodes`) entered at the call's
    /// `ESP` over [`NestedCalls`], under the host's MXCSR. `None` (a gap)
    /// when its frame does not write.
    async fn component_nodes(&self, c: &GuestCall) -> Option<Regs> {
        let esp = match self.framed(c, |_, esp| Ok(esp)) {
            Ok(esp) => esp,
            Err(f) => {
                return logging::gap!(None, "node matrices bd090: the component nodes frame faulted at {:#x}; 1d3920 is a guest call", f.addr);
            }
        };
        let e = self.cx.entry();
        let r = component_nodes::In {
            saved: [e.ebp, c.ebx.unwrap_or(e.ebx), c.esi.unwrap_or(e.esi), c.edi.unwrap_or(e.edi)],
            mxcsr: self.mxcsr,
        };
        let inner = Calls { cx: self.cx.clone(), low: self.low, leaves: self.leaves, mxcsr: self.mxcsr };
        let mut h = NestedCalls { calls: inner, rust: true };
        let eax = component_nodes::component_nodes(&mut h, esp, r).await;
        Some(Regs { eax, ..Regs::default() })
    }

    /// `1d3d20`, the node tree, as Rust from `1d3920`'s kernel: its kernel
    /// (`sim_objects::post_pose::node_tree`) entered at the call's `ESP`
    /// over [`LeafCalls`], the composition a Rust leaf, the inverse
    /// `141590`, the basis `141e10` and the orientation `142360` guest
    /// calls. `None` (a gap) when its frame does not write.
    async fn node_tree(&self, c: &GuestCall) -> Option<Regs> {
        let esp = match self.framed(c, |_, esp| Ok(esp)) {
            Ok(esp) => esp,
            Err(f) => {
                return logging::gap!(None, "component nodes 1d3920: the node tree frame faulted at {:#x}; 1d3d20 is a guest call", f.addr);
            }
        };
        let e = self.cx.entry();
        let r = node_tree::In {
            record: c.ecx.unwrap_or(e.ecx),
            saved: [c.ebx.unwrap_or(e.ebx), e.ebp, c.esi.unwrap_or(e.esi), c.edi.unwrap_or(e.edi)],
        };
        let inner = Calls { cx: self.cx.clone(), low: self.low, leaves: self.leaves, mxcsr: self.mxcsr };
        let mut h = LeafCalls { calls: inner };
        let eax = node_tree::node_tree(&mut h, esp, r).await;
        Some(Regs { eax, ..Regs::default() })
    }

    /// `a98b0` or `a9940`, the motion position or basis, as Rust from the
    /// installed `bd090` where its leaf port declines (the record live): its
    /// kernel (`sim_objects::post_pose::motion`)
    /// entered at the call's `ESP` over [`NestedCalls`], the query `a9820`
    /// in Rust and the record class's `+88` a guest call. `None` (a gap)
    /// when its frame does not write.
    async fn motion(&self, c: &GuestCall) -> Option<Regs> {
        let esp = match self.framed(c, |_, esp| Ok(esp)) {
            Ok(esp) => esp,
            Err(f) => {
                return logging::gap!(None, "node matrices bd090: the motion {:#x} frame faulted at {:#x}; it is a guest call", c.target, f.addr);
            }
        };
        let e = self.cx.entry();
        let r = motion::In {
            object: c.ecx.unwrap_or(e.ecx),
            ebx: c.ebx.unwrap_or(e.ebx),
            esi: c.esi.unwrap_or(e.esi),
            edi: c.edi.unwrap_or(e.edi),
        };
        let inner = Calls { cx: self.cx.clone(), low: self.low, leaves: self.leaves, mxcsr: self.mxcsr };
        let mut h = NestedCalls { calls: inner, rust: true };
        let eax = if c.target == addr::MOTION_POSITION {
            motion::position(&mut h, esp, r).await
        } else {
            motion::basis(&mut h, esp, r).await
        };
        Some(Regs { eax, ..Regs::default() })
    }

    /// `1c6440(ecx channel) -> eax` entered at `entry` (its return
    /// address), for the calls its leaf port declines because the preload
    /// is on: the element `1daea0` and the preload `1dd9d0` (with `1dafc0`
    /// and `1dd840`) in Rust, each cache request `1236f0` a guest call at
    /// retail's `ESP` (`entry - 0x24`, below `1daea0`'s and `1dd9d0`'s pushes)
    /// with retail's `eax`, `ecx`, `ebx`, `esi`, `edi` (and `edx`, the graph,
    /// until a request returns). A dry pass reads everything first: a fault there is a gap,
    /// `None`, and the call goes to the guest. `eax` the element.
    async fn graph_element(&self, entry: u32, channel: u32) -> Option<u32> {
        let plan = match self.cx.read(|m| graph_plan(m, channel)) {
            Ok(p) => p,
            Err(PlanError::Fault(f)) => {
                return logging::gap!(None, "node matrices bd090: 1c6440 faulted at {:#x} (channel {channel:#x}); it is a guest call", f.addr);
            }
            Err(PlanError::Chain(e)) => {
                return logging::gap!(None, "node matrices bd090: element {e:#x}'s variants run past {CHAIN_MAX}; 1c6440 is a guest call");
            }
        };
        let Some(preload) = plan.preload else {
            return Some(plan.element);
        };
        // `1236f0` is entered at `entry - 0x24`, the return address its call
        // (or `1dd840`'s tail jump) leaves.
        let reserve = self.cx.entry().esp.wrapping_sub(entry).wrapping_add(0x20);
        let mut made = false;
        for (i, t) in preload.requests.iter().enumerate() {
            let on = match self.cx.read(|m| m.u8(t.resource.wrapping_add(0x10))) {
                Ok(v) => v,
                Err(f) => return logging::gap!(Some(plan.element), "node matrices bd090: 1dd9d0's request {i} faulted at {:#x}", f.addr),
            };
            if on == 0 {
                continue;
            }
            let mut c = GuestCall::new(addr::RESOURCE_REQUEST)
                .eax(t.resource)
                .ecx((t.table & !0xff) | 1)
                .ebx(preload.clip)
                .esi(t.esi)
                .edi(preload.graph)
                .reserve(reserve);
            if !made {
                // `edx` is the graph until a request returns; after, as it
                // left it.
                c.edx = Some(preload.graph);
            }
            made = true;
            call(&self.cx, "node matrices: preload request 1236f0", c).await;
        }
        Some(plan.element)
    }

    /// Runs `run` as the callee of `c`: a CPU with `c`'s registers (the
    /// rest zero), `ESP` at the return address the call pushes and `c`'s
    /// stack words above it, under the host's MXCSR. The registers it
    /// leaves, or `None` when it declines: then it wrote nothing but that
    /// dead stack, which the guest call writes again. A fault is a gap, and
    /// the call goes to the guest.
    fn leaf(&self, c: &GuestCall, run: impl FnOnce(&mut CpuAbi, &mut Bus<'_>) -> callees::Leaf) -> Option<Regs> {
        let entry = self.cx.entry();
        let esp = c.esp(entry.esp);
        let mut cpu = CpuAbi {
            eax: c.eax.unwrap_or(0),
            ecx: c.ecx.unwrap_or(0),
            edx: c.edx.unwrap_or(0),
            ebx: c.ebx.unwrap_or(0),
            esp,
            ebp: entry.ebp,
            esi: c.esi.unwrap_or(0),
            edi: c.edi.unwrap_or(0),
            mxcsr: self.mxcsr,
            ..CpuAbi::default()
        };
        for (i, v) in [c.xmm0, c.xmm1, c.xmm2].into_iter().chain(c.xmm_hi).enumerate() {
            cpu.xmm[i] = v.unwrap_or(0).to_le_bytes();
        }
        let ran = self.cx.write(|m| {
            let mut g = Bus(m);
            g.set_u32(esp, RETURN)?;
            for (i, &a) in c.args.iter().enumerate() {
                g.set_u32(esp.wrapping_add(4 + 4 * i as u32), a)?;
            }
            run(&mut cpu, &mut g)
        });
        match ran {
            Ok(Some(_)) => Some(regs(&cpu)),
            Ok(None) => None,
            Err(e) => logging::gap!(None, "node matrices bd090: the Rust leaf {:#x} faulted ({e}); the call goes to the guest", c.target),
        }
    }
}

/// What `1c6440` does for a channel: its element, and the preload's
/// requests when the preload runs.
struct GraphPlan {
    element: u32,
    preload: Option<Preload>,
}

/// `1dd9d0(edx graph; clip)` past its gates: `graph` the graph the clip's
/// slot names (`edi`), and each element whose resource it may request, in
/// retail's order.
struct Preload {
    clip: u32,
    graph: u32,
    requests: Vec<Request>,
}

/// One `1236f0` the preload makes when the resource's byte `+10` is set:
/// `resource` the record (`table + 20 * [element + 24]`), `esi` as retail
/// has it at the call.
struct Request {
    resource: u32,
    table: u32,
    esi: u32,
}

/// Why a dry pass of `1c6440` stops: a read that faults, or a variant
/// chain (from the element) past [`CHAIN_MAX`].
enum PlanError {
    Fault(MemFault),
    Chain(u32),
}

impl From<MemFault> for PlanError {
    fn from(f: MemFault) -> Self {
        PlanError::Fault(f)
    }
}

/// The longest variant chain the preload walks; a longer one is a gap (the
/// guest would not return).
const CHAIN_MAX: u32 = 4096;

/// A dry pass of `1c6440`, `1daea0`, `1dafc0`, `1dd9d0` and `1dd840`: every
/// read the calls make, none of their writes (their pushes only).
fn graph_plan(m: &dyn GuestMemory, channel: u32) -> Result<GraphPlan, PlanError> {
    let none = GraphPlan { element: 0, preload: None };
    if m.u16(channel.wrapping_add(6))? == 0xffff {
        return Ok(none);
    }
    let def = |m: &dyn GuestMemory, tag: u32| -> Result<u32, MemFault> {
        m.u32(m.u32(points::TAG_ENTRIES.base)?.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    };
    let graph = def(m, m.u32(channel)?)?;
    let clip = m.u32(channel.wrapping_add(4))?;
    let index = clip >> 16;
    if index as u16 == 0xffff {
        return Ok(none);
    }
    let element_in = |m: &dyn GuestMemory, g: u32, i: u32| -> Result<u32, MemFault> {
        Ok(m.u32(g.wrapping_add(0x30))?.wrapping_add(sx16(i).wrapping_mul(0x6c)))
    };
    // `1dafc0(edx graph, ecx slot)`: the slot's parent graph, or 0.
    let parent = |m: &dyn GuestMemory, slot: u32| -> Result<u32, MemFault> {
        let slot = sx16(slot);
        if (slot as i32) >= (m.u32(graph.wrapping_add(0x4c))? as i32) {
            return Ok(0);
        }
        let tag = m.u32(m.u32(graph.wrapping_add(0x50))?.wrapping_add(slot << 5).wrapping_add(4))?;
        if tag == u32::MAX { Ok(0) } else { def(m, tag) }
    };
    let slot = clip & 0xffff;
    let owner = if slot == 0xffff { graph } else { parent(m, slot)? };
    let element = element_in(m, owner, index)?;
    // `1dd9d0`'s gates, the second read only when the first is set.
    let [first, second] = callees::PRELOAD_ON;
    if element == 0 || m.u8(first)? == 0 || m.u8(second)? == 0 {
        return Ok(GraphPlan { element, preload: None });
    }
    // `1dd9d0`: the graph again (`1dafc0` for a slot), the element and its
    // alias.
    let owner = if slot == 0xffff { graph } else { parent(m, slot)? };
    let start = element_in(m, owner, index)?;
    let alias = u32::from(m.u16(start.wrapping_add(0x30))?);
    let mut esi = if alias == 0xffff { start } else { element_in(m, owner, alias)? };
    let mut requests = Vec::new();
    let streamed = |m: &dyn GuestMemory, e: u32, esi: u32, requests: &mut Vec<Request>| -> Result<(), MemFault> {
        if m.u8(e.wrapping_add(0x16))? & 0x10 != 0 {
            let table = m.u32(owner.wrapping_add(0xb0))?;
            let resource = table.wrapping_add(m.u32(e.wrapping_add(0x24))?.wrapping_mul(20));
            m.u8(resource.wrapping_add(0x10))?;
            requests.push(Request { resource, table, esi });
        }
        Ok(())
    };
    // `1dd840(eax index, edx graph)`: the element itself.
    streamed(m, start, esi, &mut requests)?;
    // The variants from the alias on (`+32`).
    let mut n = 0;
    loop {
        let next = u32::from(m.u16(esi.wrapping_add(0x32))?);
        if next == 0xffff {
            break;
        }
        n += 1;
        if n > CHAIN_MAX {
            return Err(PlanError::Chain(start));
        }
        let e = element_in(m, owner, next)?;
        streamed(m, e, esi, &mut requests)?;
        esi = e;
    }
    Ok(GraphPlan { element, preload: Some(Preload { clip, graph: owner, requests }) })
}

fn sx16(v: u32) -> u32 {
    v as u16 as i16 as i32 as u32
}

/// The return address a Rust leaf is entered with. It returns to no guest
/// code: the kernel carries on after the leaf.
const RETURN: u32 = points::OBJECT_NODE_MATRICES.base;

/// The registers a leaf left, as a guest call answers them.
fn regs(c: &CpuAbi) -> Regs {
    Regs {
        eax: c.eax,
        ecx: c.ecx,
        edx: c.edx,
        ebx: c.ebx,
        esp: c.esp,
        ebp: c.ebp,
        esi: c.esi,
        edi: c.edi,
        xmm0: u128::from_le_bytes(c.xmm[0]),
        xmm_hi: std::array::from_fn(|i| u128::from_le_bytes(c.xmm[3 + i])),
        st0: None,
    }
}

/// The entry's guest memory as the Rust leaves read and write it.
pub(crate) struct Bus<'a>(pub(crate) &'a mut dyn GuestMemory);

fn bus_fault(f: MemFault, access: Access) -> GuestFault {
    GuestFault { addr: f.addr, len: f.len as usize, access, reason: FaultReason::Unmapped }
}

impl Memory for Bus<'_> {
    fn read_bytes(&self, addr: u32, dst: &mut [u8], _alignment: u32) -> Result<(), GuestFault> {
        self.0.read(addr, dst).map_err(|f| bus_fault(f, Access::Read))
    }
    fn write_bytes(&mut self, addr: u32, src: &[u8], _alignment: u32) -> Result<(), GuestFault> {
        self.0.write(addr, src).map_err(|f| bus_fault(f, Access::Write))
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
        let c = c.reserve(reserve);
        if let Some(r) = self.rust(&c) {
            return r;
        }
        if self.leaves != Leaves::Guest {
            let rust = match c.target {
                addr::AFTER_ROOT => self.dispatcher(&c).await,
                addr::ANIMATE => self.animate(&c).await,
                addr::COMPONENT_NODES => self.component_nodes(&c).await,
                // The leaf port declined (the record is live, or a fault).
                addr::MOTION_POSITION | addr::MOTION_BASIS if self.leaves == (Leaves::Pose { ports: true }) => self.motion(&c).await,
                // The leaf port declined (the preload is on, or a fault).
                addr::ANIMATION_GRAPH if self.leaves == (Leaves::Pose { ports: true }) => {
                    let entry = c.esp(self.cx.entry().esp);
                    let element = self.graph_element(entry, c.ecx.unwrap_or(0)).await;
                    element.map(|eax| Regs { eax, ..Regs::default() })
                }
                _ => None,
            };
            if let Some(r) = rust {
                return r;
            }
        }
        call(&self.cx, what, c).await
    }
}

/// The host of the kernels `bd090` runs inside one of its calls, the
/// animate `bdb60` and the component nodes `1d3920`, and of their typed
/// entries: [`Calls`]' memory and frame, the leaves [`Calls`] answers in
/// Rust (the composition `142a60` for `1d3920`), the type pose `109050` run
/// as Rust when `rust` ([`Calls::dispatcher`]), every other callee a guest
/// call. A type of its own, so the futures do not nest in themselves.
pub struct NestedCalls {
    calls: Calls,
    rust: bool,
}

impl NestedCalls {
    /// The typed `bdb60`'s host: `109050` as Rust when `rust`.
    pub fn new(cx: &Cx, rust: bool) -> Self {
        NestedCalls { calls: Calls::new(cx), rust }
    }
}

impl GuestMem for NestedCalls {
    fn read_u8(&self, at: u32) -> u8 {
        self.calls.read_u8(at)
    }
    fn read_u16(&self, at: u32) -> u16 {
        self.calls.read_u16(at)
    }
    fn read_u32(&self, at: u32) -> u32 {
        self.calls.read_u32(at)
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.calls.write_u8(at, v)
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        self.calls.write_u16(at, v)
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        self.calls.write_u32(at, v)
    }
    fn header(&self, h: Datum) -> u32 {
        self.calls.header(h)
    }
    fn definition(&self, tag: u32) -> u32 {
        self.calls.definition(tag)
    }
    fn info(&mut self, h: Datum) -> u32 {
        self.calls.info(h)
    }
    fn enter(&mut self, lowest: u32) {
        self.calls.enter(lowest)
    }
}

impl Callout for NestedCalls {
    async fn call(&mut self, what: &'static str, c: GuestCall) -> Regs {
        let reserve = self.calls.cx.entry().esp.wrapping_sub(self.calls.low);
        let c = c.reserve(reserve);
        if let Some(r) = self.calls.rust(&c) {
            return r;
        }
        if self.rust && c.target == addr::TYPE_POSE {
            if let Some(r) = self.calls.dispatcher(&c).await {
                return r;
            }
        }
        if c.target == addr::NODE_TREE && self.calls.leaves != Leaves::Guest {
            if let Some(r) = self.calls.node_tree(&c).await {
                return r;
            }
        }
        call(&self.calls.cx, what, c).await
    }
}

/// The host of the node tree `1d3d20`'s kernel and of its typed entry:
/// [`Calls`]' memory and frame, the leaves [`Calls`] answers in Rust (the
/// composition `142a60`), every other callee a guest call. A type of its
/// own, so the futures do not nest in themselves.
pub struct LeafCalls {
    calls: Calls,
}

impl GuestMem for LeafCalls {
    fn read_u8(&self, at: u32) -> u8 {
        self.calls.read_u8(at)
    }
    fn read_u16(&self, at: u32) -> u16 {
        self.calls.read_u16(at)
    }
    fn read_u32(&self, at: u32) -> u32 {
        self.calls.read_u32(at)
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.calls.write_u8(at, v)
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        self.calls.write_u16(at, v)
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        self.calls.write_u32(at, v)
    }
    fn header(&self, h: Datum) -> u32 {
        self.calls.header(h)
    }
    fn definition(&self, tag: u32) -> u32 {
        self.calls.definition(tag)
    }
    fn info(&mut self, h: Datum) -> u32 {
        self.calls.info(h)
    }
    fn enter(&mut self, lowest: u32) {
        self.calls.enter(lowest)
    }
}

impl Callout for LeafCalls {
    async fn call(&mut self, what: &'static str, c: GuestCall) -> Regs {
        let reserve = self.calls.cx.entry().esp.wrapping_sub(self.calls.low);
        let c = c.reserve(reserve);
        if let Some(r) = self.calls.rust(&c) {
            return r;
        }
        call(&self.calls.cx, what, c).await
    }
}

impl Walk for Calls {
    /// `engine::sim_anim::skeleton::walk` from retail's frame at `s`, on a
    /// CPU of its own at the loop's entry (`esp` the frame, `esi` 1).
    fn walk(&mut self, s: u32) -> bool {
        if self.leaves == Leaves::Guest {
            return false;
        }
        let mut cpu = CpuAbi { esp: s, esi: 1, mxcsr: self.mxcsr, ..CpuAbi::default() };
        match self.cx.write(|m| engine::sim_anim::skeleton::walk(&mut cpu, &mut Bus(m))) {
            Ok(walked) => walked,
            Err(e) => logging::gap!(false, "node matrices bd090: the skeleton walk faulted ({e}); the nodes are posed one by one"),
        }
    }

    /// The run as one memory access, each dword read then stored in turn.
    fn copy(&mut self, from: u32, to: u32, words: u32) {
        self.cx
            .write(|m| {
                for k in 0..words {
                    let v = m.u32(from.wrapping_add(4 * k))?;
                    m.write(to.wrapping_add(4 * k), &v.to_le_bytes())?;
                }
                Ok::<(), MemFault>(())
            })
            .unwrap_or_else(|e| panic!("post-update shell: copy {from:#x} to {to:#x}: {e:?}"));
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

/// `bd090 (object: stack 0)`; `ret 4`: its Rust callees in place, the
/// animation callees' ports as `impl.sim.pose-callees` says.
pub async fn node_matrices_entry(cx: Cx) -> EntryResult {
    let h = Calls::pose(&cx, callees::enabled());
    node_matrices_with(cx, h).await
}

/// `bd090` over `h`.
async fn node_matrices_with(cx: Cx, mut h: Calls) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    node_matrices::node_matrices(&mut h, e.esp, object).await;
    Ok(Ret::new(e.eax, 4))
}

/// `bdb60 (count: eax, mask: ecx, object: edx; skeleton, block, out)`;
/// `ret c`: `109050` as Rust, the other callees guest calls.
pub async fn animate_entry(cx: Cx) -> EntryResult {
    let h = NestedCalls::new(&cx, true);
    animate_with(cx, h).await
}

/// `bdb60` over `h`.
async fn animate_with(cx: Cx, mut h: NestedCalls) -> EntryResult {
    let e = cx.entry();
    let r = animate::In { count: e.eax, mask: e.ecx, object: e.edx, saved: [e.ebx, e.ebp, e.esi, e.edi] };
    let eax = animate::animate(&mut h, e.esp, r).await;
    Ok(Ret::new(eax, 12))
}

/// `1d3920 (component, mask, scale)`; `ret c`: the composition as Rust
/// under a masked MXCSR (the entry's), every other callee a guest call.
pub async fn component_nodes_entry(cx: Cx) -> EntryResult {
    let h = NestedCalls { calls: Calls::pose(&cx, false), rust: true };
    component_nodes_with(cx, h).await
}

/// `1d3920` over `h`.
async fn component_nodes_with(cx: Cx, mut h: NestedCalls) -> EntryResult {
    let e = cx.entry();
    let r = component_nodes::In { saved: [e.ebp, e.ebx, e.esi, e.edi], mxcsr: h.calls.mxcsr };
    let eax = component_nodes::component_nodes(&mut h, e.esp, r).await;
    Ok(Ret::new(eax, 12))
}

/// `1d3d20 (record: ecx; node, mask, local, orientations, count)`; `ret 14`:
/// the composition as Rust under a masked MXCSR (the entry's), the inverse,
/// basis and orientation guest calls.
pub async fn node_tree_entry(cx: Cx) -> EntryResult {
    let h = LeafCalls { calls: Calls::pose(&cx, false) };
    node_tree_with(cx, h).await
}

/// `1d3d20` over `h`.
async fn node_tree_with(cx: Cx, mut h: LeafCalls) -> EntryResult {
    let e = cx.entry();
    let r = node_tree::In { record: e.ecx, saved: [e.ebx, e.ebp, e.esi, e.edi] };
    let eax = node_tree::node_tree(&mut h, e.esp, r).await;
    Ok(Ret::new(eax, 0x14))
}

/// The x87 control word the game thread runs under (53-bit precision,
/// every exception masked), for an entry that carries none (a harness's).
pub const X87_CONTROL: u16 = 0x027f;

/// `bd970 (object, skeleton, block, mask, count, out)`; `ret 18`: every
/// callee a guest call, the frame's `mulss` under the entry's MXCSR and its
/// x87 sequence under the entry's control word.
pub async fn layers_entry(cx: Cx) -> EntryResult {
    let mxcsr = match cx.mxcsr() {
        Some(m) => m,
        None => logging::gap!(MXCSR, "layers bd970: the entry carries no MXCSR; the frame runs under {MXCSR:#x}"),
    };
    let control = match cx.x87_control() {
        Some(c) => c,
        None => logging::gap!(X87_CONTROL, "layers bd970: the entry carries no x87 control word; the frame runs under {X87_CONTROL:#x}"),
    };
    layers_with(cx, mxcsr, control).await
}

/// `bd970` under `mxcsr` and the x87 control word `control`.
async fn layers_with(cx: Cx, mxcsr: u32, control: u16) -> EntryResult {
    let e = cx.entry();
    let mut h = LeafCalls { calls: Calls::new(&cx) };
    let r = layers::In { saved: [e.ebx, e.ebp, e.esi, e.edi], mxcsr, control };
    let eax = layers::layers(&mut h, e.esp, r).await;
    Ok(Ret::new(eax, 0x18))
}

/// `a9820 (object: ecx; record)`; `ret 4`: the motion query, the record
/// class's `+88` a guest call.
pub async fn motion_query_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut h = Calls::new(&cx);
    let eax = motion::query(&mut h, e.esp, e.ecx, motion::Saved { ebx: e.ebx, esi: e.esi }).await;
    Ok(Ret::new(eax, 4))
}

/// `a98b0 (object: ecx, out: esi)`; `ret`: the query in Rust.
pub async fn motion_position_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut h = Calls::new(&cx);
    let r = motion::In { object: e.ecx, ebx: e.ebx, esi: e.esi, edi: e.edi };
    let eax = motion::position(&mut h, e.esp, r).await;
    Ok(Ret::new(eax, 0))
}

/// `a9940 (object: ecx, up: esi, forward: edi)`; `ret`: the query in Rust.
pub async fn motion_basis_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut h = Calls::new(&cx);
    let r = motion::In { object: e.ecx, ebx: e.ebx, esi: e.esi, edi: e.edi };
    let eax = motion::basis(&mut h, e.esp, r).await;
    Ok(Ret::new(eax, 0))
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

/// All but the motion query `a9820` run no guest body
/// (docs/recompiler/emit/lift-pruning.md, "The replaced list"); the
/// query's lifted callers `a969e`, `a970c` and `a97ac` keep its body.
pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::OBJECT_ANIMATION_LAYERS, LABEL, |cx| -> EntryFuture { Box::pin(layers_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::PHYSICS_COMPONENT_NODE_TREE, LABEL, |cx| -> EntryFuture { Box::pin(node_tree_entry(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::OBJECT_REPLICATED_READ, LABEL, |cx| -> EntryFuture { Box::pin(motion_query_entry(cx)) });
    b.raw()
        .implement_async(&points::OBJECT_MOTION_POSITION, LABEL, |cx| -> EntryFuture { Box::pin(motion_position_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_MOTION_BASIS, LABEL, |cx| -> EntryFuture { Box::pin(motion_basis_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::PHYSICS_COMPONENT_NODES, LABEL, |cx| -> EntryFuture { Box::pin(component_nodes_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_ANIMATE, LABEL, |cx| -> EntryFuture { Box::pin(animate_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_COMPONENT_TRANSFORM, LABEL, |cx| -> EntryFuture {
            Box::pin(component_transform_entry(cx))
        })
        .replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_NODE_MATRICES, LABEL, |cx| -> EntryFuture { Box::pin(node_matrices_entry(cx)) })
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
