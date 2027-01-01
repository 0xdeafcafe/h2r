//! The structure-BSP location helpers (`sim_collision_bridge::clusters::
//! locations`) against the lifted guest: each entry and every resume site,
//! with the callees running as guest code between the port's segments (the
//! pattern of `thunks`). The CPU, flags and every stored byte must match.
use super::*;
use sim_collision_bridge::clusters::locations as l;

type Body<'b> = &'b dyn Fn(&mut CpuAbi, &mut Ram<'_>, u32) -> Result<TransferAbi, GuestFault>;

const STRUCT: u32 = 0x0070_0000;
const LEAVES: u32 = 0x0070_1000;
const CLUSTER_ROWS: u32 = 0x0070_2000;
const TAG_REFS: u32 = 0x0070_3000;
const TAGS: u32 = 0x0070_4000;
const TAG_BYTES: u32 = 0x0070_5000;
const MATRIX: u32 = 0x0070_6000;
const PLANES: u32 = 0x0070_7000;
const GLOBALS: u32 = 0x0070_8000;
const RECORDS: u32 = 0x0070_a000;
const PLACEMENTS: u32 = 0x0070_b000;
const MODEL_REFS: u32 = 0x0070_c000;
const OBJECT_HEADER: u32 = 0x0070_d000;
const OBJECT_ARRAY: u32 = 0x0070_e000;
const OBJECTS: u32 = 0x0071_0000;
const MARKERS: u32 = 0x0071_4000;
const BLOCK: u32 = 0x0071_5000;
const NAMES: u32 = 0x0071_6000;
const NAME: u32 = 0x0071_8000;
const DEST: u32 = 0x0071_9000;
const LOC: u32 = 0x0071_a000;
const OUT16: u32 = 0x0071_b000;

fn run_port<'m>(
    oracle: &mut Oracle<'_>,
    c: &CpuAbi,
    m: &Ram<'m>,
    case: &str,
    entry: u32,
    sites: &[u32],
    body: Body<'_>,
) -> (Cpu, Ram<'m>) {
    let mut abi = *c;
    let mut mem = m.clone();
    let mut pc = entry;
    let mut transfer = body(&mut abi, &mut mem, pc)
        .unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
    let mut got = ir_cpu(&abi);
    for _ in 0..4_000_000 {
        pc = transfer.target_pc;
        got.eip = pc;
        if pc == HARNESS_EXIT {
            return (got, mem);
        }
        if pc == entry || sites.contains(&pc) {
            let mut abi = lifted::cpu::from_interp(&got);
            transfer = body(&mut abi, &mut mem, pc)
                .unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
            got = lifted::cpu::to_interp(&abi);
            continue;
        }
        oracle.prime(pc);
        let step = interp::step(&mut got, &mut mem, &oracle.cache[&pc])
            .unwrap_or_else(|e| panic!("{case} at {pc:#x}: {e:?}"));
        transfer = TransferAbi::jump(step.target());
    }
    panic!("{case}: step limit at {pc:#x}");
}

fn compare(
    oracle: &mut Oracle<'_>,
    c: &CpuAbi,
    m: &Ram<'_>,
    case: &str,
    entry: u32,
    sites: &[u32],
    body: Body<'_>,
) {
    let (mut gc, mut gm) = (ir_cpu(c), m.clone());
    oracle.run(&mut gc, &mut gm, entry);
    let (got, nm) = run_port(oracle, c, m, case, entry, sites, body);
    assert_eq!(unrecorded(got), unrecorded(gc), "{case}: CPU");
    for p in nm.touched(&gm, c.esp, (0, 0)) {
        assert_eq!(nm.get(p), gm.get(p), "{case}: byte at {p:#x}");
    }
}

/// A word from the values retail branches on, or a random one.
fn pick(rng: &mut Rng, specials: &[u32]) -> u32 {
    if rng.chance(3) { rng.next() } else { specials[rng.below(specials.len() as u32) as usize] }
}

