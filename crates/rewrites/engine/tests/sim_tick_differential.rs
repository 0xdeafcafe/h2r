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
//! page compare covers its writes.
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
    let ledger: &'static Mutex<sim_tick::Ledger> = Box::leak(Box::new(Mutex::new(sim_tick::Ledger::new())));
    let f = move |cx: entry::Cx| -> EntryFuture { Box::pin(sim_tick::run_rows(cx, ledger, sim_tick::Present::Always, sim_tick::Bodies::NONE, &sim_tick::Rows::TESTS)) };
    let regs = Regs { esp: STACK, ..Default::default() };
    let record = STACK - sim_tick::RECORD_SIZE;
    let callee = |c: &entry::GuestCall, m: &mut dyn GuestMemory| {
        if c.target == sim_tick::RECORD_BEFORE {
            m.set_u8(record + sim_tick::RUN_FLAG, 1).unwrap();
        }
        Regs::default()
    };
    let run = entry::testing::run(&f, g, regs, callee);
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

#[test]
fn phases_run_in_retail_order() {
    let Some((lifted, _, _)) = lifted_calls() else { return };
    let phases: Vec<u32> = lifted.iter().map(|c| c.target).filter(|&t| !is_envelope(t)).collect();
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
    let envelope = |v: &[Seen]| -> Vec<(u32, [u32; 2])> {
        v.iter()
            .filter(|c| is_envelope(c.target))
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
            .filter(|c| !is_envelope(c.target))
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
    let mut got = vec![0u8; lifted.bytes.len()];
    ours.read(0, &mut got).unwrap();
    let dead = (STACK as usize - 0x1000)..(STACK as usize + 4);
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
    use engine::post_game::{self, END, ENGINE, ENGINES, GAME, GUEST_CALLS, HELD, SCORED, SHOW};
    use engine::round_state;
    let Some(ram) = image_ram() else { return };
    const G: u32 = 0x0060_0000;
    const E: u32 = 0x0060_2000;
    const OBJ: u32 = 0x0060_4000;
    const VT: u32 = 0x0060_4100;
    const TICKS: u32 = 0x0060_4200;
    /// The engine's state virtual: any address, stubbed.
    const VCALL: u32 = 0x0015_8000;
    let f: fn(entry::Cx) -> EntryFuture = |cx| {
        Box::pin(async move {
            post_game::run(&cx, 0x40).await?;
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
                                    put(&mut mem, VT + round_state::VIRTUAL, &VCALL.to_le_bytes());
                                    put(&mut mem, round_state::TIME, &TICKS.to_le_bytes());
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
                                        .chain(round_state::GUEST_CALLS)
                                        .copied()
                                        .chain([VCALL])
                                        .collect();
                                    let pops = [(END, 4), (SCORED, 4), (round_state::OBJECT_FLAGS, 8), (VCALL, 4)];
                                    let lifted = lifted_phase_popping(post_game::ENTRY, &stubs, &pops, &mut mem);
                                    let targets = |v: &[Stubbed]| v.iter().map(|c| c.0).collect::<Vec<_>>();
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

// `players_before` and `players_after` against their lifted functions
// (`engine::players_before`, `engine::players_after`): seeded players,
// objects, engine and record state; every leaf stubbed on both sides. The
// stubs answer from a seed by target; the calls (target, the registers and
// stack words the port sets) and every byte of RAM but the dead stack must
// agree.

mod players {
    use super::*;
    use engine::players_phases::finish as fin;
    use engine::players_phases::slot as fp;
    use engine::{players_after as after, players_before as before};

    /// What a stubbed leaf is compared on: the registers (`a` eax, `c` ecx,
    /// `d` edx, `i` edi), the stack words compared and the words it pops.
    pub struct Leaf(pub u32, pub &'static str, pub usize, pub u32);

    /// `players_after`'s guest calls: its Rust callees (`players_after::{effect,
    /// held, leaves, volumes}`) run on the lifted side as the lifted code.
    pub const AFTER: [Leaf; 11] = [
        Leaf(after::effect::CREATE, "", 1, 4),
        Leaf(after::held::SHAPE_TYPE, "ac", 0, 0),
        Leaf(after::held::QUERY, "acd", 4, 16),
        Leaf(after::FLAG_UNIT, "ac", 0, 0),
        Leaf(after::EVENT_SEND, "d", 0, 0),
        Leaf(after::EVENT_QUEUE, "i", 0, 0),
        Leaf(after::REPLY_SEND, "", 6, 24),
        Leaf(after::volumes::STRING, "ai", 1, 4),
        Leaf(after::volumes::MESSAGE, "a", 1, 4),
        Leaf(after::STEP, "", 1, 4),
        Leaf(after::SLOT_STEP, "a", 0, 0),
    ];

    /// The engine virtual `+0x18` the prologue calls, seeded in the
    /// engine's vtable.
    pub const PRESENCE: u32 = 0x0001_0040;

    pub const BEFORE: [Leaf; 17] = [
        Leaf(before::SPAWN_OK, "a", 0, 0),
        Leaf(before::RESPAWN_A, "a", 0, 0),
        Leaf(before::SPAWN_AT, "", 1, 4),
        Leaf(before::SPAWN_DONE, "", 0, 0),
        Leaf(before::DISPLAY_TEST, "", 0, 0),
        Leaf(before::REPLY_C, "", 3, 12),
        Leaf(before::REPLY_D, "a", 2, 8),
        Leaf(before::NO_BODY, "i", 0, 0),
        Leaf(before::COOP_BLOCKER, "", 1, 4),
        Leaf(before::COOP_AI_NEAR, "", 0, 0),
        Leaf(before::COOP_PLACE, "bs", 1, 4),
        Leaf(before::MESSAGE, "ac", 6, 24),
        Leaf(before::EVENT_SEND, "d", 0, 0),
        Leaf(before::EVENT_QUEUE, "i", 0, 0),
        Leaf(before::PEER_FIND, "c", 1, 4),
        Leaf(before::PEER_DROP, "ad", 0, 0),
        Leaf(PRESENCE, "c", 1, 4),
    ];

    const DEAD: std::ops::Range<u32> = (STACK - 0x1000)..(STACK + 4);
    const RECORD: u32 = 0x0070_0000;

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

    const OBJECTS_AT: u32 = 0x0062_0000;
    fn handle(k: u32) -> u32 {
        (0x8000 + k) << 16 | k
    }

    /// Seeds the players, objects, records and engine state both phases read.
    fn world(mem: &mut FlatMemory, r: &mut Rng, machine: u8, mode: u32) -> u32 {
        const P: u32 = 0x0060_1000;
        let n = 1 + r.next() % 6;
        for (at, v) in [
            (0x4e8c24, 0x0060_0000u32),
            (0x4e0300, 0x0061_0000),
            (0x4e6948, 0x0063_0000),
            (0x510c54, 0x0063_1000),
            (0x4e7408, 0x0063_2000),
            (0x4e8c20, 0x0063_3000),
            (0x510c50, 0x0063_4000),
            (0x4e034c, 0x0064_0000),
            (0x4e9ae8, 0x0064_3000),
            (0x4e0350, 0x0064_5000),
            (0x502120, 0x0064_4000),
        ] {
            put(mem, at, &v.to_le_bytes());
        }
        let w = |mem: &mut FlatMemory, at: u32, v: u32| put(mem, at, &v.to_le_bytes());
        w(mem, 0x0060_0000 + 0x38, n);
        w(mem, 0x0060_0000 + 0x48, 0x0060_3000);
        w(mem, 0x0060_0000 + 0x24, 0x21c);
        w(mem, 0x0060_0000 + 0x44, P);
        let valid = r.next() & ((1 << n) - 1);
        w(mem, 0x0060_3000, valid);
        for k in 0..4u32 {
            let o = OBJECTS_AT + 0x400 * k;
            w(mem, 0x0061_1000 + 12 * k + 8, o);
            put(mem, 0x0061_1000 + 12 * k, &((0x8000 + k) as u16).to_le_bytes());
            let parent = if k > 0 && r.next() % 2 == 0 { handle(k - 1) } else { u32::MAX };
            w(mem, o + 0x14, parent);
            w(mem, o + 4, r.next() & 0x0004_0000 | r.next() & 1);
            put(mem, o + 0x10a, &[r.next() as u8]);
            put(mem, o + 0x134, &[r.next() as u8]);
            w(mem, o + 0x12c, r.pick(&[u32::MAX, 0]));
            put(mem, o + 0x2c, &(r.next() as u16).to_le_bytes());
            // No driver: `players_after`'s damage owner `d66d0` stops here.
            w(mem, o + 0x248, u32::MAX);
        }
        w(mem, 0x0061_0000 + 0x44, 0x0061_1000);
        w(mem, 0x0063_0000 + 8, mode);
        put(mem, 0x0063_0000 + 0xc, &[machine]);
        w(mem, 0x0063_0000 + 0x1bc, r.pick(&[0, 90, 45]));
        put(mem, 0x0063_1000 + 2, &(r.pick(&[30u16, 15, 1, 0, 0xfff0])).to_le_bytes());
        w(mem, 0x0063_1000 + 4, r.pick(&[0.5f32, 1.0, 2.0, 0.0, f32::NAN]).to_bits());
        w(mem, 0x0063_1000 + 8, r.next() % 64);
        w(mem, 0x0063_2000, r.next());
        w(mem, 0x0063_3000 + 0xa8, r.pick(&[u32::MAX, 7]));
        put(mem, 0x0063_3000 + 0xa6, &r.pick(&[0u16, 5, 12, 13]).to_le_bytes());
        put(mem, 0x0063_3000 + 6, &[r.next() as u8 & 1]);
        put(mem, 0x0063_3000 + 7, &[r.next() as u8 & 1]);
        put(mem, 0x0063_4000 + 6, &[r.next() as u8 & 1]);
        put(mem, 0x0063_4000 + 0x22, &[r.next() as u8 & 1]);
        w(mem, 0x0064_0000 + 0x134, 0x0064_1000);
        w(mem, 0x0064_0000 + 0x144, 0x0064_2000);
        w(mem, 0x0064_1000 + 0xb4, r.pick(&[u32::MAX, 5]));
        w(mem, 0x0064_2000 + 0x28, r.next());
        w(mem, 0x0064_3000 + 0xc14, 0);
        w(mem, 0x0055_e4d0, r.pick(&[0, 1]));
        for k in 0..8 {
            w(mem, 0x0064_3000 + 0x2c + 4 * k, r.pick(&[u32::MAX, 0x77]));
        }
        put(mem, 0x0046_86c4, &[3, 0]);
        let records = r.next() % 4;
        w(mem, 0x0064_5000 + 0x130, records);
        w(mem, 0x0064_5000 + 0x134, 0x0064_6000);
        // Four trigger volumes with no object, forward x and up z, at
        // (-1, -1, -1): the even ones hold the objects' centres (the origin).
        w(mem, 0x0064_5000 + 0x10c, 0x0064_7000);
        // Three structure BSPs, so a record's switch `+4` may be one.
        w(mem, 0x0064_5000 + 0x210, 3);
        for k in 0..4u32 {
            let v = 0x0064_7000 + 0x44 * k;
            put(mem, v + 4, &0xffffu16.to_le_bytes());
            for (off, x) in [(0xc, 1.0f32), (0x20, 1.0), (0x24, -1.0), (0x28, -1.0), (0x2c, -1.0)] {
                w(mem, v + off, x.to_bits());
            }
            let e = if k % 2 == 0 { 2.0f32 } else { 0.5 };
            for off in [0x30, 0x34, 0x38] {
                w(mem, v + off, e.to_bits());
            }
        }
        for k in 0..records {
            let a = 0x0064_6000 + 0xe * k;
            put(mem, a, &((r.next() % 4) as u16).to_le_bytes());
            put(mem, a + 2, &r.pick(&[3u16, 4]).to_le_bytes());
            put(mem, a + 4, &(r.next() as u16).to_le_bytes());
        }
        for i in 0..n {
            let a = P + 0x21c * i;
            put(mem, a, &(0x7000 + i as u16).to_le_bytes());
            put(mem, a + 2, &(r.next() as u16).to_le_bytes());
            put(mem, a + 3, &[r.next() as u8]);
            put(mem, a + 0x28, &r.pick(&[0xffffu16, 0, 1, 2]).to_le_bytes());
            let unit = r.pick(&[u32::MAX, handle(0), handle(1), handle(2), handle(3), 0]);
            w(mem, a + 0x2c, unit);
            w(mem, a + 0x30, r.pick(&[u32::MAX, handle(1)]));
            for off in [0x3e, 0x3f, 0x40] {
                put(mem, a + off, &[r.pick(&[0u8, 1, 5, 0x80, 0xfe, 0xff])]);
            }
            w(mem, a + 0x16c, r.pick(&[0, 1, 2, 0xffff_ffff]));
            put(mem, a + 0x180, &r.pick(&[0u16, 1, 3, 0xffff]).to_le_bytes());
        }
        n
    }

    /// Calls the lifted function makes into `leaves`, and the calls the
    /// Rust body `f` makes on a guest holding the same RAM.
    fn compare(
        entry: u32,
        leaves: &[Leaf],
        seed: u32,
        arg: Option<u32>,
        f: fn(entry::Cx, u32) -> EntryFuture,
        mem: &mut FlatMemory,
        why: &str,
    ) -> usize {
        let args: Vec<u32> = arg.into_iter().collect();
        compare_args(entry, leaves, seed, &args, arg.unwrap_or(0), &move |cx| f(cx, arg.unwrap_or(0)), mem, why)
    }

    /// [`compare`] for a function with `args` on the stack and `ecx` set.
    /// A leaf's registers are `a` eax, `c` ecx, `d` edx, `b` ebx, `s` esi
    /// and `i` edi.
    fn compare_args(
        entry: u32,
        leaves: &[Leaf],
        seed: u32,
        args: &[u32],
        ecx: u32,
        f: &(dyn Fn(entry::Cx) -> EntryFuture + Send + Sync),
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
                    cpu.eip = mem.read_u32(sp).unwrap();
                    cpu.gpr[4] = sp + 4 + l.3;
                    cpu.gpr[0] = answer(seed, target);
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

    #[test]
    fn players_after_matches_lifted() {
        let Some(ram) = image_ram() else { return };
        let mut r = Rng(0x9e37_79b9);
        let (mut calls, mut cases) = (0, 0);
        for case in 0..400 {
            let mut mem = ram.clone();
            let machine = r.pick(&[0u8, 0, 4]);
            let n = world(&mut mem, &mut r, machine, 1);
            let seed = r.next();
            let why = format!("case {case}: {n} players, machine {machine}, seed {seed:#x}");
            calls += compare(
                after::ENTRY,
                &AFTER,
                seed,
                None,
                |cx, _| Box::pin(async move {
                    after::run(&cx, 0x40).await?;
                    Ok(entry::Ret::new(0, 0))
                }),
                &mut mem,
                &why,
            );
            cases += 1;
        }
        assert!(calls > 1000, "the cases called the leaves: {calls} calls in {cases} cases");
    }

    /// What `players_before`'s Rust callees read past [`world`]: the
    /// engine's vtable, the network and its machines, the co-op respawn
    /// state, the local users, the spectate and mark state.
    fn before_world(mem: &mut FlatMemory, r: &mut Rng, n: u32) {
        const P: u32 = 0x0060_1000;
        let w = |mem: &mut FlatMemory, at: u32, v: u32| put(mem, at, &v.to_le_bytes());
        let (engine, net, base, rows) = (0x0064_7000, 0x0064_8000, 0x0064_9000, 0x0064_c000);
        let engine_at = r.pick(&[0, engine]);
        w(mem, 0x0055_e4d0, engine_at);
        w(mem, engine, engine + 0x100);
        w(mem, engine + 0x100 + before::PRESENCE_VIRTUAL, PRESENCE);
        // The network: networked or not, its state, the local id, a slot.
        put(mem, 0x004c_f770, &[r.next() as u8 & 1]);
        w(mem, 0x004c_f77c, net);
        w(mem, net + 8, r.pick(&[0, 1, 4]));
        w(mem, net + 4, base);
        w(mem, base + 0x20a4, rows);
        put(mem, rows + 0x77 * 8 + 0x44, &[r.pick(&[0u8, 4])]);
        put(mem, net + 0xd, &[r.pick(&[0u8, 1]); 6]);
        let slot = net + 0x100;
        w(mem, net + 0x40 + 4 * (r.next() % 15), r.pick(&[0, slot]));
        put(mem, slot + 2, &[r.pick(&[2u8, 3, 4])]);
        put(mem, slot + 0x78, &[r.next() as u8]);
        // The co-op respawn and the pause.
        put(mem, 0x0063_3000 + 0x9e, &[r.next() as u8 & 1]);
        put(mem, 0x0063_3000 + 0x9f, &[r.next() as u8 & 1]);
        w(mem, 0x0063_3000 + 0xa0, r.pick(&[0, 0, 1, 5]));
        put(mem, 0x0063_4000 + 5, &[r.next() as u8 & 1]);
        put(mem, 0x0063_0000 + 0x1121, &[r.next() as u8 & 1]);
        put(mem, 0x0063_0000 + 0x134, &[r.next() as u8 & 1]);
        put(mem, 0x0063_0000 + 0x132, &r.pick(&[0u16, 3]).to_le_bytes());
        put(mem, 0x004f_55e7, &[r.pick(&[0u8, 0, 1])]);
        // The object header the typed lookup reads, and the bipeds.
        w(mem, 0x0061_0000 + 0x38, 4);
        w(mem, 0x0061_0000 + 0x24, 12);
        for k in 0..4u32 {
            let o = OBJECTS_AT + 0x400 * k;
            put(mem, 0x0061_1000 + 12 * k + 3, &[r.pick(&[0u8, 0, 1])]);
            put(mem, o + 0xc1, &[r.next() as u8 & 1]);
            put(mem, o + 0x348, &[r.next() as u8 & 1]);
            put(mem, o + 0x399, &[r.next() as u8 & 0x1f]);
            put(mem, o + 0x3dc, &[r.pick(&[1u8, 2, 3])]);
            put(mem, o + 0x34c, &[r.next() as u8 & 1]);
            put(mem, o + 0x1fc, &r.pick(&[0xffffu16, 0]).to_le_bytes());
            put(mem, o + 0x216, &[r.pick(&[0u8, 1])]);
            w(mem, o + 0x30, r.next());
        }
        // The local users, the marks and the kernel tick.
        w(mem, 0x0051_e9c0, 0x0064_d000);
        w(mem, 0x0051_0a10, r.next() % 4);
        w(mem, 0x004c_f758, 2);
        w(mem, 0x0041_1690, 0x0064_7f00);
        w(mem, 0x0064_7f00, r.next());
        w(mem, 0x004c_f780, 0x0064_7e00);
        w(mem, 0x0064_7e0c, 0x0064_7d00);
        for i in 0..n {
            let a = P + 0x21c * i;
            w(mem, a + 0x1b0, r.pick(&[u32::MAX, 0x7000_0000, 0x7001_0001, 0x7002_0002]));
            put(mem, a + 0xc4, &[r.next() as u8 & 1]);
            put(mem, a + 0xc0, &[r.next() as u8]);
            w(mem, a + 0x190, r.pick(&[0, 1000]));
            w(mem, a + 0x24, r.pick(&[u32::MAX, 0]));
            w(mem, a + 0x38, r.next());
            put(mem, a + 0x3c, &[r.next() as u8]);
            put(mem, a + 0x14, &[r.pick(&[0u8, 1]); 6]);
        }
    }

    #[test]
    fn players_before_matches_lifted() {
        let Some(ram) = image_ram() else { return };
        let mut r = Rng(0x1357_9bdf);
        let mut calls = 0;
        for case in 0..400 {
            let mut mem = ram.clone();
            let machine = r.pick(&[0u8, 0, 4]);
            let mode = r.pick(&[1u32, 2, 2]);
            let n = world(&mut mem, &mut r, machine, mode);
            put(&mut mem, RECORD + 8, &r.next().to_le_bytes());
            for i in 0..n {
                let e = RECORD + 0xc + 0x5c * i;
                put(&mut mem, e + 0x1c, &[r.next() as u8]);
                put(&mut mem, e + 0x1d, &[r.next() as u8]);
                put(&mut mem, e, &r.next().to_le_bytes());
                put(&mut mem, e + 0x50, &r.pick(&[0.0f32, 0.0, 0.5, f32::NAN]).to_bits().to_le_bytes());
                put(&mut mem, e + 0x20, &[r.pick(&[0xffu8, 0xff, 1, 4])]);
                put(&mut mem, e + 0x28, &r.pick(&[0u16, 0, 3, 9]).to_le_bytes());
                put(&mut mem, e + 0x2c, &r.pick(&[u32::MAX, 2]).to_le_bytes());
                put(&mut mem, e + 0x34, &r.pick(&[u32::MAX, 2]).to_le_bytes());
            }
            before_world(&mut mem, &mut r, n);
            let seed = r.next();
            let why = format!("case {case}: {n} players, machine {machine}, mode {mode}, seed {seed:#x}");
            calls += compare(
                before::ENTRY,
                &BEFORE,
                seed,
                Some(RECORD),
                |cx, record| Box::pin(async move {
                    before::run(&cx, 0x40, record).await?;
                    Ok(entry::Ret::new(0, 4))
                }),
                &mut mem,
                &why,
            );
        }
        assert!(calls > 1000, "the cases called the leaves: {calls}");
    }

    /// The first-person slot refresh `0x167e86`: what it calls.
    pub const SLOT: [Leaf; 10] = [
        Leaf(fp::STATE_EVENT, "", 3, 12),
        Leaf(fp::UNIT_TEST, "a", 0, 0),
        Leaf(fp::CHANNEL_EVENT, "a", 3, 12),
        Leaf(fp::TAG_EVENT, "", 1, 4), // edi is 0 in its low word; the high word is stale
        Leaf(fp::MANAGER_INIT, "dis", 1, 4),
        Leaf(fp::NODE_NAME, "as", 0, 0),
        Leaf(fp::TRANSFORM, "a", 3, 12),
        Leaf(fp::GRAPH, "a", 0, 0),
        Leaf(fp::BIND, "cdis", 2, 8),
        Leaf(fp::TRACK, "adib", 1, 4),
    ];

    const FP_BLOCK: u32 = 0x0070_0000;

    /// Seeds the first-person block, the session's selection table, the
    /// objects, tags and the graph the stubs' small answers point at (page 0).
    fn first_person_world(mem: &mut FlatMemory, r: &mut Rng) {
        let w = |mem: &mut FlatMemory, at: u32, v: u32| put(mem, at, &v.to_le_bytes());
        for (at, v) in [(0x4e9bc8u32, FP_BLOCK), (0x4e034c, 0x0071_0000), (0x4e0300, 0x0072_0000), (0x4e3b44, 0x0074_0000)] {
            w(mem, at, v);
        }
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
            w(mem, d + 0x2ac, 0x0076_0000 + 0x100 * t);
            for i in 0..3 {
                w(mem, 0x0076_0000 + 0x100 * t + 16 * i + 4, r.pick(&[u32::MAX, 3, 0, 3]));
                w(mem, 0x0076_0000 + 0x100 * t + 16 * i + 0xc, r.pick(&[u32::MAX, 0x55, 0, 0x55]));
            }
        }
        // The graph at page 0 (a stub answers 0 or 1): three entries.
        w(mem, 0xc, 3);
        w(mem, 0x10, 0x0077_0000);
        for i in 0..3u32 {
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

    #[test]
    fn first_person_slot_refresh_matches_lifted() {
        let Some(ram) = image_ram() else { return };
        let mut r = Rng(0x2468_ace1);
        let (mut calls, mut deep) = (0, 0);
        for case in 0..1500 {
            let mut mem = ram.clone();
            first_person_world(&mut mem, &mut r);
            let (user, slot) = (r.next() % 4, r.next() % 2);
            let seed = r.next();
            let why = format!("case {case}: user {user} slot {slot} seed {seed:#x}");
            let n = compare_args(
                fp::REFRESH,
                &SLOT,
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
            deep += usize::from(n >= 9);
        }
        assert!(calls > 2000, "the cases called the leaves: {calls}");
        assert!(deep > 20, "the cases reached the track lookups: {deep}");
    }

    /// The first-person finish `0x166d75`: what it calls. Beside the
    /// registers of [`Leaf`], `0` and `5` are the low words of `xmm0` and
    /// `xmm5`, `l` is `dl`, and each `f` the next x87 operand from `st(0)`
    /// up. The slot clear `168311`, the seat id `166561`, the channel reset
    /// `1c63f0` and the slot's last step `16840e` are Rust on our side and
    /// run lifted on the other.
    pub const FINISH: [Leaf; 28] = [
        Leaf(fp::UNIT_TEST, "a", 0, 0),
        Leaf(fin::SMOOTH, "0", 1, 4),
        Leaf(fin::USER_TEST, "a", 0, 0),
        Leaf(fin::ANIMATION_VALID, "a", 0, 0),
        Leaf(fin::UPDATE, "s", 5, 0x14),
        Leaf(fin::SLOT_EVENT, "", 2, 8),
        Leaf(fin::LENGTH, "a", 0, 0),
        Leaf(fin::UNIT_FLAG, "c", 0, 0),
        Leaf(fin::UNIT_FLAG_2, "a", 0, 0),
        Leaf(fin::LOOKUP, "as", 1, 4),
        Leaf(fin::CHANNEL_LIVE, "a", 0, 0),
        Leaf(fin::CHANNEL_STEP, "cd", 2, 8),
        Leaf(fp::BIND, "cdsi", 2, 8),
        Leaf(fin::CHANNEL_VALUE, "a", 0, 0),
        Leaf(fin::FMOD, "ff", 0, 0),
        Leaf(fin::CHANNEL_SET, "a", 1, 4),
        Leaf(fin::FILTER, "sil5", 5, 0x14),
        Leaf(fin::MANAGER_STEP, "s", 0, 0),
        Leaf(fin::SPEED, "a", 0, 0),
        Leaf(fin::HELD, "c", 0, 0),
        Leaf(fin::RANGE, "c", 2, 8),
        Leaf(fin::SECONDS, "", 1, 4),
        Leaf(fp::CHANNEL_EVENT, "a", 3, 12),
        Leaf(fin::POSE, "", 2, 8),
        Leaf(fin::IDLE_TEST, "", 0, 0),
        Leaf(fp::TAG_EVENT, "", 1, 4),
        Leaf(fin::TIMER, "c", 0, 0),
        Leaf(fin::TRACK, "ac", 1, 4),
    ];

    /// The finish's leaves that answer in `xmm0`, and in `st(0)` with the
    /// x87 operands each pops.
    const XMM0_OUT: [u32; 3] = [fin::SMOOTH, fin::CHANNEL_VALUE, fin::SPEED];
    const ST0_OUT: [(u32, u32); 3] = [(fin::LENGTH, 0), (fin::RANGE, 0), (fin::FMOD, 2)];

    /// A leaf's `eax`: [`answer`], but `187a40` says "nothing held" as
    /// `0xffff`.
    fn int_answer(seed: u32, target: u32) -> u32 {
        let a = answer(seed, target);
        if target == fin::HELD { a * 0xffff } else { a }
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

    /// Seeds what the finish reads beyond [`first_person_world`]: the game
    /// time, the seat inputs, the session's idle range, the random seed,
    /// the block's axes and the slots' channels, timers and clips, the
    /// objects' vectors and the weapon tags' bounds.
    fn finish_world(mem: &mut FlatMemory, r: &mut Rng) {
        let w = |mem: &mut FlatMemory, at: u32, v: u32| put(mem, at, &v.to_le_bytes());
        let f = |r: &mut Rng, of: &[f32]| r.pick(of).to_bits();
        const CLOCK: u32 = 0x0078_0000;
        const INPUTS: u32 = 0x0078_1000;
        const RANGE: u32 = 0x0078_2000;
        const SEED: u32 = 0x0078_3000;
        w(mem, 0x0051_0c54, CLOCK);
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
            put(mem, ub + 0x202d, &[r.pick(&[0u8, 1])]);
            for off in (0x2030..0x2060).step_by(4) {
                w(mem, ub + off, f(r, &[0.0, 0.0, 0.5, -2.0, 1.0]));
            }
            for slot in 0..2u32 {
                let s = ub + 0xc + slot * 0x1010;
                put(mem, s + 0x19, &[r.next() as u8]);
                w(
                    mem,
                    s + 0x84,
                    r.pick(&[0x0400_000c, 0x0400_000c, 0x0b00_0067, 0x0600_005f, 0]),
                );
                w(mem, s + 0xa0, r.pick(&[0x0600_00d8, 0]));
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
                w(mem, s + 0x300, r.next());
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
    fn compare_finish(seed: u32, user: u32, mem: &mut FlatMemory, why: &str) -> usize {
        let leaves = &FINISH;
        let get = |t: u32| leaves.iter().find(|l| l.0 == t);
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
        // Ours.
        let mut g = FakeGuest::new();
        g.put(0, &mem.bytes);
        let f = move |cx: entry::Cx| -> EntryFuture {
            Box::pin(async move {
                fin::run(&cx, 0, user).await?;
                Ok(entry::Ret::new(0, 4))
            })
        };
        let run = entry::testing::run(
            &f,
            g,
            Regs {
                esp: STACK,
                ..Default::default()
            },
            |c, _| Regs {
                eax: int_answer(seed, c.target),
                xmm0: xmm0(c.target).map_or(0, u128::from),
                st0: st0(c.target),
                ..Default::default()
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
        code.prime(fin_entry());
        let mut cpu = Cpu {
            gpr: [0, 0, 0, 0, STACK, 0, 0, 0],
            eip: fin_entry(),
            eflags: 0x2,
            mxcsr: 0x1fa0,
            ..Default::default()
        };
        cpu.x87.control = 0x027f;
        let mut lifted_calls = Vec::new();
        for _ in 0..4_000_000 {
            match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{e}")) {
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
                    cpu.eip = mem.read_u32(sp).unwrap();
                    cpu.gpr[4] = sp + 4 + l.3;
                    cpu.gpr[0] = int_answer(seed, target);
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
        same_ram(mem, &run.guest, why);
        ours.len()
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
            let n = compare_finish(seed, user, &mut mem, &why);
            calls += n;
            deep += usize::from(n >= 24);
        }
        assert!(calls > 4000, "the cases called the leaves: {calls}");
        assert!(deep > 20, "the cases reached both slots' channels: {deep}");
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
