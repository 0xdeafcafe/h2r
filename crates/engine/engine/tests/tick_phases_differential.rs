//! The phases in `engine::tick_phases` against their lifted bodies: the
//! lifted phase runs on the IR interpreter over the image's RAM with only
//! the module's `GUEST_CALLS` stubbed (every ported callee runs lifted),
//! and the Rust phase runs on a guest holding the same RAM. The stubbed
//! calls and every byte of RAM but the dead stack must agree.
//!
//! Needs the user's XBE (`lifted::image`); skipped without it.
#![cfg(feature = "differential")]

use guest_layout::entry::{self, EntryFuture, Regs};
use guest_layout::memory::GuestMemory;
use guest_layout::testing::FakeGuest;
use ir::interp::{Cpu, FlatMemory, Flow};
use lifted::Code;

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;
/// The update record the phases after the first see in `EBX`.
const RECORD: u32 = 0x0070_0000;

fn image_ram() -> Option<FlatMemory> {
    let image = lifted::image::Image::get()?;
    let mut mem = image.ram.clone();
    mem.bytes.truncate(RAM);
    Some(mem)
}

fn put(mem: &mut FlatMemory, at: u32, bytes: &[u8]) {
    assert!(mem.load(at, bytes), "{at:#x}");
}

fn put_u32(mem: &mut FlatMemory, at: u32, v: u32) {
    put(mem, at, &v.to_le_bytes());
}

/// The lifted phase at `entry`, `EBX` = [`RECORD`], run to its return on
/// `mem` under the game thread's control words: its calls into `stubs`,
/// each answered `eax` 0 and popping the bytes `pops` names.
fn lifted(entry: u32, stubs: &[u32], pops: &[(u32, u32)], mem: &mut FlatMemory) -> Vec<u32> {
    lifted_with_regs(entry, stubs, pops, mem, [0, 0, 0, RECORD, STACK, 0, 0, 0])
}

fn lifted_with_regs(
    entry: u32,
    stubs: &[u32],
    pops: &[(u32, u32)],
    mem: &mut FlatMemory,
    gpr: [u32; 8],
) -> Vec<u32> {
    lifted_with_result(entry, stubs, pops, mem, gpr).0
}

fn lifted_with_result(
    entry: u32,
    stubs: &[u32],
    pops: &[(u32, u32)],
    mem: &mut FlatMemory,
    gpr: [u32; 8],
) -> (Vec<u32>, u32) {
    lifted_observe_calls(entry, stubs, pops, mem, gpr, |_, _| {})
}

fn lifted_observe_calls(
    entry: u32,
    stubs: &[u32],
    pops: &[(u32, u32)],
    mem: &mut FlatMemory,
    gpr: [u32; 8],
    mut observe: impl FnMut(&Cpu, &FlatMemory),
) -> (Vec<u32>, u32) {
    let pop = |t: u32| pops.iter().find(|p| p.0 == t).map_or(0, |p| p.1);
    let image = lifted::image::Image::get().expect("image");
    let mut code = image.original();
    code.prime(entry);
    assert!(mem.load(STACK, &EXIT.to_le_bytes()));
    let mut cpu = Cpu {
        gpr,
        eip: entry,
        eflags: 0x2,
        mxcsr: 0x1f80,
        ..Default::default()
    };
    cpu.x87.control = 0x027f;
    let mut seen = Vec::new();
    for _ in 0..5_000_000 {
        if stubs.contains(&cpu.eip) {
            // A tail jump: the return address is the caller's.
            let target = cpu.eip;
            seen.push(target);
            let sp = cpu.gpr[4];
            cpu.eip = mem.read_u32(sp).unwrap();
            cpu.gpr[4] = sp + 4 + pop(target);
        }
        if cpu.eip == EXIT {
            return (seen, cpu.gpr[0]);
        }
        match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{e}")) {
            Flow::Call { target, .. } if stubs.contains(&target) => {
                observe(&cpu, mem);
                seen.push(target);
                let sp = cpu.gpr[4];
                cpu.eip = mem.read_u32(sp).unwrap();
                cpu.gpr[4] = sp + 4 + pop(target);
                cpu.gpr[0] = 0;
            }
            Flow::Return { target } if target == EXIT => return (seen, cpu.gpr[0]),
            _ => {}
        }
    }
    panic!("{entry:#x} did not return");
}

/// The Rust phase `entry` on a guest holding `mem`: its guest calls (each
/// answered `eax` 0), and the guest after.
fn ours(entry: u32, mem: &FlatMemory) -> (Vec<u32>, FakeGuest) {
    let mut g = FakeGuest::new();
    g.put(0, &mem.bytes);
    if let Some(row) = engine::game_seam::row(entry) {
        return ours_row(row, mem, g);
    }
    if let Some(row) = engine::players_seam::row(entry) {
        return ours_players_row(row, g);
    }
    let f = move |cx: entry::Cx| -> EntryFuture {
        Box::pin(async move {
            if engine::frame_services::PHASES.iter().any(|p| p.0 == entry) {
                engine::frame_services::run_entry(&cx, 0x40, entry).await?;
            } else if entry == engine::tick_phases::screen_shake::ENTRY {
                engine::tick_phases::screen_shake::run(&cx, 0x40, RECORD).await?;
            } else {
                let row = engine::sim_tick::SYSTEMS.iter().find(|row| row.entry == entry).unwrap();
                let engine::sim_tick::Run::Port(body) = row.run else {
                    panic!("expected a memory phase at {entry:#x}");
                };
                body.run(&cx, 0x40).await?;
            }
            Ok(entry::Ret::new(0, 0))
        })
    };
    let run = entry::testing::run(
        &f,
        g,
        Regs {
            esp: STACK,
            ebx: RECORD,
            ..Default::default()
        },
        |_, _| Regs::default(),
    );
    assert_eq!(run.result, Ok(entry::Ret::new(0, 0)));
    (run.calls.iter().map(|c| c.target).collect(), run.guest)
}

/// A game store row (`engine::game_seam`: the timers, the game-over check
/// and fade, the timed block) on `g`: the typed system over a test `World`,
/// its records imported from the guest before it and scattered back after
/// it, its callees called in the guest. The tick length is the game
/// time's, as the lifted phase reads it.
fn ours_row(row: &'static engine::sim_tick::System, mem: &FlatMemory, g: FakeGuest) -> (Vec<u32>, FakeGuest) {
    let time = ram_u32(mem, engine::game_seam::clock::TIME) as usize;
    let dt = mem
        .bytes
        .get(time + 4..time + 8)
        .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
    let tick = sim_world::Tick { tick: 0, rate_hz: 30, dt: f32::from_bits(dt) };
    let f = move |cx: entry::Cx| -> EntryFuture {
        Box::pin(async move {
            let game = std::sync::Arc::new(std::sync::Mutex::new(sim_game::GameState::default()));
            let mut world = sim_world::World::new(1);
            world
                .attach(Box::new(sim_game::GameStore(std::sync::Arc::clone(&game))))
                .unwrap();
            // The save policy's effects query reads the effects, objects and
            // players stores (empty here: no effect is near a unit).
            world.attach(Box::new(sim_players::PlayersState::default())).unwrap();
            world
                .attach(Box::new(sim_effects::table::EffectsStore(std::sync::Arc::default())))
                .unwrap();
            world
                .attach(Box::new(sim_objects::store::ObjectStore(std::sync::Arc::default())))
                .unwrap();
            engine::game_seam::run_row(&cx, &mut world, &game, row, &tick).await?;
            Ok(entry::Ret::new(0, 0))
        })
    };
    let run = entry::testing::run(
        &f,
        g,
        Regs { esp: STACK, ebx: RECORD, ..Default::default() },
        |_, _| Regs::default(),
    );
    assert_eq!(run.result, Ok(entry::Ret::new(0, 0)));
    (run.calls.iter().map(|c| c.target).collect(), run.guest)
}

/// A players row (`engine::players_seam`: `input_random`) on `g`: the
/// typed system over a test `World`, its inputs imported from the guest
/// before it and its writes scattered after it. The driver finds the tick
/// record `RECORD_SIZE` under the entry stack, so the cases put it there
/// as well as at [`RECORD`], where the lifted phase reads it.
fn ours_players_row(row: &'static engine::sim_tick::System, g: FakeGuest) -> (Vec<u32>, FakeGuest) {
    let tick = sim_world::Tick::new(0, 30);
    let f = move |cx: entry::Cx| -> EntryFuture {
        Box::pin(async move {
            let mut world = sim_world::World::new(1);
            engine::players_seam::run_row(&cx, &mut world, row, &tick).await?;
            Ok(entry::Ret::new(0, 0))
        })
    };
    let run = entry::testing::run(
        &f,
        g,
        Regs { esp: STACK, ebx: RECORD, ..Default::default() },
        |_, _| Regs::default(),
    );
    assert_eq!(run.result, Ok(entry::Ret::new(0, 0)));
    (run.calls.iter().map(|c| c.target).collect(), run.guest)
}

/// Every byte of `lifted` and `ours` outside the stack page under `STACK`.
fn same_ram(lifted: &FlatMemory, ours: &FakeGuest, why: &str) {
    let mut got = vec![0u8; lifted.bytes.len()];
    ours.read(0, &mut got).unwrap();
    let dead = (STACK as usize - 0x1000)..(STACK as usize + 4);
    let first = lifted
        .bytes
        .iter()
        .zip(&got)
        .enumerate()
        .find(|(i, (a, b))| a != b && !dead.contains(i));
    assert_eq!(
        first.map(|(i, _)| format!("{i:#x}")),
        None,
        "{why}: first differing byte"
    );
}

/// A small xorshift for the seeded worlds.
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

/// Floats that cover each compare: signs, zero, both NaN kinds.
const FLOATS: [u32; 8] = [
    0,
    0x8000_0000,
    0x3f80_0000,
    0xbf80_0000,
    0x3e80_0000,
    0x7fc0_0000,
    0x7f80_0001,
    0x4120_0000,
];

