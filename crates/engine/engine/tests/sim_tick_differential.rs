//! The tick driver against the lifted `game_tick` (docs/engine/sim-rewrite.md,
//! "The tick driver"): the lifted body runs on the IR interpreter with every
//! callee answered by a stub that writes nothing, and the driver's async
//! body runs on a sparse guest with the same answers. The call transcripts
//! must agree, and so must what each leaves in the game-time record.
//!
//! `phases_run_in_retail_order`: the lifted body's calls, less the four
//! envelope calls, are `SYSTEMS` in order. That covers the odd phase
//! addresses (`0x165dc1`, `0x1917b2`): the transcript names the target the
//! body really reaches.
//! `tick_matches_lifted`: the envelope's calls (the control word, the
//! record's build, before and after) take the same registers and stack
//! arguments, the record is the same place relative to the entry stack, and
//! the tick count moves the same way. The phases' registers are compared
//! too: phase 1's stack argument and `ECX`, `EBX` = record on the rest; the
//! other registers are not (the lifted body keeps callee-saved registers
//! loaded that the driver does not). Both runs seed the tick clock, and the
//! page compare covers its writes. The object rows 10, 12 and 13 are `World`
//! rows over an empty pool: where the lifted body calls the three walks, the
//! driver calls neither them nor `bc470`/`bc820`, only the walks' callouts.
//!
//! `ai_update_matches_lifted`, `hs_update_matches_lifted`,
//! `post_game_matches_lifted`: the Rust phase bodies against their lifted
//! functions, the unported callees stubbed.
//!
//! Needs the user's XBE (`lifted::image`); skipped without it.
#![cfg(feature = "differential")]

use guest_layout::entry::{self, Regs};
use guest_layout::memory::GuestMemory;
use engine::sim_tick::{self, SYSTEMS};
use guest_layout::testing::FakeGuest;
use guest_layout::entry::EntryFuture;
use guest_layout::points;
use ir::interp::{Cpu, FlatMemory, Flow};
use lifted::Code;
use std::sync::Mutex;

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;
const TIME: u32 = 0x0060_0000;
const TICK: u32 = 1234;
/// The tick clock `TICK_CLOCK` points at: inside the game-time page.
const CLOCK: u32 = TIME + 0x100;

/// What one call into the guest saw: the target, the registers the
/// envelope sets, and the first two stack arguments. The record's address
/// is written `RECORD`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    target: u32,
    eax: Option<u32>,
    ecx: Option<u32>,
    ebx: Option<u32>,
    esi: Option<u32>,
    args: [u32; 2],
}

const RECORD: u32 = 0xdead_0000;

/// `_chkstk`, which the lifted body calls to allocate its frame.
const STACK_PROBE: u32 = 0x0032_0560;

fn is_envelope(target: u32) -> bool {
    [
        sim_tick::CONTROL_WORD_FN,
        sim_tick::RECORD_BUILD,
        sim_tick::RECORD_BEFORE,
        sim_tick::RECORD_AFTER,
    ]
    .contains(&target)
        || engine::envelope::GUEST_CALLS.contains(&target)
}

/// The callee's stack cleanup: the record's `before` and phase 1 are
/// `ret 4`.
fn cleanup(target: u32) -> u32 {
    u32::from(target == sim_tick::RECORD_BEFORE || target == SYSTEMS[0].entry) * 4
}

/// The clock's inputs: the tick length at `TIME + 4`, the clock's time and
/// counter. The same values go to the driver's guest.
const LENGTH: f32 = 0.25;

fn seed_clock(mem: &mut FlatMemory) {
    assert!(mem.load(TIME + 4, &LENGTH.to_le_bytes()));
    assert!(mem.load(points::TICK_CLOCK.base, &CLOCK.to_le_bytes()));
    assert!(mem.load(CLOCK + 4, &1.0f32.to_le_bytes()));
    assert!(mem.load(CLOCK + 0x14, &5u32.to_le_bytes()));
}

/// The lifted body, run to its return: every call it makes.
fn lifted_calls() -> Option<(Vec<Seen>, u32, FlatMemory)> {
    let image = lifted::image::Image::get()?;
    let mut mem = image.ram.clone();
    mem.bytes.truncate(RAM);
    let mut code = image.original();
    let base = points::GAME_TICK.base;
    code.prime(base);
    assert!(code.insn(base).is_some(), "GAME_TICK is not in the image");
    assert!(mem.load(STACK, &EXIT.to_le_bytes()));
    assert!(mem.load(points::GAME_TIME.base, &TIME.to_le_bytes()));
    assert!(mem.load(TIME + 8, &TICK.to_le_bytes()));
    seed_clock(&mut mem);
    let mut cpu = Cpu { gpr: [0, 0, 0, 0, STACK, 0, 0, 0], eip: base, eflags: 0x2, ..Default::default() };
    let mut seen = Vec::new();
    // The record, as the lifted body names it: below its entry stack by
    // the frame the lifted body keeps. The first call that takes it tells.
    let mut record = None;
    for _ in 0..2_000_000 {
        match lifted::code::step(&mut code, &mut cpu, &mut mem).unwrap_or_else(|e| panic!("{e}")) {
            Flow::Return { .. } => {
                let tick = mem.read_u32(TIME + 8).unwrap();
                return Some((seen, tick, mem));
            }
            Flow::Call { target, .. } if target == STACK_PROBE => {
                // `_chkstk` (0x320560): it probes the frame's pages and
                // lowers ESP by EAX bytes under its own return address. It
                // is the frame's allocation, not a phase.
                let sp = cpu.gpr[4];
                let next = mem.read_u32(sp).unwrap();
                cpu.gpr[4] = (sp + 4).wrapping_sub(cpu.gpr[0]);
                cpu.eip = next;
            }
            Flow::Call { target, .. } => {
                let sp = cpu.gpr[4];
                let arg = |n: u32| mem.read_u32(sp + 4 + 4 * n).unwrap();
                if target == sim_tick::RECORD_BUILD {
                    record = Some(cpu.gpr[0]);
                }
                let norm = |v: u32| if Some(v) == record { RECORD } else { v };
                seen.push(Seen {
                    target,
                    eax: Some(norm(cpu.gpr[0])),
                    ecx: Some(norm(cpu.gpr[1])),
                    ebx: Some(norm(cpu.gpr[3])),
                    esi: Some(norm(cpu.gpr[6])),
                    args: [norm(arg(0)), norm(arg(1))],
                });
                let next = mem.read_u32(sp).unwrap();
                if target == sim_tick::RECORD_BEFORE {
                    // The before step sets the record's run flag.
                    let rec = arg(0);
                    assert!(mem.load(rec + sim_tick::RUN_FLAG, &[1u8]));
                }
                cpu.gpr[0] = 0;
                cpu.gpr[4] = sp + 4 + cleanup(target);
                cpu.eip = next;
            }
            _ => {}
        }
    }
    panic!("the lifted tick did not return");
}

/// The driver's body, run to its return on a sparse guest.
fn driver_calls() -> (Vec<Seen>, u32, FakeGuest) {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x8000, 0x10000);
    g.put_u32(points::GAME_TIME.base, TIME).put_u32(TIME + 8, TICK).put_f32(TIME + 4, LENGTH);
    g.put_u32(points::TICK_CLOCK.base, CLOCK).put_f32(CLOCK + 4, 1.0).put_u32(CLOCK + 0x14, 5);
    engine::envelope::test_globals(&mut g);
    engine::envelope::test_run(&mut g, true);
    // The object rows walk an empty pool.
    engine::tick_phases::object_walks::test_idle(&mut g);
    let ledger: &'static Mutex<sim_tick::Ledger> = Box::leak(Box::new(Mutex::new(sim_tick::Ledger::new())));
    let f = move |cx: entry::Cx| -> EntryFuture { Box::pin(sim_tick::run_rows(cx, ledger, sim_tick::Present::Always, sim_tick::Bodies::NONE, &sim_tick::Rows::TESTS)) };
    let regs = Regs { esp: STACK, ..Default::default() };
    let record = STACK - sim_tick::RECORD_SIZE;
    let run = entry::testing::run(&f, g, regs, |_, _| Regs::default());
    assert_eq!(run.result, Ok(entry::Ret::new(0, 0)));
    let norm = |v: u32| if v == record { RECORD } else { v };
    let seen = run
        .calls
        .iter()
        .map(|c| Seen {
            target: c.target,
            eax: c.eax.map(norm),
            ecx: c.ecx.map(norm),
            ebx: c.ebx.map(norm),
            esi: c.esi.map(norm),
            args: [c.args.first().copied().map_or(0, norm), c.args.get(1).copied().map_or(0, norm)],
        })
        .collect();
    let tick = run.guest.u32(TIME + 8).unwrap();
    (seen, tick, run.guest)
}

/// The lifted body calls these and the driver does not: the frame's
/// services (`engine::frame_services`) and the `World` rows, which run over
/// the stores and call the guest only for their declared callees. Those
/// callees, which the stubbed lifted body never reaches, are skipped too.
fn driver_skips(target: u32) -> bool {
    engine::frame_services::PHASES.iter().any(|p| p.0 == target)
        || SYSTEMS.iter().any(|p| p.entry == target && matches!(p.run, sim_tick::Run::World(_)))
        || (!SYSTEMS.iter().any(|p| p.entry == target) && SYSTEMS.iter().any(|p| p.callees().iter().any(|c| c.entry == target)))
}

/// The deferred fire `fd910` and the collector `bf380`: what the object
/// rows call over an empty pool.
const WALK_CALLOUTS: [u32; 2] = [0x000f_d910, 0x000b_f380];

#[test]
fn phases_run_in_retail_order() {
    let Some((lifted, _, _)) = lifted_calls() else { return };
    // The lifted body's phase calls are the table's, less phases 24 and 25
    // (the frame's services), which sit after row 23 in the lifted order.
    let phases: Vec<u32> = lifted
        .iter()
        .map(|c| c.target)
        .filter(|&t| !is_envelope(t) && !engine::frame_services::PHASES.iter().any(|p| p.0 == t))
        .collect();
    let want: Vec<u32> = SYSTEMS.iter().map(|p| p.entry).collect();
    assert_eq!(phases, want, "the lifted body's phase calls (both runs set the record's run flag at the before step)");
    let envelope: Vec<u32> = lifted.iter().map(|c| c.target).filter(|&t| is_envelope(t)).collect();
    assert_eq!(
        envelope,
        [
            sim_tick::CONTROL_WORD_FN,
            sim_tick::RECORD_BUILD,
            sim_tick::RECORD_BEFORE,
            sim_tick::RECORD_AFTER
        ]
    );
}

