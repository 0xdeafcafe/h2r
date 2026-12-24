//! The scene executor on a real runtime with a synthetic frame step: a Rust
//! implementation of `RENDER_GAME_VIEWS` under the frame step's feature id
//! (so its chain has the name the allow list names), an HLE override and a
//! kernel import it may call, and a tick on the test thread that writes
//! live RAM while the frame runs on the `scene` thread
//! (docs/runtime/second-executor.md, "The scene thread").
#![cfg(feature = "native-render")]

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use guest_layout::points;
use hooks::{BuildError, Builder, Feature, Manifest, Registry, Remap, Switches};
use render_bridge::scene_executor::{Launch, Outcome, SESSION_REFUSALS, SceneThread};
use runtime::guest::Permissions;
use runtime::watch::CONTIGUOUS_BASE;
use runtime::{CpuAbi, Dispatch, Guest, Runtime, kernel};

const CODE: u32 = 0x1_0000;
/// Where the test image's `RENDER_GAME_VIEWS` is.
const VIEWS: u32 = 0x1_1000;
/// An HLE override no allow list names.
const XAPI: u32 = 0x1_2000;
const KERNEL_ORDINAL: u32 = 128;

const DATA: u32 = 0x2_0000;
const DATA_LEN: u32 = 0x1_0000;
/// What the tick changes while the frame reads it: 16 KB of words.
const ARRAY: u32 = 0x2_0000;
const ARRAY_WORDS: u32 = 0x1000;
/// The tick's control words: the round and what the frame does in it.
const ROUND: u32 = 0x2_4000;
const MODE: u32 = 0x2_4004;
/// The tick's other page.
const TICK: u32 = 0x2_5000;
/// The frame's own page: two sums and the round it saw.
const OUT: u32 = 0x2_8000;

const STACK_TOP: u32 = 0x9_0000;
const STACK: u32 = 0x1_0000;

const MODE_SUM: u32 = 0;
const MODE_XAPI: u32 = 1;
const MODE_KERNEL: u32 = 2;

/// Host state the frame and the tick meet in (not guest RAM: the frame's
/// view never sees the tick's stores).
#[derive(Default)]
struct Meet {
    started: AtomicU32,
    mutated: AtomicU32,
    ran: AtomicU32,
    on_scene: AtomicU32,
}

fn wait_for(word: &AtomicU32, value: u32) -> bool {
    let until = Instant::now() + Duration::from_secs(5);
    while word.load(Ordering::Acquire) != value {
        if Instant::now() > until {
            return false;
        }
        std::thread::yield_now();
    }
    true
}

/// The frame step stand-in, under the frame step's feature id.
struct Views(Arc<Meet>);

impl Feature for Views {
    fn manifest(&self) -> Manifest {
        Manifest::new(render_bridge::render_frame::ID, "test: the game views")
    }
    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        let meet = Arc::clone(&self.0);
        b.raw().implement(
            &points::RENDER_GAME_VIEWS,
            "test: the game views",
            move |cpu, ctx, _| {
                meet.ran.fetch_add(1, Ordering::AcqRel);
                if std::thread::current().name() == Some("scene") {
                    meet.on_scene.fetch_add(1, Ordering::AcqRel);
                }
                let rt = Arc::clone(ctx.runtime());
                let mut m = rt.memory();
                let round = m.u32(ROUND)?;
                match m.u32(MODE)? {
                    MODE_XAPI => {
                        return ctx
                            .call_guest(cpu, &mut m, XAPI, |cpu, ctx| ctx.memory().ret(cpu, 0));
                    }
                    MODE_KERNEL => {
                        return ctx.call_guest(
                            cpu,
                            &mut m,
                            kernel::function_token(KERNEL_ORDINAL),
                            |cpu, ctx| ctx.memory().ret(cpu, 0),
                        );
                    }
                    _ => {}
                }
                let sum = |m: &Guest| {
                    (0..ARRAY_WORDS)
                        .map(|i| m.u32(ARRAY + 4 * i).unwrap())
                        .fold(0u32, u32::wrapping_add)
                };
                let first = sum(&m);
                drop(m);
                // The tick changes the array now, on the test thread.
                meet.started.store(round, Ordering::Release);
                assert!(
                    wait_for(&meet.mutated, round),
                    "the tick never ran beside the frame"
                );
                let mut m = rt.memory();
                let second = sum(&m);
                m.set_u32(OUT, first)?;
                m.set_u32(OUT + 4, second)?;
                m.set_u32(OUT + 8, round)?;
                m.ret(cpu, 0)
            },
        );
        Ok(())
    }
}

/// Another feature's hook on the same point.
struct Joiner;

impl Feature for Joiner {
    fn manifest(&self) -> Manifest {
        Manifest::new("zz-joiner", "test: a hook beside the game views")
    }
    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.raw()
            .observe_before(&points::RENDER_GAME_VIEWS, "test: joined", |_| ());
        Ok(())
    }
}

struct Rig {
    rt: Arc<Runtime>,
    meet: Arc<Meet>,
    scene: SceneThread,
}

