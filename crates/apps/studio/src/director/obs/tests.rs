//! The watch: an invented game scripted a second at a time. No game runs.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::pace::{PaceTracker, PlayerIn};
use super::{Builder, Catalogue, GameLink, LastAction, Look, MAX_CALLS, Obs, PaceTuning};
use crate::director::gate::VerdictKind;

const ALL: &[&str] = &[
    "firefight.state",
    "firefight.kit",
    "world.ai",
    "world.object",
    "sim.ai.squads",
    "host.perf",
];

/// An invented game: what each read answers right now.
struct Fake {
    methods: BTreeSet<String>,
    live: u16,
    hp: f32,
    shield: f32,
    pos: [f32; 3],
    aim: Option<[f32; 3]>,
    alive: bool,
    vehicle: Option<&'static str>,
    weapon: &'static str,
    actors: Vec<Value>,
    calls: usize,
}

impl Fake {
    fn new() -> Fake {
        Fake {
            methods: ALL.iter().map(|m| (*m).to_owned()).collect(),
            live: 10,
            hp: 1.0,
            shield: 1.0,
            pos: [0.0, 0.0, 0.0],
            aim: Some([0.0, -1.0, 0.0]),
            alive: true,
            vehicle: None,
            weapon: "weapons\\invented_blaster",
            actors: Vec::new(),
            calls: 0,
        }
    }

    fn without(mut self, method: &str) -> Fake {
        self.methods.remove(method);
        self
    }
}

fn actor(team: i64, squad: u16, status: i64, pos: [f32; 3]) -> Value {
    json!({"team": team, "squad": squad, "combat_status": status, "movement": {"position": pos}})
}

impl GameLink for Fake {
    fn has(&self, method: &str) -> bool {
        self.methods.contains(method)
    }

    fn call(&mut self, method: &str, _params: Value) -> Result<Value, String> {
        self.calls += 1;
        Ok(match method {
            "firefight.kit" => json!({
                "kit": true,
                "slots": [0, 1, null],
                "zones": [
                    {"index": 1, "point": [0.0, 0.0, 0.0], "starts": 1},
                    {"index": 2, "point": [100.0, 0.0, 0.0], "starts": 1},
                    {"index": 3, "point": [0.0, 200.0, 0.0], "starts": 1},
                ],
                "classes": {"grunt": 4, "elite": 5},
                "bases": [[-50.0, 0.0, 0.0]],
                "characters": 6,
            }),
            "firefight.state" => json!({
                "running": true,
                "team": 1,
                "director": {
                    "phase": "fighting", "round": 0, "wave": 2, "reserve": 3, "teams": 1,
                    "pools": [5], "scores": [100], "live_actors": self.live, "live_allies": 0,
                    "cap": 20, "players": 1, "skulls": [], "held": false,
                },
                "log": {"seq": 1, "tick": 900, "hash": "", "applied": 1},
            }),
            "world.ai" => json!({"at": 900, "globals": null, "actors": self.actors}),
            "world.object" => json!({"at": 900, "object": {
                "pos": self.pos, "aim": self.aim, "body": self.hp, "shield": self.shield,
                "alive": self.alive, "vehicle": self.vehicle, "weapon": self.weapon,
            }}),
            "sim.ai.squads" => json!({"squads": [
                {"index": 0, "character": 4}, {"index": 1, "character": 5},
            ]}),
            "host.perf" => json!({"line": "fps=60 p99=17.5 late=0", "age_ms": 10}),
            other => return Err(format!("{other}: no such method")),
        })
    }
}

fn builder(g: &mut Fake) -> Builder {
    Builder::new(Catalogue::read(g).unwrap(), PaceTuning::default())
}

fn at(b: &mut Builder, g: &mut Fake, sec: u64) -> Obs {
    b.sample(g, sec * 1000).unwrap()
}

