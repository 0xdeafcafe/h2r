use super::*;
use runtime::guest::Permissions;

const HEAP: u32 = 0x60_0000;
const HEAP_LEN: u32 = 0x1_2000;
const WORLD: u32 = HEAP;
const DB: u32 = HEAP + 0x2000;
const VIEWS: u32 = HEAP + 0xb000;
const PLAYER_POOL: u32 = HEAP + 0xb400;
const PLAYER_RECORDS: u32 = HEAP + 0xb500;
const MACHINES_AT: u32 = HEAP + 0xc000;
const DEFINITIONS: u32 = HEAP + 0xc100;
const DEFINITION: u32 = HEAP + 0xc200;
const VTABLE: u32 = HEAP + 0xc300;
const HOLDER: u32 = HEAP + 0xc400;
const HEAP_OBJECT: u32 = HEAP + 0xc500;
const HEAP_VTABLE: u32 = HEAP + 0xc600;
const TIME_AT: u32 = HEAP + 0xc700;
const ITERATOR: u32 = HEAP + 0xc800;
const ID: u32 = HEAP + 0xc900;
/// Out pointers and control words.
const BLOCK: u32 = HEAP + 0xca00;
const SESSION: u32 = HEAP + 0xd000;
const BUFFER: u32 = HEAP + 0xe000;
const SP: u32 = HEAP + 0x1_1000;
const STOP: u32 = 0xff00_aa00;
/// Stand-in addresses for the vtable slots.
const SLOTS: u32 = 0x00f0_0000;
/// The image pages that hold the globals.
const PAGES: [u32; 4] = [0x45_d000, 0x4d_8000, 0x4e_8000, 0x51_0000];
const VARIANTS: u32 = 192;

fn handle(n: u32) -> u32 {
    0xabcd_0000 | n
}

/// A repeatable word for `(v, at)`.
fn noise(v: u32, at: u32) -> u32 {
    let mut x = u64::from(v) << 32 | u64::from(at);
    x = x.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x ^= x >> 29;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (x >> 32) as u32
}

/// The heap one case starts from: tables of small values and nones, then the
/// pointers that join them.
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
    let pick = |n: u32| noise(v, 0x9000_0000 | n);

    put(WORLD, &word(SESSION));
    put(WORLD + 4, &word(DB));
    put(WORLD + 8, &word([3, 4, 5, 0][(v & 3) as usize]));
    for slot in 0..15 {
        let view = if pick(slot) & 1 == 0 {
            0
        } else {
            VIEWS + 0x100 * (slot % 4)
        };
        put(WORLD + 0x40 + 4 * slot, &word(view));
    }
    for i in 0..16 {
        let player = WORLD + PLAYER_BASE + PLAYER * i;
        put(player + 4, &word(handle(i & 3)));
    }
    for i in 0..4 {
        let view = VIEWS + 0x100 * i;
        put(view + 2, &[(pick(20 + i) % 6) as u8, 0]);
        put(view + 0x2c, &word(pick(30 + i) % 7));
        let record = PLAYER_RECORDS + 0x21c * i;
        put(record, &word(pick(40 + i) % 2));
        put(record + 0x1a, &(pick(50 + i) as u16 % 3).to_le_bytes());
        put(record + 0x1c, &(pick(60 + i) as u16 % 3).to_le_bytes());
    }
    put(PLAYER_POOL + 0x24, &word(0x21c));
    put(PLAYER_POOL + 0x38, &word(4));
    put(PLAYER_POOL + 0x44, &word(PLAYER_RECORDS));
    put(MACHINES_AT + 0x2c, &word(pick(70)));
    for i in 0..48 {
        put(MACHINES_AT + 0x30 + 2 * i, &[u8::from(i / 3 == v % 16), 0]);
    }
    put(ID, &[1, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0]);

    for i in 0..ENTRIES {
        let entry = DB + 0x14 + ENTRY * i;
        let live = i < 8 && pick(100 + i) & 1 != 0 || i % 331 == 5;
        let buffer = |n| if pick(n) & 1 == 0 { 0 } else { BUFFER };
        put(entry, &word(if live { 0x7000_0000 | i } else { NONE }));
        put(entry + 4, &[1, 0]);
        put(entry + 0x14, &word(buffer(200 + i)));
        put(entry + 0x1c, &word(buffer(2000 + i)));
    }
    put(DB + 4, &[(v >> 2 & 1) as u8]);
    put(DB + 0xc, &word(0x1234));
    put(DB + 0x10, &word(DEFINITIONS));
    put(DEFINITIONS + 8, &word(DEFINITION));
    put(DEFINITION, &word(VTABLE));
    put(HOLDER, &word(HEAP_OBJECT));
    put(HOLDER + 4, &word(9));
    put(HEAP_OBJECT, &word(HEAP_VTABLE));
    for i in 0..32 {
        put(VTABLE + 4 * i, &word(SLOTS + 0x100 * i));
        put(HEAP_VTABLE + 4 * i, &word(SLOTS + 0x8000 + 0x100 * i));
    }
    put(TIME_AT + 8, &word(77));
    put(ITERATOR, &word(pick(80) & 0x3f));
    put(ITERATOR + 4, &word([0, 1, 14, NONE][(v & 3) as usize]));
    heap
}

