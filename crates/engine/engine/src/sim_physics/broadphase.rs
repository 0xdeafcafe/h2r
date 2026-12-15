//! The world broadphase batch update's arm (0x2e0350): the prediction of
//! every register and every byte the call writes, compared with the guest's
//! answer and, once `parity` has proven the arm, applied in its place.
//! The model is `sim_havok::broadphase::capture`; this adapter reads the
//! guest through it, folds its answer into the register file and spans,
//! and counts every refusal by reason ([`fallbacks`]).

use crate::sim_native::spans::Spans;
use runtime::{CpuAbi, Guest, guest::Access};
use sim_havok::mem::Words;
use std::sync::atomic::{AtomicU64, Ordering};

pub use sim_havok::broadphase::Decline;
#[cfg(test)]
use sim_havok::broadphase::{NODE_ARRAY, QUANTIZE_BIAS, QUANTIZE_LOWER, QUANTIZE_UPPER};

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

impl sim_havok::broadphase::Memory for View<'_> {
    fn vector(&self, at: u32) -> Option<[u8; 16]> {
        self.0.read(at).ok()
    }

    fn read_bytes(&self, at: u32, out: &mut [u8]) -> Option<()> {
        self.0.read_bytes(at, out, 1).ok()
    }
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
}

pub fn capture(cpu:&CpuAbi, g:&Guest) -> Result<Prediction,Decline> {
    let batch = sim_havok::broadphase::capture(&View(g), cpu.esp, cpu.ecx, cpu.mxcsr)?;
    let mut answer = Prediction { cpu:*cpu, spans:Vec::new() };
    answer.cpu.esp = batch.esp;
    answer.cpu.eax = batch.end;
    answer.cpu.ecx = batch.end;
    super::arithmetic(&mut answer.cpu,batch.end,batch.end,true);
    if let Some(update) = batch.update {
        answer.cpu.mxcsr = update.mxcsr;
        answer.cpu.edx = update.removed_header;
        for (dst,value) in answer.cpu.xmm.iter_mut().zip(update.xmm) {
            *dst = value.to_le_bytes();
        }
        for (at,bytes) in update.spans {
            answer.span(at,bytes).ok_or(Decline::Memory)?;
        }
    }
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
}
