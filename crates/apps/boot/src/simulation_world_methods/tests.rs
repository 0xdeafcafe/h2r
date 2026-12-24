use super::*;
use runtime::guest::Permissions;

const HEAP: u32 = 0x60_0000;
const HEAP_LEN: u32 = 0x1_6000;
const WORLD: u32 = HEAP;
const SESSION: u32 = HEAP + 0x1400;
const DB: u32 = HEAP + 0x1500;
const DEFINITIONS: u32 = HEAP + 0x1700;
const DEFINITION: u32 = HEAP + 0x1800;
const VTABLE: u32 = HEAP + 0x1900;
const VIEWS: u32 = HEAP + 0x2000;
/// The view's action buffer, reached as `[view+8] + 5098h`.
const ACTIONS: u32 = HEAP + 0x3000;
const INPUT: u32 = HEAP + 0x4000;
const OUTPUT: u32 = HEAP + 0x5400;
const ALLOCATOR_AT: u32 = HEAP + 0x6300;
const OBJECT: u32 = HEAP + 0x6340;
const OBJECT_VTABLE: u32 = HEAP + 0x6380;
const QUEUE: u32 = HEAP + 0x6500;
const UPDATE: u32 = HEAP + 0x8000;
const BLOCK: u32 = HEAP + 0xd000;
const PREVIOUS: u32 = HEAP + 0x1_3800 - 0x4048;
const BUFFER: u32 = HEAP + 0x1_2000;
const RECORD: u32 = HEAP + 0x1_3000;
const STATE: u32 = HEAP + 0x1_3400;
const SP: u32 = HEAP + 0x1_5000;
const STOP: u32 = 0xff00_aa00;
/// Virtual methods: never mapped, the oracle stops before fetching them.
const SLOTS: u32 = 0x00f0_0000;
/// The code page holding both jump tables.
const TABLES: u32 = 0x06_9000;
const PAGES: [u32; 4] = [0x4c_e000, 0x4c_f000, 0x4d_8000, 0x51_0000];
const VARIANTS: u32 = 240;

fn noise(v: u32, at: u32) -> u32 {
    let mut x = v.wrapping_mul(0x9e37_79b9) ^ at.wrapping_mul(0x85eb_ca6b);
    x ^= x >> 13;
    x = x.wrapping_mul(0xc2b2_ae35);
    x ^ x >> 16
}

fn pick(v: u32, at: u32, values: &[u32]) -> u32 {
    values[(noise(v, at) % values.len() as u32) as usize]
}

fn view(i: u32) -> u32 {
    VIEWS + 0x100 * (i % 4)
}

