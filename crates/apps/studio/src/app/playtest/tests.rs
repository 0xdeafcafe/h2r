//! The runner over a fake sim (docs/apps/studio/playtest.md, slice PT4): the
//! files written, partial results, a cancel, a stale mark on a new build
//! key and a cache hit; and the measures over invented traces.

use std::path::PathBuf;

use super::fake::{Fake, KILLS};
use super::*;

struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-pt-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ready(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

fn setup(tag: &str) -> (Temp, Fake, Runner) {
    let t = Temp::new(tag);
    let fake = Fake::new(t.0.clone());
    (t, fake, Runner::new())
}

fn go(r: &mut Runner, f: &Fake, spec: &Spec, names: &[&str], now: f64) -> Result<Started, String> {
    r.start(&mut f.clone(), spec, &ready(names), now)
}

fn pump(r: &mut Runner, f: &Fake, now: f64) {
    r.pump(&mut f.clone(), now);
}

/// Two matches on show in `app`: one played, one failed.
pub(crate) fn on_show(app: &mut crate::app::App) {
    let (_t, f, mut r) = setup("on-show");
    go(&mut r, &f, &Spec { seeds: Some(2), ..Spec::default() }, &["Slayer"], 0.0).unwrap();
    let jobs = f.jobs();
    f.end(&jobs[0]);
    f.fail(&jobs[1], "the guest faulted");
    pump(&mut r, &f, 5.0);
    app.playtest.sync(&r);
    app.playtest.show(r.run(None).unwrap().unwrap(), None);
}

#[test]
fn a_script_is_played_alone_over_slayer_from_a_file_of_its_own() {
    let (_t, f, mut r) = setup("script");
    let script = |text: &str| Script { name: "Mine".into(), text: Some(text.into()) };
    let spec = |text: &str| Spec { seeds: Some(1), script: Some(script(text)), ..Spec::default() };
    // Nothing is ready: what it needs only the script knows.
    let s = go(&mut r, &f, &spec("one"), &[], 0.0).unwrap();
    assert_eq!((s.matches, s.cached), (1, false));
    assert_eq!(f.jobs()[0].id(), "script-s1");
    let dir = f.w().batches[0].dir.clone();
    assert_eq!(std::fs::read_to_string(dir.join("script.rules")).unwrap(), "one");
    let m: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("match.json")).unwrap()).unwrap();
    assert_eq!((m["rules"]["script"].as_str(), m["game_type"].as_str()), (Some("script.rules"), Some("slayer")));
    f.end_all();
    pump(&mut r, &f, 1.0);
    assert_eq!(r.run(None).unwrap().unwrap().script.as_deref(), Some("Mine"));

    // The same text answers from the run it had; another is another run.
    assert!(go(&mut r, &f, &spec("one"), &[], 2.0).unwrap().cached);
    assert!(!go(&mut r, &f, &spec("two"), &[], 3.0).unwrap().cached);
    let both = Spec { game_types: vec!["slayer".into()], ..spec("one") };
    assert!(go(&mut r, &f, &both, &["Slayer"], 4.0).is_err());
}

#[test]
fn a_match_is_found_by_its_name_once_it_has_ended() {
    let (_t, f, mut r) = setup("matches");
    go(&mut r, &f, &Spec { seeds: Some(3), ..Spec::default() }, &["Slayer"], 0.0).unwrap();
    let jobs = f.jobs();
    f.end(&jobs[0]);
    f.fail(&jobs[1], "the guest faulted");
    pump(&mut r, &f, 5.0);
    let run = r.run(None).unwrap().unwrap();
    let (job, _, outcome) = run.match_of(None).unwrap();
    assert_eq!((job, outcome.unwrap().score().as_str()), (&jobs[0], "25 to 18"));
    assert_eq!(run.matches().count(), 1);
    let why = |id: &str| run.match_of(Some(id)).err().unwrap();
    assert!(why("slayer-s2").contains("failed"));
    assert!(why("slayer-s3").contains("has not ended"));
    assert!(why("slayer-s9").contains("no match"));
}

