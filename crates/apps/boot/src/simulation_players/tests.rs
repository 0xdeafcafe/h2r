use super::*;
use runtime::guest::Permissions;

const HEAP: u32 = 0x60_0000;
const HEAP_LEN: u32 = 0x1_2000;
const ENGINE_AT: u32 = HEAP + 0x1000;
const NETGAME: u32 = HEAP + 0x2000;
const NETGAME_VTABLE: u32 = HEAP + 0x2100;
const DEFINITION: u32 = HEAP + 0x2200;
const DEFINITION_VTABLE: u32 = HEAP + 0x2300;
const POOL: u32 = HEAP + 0x2400;
const BITS: u32 = HEAP + 0x2500;
const RECORDS: u32 = HEAP + 0x2600;
const TIME_AT: u32 = HEAP + 0x3000;
const COLLECTION: u32 = HEAP + 0x4000;
const UPDATE: u32 = HEAP + 0x5000;
const PLAYER: u32 = HEAP + 0x6000;
const INPUT: u32 = HEAP + 0x6200;
const VIEW: u32 = HEAP + 0x6400;
const CHANNEL: u32 = HEAP + 0x7000;
/// Handles, out pointers, events and the stream.
const ARGS: u32 = HEAP + 0xd000;
const STREAM: u32 = ARGS + 0x200;
const BUFFER: u32 = HEAP + 0xe000;
const SP: u32 = HEAP + 0x1_1000;
const STOP: u32 = 0xff00_aa00;
/// Stand-in addresses for the vtable slots.
const SLOTS: u32 = 0x00f0_0000;
/// The image pages that hold the globals.
const PAGES: [u32; 4] = [0x4e_8000, 0x4e_9000, 0x51_0000, 0x55_e000];
const VARIANTS: u32 = 96;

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

/// Whether this case has a netgame object.
fn has_netgame(v: u32) -> bool {
    pick(v, 1) % 4 != 0
}

/// An entity handle; never none.
fn handle(n: u32) -> u32 {
    0x1234_0000 | (n % 20)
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
    let mut put = |at: u32, value: u32| {
        let at = (at - HEAP) as usize;
        heap[at..at + 4].copy_from_slice(&value.to_le_bytes());
    };
    let pick = |n| pick(v, n);
    let some = |n: u32, values: &[u32]| values[pick(n) as usize % values.len()];

    put(ENGINE_AT + 0xc14, pick(2) % 4);
    for slot in 0..16 {
        let empty = pick(10 + slot) % 3 == 0;
        let value = if empty { NONE } else { handle(pick(30 + slot)) };
        put(ENGINE_AT + 0x2c + 4 * slot, value);
    }
    put(ENGINE_AT + 0x24, some(3, &[NONE, handle(v), handle(v + 1)]));
    put(ENGINE_AT + 0x28, some(4, &[NONE, handle(v), handle(v + 1)]));
    put(NETGAME, NETGAME_VTABLE);
    put(DEFINITION, DEFINITION_VTABLE);
    put(DEFINITION_VTABLE, SLOTS);
    for at in [0x9c, 0xb0, 0xb4, 0xb8, 0xbc, 0xc0, 0xc4] {
        put(NETGAME_VTABLE + at, SLOTS + 0x100 + at);
    }
    put(TIME_AT + 8, 77);
    put(POOL + 0x24, 0x21c);
    put(POOL + 0x38, pick(5) % 5);
    put(POOL + 0x44, RECORDS);
    put(POOL + 0x48, BITS);
    put(BITS, pick(6) & 0xf);
    for i in 0..4 {
        let record = RECORDS + 0x21c * i;
        let salt = some(40 + i, &[0, 7, 0x8001]);
        put(record, salt | (pick(50 + i) & 2) << 16);
    }
    put(COLLECTION, pick(7));
    put(UPDATE, pick(8) % 16);
    put(UPDATE + 0x10, pick(9) % 5);
    put(UPDATE + 0xb8, pick(60) % 16);
    put(PLAYER, pick(61) % 16);
    put(PLAYER + 4, 0x5555_0000 | (pick(62) % 4));
    put(PLAYER + 8, pick(63) % 4);
    put(VIEW + 8, CHANNEL);

    put(ARGS, handle(v));
    put(ARGS + 0x10, pick(64) % 0x28);
    put(ARGS + 0x48, pick(65) % 6);
    // The entity record creating globals: its kind word.
    put(ARGS + 0x84, some(66, &[0, 1, 2, 0xffff]));
    put(ARGS + 0x80, handle(pick(67)));
    put(STREAM, ARGS + 0x300);
    put(STREAM + 4, pick(68) % 0x80);
    put(STREAM + 0x10, pick(69) % 0x60);
    for i in 0..64 {
        put(ARGS + 0x300 + 4 * i, noise(v, 0x8000_0000 | i));
    }
    put(ARGS + 0x418, ARGS + 0x600);
    for i in 0..9 {
        let player = some(70 + i, &[NONE, 0, 1, 3, 4, 0x8000_0000]);
        put(ARGS + 0x600 + 4 * i, player);
    }
    put(ARGS + 0x604, some(80, &[NONE, 0, 1, 2, 9]));
    put(ARGS + 0x800, pick(81) % 0x14);
    put(ARGS + 0x804, pick(82) % 0x14);
    heap
}

