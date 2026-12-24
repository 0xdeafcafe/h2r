use super::*;
use ir::interp::FlatMemory;
use runtime::guest::Permissions;

const HEAP: u32 = 0x60_0000;
const HEAP_LEN: u32 = 0x8000;
const RECORDS: [(u32, u32); 7] = [
    (ACTORS, HEAP + 0x1000),
    (OBJECTS, HEAP + 0x3000),
    (SQUADS, HEAP + 0x3400),
    (REFS, HEAP + 0x3800),
    (PROPS, HEAP + 0x3c00),
    (CLUMPS, HEAP + 0x4000),
    (JOINTS, HEAP + 0x4400),
];
const OBJECT: u32 = HEAP + 0x5000;
const DESCRIPTOR: u32 = HEAP + 0x5800;
const FLAGS: u32 = HEAP + 0x5c00;
const BLOCK: u32 = HEAP + 0x6000;
const SP: u32 = HEAP + 0x7800;
const STOP: u32 = 0xff00_aa00;
/// The image pages that hold the globals and tables.
const PAGES: [u32; 13] = [
    0x46_e000, 0x46_f000, 0x47_0000, 0x4e_0000, 0x4e_e000, 0x4f_0000, 0x4f_1000, 0x4f_2000,
    0x4f_3000, 0x4f_4000, 0x4f_5000, 0x50_2000, 0x55_7000,
];
const VARIANTS: u32 = 600;
/// Calls followed in one case; the ambush scan loops.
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
    0x0005_0005,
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

    /// What a callee leaves in EAX: a flag, a handle, a count or a record.
    fn answer(&mut self) -> u32 {
        [
            0,
            1,
            3,
            NONE,
            0xabcd_0001,
            BLOCK,
            BLOCK + 0x100,
            0x0001_0000,
        ][self.below(8) as usize]
    }
}

/// The heap and the globals one case starts from.
fn world(random: &mut Random) -> (Vec<u8>, Vec<(u32, u32)>) {
    let mut heap: Vec<u8> = (0..HEAP_LEN / 4)
        .flat_map(|_| random.word().to_le_bytes())
        .collect();
    let mut put = |at: u32, value: u32| {
        let at = (at - HEAP) as usize;
        heap[at..at + 4].copy_from_slice(&value.to_le_bytes());
    };
    let mut globals = Vec::new();
    for (i, (global, records)) in RECORDS.into_iter().enumerate() {
        let pool = HEAP + 0x100 * i as u32;
        put(pool + 0x44, records);
        globals.push((global, pool));
    }
    for n in 0..3 {
        put(HEAP + 0x3000 + 12 * n + 8, OBJECT + 0x200 * n);
    }
    globals.extend((0..0x83).map(|i| (DESCRIPTORS + 4 * i, DESCRIPTOR + 0x20 * (i % 4))));
    globals.extend([
        (NEXT_DONE, 0x1111_8001),
        (NEXT_STAY, 0x2222_0002),
        (UNUSED, random.word()),
        (0x47_0fa0, random.word()),
        (0x4e_e4ec, random.word()),
        (0x4f_55d0, FLAGS),
        (0x55_7c40, random.word().wrapping_mul(0x9e37_79b9)),
        (0x55_7c44, random.word().wrapping_mul(0x9e37_79b9)),
    ]);
    (heap, globals)
}

/// Exact words some branches test, which the random heap does not hold. Only
/// some variants are changed, so the random cases stay.
fn steer(entry: u32, v: u32, heap: &mut [u8]) {
    let mut put = |at: u32, value: u16| {
        let at = (at - HEAP) as usize;
        heap[at..at + 2].copy_from_slice(&value.to_le_bytes());
    };
    match entry {
        // The grenade check asks only about a unit whose kind word is 6, and
        // answers 7 itself.
        0x1a_c300 if v % 4 == 1 || v % 4 == 2 => {
            for n in 0..3 {
                put(OBJECT + 0x200 * n + 0x346, 0x100);
                put(OBJECT + 0x200 * n + 0x136, 5 + (v % 4) as u16);
            }
        }
        // The second argument indexes the actor's slots; a pointer there
        // leaves the test's memory.
        0x1b_3e20 | 0x1b_4d10 | 0x1b_76d0 if v % 4 == 3 => {
            put(SP + 8, (v / 4 % 4) as u16);
            put(SP + 10, 0);
        }
        _ => {}
    }
}

