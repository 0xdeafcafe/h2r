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
                        &|cx| {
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
                        &|cx| {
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
                                &|cx| {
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
                                    &|cx| {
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
