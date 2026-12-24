use super::*;
use ir::interp::FlatMemory;
use runtime::guest::Permissions;

const HEAP: u32 = 0x60_0000;
const HEAP_LEN: u32 = 0x1_0000;
const ACTOR_RECORDS: u32 = HEAP + 0x1000;
const OBJECT_RECORDS: u32 = HEAP + 0x3000;
const REF_RECORDS: u32 = HEAP + 0x3800;
const CLUMP_RECORDS: u32 = HEAP + 0x3c00;
const RECORDS: [(u32, u32); 8] = [
    (ACTORS, ACTOR_RECORDS),
    (OBJECTS, OBJECT_RECORDS),
    (SQUADS, HEAP + 0x3400),
    (REFS, REF_RECORDS),
    (CLUMPS, CLUMP_RECORDS),
    (PROPS, HEAP + 0x4000),
    (SWARMS, HEAP + 0x4400),
    (EFFECTS, HEAP + 0x4600),
];
const TAG_TABLE: u32 = HEAP + 0x5000;
const DEFINITION: u32 = HEAP + 0x5200;
const OBJECT: u32 = HEAP + 0x5800;
const SETTINGS: u32 = HEAP + 0x6600;
/// Pointer arguments and what callees answer with.
const BLOCK: u32 = HEAP + 0x6800;
const DESCRIPTORS: u32 = HEAP + 0x7800;
const SP: u32 = HEAP + 0xf000;
const STOP: u32 = 0xff00_aa00;
/// The callback the behaviour descriptors name.
const TICK: u32 = 0x00aa_0000;
/// The image pages that hold the globals.
const PAGES: [u32; 11] = [
    0x46_e000, 0x46_f000, 0x47_0000, 0x4e_0000, 0x4e_3000, 0x4e_8000, 0x4e_e000, 0x4f_5000,
    0x50_2000, 0x50_4000, 0x51_0000,
];
const ENABLED_PAGE: u32 = 0x55_7000;
const VARIANTS: u32 = 800;
/// Calls followed in one case; the walks loop.
const SEGMENTS: usize = 8;
/// Words that are safe as indices and take both sides of the tests.
const WORDS: [u32; 14] = [
    0,
    1,
    2,
    3,
    4,
    7,
    NONE,
    0x0001_0001,
    0x0002_0002,
    0x0000_0100,
    0x0101_0101,
    0x0003_0003,
    0x8000_0000,
    0x0006_0006,
];

struct Random(u32);

impl Random {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 % n
    }

    fn word(&mut self) -> u32 {
        WORDS[self.below(WORDS.len() as u32) as usize]
    }

    fn handle(&mut self) -> u32 {
        match self.below(8) {
            0 => NONE,
            n => 0xabcd_0000 | (n % 3),
        }
    }

    /// What a callee leaves in EAX: a flag, an answer, a handle or a record.
    fn answer(&mut self) -> u32 {
        [
            0,
            1,
            2,
            3,
            0x8001,
            NONE,
            0xabcd_0001,
            BLOCK,
            BLOCK + 0x100,
            BLOCK + 0x200,
        ][self.below(10) as usize]
    }

    /// A word of the argument blocks.
    fn member(&mut self) -> u32 {
        match self.below(4) {
            0 => BLOCK + 0x40 * self.below(8),
            1 => self.handle(),
            _ => self.below(4),
        }
    }
}

/// Writes the same bytes to the native and the retail memory.
struct Both<'a> {
    mem: &'a mut Guest,
    ram: &'a mut FlatMemory,
}

impl Both<'_> {
    fn put(&mut self, at: u32, bytes: &[u8]) {
        self.mem.write_bytes(at, bytes, 1).unwrap();
        assert!(self.ram.load(at, bytes));
    }

    fn word(&mut self, at: u32, value: u32) {
        self.put(at, &value.to_le_bytes());
    }
}

fn set(heap: &mut [u8], at: u32, bytes: &[u8]) {
    let at = (at - HEAP) as usize;
    heap[at..at + bytes.len()].copy_from_slice(bytes);
}

