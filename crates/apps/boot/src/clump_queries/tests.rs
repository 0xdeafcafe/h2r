use super::*;
use runtime::guest::Permissions;

const HEAP: u32 = 0x60_0000;
const HEAP_LEN: u32 = 0x1_0000;
const CLUMP_RECORDS: u32 = HEAP + 0x1000;
const PROP_RECORDS: u32 = HEAP + 0x2000;
const REF_RECORDS: u32 = HEAP + 0x3000;
const ACTOR_RECORDS: u32 = HEAP + 0x4000;
const HEADERS: u32 = HEAP + 0x7000;
const OBJECT: u32 = HEAP + 0x7100;
const BLOCK: u32 = HEAP + 0x8000;
const SP: u32 = HEAP + 0x9000;
const STOP: u32 = 0xff00_aa00;
/// The image pages that hold the globals and constants.
const PAGES: [u32; 6] = [
    0x44_a000, 0x45_d000, 0x4e_0000, 0x4f_5000, 0x50_2000, 0x51_0000,
];
const VARIANTS: u32 = 256;

/// The handle of record 1 or 2.
fn handle(n: u32) -> u32 {
    0xabcd_0000 | n
}

/// A handle or none.
fn link(on: bool, n: u32) -> u32 {
    if on { handle(n) } else { NONE }
}

/// The heap one case starts from and the globals that point into it. Each bit
/// of `v` moves a branch.
fn world(v: u32) -> (Vec<u8>, Vec<(u32, u32)>) {
    let mut heap = vec![0u8; HEAP_LEN as usize];
    let bit = |n: u32| v & (1 << n) != 0;
    let mut put = |at: u32, bytes: &[u8]| {
        let at = (at - HEAP) as usize;
        heap[at..at + bytes.len()].copy_from_slice(bytes);
    };
    for (i, records) in [
        CLUMP_RECORDS,
        PROP_RECORDS,
        REF_RECORDS,
        ACTOR_RECORDS,
        HEADERS,
    ]
    .into_iter()
    .enumerate()
    {
        put(HEAP + 0x100 * i as u32 + 0x44, &records.to_le_bytes());
    }
    // Game time: 1/30 s ticks.
    put(HEAP + 0x504, &(1.0f32 / 30.0).to_le_bytes());
    put(HEAP + 0x508, &1000u32.to_le_bytes());

    let clump = CLUMP_RECORDS + 0x50;
    put(clump + 0x10, &[u8::from(bit(0)), 0]);
    put(clump + 0x14, &link(bit(1), 1).to_le_bytes());
    put(clump + 0x18, &link(bit(2), 1).to_le_bytes());
    put(clump + 0x1c, &[u8::from(bit(0))]);
    for n in 1..3 {
        let actor = ACTOR_RECORDS + ACTOR_STRIDE * n;
        put(actor + 9, &[u8::from(bit(2 + n))]);
        put(actor + 0x58, &link(bit(5), n).to_le_bytes());
        put(actor + 0x80, &link(n == 1 && bit(6), 2).to_le_bytes());

        let prop = PROP_RECORDS + PROP_STRIDE * n;
        for i in 0..PROP_STRIDE {
            put(prop + i, &[(i as u8).wrapping_mul(7).wrapping_add(n as u8)]);
        }
        put(prop + 4, &[if bit(7) { 2 } else { 0 }, 0]);
        put(prop + 8, &link(true, n).to_le_bytes());
        put(prop + 0x14, &link(n == 1 && bit(6), 2).to_le_bytes());
        put(prop + 0x18, &link(bit(5), n).to_le_bytes());
        put(prop + 0x1c, &0x5555_0000u32.to_le_bytes());
        put(prop + 0x22, &[u8::from(bit(3))]);

        let r = REF_RECORDS + REF_STRIDE * n;
        put(r + 4, &(0x1000 + n).to_le_bytes());
        put(r + 8, &handle(1).to_le_bytes());
        put(r + 0x24, &[(v >> (n + 2) & 3) as u8, 0]);
        put(r + 0x2c, &link(n == 1 && bit(6), 2).to_le_bytes());
        put(r + 0x34, &link(n == 1 && bit(6), 2).to_le_bytes());
        put(r + 0x38, &link(n == 2 || bit(7), 3 - n).to_le_bytes());

        put(HEADERS + 12 * n + 8, &OBJECT.to_le_bytes());
    }
    // An object no prop names, for the squad match.
    put(HEADERS + 12 * 3 + 8, &OBJECT.to_le_bytes());
    put(OBJECT + 0xaa, &[if bit(4) { 0xc } else { 1 }]);
    put(OBJECT + 0x134, &u32::from(bit(2) && bit(4)).to_le_bytes());
    put(OBJECT + 0x13a, &0x40u16.to_le_bytes());
    put(OBJECT + 0x44, &0x5555_0000u32.to_le_bytes());

    // The entry `26b6b0` reads: zero, a number, a subnormal or a NaN.
    let value: [u32; 7] = [
        0,
        0x3f80_0000,
        0x8000_0000,
        1,
        0xbf80_0000,
        0x7fc0_0000,
        0x7f80_0001,
    ];
    put(BLOCK + 8, &value[v as usize % value.len()].to_le_bytes());
    put(BLOCK + 0x20, &link(bit(1), 1).to_le_bytes());
    put(BLOCK + 0x24, &link(bit(5), 1).to_le_bytes());

    let globals = [
        (CLUMPS, HEAP),
        (PROPS, HEAP + 0x100),
        (REFS, HEAP + 0x200),
        (ACTORS, HEAP + 0x300),
        (OBJECTS, HEAP + 0x400),
        (GAME_TIME, HEAP + 0x500),
    ];
    (heap, globals.to_vec())
}

