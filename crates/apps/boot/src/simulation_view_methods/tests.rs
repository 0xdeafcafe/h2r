use super::*;
use runtime::guest::Permissions;

const HEAP: u32 = 0x60_0000;
const HEAP_LEN: u32 = 0x1_0000;
const VIEW: u32 = HEAP;
const PEERS: u32 = HEAP + 0x400;
const OWNER: u32 = HEAP + 0x500;
const WORLD: u32 = HEAP + 0x1000;
const DB: u32 = HEAP + 0x8000;
const DEFINITION: u32 = HEAP + 0x8400;
const VTABLE: u32 = HEAP + 0x8500;
const SP: u32 = HEAP + 0xf000;
const STOP: u32 = 0xff00_aa00;
const SLOT: u32 = 0x00f0_0000;
const CODE: [u32; 2] = [0x08_5000, 0x08_6000];
const GLOBALS: u32 = 0x51_0000;

fn pick(v: u32, at: u32, values: &[u32]) -> u32 {
    let x = v.wrapping_mul(0x9e37_79b9) ^ at.wrapping_mul(0x85eb_ca6b);
    values[((x ^ x >> 13).wrapping_mul(0xc2b2_ae35) >> 16) as usize % values.len()]
}

fn world(entry: u32, v: u32) -> Vec<u8> {
    let mut heap = vec![0x5a; HEAP_LEN as usize];
    let mut put = |at: u32, value: u32| {
        let at = (at - HEAP) as usize;
        heap[at..at + 4].copy_from_slice(&value.to_le_bytes());
    };
    let some = |at: u32, values: &[u32]| pick(v, at, values);
    put(VIEW, some(1, &[1, 2, 3, 4]) << 16);
    put(VIEW + 4, some(2, &[0, 0x0101, 0x0001, 0x0100]));
    put(VIEW + 8, WORLD);
    put(VIEW + 0xc, PEERS);
    put(VIEW + 0x10, v % 4);
    put(VIEW + 0x20, 3);
    put(VIEW + 0x24, some(3, &[NONE, 5]));
    put(VIEW + 0x28, some(4, &[0, 0, 2]));
    put(VIEW + 0x88, some(5, &[0, 0, 1]));
    put(VIEW + 0x8c, some(6, &[0, 1000]));
    put(VIEW + 0x94, some(7, &[0, OWNER]));
    put(VIEW + 0xac, some(8, &[0, 3, NONE]));
    if entry == BLOCK && v == 65 {
        // Already blocked for more than two seconds on a healthy view.
        put(VIEW + 0x28, 0);
        put(VIEW + 0x88, 1);
        put(VIEW + 0x8c, 1000);
    }
    put(PEERS + 4, DB - 0x2098);
    put(
        WORLD + 0x38,
        some(9, &[0, 0x0000_0100, 0x0001_0000, 0x0001_0100]),
    );
    put(WORLD + 0x5078, some(10, &[0, 0x0100]));
    put(WORLD + 0x6064, some(11, &[0, 1]));
    put(DB + 0x10, DEFINITION);
    for i in 0..4 {
        put(DB + 0x14 + 0x20 * i + 4, 0);
    }
    put(DEFINITION + 4, DEFINITION + 0x80);
    put(DEFINITION + 0x80, VTABLE);
    put(VTABLE + 0x18, SLOT);
    if entry == ESTABLISHMENT {
        // The same base as the world state: an owner and its two flags.
        put(WORLD, OWNER);
        put(OWNER, some(12, &[1, 2, 3, 4]) << 16);
        put(WORLD + 4, some(13, &[0, 0x0101_0100]));
    }
    heap
}

fn arguments(entry: u32, v: u32, cpu: &mut CpuAbi) -> Vec<u32> {
    let bit = (v & 1) as u8;
    match entry {
        INITIALIZE => {
            cpu.eax = VIEW;
            cpu.edx = OWNER;
            return vec![7, pick(v, 20, &[1, 2, 3, 4]), WORLD, 9];
        }
        DETACH => cpu.edi = VIEW,
        BACKLOGGED => cpu.ecx = VIEW,
        UPDATE | JOIN_FINISHED => cpu.eax = VIEW,
        BLOCK => {
            cpu.esi = VIEW;
            set_low8(&mut cpu.ebx, bit);
        }
        KILL => {
            cpu.esi = VIEW;
            return vec![0xb];
        }
        DEALLOCATED => return vec![pick(v, 21, &[OWNER, WORLD]), VIEW],
        JOIN_IN_PROGRESS => cpu.ebx = VIEW,
        _ => {
            cpu.edx = WORLD;
            set_low8(&mut cpu.eax, bit);
        }
    }
    Vec::new()
}

fn cleanup(resume: u32) -> u32 {
    match resume {
        0x08_5a03 | 0x08_5a21 | 0x08_61ab | 0x08_62d2 => 8,
        0x08_59c2 | 0x08_5a3b | 0x08_6b22 => 4,
        _ => 0,
    }
}

#[test]
fn establishment_stops_at_the_first_unmapped_word_in_either_direction() {
    for (flags, base, kind, pc, end) in [
        (0, HEAP + 0xfe4, 2, 0x86b6b, HEAP + 0x1000),
        (0x400, HEAP, 1, 0x86b84, HEAP - 4),
    ] {
        let mut mem = Guest::new();
        mem.map_zeroed(HEAP, 0x1000, Permissions::RW).unwrap();
        mem.map_zeroed(SP, 0x1000, Permissions::RW).unwrap();
        let mut cpu = CpuAbi {
            eax: 1,
            edx: base,
            esp: SP + 16,
            eflags: flags | 2,
            ..CpuAbi::default()
        };
        mem.write_bytes(HEAP, &[0x55; 4096], 1).unwrap();
        mem.set_u32(base, OWNER).unwrap();
        mem.set_u8(OWNER + 2, kind).unwrap();
        let fault = establishment(ESTABLISHMENT, &mut cpu, &mut mem).unwrap_err();
        assert_eq!((cpu.eip, fault.addr, cpu.edi), (pc, end, end));
        assert_eq!((cpu.ecx, cpu.esp), (0x1330 - 4, SP + 4));
        let start = if flags == 0 { base + 12 } else { base };
        assert_eq!(mem.read::<16>(start).unwrap(), [0; 16]);
    }
}

