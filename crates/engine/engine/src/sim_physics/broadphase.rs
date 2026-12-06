//! The world broadphase batch update's arm (0x2e0350): the prediction of
//! every register and every byte the call writes, compared with the guest's
//! answer and, once `parity` has proven the arm, applied in its place.
//! The batch owns its node and endpoint arrays as Rust vectors. The pair
//! lists and the phantom marker arrays are appended on a journal, growing
//! through the guest allocator (`sim_havok::array::expand`) when they
//! fill, and every refusal is counted by reason ([`fallbacks`]).

use crate::sim_native::spans::Spans;
use runtime::{CpuAbi, Guest, guest::Access};
use sim_havok::broadphase::{Crossing, Endpoint, Node, Sweep};
use sim_havok::mem::{Journal, Words};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

const NODE_ARRAY: u32 = 0x40;
const AXIS_ARRAYS: [u32; 3] = [0x4c, 0x58, 0x64];
const MARKERS: u32 = 0x78;
// Read all float coefficients through the guest. The bias is added *after*
// clamping and the resulting bits select the integer endpoint.
const QUANTIZE_BIAS: u32 = 0x0041_25c0;
const QUANTIZE_UPPER: u32 = 0x0041_25d0;
const QUANTIZE_LOWER: u32 = 0x0041_25e0;

#[derive(Clone, Copy)]
struct Array {
    data: u32,
    count: u32,
}

impl Array {
    fn read(g: &Guest, header: u32) -> Option<Self> {
        let data = g.u32(header).ok()?;
        let count = g.u32(header.checked_add(4)?).ok()?;
        Some(Self { data, count })
    }

    fn bytes(self, g: &Guest, width: u32) -> Option<Vec<u8>> {
        // Node and endpoint indices are 16 bits. This also bounds work
        // before reserving memory for an unrecognised guest array.
        if self.count > 1 << 16 { return None; }
        let len = self.count.checked_mul(width)?;
        self.data.checked_add(len)?;
        let mut out = vec![0;len as usize];
        if len != 0 { g.read_bytes(self.data, &mut out, 1).ok()?; }
        Some(out)
    }
}

fn word(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at],bytes[at+1]])
}

fn nodes(bytes: &[u8]) -> Vec<Node> {
    bytes.chunks_exact(16).map(|b| Node {
        lower: [word(b,8),word(b,0),word(b,2)],
        upper: [word(b,10),word(b,4),word(b,6)],
        handle: u32::from_le_bytes(b[12..16].try_into().unwrap()),
    }).collect()
}

fn node_bytes(nodes: &[Node]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nodes.len()*16);
    for node in nodes {
        for value in [node.lower[1],node.lower[2],node.upper[1],node.upper[2],node.lower[0],node.upper[0]] {
            out.extend(value.to_le_bytes());
        }
        out.extend(node.handle.to_le_bytes());
    }
    out
}

fn vector(g: &Guest, p:u32) -> Option<u128> {
    if p & 15 != 0 { return None; }
    Some(u128::from_le_bytes(g.read(p).ok()?))
}

struct Quantizer {
    offsets: [u128;2],
    scale: u128,
    bounds: [u128;2],
    bias: u128,
}

impl Quantizer {
    fn read(g: &Guest, world:u32) -> Option<Self> {
        Some(Self {
            offsets: [vector(g,world.checked_add(0x10)?)?,vector(g,world.checked_add(0x20)?)?],
            scale:vector(g,world.checked_add(0x30)?)?,
            bounds:[vector(g,QUANTIZE_LOWER)?,vector(g,QUANTIZE_UPPER)?],
            bias:vector(g,QUANTIZE_BIAS)?,
        })
    }

    fn corner(&self, input:u128, high:bool, mxcsr:&mut u32) -> Result<(u128,[u16;3]),Decline> {
        let float = |_| Decline::Float;
        let shifted = simd::addps(mxcsr,input,self.offsets[high as usize]).map_err(float)?;
        let scaled = simd::mulps(mxcsr,shifted,self.scale).map_err(float)?;
        let capped = simd::minps(mxcsr,scaled,self.bounds[1]).map_err(float)?;
        let floored = simd::maxps(mxcsr,capped,self.bounds[0]).map_err(float)?;
        let encoded = simd::addps(mxcsr,floored,self.bias).map_err(float)?;
        let ends = std::array::from_fn(|i| {
            let coord = (encoded >> (32*i+7)) as u16;
            if high { coord | 1 } else { coord & !1 }
        });
        Ok((encoded,ends))
    }
}