#[test]
fn a_probe_plays_four_seeds_of_the_first_ready_game_type_and_writes_its_files() {
    let (_t, f, mut r) = setup("probe");
    let s = go(
        &mut r,
        &f,
        &Spec::default(),
        &["Slayer", "Capture the Flag"],
        0.0,
    )
    .unwrap();
    assert_eq!(
        (s.run.as_str(), s.matches, s.parallel, s.cached),
        ("r1", 4, 2, false)
    );
    assert_eq!(s.build, "b1");
    assert_eq!(f.w().navs, ["b1"]);
    let b = f.w().batches[0].clone();
    assert_eq!(
        b.jobs
            .iter()
            .map(|j| (j.game_type.as_str(), j.seed, j.swapped))
            .collect::<Vec<_>>(),
        [
            ("slayer", 1, false),
            ("slayer", 2, false),
            ("slayer", 3, false),
            ("slayer", 4, false)
        ]
    );
    // The files are the sim's own: the batch reads and plans every match.
    let m = sim_bench::config::parse_match(&std::fs::read_to_string(&b.match_file).unwrap(), true)
        .unwrap();
    assert_eq!(m.map, "invented");
    assert_eq!(m.detail.as_deref(), Some("spatial"));
    assert_eq!(m.max_ticks, Some(2 * 60 * 30));
    assert_eq!(m.bots.len(), DEFAULT_BOTS as usize);
    let plan = sim_bench::config::load_batch(&b.batch_file).unwrap();
    assert_eq!(plan.runs.len(), 4);
    assert_eq!(r.run(None).unwrap().unwrap().state, State::Running);
}

#[test]
fn standard_and_soak_play_every_ready_game_type_and_soak_swaps_sides() {
    let (_t, f, mut r) = setup("presets");
    let spec = Spec {
        preset: Preset::Standard,
        ..Spec::default()
    };
    let s = go(&mut r, &f, &spec, &["Slayer", "Capture the Flag"], 0.0).unwrap();
    assert_eq!(s.matches, 16, "8 seeds of each");
    let b = f.w().batches[0].clone();
    let m = sim_bench::config::parse_match(&std::fs::read_to_string(&b.match_file).unwrap(), true)
        .unwrap();
    assert_eq!(m.max_ticks, Some(5 * 60 * 30));

    let spec = Spec {
        preset: Preset::Soak,
        seeds: Some(2),
        bots: Some(6),
        ..Spec::default()
    };
    let s = go(&mut r, &f, &spec, &["Slayer"], 1.0).unwrap();
    assert_eq!(s.matches, 4, "2 seeds, two legs each");
    let b = f.w().batches[1].clone();
    assert_eq!(b.jobs.iter().filter(|j| j.swapped).count(), 2);
    let m = sim_bench::config::parse_match(&std::fs::read_to_string(&b.match_file).unwrap(), true)
        .unwrap();
    assert_eq!((m.max_ticks, m.bots.len()), (None, 6), "to the score limit");
    let plan = sim_bench::config::load_batch(&b.batch_file).unwrap();
    assert_eq!(plan.runs.len(), 4);
    assert!(
        r.run(Some("r1")).unwrap().unwrap().state == State::Cancelled,
        "the newer run cancels it"
    );
}

#[test]
fn only_ready_game_types_are_run_and_the_numbers_are_checked() {
    let (_t, f, mut r) = setup("refused");
    let spec = Spec {
        game_types: vec!["ctf".into()],
        ..Spec::default()
    };
    let e = go(&mut r, &f, &spec, &["Slayer"], 0.0).unwrap_err();
    assert!(e.contains("ctf is not ready"), "{e}");
    let spec = Spec {
        game_types: vec!["capture the flag".into(), "CTF".into()],
        ..Spec::default()
    };
    assert_eq!(
        go(&mut r, &f, &spec, &["Slayer", "Capture the Flag"], 0.0)
            .unwrap()
            .matches,
        4,
        "named once"
    );
    assert!(
        go(&mut r, &f, &Spec::default(), &[], 0.0)
            .unwrap_err()
            .contains("no game type is ready")
    );
    assert!(
        go(&mut r, &f, &Spec::default(), &["Race"], 0.0).is_err(),
        "the sim cannot play it"
    );
    for bad in [
        Spec {
            seeds: Some(0),
            ..Spec::default()
        },
        Spec {
            seeds: Some(MAX_SEEDS + 1),
            ..Spec::default()
        },
        Spec {
            minutes: Some(0),
            ..Spec::default()
        },
        Spec {
            bots: Some(1),
            ..Spec::default()
        },
    ] {
        assert!(go(&mut r, &f, &bad, &["Slayer"], 0.0).is_err(), "{bad:?}");
    }
    assert_eq!(f.w().batches.len(), 1, "only the one good call started");
    assert!(Preset::parse("sprint").is_err());
}

