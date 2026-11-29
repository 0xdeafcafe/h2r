//! Invented tables on a fake guest: the record layout the adapter writes.
use super::*;
use guest_layout::testing::FakeGuest;
use hs::fixture::{Builtin, Exe, Tables};
use hs::vm::mock::{Policy, RecordingEngine};
use hs::vm::{Cell, Engine, EngineCall, Pass, VmImage};

const POOL: u32 = 0x0053_0000;
const BITMAP: u32 = 0x0053_0800;
const DATA: u32 = 0x0053_1000;
const SLOTS: u32 = 4;
const VOID: u16 = 4;
const SHORT: u16 = 7;
const PROBE: u16 = 30;

/// Every engine call parks, as the game's adapter does.
struct Parks(RecordingEngine);
impl Engine for Parks {
    fn game_time(&self) -> i32 {
        self.0.game_time()
    }
    fn random_seed(&mut self) -> &mut u32 {
        self.0.random_seed()
    }
    fn call(&mut self, _: EngineCall<'_>) -> Result<Cell, EngineError> {
        Err(EngineError::Pending)
    }
    fn object_type(&mut self, o: u32) -> Option<u8> {
        self.0.object_type(o)
    }
    fn object_from_name(&mut self, n: i16) -> u32 {
        self.0.object_from_name(n)
    }
    fn object_list_new(&mut self, o: &[u32]) -> u32 {
        self.0.object_list_new(o)
    }
    fn object_list_from_ai(&mut self, a: u32) -> u32 {
        self.0.object_list_from_ai(a)
    }
}

fn guest() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(0x004f_9000, 0x1000).map(POOL, 0x1000).map(DATA, SLOTS * RECORD);
    g.put_u32(THREADS, POOL);
    g.put_u32(POOL + layout::MAXIMUM_COUNT, SLOTS)
        .put_u32(POOL + layout::ELEMENT_SIZE, RECORD)
        .put_u32(POOL + layout::DATA, DATA)
        .put_u32(POOL + layout::BITMAP, BITMAP)
        .put_u32(POOL + layout::NEXT_SALT, 0x8000);
    // A stale guest thread in slot 3 the VM does not have.
    g.put_u16(DATA + 3 * RECORD, 0x9999).put_u32(BITMAP, 1 << 3);
    g.put_u32(POOL + layout::HIGH_WATER, 4).put_u32(POOL + layout::ACTIVE_COUNT, 1);
    g
}

#[test]
fn a_parked_call_is_laid_out_on_the_mirrored_record_and_answered_from_it() {
    let mut exe = Exe::default();
    exe.builtins.resize(PROBE as usize + 1, Builtin::default());
    exe.builtins[PROBE as usize] = Builtin { returns: SHORT, flags: 0, parameters: vec![SHORT, SHORT], usage: None };
    let mut catalog = exe.catalog();
    let mut t = Tables::new();
    let (a, b) = (t.value(SHORT, 5), t.value(SHORT, 6));
    let probe = t.call(PROBE, "probe", SHORT, &[a, b]);
    t.global_definition("g", SHORT, probe);
    let (a, b) = (t.value(SHORT, 7), t.value(SHORT, 8));
    let probe = t.call(PROBE, "probe", VOID, &[a, b]);
    t.script("main", 0, VOID, probe);
    let scenario = t.scenario();
    catalog.observe(&scenario).unwrap();
    let image = VmImage::without_stubs();
    let mut vm = hs::vm::Vm::new(&scenario, &catalog, &image);
    let mut e = Parks(RecordingEngine::new(Policy::Neutral));
    let mut g = guest();

    assert_eq!(vm.initialize(&mut e).unwrap(), Pass::Pending);
    let call = vm.pending().unwrap().clone();
    mirror(&mut g, &vm).unwrap();
    assert_eq!(g.u16(DATA + 3 * RECORD).unwrap(), 0, "the stale slot is freed");
    let r = DATA + u32::from(call.thread) * RECORD;
    assert_eq!(g.u16(r).unwrap(), call.salt);
    assert_eq!(g.u8(r + CATEGORY).unwrap(), 1, "the global-initializer thread");

    let guest_call = provision(&mut g, &call, 0, 0, &[]).unwrap();
    assert_eq!(guest_call, GuestCall::new(call.evaluate).reserve(0).args([
        u32::from(PROBE),
        (u32::from(call.salt) << 16) | u32::from(call.thread),
        0,
    ]));
    let frame = g.u32(r + FRAME).unwrap();
    assert_eq!(frame, r + CALL);
    assert_eq!(g.u32(frame + PARENT).unwrap(), r + ROOT);
    assert_eq!(g.u32(frame + EXPR).unwrap(), call.expr.0);
    assert_eq!(g.u32(frame + LOCALS).unwrap(), 5);
    assert_eq!(g.u32(frame + LOCALS + 4).unwrap(), 6);
    assert_eq!(g.u16(frame + LOCALS + 8).unwrap(), 2, "the cursor is past every argument");

    // Before the evaluator returned, the frame is still up.
    assert!(matches!(answer(&g, &call).unwrap(), Answer::Failed(_)));
    // The evaluator's 0x209ae0: write through the parent's destination, pop.
    let dest = g.u32(r + ROOT + DEST).unwrap();
    g.put_u32(dest, 11).put_u32(r + FRAME, r + ROOT);
    let got = answer(&g, &call).unwrap();
    assert_eq!(got, Answer::AtNodeType(Cell(11)));
    assert_eq!(vm.resume(&mut e, got).unwrap(), Pass::Done);
    assert_eq!(vm.global(0), Some(Cell(11)));

    // The startup thread parks on its call; the mirror shows it.
    assert_eq!(vm.update(&mut e), Pass::Pending);
    let call = vm.pending().unwrap().clone();
    mirror(&mut g, &vm).unwrap();
    let r = DATA + u32::from(call.thread) * RECORD;
    assert_eq!((g.u8(r + CATEGORY).unwrap(), g.u16(r + SCRIPT).unwrap()), (0, 0));
    assert_eq!(g.u32(r + WAKE).unwrap(), 0);
    assert_eq!(g.u32(r + FRAME).unwrap(), r + ROOT);
}

