//! The guest side of `sim_anim`: one animation stream evaluated natively at
//! `0x2798a0` (docs/engine/anim-sampling.md).
//!
//! `0x2798a0` is the call the three evaluation wrappers (`0x279d80`,
//! `0x279e40`, `0x27a060`) make once they hold a resolved view of the
//! animation. It sets the frame and weight globals, picks a mode and calls
//! the stream dispatcher `0x279860` for the static and the animated
//! stream; everything under it (evaluators, codecs) is replaced here with
//! one call into `sim_anim::sample`. The wrappers themselves stay guest
//! code: they call the tag resolver and the resource cache, which are not
//! animation code.
//!
//! [`stream`] reads the arguments and the view, repeats the setup's
//! arithmetic, takes the clip from the store (copying the blob the first
//! time), samples, and writes back only the record fields the guest would
//! write. It returns the [`Decline`] before writing anything when the call
//! is outside what the kernel reproduces exactly; the hook then panics
//! with its name. The family's scratch globals (`0x504410..0x5044c4`,
//! `0x55e530..0x55e590`, `0x55ebb8..0x55ebe8`) and the dead stack slots
//! are left unwritten: nothing outside the family reads them.
//!
//! [`skeleton`] is phase 1b: the skeleton walk of `bd090`, the node records
//! turned into node matrices by `sim_anim::build_matrices`
//! (docs/engine/skeleton-walk.md).
//!
//! [`markers`](markers) is phase 1c's marker slice: `b8d30`'s marker lookup
//! with the group scan and transform fill of `1d8f00` and `1d8f50` by
//! `sim_anim::model_markers` (docs/engine/markers.md).
//! [`palette`](palette) is phase 1c's first-person slice: the bone
//! palette of `16760c` by `sim_anim::palette` (docs/engine/palette.md).
//! [`unit_aim`] and [`first_person_filters`] run the complete caller
//! segments at `c7840` and `166d75`. The latter inlines the [`filter`]
//! step `11eed0` for the seat axes and weapon slots.
//!
//! [`graph_walk`] is phase 1b's other loop: the animation graph's node
//! walk `1dd1c0` by `sim_anim::graph_matrices`, checked against the guest
//! at every call by its arm (docs/engine/skeleton-walk.md, "The graph walk
//! `1dd1c0`").
mod segments;
pub use segments::{FIRST_PERSON_FILTER_SITES, UNIT_AIM_SITES, first_person_filters, unit_aim};
pub mod facial;
pub mod filter;
pub mod graph_walk;
pub mod manager;
pub mod markers;
pub mod palette;
pub mod skeleton;

use crate::function_eval::constant::{ONE, SMALL};
use crate::sim_native::Memory;
use ::sim_anim::{
    Channel, ClipStore, Effects, Frame, Mode, Ops, Record, Remap, Request, RotOp, Secondary, Shape,
    Sizes, VecOp, Which, direct, kernel,
};
use runtime::{CpuAbi, GuestFault, TransferAbi};
use sim_core::det::{self, Fp};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};

pub const STREAM: u32 = 0x0027_98a0;
/// The codec table: 40 bytes per codec, the integer-frame functions
/// (rotation, translation, scale) at `+0`, the interpolating ones at `+12`.
pub const CODECS: u32 = 0x0047_fb24;
const NEAR_ONE: u32 = 0x0045_dc78;
const SIGN_MASK: u32 = 0x0047_ffc0;
/// The direct-test composition's constants: 2.0, -1.0 and the inversion's
/// 10000.0 (`0x11dbb0`, `0x11dd80`).
const TWO: u32 = 0x0045_dc0c;
const MINUS_ONE: u32 = 0x0045_dbcc;
const HUGE: u32 = 0x0045_de38;
/// Links a direct-test walk follows before the skeleton is taken to loop.
const LINK_LIMIT: usize = 0x1_0000;
/// Bytes the setup's stack frame spans below the entry `esp` (three
/// pushes and the dispatcher's frame); records there would alias it.
const STACK_BELOW: u32 = 0x100;
/// Guest regions the original writes during the call besides the records.
const SCRATCH: [(u32, u32); 4] = [
    (0x0050_4400, 0x0050_4500),
    (0x0055_e500, 0x0055_e600),
    (0x0055_eb80, 0x0055_ec00),
    (0x0050_2430, 0x0050_2434),
];

