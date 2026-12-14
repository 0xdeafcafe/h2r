//! The volume search `0x1dde10` and its sphere walk `0x1ddea0`
//! (`sim_collision_bridge::bsp::{volume_search, volume_tree}`) against the
//! lifted guest: each entry and every resume site, the guest running
//! between the ports' segments (the pattern of `lists`).
//!
//! For the tree and search tests, the plane-tree walk `0x1de220` the sphere walk calls for a matched 2D
//! reference is replaced in both arms by one deterministic stand-in: it
//! logs its node argument and the context's axis, side and 2D point
//! (`+0x21c` to `+0x227`), sometimes counts a surface in the result
//! (`+0x404`), preserves ESI, EDI, EBX and EBP, clobbers the rest, sets
//! flags from its result and cleans its two arguments, as retail's does.
//! Leaves are retail-shaped (flags bits 1 to 7 clear); the wide first
//! reference is `sim_collision_bridge::bsp::volume_tests`. The surface
//! cases enter the plane walk directly and use the original edge tests.
use super::*;
use sim_collision_bridge::bsp::{volume_search, volume_tree};

type Body<'b> = &'b dyn Fn(&mut CpuAbi, &mut Ram<'_>, u32) -> Result<TransferAbi, GuestFault>;

const CTX: u32 = 0x0068_0000;
const HEADER: u32 = 0x0068_1000;
const NODES: u32 = 0x0068_2000;
const PLANES: u32 = 0x0068_3000;
const LEAVES: u32 = 0x0068_4000;
const REFS: u32 = 0x0068_5000;
const POINT: u32 = 0x0068_6000;
const LOG: u32 = 0x006c_0000;
const RESULT: u32 = 0x0068_8000;

const NODE_COUNT: u32 = 8;
const PLANE_COUNT: u32 = 6;
const LEAF_COUNT: u32 = 6;
const REF_COUNT: u32 = 24;

const NICE: [f32; 9] = [0.0, 0.5, -0.5, 1.0, -1.0, 2.0, 0.25, -3.0, 1.5];

fn word_at(m: &Ram<'_>, a: u32) -> u32 {
    u32::from_le_bytes([m.get(a), m.get(a + 1), m.get(a + 2), m.get(a + 3)])
}

/// The plane-tree walk's stand-in at `0x1de220`: the next PC.
fn stand_in(pc: u32, cpu: &mut Cpu, m: &mut Ram<'_>) -> Option<u32> {
    if pc != volume_tree::WALK {
        return None;
    }
    let sp = cpu.gpr[4];
    let (ctx, node) = (word_at(m, sp + 4), word_at(m, sp + 8));
    let n = word_at(m, LOG);
    let at = LOG + 4 + 20 * n;
    m.word(at, node);
    for k in 0..3 {
        m.word(at + 4 + 4 * k, word_at(m, ctx + 0x21c + 4 * k));
    }
    m.word(LOG, n + 1);
    if node & 1 != 0 {
        let out = word_at(m, ctx + 0x14);
        m.word(out + 0x404, word_at(m, out + 0x404) + 1);
    }
    cpu.gpr[0] = node.wrapping_mul(3);
    cpu.gpr[1] = 0x55;
    cpu.gpr[2] = node;
    let value = if node & 1 == 0 { 0x44 } else { 0x81 };
    cpu.eflags = (cpu.eflags & !0x8d5) | value;
    cpu.flags_valid |= 0x8d5;
    let ra = word_at(m, sp);
    cpu.gpr[4] = sp + 12;
    Some(ra)
}

fn run_guest<'m>(oracle: &mut Oracle<'_>, c: &CpuAbi, m: &Ram<'m>, case: &str, entry: u32) -> (Cpu, Ram<'m>) {
    let (mut cpu, mut mem) = (ir_cpu(c), m.clone());
    let mut pc = entry;
    for _ in 0..4_000_000 {
        cpu.eip = pc;
        if pc == HARNESS_EXIT {
            return (cpu, mem);
        }
        if entry != volume_tree::WALK && let Some(next) = stand_in(pc, &mut cpu, &mut mem) {
            pc = next;
            continue;
        }
        oracle.prime(pc);
        pc = interp::step(&mut cpu, &mut mem, &oracle.cache[&pc])
            .unwrap_or_else(|e| panic!("{case}: guest at {pc:#x}: {e:?}"))
            .target();
    }
    panic!("{case}: guest step limit at {pc:#x}");
}

