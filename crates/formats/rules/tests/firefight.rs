use rules::caps::id;
use rules::vm::{Arg, Call, Game, Input, Placed, ScriptError, Vm};

const DIRECTOR: &str = include_str!("../../../../content/modes/rules/firefight.rules");

// A synthetic wave set with one authored drop and one scheduled skull.
const WAVES: &str = r#"
teams 1
const team_count = 1
const shared_lives = 1
const start_pool = 2
const second_pool = 0
const bonus_lives = 0
const player_kill_points = 0
const assist_share = 500
const largest_roster = 1
const waves_per_round = 5
const endless = 0
const set_scale = 0
const set_skull_count = 0
const zero_holds = 0
const bonus_on = 0
const bonus_ticks = 0
const set_rounds = 1
table squads: (kind: Class, per_player: int, minimum: int, maximum: int, preferred: int, tier: int, zone_role: int, arrival: int) = [
    ("fixture", 0, 1, 1, 1, 2, 0, 0),
]
table ally_squads: (kind: Class, per_player: int, minimum: int, maximum: int, preferred: int, tier: int, zone_role: int, arrival: int) = [
    ("fixture", 0, 1, 1, -1, 0, 0, 1),
]
table ally_rounds: (first: int, count: int) = [(0, 0)]
table waves: (first: int, count: int, gap: int) = [
    (0, 1, 1), (0, 1, 1), (0, 1, 1), (0, 1, 1), (0, 1, 1),
]
table round_data: (s0: int, s1: int, s2: int, s3: int, s4: int, s5: int, s6: int, s7: int, s8: int) = [
    (0, -1, -1, -1, -1, -1, -1, -1, -1),
]
table actor_caps: (actors: int) = [(1)]
table class_points: (kind: Class, value: int) = [("fixture", 7)]
table difficulties: (multiplier: int) = [(1000), (1500), (1000), (1000)]
table set_skulls: (which: int) = [(-1)]
table bonus_skulls: (s0: int, s1: int, s2: int, s3: int, s4: int, s5: int, s6: int, s7: int, s8: int) = [
    (-1, -1, -1, -1, -1, -1, -1, -1, -1),
]
table bonus_rows: (need0: int, extra0: int, need1: int, extra1: int, need2: int, extra2: int, need3: int, extra3: int, need4: int, extra4: int, need5: int, extra5: int) = [
    (-1, 0, -1, 0, -1, 0, -1, 0, -1, 0, -1, 0),
]
table skull_data: (id: int, bit: int, multiplier: int, scheduled: int) = [
    (0, 1, 1500, 1), (1, 2, 1000, 0), (2, 4, 1000, 0), (3, 8, 1000, 0), (4, 16, 1000, 0),
    (5, 32, 1000, 0), (6, 64, 1000, 0), (7, 128, 1000, 0), (8, 256, 1000, 0),
]
"#;

#[derive(Default)]
struct World {
    observed_squad: i32,
    log: Vec<Call>,
}

impl Game for World {
    fn players(&self) -> Vec<u8> {
        vec![0]
    }

    fn teams(&self) -> Vec<u8> {
        vec![0]
    }

    fn labelled(&self, label: &str) -> Vec<Placed> {
        let (base, len) = match label {
            "ff_slots" => (256, 16),
            "ff_drop" => (0, 2),
            _ => return Vec::new(),
        };
        (0..len)
            .map(|placement| Placed { placement, object: base + placement })
            .collect()
    }

    fn variant(&self, _: &str) -> i32 {
        0
    }

    fn read(&mut self, call: &Call) -> i32 {
        match (call.entry.id, call.args.as_slice()) {
            (id::ALIVE, _) => 1,
            (id::ZONE_HAS_ROLE, _) => 1,
            (id::SQUAD_ALIVE, [Arg::Squad(0)]) => self.observed_squad,
            _ => 0,
        }
    }

    fn act(&mut self, call: &Call) {
        self.log.push(call.clone());
    }

    fn script_error(&mut self, error: &ScriptError) {
        panic!("Firefight script stopped: {error:?}");
    }
}

