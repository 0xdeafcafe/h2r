//! The direct-call decision (`lowering::direct`): which control transfers
//! are sites, which callees a module offers and how a dynamic one is found,
//! the block's layout on both targets, and the enter and back recipes
//! through the model: every failed test changes nothing, a passing one
//! records, counts and nests exactly as the runner would have.

use std::collections::BTreeSet;

use ir::{CallKind, Control, Dest, Target, Value, Width};
use lowering::direct::{self, Callee, Callees, Entry, Layout, Site, Thunk, abi, back, enter, enter_host, is_host, search};
use lowering::model::{Memory, Ran, run};

#[test]
fn the_block_layouts_are_the_runtimes() {
    // wasm32, as the wasm tier's contract states it.
    let w = Layout::WASM32;
    assert_eq!((w.ctx_preempt, w.ctx_direct), (0, 4));
    assert_eq!((w.live, w.thunk, w.budget, w.depth, w.cap, w.frames, w.size), (0, 8, 24, 32, 36, 48, 1080));
    // A 64-bit host, as h2gen.h's H2Direct (56 + 16 * 64 + 8).
    let n = Layout::NATIVE64;
    assert_eq!((n.ctx_preempt, n.ctx_direct), (0, 8));
    assert_eq!((n.live, n.pcmap, n.thunk, n.text_lo, n.text_hi), (0, 8, 16, 24, 28));
    assert_eq!((n.budget, n.depth, n.cap, n.gate, n.frames, n.view, n.size), (32, 40, 44, 48, 56, 1080, 1088));
}

#[test]
fn calls_back_to_a_selector_and_tail_jumps_are_sites() {
    let sel: BTreeSet<u32> = [0x1010].into();
    let dynv = || Target::Dynamic(Value::Const { width: Width::W32, bits: 0x5000 });
    let call = |target, continuation| Control::Call { target, continuation, returns: true, kind: CallKind::Direct };
    assert_eq!(
        direct::site(&call(Target::Direct(0x4000), 0x1010), &sel),
        Some(Site::Call { callee: Callee::Static(0x4000), continuation: 0x1010 })
    );
    assert_eq!(
        direct::site(&call(dynv(), 0x1010), &sel),
        Some(Site::Call { callee: Callee::Dynamic, continuation: 0x1010 })
    );
    // A continuation that is no selector of the caller: the runner's.
    assert_eq!(direct::site(&call(Target::Direct(0x4000), 0x1020), &sel), None);
    let jump = |target, tail| Control::Jump { target, tail, kind: CallKind::Direct };
    assert_eq!(direct::site(&jump(Target::Direct(0x4000), true), &sel), Some(Site::Jump { callee: Callee::Static(0x4000) }));
    assert_eq!(direct::site(&jump(dynv(), false), &sel), Some(Site::Jump { callee: Callee::Dynamic }));
    assert_eq!(direct::site(&jump(Target::Direct(0x1010), false), &sel), None, "a local jump");
    assert_eq!(direct::site(&Control::Next, &sel), None);
    assert_eq!(direct::site(&Control::Return { target: Value::Const { width: Width::W32, bits: 0 }, cleanup: 0 }, &sel), None);
    assert_eq!(direct::tail(Dest { pc: 0x4000, tail: true }), Some(Site::Jump { callee: Callee::Static(0x4000) }));
    assert_eq!(direct::tail(Dest::local(0x1010)), None);
    assert_eq!(Site::Jump { callee: Callee::Dynamic }.kind(), abi::JUMP);
}

#[test]
fn callees_are_function_entries_by_row_and_a_lookup_finds_exactly_them() {
    // Rows sorted by address: (address, function, owner).
    let rows: Vec<(u32, bool, u32)> = (0..37u32).map(|i| (0x1000 + 0x40 * i, i % 3 != 1, i / 2)).collect();
    let c = Callees::new(rows.iter().copied());
    for (r, &(a, f, o)) in rows.iter().enumerate() {
        let want = f.then_some(Entry { index: r as u32 + 1, owner: o });
        assert_eq!(c.get(a), want, "{a:#x}");
        assert_eq!(c.get(a + 4), None);
    }
    let s = search(&c);
    for pc in (0xff0..0x1000 + 0x40 * 38).step_by(4) {
        assert_eq!(s.find(pc), c.get(pc), "{pc:#x}");
    }
    fn leaves(s: &direct::Search) -> usize {
        match s {
            direct::Search::Leaf(r) => {
                assert!(r.len() <= direct::LEAF);
                1
            }
            direct::Search::Split { lo, hi, .. } => leaves(lo) + leaves(hi),
        }
    }
    assert!(leaves(&s) > 1);
    assert_eq!(search(&Callees::default()).find(0x1000), None);
}

const CTX: u64 = 0x100;
const PREEMPT: u64 = 0x180;
const BLOCK: u64 = 0x1000;
const LIVE: u64 = 0x2000;
const CPU: u64 = 0x3000;
const THUNK: u64 = 0xdead;