/// The heap and the globals one case starts from.
fn world(random: &mut Random) -> (Vec<u8>, Vec<(u32, u32)>) {
    let mut heap: Vec<u8> = (0..HEAP_LEN / 4)
        .flat_map(|_| random.word().to_le_bytes())
        .collect();
    for n in 0..0x400 {
        set(&mut heap, BLOCK + 4 * n, &random.member().to_le_bytes());
    }
    let mut globals = Vec::new();
    for (i, (global, records)) in RECORDS.into_iter().enumerate() {
        let pool = HEAP + 0x100 * i as u32;
        set(&mut heap, pool + 0x44, &records.to_le_bytes());
        globals.push((global, pool));
    }
    for n in 0..3 {
        let actor = ACTOR_RECORDS + ACTOR_STRIDE * n;
        let kind = random.below(2) as u16;
        set(&mut heap, actor + 4, &kind.to_le_bytes());
        set(&mut heap, actor + 0x7c, &random.handle().to_le_bytes());
        set(&mut heap, actor + 0x80, &random.handle().to_le_bytes());
        set(&mut heap, actor + 0x221, &[random.below(4) as u8]);
        if random.below(2) == 0 {
            set(&mut heap, actor + 0x223, &[0, 0, 0]);
            set(&mut heap, actor + 0x229, &[0]);
            set(&mut heap, actor + 0x858, &NONE.to_le_bytes());
        }
        // The running children of the decision tree.
        for child in 0..4 {
            let at = actor + 0xd0 + 64 * child;
            set(&mut heap, at, &(random.below(5) as u16).to_le_bytes());
            let ticked = u16::from(random.below(4) == 0);
            set(&mut heap, at + 2, &ticked.to_le_bytes());
        }
        let data = OBJECT + 0x400 * n;
        set(&mut heap, OBJECT_RECORDS + 12 * n + 8, &data.to_le_bytes());
        set(&mut heap, data, &n.to_le_bytes());
        let reference = REF_RECORDS + REF_STRIDE * n;
        set(&mut heap, reference + 0x20, &1u32.to_le_bytes());
        set(
            &mut heap,
            reference + 0x24,
            &(random.below(5) as u16).to_le_bytes(),
        );
        let clump = CLUMP_RECORDS + 0x50 * n;
        set(
            &mut heap,
            clump + 0x10,
            &(random.below(4) as u16).to_le_bytes(),
        );
        set(&mut heap, clump + 0x18, &random.handle().to_le_bytes());
    }
    for n in 0..16 {
        set(&mut heap, TAG_TABLE + 16 * n + 8, &DEFINITION.to_le_bytes());
    }
    set(&mut heap, SETTINGS + 1, &[random.below(2) as u8]);
    set(&mut heap, SETTINGS + 8, &random.below(8).to_le_bytes());

    // The children list of a decision node, and the list of its bytes.
    let (node, list) = (BLOCK + 0x300, BLOCK + 0x400);
    set(&mut heap, node + 4, &list.to_le_bytes());
    set(&mut heap, node + 8, &(random.below(8) as u16).to_le_bytes());
    for n in 0..8 {
        set(
            &mut heap,
            list + 24 * n,
            &(random.below(6) as u16).to_le_bytes(),
        );
        set(
            &mut heap,
            list + 24 * n + 2,
            &(random.below(4) as u16).to_le_bytes(),
        );
    }
    // The weighed children, each with a chain of guards or impulses.
    for n in 0..4 {
        let (child, chain) = (BLOCK + 0x900 + 0x40 * n, BLOCK + 0xb00 + 0x40 * n);
        set(&mut heap, BLOCK + 0x100 + 4 * n, &child.to_le_bytes());
        set(&mut heap, child, &(random.below(4) as u16).to_le_bytes());
        set(
            &mut heap,
            child + 0xc,
            &[chain, 0][random.below(2) as usize].to_le_bytes(),
        );
        let next = [chain + 0x20, 0][random.below(2) as usize];
        set(&mut heap, chain + 0xc, &next.to_le_bytes());
        set(
            &mut heap,
            chain + 0x10,
            &(random.below(3) as u16).to_le_bytes(),
        );
        set(&mut heap, chain + 0x2c, &0u32.to_le_bytes());
        set(
            &mut heap,
            chain + 0x30,
            &(random.below(3) as u16).to_le_bytes(),
        );

        let descriptor = DESCRIPTORS + 0x40 * n;
        set(
            &mut heap,
            descriptor + 2,
            &(random.below(2) as u16).to_le_bytes(),
        );
        set(
            &mut heap,
            descriptor + 4,
            &[1u32, 3, 0][random.below(3) as usize].to_le_bytes(),
        );
        set(&mut heap, descriptor + 8, &random.below(4).to_le_bytes());
        set(
            &mut heap,
            descriptor + 0x14,
            &[TICK, TICK, 0][random.below(3) as usize].to_le_bytes(),
        );
    }
    globals.extend((0..0x83).map(|i| (BEHAVIORS + 4 * i, DESCRIPTORS + 0x40 * (i % 4))));
    let bits = [NONE, NONE, 0][random.below(3) as usize];
    globals.extend((0..5).map(|i| (ENABLED + 4 * i, bits)));
    globals.extend([
        (NEXT_DONE, 0x1111_8001),
        (NEXT_STAY, 0x2222_0002),
        (NEXT_FAIL, 0x3333_0003),
        (DISABLED, random.below(4)),
        (REQUIRED, 1),
        (0x46_ef54, DESCRIPTORS),
        (0x46_ef64, BLOCK + 0xe00),
        (0x46_ef68, DESCRIPTORS + 0x40),
        (0x47_0be8, random.word()),
        (0x47_0bec, random.word()),
        (0x47_0fa0, random.word()),
        (0x4e_0348, BLOCK + 0xf00),
        (TAGS, TAG_TABLE),
        (0x4f_55d0, SETTINGS),
        (GAME_TIME, SETTINGS),
    ]);
    (heap, globals)
}

