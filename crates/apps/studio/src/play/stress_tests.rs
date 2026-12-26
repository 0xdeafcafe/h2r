//! The live stress run with no game and no disc: what a person does to a
//! level, one step after another, by the methods an agent calls. The games
//! are invented ones behind `h2`s that are shell scripts. Every frame of
//! every step, the World may be loading or reconnecting, and never says a
//! game exited, was lost or is being started again.

use std::time::{Duration, Instant};

use agent::Access;
use agent_proto::sim::method::MAP_RELOAD;
use agent_proto::{Endpoint, RpcError};
use scenario_edit::BlockKind;
use serde_json::{Value, json};
use studio_proto::method as m;

use super::picture::Picture;
use super::rebuild::tests::{Shown, script};
use super::testing::{Temp, fake::FakeEdits};
use super::{Play, SIM_MOUNT, Waiting, camera, launch};
use crate::api::Api;
use crate::app::{Action, App};

/// Starts one test asks for at most: their sockets' links go.
const STARTS: u32 = 16;

/// What the World may say on the way from one step to the next.
const ON_THE_WAY: [&str; 5] = ["none", "starting", "reconnecting", "waiting", "stopped"];

/// Studio on a disc of invented levels, each with a game of its own.
struct Stress {
    play: Play,
    app: App,
    levels: Vec<(&'static str, Shown)>,
    /// The start whose game was told which copy it runs.
    told: u32,
    first: u32,
    t: Temp,
}

impl Drop for Stress {
    fn drop(&mut self) {
        for n in self.first..self.first + STARTS {
            let _ = std::fs::remove_file(launch::socket_for_launch(n));
        }
        let _ = std::fs::remove_dir_all(launch::scratch());
    }
}

impl Stress {
    /// The first of `maps` open with its game at rest. `first` keeps this
    /// test's sockets apart from the other tests'.
    fn new(tag: &str, first: u32, maps: &[&'static str]) -> Stress {
        let t = Temp::new(tag);
        let disc = t.0.join("disc");
        std::fs::create_dir_all(disc.join("maps")).unwrap();
        std::fs::write(disc.join("default.xbe"), b"invented").unwrap();
        let mut levels = Vec::new();
        let mut links = String::new();
        for map in maps {
            std::fs::copy(t.map(map), disc.join(format!("maps/{map}.map"))).unwrap();
            let shown = Shown::start(&t, &format!("{tag}-{map}"), map, 40);
            links += &format!("{map}) ln -s '{}' \"${}\" ;;\n", shown.game.path.display(), agent_proto::ENV);
            levels.push((*map, shown));
        }
        // It writes down its process and its level, and becomes that
        // level's game.
        script(
            &t.0.join("h2"),
            &format!(
                "[ \"$1\" = settings ] && exit 1\n\
                 while [ $# -gt 0 ] && [ \"$1\" != --level ]; do shift; done\n\
                 [ $# -gt 1 ] || exit 1\n\
                 level=${{2##*/}}\n\
                 echo \"$$ $level\" >> '{}'\n\
                 case \"$level\" in\n{links}*) exit 1 ;;\nesac\n\
                 exec sleep 120\n",
                t.0.join("starts").display(),
            ),
        );
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(disc.join("maps")));
        app.dispatch(Action::SelectMap(maps[0].into()));
        assert_eq!(app.session.map_name(), Some(maps[0]));
        app.pairing.live_world = true;
        let mut play = Play::new();
        play.launches = first;
        play.h2_path = t.0.join("h2").display().to_string();
        let mut run = Stress { play, app, levels, told: first, first, t };
        run.settled("the level's game at rest");
        assert!(run.app.pairing.held);
        run
    }

    fn shown(&self, map: &str) -> &Shown {
        &self.levels.iter().find(|(name, _)| *name == map).expect("a level of the disc").1
    }

