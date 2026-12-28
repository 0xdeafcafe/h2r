//! A made level with two scripts, one of them waiting, changed while its
//! VM runs. Nothing here is the disc's.

use crate::fixture::Tables;
use crate::vm::mock::{Policy, RecordingEngine};
use crate::vm::{Native, Stands, Threads, Vm, VmImage, VmState};
use crate::{Builtin, Catalog, Options, Scenario};

use super::*;

const VOID: u16 = 4;
const SHORT: u16 = 7;

/// `begin`, `sleep` and a made `log`, at the places the VM knows them by.
fn catalog() -> Catalog {
    let builtin = |evaluate, return_type, flags, parameters: &[u16], name: &str| Builtin {
        descriptor: 0,
        return_type,
        flags,
        evaluate,
        usage: None,
        parameters: parameters.to_vec(),
        name: Some(name.to_owned()),
    };
    let mut functions = vec![builtin(0x0030_0040, VOID, 0, &[], "unused"); 40];
    for (i, f) in functions.iter_mut().enumerate() {
        f.name = Some(format!("unused_{i}"));
    }
    functions[0] = builtin(Native::BY_ADDRESS[0].0, 3, 2, &[], "begin");
    functions[19] = builtin(Native::BY_ADDRESS[8].0, VOID, 2, &[], "sleep");
    functions[27] = builtin(0x0030_0000, VOID, 0, &[STRING], "say");
    functions[28] = builtin(0x0030_0010, VOID, 0, &[SHORT], "log");
    let mut types: Vec<String> = (0..62).map(|i| format!("type{i}")).collect();
    for (i, name) in [(2, "function_name"), (3, "passthrough"), (4, "void"), (5, "boolean"), (6, "real"), (7, "short"), (8, "long"), (9, "string"), (10, "script")] {
        types[i] = name.to_owned();
    }
    Catalog {
        functions,
        types,
        script_kinds: ["startup", "dormant", "continuous", "static", "stub", "command_script"].map(str::to_owned).to_vec(),
        external_global_types: vec![],
    }
}

const WAITS: &str = "(script startup waits (begin (log 1) (sleep (ten)) (log 2)))";

/// `waits` logs 1, sleeps ten ticks and logs 2. `beat` logs 5 every tick
/// it runs. `count` is a global.
fn level(free: usize, spare: usize) -> Scenario {
    let mut t = Tables::new();
    let four = t.value(SHORT, 4);
    t.global_definition("count", SHORT, four);
    let ten = t.value(SHORT, 10);
    t.script("ten", 3, SHORT, ten);
    for _ in 0..free {
        t.free();
    }
    let mut s = t.scenario();
    let source = format!("{WAITS}\n(script continuous beat (log 5))");
    s = crate::compile(&s, &catalog(), &source, &Options::default()).unwrap_or_else(|e| panic!("{e:#?}")).scenario;
    s.strings.resize(s.strings.len() + spare, 0);
    s
}

fn swapped(s: &Scenario, source: &str) -> Plan {
    plan(s, &catalog(), source, &Options::default()).unwrap_or_else(|e| panic!("{source}\n{e:#?}"))
}

fn cannot(s: &Scenario, source: &str) -> String {
    match plan(s, &catalog(), source, &Options::default()) {
        Err(Refusal::Cannot(why)) => why,
        other => panic!("{source}\n{other:#?}"),
    }
}

/// A running level: its tables, its state and what it logged.
struct Running {
    scenario: Scenario,
    state: Option<VmState>,
    engine: RecordingEngine,
    tick: i32,
}

impl Running {
    fn new(scenario: Scenario) -> Self {
        let mut engine = RecordingEngine::new(Policy::Neutral);
        engine.keep = 1000;
        Self { scenario, state: None, engine, tick: 0 }
    }

    /// Run `ticks` more, on a VM made again from the tables and the state
    /// as the game's is after a swap.
    fn run(&mut self, ticks: i32) -> &mut Self {
        let (catalog, image) = (catalog(), VmImage::without_stubs());
        let mut vm = Vm::new(&self.scenario, &catalog, &image);
        match self.state.take() {
            Some(state) => vm.import_state(state).unwrap(),
            None => drop(vm.initialize(&mut self.engine).unwrap()),
        }
        for _ in 0..ticks {
            self.engine.time = self.tick;
            vm.update(&mut self.engine);
            self.tick += 1;
        }
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        // As it is kept: through its bytes.
        self.state = Some(VmState::decode(&vm.export_state().encode()).unwrap());
        self
    }