#[test]
fn a_failed_build_or_mesh_starts_nothing() {
    let (_t, f, mut r) = setup("build-fails");
    f.w().fail_build = Some("no map open".into());
    let e = go(&mut r, &f, &Spec::default(), &["Slayer"], 0.0).unwrap_err();
    assert_eq!(e, "build: no map open");
    f.w().fail_build = None;
    f.w().fail_nav = Some("island".into());
    let e = go(&mut r, &f, &Spec::default(), &["Slayer"], 0.0).unwrap_err();
    assert_eq!(e, "the bots' mesh: island");
    assert!(f.w().batches.is_empty());
    assert!(r.run(None).unwrap().is_none());
}

#[test]
fn partial_results_show_while_the_rest_play() {
    let (_t, f, mut r) = setup("partial");
    go(&mut r, &f, &Spec::default(), &["Slayer"], 10.0).unwrap();
    let jobs = f.jobs();
    // One match ends: one trace's 12 kills are enough for the heat and
    // nothing else.
    f.end(&jobs[0]);
    pump(&mut r, &f, 70.0);
    let run = r.run(None).unwrap().unwrap();
    assert_eq!((run.done(), run.total(), run.state), (1, 4, State::Running));
    // 120 game seconds in 60 wall seconds.
    assert_eq!(run.speedup(), Some(2.0));
    assert!(run.coarse());
    assert_eq!(run.played(), ["slayer"]);
    let m = run.measures("slayer").unwrap();
    assert_eq!(m.traces, 1);
    let heat = m.heat.as_ref().unwrap();
    assert_eq!(
        heat.deaths.iter().map(|b| b.count).sum::<u32>() as usize,
        KILLS
    );
    assert_eq!(m.spawns.as_ref().unwrap_err().have, 0);
    let s = summary_json(&m);
    assert_eq!(s["heat"], json!({"ok": true}));
    assert_eq!(s["spawns"]["ok"], false);
    assert_eq!(s["spawns"]["refused"]["measure"], "spawns");
    assert!(run.measures("ctf").is_none());
    assert_eq!(measure_json(&m, "heat").unwrap()["ok"], true);
    assert!(measure_json(&m, "nope").is_none());

    // The rest end; a match that is not the run's and a repeat are
    // ignored.
    f.end(&jobs[0]);
    f.end(&JobId {
        game_type: "ctf".into(),
        seed: 1,
        swapped: false,
    });
    for j in &jobs[1..] {
        f.end(j);
    }
    pump(&mut r, &f, 130.0);
    let run = r.run(Some("r1")).unwrap().unwrap();
    assert_eq!((run.done(), run.state), (4, State::Done));
    assert_eq!(run.measures("slayer").unwrap().traces, 4);
    assert_eq!(run.game_seconds(), 480.0);
}

