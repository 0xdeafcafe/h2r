use super::*;
use runtime::guest::Permissions;

const HEAP: u32 = 0x60_0000;
const HEAP_LEN: u32 = 0xa000;
const POOLS: u32 = HEAP;
const SQUAD_RECORDS: u32 = HEAP + 0x1000;
const GROUP_RECORDS: u32 = HEAP + 0x1800;
const ACTOR_RECORDS: u32 = HEAP + 0x2000;
const HEADERS: u32 = HEAP + 0x4000;
/// An object for each of four headers.
const OBJECT: u32 = HEAP + 0x4100;
const SCENARIO_AT: u32 = HEAP + 0x6000;
const GROUP_DEFS: u32 = HEAP + 0x6400;
const SQUAD_DEFS: u32 = HEAP + 0x6800;
const LOCATIONS: u32 = HEAP + 0x6c00;
const ORDERS: u32 = HEAP + 0x7000;
const AI_AT: u32 = HEAP + 0x7800;
const TIME_AT: u32 = HEAP + 0x7900;
const VECTOR: u32 = HEAP + 0x7a00;
/// Scratch the methods take by pointer.
const BLOCK: u32 = HEAP + 0x8000;
const SP: u32 = HEAP + 0x9000;
const STOP: u32 = 0xff00_aa00;
/// The image pages that hold the globals.
const PAGES: [u32; 5] = [0x46_8000, 0x4e_0000, 0x4f_5000, 0x51_0000, 0x51_e000];
const VARIANTS: u32 = 2048;

fn handle(n: u32) -> u32 {
    0xabcd_0000 | n
}

fn link(on: bool, n: u32) -> u32 {
    if on { handle(n) } else { NONE }
}