/// The registers and stack arguments a method is called with.
fn arguments(entry: u32, v: u32, cpu: &mut CpuAbi) -> [u32; 5] {
    let mut stack = [0x11, 0x22, 0x33, 0x44, 0x55];
    let index = noise(v, 1) % 20;
    let entity = 0x7000_0000 | (v & 7);
    match entry {
        ITERATOR_NEXT => (cpu.esi, cpu.edi, stack[0]) = (ITERATOR, WORLD, BLOCK),
        DELETE_PLAYER => (cpu.eax, cpu.ecx) = (index & 15, WORLD),
        DEACTIVATE_PLAYERS | ACKNOWLEDGED_MASK | DELETE_PLAYERS | DELETE_ACTORS => cpu.eax = WORLD,
        PLAYER_IN_GAME => (cpu.eax, cpu.edx, stack[0]) = (index, WORLD, ID),
        PLAYER_ACTIVE => (cpu.ecx, cpu.edx) = (index & 15, WORLD),
        ACTIVE_MASK => cpu.edx = WORLD,
        UNIT_INDEX => {
            let choices = [0, 1, NONE, 3, 5, 16, 17, 40];
            (cpu.ecx, cpu.edx) = (choices[(v & 7) as usize], WORLD);
        }
        UPDATE_ACTIVATION => stack[0] = WORLD,
        FIND_BY_MACHINE => stack[..3].copy_from_slice(&[WORLD, ID, noise(v, 2) % 3]),
        CREATE_ACTOR => {
            let actor = if v & 1 == 0 { NONE } else { 2 };
            (cpu.eax, cpu.edx) = (actor, WORLD);
        }
        ACTOR_CONTROL => (cpu.ecx, cpu.edx, stack[0]) = (WORLD, index & 15, BLOCK),
        RESET_WORLD => cpu.esi = WORLD,
        RESET => cpu.ebx = DB,
        PENDING_UPDATES => stack[0] = DB,
        CREATE => stack[..2].copy_from_slice(&[DB, 1]),
        CAPTURE_CREATION => (cpu.eax, cpu.ecx) = (entity, DB),
        DELETION_REQUIREMENTS => {
            cpu.ecx = DB;
            stack[..3].copy_from_slice(&[entity, 0, BLOCK]);
        }
        MARK_FOR_DELETION | NOTIFY_DELETE | PROMOTE => (cpu.ecx, stack[0]) = (DB, entity),
        ROTATE_SEEDS => cpu.ecx = DB,
        CREATE_ENTRY => (cpu.ecx, cpu.edx) = (entity, DB),
        DELETE_ENTRY => (cpu.eax, cpu.ecx) = (entity, DB),
        ALLOCATE_CREATION | ALLOCATE_STATE => {
            (cpu.eax, cpu.edx) = (DB, 1);
            stack[..2].copy_from_slice(&[BLOCK, BLOCK + 4]);
        }
        _ => {}
    }
    stack
}