/// The registers and stack arguments a method is called with.
fn arguments(entry: u32, v: u32, cpu: &mut CpuAbi) -> [u32; 3] {
    let mut stack = [0x1111, 0x2222, 0x3333];
    let n = 1 + (v >> 8 & 1);
    match entry {
        0x26_94d0 => (cpu.eax, cpu.edx) = (handle(1), handle(n)),
        0x26_a7d0 => {
            cpu.eax = PROP_RECORDS + PROP_STRIDE;
            cpu.edx = PROP_RECORDS + 2 * PROP_STRIDE;
        }
        0x26_a960 => {
            cpu.eax = CLUMP_RECORDS + 0x50;
            stack[0] = handle(1);
        }
        0x26_ac60 => cpu.ecx = REF_RECORDS + REF_STRIDE * n,
        0x26_add0 => cpu.ecx = handle(n),
        0x26_b120 => (cpu.eax, cpu.edi) = (handle(1), handle(if v & 1 == 0 { n } else { 3 })),
        0x26_b6b0 => stack[2] = BLOCK,
        0x26_b770 => cpu.eax = link(v & 1 != 0, 1),
        0x26_b8a0 => (cpu.ecx, cpu.ebx) = (handle(1), 0x1000 + n),
        0x26_bda0 => (cpu.eax, stack[0]) = (handle(1), BLOCK),
        0x26_be00 => (cpu.eax, stack[0]) = (handle(1), BLOCK),
        0x26_be30 => cpu.edx = BLOCK + 0x20,
        _ => cpu.eax = handle(1),
    }
    stack
}

#[test]
fn the_table_is_sorted() {
    assert!(
        METHODS
            .windows(2)
            .all(|m| m[0].entry + m[0].len as u32 <= m[1].entry)
    );
    assert_eq!(entries().count(), 16);
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 1469);
}

