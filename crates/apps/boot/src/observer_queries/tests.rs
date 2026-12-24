use super::*;
use runtime::guest::Permissions;
use std::ops::Range;

const HEAP: u32 = 0x60_0000;
const POINT: u32 = HEAP + 0x100;
const OUT: u32 = HEAP + 0x200;
const COMMAND: u32 = HEAP + 0x400;
const SEGMENT: u32 = HEAP + 0x600;
const VECTORS: u32 = HEAP + 0x800;
const GAME: u32 = HEAP + 0xa00;
const PLAYER_DATA: u32 = HEAP + 0xb00;
const SAVE: u32 = HEAP + 0xc00;
const FLAGS: u32 = HEAP + 0xd00;
const RECORD: u32 = HEAP + 0x1000;
const SP: u32 = HEAP + 0x3000;
const STOP: u32 = 0xff00_aa00;

/// The image pages that hold the globals and the observers, and the heap.
/// The first is the null page: the oracle's flat RAM has it, and
/// `0x172750` reads its observer from null when there is no structure.
const ARENAS: [Range<u32>; 8] = [
    0..0x1000,
    0x44_4000..0x44_5000,
    0x45_d000..0x45_e000,
    0x46_8000..0x46_9000,
    0x4e_6000..0x4e_b000,
    0x51_0000..0x51_1000,
    0x54_e000..0x54_f000,
    HEAP..HEAP + 0x4000,
];

#[test]
fn methods_are_ordered_and_disjoint() {
    assert_eq!(METHODS.len(), 21);
    assert!(
        METHODS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert!(
        METHODS
            .iter()
            .flat_map(|m| m.resumes.iter().map(move |&r| (m, r)))
            .all(|(m, r)| m.entry < r && r < m.entry + m.len as u32)
    );
    assert_eq!(targets().count(), 20);
}

#[test]
fn the_record_clear_descends_with_df_set() {
    let mut m = Guest::new();
    m.map_zeroed(HEAP, 0x1000, Permissions::RW).unwrap();
    let mut cpu = CpuAbi {
        edi: HEAP + 0x100,
        ecx: 3,
        eax: 7,
        eflags: 0x402,
        ..CpuAbi::default()
    };
    stos(&mut cpu, &mut m).unwrap();
    assert_eq!((cpu.ecx, cpu.edi), (0, HEAP + 0xf4));
    for (at, word) in [(0x100, 7), (0xfc, 7), (0xf8, 7), (0xf4, 0), (0x104, 0)] {
        assert_eq!(m.u32(HEAP + at).unwrap(), word, "{at:#x}");
    }
}

/// Ordinary floats, both signs of zero, and the values the range checks and
/// compares treat apart.
fn number(seed: u32) -> u32 {
    let values = [0.0, -0.0, 0.5, 1.0, -1.0, 3.0, 1.0e9, f32::INFINITY];
    let index = seed.wrapping_mul(0x9e37_79b9) >> 29;
    if seed % 11 == 0 {
        f32::NAN.to_bits()
    } else {
        f32::to_bits(values[index as usize])
    }
}

/// The words that steer the methods. Each bit of `v` moves a branch.
fn fields(v: u32) -> Vec<(u32, u32)> {
    let bit = |n: u32| v >> n & 1;
    let pick = |n: u32, set: u32, clear: u32| if bit(n) == 1 { set } else { clear };
    let mut fields = vec![
        (STRUCTURE, pick(0, 0xffff, 2)),
        (PLAYERS, PLAYER_DATA),
        (SAVED, SAVE),
        (ORIGIN, VECTORS),
        (ZERO_VECTOR, VECTORS + 0x10),
        (FORWARD, VECTORS + 0x20),
        (UP, VECTORS + 0x30),
        (ONE, 1.0f32.to_bits()),
        (0x4e_6080, 0x1000),
        (0x4e_6084, 0x40),
        (0x4e_6948, GAME),
        (GAME + 0xc, [0, 2, 5, 0x80][(v & 3) as usize]),
        (0x51_0c50, pick(1, FLAGS, 0)),
        (FLAGS + 5, pick(2, 1, 0)),
        (0x51_0c54, FLAGS + 0x10),
        (FLAGS + 0x18, pick(3, 4, 0)),
        // The world's bounds and the two scalar ranges.
        (0x44_49a4, (-2.0f32).to_bits()),
        (0x44_49a8, 2.0f32.to_bits()),
        (0x44_49b4, 2.0f32.to_bits()),
        (0x45_dbd8, 0),
        (0x54_e858, 0.25f32.to_bits()),
        (0x54_e85c, 2.0f32.to_bits()),
        (0x54_e860, 2.0f32.to_bits()),
        (OBSERVERS - 4, 0.75f32.to_bits()),
        (COMMAND, pick(4, 1, 0)),
    ];
    for i in 0..4 {
        fields.push((PLAYER_DATA + 0xc + 4 * i, pick(i, i, u32::MAX)));
        fields.push((OBSERVERS + i * STRIDE + 4, FLAGS + 0x20));
    }
    fields.push((FLAGS + 0x20, pick(5, 0x20, 0)));
    fields
}

fn registers(entry: u32, v: u32) -> (CpuAbi, u32) {
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: POINT,
        ecx: 0x1234_5678,
        edx: OUT,
        ebx: COMMAND,
        ebp: 0x5555_0000,
        esi: RECORD,
        edi: SEGMENT,
        xmm: [[0x55; 16]; 8],
        mxcsr: 0x1f80,
        ..CpuAbi::default()
    };
    cpu.xmm[0] = u128::from(number(v)).to_le_bytes();
    let mut argument = OUT + 0x100;
    match entry {
        0x16_eff0 => argument = v << 4,
        0x16_f3a0 => cpu.ecx = [0, 1, 3, u32::MAX][(v & 3) as usize],
        0x16_f3c0 => cpu.eax = OUT,
        0x16_f4b0 => cpu.esi = OBSERVERS + (v & 3) * STRIDE,
        0x16_fe90 => cpu.edi = v & 3,
        0x17_0bb0 => (cpu.eax, cpu.ecx, cpu.edx) = (SEGMENT, RECORD, OUT),
        0x17_1d00 => (cpu.esi, cpu.edx) = (SEGMENT, v & 1),
        0x17_2520 => cpu.eax = COMMAND,
        0x17_26d0 => (cpu.ebx, cpu.eax) = (OUT, SEGMENT),
        0x17_2750 => cpu.eax = v >> 1 & 1,
        0x17_24a0 if v & 0x40 != 0 => cpu.ebx = 0,
        _ => {}
    }
    (cpu, argument)
}

