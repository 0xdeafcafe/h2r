use super::*;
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
    (EFFECTS, HEAP + 0x6c00),
];
const TAG_TABLE: u32 = HEAP + 0x4800;
const DEFINITION: u32 = HEAP + 0x4900;
const OBJECT: u32 = HEAP + 0x5000;
const GLOBALS: u32 = HEAP + 0x5c00;
const BLOCK: u32 = HEAP + 0x6000;
const ELEMENTS: u32 = HEAP + 0x6800;
/// Below it the framed callbacks take 0x764 bytes.
const SP: u32 = HEAP + 0x7f00;
const STOP: u32 = 0xff00_aa00;
/// The image pages that hold the globals.
const PAGES: [u32; 8] = [
    0x46_f000, 0x47_0000, 0x4e_0000, 0x4e_3000, 0x4e_6000, 0x4e_8000, 0x4f_5000, 0x50_2000,
];
/// The page of the time global.
const TIME_PAGE: u32 = 0x51_0000;
const VARIANTS: u32 = 600;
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
        put(OBJECT + 0x200 * n, n);
    }
    for n in 0..16 {
        put(TAG_TABLE + 16 * n + 8, DEFINITION);
    }
    put(DEFINITION + 0x1c8, random.below(4));
    put(DEFINITION + 0x1cc, ELEMENTS);
    put(GLOBALS + 8, random.below(4));
    globals.extend([
        (NEXT_DONE, 0x1111_8001),
        (NEXT_STAY, 0x2222_0002),
        (NO_POSITION, random.word()),
        (TAGS, TAG_TABLE),
        (0x4e_6948, GLOBALS),
        (0x4f_55d0, GLOBALS),
        (0x4f_55ec, GLOBALS),
        (0x51_0c54, GLOBALS),
    ]);
    (heap, globals)
}

fn write(mem: &mut Guest, base: u32, bytes: &[u8]) {
    mem.write_bytes(base, bytes, 1).unwrap();
}

#[test]
fn the_table_is_sorted_and_resumes_lie_inside_their_bodies() {
    assert!(METHODS.windows(2).all(|m| m[0].entry < m[1].entry));
    assert!(CALLEES.windows(2).all(|c| c[0].0 < c[1].0));
    assert_eq!(entries().count(), 29);
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 4487);
    for method in METHODS {
        let body = method.entry..method.entry + method.len as u32;
        assert!(method.resumes.iter().all(|pc| body.contains(pc)));
    }
}

#[test]
fn coverfriend_retains_its_first_call_and_argument_cleanup() {
    let mut mem = Guest::new();
    mem.map_zeroed(ACTORS & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    mem.map_zeroed(HEAP, HEAP_LEN, Permissions::RW).unwrap();
    mem.set_u32(ACTORS, HEAP).unwrap();
    mem.set_u32(HEAP + 0x44, HEAP).unwrap();
    mem.set_u16(HEAP + 0x3d0, 0x8123).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        ..CpuAbi::default()
    };
    let call = coverfriend_activate(0x1b_f4e0, &mut cpu, &mut mem).unwrap();
    assert_eq!(call, TransferAbi::call(0x1b_f3f0, 0x1b_f51b));
    assert!(targets().any(|target| target == call.target_pc));
    assert!(CALLEES.contains(&(call.target_pc, 4)));
    assert_eq!(mem.u32(cpu.esp + 4).unwrap(), 0x8123);
}

#[test]
fn a_cyclic_clump_chain_faults_instead_of_hanging() {
    let mut mem = Guest::new();
    mem.map_zeroed(ACTORS & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    mem.map_zeroed(CLUMPS & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    mem.map_zeroed(HEAP, 0x4000, Permissions::RW).unwrap();
    // Actor 0 and clump 0, whose chain runs from actor 1 back to itself.
    for (at, value) in [
        (ACTORS, HEAP),
        (HEAP + 0x44, HEAP + 0x1000),
        (CLUMPS, HEAP + 0x100),
        (HEAP + 0x144, HEAP + 0x200),
        (HEAP + 0x218, 1),
        (HEAP + 0x1000 + ACTOR_STRIDE + 0x80, 1),
        (HEAP + 0x1000 + ACTOR_STRIDE + 4, 9),
    ] {
        mem.set_u32(at, value).unwrap();
    }
    let mut cpu = CpuAbi {
        esp: HEAP + 0x800,
        ..CpuAbi::default()
    };
    let fault = clump_fighting_next(0x1a_9bc0, &mut cpu, &mut mem).unwrap_err();
    assert_eq!(fault.reason, FaultReason::InvalidOperation);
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
    let pages = || PAGES.into_iter().chain([TIME_PAGE]);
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
            if entry == 0x1a_f530 {
                cpu.ebx = BLOCK + 0x300;
            }
            // The return address, then up to four arguments.
            let second = if entry == 0x1a_f530 {
                BLOCK
            } else {
                random.handle()
            };
            let stack = match entry {
                0x1a_f530 => [STOP, BLOCK + 0x304, 0, 0, 0],
                0x1b_f7f0 => [STOP, second, random.handle(), 0, 0],
                _ => [STOP, random.handle(), BLOCK, BLOCK + 0x80, BLOCK + 0x84],
            };
            for (i, word) in stack.into_iter().enumerate() {
                let at = (SP - HEAP) as usize + 4 * i;
                heap[at..at + 4].copy_from_slice(&word.to_le_bytes());
            }
            for at in pages() {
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
                // The frame fills alone take 0x1d6 steps.
                if lifted::code::run_until(&mut code, &mut oracle, &mut ram, 2048, |c| {
                    c.eip == target
                })
                .is_err()
                {
                    break;
                }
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
            assert!(seen, "{entry:#x}: {resume:#x} never compared");
        }
    }
}