#[test]
fn a_failed_match_is_listed_and_a_run_of_failures_fails() {
    let (_t, f, mut r) = setup("failures");
    go(
        &mut r,
        &f,
        &Spec {
            seeds: Some(2),
            ..Spec::default()
        },
        &["Slayer"],
        0.0,
    )
    .unwrap();
    let jobs = f.jobs();
    f.end(&jobs[0]);
    f.fail(&jobs[1], "the guest faulted");
    pump(&mut r, &f, 5.0);
    let run = r.run(None).unwrap().unwrap();
    assert_eq!(run.state, State::Done, "one trace is a result");
    assert_eq!(run.failed().len(), 1);
    assert_eq!(
        (run.failed()[0].0.seed, run.failed()[0].1.as_str()),
        (2, "the guest faulted")
    );

    let spec = Spec {
        seeds: Some(2),
        minutes: Some(3),
        ..Spec::default()
    };
    go(&mut r, &f, &spec, &["Slayer"], 6.0).unwrap();
    for j in f.jobs() {
        f.fail(&j, "no image");
    }
    pump(&mut r, &f, 7.0);
    let run = r.run(None).unwrap().unwrap();
    assert_eq!((run.state, run.done()), (State::Failed, 2));
    assert!(run.speedup().is_none());
    // A run with a failure is not cached: asking again plays again.
    go(
        &mut r,
        &f,
        &Spec {
            seeds: Some(2),
            ..Spec::default()
        },
        &["Slayer"],
        8.0,
    )
    .unwrap();
    assert_eq!(f.w().batches.len(), 3);
}

#[test]
fn a_cancel_stops_the_batch_and_keeps_what_came_back() {
    let (_t, f, mut r) = setup("cancel");
    assert!(!r.cancel(&mut f.clone(), None).unwrap(), "nothing running");
    go(&mut r, &f, &Spec::default(), &["Slayer"], 0.0).unwrap();
    let jobs = f.jobs();
    f.end(&jobs[0]);
    pump(&mut r, &f, 1.0);
    assert!(r.cancel(&mut f.clone(), None).unwrap());
    assert_eq!(f.w().cancels, 1);
    // Matches that end after it are not folded in.
    f.end(&jobs[1]);
    pump(&mut r, &f, 2.0);
    let run = r.run(None).unwrap().unwrap();
    assert_eq!((run.state, run.done()), (State::Cancelled, 1));
    assert!(run.measures("slayer").is_some(), "the partial result stays");
    assert!(
        !r.cancel(&mut f.clone(), Some("r1")).unwrap(),
        "already over"
    );
    assert!(r.cancel(&mut f.clone(), Some("r9")).is_err());
    assert_eq!(f.w().cancels, 1);
}

#[test]
fn a_new_build_key_marks_the_old_results_stale() {
    let (_t, f, mut r) = setup("stale");
    go(&mut r, &f, &Spec::default(), &["Slayer"], 0.0).unwrap();
    f.end_all();
    pump(&mut r, &f, 1.0);
    assert!(!r.run(None).unwrap().unwrap().stale);

    f.w().build_key = "b2".into();
    let s = go(&mut r, &f, &Spec::default(), &["Slayer"], 2.0).unwrap();
    assert_eq!(
        (s.run.as_str(), s.build.as_str(), s.cached),
        ("r2", "b2", false)
    );
    let old = r.run(Some("r1")).unwrap().unwrap();
    assert!(old.stale, "it keeps its result, marked");
    assert!(old.measures("slayer").is_some());
    assert!(!r.run(Some("r2")).unwrap().unwrap().stale);
    assert_eq!(f.w().navs, ["b1", "b2"]);

    // Going back to the first build and asking again answers from the
    // cache and clears the mark.
    f.w().build_key = "b1".into();
    let s = go(&mut r, &f, &Spec::default(), &["Slayer"], 3.0).unwrap();
    assert_eq!((s.run.as_str(), s.cached), ("r1", true));
    assert!(!r.run(Some("r1")).unwrap().unwrap().stale);
    assert!(r.run(Some("r2")).unwrap().unwrap().stale);
}