// Both stop at every call, compare the whole state there, then take the same
// effects from a stand-in callee.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_retail_at_each_call_and_return() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    ram.bytes.resize((HEAP + HEAP_LEN) as usize, 0);
    let mut mem = Guest::new();
    for at in PAGES {
        mem.map_zeroed(at, 0x1000, Permissions::RW).unwrap();
    }
    mem.map_zeroed(HEAP, HEAP_LEN, Permissions::RW).unwrap();
    for method in METHODS {
        let entry = method.entry;
        let bytes = image.xbe.bytes_at(entry, method.len).unwrap();
        assert_eq!(fnv1a(bytes), method.hash, "{entry:#x}");
        for v in 0..VARIANTS * 2 {
            let (mut heap, globals) = world(v);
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
                eflags: if v & 1 == 0 { 2 } else { 0x8d7 },
                ..CpuAbi::default()
            };
            let stack = arguments(entry, v, &mut cpu);
            for (i, word) in [STOP].into_iter().chain(stack).enumerate() {
                let at = (SP - HEAP) as usize + 4 * i;
                heap[at..at + 4].copy_from_slice(&word.to_le_bytes());
            }
            for at in PAGES {
                let mut page = image.ram.bytes[at as usize..at as usize + 0x1000].to_vec();
                for &(global, value) in &globals {
                    if global >= at && global < at + 0x1000 {
                        let from = (global - at) as usize;
                        page[from..from + 4].copy_from_slice(&value.to_le_bytes());
                    }
                }
                assert!(ram.load(at, &page));
                write(&mut mem, at, &page);
            }
            assert!(ram.load(HEAP, &heap));
            write(&mut mem, HEAP, &heap);
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut pc = entry;
            let mut calls = 0;
            loop {
                let case = format!("{entry:#x} variant {v} at {pc:#x}");
                let transfer = (method.run)(pc, &mut cpu, &mut mem).unwrap();
                let target = transfer.target_pc;
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 512, |c| c.eip == target)
                    .unwrap();
                cpu.eip = target;
                assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
                crate::callback_abi::assert_memory(&mem, HEAP, &ram.bytes[HEAP as usize..], &case);
                if transfer == TransferAbi::ret(STOP) {
                    break;
                }
                // The stand-in callee: a new handle, then none.
                let resume = mem.u32(cpu.esp).unwrap();
                assert!(method.resumes.contains(&resume), "{case}");
                assert_eq!(transfer, TransferAbi::call(target, resume), "{case}");
                calls += 1;
                assert!(calls < 8, "{case}");
                if target == DATUM_NEW {
                    cpu.eax = link(v & 2 != 0, 2);
                } else if target == NEW_REF {
                    cpu.eax = link(v & 4 == 0, calls.min(2));
                    cpu.ecx = 0xdddd;
                } else {
                    cpu.eax = 0xcccc;
                    cpu.ecx = 0xdddd;
                    cpu.edx = 0xeeee;
                }
                cpu.eflags = 0x246;
                cpu.esp += 4;
                cpu.eip = resume;
                oracle = lifted::cpu::to_interp(&cpu);
                pc = resume;
            }
        }
    }
}

fn write(mem: &mut Guest, base: u32, bytes: &[u8]) {
    mem.write_bytes(base, bytes, 1).unwrap();
}

#[test]
fn a_cyclic_actor_chain_faults_instead_of_hanging() {
    const CLUMP: u32 = HEAP + 0x1000;
    const ACTOR: u32 = HEAP + 0x2000;
    let mut mem = Guest::new();
    for at in [ACTORS & !0xfff, CLUMPS & !0xfff] {
        mem.map_zeroed(at, 0x1000, Permissions::RW).unwrap();
    }
    mem.map_zeroed(HEAP, 0x4000, Permissions::RW).unwrap();
    for (at, value) in [
        (CLUMPS, HEAP),
        (HEAP + 0x44, CLUMP),
        (ACTORS, HEAP + 0x100),
        (HEAP + 0x144, ACTOR),
        // Clump 0 is active; actor 0 is not, and follows itself.
        (CLUMP + 0x18, 0),
        (ACTOR + 0x80, 0),
    ] {
        mem.set_u32(at, value).unwrap();
    }
    mem.set_u8(CLUMP + 0x1c, 1).unwrap();
    let mut cpu = CpuAbi {
        eax: 0,
        esp: HEAP + 0x800,
        ..CpuAbi::default()
    };
    let fault = update_activation(0x26_87a0, &mut cpu, &mut mem).unwrap_err();
    assert_eq!(fault.reason, FaultReason::InvalidOperation);
    assert_eq!(fault.addr, ACTOR + 0x80);
}