/// The process-wide clip store.
pub static STORE: LazyLock<ClipStore> = LazyLock::new(|| ClipStore::new(&sim_core::epoch::SIM));

/// Why the kernel declined a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decline {
    /// An SSE exception the guest's MXCSR leaves unmasked (`#XM` in the
    /// guest). Every other MXCSR runs: the call computes under it
    /// (`Fp::guest`) and writes back its flags.
    Float,
    /// A guest read faulted.
    Fault,
    /// No frames (`last < 0`) or a frame beyond `cvttss2si`'s range.
    Frames,
    /// The element's direct-test block names a skeleton link outside the
    /// records (a negative parent other than -1), loops, or has a child
    /// past the 256 nodes the guest's masks hold.
    DirectTest,
    /// The shape has no layout (negative sizes, too large).
    Layout,
    /// The record buffer is misaligned or aliases the inputs or scratch.
    Records,
    /// The kernel declined, and why ([`::sim_anim::Refusal`]).
    Kernel(::sim_anim::Refusal),
    /// The element's node count exceeds the view's, so the guest's walk
    /// would read flag bits past the view's nodes.
    Nodes,
}

impl Decline {
    pub fn name(self) -> &'static str {
        match self {
            Decline::Float => "float",
            Decline::Fault => "fault",
            Decline::Frames => "frames",
            Decline::DirectTest => "direct-test",
            Decline::Layout => "layout",
            Decline::Records => "records",
            Decline::Kernel(_) => "kernel",
            Decline::Nodes => "nodes",
        }
    }
}

impl std::fmt::Display for Decline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Decline::Float => write!(f, "float: unmasked SSE exception"),
            Decline::Kernel(why) => write!(f, "kernel: {why}"),
            other => write!(f, "{}", other.name()),
        }
    }
}

/// Call counts since start, for timing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub native: u64,
    pub inactive: u64,
}

static NATIVE: AtomicU64 = AtomicU64::new(0);
static INACTIVE: AtomicU64 = AtomicU64::new(0);

/// Guest memory changed under the store (map load, checkpoint revert or
/// restore, snapshot load): move the epoch and drop every derived clip now,
/// not at the next lookup, so a map's clips are not held after it unloads.
pub fn invalidate() {
    STORE.invalidate();
}

pub fn stats() -> Stats {
    Stats {
        native: NATIVE.load(Ordering::Relaxed),
        inactive: INACTIVE.load(Ordering::Relaxed),
    }
}

/// The rotation function behind a codec-table pointer.
pub fn rotation_op(f: u32) -> Option<RotOp> {
    Some(match f {
        0x0028_c470 => RotOp::Static16,
        0x0028_c960 => RotOp::Frame16,
        0x0028_c790 => RotOp::Blend16,
        0x0028_c710 | 0x002c_4d60 => RotOp::FrameRaw,
        0x0028_c530 => RotOp::BlendF32,
        0x0028_cdb0 => RotOp::KeyInt { wide: false },
        0x0028_d560 => RotOp::KeyInt { wide: true },
        0x0028_c9e0 => RotOp::KeyInterp { wide: false },
        0x0028_d180 => RotOp::KeyInterp { wide: true },
        _ => return None,
    })
}

/// The translation function behind a codec-table pointer.
pub fn translation_op(f: u32) -> Option<VecOp> {
    Some(match f {
        0x0028_c4e0 => VecOp::Static,
        0x0028_c750 | 0x002c_4da0 => VecOp::FrameRaw,
        0x0028_c880 | 0x0028_c5d0 => VecOp::FrameLerp,
        0x0028_cf40 => VecOp::KeyInt { wide: false },
        0x0028_d6f0 => VecOp::KeyInt { wide: true },
        0x0028_cb70 => VecOp::KeyInterp { wide: false },
        0x0028_d320 => VecOp::KeyInterp { wide: true },
        _ => return None,
    })
}

/// The scale function behind a codec-table pointer.
pub fn scale_op(f: u32) -> Option<VecOp> {
    Some(match f {
        0x0028_c510 => VecOp::Static,
        0x002c_4de0 => VecOp::FrameRaw,
        0x0028_c6b0 => VecOp::FrameLerp,
        0x0028_d090 => VecOp::KeyInt { wide: false },
        0x0028_d840 => VecOp::KeyInt { wide: true },
        0x0028_ccc0 => VecOp::KeyInterp { wide: false },
        0x0028_d470 => VecOp::KeyInterp { wide: true },
        _ => return None,
    })
}