#[test]
fn a_string_argument_is_the_string_data_address_plus_its_offset() {
    let mut g = guest();
    g.map(0x0090_0000, 0x1000);
    g.put_u16(DATA, 0x8000).put_u32(BITMAP, 1);
    let call = PendingCall {
        index: PROBE,
        evaluate: 0x0020_0000,
        expr: hs::Datum(0),
        thread: 0,
        salt: 0x8000,
        return_type: HsType::VOID,
        node_type: HsType::VOID,
        parameters: vec![HsType::STRING.0, HsType::SHORT.0],
        arguments: vec![Cell(0x24), Cell(7)],
    };
    let guest_call = provision(&mut g, &call, 0, 0x0090_0000, &[]).unwrap();
    let frame = DATA + ROOT + LOCALS + 4 + LOCALS;
    assert_eq!(g.u32(frame).unwrap(), 0x0090_0024, "a string is its address");
    assert_eq!(g.u32(frame + 4).unwrap(), 7, "other types go as they are");
    assert_eq!(guest_call.target, 0x0020_0000);
}

/// 03a_oldmombasa: a `cs_`/`ai_` builtin's evaluator creates a command
/// thread (`0x00209520`) or evaluates an expression (`0x00209490`) inside
/// its body. That entry's mirror left the caller's record at its root, so
/// the evaluator's `0x00209ae0` read the root's null parent (`+8` at 0).
#[test]
fn a_reentrant_entry_keeps_the_parked_callers_frames() {
    let mut exe = Exe::default();
    exe.builtins.resize(PROBE as usize + 1, Builtin::default());
    exe.builtins[PROBE as usize] = Builtin { returns: SHORT, flags: 0, parameters: vec![SHORT], usage: None };
    let mut catalog = exe.catalog();
    let mut t = Tables::new();
    let a = t.value(SHORT, 5);
    let outer_probe = t.call(PROBE, "probe", SHORT, &[a]);
    t.global_definition("g", SHORT, outer_probe);
    let b = t.value(SHORT, 9);
    let inner_probe = t.call(PROBE, "probe", SHORT, &[b]);
    t.script("main", 0, VOID, inner_probe);
    let scenario = t.scenario();
    catalog.observe(&scenario).unwrap();
    let image = VmImage::without_stubs();
    let mut vm = hs::vm::Vm::new(&scenario, &catalog, &image);
    let mut e = Parks(RecordingEngine::new(Policy::Neutral));
    let mut g = guest();

    // The outer call's evaluator is running on its record.
    assert_eq!(vm.initialize(&mut e).unwrap(), Pass::Pending);
    let outer = vm.pending().unwrap().clone();
    mirror(&mut g, &vm).unwrap();
    provision(&mut g, &outer, 0, 0, &[]).unwrap();
    let r = DATA + u32::from(outer.thread) * RECORD;

    // It re-enters the VM: an evaluation that parks on its own call.
    vm.set_aside();
    assert!(vm.pending().is_none(), "the outer call is set aside");
    assert_eq!(vm.calls_in_flight().collect::<Vec<_>>(), [outer.thread]);
    let started = vm.start_evaluation(&mut e, inner_probe, Category::Immediate, false).unwrap();
    let hs::vm::Started::Running { slot, pass } = started else { panic!("a call runs on a thread") };
    assert_eq!(pass, Pass::Pending, "the evaluation parks on its own call");
    let inner = vm.pending().unwrap().clone();
    assert_ne!(inner.thread, outer.thread);
    mirror(&mut g, &vm).unwrap();
    assert_eq!(g.u32(r + FRAME).unwrap(), r + CALL, "the caller's frame stays up");
    assert_eq!(g.u32(r + CALL + PARENT).unwrap(), r + ROOT);
    provision(&mut g, &inner, 0, 0, &[]).unwrap();
    let ri = DATA + u32::from(inner.thread) * RECORD;
    let dest = g.u32(ri + ROOT + DEST).unwrap();
    g.put_u32(dest, 3).put_u32(ri + FRAME, ri + ROOT);
    let got = answer(&g, &inner).unwrap();
    assert_eq!(vm.resume(&mut e, got).unwrap(), Pass::Done);
    assert_eq!(vm.finish_immediate(slot), Cell(3));
    mirror(&mut g, &vm).unwrap();
    assert_eq!(g.u32(r + FRAME).unwrap(), r + CALL, "still up after the entry's last mirror");
    vm.take_back();

    // The outer evaluator returns through the frames it left.
    assert_eq!(vm.pending(), Some(&outer));
    assert_eq!(vm.calls_in_flight().count(), 0);
    let parent = g.u32(g.u32(r + FRAME).unwrap() + PARENT).unwrap();
    let dest = g.u32(parent + DEST).unwrap();
    g.put_u32(dest, 11).put_u32(r + FRAME, parent);
    let got = answer(&g, &outer).unwrap();
    assert_eq!(vm.resume(&mut e, got).unwrap(), Pass::Done);
    assert_eq!(vm.global(0), Some(Cell(11)));
}
