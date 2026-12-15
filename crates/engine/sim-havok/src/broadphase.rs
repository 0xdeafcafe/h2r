//! Incremental three-axis endpoint sweep used by the island batch update.
//! Nodes store endpoint *positions*. Overlap tests on untouched axes use
//! those positions, including the order of endpoints with equal coordinates.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub value: u16,
    pub node: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    pub lower: [u16; 3],
    pub upper: [u16; 3],
    pub handle: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crossing {
    Pair { added: bool, handles: [u32; 2] },
    Marker { added: bool, offset: u32, node: u16 },
}

pub struct Sweep {
    pub axes: [Vec<Endpoint>; 3],
    pub nodes: Vec<Node>,
}

impl Node {
    fn overlaps_other_axes(self, other: Self, axis: usize) -> bool {
        if axis == 0 {
            // The X sweep subtracts Y and Z as one word. Keep the borrow
            // into Z, including at the signed halfword boundary.
            let pack = |p: [u16; 3]| u32::from(p[1]) | (u32::from(p[2]) << 16);
            let a = pack(self.upper).wrapping_sub(pack(other.lower));
            let b = pack(other.upper).wrapping_sub(pack(self.lower));
            return (a | b) & 0x8000_8000 == 0;
        }
        (0..3).filter(|&other_axis| other_axis != axis).all(|i| {
            let a = self.upper[i].wrapping_sub(other.lower[i]);
            let b = other.upper[i].wrapping_sub(self.lower[i]);
            (a | b) & 0x8000 == 0
        })
    }

    fn index_mut(&mut self, axis: usize, upper: bool) -> &mut u16 {
        if upper { &mut self.upper[axis] } else { &mut self.lower[axis] }
    }
}

impl Sweep {
    /// Move one box in the batch's handle order. On a malformed index the
    /// caller discards this transient sweep and its crossings.
    pub fn update(
        &mut self,
        node: u16,
        lower: [u16; 3],
        upper: [u16; 3],
        mut emit: impl FnMut(Crossing) -> Option<()>,
    ) -> Option<()> {
        for axis in 0..3 {
            // The quantizer's masks make these hold. A box whose lower end
            // lies past its upper end is moved like any other, crossing its
            // own other end on the way.
            if lower[axis] & 1 != 0 || upper[axis] & 1 != 1 {
                return None;
            }
            // Expand first, then contract. This also fixes the order of
            // transient additions/removals when a box jumps over a body.
            for (high, right, value) in [
                (false, false, lower[axis]),
                (true, true, upper[axis]),
                (true, false, upper[axis]),
                (false, true, lower[axis]),
            ] {
                let ends = &mut self.axes[axis];
                let mut slot = usize::from(*self.nodes.get_mut(usize::from(node))?.index_mut(axis, high));
                if ends.get(slot)?.node != node {
                    return None;
                }
                loop {
                    let next = if right { slot.checked_add(1)? } else { slot.checked_sub(1)? };
                    let neighbor = *ends.get(next)?;
                    if (right && neighbor.value >= value) || (!right && neighbor.value <= value) {
                        break;
                    }
                    let other_id = usize::from(neighbor.node);
                    let other_high = neighbor.value & 1 != 0;
                    *self.nodes.get_mut(other_id)?.index_mut(axis, other_high) = u16::try_from(slot).ok()?;
                    ends[slot] = neighbor;
                    slot = next;
                    *self.nodes[usize::from(node)].index_mut(axis, high) = u16::try_from(slot).ok()?;
                    let moving = self.nodes[usize::from(node)];
                    let other = self.nodes[other_id];
                    if high != other_high && moving.overlaps_other_axes(other, axis) {
                        let added = high == right;
                        if axis == 0 && other.handle & 1 != 0 {
                            emit(Crossing::Marker { added, offset: other.handle & !1, node })?;
                        } else {
                            emit(Crossing::Pair { added, handles: [moving.handle, other.handle] })?;
                        }
                    }
                }
                ends[slot] = Endpoint { value, node };
            }
        }
        Some(())
    }
}