/// The heap one case starts from: small values and nones, then the records
/// and the pointers that join them.
fn world(v: u32) -> Vec<u8> {
    let mut heap = vec![0u8; HEAP_LEN as usize];
    for (i, word) in heap.chunks_exact_mut(4).enumerate() {
        let value = pick(v, i as u32, &[0, 1, NONE, 0x0101_0101, 3, 5]);
        word.copy_from_slice(&value.to_le_bytes());
    }
    let mut put = |at: u32, value: u32| {
        let at = (at - HEAP) as usize;
        heap[at..at + 4].copy_from_slice(&value.to_le_bytes());
    };
    let some = |at: u32, values: &[u32]| pick(v, 0x9000_0000 | at, values);

    put(WORLD, SESSION);
    put(SESSION + 0x1c, some(1, &[0, 0xffff, 0x8421, 0x13]));
    put(WORLD + 8, 1 + v % 5);
    put(WORLD + 0x14, v % 16);
    put(WORLD + 0x18, [0, 1, 2, 3, 4, 5, 6][(v % 7) as usize]);
    put(WORLD + 0x1c, some(2, &[0, 500, 2000]));
    put(WORLD + 0x20, some(3, &[0, 0xffff, 0x5555]));
    put(WORLD + 0x24, some(4, &[0, 1, 1, 1]));
    put(WORLD + 0x28, some(5, &[0, 0x40, 0x100]));
    put(WORLD + 0x30, some(6, &[0, 2, 9]));
    put(WORLD + 0x34, some(7, &[0, 500, 2000]));
    put(WORLD + 0x38, some(8, &[0, 9]));
    let consumed = some(9, &[0, 4]);
    put(WORLD + 0x120c, consumed);
    put(
        WORLD + 0x1210,
        consumed.wrapping_add(some(10, &[NONE, 0, 2, 5])),
    );
    let expected = some(11, &[NONE, 0, 4, 0x3_fff0]);
    put(WORLD + 0x1200, expected);
    // A write near the limit still lands in the buffer.
    let base = if expected == 0x3_fff0 {
        BUFFER.wrapping_sub(expected)
    } else {
        BUFFER
    };
    put(WORLD + 0x1204, some(12, &[0, base, base]));

    for i in 0..4 {
        let at = view(i);
        put(at + 8, ACTIONS.wrapping_sub(0x5098));
        put(at + 0x28, some(20 + i, &[0, 0, 1]));
        put(at + 0x2c, some(30 + i, &[0, 1, 2, 5]));
        put(at + 0x34, some(40 + i, &[1, 2]));
        put(at + 0x3c, some(50 + i, &[NONE, 7]));
        put(at + 0x74, some(60 + i, &[0, 0x0000_0100]));
        put(at + 0x78, some(70 + i, &[0, 0, 1]));
        put(at + 0x84, some(80 + i, &[0, 0x30, 0x100, NONE]));
    }
    put(ACTIONS + 0x71c, some(90, &[0, 0xffff, 0x8421]));

    for i in 0..16 {
        let player = INPUT + 0x7c + 0x88 * i;
        put(player, if some(100 + i, &[0, 1]) == 0 { NONE } else { i });
        put(player + 8, some(120 + i, &[4, 4, 1]));
        let actor = INPUT + 0x8fc + 0x90 * i;
        put(actor, some(140 + i, &[NONE, i]));
    }

    put(DB + 0x10, DEFINITIONS);
    for i in 0..8 {
        let entry = DB + 0x14 + 0x20 * i;
        put(entry + 4, i % 3);
        put(entry + 0x18, some(200 + i, &[0, 1, 4, 7, 32]));
        put(entry + 0x1c, STATE + 0x100 + 0x40 * i);
    }
    for i in 0..3 {
        put(DEFINITIONS + 4 + 4 * i, DEFINITION);
    }
    put(DEFINITION, VTABLE);
    for i in 0..32 {
        put(VTABLE + 4 * i, SLOTS + 0x100 * i);
        put(OBJECT_VTABLE + 4 * i, SLOTS + 0x8000 + 0x100 * i);
    }
    put(ALLOCATOR_AT, OBJECT);
    put(OBJECT, OBJECT_VTABLE);
    put(QUEUE + 0x1214, some(210, &[0, 3]));
    put(QUEUE + 0x121c, some(211, &[0, PREVIOUS]));
    put(RECORD + 4, STATE);
    heap
}

fn globals(v: u32) -> [(u32, u32); 7] {
    [
        (ESTABLISH_TIMEOUT, 1000),
        (RETRY_LIMIT, 5),
        (RETRY_TIMEOUT, 800),
        (ACKNOWLEDGE, v >> 2 & 1),
        (ALLOCATOR, ALLOCATOR_AT),
        (FIXED_CLOCK, v >> 3 & 1),
        (FIXED_TIME, pick(v, 0xa000_0000, &[100, 1200, 4000])),
    ]
}

