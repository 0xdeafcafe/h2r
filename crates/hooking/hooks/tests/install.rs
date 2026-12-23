//! The installer on a synthetic generated module (no game code): the
//! fixture's leaf (`eax = 41; ret`) at 0x402000 stands in for the hooked
//! guest function, through `Remap`.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use guest_layout::points::{self, Point};
use hooks::{Flow, InstallError, Registry, Remap, Switches, from_fn};
use runtime::exec::HARNESS_EXIT;
use runtime::guest::Permissions;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, Runner, Runtime, TransferAbi};

const LEAF: u32 = 0x40_2000;
const STACK: u32 = 0x60_0e00;

fn runtime() -> Arc<Runtime> {
    let mut d = Dispatch::default();
    // SAFETY: the fixture's tables, handlers and probes follow its ABI.
    unsafe {
        d.register_generated_module(
            &runtime_test_probe::h2gen_fixture_module,
            runtime_test_probe::h2gen_fixture_module_abi_version,
        )
        .unwrap();
    }
    let mut g = Guest::new();
    g.map_zeroed(0x60_0000, 0x1000, Permissions::RW).unwrap();
    g.map_zeroed(0x40_0000, 0x5000, Permissions::RX).unwrap();
    Runtime::new(g, d)
}

/// Calls `at` as the game would and returns the CPU after it returned.
fn call(rt: &Arc<Runtime>, at: u32, edi: u32) -> CpuAbi {
    rt.memory().set_u32(STACK, HARNESS_EXIT).unwrap();
    let mut cpu = CpuAbi {
        esp: STACK,
        edi,
        ..Default::default()
    };
    let mut ctx = ExecCtx::new(Arc::clone(rt), 1);
    let t = Runner::default().run(&mut cpu, &mut ctx, at);
    assert!(
        matches!(ctx.event(t.event_id), Some(Event::HarnessExit)),
        "{:?}",
        ctx.event(t.event_id)
    );
    assert_eq!(
        cpu.esp,
        STACK + 4,
        "the caller's stack is as the original leaves it"
    );
    cpu
}

fn at(point: &'static Point) -> Remap {
    Remap::new(&[(point, LEAF)])
}

#[test]
fn late_observers_preserve_the_boot_handler_and_reuse_its_shadow_page() {
    let rt = runtime();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let feature = |id: &'static str| {
        let seen = seen.clone();
        from_fn(id, move |b| {
            let seen = seen.clone();
            b.raw().observe_after(&points::AI_SQUADS_ALLOCATE, "count", move |o| seen.lock().unwrap().push((id, o.cpu.eax)));
            Ok(())
        })
    };
    let mut boot = Registry::new(Switches::default());
    boot.add(&feature("boot")).unwrap();
    let plan = boot.build(&at(&points::AI_SQUADS_ALLOCATE)).unwrap();
    plan.install(&rt).unwrap();
    let page = plan.chains[&LEAF].shadow.unwrap();
    let mut late = Registry::new(Switches::default());
    late.add(&feature("editor")).unwrap();
    let late = late.build(&at(&points::AI_SQUADS_ALLOCATE)).unwrap();

    assert_eq!(call(&rt, LEAF, 0).eax, 41);
    assert!(rt.read_dispatch(|d| d.override_name(page + 4).is_none()));
    late.attach_observers(&rt, page).unwrap();
    assert!(rt.read_dispatch(|d| d.override_name(page + 4).is_some()));
    assert_eq!(call(&rt, LEAF, 0).eax, 41);
    assert_eq!(*seen.lock().unwrap(), [("boot", 41), ("boot", 41), ("editor", 41)]);
}

/// Where a slice a tick hook ends (`Runtime::request_preempt`) stops: a
/// `before` asks before the original runs, so the thread stops inside the
/// chain's after-hooks continuation, which no snapshot can carry; a tick
/// observer asks after it returned, so nothing is live. The bounce search
/// asked its forks from a `before` and every one was refused
/// ("continuation feature: after hooks"). Returns the live continuations'
/// origins at each stop.
fn stops_when_asked(from_before: bool) -> Vec<Vec<&'static str>> {
    let rt = runtime();
    let mut r = Registry::new(Switches::defaults());
    r.add(&from_fn("asker", move |b| {
        if from_before {
            b.raw().before(&points::AI_SQUADS_ALLOCATE, "ask before", |c| {
                c.ctx.runtime().request_preempt(runtime::preempt::REQUEST);
                Ok(Flow::Continue)
            });
        }
        b.raw().observe_after(&points::AI_SQUADS_ALLOCATE, "ask after", move |o| {
            if !from_before {
                o.runtime.request_preempt(runtime::preempt::REQUEST);
            }
        });
        Ok(())
    }))
    .unwrap();
    let plan = r.build(&at(&points::AI_SQUADS_ALLOCATE)).unwrap();
    plan.install(&rt).unwrap();
    rt.memory().set_u32(STACK, HARNESS_EXIT).unwrap();
    let mut cpu = CpuAbi {
        esp: STACK,
        ..Default::default()
    };
    let mut ctx = ExecCtx::new(Arc::clone(&rt), 1);
    let mut stops = Vec::new();
    let mut t = TransferAbi::jump(LEAF);
    loop {
        // Armed for host requests only, as the kernel arms a slice.
        ctx.arm_preemption(0);
        let end = Runner::default().run_from(&mut cpu, &mut ctx, t);
        match ctx.take_preempted() {
            Some(resume) => {
                stops.push(
                    ctx.live_continuations()
                        .iter()
                        .map(|c| c.origin)
                        .collect(),
                );
                t = resume;
            }
            None => {
                assert!(
                    matches!(ctx.event(end.event_id), Some(Event::HarnessExit)),
                    "{:?}",
                    ctx.event(end.event_id)
                );
                break;
            }
        }
        assert!(stops.len() < 8, "{stops:?}");
    }
    assert_eq!(cpu.eax, 41, "the original ran");
    assert!(ctx.live_continuations().is_empty());
    stops
}

