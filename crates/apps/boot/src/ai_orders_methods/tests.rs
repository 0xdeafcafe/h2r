use super::*;
use runtime::guest::Permissions;
use runtime::runner::HARNESS_EXIT as STOP;
use runtime::{Event, ExecCtx, Runner, Runtime};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

const HEAP: u32 = 0x60_0000;
const HEAP_LEN: u32 = 0x8000;
const SCENE: u32 = HEAP;
const OBJECT_POOL: u32 = HEAP + 0x400;
const ACTOR_POOL: u32 = HEAP + 0x460;
const UNIT_POOL: u32 = HEAP + 0x4c0;
const FLOCK_POOL: u32 = HEAP + 0x520;
const SQUAD_POOL: u32 = HEAP + 0x580;
const GROUP_POOL: u32 = HEAP + 0x5e0;
const GAME_GLOBALS: u32 = HEAP + 0x800;
const CLOCK: u32 = HEAP + 0xc00;
const BITS: u32 = HEAP + 0xc40;
const SEED: u32 = HEAP + 0xc60;
const FIRED_BITS: u32 = HEAP + 0xc80;
const TAG_TABLE: u32 = HEAP + 0xd00;
const ORDERS: u32 = HEAP + 0xd80;
const TRANSITIONS: u32 = HEAP + 0xf00;
const TRIGGER_REFS: u32 = HEAP + 0xfc0;
const TRIGGERS: u32 = HEAP + 0x1000;
const CONDITIONS: u32 = HEAP + 0x1100;
const SQUAD_RECORDS: u32 = HEAP + 0x1300;
const GROUP_RECORDS: u32 = HEAP + 0x1500;
const ACTOR_RECORDS: u32 = HEAP + 0x1600;
const UNIT_RECORDS: u32 = HEAP + 0x3000;
const FLOCK_RECORDS: u32 = HEAP + 0x3100;
const FLOCK_DEFINITIONS: u32 = HEAP + 0x3200;
const VOLUMES: u32 = HEAP + 0x3400;
const SCRIPTS: u32 = HEAP + 0x3500;
const OBJECT_RECORDS: u32 = HEAP + 0x3600;
const ROLE: u32 = HEAP + 0x3640;
const NAMES: u32 = HEAP + 0x3660;
const DIALOGUE: u32 = HEAP + 0x3680;
const LINES: u32 = HEAP + 0x36c0;
const LIST: u32 = HEAP + 0x3700;
const VECTORS: u32 = HEAP + 0x3800;
const OUT: u32 = HEAP + 0x3900;
const CANDIDATES: u32 = HEAP + 0x3a00;
const COUNTER: u32 = HEAP + 0x3c80;
const SCENE_DEFINITION: u32 = HEAP + 0x3cc0;
const ROLES: u32 = HEAP + 0x3d00;
const OBJECT_DATA: u32 = HEAP + 0x4000;
/// Two records `0x204e10` can return: one with bit 3 of `+2` set, one without.
const MEMBERS: u32 = HEAP + 0x3c90;
const SP: u32 = HEAP + 0x7800;
const UNMAPPED: u32 = 0x90_0000;
/// The image pages that hold the globals and constants.
const PAGES: [u32; 11] = [
    0x45_d000, 0x46_8000, 0x4e_0000, 0x4e_3000, 0x4e_7000, 0x4e_8000, 0x4f_5000, 0x50_2000,
    0x50_4000, 0x51_0000, 0x51_e000,
];
/// The entries and callees, mapped executable for the runner.
const CODE: (u32, u32) = (0x3_0000, 0x30_0000);
const VARIANTS: u32 = 4096;
/// Calls followed in one case.
const SEGMENTS: usize = 16;

struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }

    fn pick(&mut self, from: &[u32]) -> u32 {
        from[self.below(from.len() as u32) as usize]
    }

    /// A handle of one of `n` records, or none.
    fn handle(&mut self, n: u32) -> u32 {
        if self.below(4) == 0 {
            u32::MAX
        } else {
            self.below(n)
        }
    }

    /// Signed zeros, NaNs, infinities, denormals and finite values.
    fn float(&mut self) -> u32 {
        if self.below(5) == 0 {
            self.pick(&[
                0,
                0x8000_0000,
                0x7fc0_0000,
                0x7fa0_0000,
                0x7f80_0000,
                0xff80_0000,
                1,
                0x807f_ffff,
            ])
        } else {
            ((self.below(801) as f32 - 400.0) / 100.0).to_bits()
        }
    }
}

struct Heap(Vec<u8>);

impl Heap {
    fn put(&mut self, at: u32, bytes: &[u8]) {
        let at = (at - HEAP) as usize;
        self.0[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn word(&mut self, at: u32, value: u32) {
        self.put(at, &value.to_le_bytes());
    }

    fn half(&mut self, at: u32, value: u32) {
        self.put(at, &(value as u16).to_le_bytes());
    }

    fn byte(&mut self, at: u32, value: u32) {
        self.put(at, &[value as u8]);
    }
}

struct Case {
    cpu: CpuAbi,
    heap: Vec<u8>,
    globals: Vec<(u32, u32)>,
}

/// Every record the routines walk, with counts and links kept small and
/// acyclic.
fn records(heap: &mut Heap, r: &mut Random) {
    for (at, value) in [
        (0x108, 3),
        (0x10c, VOLUMES),
        (0x1bc, SCRIPTS),
        (0x244, ORDERS),
        (0x248, r.below(4)),
        (0x24c, TRIGGERS),
        (0x350, r.below(4)),
        (0x354, FLOCK_DEFINITIONS),
    ] {
        heap.word(SCENE + at, value);
    }
    for (pool, records, stride) in [
        (OBJECT_POOL, OBJECT_RECORDS, 12),
        (ACTOR_POOL, ACTOR_RECORDS, 0x888),
        (UNIT_POOL, UNIT_RECORDS, 0x40),
        (FLOCK_POOL, FLOCK_RECORDS, 0x28),
        (SQUAD_POOL, SQUAD_RECORDS, 0x98),
        (GROUP_POOL, GROUP_RECORDS, 0x38),
    ] {
        heap.word(pool + 0x20, r.below(4));
        heap.word(pool + 0x24, stride);
        heap.word(pool + 0x38, r.below(4));
        heap.word(pool + 0x44, records);
        heap.word(pool + 0x48, BITS);
    }
    heap.word(BITS, r.below(8));
    heap.word(FIRED_BITS, r.below(16));
    heap.byte(GAME_GLOBALS + 1, r.pick(&[0, 1, 1, 1]));
    heap.word(GAME_GLOBALS + 0x36c, r.pick(&[u32::MAX, 0, 90]));
    heap.half(CLOCK + 2, r.pick(&[30, 1, 0, 0xffff]));
    heap.word(CLOCK + 8, r.pick(&[100, 1000]));
    for i in 0..3 {
        heap.word(TAG_TABLE + i * 16 + 8, DIALOGUE);
        let order = ORDERS + i * 0x7c;
        heap.word(order + 0x74, r.below(4));
        heap.word(order + 0x78, TRANSITIONS);
        heap.word(VOLUMES + i * 0x44 + 0x30, r.float());
        let flock = FLOCK_RECORDS + i * 0x28;
        heap.half(flock + 2, r.pick(&[0, 1, 2, i, 0xffff]));
        heap.word(flock + 4, r.handle(4));
        heap.byte(flock + 0xc, r.pick(&[0, 1, 1]));
        heap.half(flock + 0x24, r.pick(&[0, 1, 30, 0xffff]));
        let definition = FLOCK_DEFINITIONS + i * 0x84;
        heap.half(definition + 4, r.pick(&[0, 1, 2, 3, 0xffff]));
        heap.byte(definition + 6, r.below(4));
        heap.word(definition + 0x2c, r.handle(3));
        heap.word(definition + 0x80, r.below(4));
        for offset in [8, 0x54, 0x58, 0x6c, 0x70] {
            heap.word(definition + offset, r.float());
        }
        let squad = SQUAD_RECORDS + i * 0x98;
        heap.byte(squad + 2, r.pick(&[0, 4, 8, 0x10, 0x1c]));
        heap.byte(squad + 0x26, r.pick(&[0, 1, 2, 0xff]));
        for offset in [0xa, 0x16] {
            heap.half(squad + offset, r.below(4));
        }
        heap.word(squad + 0x2c, r.pick(&[0, 99, 1000]));
        let group = GROUP_RECORDS + i * 0x38;
        heap.word(group + 0x18, r.pick(&[0, 99, 1000]));
        heap.byte(group + 0x23, r.pick(&[0, 1, 1]));
        for offset in [0x24, 0x2c, 0x34] {
            heap.half(group + offset, r.below(4));
        }
        let actor = ACTOR_RECORDS + i * 0x888;
        heap.word(actor + 0x18, r.handle(3));
        heap.word(actor + 0x54, r.below(3));
    }
    for i in 0..4 {
        heap.half(TRANSITIONS + i * 0x14 + 2, r.below(2));
        heap.half(TRANSITIONS + i * 0x14 + 8, r.below(3));
        heap.word(TRANSITIONS + i * 0x14 + 0xc, r.below(4));
        heap.word(TRANSITIONS + i * 0x14 + 0x10, TRIGGER_REFS);
        heap.half(TRIGGER_REFS + i * 8 + 4, r.pick(&[0, 1, 2, 0xffff]));
        let trigger = TRIGGERS + i * 0x30;
        heap.byte(trigger + 0x20, r.below(2));
        heap.half(trigger + 0x24, r.below(2));
        heap.word(trigger + 0x28, r.below(4));
        heap.word(trigger + 0x2c, CONDITIONS);
        heap.word(UNIT_RECORDS + i * 0x40 + 0x2c, r.handle(3));
        heap.word(SCRIPTS + i * 40 + 0x24, r.next());
        heap.word(NAMES + i * 4, r.below(4));
        heap.half(LINES + i * 12 + 4, r.next());
        heap.word(LINES + i * 12 + 8, r.below(4));
        heap.word(LIST + i * 4, r.below(8));
        heap.word(LIST + 0x50 + i * 4, r.below(8));
        heap.half(ROLES + i * 16 + 4, r.below(4));
        // Each creature links only forwards.
        let object = OBJECT_DATA + i * 0x400;
        heap.word(OBJECT_RECORDS + i * 12 + 8, object);
        heap.word(object + 0x134, r.pick(&[1, 1, 1, 0]));
        heap.half(object + 0x13a, r.pick(&[0x200, 0x200, 0x200, 0]));
        heap.half(object + 0x342, 0x100);
        heap.word(object + 0x100, r.pick(&[u32::MAX, 7, 8, 9]));
        heap.word(object + 0x104, r.below(8));
        let next = if i == 3 { u32::MAX } else { i + 1 };
        // The signed offset at +0x13a can place the record at the
        // object itself or 0x200 bytes into it. Neither link may read
        // the heap's random float bits as a creature handle.
        let link = r.pick(&[next, next, u32::MAX]);
        heap.word(object + 8, link);
        heap.word(object + 0x208, link);
    }
    for i in 0..8 {
        let condition = CONDITIONS + i * 0x38;
        heap.half(condition, r.below(23));
        heap.half(condition + 2, r.pick(&[0xffff, 0, 1, 2]));
        heap.half(condition + 4, r.pick(&[0xffff, 0, 1, 2]));
        heap.half(condition + 6, r.below(4));
        heap.word(condition + 8, r.float());
        heap.half(condition + 0xc, r.pick(&[0xffff, 0, 1, 2]));
        heap.half(condition + 0x30, r.pick(&[0xffff, 0, 1, 2]));
        heap.byte(condition + 0x34, r.below(2));
    }
    heap.word(ROLE + 8, r.below(4));
    heap.word(ROLE + 0xc, NAMES);
    heap.word(DIALOGUE + 0x2c, r.below(4));
    heap.word(DIALOGUE + 0x30, LINES);
    heap.word(SCENE_DEFINITION + 0x14, ROLES);
    heap.half(COUNTER, r.below(2));
    heap.byte(MEMBERS + 2, 8);
    heap.byte(MEMBERS + 0x12, 0);
}

fn case(entry: u32, variant: u32) -> (Case, Random) {
    let mut r = Random(entry.wrapping_mul(0x9e37_79b9).wrapping_add(variant) | 1);
    let mut heap = Heap(Vec::with_capacity(HEAP_LEN as usize));
    for _ in 0..HEAP_LEN / 4 {
        heap.0.extend_from_slice(&r.float().to_le_bytes());
    }
    records(&mut heap, &mut r);
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: r.below(3),
        ecx: r.handle(3),
        edx: r.below(3),
        ebx: r.handle(3),
        ebp: r.next(),
        esi: VECTORS,
        edi: OUT,
        eflags: [2, 0x8d7, 0x402][variant as usize % 3],
        xmm: [[0x55; 16]; 8],
        mxcsr: r.pick(&[0x1f80, 0x1f80, 0x1f80, 0x3f80, 0x7f80, 0x9f80, 0x1f00]),
        ..CpuAbi::default()
    };
    cpu.x87.control = r.pick(&[0x37f, 0x27f, 0x07f, 0xc7f]) as u16;
    let condition = CONDITIONS + r.below(8) * 0x38;
    let flock = FLOCK_RECORDS + r.below(3) * 0x28;
    let definition = FLOCK_DEFINITIONS + r.below(3) * 0x84;
    let mut args = vec![r.below(3), r.handle(3), OUT + 0x40, OUT + 0x44];
    match entry {
        0x29_0cd0 => {
            args = vec![r.next(), r.handle(3)];
            args.push(r.pick(&[0, OUT]));
            args.push(r.pick(&[0, OUT + 4]));
        }
        0x29_0d90 => {
            cpu.edi = TRANSITIONS + r.below(4) * 0x14;
            cpu.eax = r.handle(3);
        }
        0x29_0f60 => {
            cpu.edi = condition;
            cpu.eax = OUT;
        }
        0x29_12c0 => args = vec![condition, r.handle(3), OUT],
        0x29_1670 => args = vec![r.below(3), r.below(2)],
        0x29_1790 => cpu.ebx = VECTORS,
        0x29_1800 => {
            cpu.ecx = ROLE;
            args = vec![LIST, r.below(4), OUT, OUT + 4];
        }
        0x29_19e0 => {
            args = vec![
                SCENE_DEFINITION,
                CANDIDATES,
                COUNTER,
                r.below(4),
                r.below(3),
                r.below(4),
                r.handle(3),
                r.handle(3),
                r.handle(3),
            ];
        }
        0x29_30c0 => cpu.eax = r.pick(&[u32::MAX, 0, 1, 2, 3]),
        0x29_36b0 => {
            cpu.ebx = r.below(3);
            cpu.edi = r.below(4);
        }
        0x29_3710 => {
            cpu.ecx = r.below(3);
            args = vec![r.below(5)];
        }
        0x29_37a0 => cpu.ebx = r.below(3),
        0x29_3d30 => {
            cpu.eax = definition;
            args = vec![OUT, VECTORS + 0x20, r.below(2), OUT + 0x10];
        }
        0x29_4050 => args = vec![flock, definition, VECTORS + 0x30, OUT + 4, OUT + 8],
        0x29_55b0 => {
            cpu.edx = OUT;
            heap.word(OUT, r.handle(4));
        }
        0x29_5320 => args = vec![VECTORS],
        0x29_5490 => {
            cpu.eax = r.below(3);
            args = vec![VECTORS, r.float()];
        }
        0x29_5600 => {
            cpu.eax = OUT + 0x100;
            heap.half(OUT + 0x100, r.pick(&[0, 1, 2, 60, 0x7fff]));
            heap.half(OUT + 0x102, r.pick(&[0, 1, 59, 0x7fff]));
            args = vec![r.float(), r.float(), r.float()];
        }
        0x29_5860 => cpu.ebx = r.below(4),
        0x29_58a0 => args = vec![r.below(4)],
        _ => {}
    }
    let mut globals = vec![
        (SCENARIO, SCENE),
        (OBJECTS, OBJECT_POOL),
        (ACTORS, ACTOR_POOL),
        (UNITS, UNIT_POOL),
        (FLOCKS, FLOCK_POOL),
        (SQUADS, SQUAD_POOL),
        (GROUPS, GROUP_POOL),
        (GAME, GAME_GLOBALS),
        (TIME, CLOCK),
        (FIRED, FIRED_BITS),
        (TAGS, TAG_TABLE),
        (RANDOM_SEED, SEED),
        (ORIGIN, VECTORS + 0x40),
    ];
    match variant % 32 {
        1 => globals[0].1 = UNMAPPED,
        2 => {
            for pool in [
                OBJECT_POOL,
                ACTOR_POOL,
                UNIT_POOL,
                FLOCK_POOL,
                SQUAD_POOL,
                GROUP_POOL,
            ] {
                heap.word(pool + 0x44, UNMAPPED);
            }
        }
        3 => {
            cpu.edi = UNMAPPED;
            cpu.eax = UNMAPPED;
        }
        _ => {}
    }
    heap.word(SP, STOP);
    for (i, arg) in args.into_iter().enumerate() {
        heap.word(SP + 4 + 4 * i as u32, arg);
    }
    (
        Case {
            cpu,
            heap: heap.0,
            globals,
        },
        r,
    )
}

fn pops(target: u32) -> u32 {
    CALLEES
        .iter()
        .find(|&&(at, _)| at == target)
        .map(|&(_, pops)| pops)
        .unwrap()
}

/// Returns from a stubbed callee, giving back the memory it wrote.
fn apply(cpu: &mut CpuAbi, target: u32, seed: u32) -> Vec<(u32, u32)> {
    let mut r = Random(seed | 1);
    let out = match target {
        0x11_c380 => Some((cpu.ebx, 13)),
        0x0b_9dd0 => Some((cpu.esi, 3)),
        _ => None,
    };
    let writes = out.map_or_else(Vec::new, |(at, words)| {
        (0..words).map(|i| (at + 4 * i, r.float())).collect()
    });
    cpu.esp = cpu.esp.wrapping_add(4 + pops(target));
    cpu.eax = match target {
        0x16_b840 => r.handle(3),
        // A record or none; the caller reads `+2`.
        SQUAD_NEXT => r.pick(&[0, MEMBERS, MEMBERS + 0x10, MEMBERS + 0x10]),
        _ => r.pick(&[0, 1, 0x100, 0x101]),
    };
    // Retail relies on the datum allocator keeping EDX.
    if target != 0x16_b840 {
        cpu.edx = 0xdead;
    }
    cpu.ecx = 0x4444;
    cpu.eflags = 0x8d7;
    cpu.eflags_defined = CpuAbi::default().eflags_defined;
    if matches!(target, NORMALIZE | 0x29_1800) {
        cpu.xmm[0] = u128::from(r.float()).to_le_bytes();
    }
    writes
}

/// The page a null creature record is read through. Retail reads `+8` of it for
/// the next creature, so it holds the end of the chain. Both sides map it.
fn null_page() -> Vec<u8> {
    let mut page = vec![0; 0x1000];
    page[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    page
}

fn memory(image_ram: &[u8], start: &Case) -> Guest {
    let mut mem = Guest::new();
    mem.map_zeroed(0, 0x1000, Permissions::RW).unwrap();
    mem.write_bytes(0, &null_page(), 1).unwrap();
    mem.map_zeroed(CODE.0, CODE.1, Permissions::RX).unwrap();
    for page in PAGES {
        mem.map_zeroed(page, 0x1000, Permissions::RW).unwrap();
        let from = page as usize;
        mem.write_bytes(page, &image_ram[from..from + 0x1000], 1)
            .unwrap();
    }
    mem.map_zeroed(HEAP, HEAP_LEN, Permissions::RW).unwrap();
    mem.write_bytes(HEAP, &start.heap, 1).unwrap();
    for &(at, value) in &start.globals {
        mem.set_u32(at, value).unwrap();
    }
    mem
}

fn same_memory(mem: &Guest, ram: &[u8], case: &str) {
    for (base, len) in PAGES
        .into_iter()
        .map(|at| (at, 0x1000))
        .chain([(0, 0x1000), (HEAP, HEAP_LEN)])
    {
        let retail = &ram[base as usize..(base + len) as usize];
        crate::callback_abi::assert_memory(mem, base, retail, case);
    }
}

#[test]
fn the_table_is_sorted_and_resumes_lie_inside_their_bodies() {
    assert!(
        METHODS
            .windows(2)
            .all(|m| m[0].entry + m[0].len as u32 <= m[1].entry)
    );
    assert_eq!(entries().count(), 22);
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 7021);
    for method in METHODS {
        let body = method.entry..method.entry + method.len as u32;
        assert!(method.resumes.iter().all(|pc| body.contains(pc)));
    }
}

#[test]
fn pending_x87_precedes_the_operand_read_and_preserves_the_fault_site() {
    let mut cpu = CpuAbi {
        esp: UNMAPPED,
        ..CpuAbi::default()
    };
    cpu.x87.control &= !1;
    cpu.x87.status = 0x8081;
    let before = cpu.x87;
    let mut mem = Guest::new();
    let pc = 0x29_0d5d;
    let step = x87(
        &mut cpu,
        &mut mem,
        pc,
        &[0xd9, 0x44, 0x24, 0x10],
        Some(UNMAPPED + 0x10),
    );
    let mut ctx = ExecCtx::new(Runtime::new(mem, Dispatch::default()), 1);
    let transfer = finish(&mut cpu, &mut ctx, step.map(|_| TransferAbi::ret(STOP))).unwrap();
    assert_eq!(cpu.x87, before);
    assert_eq!(cpu.eip, pc);
    assert!(
        matches!(ctx.event(transfer.event_id), Some(Event::GuestException {
        pc: at, saved_eip, exception: runtime::events::GuestException::FpError { status: 0x8081 }, ..
    }) if *at == pc && *saved_eip == pc)
    );
}

// A creature chain that loops without the wanted handle never ends in retail
// and calls nothing: the port faults after its bound.
#[test]
fn a_cyclic_creature_chain_faults() {
    let mut mem = Guest::new();
    for page in [0x4e_0000, 0x51_e000, HEAP] {
        mem.map_zeroed(page, 0x1000, Permissions::RW).unwrap();
    }
    for (at, value) in [
        (FLOCKS, HEAP),
        (OBJECTS, HEAP),
        (HEAP + 0x44, HEAP + 0x100),
        // Flock 0's head is creature 0, whose record names this object.
        (HEAP + 0x104, 0),
        (HEAP + 0x108, HEAP + 0x200),
        (HEAP + 0x200 + 0x134, 1),
        (HEAP + 0x200 + 0x208, 0),
        (HEAP + 0x804, 5),
    ] {
        mem.set_u32(at, value).unwrap();
    }
    mem.write(HEAP + 0x200 + 0x13a, 0x200u16.to_le_bytes())
        .unwrap();
    let mut cpu = CpuAbi {
        esp: HEAP + 0x800,
        ecx: 0,
        ..CpuAbi::default()
    };
    assert!(flock_remove_creature(0x29_3710, &mut cpu, &mut mem).is_err());
}

// With nothing mapped at null, a creature that is not a unit faults reading the
// next handle, in the registers and memory retail has at that instruction.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn a_null_creature_record_faults_where_retail_reads_it() {
    const NEXT: u32 = 0x29_376f;
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP..HEAP + 0x1000);
    let mut mem = Guest::new();
    for page in [0x4e_0000, 0x51_e000, HEAP] {
        mem.map_zeroed(page, 0x1000, Permissions::RW).unwrap();
        assert!(ram.load(page, &[0; 0x1000]));
    }
    for (at, value) in [
        (FLOCKS, HEAP),
        (OBJECTS, HEAP),
        (HEAP + 0x44, HEAP + 0x100),
        (HEAP + 0x104, 0),
        (HEAP + 0x108, HEAP + 0x200),
        // Kind 0 is no unit, and the wanted creature is another.
        (HEAP + 0x804, 5),
    ] {
        mem.set_u32(at, value).unwrap();
        assert!(ram.load(at, &value.to_le_bytes()));
    }
    let mut cpu = CpuAbi {
        eip: 0x29_3710,
        esp: HEAP + 0x800,
        ecx: 0,
        ..CpuAbi::default()
    };
    let mut oracle = lifted::cpu::to_interp(&cpu);
    lifted::code::run_until(&mut code, &mut oracle, &mut ram, 8192, |c| c.eip == NEXT).unwrap();
    let error = flock_remove_creature(0x29_3710, &mut cpu, &mut mem).unwrap_err();
    assert_eq!(
        error,
        GuestFault {
            addr: 8,
            len: 4,
            access: Access::Read,
            reason: FaultReason::Unmapped,
        }
    );
    let expected = lifted::cpu::from_interp(&oracle);
    cpu.eip = expected.eip;
    assert_eq!(cpu, expected);
    for base in [0x4e_0000, 0x51_e000, HEAP] {
        let retail = &ram.bytes[base as usize..base as usize + 0x1000];
        crate::callback_abi::assert_memory(&mem, base, retail, "null record");
    }
}

