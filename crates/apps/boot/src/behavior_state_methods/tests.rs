use super::*;
use ir::interp::FlatMemory;
use runtime::guest::Permissions;

const HEAP: u32 = 0x60_0000;
const ACTOR: u32 = HEAP + 0x1000;
const OBJECT: u32 = HEAP + 0x2600;
const REFERENCE: u32 = HEAP + 0x2a00;
const SQUAD: u32 = HEAP + 0x2c00;
const DEFINITION: u32 = HEAP + 0x3000;
const CLOCK: u32 = HEAP + 0x3100;
const DESC: u32 = HEAP + 0x3200;
const CHILD: u32 = HEAP + 0x3400;
const LIST: u32 = HEAP + 0x3800;
const SP: u32 = HEAP + 0x4800;
const STOP: u32 = 0xff00_aa00;
const IMPULSE: u32 = 0x1d_1000;
const DESIRE: u32 = 0x1d_1100;
const NEXT: u32 = 0x1d_1200;
const DONE: u32 = 0x8001;
const FAIL: u32 = 0x8002;
const STAY: u32 = 0x8003;

const REGIONS: [(u32, u32); 9] = [
    (0x45_d000, 0x1000),
    (0x46_e000, 0x3000),
    (0x4e_0000, 0x1000),
    (0x4e_3000, 0x1000),
    (0x4e_e000, 0x8000),
    (0x50_2000, 0x1000),
    (0x51_0000, 0x1000),
    (0x55_7000, 0x1000),
    (HEAP, 0x5000),
];

fn memory() -> Guest {
    let mut m = Guest::new();
    m.map_zeroed(0x1a_0000, 0xd_0000, Permissions::RX).unwrap();
    for (base, len) in REGIONS {
        m.map_zeroed(base, len, Permissions::RW).unwrap();
    }
    m
}