fn ram_u32(mem: &FlatMemory, at: u32) -> u32 {
    u32::from_le_bytes(mem.bytes[at as usize..at as usize + 4].try_into().unwrap())
}

/// One case: the Rust phase and the lifted one from the same RAM.
fn case(entry: u32, stubs: &[u32], pops: &[(u32, u32)], mem: &FlatMemory, why: &str) {
    case_without(entry, stubs, pops, &[], mem, why);
}

/// [`case`], where the callees in `rust` are stubbed on the lifted side and
/// are Rust on ours: the lifted calls to them are not compared.
fn case_without(entry: u32, stubs: &[u32], pops: &[(u32, u32)], rust: &[u32], mem: &FlatMemory, why: &str) {
    let (calls, guest) = ours(entry, mem);
    let mut lifted_mem = mem.clone();
    let mut stubbed = stubs.to_vec();
    stubbed.extend_from_slice(rust);
    let lifted_calls: Vec<u32> = lifted(entry, &stubbed, pops, &mut lifted_mem).into_iter().filter(|t| !rust.contains(t)).collect();
    assert_eq!(calls, lifted_calls, "{why}: the guest calls");
    same_ram(&lifted_mem, &guest, why);
}

/// Phase 21 and the end fade under it, run lifted whole: every gate, the
/// countdown at and around the threshold, with and without an engine.
#[test]
fn game_over_fade_matches_lifted() {
    use engine::game_seam::fade::{ENGINE, ENTRY, TIME};
    let Some(ram) = image_ram() else { return };
    const E: u32 = 0x0060_0000;
    const T: u32 = 0x0060_4000;
    const G: u32 = 0x0060_5000;
    let mut ram = ram;
    put_u32(&mut ram, ENGINE, E);
    put_u32(&mut ram, TIME, T);
    put_u32(&mut ram, engine::game_seam::engine::GAME, G);
    put_u32(&mut ram, G + 0xc14, 2);
    put_u32(
        &mut ram,
        engine::tick_phases::sound_classes::ROWS,
        0x0060_7000,
    );
    // The ticks around the threshold at 30 Hz.
    let at = f32::from_le_bytes(ram.bytes[0x45dc0c..0x45dc10].try_into().unwrap());
    let n = (at * 30.0) as i32;
    let mut cases = 0;
    for over in [0u8, 1] {
        for faded in [0u8, 1] {
            for left in [-1i32, 0, 1, 2, n, n + 1, n + 2, n + 50] {
                for length in [1.0f32 / 30.0, f32::NAN] {
                    for engine in [0u32, 0x0060_6000] {
                        let why = format!(
                            "over {over} faded {faded} left {left} length {length} engine {engine:#x}"
                        );
                        let mut mem = ram.clone();
                        put(&mut mem, E + 0x1128, &[over, faded]);
                        put_u32(&mut mem, E + 0x112c, left as u32);
                        put_u32(&mut mem, T + 4, length.to_bits());
                        put_u32(&mut mem, engine::game_seam::engine::ENGINES + 8, engine);
                        case(ENTRY, &[engine::tick_phases::sound_classes::END_FADE], &[], &mem, &why);
                        cases += 1;
                    }
                }
            }
        }
    }
    assert_eq!(cases, 128);
}

/// Phase 7, the post-game results, against the lifted body with `time`
/// and the standings stubbed (the standings write nothing, so the frame's
/// counts read the stack's zeros on both sides): shown or not, opened or
/// not, the ranked bit, live players and their machines, and machine rows
/// local, in the session or unknown.
#[test]
fn game_results_matches_lifted() {
    use engine::game_seam::engine::{HELD, SHOW};
    use engine::game_seam::results::{
        BLOCK, ENTRY, LOCAL_ID, OPENED, PLAYER_GLOBALS, PLAYERS, SESSION, STANDINGS, TIME,
    };
    const GUEST_CALLS: &[u32] = &[TIME, STANDINGS];
    let Some(ram) = image_ram() else { return };
    const G: u32 = 0x0060_0000;
    const E: u32 = 0x0060_2000;
    const HDR: u32 = 0x0060_4000;
    const PDATA: u32 = 0x0060_5000;
    const PG: u32 = 0x0060_8000;
    const SESS: u32 = 0x0060_9000;
    const PEERS: u32 = 0x0061_0000;
    let mut ram = ram;
    put_u32(&mut ram, engine::game_seam::engine::GAME, G);
    put_u32(&mut ram, engine::game_seam::engine::ENGINE, E);
    put_u32(&mut ram, G + 0xc14, 2);
    put_u32(&mut ram, engine::game_seam::engine::ENGINES + 8, 0x0060_6000);
    put(&mut ram, G + 0xe, &0b1011u16.to_le_bytes());
    put(&mut ram, E + 0x184, &[1]);
    put_u32(&mut ram, PLAYERS, HDR);
    put_u32(&mut ram, HDR + 0x38, 16);
    put_u32(&mut ram, HDR + 0x24, 0x200);
    put_u32(&mut ram, HDR + 0x44, PDATA);
    put_u32(&mut ram, PLAYER_GLOBALS, PG);
    for k in 0..16u32 {
        put(
            &mut ram,
            PG + 0x30 + 6 * k,
            &(0x1000 + k as u16).to_le_bytes(),
        );
    }
    put_u32(&mut ram, SESSION, SESS);
    put_u32(&mut ram, SESS + 0x1c, 0b0110);
    put(&mut ram, SESS + 0x24 + 6, &0x1002u16.to_le_bytes());
    put(&mut ram, SESS + 0x24 + 12, &0x1003u16.to_le_bytes());
    for (k, id, state) in [(2u32, 0x1002u16, 7u32), (5, 0x1003, 3)] {
        let p = PEERS + 0x528 * k;
        put_u32(&mut ram, p + 0xa8, state);
        put(&mut ram, p + 0xb1, &[8]);
        put(&mut ram, p + 0xc6, &id.to_le_bytes());
    }
    put(&mut ram, LOCAL_ID, &0x1001u16.to_le_bytes());
    let mut cases = 0;
    for seed in 0..48u32 {
        let mut r = seed.wrapping_mul(2654435761) | 1;
        let mut next = || {
            r ^= r << 13;
            r ^= r >> 17;
            r ^= r << 5;
            r
        };
        let mut mem = ram.clone();
        put(&mut mem, SHOW, &[u8::from(seed % 8 != 0)]);
        put(&mut mem, HELD, &[u8::from(seed % 16 == 1)]);
        put(&mut mem, OPENED, &[u8::from(seed % 3 == 0)]);
        put_u32(&mut mem, G, if seed % 2 == 0 { 0x20 } else { 0 });
        put_u32(&mut mem, SESS + 8, if seed % 5 == 0 { 0 } else { PEERS });
        for p in 0..16u32 {
            let d = PDATA + 0x200 * p;
            let live = next() % 3 != 0;
            put(&mut mem, d, &[u8::from(live), 0]);
            let machine = if next() % 7 == 0 {
                0xffffu16
            } else {
                (next() % 6) as u16
            };
            put(&mut mem, d + 0x1a, &machine.to_le_bytes());
            put(
                &mut mem,
                d + 0x44 + 0x7c,
                &[(next() % 5) as u8 | if next() % 4 == 0 { 0xff } else { 0 }],
            );
            put(&mut mem, d + 0x44, &next().to_le_bytes());
            put(
                &mut mem,
                BLOCK + 0x384 + 0xa4 * p,
                &[(next() % 2) as u8, (next() % 18) as u8],
            );
        }
        for k in 0..16u32 {
            let at = BLOCK + 0xdc24 + 0xb * k;
            let id = 0x1000 + (next() % 8) as u16;
            put(&mut mem, at, &id.to_le_bytes());
            put(
                &mut mem,
                at + 6,
                &[(next() % 2) as u8, 0, (next() % 2) as u8],
            );
        }
        let why = format!("seed {seed}");
        case(ENTRY, GUEST_CALLS, &[(STANDINGS, 8)], &mem, &why);
        cases += 1;
    }
    assert_eq!(cases, 48);
}

/// Phase 2: the gates, then the slot mask and every stick code.
#[test]
fn input_random_matches_lifted() {
    use engine::players_seam::random::{ENGINE, ENTRY, SEEDS};
    let Some(ram) = image_ram() else { return };
    const E: u32 = 0x0060_0000;
    const SEED: u32 = 0x0060_4000;
    // Where the driver finds the record (`RECORD_SIZE` under the entry stack).
    const DRIVEN: u32 = STACK - engine::sim_tick::RECORD_SIZE;
    let mut r = Rng(0x1234_5678);
    let mut cases = 0;
    for engine in [0u32, E] {
        for running in [0u8, 1] {
            for mode in [0u32, 1, 2] {
                for _ in 0..8 {
                    let mut mem = ram.clone();
                    put_u32(&mut mem, ENGINE, engine);
                    put(&mut mem, E + 0x1120, &[running]);
                    put_u32(&mut mem, E + 8, mode);
                    put_u32(&mut mem, SEEDS, SEED);
                    put_u32(&mut mem, SEED, r.next());
                    let mask = r.next();
                    put_u32(&mut mem, RECORD + 8, mask);
                    put_u32(&mut mem, DRIVEN + 8, mask);
                    for i in 0..16 {
                        let (x, y) = (r.pick(&FLOATS), r.pick(&FLOATS));
                        for at in [RECORD, DRIVEN] {
                            put_u32(&mut mem, at + 0x10 + 0x5c * i, x);
                            put_u32(&mut mem, at + 0x14 + 0x5c * i, y);
                        }
                    }
                    let why =
                        format!("engine {engine:#x} running {running} mode {mode} case {cases}");
                    case(ENTRY, &[], &[], &mem, &why);
                    cases += 1;
                }
            }
        }
    }
    assert_eq!(cases, 96);
}

