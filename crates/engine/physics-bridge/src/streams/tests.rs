use super::*;
use runtime::{guest::Permissions, runner::HARNESS_EXIT};

const HEAP: (u32, usize) = (0x60_0000, 0x1_0000);
/// The memory manager global and the heap.
const REGIONS: [(u32, usize); 2] = [(0x48_0000, 0x1000), HEAP];
const THIS: u32 = 0x60_1000;
const INNER: u32 = 0x60_2000;
const MANAGER: u32 = 0x60_3000;
const BOOL: u32 = 0x60_4000;
const OUT: u32 = 0x60_4100;
const FS: u32 = 0x60_5000;
const STREAM_VTABLE: u32 = 0x60_6000;
const MANAGER_VTABLE: u32 = 0x60_6100;
const BUFFER: u32 = 0x60_8000;
const SP: u32 = 0x60_f000;

const INNER_IS_OK: u32 = 0x30_0000;
const INNER_READ: u32 = 0x30_0010;
const INNER_SEEK_TELL: u32 = 0x30_0020;
const INNER_SEEK: u32 = 0x30_0030;
const INNER_TELL: u32 = 0x30_0040;
const ALLOCATE: u32 = 0x30_0050;
const FREE: u32 = 0x30_0060;
const DELETE: u32 = 0x30_0070;
const VIRTUALS: [(u32, u32); 8] = [
    (INNER_IS_OK, 4),
    (INNER_READ, 8),
    (INNER_SEEK_TELL, 4),
    (INNER_SEEK, 8),
    (INNER_TELL, 0),
    (ALLOCATE, 12),
    (FREE, 4),
    (DELETE, 4),
];
const CASES: u32 = 48;

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 997);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for s in &SITES {
        let end = s.entry + s.len as u32;
        assert!(s.resumes.iter().all(|&pc| pc > s.entry && pc < end));
    }
}

#[test]
fn a_word_increment_keeps_carry() {
    for (value, flags) in [(0xffff, 0x54), (0x7fff, 0x894), (0x000f, 0x10), (1, 0)] {
        let mut mem = Guest::new();
        mem.map_zeroed(HEAP.0, HEAP.1 as u32, Permissions::RW)
            .unwrap();
        mem.map_zeroed(REGIONS[0].0, REGIONS[0].1 as u32, Permissions::RW)
            .unwrap();
        mem.set_u16(INNER + 6, value).unwrap();
        mem.set_u32(SP + 4, INNER).unwrap();
        mem.set_u32(MEMORY, MANAGER).unwrap();
        mem.set_u32(MANAGER, MANAGER_VTABLE).unwrap();
        mem.set_u32(MANAGER_VTABLE + 8, ALLOCATE).unwrap();
        let mut cpu = CpuAbi {
            esp: SP,
            ecx: THIS,
            fs_base: FS,
            ..CpuAbi::default()
        };
        // The constructor clears CF before the increment.
        construct(0x2d_9c00, &mut cpu, &mut mem).unwrap();
        assert_eq!(mem.u16(INNER + 6).unwrap(), value.wrapping_add(1));
        assert_eq!(cpu.eflags & 0x8d5, flags, "{value:#x}");
    }
}