/// The stack words popped by the callee of the call that resumes at `resume`.
fn popped(resume: u32) -> u32 {
    match resume {
        0x06_95c4 | 0x06_9601 | 0x06_96a0 | 0x06_a51a | 0x06_a550 => 1,
        0x06_8de2 | 0x06_8e11 | 0x08_a0f4 | 0x08_ad09 | 0x08_ad55 | 0x08_adba => 1,
        0x08_a13f | 0x08_a156 | 0x08_a1c8 | 0x08_a1d7 | 0x08_a1f0 | 0x08_a1ff => 2,
        0x08_af00 | 0x08_af10 | 0x08_af36 | 0x08_af46 => 2,
        0x08_a19e => 5,
        0x08_a429 | 0x08_af9d | 0x08_afb7 | 0x08_b035 | 0x08_b04f => 3,
        0x08_a440 | 0x08_a0dd => 4,
        0x08_afac | 0x08_b043 => 1,
        _ => 0,
    }
}

/// What the callee returns, and the words it writes through out pointers.
fn answer(resume: u32, v: u32, calls: u32, esp: u32, mem: &Guest) -> (u32, Vec<(u32, u32)>) {
    let bit = |n: u32| v >> n & 1;
    let stacked = |at| mem.u32(esp + at).unwrap();
    let buffer = |n| if bit(n) == 0 { BUFFER } else { 0 };
    match resume {
        // The view iterator.
        0x06_95c4 | 0x06_9601 | 0x06_a51a | 0x06_a550 => {
            let view = VIEWS + 0x100 * (calls % 4);
            (u32::from(calls < 5), vec![(stacked(4), view)])
        }
        0x06_96a0 => (0x5500 | bit(0), Vec::new()),
        0x08_a0dd => {
            let out = if bit(1) == 0 { 0x55 } else { 0 };
            (bit(0), vec![(stacked(8), out)])
        }
        0x08_a13f => (
            u32::from(v % 5 != 0),
            vec![(stacked(4), 8), (stacked(8), buffer(3))],
        ),
        0x08_a156 => (
            u32::from(v % 7 != 0),
            vec![(stacked(4), 8), (stacked(8), buffer(4))],
        ),
        0x08_a165 => (if bit(5) == 0 { 6 } else { NONE }, Vec::new()),
        0x08_a173 => (if bit(6) == 0 { handle(2) } else { NONE }, Vec::new()),
        0x08_a44b => (v % 40, Vec::new()),
        0x08_ad55 => (bit(0), Vec::new()),
        0x08_af83 => ([0, 1, 4, 7, 16, NONE][(v % 6) as usize], Vec::new()),
        0x08_b021 => ([0, 5, 16][(v % 3) as usize], Vec::new()),
        0x08_af9d | 0x08_b035 => (buffer(3), Vec::new()),
        0x08_afb7 | 0x08_b04f => (buffer(4), Vec::new()),
        _ => (0xcccc, Vec::new()),
    }
}

#[test]
fn the_table_covers_its_methods() {
    assert_eq!(entries().count(), 28);
    assert!(targets().all(|t| !entries().any(|e| e == t)));
}

#[test]
fn player_index_is_masked_before_the_first_stack_fault() {
    let mut mem = Guest::new();
    let mut cpu = CpuAbi {
        esp: SP,
        eax: handle(0),
        ebx: NONE,
        eflags: 0x403,
        ..CpuAbi::default()
    };
    let fault = player_in_game(PLAYER_IN_GAME, &mut cpu, &mut mem).unwrap_err();
    assert_eq!(fault.addr, SP - 16);
    assert_eq!((cpu.esp, cpu.eax, cpu.ebx), (SP - 12, 0, NONE));
    assert_eq!(cpu.eflags & 0x441, 0x440);
}