fn world(m: &mut Guest, entry: u32, v: u32) -> CpuAbi {
    for (base, len) in REGIONS {
        m.write_bytes(base, &vec![0; len as usize], 1).unwrap()
    }
    let mut c = CpuAbi {
        esp: SP + 4 * (v & 1),
        eip: entry,
        eax: 0xabcd_0000,
        ecx: 0xaaaa_0001,
        edx: 0xbbbb_0000 | v % 3,
        ebp: 0x1111_2222,
        esi: 0x3333_4444,
        edi: 0x5555_6666,
        ebx: 0x7777_8888,
        eflags: if v & 1 == 0 { 2 } else { 0x8d7 },
        xmm: [[0x5a; 16]; 8],
        ..CpuAbi::default()
    };
    let stack = c.esp;
    let state = ACTOR + 0x90 + (v % 3) * 64;
    let choose = |values: &[u32]| values[v as usize % values.len()];
    let mut write = |address: u32, value: u32| m.set_u32(address, value).unwrap();
    for (i, (global, records)) in [
        (ACTORS, ACTOR),
        (REFS, REFERENCE),
        (SQUADS, SQUAD),
        (OBJECTS, HEAP + 0x800),
    ]
    .into_iter()
    .enumerate()
    {
        let pool = HEAP + 0x100 * i as u32;
        write(global, pool);
        write(pool + 0x44, records);
    }
    write(stack, STOP);
    write(stack + 4, 0xabcd_0000);
    write(stack + 8, 0x1111_0000 | v % 3);
    write(stack + 12, LIST);
    write(NEXT_DONE, 0x1111_0000 | DONE);
    write(NEXT_STAY, 0x2222_0000 | STAY);
    write(NEXT_FAIL, 0x3333_0000 | FAIL);
    write(GAME_TIME, CLOCK);
    write(CLOCK, 30 << 16);
    write(CLOCK + 4, (1f32 / 30.).to_bits());
    write(CLOCK + 8, 500);
    write(DISABLED, NONE);
    write(REQUIRED, 3);
    write(ENABLED + 4, if v % 13 == 0 { 0 } else { NONE });
    write(BEHAVIORS + 4 * 33, DESC);
    write(DESC + 4, if v % 17 == 0 { 2 } else { 3 });
    write(DESC + 8, if v % 19 == 0 { NONE } else { 10 });
    write(DESC + 0x14, NEXT);
    write(state, 33);
    write(state + 4, choose(&[0xffff, 0, 1, 2]));
    write(ACTOR + 0x338, if v % 7 == 0 { NONE } else { 0x8888_0000 });
    match entry {
        0x1a_6d80 => {
            write(DESC, 1 << 16);
            write(DESC + 0x44, 3);
            write(DESC + 0x48, CHILD);
            write(0x47_0e70, LIST);
            write(0x47_0e74, 2);
            write(LIST, 33);
            write(LIST + 12, 19);
        }
        0x1a_71f0 => {
            c.ebx = 0x9876_0003;
            write(stack + 4, 2);
            write(stack + 8, LIST);
            write(0x4f_0a4c, if v % 11 == 0 { 0 } else { 4 });
            write(0x4f_09c8 + 2, v % 9);
            for n in 0..3 {
                write(LIST + 4 * n, CHILD + 32 * n);
                write(CHILD + 32 * n, n + 4);
                write(CHILD + 32 * n + 12, NONE);
            }
            for n in 0..8 {
                write(
                    0x4e_e4f0 + 2 * 24 + 0xc48 * n,
                    ((4 + (n + v / 5) % 4) << 16) | ((n + v) % 6),
                );
            }
        }
        0x1a_7430 => {
            for (i, word) in [CHILD, LIST, LIST + 4, LIST + 8, LIST + 32]
                .into_iter()
                .enumerate()
            {
                write(stack + 4 + 4 * i as u32, word);
            }
            write(CHILD, choose(&[33, 33, 33, 33, 33, 0xffff, 131]));
            write(
                CHILD + 4,
                choose(&[0xffff, 0xfffe, 0xfffd, 14, 0, 13, 1, 0]),
            );
            write(
                CHILD + 8,
                choose(&[0, 1f32.to_bits(), 0x7fc0_0000, 32f32.to_bits(), 0x8000_0000]),
            );
            write(LIST + 16, if v % 3 == 0 { 500 } else { 499 });
            write(ACTOR + 0x1e8, if v % 11 == 0 { NONE } else { 400 });
            write(DESC, if v % 2 == 0 { 0 } else { 1 << 16 });
            write(
                DESC + 0x10,
                if v % 2 == 0 {
                    IMPULSE
                } else if v % 5 == 0 {
                    0
                } else {
                    DESIRE
                },
            );
        }
        0x1a_77a0 => write(stack + 8, LIST),
        0x1b_2e80 => {
            write(state + 0x12, u32::from(v % 3 != 0));
            write(state + 64, choose(&[33, 33, 33, 0xffff, 33 + (1 << 16)]));
            write(ACTOR + 0x1c, choose(&[NONE, 1]));
            write(ACTOR + 0x85c, LIST + 0x80);
        }
        0x1b_4390 => {
            write(
                state + 0x10,
                choose(&[0x0001_00ef, 0x0002_00f0, 0x8000_7fff, 0x0000_0001]),
            );
            write(state + 0x16, u32::from(v % 5 == 0));
            write(state + 64, 5);
            write(ACTOR + 0x7c, if v % 7 == 0 { NONE } else { 0 });
        }
        0x1b_5e00 => {
            write(REFERENCE + 0x14, if v % 5 == 0 { NONE } else { 0 });
            write(SQUAD + 0xd9, u32::from(v % 11 == 0));
            write(SQUAD + 0xdc, v % 2);
            write(state + 0x18, choose(&[NONE, 0x8888_0000]));
        }
        0x1b_e040 | 0x1b_e2b0 => {
            write(ACTOR + 0x348, if v % 11 == 0 { NONE } else { 0 });
            write(ACTOR + 0x5ac, if v % 7 == 0 { NONE } else { 0 });
            write(ACTOR + 0x5b0, if v % 5 == 0 { 2 } else { 6 });
            write(HEAP + 0x808, OBJECT);
            write(
                OBJECT + 0xec,
                choose(&[0, 1f32.to_bits(), 0x8000_0000, 0x7fc0_0000, 0xff80_0000, 1]),
            );
            write(TAGS, HEAP + 0x900);
            write(HEAP + 0x908, DEFINITION);
            write(DEFINITION + 0x5c, if v % 17 == 0 { 0 } else { 1 });
            write(DEFINITION + 0x60, LIST);
            write(LIST, u32::from(v % 4 != 0));
        }
        0x1b_f3f0 => {
            if v % 5 == 0 {
                c.ecx = NONE
            }
            write(ACTOR + ACTOR_STRIDE + 0x338, choose(&[NONE, 1, 0]));
            write(REFERENCE + 8, 42);
            write(REFERENCE + 0x3c + 8, choose(&[41, 42]));
        }
        _ => {}
    }
    c
}

