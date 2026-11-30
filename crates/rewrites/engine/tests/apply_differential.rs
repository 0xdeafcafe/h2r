//! The update record's apply against the lifted original on the IR
//! interpreter over the image's RAM (docs/rewrites/sim-world/sim-world-design.md, P3c):
//!
//! - `unit_control_matches_lifted`: `0xc6de0` (a unit takes a control packet)
//!   as `sim_players::apply::unit_control`, over seeded packets and seeded unit
//!   bodies, with the word at `P+6` equal to the unit's `+0x214` word in half
//!   the cases and the word at `P+0xa` set to `0xffff` in a quarter.
//! - `apply_input_calls_in_the_lifted_order`: `0x683a0` itself with its
//!   callees stubbed (each call logged and answered), against
//!   `sim_players::apply_input` over the same record read as `ApplyInput`
//!   (`engine::players_seam::tick_input::import_full`): the same callees, in
//!   the same order, with the same arguments, for random slot sets, events
//!   of every kind (a failing event in some cases), a player-set change and
//!   the save flag under each engine type.
//!
//! - `seat_user_leaves_match_lifted`: `0x14de70` and `0x14ddc0`, the seats' user leaves, as
//!   `sim_players::seats::users`.
//!
//! Needs the user's XBE (`H2_XBE`, or `disc/default.xbe`); skipped without it.
#![cfg(feature = "differential")]

use ir::interp::{Cpu, FlatMemory, Flow, Memory};
use lifted::Code;
use sim_objects::{ObjectRecord, ObjectTable};
use sim_players::apply::unit_control;
use sim_world::CONTROL_BYTES;

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;
/// `[0x4e0300]`: the object table's header; `+0x44` its element array.
const TABLE: u32 = 0x004e_0300;
const HEADER: u32 = 0x0078_2000;
const ELEMENTS: u32 = 0x0078_2100;
const BODY: u32 = 0x0078_3000;
const BODY_LEN: usize = 0x400;
const PACKET: u32 = 0x0078_2800;

fn image_ram() -> Option<FlatMemory> {
    let image = lifted::image::Image::get()?;
    let mut mem = image.ram.clone();
    mem.bytes.truncate(RAM);
    Some(mem)
}

fn put(mem: &mut FlatMemory, at: u32, bytes: &[u8]) {
    assert!(mem.load(at, bytes), "{at:#x}");
}

fn bytes(mem: &mut FlatMemory, at: u32, len: usize) -> Vec<u8> {
    let mut b = vec![0; len];
    mem.read(at, &mut b).expect("bytes");
    b
}

struct Seed(u64);

impl Seed {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }

    fn fill(&mut self, out: &mut [u8]) {
        out.iter_mut().for_each(|b| *b = self.next() as u8);
    }
}

/// The lifted function at `entry` run to its return with `eax` and `ecx`.
fn lifted_call(mem: &mut FlatMemory, entry: u32, eax: u32, ecx: u32) {
    let image = lifted::image::Image::get().expect("image");
    let mut code = image.original();
    code.prime(entry);
    put(mem, STACK, &EXIT.to_le_bytes());
    let mut cpu = Cpu { eip: entry, eflags: 0x2, mxcsr: 0x1f80, ..Default::default() };
    cpu.gpr[4] = STACK;
    cpu.gpr[0] = eax;
    cpu.gpr[1] = ecx;
    cpu.x87.control = 0x027f;
    for _ in 0..100_000 {
        if cpu.eip == EXIT {
            return;
        }
        match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{entry:#x}: {e}")) {
            Flow::Return { target } if target == EXIT => return,
            _ => {}
        }
    }
    panic!("{entry:#x} did not return");
}

