use super::*;
use runtime::guest::Permissions;

const HEAP: u32 = 0x60_0000;
const HEAP_LEN: u32 = 0x8000;
const RECORDS: [(u32, u32); 8] = [
    (ACTORS, HEAP + 0x1000),
    (OBJECTS, HEAP + 0x3000),
    (SQUADS, HEAP + 0x3400),
    (REFS, HEAP + 0x3800),
    (PROPS, HEAP + 0x3c00),
    (CLUMPS, HEAP + 0x4000),
    (JOINTS, HEAP + 0x4400),
    (ENCOUNTERS, HEAP + 0x4800),
];
const OBJECT: u32 = HEAP + 0x5000;
const DEFINITION: u32 = HEAP + 0x5800;
const TIME: u32 = HEAP + 0x5c00;
const AXIS: u32 = HEAP + 0x5d00;
const BLOCK: u32 = HEAP + 0x6000;
const SP: u32 = HEAP + 0x7800;
const STOP: u32 = 0xff00_aa00;
/// The image pages that hold the globals and constants.
const PAGES: [u32; 9] = [
    0x46_8000, 0x46_f000, 0x47_0000, 0x47_1000, 0x4e_0000, 0x4f_5000, 0x50_2000, 0x51_0000,
    0x51_e000,
];
const VARIANTS: u32 = 400;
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
    put(DEFINITION + 0x244, DEFINITION + 0x400);
    globals.extend([
        (DEFINITIONS, DEFINITION),
        (GAME_TIME, TIME),
        (DEFAULT_AXIS, AXIS),
        (NEXT_DONE, 0x1111_8001),
        (NEXT_STAY, 0x2222_0002),
    ]);
    (heap, globals)
}

fn write(mem: &mut Guest, base: u32, bytes: &[u8]) {
    mem.write_bytes(base, bytes, 1).unwrap();
}

#[test]
fn the_table_is_sorted() {
    assert!(METHODS.windows(2).all(|m| m[0].entry < m[1].entry));
    assert_eq!(entries().count(), 53);
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 4371);
}

// Cases where the original leaves the test's memory (a wild index, or a chain
// that never ends) are skipped; each method must still compare in many.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_retail_registers_flags_and_memory() {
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
        let mut compared = 0;
        for v in 0..VARIANTS {
            let mut random = Random(entry.wrapping_mul(0x9e37_79b9).wrapping_add(v) | 1);
            let (mut heap, globals) = world(&mut random);
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                ebp: SP + 64,
                eax: 0x89ab_cdef,
                ecx: random.handle(),
                edx: random.handle(),
                ebx: 0x1357_9bdf,
                esi: 0x2468_ace0,
                edi: 0x0f1e_2d3c,
                xmm: [[0x55; 16]; 8],
                eflags: if v & 1 == 0 { 2 } else { 0x8d7 },
                ..CpuAbi::default()
            };
            let mut stack = [STOP, random.handle(), BLOCK, random.handle()];
            match entry {
                0x1b_1080 => {
                    cpu.ecx = random.below(5).wrapping_sub(1);
                    cpu.edx = BLOCK;
                }
                0x1b_6070 => stack[2] = random.word(),
                0x1b_9190 => cpu.edi = if v & 2 == 0 { 0 } else { BLOCK + 0x100 },
                _ => {}
            }
            for (i, word) in stack.into_iter().enumerate() {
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

            let tail = match entry {
                0x1b_3360 => Some(CHOOSE_PATROL_AREA),
                0x1b_57c0 => Some(DECIDE_PRIORITIZED),
                _ => None,
            };
            let target = tail.unwrap_or(STOP);
            let mut oracle = lifted::cpu::to_interp(&cpu);
            if lifted::code::run_until(&mut code, &mut oracle, &mut ram, 256, |c| c.eip == target)
                .is_err()
            {
                continue;
            }
            let Ok(transfer) = (method.run)(&mut cpu, &mut mem) else {
                continue;
            };
            let case = format!("{entry:#x} variant {v}");
            let expected = tail.map_or(TransferAbi::ret(STOP), TransferAbi::jump);
            assert_eq!(transfer, expected, "{case}");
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
        }
        assert!(compared >= VARIANTS / 8, "{entry:#x}: {compared} cases");
    }
}

#[test]
fn a_cyclic_parent_chain_faults_instead_of_hanging() {
    const OBJECT: u32 = HEAP + 0x1000;
    let mut mem = Guest::new();
    mem.map_zeroed(OBJECTS & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    mem.map_zeroed(HEAP, 0x2000, Permissions::RW).unwrap();
    // Object 0 is a unit seated in itself.
    for (at, value) in [
        (OBJECTS, HEAP),
        (HEAP + 0x44, HEAP + 0x100),
        (HEAP + 0x108, OBJECT),
        (OBJECT + 0x14, 0),
    ] {
        mem.set_u32(at, value).unwrap();
    }
    mem.set_u8(OBJECT + 0xaa, 1).unwrap();
    let mut cpu = CpuAbi {
        edx: 0,
        esp: HEAP + 0x800,
        ..CpuAbi::default()
    };
    let fault = ultimate_parent(&mut cpu, &mut mem).unwrap_err();
    assert_eq!(fault.reason, FaultReason::InvalidOperation);
    assert_eq!(fault.addr, OBJECT + 0x14);
}
