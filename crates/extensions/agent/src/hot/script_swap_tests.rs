//! A made level with two scripts, one of them waiting, in invented guest
//! memory: swapped as the game's is, and run on the real machine over what
//! that memory then holds.

use guest_layout::datum::layout;
use guest_layout::testing::FakeGuest;
use hs::fixture::{Builtin, Exe, TYPES, Tables};
use hs::vm::mock::{Policy, RecordingEngine};
use hs::vm::{Native, Vm, VmImage};

use super::*;

const BASE: u32 = 0x0900_0000;
const ROOM: u32 = 0x0b00_0000;
const ARRAY: u32 = 0x0a00_0000;
/// The invented executable's section and its builtins' descriptors.
const SECTION: u32 = 0x0020_0000;
const DESCRIPTORS: u32 = 0x0046_0000;

const BEGIN: u16 = 0;
const SLEEP: u16 = 19;
const SAY: u16 = 27;
const LOG: u16 = 28;
const VOID: u16 = 4;
const SHORT: u16 = 7;
const STRING: u16 = 9;

fn exe() -> Exe {
    let mut types: Vec<String> = (0..TYPES).map(|i| format!("t{i}")).collect();
    for (i, name) in [(2, "function_name"), (3, "passthrough"), (4, "void"), (5, "boolean"), (6, "real"), (7, "short"), (8, "long"), (9, "string"), (10, "script"), (11, "invented_volume")] {
        types[i] = name.to_owned();
    }
    let mut builtins = vec![Builtin::default(); 30];
    let made = |returns, flags, parameters: &[u16]| Builtin { returns, flags, parameters: parameters.to_vec(), usage: None };
    builtins[usize::from(BEGIN)] = made(3, 2, &[]);
    builtins[usize::from(SLEEP)] = made(VOID, 2, &[]);
    builtins[usize::from(SAY)] = made(VOID, 0, &[STRING]);
    builtins[usize::from(LOG)] = made(VOID, 0, &[SHORT]);
    builtins[29] = made(VOID, 0, &[11]);
    Exe { types, builtins, external_type: 6, ..Exe::default() }
}

/// `waits` logs 1, sleeps ten ticks and logs 2; `beat` logs 5 at each of
/// its turns; `count` is a global. `free` node slots are unused.
fn tables(free: usize) -> Tables {
    let mut t = Tables::new();
    let four = t.value(SHORT, 4);
    t.global_definition("count", SHORT, four);
    let mut log = |t: &mut Tables, n| {
        let n = t.value(SHORT, n);
        t.call(LOG, "log", VOID, &[n])
    };
    let (one, two, five) = (log(&mut t, 1), log(&mut t, 2), log(&mut t, 5));
    let ten = t.value(SHORT, 10);
    let sleep = t.call(SLEEP, "sleep", VOID, &[ten]);
    let waits = t.call(BEGIN, "begin", VOID, &[one, sleep, two]);
    t.script("waits", 0, VOID, waits);
    t.script("beat", 2, VOID, five);
    for _ in 0..free {
        t.free();
    }
    t
}

struct Made {
    g: FakeGuest,
    next: u32,
    room: u32,
    given: Vec<u32>,
}

impl Level for Made {
    fn memory(&mut self) -> &mut Guestish<'_> {
        &mut self.g
    }
    fn take(&mut self, _: u32, stride: u32, count: u32) -> Result<u32, String> {
        let bytes = (stride * count).next_multiple_of(16);
        if bytes > self.room {
            return Err("the arena is full".into());
        }
        let at = self.next;
        self.room -= bytes;
        self.next += bytes;
        self.g.map(at, bytes);
        Ok(at)
    }
    fn give_back(&mut self, at: u32) {
        self.given.push(at);
    }
}

/// The machine over the tables in memory, as the engine keeps it.
struct Runs {
    state: Vec<u8>,
    engine: RecordingEngine,
    tick: i32,
    refuse: Option<&'static str>,
    busy: bool,
}

impl Runs {
    fn over<T>(m: &Guestish<'_>, state: Option<&[u8]>, f: impl FnOnce(&mut Vm<'_>) -> T) -> Result<T, String> {
        let scenario = Scenario::read_memory(BASE, &reader(m)).map_err(|e| e.to_string())?;
        let catalog = catalog(m, &scenario).map_err(|e| e.message)?;
        let image = VmImage::without_stubs();
        let mut vm = Vm::new(&scenario, &catalog, &image);
        if let Some(state) = state {
            vm.import_state(VmState::decode(state).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        }
        Ok(f(&mut vm))
    }

    fn run(&mut self, m: &Guestish<'_>, ticks: i32) {
        let (engine, tick) = (&mut self.engine, &mut self.tick);
        let held = (!self.state.is_empty()).then_some(self.state.as_slice());
        self.state = Self::over(m, held, |vm| {
            if held.is_none() {
                vm.initialize(engine).unwrap();
            }
            for _ in 0..ticks {
                engine.time = *tick;
                vm.update(engine);
                *tick += 1;
            }
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            vm.export_state().encode()
        })
        .unwrap();
    }

    /// `(tick, number)` of each `log` but the beat's.
    fn logs(&self) -> Vec<(i32, u32)> {
        let calls = self.engine.log.iter().filter(|c| c.index == LOG);
        calls.map(|c| (c.tick, c.arguments[0])).filter(|&(_, n)| n != 5).collect()
    }
}