#[test]
fn director_places_the_wave_and_scores_with_the_scheduled_skull() {
    let (ir, report) = rules::ship_files("firefight.rules", DIRECTOR, &|name| {
        (name == "firefight-waves.rules").then(|| WAVES.to_owned())
    })
    .unwrap();
    assert!(report.fits());
    let options = ir.default_options();
    let mut vm = Vm::new(ir, options, 1).unwrap();
    let mut world = World::default();

    vm.begin_tick(0);
    vm.fire(&mut world, Input::Init);
    vm.fire(&mut world, Input::Join(0));
    vm.update(&mut world);
    vm.flush_queue(&mut world);
    assert_eq!(world.log[0].entry.id, id::FF_LIVES);
    assert_eq!(world.log[0].args, [Arg::Player(None), Arg::Int(2)]);

    vm.begin_tick(1);
    vm.update(&mut world);
    vm.flush_queue(&mut world);
    let actions: Vec<_> = world.log.iter().map(|call| call.entry.id).collect();
    assert_eq!(actions, [id::FF_LIVES, id::FF_ROUND, id::FF_SKULL, id::FF_WAVE, id::PLACE_SQUAD_AT]);
    assert_eq!(world.log[4].args, [
        Arg::Squad(0),
        Arg::Class(Some("fixture".into())),
        Arg::Int(1),
        Arg::Int(1),
        Arg::Int(2),
    ]);

    vm.begin_tick(2);
    world.observed_squad = 1;
    vm.update(&mut world);
    vm.begin_tick(3);
    world.observed_squad = 0;
    vm.fire(&mut world, Input::ActorKill { killer: Some(0), class: "fixture".into() });
    vm.update(&mut world);
    vm.flush_queue(&mut world);
    assert_eq!(vm.global("wave"), Some(1));
    assert_eq!(vm.global("score_0"), Some(15));
    assert_eq!(world.log[5].entry.id, id::FF_SCORE);
    assert_eq!(world.log[5].args, [Arg::Player(Some(0)), Arg::Int(15), Arg::Bool(false)]);
}

/// A world whose zones every ship can fly to, with the Phantom free: the
/// first wave's squad of a ship class (`squad_ship` 0) and no pod class.
#[derive(Default)]
struct ShipWorld {
    tick: u32,
    log: Vec<(u32, Call)>,
}

impl Game for ShipWorld {
    fn players(&self) -> Vec<u8> {
        vec![0]
    }

    fn teams(&self) -> Vec<u8> {
        vec![0]
    }

    fn labelled(&self, label: &str) -> Vec<Placed> {
        World::default().labelled(label)
    }

    fn variant(&self, _: &str) -> i32 {
        0
    }

    fn read(&mut self, call: &Call) -> i32 {
        match call.entry.id {
            id::ALIVE | id::ZONE_HAS_ROLE | id::SHIP_READY | id::ZONE_PATH => 1,
            id::SQUAD_SHIP => 0,
            id::SQUAD_ALIVE => 1,
            _ => 0,
        }
    }

    fn act(&mut self, call: &Call) {
        self.log.push((self.tick, call.clone()));
    }

    fn script_error(&mut self, error: &ScriptError) {
        panic!("Firefight script stopped: {error:?}");
    }
}

/// The tick the first wave's first enemy stands on the ground: an on-foot
/// placement's tick, or the tick a ship that carries it begins to unload.
fn first_on_ground(gap: u32) -> u32 {
    let waves = WAVES.replace("(0, 1, 1)", &format!("(0, 1, {gap})"));
    let (ir, _) = rules::ship_files("firefight.rules", DIRECTOR, &|name| {
        (name == "firefight-waves.rules").then(|| waves.clone())
    })
    .unwrap();
    let options = ir.default_options();
    let mut vm = Vm::new(ir, options, 1).unwrap();
    let mut world = ShipWorld::default();
    for tick in 0..3000 {
        world.tick = tick;
        vm.begin_tick(tick);
        if tick == 0 {
            vm.fire(&mut world, Input::Init);
            vm.fire(&mut world, Input::Join(0));
        }
        vm.update(&mut world);
        vm.flush_queue(&mut world);
        if let Some((at, _)) = world
            .log
            .iter()
            .find(|(_, c)| c.entry.id == id::PLACE_SQUAD_AT || c.entry.id == id::FF_SHIP_UNLOAD)
        {
            return *at;
        }
    }
    panic!("no enemy reached the ground in 3000 ticks: {:?}", world.log.iter().map(|(t, c)| (t, c.entry.id)).collect::<Vec<_>>());
}