#[test]
fn the_same_build_match_and_seeds_read_the_cache() {
    let (_t, f, mut r) = setup("cache");
    let a = go(&mut r, &f, &Spec::default(), &["Slayer"], 0.0).unwrap();
    f.end_all();
    pump(&mut r, &f, 1.0);
    let b = go(&mut r, &f, &Spec::default(), &["Slayer", "Oddball"], 2.0).unwrap();
    assert_eq!(
        (b.run.as_str(), b.cached, b.matches),
        (a.run.as_str(), true, 4)
    );
    assert_eq!(f.w().batches.len(), 1, "nothing started");
    assert_eq!(
        f.w().builds,
        2,
        "the build is asked each time and says it is current"
    );

    // Each of the things a result depends on gives a new run.
    for (n, spec) in [
        Spec {
            seeds: Some(3),
            ..Spec::default()
        },
        Spec {
            minutes: Some(3),
            ..Spec::default()
        },
        Spec {
            bots: Some(6),
            ..Spec::default()
        },
        Spec {
            game_types: vec!["oddball".into()],
            ..Spec::default()
        },
    ]
    .into_iter()
    .enumerate()
    {
        let s = go(&mut r, &f, &spec, &["Slayer", "Oddball"], 3.0 + n as f64).unwrap();
        assert!(!s.cached, "{spec:?}");
        f.end_all();
        pump(&mut r, &f, 3.5 + n as f64);
    }
    f.w().image = "img2".into();
    assert!(
        !go(&mut r, &f, &Spec::default(), &["Slayer"], 9.0)
            .unwrap()
            .cached,
        "another image"
    );
    f.end_all();
    pump(&mut r, &f, 10.0);
    f.w().bots = "bots2".into();
    assert!(
        !go(&mut r, &f, &Spec::default(), &["Slayer"], 11.0)
            .unwrap()
            .cached,
        "other bots"
    );
}

#[test]
fn a_running_run_is_not_answered_from_the_cache_and_a_new_call_replaces_it() {
    let (_t, f, mut r) = setup("replace");
    go(&mut r, &f, &Spec::default(), &["Slayer"], 0.0).unwrap();
    // The same spec again while it runs starts another (nothing is cached
    // yet) and cancels the first.
    let s = go(&mut r, &f, &Spec::default(), &["Slayer"], 1.0).unwrap();
    assert_eq!((s.run.as_str(), s.cached), ("r2", false));
    assert_eq!(r.run(Some("r1")).unwrap().unwrap().state, State::Cancelled);
    assert_eq!(f.w().cancels, 1);
}

/// The result on show (slice PT5): taken from the run's matches that ended,
/// again only when one more ends, dimmed by a stale mark, cleared with no run.
#[test]
fn the_shown_result_follows_the_run_and_marks_stale() {
    use crate::app::playtest_shown::Shown;
    let (_t, f, mut r) = setup("shown");
    let mut shown = Shown::default();
    assert!(!shown.is_shown());
    go(&mut r, &f, &Spec { seeds: Some(2), ..Spec::default() }, &["Slayer"], 0.0).unwrap();
    shown.show(r.run(None).unwrap().unwrap(), None);
    assert!(shown.is_shown() && shown.measures.is_none() && shown.partial);
    let first = shown.rev;
    // The same run again changes nothing.
    shown.show(r.run(None).unwrap().unwrap(), None);
    assert_eq!(shown.rev, first);
    // A match ends: measures, and a new revision for the viewport.
    f.end(&f.jobs()[0]);
    pump(&mut r, &f, 1.0);
    shown.show(r.run(None).unwrap().unwrap(), None);
    assert!(shown.measures.is_some() && shown.rev > first);
    assert_eq!((shown.game_type.as_str(), shown.stale, shown.coarse), ("slayer", false, true));
    // A newer build marks it stale, keeping the measures.
    let before = shown.rev;
    r.mark_stale("b2");
    shown.show(r.run(None).unwrap().unwrap(), None);
    assert!(shown.stale && shown.measures.is_some() && shown.rev > before);
    shown.clear();
    assert!(!shown.is_shown() && shown.measures.is_none());
}