// --- The batch update `0x002e0350` ----------------------------------------
//
// The model of the call: from the guest's words it computes the registers
// and every span the call writes. The engine's adapter owns the register
// file, the journal of the hook and the counters; this side is memory in,
// answer out.

use crate::mem::{Journal, Words};
use std::collections::BTreeSet;

/// The world's node array header and the three axis array headers.
pub const NODE_ARRAY: u32 = 0x40;
pub const AXIS_ARRAYS: [u32; 3] = [0x4c, 0x58, 0x64];
/// The world's phantom marker table.
pub const MARKERS: u32 = 0x78;
// Read all float coefficients through the guest. The bias is added *after*
// clamping and the resulting bits select the integer endpoint.
pub const QUANTIZE_BIAS: u32 = 0x0041_25c0;
pub const QUANTIZE_UPPER: u32 = 0x0041_25d0;
pub const QUANTIZE_LOWER: u32 = 0x0041_25e0;

/// More boxes, nodes or endpoints than this decline.
pub const MAX_WORK: u32 = 1 << 16;

/// The guest's memory as the batch reads it: words through [`Words`], and
/// the two wider reads the quantizer and the arrays need.
pub trait Memory: Words {
    /// A vector at `at`, as the guest reads it (alignment is the caller's).
    fn vector(&self, at: u32) -> Option<[u8; 16]>;
    /// `out.len()` bytes at any alignment.
    fn read_bytes(&self, at: u32, out: &mut [u8]) -> Option<()>;
}

/// Why a call was left to the lifted entry. `Memory` and `Float` are
/// environment declines: the guest's faults and float state, which the
/// model does not carry. The rest are the model's own limits.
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
    /// An array's growth took an allocator route outside `crate::mem`.
    Grow,
    /// A store lands on a word the batch reads from the guest.
    Alias,
    /// The prediction's spans alias one another or are not plain writable
    /// RAM; decided by the adapter's apply, not by [`capture`].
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

#[derive(Clone, Copy)]
struct Array {
    data: u32,
    count: u32,
}

impl Array {
    fn read(m: &impl Memory, header: u32) -> Option<Self> {
        let data = m.get(header)?;
        let count = m.get(header.checked_add(4)?)?;
        Some(Self { data, count })
    }

