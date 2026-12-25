use super::*;
use super::bitmap::{ONE, SECONDS_PER_TICK, TIME, UNSIGNED_BIAS};
use runtime::guest::Permissions;
use runtime::runner::HARNESS_EXIT;

/// The image's float constants and globals, and the scratch heap.
const REGIONS: [(u32, usize); 4] = [
    (0x45_d000, 0x1000),
    (0x4e_0000, 0x4000),
    (0x54_d000, 0x1000),
    (0x60_0000, 0x1_0000),
];
/// The widget, list or scene.
const OBJECT: u32 = 0x60_1000;
/// What an allocation or a constructor returns.
const BUILT: u32 = 0x60_2000;
const VTABLE: u32 = 0x60_3000;
const TEXT_VTABLE: u32 = 0x60_3100;
/// Handlers, list rows, buttons and children.
const NODES: u32 = 0x60_4000;
const BLOCK: u32 = 0x60_5000;
const DATA: u32 = 0x60_6000;
const NAMES: u32 = 0x60_7000;
const ELEMENTS: u32 = 0x60_8000;
const TAG_TABLE: u32 = 0x60_9000;
const DEFINITIONS: u32 = 0x60_a000;
const PLACED: u32 = 0x60_b000;
const OUT: u32 = 0x60_c000;
const SP: u32 = 0x60_f000;
/// Guest methods popping no, one and two arguments.
const VIRTUALS: [(u32, u32); 3] = [(0x30_0000, 0), (0x30_0010, 4), (0x30_0020, 8)];
const CASES: u32 = 96;
const BYTES: usize = 3368;

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), BYTES);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for s in &SITES {
        let end = s.entry + s.len as u32;
        assert!(s.resumes.iter().all(|&pc| pc > s.entry && pc <= end));
    }
}

#[test]
fn a_bitmap_with_no_frames_raises_a_divide_error() {
    use runtime::events::GuestException;
    use runtime::{Dispatch, Event, ExecCtx, Runtime};
    let mut mem = Guest::new();
    mem.map_zeroed(0x60_0000, 0x1_0000, Permissions::RW)
        .unwrap();
    mem.map_zeroed(0x4e_0000, 0x4000, Permissions::RW).unwrap();
    mem.set_u32(TAGS, TAG_TABLE).unwrap();
    mem.set_u32(TAG_TABLE + 8, DEFINITIONS).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        ebp: SP + 0x100,
        esi: OBJECT,
        edi: BLOCK,
        ebx: 4,
        ..CpuAbi::default()
    };
    // Resume after the progress-bar query answered no, with tag index 0.
    let mut ctx = ExecCtx::new(Runtime::new(mem, Dispatch::default()), 1);
    let site = SITES
        .iter()
        .find(|s| s.resumes.contains(&0x2b_03b9))
        .unwrap();
    let transfer = site.invoke(0x2b_03b9, &mut cpu, &mut ctx).unwrap();
    assert!(matches!(
        ctx.event(transfer.event_id),
        Some(Event::GuestException {
            exception: GuestException::DivideError,
            pc: 0x2b_043c,
            saved_eip: 0x2b_043c,
            ..
        })
    ));
    assert_eq!(cpu.eip, 0x2b_043c);
}

/// Four buttons linked both ways, enabled by the bits of `mask` with at least
/// one enabled so that the focus walk ends.
fn buttons(mask: u32, put: &mut dyn FnMut(u32, u32)) {
    let mask = mask | u32::from(mask & 0xf == 0);
    for i in 0..4 {
        let button = NODES + i * 0x80;
        put(button + 0x18, if i < 3 { button + 0x80 } else { 0 });
        put(button + 0x1c, if i > 0 { button - 0x80 } else { 0 });
        put(button + 0x6c, (mask >> i & 1) << 16);
    }
}

