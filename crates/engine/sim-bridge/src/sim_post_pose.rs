//! The post-update shell's typed entries (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Post-update shell and node matrices"), replacing the register-level
//! bodies of `engine::sim_objects::{post, pose}`. All four are installed and
//! marked `replaces_guest`.
//!
//! | Entry | Point | In | Kernel (`sim_objects::post_pose`) |
//! |---|---|---|---|
//! | `bc5e0` | `OBJECT_COMPONENT_TRANSFORM` | stack: object; `ret 4` | `component_transform` |
//! | `bd090` | `OBJECT_NODE_MATRICES` | stack: object; `ret 4` | `node_matrices` |
//! | `be1d0` | `OBJECT_NODES_NOTIFY` | `eax` object; `ret` | `nodes_notify` |
//! | `bef30` | `OBJECT_ATTACHMENTS` | stack: object, lights, lists, recurse, keep; `ret 14` | `attachments` |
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
//! port takes the call; a port that declines leaves the guest call. Each
//! runs on a CPU of its own entered at the call's `ESP`, with the call's
//! registers and stack words and the return address below them, under the
//! guest's MXCSR at the entry ([`Cx::mxcsr`]; one that unmasks an exception
//! keeps every callee a guest call, a gap). The eight getters `b8bd0`,
//! `bf5a0`, `bfc90`, `bff10`, `bfe80`, `bfed0`, `bfe20` and `b6780` run
//! their kernels (`sim_objects::object_getters`, as their typed entries in
//! `sim_wake_getters` do), and the after-root dispatcher `1090d0` its
//! kernel (`object_update::type_after_root`, its type slots guest calls).
//! A fault in any of them is a gap, and the call goes to its entry. The
//! skeleton walk is one call of `engine::sim_anim::skeleton::walk` from
//! retail's frame
//! (docs/engine/engine/skeleton-walk.md); when it declines the kernel poses
//! node by node through the two leaves. So a call of `bd090` makes no guest
//! call per node, and per object only the animate `bdb60`, the type slots
//! `1090d0` reaches, and a port's declined call. The kernel's dword runs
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
//! | `1d3920` component nodes (port declined) | stack: record, `&mask`, scale |
//! | `b8bd0` parent node | `eax` parent; stack: node |
//! | `16d940` seed (port off) | stack: skeleton, orientations |
//! | `bf5a0`, `bfc90` | `eax`, `ecx` object |
//! | `bff10`, `bfe80`, `bfed0` mask | `ecx` source; `eax` mask; `eax` count, `esi` mask |
//! | `bdb60` animate | `eax` count, `ecx` mask, `edx` object; stack: skeleton, block, orientations |
//! | `bfe20` set flag | `eax` body `+4`, `ecx` `1e`, `edx` set |
//! | `b6780`, `1c6440` (port declined) | `eax` block; `ecx` block |
//! | `a98b0`, `a9940` motion (port declined) | `ecx` object, `esi` out (`edi` second out) |
//! | `1090d0` after root | `ebx` object; stack: matrices |
//!
//! The lifted C is `/Volumes/Builds/h2recomp/image/src/shard_000bc.c` to
//! `shard_000be.c`.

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
use sim_objects::post_pose::{addr, attachments, component_transform, node_matrices, nodes_notify};

use crate::callouts::call;
use crate::typed_entries::TypedEntries;

/// The label of the entries.
pub const LABEL: &str = "post-update shell: typed";

/// The points whose register-level bodies these replace.
pub const REPLACED: [&points::Point; 4] = [
    &points::OBJECT_COMPONENT_TRANSFORM,
    &points::OBJECT_NODE_MATRICES,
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

    /// `1090d0`, the after-root dispatcher, as Rust: its kernel
    /// (`object_update::type_after_root`) entered at the call's `ESP` over
    /// the dispatchers' host, whose slot calls stay guest calls. `None`
    /// (a gap) when its frame does not write.
    async fn after_root(&self, c: &GuestCall) -> Option<Regs> {
        let esp = match self.framed(c, |_, esp| Ok(esp)) {
            Ok(esp) => esp,
            Err(f) => {
                return logging::gap!(None, "node matrices bd090: the after-root frame faulted at {:#x}; 1090d0 is a guest call", f.addr);
            }
        };
        let mut host = crate::sim_object_update::Host::new(self.cx.clone());
        let out = object_update::type_after_root(&mut host, esp, c.ebx.unwrap_or(0)).await;
        Some(Regs { eax: out.eax, ..Regs::default() })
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
        if c.target == addr::AFTER_ROOT && self.leaves != Leaves::Guest {
            if let Some(r) = self.after_root(&c).await {
                return r;
            }
        }
        call(&self.cx, what, c).await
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

/// The four run no guest body (docs/recompiler/emit/lift-pruning.md, "The
/// replaced list").
pub(crate) fn install(b: &mut Builder) {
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
