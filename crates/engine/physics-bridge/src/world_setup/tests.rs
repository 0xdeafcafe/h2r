use super::*;
use runtime::{CpuAbi, Guest, TransferAbi, guest::Permissions, runner::HARNESS_EXIT};

/// The x87 constants, the globals and the heap.
const REGIONS: [(u32, usize); 3] = [(0x45_d000, 0x1000), (0x48_0000, 0x1000), HEAP];
const HEAP: (u32, usize) = (0x60_0000, 0x1_0000);
const SP: u32 = 0x60_f000;
const CASES: u32 = 192;

const FS: u32 = 0x60_0100;
const WORLD: u32 = 0x60_1000;
const CONFIG: u32 = 0x60_2000;
const ENTITY: u32 = 0x60_3000;
const ALLOCATOR: u32 = 0x60_3800;
const ALLOCATOR_VT: u32 = 0x60_3880;
const ERRORS: u32 = 0x60_3900;
const ERRORS_VT: u32 = 0x60_3940;
const BROAD: u32 = 0x60_3a00;
const BROAD_VT: u32 = 0x60_3a40;
const PHASE: u32 = 0x60_3b00;
/// Entities whose pairs are collected, 100h apart.
const PROXIES: u32 = 0x60_4000;
/// The constructor's allocations, 100h apart.
const BLOCKS: u32 = 0x60_5000;
const BLOCK_VT: u32 = 0x60_6000;

/// The constructor's `[esp + 44h]`: the construction record's capacity word.
const RECORD_CAPACITY: u32 = 0x60_ed34;
/// The removal's `esp` between its calls: the unwind frame, 38h of locals and
/// four saved registers below the entry's.
const REMOVAL_FRAME: u32 = SP - 0x54;
/// The removal's inline pair storage, `[esp + 38h]`.
const INLINE_PAIRS: u32 = REMOVAL_FRAME + 0x38;

const DEAD_RESUME: u32 = 0x30_e264;

const ALLOCATE: u32 = 0x30_0000;
const FREE: u32 = 0x30_0010;
const REPORT: u32 = 0x30_0020;
const DELETE: u32 = 0x30_0030;
const QUERY: u32 = 0x30_0040;
const VIRTUALS: [(u32, u32); 5] = [
    (ALLOCATE, 8),
    (FREE, 0xc),
    (REPORT, 0x14),
    (DELETE, 4),
    (QUERY, 8),
];

type Put<'a> = &'a mut dyn FnMut(u32, u32);

fn pick<const N: usize>(values: [u32; N], k: u32) -> u32 {
    values[k as usize % N]
}

fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let esp = cpu.esp;
    cpu.eax = match target {
        // The stream insertions and constructors return their receiver.
        0x2d_8f10 | 0x2d_8f60 | 0x2d_8fb0 | 0x2d_90e0 | 0x2e_5fd0 | 0x31_1ba0
        | 0x31_71a0 | 0x31_9080 | 0x37_2a40 => cpu.ecx,
        0x2e_4f70 => BROAD,
        _ => 0x5500_0000 | k,
    };
    cpu.ecx = 0x4444_0000 | k;
    cpu.edx = 0xdead_0000 | k;
    match target {
        ALLOCATE => {
            // XMM7 starts as 55h bytes and nothing here uses it, so it can
            // count allocations identically on both sides.
            let index = u32::from(cpu.xmm[7][0].wrapping_sub(0x55));
            cpu.xmm[7][0] = cpu.xmm[7][0].wrapping_add(1);
            // Only the four-byte listener may be null without faulting.
            cpu.eax = if index == 1 && k % 5 == 0 {
                0
            } else {
                BLOCKS + 0x100 * index
            };
            None
        }
        0x27_9740 => {
            cpu.eax = 0x5500_0000 | (k & 1);
            None
        }
        // The broad phase reports how many overlaps it found.
        QUERY => Some((esp + 0x20, pick([1, 2, 0], k / 2))),
        // The collector reports how many pairs it gathered.
        0x37_28c0 => Some((esp + 0x48, k / 6 % 4)),
        _ => None,
    }
}

fn floats(at: u32, words: u32, k: u32, put: Put) {
    for i in 0..words {
        let value = (i as f32 - 7.0) * 0.3 + (k % 7) as f32 * 0.1 + 1.0 / 3.0;
        put(at + 4 * i, value.to_bits());
    }
}

