//! The volume search (`0x1dde10`) and its sphere walk (`0x1ddea0`) on a
//! leaf whose first 2D reference is past 65,535 (docs/formats/tags/collision.md,
//! "BSP element"). The engine's differential test compares both against the
//! lifted bodies on retail-shaped leaves.
use super::{volume_search, volume_tree};
use sim_collision::layout;
use sim_collision::synth::CONSTS;
use runtime::guest::Permissions;
use runtime::{CpuAbi, Guest, TransferAbi};

const BASE: u32 = 0x0040_0000;
const LEN: u32 = 0x0050_0000;
const BSP: u32 = 0x0060_0000;
const NODES: u32 = 0x0060_1000;
const PLANES: u32 = 0x0060_2000;
const LEAVES: u32 = 0x0060_3000;
const CENTRE: u32 = 0x0060_4000;
const RESULT: u32 = 0x0060_8000;
const REFS: u32 = 0x0061_0000;
const STACK: u32 = 0x0080_0000;
const EXIT: u32 = 0x00de_ad00;

/// Past the `u16`: bit 16 set, so the flags byte carries a high bit.
const FIRST: u32 = 70_000;
/// The 2D roots of the wide reference and of the one a `u16` read lands on.
const WIDE_ROOT: u16 = 0x1234;
const LOW_ROOT: u16 = 0x0bad;

/// One node on the plane `x = 0`, both children leaf 0, whose one 2D
/// reference is [`FIRST`]. Reference `FIRST & 0xffff` lies on the same
/// plane with another root.
fn guest(first: u32) -> Guest {
    let mut g = Guest::new();
    g.map(BASE, LEN, BASE, Permissions::RW).unwrap();
    for (row, edges) in CONSTS.projection.iter().enumerate() {
        for (k, &e) in edges.iter().enumerate() {
            g.set_u16(layout::PROJECTION + 6 * row as u32 + 2 * k as u32, e as u16).unwrap();
        }
    }
    g.set_u32(BSP + 4, NODES).unwrap();
    g.set_u32(BSP + 0xc, PLANES).unwrap();
    g.set_u32(BSP + 0x14, LEAVES).unwrap();
    g.set_u32(BSP + 0x1c, REFS).unwrap();
    // Node 0: plane 0, children leaf 0 (24-bit words at +2 and +5).
    g.set_u16(NODES, 0).unwrap();
    for at in [2, 5] {
        child(&mut g, NODES + at, 0x80_0000);
    }
    for (k, v) in [1.0f32, 0.0, 0.0, 0.0].into_iter().enumerate() {
        g.set_u32(PLANES + 4 * k as u32, v.to_bits()).unwrap();
    }
    // Leaf 0: flag set, one reference, `first` split over +2 and the
    // flags byte's bits 1 to 7.
    g.set_u8(LEAVES, 1 | ((first >> 16) << 1) as u8).unwrap();
    g.set_u8(LEAVES + 1, 1).unwrap();
    g.set_u16(LEAVES + 2, first as u16).unwrap();
    g.set_u16(REFS + 4 * FIRST, 0).unwrap();
    g.set_u16(REFS + 4 * FIRST + 2, WIDE_ROOT).unwrap();
    g.set_u16(REFS + 4 * (FIRST & 0xffff), 0).unwrap();
    g.set_u16(REFS + 4 * (FIRST & 0xffff) + 2, LOW_ROOT).unwrap();
    for (k, v) in [0.0f32, 0.5, 0.25].into_iter().enumerate() {
        g.set_u32(CENTRE + 4 * k as u32, v.to_bits()).unwrap();
    }
    g
}

/// Run the search from its entry; every call of the plane-tree walk
/// `0x1de220` is answered here, and its 2D root recorded.
fn search(g: &mut Guest, caller: u32) -> (u32, Vec<u16>) {
    let (cpu, roots, _) = drive(g, caller, true);
    (cpu.eax, roots)
}

fn drive(g: &mut Guest, caller: u32, batch: bool) -> (CpuAbi, Vec<u16>, usize) {
    let mut c = CpuAbi { eax: BSP, ecx: 0, edx: 0, esi: RESULT, esp: STACK - 0x100, mxcsr: 0x1f80, ..CpuAbi::default() };
    c.x87.control = 0x027f;
    c.x87.tag = 0xffff;
    g.set_u32(c.esp, caller).unwrap();
    g.set_u32(c.esp + 4, CENTRE).unwrap();
    g.set_u32(c.esp + 8, 1.0f32.to_bits()).unwrap();
    drive_search(g, c, caller, batch)
}

