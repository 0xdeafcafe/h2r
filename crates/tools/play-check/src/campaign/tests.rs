//! A level played from recorded replies: one entry a look, and the game
//! answers from the entry it is on.

use std::collections::{BTreeMap, VecDeque};

use serde_json::{Value, json};

use crate::*;

/// What the game is at one look.
#[derive(Clone)]
enum Look {
    /// Play on foot at a place, with the Clanker's own stuck report or none.
    Play([f64; 3], Option<&'static str>),
    Cutscene,
    Next,
    Gone,
    Hung,
}

struct Game1 {
    looks: VecDeque<Look>,
    now: Look,
    tick: u64,
    calls: Vec<(String, Value)>,
    pictures: Vec<String>,
    restarts: usize,
    zones: bool,
}

impl Game1 {
    fn new(looks: Vec<Look>) -> Self {
        Self {
            looks: looks.into(),
            now: Look::Play([0.0; 3], None),
            tick: 0,
            calls: Vec::new(),
            pictures: Vec::new(),
            restarts: 0,
            zones: false,
        }
    }

    fn sent(&self, method: &str) -> Vec<&Value> {
        self.calls.iter().filter(|(m, _)| m == method).map(|(_, p)| p).collect()
    }

    fn play(&mut self, hints: bool) -> BTreeMap<String, CheckResult> {
        let level = Level {
            game: Game::Halo1,
            name: "a10".into(),
            load_name: "halo1/a10".into(),
            kind: Some(Kind::Campaign),
        };
        let mut rows = BTreeMap::new();
        check_level(self, &level, Some(Group::Campaign), &[], hints, |row| {
            assert!(rows.insert(row.id.clone(), row).is_none(), "an id is written once");
            Ok::<_, ()>(())
        })
        .unwrap();
        rows
    }
}

impl Connection for Game1 {
    fn begin(&mut self, _: Group) {}

    fn call(&mut self, method: &str, params: Value) -> Result<Value, Fault> {
        self.calls.push((method.into(), params.clone()));
        let at = |phase: &str, map: &str, tick: u64| json!({"at":{"phase":phase,"map":map,"tick":tick}});
        Ok(match method {
            "settings.set" | "cheat.set" | "sim.state.set" | "cinematic.skip" => json!({}),
            "game.load" => json!({"queued":true,"name":"halo1_a10","kind":"campaign"}),
            "session.wait" if params["until"]["map"].is_string() => at("cinematic", "halo1_a10", 1),
            "session.wait" => {
                self.now = self.looks.pop_front().unwrap_or(Look::Next);
                self.tick += 15;
                match self.now {
                    Look::Play(..) => at("gameplay", "halo1_a10", self.tick),
                    Look::Cutscene => at("cinematic", "halo1_a10", self.tick),
                    Look::Next => at("gameplay", "halo1_a30", self.tick),
                    Look::Gone => return Err(Fault::new(FaultKind::Disconnected, "The socket closed.")),
                    Look::Hung => return Err(Fault::new(FaultKind::Timeout, "No tick.")),
                }
            }
            "player.bot" if params != json!({}) => json!({"on":true}),
            "player.bot" => {
                let Look::Play(at, stuck) = &self.now else { return Ok(json!({"on":true})) };
                let stuck = stuck.map(|why| {
                    json!({"tick":self.tick,"at":at,"cause":"blocked","why":why,"tried":["waited at door 1"]})
                });
                json!({"on":true,"driving":true,"campaign":{
                    "hints":true,"aim":null,"stuck":stuck,"by_itself":4,"by_hint":1,
                    "ground_seen":9,"searches":0,"quiet_ticks":0,"steps":[],"map":"halo1_a10","fault":null}})
            }
            "world.query" => {
                let Look::Play(at, _) = &self.now else { return Ok(json!({"objects":[]})) };
                json!({"objects":[{"id":"player.0","local_user":0,"unit":"e0000001","pos":at}]})
            }
            // There is no ground further out than 100.
            "collision.trace" => {
                let at = &params["start"];
                match at[0].as_f64() < Some(100.0) {
                    true => json!({"position":[at[0],at[1],-0.05],"plane":[0.0,0.0,1.0,0.0]}),
                    false => json!({"position":null,"plane":null}),
                }
            }
            "campaign.route" if self.zones => json!({"route":[
                {"trigger":"hall","index":3,"centre":[10.0,0.0,0.0],"script":"mission"},
                {"trigger":"#7","index":7,"centre":[30.0,0.0,0.0],"script":"h3_zone_volumes"},
                {"trigger":"cliff","index":9,"centre":[200.0,0.0,0.0],"script":"mission"},
                {"trigger":"camp","index":11,"centre":[40.0,0.0,0.0],"script":"mission"},
                {"trigger":"bridge","index":5,"centre":[50.0,0.0,0.0],"script":"mission"},
            ]}),
            "campaign.route" => json!({"route":[
                {"trigger":"hall","index":3,"centre":[10.0,0.0,0.0],"script":"mission"},
                {"trigger":"bridge","index":5,"centre":[50.0,0.0,0.0],"script":"mission"},
            ]}),
            "campaign.waits" => json!({"waits":[{"script":"mission","rest":"sleep_until",
                "expression":"(volume_test_objects bridge (players))","triggers":[5]}]}),
            "campaign.checkpoint" => json!({"last_save_tick":30}),
            "cheat.list" => json!({"cheats":[{"name":"god","value":true,"refused":null,"pending":null}]}),
            "cinematic.list" => json!({"cinematics":[
                {"name":"intro","ticks":60,"open":0,"state":"sleeping","events":[]}]}),
            "hs.faults" => json!({"faults":[]}),
            "hs.calls" => json!({"calls":[],"next":0}),
            "audio.voices" => json!({"starts":{"admitted":1}}),
            other => panic!("unexpected {other} {params}"),
        })
    }