type Step<T> = Result<T, Decline>;

fn read<T>(r: Result<T, GuestFault>) -> Step<T> {
    r.map_err(|_| Decline::Fault)
}

fn ops(g: &impl Memory, codec: u8, interpolate: bool) -> Step<Ops> {
    let entry = CODECS + 40 * u32::from(codec) + if interpolate { 12 } else { 0 };
    Ok(Ops {
        rotation: rotation_op(read(g.u32(entry))?),
        translation: translation_op(read(g.u32(entry + 4))?),
        scale: scale_op(read(g.u32(entry + 8))?),
    })
}

fn clamp(index: i32, last: i32) -> u32 {
    if index < 0 { 0 } else { index.min(last) as u32 }
}

fn overlaps(a: (u32, u32), b: (u32, u32)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

/// What the call writes, decided before anything is written.
struct Plan {
    out: u32,
    records: Vec<Record>,
    written: Vec<u8>,
    effects: Effects,
}

/// One `0x2798a0` call's inputs as its wrapper leaves them: the frame in
/// XMM1, the weight in XMM4, the stack arguments and the 12-byte view at
/// ESI. A caller with no guest frame (the render setup's display overlay,
/// docs/graphics/native-objects.md "Object setup") builds it in Rust.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamCall {
    /// The MXCSR the setup and the evaluators run under.
    pub mxcsr: u32,
    /// XMM1: the frame.
    pub frame: u32,
    /// XMM4: the weight.
    pub weight: u32,
    /// Argument 1: the animation graph; `[graph + 0x10]` is its node
    /// array (32 bytes each: `+4` next sibling, `+6` first child, `+8`
    /// parent), which only the direct-test block reads.
    pub graph: u32,
    /// Argument 2: the graph element (`0x6c` bytes).
    pub element: u32,
    /// Argument 3: the skeleton's node cap.
    pub cap: u32,
    /// Argument 4: the remap, 0 for none.
    pub remap: u32,
    /// Argument 5: the node mask, 0 for none.
    pub mask: u32,
    /// Argument 7: interpolate between frames.
    pub interpolate: bool,
    /// Arguments 9 and 10 when argument 8 is set: the second frame and
    /// its blend.
    pub second: Option<(u32, u32)>,
    /// View `+0`: the resource data.
    pub data: u32,
    /// View `+4`: the data-sizes record (`element + 0x3c`).
    pub sizes: u32,
    /// View `+8`: the node count.
    pub nodes: u8,
}

/// What an active call wrote: the records it was given, updated, the
/// channel bits each took ([`kernel::ROTATION`] and the rest) and the
/// FPU effects.
pub struct Sampled {
    pub records: Vec<Record>,
    pub written: Vec<u8>,
    pub effects: Effects,
}

/// `Ok(Err(mxcsr))`: the call is inactive (weight at or below the cutoff)
/// and writes nothing but the MXCSR its compare leaves.
fn plan(c: &CpuAbi, g: &impl Memory, store: &ClipStore) -> Step<Result<Plan, u32>> {
    let sp = c.esp;
    let arg = |k: u32| read(g.u32(sp.wrapping_add(4 * k)));
    let xmm = |i: usize| u32::from_le_bytes(c.xmm[i][..4].try_into().unwrap());
    if let Some(mxcsr) = inactive(c.mxcsr, xmm(4), g)? {
        return Ok(Err(mxcsr));
    }
    let out = arg(6)?;
    let has_second = read(g.u8(sp.wrapping_add(32)))? != 0;
    let view = c.esi;
    let call = StreamCall {
        mxcsr: c.mxcsr,
        frame: xmm(1),
        weight: xmm(4),
        graph: arg(1)?,
        element: arg(2)?,
        cap: arg(3)?,
        remap: arg(4)?,
        mask: arg(5)?,
        interpolate: read(g.u8(sp.wrapping_add(28)))? != 0,
        second: if has_second {
            Some((arg(9)?, arg(10)?))
        } else {
            None
        },
        data: read(g.u32(view))?,
        sizes: read(g.u32(view.wrapping_add(4)))?,
        nodes: read(g.u8(view.wrapping_add(8)))?,
    };
    let sampled = evaluate(&call, g, store, |live, inputs| {
        let mut records = vec![[0u32; 8]; live];
        if live == 0 {
            return Ok(records);
        }
        let span = (out, out.wrapping_add(32 * live as u32));
        let frame = [
            (sp.wrapping_sub(STACK_BELOW), sp.wrapping_add(44)),
            (view, view.wrapping_add(12)),
        ];
        if out & 15 != 0
            || span.1 < span.0
            || inputs
                .iter()
                .chain(&frame)
                .chain(&SCRATCH)
                .any(|&r| overlaps(span, r))
        {
            return Err(Decline::Records);
        }
        let mut bytes = vec![0u8; 32 * live];
        read(g.read_bytes(out, &mut bytes, 1))?;
        for (r, chunk) in records.iter_mut().zip(bytes.chunks_exact(32)) {
            *r = std::array::from_fn(|k| {
                u32::from_le_bytes(chunk[4 * k..4 * k + 4].try_into().unwrap())
            });
        }
        Ok(records)
    })?;
    Ok(sampled.map(|s| Plan {
        out,
        records: s.records,
        written: s.written,
        effects: s.effects,
    }))
}

