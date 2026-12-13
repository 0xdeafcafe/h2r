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
    let mut roots = Vec::new();
    let mut batches = Vec::new();
    let mut entries = 0;
    let mut t = volume_search::run(&mut c, g, volume_search::ENTRY).unwrap();
    for _ in 0..3000 {
        let pc = t.target_pc;
        c.eip = pc;
        t = if pc == caller {
            assert_eq!(c.esp, STACK - 0x100 + 12);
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
