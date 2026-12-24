//! `SIM_MOPP_BOX` `0x2ff8b0` against the lifted guest: random programs
//! (`sim_collision::synth::random_mopp_defined`), every branch visited or missed,
//! duplicate keys in emission order, and the array grow as a guest call.
//! The port runs from the entry and each resume site; the low-side calls
//! and the grow run as guest code between its segments.
use super::*;
use sim_collision::mopp::HEADER_BYTES;

const VM: u32 = 0x0063_6000;
const ARRAY: u32 = 0x0063_6200;
const DATA: u32 = 0x0063_7000;
const CODE: u32 = 0x0066_0000;
const STATE: u32 = 0x0063_5000;

const SELF: Entry = Entry {
    point: &points::SIM_MOPP_BOX,
    eax: u32::MAX,
    dead: (0, 0),
};

/// Run the port from the entry, invoking it again at every resume site
/// with the low-side calls and the grow running as guest code between.
fn run_walk<'r>(
    oracle: &mut Oracle<'_>,
    world: &CollisionWorld,
    c: &CpuAbi,
    m: &Ram<'r>,
    case: &str,
) -> (Cpu, Ram<'r>) {
    let mut abi = *c;
    let mut mem = m.clone();
    let mut pc = points::SIM_MOPP_BOX.base;
    let mut transfer = sim_collision_bridge::mopp::walk_box::run(&mut abi, &mut mem, world, pc)
        .unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
    let mut got = ir_cpu(&abi);
    for _ in 0..4_000_000 {
        pc = transfer.target_pc;
        got.eip = pc;
        if pc == HARNESS_EXIT {
            return (got, mem);
        }
        if pc == points::SIM_MOPP_BOX.base
            || sim_collision_bridge::mopp::walk_box::SITES.contains(&pc)
        {
            let mut abi = lifted::cpu::from_interp(&got);
            transfer = sim_collision_bridge::mopp::walk_box::run(&mut abi, &mut mem, world, pc)
                .unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
            got = lifted::cpu::to_interp(&abi);
            continue;
        }
        oracle.prime(pc);
        pc = interp::step(&mut got, &mut mem, &oracle.cache[&pc])
            .unwrap_or_else(|e| panic!("{case} at {pc:#x}: {e:?}"))
            .target();
    }
    panic!("{case}: step limit at {pc:#x}");
}

/// The code header, the array, the VM and the root state for `bytecode`
/// over a box with full-precision corners `[lo, hi)`.
fn fixture(m: &mut Ram<'_>, bytecode: &[u8], lo: [u32; 3], hi: [u32; 3], capacity: u32) {
    m.word(STACK, HARNESS_EXIT);
    m.word(STACK + 4, STATE);
    m.word(STACK + 8, CODE + HEADER_BYTES);
    // The code header: origin zero, scale one; the bytecode after it.
    m.word(CODE, 0);
    m.word(CODE + 4, 0);
    m.word(CODE + 8, 0);
    m.word(CODE + 0xc, 1.0f32.to_bits());
    m.word(CODE + sim_collision::mopp::SIZE, HEADER_BYTES + bytecode.len() as u32);
    m.store(CODE + HEADER_BYTES, bytecode);
    // The array: room for `capacity` keys, one pre-existing key.
    m.word(ARRAY, DATA);
    m.word(ARRAY + 4, 1);
    m.word(ARRAY + 8, capacity);
    m.word(DATA, 0x1234);
    // The VM: the array pointer, the code pointer and the corners.
    m.word(VM, ARRAY);
    m.word(VM + 0x30, CODE);
    for k in 0..3 {
        m.word(VM + 0x10 + 4 * k as u32, hi[k]);
        m.word(VM + 0x20 + 4 * k as u32, lo[k]);
    }
    // The root state: H = (hi >> 16) + 1, L = lo >> 16, zeros elsewhere.
    m.store(STATE, &[0; 0x38]);
    for k in 0..3 {
        m.word(STATE + 4 * k as u32, lo[k] >> 16);
        m.word(STATE + 0x10 + 4 * k as u32, (hi[k] >> 16) + 1);
    }
}

fn compare_walk(oracle: &mut Oracle<'_>, c: &CpuAbi, m: &Ram<'_>, case: &str) {
    // A world of its own per fixture: the shared one keys its decoded tree on the code
    // address, header and revision (always 0 here), and every fixture reuses `CODE`.
    static EPOCH: Epoch = Epoch::new();
    let world = CollisionWorld::new(&EPOCH);
    let (mut gc, mut gm) = (ir_cpu(c), m.clone());
    oracle.run(&mut gc, &mut gm, SELF.point.base);
    let (got, nm) = run_walk(oracle, &world, c, m, case);
    assert_eq!(unrecorded(got), unrecorded(gc), "{case}: CPU");
    for p in nm.touched(&gm, c.esp, (0, 0)) {
        assert_eq!(nm.get(p), gm.get(p), "{case}: byte at {p:#x}");
    }
}