/// Simulate the callee's return with a fresh set of volatile registers and
/// write through the guest pointers that select each subsequent branch.
fn answer(c: &mut CpuAbi, m: &mut Guest, ram: &mut FlatMemory, v: u32, turn: u32) {
    let target = c.eip;
    let resume = m.u32(c.esp).unwrap();
    let pop = CALLEES
        .iter()
        .copied()
        .chain([(IMPULSE, 8), (DESIRE, 4), (NEXT, 12)])
        .find(|&(t, _)| t == target)
        .unwrap()
        .1;
    let arg = |n: u32| m.u32(c.esp + 4 * n).unwrap();
    let mut out = Vec::new();
    let choose = |values: &[u32]| values[v as usize % values.len()];
    let result = match target {
        0x1a_6ea0 => {
            out.push((arg(1), CHILD));
            out.push((arg(1) + 4, CHILD + 24));
            [0, 2, 0xffff][turn as usize % 3]
        }
        0x1a_7030 => {
            out.push((arg(3), choose(&[0xffff, 1, 2])));
            choose(&[DONE, DONE, DONE, FAIL, STAY])
        }
        0x1a_73c0 => {
            out.push((arg(2), v & 1));
            out.push((arg(3), choose(&[4, 3, 1, 0])));
            LIST
        }
        0x1a_75f0 => {
            out.push((arg(10), choose(&[0, 1, 2, 3])));
            out.push((arg(11), 2));
            choose(&[1, 2, DONE])
        }
        0x25_8a00 => {
            out.push((arg(1), v % 4));
            v % 5
        }
        0x1a_78a0 => choose(&[DONE, STAY]),
        NEXT => choose(&[STAY, DONE]),
        IMPULSE => choose(&[33, 0xffff, 131]),
        0x1a_6fe0 => choose(&[0xffff, 1]),
        0x26_bc60 => v % 4,
        _ => v % 9,
    };
    for (address, value) in out {
        m.set_u16(address, value as u16).unwrap();
        assert!(ram.load(address, &(value as u16).to_le_bytes()));
    }
    c.eip = resume;
    c.esp += 4 + pop;
    c.eax = if target == 0x1a_6ea0 {
        result
    } else {
        0xa000_0000 | result
    };
    c.edx = v ^ 0xaa55_9988;
    c.ecx = turn ^ 0xf135_0005;
    c.eflags = if v & 1 == 0 { 0x8d7 } else { 2 };
    c.eflags_defined = u32::MAX;
}

#[test]
fn registered_state_methods() {
    assert_eq!(entries().count(), 11);
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 2833);
    assert!(METHODS.windows(2).all(|p| p[0].entry < p[1].entry));
    assert!(CALLEES.windows(2).all(|p| p[0].0 < p[1].0));
    for method in METHODS {
        assert!(
            method
                .resumes
                .iter()
                .all(|&pc| pc > method.entry && pc < method.entry + method.len as u32)
        );
    }
}

