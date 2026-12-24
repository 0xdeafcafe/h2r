use super::*;
use runtime::guest::Permissions;

const HEAP: u32 = 0x60_0000;
const HEAP_LEN: u32 = 0x4_0000;
const ACTOR_RECORDS: u32 = HEAP + 0x1000;
const JOINT_RECORDS: u32 = HEAP + 0x1_0000;
const PROP_RECORDS: u32 = HEAP + 0x1_2000;
const REQUEST: u32 = HEAP + 0x2_0000;
const SP: u32 = HEAP + 0x3_0000;
const STOP: u32 = 0xff00_aa00;
/// The image pages that hold the globals.
const GLOBALS: [u32; 4] = [0x46_e000, 0x46_f000, 0x4f_5000, 0x50_2000];
const TIME_PAGE: u32 = 0x51_0000;

/// Fills that between them take every branch: zero, one as a word and a
/// dword, all ones, and lone high bytes.
const FILLS: [[u8; 4]; 6] = [
    [0, 0, 0, 0],
    [1, 0, 0, 0],
    [1, 0, 1, 0],
    [0xff; 4],
    [0, 0, 0, 5],
    [0, 0, 0, 0x80],
];

/// The memory one case starts from, a region per mapping.
fn regions(fill: [u8; 4], matching: bool) -> Vec<(u32, Vec<u8>)> {
    let pattern = |len: u32| fill.iter().copied().cycle().take(len as usize).collect();
    let mut regions: Vec<(u32, Vec<u8>)> = GLOBALS
        .into_iter()
        .chain([TIME_PAGE])
        .map(|at| (at, pattern(0x1000)))
        .collect();
    regions.push((HEAP, pattern(HEAP_LEN)));
    let mut set = |at: u32, value: u32| {
        let (base, bytes) = regions
            .iter_mut()
            .find(|(base, bytes)| at >= *base && ((at - *base) as usize) < bytes.len())
            .unwrap();
        let at = (at - *base) as usize;
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    };
    for (global, pool, records) in [
        (ACTORS, HEAP, ACTOR_RECORDS),
        (JOINTS, HEAP + 0x100, JOINT_RECORDS),
        (PROPS, HEAP + 0x200, PROP_RECORDS),
    ] {
        set(global, pool);
        set(pool + 0x44, records);
    }
    set(GAME_TIME, HEAP + 0x300);
    set(COWER_OUT, HEAP + 0x400);
    set(FLEE_OUT, HEAP + 0x500);
    set(OUT_VALUE, 0x1234_5678);
    set(NEXT_DONE, 0x1111_8001);
    set(NEXT_STAY, 0x2222_0002);
    // Joint index 0 or 1, so the byte at +0x10 is both clear and set.
    set(REQUEST + 0x10, 0xabcd_0000 | u32::from(matching));
    set(SP, STOP);
    set(SP + 4, 0xabcd_0001);
    set(SP + 8, REQUEST);
    set(
        SP + 12,
        if matching {
            u32::from_le_bytes(fill)
        } else {
            0x5555_aaaa
        },
    );
    regions
}

#[test]
fn the_table_is_sorted() {
    assert!(METHODS.windows(2).all(|m| m[0].entry < m[1].entry));
    assert_eq!(entries().count(), 33);
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 1291);
}

#[test]
fn narrow_inc_and_dec_keep_carry() {
    for carry in [0, 1] {
        let mut cpu = CpuAbi {
            eflags: 2 | carry,
            ..CpuAbi::default()
        };
        assert_eq!(inc16(&mut cpu, 0x7fff), 0x8000);
        assert_eq!(cpu.eflags, 2 | carry | 0x4 | 0x10 | 0x80 | 0x800);
        assert_eq!(dec(&mut cpu, 0x8000, 16), 0x7fff);
        assert_eq!(cpu.eflags, 2 | carry | 0x4 | 0x10 | 0x800);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_retail_registers_flags_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    ram.bytes.resize((HEAP + HEAP_LEN) as usize, 0);
    let mut mem = Guest::new();
    for at in GLOBALS.into_iter().chain([TIME_PAGE]) {
        mem.map_zeroed(at, 0x1000, Permissions::RW).unwrap();
    }
    mem.map_zeroed(HEAP, HEAP_LEN, Permissions::RW).unwrap();
    for method in METHODS {
        let entry = method.entry;
        let bytes = image.xbe.bytes_at(entry, method.len).unwrap();
        assert_eq!(fnv1a(bytes), method.hash, "{entry:#x}");
        for (fill, matching) in FILLS.into_iter().flat_map(|f| [(f, false), (f, true)]) {
            for eflags in [2, 0xad7] {
                let start = regions(fill, matching);
                for (base, bytes) in &start {
                    assert!(ram.load(*base, bytes));
                    mem.write_bytes(*base, bytes, 1).unwrap();
                }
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
                    eflags,
                    ..CpuAbi::default()
                };
                let mut oracle = lifted::cpu::to_interp(&cpu);
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 64, |c| c.eip == STOP)
                    .unwrap();
                let transfer = method.answer(&mut cpu, &mut mem).unwrap();
                let case = format!("{entry:#x} {fill:?} {matching} {eflags:#x}");
                assert_eq!(transfer, TransferAbi::ret(STOP), "{case}");
                cpu.eip = transfer.target_pc;
                assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
                for (base, bytes) in &start {
                    let retail = &ram.bytes[*base as usize..*base as usize + bytes.len()];
                    crate::callback_abi::assert_memory(&mem, *base, retail, &case);
                }
            }
        }
    }
}