/// A context, its block and an entry table where index 3 is live, 4 is
/// the thunk and 5 is 0.
fn world(l: &Layout) -> Memory {
    let mut m = Memory::default();
    let ptr = |m: &mut Memory, at: u64, v: u64| m.write(at, l.pointer, v);
    ptr(&mut m, CTX + u64::from(l.ctx_preempt), PREEMPT);
    ptr(&mut m, CTX + u64::from(l.ctx_direct), BLOCK);
    ptr(&mut m, BLOCK + u64::from(l.live), LIVE);
    ptr(&mut m, BLOCK + u64::from(l.thunk), THUNK);
    m.set_u64(BLOCK + u64::from(l.budget), 100);
    m.set_u32(BLOCK + u64::from(l.depth), 2);
    m.set_u32(BLOCK + u64::from(l.cap), 32);
    ptr(&mut m, LIVE + 3 * u64::from(l.pointer), 0x7777);
    ptr(&mut m, LIVE + 4 * u64::from(l.pointer), THUNK);
    m
}

const LAYOUTS: [Layout; 2] = [Layout::WASM32, Layout::NATIVE64];

#[test]
fn enter_records_the_frame_and_takes_a_level_and_a_transfer() {
    for l in LAYOUTS {
        let mut m = world(&l);
        let r = enter(&l, Thunk::Refused);
        assert_eq!(run(&r, &mut m, &[CTX, 3, u64::from(abi::CALL), 0x4000, 0x1010, 0xff00]), Ran::Done(2));
        let f = BLOCK + u64::from(l.frames) + 2 * u64::from(direct::FRAME_SIZE);
        assert_eq!((m.u32(f), m.u32(f + 4), m.u32(f + 8), m.u32(f + 12)), (abi::CALL, 0x4000, 0x1010, 0xff00));
        assert_eq!(m.u32(BLOCK + u64::from(l.depth)), 3);
        assert_eq!(m.u64(BLOCK + u64::from(l.budget)), 99);
    }
}

#[test]
fn enter_refuses_having_changed_nothing() {
    for l in LAYOUTS {
        let cases: Vec<(&str, u64, Box<dyn Fn(&mut Memory)>)> = vec![
            ("no block", 3, Box::new(move |m| m.write(CTX + u64::from(l.ctx_direct), l.pointer, 0))),
            ("no entry table", 3, Box::new(move |m| m.write(BLOCK + u64::from(l.live), l.pointer, 0))),
            ("at the cap", 3, Box::new(move |m| m.set_u32(BLOCK + u64::from(l.cap), 2))),
            ("at MAX_DEPTH", 3, Box::new(move |m| {
                m.set_u32(BLOCK + u64::from(l.cap), 1000);
                m.set_u32(BLOCK + u64::from(l.depth), direct::MAX_DEPTH);
            })),
            ("not live", 5, Box::new(|_| {})),
            ("the thunk", 4, Box::new(|_| {})),
            ("no budget", 3, Box::new(move |m| m.set_u64(BLOCK + u64::from(l.budget), 0))),
            ("a preempt bit", 3, Box::new(|m| m.set_u32(PREEMPT, 1))),
            ("an interrupt queued", 3, Box::new(|m| m.set_u32(PREEMPT, direct::IRQ_QUEUED))),
        ];
        for (what, index, setup) in cases {
            let mut m = world(&l);
            setup(&mut m);
            let before = m.snapshot();
            let r = enter(&l, Thunk::Refused);
            assert_eq!(run(&r, &mut m, &[CTX, index, 1, 0x4000, 0x1010, 0xff00]), Ran::Fallback, "{l:?}: {what}");
            assert_eq!(m.snapshot(), before, "{what}: nothing changed");
        }
        // A tier that invokes the thunk takes it as any callee.
        let mut m = world(&l);
        assert_eq!(run(&enter(&l, Thunk::Callee), &mut m, &[CTX, 4, 1, 0x4000, 0x1010, 0xff00]), Ran::Done(2));
    }
}