#[test]
fn unmasked_invalid_compare_reports_its_address() {
    let mut m = memory();
    let mut c = world(&mut m, 0x1b_e040, 3);
    c.mxcsr &= !0x80;
    let step = actions::destroy_obstacle(c.eip, &mut c, &mut m).unwrap();
    assert_eq!(step, TransferAbi::fault(0));
    assert_eq!(c.eip, 0x1b_e093);
    assert_eq!(c.mxcsr & 1, 1);
}

#[test]
fn a_cyclic_guard_yields_at_each_insertion_point() {
    let mut m = memory();
    for pc in [0x1a_7280, 0x1a_7315, 0x1a_7360] {
        let mut c = CpuAbi {
            ecx: CHILD,
            esi: LIST,
            edi: LIST,
            esp: SP,
            ..CpuAbi::default()
        };
        m.set_u32(CHILD + 12, CHILD).unwrap();
        for _ in 0..2 {
            assert_eq!(
                children::attach_stimuli(pc, &mut c, &mut m).unwrap(),
                TransferAbi::resume(pc)
            );
            assert_eq!((c.esp, c.ecx, c.edx), (SP, CHILD, CHILD));
        }
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_segment_matches_retail_registers_flags_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP..HEAP + 0x5000);
    let mut m = memory();
    let mut bytes = vec![0; 0x8000];
    for method in METHODS {
        let entry = method.entry;
        let mut seen = std::collections::BTreeSet::new();
        assert_eq!(
            fnv64(image.xbe.bytes_at(entry, method.len).unwrap()),
            method.hash
        );
        for v in 0..if entry == 0x1a_6d80 { 2 } else { 112 } {
            let mut c = world(&mut m, entry, v);
            // Resume each of the three guard walks with a short, finite tail.
            if entry == 0x1a_71f0 && v < 3 {
                c.eip = method.resumes[v as usize];
                c.esp -= 12;
                c.eax = 0;
                c.edi = LIST + 0x200;
                c.esi = c.edi;
                c.ecx = CHILD;
                m.set_u32(c.esp + 0x14, 8).unwrap();
                m.set_u32(CHILD + 12, CHILD + 32).unwrap();
                m.set_u32(CHILD + 44, 0).unwrap();
            }
            for (base, len) in REGIONS {
                let data = &mut bytes[..len as usize];
                m.read_bytes(base, data, 1).unwrap();
                assert!(ram.load(base, data));
            }
            for turn in 0..=24 {
                let pc = c.eip;
                let label = format!("{entry:#x} variant {v} from {pc:#x}");
                let mut oracle = lifted::cpu::to_interp(&c);
                seen.insert(pc);
                let transfer =
                    (method.run)(pc, &mut c, &mut m).unwrap_or_else(|e| panic!("{label}: {e:?}"));
                let retail = lifted::code::segment(&mut code, &mut oracle, &mut ram, 100_000)
                    .unwrap_or_else(|e| panic!("{label}: {e}"));
                assert_eq!(transfer, retail, "{label}");
                c.eip = transfer.target_pc;
                assert_eq!(c, lifted::cpu::from_interp(&oracle), "{label}");
                for (base, len) in REGIONS {
                    crate::callback_abi::assert_memory(
                        &m,
                        base,
                        &ram.bytes[base as usize..(base + len) as usize],
                        &label,
                    );
                }
                if transfer == TransferAbi::ret(STOP) {
                    break;
                }
                assert!(turn < 24, "{label}");
                assert!(method.resumes.contains(&m.u32(c.esp).unwrap()), "{label}");
                answer(&mut c, &mut m, &mut ram, v, turn);
            }
        }
        {
            for resume in method.resumes {
                assert!(seen.contains(resume), "{entry:#x}: missing {resume:#x}")
            }
        }
    }
}