#[test]
fn tick_matches_lifted() {
    let Some((lifted, lifted_tick, lifted_mem)) = lifted_calls() else { return };
    let (ours, our_tick, guest) = driver_calls();
    // What each envelope call takes: the control word's two arguments, the
    // record in `EAX` for the build, on the stack for the before, in `ESI`
    // for the after.
    // The lifted record calls (`682e0`, `683a0`, `684e0`) are the driver's
    // envelope (`engine::envelope`, with its own tests); the control word is
    // the one call both make.
    let envelope = |v: &[Seen]| -> Vec<(u32, [u32; 2])> {
        v.iter()
            .filter(|c| c.target == sim_tick::CONTROL_WORD_FN)
            .map(|c| {
                let taken = match c.target {
                    sim_tick::RECORD_BUILD => [c.eax.unwrap_or(0), 0],
                    sim_tick::RECORD_BEFORE => [c.args[0], 0],
                    sim_tick::RECORD_AFTER => [c.esi.unwrap_or(0), 0],
                    _ => c.args,
                };
                (c.target, taken)
            })
            .collect()
    };
    assert_eq!(envelope(&ours), envelope(&lifted));
    // The phases' registers: phase 1 takes the record on the stack and in
    // ECX, the rest take EBX = record.
    let phase_regs = |v: &[Seen]| -> Vec<(u32, u32, u32, u32)> {
        v.iter()
            .filter(|c| !is_envelope(c.target) && !driver_skips(c.target))
            .map(|c| {
                if c.target == SYSTEMS[0].entry {
                    (c.target, c.args[0], c.ecx.unwrap_or(0), 0)
                } else {
                    (c.target, 0, 0, c.ebx.unwrap_or(0))
                }
            })
            .collect()
    };
    assert_eq!(phase_regs(&ours), phase_regs(&lifted));
    // Rows 10, 12 and 13 are `World` rows: no call to the walks' entries or to
    // the per-object updates `bc470` and `bc820`. Where the lifted body calls
    // `b6f10`, `b7060` and `b7150` (after row 9, the cluster visibility, and
    // before row 14, the game save's update), the driver makes the walks'
    // callouts over the empty pool: the post walk's deferred fire, then the
    // final walk's deferred fire and collector, with `EBX` = record.
    let targets: Vec<u32> = ours.iter().map(|c| c.target).collect();
    for walk in [&points::OBJECTS_PRE_PHYSICS, &points::OBJECTS_POST_PHYSICS, &points::OBJECTS_FINALIZE] {
        assert!(lifted.iter().any(|c| c.target == walk.base), "the lifted body calls {}", walk.name);
        assert!(!targets.contains(&walk.base), "the driver runs {} as a World row", walk.name);
    }
    for update in [points::OBJECT_PRE_UPDATE.base, points::OBJECT_POST_UPDATE.base] {
        assert!(!targets.contains(&update), "{update:#x} is Rust in the row");
    }
    let at = |t: u32| targets.iter().position(|&x| x == t).unwrap_or_else(|| panic!("the driver calls {t:#x}"));
    let walks: Vec<&Seen> = ours[at(0x0013_8c10) + 1..at(0x0022_68e0)].iter().filter(|c| WALK_CALLOUTS.contains(&c.target)).collect();
    assert_eq!(walks.iter().map(|c| c.target).collect::<Vec<_>>(), [WALK_CALLOUTS[0], WALK_CALLOUTS[0], WALK_CALLOUTS[1]]);
    assert!(walks.iter().all(|c| c.ebx == Some(RECORD)), "the walks' callees take EBX = record");
    // The control word's arguments are retail's, including the mask.
    let control = |v: &[Seen]| v.iter().find(|c| c.target == sim_tick::CONTROL_WORD_FN).map(|c| c.args);
    assert_eq!(control(&ours), Some([sim_tick::CONTROL_WORD_NEW, 0x000f_ffff]));
    assert_eq!(our_tick, TICK + 1);
    assert_eq!(lifted_tick, our_tick, "the tick count");
    // The game-time record's page, byte for byte.
    let page = TIME & !0xfff;
    let ours_page = guest.bytes(page, 0x1000).unwrap();
    assert_eq!(ours_page, lifted_mem.bytes[page as usize..page as usize + 0x1000]);
}

// The Rust phase bodies against their lifted functions
// (`engine::ai_update`, `engine::hs_update`): the lifted body runs on the
// interpreter with its unported callees (`stubs`) answered by a stub that
// writes nothing and every other callee lifted, and the Rust body runs on a
// guest holding the same RAM with the same stubs. The stubbed calls (target
// and `edi`) and every byte of RAM but the dead stack must agree.

/// One stubbed call: the target and `edi`.
type Stubbed = (u32, u32);

/// The lifted function at `entry`, run to its return on `mem`: its calls
/// into `stubs`. A tail jump into a stub counts as its call.
fn lifted_phase(entry: u32, stubs: &[u32], mem: &mut FlatMemory) -> Vec<Stubbed> {
    lifted_phase_popping(entry, stubs, &[], mem)
}

/// [`lifted_phase`] where the stubs in `pops` return as `ret n` does,
/// popping `n` bytes of stack arguments.
fn lifted_phase_popping(entry: u32, stubs: &[u32], pops: &[(u32, u32)], mem: &mut FlatMemory) -> Vec<Stubbed> {
    let pop = |t: u32| pops.iter().find(|p| p.0 == t).map_or(0, |p| p.1);
    let image = lifted::image::Image::get().expect("image");
    let mut code = image.original();
    code.prime(entry);
    assert!(mem.load(STACK, &EXIT.to_le_bytes()));
    let mut cpu = Cpu { gpr: [0, 0, 0, 0, STACK, 0, 0, 0], eip: entry, eflags: 0x2, mxcsr: 0x1fa0, ..Default::default() };
    let mut seen = Vec::new();
    for _ in 0..2_000_000 {
        if stubs.contains(&cpu.eip) {
            // A tail jump: the return address is the caller's.
            seen.push((cpu.eip, cpu.gpr[7]));
            let sp = cpu.gpr[4];
            cpu.eip = mem.read_u32(sp).unwrap();
            cpu.gpr[4] = sp + 4;
        }
        if cpu.eip == EXIT {
            return seen;
        }
        match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{e}")) {
            Flow::Call { target, .. } if stubs.contains(&target) => {
                seen.push((target, cpu.gpr[7]));
                let sp = cpu.gpr[4];
                cpu.eip = mem.read_u32(sp).unwrap();
                cpu.gpr[4] = sp + 4 + pop(target);
                cpu.gpr[0] = 0;
            }
            Flow::Return { target } if target == EXIT => return seen,
            _ => {}
        }
    }
    panic!("{entry:#x} did not return");
}

/// The Rust body `f` on a guest holding `mem`: its guest calls, and the
/// guest after.
fn rust_phase(
    f: fn(entry::Cx) -> EntryFuture,
    mem: &FlatMemory,
) -> (Vec<Stubbed>, FakeGuest) {
    let mut g = FakeGuest::new();
    g.put(0, &mem.bytes);
    let run = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, |_, _| Regs::default());
    assert_eq!(run.result, Ok(entry::Ret::new(0, 0)));
    let calls = run.calls.iter().map(|c| (c.target, c.edi.unwrap_or(0))).collect();
    (calls, run.guest)
}

/// Every byte of `lifted` and `ours` outside the stack page under `STACK`.
fn same_ram(lifted: &FlatMemory, ours: &FakeGuest, why: &str) {
    same_live_ram(lifted, ours, STACK + 4, why);
}

fn same_live_ram(lifted: &FlatMemory, ours: &FakeGuest, after_frame: u32, why: &str) {
    let mut got = vec![0u8; lifted.bytes.len()];
    ours.read(0, &mut got).unwrap();
    let dead = (STACK as usize - 0x1000)..after_frame as usize;
    if lifted.bytes[..dead.start] == got[..dead.start] && lifted.bytes[dead.end..] == got[dead.end..] {
        return;
    }
    let first = lifted.bytes.iter().zip(&got).enumerate().find(|(i, (a, b))| a != b && !dead.contains(i));
    assert_eq!(first.map(|(i, _)| format!("{i:#x}")), None, "{why}: first differing byte");
}

fn image_ram() -> Option<FlatMemory> {
    let image = lifted::image::Image::get()?;
    let mut mem = image.ram.clone();
    mem.bytes.truncate(RAM);
    Some(mem)
}

fn put(mem: &mut FlatMemory, at: u32, bytes: &[u8]) {
    assert!(mem.load(at, bytes), "{at:#x}");
}

#[test]
fn ai_update_matches_lifted() {
    use engine::ai_update::{self, ENGINE, GLOBALS, GUEST_CALLS};
    let Some(ram) = image_ram() else { return };
    const G: u32 = 0x0060_0000;
    const MODE: u32 = 0x0060_1000;
    let f: fn(entry::Cx) -> EntryFuture = |cx| {
        Box::pin(async move {
            ai_update::run(&cx, 0x40).await?;
            Ok(entry::Ret::new(0, 0))
        })
    };
    let mut ram = ram;
    // Empty AI pools and a running clock isolate the phase gates and countdown.
    for (addr, value) in [
        (0x4f55f0, 0x620000u32),
        (0x51e9d8, 0x620000),
        (0x45dc0c, 2.0f32.to_bits()),
        (0x45dbbc, 0.5f32.to_bits()),
        (0x51ecb4, 0x620000),
        (0x510c54, 0x621000),
        (0x621000, 30 << 16),
        (0x621008, 1),
        (0x502420, 0x620000),
        (0x45dc68, 0.1f32.to_bits()),
        (0x4e034c, 0),
        (0x4f939c, 0x622000),
        (0x6227d0, u32::MAX),
        (0x622fac, u32::MAX),
        (0x4f55cc, 0x624000),
        (0x624000, u32::MAX),
        (0x62401c, u32::MAX),
        (0x620020, 0),
        (0x620038, 0),
    ] {
        put(&mut ram, addr, &value.to_le_bytes());
    }
    let mut cases = 0;
    for on in [0u8, 1] {
        for enabled in [0u8, 1] {
            for ran in [0u8, 1] {
                for mode in [1u8, 4] {
                    for countdown in [0i16, 1, 30, -2] {
                        let why = format!("on {on} enabled {enabled} ran {ran} mode {mode} countdown {countdown}");
                        let mut mem = ram.clone();
                        put(&mut mem, GLOBALS, &G.to_le_bytes());
                        put(&mut mem, ENGINE, &MODE.to_le_bytes());
                        put(&mut mem, MODE + 0xc, &[mode]);
                        put(&mut mem, G, &[on, enabled, ran]);
                        put(&mut mem, G + 0x22, &countdown.to_le_bytes());
                        let (ours, guest) = rust_phase(f, &mem);
                        let lifted = lifted_phase_popping(ai_update::ENTRY, GUEST_CALLS, &[(0x20fe20, 4)], &mut mem);
                        let targets = |v: &[Stubbed]| v.iter().map(|c| c.0).collect::<Vec<_>>();
                        assert_eq!(targets(&ours), targets(&lifted), "{why}");
                        same_ram(&mem, &guest, &why);
                        cases += 1;
                    }
                }
            }
        }
    }
    assert_eq!(cases, 64);
}