/// The setup's first test: `Some(mxcsr)` when `weight` is at or below the
/// cutoff `[0x45dbdc]` and the call writes nothing.
fn inactive(mxcsr: u32, weight: u32, g: &impl Memory) -> Step<Option<u32>> {
    let mut fp = Fp::guest(mxcsr);
    let cutoff = read(g.u32(SMALL))?;
    fp.check(weight);
    fp.check(cutoff);
    if !fp.exact() {
        return Err(Decline::Float);
    }
    Ok(det::compare(weight, cutoff)
        .is_le()
        .then(|| fp.mxcsr().unwrap_or(mxcsr)))
}

/// `0x2798a0`'s setup and evaluation for `call`, with nothing written.
/// `load(live, inputs)` gives the records the call can touch (the first
/// `live`) and may refuse records that alias `inputs`, the guest ranges
/// the call reads. `Ok(Err(mxcsr))`: inactive.
pub fn evaluate(
    call: &StreamCall,
    g: &impl Memory,
    store: &ClipStore,
    load: impl FnOnce(usize, &[(u32, u32)]) -> Result<Vec<Record>, Decline>,
) -> Result<Result<Sampled, u32>, Decline> {
    // The setup and the evaluators run under the guest's MXCSR, whatever
    // it holds, as retail's SSE code does.
    let mut fp = Fp::guest(call.mxcsr);
    let (frame, weight) = (call.frame, call.weight);
    let cutoff = read(g.u32(SMALL))?;
    fp.check(weight);
    fp.check(cutoff);
    if !fp.exact() {
        return Err(Decline::Float);
    }
    if det::compare(weight, cutoff).is_le() {
        return Ok(Err(fp.mxcsr().unwrap_or(call.mxcsr)));
    }

    let (skeleton_cap, remap, mask_at) = (call.cap, call.remap, call.mask);
    let element = call.element;
    let mut interpolate = call.interpolate;
    let one = read(g.u32(ONE))?;
    let near_one = read(g.u32(NEAR_ONE))?;
    let sign = read(g.u32(SIGN_MASK))?;
    fp.check(near_one);

    let ty = read(g.u8(element.wrapping_add(0x10)))?;
    let element_nodes = i32::from(read(g.u8(element.wrapping_add(0x13)))?);
    let last = i32::from(read(g.u16(element.wrapping_add(0x14)))? as i16) - 1;
    if last < 0 || !det::truncates(frame) {
        return Err(Decline::Frames);
    }
    // `cvttss2si` of a fraction raises PE.
    let inexact = |x: u32| f32::from_bits(det::from_int(det::truncate(x))) != f32::from_bits(x);
    if inexact(frame) {
        fp.raise(simd::PE);
    }
    let i = clamp(det::truncate(frame), last);
    let mut f = Frame { a: i, b: i, w: 0 };
    let mut secondary = None;
    if let Some((t, blend)) = call.second {
        if !det::truncates(t) {
            return Err(Decline::Frames);
        }
        if inexact(t) {
            fp.raise(simd::PE);
        }
        let j = det::truncate(t);
        let start = clamp(j, last);
        let frame2 = Frame {
            a: start,
            b: clamp(j.wrapping_add(1), last),
            w: fp.sub(t, det::from_int(start as i32)),
        };
        f.b = clamp(i as i32 + 1, last);
        f.w = fp.sub(frame, det::from_int(i as i32));
        secondary = Some(Secondary {
            frame: frame2,
            blend,
        });
    } else if interpolate {
        if i as i32 == last {
            interpolate = false;
        } else {
            f.b = clamp(i as i32 + 1, last);
            let w = fp.sub(frame, det::from_int(i as i32));
            fp.check(w);
            if !fp.exact() {
                return Err(Decline::Float);
            }
            let tiny = det::compare(cutoff, w).is_gt();
            if tiny || det::compare(w, near_one).is_gt() {
                if !tiny {
                    f.a = i + 1;
                }
                interpolate = false;
            } else {
                f.w = w;
            }
        }
    }

    // Kind 0 takes the cap when it is at most the element's node count;
    // kinds 1 and 2 walk every element node and test the cap per target.
    let count = if remap != 0 || (skeleton_cap as i32) > element_nodes {
        element_nodes
    } else {
        skeleton_cap as i32
    };

    let full = det::compare(weight, near_one).is_gt();
    let (mode, w) = if ty == 1 {
        (if full { Mode::Add } else { Mode::AddScaled }, weight)
    } else if !full {
        (Mode::Blend, weight)
    } else {
        (Mode::Replace, one)
    };

    let (data, sizes_at, view_nodes) = (call.data, call.sizes, call.nodes);
    let sizes = Sizes(read(g.load::<16>(sizes_at))?);
    let has_static = ty == 0 && sizes.static_len() != 0;
    let has_animated = sizes.animated_len() != 0;
    // `0x27a100` runs in mode 0 for the animated stream. A second frame
    // reaches the broken evaluators first (`::sim_anim::Refusal::Broken`),
    // before the block's slots matter.
    let direct = if has_animated && mode == Mode::Replace && call.second.is_none() {
        direct_block(g, call)?
    } else {
        None
    };
    if count > i32::from(view_nodes) {
        return Err(Decline::Nodes);
    }
    let shape = Shape {
        sizes,
        nodes: view_nodes,
    };
    let clip = store
        .get(sizes_at, shape, |layout| {
            let mut bytes = vec![0; layout.len as usize].into_boxed_slice();
            g.read_bytes(data, &mut bytes, 1).ok()?;
            Some(bytes)
        })
        .ok_or(Decline::Layout)?;
    let blob = (data, data.wrapping_add(clip.layout.len));

    let mut streams = [None, None];
    if has_static {
        let s = clip.stream(Which::Static).ok_or(Decline::Layout)?;
        streams[0] = Some(ops(g, s.codec, false)?);
    }
    if has_animated {
        let s = clip.stream(Which::Animated).ok_or(Decline::Layout)?;
        streams[1] = Some(ops(g, s.codec, interpolate)?);
    }

    let count_nodes = usize::try_from(count).unwrap_or(0);
    let table = if remap != 0 {
        Some(remap_table(
            g,
            &clip,
            &streams,
            remap,
            skeleton_cap,
            count_nodes,
        )?)
    } else {
        None
    };
    // The records the call can touch: below the count, or every remap
    // target.
    let live = match &table {
        None => count_nodes,
        Some(t) => t.span(),
    };
    let words = live.div_ceil(32);
    // The direct-test block also reads its nodes' and ancestors' records.
    let loaded = live.max(direct.as_ref().map_or(0, |(d, _)| d.reach()));
    let mask = if mask_at != 0 {
        let mut m = vec![0u32; words];
        for (k, w) in m.iter_mut().enumerate() {
            *w = read(g.u32(mask_at.wrapping_add(4 * k as u32)))?;
        }
        Some(m)
    } else {
        None
    };

    let mut inputs = vec![
        blob,
        (sizes_at, sizes_at.wrapping_add(16)),
        (element, element.wrapping_add(0x6c)),
    ];
    if let Some(t) = &table {
        inputs.extend_from_slice(&t.reads);
    }
    if mask_at != 0 {
        inputs.push((mask_at, mask_at.wrapping_add(4 * words as u32)));
    }
    if let Some((_, reads)) = &direct {
        inputs.extend_from_slice(reads);
    }
    let mut records = load(loaded, &inputs)?;
    if records.len() < loaded {
        return Err(Decline::Records);
    }
    records.truncate(loaded);

    if !fp.exact() {
        return Err(Decline::Float);
    }
    let request = Request {
        mode,
        weight: w,
        count,
        mask: mask.as_deref(),
        remap: table.as_ref().map(|t| Remap {
            targets: &t.targets,
            root_only: t.root_only,
            z_scale: t.z_scale,
        }),
        frame: f,
        secondary,
        one,
        sign,
        data_addr: data,
        streams,
        direct: direct.as_ref().map(|(d, _)| d),
        mxcsr: fp.mxcsr().unwrap_or(call.mxcsr),
    };
    let mut written = vec![0u8; loaded];
    let effects =
        ::sim_anim::sample(&request, &clip, &mut records, &mut written).map_err(Decline::Kernel)?;
    Ok(Ok(Sampled {
        records,
        written,
        effects,
    }))
}