// Each segment, to a call, the return or a fault, is compared with the
// original. A case that returns is then replayed through the runner, with the
// installed port and stubs at its call targets.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_ai_orders_method_matches_retail_and_resumes_through_the_runner() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP..HEAP + HEAP_LEN);
    for method in METHODS {
        let entry = method.entry;
        let bytes = image.xbe.bytes_at(entry, method.len).unwrap();
        assert_eq!(fnv64(bytes), method.hash, "{entry:#x}");
        let mut resumed = BTreeSet::new();
        let mut returned = 0;
        for variant in 0..VARIANTS {
            let (start, mut r) = case(entry, variant);
            let tag = format!("{entry:#x} variant {variant}");
            assert!(ram.load(0, &null_page()));
            for page in PAGES {
                let from = page as usize;
                assert!(ram.load(page, &image.ram.bytes[from..from + 0x1000]));
            }
            assert!(ram.load(HEAP, &start.heap));
            for &(at, value) in &start.globals {
                assert!(ram.load(at, &value.to_le_bytes()));
            }
            let mut mem = memory(&image.ram.bytes, &start);
            let mut cpu = start.cpu.clone();
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut trace = VecDeque::new();
            let mut pc = entry;
            let mut finished = false;
            let mut recursed = false;
            for _ in 0..SEGMENTS {
                let native = (method.run)(pc, &mut cpu, &mut mem);
                let retail = lifted::code::run_until(&mut code, &mut oracle, &mut ram, 8192, |c| {
                    c.eip == STOP || c.eip != pc && CALLEES.iter().any(|&(at, _)| at == c.eip)
                });
                assert_eq!(
                    native.is_ok(),
                    retail.is_ok(),
                    "{tag}: {native:?} {retail:?}"
                );
                let expected = lifted::cpu::from_interp(&oracle);
                cpu.eip = expected.eip;
                assert_eq!(cpu, expected, "{tag} from {pc:#x}");
                same_memory(&mem, &ram.bytes, &tag);
                let Ok(transfer) = native else {
                    break;
                };
                if expected.eip == STOP {
                    assert_eq!(transfer, TransferAbi::ret(STOP), "{tag}");
                    finished = true;
                    break;
                }
                let target = expected.eip;
                let expected_transfer = if target == DELETE_DATUM {
                    TransferAbi::jump(target)
                } else {
                    TransferAbi::call(target, ram.read_u32(expected.esp).unwrap())
                };
                assert_eq!(transfer, expected_transfer, "{tag}");
                recursed |= target == entry;
                let seed = r.next();
                trace.push_back((cpu.clone(), target, seed));
                let mut after = expected;
                for (at, value) in apply(&mut cpu, target, seed) {
                    mem.set_u32(at, value).unwrap();
                    assert!(ram.load(at, &value.to_le_bytes()));
                }
                apply(&mut after, target, seed);
                if target == DELETE_DATUM {
                    // A tail jump: the stub returns for this function.
                    cpu.eip = STOP;
                    after.eip = STOP;
                    oracle = lifted::cpu::to_interp(&after);
                    finished = true;
                    break;
                }
                pc = transfer.resume_pc;
                assert!(method.resumes.contains(&pc), "{tag} {pc:#x}");
                resumed.insert(pc);
                cpu.eip = pc;
                after.eip = pc;
                oracle = lifted::cpu::to_interp(&after);
            }
            if !finished {
                continue;
            }
            returned += 1;
            // A recursive call would need a stub at the installed entry.
            if recursed {
                continue;
            }
            let expected = lifted::cpu::from_interp(&oracle);
            let root = Root {
                entry,
                feature: FEATURE.into(),
                point: NAME.into(),
            };
            let mut dispatch = Dispatch::default();
            install(&mut dispatch, image.xbe, &[root]).unwrap();
            let trace = Arc::new(Mutex::new(trace));
            for target in targets().filter(|&target| target != entry) {
                let trace = trace.clone();
                dispatch.register_override(target, "test callee", move |c, ctx, _| {
                    let (mut at_call, expected_target, seed) =
                        trace.lock().unwrap().pop_front().unwrap();
                    assert_eq!(target, expected_target);
                    at_call.eip = c.eip;
                    assert_eq!(*c, at_call, "{target:#x}");
                    let mut mem = ctx.memory();
                    let back = mem.u32(c.esp)?;
                    for (at, value) in apply(c, target, seed) {
                        mem.set_u32(at, value)?;
                    }
                    c.eip = back;
                    Ok(TransferAbi::ret(back))
                });
            }
            let rt = Runtime::new(memory(&image.ram.bytes, &start), dispatch);
            let mut ctx = ExecCtx::new(rt.clone(), 1);
            let mut cpu = start.cpu.clone();
            let result = Runner { max_transfers: 64 }.run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{tag}: {result:?}"
            );
            assert!(trace.lock().unwrap().is_empty(), "{tag}");
            cpu.eip = expected.eip;
            assert_eq!(cpu, expected, "{tag} through the runner");
            same_memory(&rt.memory(), &ram.bytes, &tag);
        }
        assert!(returned > VARIANTS / 8, "{entry:#x}: {returned} returns");
        for &resume in method.resumes {
            assert!(
                resumed.contains(&resume),
                "{entry:#x}: {resume:#x} never resumed"
            );
        }
    }
}