#[test]
fn hs_update_matches_lifted() {
    use engine::hs_object_lists::{LISTS, NODES};
    use engine::hs_update::{self, ENABLED, EXECUTE};
    let Some(ram) = image_ram() else { return };
    const POOL: u32 = 0x0060_0000;
    const BITMAP: u32 = 0x0060_0800;
    const DATA: u32 = 0x0060_1000;
    const THREAD: u32 = 0x418;
    const LIST_POOL: u32 = 0x0061_0000;
    const LIST_BITMAP: u32 = 0x0061_0800;
    const LIST_DATA: u32 = 0x0061_1000;
    const NODE_POOL: u32 = 0x0062_0000;
    const NODE_BITMAP: u32 = 0x0062_0800;
    const NODE_DATA: u32 = 0x0062_1000;
    let f: fn(entry::Cx) -> EntryFuture = |cx| {
        Box::pin(async move {
            hs_update::run(&cx, 0x40).await?;
            Ok(entry::Ret::new(0, 0))
        })
    };
    let mut seed = 0x1234_5678u32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut ran = 0;
    for case in 0..200 {
        let mut mem = ram.clone();
        let enabled = u8::from(case % 10 != 0);
        let slots = 1 + next() % 12;
        put(&mut mem, ENABLED, &[enabled]);
        put(&mut mem, points::GAME_TIME.base, &TIME.to_le_bytes());
        put(&mut mem, TIME + 8, &50i32.to_le_bytes());
        put(&mut mem, engine::hs_pool::THREADS, &POOL.to_le_bytes());
        put(&mut mem, POOL + 0x20, &32u32.to_le_bytes());
        put(&mut mem, POOL + 0x24, &THREAD.to_le_bytes());
        put(&mut mem, POOL + 0x38, &slots.to_le_bytes());
        put(&mut mem, POOL + 0x44, &DATA.to_le_bytes());
        put(&mut mem, POOL + 0x48, &BITMAP.to_le_bytes());
        let mut bits = 0u32;
        for i in 0..slots {
            let r = next();
            if r % 5 == 0 {
                continue;
            }
            bits |= 1 << i;
            let at = DATA + THREAD * i;
            let kind = [0u8, 1, 2, 4][(r >> 3) as usize % 4];
            let wake = [0i32, 50, 51, -1, 10][(r >> 6) as usize % 5];
            put(&mut mem, at, &(0x8000 + i as u16).to_le_bytes());
            put(&mut mem, at + 2, &[kind]);
            put(&mut mem, at + 8, &wake.to_le_bytes());
        }
        put(&mut mem, BITMAP, &bits.to_le_bytes());
        // The tail call's object lists (12 bytes each) and their nodes
        // (0x10 each, next at +8): each list holds a chain of 0..3 nodes.
        let lists = 1 + next() % 8;
        let mut list_bits = 0u32;
        let mut node = 0u32;
        for i in 0..lists {
            let r = next();
            if r % 4 == 0 {
                continue;
            }
            list_bits |= 1 << i;
            let at = LIST_DATA + 12 * i;
            put(&mut mem, at, &(0x9000 + i as u16).to_le_bytes());
            put(&mut mem, at + 4, &[(r >> 4) as u8 % 3, 0]);
            let mut first = u32::MAX;
            for _ in 0..(r >> 8) % 4 {
                let n = NODE_DATA + 0x10 * node;
                put(&mut mem, n, &(0xa000 + node as u16).to_le_bytes());
                put(&mut mem, n + 8, &first.to_le_bytes());
                first = (0xa000 + node) << 16 | node;
                node += 1;
            }
            put(&mut mem, at + 8, &first.to_le_bytes());
        }
        let node_bits = if node == 0 { 0 } else { u32::MAX >> (32 - node) };
        for (pool, size, high, live, data, bitmap, bits) in [
            (LIST_POOL, 12u32, lists, list_bits.count_ones(), LIST_DATA, LIST_BITMAP, list_bits),
            (NODE_POOL, 0x10, node, node, NODE_DATA, NODE_BITMAP, node_bits),
        ] {
            put(&mut mem, pool + 0x20, &32u32.to_le_bytes());
            put(&mut mem, pool + 0x24, &size.to_le_bytes());
            put(&mut mem, pool + 0x38, &high.to_le_bytes());
            put(&mut mem, pool + 0x3c, &live.to_le_bytes());
            put(&mut mem, pool + 0x44, &data.to_le_bytes());
            put(&mut mem, pool + 0x48, &bitmap.to_le_bytes());
            put(&mut mem, bitmap, &bits.to_le_bytes());
        }
        put(&mut mem, LISTS, &LIST_POOL.to_le_bytes());
        put(&mut mem, NODES, &NODE_POOL.to_le_bytes());
        let why = format!("case {case}: {slots} slots, bits {bits:#x}, enabled {enabled}, lists {list_bits:#x}");
        let (ours, guest) = rust_phase(f, &mem);
        // The tail call runs lifted, whole: the sweep is compared byte for byte.
        let lifted = lifted_phase(hs_update::ENTRY, &[EXECUTE], &mut mem);
        assert_eq!(ours, lifted, "{why}: the executor's threads (edi)");
        same_ram(&mem, &guest, &why);
        ran += ours.iter().filter(|c| c.0 == EXECUTE).count();
    }
    assert!(ran > 100, "the cases ran threads: {ran}");
}