#[test]
fn a_slice_asked_before_the_tick_ends_inside_its_after_hooks() {
    assert_eq!(stops_when_asked(true), vec![vec![hooks::install::AFTER_HOOKS]]);
}

#[test]
fn a_slice_asked_by_a_tick_observer_ends_with_nothing_live() {
    let stops = stops_when_asked(false);
    assert!(stops.iter().all(Vec::is_empty), "{stops:?}");
}

/// The tick collision: lockstep's hash and Live telemetry's sample used to
/// be two overrides on `game_tick`, and lockstep refused to install when
/// telemetry was there. Both now run, once each per tick, after the
/// original, in a fixed order.
#[test]
fn two_tick_observers_both_run_after_the_tick() {
    let rt = runtime();
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut r = Registry::new(Switches::defaults());
    for id in ["lockstep", "live-telemetry"] {
        let log = Arc::clone(&log);
        r.add(&from_fn(id, move |b| {
            let log = Arc::clone(&log);
            b.raw()
                .observe_after(&points::AI_SQUADS_ALLOCATE, "t", move |o| log.lock().unwrap().push((id, o.cpu.eax)));
            Ok(())
        }))
        .unwrap();
    }
    let plan = r.build(&at(&points::AI_SQUADS_ALLOCATE)).unwrap();
    let installed = plan.install(&rt).unwrap();
    assert_eq!(installed.placed.len(), 2, "the tick and one shadow");
    for _ in 0..2 {
        assert_eq!(
            call(&rt, LEAF, 0).eax,
            41,
            "the original's result comes back"
        );
    }
    assert_eq!(
        *log.lock().unwrap(),
        [
            ("live-telemetry", 41),
            ("lockstep", 41),
            ("live-telemetry", 41),
            ("lockstep", 41)
        ]
    );
}

/// The activation collision (fixed ad hoc in phase 0): the level boot's
/// loaded mark and telemetry's match start both observe a successful
/// activation.
#[test]
fn game_start_reaches_every_listener() {
    let rt = runtime();
    let seen = Arc::new(AtomicU32::new(0));
    let mut r = Registry::new(Switches::defaults());
    for (id, bit) in [("level-boot", 1), ("live-telemetry", 2)] {
        let seen = Arc::clone(&seen);
        r.add(&from_fn(id, move |b| {
            let seen = Arc::clone(&seen);
            b.game().on_start("start", move |_| {
                seen.fetch_or(bit, Ordering::SeqCst);
            });
            Ok(())
        }))
        .unwrap();
    }
    r.build(&at(&points::GAME_ACTIVATE))
        .unwrap()
        .install(&rt)
        .unwrap();
    call(&rt, LEAF, 0);
    assert_eq!(seen.load(Ordering::SeqCst), 3);
}

/// The locale collision: the layouts' string hook answers its own ids,
/// and everything else reaches the Rust lookup (or, without it, the
/// original), where one used to displace the other.
#[test]
fn a_string_hook_and_an_implementation_share_the_locale_lookup() {
    const OURS: u32 = 0x0fff_0001;
    for with_rust in [false, true] {
        let rt = runtime();
        let mut r = Registry::new(Switches::defaults());
        r.add(&from_fn("layouts", |b| {
            b.raw().before(&points::LOCALE_FIND, "strings", |c| {
                if c.arg_u32("id") == Some(OURS) {
                    c.cpu.eax = 0xa2f0_0000;
                    return Ok(Flow::Return(c.ret(0)?));
                }
                Ok(Flow::Continue)
            });
            Ok(())
        }))
        .unwrap();
        if with_rust {
            r.add(&from_fn("rust-locale", |b| {
                b.raw()
                    .implement(&points::LOCALE_FIND, "find", |cpu, ctx, _| {
                        cpu.eax = 7;
                        ctx.memory().ret(cpu, 0)
                    });
                Ok(())
            }))
            .unwrap();
        }
        r.build(&at(&points::LOCALE_FIND))
            .unwrap()
            .install(&rt)
            .unwrap();
        assert_eq!(call(&rt, LEAF, OURS).eax, 0xa2f0_0000, "ours");
        let other = call(&rt, LEAF, 5).eax;
        assert_eq!(other, if with_rust { 7 } else { 41 }, "theirs");
    }
}