/// A callee's result registers and the one word it writes, if any.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let mut write = None;
    cpu.eax = match target {
        INNER_IS_OK | INNER_SEEK_TELL => BOOL,
        // The buffered refill reads into its own buffer; the plain skip
        // reads through `this`.
        INNER_READ if cpu.ecx == INNER => match k % 3 {
            0 => cpu.edi,
            1 => cpu.edi / 2,
            _ => 0,
        },
        INNER_READ => match k % 4 {
            0 | 1 => cpu.esi.min(0x200),
            2 => cpu.esi.min(0x200) / 2 + 1,
            _ => 0,
        },
        INNER_TELL => [0x1234, u32::MAX, 0][k as usize % 3],
        // Failing stops the callers' loops; succeeding leaves 64 more
        // bytes: `skip` has `this` in ESI, `read` the new position in EDX.
        REFILL => {
            let end = if cpu.esi == THIS {
                0x140
            } else {
                cpu.edx.wrapping_add(0x40)
            };
            write = Some((THIS + reader::END, end));
            u32::from(k % 4 == 3)
        }
        DEBUG_RELEASE => u32::from((k / 4) % 2 == 0) | 0x5500,
        ALLOCATE => BUFFER,
        _ => 0x1357_9bdf,
    };
    write
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    put(SP, HARNESS_EXIT);
    cpu.ecx = THIS;
    cpu.fs_base = FS;
    put(FS, 0xffff_ffff);
    put(MEMORY, MANAGER);
    put(MANAGER, MANAGER_VTABLE);
    put(MANAGER_VTABLE + 8, ALLOCATE);
    put(MANAGER_VTABLE + 0xc, FREE);
    for (offset, target) in [
        (0, DELETE),
        (method::IS_OK, INNER_IS_OK),
        (method::READ, INNER_READ),
        (method::SEEK_TELL_SUPPORTED, INNER_SEEK_TELL),
        (method::SEEK, INNER_SEEK),
        (method::TELL, INNER_TELL),
    ] {
        put(STREAM_VTABLE + offset, target);
    }
    // `skip_unbuffered` runs on the stream itself.
    put(THIS, STREAM_VTABLE);
    put(INNER, STREAM_VTABLE);
    put(BOOL, u32::from((k / 3) % 2 == 0) | 0x100);

    // (mark, current, limit): none, over the limit, empty, and every
    // padding of the kept bytes, on both signs.
    let (mark, current, limit) = [
        (u32::MAX, 0x40, 0x100),
        (0x10, 0x210, 0x100),
        (0x10, 0x210, 0x400),
        (0x10, 0x233, 0x400),
        (0x300, 0x40, 0x400),
        (0x240, 0x40, 0x400),
        (0, 0x40, 0x100),
        (1, 1, 5),
    ][k as usize % 8];
    let capacity = if k % 11 == 10 { 0 } else { 0x800 };
    let inner = if entry == 0x2d_9ac0 || entry == 0x2d_9b40 {
        if k % 5 == 4 { 0 } else { INNER }
    } else {
        INNER
    };
    let (mut current, mut end) = (current, current + 0x40);
    match entry {
        0x2d_9940 | 0x2d_99d0 => (current, end) = (0x100, 0x100 + [0x40, 0x10, 0][k as usize % 3]),
        0x2d_9a20 if k % 2 == 0 => end = current,
        _ => {}
    }
    let capacity = if entry == 0x2d_9a60 && k % 2 == 0 {
        0
    } else {
        capacity
    };
    for (field, value) in [
        (reader::INNER, inner),
        (reader::BUFFER, BUFFER),
        (reader::CURRENT, current),
        (reader::END, end),
        (reader::CAPACITY, capacity),
        (reader::MARK, mark),
        (reader::MARK_LIMIT, limit),
    ] {
        put(THIS + field, value);
    }
    // The reference count, above the class size.
    put(
        INNER + 4,
        [1, 2, 0x7fff, 0xffff][k as usize % 4] << 16 | 0x20,
    );

    let (first, second) = match entry {
        0x2d_9940 => (
            BUFFER + 0x4000,
            [0, 0x10, 0x40, 0x41, 0x100][k as usize % 5],
        ),
        0x2d_99d0 => ([0, 0x10, 0x40, 0x41, 0x100][k as usize % 5], 0),
        0x2d_9c80 => ([0, 1, 0x200, 0x201, 0x500][k as usize % 5], 0),
        0x2d_9c00 => (INNER, 0x1000 + k),
        // The limit, around the capacity.
        0x2d_9a80 => ([0, 0x800, 0x801, u32::MAX][k as usize % 4], 0),
        0x2d_9b00 => (0x80, k % 3),
        _ => (OUT, 0),
    };
    put(SP + 4, first);
    put(SP + 8, second);
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn readers_match_retail() {
    crate::harness::compare(
        &SITES,
        &CALLEES,
        &REFERENCES,
        crate::harness::Fixture {
            virtuals: &VIRTUALS,
            regions: &REGIONS,
            sp: SP,
            cases: CASES,
            world,
            answer,
        },
    );
}
