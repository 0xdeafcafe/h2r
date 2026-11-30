//! The first-person phase's typed leaves against their lifted bodies, each
//! on the IR interpreter over the image's RAM (docs/rewrites/sim-bridge/lifted-to-rust-map.md,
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
//! - `channel_event_matches_lifted`, `tag_event_matches_lifted` and
//!   `state_event_matches_lifted`: the slot events `0x166992`, `0x16e5e0` and
//!   `0x1776e0` ([`engine::players_phases::events`]) over seeded blocks,
//!   objects, tags and datum arrays. Each guest call they still make is
//!   stubbed on both sides (the stub answers from the case's seed); the call
//!   sequence (target, the registers the port sets, the stack words) and
//!   every byte of RAM below the dead stack must agree.
//! - `command_validator_matches_lifted`: the camera command validator
//!   `0x00172520` against [`sim_players::seats::command::validate`].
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


use std::sync::{Arc, Mutex};

use engine::players_phases::{events, pose};
use guest_layout::entry::{self, Cx, EntryFuture, GuestCall, Regs, Step};
use guest_layout::memory::FlatMemory as NativeMemory;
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

// The animation graph's clip resolution (`engine::graph_clips`) against
// `1daea0`, `1dafc0`, `1dd630` and `1cb3b0`. The guest's preload `1dd9d0`
// returns at once when `[510c20]` is 0, so the lifted side runs it whole; the
// Rust side's preload is the one guest call, answered by a stub that
// records it.
mod graph_clips {
    use super::*;
    use engine::graph_clips::{self as clips, PRELOAD};
    use guest_layout::memory::GuestMemory;
    use guest_layout::testing::FakeGuest;

    const TAGS: u32 = 0x0078_2000;
    /// Graph 0, graph 1 (tag ids 0 and 1), each with its elements and slots.
    const G0: u32 = 0x0078_3000;
    const G1: u32 = 0x0078_6000;
    const E0: u32 = 0x0078_4000;
    const E1: u32 = 0x0078_7000;
    const SLOTS: u32 = 0x0078_5000;
    const STREAMS: u32 = 0x0078_8000;
    const MANAGER: u32 = 0x0078_9000;
    const OUT: u32 = 0x0078_a000;

    /// An element: weight, alias, next variant.
    fn element(mem: &mut FlatMemory, base: u32, index: u32, weight: f32, alias: u16, next: u16) {
        let at = base + index * 0x6c;
        put(mem, at + 0x1c, &weight.to_le_bytes());
        put(mem, at + 0x30, &alias.to_le_bytes());
        put(mem, at + 0x32, &next.to_le_bytes());
    }

    /// The tag table, the two graphs, the manager, the streams, and the
    /// preload's switches off.
    fn world(ram: &FlatMemory, seeds: [u32; 2], manager_flags: u8) -> FlatMemory {
        let mut mem = ram.clone();
        put(&mut mem, 0x004e_3b44, &TAGS.to_le_bytes());
        put(&mut mem, TAGS + 8, &G0.to_le_bytes());
        put(&mut mem, TAGS + 0x10 + 8, &G1.to_le_bytes());
        for (graph, elements, count) in [(G0, E0, 2u32), (G1, E1, 0)] {
            put(&mut mem, graph + 0x30, &elements.to_le_bytes());
            put(&mut mem, graph + 0x4c, &count.to_le_bytes());
            put(&mut mem, graph + 0x50, &SLOTS.to_le_bytes());
        }
        // Slot 0 of graph 0 has graph 1 as its parent; slot 1 has none.
        put(&mut mem, SLOTS + 4, &1u32.to_le_bytes());
        put(&mut mem, SLOTS + 0x20 + 4, &u32::MAX.to_le_bytes());
        for base in [E0, E1] {
            // Half a chance, then a chain, an alias and a sure thing.
            element(&mut mem, base, 0, 0.5, 0xffff, 1);
            element(&mut mem, base, 1, 0.25, 0xffff, 2);
            element(&mut mem, base, 2, 1.0, 0xffff, 0xffff);
            element(&mut mem, base, 3, 2.0, 0, 0xffff);
            element(&mut mem, base, 4, f32::NAN, 2, 1);
        }
        put(&mut mem, 0x004e_7408, &STREAMS.to_le_bytes());
        put(&mut mem, STREAMS, &seeds[0].to_le_bytes());
        put(&mut mem, STREAMS + 4, &seeds[1].to_le_bytes());
        put(&mut mem, 0x0051_0c20, &[0, 0]);
        // The manager: its graph tag handle at `+0x68`, flags at `+0x6c`.
        put(&mut mem, MANAGER + 0x68, &0u32.to_le_bytes());
        put(&mut mem, MANAGER + 0x6c, &[manager_flags]);
        mem
    }

    fn fake(mem: &FlatMemory) -> FakeGuest {
        let mut guest = FakeGuest::new();
        guest.put(0, &mem.bytes);
        guest
    }

    fn clips_to_try() -> Vec<u32> {
        clips_in(&[0xffff, 0, 1, 5, 0xfffe])
    }

    /// The clips whose slots are in `slots`, element halves from none to past the array.
    fn clips_in(slots: &[u32]) -> Vec<u32> {
        let mut v = Vec::new();
        for element in [0xffffu32, 0, 1, 2, 3, 4, 7] {
            for &slot in slots {
                v.push(element << 16 | slot);
            }
        }
        v
    }

    #[test]
    fn element_of_matches_lifted() {
        let Some(ram) = image_ram() else {
            eprintln!("SKIPPED element_of_matches_lifted: no XBE (set H2_XBE)");
            return;
        };
        let mem = world(&ram, [1, 2], 0);
        let guest = fake(&mem);
        for clip in clips_to_try() {
            let mut lifted = mem.clone();
            let cpu = lifted_call(0x001d_aea0, &mut lifted, &[clip], |cpu| cpu.gpr[2] = G0);
            assert_eq!(cpu.gpr[4], STACK + 8, "ret 4");
            let ours = clips::element_of(&guest, G0, clip);
            match ours {
                Ok(e) => assert_eq!(cpu.gpr[0], e, "clip {clip:#010x}"),
                Err(f) => panic!("clip {clip:#010x}: lifted {:#x}, ours faulted at {:#x}", cpu.gpr[0], f.addr),
            }
        }
    }

    #[test]
    fn parent_graph_matches_lifted() {
        let Some(ram) = image_ram() else {
            eprintln!("SKIPPED parent_graph_matches_lifted: no XBE (set H2_XBE)");
            return;
        };
        let mem = world(&ram, [1, 2], 0);
        let guest = fake(&mem);
        for slot in [-1i32, 0, 1, 2, 5, 100] {
            let mut lifted = mem.clone();
            let cpu = lifted_call(0x001d_afc0, &mut lifted, &[], |cpu| {
                cpu.gpr[1] = slot as u32;
                cpu.gpr[2] = G0;
            });
            assert_eq!(cpu.gpr[0], clips::parent_graph(&guest, G0, slot).unwrap(), "slot {slot}");
        }
    }

    /// `1dd630(graph, out, clip, stream)` against `choose_variant`, over
    /// seeds, both streams and every clip.
    #[test]
    fn choose_variant_matches_lifted() {
        let Some(ram) = image_ram() else {
            eprintln!("SKIPPED choose_variant_matches_lifted: no XBE (set H2_XBE)");
            return;
        };
        let mut checked = 0;
        for seeds in [[0u32, 0], [1, 2], [0x1234_5678, 0x9abc_def0], [u32::MAX, 0x8000_0000]] {
            for stream in [false, true] {
                for clip in clips_in(&[0xffff, 0]) {
                    let mem = world(&ram, seeds, 0);
                    let mut lifted = mem.clone();
                    let cpu = lifted_call(0x001d_d630, &mut lifted, &[G0, OUT, clip, u32::from(stream)], |_| {});
                    assert_eq!(cpu.gpr[4], STACK + 0x14, "ret 0x10");
                    let want = lifted.read_u32(OUT).unwrap();
                    let run = entry::testing::run(
                        &move |cx| {
                            Box::pin(async move {
                                let r = clips::choose_variant(&cx, 0x40, G0, clip, stream).await?;
                                Ok(entry::Ret::new(r, 0))
                            })
                        },
                        fake(&mem),
                        entry::Regs { esp: STACK, ..Default::default() },
                        |call, _| {
                            assert_eq!(call.target, PRELOAD);
                            assert_eq!(call.edx, Some(G0));
                            entry::Regs::default()
                        },
                    );
                    let got = run.result.expect("ours returned").eax;
                    let why = format!("clip {clip:#010x} stream {stream} seeds {seeds:x?}");
                    assert_eq!(got, want, "{why}");
                    for at in [STREAMS, STREAMS + 4] {
                        assert_eq!(run.guest.u32(at).unwrap(), lifted.read_u32(at).unwrap(), "{why}: stream {at:#x}");
                    }
                    checked += 1;
                }
            }
        }
        assert!(checked >= 4 * 2 * 14, "{checked}");
    }

