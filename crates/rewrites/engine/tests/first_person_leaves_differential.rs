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
//! - `zoom_allowed_matches_lifted`, `zoom_next_matches_lifted`: the action
//!   builder's zoom leaves `0xc85c0` and `0xc8960` (with `0xe6fe0`,
//!   `0x100880`, `0x101010`) on random worlds of objects against
//!   `engine::sim_seats::builder::{zoom_permitted, next_zoom}`.
//! - `dialog_test_matches_lifted`: the dialog test `0x148fff` (with
//!   `0x1910b8`, `0x1473b6`, `0x235276`) on random dialog blocks against
//!   `engine::sim_seats::builder::dialog_blocked`.
//!
//! Needs the user's XBE (`H2_XBE`, or `disc/default.xbe`); skipped without it.
#![cfg(feature = "differential")]

use guest_layout::entry;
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

// The action builder's zoom leaves (`engine::sim_seats::builder`): the zoom
// test `0xc85c0` and the next level `0xc8960`, each on a world of objects
// the test lays down in the RAM copy, against the Rust leaves that read the
// same world.

mod zoom_world {
    use super::*;
    use engine::sim_native::Memory;
    use runtime::GuestFault;

    const OBJECTS: u32 = 0x004e_0300;
    const TAGS: u32 = 0x004e_3b44;
    const SETTINGS: u32 = 0x004e_034c;
    const HEADER: u32 = 0x0079_0000;
    const BODIES: u32 = 0x0079_1000;
    const TAG_TABLE: u32 = 0x0079_5000;
    const PROFILE_A: u32 = 0x0079_8000;
    const PROFILE_B: u32 = 0x0079_9000;
    const UNIT: u32 = 0x0079_2000;
    const WEAPONS: [u32; 2] = [0x0079_3000, 0x0079_4000];
    const DEFINITIONS: [u32; 2] = [0x0079_6000, 0x0079_7000];
    /// Object slots: the unit, then its two weapons.
    const UNIT_SLOT: u32 = 1;
    const WEAPON_SLOTS: [u32; 2] = [2, 3];
    const STATE_SET: u32 = 0x400;
    pub const BLOCKING: [u32; 9] = [0x1a, 0x1b, 0x16, 0x08, 0x12, 0x00, 0x01, 0x0a, 0x0b];

    /// The RAM copy as the Rust leaves' guest memory.
    pub struct Ram<'a>(pub &'a mut FlatMemory);

    impl Memory for Ram<'_> {
        fn read_bytes(&self, addr: u32, dst: &mut [u8], _: u32) -> Result<(), GuestFault> {
            let at = addr as usize;
            dst.copy_from_slice(&self.0.bytes[at..at + dst.len()]);
            Ok(())
        }

        fn write_bytes(&mut self, addr: u32, src: &[u8], _: u32) -> Result<(), GuestFault> {
            self.0.bytes[addr as usize..addr as usize + src.len()].copy_from_slice(src);
            Ok(())
        }
    }

    fn w32(mem: &mut FlatMemory, at: u32, v: u32) {
        put(mem, at, &v.to_le_bytes());
    }

    fn w16(mem: &mut FlatMemory, at: u32, v: u16) {
        put(mem, at, &v.to_le_bytes());
    }

    /// A deterministic spread.
    pub struct Lcg(pub u64);

    impl Lcg {
        pub fn next(&mut self, n: u32) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 33) as u32) % n
        }
    }

    /// The handle the unit is named by: a salt over its slot.
    pub fn unit_handle() -> u32 {
        0x1234_0000 | UNIT_SLOT
    }

    pub struct Case {
        pub previous: i16,
    }

    /// One random world: the unit's parent, state bits (`bit` forced on),
    /// hands, the weapons' triggers and definitions, and the stages.
    pub fn lay(mem: &mut FlatMemory, rng: &mut Lcg, bit: Option<u32>) -> Case {
        w32(mem, OBJECTS, HEADER);
        w32(mem, HEADER + 0x44, BODIES);
        w32(mem, TAGS, TAG_TABLE);
        w32(mem, SETTINGS, PROFILE_A);
        w32(mem, PROFILE_A + 0x134, PROFILE_B);
        w32(mem, PROFILE_B + 0xb8, [0u32, 1, 2, 4, 6][rng.next(5) as usize]);
        w32(mem, BODIES + UNIT_SLOT * 12 + 8, UNIT);
        for hand in 0..2 {
            w32(mem, BODIES + WEAPON_SLOTS[hand] * 12 + 8, WEAPONS[hand]);
            // The weapon's tag index is its hand: tag entry `hand`.
            w32(mem, WEAPONS[hand], hand as u32);
            w32(mem, TAG_TABLE + hand as u32 * 16 + 8, DEFINITIONS[hand]);
            let triggers = rng.next(4);
            w32(mem, DEFINITIONS[hand] + 0x2c0, triggers);
            w16(mem, DEFINITIONS[hand] + 0x1fe, [0u16, 1, 2, 3, 5][rng.next(5) as usize]);
            put(mem, DEFINITIONS[hand] + 0x12e, &[rng.next(2) as u8]);
            for t in 0..triggers {
                let state = [0i16, 0, 1, 3, 6, 7, -2][rng.next(7) as usize];
                w16(mem, WEAPONS[hand] + 0x224 + t * 16, state as u16);
            }
            // A record past the count is never read.
            w16(mem, WEAPONS[hand] + 0x224 + triggers * 16, 5);
        }
        w32(mem, UNIT + 0x14, if rng.next(5) == 0 { 0x1111_0009 } else { u32::MAX });
        w16(mem, UNIT + 0x346, STATE_SET as u16);
        let blocking = BLOCKING.iter().fold(0u32, |m, b| m | 1 << b);
        let mut word0 = rng.next(u32::MAX) & !blocking;
        if let Some(bit) = bit {
            word0 |= 1 << bit;
        }
        w32(mem, UNIT + STATE_SET + 4, word0);
        // Hands: a slot or none, each over weapon handles or none.
        let hand_byte = |rng: &mut Lcg| [0xffu8, 0, 1, 0][rng.next(4) as usize];
        put(mem, UNIT + 0x212, &[hand_byte(rng)]);
        put(mem, UNIT + 0x213, &[hand_byte(rng)]);
        for slot in 0..2u32 {
            let handle = match rng.next(4) {
                0 => u32::MAX,
                _ => 0x5678_0000 | WEAPON_SLOTS[slot as usize],
            };
            w32(mem, UNIT + 0x218 + slot * 4, handle);
        }
        Case {
            previous: rng.next(8) as i16 - 2,
        }
    }
}