fn drive_search(g: &mut Guest, mut c: CpuAbi, caller: u32, batch: bool) -> (CpuAbi, Vec<u16>, usize) {
    let sp = c.esp;
    let mut roots = Vec::new();
    let mut batches = Vec::new();
    let mut entries = 0;
    let mut t = volume_search::run(&mut c, g, volume_search::ENTRY).unwrap();
    for _ in 0..3000 {
        let pc = t.target_pc;
        c.eip = pc;
        t = if pc == caller {
            assert_eq!(c.esp, sp + 12);
            assert!(batches.is_empty());
            return (c, roots, entries);
        } else if pc == volume_search::ENTRY || volume_search::SITES.contains(&pc) {
            volume_search::run(&mut c, g, pc).unwrap()
        } else if pc == volume_tree::ENTRY || volume_tree::SITES.contains(&pc) {
            if pc == volume_tree::ENTRY {
                entries += 1;
            }
            if batch {
                if pc == volume_tree::ENTRY {
                    batches.push(volume_tree::Batch::default());
                }
                let next = batches.last_mut().unwrap().advance(&mut c, g, pc).unwrap();
                if next.kind == runtime::abi::RETURN {
                    batches.pop();
                }
                next
            } else {
                volume_tree::run(&mut c, g, pc).unwrap()
            }
        } else if pc == volume_tree::WALK {
            roots.push(g.u32(c.esp + 8).unwrap() as u16);
            let back = g.u32(c.esp).unwrap();
            c.esp += 12;
            TransferAbi::jump(back)
        } else {
            panic!("volume search: transfer to {pc:#x}");
        };
    }
    panic!("volume search: no exit");
}

#[test]
fn the_sphere_walk_reads_a_leaf_s_first_reference_past_16_bits() {
    let mut g = guest(FIRST);
    let (found, roots) = search(&mut g, EXIT);
    // The sphere straddles `x = 0`: leaf 0 is listed from both sides, and
    // its reference is walked from the side the plane was recorded unflipped.
    assert_eq!(g.u32(RESULT + 0xc0c).unwrap(), 2);
    assert_eq!(roots, [WIDE_ROOT]);
    assert_eq!(found, 0, "the stand-in walk lists nothing");
}

#[test]
fn the_low_16_bits_alone_walk_another_reference() {
    // The same leaf with the high bits clear: what a `u16` read sees.
    let mut g = guest(FIRST & 0xffff);
    let (_, roots) = search(&mut g, EXIT);
    assert_eq!(roots, [LOW_ROOT]);
}

fn child(g: &mut Guest, at: u32, word: u32) {
    for k in 0..3 {
        g.set_u8(at + k, (word >> (k * 8)) as u8).unwrap();
    }
}

#[test]
fn object_location_finds_the_same_first_open_leaf_without_walking_surfaces() {
    const SOLID: u32 = 0xff_ffff;
    const LEAF: u32 = 0x80_0000;
    // The second child (leaf 0) has a matching wide 2D reference. It
    // should never run, even when the first child is solid.
    for (left, right, expected) in [
        (LEAF | 3, LEAF, Some(3)),
        (SOLID, LEAF, Some(0)),
        (SOLID, SOLID, None),
    ] {
        let mut g = guest(FIRST);
        child(&mut g, NODES + 2, left);
        child(&mut g, NODES + 5, right);
        let (_, roots) = search(&mut g, EXIT);
        let count = g.u32(RESULT + 0xc0c).unwrap();
        assert_eq!(
            (count != 0).then(|| g.u32(RESULT + 0xc10).unwrap()),
            expected
        );
        assert_eq!(roots.len(), usize::from(right != SOLID));

        for offset in [0, 0x404, 0x808, 0xc0c, 0xc10, 0xc14] {
            g.set_u32(RESULT + offset, u32::MAX).unwrap();
        }
        let (_, roots) = search(&mut g, 0x000b_f563);
        assert!(roots.is_empty());
        for offset in [0, 0x404, 0x808] {
            assert_eq!(g.u32(RESULT + offset).unwrap(), 0);
        }
        assert_eq!(
            g.u32(RESULT + 0xc0c).unwrap(),
            u32::from(expected.is_some())
        );
        assert_eq!(g.u32(RESULT + 0xc10).unwrap(), expected.unwrap_or(u32::MAX));
        assert_eq!(g.u32(RESULT + 0xc14).unwrap(), u32::MAX);
    }
}

