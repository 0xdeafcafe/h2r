//! The guest side of `sim_anim::model_markers`: `b8d30`'s marker lookup
//! with the group scan `1d8f00` and the transform fill `1d8f50` as one
//! gather, one kernel call and one scatter (docs/engine/engine/markers.md;
//! phase 1c of docs/engine/sim-rewrite.md).
//!
//! The register-level port (`sim_native::marker`) is the whole of
//! `b8d30`: it takes the entry, resolves the parent chain (`b8ca0`, with
//! the attached test `10cf50`) in Rust and reads the model. At the point
//! `b8d30` calls `1d8f50` -- the render model's tag handle in `ecx`, the
//! name in `edi`, the node array in `esi`, the node matrices in `ebp`,
//! the output in `ebx`, the mirror flag at `[esp + 0xc]` and the capacity
//! at `[esp + 0x20]` -- [`run`] gathers the group table, the instances,
//! the name-filter window and the matrices, lets the kernel build every
//! record in Rust, and writes what `1d8f50` writes: the `0x70`-byte
//! records and the count in `eax`. The port then runs `b8ded` onward
//! itself (the count test, the root-marker fill when the count is zero,
//! the epilogue), so no guest body of the family runs: `b8d30`, `b8ca0`,
//! `1d8f00` and `1d8f50` are left out of the lift. Everything the family
//! writes below the arguments stays unwritten: nothing outside it reads
//! those bytes.
//!
//! It declines before writing anything, and the port panics with
//! `anim marker: <reason>` when MXCSR is not masked, nearest and
//! PE-sticky, when the kernel leaves the fast path, when the model has
//! more groups than the port's scan bound without a match, when the group
//! has more instances than the kernel gathers, when a read faults, or
//! when the output overlaps a range it reads.
use crate::function_eval::constant::{ONE, SMALL};
use guest_layout::points::TAG_ENTRIES;
use crate::sim_native::Memory;
use ::sim_anim::markers::{self, Constants, Marker};
use runtime::{CpuAbi, GuestFault};
use sim_core::math::NodeMatrix;
use std::sync::atomic::{AtomicU64, Ordering};

/// The port's group-scan bound: past it the lifted loop resumes.
pub const GROUPS_MAX: usize = 256;
/// The largest instance count the kernel gathers.
pub const INSTANCES_MAX: usize = 4096;
/// The dividend the basis leaf divides by the squared norm `[0x45dc0c]`.
const TWO: u32 = 0x0045_dc0c;
/// The render model's marker groups: count `+0x58`, array `+0x5c`; each
/// group is a name, an instance count and an instance pointer.
const GROUP_COUNT: u32 = 0x58;
const GROUPS: u32 = 0x5c;
const GROUP_BYTES: u32 = 12;
/// The slots `b8d30`'s frame holds at the call.
const MIRROR_SLOT: u32 = 0xc;
const CAPACITY_SLOT: u32 = 0x20;

/// Why the kernel declined the call; the port panics with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decline {
    /// An operation raised an SSE exception the guest's MXCSR leaves
    /// unmasked (`#XM` in the guest). Any other MXCSR runs: the kernel
    /// computes under it and writes back its flags (`Fp::guest`).
    Unmasked,
    /// A guest read faulted.
    Fault,
    /// The model has more groups than the scan bound and none matched.
    Scan,
    /// The group has more instances than the kernel gathers.
    Count,
    /// The output overlaps a range the call reads.
    Alias,
    /// A remap table sends an instance to a negative or oversized node.
    Node,
}

impl Decline {
    /// The reason as the panic names it.
    pub fn name(self) -> &'static str {
        match self {
            Decline::Unmasked => "unmasked SSE exception",
            Decline::Fault => "fault",
            Decline::Scan => "scan",
            Decline::Count => "count",
            Decline::Alias => "alias",
            Decline::Node => "node",
        }
    }
}

/// Call counts since start, for timing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Calls the kernel filled.
    pub native: u64,
    /// Marker records it wrote.
    pub markers: u64,
}