fn construction(k: u32, put: Put) {
    put(SP + 4, CONFIG);
    put(SP + 8, if k % 3 == 0 { 0x1234 } else { 0x4f4c });
    floats(CONFIG, 0x24, k, put);
    put(CONFIG + 0x14, pick([9, 0xffff_fff9, 0x8000_0000, 0], k));
    put(CONFIG + 0x4c, 1 + k % 5);
    put(CONFIG + 0x50, (k % 3) << 8 | k / 2 % 2);
    put(0x45_dbbc, 1.5f32.to_bits());
    put(0x45_dbc0, 1.0f32.to_bits());
    put(ERRORS, ERRORS_VT);
    put(0x48_0178, ERRORS);
    put(ERRORS_VT + 8, REPORT);
    // The third allocation is the shape collection, which may be destroyed.
    put(BLOCKS + 0x200, BLOCK_VT);
    put(BLOCKS + 0x204, pick([1, 2, 0, 0x8000], k / 4) << 16);
    put(BLOCK_VT, DELETE);
    put(
        RECORD_CAPACITY,
        if k % 2 == 0 { k % 5 } else { 0x8000_0008 },
    );
}

fn removal(k: u32, put: Put) {
    put(SP + 4, ENTITY);
    put(WORLD + 0x234, 0x10 + k);
    put(WORLD + 0xc4, BROAD);
    put(BROAD, BROAD_VT);
    put(BROAD_VT + 0xc, QUERY);
    put(WORLD + 0x138, PHASE);
    put(WORLD + 0xd0, pick([0, 0x60_7000], k / 8));
    put(ENTITY + 0xc, if k % 16 == 15 { 0 } else { 1 + k });
    put(ENTITY + 0x40, k % 2);
    for i in 0..4 {
        let proxy = PROXIES + 0x100 * i;
        put(INLINE_PAIRS + 4 * i, proxy);
        put(proxy + 0x8c, 0x1111_0000 | i);
        put(proxy + 0x90, i + 1);
        put(proxy + 0x94, pick([4, 0x8000_0004, 0], k + i));
    }
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: Put) {
    put(SP, HARNESS_EXIT);
    cpu.fs_base = FS;
    cpu.ecx = WORLD;
    put(FS, 0x1234_0000 | k);
    put(MEMORY, ALLOCATOR);
    put(ALLOCATOR, ALLOCATOR_VT);
    put(ALLOCATOR_VT + 0x10, ALLOCATE);
    put(ALLOCATOR_VT + 0x14, FREE);
    match entry {
        0x31_01c0 => construction(k, put),
        _ => removal(k, put),
    }
}

/// The state retail would hold on return from the call that cannot run: the
/// collector filled with one to four pairs, the one at EDI just removed and the
/// call's three arguments still on the stack.
fn resume_world(entry: u32, k: u32, cpu: &mut CpuAbi, put: Put) {
    world(entry, k, cpu, put);
    let count = 1 + k % 4;
    let index = k / 4 % count;
    let pair = PROXIES + 0x100 * index + 0x8c;
    let frame = REMOVAL_FRAME;

    // The unwind frame the entry linked, over the previous head.
    let link = SP - 0xc;
    put(FS, link);
    put(link, 0x1234_0000 | k);
    put(SP - 8, REFERENCES[1]);
    put(SP - 4, 1);

    // The entry's EDI, ESI, EBP and EBX, and its argument.
    for (slot, value) in [cpu.edi, cpu.esi, cpu.ebp, cpu.ebx].into_iter().enumerate() {
        put(frame + 4 * slot as u32, value);
    }
    put(SP + 4, ENTITY);

    // The collector: vtable, the entity's collidable and the pair array.
    put(frame + 0x24, 0x41_38f0);
    put(frame + 0x28, ENTITY + 0xc);
    put(frame + 0x2c, INLINE_PAIRS);
    put(frame + 0x30, count);
    put(frame + 0x34, 0x8000_0004);
    put(PHASE + 0x24, PHASE + 0x100);

    // `push 8; push eax; push esi` under the returned call.
    put(frame - 4, 8);
    put(frame - 8, 0);
    put(frame - 0xc, pair);

    cpu.eip = DEAD_RESUME;
    cpu.esp = frame - 0xc;
    cpu.eax = 0x5500_0000 | k;
    cpu.ecx = 0x4444_0000 | k;
    cpu.edx = 0xdead_0000 | k;
    cpu.ebx = 0;
    cpu.esi = pair;
    cpu.edi = index;
    cpu.ebp = ENTITY;
}