#[test]
fn the_first_wave_is_on_the_ground_within_a_few_seconds() {
    // Holdout's first gap is 20 s, and its Elites ride the Phantom: the
    // full gap and the 8 s run in put the first enemy at the unload on
    // tick 840. The warmup is cut to one second and the opening wave walks
    // in from its zone.
    assert_eq!(first_on_ground(600), 30);
    // A set whose first gap is already shorter keeps it and the ship: the
    // run (240 ticks) starts when the gap ends.
    assert_eq!(first_on_ground(2), 2 + 240);
}

use std::collections::BTreeMap;

/// A world with one player and squads that live two ticks after they are
/// placed (or until `hold` is lifted), so a scenario drives waves and lives
/// by setting `alive` and `hold` between ticks.
#[derive(Default)]
struct Sim {
    tick: u32,
    alive: bool,
    /// Placed squads stay alive while this is set.
    hold: bool,
    /// The tick each squad slot's squad was placed.
    placed: BTreeMap<u8, u32>,
    log: Vec<Call>,
}

impl Sim {
    fn new() -> Self {
        Self { alive: true, ..Self::default() }
    }

    fn calls(&self, entry: u16) -> Vec<&Call> {
        self.log.iter().filter(|call| call.entry.id == entry).collect()
    }

    fn args(&self, entry: u16) -> Vec<Vec<Arg>> {
        self.calls(entry).into_iter().map(|call| call.args.clone()).collect()
    }
}

impl Game for Sim {
    fn players(&self) -> Vec<u8> {
        vec![0]
    }

    fn teams(&self) -> Vec<u8> {
        vec![0]
    }

    fn labelled(&self, label: &str) -> Vec<Placed> {
        World::default().labelled(label)
    }

    fn variant(&self, _: &str) -> i32 {
        0
    }

    fn read(&mut self, call: &Call) -> i32 {
        match (call.entry.id, call.args.as_slice()) {
            (id::ALIVE, _) => i32::from(self.alive),
            (id::ZONE_HAS_ROLE, _) => 1,
            (id::SQUAD_ALIVE, [Arg::Squad(slot)]) => match self.placed.get(slot) {
                Some(&at) => i32::from(self.hold || self.tick.saturating_sub(at) < 2),
                None => 0,
            },
            _ => 0,
        }
    }

    fn act(&mut self, call: &Call) {
        if let (id::PLACE_SQUAD_AT, Some(&Arg::Squad(slot))) = (call.entry.id, call.args.first()) {
            self.placed.insert(slot, self.tick);
        }
        self.log.push(call.clone());
    }

    fn script_error(&mut self, error: &ScriptError) {
        panic!("Firefight script stopped: {error:?}");
    }
}

fn director_with(waves: &str) -> Vm {
    let (ir, report) = rules::ship_files("firefight.rules", DIRECTOR, &|name| {
        (name == "firefight-waves.rules").then(|| waves.to_owned())
    })
    .unwrap();
    assert!(report.fits());
    let options = ir.default_options();
    Vm::new(ir, options, 1).unwrap()
}

/// One tick: the kills of the squads that die on it, then the group and the
/// queued calls. Tick 0 also fires `init` and the player's `join`.
fn step(vm: &mut Vm, sim: &mut Sim, tick: u32) {
    sim.tick = tick;
    vm.begin_tick(tick);
    if tick == 0 {
        vm.fire(sim, Input::Init);
        vm.fire(sim, Input::Join(0));
    }
    let dying = sim.placed.values().filter(|&&at| !sim.hold && tick - at == 2).count();
    for _ in 0..dying {
        vm.fire(sim, Input::ActorKill { killer: Some(0), class: "fixture".into() });
    }
    vm.update(sim);
    vm.flush_queue(sim);
}