    fn log_cut(&mut self) -> Vec<String> {
        vec!["last line".into()]
    }

    fn picture(&mut self, name: &str) -> Option<String> {
        self.pictures.push(name.into());
        Some(format!("pictures/{name}.png"))
    }

    fn restart(&mut self) -> bool {
        self.restarts += 1;
        true
    }
}

fn walk(from: f64, to: f64) -> Vec<Look> {
    (from as i64..=to as i64).step_by(2).map(|x| Look::Play([x as f64, 0.0, 0.0], None)).collect()
}

/// The end: another level loads, and is up.
fn play_to_the_end(mut looks: Vec<Look>, hints: bool) -> (Game1, BTreeMap<String, CheckResult>) {
    looks.push(Look::Next);
    let mut game = Game1::new(looks);
    let rows = game.play(hints);
    (game, rows)
}

#[test]
fn a_level_played_through_takes_one_instruction_and_no_waypoint() {
    let (game, rows) = play_to_the_end(walk(0.0, 60.0), true);
    let end = &rows["campaign.end"];
    assert_eq!(end.status, Status::Passed, "{}", end.message);
    assert!(end.message.contains("by itself"));
    assert_eq!((end.numbers["rescues"], end.numbers["triggers_reached"]), (0.0, 2.0));
    let asked: Vec<_> = game.sent("player.bot").into_iter().filter(|p| **p != json!({})).collect();
    assert_eq!(asked, [&json!({"goal":"campaign","hints":true})]);
    assert!(game.sent("sim.state.set").is_empty());
    assert_eq!(rows["campaign.god"].status, Status::Passed);
    assert_eq!(rows["campaign.own_steps"].numbers["percent"], 80.0);
    // Nothing can hurt the player before the level is even asked for.
    let first = |m: &str| game.calls.iter().position(|(n, _)| n == m).unwrap();
    assert!(first("cheat.set") < first("game.load"));
}

#[test]
fn hints_can_be_turned_off() {
    let (game, _) = play_to_the_end(walk(0.0, 10.0), false);
    assert!(game.sent("player.bot").contains(&&json!({"goal":"campaign","hints":false})));
}

#[test]
fn a_stuck_clanker_is_written_down_and_moved_on_and_that_counts() {
    let mut looks = walk(0.0, 10.0);
    looks.push(Look::Play([20.0, 0.0, 0.0], Some("door 1 stays shut.")));
    looks.extend(walk(50.0, 60.0));
    let (game, rows) = play_to_the_end(looks, true);
    let stuck = &rows["campaign.stuck.bridge"];
    assert_eq!(stuck.status, Status::Failed);
    for part in ["door 1 stays shut", "waited at door 1", "mission waits for (volume_test_objects bridge"] {
        assert!(stuck.message.contains(part), "{}", stuck.message);
    }
    assert_eq!(stuck.position, Some([20.0, 0.0, 0.0]));
    assert_eq!(stuck.pictures, ["pictures/campaign.stuck.bridge.png"]);
    assert_eq!(game.sent("sim.state.set")[0]["pos"], json!([50.0, 0.0, 0.0]));
    let end = &rows["campaign.end"];
    assert_eq!(end.status, Status::Failed);
    assert!(end.message.contains("with 1 rescue"), "{}", end.message);
}

#[test]
fn a_rescue_goes_where_the_mission_waits_and_there_is_ground() {
    let stuck = |why| Look::Play([20.0, 0.0, 0.0], Some(why));
    for (why, x) in [("door 1 stays shut.", 50.0), ("I found no way to camp.", 40.0), ("I found no way to cliff.", 50.0)] {
        let mut looks = walk(0.0, 10.0);
        looks.push(stuck(why));
        looks.push(Look::Next);
        let mut game = Game1::new(looks);
        game.zones = true;
        game.play(true);
        let moved = game.sent("sim.state.set");
        assert_eq!(moved.len(), 1, "{why}");
        assert_eq!(moved[0]["pos"], json!([x, 0.0, 0.0]), "{why}");
    }
}

#[test]
fn a_crash_and_a_hang_are_written_down_and_the_level_goes_on() {
    for (stop, word) in [(Look::Gone, "stopped"), (Look::Hung, "hung")] {
        let mut looks = walk(0.0, 10.0);
        looks.push(stop);
        looks.extend(walk(0.0, 4.0));
        looks.extend(walk(50.0, 60.0));
        let (game, rows) = play_to_the_end(looks, true);
        let crash = &rows["campaign.crash.bridge"];
        assert!(crash.message.contains(word), "{}", crash.message);
        assert!(crash.message.contains("between hall and bridge"), "{}", crash.message);
        assert_eq!(crash.log, ["last line"]);
        assert_eq!(game.restarts, 1);
        assert_eq!(game.sent("game.load").len(), 2);
        assert_eq!(rows["campaign.end"].numbers["crashes"], 1.0);
        assert_eq!(rows["campaign.god"].status, Status::Passed);
    }
}

#[test]
fn a_cutscene_is_pictured_and_its_length_checked() {
    let mut looks = vec![Look::Cutscene; 5];
    looks.extend(walk(0.0, 60.0));
    let (game, rows) = play_to_the_end(looks, true);
    let scene = &rows["campaign.scene.intro"];
    assert_eq!(scene.status, Status::Passed, "{}", scene.message);
    assert_eq!(game.pictures, ["scene.intro.start", "scene.intro.middle", "scene.intro.end"]);

    let mut looks = vec![Look::Cutscene; 40];
    looks.extend(walk(0.0, 60.0));
    let (_, rows) = play_to_the_end(looks, true);
    assert_eq!(rows["campaign.scene.intro"].status, Status::Failed);
}

#[test]
fn a_place_is_new_or_mended_against_the_last_run() {
    let level = Level { game: Game::Halo1, name: "a10".into(), load_name: "halo1/a10".into(), kind: None };
    let mut report = LevelReport::new(level);
    let last: BTreeMap<_, _> =
        [("campaign.end".to_owned(), Status::Failed), ("campaign.stuck.hall".to_owned(), Status::Failed)].into();
    let row = |id: &str| CheckResult::new(Group::Campaign, id, Status::Failed, "<b>");
    report.record(row("campaign.stuck.bridge"), &last);
    let mut end = row("campaign.end");
    end.numbers.insert("finished".into(), 1.0);
    report.record(end, &last);
    let mut latest = report.clone();
    report.settle(&mut latest, &last);
    let change = |id: &str, status| Change { id: id.into(), status };
    assert_eq!(
        report.changes,
        [
            change("campaign.stuck.bridge", ChangeStatus::NewlyBroken),
            change("campaign.stuck.hall", ChangeStatus::NewlyMended),
        ]
    );
    let mut next = last;
    report.remember(&mut next);
    assert!(!next.contains_key("campaign.stuck.hall"));

    let mut run = RunReport::new(1);
    run.levels.push(report);
    let page = page(&run);
    assert!(page.contains("campaign.stuck.bridge") && page.contains("New") && page.contains("&lt;b&gt;"));
}