/// The words the globals hold for one case.
fn globals(entry: u32, v: u32) -> Vec<(u32, u32)> {
    let mut words = vec![(PLAYERS, POOL), (ENGINE, ENGINE_AT), (GAME_TIME, TIME_AT)];
    // Retail calls the netgame unchecked in the baseline; there must be one.
    let present = has_netgame(v) || entry == PLAYER_BASELINE;
    let object = if present { NETGAME } else { 0 };
    words.extend((0..4).map(|i| (NETGAMES + 4 * i, object)));
    words
}

/// The registers and stack arguments a method is called with.
fn arguments(entry: u32, v: u32, cpu: &mut CpuAbi) -> [u32; 8] {
    let mut s = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
    let small = pick(v, 90);
    match entry {
        INITIALIZE => {
            (cpu.eax, cpu.ecx, cpu.edx) = (PLAYER, ARGS, ARGS + 0x20);
            cpu.esi = PLAYER + 0x100;
        }
        LOCAL_INPUT => s[..2].copy_from_slice(&[PLAYER, INPUT]),
        CLEAR_COLLECTION => cpu.edx = COLLECTION,
        BUILD_COLLECTION => s[0] = COLLECTION,
        IN_GAME_MASK => cpu.ecx = COLLECTION,
        APPLY_UPDATE => (cpu.edx, s[0]) = (COLLECTION, UPDATE),
        GENERATE_SWAP => {
            (cpu.eax, cpu.ecx, cpu.edx) = (UPDATE, small % 16, COLLECTION);
            s[0] = pick(v, 91) % 16;
        }
        CREATION_DATA => s[..3].copy_from_slice(&[ARGS, 0, ARGS + 0x40]),
        ENCODE_CREATION => s[..3].copy_from_slice(&[0, ARGS + 0x10, STREAM]),
        DECODE_CREATION | DECODE_PAIR | DECODE_EVENT => {
            s[..3].copy_from_slice(&[0, ARGS + 0x700, STREAM])
        }
        CREATE_PLAYER => s[..3].copy_from_slice(&[ARGS, 0, ARGS + 0x48]),
        DELETE_PLAYER | ROTATE_PLAYER | DELETE_STATBORG | CREATE_STATBORG | ROTATE_STATBORG
        | DELETE_GLOBALS | PLAYER_STATE | UPDATE_PLAYER => s[0] = ARGS,
        PLAYER_BASELINE => s[1] = ARGS + 0x48,
        STATBORG_BITS => s[..3].copy_from_slice(&[0, ARGS, ARGS + 0x40]),
        STATBORG_BASELINE => s[3] = BUFFER,
        ENCODE_STATBORG => {
            (s[2], s[4], s[6], s[7]) = (ARGS + 0x40, BUFFER, STREAM, small % 0x200);
        }
        DECODE_STATBORG => (s[1], s[3], s[4]) = (ARGS + 0x40, BUFFER, STREAM),
        GLOBALS_BASELINE | GLOBALS_STATE | UPDATE_GLOBALS => cpu.ecx = DEFINITION,
        ROTATE_GLOBALS | PROMOTE_GLOBALS => (cpu.ecx, s[0]) = (DEFINITION, ARGS),
        CREATE_GLOBALS => {
            cpu.ecx = DEFINITION;
            s[0] = ARGS + 0x80;
            // Retail calls the netgame for a value; there must be one.
            s[3] = if has_netgame(v) { small & 1 } else { 0 };
        }
        GLOBALS_BITS => cpu.eax = ARGS,
        DESCRIBE_GLOBALS => (cpu.eax, cpu.edi, cpu.esi) = (ARGS, BUFFER, small % 0x40),
        EVENT_SENDABLE => s[..2].copy_from_slice(&[ARGS + 0x400, ARGS + 0x500]),
        EVENT_BITS => s[..3].copy_from_slice(&[ARGS + 0x400, 0, ARGS + 0x40]),
        APPLY_EVENT | APPLY_BOOT => s[3] = ARGS + 0x600,
        ENCODE_PAIR => s[..3].copy_from_slice(&[0, ARGS + 0x800, STREAM]),
        _ => {}
    }
    s
}

