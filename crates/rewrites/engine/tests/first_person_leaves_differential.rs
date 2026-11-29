//! The first-person phase's typed leaves against their lifted bodies, each
//! on the IR interpreter over the image's RAM (docs/engine/lifted-to-rust-map.md,
//! "Players, input, camera, first person"):
//!
//! - `crt_fmod_matches_lifted`: `_CIfmod` `0x00373b6a` on every pair of a
//!   spread of binary32 operands (zeros, denormals, infinities, quiet and
//!   signalling NaNs) against [`sim_players::seats::crt::fmod`].
//! - `timer_restart_matches_lifted`: `0x001d9240(timer; seconds, bl)` against
//!   [`sim_players::seats::first_person::PoseBlend::restart`], over old timers
//!   (stopped, running either way, finished), durations, rates and both
//!   directions.
//! - `timer_time_matches_lifted`: `0x001d9430(timer)` against
//!   [`sim_players::seats::first_person::PoseBlend::time`].
//!
//! - `channel_event_matches_lifted`, `tag_event_matches_lifted` and
//!   `state_event_matches_lifted`: the slot events `0x166992`, `0x16e5e0` and
//!   `0x1776e0` ([`engine::players_phases::events`]) over seeded blocks,
//!   objects, tags and datum arrays. Each guest call they still make is
//!   stubbed on both sides (the stub answers from the case's seed); the call
//!   sequence (target, the registers the port sets, the stack words) and
//!   every byte of RAM below the dead stack must agree.
//!
//! Needs the user's XBE (`H2_XBE`, or `disc/default.xbe`); skipped without it.
#![cfg(feature = "differential")]

use std::sync::{Arc, Mutex};

use engine::players_phases::events;
use guest_layout::entry::{self, Cx, EntryFuture, GuestCall, Regs, Step};
use guest_layout::memory::FlatMemory as NativeMemory;
use ir::interp::{Cpu, FlatMemory, Flow};
use lifted::Code;
use sim_players::seats::crt;
use sim_players::seats::first_person::PoseBlend;

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;
/// `[0x510c54]`: the game time record; `+2` is the ticks per second
/// (`i16`), `+4` the seconds per tick.
const TIME: u32 = 0x0051_0c54;
const CLOCK: u32 = 0x0078_0000;
const TIMER: u32 = 0x0078_1000;

fn image_ram() -> Option<FlatMemory> {
    let image = lifted::image::Image::get()?;
    let mut mem = image.ram.clone();
    mem.bytes.truncate(RAM);
    Some(mem)
}

fn put(mem: &mut FlatMemory, at: u32, bytes: &[u8]) {
    assert!(mem.load(at, bytes), "{at:#x}");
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

/// The lifted function at `entry` run to its return on `mem`, its stack
/// `[EXIT, args...]`, under the tick's control words.
fn lifted_call(entry: u32, mem: &mut FlatMemory, args: &[u32], setup: impl FnOnce(&mut Cpu)) -> Cpu {
    let image = lifted::image::Image::get().expect("image");
    let mut code = image.original();
    code.prime(entry);
    put(mem, STACK, &EXIT.to_le_bytes());
    for (i, a) in args.iter().enumerate() {
        put(mem, STACK + 4 + 4 * i as u32, &a.to_le_bytes());
    }
    let mut cpu = Cpu {
        eip: entry,
        eflags: 0x2,
        mxcsr: 0x1f80,
        ..Default::default()
    };
    cpu.gpr[4] = STACK;
    cpu.x87.control = 0x027f;
    setup(&mut cpu);
    for _ in 0..5_000_000 {
        if cpu.eip == EXIT {
            return cpu;
        }
        match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{e}")) {
            Flow::Return { target } if target == EXIT => return cpu,
            _ => {}
        }
    }
    panic!("{entry:#x} did not return");
}

