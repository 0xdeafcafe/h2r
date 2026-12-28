//! Training over rounds that are written rather than played.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use sim_bench::clanker::move_of;
use sim_bench::config::{Batch as Planned, load_batch};
use sim_bench::metrics::{End, MatchResult, PlayerReport, Wall};

use super::*;

/// Rounds that are written down. The nearer a side's aggression is to 0.9,
/// the more it kills.
pub(crate) struct Fake {
    log: Arc<Mutex<Vec<String>>>,
    /// Rounds that never end, by a part of their id.
    never: Option<&'static str>,
    /// The nav its rounds say they had.
    nav: &'static str,
    left: Option<(PathBuf, Planned)>,
}

impl Fake {
    /// It, and what is asked of it.
    pub(crate) fn new() -> (Fake, Arc<Mutex<Vec<String>>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        (Fake { log: log.clone(), never: None, nav: "loaded", left: None }, log)
    }

    fn write(&self, dir: &Path, batch: &Planned) {
        let out = dir.join(&batch.config.out).join("runs");
        for run in batch.runs.iter().filter(|r| self.never.is_none_or(|n| !r.id.contains(n))) {
            let folder = out.join(&run.id);
            std::fs::create_dir_all(&folder).unwrap();
            let swapped = run.id.ends_with("-swapped");
            let player = |team: i32| {
                let arm = if (team == 0) == swapped { batch.config.b.as_ref().unwrap() } else { &batch.config.a };
                let to = arm.tuning.as_ref().and_then(|t| t.aggression).unwrap_or(0.5);
                let kills = (20.0 - 20.0 * (to - 0.9).abs()).round() as i32;
                PlayerReport { index: team as u8, name: format!("b{team}"), bot: true, arm: arm.name.clone(), team: Some(team), kills, score: kills, ..PlayerReport::default() }
            };
            let report = Report {
                format: sim_bench::metrics::FORMAT.into(),
                match_: serde_json::Value::Null,
                result: MatchResult { end: End::GameOver, winner: None, teams: vec![] },
                ticks: 0,
                state_hashes_v1: Vec::new(),
                state_components_v1: None,
                state_digest_v1: None,
                game_seconds: 60.0,
                wall: Wall::default(),
                players: vec![player(0), player(1)],
                kills: vec![],
                nav: self.nav.into(),
                dispatch_per_tick: None,
                bounce: None,
                drops: None,
                bounces: None,
                firefight: None,
                rounds: Vec::new(),
                flat: None,
                guest_census: None,
                tick_phases: None,
                notes: vec![],
            };
            std::fs::write(folder.join("report.json"), serde_json::to_vec(&report).unwrap()).unwrap();
            watch::tests::trace("lockout").write(&folder.join(sim_bench::spatial::FILE_NAME)).unwrap();
        }
    }
}

impl Rounds for Fake {
    fn start(&mut self, dir: &Path, parallel: u32) -> Result<(), String> {
        let batch = load_batch(&dir.join("batch.json"))?;
        self.log.lock().unwrap().push(format!("{} rounds, {parallel} at once", batch.runs.len()));
        self.left = Some((dir.to_owned(), batch));
        Ok(())
    }

    fn poll(&mut self) -> Batch {
        if let Some((dir, batch)) = self.left.take() {
            self.write(&dir, &batch);
        }
        Batch::Ended("done".into())
    }

    fn stop(&mut self) {
        self.left = None;
        self.log.lock().unwrap().push("stopped".into());
    }
}

pub(crate) fn form() -> Setup {
    Setup { maps: vec!["lockout".into()], tries: 2, rounds: 2, steps: 3, bots: 1, ..Setup::default() }
}

/// An app whose training plays `fake`'s rounds in `dir`.
pub(crate) fn app(dir: &Path, fake: Fake) -> App {
    let mut app = App::new();
    let dirs = Dirs { runs: dir.join("runs"), models: dir.join("models") };
    *app.training = Training::with(dirs, Box::new(fake));
    app.training.form = form();
    app
}

/// Turns of the training, a second apart each.
pub(crate) fn turns(app: &mut App, from: Instant, n: u64) -> Instant {
    for i in 0..n {
        app.training.tick(from + Duration::from_secs(i));
    }
    from + Duration::from_secs(n)
}

#[test]
fn a_level_the_disc_has_not_is_said_before_the_run_starts() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Fake::new().0);
    app.maps = vec!["Lockout".into(), "midship".into()];
    app.training.form.maps = vec!["lockout".into(), "halo2/midship".into(), "halo3/guardian".into()];
    assert_eq!(app.training_off(), None);
    app.training.form.maps.push("no_such_level".into());
    let why = app.training_start().unwrap_err();
    assert_eq!(why, "There is no level called no_such_level: pick one under Maps");
}