static NATIVE: AtomicU64 = AtomicU64::new(0);
static WRITTEN: AtomicU64 = AtomicU64::new(0);

pub fn stats() -> Stats {
    Stats {
        native: NATIVE.load(Ordering::Relaxed),
        markers: WRITTEN.load(Ordering::Relaxed),
    }
}

type Step<T> = Result<T, Decline>;

fn read<T>(r: Result<T, GuestFault>) -> Step<T> {
    r.map_err(|_| Decline::Fault)
}

fn overlaps(a: (u32, u32), b: (u32, u32)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

/// What the scatter writes, decided before anything is written.
struct Plan {
    /// The first selected instance's node before the remap table.
    raw_first: Option<u16>,
    out: u32,
    records: Vec<Marker>,
    /// The guest's MXCSR after the call's SSE operations.
    mxcsr: u32,
}

/// What the scan `1d8f00` and the fill `1d8f50` take, wherever the caller
/// holds it: `b8d30` in registers and its frame, the wrapper `1d90b0` on
/// its stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    /// The render model's tag handle (`ecx`).
    pub handle: u32,
    /// The group name (`edi`).
    pub name: u32,
    /// The object's node array, the name filter's table; 0 for no filter.
    pub nodes_at: u32,
    /// The node matrices.
    pub matrices_at: u32,
    /// The output records.
    pub out: u32,
    /// The low byte of the mirror argument.
    pub mirror: bool,
    /// The capacity, a signed compare against the count.
    pub capacity: i32,
    /// A table of one dword per output-node byte, or 0 for none: the
    /// record's node is its low word.
    pub remap: u32,
}

impl Call {
    /// `b8d30`'s call: the registers and the slots of its frame.
    fn from_frame(c: &CpuAbi, g: &impl Memory) -> Step<Call> {
        let sp = c.esp;
        Ok(Call {
            handle: c.ecx,
            name: c.edi,
            nodes_at: c.esi,
            matrices_at: c.ebp,
            out: c.ebx,
            mirror: read(g.u8(sp.wrapping_add(MIRROR_SLOT)))? != 0,
            capacity: read(g.u16(sp.wrapping_add(CAPACITY_SLOT)))? as i16 as i32,
            remap: 0,
        })
    }
}