/// The return address and arguments `entry` starts from.
fn arguments(entry: u32, random: &mut Random) -> [u32; 12] {
    let mut words = [STOP; 12];
    for word in &mut words[1..] {
        *word = random.handle();
    }
    match entry {
        0x1a_6ea0 => words[1..5].copy_from_slice(&[
            BLOCK + 0x600,
            BLOCK + 0x300,
            BLOCK + 0x500,
            random.below(8),
        ]),
        0x1a_75f0 => words[2..12].copy_from_slice(&[
            BLOCK + 0x100,
            random.below(3),
            random.below(4),
            BLOCK + 0xc00,
            random.handle(),
            random.below(4),
            random.below(2),
            random.below(2),
            BLOCK + 0xc10,
            BLOCK + 0xc20,
        ]),
        0x1a_7030 => words[3] = BLOCK,
        0x1a_c570 => words[2..4].copy_from_slice(&[BLOCK, BLOCK + 0x80]),
        0x1b_0d50 | 0x1b_5aa0 | 0x1b_d890 | 0x1b_2630 | 0x25_5660 => words[2] = BLOCK,
        0x1b_1d90 | 0x1b_4d90 | 0x1b_ed40 => words[3] = BLOCK,
        0x1b_a3f0 => words[2..4].copy_from_slice(&[BLOCK, BLOCK + 0x100]),
        0x1b_9e70 => words[1] = BLOCK,
        _ => {}
    }
    words
}

/// What the callees write through their out arguments.
fn answer_out(target: u32, cpu: &CpuAbi, random: &mut Random, both: &mut Both<'_>) {
    let argument = |both: &Both<'_>, n: u32| both.mem.u32(cpu.esp + 4 * n).unwrap();
    let inside = |at: u32| at >= HEAP && at < HEAP + HEAP_LEN - 0x40;
    match target {
        OBJECT_QUERY => {
            let (records, count) = (argument(both, 2), argument(both, 3));
            if !inside(records) || !inside(count) {
                return;
            }
            both.word(count, random.below(4));
            for n in 0..3 {
                both.word(records + 12 * n, random.handle());
                both.word(records + 12 * n + 4, random.below(4));
                both.word(records + 12 * n + 8, BLOCK + 0x40 * random.below(8));
            }
        }
        0x20_4d30 if inside(cpu.ecx) => both.word(cpu.ecx + 8, random.handle()),
        0x1a_73c0 | DECIDE_NODE => {
            for n in [2, 3] {
                let at = argument(both, n);
                if inside(at) {
                    both.put(at, &(random.below(4) as u16).to_le_bytes());
                }
            }
        }
        _ => {}
    }
}

#[test]
fn the_table_is_sorted_and_resumes_lie_inside_their_bodies() {
    assert!(METHODS.windows(2).all(|m| m[0].entry < m[1].entry));
    assert!(CALLEES.windows(2).all(|c| c[0].0 < c[1].0));
    assert_eq!(entries().count(), 32);
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 7072);
    for method in METHODS {
        let body = method.entry..method.entry + method.len as u32;
        assert!(method.resumes.iter().all(|pc| body.contains(pc)));
    }
}