/// The stack bytes a callee pops beyond its return address.
fn popped(target: u32) -> u32 {
    match target {
        CHECKSUM => 4,
        COLLIDE => 0x18,
        ROTATIONAL_DISPLACEMENT => 8,
        t if t == PASSES[0] => 4,
        _ => 0,
    }
}

// Both stop at every call and exit, compare the whole state there, then take
// the same effects from a stand-in callee.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_retail_at_each_call_and_exit() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP..(HEAP + 0x4000));
    let pristine = ram.bytes.clone();
    let mut mem = Guest::new();
    for arena in ARENAS {
        mem.map_zeroed(arena.start, arena.end - arena.start, Permissions::RW)
            .unwrap();
    }
    let span = |arena: &Range<u32>| arena.start as usize..arena.end as usize;
    for method in METHODS {
        let entry = method.entry;
        assert_eq!(
            fnv64(image.xbe.bytes_at(entry, method.len).unwrap()),
            method.hash
        );
        for v in 0..128 {
            for arena in ARENAS {
                ram.bytes[span(&arena)].copy_from_slice(&pristine[span(&arena)]);
            }
            for at in (HEAP..HEAP + 0x3000).step_by(4) {
                assert!(ram.load(at, &number(at / 4 ^ v).to_le_bytes()));
            }
            let (mut cpu, argument) = registers(entry, v);
            // DF both ways for the string stores, and entry flag validity.
            cpu.eflags = if v & 1 == 0 { 2 } else { 0x8d7 };
            if v & 2 != 0 {
                cpu.eflags |= 0x400;
            }
            cpu.eflags_defined = if v & 4 == 0 { 0 } else { u32::MAX };
            for (at, value) in fields(v)
                .into_iter()
                .chain([(SP, STOP), (SP + 4, argument)])
            {
                assert!(ram.load(at, &value.to_le_bytes()));
            }
            for arena in ARENAS {
                mem.write_bytes(arena.start, &ram.bytes[span(&arena)], 1)
                    .unwrap();
            }
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut pc = entry;
            for calls in 0.. {
                assert!(calls < 16, "{entry:#x}, variant {v}");
                let case = format!("{entry:#x}, variant {v} at {pc:#x}");
                let Ok(transfer) = (method.run)(pc, &mut cpu, &mut mem) else {
                    panic!("{case}");
                };
                let target = transfer.target_pc;
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 4096, |c| {
                    c.eip == target
                })
                .unwrap_or_else(|e| panic!("{case}: {e:?}"));
                cpu.eip = target;
                assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
                for arena in ARENAS {
                    let mut actual = vec![0; (arena.end - arena.start) as usize];
                    mem.read_bytes(arena.start, &mut actual, 1).unwrap();
                    assert!(
                        actual == ram.bytes[span(&arena)],
                        "{case}: memory at {:#x}",
                        arena.start
                    );
                }
                if transfer == TransferAbi::ret(STOP) || transfer == TransferAbi::jump(target) {
                    break;
                }
                let resume = mem.u32(cpu.esp).unwrap();
                assert!(method.resumes.contains(&resume), "{case}");
                assert_eq!(transfer, TransferAbi::call(target, resume), "{case}");
                // The stand-in callee: AL follows one bit of the variant.
                cpu.eax = 0x5500 | (v >> (calls % 7) & 1);
                cpu.ecx = 0xdddd;
                cpu.edx = 0xeeee;
                cpu.eflags = 0x246 | cpu.eflags & 0x400;
                cpu.esp = cpu.esp.wrapping_add(4 + popped(target));
                cpu.eip = resume;
                oracle = lifted::cpu::to_interp(&cpu);
                pc = resume;
            }
        }
    }
}
