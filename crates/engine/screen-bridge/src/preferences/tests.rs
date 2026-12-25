use super::*;
use runtime::guest::Permissions;
use runtime::runner::HARNESS_EXIT;
use runtime::{Dispatch, Event, ExecCtx, Runner, Runtime};

/// The image words the bodies read and write, and the scratch heap.
const REGIONS: [(u32, usize); 2] = [(0x54_d000, 0x6000), (0x60_0000, 0x1_0000)];
/// The screen; the emblem screen reads up to `+a9fh`.
const OBJECT: u32 = 0x60_1000;
const WIDGET: u32 = 0x60_2000;
const LIST: u32 = 0x60_3000;
const ROW_ITEMS: u32 = 0x60_3800;
const VTABLE: u32 = 0x60_4000;
const HANDLE: u32 = 0x60_5000;
const CHAIN: u32 = 0x60_5100;
const EVENT: u32 = 0x60_6000;
const GAME: u32 = 0x60_7000;
const ITERATED: u32 = 0x60_8000;
const NODES: u32 = 0x60_9000;
const SP: u32 = 0x60_f000;
/// The vtable slots `+30h` and `+2ch`.
const VIRTUALS: [(u32, u32); 2] = [(0x30_0000, 0), (0x30_0010, 0)];
const CASES: u32 = 110;

/// The recursive walk makes no call the shared harness can observe, so it is
/// compared on its own.
const ALL: &[Site] = &SITES;
const SPLIT: (&[Site], &[Site]) = ALL.split_at(13);
const AFTER: &[Site] = SPLIT.1.split_at(1).1;

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 3229);
    assert_eq!(SPLIT.1[0].entry, 0x2b_730e);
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

/// The differential never answers an allocation with zero, since retail then
/// writes through address `6ch`.
#[test]
fn a_failed_pane_allocation_faults_on_the_shown_flag() {
    let mut mem = Guest::new();
    mem.map_zeroed(0x60_0000, 0x1_0000, Permissions::RW)
        .unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        ..CpuAbi::default()
    };
    let fault = panes::pane_load(0x2b_72f0, &mut cpu, &mut mem).unwrap_err();
    assert_eq!((fault.addr, fault.len), (0x6c, 1));
    assert_eq!((cpu.eip, cpu.esp), (0x2b_7307, SP));
}