#[test]
fn an_after_hook_sees_and_changes_the_result() {
    let rt = runtime();
    let mut r = Registry::new(Switches::defaults());
    r.add(&from_fn("plus-one", |b| {
        b.raw().after(&points::GAME_ACTIVATE, "inc", |c| {
            c.cpu.eax += 1;
            Ok(())
        });
        Ok(())
    }))
    .unwrap();
    r.build(&at(&points::GAME_ACTIVATE))
        .unwrap()
        .install(&rt)
        .unwrap();
    assert_eq!(call(&rt, LEAF, 0).eax, 42);
}

/// Today's silent displacement becomes an error, and nothing is placed.
#[test]
fn an_override_the_plan_did_not_place_is_refused() {
    let rt = runtime();
    rt.edit_dispatch(|d| {
        d.register_override(LEAF, "someone else", |_, _, _| Ok(TransferAbi::stop(0)));
    });
    let mut r = Registry::new(Switches::defaults());
    r.add(&from_fn("lockstep", |b| {
        b.raw().observe_after(&points::AI_SQUADS_ALLOCATE, "t", |_| {});
        Ok(())
    }))
    .unwrap();
    let e = r
        .build(&at(&points::AI_SQUADS_ALLOCATE))
        .unwrap()
        .install(&rt)
        .unwrap_err();
    assert!(
        matches!(&e, InstallError::Occupied { existing, features, .. } if existing == "someone else" && features == &["lockstep"]),
        "{e}"
    );
    rt.edit_dispatch(|d| assert_eq!(d.override_name(LEAF), Some("someone else")));
    assert!(
        rt.memory().u8(hooks::arena::ARENA_START).is_err(),
        "nothing mapped"
    );
}

/// A point with no generated original turns a feature off at install (an
/// optional hook is only dropped), and the rest of the plan goes in.
#[test]
fn a_point_without_an_original_turns_its_feature_off() {
    let rt = runtime();
    let mut r = Registry::new(Switches::defaults());
    r.add(&from_fn("needs-both", |b| {
        b.raw().observe_after(&points::AI_SQUADS_ALLOCATE, "t", |_| {});
        b.game().on_start("s", |_| {});
        Ok(())
    }))
    .unwrap();
    r.add(&from_fn("fine", |b| {
        b.game().on_start("s", |_| {});
        b.raw()
            .observe_after(&points::AI_SQUADS_ALLOCATE, "t", |_| {})
            .optional();
        Ok(())
    }))
    .unwrap();
    let addrs = Remap::new(&[
        (&points::GAME_ACTIVATE, LEAF),
        (&points::AI_SQUADS_ALLOCATE, 0x40_4100),
    ]);
    let installed = r.build(&addrs).unwrap().install(&rt).unwrap();
    assert!(
        installed
            .off_reason("needs-both")
            .unwrap()
            .contains("AI_SQUADS_ALLOCATE has no generated original")
    );
    assert!(
        installed
            .notes
            .iter()
            .any(|n| n.starts_with("fine: observe_after t dropped"))
    );
    rt.edit_dispatch(|d| {
        assert_eq!(d.override_name(LEAF), Some("plan:GAME_ACTIVATE[fine]"));
        assert_eq!(d.override_name(0x40_4100), None);
    });
}

/// A string source served through the bridge on a running guest: ours are
/// answered, others reach the original.
#[test]
fn the_locale_bridge_serves_sources() {
    let rt = runtime();
    let mut r = Registry::new(Switches::parse("impl.engine=off").unwrap());
    r.add(&from_fn("ui-strings", |b| {
        b.locale()
            .source("ours", |id| (id == 0x0fff_0001).then_some(0xa2f0_0000));
        Ok(())
    }))
    .unwrap();
    r.build(&at(&points::LOCALE_FIND))
        .unwrap()
        .install(&rt)
        .unwrap();
    assert_eq!(call(&rt, LEAF, 0x0fff_0001).eax, 0xa2f0_0000);
    assert_eq!(call(&rt, LEAF, 5).eax, 41);
}

