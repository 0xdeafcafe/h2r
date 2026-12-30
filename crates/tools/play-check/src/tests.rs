use std::collections::{BTreeMap, VecDeque};

use serde_json::{Value, json};

use crate::*;

struct Recording {
    answers: VecDeque<(&'static str, Result<Value, Fault>)>,
    calls: Vec<(&'static str, Value)>,
}

impl Recording {
    fn ready() -> Self {
        let mut game = Self {
            answers: VecDeque::new(),
            calls: Vec::new(),
        };
        game.ok("settings.set", json!({}));
        game.ok(
            "session.status",
            json!({"at":{"phase":"menu","tick":16,"map":"mainmenu","activation":1}}),
        );
        game.ok(
            "game.load",
            json!({"name":"halo1_bloodgulch","kind":"multiplayer","queued":true}),
        );
        game.ok(
            "session.status",
            json!({"at":{"phase":"loading","tick":16,"map":"mainmenu","activation":1}}),
        );
        game.ok(
            "session.wait",
            json!({"at":{"phase":"gameplay","tick":30,"map":"halo1_bloodgulch","activation":2}}),
        );
        game
    }

    fn ok(&mut self, method: &'static str, result: Value) {
        self.answers.push_back((method, Ok(result)));
    }

    fn check(&mut self, group: Group, physics: &[Game]) -> (Vec<CheckResult>, Option<Fault>) {
        let level = Level {
            game: Game::Halo1,
            name: "bloodgulch".into(),
            load_name: "halo1/bloodgulch".into(),
            kind: Some(Kind::Multiplayer),
        };
        let mut checks = Vec::new();
        let failure = check_level(self, &level, Some(group), physics, true, |row| {
            checks.push(row);
            Ok::<_, ()>(())
        })
        .unwrap();
        assert!(self.answers.is_empty());
        (checks, failure)
    }
}

impl Connection for Recording {
    fn begin(&mut self, _: Group) {}

    fn call(&mut self, method: &str, params: Value) -> Result<Value, Fault> {
        let (expected, answer) = self
            .answers
            .pop_front()
            .unwrap_or_else(|| panic!("unexpected {method} {params}"));
        assert_eq!(method, expected);
        self.calls.push((expected, params));
        answer
    }

    fn log_cut(&mut self) -> Vec<String> {
        vec!["load: active".into()]
    }
}

#[test]
fn loads_the_qualified_level_and_checks_all_spawn_pages() {
    let mut game = Recording::ready();
    game.ok("probe.spawns", json!({"at":{"tick":31}, "next":128, "spawns":[
        {"index":0,"position":[1.0,2.0,3.0],"floor":{"position":[1.0,2.0,2.9],"normal":[0.0,0.0,1.0]},"overlap":false},
        {"index":1,"position":[3.0,2.0,1.0],"floor":null,"overlap":false},
    ]}));
    game.ok("probe.spawns", json!({"at":{"tick":32},"next":null,"spawns":[
        {"index":130,"position":[3.0,2.0,1.0],"floor":null,"overlap":null,"why":"Inactive BSP."},
        {"index":131,"position":[1.0,2.0,3.0],"floor":{"position":[1.0,2.0,2.8],"normal":[0.0,0.0,1.0]},"overlap":true},
    ]}));
    let (rows, fault) = game.check(Group::Spawns, &[]);
    assert!(fault.is_none());
    assert_eq!(game.calls[2].1["scenario"], "halo1/bloodgulch");
    assert_eq!(game.calls[6].1["offset"], 128);
    assert_eq!(
        rows.iter().map(|r| r.status).collect::<Vec<_>>(),
        [
            Status::Passed,
            Status::Passed,
            Status::Failed,
            Status::NotRun,
            Status::Failed
        ]
    );
    assert!(rows[2].picture);
    assert_eq!(rows[4].thing.as_deref(), Some("starting_locations:131"));
    assert_eq!(rows[4].position, Some([1.0, 2.0, 3.0]));
}

#[test]
fn socket_timeout_keeps_completed_results_and_stops_the_level() {
    let mut game = Recording::ready();
    game.answers.push_back((
        "probe.spawns",
        Err(Fault::new(FaultKind::Timeout, "No reply.")),
    ));
    let (rows, fault) = game.check(Group::Spawns, &[]);
    assert_eq!(fault.unwrap().kind, FaultKind::Timeout);
    assert_eq!(rows[0].status, Status::Passed);
    assert_eq!(rows[1].status, Status::Failed);
}

#[test]
fn physics_filter_sets_the_whole_matchs_physics_before_loading() {
    let mut game = Recording::ready();
    game.ok("world.query", json!({"objects":[]}));
    let (rows, fault) = game.check(Group::Walk, &[Game::Halo3]);
    assert!(fault.is_none());
    assert_eq!(
        game.calls[0].1,
        json!({"key":"game.sandbox.physics","value":"halo3"})
    );
    assert_eq!(rows[0].id, "physics.halo3.opens");
    assert_eq!(rows[1].requested_physics, Some(Game::Halo3));
    assert_eq!(rows[1].status, Status::Failed);
}

#[test]
fn a_walk_is_credited_to_the_engine_that_stamped_its_own_ticks() {
    let row = |moved_by: &str, moved_tick: u64, tick: u64| json!({"tick":tick,"moved_by":moved_by,"moved_tick":moved_tick});
    let verdict = |ticks: Value| {
        let row = CheckResult::new(Group::Walk, "walk.forward", Status::Passed, "");
        let row = crate::checks::observed(row, &json!({"model":"halo1","ticks":ticks}), Some(Game::Halo1));
        (row.moved_by, row.status)
    };
    assert_eq!(verdict(json!([row("halo1", 4, 4), row("halo1", 5, 5)])), (Some(Game::Halo1), Status::Passed));
    assert_eq!(verdict(json!([row("halo1", 4, 4), row("halo2", 5, 5)])), (Some(Game::Halo2), Status::Failed));
    // The game's tick is one past the move it shows.
    assert_eq!(verdict(json!([row("halo1", 3, 4)])), (Some(Game::Halo1), Status::Passed));
    // An old stamp names nobody.
    assert_eq!(verdict(json!([row("halo1", 2, 4)])), (None, Status::Passed));
}

#[test]
fn a_player_who_starts_in_a_vehicle_is_not_walked() {
    let mut game = Recording::ready();
    game.ok("world.query", json!({"objects":[
        {"id":"player.0","local_user":0,"unit":"e1230042","vehicle":"vehicle.e1240043","pos":[1.0,2.0,3.0]},
    ]}));
    let (rows, fault) = game.check(Group::Walk, &[Game::Halo3]);
    assert!(fault.is_none());
    assert_eq!((rows.len(), rows[1].status), (2, Status::NotRun));
}

#[test]
fn filtering_keeps_the_last_measured_verdict() {
    let level = Level {
        game: Game::Halo3,
        name: "guardian".into(),
        load_name: "halo3/guardian".into(),
        kind: Some(Kind::Multiplayer),
    };
    let mut previous = BTreeMap::from([
        ("opens".into(), Status::Passed),
        ("spawns.0".into(), Status::Failed),
    ]);
    let mut current = LevelReport::new(level.clone());
    current.record(
        CheckResult::new(Group::Opens, "opens", Status::NotRun, "Stopped."),
        &previous,
    );
    current.record(
        CheckResult::new(Group::Spawns, "spawns.0", Status::Passed, "Start clear."),
        &previous,
    );
    assert_eq!(
        current.changes,
        [Change {
            id: "spawns.0".into(),
            status: ChangeStatus::NewlyMended
        }]
    );
    current.remember(&mut previous);
    assert_eq!(previous["opens"], Status::Passed);
    assert_eq!(previous["spawns.0"], Status::Passed);
    let mut later = LevelReport::new(level);
    later.record(
        CheckResult::new(Group::Opens, "opens", Status::Failed, "Could not open."),
        &previous,
    );
    assert_eq!(
        later.changes,
        [Change {
            id: "opens".into(),
            status: ChangeStatus::NewlyBroken
        }]
    );
}
