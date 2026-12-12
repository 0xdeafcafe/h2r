//! The sphere contact query `0x16a8e0` (`sim_collision_bridge::queries::sphere_contact`)
//! against the lifted guest: the entry and every resume site, the contact
//! helper `0x2469b0` running as lifted guest between the port's segments.
//!
//! The volume query `0x16a440` it calls is replaced in both arms by one
//! deterministic stand-in: it writes the scenario's records into the result
//! block (`[esp + 0x20]` of the call), preserves ESI, EDI, EBX and EBP,
//! clobbers the rest, and cleans its eight arguments, as retail's does. That
//! is what lets the records walk see invented geometry; the volume query
//! itself has its own differential. The comparison is the whole CPU
//! (registers, flags and their defined bits, x87 and SSE state) and every
//! byte either arm wrote, including the frame's dead stores.
use super::*;
use sim_collision_bridge::queries::sphere_contact;

const SCENE: u32 = 0x0065_8000;
const ORIGIN: u32 = 0x0065_9000;
const OUT_POINT: u32 = 0x0065_9100;
const OUT_DISTANCE: u32 = 0x0065_9110;
const VOLUME_QUERY: u32 = 0x0016_a440;
/// The result block's records, from its start (`esi - 4` of the first).
const RECORDS: u32 = 0x4c1c - 4;
const RECORD_BYTES: u32 = 0x6c;

fn word_at(m: &Ram<'_>, a: u32) -> u32 {
    u32::from_le_bytes([m.get(a), m.get(a + 1), m.get(a + 2), m.get(a + 3)])
}

/// The volume query stand-in: the next PC when `pc` is it.
fn stand_in(pc: u32, cpu: &mut Cpu, m: &mut Ram<'_>) -> Option<u32> {
    if pc != VOLUME_QUERY {
        return None;
    }
    let sp = cpu.gpr[4];
    let block = word_at(m, sp + 0x20);
    let n = word_at(m, SCENE);
    m.store(block, &0u16.to_le_bytes());
    m.store(block + 2, &0u16.to_le_bytes());
    m.store(block + 4, &(n as u16).to_le_bytes());
    for i in 0..n * RECORD_BYTES {
        let byte = m.get(SCENE + 0x10 + i);
        m.store(block + RECORDS + i, &[byte]);
    }
    let ra = word_at(m, sp);
    cpu.gpr[4] = sp.wrapping_add(4 + 0x20);
    cpu.gpr[0] = 1;
    cpu.gpr[1] = 0x1234;
    cpu.gpr[2] = 0x5678;
    cpu.eflags = (cpu.eflags & !0x8d5) | 0x44;
    cpu.flags_valid |= 0x8d5;
    Some(ra)
}

fn run_guest<'m>(oracle: &mut Oracle<'_>, c: &CpuAbi, m: &Ram<'m>, case: &str) -> (Cpu, Ram<'m>) {
    let (mut cpu, mut mem) = (ir_cpu(c), m.clone());
    let mut pc = points::COLLISION_SPHERE_CONTACT.base;
    for _ in 0..4_000_000 {
        cpu.eip = pc;
        if pc == HARNESS_EXIT {
            return (cpu, mem);
        }
        if let Some(next) = stand_in(pc, &mut cpu, &mut mem) {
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

fn run_port<'m>(oracle: &mut Oracle<'_>, c: &CpuAbi, m: &Ram<'m>, case: &str) -> (Cpu, Ram<'m>) {
    let entry = points::COLLISION_SPHERE_CONTACT.base;
    let mut abi = *c;
    let mut mem = m.clone();
    let mut transfer = sphere_contact::run(&mut abi, &mut mem, entry)
        .unwrap_or_else(|f| panic!("{case}: port at {entry:#x}: {f:?}"));
    let mut got = ir_cpu(&abi);
    for _ in 0..4_000_000 {
        let pc = transfer.target_pc;
        got.eip = pc;
        if pc == HARNESS_EXIT {
            return (got, mem);
        }
        if sphere_contact::SITES.contains(&pc) {
            let mut abi = lifted::cpu::from_interp(&got);
            transfer = sphere_contact::run(&mut abi, &mut mem, pc)
                .unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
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
    panic!("{case}: step limit");
}

fn compare(oracle: &mut Oracle<'_>, c: &CpuAbi, m: &Ram<'_>, case: &str) {
    let (gc, gm) = run_guest(oracle, c, m, case);
    let (got, nm) = run_port(oracle, c, m, case);
    assert_eq!(unrecorded(got), unrecorded(gc), "{case}: CPU");
    for p in nm.touched(&gm, c.esp, (0, 0)) {
        assert_eq!(nm.get(p), gm.get(p), "{case}: byte at {p:#x}");
    }
}

/// The arguments, the scenario's records (`n`) and the globals.
fn scenario(m: &mut Ram<'_>, rng: &mut Rng, radius: f32, n: u32) {
    m.word(STACK, HARNESS_EXIT);
    let args = [
        rng.next() & 0xf,
        POINT,
        radius.to_bits(),
        rng.next(),
        rng.next(),
        OUT_POINT,
        OUT_DISTANCE,
    ];
    for (i, a) in args.into_iter().enumerate() {
        m.word(STACK + 4 + 4 * i as u32, a);
    }
    for i in 0..3 {
        m.float(POINT + 4 * i, rng.eighths(3));
        m.float(ORIGIN + 4 * i, rng.eighths(3));
    }
    m.word(0x0046_8788, ORIGIN);
    m.word(SCENE, n);
    for r in 0..n {
        let base = SCENE + 0x10 + RECORD_BYTES * r;
        for i in 0..3 {
            m.float(base + 4 * i, rng.eighths(2));
        }
        m.float(base + 0xc, rng.eighths(3));
        // `esi + 0x10`: the edge table row's first index (0..=2), the byte
        // after it (0..=1) and the edge count (1..=4).
        m.store(base + 0x14, &(rng.below(3) as u16).to_le_bytes());
        m.store(base + 0x16, &[rng.below(2) as u8]);
        m.word(base + 0x18, 1 + rng.below(4));
        for k in 0..8 {
            m.float(base + 0x1c + 8 * k, rng.eighths(3));
            m.float(base + 0x20 + 8 * k, rng.eighths(3));
        }
    }
}

#[test]
fn sphere_contact_matches_the_guest() {
    with_oracle("sphere contact differential test", |oracle, image| {
        let m0 = fresh(image);
        let mut case_no = 0u64;
        for radius in [0.0f32, 0.25, 0.5, 1.0, 2.0, f32::NAN] {
            for n in 0..=3u32 {
                for seed in 0..6u64 {
                    case_no += 1;
                    let mut rng = Rng(0x2545_f491_4f6c_dd1d ^ (case_no * 0x9e37_79b9));
                    let mut m = m0.clone();
                    scenario(&mut m, &mut rng, radius, n);
                    let mut c = entry_cpu(&mut rng, points::COLLISION_SPHERE_CONTACT.base);
                    c.esp = STACK;
                    // The environments the port runs on: masked, round to
                    // nearest, an empty x87 stack.
                    c.mxcsr = [0x1f80, 0x1fa0][(seed % 2) as usize];
                    c.x87.control = [0x027f, 0x037f][(seed / 2 % 2) as usize];
                    c.x87.tag = 0xffff;
                    compare(
                        oracle,
                        &c,
                        &m,
                        &format!("contact radius {radius} records {n} seed {seed}"),
                    );
                }
            }
        }
    });
}