#[test]
fn post_game_matches_lifted() {
    use engine::game_seam::engine::{ENGINE, ENGINES, GAME, HELD, SHOW};
    use engine::game_seam::rounds::{self, GUEST_CALLS, SCORED};
    let Some(ram) = image_ram() else { return };
    const G: u32 = 0x0060_0000;
    const E: u32 = 0x0060_2000;
    const OBJ: u32 = 0x0060_4000;
    const VT: u32 = 0x0060_4100;
    const TICKS: u32 = 0x0060_4200;
    /// The engine's state virtual: any address, stubbed.
    const VCALL: u32 = 0x0015_8000;
    /// The game's end flags `0xa7810` and the entity update queue `0xb58c0`:
    /// Rust leaves (`game_seam::leaves::entity_queue`) the row never calls,
    /// still called by the lifted round step, so stubbed there and left out
    /// of the comparison.
    const END: u32 = 0x000a_7810;
    const OBJECT_FLAGS: u32 = 0x000b_58c0;
    let f: fn(entry::Cx) -> EntryFuture = |cx| {
        Box::pin(async move {
            let game = std::sync::Arc::new(Mutex::new(sim_game::GameState::default()));
            let mut world = sim_world::World::new(1);
            world.attach(Box::new(sim_game::GameStore(std::sync::Arc::clone(&game)))).unwrap();
            let row = engine::game_seam::row(rounds::ENTRY).expect("row 17");
            let tick = sim_world::Tick { tick: 0, rate_hz: 30, dt: 1.0 / 30.0 };
            engine::game_seam::run_row(&cx, &mut world, &game, row, &tick).await?;
            Ok(entry::Ret::new(0, 0))
        })
    };
    let mut cases = 0;
    for engine in [0u32, 1] {
        for mode in [1u8, 4] {
            for over in [0u8, 1] {
                for state in [0i16, 1, 2, 3] {
                    for round in [0x1ei16, 0x1f] {
                        for countdown in [0u32, 1, 2] {
                            for (ending, ended) in [(0u32, 0u8), (1, 0), (1, 1), (2, 0), (3, 0)] {
                                for (show, held) in [(0u8, 0u8), (1, 0), (1, 1)] {
                                    let why = format!(
                                        "engine {engine} mode {mode} over {over} state {state} round {round} \
                                         countdown {countdown} ending {ending} ended {ended} show {show} held {held}"
                                    );
                                    let mut mem = ram.clone();
                                    put(&mut mem, GAME, &G.to_le_bytes());
                                    put(&mut mem, ENGINE, &E.to_le_bytes());
                                    put(&mut mem, G + 0xc14, &2u32.to_le_bytes());
                                    // The engine object, its vtable and its state virtual.
                                    put(&mut mem, ENGINES + 8, &(if engine != 0 { OBJ } else { 0 }).to_le_bytes());
                                    put(&mut mem, OBJ, &VT.to_le_bytes());
                                    put(&mut mem, VT + 0x90, &VCALL.to_le_bytes());
                                    put(&mut mem, points::GAME_TIME.base, &TICKS.to_le_bytes());
                                    put(&mut mem, TICKS + 2, &30u16.to_le_bytes());
                                    put(&mut mem, TICKS + 8, &1234u32.to_le_bytes());
                                    put(&mut mem, G + 0x24, &(if round == 0x1f { u32::MAX } else { 0x00ab_0001 }).to_le_bytes());
                                    put(&mut mem, E + 0xc, &[mode]);
                                    put(&mut mem, E + 0x1128, &[over]);
                                    put(&mut mem, G, &0x0100u32.to_le_bytes());
                                    put(&mut mem, G + 0x6c, &state.to_le_bytes());
                                    put(&mut mem, G + 0x6e, &round.to_le_bytes());
                                    put(&mut mem, G + 0xc00, &countdown.to_le_bytes());
                                    put(&mut mem, G + 0xc04, &ending.to_le_bytes());
                                    put(&mut mem, G + 0xc08, &[ended]);
                                    put(&mut mem, SHOW, &[show]);
                                    put(&mut mem, HELD, &[held]);
                                    let (ours, guest) = rust_phase(f, &mem);
                                    // The round step `15c550` runs lifted, whole, with its leaves stubbed.
                                    let stubs: Vec<u32> = GUEST_CALLS
                                        .iter()
                                        .copied()
                                        .chain([VCALL, END, OBJECT_FLAGS])
                                        .collect();
                                    let pops = [(END, 4), (SCORED.entry, 4), (OBJECT_FLAGS, 8), (VCALL, 4)];
                                    let lifted = lifted_phase_popping(rounds::ENTRY, &stubs, &pops, &mut mem);
                                    let targets = |v: &[Stubbed]| {
                                        v.iter().map(|c| c.0).filter(|t| ![END, OBJECT_FLAGS].contains(t)).collect::<Vec<_>>()
                                    };
                                    assert_eq!(targets(&ours), targets(&lifted), "{why}");
                                    same_ram(&mem, &guest, &why);
                                    cases += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(cases, 2 * 2 * 2 * 4 * 2 * 3 * 5 * 3);
}

// The players' first-person phase against its lifted functions: seeded
// players, objects and block state; every leaf stubbed on both sides. The
// stubs answer from a seed by target; the calls (target, the registers and
// stack words the port sets) and every byte of RAM but the dead stack must
// agree. `players_before` and `players_after` are systems in `sim-players`
// (`sim_players::system`), tested over the stores there.

mod players {
    use super::*;
    use engine::players_phases::finish as fin;
    use engine::players_phases::pose;
    use engine::players_phases::slot as fp;

    /// What a stubbed leaf is compared on: the registers (`a` eax, `c` ecx,
    /// `d` edx, `i` edi), the stack words compared and the words it pops.
    pub struct Leaf(pub u32, pub &'static str, pub usize, pub u32);

    /// The first-person block table `[0x4e9bc8]` points at.
    pub const FP_BLOCK: u32 = 0x0070_0000;

    const DEAD: std::ops::Range<u32> = (STACK - 0x1000)..(STACK + 4);

    /// A stack address is not a value: both sides name theirs differently.
    fn norm(v: u32) -> u32 {
        if DEAD.contains(&v) { 0xdead_0000 } else { v }
    }

    /// The answer a stub gives: a bit of the case's seed by target.
    fn answer(seed: u32, target: u32) -> u32 {
        (seed >> (target.wrapping_mul(2654435761) >> 27)) & 1
    }

    struct Rng(u32);
    impl Rng {
        fn next(&mut self) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0
        }
        fn pick<T: Copy>(&mut self, of: &[T]) -> T {
            of[self.next() as usize % of.len()]
        }
    }

    fn handle(k: u32) -> u32 {
        (0x8000 + k) << 16 | k
    }

    /// Calls the lifted function makes into `leaves`, and the calls the Rust body makes on a guest
    /// holding the same RAM, for a function with `args` on the stack and `ecx` set.
    /// A leaf's registers are `a` eax, `c` ecx, `d` edx, `b` ebx, `s` esi
    /// and `i` edi.
    fn compare_args(
        entry: u32,
        leaves: &[Leaf],
        seed: u32,
        args: &[u32],
        ecx: u32,
        f: &entry::EntryFn,
        mem: &mut FlatMemory,
        why: &str,
    ) -> usize {
        let get = |t: u32| leaves.iter().find(|l| l.0 == t);
        let shape = |l: &Leaf, reg: &dyn Fn(char) -> u32, word: &dyn Fn(usize) -> u32| -> Vec<u32> {
            let mut v = vec![l.0];
            v.extend(l.1.chars().map(|c| norm(reg(c))));
            v.extend((0..l.2).map(|n| norm(word(n))));
            v
        };
        // The return word and the argument are on both stacks.
        assert!(mem.load(STACK, &EXIT.to_le_bytes()));
        for (n, a) in args.iter().enumerate() {
            assert!(mem.load(STACK + 4 + 4 * n as u32, &a.to_le_bytes()));
        }
        // Ours.
        let mut g = FakeGuest::new();
        g.put(0, &mem.bytes);
        let run = entry::testing::run(
            f,
            g,
            Regs { esp: STACK, ecx, ..Default::default() },
            |c, _| Regs { eax: answer(seed, c.target), ..Default::default() },
        );
        assert!(run.result.is_ok(), "{why}: {:?}", run.result);
        let ours: Vec<Vec<u32>> = run
            .calls
            .iter()
            .map(|c| {
                let l = get(c.target).unwrap_or_else(|| panic!("{why}: unlisted callee {:#x}", c.target));
                shape(
                    l,
                    &|r| match r {
                        'a' => c.eax,
                        'c' => c.ecx,
                        'd' => c.edx,
                        'b' => c.ebx,
                        's' => c.esi,
                        _ => c.edi,
                    }
                    .unwrap_or(0),
                    &|n| c.args.get(n).copied().unwrap_or(0),
                )
            })
            .collect();
        // The lifted body.
        let image = lifted::image::Image::get().expect("image");
        let mut code = image.original();
        code.prime(entry);
        let mut cpu = Cpu {
            gpr: [0, ecx, 0, 0, STACK, 0, 0, 0],
            eip: entry,
            eflags: 0x2,
            mxcsr: 0x1fa0,
            ..Default::default()
        };
        let mut lifted_calls = Vec::new();
        for _ in 0..4_000_000 {
            match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{e}")) {
                Flow::Call { target, .. } if get(target).is_some() => {
                    let l = get(target).unwrap();
                    let sp = cpu.gpr[4];
                    let w = |n: usize| mem.read_u32(sp + 4 + 4 * n as u32).unwrap();
                    let reg = |c: char| match c {
                        'a' => cpu.gpr[0],
                        'c' => cpu.gpr[1],
                        'd' => cpu.gpr[2],
                        'b' => cpu.gpr[3],
                        's' => cpu.gpr[6],
                        _ => cpu.gpr[7],
                    };
                    lifted_calls.push(shape(l, &reg, &w));
                    let eax = answer(seed, target);
                    cpu.eip = mem.read_u32(sp).unwrap();
                    cpu.gpr[4] = sp + 4 + l.3;
                    cpu.gpr[0] = eax;
                }
                Flow::Return { target } if target == EXIT => break,
                _ => {}
            }
        }
        assert_eq!(cpu.eip, EXIT, "{why}: the lifted body returned");
        assert_eq!(ours, lifted_calls, "{why}: the leaves' calls");
        same_ram(mem, &run.guest, why);
        ours.len()
    }

    /// Seeds the first-person block, the session's selection table, the
    /// objects, tags and the graph addressed by each slot.
    fn first_person_world(mem: &mut FlatMemory, r: &mut Rng) {
        let w = |mem: &mut FlatMemory, at: u32, v: u32| put(mem, at, &v.to_le_bytes());
        for (at, v) in [(0x4e9bc8u32, FP_BLOCK), (0x4e034c, 0x0071_0000), (0x4e0300, 0x0072_0000), (0x4e3b44, 0x0074_0000)] {
            w(mem, at, v);
        }
        w(mem, 0x0051_0c54, 0x0078_0000);
        w(mem, 0x0078_0000 + 4, (1.0f32 / 30.0).to_bits());
        put(mem, 0x14, &[9, 0, 0]);
        w(mem, 0x0071_0000 + 0x138, r.pick(&[0u32, 1, 2, 3, 3, 3]));
        w(mem, 0x0071_0000 + 0x13c, 0x0071_1000);
        for i in 0..4 {
            w(mem, 0x0071_1000 + 0xbc * i + 4, r.pick(&[u32::MAX, 3, 0, 3]));
        }
        w(mem, 0x0072_0000 + 0x44, 0x0072_1000);
        for k in 0..4u32 {
            let o = 0x0073_0000 + 0x400 * k;
            w(mem, 0x0072_1000 + 12 * k + 8, o);
            if k < 2 {
                for slot in 0..2 {
                    put(mem, o + 0x212 + slot, &[r.pick(&[0xffu8, 0, 1, 2, 0, 1])]);
                }
                for b in 0..3 {
                    w(mem, o + 0x218 + 4 * b, r.pick(&[u32::MAX, handle(2), handle(3), handle(2), handle(3)]));
                }
            } else {
                w(mem, o, r.pick(&[0u32, 1, 2, 0x0001_0002]));
            }
        }
        for t in 0..3u32 {
            let d = 0x0075_0000 + 0x1000 * t;
            w(mem, 0x0074_0000 + 8 + (t << 4), d);
            w(mem, d + 0x2a8, r.pick(&[0u32, 1, 2, 3, 2, 2]));
            // As a graph (the nodes, named) and as a transform (its entries, named).
            w(mem, d + 0xc, r.pick(&[0u32, 2, 3]));
            w(mem, d + 0x10, 0x0077_0000);
            w(mem, d + 0x48, r.pick(&[0u32, 1, 2]));
            w(mem, d + 0x4c, 0x007a_0000 + 0x400 * t);
            for i in 0..2 {
                w(mem, 0x007a_0000 + 0x400 * t + 0x60 * i, r.pick(&[0u32, 1, 2, 7]));
            }
            w(mem, d + 0x2ac, 0x0076_0000 + 0x100 * t);
            for i in 0..3 {
                w(mem, 0x0076_0000 + 0x100 * t + 16 * i + 4, r.pick(&[u32::MAX, 3, 0, 3]));
                w(mem, 0x0076_0000 + 0x100 * t + 16 * i + 0xc, r.pick(&[u32::MAX, 0x55, 0, 0x55]));
            }
        }
        const GRAPH: u32 = 0x0077_1000;
        w(mem, 0x0074_0000 + 16 * 0x55 + 8, GRAPH);
        w(mem, GRAPH + 0xc, 3);
        w(mem, GRAPH + 0x10, 0x0077_0000);
        // The fixture can also select graph tag zero, whose offset shares
        // the weapon definition in this synthetic tag table.
        w(mem, 0x0075_0000 + 0xc, 3);
        w(mem, 0x0075_0000 + 0x10, 0x0077_0000);
        for i in 0..3u32 {
            w(mem, 0x0077_0000 + 0x20 * i, r.pick(&[0u32, 1, 2, 0x0e00_00e0]));
            put(mem, 0x0077_0000 + 0x20 * i + 8, &r.pick(&[0xffffu16, 0, 1, 2]).to_le_bytes());
            put(mem, 0x0077_0000 + 0x20 * i + 0xa, &[r.next() as u8]);
        }
        for u in 0..4u32 {
            let ub = FP_BLOCK + u * 0x20cc;
            w(mem, ub, r.next() & 0xff);
            w(mem, ub + 4, r.pick(&[u32::MAX, handle(0), handle(1), handle(1)]));
            w(mem, ub + 8, r.pick(&[u32::MAX, 0, 1, 2, 3, 1]));
            for slot in 0..2u32 {
                let s = ub + 0xc + slot * 0x1010;
                w(mem, s, r.next() & 0xff);
                w(mem, s + 4, r.pick(&[0, u32::MAX, handle(2), 0x41]));
                w(mem, s + 0xf4, r.pick(&[0, 1, 2]));
                w(mem, s + 0xf8, r.pick(&[0, 1, 2, 3, u32::MAX]));
                w(mem, s + 0xfc, r.pick(&[u32::MAX, 0, 1, 2]));
                for i in 0..4 {
                    w(mem, s + 0x1fc + 4 * i, r.pick(&[u32::MAX, 0, 1, 2]));
                }
            }
        }
    }

    /// Give graph 0x55 a wildcard mode, class and weapon type with sorted
    /// overlay names for the bind and three tracks. The alternate graph
    /// remains empty so the same sweep covers a miss.
    fn seed_refresh_tracks(mem: &mut FlatMemory) {
        let w = |m: &mut FlatMemory, at: u32, v: u32| put(m, at, &v.to_le_bytes());
        let graph = mem.read_u32(0x0074_0000 + 16 * 0x55 + 8).unwrap();
        let (mode, class, weapon, tracks, animations) = (0x7b0000, 0x7b0020, 0x7b0040, 0x7b0080, 0x7b0100);
        for (block, row) in [(graph + 0x34, mode), (mode + 4, class), (class + 4, weapon)] {
            w(mem, block, 1);
            w(mem, block + 4, row);
            w(mem, row, 0x0300_00d9);
        }
        let names = [0x0800_0061, 0x0a00_0069, 0x0e00_00de, 0x1200_0068];
        w(mem, weapon + 0xc, names.len() as u32);
        w(mem, weapon + 0x10, tracks);
        w(mem, graph + 0x2c, names.len() as u32);
        w(mem, graph + 0x30, animations);
        for (i, name) in names.into_iter().enumerate() {
            let i = i as u32;
            w(mem, tracks + 8 * i, name);
            w(mem, tracks + 8 * i + 4, i << 16 | 0xffff);
            w(mem, animations + 0x6c * i + 0x14, 30);
            w(mem, animations + 0x6c * i + 0x30, u32::MAX);
        }
    }

    /// Exercise a complete bind as well as the random worlds where a
    /// missing unit, weapon or representation can end the lookup early.
    fn equip_refresh_weapon(mem: &mut FlatMemory, user: u32, slot: u32) {
        let block = FP_BLOCK + user * 0x20cc;
        let unit = 0x0073_0000;
        let weapon = unit + 2 * 0x400;
        let definition = 0x0075_2000;
        let model = 0x0076_0200;
        put(mem, unit + 0x212 + slot, &[0]);
        for (at, word) in [
            (block + 4, handle(0)), (block + 8, 0),
            (0x0071_0138, 1), (0x0071_1004, 2),
            (unit + 0x218, handle(2)), (weapon, 2),
            (definition + 0x2a8, 1), (model + 4, 2), (model + 0xc, 0x55),
            // Both the hands and weapon model map to one named graph node.
            (definition + 0x48, 1), (0x007a_0800, mem.read_u32(0x0077_0000).unwrap()),
        ] {
            put(mem, at, &word.to_le_bytes());
        }
    }

    /// Refresh (0x167e86) and finish call the same graph and transition
    /// leaves. Both sides execute the clip resolvers and manager install.
    #[test]
    fn first_person_slot_refresh_matches_lifted() {
        let Some(ram) = image_ram() else { return };
        let mut r = Rng(0x2468_ace1);
        let (mut calls, mut deep) = (0, 0);
        const RANDOM_CASES: usize = 1500;
        for case in 0..RANDOM_CASES + 128 {
            let mut mem = ram.clone();
            first_person_world(&mut mem, &mut r);
            seed_refresh_tracks(&mut mem);
            let (user, slot) = (r.next() % 4, r.next() % 2);
            if case >= RANDOM_CASES {
                equip_refresh_weapon(&mut mem, user, slot);
            }
            let seed = r.next();
            let why = format!("case {case}: user {user} slot {slot} seed {seed:#x}");
            let n = compare_args(
                fp::REFRESH,
                &FINISH,
                seed,
                &[user, slot],
                0,
                &move |cx| {
                    Box::pin(async move {
                        fp::refresh(&cx, 0x40, user, slot).await?;
                        Ok(entry::Ret::new(0, 8))
                    })
                },
                &mut mem,
                &why,
            );
            calls += n;
            deep += usize::from(n >= 6);
        }
        assert!(calls > 1000, "the cases called the leaves: {calls}");
        assert!(deep > 10, "the cases reached the track lookups: {deep}");
    }

    /// The first-person finish `0x166d75`: what it calls. Beside the
    /// registers of [`Leaf`], `0` and `5` are the low words of `xmm0` and
    /// `xmm5`, `l` is `dl`, and each `f` the next x87 operand from `st(0)`
    /// up. The slot clear `168311`, the seat id `166561`, the channel reset
    /// `1c63f0`, the slot's last step `16840e` and the CRT `fmod` `373b6a` are Rust
    /// on our side and run lifted on the other.
    pub const FINISH: [Leaf; 21] = [
        Leaf(fin::SLOT_EVENT, "", 2, 8),
        // graph_lookup and transition run on both sides. Stub their guest leaves.
        Leaf(0x1236f0, "ac", 0, 0),
        Leaf(0x1cc3f0, "acd", 6, 24),
        Leaf(0x1ccda0, "b", 4, 16),
        Leaf(0x1cccd0, "cb", 5, 20),
        Leaf(0x1ce010, "b", 0, 0),
        Leaf(0x1ce180, "cdi", 3, 12),
        // The clip resolution (`1daea0`, `1cb3b0`) and the event dispatcher `1c7450` are Rust
        // (`graph_clips`, `animation_manager::dispatch_events`); what they call stays guest.
        Leaf(0x1dd9d0, "d", 1, 4),
        // The slot callbacks `166d50` and `166d62` are Rust (`slot::event_callback`); the sound start is theirs.
        Leaf(0x0018_9060, "acb", 3, 12),
        // What the slot events (`166992`, `16e5e0`, `1776e0`, Rust in `players_phases::events`) call.
        Leaf(0x126360, "b", 0, 0),
        Leaf(0x178360, "ac", 4, 16),
        Leaf(0x16ba40, "ad", 0, 0),
        Leaf(0x12cc10, "acd", 0, 0),
        Leaf(0x16ea60, "a", 1, 4),
        Leaf(0x16e950, "a", 1, 4),
        Leaf(0x12dcb0, "s", 0, 0),
        Leaf(0x16e770, "ac", 0, 0),
        Leaf(0x16e890, "d", 0, 0),
        Leaf(0x16e8f0, "d", 0, 0),
        Leaf(0x16e7b0, "d", 1, 4),
        Leaf(0x16e820, "a", 1, 4),
    ];

    /// The pose `16760c` is Rust (`players_phases::pose`), so the finish's
    /// step 6 calls what the pose calls: the evaluators and matrix builders
    /// below, and the refresh calls already listed in [`FINISH`]. The registers are
    /// those retail sets and the callee reads; `edx` of the matrix calls is
    /// a frame address, which [`norm`] makes equal.
    pub const POSE: [Leaf; 10] = [
        Leaf(pose::FIND_TRACK, "ab", 2, 8),
        Leaf(pose::BASE_POSE, "s", 7, 28),
        Leaf(pose::WEAPON_LAYERS, "", 6, 24),
        Leaf(pose::TIMER_WEIGHT, "a", 0, 0),
        Leaf(pose::EVALUATE, "bcsi", 4, 16),
        Leaf(pose::EVALUATE_AIM, "sb", 6, 24),
        Leaf(pose::RELOAD_FRAME, "d", 1, 4),
        Leaf(pose::BLEND_POSE, "acd", 2, 8),
        Leaf(pose::NODE_MATRICES, "acd", 3, 12),
        Leaf(pose::MATRICES, "acd", 1, 4),
    ];

    /// The finish's leaves still guest calls that answer in `xmm0`, and in
    /// `st(0)` with the x87 operands each pops.
    const XMM0_OUT: [u32; 1] = [pose::TIMER_WEIGHT];
    const ST0_OUT: [(u32, u32); 0] = [];

    /// A leaf's `eax`: [`answer`].
    fn int_answer(seed: u32, target: u32) -> u32 {
        answer(seed, target)
    }

    /// A leaf's float, from two bits of the seed by target.
    fn float_answer(seed: u32, target: u32) -> f32 {
        let at = (target.wrapping_mul(0x9e37_79b1) >> 27) % 30;
        [0.0, 0.5, 1.0, 4.0][((seed.rotate_right(at) >> 1) & 3) as usize]
    }

    fn x87_top(x: &ir::interp::X87) -> u32 {
        u32::from((x.status >> 11) & 7)
    }

    fn x87_push(x: &mut ir::interp::X87, v: [u8; 10]) {
        let top = x87_top(x).wrapping_sub(1) & 7;
        x.st[top as usize] = v;
        x.tag = x.tag & !(3 << (2 * top)) | (entry::x87_tag(v) << (2 * top));
        x.status = x.status & !0x3800 | ((top as u16) << 11);
    }

    fn x87_pop(x: &mut ir::interp::X87) {
        let top = x87_top(x);
        x.tag |= 3 << (2 * top);
        x.status = x.status & !0x3800 | ((((top + 1) & 7) as u16) << 11);
    }

    fn word_of(v: [u8; 10]) -> u32 {
        let w = |i: usize| u32::from_le_bytes([v[i], v[i + 1], v[i + 2], v[i + 3]]);
        w(0) ^ w(4) ^ u32::from(u16::from_le_bytes([v[8], v[9]])) << 16
    }

    const TRACK_GRAPH: u32 = 0x56;
    const TRACK_CLIP: u32 = 0x0000_ffff;

    /// Seeds what the finish reads beyond [`first_person_world`]: the game
    /// time, the seat inputs, the session's idle range, the random seed,
    /// the block's axes and the slots' channels, timers and clips, the
    /// objects' vectors and the weapon tags' bounds.
    fn finish_world(mem: &mut FlatMemory, r: &mut Rng) {
        // The pose indexes even the empty tag (low word 0xffff).
        // Keep the entire 16-byte tag table starting at 0x740000 mapped.
        mem.bytes.resize(0x0084_0000, 0);
        let w = |mem: &mut FlatMemory, at: u32, v: u32| put(mem, at, &v.to_le_bytes());
        let f = |r: &mut Rng, of: &[f32]| r.pick(of).to_bits();
        const CLOCK: u32 = 0x0078_0000;
        const INPUTS: u32 = 0x0078_1000;
        const RANGE: u32 = 0x0078_2000;
        const SEED: u32 = 0x0078_3000;
        // A successful FIND_TRACK binds the temporary channel. Exercise
        // set-frame's nonzero event count in ecx with a real clip.
        const GRAPH: u32 = 0x0077_2000;
        const ELEMENT: u32 = 0x0077_2100;
        w(mem, 0x0074_0000 + 16 * TRACK_GRAPH + 8, GRAPH);
        w(mem, GRAPH + 0x30, ELEMENT);
        w(mem, ELEMENT + 0x14, 9);
        w(mem, ELEMENT + 0x4c, 1);
        w(mem, ELEMENT + 0x50, ELEMENT + 0x80);
        w(mem, ELEMENT + 0x80, 2 << 16);
        // The weapon graphs also have two local clips. A zero-frame
        // divisor sends the phased channel into the CRT domain-error path.
        for data in [0x0075_0000, 0x0075_1000, 0x0077_1000] {
            w(mem, data + 0x30, 0x0077_3000);
        }
        for element in [0x0077_3000, 0x0077_306c] {
            w(mem, element + 0x14, 9);
            w(mem, element + 0x30, u32::MAX);
        }
        w(mem, 0x0051_0c54, CLOCK);
        put(mem, 0x14, &[9, 0, 0]);
        put(mem, 0x18, &[0, 0]);
        put(mem, 0x46fbf4, &[r.pick(&[0u8, 1])]);
        w(mem, CLOCK + 4, f(r, &[1.0 / 30.0, 0.5, 0.0]));
        w(mem, 0x004e_d284, INPUTS);
        for u in 0..4 {
            for k in 0..2 {
                w(
                    mem,
                    INPUTS + 0x94 * u + 0x24 + 4 * k,
                    f(r, &[0.0, 0.25, -1.0, 3.0]),
                );
            }
        }
        w(mem, 0x004e_9bc4, 0x0079_0000);
        w(mem, 0x0071_0000 + 0x134, RANGE);
        for off in [0x94, 0x98, 0x9c] {
            w(mem, RANGE + off, f(r, &[0.0, 0.5, 2.0, 1000.0]));
        }
        w(mem, 0x004e_7408, SEED);
        w(mem, SEED + 4, r.next());
        for u in 0..4u32 {
            let ub = FP_BLOCK + u * 0x20cc;
            put(mem, ub + 0x202c, &[2, r.pick(&[0u8, 1, 4]), 0, r.pick(&[0u8, 1, 2])]);
            for off in (0x2030..0x2060).step_by(4) {
                w(mem, ub + off, f(r, &[0.0, 0.0, 0.5, -2.0, 1.0]));
            }
            for slot in 0..2u32 {
                let s = ub + 0xc + slot * 0x1010;
                put(mem, s + 0x19, &[r.next() as u8]);
                put(mem, s + 0x74, &[r.pick(&[0u8, 1])]);
                for offset in [8, 0x28, 0x48] {
                    w(mem, s + offset, r.pick(&[0, 0x55, u32::MAX]));
                    w(mem, s + offset + 4, r.pick(&[0x0001_ffff, u32::MAX]));
                    put(mem, s + offset + 0x10, &[r.pick(&[0u8, 1]), r.pick(&[0u8, 2, 8]), 1, 0]);
                    w(mem, s + offset + 0x18, 1.0f32.to_bits());
                    w(mem, s + offset + 0x1c, 2.0f32.to_bits());
                }
                for timer in [0x68, 0x6c] {
                    let elapsed = r.pick(&[0u8, 1, 2, 0x7f, 0x80, 0xff]);
                    let duration = r.pick(&[0u8, 1, 3, 0x80, 0xff]);
                    put(mem, s + timer, &[elapsed, duration, 0x77, r.pick(&[0u8, 1, 2, 3])]);
                }
                w(
                    mem,
                    s + 0x84,
                    r.pick(&[0x0400_000c, 0x0400_000c, 0x0b00_0067, 0x0600_005f, 0]),
                );
                w(mem, s + 0xa0, r.pick(&[0x0600_00d8, 0]));
                put(mem, s + 0xa8, &[r.pick(&[0u8, 0, 1]), 0, 1, 0, 1, 0, 2, 0]);
                w(mem, s + 0xb0, 1.0f32.to_bits());
                w(mem, s + 0xb4, 3.0f32.to_bits());
                put(mem, s + 0xc8, &[0, r.pick(&[0u8, 0, 8]), r.pick(&[0u8, 1])]);
                w(mem, s + 0xd0, f(r, &[0.0, 0.5, 1.0]));
                w(mem, s + 0xd4, f(r, &[0.0, 0.5, 3.0]));
                w(mem, s + 0xe4, f(r, &[0.0, 0.0, 1.0, 0.5]));
                w(mem, s + 0xe8, f(r, &[0.0, 0.25]));
                for off in [0xec, 0xee, 0xf0, 0xf2] {
                    put(
                        mem,
                        s + off,
                        &r.pick(&[0u16, 0, 1, 2, 0xffff]).to_le_bytes(),
                    );
                }
                w(mem, s + 0x300, r.next() % 64);
            }
        }
        // What the ported leaves read (`players_phases::leaves`): the
        // engine's user rows, the pause record, the seat inputs' speeds and
        // held word, the units' flags and each slot's timer, channels and
        // manager record.
        const PAUSE: u32 = 0x0078_5000;
        for u in 0..4u32 {
            let row = 0x004e_8c44 + 0x140 * u;
            w(mem, row + 0xc, r.pick(&[0x0023_c110, 0x0023_cbb0, 0x0016_c840, 0x0023_d090, 0]));
            w(mem, row + 4, f(r, &[0.0, 0.5, 1.0]));
            w(mem, INPUTS + 0x94 * u + 0x74, f(r, &[0.0, 0.5, 2.0, -1.0]));
            w(mem, INPUTS + 0x94 * u + 0x78, f(r, &[0.0, 0.5, 2.0, -1.0]));
            put(mem, INPUTS + 0x94 * u + 0x42, &r.pick(&[0u16, 1, 0xffff]).to_le_bytes());
        }
        put(mem, 0x0051_ec10, &[r.pick(&[0u8, 1])]);
        w(mem, 0x0051_0c50, r.pick(&[0, PAUSE]));
        put(mem, PAUSE + 5, &[r.pick(&[0u8, 1])]);
        put(mem, CLOCK + 2, &r.pick(&[30u16, 4, 0]).to_le_bytes());
        for u in 0..4u32 {
            let ub = FP_BLOCK + u * 0x20cc;
            put(mem, ub + 0x202c, &[r.pick(&[0u8, 1, 3, 0xff]), r.pick(&[0u8, 1, 3, 0x7f]), 0, r.pick(&[0u8, 1, 2, 3])]);
            for slot in 0..2u32 {
                let s = ub + 0xc + slot * 0x1010;
                for off in [0x98u32, 0xb8] {
                    w(mem, s + off, r.pick(&[u32::MAX, 0, 1]));
                    put(mem, s + off + 4, &u16::MAX.to_le_bytes());
                    put(mem, s + off + 6, &r.pick(&[0xffffu16, 0, 1]).to_le_bytes());
                }
                put(mem, s + 8 + 0x60, &[r.pick(&[0u8, 1, 3, 0xff]), r.pick(&[0u8, 1, 3, 0x7f]), 0, r.pick(&[0u8, 1, 2, 3])]);
                put(mem, s + 8 + 0x64, &[r.pick(&[0u8, 1, 3, 0xff]), r.pick(&[0u8, 1, 3, 0x7f]), 0, r.pick(&[0u8, 1, 2, 3])]);
                for (off, of) in [(8u32, [u32::MAX, 0, 1]), (0x68 + 8, [u32::MAX, 0, 1])] {
                    w(mem, s + off, r.pick(&of));
                }
                put(mem, s + 8 + 6, &r.pick(&[0xffffu16, 0, 1]).to_le_bytes());
            }
        }
        for k in 0..4u32 {
            let o = 0x0073_0000 + 0x400 * k;
            put(mem, o + 0xaa, &[r.pick(&[0u8, 0, 1])]);
            put(mem, o + 0xc1, &[r.pick(&[0u8, 1])]);
            put(mem, o + 0x348, &[r.pick(&[0u8, 1, 0x10, 0x11])]);
            put(mem, o + 0x399, &[r.pick(&[0u8, 1, 0x7f, 0xff])]);
            put(mem, o + 0x3dc, &[r.pick(&[0u8, 1, 2, 3])]);
            w(mem, o + 0x14, r.pick(&[u32::MAX, 0]));
            for off in [0x1b0, 0x1b4, 0x1b8] {
                w(mem, o + off, f(r, &[0.0, 0.5, 2.0]));
            }
        }
        for k in 0..4u32 {
            let o = 0x0073_0000 + 0x400 * k;
            for off in [0x1b0, 0x1b4, 0x188] {
                w(mem, o + off, f(r, &[0.0, 0.5, 2.0]));
            }
        }
        for t in 0..3u32 {
            let d = 0x0075_0000 + 0x1000 * t;
            for off in [0x2e0, 0x2e4, 0x2e8, 0x2ec] {
                w(mem, d + off, f(r, &[0.0, 0.0, 0.75, 3.0]));
            }
        }
    }

    /// [`compare_args`] for the finish: its leaves also answer in `xmm0` and
    /// `st(0)`, and the lifted body runs under the tick's x87 control word.
    fn compare_finish(seed: u32, user: u32, slot: Option<u32>, mem: &mut FlatMemory, why: &str) -> (usize, Vec<u32>) {
        let leaves: Vec<&Leaf> = FINISH.iter().chain(POSE.iter()).collect();
        let get = |t: u32| leaves.iter().copied().find(|l| l.0 == t);
        // Distinct nonzero results expose a missing timer or previous
        // channel ECX at the next evaluation. Both stubs leave the same value.
        let ecx_out = |t: u32| match t {
            pose::TIMER_WEIGHT | pose::EVALUATE => Some(t ^ 0x5a00_0000),
            _ => None,
        };
        let xmm0 = |t: u32| {
            XMM0_OUT
                .contains(&t)
                .then(|| float_answer(seed, t).to_bits())
        };
        let st0 = |t: u32| {
            ST0_OUT
                .iter()
                .find(|(l, _)| *l == t)
                .map(|_| entry::f80_from_f32(float_answer(seed, t)))
        };
        let shape =
            |l: &Leaf, reg: &dyn Fn(char, usize) -> u32, word: &dyn Fn(usize) -> u32| -> Vec<u32> {
                let mut v = vec![l.0];
                let mut operand = 0;
                for c in l.1.chars() {
                    v.push(norm(reg(c, operand)));
                    operand += usize::from(c == 'f');
                }
                v.extend((0..l.2).map(|n| norm(word(n))));
                v
            };
        assert!(mem.load(STACK, &EXIT.to_le_bytes()));
        assert!(mem.load(STACK + 4, &user.to_le_bytes()));
        let entry_pc = if let Some(slot) = slot {
            assert!(mem.load(STACK + 8, &slot.to_le_bytes()));
            0x0016_760c
        } else {
            fin_entry()
        };
        // Ours.
        let mut g = FakeGuest::new();
        g.put(0, &mem.bytes);
        let f = move |cx: entry::Cx| -> EntryFuture {
            Box::pin(async move {
                if let Some(slot) = slot {
                    pose::run(&cx, 0, user, slot).await?;
                    Ok(entry::Ret::new(0, 8))
                } else {
                    fin::run(&cx, 0, user).await?;
                    Ok(entry::Ret::new(0, 4))
                }
            })
        };
        let run = entry::testing::run(
            &f,
            g,
            Regs {
                esp: STACK,
                ..Default::default()
            },
            |c, memory| {
                let eax = int_answer(seed, c.target);
                if c.target == pose::FIND_TRACK && eax != 0 {
                    memory.set_u32(c.args[0], TRACK_GRAPH).unwrap();
                    memory.set_u32(c.args[0] + 4, TRACK_CLIP).unwrap();
                }
                Regs {
                    eax,
                    ecx: ecx_out(c.target).unwrap_or_default(),
                    // The reload frame leaves `xmm0` as it finds it.
                    xmm0: if c.target == pose::RELOAD_FRAME {
                        c.xmm0.unwrap_or(0)
                    } else {
                        xmm0(c.target).map_or(0, u128::from)
                    },
                    st0: st0(c.target),
                    ..Default::default()
                }
            },
        );
        assert!(run.result.is_ok(), "{why}: {:?}", run.result);
        let ours: Vec<Vec<u32>> = run
            .calls
            .iter()
            .map(|c| {
                let l = get(c.target)
                    .unwrap_or_else(|| panic!("{why}: unlisted callee {:#x}", c.target));
                shape(
                    l,
                    &|r, i| match r {
                        'a' => c.eax.unwrap_or(0),
                        'c' => c.ecx.unwrap_or(0),
                        'd' => c.edx.unwrap_or(0),
                        'l' => c.edx.unwrap_or(0) & 0xff,
                        'b' => c.ebx.unwrap_or(0),
                        's' => c.esi.unwrap_or(0),
                        '0' => c.xmm0.unwrap_or(0) as u32,
                        '5' => c.xmm_hi[2].unwrap_or(0) as u32,
                        'f' => word_of(c.x87[c.x87.len() - 1 - i]),
                        _ => c.edi.unwrap_or(0),
                    },
                    &|n| c.args.get(n).copied().unwrap_or(0),
                )
            })
            .collect();
        // The lifted body.
        let image = lifted::image::Image::get().expect("image");
        let mut code = image.original();
        code.prime(entry_pc);
        let mut cpu = Cpu {
            gpr: [0, 0, 0, 0, STACK, 0, 0, 0],
            eip: entry_pc,
            eflags: 0x2,
            mxcsr: 0x1fa0,
            ..Default::default()
        };
        cpu.x87.control = 0x027f;
        let mut lifted_calls = Vec::new();
        for _ in 0..4_000_000 {
            match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{why}: {e}")) {
                Flow::Call { target, .. } if get(target).is_some() => {
                    let l = get(target).unwrap();
                    let sp = cpu.gpr[4];
                    let w = |n: usize| mem.read_u32(sp + 4 + 4 * n as u32).unwrap();
                    let x = cpu.x87.clone();
                    let reg = |c: char, i: usize| match c {
                        'a' => cpu.gpr[0],
                        'c' => cpu.gpr[1],
                        'd' => cpu.gpr[2],
                        'l' => cpu.gpr[2] & 0xff,
                        'b' => cpu.gpr[3],
                        's' => cpu.gpr[6],
                        '0' => cpu.xmm[0] as u32,
                        '5' => cpu.xmm[5] as u32,
                        'f' => word_of(x.st[((x87_top(&x) + i as u32) & 7) as usize]),
                        _ => cpu.gpr[7],
                    };
                    lifted_calls.push(shape(l, &reg, &w));
                    let eax = int_answer(seed, target);
                    if target == pose::FIND_TRACK && eax != 0 {
                        let tmp = w(0);
                        put(mem, tmp, &TRACK_GRAPH.to_le_bytes());
                        put(mem, tmp + 4, &TRACK_CLIP.to_le_bytes());
                    }
                    cpu.eip = mem.read_u32(sp).unwrap();
                    cpu.gpr[4] = sp + 4 + l.3;
                    cpu.gpr[0] = eax;
                    if let Some(ecx) = ecx_out(target) {
                        cpu.gpr[1] = ecx;
                    }
                    if let Some(v) = xmm0(target) {
                        cpu.xmm[0] = u128::from(v);
                    }
                    if let Some(v) = st0(target) {
                        let pops = ST0_OUT.iter().find(|(l, _)| *l == target).unwrap().1;
                        for _ in 0..pops {
                            x87_pop(&mut cpu.x87);
                        }
                        x87_push(&mut cpu.x87, v);
                    }
                }
                Flow::Return { target } if target == EXIT => break,
                _ => {}
            }
        }
        assert_eq!(cpu.eip, EXIT, "{why}: the lifted body returned");
        assert_eq!(ours, lifted_calls, "{why}: the leaves' calls");
        // The pose reuses its popped arguments for locals, including
        // the aim flag at [ebp+0xb]. Compare through the caller's live stack.
        let after_frame = STACK + if slot.is_some() { 12 } else { 8 };
        assert_eq!(cpu.gpr[4], after_frame, "{why}: returned stack pointer");
        same_live_ram(mem, &run.guest, after_frame, why);
        let evaluations = ours.iter().filter(|call| call[0] == pose::EVALUATE).map(|call| call[2]).collect();
        (ours.len(), evaluations)
    }

    #[test]
    fn first_person_channel_event_mask_matches_lifted() {
        use engine::animation_manager::{CHANNEL_EVENT_MASK, Channel, PRELOAD, RESOLVE_ELEMENT};

        let Some(ram) = image_ram() else { return };
        let image = lifted::image::Image::get().expect("image");
        const CHANNEL: u32 = 0x0070_0000;
        const ELEMENT: u32 = 0x0070_1000;
        const EVENTS: u32 = 0x0070_2000;
        const TAGS: u32 = 0x0070_3000;
        for (case, (bound, speed, current, count)) in [
            (false, 1.0f32, 2.0f32, 6u32),
            (true, 1.0, 2.0, 6),
            (true, -1.0, 2.0, 6),
            (true, 1.0, 9.0, 3),
            (true, -1.0, -3.0, 6),
            (true, 1.0, f32::NAN, 6),
            (true, 1.0, 2.0, 0),
        ].into_iter().enumerate() {
            let mut mem = ram.clone();
            let clip = if bound { 0x0001_ffffu32 } else { u32::MAX };
            put(&mut mem, 0x004e_3b44, &TAGS.to_le_bytes());
            put(&mut mem, TAGS + 8, &ELEMENT.to_le_bytes());
            put(&mut mem, CHANNEL + 4, &clip.to_le_bytes());
            put(&mut mem, CHANNEL + 0x16, &0xffffu16.to_le_bytes());
            put(&mut mem, CHANNEL + 0x18, &speed.to_le_bytes());
            put(&mut mem, CHANNEL + 0x1c, &current.to_le_bytes());
            put(&mut mem, ELEMENT + 0x14, &7i16.to_le_bytes());
            // The element `1daea0` finds: `[graph + 0x30] + 0x6c * 1` is the element itself.
            put(&mut mem, ELEMENT + 0x30, &(ELEMENT - 0x6c).to_le_bytes());
            put(&mut mem, ELEMENT + 0x4c, &count.to_le_bytes());
            put(&mut mem, ELEMENT + 0x50, &EVENTS.to_le_bytes());
            for (i, frame) in [-2i16, 0, 2, 5, 8, 9].into_iter().enumerate() {
                let address = EVENTS + 4 * i as u32;
                put(&mut mem, address, &[[0, 1, 2, 17, 32, 5][i], 0]);
                put(&mut mem, address + 2, &frame.to_le_bytes());
            }
            put(&mut mem, STACK, &EXIT.to_le_bytes());
            let mut guest = FakeGuest::new();
            guest.put(0, &mem.bytes);
            let run = entry::testing::run(
                &|cx| Box::pin(async move {
                    Channel(CHANNEL).update_event_mask(&cx, 0).await?;
                    Ok(entry::Ret::new(0, 0))
                }),
                guest,
                Regs { esp: STACK, ..Default::default() },
                |call, _| {
                    // The element resolves in Rust; its preload is the guest call left, where the lifted body calls `1daea0`.
                    assert_eq!(call.target, PRELOAD);
                    assert_eq!(call.edx, Some(ELEMENT));
                    assert_eq!(call.args.as_slice(), &[clip]);
                    Regs::default()
                },
            );
            assert!(run.result.is_ok(), "{:?}", run.result);

            let mut code = image.original();
            code.prime(CHANNEL_EVENT_MASK);
            let mut cpu = Cpu {
                gpr: [0, 0, 0, 0, STACK, 0, CHANNEL, 0],
                eip: CHANNEL_EVENT_MASK,
                eflags: 0x2,
                mxcsr: 0x1f80,
                ..Default::default()
            };
            let mut calls = 0;
            for _ in 0..1000 {
                match lifted::code::step(&mut code, &mut cpu, &mut mem).unwrap() {
                    Flow::Call { target: RESOLVE_ELEMENT, continuation } => {
                        assert_eq!(cpu.gpr[2], ELEMENT);
                        let sp = cpu.gpr[4];
                        assert_eq!(mem.read_u32(sp + 4).unwrap(), clip);
                        cpu.gpr[0] = ELEMENT;
                        cpu.gpr[4] = sp + 8;
                        cpu.eip = continuation;
                        calls += 1;
                    }
                    Flow::Return { target: EXIT } => break,
                    _ => {}
                }
            }
            assert_eq!(cpu.eip, EXIT, "event mask case {case}");
            assert_eq!(calls, run.calls.len());
            same_ram(&mem, &run.guest, &format!("event mask case {case}"));
        }
    }

    #[test]
    fn first_person_manager_begin_blend_matches_lifted() {
        use engine::animation_manager::{BEGIN_BLEND, Manager};

        let Some(ram) = image_ram() else { return };
        let image = lifted::image::Image::get().expect("image");
        const MANAGER: u32 = 0x0070_0000;
        const CLOCK: u32 = 0x0070_1000;
        const SOURCE: u32 = 0x0070_2000;
        for (case, (nodes, seconds, elapsed, duration, flags, overlap)) in [
            (0u32, 0.5f32, 0u8, 0u8, 0u8, false),
            (u32::MAX, 0.5, 0, 0, 0, false),
            (2, 0.0, 0, 0, 0, false),
            (2, f32::NAN, 0, 0, 0, false),
            (2, 0.25, 0, 0, 0, false),
            (2, 0.25, 0, 30, 1, false),
            (2, 0.25, 0, 30, 3, false),
            (2, 0.25, 28, 30, 1, true),
        ].into_iter().enumerate() {
            let mut mem = ram.clone();
            let saved = SOURCE + if overlap { 4 } else { 0x100 };
            put(&mut mem, 0x0051_0c54, &CLOCK.to_le_bytes());
            put(&mut mem, CLOCK + 2, &30u16.to_le_bytes());
            put(&mut mem, CLOCK + 4, &(1.0f32 / 30.0).to_le_bytes());
            put(&mut mem, MANAGER + 0x64, &[elapsed, duration, 0xaa, flags]);
            let source: Vec<u8> = (0..0x100).map(|i| (i * 7 + 3) as u8).collect();
            put(&mut mem, SOURCE, &source);
            put(&mut mem, SOURCE + 0x100, &[0x55; 0x100]);
            for (i, value) in [EXIT, MANAGER, seconds.to_bits(), saved, SOURCE].into_iter().enumerate() {
                put(&mut mem, STACK + 4 * i as u32, &value.to_le_bytes());
            }

            let mut ours = FakeGuest::new();
            ours.put(0, &mem.bytes);
            let began = Manager(MANAGER)
                .begin_blend(&mut ours, nodes, seconds.to_bits(), SOURCE, saved)
                .unwrap();

            let mut code = image.original();
            code.prime(BEGIN_BLEND);
            let mut cpu = Cpu {
                gpr: [nodes, 0, 0, 0, STACK, 0, 0, 0],
                eip: BEGIN_BLEND,
                eflags: 0x2,
                mxcsr: 0x1f80,
                ..Default::default()
            };
            cpu.x87.control = 0x027f;
            for _ in 0..10_000 {
                if let Flow::Return { target: EXIT } =
                    lifted::code::step(&mut code, &mut cpu, &mut mem).unwrap()
                {
                    break;
                }
            }
            assert_eq!(cpu.eip, EXIT, "begin blend case {case}");
            assert_eq!(cpu.gpr[4], STACK + 20);
            assert_eq!(cpu.gpr[0] as u8, u8::from(began));
            same_ram(&mem, &ours, &format!("begin blend case {case}"));
        }
    }

    #[test]
    fn first_person_manager_blend_flags_match_lifted() {
        use engine::animation_manager::{BLEND_FLAGS, Manager};

        let Some(ram) = image_ram() else { return };
        let image = lifted::image::Image::get().expect("image");
        const MANAGER: u32 = 0x0070_0000;
        for (case, (enabled, primary, secondary, weight)) in [
            (false, true, true, 1.0f32),
            (true, false, true, 0.0),
            (true, true, false, 0.5),
            (true, true, true, 0.0),
            (true, true, true, 0.5),
            (true, true, true, 1.0),
            (true, false, true, 1.0),
            (true, true, true, f32::NAN),
        ].into_iter().enumerate() {
            let mut mem = ram.clone();
            put(&mut mem, 0x0046_fbf4, &[u8::from(enabled)]);
            for (channel, bound) in [(MANAGER, primary), (MANAGER + 32, secondary)] {
                let graph: u32 = if bound { 0x8000_0001 } else { u32::MAX };
                put(&mut mem, channel, &graph.to_le_bytes());
                put(&mut mem, channel + 4, &0x0001_0000u32.to_le_bytes());
                put(&mut mem, channel + 0x12, &0x0352u16.to_le_bytes());
            }
            put(&mut mem, MANAGER + 0x6c, &[0xa5]);
            put(&mut mem, MANAGER + 0x80, &weight.to_le_bytes());
            put(&mut mem, STACK, &EXIT.to_le_bytes());

            let mut ours = FakeGuest::new();
            ours.put(0, &mem.bytes);
            Manager(MANAGER).update_blend_flags(&mut ours).unwrap();

            let mut code = image.original();
            code.prime(BLEND_FLAGS);
            let mut cpu = Cpu {
                gpr: [MANAGER, 0, 0, 0, STACK, 0, 0, 0],
                eip: BLEND_FLAGS,
                eflags: 0x2,
                mxcsr: 0x1f80,
                ..Default::default()
            };
            for _ in 0..128 {
                if let Flow::Return { target: EXIT } =
                    lifted::code::step(&mut code, &mut cpu, &mut mem).unwrap()
                {
                    break;
                }
            }
            assert_eq!(cpu.eip, EXIT, "manager blend flags case {case}");
            same_ram(&mem, &ours, &format!("manager blend flags case {case}"));
        }
    }

    #[test]
    fn first_person_tick_matches_lifted_on_local_mapping_and_unit_clear() {
        use engine::players_phases as phase;

        let Some(ram) = image_ram() else { return };
        // Past the four first-person blocks at `FP_BLOCK` (4 * 0x20cc).
        const GLOBALS: u32 = 0x0070_9000;
        const PLAYERS: u32 = 0x0070_a000;
        const DATUMS: u32 = 0x0070_b000;
        const BITMAP: u32 = PLAYERS + 0x80;
        const ENGINE: u32 = 0x0070_f000;
        let mut rng = Rng(0x78ca_116d);
        for (case, selection) in [0u8, 1, 3, 0xff].into_iter().enumerate() {
            let mut mem = ram.clone();
            first_person_world(&mut mem, &mut rng);
            let word = |m: &mut FlatMemory, a, v: u32| put(m, a, &v.to_le_bytes());
            word(&mut mem, phase::GLOBALS, GLOBALS);
            word(&mut mem, phase::PLAYERS, PLAYERS);
            word(&mut mem, PLAYERS + 0x20, 16);
            word(&mut mem, PLAYERS + 0x24, phase::PLAYER_SIZE);
            word(&mut mem, PLAYERS + 0x38, 4);
            word(&mut mem, PLAYERS + 0x3c, 4);
            put(&mut mem, PLAYERS + 0x40, &0xec74u16.to_le_bytes());
            word(&mut mem, PLAYERS + 0x44, DATUMS);
            word(&mut mem, PLAYERS + 0x48, BITMAP);
            word(&mut mem, BITMAP, 15);
            word(&mut mem, phase::ENGINE, ENGINE);
            word(&mut mem, ENGINE + 8, if case == 2 { 1 } else { 2 });
            for user in 0..4 {
                let block = FP_BLOCK + user * phase::USER_SIZE;
                let mapped = user % 2 == 0;
                word(&mut mem, GLOBALS + 0xc + 4 * user, if mapped { user } else { u32::MAX });
                let player = DATUMS + user * phase::PLAYER_SIZE;
                put(&mut mem, player, &(0xec70 + user as u16).to_le_bytes());
                put(&mut mem, player + phase::SELECTED, &[selection]);
                word(&mut mem, player + phase::UNIT, u32::MAX);
                word(&mut mem, block + 4, if user == 2 { handle(0) } else { u32::MAX });
                for slot in 0..2 {
                    let state = block + phase::SLOT_STATE + slot * phase::SLOT_STRIDE;
                    word(&mut mem, state, u32::MAX);
                    put(&mut mem, state + 0xec, &[0; 2]);
                }
            }

            compare_args(
                phase::FIRST_PERSON,
                &[],
                0,
                &[],
                0,
                &|cx| {
                    Box::pin(async move {
                        phase::row::run_alone(&cx).await?;
                        Ok(entry::Ret::new(0, 0))
                    })
                },
                &mut mem,
                &format!("first-person tick case {case}"),
            );
        }
    }

    #[test]
    fn first_person_blend_track_matches_lifted() {
        let Some(ram) = image_ram() else { return };
        let image = lifted::image::Image::get().expect("image");
        const PALETTES: u32 = 0x0079_0000;
        const CLOCK: u32 = 0x0078_0000;
        for (case, (enabled, elapsed, duration, flags, seconds, rate, count)) in [
            (false, 3i8, 6i8, 1u8, 1.0f32, 30i16, 4u32),
            (true, 3, 30, 1, 0.5, 30, 4),
            (true, 9, 30, 0, 0.25, 30, 0),
            (true, 3, 8, 3, 0.30, 30, 64),
            (true, 0x7f, 0, 0x80, 0.25, 30, 4),
            (true, -3, -4, 1, 0.0, 30, 4),
            (true, -3, -4, 1, 0.5, 30, 4),
            (true, 0, 0, 0, 1.0, -30, 4),
            (true, 3, 8, 1, f32::NAN, 30, 4),
            (true, 3, 8, 1, f32::INFINITY, 30, 4),
            (true, 3, 8, 0, 10.0, 30, 64),
        ].into_iter().enumerate() {
            let mut mem = ram.clone();
            let user = (case % 4) as u32;
            let slot = (case % 2) as u32;
            let block = FP_BLOCK + user * 0x20cc;
            let weapon = block + 0xc + slot * 0x1010;
            let timer = weapon + 0x6c;
            let bank = PALETTES + ((2 * user + slot) << 12);
            put(&mut mem, 0x004e_9bc8, &FP_BLOCK.to_le_bytes());
            put(&mut mem, 0x004e_9bc4, &PALETTES.to_le_bytes());
            put(&mut mem, 0x0051_0c54, &CLOCK.to_le_bytes());
            put(&mut mem, CLOCK + 2, &rate.to_le_bytes());
            put(&mut mem, CLOCK + 4, &(1.0f32 / 30.0).to_le_bytes());
            put(&mut mem, block, &[u8::from(enabled) << 1]);
            put(&mut mem, timer, &[elapsed as u8, duration as u8, 0xaa, flags]);
            put(&mut mem, weapon + 0x300, &count.to_le_bytes());
            let source: Vec<u8> = (0..0x800).map(|i| (i * 7 + 3) as u8).collect();
            put(&mut mem, bank, &source);
            put(&mut mem, bank + 0x800, &[0xfe; 0x800]);
            put(&mut mem, STACK, &EXIT.to_le_bytes());
            put(&mut mem, STACK + 4, &seconds.to_le_bytes());

            let mut ours = FakeGuest::new();
            ours.put(0, &mem.bytes);
            fin::blend_track(&mut ours, user, slot, seconds.to_bits()).unwrap();

            let mut code = image.original();
            code.prime(fin::TRACK);
            let mut cpu = Cpu {
                gpr: [user, slot, 0, 0, STACK, 0, 0, 0],
                eip: fin::TRACK,
                eflags: 0x2,
                mxcsr: 0x1f80,
                ..Default::default()
            };
            cpu.x87.control = 0x027f;
            for _ in 0..10_000 {
                if let Flow::Return { target: EXIT } =
                    lifted::code::step(&mut code, &mut cpu, &mut mem).unwrap()
                {
                    break;
                }
            }
            assert_eq!(cpu.eip, EXIT, "blend track case {case}");
            assert_eq!(cpu.gpr[4], STACK + 8, "blend track cleanup");
            let why = format!("blend track case {case}");
            // The callee also uses its value argument as scratch.
            put(&mut mem, STACK + 4, &seconds.to_le_bytes());
            same_ram(&mem, &ours, &why);
        }
    }

    fn fin_entry() -> u32 {
        engine::players_phases::FINISH
    }

    #[test]
    fn first_person_finish_matches_lifted() {
        let Some(ram) = image_ram() else { return };
        let mut r = Rng(0x5a17_c0de);
        let (mut calls, mut deep) = (0, 0);
        for case in 0..800 {
            let mut mem = ram.clone();
            first_person_world(&mut mem, &mut r);
            finish_world(&mut mem, &mut r);
            let user = r.next() % 4;
            let seed = r.next();
            let why = format!("case {case}: user {user} seed {seed:#x}");
            let (n, _) = compare_finish(seed, user, None, &mut mem, &why);
            calls += n;
            deep += usize::from(n >= 10);
        }
        assert!(calls > 1000, "the cases called the leaves: {calls}");
        assert!(deep > 10, "the cases reached both slots' channels: {deep}");
    }

    #[test]
    fn first_person_finish_pose_channels_match_lifted() {
        let Some(ram) = image_ram() else { return };
        let mut r = Rng(0x5a17_c0de);
        let mut observed = std::collections::BTreeSet::new();
        for case in 0..64 {
            let mut mem = ram.clone();
            first_person_world(&mut mem, &mut r);
            finish_world(&mut mem, &mut r);
            let user = (case / 2) % 4;
            let slot = case % 2;
            let b = FP_BLOCK + user * 0x20cc;
            let s = b + 0xc + slot * 0x1010;
            // A live weapon and matching model counts keep the pose on
            // its normal movement path, without rebuilding the slot.
            for (addr, value) in [
                (b + 8, 0), (s + 4, handle(2)), (0x0073_0800, 0),
                (0x0071_1004, 0), (0x0076_0004, 0), (0x0076_0014, 0),
                (0x0075_0048, 0), (s + 0xf4, 0), (s + 0xf8, 0),
                (s + 0x70, TRACK_GRAPH), (0x0077_200c, 3),
                (0x0078_0000, 30 << 16), (b + 0x202c, 0x0000_0501),
            ] {
                put(&mut mem, addr, &value.to_le_bytes());
            }
            for at in [s + 8, s + 0x98, s + 0xb8] {
                put(&mut mem, at, &TRACK_GRAPH.to_le_bytes());
                put(&mut mem, at + 4, &TRACK_CLIP.to_le_bytes());
            }
            let seed = r.next();
            let why = format!("pose {case}: user {user} slot {slot} seed {seed:#x}");
            let (_, ecx) = compare_finish(seed, user, Some(slot), &mut mem, &why);
            observed.extend(ecx);
        }
        for expected in [pose::TIMER_WEIGHT ^ 0x5a00_0000, pose::EVALUATE ^ 0x5a00_0000, 1] {
            assert!(observed.contains(&expected), "missing ecx {expected:#x} in {observed:#x?}");
        }
    }

    /// Phase 28's four callees: the two updates, the user state (`ret 4`,
    /// the user on the stack, `esi` the user) and the overlay (`eax` and
    /// `esi` the user): every register retail holds that a callee could read.
    const HUD: [Leaf; 4] = [
        Leaf(engine::players_phases::hud::SHARED, "", 0, 0),
        Leaf(engine::players_phases::hud::MESSAGES, "", 0, 0),
        Leaf(engine::players_phases::hud::USER_STATE, "s", 1, 4),
        Leaf(engine::players_phases::hud::USER_OVERLAY, "as", 0, 0),
    ];

    /// `hud` `0x1917b2` against the lifted body over random user states and
    /// overlay gates: the four callees are called in the same order with
    /// the same operands, and the byte the phase clears is the same.
    #[test]
    fn hud_matches_lifted() {
        use engine::players_phases::hud as h;
        let Some(ram) = image_ram() else { return };
        let mut r = Rng(0x4d55_0001);
        let (mut calls, mut gated) = (0, 0);
        for case in 0..200 {
            let mut mem = ram.clone();
            let (states, gate) = (0x0078_0000u32, 0x0079_0000u32);
            put(&mut mem, h::STATES, &states.to_le_bytes());
            put(&mut mem, h::OVERLAY_GATE, &gate.to_le_bytes());
            // The cleared byte starts set or clear, and the gate byte takes any value.
            put(&mut mem, states + h::CLEARED, &[r.pick(&[0u8, 1, 0xff])]);
            let on = r.pick(&[0u8, 1, 0x80, 0xff, 0, 1]);
            put(&mut mem, gate + h::OVERLAY_GATE_BYTE, &[on]);
            let seed = r.next();
            let why = format!("case {case}: gate {on:#x} seed {seed:#x}");
            let n = compare_args(
                h::ENTRY,
                &HUD,
                seed,
                &[],
                0,
                &|cx| {
                    Box::pin(async move {
                        h::run_alone(&cx).await?;
                        Ok(entry::Ret::new(0, 0))
                    })
                },
                &mut mem,
                &why,
            );
            // Two updates and four user states, and four overlays when the gate is on.
            assert_eq!(n, if on != 0 { 10 } else { 6 }, "{why}");
            calls += n;
            gated += usize::from(on != 0);
        }
        assert!(calls > 1000, "the cases called the leaves: {calls}");
        assert!(gated > 50 && gated < 200, "the gate took both values: {gated}");
    }
}

#[path = "ai_update/player_slots.rs"]
mod player_slots;
#[path = "ai_update/squads.rs"]
mod squads;
#[path = "ai_update/maintenance.rs"]
mod maintenance;
#[path = "ai_update/actors.rs"]
mod actors;
#[path = "ai_update/dialogue_queues.rs"]
mod dialogue_queues;
#[path = "ai_update/slot_updates.rs"]
mod slot_updates;
#[path = "ai_update/teardown.rs"]
mod teardown;