/// Why a call was left to the lifted entry, counted by reason
/// ([`fallbacks`]). `Memory` and `Float` are environment declines: the
/// guest's faults and float state, which the model does not carry. The rest
/// are the model's own limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decline {
    /// A word, vector or array the call reads is unreadable or misaligned
    /// (retail would fault), or the batch is past the work bound.
    Memory,
    /// A quantizer operation raised an exception flag the model does not
    /// carry.
    Float,
    /// The sweep's rows disagree with its endpoint arrays, or a node id is
    /// outside the node array.
    Sweep,
    /// An array's growth took an allocator route outside `sim_havok::mem`.
    Grow,
    /// A store lands on a word the batch reads from the guest.
    Alias,
    /// The prediction's spans alias one another or are not plain writable
    /// RAM; counted by the arm, not by [`capture`].
    Apply,
}

impl Decline {
    pub const ALL: [Decline; 6] = [Decline::Memory, Decline::Float, Decline::Sweep, Decline::Grow, Decline::Alias, Decline::Apply];

    pub fn name(self) -> &'static str {
        match self {
            Decline::Memory => "memory",
            Decline::Float => "float",
            Decline::Sweep => "sweep",
            Decline::Grow => "grow",
            Decline::Alias => "alias",
            Decline::Apply => "apply",
        }
    }
}

static FALLBACKS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

pub fn count(reason: Decline) {
    FALLBACKS[reason as usize].fetch_add(1, Ordering::Relaxed);
}

/// The batch update's declines since start, by reason, in [`Decline::ALL`]
/// order.
pub fn fallbacks() -> [(&'static str, u64); 6] {
    Decline::ALL.map(|d| (d.name(), FALLBACKS[d as usize].load(Ordering::Relaxed)))
}

struct View<'a>(&'a Guest);

impl Words for View<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

fn load(j: &Journal, at: u32, bytes: u32) -> Result<u32, Decline> {
    j.load(at, bytes).ok_or(Decline::Memory)
}

fn store(j: &mut Journal, at: u32, bytes: u32, value: u32) -> Result<(), Decline> {
    j.store(at, bytes, value).ok_or(Decline::Memory)
}

const COUNT: u32 = 4;
const CAPACITY: u32 = 8;
const CAPACITY_MASK: u32 = 0x7fff_ffff;

/// The guest's growth test before an append: the count equals the
/// capacity (flag clear). `0x002d91d0(array, element)` then runs.
fn grow_when_full(j: &mut Journal, array: u32, element: u32) -> Result<(), Decline> {
    let count = load(j, array.wrapping_add(COUNT), 4)?;
    let capacity = load(j, array.wrapping_add(CAPACITY), 4)? & CAPACITY_MASK;
    if count == capacity {
        sim_havok::array::expand(j, array, element).ok_or(Decline::Grow)?;
    }
    Ok(())
}

/// A pair list's append (`[ebp+0x14]`, `[ebp+0x18]`): grow when full, raise
/// the count, then store the two handles at the old end.
fn append_pair(j: &mut Journal, array: u32, handles: [u32; 2]) -> Result<(), Decline> {
    grow_when_full(j, array, 8)?;
    let count = load(j, array.wrapping_add(COUNT), 4)?;
    let data = load(j, array, 4)?;
    store(j, array.wrapping_add(COUNT), 4, count.wrapping_add(1))?;
    let at = data.wrapping_add(count.wrapping_mul(8));
    store(j, at, 4, handles[0])?;
    store(j, at.wrapping_add(4), 4, handles[1])
}