#[test]
fn a_run_plays_its_steps_and_is_done() {
    let dir = tempfile::tempdir().unwrap();
    let (fake, log) = Fake::new();
    let mut app = app(dir.path(), fake);
    app.training_start().unwrap();
    assert!(app.training_off().unwrap().contains("already"));
    turns(&mut app, Instant::now(), 60);
    assert_eq!(app.training.state, State::Done, "{:?}", app.training.state);
    let run = &app.training.open.as_ref().unwrap().run;
    assert_eq!(run.steps.len(), 3);
    // A try is two seeds from both sides; a step is the clanker and two.
    assert_eq!(log.lock().unwrap().iter().filter(|l| l.starts_with("4 rounds")).count(), 9);
    // Its last step's best try can be watched; the others are gone.
    let rounds = app.training.rounds(3);
    assert_eq!(rounds.len(), 4);
    let kept = app.training.open.as_ref().unwrap().dir.join("step-3");
    assert_eq!(std::fs::read_dir(kept).unwrap().count(), 1);
    // What is on disk is what is on show.
    let id = app.training.open.as_ref().unwrap().id.clone();
    app.training.open = None;
    app.training_open(&id).unwrap();
    assert_eq!((app.training.open.as_ref().unwrap().run.steps.len(), app.training.state.clone()), (3, State::Done));
    assert!(app.training_resume().unwrap_err().contains("3 steps"));
}

#[test]
fn nothing_plays_until_it_is_started_and_never_beside_a_game() {
    let dir = tempfile::tempdir().unwrap();
    let (fake, log) = Fake::new();
    let mut app = app(dir.path(), fake);
    let mut now = turns(&mut app, Instant::now(), 5);
    assert!(log.lock().unwrap().is_empty());
    app.training.gate = Gate::Game("A game is running on this machine");
    app.training_start().unwrap();
    now = turns(&mut app, now, 5);
    assert!(log.lock().unwrap().is_empty());
    assert!(app.training.state.why().unwrap().contains("A game is running"));
    // It goes on by itself, once the game has been gone for a while.
    app.training.gate = Gate::Free;
    now = turns(&mut app, now, 10);
    assert!(matches!(app.training.state, State::Held(_)));
    // The last of these turns starts them; the next would end them.
    now = turns(&mut app, now, 11);
    assert_eq!(log.lock().unwrap().len(), 1);
    // A game that comes stops the rounds that play.
    app.training.gate = Gate::Game("The level is being played");
    turns(&mut app, now, 1);
    assert_eq!(log.lock().unwrap().last().unwrap(), "stopped");
    assert!(matches!(app.training.state, State::Held(_)));
}

#[test]
fn a_pause_keeps_the_rounds_that_ended() {
    let dir = tempfile::tempdir().unwrap();
    let (mut fake, log) = Fake::new();
    fake.never = Some("-swapped");
    let mut app = app(dir.path(), fake);
    app.training_start().unwrap();
    let now = turns(&mut app, Instant::now(), 2);
    app.training_pause().unwrap();
    assert_eq!(app.training.state, State::Paused);
    assert!(app.training_pause().is_err());
    turns(&mut app, now, 5);
    assert_eq!(app.training.state, State::Paused, "it waits to be asked");
    assert_eq!(app.training.progress(), Some((0, 12)));
    app.training_resume().unwrap();
    turns(&mut app, now, 9);
    // The rounds it lacked were played twice, then it says so.
    let State::Failed(why) = &app.training.state else { panic!("{:?}", app.training.state) };
    assert!(why.contains("fewer than half"), "{why}");
    assert!(log.lock().unwrap().len() >= 3);
}

#[test]
fn a_stop_ends_at_the_last_finished_step_and_can_be_gone_on_with() {
    let dir = tempfile::tempdir().unwrap();
    let (fake, _) = Fake::new();
    let mut app = app(dir.path(), fake);
    assert!(app.training_stop().is_err());
    app.training_start().unwrap();
    // A step is six turns: this is into the second.
    let now = turns(&mut app, Instant::now(), 9);
    app.training_stop().unwrap();
    let open = app.training.open.as_ref().unwrap();
    assert_eq!((open.run.steps.len(), open.run.doing.is_none(), app.training.state.clone()), (1, true, State::Stopped));
    assert!(!open.dir.join("step-2").exists());
    app.training_open("last").unwrap();
    assert_eq!(app.training.state, State::Stopped);
    app.training_resume().unwrap();
    turns(&mut app, now, 60);
    assert_eq!(app.training.state, State::Done);
}