fn rig(join: bool) -> Rig {
    let meet = Arc::new(Meet::default());
    let mut d = Dispatch::default();
    d.register_generated_rust(VIEWS, |_, _, _| {
        panic!("the frame step replaces the guest body")
    })
    .unwrap();
    d.register_override(XAPI, "XapiThing", |cpu, ctx, _| ctx.memory().ret(cpu, 0));
    d.register_override(
        kernel::function_token(KERNEL_ORDINAL),
        "KeQuerySystemTime",
        |cpu, ctx, _| ctx.memory().ret(cpu, 4),
    );
    let mut g = Guest::new();
    g.map_zeroed(CODE, 0x1_0000, Permissions::RX).unwrap();
    g.map_zeroed(DATA, DATA_LEN, Permissions::RW).unwrap();
    g.map_zeroed(STACK_TOP - STACK, STACK, Permissions::RW)
        .unwrap();
    for i in 0..ARRAY_WORDS {
        g.set_u32(ARRAY + 4 * i, i * 7).unwrap();
    }
    g.prepare_fast_pages();
    let rt = Runtime::new(g, d);
    let mut r = Registry::new(Switches::default());
    assert!(r.add(&Views(Arc::clone(&meet))).unwrap());
    if join {
        assert!(r.add(&Joiner).unwrap());
    }
    let plan = r
        .build(&Remap::new(&[(&points::RENDER_GAME_VIEWS, VIEWS)]))
        .unwrap();
    plan.install(&rt).unwrap();
    let scene = SceneThread::spawn(&rt).unwrap();
    Rig { rt, meet, scene }
}

fn entry_cpu() -> CpuAbi {
    CpuAbi {
        esp: STACK_TOP - 0x100,
        ..Default::default()
    }
}

impl Rig {
    fn set(&self, round: u32, mode: u32) {
        let mut m = self.rt.memory();
        m.set_u32(ROUND, round).unwrap();
        m.set_u32(MODE, mode).unwrap();
    }

    fn live(&self, at: u32) -> u32 {
        self.rt.memory().u32(at).unwrap()
    }

    fn sum(&self) -> u32 {
        (0..ARRAY_WORDS)
            .map(|i| self.live(ARRAY + 4 * i))
            .fold(0, u32::wrapping_add)
    }

    /// A frame in `mode` that ends without the tick (a refusal).
    fn refused(&mut self, round: u32, mode: u32) -> Outcome {
        self.set(round, mode);
        assert_eq!(
            self.scene
                .launch(&self.rt, entry_cpu(), VIEWS, &[], round.into()),
            Launch::Launched
        );
        self.scene.join().unwrap().outcome
    }
}

fn rounds() -> u32 {
    120
}

/// The physical page (folded) of `va`.
fn page(g: &Guest, va: u32) -> u32 {
    g.fold_address(va).unwrap() & !0xfff
}

/// P2 and the frozen view: each round the frame reads the array, waits
/// while the tick adds to every word of it and writes another page, and
/// reads it again; both reads are the frozen array's, its stores stay in
/// its view, and the live Guest's write watch shows only the tick's pages.
#[test]
fn the_scene_thread_reads_a_frozen_view_and_never_writes_live_ram() {
    let mut r = rig(false);
    let watch = {
        let mut g = r.rt.memory();
        let w = g.subscribe_writes("p2");
        g.watch_writes(w, CONTIGUOUS_BASE, runtime::guest::RAM_SIZE as u32)
            .unwrap();
        w
    };
    let out_page = page(&r.rt.memory(), OUT);
    let (tick_pages, frame_pages): (BTreeSet<u32>, BTreeSet<u32>) = {
        let g = r.rt.memory();
        let tick = (0..ARRAY_WORDS / 1024)
            .map(|p| page(&g, ARRAY + p * 0x1000))
            .chain([page(&g, ROUND), page(&g, TICK)]);
        let frame = [page(&g, OUT), page(&g, STACK_TOP - 0x1000)];
        (tick.collect(), frame.into_iter().collect())
    };
    for k in 1..=rounds() {
        r.set(k, MODE_SUM);
        let frozen = r.sum();
        assert_eq!(
            r.scene.launch(&r.rt, entry_cpu(), VIEWS, &[], k.into()),
            Launch::Launched
        );
        assert!(
            wait_for(&r.meet.started, k),
            "round {k}: the frame never started"
        );
        if k == 1 {
            // Never a wait: a second fork while one runs is skipped.
            assert_eq!(
                r.scene.launch(&r.rt, entry_cpu(), VIEWS, &[], 0),
                Launch::Busy
            );
        }
        {
            let mut m = r.rt.memory();
            for i in 0..ARRAY_WORDS {
                let v = m.u32(ARRAY + 4 * i).unwrap();
                m.set_u32(ARRAY + 4 * i, v.wrapping_add(1)).unwrap();
            }
            m.set_u32(TICK, k).unwrap();
        }
        r.meet.mutated.store(k, Ordering::Release);
        let done = r.scene.join().unwrap();
        assert_eq!(done.frame, u64::from(k));
        assert!(
            matches!(done.outcome, Outcome::Published { .. }),
            "round {k}: {:?}",
            done.outcome
        );
        let exec = r.scene.executor().unwrap();
        {
            let view = exec.runtime().memory();
            assert_eq!(
                view.u32(OUT).unwrap(),
                frozen,
                "round {k}: the first read is the frozen array's"
            );
            assert_eq!(
                view.u32(OUT + 4).unwrap(),
                frozen,
                "round {k}: the read after the tick is too"
            );
            assert_eq!(view.u32(OUT + 8).unwrap(), k);
        }
        let written: BTreeSet<u32> = exec
            .written()
            .iter()
            .map(|w| w.physical | CONTIGUOUS_BASE)
            .collect();
        assert!(
            written.contains(&out_page),
            "round {k}: the view's stores are collected: {written:x?}"
        );
        assert_eq!(
            r.sum(),
            frozen.wrapping_add(ARRAY_WORDS),
            "round {k}: the tick's stores are live"
        );
        for at in [OUT, OUT + 4, OUT + 8] {
            assert_eq!(r.live(at), 0, "round {k}: no frame store reaches live RAM");
        }
        let dirty: BTreeSet<u32> =
            r.rt.memory()
                .take_dirty(watch)
                .unwrap()
                .into_iter()
                .flat_map(|d| (d.addr..d.addr + d.len).step_by(0x1000))
                .collect();
        assert!(
            dirty.is_subset(&tick_pages),
            "round {k}: live pages written beyond the tick's: {dirty:x?}"
        );
        assert!(dirty.is_disjoint(&frame_pages), "round {k}");
    }
    assert_eq!(
        r.meet.on_scene.load(Ordering::Acquire),
        rounds(),
        "every frame ran on the scene thread"
    );
    assert_eq!(r.scene.counter("scene_published"), u64::from(rounds()));
    assert_eq!(r.scene.counter("scene_busy_skips"), 1);
}