/// A callee's result registers and the one word it writes, if any.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let mut write = None;
    let edx = cpu.edx;
    let mut clobber = 0xdead_0000 | k;
    cpu.eax = match target {
        ALLOCATE => OBJECT,
        // The pane loader writes `+6ch` of the screen its constructor returns.
        0x2b_7269 => OBJECT,
        NEW_DATA => LIST,
        // The team list counts its rows in EBP and checks for no row.
        ADD_ROW if cpu.ebp <= 8 && (k + cpu.ebp) % 3 == 0 => u32::MAX,
        ADD_ROW if cpu.ebp <= 8 => cpu.ebp,
        ADD_ROW => k << 16 | k % 8,
        FIND_CHILD if k % 4 == 0 => 0,
        FIND_CHILD => WIDGET,
        BIND_LOADER => {
            // As retail: the zero pushed for the loader, and EDX zero so the
            // row word is compared with it.
            write = Some((cpu.ecx.wrapping_add(0x1c), 0));
            clobber = 0;
            0x5500_0000 | k
        }
        0x19_a161 => k % 4,
        // One item, then the end.
        0x2b_2327 if cpu.eax == LIST => {
            write = Some((cpu.edi, ITERATED));
            1
        }
        0x2b_2327 => 0,
        0x6_c7e0 => k % 2,
        0x6_49c0 => GAME,
        0x15_7a40 => k * 37,
        0x16_bae0 if k % 5 == 0 => 0,
        FOCUSED_ITEM if k % 3 == 0 => u32::MAX,
        FOCUSED_ITEM => k % 4,
        0x1a_2c81 => k % 4,
        0xb_fe60 => (k ^ edx) & 1,
        0x15_3850 => k / 2 % 2,
        _ => 0x5500_0000 | k,
    };
    cpu.ecx = 0x4444_0000 | k;
    cpu.edx = clobber;
    write
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    let n = k as usize;
    put(SP, HARNESS_EXIT);
    put(HANDLE, CHAIN);
    put(CHAIN + 4, [0, 1, 2, 31, 32, 33][n % 6]);
    put(OBJECT, VTABLE);
    put(OBJECT + 0x70, LIST);
    put(VTABLE + 0x30, VIRTUALS[0].0);
    put(VTABLE + 0x2c, VIRTUALS[1].0);
    put(LIST + 0x20, [0, 1, 3, u32::MAX][n % 4]);
    put(LIST + 0x44, ROW_ITEMS);
    put(GAME + 0x48, (k % 2) | (k / 2 % 2) << 5);
    put(0x54_e5d4, if k % 2 == 0 { u32::MAX } else { 5 });
    for global in [0x54_e6d8, 0x54_e729] {
        put(global, k % 5);
    }
    match entry {
        0x2b_463d => cpu.ecx = OBJECT,
        0x2b_48c2 | 0x2b_4ce1 | 0x2b_51ee | 0x2c_b3e0 => {
            cpu.esi = OBJECT;
            put(SP + 4, HANDLE);
        }
        0x2b_49e6 | 0x2b_4dcd | 0x2b_52e4 => put(SP + 4, HANDLE),
        0x2b_4a4d => {
            cpu.ecx = OBJECT;
            put(SP + 4, HANDLE);
            put(SP + 8, EVENT);
            put(EVENT, if k % 9 == 8 { u32::MAX } else { k % 4 });
            put(ROW_ITEMS + (k % 4) * 4, (k / 4 % 7) << 16);
        }
        0x2b_52d5 | 0x2c_5de8 | 0x2c_5f3c | 0x2c_8e7d | 0x2c_b144 => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0xa9c, k % 2);
        }
        0x2b_5361 => {
            cpu.esi = OBJECT;
            put(ITERATED, (k / 2 % 4) << 16);
        }
        0x2b_7269 => {
            cpu.eax = OBJECT;
            put(SP + 4, 1);
            put(SP + 8, 2);
        }
        0x2b_7289 => {
            cpu.ecx = OBJECT;
            if k % 5 == 4 {
                cpu.eflags |= 0x400;
            }
        }
        0x2b_72e6 => {
            put(SP + 4, EVENT);
            put(EVENT + 4, 1);
            put(EVENT + 8, 2);
        }
        0x2b_ba8c => {
            cpu.eax = HANDLE;
            put(SP + 4, k % 4);
        }
        0x2c_5e02 | 0x2c_5f56 | 0x2c_8eaa | 0x2c_b0d3 | 0x2c_b470 => {
            put(SP + 4, OBJECT);
            put(OBJECT + 0x70, 0xabcd_0000 | (k % 6));
        }
        0x2c_5e42 | 0x2c_5fab => {
            cpu.ecx = OBJECT;
            put(SP + 4, HANDLE);
            put(SP + 8, EVENT);
            put(EVENT, k % 5);
            put(OBJECT + 0x188, k / 5 % 2);
            put(OBJECT + 0x288, k / 5 % 2);
        }
        0x2c_8cfc => {
            cpu.ecx = OBJECT;
            put(SP + 4, HANDLE);
            put(SP + 8, EVENT);
            put(EVENT, k % 8);
        }
        0x2c_8ef5 | 0x2c_b4a2 => {
            cpu.ecx = OBJECT;
            put(SP + 8, EVENT);
            put(EVENT, k % 4);
        }
        0x2c_b018 => {
            cpu.esi = OBJECT;
            put(SP + 4, HANDLE);
            put(SP + 8, k % 2);
        }
        0x2c_b102 => {
            cpu.ecx = OBJECT;
            put(SP + 8, EVENT);
            put(OBJECT + 0x2a0, k % 2);
        }
        0x2c_b174 => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x40, (k % 4) << 16);
            put(OBJECT + 0xa9c, k / 4 % 2);
        }
        0x2c_b1d4 => {
            cpu.ecx = OBJECT;
            put(SP + 4, EVENT);
            put(EVENT, if k % 7 == 0 { 4 } else { 5 });
            put(EVENT + 8, 1 + k % 3);
            put(OBJECT + 0xa9c, k / 3 % 2);
        }
        0x2c_b200 => {
            cpu.edx = EVENT;
            put(SP + 4, k % 3);
            if k % 5 == 4 {
                cpu.eflags |= 0x400;
                cpu.edx = EVENT + 0x100;
            }
        }
        0x2c_b220 => {
            cpu.edx = EVENT + 0x100;
            cpu.ecx = k;
            if k % 5 == 4 {
                cpu.eflags |= 0x400;
            }
        }
        0x2c_b4e2 => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x40, (k % 4) << 16);
        }
        _ => {}
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_preference_screen_method_matches_retail_cpu_memory_and_calls() {
    for sites in [SPLIT.0, AFTER] {
        crate::harness::compare(
            sites,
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
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_pane_walk_marks_the_same_widgets_as_retail() {
    const ENTRY: u32 = 0x2b_730e;
    let image = crate::harness::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(0x60_0000..0x61_0000);
    // A root with two children, the first with a child of its own.
    let node = |i: u32| NODES + i * 0x100;
    let words = [
        (SP, HARNESS_EXIT),
        (SP + 4, node(0)),
        (node(0) + 0x14, node(1)),
        (node(0) + 0x18, 0),
        (node(0) + 0x40, 0x1234_5678),
        (node(1) + 0x14, node(3)),
        (node(1) + 0x18, node(2)),
        (node(1) + 0x40, 0),
        (node(2) + 0x14, 0),
        (node(2) + 0x18, 0),
        (node(2) + 0x40, u32::MAX),
        (node(3) + 0x14, 0),
        (node(3) + 0x18, 0),
        (node(3) + 0x40, 0x0001_0000),
    ];
    let mut mem = Guest::new();
    mem.map_zeroed(0x60_0000, 0x1_0000, Permissions::RW)
        .unwrap();
    mem.map_zeroed(0x1_0000, 0x40_0000, Permissions::RX)
        .unwrap();
    for (at, value) in words {
        assert!(ram.load(at, &value.to_le_bytes()));
        mem.set_u32(at, value).unwrap();
    }
    let mut cpu = CpuAbi {
        eip: ENTRY,
        esp: SP,
        esi: 0x3333,
        mxcsr: 0x1f80,
        eflags: 0x2,
        ..CpuAbi::default()
    };
    cpu.x87.tag = 0xffff;

    let mut oracle = lifted::cpu::to_interp(&cpu);
    lifted::code::run_until(&mut code, &mut oracle, &mut ram, 1_000, |c| {
        c.eip == HARNESS_EXIT
    })
    .unwrap();

    let mut dispatch = Dispatch::default();
    guest_callback::site::install(
        &mut dispatch,
        "screen",
        &SITES,
        |at, len| image.xbe.bytes_at(at, len).ok(),
        std::iter::once(ENTRY),
    )
    .unwrap();
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let result = Runner { max_transfers: 64 }.run(&mut cpu, &mut ctx, ENTRY);
    assert!(matches!(
        ctx.event(result.event_id),
        Some(Event::HarnessExit)
    ));
    assert_eq!(cpu, lifted::cpu::from_interp(&oracle));
    lifted::memory::assert_memory(
        &rt.memory(),
        0x60_0000,
        &ram.bytes[0x60_0000..0x61_0000],
        "pane walk",
    );
}