#[test]
fn clearing_each_wave_starts_the_next_and_the_last_clear_wins() {
    let mut vm = director_with(WAVES);
    let mut sim = Sim::new();
    let mut tick = 0;
    while vm.global("phase") != Some(5) {
        assert!(tick < 400, "the set did not end: phase {:?}", vm.global("phase"));
        step(&mut vm, &mut sim, tick);
        tick += 1;
    }
    // One round of five waves, each announced once, in order.
    assert_eq!(sim.args(id::FF_ROUND), [[Arg::Int(0)]]);
    let waves: Vec<_> = (0..5).map(|n| vec![Arg::Int(n)]).collect();
    assert_eq!(sim.args(id::FF_WAVE), waves);
    assert_eq!(sim.calls(id::PLACE_SQUAD_AT).len(), 5);
    // Every kill scores the weighed class value (the first run's 15).
    assert_eq!(vm.global("score_0"), Some(75));
    assert_eq!(vm.global("wave"), Some(4));
    // The last wave's clear finishes the match as won, once.
    assert_eq!(sim.args(id::FF_FINISH), [[Arg::Bool(true)]]);
    // Nobody died: no respawn was asked for.
    assert!(sim.calls(id::FF_RESPAWN).is_empty());
}

#[test]
fn a_shared_pool_pays_each_respawn_and_an_empty_pool_loses_the_match() {
    let mut vm = director_with(WAVES);
    let mut sim = Sim::new();
    sim.hold = true;
    for tick in 0..=2 {
        step(&mut vm, &mut sim, tick);
    }
    // The wave is out and being fought.
    assert_eq!(vm.global("phase"), Some(2));
    assert_eq!(sim.args(id::FF_LIVES), [[Arg::Player(None), Arg::Int(2)]]);

    // First death: a life from the pool of two, shown as one left.
    sim.alive = false;
    step(&mut vm, &mut sim, 3);
    assert_eq!(vm.global("pool_0"), Some(1));
    assert_eq!(sim.args(id::FF_RESPAWN), [[Arg::Player(Some(0))]]);
    assert_eq!(vm.player_var(0, "respawning"), Some(1));
    // Until the engine brings the player back no second life is spent.
    step(&mut vm, &mut sim, 4);
    assert_eq!(vm.global("pool_0"), Some(1));
    assert_eq!(sim.calls(id::FF_RESPAWN).len(), 1);
    sim.alive = true;
    step(&mut vm, &mut sim, 5);
    assert_eq!(vm.player_var(0, "respawning"), Some(0));

    // Second death: the last life.
    sim.alive = false;
    step(&mut vm, &mut sim, 6);
    assert_eq!(vm.global("pool_0"), Some(0));
    sim.alive = true;
    step(&mut vm, &mut sim, 7);
    assert_eq!(
        sim.args(id::FF_LIVES),
        [
            [Arg::Player(None), Arg::Int(2)],
            [Arg::Player(None), Arg::Int(1)],
            [Arg::Player(None), Arg::Int(0)],
        ]
    );
    assert!(sim.calls(id::FF_FINISH).is_empty());

    // Third death with the pool empty: no respawn, and the match is lost.
    sim.alive = false;
    step(&mut vm, &mut sim, 8);
    assert_eq!(sim.calls(id::FF_RESPAWN).len(), 2);
    assert_eq!(sim.args(id::FF_FINISH), [[Arg::Bool(false)]]);
    assert_eq!(vm.global("phase"), Some(5));
}