/// The registers and stack arguments a method is called with.
fn arguments(entry: u32, v: u32, cpu: &mut CpuAbi) -> Vec<u32> {
    let some = |at: u32, values: &[u32]| pick(v, 0xb000_0000 | at, values);
    let handle = 0xabc0_0000 | v % 8;
    match entry {
        BUILD_ACTIONS => return vec![INPUT, OUTPUT],
        TIME_AVAILABLE => {
            cpu.ecx = WORLD;
            cpu.edx = RECORD;
        }
        IMMEDIATE_UPDATE => {
            cpu.esi = WORLD;
            set_low8(&mut cpu.eax, u8::from(v % 8 != 0));
        }
        ESTABLISHING_VIEW => {
            cpu.ecx = view(v);
            cpu.edx = WORLD;
        }
        WRITE_COMPRESSED => {
            cpu.edx = WORLD;
            cpu.eax = some(1, &[0, 4, NONE, 0x3_fff0]);
            return vec![some(2, &[0, 1, 7, 64, NONE]), STATE];
        }
        QUEUE_UPDATE => return vec![QUEUE, UPDATE],
        ESTABLISHMENT => {
            cpu.ecx = WORLD;
            set_low8(&mut cpu.eax, u8::from(v % 8 != 0));
            return vec![some(3, &[view(v % 4), view(v + 1)])];
        }
        ACTIVATION => {
            cpu.eax = WORLD;
            set_low8(&mut cpu.ecx, u8::from(v % 8 != 0));
            return vec![some(4, &[view(v % 4), view(v + 1)])];
        }
        CREATION_DESCRIPTION => {
            cpu.ecx = DB;
            return vec![handle, 0x11, 0x22, 0x33];
        }
        PROCESS_CREATION => {
            cpu.ecx = DB;
            return vec![handle, v % 3, v % 4, 0x44, RECORD];
        }
        PROCESS_UPDATE => {
            cpu.ecx = DB;
            return vec![handle, 0x55, 0, RECORD];
        }
        UPDATE_MASK => {
            cpu.ecx = DB;
            return vec![handle];
        }
        _ => cpu.eax = WORLD,
    }
    Vec::new()
}

/// The bytes each call's callee pops.
fn popped(resume: u32) -> u32 {
    match resume {
        0x06_913c | 0x06_9efb | 0x06_a2c4 | 0x06_a2d4 => 8,
        0x06_921f | 0x06_abad | 0x06_abc7 => 12,
        0x08_a5b2 | 0x08_ac8f | 0x08_ae32 | 0x08_ae5a => 16,
        0x08_a9aa => 24,
        0x06_8f91 | 0x06_8ff1 | 0x06_900f | 0x06_902a | 0x06_9188 | 0x06_97cb | 0x06_97f9
        | 0x06_9842 | 0x06_986e | 0x06_9c62 | 0x06_9c76 | 0x06_9d7b | 0x06_9dc5 | 0x06_9edd
        | 0x06_9f04 | 0x06_9f3d | 0x06_a00d | 0x06_abb9 | 0x06_b0c1 | 0x06_b0e5 | 0x06_b0fc
        | 0x06_b13b => 4,
        _ => 0,
    }
}

/// A stand-in callee's answer in EAX and the words it writes.
fn answer(resume: u32, v: u32, calls: u32, esp: u32, mem: &Guest) -> (u32, Vec<(u32, u32)>) {
    let bit = noise(v, 0xc000_0000 | calls) & 1;
    let out = || mem.u32(esp + 4).unwrap();
    let maybe = |value| if bit == 0 { 0 } else { value };
    match resume {
        // Iterator loops.
        0x06_900f | 0x06_902a | 0x06_97cb | 0x06_97f9 | 0x06_9842 | 0x06_986e | 0x06_9d7b
        | 0x06_9dc5 => (
            u32::from(calls % 5 != 0 && calls < 40),
            vec![(out(), view(calls + v))],
        ),
        // The first view only.
        0x06_9edd | 0x06_9f3d | 0x06_a00d | 0x06_b0c1 | 0x06_b13b => {
            (bit, vec![(out(), maybe(view(v)))])
        }
        0x06_9188 | 0x06_9cdd => (maybe(view(calls)), Vec::new()),
        // Pumping ends: the queue drains, or stops running.
        0x06_9388 => {
            let consumed = mem.u32(WORLD + 0x120c).unwrap().wrapping_add(1);
            let mut writes = vec![(WORLD + 0x120c, consumed)];
            if calls >= 6 {
                writes.push((WORLD + 0x24, 0));
            }
            (0x1234, writes)
        }
        0x06_9370 => (u32::from(calls < 4), Vec::new()),
        0x06_9cb2 | 0x06_9f71 | 0x06_9fac => (pick(v, 0xd000_0000, &[100, 1200, 4000]), Vec::new()),
        0x06_abad => (if v & 1 == 0 { BLOCK } else { 0 }, Vec::new()),
        0x06_abc7 => (if v & 2 == 0 { BLOCK } else { 0 }, Vec::new()),
        0x08_ae01 => ([0, 3, 4, 17, 64][(v % 5) as usize], Vec::new()),
        0x08_ae39 => ([0, 1, 2, 5, 31][(v / 5 % 5) as usize], Vec::new()),
        _ => (0x5500 | bit, Vec::new()),
    }
}

