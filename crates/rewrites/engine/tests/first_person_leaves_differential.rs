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
//! - `pose_matrix_matches_lifted`, `pose_node_count_matches_lifted`,
//!   `pose_manager_valid_matches_lifted`, `pose_timer_restart_matches_lifted`:
//!   the pose's small leaves, `0x1416c0`, `0x1cbd30`, `0xb6780` and `0x1d9240`
//!   as `pose::identity_matrix`, `pose::node_count`, `pose::manager_valid`
//!   and `pose::restart_timer`. The pose as a whole (its palette fill and
//!   overlays, axes and reload frame) is `first_person_finish_matches_lifted`
//!   in `sim_tick_differential.rs`, with the pose's callees stubbed on both
//!   sides.
//!
//! Needs the user's XBE (`H2_XBE`, or `disc/default.xbe`); skipped without it.
#![cfg(feature = "differential")]

use engine::players_phases::pose;
use guest_layout::entry;
use guest_layout::memory::GuestMemory;
use guest_layout::testing::FakeGuest;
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

/// A guest with `mem`'s bytes, for the typed side.
fn guest_of(mem: &FlatMemory) -> FakeGuest {
    let mut g = FakeGuest::new();
    g.put(0, &mem.bytes);
    g
}

#[test]
fn pose_matrix_matches_lifted() {
    let Some(ram) = image_ram() else {
        eprintln!("SKIPPED pose_matrix_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    const OUT: u32 = 0x0078_2000;
    const VECTOR: u32 = 0x0078_2100;
    for vector in [[0u32, 0, 0], [0x3f80_0000, 0xc000_0000, 0x7fc0_0001], [0x8000_0000, 1, 0xffff_ffff]] {
        let mut mem = ram.clone();
        for (i, v) in vector.iter().enumerate() {
            put(&mut mem, VECTOR + 4 * i as u32, &v.to_le_bytes());
        }
        put(&mut mem, OUT, &[0xaa; 0x40]);
        let mut ours = guest_of(&mem);
        pose::identity_matrix(&mut ours, OUT, VECTOR).unwrap();
        lifted_call(0x0014_16c0, &mut mem, &[], |cpu| {
            cpu.gpr[0] = OUT;
            cpu.gpr[1] = VECTOR;
        });
        let at = OUT as usize;
        assert_eq!(ours.bytes(OUT, 0x40).unwrap(), mem.bytes[at..at + 0x40], "{vector:x?}");
    }
}

#[test]
fn pose_node_count_matches_lifted() {
    let Some(ram) = image_ram() else {
        eprintln!("SKIPPED pose_node_count_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    const TAGS: u32 = 0x0078_2000;
    const MANAGER: u32 = 0x0078_3000;
    const DATA: u32 = 0x0078_4000;
    for handle in [0u32, 1, 0x0003_0001, 0xffff_0001] {
        for count in [0u16, 7, 0x8001, 0xffff] {
            let mut mem = ram.clone();
            put(&mut mem, 0x004e_3b44, &TAGS.to_le_bytes());
            put(&mut mem, MANAGER + 0x68, &handle.to_le_bytes());
            put(&mut mem, TAGS + ((handle & 0xffff) << 4) + 8, &DATA.to_le_bytes());
            put(&mut mem, DATA + 0xc, &count.to_le_bytes());
            let ours = pose::node_count(&guest_of(&mem), MANAGER).unwrap();
            let cpu = lifted_call(0x001c_bd30, &mut mem, &[], |cpu| cpu.gpr[0] = MANAGER);
            // `ax` is the answer; the typed side widens it.
            assert_eq!(ours & 0xffff, cpu.gpr[0] & 0xffff, "handle {handle:#x}, count {count:#x}");
            assert_eq!(ours, i32::from(count as i16) as u32);
        }
    }
}

#[test]
fn pose_manager_valid_matches_lifted() {
    let Some(ram) = image_ram() else {
        eprintln!("SKIPPED pose_manager_valid_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    const MANAGER: u32 = 0x0078_3000;
    for graph in [u32::MAX, 5] {
        for channel in [u32::MAX, 3] {
            for word in [0xffffu16, 1] {
                let mut mem = ram.clone();
                put(&mut mem, MANAGER + 0x68, &graph.to_le_bytes());
                put(&mut mem, MANAGER, &channel.to_le_bytes());
                put(&mut mem, MANAGER + 6, &word.to_le_bytes());
                let ours = pose::manager_valid(&guest_of(&mem), MANAGER).unwrap();
                let cpu = lifted_call(0x000b_6780, &mut mem, &[], |cpu| cpu.gpr[0] = MANAGER);
                assert_eq!(u32::from(ours), cpu.gpr[0] & 0xff, "{graph:#x} {channel:#x} {word:#x}");
            }
        }
    }
}

#[test]
fn pose_timer_restart_matches_lifted() {
    let Some(ram) = image_ram() else {
        eprintln!("SKIPPED pose_timer_restart_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    let seconds = [0.0f32, -1.0, 0.0166, 0.5, 1.0, 2.5, 10.0, 1.0e30, f32::NAN];
    for rate in [1i16, 30, -30] {
        for old in old_timers() {
            for &s in &seconds {
                for forward in [false, true] {
                    let mut mem = ram.clone();
                    seed_clock(&mut mem, rate, 1.0 / 30.0);
                    put(&mut mem, TIMER, &old);
                    let mut ours = guest_of(&mem);
                    pose::restart_timer(&mut ours, TIMER, s.to_bits(), forward).unwrap();
                    lifted_call(0x001d_9240, &mut mem, &[s.to_bits()], |cpu| {
                        cpu.gpr[1] = TIMER;
                        cpu.gpr[3] = u32::from(forward);
                    });
                    let at = TIMER as usize;
                    assert_eq!(
                        ours.bytes(TIMER, 4).unwrap(),
                        mem.bytes[at..at + 4],
                        "old {old:?}, {s} s at {rate} Hz, forward {forward}"
                    );
                }
            }
        }
    }
}