/// One i16 link of the graph's node `node` at `offset`, noting the read.
fn node_link(
    g: &impl Memory,
    nodes: u32,
    reads: &mut Vec<(u32, u32)>,
    node: i32,
    offset: u32,
) -> Step<i32> {
    let at = nodes
        .wrapping_add((node as u32).wrapping_shl(5))
        .wrapping_add(offset);
    reads.push((at, at.wrapping_add(2)));
    Ok(i32::from(read(g.u16(at))? as i16))
}

/// The element's direct-test block as `0x27a100` reads it, and the guest
/// ranges it read: `None` when the element has no entries. Each entry
/// that names a record (through the remap, below the cap) gets its
/// ancestors and its children below the cap, walked through the graph's
/// node links as the guest walks them.
fn direct_block(
    g: &impl Memory,
    call: &StreamCall,
) -> Step<Option<(direct::Direct, Vec<(u32, u32)>)>> {
    let element = call.element;
    let count = read(g.u32(element.wrapping_add(0x64)))? as i32;
    if count <= 0 {
        return Ok(None);
    }
    let constants = direct::Constants {
        one: read(g.u32(ONE))?,
        two: read(g.u32(TWO))?,
        minus_one: read(g.u32(MINUS_ONE))?,
        huge: read(g.u32(HUGE))?,
    };
    let entries = read(g.u32(element.wrapping_add(0x68)))?;
    let nodes = read(g.u32(call.graph.wrapping_add(0x10)))?;
    let cap = call.cap as i32;
    let mut reads = vec![
        (element.wrapping_add(0x64), element.wrapping_add(0x6c)),
        (call.graph.wrapping_add(0x10), call.graph.wrapping_add(0x14)),
    ];
    let mut steps = Vec::new();
    for k in 0..count as u32 {
        let at = entries.wrapping_add(28u32.wrapping_mul(k));
        reads.push((at, at.wrapping_add(28)));
        let mut node = i32::from(read(g.u16(at))? as i16);
        if call.remap != 0 {
            // The enable bit, then the target, each only for this node.
            let bits = read(g.u32(call.remap.wrapping_add(0x14)))?;
            let word = bits.wrapping_add(((node >> 5) as u32).wrapping_mul(4));
            reads.push((word, word.wrapping_add(4)));
            if read(g.u32(word))? >> (node & 31) & 1 == 0 {
                continue;
            }
            let index = read(g.u32(call.remap.wrapping_add(0xc)))?;
            let target = index.wrapping_add((node as u32).wrapping_mul(2));
            reads.push((target, target.wrapping_add(2)));
            node = i32::from(read(g.u16(target))? as i16);
        }
        if node < 0 || node >= cap {
            continue;
        }
        let mut ancestors = Vec::new();
        let mut parent = node_link(g, nodes, &mut reads, node, 8)?;
        while parent != -1 {
            if parent < 0 || ancestors.len() >= LINK_LIMIT {
                return Err(Decline::DirectTest);
            }
            ancestors.push(parent as usize);
            parent = node_link(g, nodes, &mut reads, parent, 8)?;
        }
        let mut children = Vec::new();
        let mut visited = 0;
        let mut child = node_link(g, nodes, &mut reads, node, 6)?;
        while child >= 0 {
            visited += 1;
            if visited > LINK_LIMIT {
                return Err(Decline::DirectTest);
            }
            if child < cap {
                if child as usize >= direct::MAX_NODES {
                    return Err(Decline::DirectTest);
                }
                children.push(child as usize);
            }
            child = node_link(g, nodes, &mut reads, child, 4)?;
        }
        let quat = |o: u32| -> Step<i16> { Ok(read(g.u16(at.wrapping_add(o)))? as i16) };
        let word = |o: u32| read(g.u32(at.wrapping_add(o)));
        let entry = direct::Entry {
            flags: read(g.u8(at.wrapping_add(2)))?,
            rotation: [quat(4)?, quat(6)?, quat(8)?, quat(10)?],
            translation: [word(0xc)?, word(0x10)?, word(0x14)?],
            scale: word(0x18)?,
        };
        steps.push(direct::Step {
            node: node as usize,
            ancestors,
            children,
            entry,
        });
    }
    Ok(Some((direct::Direct { constants, steps }, reads)))
}