#[test]
fn unit_control_matches_lifted() {
    let Some(mut mem) = image_ram() else { return };
    let mut seed = Seed(0x1234_5678_9abc_def1);
    put(&mut mem, TABLE, &HEADER.to_le_bytes());
    put(&mut mem, HEADER + 0x44, &ELEMENTS.to_le_bytes());
    // Slot 0's element: salt, type, body pointer at `+8`.
    put(&mut mem, ELEMENTS + 8, &BODY.to_le_bytes());
    let mut compared = 0;
    for case in 0..400 {
        let mut body = vec![0u8; BODY_LEN];
        seed.fill(&mut body);
        let mut packet = [0u8; CONTROL_BYTES];
        seed.fill(&mut packet);
        if case % 2 == 0 {
            // The equal-word branch: `P+6` is the unit's `+0x214` word.
            packet[6..8].copy_from_slice(&body[0x214..0x216]);
        }
        if case % 4 == 1 {
            packet[0xa..0xc].copy_from_slice(&0xffffu16.to_le_bytes());
        }
        put(&mut mem, BODY, &body);
        put(&mut mem, PACKET, &packet);
        lifted_call(&mut mem, 0x000c_6de0, 0, PACKET);
        let want = bytes(&mut mem, BODY, BODY_LEN);

        let mut table = ObjectTable::default();
        let h = table.alloc(ObjectRecord { flags: 1, kind: (case % 2) as u8, body: body.clone(), ..ObjectRecord::default() }).unwrap();
        assert_eq!(h.raw() & 0xffff, 0, "the first allocation is slot 0, as the element array has it");
        assert!(unit_control(&mut table, h.raw(), &packet));
        let got = &table.by_raw(h.raw()).unwrap().body;
        assert_eq!(got.as_slice(), want.as_slice(), "case {case}: the body after the control");
        compared += 1;
    }
    assert_eq!(compared, 400);
}

// ---- the whole apply, its callees stubbed ----

use engine::envelope::{self, EVENT, PRE_SAVE_ENTRIES, SAVE_CALLBACK};
use guest_layout::memory::GuestMemory;
use guest_layout::testing::FakeGuest;
use sim_players::apply::{ApplySeams, apply_input};
use sim_world::EVENT_BYTES;

const APPLY: u32 = 0x0006_83a0;
const BADC0: u32 = 0x000b_adc0;
const C6DE0: u32 = 0x000c_6de0;
const PROFILE: u32 = 0x0014_c630;
const R: u32 = 0x0078_4000;
const NET: u32 = 0x0078_0000;

/// A logged callee: what it was called with.
#[derive(Clone, Debug, PartialEq)]
struct Called {
    target: u32,
    eax: u32,
    arg: u32,
}

/// The callee's stack cleanup, in bytes.
fn cleanup(target: u32) -> u32 {
    match target {
        C6DE0 | 0x0008_4f30 | 0x0008_50c0 => 0,
        PROFILE => 8,
        _ => 4,
    }
}