/// An entry of ours at an arena address: the guest calls it, it awaits two
/// guest calls (the fixture's leaf, `eax = 41`), and it returns to the
/// caller with its result, its `ret 4`, and the caller's saved registers.
#[test]
fn an_entry_awaits_guest_calls_and_returns_as_stdcall() {
    use hooks::{EntryFuture, GuestCall, Ret};
    const VECTOR: u128 = (0x8123_u128 << 96) | 0x4000_0000;
    let rt = runtime();
    let mut r = Registry::new(Switches::defaults());
    let placed = Arc::new(AtomicU32::new(0));
    let seen = Arc::new(Mutex::new(Vec::new()));
    {
        let (placed, seen) = (Arc::clone(&placed), Arc::clone(&seen));
        r.add(&from_fn("ours", move |b| {
            let seen = Arc::clone(&seen);
            let at = b.entry("twice", move |cx| -> EntryFuture {
                let seen = Arc::clone(&seen);
                Box::pin(async move {
                    let arg = cx.arg(0)?;
                    let a = cx.call(GuestCall::new(LEAF).ebx(7).xmm0(VECTOR)
                        .xmm1(17).xmm2(19).args([1, 2])).await?;
                    let b = cx.call(GuestCall::new(LEAF).esi(9)).await?;
                    seen.lock().unwrap().push((a.eax, b.eax, a.ebx, b.esi, a.xmm0));
                    Ok(Ret::new(a.eax + b.eax + arg, 4))
                })
            })?;
            placed.store(at, Ordering::SeqCst);
            Ok(())
        }))
        .unwrap();
    }
    let plan = r.build(&hooks::Base).unwrap();
    let at = placed.load(Ordering::SeqCst);
    assert_eq!(at, hooks::arena::ARENA_START);
    assert!(
        plan.text()
            .contains(&format!("{at:#010x} entry ours:twice")),
        "{}",
        plan.text()
    );
    let installed = plan.install(&rt).unwrap();
    assert!(installed.placed.contains(&at));

    let mut m = rt.memory();
    m.set_u32(STACK, HARNESS_EXIT).unwrap();
    m.set_u32(STACK + 4, 100).unwrap();
    drop(m);
    let mut cpu = CpuAbi {
        esp: STACK,
        ebx: 0xb,
        esi: 0x5,
        edi: 0xd,
        ebp: 0xe,
        ..Default::default()
    };
    let mut ctx = ExecCtx::new(Arc::clone(&rt), 1);
    let t = Runner::default().run(&mut cpu, &mut ctx, at);
    assert!(matches!(ctx.event(t.event_id), Some(Event::HarnessExit)));
    assert_eq!(cpu.eax, 41 + 41 + 100);
    assert_eq!(cpu.esp, STACK + 8, "the return address and one argument");
    assert_eq!((cpu.ebx, cpu.esi, cpu.edi, cpu.ebp), (0xb, 0x5, 0xd, 0xe));
    assert_eq!(*seen.lock().unwrap(), [(41, 41, 7, 9, VECTOR)]);
    assert_eq!(cpu.xmm[1], 17u128.to_le_bytes());
    assert_eq!(cpu.xmm[2], 19u128.to_le_bytes());
}

/// A guest call with a reserve is made below the body's frame: the
/// callee starts at the entry ESP less the reserve, the argument and the
/// return token, and a word the body keeps just below its entry ESP
/// survives the call.
#[test]
fn a_reserved_guest_call_leaves_the_bodys_frame_alone() {
    use hooks::{EntryFuture, GuestCall, Ret};
    let rt = runtime();
    let mut r = Registry::new(Switches::defaults());
    let placed = Arc::new(AtomicU32::new(0));
    let callee = Arc::new(Mutex::new(Vec::new()));
    {
        let (placed, callee) = (Arc::clone(&placed), Arc::clone(&callee));
        r.add(&from_fn("framed", move |b| {
            let callee = Arc::clone(&callee);
            b.raw().observe_before(&points::AI_SQUADS_ALLOCATE, "callee esp", move |o| {
                let esp = o.cpu.esp;
                let arg = o.guest().u32(esp + 4).unwrap();
                callee.lock().unwrap().push((esp, arg));
            });
            let at = b.entry("framed", move |cx| -> EntryFuture {
                Box::pin(async move {
                    let esp = cx.entry().esp;
                    cx.write(|m| m.set_u32(esp - 8, 0xfeed))?;
                    let a = cx.call(GuestCall::new(LEAF).reserve(0x40).args([0x77])).await?;
                    Ok(Ret::new(a.eax + cx.read(|m| m.u32(esp - 8))?, 0))
                })
            })?;
            placed.store(at, Ordering::SeqCst);
            Ok(())
        }))
        .unwrap();
    }
    r.build(&at(&points::AI_SQUADS_ALLOCATE)).unwrap().install(&rt).unwrap();
    let at = placed.load(Ordering::SeqCst);

    rt.memory().set_u32(STACK, HARNESS_EXIT).unwrap();
    let mut cpu = CpuAbi { esp: STACK, ..Default::default() };
    let mut ctx = ExecCtx::new(Arc::clone(&rt), 1);
    let t = Runner::default().run(&mut cpu, &mut ctx, at);
    assert!(matches!(ctx.event(t.event_id), Some(Event::HarnessExit)), "{:?}", ctx.event(t.event_id));
    assert_eq!(cpu.eax, 41 + 0xfeed, "the leaf answered and the frame word is the body's");
    assert_eq!(cpu.esp, STACK + 4);
    assert_eq!(*callee.lock().unwrap(), [(STACK - 0x40 - 4 - 4, 0x77)]);
}