/// Before and after (slice PT6): the first run with a match that ended is
/// the baseline; a second run on a new build over the same seeds is
/// compared with it, the static problems it gained and lost named, and a
/// run over other seeds is refused.
#[test]
fn a_new_run_is_compared_with_the_baseline_over_the_same_seeds() {
    let (_t, f, mut r) = setup("compare");
    f.w().jitter = true;
    let spec = Spec {
        seeds: Some(8),
        ..Spec::default()
    };
    assert!(r.baseline().is_none());
    go(&mut r, &f, &spec, &["Slayer"], 0.0).unwrap();
    f.end_all();
    pump(&mut r, &f, 1.0);
    assert_eq!(r.baseline().unwrap().id, "r1");
    assert!(!r.run(None).unwrap().unwrap().coarse());
    // A bad reference starts nothing.
    let bad = Spec {
        compare_to: Some("r9".into()),
        ..spec.clone()
    };
    assert!(go(&mut r, &f, &bad, &["Slayer"], 2.0).is_err());
    // The edit: a new build where the fights are three times the number.
    f.w().build_key = "b2".into();
    f.w().kills = 36;
    let again = Spec {
        compare_to: Some("baseline".into()),
        ..spec.clone()
    };
    go(&mut r, &f, &again, &["Slayer"], 2.0).unwrap();
    assert_eq!(r.run(None).unwrap().unwrap().compare_to.as_deref(), Some("baseline"));
    f.end_all();
    pump(&mut r, &f, 3.0);
    r.note_static("r1", vec!["off_mesh: start 1".into(), "island: 2".into()]);
    r.note_static("r2", vec!["island: 2".into(), "sight: 0 and 1".into()]);

    let c = r.compare("baseline", "r2", None).unwrap();
    assert_eq!((c.a.as_str(), c.b.as_str(), c.game_type.as_str()), ("r1", "r2", "slayer"));
    assert!(c.comparison.changed().contains(&"deaths_per_min"), "{:?}", c.comparison.scalars);
    let deaths = c.comparison.diff.deaths.as_ref().unwrap();
    assert!(!deaths.is_empty() && deaths.iter().all(|d| d.change() > 0.0));
    assert_eq!(c.gained, ["sight: 0 and 1"]);
    assert_eq!(c.lost, ["off_mesh: start 1"]);
    let j = compared_json(&c);
    assert_eq!(j["layers"]["deaths"]["marks"], deaths.len());
    assert!(j["layers"]["traffic"]["refused"].is_string());

    // A run with itself changes nothing.
    let same = r.compare("r1", "r1", None).unwrap();
    assert!(same.comparison.changed().is_empty());
    assert!(same.comparison.diff.deaths.as_ref().unwrap().is_empty());

    // Other seeds are not the same match.
    f.w().build_key = "b3".into();
    go(&mut r, &f, &Spec { seeds: Some(4), ..Spec::default() }, &["Slayer"], 4.0).unwrap();
    f.end_all();
    pump(&mut r, &f, 5.0);
    let e = r.compare("r1", "r3", None).unwrap_err();
    assert!(e.contains("same seeds"), "{e}");
    assert!(r.compare("r1", "r9", None).is_err());
}

/// The shown result draws a difference when asked, and not otherwise.
#[test]
fn the_shown_result_draws_a_difference_when_asked() {
    use crate::app::playtest_shown::Shown;
    let (_t, f, mut r) = setup("shown-diff");
    f.w().jitter = true;
    let mut shown = Shown::default();
    let spec = Spec {
        seeds: Some(8),
        ..Spec::default()
    };
    go(&mut r, &f, &spec, &["Slayer"], 0.0).unwrap();
    f.end_all();
    pump(&mut r, &f, 1.0);
    shown.sync(&r);
    shown.show(r.run(None).unwrap().unwrap(), None);
    // The only run is the baseline: nothing to compare it with.
    assert!(shown.set_diff(Some("default")).is_err());
    assert!(shown.diff().is_none() && shown.diff_refusal().is_some());
    shown.set_diff(None).unwrap();
    f.w().build_key = "b2".into();
    f.w().kills = 36;
    go(&mut r, &f, &spec, &["Slayer"], 2.0).unwrap();
    f.end_all();
    pump(&mut r, &f, 3.0);
    shown.sync(&r);
    shown.show(r.run(None).unwrap().unwrap(), None);
    let before = shown.rev;
    shown.set_diff(Some("default")).unwrap();
    assert!(shown.rev > before);
    let c = shown.diff().unwrap();
    assert_eq!((c.a.as_str(), c.b.as_str()), ("r1", "r2"));
    shown.set_diff(None).unwrap();
    assert!(shown.diff().is_none() && shown.diff_with().is_none());
}