impl Machine for Runs {
    fn busy(&self) -> Option<String> {
        self.busy.then(|| "a script is in the middle of a call".to_owned())
    }
    fn save(&self) -> Vec<u8> {
        self.state.clone()
    }
    fn restore(&mut self, m: &Guestish<'_>, state: &[u8]) -> Result<(), String> {
        if let Some(why) = self.refuse.take() {
            return Err(why.into());
        }
        Self::over(m, Some(state), |_| ())?;
        self.state = state.to_vec();
        Ok(())
    }
}

/// The level loaded and run for four ticks: `waits` is in its sleep.
fn level(free: usize) -> (Made, Runs) {
    let mut g = FakeGuest::new();
    g.put(SECTION, &exe().xbe()[0x400..]);
    for (index, native) in [(BEGIN, 0), (SLEEP, 8)] {
        g.put_u32(DESCRIPTORS + u32::from(index) * 0x40 + 4, Native::BY_ADDRESS[native].0);
    }
    let mut payload = vec![0u8; 0x3000];
    tables(free).write(&mut payload, BASE, 0x240);
    g.put(BASE, &payload).put_u32(points::SCENARIO.base, BASE);
    // The syntax array as the load leaves it.
    g.map(ARRAY, 0x2000);
    let bitmap = ARRAY + layout::HEADER_SIZE;
    DatumArray::at(ARRAY).initialize(&mut g, 0x0045_6228, hs_syntax::RETAIL_CAPACITY as i32, 0x14, 0, 0, bitmap).unwrap();
    g.put_u32(hs_syntax::NODES, ARRAY);
    attach_nodes(&mut g, BASE).unwrap();
    let mut engine = RecordingEngine::new(Policy::Neutral);
    engine.keep = 1000;
    let mut runs = Runs { state: Vec::new(), engine, tick: 0, refuse: None, busy: false };
    runs.run(&g, 4);
    assert_eq!(runs.logs(), [(0, 1)]);
    (Made { g, next: ROOM, room: 1 << 20, given: vec![] }, runs)
}

fn ask(source: &str) -> SwapParams {
    SwapParams { source: source.into(), ..SwapParams::default() }
}

const NEW: &str = "(script startup waits (begin (log 11) (sleep 10) (log 12)))";

fn live(m: &Guestish<'_>) -> i32 {
    DatumArray::at(ARRAY).header(m).unwrap().active_count
}

#[test]
fn a_waiting_script_is_swapped_in_place_and_the_other_goes_on() {
    let (mut level, mut runs) = level(64);
    let before = live(&level.g);
    let r = swap(&mut level, &mut runs, &ask(NEW), 4).unwrap();
    assert!(r.applied && r.moved.is_empty(), "{r:?}");
    assert_eq!((r.scripts[0].name.as_str(), r.scripts[0].stands), ("waits", Stands::StartsAgain));
    assert_eq!(live(&level.g), before + r.nodes as i32, "the guest's array knows the new nodes");
    runs.run(&level.g, 12);
    assert_eq!(runs.logs(), [(0, 1), (4, 11), (14, 12)]);
    let beats = runs.engine.log.iter().filter(|c| c.index == LOG && c.arguments[0] == 5).count();
    assert_eq!(beats, 16, "the other script missed no turn");
}

#[test]
fn a_waiting_script_can_be_left_to_finish() {
    let (mut level, mut runs) = level(64);
    let r = swap(&mut level, &mut runs, &SwapParams { threads: SwapThreads::Finish, ..ask(NEW) }, 4).unwrap();
    assert_eq!(r.scripts[0].stands, Stands::Finishing);
    runs.run(&level.g, 12);
    assert_eq!(runs.logs(), [(0, 1), (10, 2)]);
    // It has ended. Asked to, it runs once more.
    let again = SwapParams { run_finished: true, ..ask("(script startup waits (log 13))") };
    assert_eq!(swap(&mut level, &mut runs, &again, 16).unwrap().scripts[0].stands, Stands::StartsAgain);
    runs.run(&level.g, 1);
    assert_eq!(runs.logs().last(), Some(&(16, 13)));
}

#[test]
fn a_script_as_the_level_has_it_runs_once_more_when_asked() {
    let (mut level, mut runs) = level(64);
    let source = "(script startup waits (log 13))";
    swap(&mut level, &mut runs, &ask(source), 4).unwrap();
    runs.run(&level.g, 12);
    assert_eq!(runs.logs(), [(0, 1), (4, 13)]);
    let r = swap(&mut level, &mut runs, &ask(source), 16).unwrap();
    assert!(!r.applied && r.scripts.is_empty(), "a save starts nothing: {r:?}");
    let was = bytes(&level);
    let r = swap(&mut level, &mut runs, &SwapParams { run_finished: true, ..ask(source) }, 16).unwrap();
    assert!(r.applied && r.nodes == 0, "{r:?}");
    assert_eq!((r.scripts[0].name.as_str(), r.scripts[0].stands), ("waits", Stands::StartsAgain));
    assert_eq!(r.line(), "Swapped in place at tick 16: waits started again");
    assert!(bytes(&level) == was, "no table is written");
    runs.run(&level.g, 1);
    assert_eq!(runs.logs().last(), Some(&(16, 13)));
}