/// The lifted apply over `record`'s bytes with every callee stubbed: the
/// calls in order, and whether the failure byte was set.
fn lifted_apply(record: &[u8], mode: u32, answers: &[bool]) -> (Vec<Called>, bool) {
    let mut mem = image_ram().expect("image");
    let image = lifted::image::Image::get().expect("image");
    let mut code = image.original();
    code.prime(APPLY);
    put(&mut mem, R, record);
    put(&mut mem, 0x004c_f77c, &NET.to_le_bytes());
    put(&mut mem, NET + 8, &mode.to_le_bytes());
    put(&mut mem, 0x004c_f771, &[0]);
    for (i, e) in PRE_SAVE_ENTRIES.iter().enumerate() {
        put(&mut mem, envelope::PRE_SAVE_TABLE + 4 * i as u32, &e.entry.to_le_bytes());
    }
    put(&mut mem, envelope::SAVE_CALLBACK_AT, &SAVE_CALLBACK.entry.to_le_bytes());
    put(&mut mem, STACK, &EXIT.to_le_bytes());
    put(&mut mem, STACK + 4, &R.to_le_bytes());
    let mut cpu = Cpu { eip: APPLY, eflags: 0x2, mxcsr: 0x1f80, ..Default::default() };
    cpu.gpr[4] = STACK;
    cpu.x87.control = 0x027f;
    let mut calls = Vec::new();
    let mut answers = answers.iter().copied();
    for _ in 0..200_000 {
        match lifted::code::step(&mut code, &mut cpu, &mut mem).expect("a step") {
            Flow::Return { target } if target == EXIT => break,
            Flow::Call { target, .. } => {
                let sp = cpu.gpr[4];
                let arg = mem.read_u32(sp + 4).unwrap();
                calls.push(Called { target, eax: cpu.gpr[0], arg });
                let is_event = EVENT.iter().any(|e| e.entry == target);
                let answer = match target {
                    // The unit lookup: a unit when the handle is odd.
                    BADC0 => u32::from(cpu.gpr[0] & 1 == 1),
                    _ if is_event => u32::from(answers.next().unwrap_or(true)),
                    _ => 0,
                };
                let back = mem.read_u32(sp).unwrap();
                cpu.gpr[0] = answer;
                cpu.gpr[4] = sp + 4 + cleanup(target);
                cpu.eip = back;
            }
            Flow::Jump { target, tail: true } => {
                // The save callback's tail jump, with the argument 0.
                let arg = mem.read_u32(cpu.gpr[4] + 4).unwrap();
                calls.push(Called { target, eax: 0, arg });
                break;
            }
            _ => {}
        }
        if cpu.eip == EXIT {
            break;
        }
    }
    (calls, mem.read_u32(0x004c_f771).map(|v| v & 0xff != 0).unwrap_or(false))
}

/// `apply_input`'s seams, logging what the lifted run logs.
struct Log {
    calls: Vec<Called>,
    mode: u32,
    answers: std::vec::IntoIter<bool>,
    failed: bool,
}