#[test]
fn crt_fmod_matches_lifted() {
    let Some(ram) = image_ram() else {
        eprintln!("SKIPPED crt_fmod_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    let values: [u32; 20] = [
        0x0000_0000, // +0
        0x8000_0000, // -0
        0x0000_0001, // the smallest denormal
        0x8040_0000, // a negative denormal
        0x3f80_0000, // 1
        0xbf80_0000, // -1
        0x3f40_0000, // 0.75
        0x4020_0000, // 2.5
        0x40b0_0000, // 5.5
        0xc0b0_0000, // -5.5
        0x4110_0000, // 9
        0x7f7f_ffff, // the largest finite
        0xff7f_ffff,
        0x7f80_0000, // +inf
        0xff80_0000, // -inf
        0x7fc0_0000, // a quiet NaN
        0x7fc0_0011, // another
        0xffc0_0003, // a negative one
        0x7f80_0001, // a signalling NaN
        0x7f80_7fff, // one with a larger significand
    ];
    let mut checked = 0;
    for &x in &values {
        for &y in &values {
            let mut mem = ram.clone();
            // `st(1)` the dividend, `st(0)` the divisor.
            let cpu = lifted_call(crt::ENTRY, &mut mem, &[], |cpu| {
                x87_push(&mut cpu.x87, entry::f80_from_f32(f32::from_bits(x)));
                x87_push(&mut cpu.x87, entry::f80_from_f32(f32::from_bits(y)));
            });
            let top = x87_top(&cpu.x87);
            let got = cpu.x87.st[top as usize];
            let want = entry::f80_from_f32(f32::from_bits(crt::fmod(x, y)));
            assert_eq!(got, want, "fmod({x:#010x}, {y:#010x})");
            checked += 1;
        }
    }
    assert_eq!(checked, 400);
}

fn seed_clock(mem: &mut FlatMemory, rate: i16, dt: f32) {
    put(mem, TIME, &CLOCK.to_le_bytes());
    put(mem, CLOCK + 2, &rate.to_le_bytes());
    put(mem, CLOCK + 4, &dt.to_bits().to_le_bytes());
}

fn old_timers() -> Vec<[u8; 4]> {
    let mut v = vec![[0, 0, 0, 0], [7, 0, 0, 3], [0xff, 0, 0xaa, 1]];
    for duration in [1u8, 2, 14, 29, 126] {
        for elapsed in [0u8, 1, 5, 13, 29, 0xfd, 0x80] {
            for flags in [0u8, 1, 2, 3] {
                v.push([elapsed, duration, 0x5a, flags]);
            }
        }
    }
    v
}

#[test]
fn timer_restart_matches_lifted() {
    let Some(ram) = image_ram() else {
        eprintln!("SKIPPED timer_restart_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    let seconds = [
        0.0f32, -0.0, -1.0, 0.01, 0.0166, 0.5, 1.0, 1.5, 2.5, 3.5, 4.2, 10.0, 1.0e30, f32::NAN, f32::INFINITY,
    ];
    let mut checked = 0;
    for rate in [1i16, 30, 60, -30] {
        for old in old_timers() {
            for &s in &seconds {
                for forward in [false, true] {
                    let mut mem = ram.clone();
                    seed_clock(&mut mem, rate, 1.0 / 30.0);
                    put(&mut mem, TIMER, &old);
                    // `ecx` the timer, `bl` the direction, the seconds the
                    // one stack word, `ret 4`.
                    let cpu = lifted_call(0x001d_9240, &mut mem, &[s.to_bits()], |cpu| {
                        cpu.gpr[1] = TIMER;
                        cpu.gpr[3] = u32::from(forward);
                    });
                    assert_eq!(cpu.gpr[4], STACK + 8, "ret 4");
                    let at = TIMER as usize;
                    let got = [
                        mem.bytes[at],
                        mem.bytes[at + 1],
                        mem.bytes[at + 2],
                        mem.bytes[at + 3],
                    ];
                    let state = if old[1] == 0 {
                        PoseBlend::default()
                    } else {
                        PoseBlend {
                            elapsed: old[0] as i8,
                            duration: old[1] as i8,
                            flags: old[3],
                        }
                    };
                    let new = state.restart(s, rate, forward);
                    // Retail writes the three bytes on every path but the
                    // untouched one, and never the third.
                    let unchanged = new == state && old[1] != 0;
                    let want = if unchanged {
                        old
                    } else {
                        [new.elapsed as u8, new.duration as u8, old[2], new.flags]
                    };
                    assert_eq!(
                        got, want,
                        "old {old:?}, {s} s at {rate} Hz, forward {forward}"
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 10_000, "{checked}");
}

#[test]
fn timer_time_matches_lifted() {
    let Some(ram) = image_ram() else {
        eprintln!("SKIPPED timer_time_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    let dt = 1.0f32 / 30.0;
    for old in old_timers() {
        let mut mem = ram.clone();
        seed_clock(&mut mem, 30, dt);
        put(&mut mem, TIMER, &old);
        let cpu = lifted_call(0x001d_9430, &mut mem, &[], |cpu| cpu.gpr[1] = TIMER);
        let state = PoseBlend {
            elapsed: old[0] as i8,
            duration: old[1] as i8,
            flags: old[3],
        };
        // The answer is in `xmm0`.
        let got = cpu.xmm[0] as u32;
        assert_eq!(got, state.time(dt).to_bits(), "{old:?}");
    }
}

// The slot events.

mod events_world {
    use super::*;

    /// What each stubbed guest function pops (its `ret` bytes, in words).
    const STUBS: [(u32, usize); 13] = [
        (0x1cd070, 5),
        (0x126360, 0),
        (0x178360, 4),
        (0x16ba40, 0),
        (0x12cc10, 0),
        (0x16ea60, 1),
        (0x16e950, 1),
        (0x12dcb0, 0),
        (0x16e770, 0),
        (0x16e890, 0),
        (0x16e8f0, 0),
        (0x16e7b0, 1),
        (0x16e820, 1),
    ];

    pub struct Xs(pub u32);
    impl Xs {
        pub fn next(&mut self) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0
        }
        pub fn pick<T: Copy>(&mut self, of: &[T]) -> T {
            of[self.next() as usize % of.len()]
        }
    }

    pub fn w32(b: &mut [u8], at: u32, v: u32) {
        b[at as usize..at as usize + 4].copy_from_slice(&v.to_le_bytes());
    }
    pub fn w16(b: &mut [u8], at: u32, v: u16) {
        b[at as usize..at as usize + 2].copy_from_slice(&v.to_le_bytes());
    }

    pub const BLOCK_PTR: u32 = 0x004e_9bc8;
    pub const PALETTES: u32 = 0x004e_9bc4;
    pub const OBJECTS: u32 = 0x004e_0300;
    pub const TAGS: u32 = 0x004e_3b44;
    pub const ARRAY: u32 = 0x004e_a93c;
    pub const LINKS: u32 = 0x004e_a938;
    pub const F: u32 = 0x0060_0000;
    pub const OBJ_HDR: u32 = 0x0061_0000;
    pub const OBJ_DATA: u32 = 0x0061_1000;
    pub const UNIT_OBJ: u32 = 0x0061_9000;
    pub const WEAPON_OBJ: u32 = 0x0061_a000;
    pub const TAG_TABLE: u32 = 0x0062_0000;
    pub const DEFS: u32 = 0x0062_8000;
    pub const CLOCK_REC: u32 = 0x0063_0000;
    pub const PALETTE_AT: u32 = 0x0064_0000;
    pub const ARRAY_HDR: u32 = 0x0065_0000;
    pub const ARRAY_BITS: u32 = 0x0065_0800;
    pub const ARRAY_DATA: u32 = 0x0065_1000;
    pub const LINK_HDR: u32 = 0x0066_0000;
    pub const LINK_DATA: u32 = 0x0066_1000;
    pub const LIST: u32 = 0x0067_0000;
    pub const AUX: u32 = 0x0068_0000;
    /// The unit handle (object slot 2) and the weapon's (slot 3).
    pub const UNIT: u32 = 0x8001_0002;
    pub const WEAPON: u32 = 0x8002_0003;

    pub fn def(tag: u32) -> u32 {
        DEFS + (tag - 6) * 0x400
    }

    /// The tables every event reads: the block, the objects, the tags, the
    /// clock and the palettes.
    pub fn world(b: &mut [u8], r: &mut Xs) {
        w32(b, 0x0051_0c54, CLOCK_REC);
        w16(b, CLOCK_REC + 2, 30);
        w32(b, CLOCK_REC + 4, (1.0f32 / 30.0).to_bits());
        w32(b, BLOCK_PTR, F);
        w32(b, PALETTES, PALETTE_AT);
        w32(b, OBJECTS, OBJ_HDR);
        w32(b, OBJ_HDR + 0x44, OBJ_DATA);
        w32(b, OBJ_DATA + 2 * 12 + 8, UNIT_OBJ);
        w32(b, OBJ_DATA + 3 * 12 + 8, WEAPON_OBJ);
        b[(UNIT_OBJ + 0x212) as usize] = r.pick(&[0, 0xff, 1]);
        b[(UNIT_OBJ + 0x213) as usize] = r.pick(&[0, 0xff, 2]);
        w32(b, TAGS, TAG_TABLE);
        for t in 6..10u32 {
            w32(b, TAG_TABLE + 8 + 16 * t, def(t));
            w32(b, def(t) + 0x12c, r.pick(&[0, 1 << 17, u32::MAX, 0x1_0000]));
            w32(b, def(t) + 0x48, AUX);
            w32(b, def(t) + 0xa0, AUX + 0x1000);
        }
        w32(b, WEAPON_OBJ, r.pick(&[6, 7, 8, 9]) | 0x8000_0000);
    }

    #[derive(Debug)]
    pub struct Seen {
        pub target: u32,
        pub regs: [u32; 8],
        pub args: Vec<u32>,
    }

    /// The lifted function at `entry_at` run to its return on a copy of
    /// `bytes` (stack `[EXIT, args..]`, registers from `regs` as `(index,
    /// value)`); the calls in [`STUBS`] are answered by `stub` and recorded.
    pub fn lifted(
        entry_at: u32,
        bytes: &[u8],
        args: &[u32],
        regs: &[(usize, u32)],
        stub: &dyn Fn(u32) -> u32,
    ) -> (Cpu, Vec<Seen>, Vec<u8>) {
        let image = lifted::image::Image::get().expect("image");
        let mut code = image.original();
        code.prime(entry_at);
        let mut mem = image.ram.clone();
        mem.bytes = bytes.to_vec();
        put(&mut mem, STACK, &EXIT.to_le_bytes());
        for (i, a) in args.iter().enumerate() {
            put(&mut mem, STACK + 4 + 4 * i as u32, &a.to_le_bytes());
        }
        let mut cpu = Cpu { eip: entry_at, eflags: 0x2, mxcsr: 0x1f80, ..Default::default() };
        cpu.gpr[4] = STACK;
        cpu.x87.control = 0x027f;
        for &(i, v) in regs {
            cpu.gpr[i] = v;
        }
        let mut seen = Vec::new();
        for _ in 0..5_000_000 {
            match lifted::code::step(&mut code, &mut cpu, &mut mem).unwrap_or_else(|e| panic!("{e}")) {
                Flow::Return { target } if target == EXIT => return (cpu, seen, mem.bytes),
                Flow::Call { target, continuation } => {
                    if let Some(&(_, pops)) = STUBS.iter().find(|(t, _)| *t == target) {
                        let sp = cpu.gpr[4];
                        let word = |n: u32| {
                            u32::from_le_bytes(mem.bytes[(sp + 4 + 4 * n) as usize..][..4].try_into().unwrap())
                        };
                        seen.push(Seen {
                            target,
                            regs: [0, 1, 2, 3, 4, 5, 6, 7].map(|i| cpu.gpr[i]),
                            args: (0..pops as u32).map(word).collect(),
                        });
                        cpu.gpr[0] = stub(target);
                        cpu.gpr[4] += 4 + 4 * pops as u32;
                        cpu.eip = continuation;
                    }
                }
                _ => {}
            }
        }
        panic!("{entry_at:#x} did not return");
    }

    /// The port run on a copy of `bytes`, its guest calls answered by
    /// `stub`: the calls, the RAM at the end and the port's `bool`.
    pub fn native<F2>(bytes: &[u8], stub: &dyn Fn(u32) -> u32, run: F2) -> (Vec<GuestCall>, Vec<u8>, bool)
    where
        F2: Fn(Cx) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<bool, entry::EntryError>> + Send>>,
    {
        let mem = Arc::new(Mutex::new(NativeMemory { base: 0, bytes: bytes.to_vec() }));
        let cx = Cx::new(Arc::clone(&mem), Regs { esp: STACK, ..Default::default() });
        let out = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&out);
        let inner = run(cx.clone());
        let mut body: EntryFuture = Box::pin(async move {
            let ok = inner.await?;
            *slot.lock().unwrap() = Some(ok);
            Ok(entry::Ret::new(0, 0))
        });
        let mut calls = Vec::new();
        loop {
            match entry::poll(&mut body, &cx) {
                Step::Done(r) => {
                    r.unwrap_or_else(|e| panic!("the port failed: {e:?}"));
                    break;
                }
                Step::Call(call) => {
                    let eax = stub(call.target);
                    calls.push(call);
                    entry::resume(&cx, Regs { eax, ..Default::default() });
                }
            }
        }
        drop(body);
        let bytes = mem.lock().unwrap().bytes.clone();
        let ok = out.lock().unwrap().expect("the port returned");
        (calls, bytes, ok)
    }

    /// The two runs agree: the calls (the registers the port sets and the
    /// stack words) and every byte below the dead stack.
    pub fn agree(why: &str, lifted: (&[Seen], &[u8]), native: (&[GuestCall], &[u8])) {
        let (seen, a) = lifted;
        let (calls, b) = native;
        let targets: Vec<u32> = seen.iter().map(|c| c.target).collect();
        let rust: Vec<u32> = calls.iter().map(|c| c.target).collect();
        assert_eq!(targets, rust, "{why}: the calls");
        for (l, r) in seen.iter().zip(calls) {
            assert_eq!(l.args, r.args, "{why}: {:#x}'s stack words", l.target);
            for (i, set) in [r.eax, r.ecx, r.edx, r.ebx, None, None, r.esi, r.edi].into_iter().enumerate() {
                if let Some(v) = set {
                    assert_eq!(l.regs[i], v, "{why}: {:#x} register {i}", l.target);
                }
            }
        }
        let end = STACK as usize - 0x1000;
        let different = a[..end].iter().zip(&b[..end]).position(|(x, y)| x != y);
        assert_eq!(different, None, "{why}: RAM differs");
    }
}

#[test]
fn channel_event_matches_lifted() {
    use engine::players_phases::slot::CHANNEL_EVENT;
    use events_world::*;
    let Some(ram) = image_ram() else {
        eprintln!("SKIPPED channel_event_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    let events_set: [u32; 36] = [
        0x0500_0024, 0x0600_0006, 0x0800_0063, 0x0900_0062, 0x1000_006e, u32::MAX, 0x0b00_05b1, 0x0900_006a,
        0x0900_006b, 0x0900_006c, 0x0500_000a, 0x0600_0005, 0x0600_0007, 0x0600_0008, 0x0a00_0066, 0x0b00_0065,
        0x0b00_0064, 0x0c00_0064, 0x0c00_0073, 0x0c00_05ae, 0x0c00_0075, 0x0c00_0076, 0x0c00_0077, 0x0e00_0606,
        0x0e00_0607, 0x0e00_060a, 0x0e00_060b, 0x0400_0001, 0x0400_000c, 0x0600_005f, 0x0000_0001, 0x0200_0000,
        0x0c00_0074, 0x0b00_05b2, 0x0900_0069, 0x0500_000b,
    ];
    let kinds = [0x0400_000c, 0x0600_005f, 0x0500_0024, 0x0600_0006, 0x1000_006e, 5];
    let mut r = Xs(0x1357_9bdf);
    let mut installed = 0;
    for case in 0..2500 {
        let mut b = ram.bytes.clone();
        world(&mut b, &mut r);
        let user = r.next() % 2;
        let slot = r.next() % 2;
        let ub = F + user * 0x20cc;
        let s = ub + 0xc + slot * 0x1010;
        w32(&mut b, ub, r.next() & 0xff);
        w32(&mut b, ub + 4, r.pick(&[UNIT, UNIT, UNIT, u32::MAX]));
        w32(&mut b, s + 4, r.pick(&[WEAPON, WEAPON, WEAPON, u32::MAX]));
        w32(&mut b, s + 0x84, r.pick(&kinds));
        for o in [0x6c, 0x6d, 0x6f] {
            b[(s + o) as usize] = r.pick(&[0, 1, 2, 3, 14, 0xfd]);
        }
        w32(&mut b, s + 0x300, 1 + r.next() % 4);
        w32(&mut b, s + 0x1008, r.pick(&[u32::MAX, 0x1234, 0x8000_0007]));
        w16(&mut b, s + 0x100c, r.pick(&[0xffff, 3, 0x6d]));
        let event = events_set[(r.next() as usize) % events_set.len()];
        let on = r.pick(&[0u8, 1, 1, 7]);
        let seed = r.next();
        let stub = move |t: u32| (seed >> (t.wrapping_mul(2654435761) >> 27)) & 1;
        let why = format!("case {case}: event {event:#x} user {user} slot {slot} on {on} seed {seed:#x}");
        let (_, seen, a) = lifted(CHANNEL_EVENT, &b, &[user, slot, on as u32], &[(0, event)], &stub);
        let (calls, c, _) = native(&b, &stub, move |cx| {
            Box::pin(async move {
                events::channel_event(&cx, 0x40, event, user, slot, on).await?;
                Ok(true)
            })
        });
        installed += seen.iter().filter(|c| c.target == 0x1cd070).count();
        agree(&why, (&seen, &a), (&calls, &c));
    }
    assert!(installed > 300, "the cases reached the install: {installed}");
}

#[test]
fn tag_event_matches_lifted() {
    use engine::players_phases::slot::TAG_EVENT;
    use events_world::*;
    let Some(ram) = image_ram() else {
        eprintln!("SKIPPED tag_event_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    let mut r = Xs(0x2468_ace1);
    let mut calls_total = 0;
    for case in 0..1500 {
        let mut b = ram.bytes.clone();
        world(&mut b, &mut r);
        let count = r.pick(&[0u32, 1, 2, 3, 5, 8]);
        w32(&mut b, LIST, count);
        w32(&mut b, LIST + 4, LIST + 0x100);
        for i in 0..count {
            let at = LIST + 0x100 + 8 * i;
            w16(&mut b, at, r.pick(&[0u16, 1, 2, 3, 4, 5, 6, 7, 8, 9, 0xffff, 12, 0x8000]));
            w16(&mut b, at + 2, r.pick(&[0u16, 1, 2, 3, 0xffff, 40]));
            w32(&mut b, at + 4, r.pick(&[6u32, 7, 8, 9]) | 0x8000_0000);
        }
        let mode = r.pick(&[0u32, 1, 3, 4, 0x10000, 0x1_0001]);
        let seed = r.next();
        // The answer's `al` is 0 or 1; the other bytes are stale.
        let stub = move |t: u32| ((seed >> (t.wrapping_mul(2654435761) >> 27)) & 1) | (seed & 0x300);
        let why = format!("case {case}: {count} records, mode {mode:#x}, seed {seed:#x}");
        let (cpu, seen, a) = lifted(TAG_EVENT, &b, &[LIST], &[(7, mode)], &stub);
        let (calls, c, ok) = native(&b, &stub, move |cx| {
            Box::pin(async move { Ok(events::tag_event(&cx, 0x40, LIST, mode).await?) })
        });
        calls_total += seen.len();
        agree(&why, (&seen, &a), (&calls, &c));
        assert_eq!(cpu.gpr[0] as u8, ok as u8, "{why}: al");
    }
    assert!(calls_total > 500, "{calls_total}");
}

#[test]
fn state_event_matches_lifted() {
    use engine::players_phases::slot::STATE_EVENT;
    use events_world::*;
    let Some(ram) = image_ram() else {
        eprintln!("SKIPPED state_event_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    let mut r = Xs(0x0bad_cafe);
    let (mut started, mut deleted) = (0, 0);
    for case in 0..1500 {
        let mut b = ram.bytes.clone();
        world(&mut b, &mut r);
        w32(&mut b, ARRAY, ARRAY_HDR);
        w32(&mut b, LINKS, LINK_HDR);
        w32(&mut b, ARRAY_HDR + 0x24, 0x190);
        let count = 6;
        w32(&mut b, ARRAY_HDR + 0x38, count);
        w32(&mut b, ARRAY_HDR + 0x44, ARRAY_DATA);
        w32(&mut b, ARRAY_HDR + 0x48, ARRAY_BITS);
        w32(&mut b, ARRAY_BITS, r.next() & 0x3f);
        w32(&mut b, LINK_HDR + 0x24, 0x3c);
        w32(&mut b, LINK_HDR + 0x44, LINK_DATA);
        let (user, id) = (r.pick(&[0u32, 1]), r.pick(&[1u32, 2]));
        for i in 0..count {
            let e = ARRAY_DATA + i * 0x190;
            w16(&mut b, e, r.pick(&[0x8000u16, 0x8001, 0x7fff]));
            b[(e + 2) as usize] = r.pick(&[0u8, 0x80, 0xff]);
            w32(&mut b, e + 4, r.pick(&[6u32, 7, 8, 9]) | 0x8000_0000);
            w32(&mut b, e + 0x48, r.pick(&[1u32, 2, id, id]));
            w32(&mut b, e + 0x58, r.pick(&[user, user, 1 - user, u32::MAX]));
            // The chains: links of the second array, each followed only by a
            // larger index, or none.
            for j in 0..4u32 {
                let first = r.pick(&[u32::MAX, 0, 1, 2]);
                w32(&mut b, e + 0x7c + 4 * j, if first == u32::MAX { first } else { 0x8000_0000 | first });
            }
        }
        for k in 0..6u32 {
            let rec = LINK_DATA + k * 0x3c;
            w16(&mut b, rec + 2, r.pick(&[0xffffu16, 0x8000, 0x8001, 0, 0x7fff]));
            let next = if k < 4 { r.pick(&[u32::MAX, 0x8000_0000 | (k + 1 + r.next() % 2)]) } else { u32::MAX };
            w32(&mut b, rec + 4, next);
        }
        for t in 6..10u32 {
            w32(&mut b, def(t) + 0xc, r.pick(&[0u32, 1, 2, 4]));
        }
        let on = r.pick(&[0u8, 1]);
        let seed = r.next();
        let stub = move |t: u32| (seed >> (t.wrapping_mul(2654435761) >> 27)) & 1;
        let why = format!("case {case}: user {user} id {id} on {on} seed {seed:#x}");
        let (_, seen, a) = lifted(STATE_EVENT, &b, &[user, id, on as u32], &[], &stub);
        let (calls, c, _) = native(&b, &stub, move |cx| {
            Box::pin(async move {
                events::state_event(&cx, 0x40, user, id, on).await?;
                Ok(true)
            })
        });
        started += seen.iter().filter(|c| c.target == 0x178360).count();
        deleted += seen.iter().filter(|c| c.target == 0x16ba40).count();
        agree(&why, (&seen, &a), (&calls, &c));
    }
    assert!(started > 100 && deleted > 50, "{started} starts, {deleted} deletes");
}