    fn swap(&mut self, source: &str, threads: Threads) -> Vec<Stands> {
        let plan = swapped(&self.scenario, source);
        let state = self.state.as_mut().unwrap();
        let stands = plan.scripts.iter().map(|c| state.swap_script(c.index, threads, false)).collect();
        self.scenario = plan.scenario;
        stands
    }

    /// `(tick, number)` of each `log`, but for the beat's.
    fn logs(&self) -> Vec<(i32, u32)> {
        self.engine.log.iter().filter(|c| c.index == 28 && !matches!(c.arguments[0], 5 | 6)).map(|c| (c.tick, c.arguments[0])).collect()
    }

    fn beats(&self) -> Vec<u32> {
        self.engine.log.iter().filter(|c| c.index == 28 && matches!(c.arguments[0], 5 | 6)).map(|c| c.arguments[0]).collect()
    }
}

const NEW: &str = "(script startup waits (begin (log 11) (sleep (ten)) (log 12)))";

#[test]
fn a_waiting_script_starts_again_with_its_new_text_and_the_other_goes_on() {
    let mut level = Running::new(level(64, 0));
    level.run(4);
    assert_eq!(level.logs(), [(0, 1)], "it waits");
    assert_eq!(level.swap(NEW, Threads::StartAgain), [Stands::StartsAgain]);
    level.run(16);
    assert_eq!(level.logs(), [(0, 1), (4, 11), (14, 12)]);
    let beats = level.beats();
    assert!(beats.iter().all(|&b| b == 5) && beats.len() == 20, "{beats:?}");
}

#[test]
fn a_waiting_script_can_finish_its_old_text() {
    let mut level = Running::new(level(64, 0));
    level.run(4);
    assert_eq!(level.swap(NEW, Threads::Finish), [Stands::Finishing]);
    level.run(16);
    assert_eq!(level.logs(), [(0, 1), (10, 2)]);
    // It ended, and a startup script runs once.
    assert_eq!(level.swap(WAITS, Threads::StartAgain), [Stands::Finished]);
}

#[test]
fn a_repeating_script_runs_its_new_text_at_the_next_tick() {
    let mut level = Running::new(level(64, 0));
    level.run(3);
    level.swap("(script continuous beat (log 6))", Threads::Finish);
    level.run(2);
    assert_eq!(level.beats(), [5, 5, 5, 6, 6]);
    assert_eq!(level.logs(), [(0, 1)], "the one that waits still waits");
}

#[test]
fn a_new_script_gets_the_thread_its_kind_has() {
    let mut level = Running::new(level(64, 0));
    level.run(2);
    let plan = swapped(&level.scenario, "(script startup hello (log 21))\n(script static void helper (log 22))");
    assert!(plan.scripts.iter().all(|c| c.added && c.was.is_empty()));
    let state = level.state.as_mut().unwrap();
    let made: Vec<_> = plan.scripts.iter().map(|c| state.start_new_script(c.index, c.kind)).collect();
    assert_eq!(made, [Some(true), None]);
    level.scenario = plan.scenario;
    level.run(2);
    assert_eq!(level.logs(), [(0, 1), (2, 21)]);
}

#[test]
fn a_thread_inside_a_changed_helper_is_named_and_left() {
    let source = "(script static void pause (begin (sleep (ten)) (log 31)))\n(script startup caller (pause))";
    let first = crate::compile(&level(64, 0), &catalog(), source, &Options::default()).unwrap().scenario;
    let mut level = Running::new(first);
    level.run(3);
    let plan = swapped(&level.scenario, "(script static void pause (begin (sleep (ten)) (log 32)))");
    let state = level.state.as_mut().unwrap();
    let change = &plan.scripts[0];
    let inside = state.inside(&change.was, change.index);
    assert_eq!(inside.iter().map(|&i| plan.scenario.scripts()[usize::from(i)].name().unwrap()).collect::<Vec<_>>(), ["caller"]);
    assert_eq!(state.swap_script(change.index, Threads::StartAgain, false), Stands::NoThread);
    level.scenario = plan.scenario;
    level.run(12);
    assert_eq!(level.logs(), [(0, 1), (10, 2), (10, 31)], "the call it was in ran as it was");
}