#[test]
fn a_cyclic_rider_chain_yields_and_resumes() {
    let mut mem = Guest::new();
    for page in [ACTORS, OBJECTS] {
        mem.map_zeroed(page & !0xfff, 0x1000, Permissions::RW)
            .unwrap();
    }
    mem.map_zeroed(HEAP, 0x4000, Permissions::RW).unwrap();
    // Object 0 is not a rider to check and names itself as the next one.
    for (at, value) in [
        (ACTORS, HEAP),
        (HEAP + 0x44, HEAP + 0x1000),
        (OBJECTS, HEAP + 0x100),
        (HEAP + 0x144, HEAP + 0x200),
        (HEAP + 0x208, HEAP + 0x2000),
    ] {
        mem.set_u32(at, value).unwrap();
    }
    mem.set_u8(HEAP + 0x20aa, 1).unwrap();
    let mut cpu = CpuAbi {
        esp: HEAP + 0x800,
        ..CpuAbi::default()
    };
    for pc in [0x1b_90b0, 0x1b_90f0] {
        assert_eq!(
            friendly_vehicle(pc, &mut cpu, &mut mem).unwrap(),
            TransferAbi::resume(0x1b_90f0)
        );
        assert_eq!(cpu.esp, HEAP + 0x800 - 12);
    }
}