/// The same body as a point's implementation.
#[test]
fn an_async_implementation_is_a_chains_body() {
    use hooks::{EntryFuture, Ret};
    let rt = runtime();
    let mut r = Registry::new(Switches::defaults());
    r.add(&from_fn("async", |b| {
        b.raw()
            .implement_async(&points::GAME_ACTIVATE, "edi", |cx| -> EntryFuture {
                Box::pin(async move { Ok(Ret::new(cx.entry().edi * 2, 0)) })
            });
        Ok(())
    }))
    .unwrap();
    r.build(&at(&points::GAME_ACTIVATE))
        .unwrap()
        .install(&rt)
        .unwrap();
    assert_eq!(call(&rt, LEAF, 21).eax, 42);
}

/// `hooks::entry` hands an async body the guest's MXCSR at the call
/// (`Cx::mxcsr`) and writes back the `ecx` it answers (`Ret::ecx`); one
/// that answers none leaves the caller's.
#[test]
fn an_async_body_sees_the_guests_mxcsr_and_answers_ecx() {
    use hooks::{EntryFuture, Ret};
    let seen = Arc::new(Mutex::new(Vec::new()));
    let rt = runtime();
    let mut r = Registry::new(Switches::defaults());
    let record = Arc::clone(&seen);
    r.add(&from_fn("async", move |b| {
        let record = Arc::clone(&record);
        b.raw().implement_async(&points::GAME_ACTIVATE, "mxcsr", move |cx| -> EntryFuture {
            record.lock().unwrap().push(cx.mxcsr());
            let e = cx.entry();
            Box::pin(async move {
                let ret = Ret::new(7, 0);
                // `edi` 1 asks for an `ecx`.
                Ok(if e.edi == 1 { ret.with_ecx(0x1234_5678) } else { ret })
            })
        });
        Ok(())
    }))
    .unwrap();
    r.build(&at(&points::GAME_ACTIVATE)).unwrap().install(&rt).unwrap();
    for (mxcsr, edi, ecx) in [(0x1f80, 1, 0x1234_5678), (0x9fc0, 0, 0xc0de)] {
        rt.memory().set_u32(STACK, HARNESS_EXIT).unwrap();
        let mut cpu = CpuAbi { esp: STACK, edi, ecx: 0xc0de, mxcsr, ..Default::default() };
        let mut ctx = ExecCtx::new(Arc::clone(&rt), 1);
        let t = Runner::default().run(&mut cpu, &mut ctx, LEAF);
        assert!(matches!(ctx.event(t.event_id), Some(Event::HarnessExit)), "{:?}", ctx.event(t.event_id));
        assert_eq!((cpu.eax, cpu.ecx), (7, ecx), "mxcsr {mxcsr:#x}");
    }
    assert_eq!(*seen.lock().unwrap(), [Some(0x1f80), Some(0x9fc0)]);
}

/// `render-timing` on the fixture: `MAIN` stands in for
/// `render_frame_and_present` and the leaf it calls for
/// `render_game_views`; the other stages are missing and dropped.
#[test]
fn render_timing_times_each_stage_exclusively() {
    use render_bridge::render_timing::{Now, RenderTiming, Stage};
    const MAIN: u32 = 0x40_1000;
    let rt = runtime();
    let ticks = Arc::new(AtomicU32::new(0));
    let clock = {
        let ticks = Arc::clone(&ticks);
        Arc::new(move || Some(Now::new(ticks.fetch_add(10, Ordering::SeqCst) as u64, 0)))
    };
    let timing = RenderTiming::with_clock(clock);
    let mut r = Registry::new(Switches::parse("render-timing").unwrap());
    assert!(r.add(&timing).unwrap());
    let plan = r
        .build(&Remap::new(&[
            (&points::RENDER_FRAME, MAIN),
            (&points::RENDER_GAME_VIEWS, LEAF),
        ]))
        .unwrap();
    plan.install(&rt).unwrap();
    for _ in 0..2 {
        assert_eq!(call(&rt, MAIN, 0).eax, 42, "the original ran: leaf 41, +1");
    }
    let t = timing.totals();
    assert_eq!(t.frames, 2);
    // Clock reads per frame: enter frame 0, enter scene 10, leave scene 20,
    // leave frame 30.
    assert_eq!(t.time[Stage::Frame as usize].guest, 2 * 20);
    assert_eq!(t.time[Stage::GameViews as usize].guest, 2 * 10);
    assert_eq!(t.calls[Stage::GameViews as usize], 2);
    assert_eq!(t.render_ns(), 60);
}