/// The bounce practice is a game type of its own: named alone, never a
/// preset's choice, played in a tick limit with no swapped legs.
#[test]
fn superbounce_is_played_alone_with_its_script_and_never_by_default() {
    let (_t, f, mut r) = setup("sb");
    let names = ["Slayer", SUPERBOUNCE];
    let s = go(&mut r, &f, &Spec::default(), &names, 0.0).unwrap();
    assert!(f.w().batches[0].jobs.iter().all(|j| j.game_type == "slayer"), "{s:?}");
    let both = Spec {
        game_types: vec!["slayer".into(), SUPERBOUNCE.into()],
        ..Spec::default()
    };
    assert!(go(&mut r, &f, &both, &names, 1.0).unwrap_err().contains("alone"));
    let one = Spec {
        game_types: vec![SUPERBOUNCE.into()],
        preset: Preset::Soak,
        seeds: Some(2),
        ..Spec::default()
    };
    assert!(go(&mut r, &f, &one, &["Slayer"], 1.0).unwrap_err().contains("not ready"));
    let s = go(&mut r, &f, &one, &names, 2.0).unwrap();
    assert_eq!(s.matches, 2);
    let b = f.w().batches.last().unwrap().clone();
    assert!(b.jobs.iter().all(|j| j.game_type == SUPERBOUNCE && !j.swapped));
    let m = sim_bench::config::parse_match(&std::fs::read_to_string(&b.match_file).unwrap(), true).unwrap();
    assert!(m.plays_superbounce());
    assert_eq!(m.max_ticks, Some(10 * 60 * 30));
    assert!(m.bots.iter().all(|b| b.team.is_some()));
    let batch = std::fs::read_to_string(&b.batch_file).unwrap();
    assert!(!batch.contains("arm_swap"), "{batch}");
}