/// What a callee does at `pc` beyond the scratch registers.
fn steer_answer(pc: u32, v: u32, cpu: &mut CpuAbi, mem: &mut Guest, ram: &mut FlatMemory) {
    match pc {
        // Only the "stay" answer goes on to notify.
        0x1b_3837 if v & 1 == 0 => cpu.eax = 0x0002,
        // The driver's callee writes the unit it found through its pointer.
        0x1b_8d5a if v & 1 == 0 => {
            let found = 0xabcd_0001_u32.to_le_bytes();
            assert!(ram.load(cpu.esp + 4, &found));
            write(mem, cpu.esp + 4, &found);
        }
        _ => {}
    }
}

fn write(mem: &mut Guest, base: u32, bytes: &[u8]) {
    mem.write_bytes(base, bytes, 1).unwrap();
}

#[test]
fn the_table_is_sorted_and_resumes_lie_inside_their_bodies() {
    assert!(METHODS.windows(2).all(|m| m[0].entry < m[1].entry));
    assert!(CALLEES.windows(2).all(|c| c[0].0 < c[1].0));
    assert_eq!(entries().count(), 52);
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 4588);
    for method in METHODS {
        let body = method.entry..method.entry + method.len as u32;
        assert!(method.resumes.iter().all(|pc| body.contains(pc)));
    }
}

// Every segment, from the entry or a return to the next call or the return,
// is compared. A callee is stood in for by popping its arguments and leaving
// random scratch registers and flags. Cases that leave the test's memory are
// dropped; each method and each of its resumes must still compare.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_segment_matches_retail_registers_flags_and_memory() {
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
                edi: BLOCK + 0x300,
                xmm: [[0x55; 16]; 8],
                eflags: if v & 1 == 0 { 2 } else { 0x8d7 },
                ..CpuAbi::default()
            };
            // The return address, then up to four arguments.
            let stack = [STOP, random.handle(), BLOCK, BLOCK + 0x80, BLOCK + 0x84];
            for (i, word) in stack.into_iter().enumerate() {
                let at = (SP - HEAP) as usize + 4 * i;
                heap[at..at + 4].copy_from_slice(&word.to_le_bytes());
            }
            steer(entry, v, &mut heap);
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

            let mut pc = entry;
            for _ in 0..SEGMENTS {
                let case = format!("{entry:#x} from {pc:#x} variant {v}");
                let mut oracle = lifted::cpu::to_interp(&cpu);
                let Ok(transfer) = (method.run)(pc, &mut cpu, &mut mem) else {
                    break;
                };
                // Where the segment went: a call leaves its return on top.
                let called = mem.u32(cpu.esp).ok().and_then(|resume| {
                    CALLEES
                        .iter()
                        .find(|&&(t, _)| transfer == TransferAbi::call(t, resume))
                        .map(|&(t, pop)| (t, pop, resume))
                });
                let target = called.map_or(STOP, |(t, ..)| t);
                if called.is_none() {
                    assert_eq!(transfer, TransferAbi::ret(STOP), "{case}");
                }
                if lifted::code::run_until(&mut code, &mut oracle, &mut ram, 256, |c| {
                    c.eip == target
                })
                .is_err()
                {
                    break;
                }
                cpu.eip = target;
                assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
                for (base, len) in PAGES
                    .into_iter()
                    .map(|at| (at, 0x1000))
                    .chain([(HEAP, HEAP_LEN)])
                {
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
                pc = resume;
                cpu.eip = resume;
                cpu.esp += 4 + popped;
                cpu.eax = random.answer();
                cpu.ecx = random.answer();
                cpu.edx = random.answer();
                cpu.eflags = if random.below(2) == 0 { 2 } else { 0x8d7 };
                cpu.eflags_defined = CpuAbi::default().eflags_defined;
                steer_answer(pc, v, &mut cpu, &mut mem, &mut ram);
            }
        }
        assert!(compared >= VARIANTS / 8, "{entry:#x}: {compared} cases");
        for (resume, seen) in method.resumes.iter().zip(resumed) {
            assert!(seen, "{entry:#x}: {resume:#x} never compared");
        }
    }
}