#[test]
fn the_catalogue_reads_the_kit_in_order() {
    let mut g = Fake::new();
    let c = Catalogue::read(&mut g).unwrap();
    assert_eq!(c.zones.iter().map(|z| z.0).collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(c.slots, BTreeSet::from([0, 1]));
    assert_eq!(c.classes.get(&4).map(String::as_str), Some("grunt"));
    assert!(Catalogue::read(&mut Fake::new().without("firefight.kit")).is_err());
}

#[test]
fn a_player_lands_in_the_nearest_zone_with_distances() {
    let mut g = Fake::new();
    let mut b = builder(&mut g);
    g.pos = [90.0, 10.0, 0.0];
    let o = at(&mut b, &mut g, 0);
    let p = &o.players[0];
    assert_eq!(p.zone, 2);
    assert!((p.zone_wu - 200.0f32.sqrt()).abs() < 0.01);
    assert!((p.base_wu - (140.0f32 * 140.0 + 100.0).sqrt()).abs() < 0.01);
    assert_eq!(o.zones.iter().map(|z| z.id).collect::<Vec<_>>(), [1, 2, 3]);
    assert!((o.zones[0].player_wu - (90.0f32 * 90.0 + 100.0).sqrt()).abs() < 0.01);
    // On foot, the floor of 2.5 wu a second sets the time to reach.
    assert!((o.zones[0].reach_s - o.zones[0].player_wu / 2.5).abs() < 0.01);
    assert!(o.zones[1].visited && !o.zones[0].visited);
    assert_eq!((o.v, o.tick, o.wave), (1, 900, 2));
    assert_eq!((o.team.lives, o.team.score, o.team.alive), (5, 100, 1));
    assert_eq!(o.budget.actors_free, 10);
    assert_eq!(o.budget.frame_ms_p99, Some(17.5));
    assert!(o.gaps.is_empty(), "{:?}", o.gaps);
}

#[test]
fn a_vehicle_sets_the_class_word_and_the_reference_speed() {
    let mut g = Fake::new();
    let mut b = builder(&mut g);
    g.vehicle = Some("vehicles\\invented_warthog\\hog");
    g.weapon = "weapons\\battle_rifle\\battle_rifle";
    let o = at(&mut b, &mut g, 0);
    assert_eq!(o.players[0].vehicle.as_deref(), Some("warthog"));
    assert_eq!(o.players[0].weapon.as_deref(), Some("br"));
    assert!((o.zones[1].reach_s - o.zones[1].player_wu / 12.0).abs() < 0.01);
    g.vehicle = Some("vehicles\\invented_glider");
    g.weapon = "weapons\\invented_blaster";
    let o = at(&mut b, &mut g, 1);
    assert_eq!(o.players[0].vehicle.as_deref(), Some("other"));
    assert_eq!(o.players[0].weapon.as_deref(), Some("other"));
    g.vehicle = None;
    assert_eq!(at(&mut b, &mut g, 2).players[0].vehicle, None);
}

#[test]
fn the_look_zone_and_what_is_looked_at() {
    let mut g = Fake::new();
    let mut b = builder(&mut g);
    g.aim = Some([1.0, 0.0, 0.0]);
    let o = at(&mut b, &mut g, 0);
    assert_eq!(
        (o.players[0].look_zone, o.players[0].look_at),
        (Some(2), Look::Zone)
    );
    assert!(o.zones[1].looked_30s && !o.zones[2].looked_30s);
    g.aim = Some([0.0, 0.0, 1.0]);
    let o = at(&mut b, &mut g, 1);
    assert_eq!(
        (o.players[0].look_zone, o.players[0].look_at),
        (None, Look::Sky)
    );
    g.aim = Some([-1.0, 0.0, 0.0]);
    assert_eq!(at(&mut b, &mut g, 2).players[0].look_at, Look::Away);
    // An enemy in the cone beats the zone behind it; the zone stays looked at.
    g.aim = Some([1.0, 0.0, 0.0]);
    g.actors = vec![actor(1, 0, 4, [50.0, 1.0, 0.0])];
    let o = at(&mut b, &mut g, 3);
    assert_eq!(o.players[0].look_at, Look::Enemy);
    assert_eq!(o.players[0].look_zone, Some(2));
    // Thirty seconds on, the look is stale.
    g.aim = Some([-1.0, 0.0, 0.0]);
    assert!(at(&mut b, &mut g, 33).zones[1].looked_30s == false);
}

#[test]
fn pace_rises_on_damage_and_decays() {
    let mut g = Fake::new();
    let mut b = builder(&mut g);
    let a = at(&mut b, &mut g, 0).pace.now;
    g.hp = 0.5;
    let hit = at(&mut b, &mut g, 1);
    assert!(hit.pace.now > a);
    assert!((hit.players[0].hit_10s - 0.5).abs() < 1e-4);
    assert!((hit.pace.now - 0.30).abs() < 1e-4, "{}", hit.pace.now);
    let later = at(&mut b, &mut g, 2);
    assert!(later.pace.now < hit.pace.now);
    assert!((later.pace.now - 0.30 * 0.933).abs() < 1e-4);
    assert!(later.pace.avg_30s > 0.0 && later.pace.avg_120s > 0.0);
}

#[test]
fn the_pace_step_counts_near_actors_and_a_death() {
    let mut p = PaceTracker::new(PaceTuning::default());
    let step = |p: &mut PaceTracker, alive, died_now, near| {
        p.step(&[PlayerIn {
            id: 0,
            alive,
            died_now,
            lost: Some(0.0),
            shield_zero: false,
            near,
        }])
        .now
    };
    // Eight near (the cap) a second adds 0.12; twelve add no more.
    assert!((step(&mut p, true, false, 12) - 0.12).abs() < 1e-5);
    // A death is 1.0 for 3 s, then the player is not counted.
    assert_eq!(step(&mut p, false, true, 0), 1.0);
    assert_eq!(step(&mut p, false, false, 0), 1.0);
    assert_eq!(step(&mut p, false, false, 0), 1.0);
    assert_eq!(step(&mut p, false, false, 0), 0.0);
}

#[test]
fn since_kill_falls_with_live_but_not_with_withdrawals() {
    let mut g = Fake::new();
    let mut b = builder(&mut g);
    at(&mut b, &mut g, 0);
    g.live = 8;
    let o = at(&mut b, &mut g, 3);
    assert_eq!((o.pace.since_kill, o.pace.kills_30s), (0, 2));
    assert!(o.events.iter().any(|e| e == "2 killed"), "{:?}", o.events);
    assert_eq!(at(&mut b, &mut g, 5).pace.since_kill, 2);
    // The director's own withdrawals are not kills.
    g.live = 5;
    b.inputs.withdrawn = 3;
    let o = at(&mut b, &mut g, 6);
    assert_eq!((o.pace.since_kill, o.pace.kills_30s), (3, 2));
    // `live` rising is a spawn.
    g.live = 9;
    let o = at(&mut b, &mut g, 7);
    assert_eq!(o.pace.since_spawn, 0);
    assert_eq!(at(&mut b, &mut g, 9).pace.since_spawn, 2);
}

#[test]
fn actors_land_in_zones_classes_and_the_threat() {
    let mut g = Fake::new();
    let mut b = builder(&mut g);
    g.actors = vec![
        actor(1, 0, 5, [75.0, 0.0, 0.0]),
        actor(1, 1, 0, [-10.0, 0.0, 0.0]),
        actor(1, 7, 0, [0.0, 300.0, 0.0]),
        // An ally on the player's team.
        actor(0, 0, 5, [5.0, 0.0, 0.0]),
    ];
    // Squads 0 and 1 are kit slots; the director filled only squad 1.
    b.mine_squads = [1u16].into_iter().collect();
    // The script counts only the squad it placed itself.
    g.live = 1;
    let o = at(&mut b, &mut g, 0);
    assert_eq!(
        o.zones.iter().map(|z| z.actors).collect::<Vec<_>>(),
        [1, 1, 1]
    );
    assert_eq!(o.threat.engaging, 1);
    assert_eq!(o.threat.mine, 1);
    // `live` is the three enemies seen, not the script's one.
    assert_eq!(o.threat.live, 3);
    assert_eq!(o.budget.actors_free, 17);
    assert_eq!(o.threat.far, 1);
    assert_eq!(o.threat.nearest_wu, Some(10.0));
    assert_eq!(o.threat.by_class.get("grunt"), Some(&1));
    assert_eq!(o.threat.by_class.get("elite"), Some(&1));
    assert!(o.gaps.is_empty(), "{:?}", o.gaps);
}

#[test]
fn a_missing_world_ai_is_a_gap_not_a_failure() {
    let mut g = Fake::new()
        .without("world.ai")
        .without("host.perf")
        .without("sim.ai.squads");
    let mut b = builder(&mut g);
    g.actors = vec![actor(1, 0, 5, [10.0, 0.0, 0.0])];
    let o = at(&mut b, &mut g, 0);
    assert_eq!(o.gaps, ["ai", "classes", "perf"]);
    assert_eq!(o.threat.nearest_wu, None);
    assert!(o.threat.by_class.is_empty());
    assert_eq!(o.threat.far, 0);
    assert_eq!(o.players.len(), 1);
}

#[test]
fn missing_vitals_are_none_with_a_gap() {
    let mut g = Fake::new();
    let mut b = builder(&mut g);
    let mut bare = Fake::new();
    bare.methods.remove("world.object");
    let o = b.sample(&mut bare, 0).unwrap();
    assert_eq!((o.players[0].hp, o.players[0].shield), (None, None));
    assert!(o.gaps.iter().any(|g| g == "vitals"));
    assert!(o.players[0].alive);
}

#[test]
fn a_dead_player_counts_and_deaths_are_kept() {
    let mut g = Fake::new();
    let mut b = builder(&mut g);
    at(&mut b, &mut g, 0);
    g.alive = false;
    let o = at(&mut b, &mut g, 1);
    assert_eq!((o.players[0].deaths, o.players[0].since_death), (1, 0));
    assert_eq!((o.team.alive, o.team.down), (0, 1));
    assert_eq!(o.pace.now, 1.0);
    assert!(o.events.iter().any(|e| e == "player 0 down"));
    assert_eq!(at(&mut b, &mut g, 4).players[0].since_death, 3);
}

#[test]
fn speed_idle_and_the_call_budget() {
    let mut g = Fake::new();
    let mut b = builder(&mut g);
    for s in 0..4u64 {
        g.pos = [s as f32 * 3.0, 0.0, 0.0];
        let o = at(&mut b, &mut g, s);
        if s == 3 {
            assert!((o.players[0].speed - 3.0).abs() < 1e-4);
            assert_eq!(o.players[0].idle, 0);
        }
    }
    // Standing still: the 6-entry window clears at second 8.
    for s in 4..10u64 {
        let before = g.calls;
        let o = at(&mut b, &mut g, s);
        assert!(g.calls - before <= usize::from(MAX_CALLS));
        assert_eq!(o.players[0].idle, s.saturating_sub(7) as u32, "second {s}");
    }
}

#[test]
fn the_obs_is_never_longer_than_its_limits() {
    let mut g = Fake::new();
    let mut b = builder(&mut g);
    b.inputs.last = (0..6)
        .map(|i| LastAction {
            verb: format!("act{i}"),
            tick: i,
            gate: VerdictKind::Ok,
            out: None,
        })
        .collect();
    let o = at(&mut b, &mut g, 0);
    assert_eq!(o.last.len(), 4);
    assert_eq!(o.last[3].verb, "act5");
    assert!(o.events.len() <= 8 && o.events.iter().all(|e| e.len() <= 60));
}

/// An invented game whose `world.object` has no vitals, but whose
/// `sim.objects` does.
struct Bipeds {
    inner: Fake,
    listed: bool,
}

impl GameLink for Bipeds {
    fn has(&self, method: &str) -> bool {
        (self.listed && method == "sim.objects") || self.inner.has(method)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        match method {
            "world.object" => Ok(json!({"at": 900, "object": {
                "pos": [0.0, 0.0, 0.0], "unit": "e2920023", "alive": true,
            }})),
            "sim.objects" => {
                assert_eq!(params, json!({"kinds": ["bipd"]}));
                Ok(json!({"objects": [
                    {"id": "0xe2920099", "kind": "bipd",
                     "vitality": {"body": 0.1, "depleted": false, "shield": 0.2}},
                    {"id": "0xe2920023", "kind": "bipd",
                     "vitality": {"body": 0.75, "depleted": false, "shield": 0.5},
                     "unit": {"player": "0xec700000"}},
                ]}))
            }
            other => self.inner.call(other, params),
        }
    }
}

#[test]
fn vitals_come_from_the_players_biped_in_sim_objects() {
    let mut g = Fake::new();
    let mut b = builder(&mut g);
    let mut game = Bipeds {
        inner: Fake::new(),
        listed: true,
    };
    let o = b.sample(&mut game, 0).unwrap();
    assert_eq!(o.players[0].hp, Some(0.75));
    assert_eq!(o.players[0].shield, Some(0.5));
    assert!(!o.gaps.iter().any(|g| g == "vitals"));
}

#[test]
fn vitals_stay_a_gap_without_sim_objects() {
    let mut g = Fake::new();
    let mut b = builder(&mut g);
    let mut game = Bipeds {
        inner: Fake::new(),
        listed: false,
    };
    let o = b.sample(&mut game, 0).unwrap();
    assert_eq!((o.players[0].hp, o.players[0].shield), (None, None));
    assert!(o.gaps.iter().any(|g| g == "vitals"));
}