    /// One frame of the window and `game.status` after it.
    fn frame(&mut self, step: &str) -> Value {
        self.app.poll_jobs();
        self.play.update(&mut self.app);
        // The invented game of a level is one process for all its starts: a
        // new start is told the copy it was given and has no edits.
        if self.play.launches != self.told
            && let Some(sum) = self.play.launched_copy.as_ref().map(|(_, _, sum)| *sum)
            && let Some(map) = self.play.own_document.clone()
        {
            self.told = self.play.launches;
            let mut edits = self.shown(&map).game.edits.lock().unwrap();
            *edits = FakeEdits::default();
            edits.checksum = sum;
        }
        self.feed();
        let v = self.call(m::GAME_STATUS, Value::Null);
        let said = v["recovery"]["state"].as_str().unwrap();
        assert!(ON_THE_WAY.contains(&said), "{step}: the World says {said}: {v}");
        assert!(v["exited"].is_null() && v["restarts"] == 0, "{step}: {v}");
        v
    }

    /// The invented game refuses `render.picture.open`: its ring is opened
    /// in its place.
    fn feed(&mut self) {
        let Some(Endpoint::Unix(socket)) = self.play.endpoint().filter(|_| self.play.is_paired()) else { return };
        if !self.app.pairing.picture.as_ref().is_some_and(Picture::dead) {
            return;
        }
        let Ok(to) = std::fs::read_link(socket) else { return };
        let picture = self.levels.iter().find(|(_, shown)| shown.game.path == to).map(|(_, shown)| shown.picture());
        if picture.is_some() {
            self.app.pairing.picture = picture;
        }
    }