fn fixture() -> crate::harness::Fixture {
    crate::harness::Fixture {
        virtuals: &VIRTUALS,
        regions: &REGIONS,
        sp: SP,
        cases: CASES,
        world,
        answer,
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_world_constructor_matches_retail_cpu_memory_and_calls() {
    crate::harness::compare(&SITES[1..], &CALLEES, &REFERENCES, fixture());
}

/// Every case from the entry, then every case again from the dead resume, which
/// the entry cannot reach.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn broad_phase_removal_matches_retail_cpu_memory_and_calls() {
    crate::harness::compare_with_resume(
        &SITES[..1],
        &CALLEES,
        &REFERENCES,
        fixture(),
        DEAD_RESUME,
        resume_world,
    );
}

/// `and eax, 7FFFFFFFh; jge` always jumps, and no branch of the body lands in
/// the block it skips.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_skipped_call_is_unreachable_in_the_retail_body() {
    let xbe = &crate::harness::image().xbe;
    assert_eq!(
        xbe.bytes_at(0x30_e245, 10).unwrap(),
        [0x8b, 0x46, 0x08, 0x25, 0xff, 0xff, 0xff, 0x7f, 0x7d, 0x18]
    );
    let dead = 0x30_e24f..0x30_e267;
    // Every branch in the body: its address and length.
    for (at, len) in [
        (0x30_e180, 6),
        (0x30_e1a0, 6),
        (0x30_e1a9, 6),
        (0x30_e1e9, 2),
        (0x30_e1ee, 2),
        (0x30_e221, 2),
        (0x30_e24d, 2),
        (0x30_e271, 2),
        (0x30_e280, 2),
    ] {
        let bytes = xbe.bytes_at(at, len).unwrap();
        let offset = if len == 2 {
            i32::from(bytes[1] as i8)
        } else {
            i32::from_le_bytes(bytes[2..].try_into().unwrap())
        };
        let target = (at + len as u32).wrapping_add_signed(offset);
        assert!(!dead.contains(&target), "{at:#x} enters at {target:#x}");
    }
}

/// The continuation of the call that cannot run, entered directly: it drops
/// the three arguments, empties the array and either takes the next pair or
/// frees the collector.
#[test]
fn the_dead_continuation_rejoins_the_loop() {
    const STACK: u32 = 0x60_8000;
    const PAIRS: u32 = 0x60_8100;
    for (count, target, resume) in [(1, 0x30_dc80, 0x30_e280), (2, 0x31_73f0, 0x30_e245)] {
        let mut mem = Guest::new();
        mem.map_zeroed(HEAP.0, HEAP.1 as u32, Permissions::RW)
            .unwrap();
        mem.set_u32(STACK + 0x30, count).unwrap();
        mem.set_u32(STACK + 0x2c, PAIRS).unwrap();
        mem.set_u32(PAIRS + 4, PROXIES).unwrap();
        mem.set_u32(PROXIES + 4, 7).unwrap();
        let mut cpu = CpuAbi {
            esp: STACK - 0xc,
            esi: PROXIES,
            ..CpuAbi::default()
        };
        let transfer =
            crate::shape_math::run(remove::from_broad_phase, DEAD_RESUME, &mut cpu, &mut mem)
                .unwrap();
        assert_eq!(transfer, TransferAbi::call(target, resume));
        assert_eq!(mem.u32(PROXIES + 4).unwrap(), 0);
        assert_eq!(mem.u32(cpu.esp).unwrap(), resume);
        assert_eq!(cpu.edi, 1);
    }
}

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 2226);
    assert!(SITES[0].entry + SITES[0].len as u32 <= SITES[1].entry);
    for s in &SITES {
        let end = s.entry + s.len as u32;
        assert!(s.resumes.iter().all(|&pc| pc > s.entry && pc < end));
    }
}

#[test]
fn a_fault_reports_its_instruction() {
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP.0, HEAP.1 as u32, Permissions::RW)
        .unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        ecx: 0x7000_0000,
        ..CpuAbi::default()
    };
    let fault =
        crate::shape_math::run(construct::world, 0x31_01c0, &mut cpu, &mut mem).unwrap_err();
    assert_eq!((fault.addr, cpu.eip), (0, 0x31_01cd));
}