    /// `1cb3b0(edi manager, esi out; clip)` against `remap_clip`: the
    /// manager's two stream bits, an unloaded graph and a clip with nothing.
    #[test]
    fn remap_clip_matches_lifted() {
        let Some(ram) = image_ram() else {
            eprintln!("SKIPPED remap_clip_matches_lifted: no XBE (set H2_XBE)");
            return;
        };
        for flags in [0u8, 2, 3] {
            for handle_loaded in [true, false] {
                for clip in clips_in(&[0xffff, 0]) {
                    let mut mem = world(&ram, [0x0bad_f00d, 0x1357_9bdf], flags);
                    if !handle_loaded {
                        // Tag 5's entry is 0: no graph.
                        put(&mut mem, MANAGER + 0x68, &5u32.to_le_bytes());
                    }
                    let mut lifted = mem.clone();
                    let cpu = lifted_call(0x001c_b3b0, &mut lifted, &[clip], |cpu| {
                        cpu.gpr[6] = OUT;
                        cpu.gpr[7] = MANAGER;
                    });
                    assert_eq!(cpu.gpr[0], OUT, "returns the out pointer");
                    let want = lifted.read_u32(OUT).unwrap();
                    let run = entry::testing::run(
                        &move |cx| {
                            Box::pin(async move {
                                let r = clips::remap_clip(&cx, 0x40, MANAGER, clip).await?;
                                Ok(entry::Ret::new(r, 0))
                            })
                        },
                        fake(&mem),
                        entry::Regs { esp: STACK, ..Default::default() },
                        |call, _| {
                            assert_eq!(call.target, PRELOAD);
                            entry::Regs::default()
                        },
                    );
                    let got = run.result.expect("ours returned").eax;
                    let why = format!("clip {clip:#010x} flags {flags} loaded {handle_loaded}");
                    assert_eq!(got, want, "{why}");
                    for at in [STREAMS, STREAMS + 4] {
                        assert_eq!(run.guest.u32(at).unwrap(), lifted.read_u32(at).unwrap(), "{why}: stream {at:#x}");
                    }
                }
            }
        }
    }
}

// The event dispatcher `0x1c7450` and the first-person slot callback
// `0x166d50` (`0x166cd1`) against their lifted bodies. The lifted side
// intercepts the calls it makes outside the function: the callback `ebx`
// (a fake address; the Rust side answers the same call through the hook of
// `entry::testing::run`) and the sound start `0x189060`.
mod dispatcher {
    use super::*;
    use engine::animation_manager::dispatch_events;
    use engine::players_phases::slot::SOUND_START;
    use guest_layout::memory::GuestMemory;
    use guest_layout::testing::FakeGuest;

    const FAKE: u32 = 0x0600_0000;
    const OWNER: u32 = 0x0078_3000;
    const ELEMENT: u32 = 0x0078_5000;
    const T1: u32 = 0x0078_5100;
    const T2: u32 = 0x0078_5200;
    const T3: u32 = 0x0078_5300;
    const R2: u32 = 0x0078_4000;
    const R3: u32 = 0x0078_4800;