/// A full-precision coordinate near the frame cells a random program
/// tests: whole root cells, finer cells, exact edges.
fn full(rng: &mut Rng) -> u32 {
    let cell = rng.below(256) * 65536;
    cell + match rng.below(4) {
        0 => 0,
        1 => rng.below(16) * 4096,
        2 => rng.below(65536),
        _ => 65535,
    }
}

#[test]
fn mopp_box_walk_matches_the_guest() {
    with_oracle("mopp box walk differential test", |oracle, image| {
        const CASES: u32 = 400;
        let mut answered = 0;
        for n in 0..CASES {
            let mut rng = Rng(0x6a09_e667_f3bc_c908 ^ u64::from(n).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
            // No undefined terminal: the original's dispatch sends opcode 08 to its error report.
            let bytecode = synth::random_mopp_defined(&mut rng, 1 + n % 7);
            let mut m = fresh(image);
            let lo = [full(&mut rng), full(&mut rng), full(&mut rng)];
            let hi = [
                lo[0].wrapping_add(rng.below(8) * 65536 + 65536),
                lo[1].wrapping_add(rng.below(8) * 65536 + 65536),
                lo[2].wrapping_add(rng.below(8) * 65536 + 65536),
            ];
            fixture(&mut m, &bytecode, lo, hi, 0x40);
            let mut c = entry_cpu(&mut rng, points::SIM_MOPP_BOX.base);
            c.ecx = VM;
            compare_walk(oracle, &c, &m, &format!("case {n} (bytecode {bytecode:02x?}, lo {lo:x?}, hi {hi:x?})"));
            answered += 1;
        }
        assert_eq!(answered, CASES);
    });
}

/// A full array grows through the guest's own grow call: the key that
/// fits goes into the old block, the grow's new block takes the rest.
#[test]
fn mopp_box_walk_grows_the_array_like_the_guest() {
    with_oracle("mopp box walk grow differential test", |oracle, image| {
        use sim_havok::layout as h;
        const ALLOCATE_SLOT: u32 = 0x10;
        const ALLOCATE: u32 = 0x0014_72c0;
        const FREE_SLOT: u32 = 0x14;
        const FREE: u32 = 0x0014_7320;
        let base: u32 = 0x0065_0000;
        let (system, table, pool, heap) = (base + 0x1800, base + 0x1840, base + 0x1900, base + 0x1c00);
        // Nested splits appending three keys in emission order.
        let instructions = [0x10, 255, 0, 6, 0x10, 255, 0, 1, 0x37, 0x32, 0x37];
        let mut m = fresh(image);
        let lo = [0; 3];
        let hi = [65536 * 256, 65536 * 256, 65536 * 256];
        fixture(&mut m, &instructions, lo, hi, 2);
        m.word(ARRAY + 8, 2 | h::ARRAY_NOT_OWNED);
        m.word(h::MEMORY_SYSTEM, system);
        m.word(system, table);
        m.word(table + ALLOCATE_SLOT, ALLOCATE);
        m.word(table + FREE_SLOT, FREE);
        m.word(h::POOL_MODE, 1);
        m.word(h::DIRECTORY_POOL, pool);
        m.word(pool, heap);
        m.word(heap, 0);
        m.word(heap + 4, 0);
        let mut rng = Rng(17);
        let mut c = entry_cpu(&mut rng, points::SIM_MOPP_BOX.base);
        c.ecx = VM;
        compare_walk(oracle, &c, &m, "grow");
    });
}

/// The wide split's both-sides arm tests the upper bound against the high
/// minimum (`0x2ffb4a`: `edi = [esp+4Ch]`), not the lower bound. Lower 5
/// is past the low maximum 2 and below the high minimum 7, upper 10 is
/// past it: the guest visits only the high child, key 1. Testing the lower
/// bound would call the low child at a cursor the program never reaches.
#[test]
fn mopp_box_walk_wide_split_tests_the_upper_bound() {
    with_oracle("mopp box walk wide split differential test", |oracle, image| {
        // 0x23: high minimum 7, low maximum 2, low offset 0, skip 1; then
        // the low child (key 0) and the high child (key 1).
        let instructions = [0x23, 7, 2, 0, 0, 0, 1, 0x30, 0x31];
        for (n, (lower, upper)) in [(5u32, 10u32), (5, 5), (1, 10), (8, 10)].into_iter().enumerate() {
            let mut m = fresh(image);
            let lo = [lower * 65536, 0, 0];
            let hi = [(upper - 1) * 65536, 65536 * 256, 65536 * 256];
            fixture(&mut m, &instructions, lo, hi, 0x40);
            let mut rng = Rng(23 + n as u64);
            let mut c = entry_cpu(&mut rng, points::SIM_MOPP_BOX.base);
            c.ecx = VM;
            compare_walk(oracle, &c, &m, &format!("wide split {lower}..{upper}"));
        }
    });
}