fn wide_tree(g: &mut Guest) {
    // Nine straddled planes, with a separate node on every path. The
    // terminal children are 512 distinct leaves in traversal order.
    for i in 0..511 {
        for side in 0..2 {
            let index = 2 * i + 1 + side;
            let word = if index < 511 {
                index
            } else {
                0x80_0000 | (index - 511)
            };
            child(g, NODES + 8 * i + 2 + 3 * side, word);
        }
    }
}

#[test]
fn batched_tree_preserves_registers_stack_and_plane_walks_across_yields() {
    for many in [false, true] {
        let run = |batch| {
            let mut g = guest(FIRST);
            if many {
                wide_tree(&mut g);
            }
            let (cpu, roots, entries) = drive(&mut g, EXIT, batch);
            let stack = g.read::<4096>(STACK - 4096).unwrap();
            let result = g.read::<0x1014>(RESULT).unwrap();
            ((cpu, roots, stack, result), entries)
        };
        let (expected, calls) = run(false);
        let (actual, batches) = run(true);
        assert_eq!(actual, expected);
        assert!(batches < calls);
        assert_eq!(batches > 1, many, "only long walks yield to the runner");
    }
}

#[test]
fn full_volume_query_keeps_the_first_256_leaves_in_walk_order() {
    let mut g = guest(FIRST);
    wide_tree(&mut g);
    g.set_u32(RESULT + 0x1010, u32::MAX).unwrap();
    search(&mut g, EXIT);
    assert_eq!(g.u32(RESULT + 0xc0c).unwrap(), 256);
    for i in 0..256 {
        assert_eq!(g.u32(RESULT + 0xc10 + 4 * i).unwrap(), i);
    }
    assert_eq!(g.u32(RESULT + 0x1010).unwrap(), u32::MAX);
}

#[test]
fn cluster_queries_keep_the_full_leaf_order_without_any_plane_walks() {
    use crate::queries::volume_query;

    // The same return address with an external result still requires the
    // full search. Only the caller's private scratch can be elided.
    let mut direct = guest(FIRST);
    assert_eq!(search(&mut direct, volume_query::AFTER_SEARCH).1, [WIDE_ROOT]);

    // Enter the actual caller, including its stack result and flags in EBX.
    // Count calls to the plane walk independently of the recorded leaves.
    let run = |flags, left, many| {
        let mut g = guest(FIRST);
        if many {
            wide_tree(&mut g);
        } else {
            child(&mut g, NODES + 2, left);
        }
        g.set_u32(0x004e_0340, BSP).unwrap();
        g.set_u32(STACK, EXIT).unwrap();
        g.set_u32(STACK + 4, flags).unwrap();
        g.set_u32(STACK + 8, CENTRE).unwrap();
        g.set_u32(STACK + 12, 1.0f32.to_bits()).unwrap();
        g.set_u32(STACK + 0x20, RESULT).unwrap();
        let mut c = CpuAbi { esp: STACK, mxcsr: 0x1f80, ..CpuAbi::default() };
        c.x87.control = 0x027f;
        c.x87.tag = 0xffff;
        let t = volume_query::run(&mut c, &mut g, 0x0016_a440).unwrap();
        assert_eq!(t.target_pc, volume_search::ENTRY);
        let scratch = c.esi;
        let (c, roots, entries) = drive_search(&mut g, c, t.resume_pc, true);
        assert_eq!((c.esi, c.ebx), (scratch, flags & 1));
        assert_eq!(entries > 1, many);
        let n = g.u32(scratch + 0xc0c).unwrap();
        let leaves = (0..n)
            .map(|i| g.u32(scratch + 0xc10 + 4 * i).unwrap())
            .collect::<Vec<_>>();
        (leaves, roots)
    };
    // Duplicate, distinct and solid first children. The second child is
    // always the open leaf with the matching wide reference.
    for left in [0x80_0000, 0x80_0003, 0xff_ffff] {
        let (expected, roots) = run(9, left, false);
        assert_eq!(roots, [WIDE_ROOT]);
        for flags in [4, 8, 12] {
            let (leaves, roots) = run(flags, left, false);
            assert_eq!(leaves, expected);
            assert!(roots.is_empty());
        }
    }
    let (leaves, roots) = run(8, 0, true);
    assert_eq!(leaves, (0..256).collect::<Vec<_>>());
    assert!(roots.is_empty());
}