#[test]
fn zoom_allowed_matches_lifted() {
    use engine::sim_seats::builder::{ZOOM_ALLOWED, zoom_permitted};
    use zoom_world::{BLOCKING, Lcg, Ram, lay, unit_handle};
    let Some(ram) = image_ram() else {
        eprintln!("SKIPPED zoom_allowed_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    let mut rng = Lcg(7);
    let mut allowed = 0;
    let cases = 600;
    for round in 0..cases {
        // Every third world forces one blocking state bit on.
        let bit = (round % 3 == 0).then(|| BLOCKING[round % 9]);
        let mut mem = ram.clone();
        lay(&mut mem, &mut rng, bit);
        let cpu = lifted_call(ZOOM_ALLOWED, &mut mem, &[], |cpu| cpu.gpr[0] = unit_handle());
        let want = zoom_permitted(&Ram(&mut mem), unit_handle()).unwrap();
        assert_eq!(cpu.gpr[0] as u8, u8::from(want), "round {round}");
        allowed += usize::from(want);
    }
    // Both answers come up.
    assert!(allowed > 20 && allowed < cases - 20, "{allowed} of {cases}");
}

#[test]
fn zoom_next_matches_lifted() {
    use engine::sim_seats::builder::{ZOOM_NEXT, next_zoom};
    use zoom_world::{Lcg, Ram, lay, unit_handle};
    let Some(ram) = image_ram() else {
        eprintln!("SKIPPED zoom_next_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    let mut rng = Lcg(11);
    let mut seen = std::collections::BTreeSet::new();
    for round in 0..1500 {
        let mut mem = ram.clone();
        let case = lay(&mut mem, &mut rng, None);
        let cpu = lifted_call(ZOOM_NEXT, &mut mem, &[], |cpu| {
            cpu.gpr[0] = unit_handle();
            // The caller's `ecx` is the zero-extended previous level.
            cpu.gpr[1] = u32::from(case.previous as u16);
        });
        let want = next_zoom(&Ram(&mut mem), unit_handle(), case.previous).unwrap();
        assert_eq!(cpu.gpr[0] as u16 as i16, want, "round {round}, previous {}", case.previous);
        seen.insert(want);
    }
    // The levels, the no-zoom answer and a step all came up.
    assert!(seen.contains(&-1) && seen.contains(&0) && seen.contains(&1), "{seen:?}");
}

#[test]
fn dialog_test_matches_lifted() {
    use engine::sim_seats::builder::{DIALOG_TEST, dialog_blocked};
    use sim_players::seats::dialog::sources;
    use zoom_world::{Lcg, Ram};
    let Some(ram) = image_ram() else {
        eprintln!("SKIPPED dialog_test_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    /// Mask records the blocks point at.
    const RECORDS: u32 = 0x007a_0000;
    let mut rng = Lcg(3);
    let mut blocked = 0;
    let mut cases = 0;
    for round in 0..400u32 {
        let mut mem = ram.clone();
        // Every block of the five controllers: two words, a record or none.
        let mut record = RECORDS;
        let mut blocks = Vec::new();
        for controller in 0..5 {
            blocks.extend(sources(controller));
        }
        blocks.sort_unstable();
        blocks.dedup();
        for &block in &blocks {
            // Mostly idle blocks, so the walk goes deep.
            let (a, b) = match rng.next(6) {
                0 => (1u32, 0u32),
                1 => (0, 1),
                2 => (3, 9),
                _ => (0, 0),
            };
            put(&mut mem, block + 8, &a.to_le_bytes());
            put(&mut mem, block + 0xc, &b.to_le_bytes());
            let pointer = if rng.next(5) == 0 {
                0
            } else {
                let mask = [0u16, 0xffff, 0x0001, 0x0002, 0x0010, 0x8000][rng.next(6) as usize];
                put(&mut mem, record + 8, &mask.to_le_bytes());
                record += 0x10;
                record - 0x10
            };
            put(&mut mem, block + 0x34, &pointer.to_le_bytes());
        }
        for index in [0u32, 1, 2, 3, 4, 5, 15, 16, 31, 32, u32::MAX] {
            let mut run = mem.clone();
            // `ret 4`: the index is the one stack word.
            let cpu = lifted_call(DIALOG_TEST, &mut run, &[index], |_| {});
            assert_eq!(cpu.gpr[4], STACK + 8, "ret 4");
            let want = dialog_blocked(&Ram(&mut run), index).unwrap();
            assert_eq!(cpu.gpr[0] as u8, u8::from(want), "round {round}, index {index}");
            blocked += usize::from(want);
            cases += 1;
        }
    }
    assert!(blocked > 100 && blocked < cases - 100, "{blocked} of {cases}");
}
