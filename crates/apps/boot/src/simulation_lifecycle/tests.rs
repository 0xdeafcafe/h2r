use super::*;
use runtime::guest::Permissions;

const HEAP: u32 = 0x60_0000;
const HEAP_LEN: u32 = 0x1_a000;
const WORLD: u32 = HEAP;
const DB: u32 = HEAP + 0x2000;
/// The queued updates, and the views' channel object over them.
const UPDATES: u32 = HEAP + 0xd000;
const VIEWS: u32 = HEAP + 0x1_6000;
const OPTIONS: u32 = HEAP + 0x1_6400;
const POOL: u32 = HEAP + 0x1_6500;
const BITS: u32 = HEAP + 0x1_6580;
const RECORDS: u32 = HEAP + 0x1_6600;
const ENGINE_AT: u32 = HEAP + 0x1_7000;
const HOLDER: u32 = HEAP + 0x1_7d00;
const HEAP_OBJECT: u32 = HEAP + 0x1_7d40;
const HEAP_VTABLE: u32 = HEAP + 0x1_7d80;
const ID: u32 = HEAP + 0x1_7e00;
/// Out pointers, handles and types.
const BLOCK: u32 = HEAP + 0x1_7e40;
const BUFFER: u32 = HEAP + 0x1_7f00;
const SESSION: u32 = HEAP + 0x1_7f80;
const SP: u32 = HEAP + 0x1_9000;
const STOP: u32 = 0xff00_aa00;
/// Stand-in addresses for the vtable slots and read hooks.
const SLOTS: u32 = 0x00f0_0000;
/// The image pages that hold the globals.
const PAGES: [u32; 8] = [
    0x46_e000, 0x4c_f000, 0x4d_8000, 0x4e_6000, 0x4e_8000, 0x4e_9000, 0x51_0000, 0x55_e000,
];
const VARIANTS: u32 = 128;

/// A repeatable word for `(v, at)`.
fn noise(v: u32, at: u32) -> u32 {
    let mut x = u64::from(v) << 32 | u64::from(at);
    x = x.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x ^= x >> 29;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (x >> 32) as u32
}

fn pick(v: u32, n: u32) -> u32 {
    noise(v, 0x9000_0000 | n)
}