#[test]
fn wide_references_and_their_surface_tests_stay_in_one_batch() {
    const SURFACES: u32 = BSP + 0x5000;
    const EDGES: u32 = BSP + 0x6000;
    const VERTICES: u32 = BSP + 0x7000;
    let mut g = guest(FIRST);
    g.set_u32(BSP + 0x2c, SURFACES).unwrap();
    g.set_u32(BSP + 0x34, EDGES).unwrap();
    g.set_u32(BSP + 0x3c, VERTICES).unwrap();
    // Two references share one triangle, with a mismatch between them.
    g.set_u8(LEAVES + 1, 3).unwrap();
    for i in 0..3 {
        g.set_u32(REFS + 4 * (FIRST + i), 0x8000_0000 | (i & 1)).unwrap();
        let next = (i + 1) % 3;
        g.set_u32(EDGES + 12 * i, i | (next << 16)).unwrap();
        g.set_u32(EDGES + 12 * i + 4, next).unwrap();
        g.set_u32(EDGES + 12 * i + 8, 0xffff_0000).unwrap();
        let [y, z] = [[0.0f32, 0.0], [1.0, 0.0], [0.5, 1.0]][i as usize];
        g.set_u32(VERTICES + 16 * i + 4, y.to_bits()).unwrap();
        g.set_u32(VERTICES + 16 * i + 8, z.to_bits()).unwrap();
    }
    let mut c = CpuAbi { eax: BSP, esi: RESULT, esp: STACK, mxcsr: 0x1f80, ..CpuAbi::default() };
    c.x87.control = 0x027f;
    c.x87.tag = 0xffff;
    g.set_u32(STACK, EXIT).unwrap();
    g.set_u32(STACK + 4, CENTRE).unwrap();
    g.set_u32(STACK + 8, 1.0f32.to_bits()).unwrap();
    let tree = volume_search::run(&mut c, &mut g, volume_search::ENTRY).unwrap();
    let mut batch = volume_tree::Batch::default();
    let done = batch.advance_native(&mut c, &mut g, tree.target_pc).unwrap();
    assert_eq!(done.target_pc, tree.resume_pc);
    let done = volume_search::run(&mut c, &mut g, done.target_pc).unwrap();
    assert_eq!((done.target_pc, c.esp, c.eax), (EXIT, STACK + 12, 1));
    assert_eq!(g.u32(RESULT).unwrap(), 1);
    assert_eq!(g.u32(RESULT + 4).unwrap(), 0);
    for list in [RESULT + 0x404, RESULT + 0x808] {
        assert_eq!(g.u32(list).unwrap(), 3);
        for i in 0..3 {
            assert_eq!(g.u32(list + 4 + 4 * i).unwrap(), i);
        }
    }
}