#[test]
fn practice_pools_tries_and_awards_separately_across_seeds() {
    use bounce::{BounceTally, Event};

    let (_t, f, mut r) = setup("practice-pool");
    let spec = Spec {
        game_types: vec![SUPERBOUNCE.into()],
        seeds: Some(8),
        ..Spec::default()
    };
    go(&mut r, &f, &spec, &[SUPERBOUNCE], 0.0).unwrap();
    let jobs = f.jobs();
    let finish = |seed: usize, tally: &BounceTally| {
        f.end(&jobs[seed - 1]);
        f.w().ended.last_mut().unwrap().bounce = Some(tally.report(None, &[]));
    };

    // The second seed finishes first. One route saw a launch, but the
    // medal chain awarded none. A stand with no completed try is untested.
    let site = [0.051, 0.0, 0.49];
    let mut misses = BounceTally::new();
    for tick in 0..3 {
        misses.event(0, tick, Event::Started { site });
        misses.event(
            0,
            tick,
            Event::Tried {
                site,
                bounced: tick == 0,
                why: (tick != 0).then(|| "too_slow".into()),
            },
        );
    }
    misses.event(0, 4, Event::Started { site: [3.0; 3] });
    finish(2, &misses);
    pump(&mut r, &f, 1.0);
    let before = r.run(None).unwrap().unwrap().clone();
    assert_eq!(before.practice().unwrap().totals.bounce_rate(), Some(0.0));

    // A nearby stand across a rounding boundary is the same site.
    let site = [0.049, 0.0, 0.0];
    let mut hit = BounceTally::new();
    hit.event(0, 0, Event::Started { site });
    hit.event(
        0,
        0,
        Event::Intent {
            site,
            monster: false,
            links: 4,
            fumble: None,
            again: false,
        },
    );
    hit.event(0, 1, Event::Chain { chain: 1 });
    hit.event(0, 2, Event::Chain { chain: 2 });
    hit.event(0, 2, Event::Monster);
    hit.event(0, 3, Event::Bounced { chain: 2 });
    hit.event(
        0,
        3,
        Event::Chained {
            site,
            tried: 2,
            made: 1,
        },
    );
    hit.event(
        0,
        3,
        Event::Tried {
            site,
            bounced: true,
            why: None,
        },
    );
    finish(1, &hit);
    f.fail(&jobs[2], "missing trace");
    finish(4, &BounceTally::new());
    pump(&mut r, &f, 2.0);
    let run = r.run(None).unwrap().unwrap();
    let batch = run.practice().unwrap();
    let p = &batch.totals;
    assert!(run.coarse(), "only two of eight seeds finished an attempt");
    assert_eq!((batch.matches, run.failed().len()), (3, 1));
    assert_eq!((batch.sites_tried(), batch.sites_proven()), (1, 1));
    assert_eq!((p.seeds_bounced, p.seeds_tried), (1, 2));
    assert_eq!((p.bounce_rate(), p.link_rate()), (Some(0.25), Some(0.5)));
    assert_eq!((p.stats.practice_bounces, p.stats.bounced_tries), (2, 1));
    assert_eq!((p.stats.chain_bounces, p.stats.chains["2"]), (2, 1));
    assert_eq!(p.stats.why["too_slow"], 2);
    assert_eq!(batch.sites[0].0, site);
    let stand = &batch.sites[0].1;
    assert_eq!(
        (stand.bounce_rate(), stand.link_rate()),
        (Some(0.25), Some(0.5))
    );
    assert_eq!((stand.seeds_bounced, stand.seeds_tried), (1, 2));
    assert_eq!(stand.stats.habits.monster_bounces, 1);
    assert_eq!(stand.stats.why, p.stats.why);
    assert_eq!(batch.sites[1].1.bounce_rate(), None);
    assert_eq!(before.practice().unwrap().matches, 1);

    let mut shown = crate::app::playtest_shown::Shown::default();
    shown.sync(&r);
    shown.show(run, None);
    shown.set_diff(None).unwrap();
    let rows = crate::app::playtest_words::rows(&shown);
    for part in [
        "1 of 4 attempts bounced (25.0%)",
        "1 of 2 made (50.0%)",
        "Monster awards 1",
        "too slow (2)",
        "Seed 3 failed",
        "no completed attempts",
    ] {
        assert!(
            rows.iter().any(|r| r.text.contains(part)),
            "{part}: {rows:?}"
        );
    }
}

#[test]
fn practice_keeps_distinct_stands_in_the_same_rounding_bin() {
    let mut tally = bounce::BounceTally::new();
    for site in [[-0.04, 0.0, 0.0], [0.04, 0.0, 0.0], [0.04, 0.0, 0.5]] {
        tally.event(0, 0, bounce::Event::Started { site });
    }
    let job = JobId {
        game_type: SUPERBOUNCE.into(),
        seed: 1,
        swapped: false,
    };
    let batch = PracticeBatch::pool([(job, tally.report(None, &[]))].iter());
    assert_eq!(batch.sites.len(), 3);
    assert_eq!(batch.sites_tried(), 0);
    assert_eq!(batch.totals.link_rate(), None);
}

#[test]
fn practice_weights_launch_heights_by_count_and_counts_a_seed_once() {
    use bounce::Launch;

    let line = |n, height| Stats {
        attempts: n,
        bounced_tries: n,
        launch: Some(Launch {
            n,
            mean: height,
            best: height,
        }),
        ..Stats::default()
    };
    let (a, b) = (line(1, 10.0), line(3, 2.0));
    let pooled = PracticeStats::pool([(7, &a), (7, &b)]);
    assert_eq!((pooled.seeds_tried, pooled.seeds_bounced), (1, 1));
    assert_eq!(pooled.bounce_rate(), Some(1.0));
    let launch = pooled.stats.launch.unwrap();
    assert_eq!((launch.n, launch.best, launch.mean), (4, 10.0, 4.0));
}