    /// `lifted_call` that hands each call the function makes to `hook`
    /// first: the hook answers one by popping its frame and setting `eip`
    /// to the continuation.
    fn lifted_hooked(
        entry: u32,
        mem: &mut FlatMemory,
        args: &[u32],
        setup: impl FnOnce(&mut Cpu),
        mut hook: impl FnMut(&mut Cpu, &mut FlatMemory, u32, u32),
    ) -> Cpu {
        let image = lifted::image::Image::get().expect("image");
        let mut code = image.original();
        code.prime(entry);
        put(mem, STACK, &EXIT.to_le_bytes());
        for (i, a) in args.iter().enumerate() {
            put(mem, STACK + 4 + 4 * i as u32, &a.to_le_bytes());
        }
        let mut cpu = Cpu { eip: entry, eflags: 0x2, mxcsr: 0x1f80, ..Default::default() };
        cpu.gpr[4] = STACK;
        cpu.x87.control = 0x027f;
        setup(&mut cpu);
        for _ in 0..2_000_000 {
            if cpu.eip == EXIT {
                return cpu;
            }
            match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{e}")) {
                Flow::Return { target } if target == EXIT => return cpu,
                Flow::Call { target, continuation } => hook(&mut cpu, mem, target, continuation),
                _ => {}
            }
        }
        panic!("{entry:#x} did not return");
    }

    fn word(mem: &FlatMemory, at: u32) -> u32 {
        mem.read_u32(at).unwrap()
    }

    fn fake(mem: &FlatMemory) -> FakeGuest {
        let mut guest = FakeGuest::new();
        guest.put(0, &mem.bytes);
        guest
    }

    /// The owner's two record tables, the element's three event tables.
    fn world(ram: &FlatMemory, flags: [u16; 3], values: [u32; 3]) -> FlatMemory {
        let mut mem = ram.clone();
        put(&mut mem, OWNER + 0x18, &R2.to_le_bytes());
        put(&mut mem, OWNER + 0x20, &R3.to_le_bytes());
        // Table 1: kinds and frames, one at the range's edge and one below it.
        let t1: [(i16, i16); 6] = [(0, 0), (1, 2), (2, 5), (17, 9), (-1, 3), (32, -2)];
        put(&mut mem, ELEMENT + 0x4c, &(t1.len() as u32).to_le_bytes());
        put(&mut mem, ELEMENT + 0x50, &T1.to_le_bytes());
        for (i, (kind, frame)) in t1.into_iter().enumerate() {
            put(&mut mem, T1 + 4 * i as u32, &kind.to_le_bytes());
            put(&mut mem, T1 + 4 * i as u32 + 2, &frame.to_le_bytes());
        }
        // Table 2: record indices, frames, a value word. Table 3: the same without a value.
        let t2: [(u16, i16, u32); 5] = [(0, 1, 0x11), (1, 4, 0x22), (0xffff, 5, 0x33), (2, 6, 0x44), (3, 0, 0x55)];
        put(&mut mem, ELEMENT + 0x54, &(t2.len() as u32).to_le_bytes());
        put(&mut mem, ELEMENT + 0x58, &T2.to_le_bytes());
        put(&mut mem, ELEMENT + 0x5c, &(t2.len() as u32).to_le_bytes());
        put(&mut mem, ELEMENT + 0x60, &T3.to_le_bytes());
        for (i, (index, frame, value)) in t2.into_iter().enumerate() {
            put(&mut mem, T2 + 8 * i as u32, &index.to_le_bytes());
            put(&mut mem, T2 + 8 * i as u32 + 2, &frame.to_le_bytes());
            put(&mut mem, T2 + 8 * i as u32 + 4, &value.to_le_bytes());
            put(&mut mem, T3 + 4 * i as u32, &index.to_le_bytes());
            put(&mut mem, T3 + 4 * i as u32 + 2, &frame.to_le_bytes());
        }
        for (table, flag) in [(R2, flags[0]), (R3, flags[1])] {
            for i in 0..4u32 {
                let value = if i == 2 { u32::MAX } else { values[(i % 3) as usize] };
                put(&mut mem, table + 12 * i + 4, &value.to_le_bytes());
                // Each record carries the flag set rotated by its index.
                put(&mut mem, table + 12 * i + 8, &(flag.rotate_left(i) | (flags[2] & 0xff)).to_le_bytes());
            }
        }
        mem
    }

    #[test]
    fn dispatcher_matches_lifted() {
        let Some(ram) = image_ram() else {
            eprintln!("SKIPPED dispatcher_matches_lifted: no XBE (set H2_XBE)");
            return;
        };
        let ranges: [(f32, f32); 7] =
            [(0.0, 10.0), (10.0, 0.0), (2.0, 2.0), (-1.5, 4.5), (4.5, -1.5), (f32::NAN, 5.0), (1.0, f32::NAN)];
        let playbacks = [0u32, 0x80, 0x100, 0x200, 0x2000, 0x1000, 0x3000, 0x3380, 0x2100];
        let mut checked = 0;
        for flags in [[0u16, 0, 0], [0x2, 0x4, 0], [0x10, 0x20, 0], [0x30, 0x16, 0x4], [0x1, 0x8, 0x2]] {
            for values in [[1u32, 2, 3], [0xffff_ffff, 5, 6]] {
                for &(start, end) in &ranges {
                    for &playback in &playbacks {
                        for callback in [FAKE, 0] {
                            let mem = world(&ram, flags, values);
                            let why = format!(
                                "flags {flags:x?} values {values:x?} range {start}..{end} playback {playback:#x} callback {callback:#x}"
                            );
                            let mut want_log: Vec<[u32; 7]> = Vec::new();
                            let mut lifted = mem.clone();
                            let cpu = lifted_hooked(
                                0x001c_7450,
                                &mut lifted,
                                &[OWNER, ELEMENT, playback, start.to_bits(), end.to_bits(), 0xc0de],
                                |cpu| cpu.gpr[3] = callback,
                                |cpu, mem, target, continuation| {
                                    if target != FAKE {
                                        return;
                                    }
                                    let sp = cpu.gpr[4];
                                    let a = |i: u32| word(mem, sp + 4 + 4 * i);
                                    let event = a(2);
                                    want_log.push([
                                        a(0),
                                        a(1),
                                        word(mem, event),
                                        word(mem, event + 4),
                                        word(mem, event + 8),
                                        word(mem, event + 0xc),
                                        word(mem, event + 0x10),
                                    ]);
                                    cpu.gpr[4] = sp + 4 + 12;
                                    cpu.eip = continuation;
                                },
                            );
                            assert_eq!(cpu.gpr[4], STACK + 0x1c, "ret 0x18: {why}");
                            let mut got_log: Vec<[u32; 7]> = Vec::new();
                            let run = entry::testing::run(
                                &move |cx| {
                                    Box::pin(async move {
                                        let r = dispatch_events(
                                            &cx,
                                            0x40,
                                            callback,
                                            OWNER,
                                            ELEMENT,
                                            playback,
                                            start.to_bits(),
                                            end.to_bits(),
                                            0xc0de,
                                        )
                                        .await?;
                                        Ok(entry::Ret::new(u32::from(r), 0))
                                    })
                                },
                                fake(&mem),
                                entry::Regs { esp: STACK, ..Default::default() },
                                |call, g| {
                                    assert_eq!(call.target, FAKE, "{why}");
                                    assert_eq!(call.ebx, Some(FAKE));
                                    let a = |i: usize| call.args[i];
                                    let event = a(2);
                                    got_log.push([
                                        a(0),
                                        a(1),
                                        g.u32(event).unwrap(),
                                        g.u32(event + 4).unwrap(),
                                        g.u32(event + 8).unwrap(),
                                        g.u32(event + 0xc).unwrap(),
                                        g.u32(event + 0x10).unwrap(),
                                    ]);
                                    entry::Regs::default()
                                },
                            );
                            let mask = run.result.expect("ours returned").eax;
                            assert_eq!(mask, cpu.gpr[0] & 0xffff, "mask: {why}");
                            assert_eq!(got_log, want_log, "events: {why}");
                            checked += 1;
                        }
                    }
                }
            }
        }
        assert!(checked >= 1200, "{checked}");
    }

    /// `166d50(user, frame, event)` (slot 0) and `166d62` (slot 1) against
    /// `slot::event_callback`: the kind and sound gates, the camera mode and
    /// the event's flag, and the sound start's registers and arguments.
    #[test]
    fn slot_callback_matches_lifted() {
        use engine::players_phases::{finish::CALLBACKS, slot::event_callback};

        let Some(ram) = image_ram() else {
            eprintln!("SKIPPED slot_callback_matches_lifted: no XBE (set H2_XBE)");
            return;
        };
        const BLOCKS: u32 = 0x0079_0000;
        const EVENT: u32 = 0x0078_a000;
        const POSITION: u32 = 0x0078_b000;
        const ORIENTATION: u32 = 0x0078_b100;
        const HANDLE: u32 = 0x1234_5678;
        let mut checked = 0;
        for user in [0u32, 1, 3] {
            for (slot, &callback) in CALLBACKS.iter().enumerate() {
                for kind in [0u16, 1, 2] {
                    for sound in [u32::MAX, 0x0a0b_0c0d] {
                        for flags in [0u32, 8, 7] {
                            // The camera: a first-person kind that is not blended (mode 0), or another (mode 3).
                            for other in [false, true] {
                                let mut mem = ram.clone();
                                put(&mut mem, 0x004e_9bc8, &BLOCKS.to_le_bytes());
                                let camera = 0x004e_8c44 + user * 0x140;
                                let director = if other { 0x0016_c840u32 } else { 0x0023_c110 };
                                put(&mut mem, camera + 0xc, &director.to_le_bytes());
                                // The first-person kind's float equals `[45dbd8]`.
                                let same = word(&mem, 0x0045_dbd8);
                                put(&mut mem, camera + 4, &same.to_le_bytes());
                                put(&mut mem, 0x0046_87a8, &POSITION.to_le_bytes());
                                put(&mut mem, 0x0046_8788, &ORIENTATION.to_le_bytes());
                                let s = BLOCKS + user * 0x20cc + 0xc + slot as u32 * 0x1010;
                                put(&mut mem, s + 4, &0x0400_0abcu32.to_le_bytes());
                                put(&mut mem, s + 0x84, &0xdead_beefu32.to_le_bytes());
                                put(&mut mem, s + 0x1008, &u32::MAX.to_le_bytes());
                                put(&mut mem, s + 0x100c, &[0xaa, 0xbb]);
                                put(&mut mem, EVENT, &kind.to_le_bytes());
                                put(&mut mem, EVENT + 4, &sound.to_le_bytes());
                                put(&mut mem, EVENT + 0xc, &flags.to_le_bytes());
                                let why = format!(
                                    "user {user} slot {slot} kind {kind} sound {sound:#x} flags {flags} other camera {other}"
                                );
                                let mut want_calls: Vec<[u32; 6]> = Vec::new();
                                let mut lifted = mem.clone();
                                lifted_hooked(
                                    callback,
                                    &mut lifted,
                                    &[user, 0x3f00_0000, EVENT],
                                    |_| {},
                                    |cpu, mem, target, continuation| {
                                        if target != SOUND_START {
                                            return;
                                        }
                                        let sp = cpu.gpr[4];
                                        let a = |i: u32| word(mem, sp + 4 + 4 * i);
                                        want_calls.push([cpu.gpr[0], cpu.gpr[1], cpu.gpr[3], a(0), a(1), a(2)]);
                                        cpu.gpr[0] = HANDLE;
                                        cpu.gpr[4] = sp + 4 + 12;
                                        cpu.eip = continuation;
                                    },
                                );
                                let mut got_calls: Vec<[u32; 6]> = Vec::new();
                                let run = entry::testing::run(
                                    &move |cx| {
                                        Box::pin(async move {
                                            event_callback(&cx, 0x40, slot as u32, user, EVENT).await?;
                                            Ok(entry::Ret::new(0, 0))
                                        })
                                    },
                                    fake(&mem),
                                    entry::Regs { esp: STACK, ..Default::default() },
                                    |call, _| {
                                        assert_eq!(call.target, SOUND_START, "{why}");
                                        got_calls.push([
                                            call.eax.unwrap(),
                                            call.ecx.unwrap(),
                                            call.ebx.unwrap(),
                                            call.args[0],
                                            call.args[1],
                                            call.args[2],
                                        ]);
                                        entry::Regs { eax: HANDLE, ..Default::default() }
                                    },
                                );
                                run.result.expect("ours returned");
                                assert_eq!(got_calls, want_calls, "sound start: {why}");
                                for at in [s + 0x1008, s + 0x100c] {
                                    assert_eq!(run.guest.u32(at).unwrap(), word(&lifted, at), "{at:#x}: {why}");
                                }
                                checked += 1;
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(checked, 3 * 2 * 3 * 2 * 3 * 2);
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
            let next = if k < 4 {
                let skip = r.next() % 2;
                r.pick(&[u32::MAX, 0x8000_0000 | (k + 1 + skip)])
            } else {
                u32::MAX
            };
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
/// `0x172520(eax = command)` against [`sim_players::seats::command::validate`]:
/// the `0xac`-byte command after the validator, over a valid command and
/// single and combined faults in every checked field.
#[test]
fn command_validator_matches_lifted() {
    use guest_layout::memory::FlatMemory;
    use sim_players::seats::command;

    let Some(ram) = image_ram() else {
        eprintln!("SKIPPED command_validator_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    const COMMAND: u32 = 0x0078_2000;
    let f = f32::to_bits;
    let nan = f32::NAN.to_bits();
    let inf = f32::INFINITY.to_bits();
    // `(offset, bits)` faults applied to a valid command.
    let faults: &[&[(u32, u32)]] = &[
        &[],
        &[(0x0, 0)],
        &[(0x0, 0xffff_fffe)],
        &[(0x2c, f(2.0))],
        &[(0x2c, nan)],
        &[(0x38, f(1.0)), (0x40, 0)],
        &[(0x34, f(0.5))],
        &[(0x4, f(1.0e30))],
        &[(0x8, f(-1.0e30))],
        &[(0xc, nan)],
        &[(0x10, inf)],
        &[(0x14, f(1.0e9))],
        &[(0x18, f(-1.0e9))],
        &[(0x44, inf)],
        &[(0x48, nan)],
        &[(0x24, f(-1.0))],
        &[(0x24, f(1.0e9))],
        &[(0x24, nan)],
        &[(0x28, f(-5.0))],
        &[(0x28, f(1.0e9))],
        &[(0x28, nan)],
        &[(0x88, f(-1.0))],
        &[(0x88, nan)],
        &[(0x88, f(1.0e9))],
        &[(0x4, f(1.0e30)), (0x28, f(1.0e9)), (0x24, f(-1.0))],
        &[(0x2c, nan), (0x44, inf), (0x14, nan), (0x30, 0xdead_beef)],
        &[(0x2c, f(3.0)), (0x88, nan)],
    ];
    for (n, fault) in faults.iter().enumerate() {
        let mut mem = ram.clone();
        let mut command = [0u32; 0x2b];
        command[0] = 1;
        command[0x2c / 4] = f(1.0);
        command[0x38 / 4 + 2] = f(1.0);
        command[0x24 / 4] = f(1.0);
        command[0x28 / 4] = f(1.0);
        command[0x88 / 4] = f(0.5);
        for &(offset, bits) in *fault {
            command[offset as usize / 4] = bits;
        }
        for (i, word) in command.iter().enumerate() {
            put(&mut mem, COMMAND + 4 * i as u32, &word.to_le_bytes());
        }
        let mut native = FlatMemory {
            base: 0,
            bytes: mem.bytes.clone(),
        };
        command::validate(&mut native, COMMAND).unwrap();
        lifted_call(command::VALIDATE, &mut mem, &[], |cpu| cpu.gpr[0] = COMMAND);
        let at = COMMAND as usize;
        let len = command::BYTES as usize;
        assert_eq!(
            native.bytes[at..at + len],
            mem.bytes[at..at + len],
            "fault set {n}: {fault:x?}"
        );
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

/// `0xb9dd0(eax = object; esi = out)` against
/// `engine::sim_seats::aim::object_position`.
mod object_position {
    use super::zoom_world::{Lcg, Ram};
    use super::*;
    use runtime::CpuAbi;

    const OBJECTS: u32 = 0x004e_0300;
    const HEADER: u32 = 0x0079_0000;
    const BODIES: u32 = 0x0079_1000;
    const CHILD: u32 = 0x0079_2000;
    const PARENT: u32 = 0x0079_3000;
    const OUT: u32 = 0x0079_8000;
    const CHILD_HANDLE: u32 = 0x4321_0001;
    const PARENT_HANDLE: u32 = 0x4321_0002;

    fn w32(mem: &mut FlatMemory, at: u32, v: u32) {
        put(mem, at, &v.to_le_bytes());
    }

    #[test]
    fn object_position_matches_lifted() {
        let Some(ram) = image_ram() else {
            eprintln!("SKIPPED object_position_matches_lifted: no XBE (set H2_XBE)");
            return;
        };
        let floats = [0.0f32, 1.0, -1.0, 2.5, -0.375, 100.0, 1e-3, 3.0e7];
        let mut rng = Lcg(5);
        let mut attached = 0;
        for round in 0..800 {
            let mut mem = ram.clone();
            w32(&mut mem, OBJECTS, HEADER);
            w32(&mut mem, HEADER + 0x44, BODIES);
            w32(&mut mem, BODIES + 12 + 8, CHILD);
            w32(&mut mem, BODIES + 24 + 8, PARENT);
            let has_parent = rng.next(4) != 0;
            w32(&mut mem, CHILD + 0x14, if has_parent { PARENT_HANDLE } else { u32::MAX });
            let node = rng.next(3) as u8;
            put(&mut mem, CHILD + 0x18, &[node]);
            for i in 0..3 {
                w32(&mut mem, CHILD + 0x64 + i * 4, floats[rng.next(8) as usize].to_bits());
            }
            let offset = [0i16, 0x40, -0x20, 0x100][rng.next(4) as usize];
            put(&mut mem, PARENT + 0x116, &offset.to_le_bytes());
            let matrix = (PARENT + u32::from(node) * 0x34).wrapping_add(offset as i32 as u32);
            for i in 0..13 {
                // Word 0 is the scale: one half the time.
                let value = if i == 0 && rng.next(2) == 0 {
                    1.0
                } else {
                    floats[rng.next(8) as usize]
                };
                w32(&mut mem, matrix + i * 4, value.to_bits());
            }
            let mut lifted = mem.clone();
            let cpu = lifted_call(0xb9dd0, &mut lifted, &[], |cpu| {
                cpu.gpr[0] = CHILD_HANDLE;
                cpu.gpr[6] = OUT;
            });
            let mut native = mem.clone();
            let mut c = CpuAbi { eax: CHILD_HANDLE, esi: OUT, mxcsr: 0x1f80, ..Default::default() };
            engine::sim_seats::aim::object_position(&mut c, &mut Ram(&mut native)).unwrap();
            assert_eq!(
                lifted.bytes[OUT as usize..OUT as usize + 12],
                native.bytes[OUT as usize..OUT as usize + 12],
                "round {round}"
            );
            assert_eq!(cpu.gpr[0], c.eax, "eax, round {round}");
            assert_eq!(cpu.gpr[1], c.ecx, "ecx, round {round}");
            assert_eq!(cpu.gpr[2], c.edx, "edx, round {round}");
            attached += usize::from(has_parent);
        }
        assert!(attached > 100 && attached < 750, "{attached}");
    }
}

// The spawn gate `15dd40` (with `158a50`, `15db30`, `15b2f0` and the entity
// mark `a7840`) against `engine::players_seam::spawn::judge`. The lifted side
// runs whole: the death event `19eb90` returns at once on a client (machine
// 4), and no entity is replicated (every slot's entity is -1), so the mark
// reaches nothing. The pass on a host leaves out the event ticks.
mod spawn_gate {
    use super::*;
    use engine::players_seam::spawn::{self, Globals};
    use sim_players::Player;

    const GAME: u32 = 0x0078_2000;
    const ENGINE: u32 = 0x0078_3000;
    const PLAYERS_HEADER: u32 = 0x0078_4000;
    const DATA: u32 = 0x0078_5000;
    const USERS: u32 = 0x0055_e4d0;

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self, n: u32) -> u32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as u32) % n
        }
    }

    fn word(mem: &mut FlatMemory, at: u32, v: u32) {
        put(mem, at, &v.to_le_bytes());
    }

    fn world(ram: &FlatMemory, g: &Globals, slot: u32, p: &Player) -> FlatMemory {
        let mut mem = ram.clone();
        word(&mut mem, 0x004e_9ae8, GAME);
        word(&mut mem, 0x004e_6948, ENGINE);
        word(&mut mem, 0x004e_8c24, PLAYERS_HEADER);
        word(&mut mem, PLAYERS_HEADER + 0x44, DATA);
        word(&mut mem, TIME, TIMER);
        word(&mut mem, GAME + 0xc14, 0);
        word(&mut mem, USERS, 1);
        put(&mut mem, GAME + 0x6c, &g.mapped.to_le_bytes());
        word(&mut mem, GAME + 0xc04, g.flag);
        word(&mut mem, GAME + 0x70, g.since);
        for i in 0..16 {
            word(&mut mem, GAME + 0x2c + 4 * i, u32::MAX);
        }
        put(&mut mem, ENGINE + 0xc, &[g.machine]);
        word(&mut mem, ENGINE + 0x1b8, g.lives as u32);
        put(&mut mem, TIMER + 2, &(g.rate as i16).to_le_bytes());
        word(&mut mem, TIMER + 8, g.tick);
        put(&mut mem, DATA + slot * 0x21c, &p.bytes);
        mem
    }

    fn read(mem: &FlatMemory, at: u32) -> u32 {
        u32::from_le_bytes(mem.bytes[at as usize..][..4].try_into().unwrap())
    }

    #[test]
    fn spawn_gate_matches_lifted() {
        let Some(ram) = image_ram() else {
            eprintln!("SKIPPED spawn_gate_matches_lifted: no XBE (set H2_XBE)");
            return;
        };
        let mut rng = Lcg(11);
        let (mut yes, mut no, mut counted) = (0, 0, 0);
        for round in 0..3000u32 {
            let slot = rng.next(4);
            let machine = [4u8, 0, 5][rng.next(3) as usize];
            let rate = [30i32, 1, 15][rng.next(3) as usize];
            let g = Globals {
                machine,
                mapped: [1u16, 1, 1, 0][rng.next(4) as usize],
                flag: rng.next(2),
                since: 1000,
                lives: [0, 3, -1][rng.next(3) as usize],
                rate,
                tick: 1000 + [0u32, 2, 4, 9, 33, 37, 70][rng.next(7) as usize] + slot * 32 * rng.next(2),
            };
            let mut p = Player::default();
            p.set_u16(2, [1u16, 1, 1, 3, 0, 0x4001][rng.next(6) as usize]);
            p.set_u8(0xc0, [0u8, 1, 0xff][rng.next(3) as usize]);
            p.set_u32(0x2c, [u32::MAX, u32::MAX, 0x0001_0002][rng.next(3) as usize]);
            p.set_u16(0x1ac, rng.next(2) as u16);
            let timer = [-1i32, 0, 1, 2, rate, rate * 2, rate * 3, rate * 3 + 1, 100][rng.next(9) as usize];
            p.set_u32(0x164, timer as u32);
            // The host pass cannot take the event ticks.
            if machine != 4 && timer > 0 && spawn::death_kind(timer, rate).is_some() {
                continue;
            }
            let mut mem = world(&ram, &g, slot, &p);
            // The gate takes the handle in `eax`; its salt is not looked at.
            let raw = 0x4242_0000 | slot;
            let cpu = lifted_call(0x0015_dd40, &mut mem, &[], |cpu| cpu.gpr[0] = raw);
            let want = spawn::judge(&p, &g, slot).expect("a non-zero rate");
            assert_eq!(cpu.gpr[0] as u8, u8::from(want.ready), "round {round}: {g:?} {timer}");
            let at = DATA + slot * 0x21c;
            let (t, f) = (read(&mem, at + 0x164), read(&mem, at + 0x170));
            match want.counted {
                Some((left, fade)) => assert_eq!((t, f), (left as u32, fade), "round {round}"),
                None => assert_eq!((t, f), (timer as u32, 0), "round {round}"),
            }
            counted += usize::from(want.counted.is_some());
            if want.ready {
                yes += 1;
            } else {
                no += 1;
            }
        }
        assert!(yes > 50 && no > 50 && counted > 50, "{yes} {no} {counted}");
    }
}

mod callswap {
    use super::*;
    use guest_layout::memory::GuestMemory;
    use guest_layout::testing::FakeGuest;

    /// One intercepted call: its target, the registers (the port sets only
    /// some) and its stack words.
    #[derive(Clone, Debug)]
    pub struct Probe {
        pub target: u32,
        pub regs: [Option<u32>; 8],
        pub args: Vec<u32>,
    }

    impl Probe {
        pub fn reg(&self, i: usize) -> u32 {
            self.regs[i].unwrap_or_else(|| panic!("{:#x}: register {i} is not set", self.target))
        }
    }

    /// What an intercepted callee does: `eax`, and bytes it writes.
    pub struct Reply {
        pub eax: u32,
        pub writes: Vec<(u32, Vec<u8>)>,
    }

    impl Reply {
        pub fn eax(eax: u32) -> Self {
            Reply { eax, writes: Vec::new() }
        }
    }

    /// The lifted function at `entry_at` on a copy of `ram`: the stack
    /// `[EXIT, args...]`, the registers `regs` as `(index, value)`; each call
    /// to a target of `stubs` (its stack words) is answered by `answer`.
    pub fn lifted(
        entry_at: u32,
        ram: &FlatMemory,
        args: &[u32],
        regs: &[(usize, u32)],
        stubs: &[(u32, usize)],
        answer: &dyn Fn(&Probe) -> Reply,
    ) -> (Cpu, FlatMemory, Vec<Probe>) {
        let image = lifted::image::Image::get().expect("image");
        let mut code = image.original();
        code.prime(entry_at);
        let mut mem = ram.clone();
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
                Flow::Return { target } if target == EXIT => return (cpu, mem, seen),
                Flow::Call { target, continuation } => {
                    if let Some(&(_, pops)) = stubs.iter().find(|(t, _)| *t == target) {
                        let sp = cpu.gpr[4];
                        let words = (0..pops as u32).map(|n| mem.read_u32(sp + 4 + 4 * n).unwrap()).collect();
                        let probe = Probe { target, regs: [0, 1, 2, 3, 4, 5, 6, 7].map(|i| Some(cpu.gpr[i])), args: words };
                        let reply = answer(&probe);
                        for (at, bytes) in &reply.writes {
                            put(&mut mem, *at, bytes);
                        }
                        cpu.gpr[0] = reply.eax;
                        cpu.gpr[4] = sp + 4 + 4 * pops as u32;
                        cpu.eip = continuation;
                        seen.push(probe);
                    }
                }
                _ => {}
            }
        }
        panic!("{entry_at:#x} did not return");
    }

    /// The port `f` entered with `esp` on a copy of `ram`, its guest calls
    /// answered by `answer`.
    pub fn native(
        ram: &FlatMemory,
        esp: u32,
        f: &entry::EntryFn,
        answer: &dyn Fn(&Probe) -> Reply,
    ) -> (entry::testing::Run, Vec<Probe>) {
        let mut guest = FakeGuest::new();
        guest.put(0, &ram.bytes);
        let mut seen = Vec::new();
        let run = entry::testing::run(f, guest, Regs { esp, ..Default::default() }, |call, g| {
            let probe = Probe {
                target: call.target,
                regs: [call.eax, call.ecx, call.edx, call.ebx, None, None, call.esi, call.edi],
                args: call.args.clone(),
            };
            let reply = answer(&probe);
            for (at, bytes) in &reply.writes {
                g.write(*at, bytes).expect("the stub's write");
            }
            seen.push(probe);
            Regs { eax: reply.eax, ..Default::default() }
        });
        (run, seen)
    }

    /// The two runs agree: the calls and every byte below the dead stack.
    pub fn agree(why: &str, lifted: (&[Probe], &FlatMemory), native: (&[Probe], &FakeGuest)) {
        let (seen, mem) = lifted;
        let (calls, guest) = native;
        let targets: Vec<u32> = seen.iter().map(|p| p.target).collect();
        let rust: Vec<u32> = calls.iter().map(|p| p.target).collect();
        assert_eq!(targets, rust, "{why}: the calls");
        for (l, r) in seen.iter().zip(calls) {
            assert_eq!(l.args, r.args, "{why}: {:#x}'s stack words", l.target);
            for i in 0..8 {
                if let Some(v) = r.regs[i] {
                    // `1236f0` reads `cl` only.
                    let mask = if l.target == 0x0012_36f0 && i == 1 { 0xff } else { u32::MAX };
                    assert_eq!(l.regs[i].unwrap() & mask, v & mask, "{why}: {:#x} register {i}", l.target);
                }
            }
        }
        let end = STACK as usize - 0x1000;
        let ours = guest.bytes(0, end).expect("RAM");
        let different = mem.bytes[..end].iter().zip(&ours).position(|(x, y)| x != y);
        assert_eq!(different.map(|i| format!("{i:#x}")), None, "{why}: RAM differs");
    }
}

// `1dd560`, `1dbc80` and `1db170`.
mod graph_lookup {
    use super::callswap::*;
    use super::events_world::{Xs, w32};
    use super::*;
    use engine::animation_manager::{Block, Lookup, find_record, lookup_graph_clip};
    use engine::graph_clips::PRELOAD;
    use guest_layout::testing::FakeGuest;

    const REQUEST: u32 = 0x0012_36f0;
    const ANY: u32 = 0x0300_00d9;
    const TAGS: u32 = 0x0078_2000;
    /// Graph 0 (the one searched) and graph 1 (a slot's parent): the graph,
    /// its arena of blocks and records, and its resources.
    const G: [u32; 2] = [0x0078_3000, 0x0079_0000];
    const ARENA: [u32; 2] = [0x0078_4000, 0x0079_1000];
    const RES: [u32; 2] = [0x0078_a000, 0x0079_a000];
    const SLOTS: u32 = 0x0078_b000;
    const OUT: u32 = 0x0078_c000;
    const MODES: [u32; 3] = [ANY, 0x0700_0001, 0x0700_0101];
    const CLASSES: [u32; 3] = [ANY, 0x0400_054b, 0x0400_0555];
    const TYPES: [u32; 3] = [ANY, 0x0b00_0100, 0x0b00_0200];
    const CLIPS: [u32; 3] = [0x0b00_0001, 0x0b00_0002, 0x0b00_0003];

    /// A random sorted subset of `names`.
    fn subset(r: &mut Xs, names: &[u32; 3]) -> Vec<u32> {
        let mask = r.next() % 8;
        names.iter().enumerate().filter(|(i, _)| mask >> i & 1 != 0).map(|(_, &n)| n).collect()
    }

    /// One graph: modes, their classes, their weapon types, each type's two
    /// clip blocks and resource list. The records of a block are consecutive.
    fn graph(b: &mut [u8], r: &mut Xs, n: usize) {
        let g = G[n];
        let mut at = ARENA[n];
        let mut alloc = |bytes: u32| {
            let here = at;
            at += bytes;
            here
        };
        w32(b, g + 0xb0, RES[n]);
        for i in 0..8u32 {
            b[(RES[n] + 0x14 * i + 0x10) as usize] = r.pick(&[0, 1, 1]);
        }
        let modes = subset(r, &MODES);
        let records = alloc(0x14 * 3);
        w32(b, g + 0x34, modes.len() as u32);
        w32(b, g + 0x38, records);
        for (i, mode) in modes.iter().enumerate() {
            let m = records + 0x14 * i as u32;
            w32(b, m, *mode);
            let classes = subset(r, &CLASSES);
            let class_records = alloc(0x14 * 3);
            w32(b, m + 4, classes.len() as u32);
            w32(b, m + 8, class_records);
            for (j, class) in classes.iter().enumerate() {
                let c = class_records + 0x14 * j as u32;
                w32(b, c, *class);
                let types = subset(r, &TYPES);
                let type_records = alloc(0x34 * 3);
                w32(b, c + 4, types.len() as u32);
                w32(b, c + 8, type_records);
                for (k, kind) in types.iter().enumerate() {
                    let t = type_records + 0x34 * k as u32;
                    w32(b, t, *kind);
                    // The action block at `+4`, the overlay block at `+0xc`.
                    for block in [t + 4, t + 0xc] {
                        let clips = subset(r, &CLIPS);
                        let clip_records = alloc(8 * 3);
                        w32(b, block, clips.len() as u32);
                        w32(b, block + 4, clip_records);
                        for (m2, clip) in clips.iter().enumerate() {
                            let rec = clip_records + 8 * m2 as u32;
                            w32(b, rec, *clip);
                            let element = r.pick(&[0xffffu32, 0, 1, 2]);
                            w32(b, rec + 4, element << 16 | 0xffff);
                        }
                    }
                    let list = alloc(4 * 3);
                    let count = r.next() % 4;
                    w32(b, t + 0x24, count);
                    w32(b, t + 0x28, list);
                    for e in 0..count {
                        w32(b, list + 4 * e, r.next() % 8);
                    }
                }
            }
        }
    }

    fn world(ram: &FlatMemory, r: &mut Xs) -> FlatMemory {
        let mut mem = ram.clone();
        let b = &mut mem.bytes;
        w32(b, 0x004e_3b44, TAGS);
        for i in 0..2u32 {
            w32(b, TAGS + 8 + 16 * i, G[i as usize]);
        }
        let slots = r.next() % 3;
        w32(b, G[0] + 0x4c, slots);
        w32(b, G[0] + 0x50, SLOTS);
        for i in 0..2u32 {
            w32(b, SLOTS + 0x20 * i + 4, r.pick(&[0u32, 1, u32::MAX]));
        }
        graph(b, r, 0);
        graph(b, r, 1);
        mem
    }

    fn quiet(p: &Probe) -> Reply {
        assert!(matches!(p.target, PRELOAD | REQUEST), "{:#x}", p.target);
        Reply::eax(0)
    }

    #[test]
    fn find_record_matches_lifted() {
        let Some(ram) = image_ram() else {
            eprintln!("SKIPPED find_record_matches_lifted: no XBE (set H2_XBE)");
            return;
        };
        const BLOCK: u32 = 0x0078_2000;
        const RECORDS: u32 = 0x0078_2100;
        let mut r = Xs(0x2468_ace1);
        let keys = [ANY, 0x0700_0001, 0x0700_0101, 0, 5, u32::MAX, 0x8000_0000, 0x7fff_ffff];
        for case in 0..600 {
            let mut mem = ram.clone();
            let count = r.next() % 7;
            let stride = r.pick(&[8u32, 0x14, 0x34]);
            w32(&mut mem.bytes, BLOCK, count);
            w32(&mut mem.bytes, BLOCK + 4, RECORDS);
            let mut names: Vec<u32> = (0..count).map(|_| r.pick(&keys)).collect();
            if r.next() % 2 == 0 {
                names.sort_by_key(|&n| n as i32);
            }
            for (i, n) in names.iter().enumerate() {
                w32(&mut mem.bytes, RECORDS + stride * i as u32, *n);
            }
            let key = r.pick(&keys);
            let mut lifted_mem = mem.clone();
            let cpu = lifted_call(0x001d_d560, &mut lifted_mem, &[BLOCK, key, stride], |_| {});
            assert_eq!(cpu.gpr[4], STACK + 0x10, "ret 0xc");
            let mut guest = FakeGuest::new();
            guest.put(0, &mem.bytes);
            let got = find_record(&guest, BLOCK, key, stride).expect("ours");
            assert_eq!(got, cpu.gpr[0], "case {case}: {names:x?} key {key:#x} stride {stride:#x}");
        }
    }

    #[test]
    fn lookup_graph_clip_matches_lifted() {
        let Some(ram) = image_ram() else {
            eprintln!("SKIPPED lookup_graph_clip_matches_lifted: no XBE (set H2_XBE)");
            return;
        };
        let mut r = Xs(0x1357_9bdf);
        let (mut found, mut preloads, mut requests) = (0, 0, 0);
        for case in 0..900 {
            let mem = world(&ram, &mut r);
            let (block, entry_at) =
                if r.next() % 2 == 0 { (Block::Overlay, 0x001d_bc80) } else { (Block::Action, 0x001d_b170) };
            let name = r.pick(&[CLIPS[0], CLIPS[1], CLIPS[2], 0x0b00_0009]);
            let mode = r.pick(&[MODES[0], MODES[1], MODES[2], 0x1234]);
            let seat = r.pick(&[CLASSES[0], CLASSES[1], CLASSES[2], 0x1234, u32::MAX]);
            let weapon = r.pick(&[TYPES[0], TYPES[1], TYPES[2], 0x1234]);
            let shown = [0, OUT + 0x10, OUT + 0x14].map(|a| if r.next() % 4 == 0 { 0 } else { a });
            let why = format!(
                "case {case}: {block:?} {name:#x} mode {mode:#x} seat {seat:#x} weapon {weapon:#x} shown {shown:x?}"
            );
            let stubs = [(PRELOAD, 1), (REQUEST, 0)];
            let (_, lmem, seen) = lifted(
                entry_at,
                &mem,
                &[G[0], OUT, mode, seat, weapon, shown[0], shown[1], shown[2]],
                &[(0, name)],
                &stubs,
                &quiet,
            );
            let (run, calls) = native(
                &mem,
                STACK + 0x64,
                &move |cx| {
                    Box::pin(async move {
                        let q = Lookup { graph: G[0], result: OUT, mode, seat, weapon, shown };
                        let clip = lookup_graph_clip(&cx, 0x40, block, name, q).await?;
                        Ok(entry::Ret::new(clip, 0))
                    })
                },
                &quiet,
            );
            let clip = run.result.expect("ours returned").eax;
            assert_eq!(clip, lmem.read_u32(OUT).unwrap(), "{why}: the clip");
            agree(&why, (&seen, &lmem), (&calls, &run.guest));
            found += usize::from(clip >> 16 != 0xffff);
            preloads += seen.iter().filter(|p| p.target == PRELOAD).count();
            requests += seen.iter().filter(|p| p.target == REQUEST).count();
        }
        assert!(found > 50 && preloads > 100 && requests > 50, "found {found}, preloads {preloads}, requests {requests}");
    }
}

// `1cd070` with `1c6470`, `1cb410`, `1c7300`, `e6800` and `1ccba0` inside
// it, over a manager of random channels. The callees the port still calls
// (`1cc3f0`, `1ccda0`, `1cccd0`, `1ce010`, `1ce180` and the preload) are
// answered from the case's seed: the answers write what the real ones do
// through their pointers (the clip, the out words, the flag).
mod transition {
    use super::callswap::*;
    use super::events_world::{Xs, w16, w32};
    use super::*;
    use engine::animation_manager::{
        FIND_OVERLAY, FIND_TRANSITION, Manager, REARM_OVERLAY, SELECT_ACTION, STATE_PREDICT, Transition,
        channel_ready, channel_running, select_clip,
    };
    use engine::graph_clips::PRELOAD;
    use engine::players_phases::Host;
    use guest_layout::testing::FakeGuest;

    const TAGS: u32 = 0x0078_2000;
    const GRAPH: u32 = 0x0078_3000;
    const ELEMENTS: u32 = 0x0078_4000;
    const SLOTS: u32 = 0x0078_5000;
    const STREAMS: u32 = 0x0078_8000;
    const M: u32 = 0x0079_0000;
    const SCRATCH: u32 = 0x0079_1000;
    /// A graph's tag handle `0` is the graph; the manager words.
    const WORDS: [u32; 4] = [0x0700_0001, 0x0700_0101, 0x0700_0201, u32::MAX];
    /// Packed clips with no slot half: elements `0` to `3` and none.
    const CLIPS: [u32; 6] = [u32::MAX, 0x0000_ffff, 0x0001_ffff, 0x0002_ffff, 0x0003_ffff, 0x0005_ffff];
    const STUBS: [(u32, usize); 6] = [
        (SELECT_ACTION, 6),
        (FIND_TRANSITION, 4),
        (FIND_OVERLAY, 5),
        (REARM_OVERLAY, 0),
        (STATE_PREDICT, 3),
        (PRELOAD, 1),
    ];

    /// The tag table, a graph of six elements, the random streams and a
    /// manager of three random channels.
    fn world(ram: &FlatMemory, r: &mut Xs) -> FlatMemory {
        let mut mem = ram.clone();
        let b = &mut mem.bytes;
        w32(b, 0x004e_3b44, TAGS);
        w32(b, TAGS + 8, GRAPH);
        w32(b, GRAPH + 0x30, ELEMENTS);
        w32(b, GRAPH + 0x4c, 0);
        w32(b, GRAPH + 0x50, SLOTS);
        for i in 0..6u32 {
            let e = ELEMENTS + 0x6c * i;
            w16(b, e + 0x14, r.pick(&[0u16, 1, 10, 31, 0xfffd]));
            b[(e + 0x18) as usize] = r.pick(&[0u8, 1, 2, 3]);
            w32(b, e + 0x1c, r.pick(&[1.0f32, 0.5, 2.0]).to_bits());
            w16(b, e + 0x30, if i == 3 { 1 } else { 0xffff });
            w16(b, e + 0x32, 0xffff);
        }
        w32(b, 0x004e_7408, STREAMS);
        w32(b, STREAMS, r.next());
        w32(b, STREAMS + 4, r.next());
        for base in [0u32, 0x20, 0x40] {
            let c = M + base;
            w32(b, c, r.pick(&[u32::MAX, 0, 0]));
            w32(b, c + 4, r.pick(&[0xffffu32, 0, 1, 2, 3, 4]) << 16 | 0xffff);
            w32(b, c + 8, r.next());
            b[(c + 0x10) as usize] = r.pick(&[0u8, 1, 2]);
            b[(c + 0x11) as usize] = r.pick(&[0u8, 1, 2, 3, 8, 9]);
            w16(b, c + 0x12, r.pick(&[0u16, 1, 3, 0x2001]));
            w32(b, c + 0x18, r.pick(&[1.0f32, 2.0, 0.0]).to_bits());
            w32(b, c + 0x1c, r.pick(&[0.0f32, 3.5, 100.0, -2.0, 1e9, f32::NAN]).to_bits());
        }
        w32(b, M + 0x68, r.pick(&[0u32, 0, u32::MAX]));
        b[(M + 0x6c) as usize] = r.pick(&[0u8, 1, 2, 0x10, 0x11, 3]);
        b[(M + 0x6e) as usize] = r.pick(&[0u8, 1, 2, 3]);
        for i in 0..4u32 {
            w32(b, M + 0x70 + 4 * i, r.pick(&WORDS));
        }
        w32(b, M + 0x80, r.next());
        mem
    }

    /// The answers of the declared callees, from the case's seed.
    fn answer(seed: u32) -> impl Fn(&Probe) -> Reply {
        move |p| {
            let h = (seed ^ p.target.wrapping_mul(0x9e37_79b1)).wrapping_mul(2_654_435_761);
            let pick = |salt: u32, of: &[u32]| of[(h.rotate_left(salt) >> 8) as usize % of.len()];
            let flag = pick(3, &[0, 1, 1, 0xff]) as u8;
            match p.target {
                SELECT_ACTION => {
                    let out = WORDS.map(|w| w ^ (h & 0x10));
                    let mut writes = vec![(p.args[5], pick(5, &CLIPS).to_le_bytes().to_vec())];
                    writes.push((p.reg(1), out.iter().flat_map(|w| w.to_le_bytes()).collect()));
                    Reply { eax: pick(9, &[0, 1, 1, 1]), writes }
                }
                FIND_TRANSITION => Reply {
                    eax: SCRATCH,
                    writes: vec![
                        (SCRATCH, pick(5, &CLIPS).to_le_bytes().to_vec()),
                        (p.args[3], vec![flag]),
                        (p.args[0], pick(11, &[0, 0x3f00_0000, 0x3f80_0000, 0x4000_0000]).to_le_bytes().to_vec()),
                    ],
                },
                FIND_OVERLAY => Reply {
                    eax: SCRATCH + 8,
                    writes: vec![
                        (SCRATCH + 8, pick(5, &CLIPS).to_le_bytes().to_vec()),
                        (p.reg(3), vec![flag]),
                        (p.args[4], pick(13, &WORDS).to_le_bytes().to_vec()),
                    ],
                },
                REARM_OVERLAY | STATE_PREDICT | PRELOAD => Reply::eax(0),
                other => panic!("unexpected call {other:#x}"),
            }
        }
    }

    fn fake(mem: &FlatMemory) -> FakeGuest {
        let mut guest = FakeGuest::new();
        guest.put(0, &mem.bytes);
        guest
    }

    #[test]
    fn install_matches_lifted() {
        let Some(ram) = image_ram() else {
            eprintln!("SKIPPED install_matches_lifted: no XBE (set H2_XBE)");
            return;
        };
        let mut r = Xs(0x0bad_cafe);
        let (mut installed, mut calls_seen) = (0, 0);
        for case in 0..1200 {
            let mem = world(&ram, &mut r);
            let words = [r.pick(&WORDS), r.pick(&WORDS), r.pick(&WORDS), r.pick(&WORDS)];
            let flags = r.next() & 0x7ff;
            let setup = r.pick(&[0x3fu32, 0x103f, 0x203f, 0, 0x10, 0x4, 0x8, 0x1c]);
            let seed = r.next();
            let why = format!("case {case}: words {words:x?} flags {flags:#x} setup {setup:#x} seed {seed:#x}");
            let answers = answer(seed);
            let (cpu, lmem, seen) = lifted(
                0x001c_d070,
                &mem,
                &[words[0], words[1], words[2], flags, setup],
                &[(0, words[3]), (1, M)],
                &STUBS,
                &answers,
            );
            assert_eq!(cpu.gpr[4], STACK + 0x18, "ret 0x14: {why}");
            // The frame of the port: `STACK` is the callee's entry `esp`
            // (the entry's `esp` less the reserve, five arguments and the return word).
            let (run, calls) = native(
                &mem,
                STACK + 0x58,
                &move |cx| {
                    Box::pin(async move {
                        let ok = Manager(M).install_transition(&cx, 0x40, Transition { words, flags, setup }).await?;
                        Ok(entry::Ret::new(u32::from(ok), 0))
                    })
                },
                &answers,
            );
            assert_eq!(run.result.expect("ours returned").eax, cpu.gpr[0] & 0xff, "answer: {why}");
            agree(&why, (&seen, &lmem), (&calls, &run.guest));
            installed += usize::from(cpu.gpr[0] & 0xff != 0);
            calls_seen += seen.len();
        }
        assert!(installed > 200 && calls_seen > 1500, "installed {installed}, calls {calls_seen}");
    }

    #[test]
    fn channel_ready_matches_lifted() {
        let Some(ram) = image_ram() else {
            eprintln!("SKIPPED channel_ready_matches_lifted: no XBE (set H2_XBE)");
            return;
        };
        let mut r = Xs(0x5eed_0001);
        for case in 0..300 {
            let mem = world(&ram, &mut r);
            let channel = M + r.pick(&[0u32, 0x20, 0x40]);
            let why = format!("case {case}: channel {channel:#x}");
            let (cpu, lmem, seen) = lifted(0x001c_7300, &mem, &[], &[(6, channel)], &STUBS, &answer(1));
            let (run, calls) = native(
                &mem,
                STACK,
                &move |cx| {
                    Box::pin(async move {
                        let ready = channel_ready(&cx, 0x40, channel).await?;
                        Ok(entry::Ret::new(u32::from(ready), 0))
                    })
                },
                &answer(1),
            );
            assert_eq!(run.result.expect("ours returned").eax, cpu.gpr[0] & 0xff, "answer: {why}");
            agree(&why, (&seen, &lmem), (&calls, &run.guest));
        }
    }

    #[test]
    fn channel_running_and_clear_match_lifted() {
        let Some(ram) = image_ram() else {
            eprintln!("SKIPPED channel_running_and_clear_match_lifted: no XBE (set H2_XBE)");
            return;
        };
        let mut r = Xs(0x5eed_0002);
        for case in 0..300 {
            let mem = world(&ram, &mut r);
            let channel = M + r.pick(&[0u32, 0x20, 0x40]);
            // `e6800(eax channel)` answers the negation.
            let mut lifted_mem = mem.clone();
            let cpu = lifted_call(0x000e_6800, &mut lifted_mem, &[], |cpu| cpu.gpr[0] = channel);
            let ours = channel_running(&fake(&mem), channel).expect("ours");
            assert_eq!(u8::from(ours), 1 - (cpu.gpr[0] as u8), "case {case}: e6800 on {channel:#x}");
            // `1ccba0(eax manager)`.
            let mut lifted_mem = mem.clone();
            lifted_call(0x001c_cba0, &mut lifted_mem, &[], |cpu| cpu.gpr[0] = M);
            let (run, _) = native(
                &mem,
                STACK,
                &|cx| {
                    Box::pin(async move {
                        cx.write(|m| Manager(M).clear_channels(m))?;
                        Ok(entry::Ret::new(0, 0))
                    })
                },
                &answer(1),
            );
            run.result.expect("ours returned");
            agree(&format!("case {case}: 1ccba0"), (&[], &lifted_mem), (&[], &run.guest));
        }
    }

    /// `1c6470(eax channel, ecx graph, edx flags; clip, name, b0, b1, b2)`.
    #[test]
    fn select_clip_matches_lifted() {
        let Some(ram) = image_ram() else {
            eprintln!("SKIPPED select_clip_matches_lifted: no XBE (set H2_XBE)");
            return;
        };
        let mut r = Xs(0x5eed_0003);
        let bytes = [0u32, 1, 0xff, 0x7f, 0x80, u32::MAX, 0x1234_5681];
        for case in 0..400 {
            let mem = world(&ram, &mut r);
            let channel = M + r.pick(&[0u32, 0x20, 0x40]);
            let graph = r.pick(&[0u32, u32::MAX, 5]);
            let flags = r.pick(&[0x15u32, 0x3c0, 0x3f, 0x4000, 0xffff_ffff, 0]);
            let clip = r.pick(&CLIPS);
            let name = r.next();
            let b = [r.pick(&bytes), r.pick(&bytes), r.pick(&bytes)];
            let mut lifted_mem = mem.clone();
            let cpu = lifted_call(0x001c_6470, &mut lifted_mem, &[clip, name, b[0], b[1], b[2]], |cpu| {
                cpu.gpr[0] = channel;
                cpu.gpr[1] = graph;
                cpu.gpr[2] = flags;
            });
            let mut guest = fake(&mem);
            let ok = select_clip(&mut guest, channel, graph, flags, clip, name, b).expect("ours");
            let why = format!("case {case}: {channel:#x} graph {graph:#x} flags {flags:#x} clip {clip:#x} {b:x?}");
            assert_eq!(u8::from(ok), cpu.gpr[0] as u8, "{why}");
            agree(&why, (&[], &lifted_mem), (&[], &guest));
        }
    }

    /// `1cb410(eax manager, ebx flags; channel, clip, name, b0, b1, b2)`, `ret 0x18`.
    #[test]
    fn setup_clip_matches_lifted() {
        let Some(ram) = image_ram() else {
            eprintln!("SKIPPED setup_clip_matches_lifted: no XBE (set H2_XBE)");
            return;
        };
        let mut r = Xs(0x5eed_0004);
        let bytes = [0u32, 1, 0xff, u32::MAX];
        let mut set = 0;
        for case in 0..600 {
            let mem = world(&ram, &mut r);
            let channel = M + r.pick(&[0u32, 0x20, 0x40]);
            let flags = r.pick(&[0u32, 4, 8, 0x10, 0x14, 0x1c, 0x15, 0x3f, 0x317, 0x3c0]);
            let clip = r.pick(&CLIPS);
            let name = r.next();
            let b = [r.pick(&bytes), r.pick(&bytes), r.pick(&bytes)];
            let why = format!("case {case}: {channel:#x} flags {flags:#x} clip {clip:#x} name {name:#x} {b:x?}");
            let (cpu, lmem, seen) = lifted(
                0x001c_b410,
                &mem,
                &[channel, clip, name, b[0], b[1], b[2]],
                &[(0, M), (3, flags)],
                &STUBS,
                &answer(3),
            );
            assert_eq!(cpu.gpr[4], STACK + 0x1c, "ret 0x18: {why}");
            let (run, calls) = native(
                &mem,
                STACK,
                &move |cx| {
                    Box::pin(async move {
                        let ok = Manager(M).setup_clip(&cx, 0x40, flags, channel, clip, name, b).await?;
                        Ok(entry::Ret::new(u32::from(ok), 0))
                    })
                },
                &answer(3),
            );
            let got = run.result.expect("ours returned").eax;
            assert_eq!(got, cpu.gpr[0] & 0xff, "answer: {why}");
            agree(&why, (&seen, &lmem), (&calls, &run.guest));
            set += got;
        }
        assert!(set > 50, "{set}");
    }
}