/// The structure, its tag references, matrices, planes, placements and
/// objects, with every branch's values drawn from `rng`.
fn world(m: &mut Ram<'_>, rng: &mut Rng) {
    m.word(0x004e_0348, STRUCT);
    m.word(STRUCT + 0x30, LEAVES);
    for leaf in 0..16u32 {
        let cluster = pick(rng, &[0xffff, 0, 1, 2, 7, 0x7fff, 0x8000, 5]);
        m.word(LEAVES + 8 * leaf, cluster | (rng.next() & 0xffff_0000));
    }
    m.word(STRUCT + 0xa0, CLUSTER_ROWS);
    for row in 0..8u32 {
        let at = CLUSTER_ROWS + 0xb0 * row;
        m.store(at + 0x70, &[pick(rng, &[0xff, 0, 3, 0x80, 0x81, 0x83, 0x7f]) as u8]);
        m.store(at + 0x71, &[rng.next() as u8]);
        let plane = pick(rng, &[0xffff, 0, 1, 2, 5, 6]) as u16;
        m.store(at + 0x72, &plane.to_le_bytes());
    }
    m.word(STRUCT + 0xd4, 4);
    m.word(STRUCT + 0xd8, TAG_REFS);
    for k in 0..8u32 {
        m.word(TAG_REFS + 0x64 * k + 0x24, pick(rng, &[u32::MAX, 0, 1, 2, 3, 0xffff_0002, 0x1_0003]));
    }
    m.word(0x004e_3b44, TAGS);
    for k in 0..8u32 {
        m.word(TAGS + 0x10 * k + 8, TAG_BYTES + 0x100 * k);
        let bytes = TAG_BYTES + 0x100 * k;
        m.store(bytes, &[rng.next() as u8]);
        // A model tag: its handle's marker table.
        m.word(bytes + 0x38, pick(rng, &[u32::MAX, 0, 1, 2, 3]));
        m.word(bytes + 0x78, pick(rng, &[0, 1, 3]) & 3);
        m.word(bytes + 0x7c, MARKERS);
    }
    for k in 0..4u32 {
        m.word(MARKERS + 0x5c * k, [7, 9, 11, 13][rng.below(4) as usize]);
    }
    m.word(STRUCT + 0x9c, 70);
    m.word(STRUCT + 0x58, MATRIX);
    for k in 0..40u32 {
        m.word(MATRIX + 4 * k, if rng.chance(2) { u32::MAX } else { rng.next() });
    }
    m.word(STRUCT + 0x68, PLANES);
    for k in 0..8u32 {
        let at = PLANES + 24 * k;
        let id = pick(rng, &[0xffff, 0, 1, 2, 3]) as u16;
        m.store(at + 2, &id.to_le_bytes());
        for f in 0..4u32 {
            m.float(at + 4 + 4 * f, rng.eighths(3));
        }
    }
    m.word(0x004e_6948, GLOBALS);
    for k in 0..0x1300u32 / 4 {
        m.word(GLOBALS + 4 * k, if rng.chance(2) { u32::MAX } else { rng.next() });
    }
    m.word(0x004e_0350, RECORDS);
    m.word(RECORDS + 0x10c, PLACEMENTS);
    for k in 0..8u32 {
        let at = PLACEMENTS + 0x44 * k;
        m.store(at + 4, &(pick(rng, &[0xffff, 0, 1, 2, 0x27f, 0x280, 0x8000, 0xfff0]) as u16).to_le_bytes());
        m.word(at + 8, [7, 9, 11, 13, 15][rng.below(5) as usize]);
        for f in 0..12u32 {
            m.float(at + 0xc + 4 * f, rng.eighths(3));
        }
    }
    m.word(0x004d_e2d0, MODEL_REFS);
    for k in 0..4u32 {
        m.word(MODEL_REFS + 4 * k, pick(rng, &[u32::MAX, 0, 1, 2, 3, 0xabcd_0001]));
    }
    m.word(0x004e_0300, OBJECT_HEADER);
    m.word(OBJECT_HEADER + 0x44, OBJECT_ARRAY);
    for k in 0..8u32 {
        m.word(OBJECT_ARRAY + 12 * k + 8, OBJECTS + 0x400 * k);
        let object = OBJECTS + 0x400 * k;
        m.word(object, (rng.next() & 0xffff_0000) | rng.below(8));
        m.store(object + 0x116, &(rng.below(0x40) as u16).to_le_bytes());
    }
    // `0x122af0` skips its `0x213890` call when this word is -1.
    m.word(0x0055_aca8, u32::MAX);
}