/// A marker array's append: grow when full, store the node id at the end,
/// then raise the count.
fn marker_add(j: &mut Journal, array: u32, node: u16) -> Result<(), Decline> {
    grow_when_full(j, array, 2)?;
    let count = load(j, array.wrapping_add(COUNT), 4)?;
    let data = load(j, array, 4)?;
    store(j, data.wrapping_add(count.wrapping_mul(2)), 2, u32::from(node))?;
    let count = load(j, array.wrapping_add(COUNT), 4)?;
    store(j, array.wrapping_add(COUNT), 4, count.wrapping_add(1))
}

/// A marker array's swap-remove. A node that is not listed, or an array
/// whose signed count is not positive, leaves the index at -1: the count
/// still drops and the last word is written over the word before the data.
fn marker_remove(j: &mut Journal, array: u32, node: u16) -> Result<(), Decline> {
    let count = load(j, array.wrapping_add(COUNT), 4)?;
    let mut index = u32::MAX;
    if (count as i32) > 0 {
        // Retail scans to the count; so does this, up to the work bound.
        if count > 1 << 16 {
            return Err(Decline::Memory);
        }
        let data = load(j, array, 4)?;
        for i in 0..count {
            if load(j, data.wrapping_add(i.wrapping_mul(2)), 2)? == u32::from(node) {
                index = i;
                break;
            }
        }
    }
    let last = load(j, array.wrapping_add(COUNT), 4)?.wrapping_sub(1);
    store(j, array.wrapping_add(COUNT), 4, last)?;
    let data = load(j, array, 4)?;
    let moved = load(j, data.wrapping_add(last.wrapping_mul(2)), 2)?;
    store(j, data.wrapping_add(index.wrapping_mul(2)), 2, moved)
}

pub struct Prediction {
    cpu: CpuAbi,
    spans: Vec<(u32, Vec<u8>)>,
}

impl Prediction {
    /// The differential tests' check: the guest's answer equals this one.
    #[cfg(test)]
    pub fn matches(&self,cpu:&CpuAbi,g:&Guest) -> bool {
        let mut expected = self.cpu;
        expected.eip = cpu.eip; // The hook dispatcher owns the return PC.
        if &expected != cpu { return false; }
        self.spans.iter().all(|(start,bytes)| {
            let mut observed = vec![0;bytes.len()];
            g.read_bytes(*start, &mut observed, 1).is_ok() && observed == *bytes
        })
    }

    /// Answer the call in the guest's place: every predicted span written,
    /// every register the prediction holds (the whole `CpuAbi` but `eip`,
    /// which the dispatcher owns). Refused, with nothing written, when a
    /// span is not plain writable RAM (an access trap, a read-only page;
    /// pages are looked up one by one) or when two spans share
    /// physical bytes, whose final value would then depend on the write
    /// order the prediction does not model.
    pub fn apply(&self, cpu: &mut CpuAbi, g: &mut Guest) -> bool {
        let mut physical: Vec<Spans> = Vec::with_capacity(self.spans.len());
        for (at, bytes) in &self.spans {
            // One lookup per page: a span can cross page mappings.
            let Some(range) = Spans::checked(&*g, *at, bytes.len(), Access::Write, 1) else { return false };
            if physical.iter().any(|r| r.overlaps(&range)) {
                return false;
            }
            physical.push(range);
        }
        for (at, bytes) in &self.spans {
            if g.write_bytes(*at, bytes, 1).is_err() {
                // Checked writable above; unreachable short of a racing remap.
                return false;
            }
        }
        let eip = cpu.eip;
        *cpu = self.cpu;
        cpu.eip = eip;
        true
    }

    fn span(&mut self,at:u32, bytes:Vec<u8>) -> Option<()> {
        at.checked_add(u32::try_from(bytes.len()).ok()?)?;
        if !bytes.is_empty() { self.spans.push((at,bytes)); }
        Some(())
    }

    fn word(&mut self,at:u32, value:u32) -> Option<()> {
        self.span(at,value.to_le_bytes().to_vec())
    }
}