/// The stack words popped by the callee of the call that resumes at `resume`.
fn popped(resume: u32) -> u32 {
    match resume {
        0x08_4846 | 0x08_48ce | 0x08_4976 | 0x09_ae6e | 0x09_ae8c => 1,
        0x08_4928 | 0x0a_4639 => 2,
        0x09_bca4 | 0x09_bd06 | 0x09_bda9 | 0x09_be47 => 1,
        0x0a_557e | 0x0a_558b | 0x0a_55a4 | 0x0a_55ba | 0x0a_55d0 | 0x0a_55e6 | 0x0a_55fc
        | 0x0a_5624 | 0x0a_5633 | 0x0a_57e4 | 0x0a_5810 | 0x0a_582d | 0x0a_583a => 1,
        0x09_afdc | 0x09_bba1 | 0x09_bbe3 | 0x0a_46ae | 0x0a_478e | 0x0a_48fc => 3,
        0x09_b093 | 0x09_b227 => 4,
        _ => 0,
    }
}

/// What the callee returns, and the words it writes.
fn answer(resume: u32, v: u32, calls: u32, esp: u32, mem: &Guest) -> (u32, Vec<(u32, u32)>) {
    let random = pick(v, 1000 + calls);
    let stacked = |at| mem.u32(esp + at).unwrap();
    match resume {
        // The encoder's bit count, in the caller's frame.
        0x08_4846 => (0xcccc, vec![(esp + 8 + 0x30, random % 0x200)]),
        0x08_48ce => {
            let view = if v & 1 == 0 { 0 } else { VIEW };
            (0xcccc, vec![(stacked(4), view)])
        }
        // The netgame's kind, then the definition's.
        0x0a_48af | 0x0a_4608 | 0x0a_4678 | 0x0a_46e5 | 0x0a_4758 | 0x0a_47c8 => {
            (v % 3, Vec::new())
        }
        0x0a_4610 | 0x0a_4680 | 0x0a_46ed | 0x0a_4760 | 0x0a_47d0 => {
            let kind = if v % 5 == 0 { 7 } else { v % 3 };
            (kind, Vec::new())
        }
        _ => {
            let values = [0, 1, 0x8001, NONE, 0xab00, random];
            (values[random as usize % 6], Vec::new())
        }
    }
}

#[test]
fn the_table_covers_its_methods() {
    assert_eq!(entries().count(), 43);
    assert!(targets().all(|t| !entries().any(|e| e == t)));
}