#[test]
fn trapped_volume_surface_keeps_the_ring_reads_and_only_yields_the_segment_test() {
    use crate::clusters::volume_walk;
    use crate::queries::object_sphere_pretest;

    const CONTEXT: u32 = BSP + 0x9000;
    const SURFACE: u32 = BSP + 0x5000;
    const EDGE: u32 = BSP + 0x6000;
    const VERTEX: u32 = BSP + 0x7000;

    let run = |trapped| {
        let mut g = guest(FIRST);
        g.set_u32(CONTEXT, BSP).unwrap();
        g.set_u32(CONTEXT + 0xc, CENTRE).unwrap();
        g.set_u32(CONTEXT + 0x10, 1.0f32.to_bits()).unwrap();
        g.set_u32(CONTEXT + 0x14, RESULT).unwrap();
        g.set_u32(BSP + 0x2c, SURFACE).unwrap();
        g.set_u32(BSP + 0x34, EDGE).unwrap();
        g.set_u32(BSP + 0x3c, VERTEX).unwrap();
        // One self-linked edge. The start lies inside the sphere.
        g.set_u32(EDGE + 8, 0xffff_0000).unwrap();
        g.set_u32(STACK, EXIT).unwrap();
        g.set_u32(STACK + 4, CONTEXT).unwrap();
        g.set_u32(STACK + 8, 0x8000).unwrap();
        let mut c = CpuAbi { esp: STACK, mxcsr: 0x5f80, ..CpuAbi::default() };
        if trapped {
            g.install_trap(16);
            g.set_sticky_pages(&[SURFACE >> 12, EDGE >> 12, RESULT >> 12]);
        }
        let mut t = volume_walk::advance(&mut c, &mut g, volume_walk::ENTRY).unwrap();
        if trapped {
            assert_eq!((t.kind, t.target_pc), (runtime::abi::CALL, 0x0011_e5e0));
            let ret = object_sphere_pretest(&mut c, &mut g, &sim_collision::WORLD).unwrap().unwrap();
            assert_eq!(ret.target_pc, t.resume_pc);
            t = volume_walk::advance(&mut c, &mut g, ret.target_pc).unwrap();
            let log = g.take_trap_hits();
            let accesses = |addr: u32| log.lines.iter().find(|line| line.page == addr >> 12).unwrap().accesses;
            // Flags, first vertex, loop sentinel, first edge, edge sentinel.
            assert_eq!(accesses(SURFACE), 5);
            // Both passes load the side, vertex and link. The second also
            // reads the other endpoint.
            assert_eq!(accesses(EDGE), 7);
            // Each list reads the count, stores the ID and increments the count.
            assert_eq!(accesses(RESULT), 12);
        }
        assert_eq!((t.target_pc, c.esp), (EXIT, STACK + 12));
        for offset in [0, 0x404, 0x808] {
            assert_eq!(g.u32(RESULT + offset).unwrap(), 1);
            assert_eq!(g.u32(RESULT + offset + 4).unwrap(), 0);
        }
        let mut frame = [0; 128];
        g.read_bytes(STACK - 112, &mut frame, 1).unwrap();
        (c, frame)
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn a_long_edge_ring_yields_and_resumes_at_the_segment_test() {
    use crate::clusters::volume_walk;
    use crate::queries::object_sphere_pretest;

    const CONTEXT: u32 = BSP + 0x9000;
    const SURFACES: u32 = BSP + 0x5000;
    const EDGES: u32 = BSP + 0x6000;
    const VERTICES: u32 = BSP + 0x7000;
    let mut g = guest(FIRST);
    g.set_u32(CONTEXT, BSP).unwrap();
    g.set_u32(CONTEXT + 0xc, CENTRE).unwrap();
    g.set_u32(CONTEXT + 0x10, 1.0f32.to_bits()).unwrap();
    g.set_u32(CONTEXT + 0x14, RESULT).unwrap();
    g.set_u32(BSP + 0x2c, SURFACES).unwrap();
    g.set_u32(BSP + 0x34, EDGES).unwrap();
    g.set_u32(BSP + 0x3c, VERTICES).unwrap();
    for i in 0..129 {
        g.set_u32(EDGES + 12 * i + 4, (i + 1) % 129).unwrap();
        g.set_u32(EDGES + 12 * i + 8, 0xffff_0000).unwrap();
    }
    let mut c = CpuAbi { esp: STACK, mxcsr: 0x1f80, ..CpuAbi::default() };
    c.x87.control = 0x027f;
    g.set_u32(STACK, EXIT).unwrap();
    g.set_u32(STACK + 4, CONTEXT).unwrap();
    g.set_u32(STACK + 8, 0x8000).unwrap();
    let call = volume_walk::advance(&mut c, &mut g, volume_walk::ENTRY).unwrap();
    assert_eq!((call.kind, call.target_pc), (runtime::abi::CALL, 0x0011_e5e0));
    assert!(volume_walk::SITES.contains(&call.resume_pc));
    assert_eq!(g.u32(RESULT + 0x404).unwrap(), 128);
    let ret = object_sphere_pretest(&mut c, &mut g, &sim_collision::WORLD).unwrap().unwrap();
    assert_eq!(ret.target_pc, call.resume_pc);
    let done = volume_walk::advance(&mut c, &mut g, ret.target_pc).unwrap();
    assert_eq!((done.target_pc, c.esp), (EXIT, STACK + 12));
    assert_eq!(g.u32(RESULT).unwrap(), 1);
    assert_eq!(g.u32(RESULT + 0x404).unwrap(), 129);
    assert_eq!(g.u32(RESULT + 0x808).unwrap(), 1);
}

#[test]
fn projection_reuses_disjoint_inputs_but_rereads_a_stack_alias() {
    use crate::glue::Memory;
    use runtime::GuestFault;
    use std::cell::Cell;

    struct Counted {
        guest: Guest,
        plain: bool,
        center: u32,
        inputs: Cell<usize>,
    }

    impl Memory for Counted {
        fn physical_read(&self, address: u32, len: usize) -> Option<u32> {
            if !self.plain {
                return None;
            }
            self.guest.physical_read(address, len)
        }

        fn read_bytes(&self, address: u32, out: &mut [u8], alignment: u32) -> Result<(), GuestFault> {
            if address.wrapping_sub(PLANES) < 12 || address.wrapping_sub(self.center) < 12 {
                self.inputs.set(self.inputs.get() + 1);
            }
            self.guest.read_bytes(address, out, alignment)
        }

        fn write_bytes(&mut self, address: u32, bytes: &[u8], alignment: u32) -> Result<(), GuestFault> {
            self.guest.write_bytes(address, bytes, alignment)
        }
    }

    for alias in [false, true] {
        let run = |plain| {
            const CONTEXT: u32 = BSP + 0x9000;
            let mut g = guest(FIRST);
            let center = if alias {
                // The first x87 spill at frame+0x10 overwrites the centre's
                // x through another virtual mapping before its second use.
                g.map(0x100_0000, 0x1000, STACK - 0x1000, Permissions::RW).unwrap();
                0x100_1000 - 0x14
            } else {
                CENTRE
            };
            g.set_u32(center, 0.25f32.to_bits()).unwrap();
            g.set_u32(center + 4, 0.5f32.to_bits()).unwrap();
            g.set_u32(center + 8, 0.75f32.to_bits()).unwrap();
            g.set_u32(CONTEXT, BSP).unwrap();
            g.set_u32(CONTEXT + 0xc, center).unwrap();
            g.set_u32(CONTEXT + 0x14, RESULT).unwrap();
            g.set_u32(CONTEXT + 0x18, 1).unwrap();
            g.set_u32(CONTEXT + 0x1c, 0).unwrap();
            g.set_u32(STACK, EXIT).unwrap();
            g.set_u32(STACK + 4, CONTEXT).unwrap();
            g.set_u32(STACK + 8, 0xff80_0000).unwrap();
            let mut c = CpuAbi { esp: STACK, mxcsr: 0x1f80, ..CpuAbi::default() };
            c.x87.control = 0x027f;
            c.x87.tag = 0xffff;
            let mut mem = Counted { guest: g, plain, center, inputs: Cell::new(0) };
            let call = volume_tree::run(&mut c, &mut mem, volume_tree::ENTRY).unwrap();
            assert_eq!(call.target_pc, volume_tree::WALK);
            let frame = mem.guest.read::<80>(STACK - 64).unwrap();
            let projection = mem.guest.read::<12>(CONTEXT + 0x21c).unwrap();
            ((c, frame, projection), mem.inputs.get())
        };
        let (expected, scalar) = run(false);
        let (actual, optimized) = run(true);
        assert_eq!(actual, expected);
        assert_eq!(scalar, 16);
        assert_eq!(optimized, if alias { scalar } else { 7 });
    }
}

/// Unmapped, and named by no other test of this crate: the wide BSPs'
/// names.
const WIDE: u32 = 0x0079_0000;
const GUEST_BSP: u32 = 0x0070_0000;

/// A guest holding `b` at [`GUEST_BSP`], the projection table and the
/// constants the records read.
fn guest_with(b: &sim_collision::synth::Builder) -> Guest {
    let mut g = Guest::new();
    g.map(BASE, LEN, BASE, Permissions::RW).unwrap();
    for (row, edges) in CONSTS.projection.iter().enumerate() {
        for (k, &e) in edges.iter().enumerate() {
            g.set_u16(layout::PROJECTION + 6 * row as u32 + 2 * k as u32, e as u16).unwrap();
        }
    }
    g.set_u32(layout::ZERO, CONSTS.zero).unwrap();
    g.set_u32(layout::ONE, 1.0f32.to_bits()).unwrap();
    b.write(GUEST_BSP, |a, d| g.write_bytes(a, d, 1).unwrap());
    g
}

/// `b` decoded from the guest, built wide under [`WIDE`], with its edges.
fn wide_level_of(g: &Guest) -> sim_collision::wide_level::WideLevel {
    use sim_collision::Bsp;
    use sim_collision::wide_level::{WideEdges, WideLevel};
    let mem = super::Read(g, (0, 0));
    let header = Bsp::read_header(&mem, GUEST_BSP).unwrap();
    let wide = Bsp::decode(&mem, GUEST_BSP, header, &CONSTS).unwrap().wide(&mem).unwrap();
    let mut level = WideLevel::new();
    let edges = WideEdges { edges: wide.edges.clone(), vertices: wide.vertices.clone() };
    level.add_with(Bsp::from_wide(&wide, &CONSTS, Some(WIDE)).unwrap(), edges).unwrap();
    level
}

/// The search from its entry with every walk the guest's: the plane-tree
/// walk (`volume_walk`) and its segment pretest answered by their ports.
fn drive_full(g: &mut Guest, mut c: CpuAbi, caller: u32) -> CpuAbi {
    use crate::clusters::volume_walk;
    use crate::queries::object_sphere_pretest;
    let sp = c.esp;
    let mut t = volume_search::run(&mut c, g, volume_search::ENTRY).unwrap();
    for _ in 0..100_000 {
        let pc = t.target_pc;
        c.eip = pc;
        t = if pc == caller {
            assert_eq!(c.esp, sp + 12);
            return c;
        } else if volume_search::SITES.contains(&pc) {
            volume_search::run(&mut c, g, pc).unwrap()
        } else if pc == volume_tree::ENTRY || volume_tree::SITES.contains(&pc) {
            volume_tree::run(&mut c, g, pc).unwrap()
        } else if pc == volume_walk::ENTRY || volume_walk::SITES.contains(&pc) {
            volume_walk::advance(&mut c, g, pc).unwrap()
        } else if pc == 0x0011_e5e0 {
            object_sphere_pretest(&mut c, g, &sim_collision::WORLD).unwrap().unwrap()
        } else {
            panic!("volume search: transfer to {pc:#x}");
        };
    }
    panic!("volume search: no exit");
}

/// The search's four lists and EAX.
fn lists(g: &Guest, eax: u32) -> ([Vec<u32>; 4], u32) {
    let list = |at: u32| {
        let n = g.u32(RESULT + at).unwrap();
        (0..n).map(|i| g.u32(RESULT + at + 4 + 4 * i).unwrap()).collect::<Vec<_>>()
    };
    ([list(0), list(0x404), list(0x808), list(0xc0c)], eax)
}

fn search_cpu(g: &mut Guest, bsp: u32, caller: u32, center: [f32; 3], radius: f32) -> CpuAbi {
    let mut c = CpuAbi { eax: bsp, ecx: 0, edx: 0, esi: RESULT, esp: STACK - 0x100, mxcsr: 0x1f80, ..CpuAbi::default() };
    c.x87.control = 0x027f;
    c.x87.tag = 0xffff;
    for (k, v) in center.into_iter().enumerate() {
        g.set_u32(CENTRE + 4 * k as u32, v.to_bits()).unwrap();
    }
    g.set_u32(c.esp, caller).unwrap();
    g.set_u32(c.esp + 4, CENTRE).unwrap();
    g.set_u32(c.esp + 8, radius.to_bits()).unwrap();
    for at in [0, 0x404, 0x808, 0xc0c] {
        g.set_u32(RESULT + at, 0xa5a5_a5a5).unwrap();
    }
    c
}

/// The volume search on a wide BSP built from a retail synthetic BSP
/// lists what the guest walk lists over the guest bytes: the same ids in
/// the same order, the same counts and EAX, in the full mode and the
/// object locator's; with no breakable count, and under a mask whose clear
/// bits are broken panes (docs/engine/wide-geometry.md, "Glass").
#[test]
fn a_wide_bsp_lists_what_the_guest_walk_lists() {
    const MASK: u32 = 0x0060_6000;
    use sim_collision::synth::{self, Rng};
    use sim_collision::wide_level;
    let mut rng = Rng(0x7a3c_51e9_0b44_d2f1);
    let (mut compared, mut surfaces, mut edges, mut vertices) = (0, 0, 0, 0);
    for case in 0..48 {
        let mut b = synth::random(&mut rng, 1 + case % 6);
        // The guest walk reads a `0xffff` 2D child as surface `0x7fff`.
        for (_, child) in &mut b.nodes_2d {
            for c in child.iter_mut().filter(|c| **c == 0xffff) {
                *c = synth::surface(0);
            }
        }
        let mut g = guest_with(&b);
        for k in 0..8 {
            g.set_u32(MASK + 4 * k, rng.below(u32::MAX)).unwrap();
        }
        wide_level::install(wide_level_of(&g));
        for n in 0..24 {
            let (count, mask) = if n % 2 == 0 { (0, 0) } else { (0x100, MASK) };
            let center = [rng.eighths(8), rng.eighths(8), rng.eighths(8)];
            let radius = [0.25f32, 1.0, 4.0, 16.0][rng.below(4) as usize];
            for caller in [EXIT, 0x000b_f563] {
                let mut c = search_cpu(&mut g, GUEST_BSP, caller, center, radius);
                (c.ecx, c.edx) = (count, mask);
                let c = drive_full(&mut g, c, caller);
                let want = lists(&g, c.eax);

                let mut c = search_cpu(&mut g, WIDE, caller, center, radius);
                (c.ecx, c.edx) = (count, mask);
                let t = volume_search::run(&mut c, &mut g, volume_search::ENTRY).unwrap();
                assert_eq!((t.target_pc, c.esp), (caller, STACK - 0x100 + 12));
                let got = lists(&g, c.eax);
                assert_eq!(got, want, "case {case}: {center:?} r {radius} from {caller:#x}");
                compared += 1;
                surfaces += want.0[0].len();
                edges += want.0[1].len();
                vertices += want.0[2].len();
            }
        }
    }
    wide_level::install(sim_collision::wide_level::WideLevel::new());
    assert!(compared > 2000 && surfaces > 0 && edges > 0 && vertices > 0, "{compared} {surfaces} {edges} {vertices}");
}

/// Called from the instance test `0x16a0a0`, a wide BSP's search writes
/// the records `0x245aa0` would, placed by the test's matrix, and returns
/// EAX 0 so the test skips that lifted call. The face record's id at `+8`
/// is the 32-bit surface id; its points are projected by the placed
/// plane.
#[test]
fn a_wide_instance_bsp_writes_its_records_and_skips_the_lifted_call() {
    use sim_collision::synth;
    use sim_collision::wide_level::{self, WideLevel};
    const INSTANCE_TEST_RETURN: u32 = 0x0016_a24a;
    const MATRIX: u32 = BSP + 0x9000;
    const BLOCK: u32 = 0x0070_8000;
    let mut b = synth::wall(0);
    // The reference flipped, as the walk records the plane for its back.
    b.refs[0].0 = 0x8000;
    let mut g = guest_with(&b);
    wide_level::install(wide_level_of(&g));
    let matrix = [1.0f32, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 10.0, 20.0, 30.0];
    for (k, v) in matrix.into_iter().enumerate() {
        g.set_u32(MATRIX + 4 * k as u32, v.to_bits()).unwrap();
    }

    let mut c = search_cpu(&mut g, WIDE, INSTANCE_TEST_RETURN, [-0.25, 0.0, 0.0], 0.5);
    c.edi = MATRIX;
    let frame = c.esp + 12;
    g.set_u32(frame + 0x1070, 0).unwrap();
    g.set_u32(frame + 0x1074, 2.5f32.to_bits()).unwrap();
    g.set_u32(frame + 0x1078, BLOCK).unwrap();
    for at in [0, 2, 4] {
        g.set_u16(BLOCK + at, 0).unwrap();
    }
    let t = volume_search::run(&mut c, &mut g, volume_search::ENTRY).unwrap();
    assert_eq!((t.target_pc, c.eax), (INSTANCE_TEST_RETURN, 0));
    assert_eq!(lists(&g, 1).0, [vec![0], vec![], vec![], vec![0]]);
    assert_eq!([0, 2, 4].map(|at| g.u16(BLOCK + at).unwrap()), [0, 0, 1]);

    let face = BLOCK + 0x4c08;
    let word = |at: u32| g.u32(face + at).unwrap();
    let float = |at: u32| f32::from_bits(word(at));
    assert_eq!((word(0), word(4), word(8)), (u32::MAX, u32::MAX, 0));
    assert_eq!(g.u16(face + 0xe).unwrap(), 7);
    assert_eq!([0x10, 0x14, 0x18, 0x1c].map(float), [1.0, 0.0, 0.0, 10.0]);
    assert_eq!(float(0x20), 2.5);
    // Axis x, positive: row 1 projects `(z, y)`.
    assert_eq!((g.u16(face + 0x24).unwrap(), g.u8(face + 0x26).unwrap(), word(0x28)), (0, 1, 4));
    let points: Vec<[f32; 2]> = (0..4).map(|i| [float(0x2c + 8 * i), float(0x30 + 8 * i)]).collect();
    assert_eq!(points, [[26.0, 16.0], [26.0, 24.0], [34.0, 24.0], [34.0, 16.0]]);

    // From anywhere else the search writes no record and returns EAX 1.
    for at in [0, 2, 4] {
        g.set_u16(BLOCK + at, 0).unwrap();
    }
    let mut c = search_cpu(&mut g, WIDE, EXIT, [-0.25, 0.0, 0.0], 0.5);
    volume_search::run(&mut c, &mut g, volume_search::ENTRY).unwrap();
    assert_eq!(c.eax, 1);
    assert_eq!(g.u16(BLOCK + 4).unwrap(), 0);
    wide_level::install(WideLevel::new());
}