#[test]
fn the_table_covers_its_methods() {
    assert_eq!(METHODS.len(), 21);
    assert!(
        METHODS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 2664);
    for m in METHODS {
        assert!(
            m.resumes
                .iter()
                .all(|&pc| pc > m.entry && pc < m.entry + m.len as u32),
            "{:#x}",
            m.entry
        );
    }
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

#[test]
fn a_queued_action_is_checked_before_the_next_player() {
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP, HEAP_LEN, Permissions::RW).unwrap();
    mem.set_u32(VIEWS + 8, ACTIONS.wrapping_sub(0x5098))
        .unwrap();
    mem.set_u32(ACTIONS + 0x71c, 1).unwrap();
    let mut cpu = CpuAbi {
        eax: VIEWS,
        ebp: INPUT + 0x84,
        esp: SP,
        ..CpuAbi::default()
    };
    assert_eq!(
        build_actions(0x06_9188, &mut cpu, &mut mem).unwrap(),
        TransferAbi::call(ACTION_PENDING, 0x06_91d3)
    );
    assert_eq!(mem.u32(ACTIONS + 0x71c).unwrap(), 0);
}

// Run each method and retail to every call and transfer, compare, then let
// both take the same effects from a stand-in callee.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_retail_at_each_call_and_return() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP..HEAP + HEAP_LEN);
    let mut mem = Guest::new();
    // The switches read their tables from the code page.
    mem.map_zeroed(TABLES, 0x1000, Permissions::RW).unwrap();
    let tables = TABLES as usize..TABLES as usize + 0x1000;
    write(&mut mem, TABLES, &image.ram.bytes[tables]);
    mem.protect(TABLES, Permissions::RX).unwrap();
    for at in PAGES {
        mem.map_zeroed(at, 0x1000, Permissions::RW).unwrap();
    }
    mem.map_zeroed(HEAP, HEAP_LEN, Permissions::RW).unwrap();
    for method in METHODS {
        let entry = method.entry;
        let bytes = image.xbe.bytes_at(entry, method.len).unwrap();
        assert_eq!(fnv64(bytes), method.hash, "{entry:#x}");
        let mut reached = std::collections::BTreeSet::new();
        for v in 0..VARIANTS {
            let mut heap = world(v);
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
                for (global, value) in globals(v) {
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
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 200_000, |c| {
                    c.eip == target
                })
                .unwrap_or_else(|e| panic!("{case}: {e}"));
                cpu.eip = target;
                assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
                for (base, len) in PAGES
                    .map(|at| (at, 0x1000))
                    .into_iter()
                    .chain([(HEAP, HEAP_LEN)])
                {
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
                assert!(calls < 128, "{case}: no return");
                // The stand-in callee.
                let (eax, writes) = answer(resume, v, calls, cpu.esp, &mem);
                for (at, value) in writes {
                    mem.set_u32(at, value).unwrap();
                    assert!(ram.load(at, &value.to_le_bytes()));
                }
                cpu.eax = eax;
                cpu.ecx = 0xdddd;
                cpu.edx = 0xeeee;
                cpu.eflags = 0x246 | (v >> 1 & 1);
                cpu.esp += 4 + popped(resume);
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

fn write(mem: &mut Guest, base: u32, bytes: &[u8]) {
    mem.write_bytes(base, bytes, 1).unwrap();
}