#[test]
fn bots_that_had_no_way_round_teach_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (mut fake, _) = Fake::new();
    fake.nav = "missing";
    let mut app = app(dir.path(), fake);
    app.training_start().unwrap();
    turns(&mut app, Instant::now(), 5);
    assert!(app.training.state.why().unwrap().contains("no way round"));
}

#[test]
fn a_clanker_is_saved_read_and_played_against_the_game_s_own() {
    let dir = tempfile::tempdir().unwrap();
    let (fake, _) = Fake::new();
    let mut app = app(dir.path(), fake);
    assert!(app.training_save(None, "Rusty").is_err(), "nothing was trained");
    app.training_start().unwrap();
    let now = turns(&mut app, Instant::now(), 60);
    assert!(app.training_save(None, "  ").is_err());
    assert_eq!(app.training_save(Some(1), "Rusty Nails").unwrap(), "clanker-rusty-nails");
    assert_eq!(app.training_save(None, "Rusty Nails").unwrap(), "clanker-rusty-nails-2");
    let folder = dir.path().join("models/clanker-rusty-nails");
    let tuning = BotParams::load(&folder.join("clanker.toml")).unwrap();
    assert_eq!(tuning.skill.as_deref(), Some("heroic"));
    let page = std::fs::read_to_string(folder.join("README.md")).unwrap();
    assert!(page.contains("lockout") && page.contains(move_of("aggression").unwrap().name), "{page}");
    // Read again it is the same, and it can be played with.
    let model = app.training.model("clanker-rusty-nails").unwrap().clone();
    assert_eq!((model.step, model.params.clone()), (1, app.training.open.as_ref().unwrap().run.steps[0].params.clone()));
    assert_eq!(app.training_player("clanker-rusty-nails").unwrap(), model.player());
    assert!(app.training_player("nobody").is_err());
    app.training_versus(["clanker-rusty-nails".into(), "easy".into()], 2).unwrap();
    turns(&mut app, now, 5);
    let v = app.training.versus.as_ref().unwrap();
    assert_eq!((v.state.clone(), v.done, v.total), (State::Done, 4, 4));
    assert_eq!(v.scored.as_ref().unwrap().played.len(), 4);
    // Seating it needs a game.
    assert!(app.training_play("clanker-rusty-nails", 2, None).unwrap_err().contains("No game"));
}

#[test]
fn a_round_of_a_step_is_watched_on_its_map() {
    let dir = tempfile::tempdir().unwrap();
    let (fake, _) = Fake::new();
    let mut app = app(dir.path(), fake);
    app.training_start().unwrap();
    turns(&mut app, Instant::now(), 60);
    app.set_loaded_map("lockout");
    assert!(app.training_watch(9, "").is_err());
    // No document is open in this test, so the World has nothing to show;
    // the round is there all the same.
    let _ = app.training_watch(2, "");
    let round = app.training_round().expect("its map is the open one");
    assert_eq!((round.step, round.tracks.len(), round.playing), (2, 2, true));
    app.set_loaded_map("midship");
    assert!(app.training_round().is_none(), "not on another map");
}

#[test]
fn the_built_in_numbers_are_the_game_s() {
    let of = |s: &str| built_in(s);
    assert!(of("legendary").reaction < of("easy").reaction);
    assert_eq!((of("easy").burst_on, of("heroic").burst_on), (None, Some(16)));
    assert!(of("heroic").problems("clanker").is_empty());
}

#[test]
fn a_test_never_starts_a_real_round() {
    let mut app = App::new();
    app.training.form = form();
    assert!(app.training_start().unwrap_err().contains("plays no rounds"));
}

/// Rounds that never end are told by what stopped them, not by a file to read.
#[test]
fn rounds_that_failed_say_their_own_reason() {
    let dir = std::env::temp_dir().join(format!("ick-training-words-{}", std::process::id()));
    let round = dir.join("results").join("runs").join("lockout-s1");
    std::fs::create_dir_all(&round).unwrap();
    assert_eq!(last_words(&dir), None);
    std::fs::write(dir.join(sim::LOG), "h2 sim: 1 round\nError: no image\n").unwrap();
    assert_eq!(last_words(&dir).as_deref(), Some("no image"));
    let log = "h2 sim: on lockout\nError: the bots' nav for lockout: finding the map\n\nCaused by:\n    0: reading\n    1: the disc: is gone\n";
    std::fs::write(round.join("log.txt"), log).unwrap();
    assert_eq!(last_words(&dir).as_deref(), Some("the disc: is gone"));
    std::fs::remove_dir_all(&dir).unwrap();
}
