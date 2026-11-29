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
    let pop = |t: u32| pops.iter().find(|p| p.0 == t).map_or(0, |p| p.1);
    let image = lifted::image::Image::get().expect("image");
    let mut code = image.original();
    code.prime(entry);
    assert!(mem.load(STACK, &EXIT.to_le_bytes()));
    let mut cpu = Cpu {
        gpr: [0, 0, 0, RECORD, STACK, 0, 0, 0],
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
            return seen;
        }
        match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{e}")) {
            Flow::Call { target, .. } if stubs.contains(&target) => {
                seen.push(target);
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

/// The Rust phase `entry` on a guest holding `mem`: its guest calls (each
/// answered `eax` 0), and the guest after.
fn ours(entry: u32, mem: &FlatMemory) -> (Vec<u32>, FakeGuest) {
    let mut g = FakeGuest::new();
    g.put(0, &mem.bytes);
    let f = move |cx: entry::Cx| -> EntryFuture {
        Box::pin(async move {
            engine::tick_phases::run(&cx, 0x40, RECORD, entry).await?;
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

/// One case: the Rust phase and the lifted one from the same RAM.
fn case(entry: u32, stubs: &[u32], pops: &[(u32, u32)], mem: &FlatMemory, why: &str) {
    let (calls, guest) = ours(entry, mem);
    let mut lifted_mem = mem.clone();
    let lifted_calls = lifted(entry, stubs, pops, &mut lifted_mem);
    assert_eq!(calls, lifted_calls, "{why}: the guest calls");
    same_ram(&lifted_mem, &guest, why);
}

/// Phase 21 and the end fade under it, run lifted whole: every gate, the
/// countdown at and around the threshold, with and without an engine.
#[test]
fn game_over_fade_matches_lifted() {
    use engine::tick_phases::game_over_fade::{ENGINE, ENTRY, TIME};
    let Some(ram) = image_ram() else { return };
    const E: u32 = 0x0060_0000;
    const T: u32 = 0x0060_4000;
    const G: u32 = 0x0060_5000;
    let mut ram = ram;
    put_u32(&mut ram, ENGINE, E);
    put_u32(&mut ram, TIME, T);
    put_u32(&mut ram, engine::post_game::GAME, G);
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
                        put_u32(&mut mem, engine::post_game::ENGINES + 8, engine);
                        case(ENTRY, &[], &[], &mem, &why);
                        cases += 1;
                    }
                }
            }
        }
    }
    assert_eq!(cases, 128);
}