#[test]
fn tables_with_no_room_move_to_the_arena_and_the_next_swap_fits() {
    let (mut level, mut runs) = level(0);
    let say = |text: &str| SwapParams { builtins: [(SAY, "say".to_owned())].into(), ..ask(&format!("(script startup waits (begin (say \"{text}\") (log 21)))")) };
    let r = swap(&mut level, &mut runs, &say("hello there"), 4).unwrap();
    assert_eq!(r.moved, ["scripts", "text"]);
    assert!(level.g.u32(BASE + NODES + 4).unwrap() >= ROOM && level.g.u32(BASE + STRINGS + 4).unwrap() >= ROOM);
    runs.run(&level.g, 1);
    assert_eq!(runs.logs().last(), Some(&(4, 21)));
    let r = swap(&mut level, &mut runs, &say("something else"), 5).unwrap();
    assert!(r.applied && r.moved.is_empty(), "{r:?}");
}

#[test]
fn a_new_script_starts_and_takes_a_row_of_the_list() {
    let (mut level, mut runs) = level(64);
    let r = swap(&mut level, &mut runs, &ask("(script startup hello (log 31))"), 4).unwrap();
    assert_eq!((r.scripts[0].added, r.scripts[0].stands), (true, Stands::Starts));
    assert!(r.moved.contains(&"list of scripts".to_owned()), "{r:?}");
    runs.run(&level.g, 1);
    assert_eq!(runs.logs(), [(0, 1), (4, 31)]);
}

/// Every byte of the level's memory a swap may write, and its pairs.
fn bytes(level: &Made) -> Vec<u8> {
    let mut all = vec![0; 0x3000];
    level.g.read(BASE, &mut all).unwrap();
    all
}

#[test]
fn what_cannot_go_in_changes_nothing_and_offers_the_load() {
    let (mut made, mut runs) = level(64);
    let (was, state) = (bytes(&made), runs.state.clone());
    for (source, says) in [("(global real count 1)", "type of the global count"), ("(global short other 1)", "new global")] {
        let e = swap(&mut made, &mut runs, &ask(source), 4).unwrap_err();
        assert_eq!((e.code, e.data.as_ref().unwrap()["reload"].as_bool()), (REFUSED, Some(true)));
        assert!(e.message.contains(says), "{}", e.message);
    }
    let e = swap(&mut made, &mut runs, &ask("(script startup waits\n  (nothing_like_it))"), 4).unwrap_err();
    assert_eq!((e.code, &e.data.unwrap()["problems"][0]["line"]), (code::INVALID_PARAMS, &json!(2)));
    runs.busy = true;
    assert_eq!(swap(&mut made, &mut runs, &ask(NEW), 4).unwrap_err().code, code::UNAVAILABLE);
    runs.busy = false;
    let r = swap(&mut made, &mut runs, &SwapParams { check: true, ..ask(NEW) }, 4).unwrap();
    assert!(!r.applied && r.nodes > 0);
    assert!(bytes(&made) == was && runs.state == state);

    // A full arena.
    let (mut made, mut runs) = level(0);
    made.room = 64;
    let was = bytes(&made);
    let e = swap(&mut made, &mut runs, &ask(NEW), 4).unwrap_err();
    assert!(e.message.contains("no room to move them"), "{}", e.message);
    assert!(bytes(&made) == was);
}

#[test]
fn a_machine_that_does_not_take_them_is_put_back() {
    let (mut level, mut runs) = level(64);
    let (was, nodes) = (bytes(&level), live(&level.g));
    runs.refuse = Some("no thread records left");
    let e = swap(&mut level, &mut runs, &ask(NEW), 4).unwrap_err();
    assert!(e.message.contains("no thread records left"), "{}", e.message);
    assert!(bytes(&level) == was && live(&level.g) == nodes);
    runs.run(&level.g, 12);
    assert_eq!(runs.logs(), [(0, 1), (10, 2)], "the level goes on as it was");
}

#[test]
fn a_name_the_editor_knows_resolves() {
    let (mut level, mut runs) = level(64);
    let source = "(script static void helper (enter beach))";
    let builtins: std::collections::BTreeMap<u16, String> = [(29, "enter".to_owned())].into();
    let unknown = SwapParams { builtins: builtins.clone(), ..ask(source) };
    assert_eq!(swap(&mut level, &mut runs, &unknown, 4).unwrap_err().code, code::INVALID_PARAMS);
    let named = agent_proto::hs::Named { ty: "invented_volume".into(), name: "beach".into(), value: 0x0003_0000 };
    let r = swap(&mut level, &mut runs, &SwapParams { names: vec![named], ..unknown }, 4).unwrap();
    assert_eq!(r.scripts[0].stands, Stands::WhenCalled);
}
