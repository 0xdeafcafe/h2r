use super::*;
use crate::fake::FakeGame;
use crate::lang::{Traced, traced};
use crate::vm::Vm;

struct Two;

impl Names for Two {
    fn player(&self, slot: u8) -> String {
        format!("Player {}", slot + 1)
    }
    fn team(&self, team: u8) -> String {
        ["Red", "Blue"][usize::from(team)].to_owned()
    }
    fn side(&self, slot: u8) -> Option<u8> {
        Some(slot % 2)
    }
}

const SRC: &str = "rules \"Watched\" 1\ntype slayer\n\
    global var n: int = 0\n\
    on tick {\n\
     n = n + 1\n\
     let even = n == 2 or n == 4\n\
     for each players p where n > 1 {\n\
      let points = n * 2\n\
      if even { score(p, points) }\n\
     }\n\
     let last = n\n\
    }\n";

fn start() -> (Vm, Traced) {
    (Vm::new(crate::compile(SRC).unwrap(), 0, 0).unwrap(), traced(SRC).unwrap())
}

fn step(vm: &mut Vm, game: &mut FakeGame, tick: u32) {
    vm.begin_tick(tick);
    vm.update(game);
}

/// Each marked line, with what its place last held as it is shown.
fn shown(vm: &Vm, t: &Traced) -> Vec<(u32, String)> {
    let seen = vm.trace().unwrap().seen();
    t.marks.iter().zip(seen).filter_map(|(m, seen)| {
        let v = (*seen)?.value;
        let ty = vm.ir().handlers[usize::from(m.handler)].regs[usize::from(m.reg)];
        Some((m.line, m.counts.as_ref().map_or_else(|| value(vm.ir(), ty, v, &Two), |of| turns(v, of))))
    }).collect::<std::collections::BTreeMap<_, _>>().into_iter().collect()
}

#[test]
fn a_let_has_its_value_and_a_loop_its_turns() {
    let (mut vm, t) = start();
    let mut game = FakeGame::with_players(2);
    vm.watch(Some(t.marks.iter().map(Spot::from).collect()));
    step(&mut vm, &mut game, 1);
    let first = shown(&vm, &t);
    assert_eq!(first.iter().map(|(line, v)| (*line, v.as_str())).collect::<Vec<_>>(), [(6, "false"), (7, "0 players"), (11, "1")]);
    step(&mut vm, &mut game, 2);
    let second = shown(&vm, &t);
    assert_eq!(second.iter().map(|(line, v)| (*line, v.as_str())).collect::<Vec<_>>(), [(6, "true"), (7, "2 players"), (8, "4"), (11, "2")]);
}

#[test]
fn the_lines_that_ran_and_what_they_did_are_kept_with_their_tick() {
    let (mut vm, t) = start();
    let mut game = FakeGame::with_players(2);
    vm.watch(Some(Vec::new()));
    step(&mut vm, &mut game, 1);
    let ran = |vm: &Vm, line: u32| {
        let of = |(h, from, to, tick): (u16, u16, u16, u32)| (from..to).any(|op| t.lines[usize::from(h)][usize::from(op)] == line).then_some(tick);
        vm.trace().unwrap().ran(0).into_iter().filter_map(of).max()
    };
    assert_eq!((ran(&vm, 6), ran(&vm, 8)), (Some(1), None));
    step(&mut vm, &mut game, 2);
    step(&mut vm, &mut game, 3);
    assert_eq!((ran(&vm, 6), ran(&vm, 8)), (Some(3), Some(3)));
    let acts: Vec<_> = vm.trace().unwrap().acts().map(|(h, op, act)| {
        (t.lines[usize::from(h)][usize::from(op)], act.tick, says(vm.ir(), act.entry, &act.args, &Two))
    }).collect();
    assert_eq!(acts, [(9, 2, "Blue got 4".to_owned())], "tick 3 is odd");
    assert!(vm.trace().unwrap().ran(4).is_empty());
}

#[test]
fn a_match_runs_the_same_watched_or_not() {
    let (mut plain, t) = start();
    let mut watched = plain.clone();
    watched.watch(Some(t.marks.iter().map(Spot::from).collect()));
    let (mut one, mut two) = (FakeGame::with_players(3), FakeGame::with_players(3));
    for tick in 1..6 {
        step(&mut plain, &mut one, tick);
        step(&mut watched, &mut two, tick);
    }
    assert_eq!(plain.ext().encode(), watched.ext().encode());
    assert_eq!(one.calls, two.calls);
    watched.watch(None);
    assert!(watched.trace().is_none());
}

#[test]
fn a_place_the_script_does_not_have_stays_empty() {
    let (mut vm, _) = start();
    let spot = |handler, at, reg| Spot { handler, from: 0, at, reg, counts: false };
    vm.watch(Some(vec![spot(9, 1, 0), spot(0, u16::MAX, 0), spot(0, 1, 255)]));
    step(&mut vm, &mut FakeGame::with_players(1), 1);
    assert_eq!(vm.trace().unwrap().seen(), [None, None, None]);
}

#[test]
fn values_read_as_a_person_says_them() {
    let ir = crate::compile(SRC).unwrap();
    let v = |ty, v| value(&ir, ty, v, &Two);
    assert_eq!((v(Ty::Bool, 1), v(Ty::Player, -1), v(Ty::Player, 0), v(Ty::Team, 1)), ("true".into(), "nobody".into(), "Player 1".into(), "Blue".into()));
    assert_eq!((v(Ty::Fixed, 98304), v(Ty::Fixed, 65536), v(Ty::Timer, 45)), ("1.5".into(), "1.0".into(), "1.5 s".into()));
    assert_eq!((turns(1, "player"), turns(2, "objective"), turns(0, "goal")), ("1 player".into(), "2 objectives".into(), "0 goals".into()));
}