/// Guest memory behind a [`GuestMemory`](guest_layout::memory::GuestMemory),
/// as [`evaluate`] reads it. Writes fault: [`evaluate`] writes nothing.
pub struct Reader<'a>(pub &'a dyn guest_layout::memory::GuestMemory);

impl Memory for Reader<'_> {
    fn read_bytes(&self, addr: u32, dst: &mut [u8], _: u32) -> Result<(), GuestFault> {
        let len = dst.len();
        self.0.read(addr, dst).map_err(|_| GuestFault {
            addr,
            len,
            access: runtime::guest::Access::Read,
            reason: runtime::guest::FaultReason::Unmapped,
        })
    }
    fn write_bytes(&mut self, addr: u32, src: &[u8], _: u32) -> Result<(), GuestFault> {
        Err(GuestFault {
            addr,
            len: src.len(),
            access: runtime::guest::Access::Write,
            reason: runtime::guest::FaultReason::Protection,
        })
    }
}

/// The remap as the evaluators read it (docs/engine/anim-sampling.md
/// "Remapped skeletons").
struct Table {
    targets: Vec<Option<u16>>,
    root_only: bool,
    z_scale: u32,
    /// The guest ranges read, which the records must not alias.
    reads: Vec<(u32, u32)>,
}

impl Table {
    fn span(&self) -> usize {
        self.targets
            .iter()
            .flatten()
            .map(|&t| usize::from(t) + 1)
            .max()
            .unwrap_or(0)
    }
}