#[test]
fn the_old_text_stays_and_the_new_takes_free_slots() {
    let s = level(64, 0);
    let plan = swapped(&s, NEW);
    assert_eq!(plan.scenario.nodes().len(), s.nodes().len(), "nothing grows");
    assert!(plan.new_nodes.iter().all(|&i| !s.nodes()[i].live()));
    assert!(plan.scripts[0].was.iter().all(|&i| plan.scenario.nodes()[i] == s.nodes()[i]));
    assert_eq!(plan.free_nodes, s.nodes().iter().filter(|n| !n.live()).count() - plan.new_nodes.len());
    // Only the changed script's root differs in the script table.
    let moved: Vec<_> = (s.scripts().iter().zip(plan.scenario.scripts())).filter(|(a, b)| a != b).map(|(a, _)| a.name().unwrap()).collect();
    assert_eq!(moved, ["waits"]);
}

#[test]
fn definitions_as_the_level_has_them_are_left_out() {
    let s = level(64, 0);
    let all = format!("(global short count 4)\n{NEW}\n; a comment\n(script continuous beat (log 5))");
    let plan = swapped(&s, &all);
    assert_eq!(plan.unchanged, ["count", "beat"]);
    assert_eq!(plan.scripts.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["waits"]);
    let same = swapped(&s, "(script continuous beat (log 5))");
    assert!(same.is_empty() && same.new_nodes.is_empty());
    assert_eq!(same.scenario.nodes(), s.nodes());
}

#[test]
fn new_text_goes_in_the_unused_end_of_the_string_data() {
    let s = level(64, 64);
    let mut plan = swapped(&s, "(script continuous beat (say \"hello there\"))");
    assert_eq!(plan.scenario.strings().len(), s.strings().len());
    plan.place_strings(0x9000_0000, false);
    let node = plan.new_nodes.iter().map(|&i| plan.scenario.nodes()[i]).find(|n| n.value_type() == STRING).unwrap();
    assert_eq!(plan.scenario.string_bytes(node.string_offset()).unwrap(), b"hello there");
    assert_eq!(node.data(), 0x9000_0000 + node.string_offset(), "as the level's load writes it");
    plan.scenario.validate(&catalog()).unwrap();
    // The next one goes after it.
    let next = swapped(&plan.scenario, "(script continuous beat (say \"goodbye\"))");
    assert_eq!(next.scenario.string_bytes(node.string_offset()).unwrap(), b"hello there");
}

#[test]
fn a_table_that_grows_gets_room_for_the_next_swap() {
    let s = level(0, 0);
    let first = swapped(&s, "(script continuous beat (say \"hello there\"))");
    assert!(first.scenario.nodes().len() > s.nodes().len() + NODE_ROOM);
    assert!(first.scenario.strings().len() > s.strings().len() + STRING_ROOM);
    first.scenario.verify_written().unwrap();
    let second = swapped(&first.scenario, "(script continuous beat (say \"another\"))");
    assert_eq!(second.scenario.nodes().len(), first.scenario.nodes().len());
    assert_eq!(second.scenario.strings().len(), first.scenario.strings().len());
}

#[test]
fn what_a_running_level_cannot_take_says_why() {
    let s = level(64, 0);
    assert!(cannot(&s, "(global real count 4)").contains("type of the global count changed"));
    assert!(cannot(&s, "(global short fresh 4)").contains("fresh is a new global"));
    assert!(cannot(&s, "(script dormant waits (log 1))").contains("another kind"));
    assert!(cannot(&s, "(script static long ten 10)").contains("returns another type"));
    let tight = Options { node_limit: Some(s.nodes().len()), ..Options::default() };
    let long = format!("(script continuous beat (begin {}))", "(log 5) ".repeat(60));
    assert!(matches!(plan(&s, &catalog(), &long, &tight), Err(Refusal::Cannot(why)) if why.contains("node slots")));
    assert!(matches!(plan(&s, &catalog(), "(script continuous beat (nothing))", &Options::default()), Err(Refusal::Problems(_))));
}

#[test]
fn a_globals_first_value_changes_without_its_own() {
    let mut level = Running::new(level(64, 0));
    level.run(1);
    let plan = swapped(&level.scenario, "(global short count 9)");
    assert_eq!((plan.globals.as_slice(), plan.scripts.len()), (&["count".to_owned()][..], 0));
    level.scenario = plan.scenario;
    let catalog = catalog();
    let image = VmImage::without_stubs();
    let mut vm = Vm::new(&level.scenario, &catalog, &image);
    vm.import_state(level.state.unwrap()).unwrap();
    assert_eq!(vm.global_by_name("count"), Some(crate::vm::Value::Short(4)));
}