pub fn capture(cpu:&CpuAbi, g:&Guest) -> Result<Prediction,Decline> {
    let read = |at:u32| g.u32(at).map_err(|_| Decline::Memory);
    let plus = |a:u32,b:u32| a.checked_add(b).ok_or(Decline::Memory);
    let aligned = |at:u32| vector(g,at).ok_or(Decline::Memory);
    let stack = cpu.esp;
    let handles = read(plus(stack,4)?)?;
    let boxes = read(plus(stack,8)?)?;
    let n = read(plus(stack,12)?)?;
    let end = handles.checked_add(n.checked_mul(4).ok_or(Decline::Memory)?).ok_or(Decline::Memory)?;
    let mut answer = Prediction { cpu:*cpu, spans:Vec::new() };
    answer.cpu.esp = plus(stack,24)?;
    answer.cpu.eax = end;
    answer.cpu.ecx = end;
    super::arithmetic(&mut answer.cpu,end,end,true);
    if n == 0 { return Ok(answer); }
    if n > 1 << 16 { return Err(Decline::Memory); }

    let world = cpu.ecx;
    let node_array = Array::read(g,plus(world,NODE_ARRAY)?).ok_or(Decline::Memory)?;
    let node_rows = nodes(&node_array.bytes(g,16).ok_or(Decline::Memory)?);
    let mut axes = [Vec::new(),Vec::new(),Vec::new()];
    let mut axis_data = [0;3];
    for (i,offset) in AXIS_ARRAYS.into_iter().enumerate() {
        let a = Array::read(g,plus(world,offset)?).ok_or(Decline::Memory)?;
        axis_data[i] = a.data;
        axes[i] = a.bytes(g,4).ok_or(Decline::Memory)?.chunks_exact(4).map(|b| Endpoint { value:word(b,0), node:word(b,2) }).collect();
    }
    let mut sweep = Sweep { axes, nodes:node_rows };
    // The pair lists are the caller's: the guest appends to them in place,
    // growing them through the allocator when they fill.
    let added_header = read(plus(stack,16)?)?;
    let removed_header = read(plus(stack,20)?)?;
    let view = View(g);
    let mut j = Journal::new(&view);
    let quantizer = Quantizer::read(g,world).ok_or(Decline::Memory)?;
    // What the model reads from the guest itself, not through the journal:
    // no store of the batch may land on it.
    let mut reads: Vec<(u32,u32)> = vec![(handles,4*n),(boxes,32*n),(world,0x80),(QUANTIZE_BIAS,0x40)];
    let mut objects = BTreeSet::new();
    let mut aabb = boxes;
    let mut upper_bits = 0;
    for i in 0..n {
        let handle = read(plus(handles,4*i)?)?;
        objects.insert(handle);
        let node = u16::try_from(read(handle)?).map_err(|_| Decline::Sweep)?;
        let (_,lower) = quantizer.corner(aligned(aabb)?,false,&mut answer.cpu.mxcsr)?;
        let (encoded,upper) = quantizer.corner(aligned(plus(aabb,16)?)?,true,&mut answer.cpu.mxcsr)?;
        upper_bits = encoded;
        aabb = plus(aabb,32)?;
        let mut failure = None;
        let moved = sweep.update(node,lower,upper, |crossing| {
            let done = match crossing {
                Crossing::Pair { added, handles } => append_pair(&mut j, if added { added_header } else { removed_header }, handles),
                Crossing::Marker { added, offset, node } => {
                    // `[world+0x78] + offset`, whose `+4` is the array.
                    load(&j, world.wrapping_add(MARKERS), 4).and_then(|table| {
                        let array = table.wrapping_add(offset).wrapping_add(4);
                        if added { marker_add(&mut j, array, node) } else { marker_remove(&mut j, array, node) }
                    })
                }
            };
            done.map_err(|why| failure = Some(why)).ok()
        });
        if moved.is_none() { return Err(failure.unwrap_or(Decline::Sweep)); }
    }

    answer.cpu.edx = removed_header;
    for (dst,value) in answer.cpu.xmm.iter_mut().zip([quantizer.scale,quantizer.bias,quantizer.bounds[0],quantizer.bounds[1],quantizer.offsets[1],upper_bits]) {
        *dst = value.to_le_bytes();
    }
    let span = |answer:&mut Prediction, at:u32, bytes:Vec<u8>| answer.span(at,bytes).ok_or(Decline::Memory);
    answer.word(plus(stack,8)?,aabb).ok_or(Decline::Memory)?;
    span(&mut answer,node_array.data,node_bytes(&sweep.nodes))?;
    for (base,ends) in axis_data.into_iter().zip(sweep.axes) {
        let mut bytes = Vec::with_capacity(4*ends.len());
        for end in ends { bytes.extend(end.value.to_le_bytes()); bytes.extend(end.node.to_le_bytes()); }
        span(&mut answer,base,bytes)?;
    }

    // The journal's stores, in address order, adjacent words as one span.
    let stores = j.finish();
    reads.extend(objects.iter().map(|&o| (o,4)));
    let hits = |at:u32,(start,len):(u32,u32)| u64::from(at) < u64::from(start)+u64::from(len) && u64::from(start) < u64::from(at)+4;
    if stores.keys().any(|&at| reads.iter().any(|&r| hits(at,r))) { return Err(Decline::Alias); }
    let mut run: Option<(u32,Vec<u8>)> = None;
    for (at,value) in stores {
        match &mut run {
            Some((start,bytes)) if start.wrapping_add(bytes.len() as u32) == at => bytes.extend(value.to_le_bytes()),
            _ => {
                if let Some((start,bytes)) = run.take() { span(&mut answer,start,bytes)?; }
                run = Some((at,value.to_le_bytes().to_vec()));
            }
        }
    }
    if let Some((start,bytes)) = run { span(&mut answer,start,bytes)?; }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::guest::Permissions;

    const STACK: u32 = 0x0020_0000;
    const HANDLES: u32 = 0x0035_0000;
    const BOXES: u32 = 0x0036_0000;
    /// The moved object: the batch lists its address, its first word is the node id.
    const OBJECT: u32 = 0x0035_1000;
    /// The removed and added pair arrays' data, in `Array::bytes` order.
    const PAIRS: [u32; 2] = [0x0037_1000, 0x0037_0000];
    const ADDED: u32 = 0x0038_1000;
    const REMOVED: u32 = 0x0038_0000;
    const WORLD: u32 = 0x0030_0000;
    const NODES: u32 = 0x0031_0000;
    const AXES: [u32; 3] = [0x0032_0000, 0x0033_0000, 0x0034_0000];

    /// A f32 whose quantized endpoint is `end`: bits 7..23 carry it.
    fn coord(end: u16) -> u32 {
        u32::from(end) << 7
    }

    fn vector(g: &mut Guest, at: u32, lanes: [u32; 4]) {
        let packed: u128 = lanes.iter().rev().fold(0, |p, &w| p << 32 | u128::from(w));
        g.write_bytes(at, &packed.to_le_bytes(), 1).unwrap();
    }

    fn node(g: &mut Guest, i: usize, lower: [u16; 3], upper: [u16; 3], handle: u32) {
        let at = NODES + 16 * i as u32;
        for (word, value) in [
            (at, lower[1]),
            (at + 2, lower[2]),
            (at + 4, upper[1]),
            (at + 6, upper[2]),
            (at + 8, lower[0]),
            (at + 10, upper[0]),
        ] {
            g.write_bytes(word, &value.to_le_bytes(), 1).unwrap();
        }
        g.write_bytes(at + 12, &handle.to_le_bytes(), 1).unwrap();
    }

    /// One axis array: its header at `W + 0x4c + 0xc*i`, its endpoints at
    /// `AXES[i]`, each four bytes (value, node).
    fn axis(g: &mut Guest, i: usize, ends: &[(u16, u16)]) {
        let at = AXES[i];
        for (slot, &(value, node)) in ends.iter().enumerate() {
            g.write_bytes(at + 4 * slot as u32, &value.to_le_bytes(), 1).unwrap();
            g.write_bytes(at + 4 * slot as u32 + 2, &node.to_le_bytes(), 1).unwrap();
        }
        let header = WORLD + 0x4c + 0xc * i as u32;
        g.set_u32(header, at).unwrap();
        g.set_u32(header + 4, ends.len() as u32).unwrap();
        g.set_u32(header + 8, 16).unwrap();
    }

    fn guest() -> Guest {
        let mut g = Guest::new();
        g.map_zeroed(0x0020_0000, 0x1000, Permissions::RW).unwrap();
        g.map_zeroed(0x0030_0000, 0x9_0000, Permissions::RW).unwrap();
        g.map_zeroed(0x0041_2000, 0x1000, Permissions::RW).unwrap();
        // The quantizer: no offset, unit scale, unbounded clamp, no bias.
        vector(&mut g, WORLD + 0x10, [0; 4]);
        vector(&mut g, WORLD + 0x20, [0; 4]);
        vector(&mut g, WORLD + 0x30, [1f32.to_bits(); 4]);
        vector(&mut g, QUANTIZE_BIAS, [0; 4]);
        vector(&mut g, QUANTIZE_UPPER, [f32::INFINITY.to_bits(); 4]);
        vector(&mut g, QUANTIZE_LOWER, [f32::NEG_INFINITY.to_bits(); 4]);
        g.set_u32(WORLD + NODE_ARRAY, NODES).unwrap();
        g.set_u32(WORLD + NODE_ARRAY + 4, 4).unwrap();
        g.set_u32(WORLD + NODE_ARRAY + 8, 8).unwrap();
        // Node 1 spans 2..5 everywhere; nodes 2 and 3 sit beyond it on X
        // and share its span on Y and Z, so a move on X crosses both.
        let x: &[(u16, u16)] = &[(0, 0), (2, 1), (5, 1), (6, 2), (9, 2), (10, 3), (13, 3), (99, 0)];
        let flat: &[(u16, u16)] = &[(0, 0), (2, 1), (2, 2), (2, 3), (5, 1), (5, 2), (5, 3), (99, 0)];
        let axes = [x, flat, flat];
        for (i, ends) in axes.iter().enumerate() {
            axis(&mut g, i, ends);
        }
        // A node row holds the *slots* of its endpoints in each axis array,
        // not their values (`sim_havok::broadphase::Node`). Odd values are
        // upper ends.
        for id in 0..4u16 {
            let slot = |a: usize, upper: bool| {
                let at = axes[a].iter().position(|&(v, n)| n == id && (v & 1 != 0) == upper).unwrap();
                at as u16
            };
            let lower = std::array::from_fn(|a| slot(a, false));
            let upper = std::array::from_fn(|a| slot(a, true));
            node(&mut g, usize::from(id), lower, upper, u32::from(id) * 8);
        }
        for (at, data) in [(ADDED, PAIRS[1]), (REMOVED, PAIRS[0])] {
            g.set_u32(at, data).unwrap();
            g.set_u32(at + 4, 0).unwrap();
            g.set_u32(at + 8, 16).unwrap();
        }
        g
    }

    fn cpu(g: &mut Guest, n: u32, min: [u16; 3], max: [u16; 3]) -> CpuAbi {
        g.set_u32(STACK + 4, HANDLES).unwrap();
        g.set_u32(STACK + 8, BOXES).unwrap();
        g.set_u32(STACK + 12, n).unwrap();
        g.set_u32(STACK + 16, ADDED).unwrap();
        g.set_u32(STACK + 20, REMOVED).unwrap();
        g.set_u32(HANDLES, OBJECT).unwrap();
        g.set_u32(OBJECT, 1).unwrap(); // the batch moves node 1
        vector(g, BOXES, [coord(min[0]), coord(min[1]), coord(min[2]), 0]);
        vector(g, BOXES + 16, [coord(max[0]), coord(max[1]), coord(max[2]), 0]);
        CpuAbi { ecx: WORLD, esp: STACK, ..CpuAbi::default() }
    }

    /// The guest performs the predicted writes and returns with the
    /// predicted registers; one flipped byte then breaks the comparison.
    fn round_trips(n: u32, min: [u16; 3], max: [u16; 3], pairs: u32) {
        let mut g = guest();
        let c = cpu(&mut g, n, min, max);
        let prediction = capture(&c, &g).unwrap();
        let end = HANDLES + 4 * n;
        assert_eq!((prediction.cpu.eax, prediction.cpu.ecx, prediction.cpu.edx), (end, end, REMOVED));
        assert_eq!(prediction.cpu.esp, STACK + 24);
        for (at, bytes) in &prediction.spans {
            g.write_bytes(*at, bytes, 1).unwrap();
        }
        for side in [REMOVED, ADDED] {
            assert_eq!(g.u32(side + 4).unwrap(), pairs, "{side:#x}");
        }
        let mut after = prediction.cpu;
        after.eip = 0x999;
        assert!(prediction.matches(&after, &g));
        let (at, bytes) = prediction.spans.last().unwrap();
        g.write_bytes(*at, &[bytes[0] ^ 1], 1).unwrap();
        assert!(!prediction.matches(&after, &g));
    }

    #[test]
    fn a_still_batch_predicts_no_pair_writes() {
        round_trips(1, [2, 2, 2], [5, 5, 5], 0);
    }

    #[test]
    fn a_moved_box_predicts_both_pair_lists_in_crossing_order() {
        // Node 1 jumps past nodes 2 and 3 on X: both pairs are added at the
        // new place and removed at the old one, in crossing order.
        round_trips(1, [14, 2, 2], [17, 5, 5], 2);
        let mut g = guest();
        let c = cpu(&mut g, 1, [14, 2, 2], [17, 5, 5]);
        let prediction = capture(&c, &g).unwrap();
        let expected: Vec<u8> = [8u32, 16, 8, 24].into_iter().flat_map(u32::to_le_bytes).collect();
        for at in PAIRS {
            let bytes = prediction.spans.iter().find(|(start, _)| *start == at).unwrap();
            assert_eq!(bytes.1, expected, "{at:#x}");
        }
    }

    /// Applied, the prediction leaves the bytes and registers the guest's
    /// own answer leaves: the pair lists in crossing order, the popped
    /// frame, and `eip` untouched.
    #[test]
    fn an_applied_prediction_leaves_the_guests_answer() {
        let mut g = guest();
        let entry = cpu(&mut g, 1, [14, 2, 2], [17, 5, 5]);
        let prediction = capture(&entry, &g).unwrap();
        // The guest's answer, as the comparison sees it at the return.
        let mut by_guest = guest();
        cpu(&mut by_guest, 1, [14, 2, 2], [17, 5, 5]);
        for (at, bytes) in &prediction.spans {
            by_guest.write_bytes(*at, bytes, 1).unwrap();
        }
        let mut applied = CpuAbi { eip: 0x2e_0350, ..entry };
        assert!(prediction.apply(&mut applied, &mut g));
        assert_eq!(applied.eip, 0x2e_0350, "the dispatcher owns the return");
        assert_eq!((applied.esp, applied.eax, applied.edx), (STACK + 24, HANDLES + 4, REMOVED));
        let mut expected = prediction.cpu;
        expected.eip = applied.eip;
        assert!(expected == applied);
        assert!(prediction.matches(&applied, &g));
        let expected: Vec<u8> = [8u32, 16, 8, 24].into_iter().flat_map(u32::to_le_bytes).collect();
        for at in PAIRS {
            let mut got = vec![0; expected.len()];
            g.read_bytes(at, &mut got, 1).unwrap();
            assert_eq!(got, expected, "{at:#x}");
        }
        for (start, len) in [(0x0020_0000, 0x1000), (0x0030_0000, 0x9_0000)] {
            let (mut a, mut b) = (vec![0; len], vec![0; len]);
            g.read_bytes(start, &mut a, 1).unwrap();
            by_guest.read_bytes(start, &mut b, 1).unwrap();
            assert!(a == b, "{start:#x}: the applied bytes differ from the guest's");
        }
    }

    /// Two spans on the same physical bytes, or one on read-only memory:
    /// the apply refuses and writes nothing.
    #[test]
    fn an_apply_refuses_aliased_or_unwritable_spans_untouched() {
        let mut g = guest();
        let entry = cpu(&mut g, 1, [14, 2, 2], [17, 5, 5]);
        let mut prediction = capture(&entry, &g).unwrap();
        let (at, bytes) = prediction.spans[0].clone();
        prediction.spans.push((at, bytes.iter().map(|b| b ^ 0xff).collect()));
        let before = g.u32(STACK + 8).unwrap();
        let mut c = entry;
        assert!(!prediction.apply(&mut c, &mut g));
        assert!(c == entry);
        assert_eq!(g.u32(STACK + 8).unwrap(), before);

        let mut g = guest();
        let entry = cpu(&mut g, 1, [14, 2, 2], [17, 5, 5]);
        let mut prediction = capture(&entry, &g).unwrap();
        g.map_zeroed(0x0050_0000, 0x1000, Permissions::READ).unwrap();
        prediction.spans.push((0x0050_0000, vec![1; 4]));
        let mut c = entry;
        assert!(!prediction.apply(&mut c, &mut g));
        assert!(c == entry);
        assert_eq!(g.u32(STACK + 8).unwrap(), before);
    }

    #[test]
    fn an_empty_batch_and_a_misaligned_box_decline_cleanly() {
        let mut g = guest();
        let c = cpu(&mut g, 0, [2, 2, 2], [5, 5, 5]);
        let prediction = capture(&c, &g).unwrap();
        assert_eq!(prediction.spans.len(), 0);
        let mut after = prediction.cpu;
        after.eip = 0x999;
        assert!(prediction.matches(&after, &g));
        // The first box must be vector-aligned.
        g.set_u32(STACK + 12, 1).unwrap();
        g.set_u32(STACK + 8, BOXES + 8).unwrap();
        assert_eq!(capture(&c, &g).err(), Some(Decline::Memory));
        // A node id the sweep does not know.
        g.set_u32(STACK + 8, BOXES).unwrap();
        g.set_u32(OBJECT, 9).unwrap();
        assert_eq!(capture(&c, &g).err(), Some(Decline::Sweep));
    }

    /// A pair list that fills grows through the allocator. With no memory
    /// system behind `[0x00480118]` the model declines, by reason.
    #[test]
    fn a_full_pair_list_declines_as_grow_when_the_allocator_is_not_modelled() {
        let mut g = guest();
        let c = cpu(&mut g, 1, [14, 2, 2], [17, 5, 5]);
        g.set_u32(ADDED + 8, 0).unwrap();
        assert_eq!(capture(&c, &g).err(), Some(Decline::Grow));
    }

    /// A phantom marker array's append and swap-remove, in place: the
    /// node id lands at the end of the list and the count follows.
    #[test]
    fn marker_appends_and_swap_removes_are_journaled_in_place() {
        const ARRAY: u32 = 0x0039_0000;
        const DATA: u32 = 0x0039_1000;
        let mut g = guest();
        g.map_zeroed(ARRAY, 0x2000, Permissions::RW).unwrap();
        // data 7, 9, 11 (count 3, capacity 4)
        for (i, v) in [7u16, 9, 11].into_iter().enumerate() {
            g.write_bytes(DATA + 2 * i as u32, &v.to_le_bytes(), 1).unwrap();
        }
        g.set_u32(ARRAY, DATA).unwrap();
        g.set_u32(ARRAY + 4, 3).unwrap();
        g.set_u32(ARRAY + 8, 4).unwrap();
        let view = View(&g);
        let mut j = Journal::new(&view);
        marker_add(&mut j, ARRAY, 13).unwrap();
        assert_eq!((j.load(ARRAY + 4, 4), j.load(DATA + 6, 2)), (Some(4), Some(13)));
        marker_remove(&mut j, ARRAY, 7).unwrap();
        assert_eq!((j.load(ARRAY + 4, 4), j.load(DATA, 2), j.load(DATA + 6, 2)), (Some(3), Some(13), Some(13)));
        // A node that is not listed drops the count and writes the last word
        // over the word before the data.
        marker_remove(&mut j, ARRAY, 99).unwrap();
        assert_eq!((j.load(ARRAY + 4, 4), j.load(DATA - 2, 2)), (Some(2), j.load(DATA + 4, 2)));
        // An empty list underflows to -1 and writes its own word back.
        let mut j = Journal::new(&view);
        g_count_zero(&mut j, ARRAY);
        marker_remove(&mut j, ARRAY, 5).unwrap();
        assert_eq!(j.load(ARRAY + 4, 4), Some(u32::MAX));
    }

    fn g_count_zero(j: &mut Journal, array: u32) {
        j.store(array + 4, 4, 0).unwrap();
    }
}