/// With frame stats on, the render front-end is its own phase, its stages
/// add up to it exactly, and another guest thread's slice inside it is not
/// render time.
#[test]
fn render_timing_feeds_the_frame_stats() {
    use render_bridge::render_timing::{RenderTiming, Stage};
    use timeline::phase::{self, Phase};
    const MAIN: u32 = 0x40_1000;
    let spin = |ms: u64| {
        let t = std::time::Instant::now();
        while t.elapsed() < std::time::Duration::from_millis(ms) {}
    };
    let rt = runtime();
    let timing = RenderTiming::new();
    let mut r = Registry::new(Switches::parse("render-timing").unwrap());
    r.add(&timing).unwrap();
    // A second feature's observer inside the scene passes: 3 ms of this
    // thread, then a 4 ms slice of guest thread 2.
    r.add(&from_fn("work", move |b| {
        b.raw()
            .observe_before(&points::RENDER_GAME_VIEWS, "work", move |_| {
                spin(3);
                phase::guest_thread(Some(2));
                spin(4);
                phase::guest_thread(Some(1));
            });
        Ok(())
    }))
    .unwrap();
    let plan = r
        .build(&Remap::new(&[
            (&points::RENDER_FRAME, MAIN),
            (&points::RENDER_GAME_VIEWS, LEAF),
        ]))
        .unwrap();
    plan.install(&rt).unwrap();
    phase::start(phase::Config::default()).unwrap();
    phase::frame_end(0);
    phase::guest_thread(Some(1));
    call(&rt, MAIN, 0);
    phase::guest_thread(None);
    let render = phase::thread_ns(Phase::Render).unwrap();
    let guest = phase::thread_ns(Phase::Guest).unwrap();
    phase::frame_end(1);
    let w = phase::window_summary().unwrap();
    let report = phase::stop().unwrap();
    let t = timing.totals();
    assert_eq!(t.frames, 1);
    assert_eq!(t.render_ns(), render, "stages add up to the phase");
    assert!((3_000_000..7_000_000).contains(&render), "{render}");
    assert!(
        guest >= 4_000_000,
        "thread 2's slice is not render: {guest}"
    );
    assert!(
        t.time[Stage::GameViews as usize].guest >= 3_000_000,
        "the work is inside the game views: {t:?}"
    );
    assert!(w.phase_ms[Phase::Render as usize] >= 3.0, "{w:?}");
    assert!(report.contains(" render "), "{report}");
    assert!(w.line().contains(" render "), "{}", w.line());
    // Off again: the scope calls are no-ops.
    call(&rt, MAIN, 0);
    assert_eq!(phase::thread_ns(Phase::Render), None);
}

/// A chain made only of context-only hooks, with nothing after the body,
/// runs on a second executor (the pipelined render thread) whatever its
/// `allow` says; an unmarked hook, or anything after the body, keeps the
/// chain refused there, so the render falls back rather than run it.
#[test]
fn only_context_only_chains_run_on_a_second_executor() {
    use runtime::executor::{ExecutorError, SecondExecutor};
    // (what, mark the before, add an after, mark the after, runs there)
    let cases = [
        ("marked before", true, false, false, true),
        ("unmarked before", false, false, false, false),
        ("marked before and after", true, true, true, false),
        ("marked before, unmarked after", true, true, false, false),
    ];
    for (what, mark, after, mark_after, runs) in cases {
        let rt = runtime();
        let mut r = Registry::new(Switches::defaults());
        r.add(&from_fn("test", move |b| {
            let h = b.raw().before(&points::AI_SQUADS_ALLOCATE, "bump", |c| {
                c.cpu.ebx += 1;
                Ok(Flow::Continue)
            });
            if mark {
                h.context_only();
            }
            if after {
                let h = b.raw().after(&points::AI_SQUADS_ALLOCATE, "bump after", |c| {
                    c.cpu.ebx += 1;
                    Ok(())
                });
                if mark_after {
                    h.context_only();
                }
            }
            Ok(())
        }))
        .unwrap();
        r.build(&at(&points::AI_SQUADS_ALLOCATE))
            .unwrap()
            .install(&rt)
            .unwrap();
        let mut marked = false;
        rt.edit_dispatch(|d| marked = d.is_context_only(LEAF));
        assert_eq!(marked, runs, "{what}: the override's mark");
        let mut exec = SecondExecutor::new(&rt, |_, _| false);
        exec.snapshot(&rt);
        let mut cpu = CpuAbi {
            esp: STACK,
            ..Default::default()
        };
        match exec.call(&mut cpu, LEAF, &[]) {
            Ok(_) => {
                assert!(runs, "{what}: ran on the second executor");
                assert_eq!((cpu.eax, cpu.ebx), (41, 1), "{what}");
            }
            Err(ExecutorError::Refused(r)) => {
                assert!(!runs, "{what}: refused");
                assert_eq!(r.target, LEAF, "{what}");
                assert!(r.name.starts_with("plan:AI_SQUADS_ALLOCATE"), "{what}: {}", r.name);
            }
            Err(e) => panic!("{what}: {e}"),
        }
    }
}