/// A target with no function entry (a kernel import, an interior entry):
/// the thunk takes it after the same tests but the element's, recording
/// the frame and taking a level and a transfer as `enter` does; each
/// refusal changes nothing.
#[test]
fn enter_host_makes_enters_tests_but_the_elements() {
    for l in LAYOUTS {
        let r = enter_host(&l);
        let params = [CTX, u64::from(abi::JUMP), 0xfe00_0004, 0, 0xff00];
        let mut m = world(&l);
        assert_eq!(run(&r, &mut m, &params), Ran::Done(2));
        let f = BLOCK + u64::from(l.frames) + 2 * u64::from(direct::FRAME_SIZE);
        assert_eq!((m.u32(f), m.u32(f + 4), m.u32(f + 8), m.u32(f + 12)), (abi::JUMP, 0xfe00_0004, 0, 0xff00));
        assert_eq!(m.u32(BLOCK + u64::from(l.depth)), 3);
        assert_eq!(m.u64(BLOCK + u64::from(l.budget)), 99);
        let cases: Vec<(&str, Box<dyn Fn(&mut Memory)>)> = vec![
            ("no block", Box::new(move |m| m.write(CTX + u64::from(l.ctx_direct), l.pointer, 0))),
            ("no entry table", Box::new(move |m| m.write(BLOCK + u64::from(l.live), l.pointer, 0))),
            ("at the cap", Box::new(move |m| m.set_u32(BLOCK + u64::from(l.cap), 2))),
            ("at MAX_DEPTH", Box::new(move |m| {
                m.set_u32(BLOCK + u64::from(l.cap), 1000);
                m.set_u32(BLOCK + u64::from(l.depth), direct::MAX_DEPTH);
            })),
            ("no budget", Box::new(move |m| m.set_u64(BLOCK + u64::from(l.budget), 0))),
            ("a preempt bit", Box::new(|m| m.set_u32(PREEMPT, 1))),
            ("an interrupt queued", Box::new(|m| m.set_u32(PREEMPT, direct::IRQ_QUEUED))),
        ];
        for (what, setup) in cases {
            let mut m = world(&l);
            setup(&mut m);
            let before = m.snapshot();
            assert_eq!(run(&r, &mut m, &params), Ran::Fallback, "{l:?}: {what}");
            assert_eq!(m.snapshot(), before, "{what}: nothing changed");
        }
    }
}

/// After a passing enter, a tier that cannot call `live[index]` itself
/// asks whether it is the thunk.
#[test]
fn is_host_tells_the_thunk_from_a_handler() {
    for l in LAYOUTS {
        for (index, want) in [(3, 0), (4, 1)] {
            let mut m = world(&l);
            let before = m.snapshot();
            assert_eq!(run(&is_host(&l), &mut m, &[CTX, index]), Ran::Done(want), "{l:?}: index {index}");
            assert_eq!(m.snapshot(), before, "nothing changed");
        }
    }
}

/// The callee's transfer at `cpu + 288` (the wasm frame's), ESP and the
/// block as a call at depth 2 left them.
fn returned(l: &Layout, kind: u32, route: u32, target: u32, event: u32, esp: u32) -> Memory {
    let mut m = world(l);
    let t = CPU + 288;
    m.set_u32(t + u64::from(abi::TRANSFER_KIND), kind);
    m.set_u32(t + u64::from(abi::TRANSFER_ROUTE), route);
    m.set_u32(t + u64::from(abi::TRANSFER_TARGET_PC), target);
    m.set_u32(t + u64::from(abi::TRANSFER_EVENT_ID), event);
    m.set_u32(CPU + u64::from(abi::CPU_ESP), esp);
    m.set_u32(BLOCK + u64::from(l.depth), 3);
    m
}

#[test]
fn back_goes_on_only_after_a_plain_return_to_the_continuation() {
    for l in LAYOUTS {
        let r = back(&l, 288);
        let params = [CPU, CTX, 0x1010, 0xff00, 2];
        let mut m = returned(&l, abi::RETURN, abi::RETURN_TARGET, 0x1010, 0, 0xff04);
        assert_eq!(run(&r, &mut m, &params), Ran::Done(0));
        assert_eq!(m.u32(BLOCK + u64::from(l.depth)), 2, "the caller's depth");
        assert_eq!(m.u64(BLOCK + u64::from(l.budget)), 99);

        let cases: Vec<(&str, Memory)> = vec![
            ("a jump", returned(&l, abi::JUMP, abi::RETURN_TARGET, 0x1010, 0, 0xff04)),
            ("another route", returned(&l, abi::RETURN, 0, 0x1010, 0, 0xff04)),
            ("elsewhere", returned(&l, abi::RETURN, abi::RETURN_TARGET, 0x1014, 0, 0xff04)),
            ("an event", returned(&l, abi::RETURN, abi::RETURN_TARGET, 0x1010, 7, 0xff04)),
            ("ESP at the slot", returned(&l, abi::RETURN, abi::RETURN_TARGET, 0x1010, 0, 0xff00)),
            ("no budget", {
                let mut m = returned(&l, abi::RETURN, abi::RETURN_TARGET, 0x1010, 0, 0xff04);
                m.set_u64(BLOCK + u64::from(l.budget), 0);
                m
            }),
            ("a preempt bit", {
                let mut m = returned(&l, abi::RETURN, abi::RETURN_TARGET, 0x1010, 0, 0xff04);
                m.set_u32(PREEMPT, 1);
                m
            }),
            ("no block", {
                let mut m = returned(&l, abi::RETURN, abi::RETURN_TARGET, 0x1010, 0, 0xff04);
                m.write(CTX + u64::from(l.ctx_direct), l.pointer, 0);
                m
            }),
        ];
        for (what, mut m) in cases {
            let before = m.snapshot();
            assert_eq!(run(&r, &mut m, &params), Ran::Fallback, "{l:?}: {what}");
            assert_eq!(m.snapshot(), before, "{what}: nothing changed");
        }
    }
}