/// Read the remap at `at`: `+0xc` i16 target per source node, `+0x14` the
/// enable bits (one per source node), `+0x18` the root height scale, byte
/// `+0x1c` bit 0 kind 2. Only the entries of nodes the walk reaches are
/// read, as the evaluators read them: the enable bit first, the target
/// only when it is set.
fn remap_table(
    g: &impl Memory,
    clip: &::sim_anim::Clip,
    streams: &[Option<Ops>; 2],
    at: u32,
    cap: u32,
    count: usize,
) -> Step<Table> {
    let root_only = read(g.u8(at.wrapping_add(0x1c)))? & 1 != 0;
    let index = read(g.u32(at.wrapping_add(0xc)))?;
    let bits = read(g.u32(at.wrapping_add(0x14)))?;
    let z_scale = read(g.u32(at.wrapping_add(0x18)))?;
    let mut reached = vec![false; count];
    for (which, ops) in [Which::Static, Which::Animated].into_iter().zip(streams) {
        if ops.is_none() {
            continue;
        }
        let s = clip.stream(which).ok_or(Decline::Layout)?;
        for channel in [Channel::Rotation, Channel::Translation, Channel::Scale] {
            let limit = if root_only && channel != Channel::Rotation {
                count.min(1)
            } else {
                count
            };
            for &(node, _) in &s.flagged[channel as usize] {
                match reached.get_mut(usize::from(node)) {
                    Some(r) if usize::from(node) < limit => *r = true,
                    _ => break,
                }
            }
        }
    }
    let mut targets = vec![None; count];
    let mut reads = vec![(at.wrapping_add(0xc), at.wrapping_add(0x1d))];
    for (n, t) in targets.iter_mut().enumerate().filter(|&(n, _)| reached[n]) {
        let word = bits.wrapping_add(4 * (n as u32 >> 5));
        reads.push((word, word.wrapping_add(4)));
        if read(g.u32(word))? >> (n & 31) & 1 == 0 {
            continue;
        }
        let entry = index.wrapping_add(2 * n as u32);
        reads.push((entry, entry.wrapping_add(2)));
        let target = i32::from(read(g.u16(entry))? as i16);
        if target >= 0 && target < cap as i32 {
            *t = Some(target as u16);
        }
    }
    Ok(Table {
        targets,
        root_only,
        z_scale,
        reads,
    })
}