/// P7: an override not on the list, a kernel import, and a chain another
/// feature joined are each refused by name, unpublished and counted; the
/// third turns overlap off for the session, and every frame after is
/// serial with that reason counted.
#[test]
fn a_refusal_is_named_unpublished_and_counted_and_three_turn_overlap_off() {
    let mut r = rig(false);
    assert_eq!(
        r.refused(1, MODE_XAPI),
        Outcome::Refused {
            name: "XapiThing".into()
        }
    );
    let exec = r.scene.executor().unwrap();
    assert!(exec.context().live_continuations().is_empty());
    assert_eq!(
        r.refused(2, MODE_KERNEL),
        Outcome::Refused {
            name: "KeQuerySystemTime".into()
        }
    );
    assert_eq!(r.scene.counter("scene_refused:XapiThing"), 1);
    assert_eq!(r.scene.counter("scene_refused:KeQuerySystemTime"), 1);
    assert_eq!(r.scene.policy().off(), None);
    assert_eq!(
        r.refused(3, MODE_XAPI),
        Outcome::Refused {
            name: "XapiThing".into()
        }
    );
    let off = r
        .scene
        .policy()
        .off()
        .expect("three refusals turn overlap off")
        .to_string();
    assert_eq!(
        off,
        format!("overlap off: {SESSION_REFUSALS} refusals, the last XapiThing")
    );
    r.set(4, MODE_SUM);
    assert_eq!(
        r.scene.launch(&r.rt, entry_cpu(), VIEWS, &[], 4),
        Launch::Serial(off.clone())
    );
    assert_eq!(r.scene.counter(&format!("serial_reasons:{off}")), 1);
    assert_eq!(r.scene.counter("scene_refused"), 3);
    assert_eq!(r.scene.counter("scene_published"), 0);
    assert_eq!(r.live(OUT), 0);
    // A new session runs frames again.
    r.scene.new_session();
    r.meet.mutated.store(5, Ordering::Release);
    r.set(5, MODE_SUM);
    assert_eq!(
        r.scene.launch(&r.rt, entry_cpu(), VIEWS, &[], 5),
        Launch::Launched
    );
    assert!(matches!(
        r.scene.join().unwrap().outcome,
        Outcome::Published { .. }
    ));
}

/// The frame step's chain runs on the scene thread under its own name
/// only: another feature's hook there renames the chain and refuses it
/// before anything in it runs.
#[test]
fn a_chain_another_feature_joined_is_refused_by_its_name() {
    let mut r = rig(true);
    let name = "plan:RENDER_GAME_VIEWS[render-frame,zz-joiner]".to_string();
    assert_eq!(
        r.refused(1, MODE_SUM),
        Outcome::Refused { name: name.clone() }
    );
    assert_eq!(
        r.meet.ran.load(Ordering::Acquire),
        0,
        "nothing in the refused chain ran"
    );
    assert_eq!(r.scene.counter(&format!("scene_refused:{name}")), 1);
}