/// The heap one case starts from and the globals that point into it. Each bit
/// of `v` moves a branch. Group 1 is the parent of groups 2 and 3, and every
/// list runs from a lower index to a higher one, so each walk ends.
fn world(v: u32) -> (Vec<u8>, Vec<(u32, u32)>) {
    let mut heap = vec![0u8; HEAP_LEN as usize];
    let bit = |n: u32| v >> n & 1 != 0;
    let mut put = |at: u32, bytes: &[u8]| {
        let at = (at - HEAP) as usize;
        heap[at..at + bytes.len()].copy_from_slice(bytes);
    };
    for (i, records) in [SQUAD_RECORDS, GROUP_RECORDS, ACTOR_RECORDS, HEADERS]
        .into_iter()
        .enumerate()
    {
        put(POOLS + 0x100 * i as u32 + 0x44, &records.to_le_bytes());
    }
    put(AI_AT + 1, &[u8::from(!bit(0))]);
    put(AI_AT + 0x14, &link(bit(1), 1).to_le_bytes());
    put(TIME_AT + 8, &1234u32.to_le_bytes());
    put(VECTOR, &(VECTOR + 16).to_le_bytes());

    for n in 0..4 {
        let group = GROUP_RECORDS + GROUP * n;
        let child = if n == 1 { link(bit(2), 2) } else { NONE };
        let sibling = if n == 2 { link(bit(3), 3) } else { NONE };
        let order = if bit(6) { n as u16 & 1 } else { u16::MAX };
        put(group, &(0x1100 + n as u16).to_le_bytes());
        put(group + 4, &child.to_le_bytes());
        put(group + 8, &link(bit(4 + (n & 1)), 1).to_le_bytes());
        put(group + 0xc, &sibling.to_le_bytes());
        put(group + 0x10, &link(n > 1, 1).to_le_bytes());
        put(group + 0x14, &order.to_le_bytes());
        put(group + 0x16, &[u8::from(bit(7))]);
        put(
            group + 0x22,
            &[u8::from(bit(8 + (n & 1))), u8::from(bit(9))],
        );

        let squad = SQUAD_RECORDS + SQUAD * n;
        let next: u16 = if n == 1 && bit(3) { 2 } else { u16::MAX };
        put(squad, &(0x2200 + n as u16).to_le_bytes());
        put(squad + 2, &[u8::from(bit(9)) << 7 | u8::from(bit(10)) << 2]);
        put(squad + 0x2a, &order.to_le_bytes());
        put(squad + 0x68, &link(bit(1) || n == 2, 1).to_le_bytes());
        put(squad + 0x6c, &link(bit(2), 2 + (n & 1)).to_le_bytes());
        put(squad + 0x70, &0x7070u32.to_le_bytes());
        put(squad + 0x74, &next.to_le_bytes());

        let actor = ACTOR_RECORDS + ACTOR * n;
        put(actor + 0x20, &link(n == 1 && bit(5), 2).to_le_bytes());
        put(actor + 0x227, &[u8::from(bit(6 + (n & 1)))]);
        put(actor + 0x26c, &link(bit(8 - (n & 1)), 1).to_le_bytes());

        let object = OBJECT + 0x500 * n;
        put(HEADERS + 12 * n + 8, &object.to_le_bytes());
        put(object + 0x10a, &[u8::from(bit(7)) << 2]);
        put(object + 0x346, &0x400u16.to_le_bytes());
        put(object + 0x3a0, &link(bit(8), 1).to_le_bytes());
        put(object + 0x408, &(u32::from(bit(9)) << 18).to_le_bytes());

        put(ORDERS + 0x7c * n + 0x24, &[u8::from(bit(8))]);
    }
    for n in 0..3 {
        let parent: u16 = if n > 0 && bit(n) {
            n as u16 - 1
        } else {
            u16::MAX
        };
        put(GROUP_DEFS + 0x24 * n + 0x20, &parent.to_le_bytes());
        let group: u16 = if bit(n + 3) { n as u16 } else { u16::MAX };
        let squad = SQUAD_DEFS + 0x74 * n;
        put(squad + 0x26, &group.to_le_bytes());
        put(squad + 0x48, &(v >> 9 & 3).to_le_bytes());
        put(squad + 0x4c, &LOCATIONS.to_le_bytes());
        let emitter: u16 = if bit(n + 1) { n as u16 } else { u16::MAX };
        put(LOCATIONS + 0x64 * n + 0x3c, &emitter.to_le_bytes());
    }
    for (field, value) in [
        (0x158, if bit(10) { 3 } else { 0 }),
        (0x15c, GROUP_DEFS),
        (0x160, if bit(0) { 3 } else { 0 }),
        (0x164, SQUAD_DEFS),
        (0x244, ORDERS),
    ] {
        put(SCENARIO_AT + field, &u32::to_le_bytes(value));
    }
    // Iterators: the actor one at +0x100, the group one at +0x200.
    put(BLOCK + 0x108, &link(bit(1), 1).to_le_bytes());
    let root = GROUP_RECORDS + GROUP * if bit(4) { 2 } else { 1 };
    let current = match (bit(4), v >> 5 & 3) {
        (_, 0) => 0,
        (true, _) => root,
        (false, n) => GROUP_RECORDS + GROUP * n,
    };
    put(BLOCK + 0x200, &current.to_le_bytes());
    put(BLOCK + 0x204, &root.to_le_bytes());
    put(BLOCK + 0x208, &0x55u32.to_le_bytes());
    put(BLOCK + 0x20c, &link(bit(7), 1).to_le_bytes());

    let globals = [
        (SQUADS, POOLS),
        (GROUPS, POOLS + 0x100),
        (ACTORS, POOLS + 0x200),
        (OBJECTS, POOLS + 0x300),
        (SCENARIO, SCENARIO_AT),
        (AI, AI_AT),
        (GAME_TIME, TIME_AT),
        (ORIGIN, VECTOR),
    ];
    (heap, globals.to_vec())
}