#[test]
fn render_setter_uses_the_runner_only_at_a_refused_device_boundary() {
    use hooks::{EntryFuture, GuestCall, Ret};

    const SETTER: u32 = 0x40_2400;
    const REGISTER: u32 = 0x60_0040;
    let rt = runtime();
    let invoked = Arc::new(AtomicU32::new(0));
    rt.edit_dispatch(|d| {
        let invoked = Arc::clone(&invoked);
        d.register_override(SETTER, "test register setter", move |cpu, ctx, _| {
            invoked.fetch_add(1, Ordering::Relaxed);
            let mut m = ctx.memory();
            m.set_u32(REGISTER, cpu.edx)?;
            m.ret(cpu, 0)
        });
    });
    let mut registry = Registry::new(Switches::defaults());
    registry.add(&from_fn("register-writer", |b| {
        b.raw().before(&points::AI_SQUADS_ALLOCATE, "write", |c| {
            let setter = hooks::entry::RegisterSetter {
                address: SETTER,
                name: "test register setter",
                cache_pages: &[REGISTER],
                apply: Box::new(|m, address, value| {
                    if value == 2 { return false; }
                    m.set_u32(address, value).unwrap();
                    true
                }),
            };
            c.answer_render_async_with(setter, |cx| -> EntryFuture {
                Box::pin(async move {
                    for i in 1..=3 {
                        let r = cx.call(GuestCall::new(SETTER).ecx(REGISTER).edx(i)).await?;
                        assert_eq!((r.ecx, r.edx), (REGISTER, i));
                        assert_eq!(cx.read(|m| m.u32(REGISTER))?, i);
                    }
                    Ok(Ret::new(3, 0))
                })
            })
        }).context_only();
        Ok(())
    })).unwrap();
    registry.build(&at(&points::AI_SQUADS_ALLOCATE)).unwrap().install(&rt).unwrap();
    let cpu = call(&rt, LEAF, 0);
    assert_eq!((cpu.ecx, cpu.edx), (REGISTER, 3));
    assert_eq!(invoked.load(Ordering::Relaxed), 1);
}

/// Two features' small requests share one arena page: install maps it once,
/// readable and writable at both addresses, and leaves the next page
/// unmapped.
#[test]
fn a_shared_arena_page_is_mapped_once() {
    use hooks::arena::{ALIGN, ARENA_START, PAGE};
    let rt = runtime();
    let mut r = Registry::new(Switches::defaults());
    for id in ["a", "b"] {
        r.add(&from_fn(id, |b| {
            b.guest_alloc(8, Permissions::RW)?;
            Ok(())
        }))
        .unwrap();
    }
    let plan = r.build(&hooks::Base).unwrap();
    let addrs: Vec<_> = plan.allocs.iter().map(|a| a.addr).collect();
    assert_eq!(addrs, [ARENA_START, ARENA_START + ALIGN]);
    plan.install(&rt).unwrap();
    let mut mem = rt.memory();
    for at in addrs {
        mem.set_u32(at, 0x1234_5678).unwrap();
        assert_eq!(mem.u32(at).unwrap(), 0x1234_5678);
    }
    let mapped: Vec<_> = mem
        .mappings()
        .iter()
        .filter(|m| m.virtual_start == ARENA_START)
        .map(|m| (m.len, m.permissions))
        .collect();
    assert_eq!(mapped, [(PAGE, Permissions::RW)]);
    assert!(mem.u8(ARENA_START + PAGE).is_err());
}

/// A site on a call's continuation, in a page of its own.
static CONTINUATION: Point = Point::new(
    "TEST_CONTINUATION",
    0x0050_0105,
    points::Sig::Site,
    "docs/hooking/hooks/feature-engine.md",
);

/// An image (its header's magic mapped) where a `call rel32` ends at
/// [`CONTINUATION`], which has a generated original; `resume` also makes
/// it a resume of the image, as every call's continuation is.
fn continuation_runtime(resume: bool) -> Arc<Runtime> {
    let site = CONTINUATION.base;
    let owner = site - 0x105;
    let mut d = Dispatch::default();
    for pc in [owner, site] {
        d.register_generated_rust(pc, |_, _, pc| Ok(TransferAbi::jump(pc))).unwrap();
    }
    if resume {
        d.register_resume(site, owner, site).unwrap();
    }
    let mut g = Guest::new();
    g.map_zeroed(0x1_0000, 0x1000, Permissions::RW).unwrap();
    g.write_bytes(0x1_0000, b"XBEH", 1).unwrap();
    g.map_zeroed(owner, 0x1000, Permissions::RW).unwrap();
    g.write_bytes(site - 5, &[0xe8, 0x00, 0x01, 0x00, 0x00, 0x8b], 1).unwrap();
    Runtime::new(g, d)
}