    fn until(&mut self, step: &str, mut done: impl FnMut(&Self, &Value) -> bool) -> Value {
        let end = Instant::now() + Duration::from_secs(40);
        loop {
            let v = self.frame(step);
            if done(self, &v) {
                return v;
            }
            assert!(
                Instant::now() < end,
                "timed out after {step}: {v}; pending: {:?}; log: {:?}",
                self.app.pairing.pending,
                self.app.log().iter().map(|l| &l.status).collect::<Vec<_>>()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Frames until nothing is on its way: the open level's picture shows
    /// with nothing over it, and its game holds every edit.
    fn settled(&mut self, step: &str) -> Value {
        self.until(step, |run, v| {
            v["recovery"]["state"] == "none"
                && v["world"]["phase"] == "live"
                && v["matches"] == "same"
                && v["edits_blocked"].is_null()
                && run.app.pairing.player().is_some()
                && run.app.pairing.pending.is_empty()
                && !run.app.live.owed.send
                && !run.app.live.owed.build
                && !run.play.edit_in_flight()
                && run.play.reload_copy.is_none()
                && run.play.waiting == Waiting::Idle
        })
    }

    #[track_caller]
    fn call(&mut self, method: &str, params: Value) -> Value {
        Api::new().call(&mut self.app, method, params).unwrap_or_else(|e| panic!("{method}: {}", e.message))
    }

    /// A step, and the World settled after it.
    #[track_caller]
    fn step(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params);
        self.settled(method)
    }

    /// `game.mode`, `game.pause` or `game.resume`, and where it leaves the
    /// game: its stance, and whether it is paused.
    fn mode(&mut self, method: &str, params: Value, stance: &str, paused: bool) {
        self.call(method, params);
        self.until(method, |_, v| v["stance"] == stance && v["paused"] == paused);
        let v = self.settled(method);
        assert_eq!((&v["stance"], &v["paused"]), (&json!(stance), &json!(paused)), "{method}: {v}");
    }

    fn flag(&self) -> Option<[f32; 3]> {
        self.app.session.scenario().unwrap().get(BlockKind::NetgameFlags, 0, "position").unwrap().as_vec3()
    }

    fn spawns(&self) -> usize {
        self.app.session.scenario().unwrap().block(BlockKind::StartingLocations).len()
    }

    fn pid(&self) -> Option<u32> {
        self.play.child.as_ref().map(|c| c.id())
    }

    /// Every start so far, `(process, level)`, oldest first.
    fn starts(&self) -> Vec<(u32, String)> {
        let said = std::fs::read_to_string(self.t.0.join("starts")).unwrap();
        said.lines()
            .map(|line| {
                let (pid, level) = line.split_once(' ').unwrap();
                (pid.parse().unwrap(), level.to_owned())
            })
            .collect()
    }

    /// The levels of the games that run now.
    fn running(&self) -> Vec<String> {
        let runs = |pid: u32| {
            std::process::Command::new("/bin/sh")
                .args(["-c", &format!("kill -0 {pid}")])
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap()
                .success()
        };
        self.starts().into_iter().filter(|(pid, _)| runs(*pid)).map(|(_, level)| level).collect()
    }

    /// Frames until the open level's game has its simulation unmounted, or
    /// mounted again.
    fn unmounted(&mut self, on: bool) {
        self.until("sim.mount", |run, _| {
            run.app.session.map_name().is_some_and(|map| run.shown(map).game.agent.is_unmounted() == on)
        });
    }

    /// Whether the open level's game was ever told to run its simulation.
    fn played(&self) -> bool {
        let map = self.app.session.map_name().expect("an open level");
        self.shown(map).game.calls(SIM_MOUNT).contains(&json!({"mounted": true}))
    }
}

/// Edit, play, pause, resume, edit and a dropped link, twice over: the same
/// game from the first step to the last, holding every edit.
#[test]
fn rounds_of_editing_and_playing_keep_the_one_game() {
    let mut run = Stress::new("stress-rounds", 7800, &["alpha"]);
    let pid = run.pid();
    let spawns = run.spawns();
    for round in 0..2u8 {
        let at = [f32::from(round) + 5.0, 6.0, 7.0];
        run.step(m::VIEW_CAMERA, json!({"yaw": 45, "pitch": 30, "distance": 40}));

        // The invented level has room for no more spawns: one goes first.
        run.step(m::SCENARIO_DELETE, json!({"block": "starting_locations", "index": 1}));
        run.step(m::SCENARIO_ADD, json!({"block": "starting_locations", "like": 0, "position": [8, -15, -2]}));
        assert_eq!(run.spawns(), spawns);

        let was = run.flag();
        run.step(m::SCENARIO_MOVE, json!({"block": "netgame_flags", "index": 0, "position": at}));
        run.step(m::DOC_UNDO, json!({"doc": "map"}));
        assert_eq!(run.flag(), was);
        run.step(m::DOC_REDO, json!({"doc": "map"}));
        assert_eq!(run.flag(), Some(at));

        run.step(m::SCENARIO_DELETE, json!({"block": "starting_locations", "index": 1}));
        run.step(m::DOC_UNDO, json!({"doc": "map"}));
        assert_eq!(run.spawns(), spawns);

        run.step(m::VIEW_LIGHTING, json!({"mode": "flat"}));
        let v = run.step(m::VIEW_LIGHTING, json!({"mode": "game"}));
        assert_eq!(v["stance"], "edit", "no edit starts Play: {v}");

        run.mode(m::GAME_MODE, json!({"mode": "play"}), "playing", false);
        run.unmounted(false);
        run.mode(m::GAME_PAUSE, Value::Null, "edit", true);
        run.mode(m::GAME_RESUME, Value::Null, "playing", false);
        run.mode(m::GAME_MODE, json!({"mode": "edit"}), "edit", true);
        run.unmounted(true);
        assert_eq!(run.app.pairing.view.mode(), camera::Mode::Editor);

        run.call(m::GAME_DEBUG_DROP_LINK, Value::Null);
        run.until("the dropped link", |_, v| v["live"]["link"]["reconnects"] == round + 1);
        let v = run.settled("the link's return");
        assert_eq!((&v["stance"], &v["live_edits"]), (&json!("edit"), &json!(true)), "{v}");
    }
    assert_eq!(run.pid(), pid, "the same game");
    assert_eq!(run.starts().len(), 1);
    assert!(run.app.is_dirty(), "the edits are still unsaved");
}

/// Level after level, one opened over another before its game was up, then
/// Stop and Start: one game at a time, always the open level's.
#[test]
fn switching_levels_runs_one_game_on_the_open_one() {
    let mut run = Stress::new("stress-maps", 7820, &["alpha", "beta", "gamma"]);
    for map in ["beta", "gamma", "alpha"] {
        run.step(m::SCENARIO_MOVE, json!({"block": "netgame_flags", "index": 0, "position": [9, 9, 9]}));
        let v = run.step(m::DOC_OPEN, json!({"map": map, "discard": true}));
        assert_eq!((&v["open_map"], &v["map"], &v["launched"]["map"]), (&json!(map), &json!(map), &json!(map)), "{v}");
        assert_eq!(run.running(), [map]);
        assert_ne!(run.flag(), Some([9.0; 3]), "the edit was discarded");
        run.step(m::VIEW_CAMERA, json!({"yaw": 120, "pitch": 20, "distance": 30}));
    }
    assert_eq!(run.starts().len(), 4, "one start a level: {:?}", run.starts());

    for map in ["beta", "alpha", "gamma"] {
        run.call(m::DOC_OPEN, json!({"map": map, "discard": true}));
        run.frame("a level opened over another");
    }
    let v = run.settled("the last of three levels");
    assert_eq!((&v["open_map"], &v["map"]), (&json!("gamma"), &json!("gamma")), "{v}");
    assert_eq!(run.running(), ["gamma"]);

    run.call(m::GAME_STOP, Value::Null);
    run.until("game.stop", |_, v| v["world"]["phase"] == "stopped");
    let starts = run.starts().len();
    for _ in 0..50 {
        let v = run.frame("a stopped World");
        assert_eq!((&v["world"]["phase"], &v["launched"]["state"]), (&json!("stopped"), &json!("none")), "{v}");
    }
    assert!(run.running().is_empty());
    assert_eq!(run.starts().len(), starts, "a stopped World starts nothing");

    let v = run.step(m::GAME_START, json!({}));
    assert_eq!((&v["map"], &v["stance"]), (&json!("gamma"), &json!("playing")), "{v}");
    assert_eq!(run.running(), ["gamma"]);
    assert_eq!(run.starts().len(), starts + 1);
}

/// An edit the game takes only by loading the level again leaves it as it
/// was, at rest on the editor camera: nobody pressed Play.
#[test]
fn an_edit_that_loads_the_level_again_does_not_start_play() {
    let mut run = Stress::new("stress-reload", 7840, &["alpha"]);
    let v = run.step(m::SCENARIO_DELETE, json!({"block": "starting_locations", "index": 1}));
    assert_eq!(run.shown("alpha").game.calls(MAP_RELOAD).len(), 1);
    assert_eq!((&v["stance"], &v["camera"]), (&json!("edit"), &json!("editor")), "{v}");
    assert!(run.app.pairing.held && !run.played());

    // Play after it plays.
    run.mode(m::GAME_MODE, json!({"mode": "play"}), "playing", false);
    run.until("Play", |run, _| run.played());
}

/// A game that cannot load the copy over its level is started again on it,
/// at rest like the one before.
#[test]
fn a_refused_load_at_rest_starts_the_level_again_at_rest() {
    let mut run = Stress::new("stress-refused", 7860, &["alpha"]);
    let old = run.pid();
    run.shown("alpha").game.agent.add_game_method(MAP_RELOAD, Access::Act, |_, _| {
        Err(RpcError::new(agent_proto::sim::REFUSED, "cannot bind the copy"))
    });
    let v = run.step(m::SCENARIO_DELETE, json!({"block": "starting_locations", "index": 1}));
    assert!(run.pid().is_some() && run.pid() != old, "another process");
    assert_eq!(run.running(), ["alpha"]);
    assert_eq!((&v["stance"], &v["camera"]), (&json!("edit"), &json!("editor")), "{v}");
    assert!(run.app.pairing.held && !run.played());
}