/// The registers and stack arguments a method is called with.
fn arguments(entry: u32, v: u32, cpu: &mut CpuAbi) -> [u32; 3] {
    let mut stack = [0x1111, 0x2222, 0x3333];
    let bit = |n: u32| v >> n & 1 != 0;
    match entry {
        INIT_LOCATION => cpu.eax = BLOCK + 0x300,
        EMITTER_OBJECT => cpu.edi = v & 3,
        EMITTER_USABLE => cpu.ecx = handle(v & 3),
        LOCATION_USABLE => (cpu.eax, cpu.ecx) = (handle(1), [0, 1, 2, 0xffff][(v & 3) as usize]),
        MARK_UNUSABLE => (cpu.eax, stack[0]) = (handle(1), BLOCK),
        CHANGE_VEHICLE_SQUAD => {
            // None, a handle, or a bare index.
            cpu.edi = [NONE, handle(1), 1][(v % 3) as usize];
            stack[0] = handle(2);
        }
        CLUSTER_TEST => cpu.ecx = handle(2 - (v & 1)),
        GROUP_ACTIVATE => stack[0] = handle(1),
        GROUP_CHANGE_ORDER => {
            cpu.edx = handle(1);
            cpu.esi = if bit(0) { 0xffff } else { 3 };
            stack[0] = v & 0xff;
        }
        SET_ORDERS => stack = [handle(1), 3, u32::from(bit(0))],
        ARRIVED | IN_VEHICLES => cpu.ecx = link(!bit(2), 1),
        ACTOR_NEXT => cpu.edx = BLOCK + 0x100,
        GROUP_ITERATOR => (cpu.ecx, cpu.eax) = (BLOCK + 0x200, handle(1)),
        GROUP_NEXT => cpu.ecx = BLOCK + 0x200,
        ADD_LEAF => (cpu.eax, cpu.esi) = (handle(v >> 1 & 3), 3),
        ANCESTOR => (cpu.ecx, cpu.esi) = (handle(1), handle(v & 3)),
        _ => {}
    }
    stack
}

/// The stack words a callee pops beyond its return address.
fn popped(target: u32) -> u32 {
    match target {
        ITERATOR_NEXT | CLUSTER_BIT | GROUP_CHANGE_ORDER | GROUP_ACTIVATE => 1,
        OBJECT_EMITTER | SQUAD_CHANGE_ORDER => 2,
        SET_ORDERS => 3,
        _ => 0,
    }
}

#[test]
fn the_table_is_sorted() {
    assert!(
        METHODS
            .windows(2)
            .all(|m| m[0].entry + m[0].len as u32 <= m[1].entry)
    );
    assert_eq!(entries().count(), 18);
    assert!(targets().all(|t| !entries().any(|e| e == t)));
}

// Both stop at every call and exit, compare the whole state there, then take
// the same effects from a stand-in callee.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_retail_at_each_call_and_exit() {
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
        for v in 0..VARIANTS {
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
                // A method that calls itself starts on its own target.
                let mut started = false;
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 2048, |c| {
                    std::mem::replace(&mut started, true) && c.eip == target
                })
                .unwrap();
                cpu.eip = target;
                assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
                crate::callback_abi::assert_memory(&mem, HEAP, &ram.bytes[HEAP as usize..], &case);
                // A return or a tail jump ends the case.
                if transfer == TransferAbi::ret(STOP) || transfer == TransferAbi::jump(target) {
                    break;
                }
                let resume = mem.u32(cpu.esp).unwrap();
                assert!(method.resumes.contains(&resume), "{case}");
                assert_eq!(transfer, TransferAbi::call(target, resume), "{case}");
                calls += 1;
                assert!(calls < 16, "{case}");
                // The stand-in callee.
                cpu.eax = match target {
                    ITERATOR_NEXT if calls < 4 && v & 4 == 0 => BLOCK + 0x400,
                    ITERATOR_NEXT => 0,
                    OBJECT_EMITTER => {
                        let out = mem.u32(cpu.esp + 8).unwrap();
                        let emitter = v >> 3 & 3;
                        mem.set_u32(out, emitter).unwrap();
                        assert!(ram.load(out, &emitter.to_le_bytes()));
                        v >> 5 & 1
                    }
                    EMITTER_OBJECT => link(v & 16 != 0, v & 3),
                    CLUSTER_BIT => 0x5500 | (v >> 2 & u32::from(calls > 1)),
                    _ => 0xcccc,
                };
                cpu.ecx = 0xdddd;
                cpu.edx = 0xeeee;
                cpu.eflags = 0x246;
                cpu.esp += 4 + 4 * popped(target);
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