/// Phase 23: the countdown, the level both ways, and four slots on and
/// around their rows' lengths.
#[test]
fn time_clock_matches_lifted() {
    use engine::game_seam::clock::{BLOCK, ENTRY, TABLE, TIME};
    let Some(ram) = image_ram() else { return };
    const B: u32 = 0x0060_0000;
    const G: u32 = 0x0060_1000;
    const T: u32 = 0x0060_2000;
    const ROWS: u32 = 0x0060_3000;
    let mut r = Rng(0x0bad_cafe);
    let mut ram = ram;
    put_u32(&mut ram, BLOCK, B);
    put_u32(&mut ram, TIME, G);
    put_u32(&mut ram, TABLE, T);
    put_u32(&mut ram, T + 0x1f0, 4);
    put_u32(&mut ram, T + 0x1f4, ROWS);
    for s in 0..4 {
        put_u32(
            &mut ram,
            ROWS + 36 * s + 0x1c,
            (0.25f32 * s as f32).to_bits(),
        );
        put_u32(&mut ram, ROWS + 36 * s + 0x20, 0.5f32.to_bits());
    }
    let lengths = [0.25f32.to_bits(), (1.0f32 / 30.0).to_bits(), 0x7fc0_0000];
    let mut cases = 0;
    for counting in [0u32, 1] {
        for rising in [0u8, 1] {
            for _ in 0..16 {
                let mut mem = ram.clone();
                put_u32(&mut mem, G + 4, r.pick(&lengths));
                put_u32(&mut mem, B + 0x18, counting);
                put_u32(&mut mem, B + 0x1c, r.pick(&FLOATS));
                put_u32(&mut mem, B, r.pick(&FLOATS));
                put(&mut mem, B + 4, &[rising]);
                for k in 0..4 {
                    let slot = r.pick(&[-1i16, 0, 1, 2, 3, 4, 7]);
                    let ticks = r.pick(&[0i16, 1, 2, 3, 5, -1, 0x7fff]);
                    put(&mut mem, B + 8 + 4 * k, &slot.to_le_bytes());
                    put(&mut mem, B + 10 + 4 * k, &ticks.to_le_bytes());
                }
                let why = format!("counting {counting} rising {rising} case {cases}");
                case(ENTRY, &[], &[], &mem, &why);
                cases += 1;
            }
        }
    }
    assert_eq!(cases, 64);
}

/// Phase 25: the user and player search, both clocks, the low mark and its
/// net update (stubbed).
#[test]
fn net_flag_decay_matches_lifted() {
    use engine::frame_services::net_levels::*;
    let Some(ram) = image_ram() else { return };
    const P: u32 = 0x0060_0000;
    const A: u32 = 0x0060_1000;
    const D: u32 = 0x0060_2000;
    const K: u32 = 0x0060_8000;
    let mut r = Rng(0x0005_eed5);
    let mut ram = ram;
    put_u32(&mut ram, CLOCK, K);
    put_u32(&mut ram, PLAYERS, P);
    put_u32(&mut ram, PLAYER_ARRAY, A);
    put_u32(&mut ram, A + 0x44, D);
    put_u32(&mut ram, LEVEL_EVERY, 500);
    put_u32(&mut ram, COUNT_EVERY, 100);
    let mut cases = 0;
    for _ in 0..96 {
        let mut mem = ram.clone();
        put_u32(&mut mem, K, 10_000);
        for i in 0..4 {
            let user = r.pick(&[u32::MAX, u32::MAX, 0x8000_0001, 0x8000_0002, 0x8000_0003]);
            put_u32(&mut mem, P + 0xc + 4 * i, user);
        }
        for p in 1..4 {
            put_u32(&mut mem, D + 0x21c * p + 0x24, r.pick(&[u32::MAX, 0, 1, 3]));
        }
        put_u32(
            &mut mem,
            LEVEL,
            r.pick(&[
                0,
                0x3f00_0000,
                0x3fc0_0000,
                0x4080_0000,
                0xbf80_0000,
                0x7fc0_0000,
            ]),
        );
        put_u32(&mut mem, LEVEL_LOW, r.pick(&[0, 0x4000_0000, 0x7fc0_0000]));
        put_u32(&mut mem, LEVEL_AT, r.pick(&[9_000, 9_500, 9_600, 10_500]));
        put_u32(&mut mem, COUNT, r.pick(&[0u32, 1, 2, 9, u32::MAX]));
        put_u32(&mut mem, COUNT_AT, r.pick(&[9_800, 9_900, 9_950]));
        let why = format!("case {cases}");
        case(ENTRY, GUEST_CALLS, &[], &mem, &why);
        cases += 1;
    }
    assert_eq!(cases, 96);
}

/// Phase 27: the hold, the countdown, mapped and unmapped users.
#[test]
fn screen_shake_matches_lifted() {
    use engine::tick_phases::screen_shake::{BLOCK, ENTRY, PLAYERS, ROWS, SCALE, TIME};
    let Some(ram) = image_ram() else { return };
    const A: u32 = 0x0060_0000;
    const D: u32 = 0x0060_1000;
    const P: u32 = 0x0060_2000;
    const T: u32 = 0x0060_3000;
    let scale = f32::from_le_bytes(
        ram.bytes[SCALE as usize..SCALE as usize + 4]
            .try_into()
            .unwrap(),
    );
    // Game ticks whose fade divisor is not 0.
    let ticks: Vec<i16> = [1i16, 2, 30, 31, 60, 300, 0x7fff]
        .into_iter()
        .filter(|&t| (f32::from(t) * scale).round_ties_even() != 0.0)
        .collect();
    assert!(!ticks.is_empty(), "scale {scale}");
    let mut r = Rng(0x00c0_ffee);
    let mut ram = ram;
    put_u32(&mut ram, BLOCK, A);
    put_u32(&mut ram, ROWS, D);
    put_u32(&mut ram, PLAYERS, P);
    put_u32(&mut ram, TIME, T);
    let mut cases = 0;
    for _ in 0..96 {
        let mut mem = ram.clone();
        put(&mut mem, T + 2, &r.pick(&ticks).to_le_bytes());
        put_u32(&mut mem, T + 8, 100);
        put_u32(&mut mem, A, r.pick(&[90, 95, 100, 200]));
        put(&mut mem, A + 4, &r.pick(&[-1i16, 0, 5, 20]).to_le_bytes());
        put(&mut mem, A + 6, &[r.pick(&[0u8, 1])]);
        put(&mut mem, A + 0x24, &r.pick(&[0i16, 1, 3, -2]).to_le_bytes());
        put_u32(&mut mem, A + 0x28, r.next() & 7);
        for i in 0..4 {
            put_u32(
                &mut mem,
                P + 0xc + 4 * i,
                r.pick(&[u32::MAX, 0x8000_0000 + i]),
            );
            let s = A + 0x30 + 0xa0 * i;
            for o in (0..0xa0).step_by(4) {
                put_u32(&mut mem, s + o, r.next());
            }
            for o in [0x7c, 0x7e, 0x80, 0x82] {
                put(
                    &mut mem,
                    s + o,
                    &r.pick(&[0i16, 1, 2, -1, i16::MIN]).to_le_bytes(),
                );
            }
            for o in (0..0x88).step_by(4) {
                put_u32(&mut mem, D + 0x88 * i + o, r.next());
            }
        }
        for o in (0x220..0x22c).step_by(4) {
            put_u32(&mut mem, D + o, r.next());
        }
        let why = format!("case {cases}");
        case(ENTRY, &[], &[], &mem, &why);
        cases += 1;
    }
    assert_eq!(cases, 96);
}