#[test]
fn reverse_copy_commits_only_completed_iterations() {
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(HEAP + 4, 17).unwrap();
    mem.set_u32(HEAP, 23).unwrap();
    let mut cpu = CpuAbi {
        esi: HEAP + 4,
        edi: HEAP + 0x100,
        ecx: 3,
        eflags: 0x402,
        ..CpuAbi::default()
    };
    let fault = copy_dwords(&mut cpu, &mut mem).unwrap_err();
    assert_eq!(fault.addr, HEAP - 4);
    assert_eq!((cpu.esi, cpu.edi, cpu.ecx), (HEAP - 4, HEAP + 0xf8, 1));
    assert_eq!(mem.u32(HEAP + 0x100).unwrap(), 17);
    assert_eq!(mem.u32(HEAP + 0xfc).unwrap(), 23);
    cpu.esi = HEAP;
    cpu.edi = HEAP - 4;
    let fault = copy_dwords(&mut cpu, &mut mem).unwrap_err();
    assert_eq!(fault.addr, HEAP - 4);
    assert_eq!((cpu.esi, cpu.edi, cpu.ecx), (HEAP, HEAP - 4, 1));
}

#[test]
fn reverse_zero_switches_from_dwords_to_bytes_at_the_current_cursor() {
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(HEAP, NONE).unwrap();
    mem.set_u32(HEAP + 4, NONE).unwrap();
    let mut cpu = CpuAbi {
        edi: HEAP + 4,
        ecx: 7,
        eflags: 0x402,
        ..CpuAbi::default()
    };
    let fault = zero(&mut cpu, &mut mem, |c| &mut c.edx).unwrap_err();
    assert_eq!(fault.addr, HEAP - 1);
    assert_eq!((cpu.edi, cpu.ecx, cpu.edx), (HEAP - 1, 2, 7));
    assert_eq!(mem.u32(HEAP + 4).unwrap(), 0);
    assert_eq!(mem.u32(HEAP).unwrap(), 0xffff_ff00);
}

#[test]
fn reverse_compare_stops_after_the_first_unequal_word() {
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP, 0x1000, Permissions::RW).unwrap();
    mem.set_u16(HEAP + 0x100, 1).unwrap();
    let mut cpu = CpuAbi {
        esi: HEAP + 2,
        edi: HEAP + 0x102,
        ecx: 3,
        eflags: 0x402,
        ..CpuAbi::default()
    };
    assert!(!matches(&mut cpu, &mem, 2).unwrap());
    assert_eq!((cpu.esi, cpu.edi, cpu.ecx), (HEAP - 2, HEAP + 0xfe, 1));
    assert_eq!(cpu.eflags & 0x441, 0x401);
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
    let globals = [
        (ALLOCATOR, HOLDER),
        (MACHINES, MACHINES_AT),
        (PLAYERS, PLAYER_POOL),
        (GAME_TIME, TIME_AT),
    ];
    for method in METHODS {
        let entry = method.entry;
        let bytes = image.xbe.bytes_at(entry, method.len).unwrap();
        assert_eq!(fnv64(bytes), method.hash, "{entry:#x}");
        for v in 0..VARIANTS {
            let mut heap = world(v);
            let direction = (v & 0x40) << 4;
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
                eflags: direction | if v & 1 == 0 { 2 } else { 0x8d7 },
                ..CpuAbi::default()
            };
            let stack = arguments(entry, v, &mut cpu);
            if entry == RESET && direction != 0 && heap[(DB - HEAP + 4) as usize] == 0 {
                // Room for the reverse 32 KiB clear and the forward entry walk.
                cpu.ebx = HEAP + 0x8000;
                heap[0x8004] = 0;
            }
            for (i, word) in [STOP].into_iter().chain(stack).enumerate() {
                let at = (SP - HEAP) as usize + 4 * i;
                heap[at..at + 4].copy_from_slice(&word.to_le_bytes());
            }
            for at in PAGES {
                let mut page = image.ram.bytes[at as usize..at as usize + 0x1000].to_vec();
                for (global, value) in globals {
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
                cpu.eflags = direction | 0x246 | (v >> 1 & 1);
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