impl ApplySeams for Log {
    type Error = ();
    fn unit_control(&mut self, handle: u32, _: &[u8; CONTROL_BYTES]) -> Result<(), ()> {
        self.calls.push(Called { target: BADC0, eax: handle, arg: 3 });
        if handle & 1 == 1 {
            self.calls.push(Called { target: C6DE0, eax: handle, arg: 0 });
        }
        Ok(())
    }
    async fn set_change(&mut self, id: u32) -> Result<(), ()> {
        self.calls.push(Called { target: PROFILE, eax: 0, arg: id });
        Ok(())
    }
    async fn event(&mut self, index: usize, kind: u32) -> Result<bool, ()> {
        let at = R + 0xe3c + EVENT_BYTES as u32 * index as u32;
        // Kinds 0 and 2 take the event in `eax`; the others on the stack.
        let (eax, arg) = if kind % 2 == 0 { (at, 0) } else { (0, at) };
        self.calls.push(Called { target: EVENT[kind as usize].entry, eax, arg });
        Ok(self.answers.next().unwrap_or(true))
    }
    fn mark_failed(&mut self) -> Result<(), ()> {
        self.failed = true;
        Ok(())
    }
    fn engine_type(&mut self) -> Result<u32, ()> {
        Ok(self.mode)
    }
    async fn pre_save(&mut self, index: usize) -> Result<(), ()> {
        self.calls.push(Called { target: PRE_SAVE_ENTRIES[index].entry, eax: 0, arg: 0 });
        Ok(())
    }
    async fn save_callback(&mut self) -> Result<(), ()> {
        self.calls.push(Called { target: SAVE_CALLBACK.entry, eax: 0, arg: 0 });
        Ok(())
    }
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut f = std::pin::pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// What a call's register and stack argument mean: the lifted run reads both
/// at every call, so each callee's unused one is cleared.
fn normalise(calls: Vec<Called>) -> Vec<Called> {
    let event = |t: u32| EVENT.iter().position(|e| e.entry == t);
    calls
        .into_iter()
        .map(|c| match c.target {
            BADC0 => c,
            C6DE0 => Called { arg: 0, ..c },
            t if event(t).is_some_and(|k| k % 2 == 0) => Called { arg: 0, ..c },
            t if event(t).is_some() => Called { eax: 0, ..c },
            _ => Called { eax: 0, ..c },
        })
        .collect()
}

#[test]
fn apply_input_calls_in_the_lifted_order() {
    if image_ram().is_none() {
        return;
    }
    let mut seed = Seed(0x0fed_cba9_8765_4321);
    let mut with_events = 0;
    for case in 0..300 {
        let mut record = vec![0u8; 0x4048];
        let word = |record: &mut Vec<u8>, at: usize, v: u32| record[at..at + 4].copy_from_slice(&v.to_le_bytes());
        word(&mut record, 0x5cc, seed.next() & 0xffff);
        for slot in 0..16 {
            word(&mut record, 0x5d0 + 4 * slot, seed.next());
        }
        seed.fill(&mut record[0x610..0x610 + 16 * CONTROL_BYTES]);
        if seed.next() % 2 == 0 {
            record[0xdd0] = 1;
            word(&mut record, 0xdd4, seed.next());
        }
        let count = seed.next() % 7;
        word(&mut record, 0xe38, count);
        for i in 0..count as usize {
            let at = 0xe3c + EVENT_BYTES * i;
            // Kinds 0 to 4, and now and then 5 or 6, which retail refuses.
            let kind = if seed.next() % 9 == 0 { 5 + seed.next() % 2 } else { seed.next() % 5 };
            word(&mut record, at + 0x10, kind);
        }
        record[0x403c] = (seed.next() % 2) as u8;
        let mode = [2, 3, 4, 5][(seed.next() % 4) as usize];
        let answers: Vec<bool> = (0..8).map(|_| seed.next() % 4 != 0).collect();
        with_events += usize::from(count > 0);

        let (want, want_failed) = lifted_apply(&record, mode, &answers);

        let mut g = FakeGuest::new();
        g.map(R, 0x5000);
        g.write(R, &record).unwrap();
        let input = engine::players_seam::tick_input::import_full(&g, R).unwrap();
        let mut log = Log { calls: Vec::new(), mode, answers: answers.clone().into_iter(), failed: false };
        block_on(apply_input(&input.apply, &mut log)).unwrap();
        assert_eq!(normalise(log.calls), normalise(want), "case {case}");
        assert_eq!(log.failed, want_failed, "case {case}: the failure byte");
    }
    assert!(with_events > 100, "the cases carry events");
}

// ---- the seats' user leaves ----

/// `[0x4e8c20]`: the players' globals; `+0xc` the user-to-player array.
const PLAYER_GLOBALS: u32 = 0x004e_8c20;
const GLOBALS_BLOCK: u32 = 0x0078_1000;

/// `seat_user_leaves_match_lifted`: `0x14de70` and `0x14ddc0`
/// (docs/rewrites/sim-world/sim-world-design.md, S1) as `sim_players::seats::users`, for
/// the user `-1` and each of the four users over seeded mappings (an unmapped
/// user, a player index, and `-1`).
#[test]
fn seat_user_leaves_match_lifted() {
    use sim_players::PlayerGlobals;
    use sim_players::seats::users::{NONE, user_player, user_tested};
    let Some(mut mem) = image_ram() else { return };
    let mut seed = Seed(0x5eed_0000_dead_beef);
    put(&mut mem, PLAYER_GLOBALS, &GLOBALS_BLOCK.to_le_bytes());
    for case in 0..200 {
        let users: [u32; 4] = std::array::from_fn(|_| match seed.next() % 3 {
            0 => NONE,
            1 => seed.next() % 16,
            _ => seed.next(),
        });
        for (i, u) in users.iter().enumerate() {
            put(&mut mem, GLOBALS_BLOCK + 0xc + 4 * i as u32, &u.to_le_bytes());
        }
        let mut globals = PlayerGlobals::default();
        globals.set_local_users(users);
        for user in [NONE, 0, 1, 2, 3] {
            let mut cpu = lifted_regs(&mut mem, 0x0014_de70, user);
            assert_eq!(cpu.gpr[0], user_player(&globals, user), "case {case}: user {user:#x}");
            cpu = lifted_regs(&mut mem, 0x0014_ddc0, user);
            assert_eq!(cpu.gpr[0] & 0xff, u32::from(user_tested(&globals, user)), "case {case}: user {user:#x}");
        }
    }
}

/// The lifted leaf at `entry` with `ecx` = `user`, run to its return.
fn lifted_regs(mem: &mut FlatMemory, entry: u32, user: u32) -> Cpu {
    let image = lifted::image::Image::get().expect("image");
    let mut code = image.original();
    code.prime(entry);
    put(mem, STACK, &EXIT.to_le_bytes());
    let mut cpu = Cpu { eip: entry, eflags: 0x2, mxcsr: 0x1f80, ..Default::default() };
    cpu.gpr[4] = STACK;
    cpu.gpr[1] = user;
    cpu.x87.control = 0x027f;
    for _ in 0..1000 {
        if cpu.eip == EXIT {
            return cpu;
        }
        if let Flow::Return { target } = lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{entry:#x}: {e}")) {
            if target == EXIT {
                return cpu;
            }
        }
    }
    panic!("{entry:#x} did not return");
}

// ---- the gather's run gate ----

/// `0x68250` run to its return: `al`.
fn lifted_al(mem: &mut FlatMemory, entry: u32) -> u8 {
    let image = lifted::image::Image::get().expect("image");
    let mut code = image.original();
    code.prime(entry);
    put(mem, STACK, &EXIT.to_le_bytes());
    let mut cpu = Cpu { eip: entry, eflags: 0x2, mxcsr: 0x1f80, ..Default::default() };
    cpu.gpr[4] = STACK;
    cpu.x87.control = 0x027f;
    for _ in 0..1000 {
        if cpu.eip == EXIT {
            return cpu.gpr[0] as u8;
        }
        match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{entry:#x}: {e}")) {
            Flow::Return { target } if target == EXIT => return cpu.gpr[0] as u8,
            _ => {}
        }
    }
    panic!("{entry:#x} did not return");
}

/// `0x68250` against `envelope::run_gate` over seeded flags, block and
/// network mode, each condition failing in turn. The same bytes go into the
/// image's RAM for the lifted function and into a fake guest for the port.
#[test]
fn run_gate_matches_lifted() {
    let Some(mut mem) = image_ram() else { return };
    let mut seed = Seed(0x0bad_cafe_1234_5679);
    const NET: u32 = 0x0078_4000;
    const BLOCK: u32 = 0x0078_5000;
    let mut runs = 0;
    for case in 0..600 {
        let mut chance = |one_in: u32| seed.next() % one_in != 0;
        let enabled = chance(6) as u8;
        let held = !chance(5) as u8;
        let block = if chance(6) { BLOCK } else { 0 };
        let flag = chance(5) as u8;
        let mode: u32 = if chance(3) { 4 } else { 3 };
        let word: u16 = if chance(5) { 0x1234 } else { 0xffff };
        let mut g = FakeGuest::new();
        for (at, bytes) in [
            (envelope::RUN_ENABLED, vec![enabled]),
            (envelope::RUN_HELD, vec![held]),
            (envelope::RUN_BLOCK, block.to_le_bytes().to_vec()),
            (BLOCK + 0x1120, vec![flag]),
            (BLOCK + 2, word.to_le_bytes().to_vec()),
            (envelope::NETWORK, NET.to_le_bytes().to_vec()),
            (NET + 0x18, mode.to_le_bytes().to_vec()),
        ] {
            put(&mut mem, at, &bytes);
            g.put(at, &bytes);
        }
        let want = lifted_al(&mut mem, 0x0006_8250) != 0;
        let got = envelope::run_gate(&g).expect("the gate reads mapped memory");
        assert_eq!(got, want, "case {case}");
        runs += want as u32;
    }
    assert!(runs > 20 && runs < 580, "the cases reach both answers ({runs} run)");
}