/// Phase 20 and its callees (`0x1388a0`, `0x138960`, `0x123ed0`), lifted
/// whole: the gates, both bytes, the flag's edges and the save gate.
#[test]
fn game_over_check_matches_lifted() {
    use engine::game_seam::check::*;
    let Some(ram) = image_ram() else { return };
    const E: u32 = 0x0060_0000;
    const P: u32 = 0x0060_4000;
    const T: u32 = 0x0060_5000;
    let mut ram = ram;
    put_u32(&mut ram, ENGINE, E);
    put_u32(&mut ram, PLAYERS, P);
    put_u32(&mut ram, TIME, T);
    put(&mut ram, T + 2, &30u16.to_le_bytes());
    put_u32(&mut ram, T + 4, (1.0f32 / 30.0).to_bits());
    put_u32(&mut ram, T + 8, 5000);
    let mut cases = 0;
    for mode in [1u8, 4] {
        for late in [0u8, 1] {
            for held in [0u8, 1] {
                for bytes in [[0u8, 0], [1, 0], [0, 1]] {
                    for was in [0u8, 1] {
                        for left in [0i32, 1, 7] {
                            for gate in [[0u8, 0], [1, 1]] {
                                for since in [4999u32, 5000u32.wrapping_sub(10_000), 5001] {
                                    let why = format!(
                                        "mode {mode} late {late} held {held} bytes {bytes:?} was {was} left {left} gate {gate:?} since {since}"
                                    );
                                    let mut mem = ram.clone();
                                    put_u32(&mut mem, E + 8, 1);
                                    put(&mut mem, E + 0xc, &[mode]);
                                    put(&mut mem, E + 0x134, &[late]);
                                    put(
                                        &mut mem,
                                        E + 0x132,
                                        &(if held == 1 { 3u16 } else { 0 }).to_le_bytes(),
                                    );
                                    put(&mut mem, HELD, &[0]);
                                    put(&mut mem, P + 4, &bytes);
                                    put(&mut mem, E + 0x1121, &[was]);
                                    put_u32(&mut mem, E + 0x1124, left as u32);
                                    put(&mut mem, GATE_ON, &gate);
                                    put_u32(&mut mem, GATE_SINCE, since);
                                    put(&mut mem, GATE_COUNT, &4u16.to_le_bytes());
                                    put(&mut mem, GATE_SLOT, &1u16.to_le_bytes());
                                    case(ENTRY, &[], &[], &mem, &why);
                                    cases += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(cases, 2 * 2 * 2 * 3 * 2 * 3 * 2 * 3);
}

/// Phase 19 and the fire `0x1df9c0`, the AI's notice stubbed.
#[test]
fn state_4f55ec_matches_lifted() {
    use engine::game_seam::timers::{ENTRY, GUEST_CALLS, TABLE};
    let Some(ram) = image_ram() else { return };
    const S: u32 = 0x0060_0000;
    let mut ram = ram;
    put_u32(&mut ram, TABLE, S);
    let mut r = 0x1234_5678u32;
    let mut next = move || {
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        r
    };
    for n in 0..200 {
        let mut mem = ram.clone();
        let count = (next() % 9) as u16;
        put(&mut mem, S, &count.to_le_bytes());
        for i in 0..8u32 {
            let at = S + 4 + 0x14 * i;
            let a = (next() % 20) as u16;
            let b = (next() % 20) as u16;
            let left = [0u16, 1, 2, 0xffff][next() as usize % 4];
            let repeats = [0u16, 1, 2][next() as usize % 3];
            put(&mut mem, at, &a.to_le_bytes());
            put(&mut mem, at + 2, &b.to_le_bytes());
            put(&mut mem, at + 6, &7u16.to_le_bytes());
            put(&mut mem, at + 0xa, &[(next() % 2) as u8, 0]);
            put(&mut mem, at + 0xc, &repeats.to_le_bytes());
            put(&mut mem, at + 0xe, &left.to_le_bytes());
        }
        for o in (0xa4..0xe4).step_by(4) {
            put_u32(&mut mem, S + o, next());
        }
        case(
            ENTRY,
            GUEST_CALLS,
            &[(GUEST_CALLS[0], 0x10)],
            &mem,
            &format!("case {n}"),
        );
    }
}

/// Phase 24 with the cache's placement and read stubbed (placement
/// answers 0, so only the frees and the refused placements run lifted).
#[test]
fn object_list_update_matches_lifted() {
    use engine::frame_services::resource_cache::*;
    let Some(ram) = image_ram() else { return };
    const C: u32 = 0x0060_0000;
    const ENTRIES: u32 = 0x0060_1000;
    const R: u32 = 0x0060_2000;
    const P: u32 = 0x0060_3000;
    const TARGETS: u32 = 0x0060_4000;
    fn array(mem: &mut FlatMemory, at: u32, size: u32, live: &[u32]) {
        put_u32(mem, at + 0x24, size);
        put_u32(mem, at + 0x44, at + 0x100);
        put_u32(mem, at + 0x48, at + 0x80);
        put_u32(mem, at + 0x38, live.iter().max().map_or(0, |&i| i + 1));
        put_u32(mem, at + 0x3c, live.len() as u32);
        put(mem, at + 0x2a, &[8]);
        for &i in live {
            let w = mem.read_u32(at + 0x80 + 4 * (i / 32)).unwrap();
            put_u32(mem, at + 0x80 + 4 * (i / 32), w | 1 << (i % 32));
            put(
                mem,
                at + 0x100 + size * i,
                &(0x8000 + i as u16).to_le_bytes(),
            );
        }
    }
    let mut ram = ram;
    put_u32(&mut ram, CACHE, C);
    put_u32(&mut ram, C + 0x64, ENTRIES);
    put_u32(&mut ram, REQUESTS, R);
    put_u32(&mut ram, PLACED, P);
    put_u32(&mut ram, QUEUE_DEPTH, 0);
    put(&mut ram, R + 0x29, &[1]);
    array(&mut ram, ENTRIES, 0x20, &[0, 3, 5]);
    for (i, age) in [(0u32, 0x7fff_fff0u32), (3, 5), (5, 0x7fff_ff00)] {
        put_u32(&mut ram, ENTRIES + 0x100 + 0x20 * i + 0x14, age);
    }
    let mut cases = 0;
    for on in [[0u8, 1], [1, 0], [1, 1]] {
        for age in [41u32, 0x7fff_ffff] {
            for started in [0usize, 7, 8] {
                for has in [0u32, 0b1011, 0b11111] {
                    let why = format!("on {on:?} age {age:#x} started {started} has {has:b}");
                    let mut mem = ram.clone();
                    put(&mut mem, ON, &on);
                    put_u32(&mut mem, C + 0x38, age);
                    array(&mut mem, P, 0x10, &(0..started as u32).collect::<Vec<_>>());
                    array(&mut mem, R, 0x10, &[0, 1, 2, 3, 4]);
                    for i in 0..5u32 {
                        let elem = R + 0x100 + 0x10 * i;
                        put_u32(&mut mem, elem + 4, i % 3);
                        put_u32(&mut mem, elem + 8, TARGETS + 0x10 * i);
                        put_u32(
                            &mut mem,
                            TARGETS + 0x10 * i + 0xc,
                            if has >> i & 1 != 0 { 1 } else { u32::MAX },
                        );
                    }
                    case(ENTRY, GUEST_CALLS, &[(READ, 8)], &mem, &why);
                    cases += 1;
                }
            }
        }
    }
    assert_eq!(cases, 54);
}

/// Phase 22, `0x226270` and `0x2262d0` lifted, the save, the AI's query
/// and the guest subsystem queries stubbed (each answering 0: safe, and the
/// AI's 0 names actor 0). Four of the eight queries are Rust on our side
/// (`game_seam::queries`, over a world with no objects or players: safe);
/// their lifted calls are stubbed and left out of the comparison, and
/// `safe_queries_differential` runs them against their lifted bodies. The
/// effects query `0x1778d0` runs lifted over an empty effects array, as Rust
/// answers it over an empty store.
#[test]
fn game_save_policy_matches_lifted() {
    use engine::game_seam::policy::GUEST_CALLS;
    use engine::game_seam::save::*;
    let Some(ram) = image_ram() else { return };
    const T: u32 = 0x0060_0000;
    const E: u32 = 0x0060_1000;
    const W: u32 = 0x0060_2000;
    const LAST: u32 = 0x0060_3000;
    const AI: u32 = 0x0060_4000;
    let mut ram = ram;
    put_u32(&mut ram, TIME, T);
    put_u32(&mut ram, ENGINE, E);
    put_u32(&mut ram, LAST_SAVE, LAST);
    put_u32(&mut ram, ACTORS, AI);
    put_u32(&mut ram, AI + 0x44, AI + 0x100);
    put_u32(&mut ram, AI + 0x100 + 0x18, 0x55);
    // The effects array: no live element (the count at `+0x38` is 0).
    put_u32(&mut ram, 0x004e_a93c, 0x0060_5000);
    put(&mut ram, T + 2, &30u16.to_le_bytes());
    put_u32(&mut ram, T + 4, (1.0f32 / 30.0).to_bits());
    put_u32(&mut ram, T + 8, 9000);
    let mut cases = 0;
    for world in [0u8, 1] {
        for kind in [-1i32, 0, 1, 2, 3, 4] {
            for over in [0u8, 1] {
                for wait in [0i32, 3] {
                    for safe in [0u16, 2] {
                        for since in [8990u32, 8000] {
                            for last in [u32::MAX, 8999, 100] {
                                let why = format!(
                                    "world {world} kind {kind} over {over} wait {wait} safe {safe} since {since} last {last:#x}"
                                );
                                let mut mem = ram.clone();
                                put_u32(&mut mem, WORLD, if world == 1 { W } else { 0 });
                                put(&mut mem, W + 5, &[1]);
                                put_u32(&mut mem, KIND, kind as u32);
                                put(&mut mem, E + 0x1121, &[over]);
                                put_u32(&mut mem, WAIT, wait as u32);
                                put(&mut mem, SAFE, &safe.to_le_bytes());
                                put_u32(&mut mem, SINCE, since);
                                put_u32(&mut mem, LAST, last);
                                case_without(ENTRY, GUEST_CALLS, &[], &[QUERIES[0], QUERIES[1], QUERIES[3], QUERIES[5]], &mem, &why);
                                cases += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(cases, 2 * 6 * 2 * 2 * 2 * 2 * 3);
}

/// Phase 14 against the lifted body: the pool refresh, the update, the
/// release and the merge stubbed (`physics_activity::GUEST_CALLS`); the
/// awake test, the nearest player, the ranks and their quicksort run
/// lifted. Seeded pools of up to 24 entries over four components and four
/// players, with the views gated on and off.
#[test]
fn physics_activity_matches_lifted() {
    use engine::tick_phases::physics_activity::{
        COMPONENTS, ENTRY, GUEST_CALLS, PLAYERS, POOL, RELEASE, TIME, UPDATE, VIEW_GATE, VIEWS,
    };
    let Some(ram) = image_ram() else { return };
    const P: u32 = 0x0060_0000;
    const PDATA: u32 = 0x0060_1000;
    const C: u32 = 0x0061_0000;
    const CDATA: u32 = 0x0061_1000;
    const ROWS: u32 = 0x0061_8000;
    const BODIES: u32 = 0x0061_c000;
    const PL: u32 = 0x0062_0000;
    const PLDATA: u32 = 0x0062_1000;
    const T: u32 = 0x0063_0000;
    struct Rng(u32);
    impl Rng {
        fn next(&mut self) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0
        }
        fn float(&mut self) -> u32 {
            ((self.next() % 2000) as f32 / 10.0 - 100.0).to_bits()
        }
    }
    let pops = [(UPDATE, 4), (RELEASE, 4)];
    for seed in 1..=200u32 {
        let mut r = Rng(seed.wrapping_mul(2_654_435_761) | 1);
        let mut mem = ram.clone();
        let why = format!("seed {seed}");
        // The pool.
        let count = r.next() % 25;
        put_u32(&mut mem, POOL, P);
        for (o, v) in [
            (0x24, 0xa0),
            (0x38, count),
            (0x44, PDATA),
            (0x48, P + 0x100),
        ] {
            put_u32(&mut mem, P + o, v);
        }
        put_u32(&mut mem, P + 0x100, r.next() & ((1u64 << count) - 1) as u32);
        let tick = 5000 + r.next() % 100;
        for i in 0..count {
            let e = PDATA + 0xa0 * i;
            put(&mut mem, e, &(r.next() as u16).to_le_bytes());
            put(&mut mem, e + 8, &((r.next() % 3) as u16).to_le_bytes());
            put(
                &mut mem,
                e + 0xa,
                &[(r.next() % 130) as u8, 0, (r.next() % 4) as u8],
            );
            put_u32(&mut mem, e + 4, r.float());
            put_u32(&mut mem, e + 0x24, r.next() % 4);
            for o in [0x30, 0x34, 0x38, 0x3c] {
                put_u32(
                    &mut mem,
                    e + o,
                    if r.next() % 6 == 0 {
                        r.next()
                    } else {
                        u32::MAX
                    },
                );
            }
            let since = if r.next() % 3 == 0 {
                u32::MAX
            } else {
                tick - r.next() % 200
            };
            put_u32(&mut mem, e + 0x94, since);
            for o in [0x68, 0x6c, 0x70] {
                put_u32(&mut mem, e + o, r.float());
            }
        }
        // Four components, up to two rows each, some bodies with a record.
        put_u32(&mut mem, COMPONENTS, C);
        put_u32(&mut mem, C + 0x44, CDATA);
        for k in 0..4u32 {
            let c = CDATA + 0xa0 * k;
            let rows = ROWS + 0x100 * k;
            put_u32(&mut mem, c + 0x70, rows);
            put_u32(&mut mem, c + 0x74, r.next() % 3);
            for j in 0..2u32 {
                let body = BODIES + 0x200 * k + 0x100 * j;
                put_u32(&mut mem, rows + 0x60 * j + 0x40, body);
                let record = if r.next() % 2 == 0 { 0 } else { body + 0x80 };
                put_u32(&mut mem, body + 0x44, record);
                put(&mut mem, body + 0x80 + 0x29, &[(r.next() % 2) as u8]);
            }
        }
        // Four players, their views and positions.
        put_u32(&mut mem, PLAYERS, PL);
        for (o, v) in [(0x24, 0x40), (0x38, 4), (0x44, PLDATA), (0x48, PL + 0x100)] {
            put_u32(&mut mem, PL + o, v);
        }
        put_u32(&mut mem, PL + 0x100, r.next() % 16);
        for p in 0..4u32 {
            let view = if r.next() % 4 == 0 {
                0xffff
            } else {
                (r.next() % 4) as u16
            };
            put(&mut mem, PLDATA + 0x40 * p + 0x28, &view.to_le_bytes());
            for o in [0, 4, 8] {
                put_u32(&mut mem, VIEWS + 0x358 * p + 0xb8 + o, r.float());
            }
        }
        let gate: u16 = if r.next() % 5 == 0 { 0xffff } else { 0 };
        put(&mut mem, VIEW_GATE, &gate.to_le_bytes());
        // The game time: 30 ticks a second.
        put_u32(&mut mem, TIME, T);
        put(&mut mem, T + 2, &30u16.to_le_bytes());
        put_u32(&mut mem, T + 4, (1.0f32 / 30.0).to_bits());
        put_u32(&mut mem, T + 8, tick);
        case(ENTRY, GUEST_CALLS, &pops, &mem, &why);
    }
}

/// Phase 5 and its tag iterator and history lookup, run lifted whole, over
/// a synthetic tag index: one `snd!` tag and a globals tag, every gate.
#[test]
fn sound_history_matches_lifted() {
    use engine::tick_phases::sound_history::*;
    let Some(ram) = image_ram() else { return };
    const T: u32 = 0x0060_0000;
    const E: u32 = 0x0060_1000;
    const IDX: u32 = 0x0060_2000;
    const ENT: u32 = 0x0060_3000;
    const GROUPS: u32 = 0x0060_4000;
    const S: u32 = 0x0060_5000;
    const GLOB: u32 = 0x0060_6000;
    const ROWS: u32 = 0x0060_7000;
    const SND: u32 = 0x0060_8000;
    const OWNER: u32 = 0x0060_9000;
    const RANGE: u32 = 0x0060_a000;
    const HIST: u32 = 0x0060_b000;
    let mut ram = ram;
    for (at, v) in [
        (TIME, T),
        (ENGINE, E),
        (INDEX, IDX),
        (ENTRIES, ENT),
        (IDX, GROUPS),
        (IDX + 4, 1),
        (IDX + 0x18, 2),
        (GROUPS, SOUND),
        (GROUPS + 4, u32::MAX),
        (GROUPS + 8, u32::MAX),
        (ENT, 0x6d61_7467),
        (ENT + 4, 0xe000_0000),
        (ENT + 8, GLOB),
        (ENT + 0x10, SOUND),
        (ENT + 0x14, 0xe001_0001),
        (ENT + 0x18, SND),
        (GLOBALS, S),
        (S + 0xc0, 1),
        (S + 0xc4, S + 0x100),
        (S + 0x104, 0xe000_0000),
        (GLOB + 4, ROWS),
        (RANGES, OWNER),
        (OWNER + 0x24, RANGE),
        (BITS, HIST),
    ] {
        put_u32(&mut ram, at, v);
    }
    put(&mut ram, T + 2, &30u16.to_le_bytes());
    put(&mut ram, SND + 2, &[2]);
    put(&mut ram, SND + 8, &1u16.to_le_bytes());
    let scale = f32::from_bits(ram_u32(&ram, PERIOD));
    let period = engine::tick_phases::sound_history::fistp(30.0 * scale) as i16 as i32;
    if period == 0 {
        return;
    }
    let mut cases = 0;
    for kind in [0u32, 1] {
        for tick in [0, period, 2 * period + 1] {
            for class in [0u8, 0x20] {
                for one in [0u8, 1] {
                    for n in [1i16, 2, 3, 9] {
                        for last in [0u16, 2, 0xffff] {
                            for counter in [0u32, 1, 22, 31] {
                                let why = format!(
                                    "kind {kind} tick {tick} class {class} one {one} n {n} last {last} counter {counter}"
                                );
                                let mut mem = ram.clone();
                                put_u32(&mut mem, E + 8, kind);
                                put_u32(&mut mem, T + 8, tick as u32);
                                put(&mut mem, ROWS + 0x5c * 2 + 0xa, &[class]);
                                put(&mut mem, SND + 0xa, &[one]);
                                put(&mut mem, RANGE + 12 + 6, &last.to_le_bytes());
                                put(&mut mem, RANGE + 12 + 0xa, &n.to_le_bytes());
                                let b =
                                    bits_for(i32::from(n)) + i32::from(n) + i32::from(last as i16);
                                // The counter, and its neighbours set to see they stay.
                                let word = (counter << 1 | 0x8000_0001) as u64;
                                let at = HIST + 4 * ((b - 1).max(0) as u32 / 32);
                                let shift = ((b - 1).max(0) % 32) as u64;
                                let v = word << shift;
                                put(&mut mem, at, &v.to_le_bytes());
                                case(ENTRY, &[], &[], &mem, &why);
                                cases += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(cases, 2 * 3 * 2 * 2 * 4 * 3 * 4);
}

#[test]
fn player_timers_match_the_lifted_leaf() {
    use sim_objects::{ObjectCore, ObjectRecord, ObjectTable, UnitPart};
    use sim_players::system::{Stores, leaves};

    let Some(initial) = image_ram() else { return };
    const PLAYER_ARRAY: u32 = 0x0060_0000;
    const PLAYER: u32 = 0x0060_1000;
    const OBJECT_ARRAY: u32 = 0x0060_2000;
    const HEADER: u32 = 0x0060_3000;
    const UNIT: u32 = 0x0060_4000;
    const MODE: u32 = 0x0060_5000;
    const ENTITY_TABLE: u32 = 0x0061_0000;
    const ENTITY_FLAGS: u32 = 0x0062_0000;
    const ENTITY: u32 = 5;
    let fade_rate = f32::from_bits(ram_u32(&initial, 0x0045_dbc0))
        * f32::from_bits(ram_u32(&initial, 0x0045_dc20));

    for camo in [-1i16, 0, 1, 2, i16::MAX] {
        for other in [-1i16, 0, 1, 2, i16::MAX] {
            for (entity, mode, used) in [(u32::MAX, 4, true), (ENTITY, 3, true), (ENTITY, 4, false), (ENTITY, 4, true)] {
                let mut mem = initial.clone();
                let mut players = sim_players::PlayersState::default();
                let mut objects = ObjectTable::default();
                let mut rng = sim_world::Rng::new(0);
                let mut unit = ObjectRecord::with_core(0, 0, 0x348);
                unit.set_field(ObjectCore::ENTITY, entity);
                unit.set_unit_field(UnitPart::FLAGS, 0x1234_faff);
                unit.set_unit_field(UnitPart::CAMO_RATE, -2.0);
                let unit_handle = objects.alloc(unit.clone()).unwrap();
                assert_eq!(unit_handle.index(), 0);
                let mut player = sim_players::Player::default();
                player.set_unit(unit_handle.raw());
                player.set_camo_timer(camo);
                player.set_secondary_timer(other);
                let player_handle = players.alloc(player.clone()).unwrap();
                assert_eq!(player_handle.index(), 0);

                put_u32(&mut mem, 0x004e_8c24, PLAYER_ARRAY);
                put_u32(&mut mem, PLAYER_ARRAY + 0x44, PLAYER);
                put(&mut mem, PLAYER, &player.bytes);
                put_u32(&mut mem, 0x004e_0300, OBJECT_ARRAY);
                put_u32(&mut mem, OBJECT_ARRAY + 0x44, HEADER);
                put_u32(&mut mem, HEADER + 8, UNIT);
                put(&mut mem, UNIT, &unit.body);
                put_u32(&mut mem, 0x004c_f77c, MODE);
                put_u32(&mut mem, MODE + 8, mode);
                put_u32(&mut mem, MODE + 4, ENTITY_TABLE);
                put_u32(&mut mem, ENTITY_TABLE + 0x20a4, ENTITY_FLAGS);
                put(&mut mem, ENTITY_FLAGS + ENTITY * 8 + 0x44, &[u8::from(used) * 4]);
                let update = ENTITY_TABLE + 0x2098 + ENTITY * 0x20 + 0x20;
                put_u32(&mut mem, update, 1);

                lifted_with_regs(0x0015_21d0, &[], &[], &mut mem, [player_handle.raw(), 0, 0, 0, STACK, 0, 0, 0]);
                let mut st = Stores::new(&mut players, &mut objects, &mut rng);
                let mut net = FakeGuest::new();
                net.put(0, &initial.bytes)
                    .put_u32(0x004c_f77c, MODE)
                    .put_u32(MODE + 8, mode)
                    .put_u32(MODE + 4, ENTITY_TABLE)
                    .put_u32(ENTITY_TABLE + 0x20a4, ENTITY_FLAGS)
                    .put_u8(ENTITY_FLAGS + ENTITY * 8 + 0x44, u8::from(used) * 4)
                    .put_u32(update, 1);
                if let Some(handle) = leaves::advance_camo_timer(&mut st, player_handle) {
                    if let Some(entity) = leaves::expire_camouflage(&mut st, handle, fade_rate) {
                        engine::players_seam::env::entity_flags(&mut net, entity, 0x80_0000).unwrap();
                    }
                }
                leaves::advance_secondary_timer(&mut st, player_handle);
                let got = st.player(player_handle).unwrap();
                assert_eq!(got.bytes.as_slice(), &mem.bytes[PLAYER as usize..PLAYER as usize + got.bytes.len()]);
                let got = st.object(unit_handle.raw()).unwrap();
                assert_eq!(got.body.as_slice(), &mem.bytes[UNIT as usize..UNIT as usize + got.body.len()]);
                assert_eq!(net.u32(update).unwrap(), ram_u32(&mem, update));
            }
        }
    }
}

#[test]
fn local_user_input_matches_the_lifted_leaf() {
    use sim_objects::{ObjectRecord, ObjectTable, UnitPart};
    use sim_players::system::{Entry, Stores};

    let Some(initial) = image_ram() else { return };
    const PLAYER_ARRAY: u32 = 0x0060_0000;
    const PLAYER: u32 = 0x0060_1000;
    const OBJECT_ARRAY: u32 = 0x0060_2000;
    const HEADER: u32 = 0x0060_3000;
    const UNIT: u32 = 0x0060_4000;
    const CONFIG: u32 = 0x0060_5000;
    const USERS: u32 = 0x0060_6000;
    const INPUT: u32 = 0x0060_7000;
    const USER: u32 = USERS + 0x1b0;
    let cases: [(i16, bool, i16, i8, i8, u16, u16, bool, bool); 8] = [
        // local user, has unit, seat, weapon, requested, old kind, new kind, active, changed target
        (-1, false, -1, 0, 1, 3, 3, true, false),
        (1, false, -1, 0, 1, 3, 3, true, false),
        (1, true, 0, 0, 1, 3, 3, true, false),
        (1, true, -1, 0, -1, 3, 3, false, false),
        (1, true, -1, 0, 0, 3, 1, true, false),
        (1, true, -1, 0, 1, 3, 3, true, true),
        (1, true, -1, 0, 1, 2, 2, true, false),
        (1, true, -1, 0, 1, 0xffff, 0xffff, true, false),
    ];

    for (user, has_unit, seat, weapon, requested, old_kind, kind, active, changed_target) in cases {
        let mut mem = initial.clone();
        let mut players = sim_players::PlayersState::default();
        players.env.rate = 151;
        let mut objects = ObjectTable::default();
        let mut rng = sim_world::Rng::new(0);
        let mut unit = ObjectRecord::with_core(0, 0, 0x348);
        unit.set_unit_field(UnitPart::SEAT, seat);
        unit.set_unit_field(UnitPart::HELD_LAST, [weapon, -1]);
        let unit_handle = objects.alloc(unit.clone()).unwrap();
        let mut player = sim_players::Player::default();
        player.set_unit(if has_unit { unit_handle.raw() } else { u32::MAX });
        player.set_local_user(user);
        let player_handle = players.alloc(player.clone()).unwrap();
        let mut entry = Entry([0x31; sim_players::system::ENTRY_SIZE]);
        entry.set_u8(0x1c, u8::from(active) * 8);
        entry.set_u8(0x20, requested as u8);
        entry.set_u16(0x28, kind);
        entry.set_u32(0x2c, if changed_target { 0x10 } else { 0x20 });

        put_u32(&mut mem, 0x004e_8c24, PLAYER_ARRAY);
        put_u32(&mut mem, PLAYER_ARRAY + 0x44, PLAYER);
        put(&mut mem, PLAYER, &player.bytes);
        put_u32(&mut mem, 0x004e_0300, OBJECT_ARRAY);
        put_u32(&mut mem, OBJECT_ARRAY + 0x44, HEADER);
        put_u32(&mut mem, HEADER + 8, UNIT);
        put(&mut mem, UNIT, &unit.body);
        put_u32(&mut mem, 0x0051_0c54, CONFIG);
        put(&mut mem, CONFIG + 2, &players.env.rate.to_le_bytes());
        put_u32(&mut mem, 0x0051_e9c0, USERS);
        put(&mut mem, USER, &[0x56; 0x1b0]);
        put(&mut mem, USER + 0x140, &old_kind.to_le_bytes());
        put_u32(&mut mem, USER + 0x144, 0x20);
        put(&mut mem, USER + 0x148, &u16::MAX.to_le_bytes());
        put(&mut mem, USER + 0x197, &[u8::MAX]);
        put(&mut mem, INPUT, &entry.0);
        put_u32(&mut mem, STACK + 4, INPUT);
        let mut guest = FakeGuest::new();
        guest.put(0, &mem.bytes);

        lifted_with_regs(0x001e_6b00, &[], &[], &mut mem, [player_handle.raw(), 0, 0, 0, STACK, 0, 0, 0]);
        let stores = Stores::new(&mut players, &mut objects, &mut rng);
        engine::players_seam::user_input::apply(&mut guest, &stores, player_handle, entry).unwrap();
        let mut got = [0; 0x360];
        guest.read(USERS, &mut got).unwrap();
        assert_eq!(&got[..], &mem.bytes[USERS as usize..USERS as usize + got.len()]);
    }
}

#[test]
fn damage_reply_initialization_matches_the_lifted_leaf() {
    let Some(initial) = image_ram() else { return };
    const REPLY: u32 = 0x0060_0000;
    for (tag, kind, defaults, one) in [
        (u32::MAX, 0, 0xffff, 1.0f32),
        (0x801a_0324, 0x1246, 0xdb97, -2.5f32),
    ] {
        let mut mem = initial.clone();
        put(&mut mem, REPLY, &[0x8e; 0x90]);
        put(&mut mem, 0x0046_86c4, &(kind as u16).to_le_bytes());
        put(&mut mem, 0x0047_d8e0, &(defaults as u16).to_le_bytes());
        put_u32(&mut mem, 0x0045_dbc0, one.to_bits());
        put_u32(&mut mem, STACK + 4, tag);
        let mut guest = FakeGuest::new();
        guest.put(0, &mem.bytes);
        lifted_with_regs(0x000d_6660, &[], &[], &mut mem, [0, 0, REPLY, 0, STACK, 0, 0, 0]);
        engine::players_seam::env::write_damage_reply(&mut guest, REPLY, tag).unwrap();
        same_ram(&mem, &guest, "damage reply initialization");
    }
}

#[test]
fn damage_owner_matches_the_lifted_leaf() {
    use guest_layout::Datum;
    use sim_objects::{ObjectCore, ObjectRecord, ObjectTable, UnitPart};
    use sim_players::system::{Stores, damage_reply};

    let Some(initial) = image_ram() else { return };
    const OBJECT_ARRAY: u32 = 0x0060_2000;
    const HEADERS: u32 = 0x0060_3000;
    const OBJECTS: u32 = 0x0060_4000;
    const OWNER: u32 = 0x0060_9000;
    const DEFAULT: u32 = 0x0060_a000;

    // No source, an ordinary object, an unowned unit, a player unit, an actor
    // unit and a vehicle that inherits its driver's source.
    for (present, kind, player, actor, driver) in [
        (false, 0, false, false, false),
        (true, 5, false, false, false),
        (true, 0, false, false, false),
        (true, 0, true, false, false),
        (true, 0, false, true, false),
        (true, 1, false, false, true),
    ] {
        let mut mem = initial.clone();
        let mut players = sim_players::PlayersState::default();
        let mut objects = ObjectTable::default();
        let mut rng = sim_world::Rng::new(0);
        let mut pilot = ObjectRecord::with_core(0, 0, 0x348);
        pilot.set_field(ObjectCore::BODY_KIND, 0);
        pilot.set_unit_field(UnitPart::PLAYER, Datum(0x8001_0020));
        pilot.set_unit_field(UnitPart::TEAM, -2);
        pilot.set_unit_field(UnitPart::DRIVER, Datum::NONE);
        let pilot_handle = objects.alloc(pilot.clone()).unwrap();

        let mut source = ObjectRecord::with_core(0, kind, 0x348);
        source.set_field(ObjectCore::BODY_KIND, kind);
        source.set_field(ObjectCore::DAMAGE_OWNER_OBJECT, Datum(0x8001_0032));
        source.set_field(ObjectCore::DAMAGE_OWNER_PLAYER, Datum(0x80db_0032));
        source.set_field(ObjectCore::DAMAGE_OWNER_TEAM, 7);
        source.set_unit_field(UnitPart::PLAYER, if player { Datum(0x9211_0004) } else { Datum::NONE });
        source.set_unit_field(UnitPart::ACTOR, if actor { Datum(0x9211_000e) } else { Datum::NONE });
        source.set_unit_field(UnitPart::TEAM, 9);
        source.set_unit_field(UnitPart::DRIVER, if driver { Datum(pilot_handle.raw()) } else { Datum::NONE });
        let source_handle = objects.alloc(source.clone()).unwrap();
        let arg = if present { source_handle.raw() } else { u32::MAX };

        put_u32(&mut mem, 0x004e_0300, OBJECT_ARRAY);
        put_u32(&mut mem, OBJECT_ARRAY + 0x44, HEADERS);
        put_u32(&mut mem, 0x0046_7420, DEFAULT);
        put(&mut mem, DEFAULT, &[0x63; 12]);
        for (handle, record) in [(pilot_handle, pilot), (source_handle, source)] {
            let index = u32::from(handle.index());
            let body = OBJECTS + 0x1000 * index;
            put_u32(&mut mem, HEADERS + 12 * index + 8, body);
            put(&mut mem, body, &record.body);
        }
        put(&mut mem, OWNER, &[0xcd; 12]);
        put_u32(&mut mem, STACK + 4, arg);
        put_u32(&mut mem, STACK + 8, OWNER);
        let mut guest = FakeGuest::new();
        guest.put(0, &mem.bytes);

        lifted_with_regs(0x000d_66d0, &[], &[], &mut mem, [0, 0, 0, 0, STACK, 0, 0, 0]);
        let st = Stores::new(&mut players, &mut objects, &mut rng);
        engine::players_seam::env::write_damage_owner(&mut guest, OWNER, damage_reply::owner(&st, arg)).unwrap();
        let mut got = [0; 12];
        guest.read(OWNER, &mut got).unwrap();
        assert_eq!(&got[..], &mem.bytes[OWNER as usize..OWNER as usize + got.len()]);
    }
}

#[test]
fn trigger_volume_contains_matches_retail_with_and_without_attachment() {
    use guest_layout::Datum;
    use sim_objects::{ObjectCore, ObjectRecord, ObjectTable};
    use sim_players::system::Stores;

    let Some(initial) = image_ram() else { return };
    const SCENARIO: u32 = 0x0060_0000;
    const VOLUME: u32 = 0x0060_1000;
    const OBJECT_ARRAY: u32 = 0x0060_2000;
    const HEADERS: u32 = 0x0060_3000;
    const BODY: u32 = 0x0060_4000;
    const NAMES: u32 = 0x0060_5000;
    const TAGS: u32 = 0x0060_6000;
    const DEFINITION: u32 = 0x0060_7000;
    const MODEL: u32 = 0x0060_8000;
    const MARKERS: u32 = 0x0060_9000;

    let cases = [
        (-1, true, true, 1.0, [1.0, 2.0, 3.0], true),
        (-1, true, true, 1.0, [0.0, 2.0, 3.0], false),
        (-1, true, true, 1.0, [4.0, 2.0, 3.0], false),
        (-2, true, true, 1.0, [1.0, 2.0, 3.0], false),
        (0x280, true, true, 1.0, [1.0, 2.0, 3.0], false),
        (1, false, true, 1.0, [1.0, 2.0, 3.0], false),
        (1, true, false, 1.0, [1.0, 2.0, 3.0], false),
        (1, true, true, 2.0, [12.0, 4.0, 6.0], true),
        (1, true, true, 2.0, [9.0, 4.0, 6.0], false),
        (1, true, true, 0.0, [12.0, 4.0, 6.0], false),
    ];
    for (name, object_live, marker_live, scale, point, expected) in cases {
        let mut mem = initial.clone();
        let mut players = sim_players::PlayersState::default();
        let mut objects = ObjectTable::default();
        let mut rng = sim_world::Rng::new(0);
        let mut object = ObjectRecord::with_core(0, 0, 0x400);
        object.set_field(ObjectCore::BOUND_CENTER, point);
        object.set_field(ObjectCore::DEFINITION, Datum(0x1234_0001));
        object.set_field(ObjectCore::NODES_OFFSET, 0x348);
        let matrix: [f32; 13] = [scale, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 10.0, 0.0, 0.0];
        for (i, value) in matrix.into_iter().enumerate() {
            object.body[0x348 + i * 4..0x34c + i * 4].copy_from_slice(&value.to_bits().to_le_bytes());
        }
        let handle = objects.alloc(object.clone()).unwrap();

        put_u32(&mut mem, 0x004e_0350, SCENARIO);
        put_u32(&mut mem, SCENARIO + 0x10c, VOLUME);
        put(&mut mem, VOLUME, &[0; 0x44]);
        put(&mut mem, VOLUME + 4, &(name as i16).to_le_bytes());
        put_u32(&mut mem, VOLUME + 8, 0x1234_5678);
        put_u32(&mut mem, VOLUME + 0xc, 1.0f32.to_bits());
        put_u32(&mut mem, VOLUME + 0x20, 1.0f32.to_bits());
        for offset in [0x30, 0x34, 0x38] {
            put_u32(&mut mem, VOLUME + offset, 4.0f32.to_bits());
        }
        put_u32(&mut mem, 0x004e_0300, OBJECT_ARRAY);
        put_u32(&mut mem, OBJECT_ARRAY + 0x44, HEADERS);
        put_u32(&mut mem, HEADERS + 8, BODY);
        put(&mut mem, BODY, &object.body);
        put_u32(&mut mem, 0x004d_e2d0, NAMES);
        put_u32(&mut mem, NAMES + 4, if object_live { handle.raw() } else { u32::MAX });
        put_u32(&mut mem, 0x004e_3b44, TAGS);
        put_u32(&mut mem, TAGS + 0x18, DEFINITION);
        put_u32(&mut mem, TAGS + 0x28, MODEL);
        put_u32(&mut mem, DEFINITION + 0x38, 0x5678_0002);
        put_u32(&mut mem, MODEL + 0x78, 1);
        put_u32(&mut mem, MODEL + 0x7c, MARKERS);
        put_u32(&mut mem, MARKERS, if marker_live { 0x1234_5678 } else { 0 });
        let mut guest = FakeGuest::new();
        guest.put(0, &mem.bytes);

        let (_, eax) = lifted_with_result(0x0011_c470, &[], &[], &mut mem, [0, 0, 0, 0, STACK, 0, 0, BODY + 0x30]);
        let st = Stores::new(&mut players, &mut objects, &mut rng);
        let got = engine::players_seam::volumes::inside(&guest, &st, 0, handle.raw()).unwrap();
        assert_eq!(got, expected);
        assert_eq!(got, eax & 0xff != 0, "volume {name}, scale {scale}, point {point:?}");
    }
}

#[test]
fn player_death_fade_matches_the_lifted_leaf() {
    use engine::tick_phases::screen_shake::{BLOCK, ONE, ROWS, TIME};

    let Some(initial) = image_ram() else { return };
    const SCREEN: u32 = 0x0060_1000;
    const ROW: u32 = 0x0060_2000;
    const TIME_DATA: u32 = 0x0060_3000;
    const COLOUR: u32 = 0x0060_4000;
    let cases = [
        (u32::MAX, true, 0, 0, 0, 0.0),
        (0, true, 2, 0, 0, 0.0),
        (1, true, 3, 80, 0, 0.0),
        (2, true, 3, 0, 80, 1.0),
        (2, true, 3, 0, 80, 0.25),
        (3, false, 0, 0, 80, 0.25),
        (3, true, 0, 0, 80, f32::NAN),
    ];

    for (slot, enabled, priority, tint_ticks, flash_ticks, strength) in cases {
        let mut mem = initial.clone();
        let screen = (SCREEN + 0x30).wrapping_add(slot.wrapping_mul(0xa0));
        if slot != u32::MAX {
            put_u32(&mut mem, BLOCK, SCREEN);
            put_u32(&mut mem, ROWS, ROW);
            put_u32(&mut mem, TIME, TIME_DATA);
            put_u32(&mut mem, ONE, 1.0f32.to_bits());
            put_u32(&mut mem, 0x0046_86cc, COLOUR);
            put(&mut mem, 0x0045_ddb0, &0.25f64.to_bits().to_le_bytes());
            put(&mut mem, COLOUR, &[0xb7; 16]);
            put(&mut mem, 0x0046_8cee, &u16::from(enabled).to_le_bytes());
            put(&mut mem, TIME_DATA + 2, &30u16.to_le_bytes());
            put_u32(&mut mem, TIME_DATA + 4, (1.0f32 / 30.0).to_bits());
            put(&mut mem, screen, &[0xa5; 0xa0]);
            put(&mut mem, screen + 0x1a, &(priority as i16).to_le_bytes());
            put(&mut mem, screen + 0x7e, &(tint_ticks as i16).to_le_bytes());
            put(&mut mem, screen + 0x82, &(flash_ticks as i16).to_le_bytes());
            put_u32(&mut mem, screen + 0x98, strength.to_bits());
        }

        let amount = 0.5f32;
        put_u32(&mut mem, STACK + 4, amount.to_bits());
        let mut guest = FakeGuest::new();
        guest.put(0, &mem.bytes);
        lifted_with_regs(0x0015_3bd0, &[], &[], &mut mem, [0, slot, 0, 0, STACK, 0, 0, 0]);
        engine::players_seam::fade::apply(&mut guest, slot, amount).unwrap();
        same_ram(&mem, &guest, "player death fade");
    }
}

#[test]
fn the_neutral_unit_packet_matches_the_lifted_leaf() {
    use sim_objects::{ObjectRecord, ObjectTable, UnitPart};
    use sim_players::system::{Stores, leaves};

    let Some(initial) = image_ram() else { return };
    const OBJECT_ARRAY: u32 = 0x0060_2000;
    const HEADER: u32 = 0x0060_3000;
    const UNIT: u32 = 0x0060_4000;
    const DIRECTIONS: u32 = 0x0060_5000;

    for selection in [[-1, -1], [-1, 0], [0, -1], [1, 0]] {
        let mut mem = initial.clone();
        let mut players = sim_players::PlayersState::default();
        let mut objects = ObjectTable::default();
        let mut rng = sim_world::Rng::new(0);
        let mut unit = ObjectRecord::with_core(0, 0, 0x348);
        unit.body.fill(0x8b);
        unit.set_unit_field(UnitPart::WEAPON_REQUEST, selection);
        unit.set_unit_field(UnitPart::DESIRED_FACING, [1.0, 0.0, 0.0]);
        unit.set_unit_field(UnitPart::DESIRED_AIM, [0.0, 1.0, 0.0]);
        unit.set_unit_field(UnitPart::DESIRED_LOOK, [0.0, 0.0, 1.0]);
        let handle = objects.alloc(unit.clone()).unwrap();
        put_u32(&mut mem, 0x004e_0300, OBJECT_ARRAY);
        put_u32(&mut mem, OBJECT_ARRAY + 0x44, HEADER);
        put_u32(&mut mem, HEADER + 8, UNIT);
        put(&mut mem, UNIT, &unit.body);
        put_u32(&mut mem, 0x0046_87a8, DIRECTIONS);
        put(&mut mem, DIRECTIONS, &[0x77; 12]);

        lifted_with_regs(0x0015_0790, &[], &[], &mut mem, [0, 0, 0, 0, STACK, 0, 0, handle.raw()]);
        let mut st = Stores::new(&mut players, &mut objects, &mut rng);
        leaves::neutral_unit(&mut st, handle.raw());
        let got = st.object(handle.raw()).unwrap();
        assert_eq!(got.body.as_slice(), &mem.bytes[UNIT as usize..UNIT as usize + got.body.len()]);
    }
}

#[test]
fn respawn_status_refresh_matches_the_lifted_roster_scan() {
    use sim_objects::ObjectTable;
    use sim_players::system::Stores;

    let Some(initial) = image_ram() else { return };
    const PLAYER_ARRAY: u32 = 0x0060_0000;
    const PLAYERS: u32 = 0x0060_1000;
    const USED: u32 = 0x0060_3000;
    const ENGINE: u32 = 0x0060_4000;
    const GAME: u32 = 0x0060_5000;
    const NET: u32 = 0x0060_7000;
    const ENTITIES: u32 = 0x0061_0000;
    const ENTITY_USED: u32 = 0x0062_0000;
    const PLAYER_SIZE: usize = 0x21c;
    const N: usize = 8;

    let cases = [
        (4, true, 0x4001, 2, 3, 0b11),
        (5, false, 0x4001, 2, 0, 0b11),
        (5, true, 0, 1, 3, 0b11),
        (5, true, 0, 3, 3, 0b11),
        (5, true, 1, 3, 3, 0b11),
        (5, true, 0x4001, 0, 3, 0b11),
        (5, true, 0x4001, 3, 3, 0b11),
        (5, true, 0x4001, 0, 0, 0),
    ];
    for (machine, engine, config, alive_limit, life_limit, teams) in cases {
        let mut mem = initial.clone();
        put_u32(&mut mem, 0x004e_8c24, PLAYER_ARRAY);
        put_u32(&mut mem, PLAYER_ARRAY + 0x20, 16);
        put_u32(&mut mem, PLAYER_ARRAY + 0x24, PLAYER_SIZE as u32);
        put_u32(&mut mem, PLAYER_ARRAY + 0x38, N as u32);
        put_u32(&mut mem, PLAYER_ARRAY + 0x44, PLAYERS);
        put_u32(&mut mem, PLAYER_ARRAY + 0x48, USED);
        put_u32(&mut mem, USED, (1 << N) - 1);
        put_u32(&mut mem, 0x004e_6948, ENGINE);
        put(&mut mem, ENGINE + 0xc, &[machine]);
        put_u32(&mut mem, ENGINE + 0x184, config);
        put_u32(&mut mem, ENGINE + 0x1b4, alive_limit);
        put_u32(&mut mem, ENGINE + 0x1b8, life_limit);
        put_u32(&mut mem, 0x004e_9ae8, GAME);
        put_u32(&mut mem, GAME + 0xc14, 0);
        put_u32(&mut mem, 0x0055_e4d0, u32::from(engine));
        put(&mut mem, GAME + 0xc, &(teams as u16).to_le_bytes());
        put_u32(&mut mem, 0x004c_f77c, NET);
        put_u32(&mut mem, NET + 8, 4);
        put_u32(&mut mem, NET + 4, ENTITIES);
        put_u32(&mut mem, ENTITIES + 0x20a4, ENTITY_USED);

        let mut players = sim_players::PlayersState::default();
        players.env.machine = machine;
        let mut handles = Vec::new();
        for i in 0..N {
            let mut player = sim_players::Player::default();
            let flags = (if i % 2 == 0 { 0x4000 } else { 0 }) | (if i == 7 { 2 } else { 0 });
            player.set_flags(flags);
            player.set_team(if i == 6 { 1 } else { 0 });
            player.set_unit(if matches!(i, 0 | 1) { i as u32 } else { u32::MAX });
            player.set_lives_left(if i == 4 { 0 } else { 2 });
            player.set_respawn_order([0, 1, 3, 3, 1, -1, 0, 0][i]);
            let handle = players.alloc(player.clone()).unwrap();
            handles.push(handle);
            let at = PLAYERS + i as u32 * PLAYER_SIZE as u32;
            put(&mut mem, at, &player.bytes);
            put(&mut mem, at, &((handle.raw() >> 16) as u16).to_le_bytes());
            put_u32(&mut mem, GAME + 0x2c + i as u32 * 4, if i == 3 { u32::MAX } else { i as u32 });
            put(&mut mem, ENTITY_USED + 0x44 + i as u32 * 8, &[4]);
            put_u32(&mut mem, ENTITIES + 0x20b8 + i as u32 * 0x20, 1);
        }

        let mut guest = FakeGuest::new();
        guest.put(0, &mem.bytes);
        lifted(0x0015_ed60, &[], &[], &mut mem);
        let mut objects = ObjectTable::default();
        let mut rng = sim_world::Rng::new(0);
        let mut st = Stores::new(&mut players, &mut objects, &mut rng);
        engine::players_seam::env::refresh_respawn_status(&mut guest, &mut st).unwrap();

        for (i, handle) in handles.into_iter().enumerate() {
            let got = st.player(handle).unwrap();
            let at = PLAYERS as usize + i * PLAYER_SIZE;
            // The datum pool owns the salt independently of the player record.
            assert_eq!(&got.bytes[2..], &mem.bytes[at + 2..at + PLAYER_SIZE]);
            let update = ENTITIES + 0x20b8 + i as u32 * 0x20;
            assert_eq!(guest.u32(update).unwrap(), ram_u32(&mem, update));
        }
    }
}

#[test]
fn the_inline_event_packet_matches_the_lifted_encoder() {
    use sim_players::system::messages::{announcement_payload, announces_over_network};

    let Some(initial) = image_ram() else { return };
    const TRANSPORT: u32 = 0x000b_5a70;
    const ENGINE: u32 = 0x0060_0000;
    const EVENT: u32 = 0x0060_1000;
    const CHANNEL: u32 = 0x8932_6768;
    let packets = [
        [0, 0x2e, 0x8000_0015, 0x8302_1342, 0x8071_0001, 0x8092_4321, 0x8000_0003, 0, 0x4598_ffff],
        [0, 0x2e, u32::MAX, u32::MAX, u32::MAX, 0x8092_4321, u32::MAX, 0, 0xffff],
    ];

    for mode in [0, 3, 4, 5, 6, u8::MAX] {
        for packet in packets {
            let mut mem = initial.clone();
            put_u32(&mut mem, 0x004e_6948, ENGINE);
            put(&mut mem, ENGINE + 0xc, &[mode]);
            put_u32(&mut mem, 0x004c_edf0, CHANNEL);
            for (i, word) in packet.into_iter().enumerate() {
                put_u32(&mut mem, EVENT + 4 * i as u32, word);
            }

            let (calls, _) = lifted_observe_calls(
                0x000a_7c50, &[TRANSPORT], &[(TRANSPORT, 24)], &mut mem, [0, 0, EVENT, 0, STACK, 0, 0, 0],
                |cpu, mem| {
                    assert_eq!(cpu.gpr[0], u32::MAX);
                    let arg = |n: u32| ram_u32(mem, cpu.gpr[4] + 4 + 4 * n);
                    assert_eq!([arg(0), arg(1), arg(2), arg(3), arg(5)], [7, 0, 0, 36, CHANNEL]);
                    let lifted: [u32; 9] = std::array::from_fn(|i| ram_u32(mem, arg(4) + i as u32 * 4));
                    assert_eq!(lifted, announcement_payload(packet));
                },
            );
            assert_eq!(!calls.is_empty(), announces_over_network(mode));
            assert!(calls.len() < 2);
        }
    }
}

#[test]
fn the_inline_spectate_packet_matches_the_lifted_encoder() {
    use sim_players::system::messages::spectate_payload;
    use sim_world::Handle;

    let Some(initial) = image_ram() else { return };
    const TRANSPORT: u32 = 0x000b_5a70;
    const CHANNEL: u32 = 0x8932_6768;
    for (player, target) in [(0x8000_0035, 0x8320_0058), (0x1234_0000, u32::MAX)] {
        let mut mem = initial.clone();
        put_u32(&mut mem, 0x004c_ef58, CHANNEL);
        let (calls, _) = lifted_observe_calls(
            0x000a_9400, &[TRANSPORT], &[(TRANSPORT, 24)], &mut mem, [player, target, 0, 0, STACK, 0, 0, 0],
            |cpu, mem| {
                assert_eq!(cpu.gpr[0], u32::MAX);
                let arg = |n: u32| ram_u32(mem, cpu.gpr[4] + 4 + 4 * n);
                assert_eq!([arg(0), arg(1), arg(2), arg(3), arg(5)], [0x19, 0, 0, 8, CHANNEL]);
                let lifted = [ram_u32(mem, arg(4)), ram_u32(mem, arg(4) + 4)];
                assert_eq!(lifted, spectate_payload(Handle::from_raw(player), target));
            },
        );
        assert_eq!(calls, [TRANSPORT]);
    }
}