fn plan(mxcsr: u32, call: &Call, g: &impl Memory) -> Step<Plan> {
    let Call { handle, name, nodes_at, matrices_at, out, mirror, capacity, remap } = *call;
    let tags = read(g.u32(TAG_ENTRIES.base))?;
    let k = Constants {
        one: read(g.u32(ONE))?,
        small: read(g.u32(SMALL))?,
        two: read(g.u32(TWO))?,
    };

    // `1d8f00`'s guards and scan.
    let mut raw_first = None;
    let mut sel = Vec::new();
    let mut instances = Vec::new();
    let mut read_spans: Vec<(u32, u32)> = Vec::new();
    if let Some(render) = group_table(g, tags, handle, name)? {
        let (count, array) = render;
        let scan = (count as usize).min(GROUPS_MAX);
        let mut names = vec![0u32; scan];
        for (n, i) in names.iter_mut().zip(0..scan) {
            *n = read(g.u32(array.wrapping_add(GROUP_BYTES * i as u32)))?;
        }
        read_spans.push((array, array.wrapping_add(GROUP_BYTES * scan as u32)));
        let Some(index) = markers::find_group(&names, name) else {
            if count as usize > GROUPS_MAX {
                return Err(Decline::Scan);
            }
            return Ok(Plan {
                raw_first: None,
                out,
                records: Vec::new(),
                mxcsr,
            });
        };
        let group = array.wrapping_add(GROUP_BYTES * index as u32);
        let count = read(g.u32(group.wrapping_add(4)))? as i32;
        let at = read(g.u32(group.wrapping_add(8)))?;
        if count > INSTANCES_MAX as i32 {
            return Err(Decline::Count);
        }
        if count > 0 {
            instances = vec![0u8; count as usize * markers::INSTANCE_BYTES];
            read(g.read_bytes(at, &mut instances, 1))?;
            read_spans.push((at, at.wrapping_add(instances.len() as u32)));
            // The name filter reads a signed byte off the node array, so
            // the window covers `base - 128` to `base + 128`.
            let window_at = nodes_at.wrapping_sub(128);
            let mut window = [0u8; 256];
            if nodes_at != 0 {
                read(g.read_bytes(window_at, &mut window, 1))?;
                read_spans.push((window_at, window_at.wrapping_add(256)));
            }
            // A zero node array is no filter (`test esi, esi`).
            let filter = (nodes_at != 0).then_some(&window);
            sel = markers::select(&instances, filter, capacity);
            raw_first = sel.first().map(|s| s.node);
            if remap != 0 {
                for s in &mut sel {
                    let at = remap.wrapping_add(4 * u32::from(s.node));
                    s.node = read(g.u32(at))? as u16;
                    read_spans.push((at, at.wrapping_add(4)));
                }
            }
        }
    }

    // The guest composes with the node as a signed word; a remap table
    // can send one below the matrices, which the port does not model.
    if sel.iter().any(|s| s.node >= 0x8000) {
        return Err(Decline::Node);
    }
    // The matrices the composed nodes read: gathered to the largest node
    // the selection names.
    let matrices = if sel.is_empty() {
        Vec::new()
    } else {
        let last = sel.iter().map(|s| u32::from(s.node)).max().unwrap();
        let mut bytes = vec![0u8; 0x34 * (last as usize + 1)];
        read(g.read_bytes(matrices_at, &mut bytes, 1))?;
        read_spans.push((matrices_at, matrices_at.wrapping_add(bytes.len() as u32)));
        bytes
            .chunks_exact(0x34)
            .map(|m| NodeMatrix::from_bytes(m.try_into().unwrap()))
            .collect::<Vec<_>>()
    };

    // The output must not overlap anything the call reads: the guest
    // interleaves its writes with those reads.
    let writes = (
        out,
        out.wrapping_add(markers::MARKER_BYTES as u32 * sel.len() as u32),
    );
    if writes.1 < writes.0 || read_spans.iter().any(|&r| overlaps(writes, r)) {
        return Err(Decline::Alias);
    }
    let (records, mxcsr) = if sel.is_empty() {
        (Vec::new(), mxcsr)
    } else {
        markers::model_markers_guest(mxcsr, &k, &instances, &sel, &matrices, mirror)
            .map_err(|_| Decline::Unmasked)?
    };
    Ok(Plan { raw_first, out, records, mxcsr })
}

/// The render model's group table, or `None` when `1d8f00` would not
/// scan: a `-1` handle or name, a zero name, a `-1` table entry or no
/// groups.
fn group_table(g: &impl Memory, tags: u32, handle: u32, name: u32) -> Step<Option<(u32, u32)>> {
    if handle == u32::MAX || name == u32::MAX || name == 0 {
        return Ok(None);
    }
    let render = read(g.u32(tags.wrapping_add((handle & 0xffff) * 16 + 8)))?;
    if render == u32::MAX {
        return Ok(None);
    }
    let count = read(g.u32(render.wrapping_add(GROUP_COUNT)))? as i32;
    if count <= 0 {
        return Ok(None);
    }
    let array = read(g.u32(render.wrapping_add(GROUPS)))?;
    Ok(Some((count as u32, array)))
}

/// Write the records and the count `1d8f50` returns; the count.
fn scatter(c: &mut CpuAbi, g: &mut impl Memory, p: &Plan) -> Result<u32, GuestFault> {
    for (n, m) in p.records.iter().enumerate() {
        g.write_bytes(
            p.out.wrapping_add(markers::MARKER_BYTES as u32 * n as u32),
            &m.to_bytes(),
            1,
        )?;
    }
    c.eax = p.records.len() as u32;
    c.mxcsr = p.mxcsr;
    NATIVE.fetch_add(1, Ordering::Relaxed);
    WRITTEN.fetch_add(p.records.len() as u64, Ordering::Relaxed);
    Ok(c.eax)
}