fn setup_cpu(rng: &mut Rng, entry: u32) -> CpuAbi {
    let mut c = entry_cpu(rng, entry);
    c.esp = STACK;
    // The game's MXCSR, PE clear or sticky: the location wrappers name any
    // other environment a gap (`sim_collision_bridge::queries::regs::begin`), as the live
    // game never runs one.
    c.mxcsr = if rng.chance(2) { 0x1f80 } else { 0x1fa0 };
    c.eflags = (c.eflags & !0x8d5) | (rng.next() & 0x8d5);
    c
}

macro_rules! sweep {
    ($oracle:expr, $image:expr, $name:literal, $count:expr, $module:ident, $setup:expr) => {{
        for n in 0..$count {
            let mut rng = Rng(0x7f4a_7c15_9e37_79b9 ^ (u64::from(n) + 1).wrapping_mul(0x2545_f491_4f6c_dd1d) | 1);
            let mut m = fresh($image);
            world(&mut m, &mut rng);
            let mut c = setup_cpu(&mut rng, l::$module::ENTRY);
            $setup(&mut c, &mut m, &mut rng);
            compare(
                $oracle,
                &c,
                &m,
                &format!("{} case {n}", $name),
                l::$module::ENTRY,
                l::$module::SITES,
                &|c, g, pc| l::$module::run(c, g, pc),
            );
        }
    }};
}

#[test]
fn location_helpers_without_calls_match_the_guest() {
    with_oracle("location helpers differential test", |oracle, image| {
        sweep!(oracle, image, "location from leaf", 64u32, location_from_leaf, |c: &mut CpuAbi, m: &mut Ram<'_>, rng: &mut Rng| {
            c.eax = LOC;
            c.ecx = pick(rng, &[u32::MAX, 0, 1, 5, 15]);
            m.store(0x0046_86c4, &(pick(rng, &[0xffff, 0, 1]) as u16).to_le_bytes());
            m.store(LOC, &[0xcd; 8]);
        });
        sweep!(oracle, image, "cluster tag bit", 96u32, cluster_tag_bit, |c: &mut CpuAbi, m: &mut Ram<'_>, rng: &mut Rng| {
            c.eax = LOC;
            m.word(LOC, rng.next());
            m.word(LOC + 4, pick(rng, &[0xffff, 0, 1, 2, 3, 7, 0x8000]) | (rng.next() & 0xffff_0000));
        });
        sweep!(oracle, image, "leaf cluster", 48u32, leaf_cluster, |c: &mut CpuAbi, _m: &mut Ram<'_>, rng: &mut Rng| {
            c.eax = pick(rng, &[u32::MAX, 0, 3, 15]);
        });
        sweep!(oracle, image, "cluster matrix bit", 128u32, cluster_matrix_bit, |c: &mut CpuAbi, m: &mut Ram<'_>, rng: &mut Rng| {
            c.ecx = (rng.below(140) as i32 - 20) as u32 | (rng.next() & 0xffff_0000);
            m.word(STACK + 4, (rng.below(8)) | (rng.next() & 0xffff_0000));
        });
        sweep!(oracle, image, "location bit a", 96u32, location_bit_a, |c: &mut CpuAbi, m: &mut Ram<'_>, rng: &mut Rng| {
            c.eax = LOC;
            m.word(LOC + 4, (rng.below(200) as i32 - 40) as u32 & 0xffff);
        });
        sweep!(oracle, image, "location bit b", 96u32, location_bit_b, |c: &mut CpuAbi, m: &mut Ram<'_>, rng: &mut Rng| {
            c.eax = LOC;
            m.word(LOC + 4, (rng.below(200) as i32 - 40) as u32 & 0xffff);
        });
    });
}