fn finish(c: &mut CpuAbi, g: &impl Memory) -> Result<TransferAbi, GuestFault> {
    let target = g.u32(c.esp)?;
    c.esp = c.esp.wrapping_add(4 + 0x28);
    Ok(TransferAbi::ret(target))
}

/// `0x2798a0` natively. `Ok(Err(why))` when the kernel declines; nothing
/// has been written then.
pub fn stream(
    c: &mut CpuAbi,
    g: &mut impl Memory,
    store: &ClipStore,
) -> Result<Result<TransferAbi, Decline>, GuestFault> {
    let plan = match plan(c, g, store) {
        Ok(p) => p,
        Err(why) => return Ok(Err(why)),
    };
    let plan = match plan {
        Ok(plan) => plan,
        Err(mxcsr) => {
            INACTIVE.fetch_add(1, Ordering::Relaxed);
            c.mxcsr = mxcsr;
            return finish(c, g).map(Ok);
        }
    };
    for (n, (rec, &bits)) in plan.records.iter().zip(&plan.written).enumerate() {
        if bits == 0 {
            continue;
        }
        let at = plan.out.wrapping_add(32 * n as u32);
        let bytes = |range: std::ops::Range<usize>| -> Vec<u8> {
            rec[range].iter().flat_map(|w| w.to_le_bytes()).collect()
        };
        if bits & kernel::ROTATION != 0 {
            g.write_bytes(at, &bytes(0..4), 1)?;
        }
        if bits & kernel::TRANSLATION != 0 {
            g.write_bytes(at.wrapping_add(0x10), &bytes(4..7), 1)?;
        }
        if bits & kernel::SCALE != 0 {
            g.write_bytes(at.wrapping_add(0x1c), &bytes(7..8), 1)?;
        }
    }
    c.mxcsr = plan.effects.mxcsr;
    if plan.effects.mmx {
        // The int16 codecs end with `emms`: TOP 0, every tag empty.
        c.x87.status &= !0x3800;
        c.x87.tag = 0xffff;
    }
    NATIVE.fetch_add(1, Ordering::Relaxed);
    finish(c, g).map(Ok)
}

pub const GUEST_CALL_LISTS: &[(&str, &[u32])] = &[
    (
        "engine::sim_anim::manager::actions",
        manager::actions::GUEST_CALLS,
    ),
    (
        "engine::sim_anim::manager::advance",
        manager::advance::GUEST_CALLS,
    ),
    (
        "engine::sim_anim::manager::channel_blend",
        manager::channel_blend::GUEST_CALLS,
    ),
    (
        "engine::sim_anim::manager::channel_eval",
        manager::channel_eval::GUEST_CALLS,
    ),
    (
        "engine::sim_anim::manager::channel_select",
        manager::channel_select::GUEST_CALLS,
    ),
    (
        "engine::sim_anim::manager::final_channels",
        manager::final_channels::GUEST_CALLS,
    ),
    (
        "engine::sim_anim::manager::graph",
        manager::graph::GUEST_CALLS,
    ),
    ("engine::sim_anim::manager::low", manager::low::GUEST_CALLS),
    (
        "engine::sim_anim::manager::queries",
        manager::queries::GUEST_CALLS,
    ),
    (
        "engine::sim_anim::manager::tracks::advance",
        manager::tracks::advance::GUEST_CALLS,
    ),
    (
        "engine::sim_anim::manager::tracks::bind",
        manager::tracks::bind::GUEST_CALLS,
    ),
    (
        "engine::sim_anim::manager::tracks::reset",
        manager::tracks::reset::GUEST_CALLS,
    ),
    (
        "engine::sim_anim::manager::upper",
        manager::upper::GUEST_CALLS,
    ),
    ("engine::sim_anim::palette", palette::GUEST_CALLS),
];