#[test]
fn each_players_own_lives_are_set_at_join_and_spent_on_their_own_deaths() {
    let mut vm = director_with(&WAVES.replace("const shared_lives = 1", "const shared_lives = 0"));
    let mut sim = Sim::new();
    sim.hold = true;
    for tick in 0..=2 {
        step(&mut vm, &mut sim, tick);
    }
    assert_eq!(vm.player_var(0, "remaining_lives"), Some(2));
    sim.alive = false;
    step(&mut vm, &mut sim, 3);
    assert_eq!(vm.player_var(0, "remaining_lives"), Some(1));
    assert_eq!(
        sim.args(id::FF_LIVES),
        [
            [Arg::Player(Some(0)), Arg::Int(2)],
            [Arg::Player(Some(0)), Arg::Int(1)],
        ]
    );
    assert_eq!(sim.args(id::FF_RESPAWN), [[Arg::Player(Some(0))]]);
}

/// A world on a kit with no drop zone (the open kit): no `ff_drop` record,
/// and squads only where the scenario says the operator placed them.
#[derive(Default)]
struct Open {
    /// Live actors in each squad slot.
    alive: [i32; 16],
    log: Vec<Call>,
}

impl Game for Open {
    fn players(&self) -> Vec<u8> {
        vec![0]
    }

    fn teams(&self) -> Vec<u8> {
        vec![0]
    }

    fn labelled(&self, label: &str) -> Vec<Placed> {
        match label {
            "ff_slots" => World::default().labelled(label),
            _ => Vec::new(),
        }
    }

    fn variant(&self, _: &str) -> i32 {
        0
    }

    fn read(&mut self, call: &Call) -> i32 {
        match (call.entry.id, call.args.as_slice()) {
            (id::ALIVE, _) => 1,
            (id::SQUAD_ALIVE, [Arg::Squad(slot)]) => self.alive[usize::from(*slot)],
            _ => 0,
        }
    }

    fn act(&mut self, call: &Call) {
        self.log.push(call.clone());
    }

    fn script_error(&mut self, error: &ScriptError) {
        panic!("Firefight script stopped: {error:?}");
    }
}

/// With no drop zone the director places nothing: a wave is announced and
/// waits, is fought from the first squad the operator places, and is
/// cleared when those are dead. Lives, rounds and the clock run as ever.
#[test]
fn with_no_drop_zone_a_wave_is_the_squads_the_operator_places() {
    let mut vm = director_with(WAVES);
    let mut world = Open::default();
    let step = |vm: &mut Vm, world: &mut Open, tick: u32| {
        vm.begin_tick(tick);
        if tick == 0 {
            vm.fire(world, Input::Init);
            vm.fire(world, Input::Join(0));
        }
        vm.update(world);
        vm.flush_queue(world);
    };
    for tick in 0..120 {
        step(&mut vm, &mut world, tick);
    }
    // Spawning, wave 0, and no squad of the director's own.
    assert_eq!((vm.global("phase"), vm.global("wave")), (Some(1), Some(0)));
    assert!(
        world
            .log
            .iter()
            .all(|call| call.entry.id != id::PLACE_SQUAD_AT && call.entry.id != id::FF_DROP_SQUAD)
    );
    // The operator's squads are the wave: it is fought as they are seen.
    world.alive[3] = 2;
    world.alive[7] = 1;
    step(&mut vm, &mut world, 120);
    assert_eq!((vm.global("phase"), vm.global("live_count")), (Some(2), Some(3)));
    // A squad added to the fight is counted too.
    world.alive[9] = 4;
    step(&mut vm, &mut world, 121);
    assert_eq!((vm.global("phase"), vm.global("live_count")), (Some(2), Some(7)));
    // All dead: the wave is cleared, and the next is announced and waits.
    world.alive = [0; 16];
    let mut tick = 122;
    while (vm.global("phase"), vm.global("wave")) != (Some(1), Some(1)) {
        assert!(tick < 400, "the wave did not clear: phase {:?}", vm.global("phase"));
        step(&mut vm, &mut world, tick);
        tick += 1;
    }
    let announced = world.log.iter().filter(|call| call.entry.id == id::FF_WAVE).count();
    assert_eq!(announced, 2);
    assert!(world.log.iter().all(|call| call.entry.id != id::FF_FINISH));
}