/// The heap one case starts from: small values and nones, then the pointers
/// that join them.
fn world(v: u32) -> Vec<u8> {
    let mut heap = vec![0u8; HEAP_LEN as usize];
    for (i, word) in heap[..(SP - HEAP) as usize - 0x1000]
        .chunks_exact_mut(4)
        .enumerate()
    {
        let choice = noise(v, i as u32);
        let value = [0, 1, NONE, 0x0101_0101, 3, 5][(choice % 6) as usize];
        word.copy_from_slice(&value.to_le_bytes());
    }
    let mut put = |at: u32, bytes: &[u8]| {
        let at = (at - HEAP) as usize;
        heap[at..at + bytes.len()].copy_from_slice(bytes);
    };
    let word = |value: u32| value.to_le_bytes();
    let pick = |n| pick(v, n);

    put(WORLD, &word(SESSION));
    put(WORLD + 4, &word(DB));
    put(WORLD + 8, &word(pick(1) % 6));
    put(WORLD + 0x18, &word(pick(2) % 8));
    put(WORLD + 0x24, &[(pick(3) & 1) as u8]);
    put(WORLD + 0x1200, &word([NONE, 4][(pick(4) & 1) as usize]));
    let queued = [0, UPDATES][(pick(5) & 1) as usize];
    put(WORLD + 0x1218, &word(queued));
    let next = [0, UPDATES + 0x404c][(pick(6) & 1) as usize];
    put(UPDATES + 0x4048, &word(next));
    put(UPDATES + 0x404c + 0x4048, &word(0));
    put(WORLD + 0x3c, &word(pick(7) % 4));
    for slot in 0..4 {
        put(WORLD + 0x40 + 4 * slot, &word(VIEWS + 0x100 * slot));
    }
    for i in 0..4 {
        let view = VIEWS + 0x100 * i;
        let n = 10 * (i + 1);
        put(view + 2, &[(pick(n) % 2) as u8, 0]);
        let channel = [0, UPDATES][(pick(n + 1) & 1) as usize];
        put(view + 8, &word(channel));
        put(view + 0xc, &word(pick(n + 2) & 1));
        put(view + 0x14, &[1, 0, 2, 0, 3, 0]);
        if pick(n + 3) & 1 != 0 {
            let word_at = 2 * (pick(n + 4) % 3);
            put(view + 0x14 + word_at, &[9, 9]);
        }
        put(view + 0x1c, &word(pick(n + 5) % 3));
        put(view + 0x24, &word([NONE, 4][(pick(n + 6) & 1) as usize]));
        put(view + 0x3c, &word(pick(n + 7) % 3));
        let record = RECORDS + 0x21c * i;
        put(record + 2, &[(pick(n + 8) & 2) as u8]);
        let controller = [0xffff_u16, i as u16][(pick(n + 9) & 1) as usize];
        put(record + 0x28, &controller.to_le_bytes());
    }
    put(ID, &[1, 0, 2, 0, 3, 0]);
    put(OPTIONS + 0xc, &[(v % 5) as u8 + 1]);
    put(POOL + 0x24, &word(0x21c));
    put(POOL + 0x38, &word(pick(60) % 5));
    put(POOL + 0x44, &word(RECORDS));
    put(POOL + 0x48, &word(BITS));
    put(BITS, &word(pick(61) & 0xf));
    put(ENGINE_AT + 0xc14, &word(pick(62) % 4));
    put(DB + 0xa0b8, &word(BLOCK + 0x80));
    put(DB + 0x2098 + 0xc, &word(BLOCK + 0x90));
    put(HOLDER, &word(HEAP_OBJECT));
    put(HOLDER + 4, &word(9));
    put(HEAP_OBJECT, &word(HEAP_VTABLE));
    put(HEAP_VTABLE, &word(SLOTS));
    put(HEAP_VTABLE + 4, &word(SLOTS + 0x100));
    for i in 0..4 {
        put(BLOCK + 4 * i, &word(0x7000_0000 | (i * 257 + v % 16)));
        put(BLOCK + 0x20 + 4 * i, &word(pick(70 + i) % 0x40));
    }
    heap
}

/// The words the globals hold for one case.
fn globals(v: u32) -> Vec<(u32, u32)> {
    let mut words = vec![
        (ALLOCATOR, HOLDER),
        (VIEW_HEAP, 0x1111),
        (CHANNEL_HEAP, 0x2222),
        (FLUSHING, 0x0101),
        (LOAD_REQUEST, 0x3333),
        (GAME_OPTIONS, OPTIONS),
        (PLAYERS, POOL),
        (ENGINE, ENGINE_AT),
        (FIXED_TIME_SET, pick(v, 80) & 1),
        (FIXED_TIME, 0x1234),
        (GAME_LOADED, pick(v, 81) & 1),
    ];
    for i in 0..4 {
        words.push((NETGAME_TABLE + 4 * i, pick(v, 82) >> i & 1));
        words.push((READ_HOOKS + 4 * i, SLOTS + 0x200 + 0x100 * i));
    }
    words
}

/// The registers and stack arguments a method is called with.
fn arguments(entry: u32, v: u32, cpu: &mut CpuAbi) -> [u32; 3] {
    let mut stack = [0x11, 0x22, 0x33];
    let small = pick(v, 90);
    match entry {
        INITIALIZE_WORLD => {
            (cpu.eax, cpu.ecx, cpu.edx) = (SESSION, DB, 0x4444);
            stack[0] = WORLD;
        }
        DESTROY_WORLD | REMOVE_VIEWS | RECREATE_PLAYERS | RESET_QUEUE => stack[0] = WORLD,
        CREATE_PLAYER => stack[..2].copy_from_slice(&[WORLD, 0xabcd_0000 | (v % 4)]),
        STATE_READ_BEGIN => stack[..2].copy_from_slice(&[WORLD, BLOCK]),
        STATE_WRITE_END | DISCONNECT | AUTHORITY_VIEW => cpu.edi = WORLD,
        CHANGE_STATE => (cpu.eax, cpu.esi) = (WORLD, small % 8),
        JOINING => (cpu.eax, stack[0]) = (WORLD, small),
        ACTIVE | RELINQUISH => cpu.esi = WORLD,
        HANDOFF | LEAVING | CLAIM => cpu.eax = WORLD,
        CLIENT_VIEW | VIEW_BY_CHANNEL => (cpu.eax, cpu.ebx) = (WORLD, small % 3),
        VIEW_BY_IDENTIFIER => (cpu.ebx, stack[0]) = (ID, WORLD),
        CREATE_COLLECTION => {
            cpu.eax = BLOCK;
            stack = [DB, small % 5, BLOCK + 0x20];
        }
        _ => {}
    }
    stack
}