#[test]
fn the_table_covers_its_methods() {
    assert_eq!(METHODS.len(), 10);
    assert!(
        METHODS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 890);
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_retail_at_each_call_and_return() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP..HEAP + HEAP_LEN);
    let mut mem = Guest::new();
    for at in CODE {
        mem.map_zeroed(at, 0x1000, Permissions::RW).unwrap();
        let page = &image.ram.bytes[at as usize..at as usize + 0x1000];
        mem.write_bytes(at, page, 1).unwrap();
        mem.protect(at, Permissions::RX).unwrap();
    }
    mem.map_zeroed(GLOBALS, 0x1000, Permissions::RW).unwrap();
    mem.map_zeroed(HEAP, HEAP_LEN, Permissions::RW).unwrap();
    for method in METHODS {
        let entry = method.entry;
        let bytes = image.xbe.bytes_at(entry, method.len).unwrap();
        assert_eq!(fnv64(bytes), method.hash, "{entry:#x}");
        let mut reached = std::collections::BTreeSet::new();
        let variants = if entry == BLOCK { 66 } else { 64 };
        for v in 0..variants {
            let mut heap = world(entry, v);
            // DF only where the string fill reads it, over a reversible range.
            let direction = if entry == ESTABLISHMENT && v & 32 != 0 {
                0x400
            } else {
                0
            };
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                ebp: SP + 64,
                eax: 0x89ab_cdef,
                ecx: 0x7654_3210,
                edx: 0xfedc_ba98,
                ebx: 0x1357_9bdf,
                esi: 0x2468_ace0,
                edi: 0x0f1e_2d3c,
                xmm: [[0x55; 16]; 8],
                eflags: direction | if v & 2 == 0 { 2 } else { 0x8d7 },
                ..CpuAbi::default()
            };
            let stack = arguments(entry, v, &mut cpu);
            if direction != 0 {
                // The reverse fill walks down from `edx + 0Ch`.
                cpu.edx = WORLD + 0x6000;
                let owner = (cpu.edx - HEAP) as usize;
                heap[owner..owner + 4].copy_from_slice(&OWNER.to_le_bytes());
            }
            for (i, word) in [STOP].into_iter().chain(stack).enumerate() {
                let at = (SP - HEAP) as usize + 4 * i;
                heap[at..at + 4].copy_from_slice(&word.to_le_bytes());
            }
            let mut page = image.ram.bytes[GLOBALS as usize..GLOBALS as usize + 0x1000].to_vec();
            for (at, value) in [
                (FIXED_CLOCK, v >> 2 & 1),
                (FIXED_TIME, pick(v, 22, &[10, 5000])),
            ] {
                let at = (at - GLOBALS) as usize;
                page[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
            for (base, bytes) in [(GLOBALS, &page), (HEAP, &heap)] {
                assert!(ram.load(base, bytes));
                mem.write_bytes(base, bytes, 1).unwrap();
            }
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut pc = entry;
            let mut calls = 0;
            loop {
                let case = format!("{entry:#x} variant {v} at {pc:#x}");
                let transfer = (method.run)(pc, &mut cpu, &mut mem)
                    .unwrap_or_else(|e| panic!("{case} at {:#x}: {e:?}", cpu.eip));
                let target = transfer.target_pc;
                let expected = lifted::code::segment_with_tails(
                    &mut code,
                    &mut oracle,
                    &mut ram,
                    100_000,
                    &|t| t == SEND,
                )
                .unwrap_or_else(|e| panic!("{case}: {e}"));
                assert_eq!(transfer, expected, "{case}");
                cpu.eip = target;
                assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
                for (base, len) in [(GLOBALS, 0x1000), (HEAP, HEAP_LEN)] {
                    let retail = &ram.bytes[base as usize..(base + len) as usize];
                    crate::callback_abi::assert_memory(&mem, base, retail, &case);
                }
                if transfer == TransferAbi::ret(STOP) || transfer == TransferAbi::jump(target) {
                    break;
                }
                let resume = mem.u32(cpu.esp).unwrap();
                assert!(method.resumes.contains(&resume), "{case}");
                assert_eq!(transfer, TransferAbi::call(target, resume), "{case}");
                reached.insert(resume);
                calls += 1;
                assert!(calls < 16, "{case}: no return");
                cpu.eax = match resume {
                    0x08_6afd if calls < 5 => 0x7000_0000 | calls & 3,
                    0x08_6afd => NONE,
                    0x08_618f if v == 65 => 9000,
                    0x08_6163 | 0x08_618f => pick(v, 23, &[100, 9000]),
                    _ => 0x5500 | pick(v, 24 + calls, &[0, 1]),
                };
                cpu.ecx = 0xdddd;
                cpu.edx = 0xeeee;
                cpu.eflags = direction | 0x246;
                cpu.esp += 4 + cleanup(resume);
                cpu.eip = resume;
                oracle = lifted::cpu::to_interp(&cpu);
                pc = resume;
            }
        }
        assert_eq!(
            reached,
            method.resumes.iter().copied().collect(),
            "{entry:#x}: every call"
        );
    }
}