#[test]
fn statborg_lookup_fault_keeps_the_saved_register_on_the_stack() {
    let mut mem = Guest::new();
    mem.map_zeroed(ENGINE & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    mem.map_zeroed(HEAP, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(ENGINE, HEAP).unwrap();
    mem.set_u32(HEAP + 0xc14, 3).unwrap();
    let mut cpu = CpuAbi {
        esp: HEAP + 0x400,
        esi: 0x1234,
        ..CpuAbi::default()
    };
    let fault = statborg_state(STATBORG_STATE, &mut cpu, &mut mem).unwrap_err();
    assert_eq!(fault.addr, NETGAMES + 12);
    assert_eq!((cpu.esp, cpu.edx, cpu.esi), (HEAP + 0x3fc, 3, 0x1234));
    assert_eq!(mem.u32(cpu.esp).unwrap(), 0x1234);
}

#[test]
fn player_baseline_without_a_netgame_faults_reading_its_vtable() {
    let mut mem = Guest::new();
    for at in [ENGINE & !0xfff, NETGAMES & !0xfff, HEAP] {
        mem.map_zeroed(at, 0x1000, Permissions::RW).unwrap();
    }
    mem.set_u32(ENGINE, HEAP).unwrap();
    mem.set_u32(HEAP + 0x410, 0x1234).unwrap();
    let mut cpu = CpuAbi {
        esp: HEAP + 0x400,
        ..CpuAbi::default()
    };
    let fault = player_baseline(PLAYER_BASELINE, &mut cpu, &mut mem).unwrap_err();
    assert_eq!(fault.addr, 0);
    assert_eq!((cpu.esp, cpu.eax, cpu.ecx), (HEAP + 0x400, 0x1234, 0));
}

#[test]
fn reverse_strings_stop_at_the_faulting_word() {
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(HEAP + 12, 42).unwrap();
    mem.set_u32(HEAP + 8, 31).unwrap();
    let mut cpu = CpuAbi {
        eflags: 0x402,
        esi: HEAP + 12,
        edi: HEAP + 4,
        ecx: 3,
        ..CpuAbi::default()
    };
    assert_eq!(rep_movs(&mut cpu, &mut mem).unwrap_err().addr, HEAP - 4);
    assert_eq!((cpu.esi, cpu.edi, cpu.ecx), (HEAP + 4, HEAP - 4, 1));
    assert_eq!(mem.u32(HEAP + 4).unwrap(), 42);
    assert_eq!(mem.u32(HEAP).unwrap(), 31);
    cpu.edi = HEAP;
    cpu.eax = 13;
    cpu.ecx = 2;
    assert_eq!(rep_stos(&mut cpu, &mut mem).unwrap_err().addr, HEAP - 4);
    assert_eq!((cpu.edi, cpu.ecx, cpu.eflags), (HEAP - 4, 1, 0x402));
    assert_eq!(mem.u32(HEAP).unwrap(), 13);
}

#[test]
fn zero_input_alignment_raises_divide_error_at_idiv() {
    let mut mem = Guest::new();
    mem.map_zeroed(SP, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(SP + 0x30, 13).unwrap();
    let mut ctx = ExecCtx::new(runtime::Runtime::new(mem, Dispatch::default()), 1);
    let mut cpu = CpuAbi {
        esp: SP,
        ..CpuAbi::default()
    };
    let method = METHODS.iter().find(|m| m.entry == LOCAL_INPUT).unwrap();
    let result = resume(method, 0x08_4846, &mut cpu, &mut ctx).unwrap();
    assert!(matches!(
        ctx.event(result.event_id),
        Some(Event::GuestException {
            pc: 0x08_485f,
            saved_eip: 0x08_485f,
            exception: GuestException::DivideError,
            ..
        })
    ));
    assert_eq!((cpu.eip, cpu.eax, cpu.edx, cpu.ecx), (0x08_485f, 2, 0, 2));
    assert_eq!(cpu.eflags & STATUS, 1);
    assert_eq!(cpu.eflags_defined & STATUS, STATUS & !0x810);
    assert_eq!(ctx.memory().u32(SP + 0x24).unwrap(), 0);
}

// Both stop at every call and exit, compare the whole state there, then take
// the same effects from a stand-in callee.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_retail_at_each_call_and_exit() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP..HEAP + HEAP_LEN);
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
            if matches!(
                entry,
                CLEAR_COLLECTION | STATBORG_BASELINE | BUILD_COLLECTION | APPLY_UPDATE
            ) && v & 2 != 0
            {
                cpu.eflags |= 0x400;
            }
            for (i, word) in [STOP].into_iter().chain(stack).enumerate() {
                let at = (SP - HEAP) as usize + 4 * i;
                heap[at..at + 4].copy_from_slice(&word.to_le_bytes());
            }
            for at in PAGES {
                let mut page = image.ram.bytes[at as usize..at as usize + 0x1000].to_vec();
                for (global, value) in globals(entry, v) {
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
                if transfer == TransferAbi::ret(STOP) || transfer == TransferAbi::jump(APPLY_UPDATE)
                {
                    break;
                }
                let resume = mem.u32(cpu.esp).unwrap();
                assert!(method.resumes.contains(&resume), "{case}");
                assert_eq!(transfer, TransferAbi::call(target, resume), "{case}");
                calls += 1;
                assert!(calls < 400, "{case}");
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