/// The scene block, its names and the objects they place.
fn scene(k: u32, put: &mut dyn FnMut(u32, u32)) {
    put(OBJECT + 0x70, if k % 11 == 0 { 0 } else { BLOCK });
    put(BLOCK + 0xc, [0, 1, 2, 3, 4, u32::MAX][k as usize % 6]);
    put(BLOCK + 0x10, NAMES);
    for i in 0..4 {
        put(NAMES + i * 0x20, if k >> i & 1 == 1 { 0 } else { 0x61 });
    }
    put(OBJECT_TABLE, DATA);
    put(DATA + 0x44, ELEMENTS);
    put(TAGS, TAG_TABLE);
    for i in 0..4 {
        let element = ELEMENTS + i * 0xc;
        put(element, u32::from(i == 2 && k % 2 == 1) << 24);
        put(element + 8, PLACED + i * 0x100);
        put(PLACED + i * 0x100, 0xe170_0000 | i);
        put(TAG_TABLE + i * 0x10 + 8, DEFINITIONS + i * 0x100);
    }
}

/// A callee's result registers and the one word it writes, if any.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let (eax, ecx, ebx, esi) = (cpu.eax, cpu.ecx, cpu.ebx, cpu.esi);
    cpu.ecx = 0x4444_0000 | k;
    cpu.edx = 0xdead_0000 | k;
    let flag = |on: bool| 0xabcd_ef00 | u32::from(on);
    let built = |on: bool| if on { BUILT } else { 0 };
    let mut write = None;
    cpu.eax = match target {
        ALLOCATE => built(k % 5 != 0),
        0x2b_01eb | 0x2a_fd97 => built(k % 4 != 1),
        0x2b_1111 => built(k % 4 != 2),
        0x2b_ac52 | 0x2b_ac6a => built(k % 7 != 0),
        0x22_fa30 => built((eax / 0x38 + k) % 3 != 0),
        0x2b_af38 => built((ebx / 0x24 + k) % 3 != 0),
        0x2b_af5d => built(k % 3 != 0),
        0x2b_aeb1 => built((esi + k) % 3 != 0),
        BOUNDS => {
            // A rectangle that is sometimes inside out.
            let words = (ecx >> 3).wrapping_add(k).wrapping_mul(0x9e37_79b9);
            write = Some((eax, words & 0x80ff_80ff));
            0x5500_0000 | k
        }
        0x2b_afa4 => {
            write = Some((ecx, 0x0040_0010 | k));
            0x5500_0000 | k
        }
        0x24_bbf3 if k % 5 == 0 => 0,
        0x24_bbf3 => BLOCK,
        FIND_MARKER => {
            let index = ((eax >> 5).wrapping_add(k)) % 4;
            if index == 3 { 0xffff } else { index }
        }
        PLACED_OBJECT if (eax + k) % 5 == 0 => u32::MAX,
        PLACED_OBJECT => 0x1230_0000 | (eax & 3),
        0x2b_0a48 | 0x2b_12ba => flag((ecx >> 6).wrapping_add(k) % 3 == 0),
        0x2b_0a68 => flag(k / 2 % 2 == 1),
        0x22_eeee | 0x13_7550 => u32::from(k % 3 != 0),
        0x32_2b0c => k % 3 * 7,
        0x2b_0b19 => DATA,
        // The text interface of a widget.
        0x30_0000 => DATA,
        _ => 0x5500_0000 | k,
    };
    write
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    let n = k as usize;
    cpu.x87.control = 0x37f;
    put(SP, HARNESS_EXIT);
    for i in 1..5 {
        put(SP + i * 4, 0x1000_0000 | (k << 4) | i);
    }
    put(UNSIGNED_BIAS, 4_294_967_296.0f32.to_bits());
    put(ONE, 1.0f32.to_bits());
    put(SECONDS_PER_TICK, (1.0f32 / 30.0).to_bits());
    put(0x45_dccc, 1.0f32.to_bits());
    put(TIME, 1000);
    put(OBJECT, VTABLE);
    put(BUILT, VTABLE);
    put(VTABLE + 0x1c, VIRTUALS[1].0);
    put(VTABLE + 0x3c, VIRTUALS[0].0);
    put(VTABLE + 0x44, VIRTUALS[0].0);
    put(DATA, TEXT_VTABLE);
    put(TEXT_VTABLE + 4, VIRTUALS[1].0);
    match entry {
        0x22_cced | 0x22_f5a1 | 0x2b_ac9a => {
            cpu.ecx = OBJECT;
            put(SP + 4, k % 2);
        }
        0x23_0374 => {
            cpu.eax = OBJECT;
            put(OBJECT + 0x40, (k % 4) << 16);
            let start = [1000, 990, 900, 0, 2000, 1000 - k][n / 4 % 6];
            put(OBJECT + 0x4c, start);
            put(OBJECT + 0x54, [0, 100, 50, 7, 0x8000_0001][n / 3 % 5]);
        }
        0x24_bc12 => {
            cpu.esi = OBJECT;
            put(SP + 4, k / 2 % 2);
            put(OBJECT + 0x14, if k % 7 == 6 { 0 } else { NODES });
            put(BLOCK + 4, (k % 4) << 16 | 1);
            for i in 0..5 {
                let row = NODES + i * 0x80;
                put(row + 0x18, if i < k % 5 { row + 0x80 } else { 0 });
            }
        }
        0x24_c7c1 | 0x24_c7e4 => {
            cpu.eax = OUT;
            let method = VIRTUALS[if entry == 0x24_c7c1 { 1 } else { 2 }].0;
            let count = k % 4;
            put(OUT, if count == 0 { 0 } else { NODES + 4 });
            for i in 0..3 {
                let handler = NODES + i * 0x40;
                let next = if i + 1 < count { handler + 0x44 } else { 0 };
                put(handler, VTABLE);
                put(handler + 8, next);
            }
            put(VTABLE, method);
        }
        0x25_3b1a => {
            cpu.edi = OBJECT;
            put(SP + 4, if k % 4 == 0 { u32::MAX } else { k });
        }
        0x2b_0328 => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x20, k << 16 | (100 + k));
            put(OBJECT + 0x70, if k % 7 == 0 { 0 } else { BLOCK });
            put(OBJECT + 0x74, 970);
            put(OBJECT + 0x78, if k % 2 == 0 { 0 } else { 900 });
            let offset = [-2.5f32, 0.25, 3.5, 0.0, 1.0];
            put(OBJECT + 0x7c, offset[n % 5].to_bits());
            put(OBJECT + 0x80, offset[n / 5 % 5].to_bits());
            put(OBJECT + 0x84, [-0.5f32, 0.5, 2.0][n / 4 % 3].to_bits());
            put(BLOCK + 0xc, 10);
            put(BLOCK + 0x10, [0.0f32, 0.5, -0.5][n % 3].to_bits());
            put(BLOCK + 0x14, [1.0f32, -1.0, 0.0][n / 3 % 3].to_bits());
            put(BLOCK + 0x1c, if k % 5 == 0 { u32::MAX } else { k % 4 });
            put(BLOCK + 0x24, [0.0f32, 30.0, 1.0][n % 3].to_bits());
            put(BLOCK + 0x28, 200 + k);
            put(TAGS, TAG_TABLE);
            for i in 0..4 {
                put(TAG_TABLE + i * 0x10 + 8, DEFINITIONS + i * 0x100);
                put(DEFINITIONS + i * 0x100 + 0x44, 1 + i);
            }
        }
        0x2b_0b5e => {
            cpu.eax = OBJECT;
            cpu.edi = BLOCK;
        }
        0x2b_0b96 => cpu.ecx = OBJECT,
        0x2b_0eeb => {
            cpu.edi = OBJECT;
            scene(k, put);
        }
        0x2b_0f76 => {
            put(SP + 4, OBJECT);
            scene(k, put);
            // Placement reads the scene's count without checking for a scene.
            put(OBJECT + 0x70, BLOCK);
        }
        0x2b_102f => {
            cpu.esi = OBJECT;
            put(SP + 4, OUT);
            scene(k, put);
            put(OBJECT + 0x70, BLOCK);
        }
        0x2b_10a3 => {
            cpu.eax = if k % 5 == 0 { 0 } else { BLOCK };
            cpu.ebx = OBJECT;
            put(BLOCK + 4, [1, 2, 0xff][n % 3]);
            put(SP + 4, [1, 2, u32::MAX][n / 2 % 3]);
        }
        0x2b_1111 => {
            cpu.eax = OBJECT;
            cpu.ebx = BLOCK;
            put(BLOCK + 0x10, if k % 2 == 0 { u32::MAX } else { k });
        }
        0x2b_116a => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x70, if k % 2 == 0 { 0 } else { BLOCK });
        }
        0x2b_1179 => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x70, BLOCK);
            put(BLOCK + 0x18, if k % 5 == 0 { u32::MAX } else { k % 4 });
            put(TAGS, TAG_TABLE);
            for i in 0..4 {
                put(TAG_TABLE + i * 0x10 + 8, DEFINITIONS);
            }
        }
        0x2b_12ba => {
            cpu.eax = OBJECT;
            put(OBJECT + 0x70, if k % 3 == 0 { 0 } else { BLOCK });
        }
        0x2b_12ca => {
            cpu.eax = OBJECT;
            cpu.ecx = if k % 2 == 0 { 0xffff } else { k };
            put(SP + 4, DATA);
            put(OBJECT + 0x70, if k % 6 == 0 { 0 } else { BLOCK });
            put(BLOCK, k / 2);
        }
        0x2b_41bc => cpu.eax = OBJECT,
        0x2b_41db => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x14, if k % 2 == 0 { 0 } else { BUILT });
        }
        0x2b_41ea => {
            cpu.ecx = OBJECT;
            put(SP + 4, OUT);
            put(OUT, [2, 4, 5, 1][n % 4]);
            buttons(k / 4, put);
            let focused = NODES + (k / 8 % 4) * 0x80;
            put(OBJECT + 0x70, if k % 9 == 0 { 0 } else { focused });
        }
        0x2b_ac52 | 0x2b_ac6a => cpu.esi = OBJECT,
        0x2b_ac82 => cpu.ecx = OBJECT,
        0x2b_acbc => {
            cpu.edi = OUT;
            put(SP + 4, OBJECT);
            put(SP + 8, BLOCK);
            let count = |shift: u32| [0, 1, 2, u32::MAX][(k / shift % 4) as usize];
            put(BLOCK + 0x1c, count(1));
            put(BLOCK + 0x20, DATA);
            put(BLOCK + 0x24, count(2));
            put(BLOCK + 0x28, DATA + 0x100);
            put(BLOCK + 0x2c, count(3));
            put(BLOCK + 0x30, DATA + 0x200);
            put(BLOCK + 0x34, count(5));
            put(BLOCK + 0x38, NAMES);
            for i in 0..3 {
                let models = [0, 1, 2, 0xff][((k + i) % 4) as usize];
                put(NAMES + i * 0x18 + 0x10, models << 8);
            }
        }
        0x2b_aeb1 => {
            cpu.ebx = OUT;
            put(OUT, k / 2 % 2 * 0x10);
        }
        0x2b_afa4 => {
            cpu.eax = OBJECT;
            cpu.ecx = OUT;
            put(OBJECT + 0x14, if k % 6 == 0 { 0 } else { NODES });
            for i in 0..4 {
                let child = NODES + i * 0x80;
                put(child + 4, [8, 9, 7][((k + i) % 3) as usize]);
                put(child + 0x18, if i < k % 4 { child + 0x80 } else { 0 });
            }
        }
        _ => {}
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_widget_method_matches_retail_cpu_memory_and_calls() {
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