/// The marker fill, entered where `b8d30` calls `1d8f50`: the count of
/// records written, which is also in `eax`. A decline panics `anim marker:
/// <reason>`.
pub fn run(c: &mut CpuAbi, g: &mut impl Memory) -> Result<u32, GuestFault> {
    match fill(c, g)? {
        Ok(count) => Ok(count),
        Err(why) => unimplemented!("anim marker: {}", why.name()),
    }
}

/// [`run`] without the panic: the gather, the kernel call and the
/// scatter. `Ok(Err(why))`: declined, nothing written.
pub fn fill(c: &mut CpuAbi, g: &mut impl Memory) -> Result<Result<u32, Decline>, GuestFault> {
    let call = match Call::from_frame(c, g) {
        Ok(call) => call,
        Err(why) => return Ok(Err(why)),
    };
    fill_call(c, g, &call)
}

/// The fill for a [`Call`] the caller built (the wrapper `1d90b0`).
pub fn fill_call(
    c: &mut CpuAbi,
    g: &mut impl Memory,
    call: &Call,
) -> Result<Result<u32, Decline>, GuestFault> {
    match plan(c.mxcsr, call, g) {
        Ok(plan) => {
            if call.remap != 0 {
                see_first_person(c, g, call, &plan);
            }
            scatter(c, g, &plan).map(Ok)
        }
        Err(why) => Ok(Err(why)),
    }
}

/// Keeps the first-person lookup `0x1662c1` makes ([`seen`]): a call with a
/// remap table, from that function.
fn see_first_person(c: &CpuAbi, g: &mut impl Memory, call: &Call, plan: &Plan) {
    let Ok(caller) = g.u32(c.esp) else { return };
    if !seen::FIRST_PERSON.contains(&caller) {
        return;
    }
    let entry = plan.raw_first.and_then(|n| g.u32(call.remap.wrapping_add(4 * u32::from(n))).ok());
    let head = (0..8).map_while(|i| g.u32(call.remap.wrapping_add(4 * i)).ok()).collect();
    seen::record(seen::Seen {
        kind: seen::Kind::FirstPerson,
        caller,
        effect: 0,
        object: call.handle,
        name: call.name,
        capacity: call.capacity,
        count: plan.records.len() as u32,
        node: plan.records.first().map(|m| m.node),
        raw_node: plan.raw_first,
        remap: call.remap,
        remap_entry: entry,
        remap_head: head,
    });
}

/// The records [`fill_call`] would write for `call`, without writing them:
/// a Rust caller that wants a marker's transform (`call.out` only has to
/// keep clear of what the call reads; it is never written). The MXCSR
/// after the call is dropped: a Rust caller has no register file.
pub fn records(mxcsr: u32, call: &Call, g: &impl Memory) -> Result<Vec<Marker>, Decline> {
    plan(mxcsr, call, g).map(|p| p.records)
}

/// `1d8f00` on its own: the index of the first group of `name` in the
/// render model `handle` names, or `-1` for a `-1` handle or name, a zero
/// name, no groups or no match. The loop runs to the group count, as
/// retail's does.
pub fn scan(g: &impl Memory, handle: u32, name: u32) -> Result<u32, GuestFault> {
    if handle == u32::MAX || name == u32::MAX || name == 0 {
        return Ok(u32::MAX);
    }
    let tags = g.u32(TAG_ENTRIES.base)?;
    let render = g.u32(tags.wrapping_add((handle & 0xffff) * 16 + 8))?;
    let count = g.u32(render.wrapping_add(GROUP_COUNT))? as i32;
    if count <= 0 {
        return Ok(u32::MAX);
    }
    let array = g.u32(render.wrapping_add(GROUPS))?;
    for i in 0..count as u32 {
        if g.u32(array.wrapping_add(GROUP_BYTES * i))? == name {
            return Ok(i);
        }
    }
    Ok(u32::MAX)
}

pub use crate::effect_seen as seen;

#[cfg(test)]
mod tests;