fn run_port<'m>(
    oracle: &mut Oracle<'_>,
    c: &CpuAbi,
    m: &Ram<'m>,
    case: &str,
    entry: u32,
    ported: &[u32],
    body: Body<'_>,
) -> (Cpu, Ram<'m>) {
    let mut abi = *c;
    let mut mem = m.clone();
    let mut pc = entry;
    let mut transfer = body(&mut abi, &mut mem, pc).unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
    let mut got = ir_cpu(&abi);
    for _ in 0..4_000_000 {
        pc = transfer.target_pc;
        got.eip = pc;
        if pc == HARNESS_EXIT {
            return (got, mem);
        }
        if ported.contains(&pc) {
            let mut abi = lifted::cpu::from_interp(&got);
            transfer = body(&mut abi, &mut mem, pc).unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
            got = lifted::cpu::to_interp(&abi);
            continue;
        }
        if let Some(next) = stand_in(pc, &mut got, &mut mem) {
            transfer = TransferAbi::jump(next);
            continue;
        }
        oracle.prime(pc);
        let step = interp::step(&mut got, &mut mem, &oracle.cache[&pc])
            .unwrap_or_else(|e| panic!("{case} at {pc:#x}: {e:?}"));
        transfer = TransferAbi::jump(step.target());
    }
    panic!("{case}: step limit at {pc:#x}");
}

fn compare(oracle: &mut Oracle<'_>, c: &CpuAbi, m: &Ram<'_>, case: &str, entry: u32, ported: &[u32], body: Body<'_>) {
    let (gc, gm) = run_guest(oracle, c, m, case, entry);
    let (got, nm) = run_port(oracle, c, m, case, entry, ported, body);
    assert_eq!(unrecorded(got), unrecorded(gc), "{case}: CPU");
    for p in nm.touched(&gm, c.esp, (0, 0)) {
        assert_eq!(nm.get(p), gm.get(p), "{case}: byte at {p:#x}");
    }
}

fn nice(rng: &mut Rng) -> f32 {
    NICE[rng.below(NICE.len() as u32) as usize]
}

/// A 3D child word for node `i`: a node after it, a leaf, or solid.
fn child(rng: &mut Rng, i: u32) -> u32 {
    if i + 1 < NODE_COUNT && rng.below(3) != 0 {
        i + 1 + rng.below(NODE_COUNT - 1 - i)
    } else if rng.chance(5) {
        0x00ff_ffff
    } else {
        0x0080_0000 | rng.below(LEAF_COUNT)
    }
}

/// A random BSP whose node children only point forward, retail-shaped
/// leaves, references on its planes either way round, and a context.
fn world(m: &mut Ram<'_>, rng: &mut Rng) {
    m.word(HEADER + 4, NODES);
    m.word(HEADER + 0xc, PLANES);
    m.word(HEADER + 0x14, LEAVES);
    m.word(HEADER + 0x1c, REFS);
    for i in 0..NODE_COUNT {
        let at = NODES + 8 * i;
        m.store(at, &(rng.below(PLANE_COUNT) as u16).to_le_bytes());
        m.store(at + 2, &child(rng, i).to_le_bytes()[..3]);
        m.store(at + 5, &child(rng, i).to_le_bytes()[..3]);
    }
    for i in 0..PLANE_COUNT {
        for k in 0..4 {
            m.float(PLANES + 16 * i + 4 * k, nice(rng));
        }
    }
    for i in 0..LEAF_COUNT {
        let count = rng.below(5);
        let first = rng.below(REF_COUNT - count + 1);
        m.store(LEAVES + 4 * i, &[rng.below(2) as u8, count as u8]);
        m.store(LEAVES + 4 * i + 2, &(first as u16).to_le_bytes());
    }
    for i in 0..REF_COUNT {
        let plane = rng.below(PLANE_COUNT) | if rng.chance(2) { 0x8000 } else { 0 };
        m.store(REFS + 4 * i, &(plane as u16).to_le_bytes());
        m.store(REFS + 4 * i + 2, &(rng.next() as u16).to_le_bytes());
    }
    for k in 0..3 {
        m.float(POINT + 4 * k, nice(rng));
    }
}