#[test]
fn name_index_matches_the_guest() {
    with_oracle("name index differential test", |oracle, image| {
        const WORDS: [&[u8]; 6] = [b"alpha", b"alpine", b"a", b"", b"alpha\x7f", b"zulu"];
        sweep!(oracle, image, "name index", 160u32, name_index, |c: &mut CpuAbi, m: &mut Ram<'_>, rng: &mut Rng| {
            let count = [0u32, 1, 3, 4, u32::MAX][rng.below(5) as usize];
            c.ecx = BLOCK;
            m.word(BLOCK + 0x48, count);
            m.word(BLOCK + 0x4c, NAMES);
            for k in 0..4u32 {
                let at = NAMES + 36 * k;
                m.store(at, &[0xaa; 36]);
                let word = WORDS[rng.below(6) as usize];
                m.store(at, word);
                m.store(at + word.len() as u32, &[0]);
            }
            let word = WORDS[rng.below(6) as usize];
            m.store(NAME, &[0x55; 8]);
            m.store(NAME, word);
            m.store(NAME + word.len() as u32, &[0]);
            m.word(STACK + 4, NAME);
        });
    });
}

#[test]
fn plane_test_matches_the_guest() {
    with_oracle("plane test differential test", |oracle, image| {
        sweep!(oracle, image, "plane test", 256u32, plane_test, |c: &mut CpuAbi, m: &mut Ram<'_>, rng: &mut Rng| {
            c.ecx = LOC;
            m.word(LOC + 4, pick(rng, &[0xffff, 0, 1, 2, 7]) | (rng.next() & 0xffff_0000));
            c.edi = VECTORS;
            for k in 0..3u32 {
                m.float(VECTORS + 4 * k, rng.eighths(8));
            }
            m.store(OUT16, &[0xcd; 4]);
            m.word(STACK + 4, if rng.chance(4) { 0 } else { OUT16 });
        });
    });
}

#[test]
fn calling_helpers_match_the_guest() {
    with_oracle("calling location helpers differential test", |oracle, image| {
        sweep!(oracle, image, "structure reset", 8u32, structure_reset, |_c: &mut CpuAbi, m: &mut Ram<'_>, rng: &mut Rng| {
            for k in 0..8u32 {
                m.word(0x004e_0340 + 4 * k, rng.next());
            }
        });
        sweep!(oracle, image, "point raise", 48u32, point_raise, |c: &mut CpuAbi, m: &mut Ram<'_>, rng: &mut Rng| {
            let size = 1 + rng.below(7);
            let b = synth::random(rng, size);
            write_bsp(m, &b);
            m.word(0x004e_033c, BSP);
            c.edx = POINT;
            put_vector(m, POINT, [rng.eighths(12), rng.eighths(12), rng.eighths(12)]);
        });
        let _retail = sim_objects::object_names::at(sim_objects::limits::ObjectLimits::RETAIL.names);
        sweep!(oracle, image, "placement apply", 256u32, placement_apply, |c: &mut CpuAbi, m: &mut Ram<'_>, rng: &mut Rng| {
            c.eax = rng.below(8) | (rng.next() & 0xffff_0000) * u32::from(rng.chance(4));
            c.ebx = DEST;
            m.store(DEST, &[0xcd; 0x34]);
        });
    });
}