#[test]
fn cyclic_guards_and_actor_chains_resume_at_the_next_record() {
    let mut m = Guest::new();
    m.map_zeroed(ACTORS & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    m.map_zeroed(HEAP, HEAP_LEN, Permissions::RW).unwrap();
    m.set_u32(ACTORS, HEAP).unwrap();
    m.set_u32(HEAP + 0x44, ACTOR_RECORDS).unwrap();
    m.set_u32(0x4f_55d0, SETTINGS).unwrap();
    m.set_u8(SETTINGS + 1, 1).unwrap();
    m.set_u32(BLOCK + 0xc, BLOCK).unwrap();
    m.set_u8(SP + 0x44, 1).unwrap();
    for pc in [0x1a_7640, 0x1b_1e40, 0x1b_67b6] {
        let method = METHODS
            .iter()
            .find(|method| method.resumes.contains(&pc))
            .unwrap();
        let mut c = CpuAbi {
            esp: SP,
            ebx: ACTOR_RECORDS,
            edi: BLOCK,
            ebp: HEAP,
            ..CpuAbi::default()
        };
        // The guard skips the current child. Both chains point back to actor zero.
        for _ in 0..2 {
            assert_eq!(
                (method.run)(pc, &mut c, &mut m).unwrap(),
                TransferAbi::resume(pc)
            );
            assert_eq!(c.esp, SP);
        }
    }
}

// Every segment, from the entry or a return to the next call or the return,
// is compared. A callee is stood in for by writing its out arguments, popping
// its stack arguments and leaving random scratch registers and flags. Cases
// that leave the test's memory are dropped. Every method and call return
// must compare. The cyclic fixtures cover the call-free walks.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_segment_matches_retail_registers_flags_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP..HEAP + HEAP_LEN);
    let mut mem = Guest::new();
    mem.map_zeroed(0xb_0000, 0x1d_0000, Permissions::RX)
        .unwrap();
    mem.map_zeroed(TICK, 0x1000, Permissions::RX).unwrap();
    let pages = || PAGES.into_iter().chain([ENABLED_PAGE]);
    for at in pages() {
        mem.map_zeroed(at, 0x1000, Permissions::RW).unwrap();
    }
    mem.map_zeroed(HEAP, HEAP_LEN, Permissions::RW).unwrap();
    for method in METHODS {
        let entry = method.entry;
        let bytes = image.xbe.bytes_at(entry, method.len).unwrap();
        assert_eq!(fnv64(bytes), method.hash, "{entry:#x}");
        let mut compared = 0;
        let mut resumed = vec![false; method.resumes.len()];
        for v in 0..VARIANTS {
            let mut random = Random(entry.wrapping_mul(0x9e37_79b9).wrapping_add(v) | 1);
            let (mut heap, globals) = world(&mut random);
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                ebp: SP + 64,
                eax: random.handle(),
                ecx: random.handle(),
                edx: random.handle(),
                ebx: random.handle(),
                esi: BLOCK + 0x200,
                edi: random.handle(),
                xmm: [[0x55; 16]; 8],
                // DF stays clear, as the ABI requires.
                eflags: if v & 1 == 0 { 2 } else { 0x8d7 },
                ..CpuAbi::default()
            };
            match entry {
                0x1a_7030 | 0x1a_78a0 => cpu.edx = random.below(4),
                0x1b_0400 => cpu.ecx = BLOCK + 0x200,
                _ => {}
            }
            for (i, word) in arguments(entry, &mut random).into_iter().enumerate() {
                set(&mut heap, SP + 4 * i as u32, &word.to_le_bytes());
            }
            // The ten records it walks name actors by handle; a pointer's low
            // word names no actor and would drop almost every case.
            if entry == 0x1b_ed40 {
                for n in 0..10 {
                    let member = [random.handle(), random.below(4)][random.below(2) as usize];
                    set(&mut heap, BLOCK + 4 + 12 * n, &member.to_le_bytes());
                }
            }
            for at in pages() {
                let mut page = image.ram.bytes[at as usize..at as usize + 0x1000].to_vec();
                for &(global, value) in &globals {
                    if global >= at && global < at + 0x1000 {
                        let from = (global - at) as usize;
                        page[from..from + 4].copy_from_slice(&value.to_le_bytes());
                    }
                }
                Both {
                    mem: &mut mem,
                    ram: &mut ram,
                }
                .put(at, &page);
            }
            Both {
                mem: &mut mem,
                ram: &mut ram,
            }
            .put(HEAP, &heap);

            let mut pc = entry;
            for _ in 0..SEGMENTS {
                let case = format!("{entry:#x} from {pc:#x} variant {v}");
                let mut oracle = lifted::cpu::to_interp(&cpu);
                let Ok(transfer) = (method.run)(pc, &mut cpu, &mut mem) else {
                    break;
                };
                // The depth limit only applies to the call-free walks.
                if transfer == TransferAbi::resume(transfer.target_pc) {
                    assert!(method.resumes.contains(&transfer.target_pc));
                    break;
                }
                // Where the segment went: a call leaves its return on top.
                let called = mem.u32(cpu.esp).ok().and_then(|resume| {
                    CALLEES
                        .iter()
                        .copied()
                        .chain([(TICK, 12)])
                        .find(|&(t, _)| transfer == TransferAbi::call(t, resume))
                        .map(|(t, pop)| (t, pop, resume))
                });
                let target = called.map_or(STOP, |(t, ..)| t);
                if called.is_none() {
                    assert_eq!(transfer, TransferAbi::ret(STOP), "{case}");
                }
                let retail = lifted::code::segment(&mut code, &mut oracle, &mut ram, 100_000)
                    .unwrap_or_else(|e| panic!("{case}: {e}"));
                assert_eq!(transfer, retail, "{case}");
                cpu.eip = target;
                assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
                for (base, len) in pages().map(|at| (at, 0x1000)).chain([(HEAP, HEAP_LEN)]) {
                    let retail = &ram.bytes[base as usize..(base + len) as usize];
                    crate::callback_abi::assert_memory(&mem, base, retail, &case);
                }
                compared += 1;
                if let Some(i) = method.resumes.iter().position(|&r| r == pc) {
                    resumed[i] = true;
                }
                let Some((_, popped, resume)) = called else {
                    break;
                };
                let mut both = Both {
                    mem: &mut mem,
                    ram: &mut ram,
                };
                answer_out(target, &cpu, &mut random, &mut both);
                pc = resume;
                cpu.eip = resume;
                cpu.esp += 4 + popped;
                cpu.eax = random.answer();
                cpu.ecx = random.answer();
                cpu.edx = random.answer();
                cpu.eflags = if random.below(2) == 0 { 2 } else { 0x8d7 };
                cpu.eflags_defined = CpuAbi::default().eflags_defined;
            }
        }
        assert!(compared >= VARIANTS / 8, "{entry:#x}: {compared} cases");
        for (resume, seen) in method.resumes.iter().zip(resumed) {
            if !matches!(*resume, 0x1a_7640 | 0x1b_1e40 | 0x1b_67b6 | 0x1b_90f0) {
                assert!(seen, "{entry:#x}: {resume:#x} never compared");
            }
        }
    }
}