/// A float environment the ports run in: the guest's MXCSR (PE clear or
/// set), round-to-nearest x87 with two free registers below TOP.
fn start(rng: &mut Rng, entry: u32) -> CpuAbi {
    let mut c = entry_cpu(rng, entry);
    c.esp = STACK;
    c.mxcsr = [0x1f80, 0x1fa0][rng.below(2) as usize];
    c.x87.control = [0x027f, 0x037f][rng.below(2) as usize];
    let top = rng.below(8) as u16;
    c.x87.status = top << 11;
    c.x87.tag = 0xffff & !(3 << (2 * top));
    c
}

fn tree(c: &mut CpuAbi, g: &mut Ram<'_>, pc: u32) -> Result<TransferAbi, GuestFault> {
    volume_tree::run(c, g, pc)
}

fn both(c: &mut CpuAbi, g: &mut Ram<'_>, pc: u32) -> Result<TransferAbi, GuestFault> {
    if pc == volume_search::ENTRY || volume_search::SITES.contains(&pc) {
        return volume_search::run(c, g, pc);
    }
    volume_tree::run(c, g, pc)
}

#[test]
fn volume_tree_matches_the_guest() {
    with_oracle("volume tree differential test", |oracle, image| {
        let m0 = fresh(image);
        let ported: Vec<u32> = [volume_tree::ENTRY].into_iter().chain(volume_tree::SITES.iter().copied()).collect();
        for n in 0..128u64 {
            let mut rng = Rng(0x2545_f491_4f6c_dd1d ^ (n + 1));
            let mut m = m0.clone();
            world(&mut m, &mut rng);
            // The context: some planes already recorded, some leaves already
            // listed (a full list on some), the stop byte on some.
            m.word(CTX, HEADER);
            m.word(CTX + 0xc, POINT);
            m.float(CTX + 0x10, nice(&mut rng).abs());
            m.word(CTX + 0x14, RESULT);
            let recorded = rng.below(3);
            m.word(CTX + 0x18, recorded);
            for k in 0..recorded {
                let plane = rng.below(PLANE_COUNT) | if rng.chance(2) { 0xffff_8000 } else { 0 };
                m.word(CTX + 0x1c + 4 * k, plane);
            }
            m.store(CTX + 0x21f, &[u8::from(rng.chance(4))]);
            m.word(RESULT + 0xc0c, [0, 0, 3, 0x100][rng.below(4) as usize]);
            let root = if rng.chance(6) { 0xff80_0000 | rng.below(LEAF_COUNT) } else { rng.below(NODE_COUNT) };
            m.word(STACK, HARNESS_EXIT);
            m.word(STACK + 4, CTX);
            m.word(STACK + 8, root);
            let c = start(&mut rng, volume_tree::ENTRY);
            compare(oracle, &c, &m, &format!("volume tree #{n} root {root:#x}"), volume_tree::ENTRY, &ported, &tree);
        }
    });
}

#[test]
fn volume_search_matches_the_guest() {
    with_oracle("volume search differential test", |oracle, image| {
        let m0 = fresh(image);
        let ported: Vec<u32> = [volume_search::ENTRY, volume_tree::ENTRY]
            .into_iter()
            .chain(volume_search::SITES.iter().copied())
            .chain(volume_tree::SITES.iter().copied())
            .collect();
        for n in 0..96u64 {
            let mut rng = Rng(0x9e37_79b9_2545_f491 ^ (n + 1));
            let mut m = m0.clone();
            world(&mut m, &mut rng);
            m.word(STACK, HARNESS_EXIT);
            m.word(STACK + 4, POINT);
            m.float(STACK + 8, nice(&mut rng).abs());
            let mut c = start(&mut rng, volume_search::ENTRY);
            c.eax = HEADER;
            c.ecx = rng.next();
            c.edx = rng.next();
            c.esi = RESULT;
            compare(oracle, &c, &m, &format!("volume search #{n}"), volume_search::ENTRY, &ported, &both);
        }
    });
}