fn hook_the_continuation(rt: &Arc<Runtime>) -> hooks::Installed {
    let mut r = Registry::new(Switches::defaults());
    r.add(&from_fn("cont", |b| {
        b.raw().observe_before(&CONTINUATION, "never runs", |_| {}).optional();
        Ok(())
    }))
    .unwrap();
    r.build(&hooks::Base).unwrap().install(rt).unwrap()
}

/// A return is routed to the resume table before any override, so a hook
/// on a call's continuation would never run: install refuses it with the
/// point's name. A site a call ends at that is not a resume of the image
/// (bytes that only look like a call) keeps its hook.
#[test]
fn a_site_on_a_calls_continuation_is_refused_at_install() {
    let rt = continuation_runtime(true);
    let installed = hook_the_continuation(&rt);
    assert!(
        installed
            .notes
            .iter()
            .any(|n| n.contains("TEST_CONTINUATION (0x00500105) is a call's continuation")),
        "{:?}",
        installed.notes
    );
    assert!(rt.read_dispatch(|d| d.override_name(CONTINUATION.base).is_none()));

    let rt = continuation_runtime(false);
    let installed = hook_the_continuation(&rt);
    assert!(installed.notes.is_empty(), "{:?}", installed.notes);
    assert!(rt.read_dispatch(|d| d.override_name(CONTINUATION.base).is_some()));
}

/// Reads `name` through an observer at `DAMAGE_DATA_INIT` (`packet` in
/// EDX, `effect` the first stack argument) while another thread holds the
/// guest memory lock. Returns the value and whether the read waited for
/// that lock (`Runtime::memory_contention`). The holder lets go when the
/// read is done, or after `hold` if the read is waiting for it.
fn arg_while_memory_held(name: &str, hold: std::time::Duration) -> (Option<u32>, bool) {
    use std::sync::mpsc;
    let rt = runtime();
    rt.memory().set_u32(STACK + 4, 0xbeef).unwrap();
    let cpu = CpuAbi {
        esp: STACK,
        edx: 0x1234,
        ..Default::default()
    };
    let obs = hooks::Obs {
        thread_id: 1,
        cpu: &cpu,
        runtime: &rt,
        addr: LEAF,
        point: &points::DAMAGE_DATA_INIT,
    };
    let (held_tx, held_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let holder = {
        let rt = Arc::clone(&rt);
        std::thread::spawn(move || {
            let guard = rt.memory();
            held_tx.send(()).unwrap();
            let _ = done_rx.recv_timeout(hold);
            drop(guard);
        })
    };
    held_rx.recv().unwrap();
    let before = rt.memory_contention().waits;
    let value = obs.arg_u32(name);
    let waited = rt.memory_contention().waits != before;
    let _ = done_tx.send(());
    holder.join().unwrap();
    (value, waited)
}

/// A register argument is the CPU's: reading it takes no guest memory
/// guard, so a hook that only reads registers never waits on the lock.
#[test]
fn a_register_argument_is_read_without_the_guest_memory_lock() {
    // A read that took the lock would wait the whole 5 s and fail.
    let hold = std::time::Duration::from_secs(5);
    assert_eq!(arg_while_memory_held("packet", hold), (Some(0x1234), false));
}

/// A stack argument is read from guest memory, under its lock.
#[test]
fn a_stack_argument_is_read_from_guest_memory_under_its_lock() {
    let hold = std::time::Duration::from_millis(100);
    assert_eq!(arg_while_memory_held("effect", hold), (Some(0xbeef), true));
}

/// A feature turned off at install takes its tick rows with it, as it takes its hooks, entries and
/// pages: a row left in the table would run over memory that was never mapped (the HUD kit's
/// navpoint region on a host whose HUD points have no generated original).
#[test]
fn an_off_feature_leaves_no_tick_row_and_an_on_feature_keeps_its_row() {
    let install = |id: &'static str, needs_missing_original: bool| {
        let rt = runtime();
        let mut r = Registry::new(Switches::defaults());
        r.add(&from_fn(id, move |b| {
            if needs_missing_original {
                b.raw().observe_after(&points::AI_SQUADS_ALLOCATE, "t", |_| {});
            }
            b.game().on_start("s", |_| {});
            b.tick().observe_after("row", |_| {});
            Ok(())
        }))
        .unwrap();
        // The tick resolves, so the row is placed; the squads point resolves to an address with no
        // generated original, which turns its feature off at install, not at build.
        let addrs = Remap::new(&[(&points::GAME_ACTIVATE, LEAF), (&points::GAME_TICK, LEAF), (&points::AI_SQUADS_ALLOCATE, 0x40_4100)]);
        let installed = r.build(&addrs).unwrap().install(&rt).unwrap();
        (hooks::tick::table(&rt).any_at(hooks::tick::At::End), installed.off_reason(id).is_some())
    };
    assert_eq!(install("off-with-row", true), (false, true), "off: no row");
    assert_eq!(install("on-with-row", false), (true, false), "on: its row");
}