    fn bytes(self, m: &impl Memory, width: u32) -> Option<Vec<u8>> {
        // Node and endpoint indices are 16 bits. This also bounds work
        // before reserving memory for an unrecognised guest array.
        if self.count > MAX_WORK { return None; }
        let len = self.count.checked_mul(width)?;
        self.data.checked_add(len)?;
        let mut out = vec![0;len as usize];
        if len != 0 { m.read_bytes(self.data, &mut out)?; }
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

fn vector(m: &impl Memory, p: u32) -> Option<u128> {
    if p & 15 != 0 { return None; }
    Some(u128::from_le_bytes(m.vector(p)?))
}

struct Quantizer {
    offsets: [u128;2],
    scale: u128,
    bounds: [u128;2],
    bias: u128,
}

impl Quantizer {
    fn read(m: &impl Memory, world: u32) -> Option<Self> {
        Some(Self {
            offsets: [vector(m,world.checked_add(0x10)?)?,vector(m,world.checked_add(0x20)?)?],
            scale:vector(m,world.checked_add(0x30)?)?,
            bounds:[vector(m,QUANTIZE_LOWER)?,vector(m,QUANTIZE_UPPER)?],
            bias:vector(m,QUANTIZE_BIAS)?,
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
        crate::array::expand(j, array, element).ok_or(Decline::Grow)?;
    }
    Ok(())
}

/// A pair list's append (`[ebp+0x14]`, `[ebp+0x18]`): grow when full, raise
/// the count, then store the two handles at the old end.
pub fn append_pair(j: &mut Journal, array: u32, handles: [u32; 2]) -> Result<(), Decline> {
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
pub fn marker_add(j: &mut Journal, array: u32, node: u16) -> Result<(), Decline> {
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
pub fn marker_remove(j: &mut Journal, array: u32, node: u16) -> Result<(), Decline> {
    let count = load(j, array.wrapping_add(COUNT), 4)?;
    let mut index = u32::MAX;
    if (count as i32) > 0 {
        // Retail scans to the count; so does this, up to the work bound.
        if count > MAX_WORK {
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

/// What the call leaves when its batch is not empty.
pub struct Update {
    /// `edx`: the removed pair list's header.
    pub removed_header: u32,
    /// `xmm0..xmm5`: the quantizer's last operands and the last upper
    /// corner's encoding.
    pub xmm: [u128; 6],
    /// The MXCSR after the quantizer's operations.
    pub mxcsr: u32,
    /// Every span the call writes, in order.
    pub spans: Vec<(u32, Vec<u8>)>,
}

/// The call's answer: the `ret 0x14` frame, the end of the handle list in
/// `eax` and `ecx`, and the update of a non-empty batch.
pub struct Batch {
    pub esp: u32,
    pub end: u32,
    pub update: Option<Update>,
}

fn span(spans: &mut Vec<(u32, Vec<u8>)>, at: u32, bytes: Vec<u8>) -> Result<(), Decline> {
    at.checked_add(u32::try_from(bytes.len()).map_err(|_| Decline::Memory)?).ok_or(Decline::Memory)?;
    if !bytes.is_empty() { spans.push((at, bytes)); }
    Ok(())
}

/// The batch update at its entry: `stack` is `esp`, `world` is `ecx`,
/// `mxcsr` the register's value. The call's reads go through `m`; its
/// stores through a journal, written out as spans.
pub fn capture(m: &impl Memory, stack: u32, world: u32, mxcsr: u32) -> Result<Batch, Decline> {
    let mut mxcsr = mxcsr;
    let read = |at:u32| m.get(at).ok_or(Decline::Memory);
    let plus = |a:u32,b:u32| a.checked_add(b).ok_or(Decline::Memory);
    let aligned = |at:u32| vector(m,at).ok_or(Decline::Memory);
    let handles = read(plus(stack,4)?)?;
    let boxes = read(plus(stack,8)?)?;
    let n = read(plus(stack,12)?)?;
    let end = handles.checked_add(n.checked_mul(4).ok_or(Decline::Memory)?).ok_or(Decline::Memory)?;
    let esp = plus(stack,24)?;
    if n == 0 { return Ok(Batch { esp, end, update: None }); }
    if n > MAX_WORK { return Err(Decline::Memory); }

    let node_array = Array::read(m,plus(world,NODE_ARRAY)?).ok_or(Decline::Memory)?;
    let node_rows = nodes(&node_array.bytes(m,16).ok_or(Decline::Memory)?);
    let mut axes = [Vec::new(),Vec::new(),Vec::new()];
    let mut axis_data = [0;3];
    for (i,offset) in AXIS_ARRAYS.into_iter().enumerate() {
        let a = Array::read(m,plus(world,offset)?).ok_or(Decline::Memory)?;
        axis_data[i] = a.data;
        axes[i] = a.bytes(m,4).ok_or(Decline::Memory)?.chunks_exact(4).map(|b| Endpoint { value:word(b,0), node:word(b,2) }).collect();
    }
    let mut sweep = Sweep { axes, nodes:node_rows };
    // The pair lists are the caller's: the guest appends to them in place,
    // growing them through the allocator when they fill.
    let added_header = read(plus(stack,16)?)?;
    let removed_header = read(plus(stack,20)?)?;
    let mut j = Journal::new(m);
    let quantizer = Quantizer::read(m,world).ok_or(Decline::Memory)?;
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
        let (_,lower) = quantizer.corner(aligned(aabb)?,false,&mut mxcsr)?;
        let (encoded,upper) = quantizer.corner(aligned(plus(aabb,16)?)?,true,&mut mxcsr)?;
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

    let xmm = [quantizer.scale,quantizer.bias,quantizer.bounds[0],quantizer.bounds[1],quantizer.offsets[1],upper_bits];
    let mut spans = Vec::new();
    span(&mut spans, plus(stack,8)?, aabb.to_le_bytes().to_vec())?;
    span(&mut spans, node_array.data, node_bytes(&sweep.nodes))?;
    for (base,ends) in axis_data.into_iter().zip(sweep.axes) {
        let mut bytes = Vec::with_capacity(4*ends.len());
        for end in ends { bytes.extend(end.value.to_le_bytes()); bytes.extend(end.node.to_le_bytes()); }
        span(&mut spans, base, bytes)?;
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
                if let Some((start,bytes)) = run.take() { span(&mut spans, start, bytes)?; }
                run = Some((at,value.to_le_bytes().to_vec()));
            }
        }
    }
    if let Some((start,bytes)) = run { span(&mut spans, start, bytes)?; }
    Ok(Batch { esp, end, update: Some(Update { removed_header, xmm, mxcsr, spans }) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Sweep {
        let ends: Vec<_> = [(0,0), (2,1), (5,1), (6,2), (9,2), (10,3), (13,3), (99,0)]
            .into_iter().map(|(value,node)| Endpoint { value, node }).collect();
        let flat: Vec<_> = [(0,0), (2,1), (2,2), (2,3), (5,1), (5,2), (5,3), (99,0)]
            .into_iter().map(|(value,node)| Endpoint { value, node }).collect();
        let mut nodes = vec![Node { lower: [0;3], upper: [0;3], handle: 0 }; 4];
        let axes = [ends, flat.clone(), flat];
        for (axis, endpoints) in axes.iter().enumerate() {
            for (i, end) in endpoints.iter().enumerate() {
                let node = &mut nodes[end.node as usize];
                *node.index_mut(axis,end.value & 1 != 0) = i as u16;
                node.handle = u32::from(end.node)*8;
            }
        }
        Sweep { axes, nodes }
    }

    #[test]
    fn crossing_two_bodies_preserves_intermediate_adds_and_removes() {
        let mut world = fixture();
        let mut events = vec![];
        world.update(1, [14,2,2], [17,5,5], |e| { events.push(e); Some(()) }).unwrap();
        let pair = |added, other| Crossing::Pair { added, handles: [8,other] };
        assert_eq!(events, [pair(true,16), pair(true,24), pair(false,16), pair(false,24)]);
        for (axis, ends) in world.axes.iter().enumerate() {
            assert!(ends.windows(2).all(|w| w[0].value <= w[1].value));
            for (slot, end) in ends.iter().enumerate() {
                let n = world.nodes[usize::from(end.node)];
                assert_eq!(slot,usize::from(if end.value & 1 != 0 { n.upper[axis] } else { n.lower[axis] }));
            }
        }

        events.clear();
        world.update(1,[2,2,2],[5,5,5],|e| { events.push(e); Some(()) }).unwrap();
        assert_eq!(events, [pair(true,24),pair(true,16),pair(false,24),pair(false,16)]);
    }

    /// Retail's loops do not know the box is inverted: the moving end
    /// swaps past its own other end, and every row keeps its slots.
    #[test]
    fn an_inverted_box_crosses_its_own_other_end_and_keeps_every_slot() {
        let mut world = fixture();
        let mut events = vec![];
        world.update(1, [8, 2, 2], [3, 5, 5], |e| { events.push(e); Some(()) }).unwrap();
        assert!(events.iter().any(|e| matches!(e, Crossing::Pair { added: false, handles: [8, 8] })), "{events:?}");
        for (axis, ends) in world.axes.iter().enumerate() {
            for (slot, end) in ends.iter().enumerate() {
                let n = world.nodes[usize::from(end.node)];
                assert_eq!(slot, usize::from(if end.value & 1 != 0 { n.upper[axis] } else { n.lower[axis] }), "axis {axis}");
            }
        }
    }

    #[test]
    fn marker_crossings_are_ordered_separately_from_body_pairs() {
        let mut world = fixture();
        world.nodes[2].handle = 17;
        let mut events = vec![];
        world.update(1,[6,2,2],[13,5,5], |e| { events.push(e); Some(()) }).unwrap();
        assert_eq!(events, [
            Crossing::Marker { added:true, offset:16, node:1 },
            Crossing::Pair { added:true, handles:[8,24] }
        ]);
        // Equal keys retain positions.
        let initial = world.axes.clone();
        world.update(1,[6,2,2],[13,5,5], |_| panic!("unexpected crossing")).unwrap();
        assert_eq!(initial,world.axes);
    }
}