#[test]
fn volume_surface_matches_the_guest_including_all_edge_tests() {
    use sim_collision_bridge::clusters::volume_walk;
    const SURFACES: u32 = 0x0069_0000;
    const EDGES: u32 = 0x0069_1000;
    const VERTICES: u32 = 0x0069_2000;
    const BREAKABLE: u32 = 0x0069_3000;
    with_oracle("volume surface differential test", |oracle, image| {
        let mut rng = Rng(0xb216_4375_bd8d_f169);
        let mut base = fresh(image);
        base.word(STACK, HARNESS_EXIT);
        base.word(STACK + 4, CTX);
        base.word(STACK + 8, 0xffff_8001);
        base.word(CTX, HEADER);
        base.word(CTX + 4, 96);
        base.word(CTX + 8, BREAKABLE);
        base.word(CTX + 0xc, POINT);
        base.word(CTX + 0x14, RESULT);
        base.word(CTX + 0x21c, 2);
        base.word(sim_collision::layout::PROJECTION + 6 * 4, 1 << 16);
        base.word(HEADER + 0x2c, SURFACES);
        base.word(HEADER + 0x34, EDGES);
        base.word(HEADER + 0x3c, VERTICES);
        base.word(SURFACES + 8, 2 << 16);
        // Four oriented edges with alternating left/right ownership,
        // starting at edge 2 so a hit tests nonnumeric insertion order.
        for (i, (x, y)) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)].into_iter().enumerate() {
            let index = i as u32;
            let p = VERTICES + index * 16;
            base.float(p, x);
            base.float(p + 4, y);
            base.float(p + 8, 0.);
            let edge = EDGES + index * 12;
            let dir = index & 1;
            let next = (index + 1) % 4;
            base.store(edge + 2 * dir, &(index as u16).to_le_bytes());
            base.store(edge + 2 * (dir ^ 1), &(next as u16).to_le_bytes());
            base.store(edge + 4 + 2 * dir, &(next as u16).to_le_bytes());
            base.word(edge + 8, if dir == 1 { 0x0001_ffff } else { 0xffff_0001 });
        }
        for (name, x, y, z, radius, count, mask) in [
            ("interior", 0., 0., 0., 0.25, 0, None),
            ("outside", 3., 0., 0., 0.25, 0, None),
            ("edge only", 1.125, 0., 0., 0.25, 0, None),
            ("tangent", 1., 1., 0.5, 0.5, 0, None),
            ("all", 0., 0., 0., 2., 0, None),
            ("inexact", 0.97, 0.11, 0.28, 0.34, 0, None),
            ("duplicates", 0., 0., 0., 2., 1, None),
            ("full", 0., 0., 0., 2., 256, None),
            ("broken", 0., 0., 0., 2., 0, Some(0)),
            ("intact", 0., 0., 0., 2., 0, Some(8)),
        ] {
            let mut m = base.clone();
            for (k, value) in [x, y, z].into_iter().enumerate() {
                m.float(POINT + k as u32 * 4, value);
            }
            m.float(CTX + 0x10, radius);
            m.float(CTX + 0x220, x);
            m.float(CTX + 0x224, y);
            m.word(SURFACES + 12, if mask.is_some() { 8 | (67 << 8) } else { 0 });
            m.word(BREAKABLE + 8, mask.unwrap_or(0));
            for list in [RESULT, RESULT + 0x404, RESULT + 0x808] {
                m.word(list, count);
                for i in 0..count {
                    m.word(list + 4 + 4 * i, if count == 1 { 1 } else { 400 + i });
                }
            }
            for mxcsr in [0x1f80, 0x3f80, 0x5f80, 0x7f80, 0x9fa0] {
                let mut c = start(&mut rng, volume_walk::ENTRY);
                c.mxcsr = mxcsr;
                let name = format!("{name} mxcsr {mxcsr:#x}");
                compare(oracle, &c, &m, &name, volume_walk::ENTRY, &[], &|c, m, pc| {
                    let t = volume_walk::advance(c, m, pc)?;
                    assert_eq!(t.target_pc, HARNESS_EXIT, "{name}: unexpected guest dispatch");
                    Ok(t)
                });
            }
        }
    });
}