/// The stack words popped by the callee of the call that resumes at `resume`.
fn popped(resume: u32) -> u32 {
    match resume {
        // The view iterator.
        0x06_93c7 | 0x06_9456 | 0x06_acd4 | 0x06_ad04 | 0x06_ad27 | 0x06_ad6a | 0x06_ada8
        | 0x06_ade4 | 0x06_ae07 => 1,
        // Methods of this table and the read hooks.
        0x06_8d57 | 0x06_b183 | 0x06_b213 | 0x06_b2c4 | 0x06_aebd | 0x06_af1b | 0x06_b00c
        | 0x06_ae9c | 0x06_afe8 | 0x06_ae6b | 0x06_afce | 0x06_b046 | 0x06_b028 | 0x06_a874 => 1,
        0x06_af26 | 0x08_a2c4 => 1,
        0x06_a7e2 | 0x08_a28a | 0x08_a2a6 => 2,
        // The heap's vtable.
        0x06_ab3c | 0x06_ab57 | 0x08_a39c | 0x08_a3b2 | 0x08_a3cf | 0x08_a3e5 => 2,
        0x06_9559 => 3,
        _ => 0,
    }
}

/// What the callee returns, and the words it writes.
fn answer(resume: u32, v: u32, calls: u32, esp: u32, mem: &Guest) -> (u32, Vec<(u32, u32)>) {
    let bit = |n: u32| pick(v, 100 + n) & 1;
    let stacked = |at| mem.u32(esp + at).unwrap();
    let buffer = |n| [0, BUFFER][bit(n) as usize];
    match resume {
        0x06_93c7 | 0x06_9456 | 0x06_acd4 | 0x06_ad04 | 0x06_ad27 | 0x06_ad6a | 0x06_ada8
        | 0x06_ade4 | 0x06_ae07 => {
            let slot = (calls + v) % 5;
            let view = if slot == 4 && matches!(resume, 0x06_93c7 | 0x06_9456) {
                0
            } else {
                VIEWS + 0x100 * (slot % 4)
            };
            (u32::from(calls <= v % 5), vec![(stacked(4), view)])
        }
        // The first free of a view removes it.
        0x06_8e7f => {
            let count = mem.u32(WORLD + 0x3c).unwrap();
            (0xcccc, vec![(WORLD + 0x3c, count - 1)])
        }
        0x08_a28a => (
            u32::from(v % 7 != calls),
            vec![(stacked(4), 0x10 + calls), (stacked(8), buffer(calls % 4))],
        ),
        0x08_a2a6 => (
            u32::from(v % 11 != calls),
            vec![(stacked(4), 0x20 + calls), (stacked(8), buffer(calls % 5))],
        ),
        0x08_a2c4 => (u32::from(v % 4 != 0), Vec::new()),
        0x06_ab3c | 0x08_a39c | 0x08_a3cf => (bit(calls % 6), Vec::new()),
        _ => (0xcccc, Vec::new()),
    }
}

#[test]
fn the_table_covers_its_methods() {
    assert_eq!(entries().count(), 21);
    assert!(targets().all(|t| !entries().any(|e| e == t)));
}

// Both stop at every call and return, compare the whole state there, then
// take the same effects from a stand-in callee.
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
        assert_eq!(fnv64(bytes), method.hash, "{entry:#x}");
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
                .unwrap();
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
                if transfer == TransferAbi::ret(STOP) {
                    break;
                }
                let resume = mem.u32(cpu.esp).unwrap();
                assert!(method.resumes.contains(&resume), "{case}");
                assert_eq!(transfer, TransferAbi::call(target, resume), "{case}");
                calls += 1;
                assert!(calls < 64, "{case}");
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
                cpu.esp += 4 + 4 * popped(resume);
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
