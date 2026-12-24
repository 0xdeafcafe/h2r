use super::*;
use runtime::guest::Permissions;

const HEAP: u32 = 0x60_0000;
const HEAP_LEN: u32 = 0x6000;
const OBJECT_POOL: u32 = HEAP;
const ACTOR_POOL: u32 = HEAP + 0x100;
const HEADERS: u32 = HEAP + 0x200;
const OBJECT: u32 = HEAP + 0x400;
const TIME_AT: u32 = HEAP + 0x800;
const POSITION: u32 = HEAP + 0x900;
const ACTOR_RECORDS: u32 = HEAP + 0x1000;
const SP: u32 = HEAP + 0x5000;
const STOP: u32 = 0xff00_aa00;
/// The image pages that hold the globals.
const PAGES: [u32; 3] = [0x4e_0000, 0x4f_5000, 0x51_0000];
const VARIANTS: u32 = 1 << 12;

fn handle(n: u32) -> u32 {
    0xabcd_0000 | n
}

/// The heap one case starts from. Each bit of `v` moves a branch. The dead
/// unit's actor is 1 and the new one 2.
fn world(v: u32) -> Vec<u8> {
    let mut heap = vec![0u8; HEAP_LEN as usize];
    let bit = |n: u32| v >> n & 1 != 0;
    let mut put = |at: u32, bytes: &[u8]| {
        let at = (at - HEAP) as usize;
        heap[at..at + bytes.len()].copy_from_slice(bytes);
    };
    let link = |on: bool, n: u32| if on { handle(n) } else { NONE };
    put(OBJECT_POOL + 0x44, &HEADERS.to_le_bytes());
    put(ACTOR_POOL + 0x44, &ACTOR_RECORDS.to_le_bytes());
    put(HEADERS + 12 + 8, &OBJECT.to_le_bytes());
    put(OBJECT + 0xaa, &[[0, 1, 32, 33][(v & 3) as usize]]);
    put(OBJECT + 0x12c, &link(bit(2), 1).to_le_bytes());
    put(TIME_AT + 2, &0x4321u16.to_le_bytes());
    for (i, word) in [1.5f32, -2.0, 3.25].into_iter().enumerate() {
        put(POSITION + 4 * i as u32, &word.to_le_bytes());
    }
    put(ACTOR_RECORDS + ACTOR + 0xc, &[7]);
    put(ACTOR_RECORDS + ACTOR + 0x30, &handle(3).to_le_bytes());
    let new = ACTOR_RECORDS + 2 * ACTOR;
    put(new + 7, &[u8::from(!bit(3))]);
    put(new + 0x1c, &link(!bit(4), 1).to_le_bytes());
    put(new + 0x30, &link(bit(5), 3).to_le_bytes());
    heap
}

/// The stack words a callee pops beyond its return address.
fn popped(target: u32) -> u32 {
    match target {
        ACTOR_PLACE => 4,
        WEAPON_POINT => 3,
        _ => 0,
    }
}

// Both stop at every call and exit, compare the whole state there, then take
// the same effects from a stand-in callee.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn spawning_matches_retail_at_each_call_and_exit() {
    let image = crate::callback_abi::image();
    assert_eq!(
        fnv64(image.xbe.bytes_at(SPAWN_DEATH_CHARACTER, LEN).unwrap()),
        HASH
    );
    let mut code = image.original();
    let mut ram = image.ram.clone();
    ram.bytes.resize((HEAP + HEAP_LEN) as usize, 0);
    let mut mem = Guest::new();
    for at in PAGES {
        mem.map_zeroed(at, 0x1000, Permissions::RW).unwrap();
    }
    mem.map_zeroed(HEAP, HEAP_LEN, Permissions::RW).unwrap();
    let globals = [
        (OBJECTS, OBJECT_POOL),
        (ACTORS, ACTOR_POOL),
        (GAME_TIME, TIME_AT),
    ];
    for v in 0..VARIANTS {
        let mut heap = world(v);
        let kind = [0, 1, 0x8000, 5][(v >> 6 & 3) as usize];
        for (i, word) in [STOP, handle(1), 0x2222, 0x7777_0000 | kind]
            .into_iter()
            .enumerate()
        {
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
        let mut cpu = CpuAbi {
            eip: SPAWN_DEATH_CHARACTER,
            esp: SP,
            ebp: 0x5555_0000,
            eax: POSITION,
            ecx: 0x7654_3210,
            edx: 0xfedc_ba98,
            ebx: 0x1357_9bdf,
            esi: 0x2468_ace0,
            edi: 0x0f1e_2d3c,
            xmm: [[0x55; 16]; 8],
            eflags: if v & 1 == 0 { 2 } else { 0x8d7 },
            ..CpuAbi::default()
        };
        let mut oracle = lifted::cpu::to_interp(&cpu);
        let mut pc = SPAWN_DEATH_CHARACTER;
        loop {
            let case = format!("variant {v} at {pc:#x}");
            let transfer = spawn_death_character(pc, &mut cpu, &mut mem).unwrap();
            let target = transfer.target_pc;
            lifted::code::run_until(&mut code, &mut oracle, &mut ram, 256, |c| c.eip == target)
                .unwrap();
            cpu.eip = target;
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
            crate::callback_abi::assert_memory(&mem, HEAP, &ram.bytes[HEAP as usize..], &case);
            if transfer == TransferAbi::ret(STOP) {
                break;
            }
            let resume = mem.u32(cpu.esp).unwrap();
            assert!(RESUMES.contains(&resume), "{case}");
            assert_eq!(transfer, TransferAbi::call(target, resume), "{case}");
            // The stand-in callee.
            cpu.eax = match target {
                ACTOR_PLACE if v & 1 << 8 != 0 => NONE,
                ACTOR_PLACE => handle(2),
                HAS_WEAPON_DROP => 0x5500 | (v >> 9 & 1),
                WEAPON_POINT => 0x6600 | (v >> 10 & 1),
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

fn write(mem: &mut Guest, base: u32, bytes: &[u8]) {
    mem.write_bytes(base, bytes, 1).unwrap();
}
