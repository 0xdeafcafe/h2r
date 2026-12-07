use super::*;

fn plan(bsps: &[u16]) -> Handoff {
    Handoff { map: "maps\\ascension.map".into(), bsps: bsps.to_vec(), difficulty: None }
}

/// The lines `h2 lighting lightmaps` prints, as `MapBake::run` and
/// `lightmap_bake::run` write them.
#[test]
fn the_bakes_phase_lines_read() {
    assert_eq!(parse_line("lightmaps: booting the game to its files (/tmp/h2boot/x.dylib)"), Line::Booting);
    assert_eq!(parse_line("lightmaps: ascension BSP 1: baking at standard"), Line::Starting { bsp: 1 });
    assert_eq!(parse_line("lightmaps: ascension BSP 0: baking at the recipe's tier"), Line::Starting { bsp: 0 });
    assert_eq!(parse_line("ascension BSP 1: transport 12.0 s, fit 3.1 s, cached in /d/lightmaps/ascension-bsp1"), Line::Transport { bsp: 1 });
    assert_eq!(parse_line("ascension BSP 1: transport phases: trace 3 s"), Line::Other);
    assert_eq!(parse_line("ascension BSP 1: preview 0.9 s, written; refining to standard"), Line::Preview { bsp: 1 });
    assert_eq!(
        parse_line("lightmaps: ascension BSP 1 standard: baked in 6.3 s, 52400000 bytes"),
        Line::Ended { bsp: 1, status: "baked".into() }
    );
    assert_eq!(
        parse_line("lightmaps: ascension BSP 12 final: kept in 0.1 s, 9 bytes"),
        Line::Ended { bsp: 12, status: "kept".into() }
    );
    assert_eq!(parse_line("lightmaps: ascension BSP 2: no lightmap"), Line::NoLightmap { bsp: 2 });
    assert_eq!(
        parse_line("lightmaps: ascension BSP 1: failed in 4.0 s: no GPU device for the bake"),
        Line::Failed { bsp: Some(1), why: "no GPU device for the bake".into() }
    );
    assert_eq!(parse_line("error: ascension BSP 1: out of memory"), Line::Failed { bsp: None, why: "ascension BSP 1: out of memory".into() });
    assert_eq!(parse_line("  phases, memory low: paths 3 s"), Line::Other);
    assert_eq!(parse_line(""), Line::Other);
    assert_eq!(parse_line("lightmaps: ascension BSP x: baking at draft"), Line::Other, "no number");
}

/// A paced bake's progress lines (`light_bake::pace::progress_line`).
#[test]
fn the_progress_lines_read() {
    assert_eq!(parse_line("lightmaps: progress 42%, about 310 s left"), Line::Progress { percent: 42, left_s: Some(310) });
    assert_eq!(parse_line("lightmaps: progress 1%"), Line::Progress { percent: 1, left_s: None });
    assert_eq!(parse_line("lightmaps: progress 250%"), Line::Other, "not a percent a u8 holds");
    assert_eq!(parse_line("lightmaps: progress x%"), Line::Other);
    assert_eq!(
        parse_line("lightmaps: ascension BSP 1: gpu share low: 9 pieces, device 0.1 s, rested 0.7 s, held for the game 0.0 s"),
        Line::Other
    );
}

/// Once the bake prints progress, the percent follows it, not the phase
/// lines' steps, and never goes back; the time left is the BSP's.
#[test]
fn the_percent_follows_the_progress_lines() {
    let mut j = Job::idle();
    j.start(&plan(&[1])).unwrap();
    j.line("lightmaps: ascension BSP 1: baking at standard");
    assert_eq!(j.percent(), 5);
    j.line("lightmaps: progress 10%, about 900 s left");
    assert_eq!((j.percent(), j.left_s), (14, Some(900)));
    j.line("lightmaps: progress 30%, about 700 s left");
    assert_eq!(j.percent(), 32);
    // The transport's line would have said 50%: the progress stands.
    j.line("ascension BSP 1: transport 1.0 s, fit 1.0 s, cached in d");
    assert_eq!((j.percent(), j.phase.as_str()), (32, "transport traced; baking the pages"));
    j.line("lightmaps: progress 20%");
    assert_eq!(j.percent(), 32, "never back");
    assert!(j.log_tail.iter().all(|l| !l.contains("progress")), "progress stays out of the tail");
    assert_eq!(j.json()["bsp_seconds_left"], Value::Null);
    j.line("lightmaps: progress 100%, about 0 s left");
    assert!((97..=98).contains(&j.percent()), "{}", j.percent());
    j.line("lightmaps: ascension BSP 1 standard: baked in 6.3 s, 5 bytes");
    assert!((97..=98).contains(&j.percent()), "{}", j.percent());
    j.exited(Exit::Ok);
    assert_eq!((j.left_s, j.progressed), (None, false));
}

/// Under Dynamic no BSP is held on retail pages while its bake runs: it
/// keeps drawing the live sun and sky.
#[test]
fn dynamic_holds_no_bsp_on_retail_pages() {
    let mut j = Job::idle();
    j.start(&plan(&[1])).unwrap();
    assert!(j.holds_in("ascension", 1, false));
    assert!(!j.holds_in("ascension", 1, true));
}

/// Idle -> Running -> Reloading -> Done, with the progress, the tail and
/// the hold along the way.
#[test]
fn a_bake_runs_holds_retail_and_reloads_the_active_bsp() {
    let mut j = Job::idle();
    assert_eq!((j.state, j.percent()), (State::Idle, 0));
    assert!(!j.holds("ascension", 1));
    j.start(&plan(&[1, 2])).unwrap();
    assert_eq!((j.state, j.map.as_str(), j.bsp()), (State::Running, "ascension", Some(1)));
    assert!(j.holds("ascension", 1) && j.holds("maps\\ASCENSION.map", 2));
    assert!(!j.holds("ascension", 0), "a BSP not baked keeps its bundle");
    assert!(!j.holds("lockout", 1), "another map's BSP");
    j.line("lightmaps: booting the game to its files (x)");
    j.line("lightmaps: ascension BSP 1: baking at standard");
    assert_eq!(j.percent(), 2);
    j.line("ascension BSP 1: transport 1.0 s, fit 1.0 s, cached in d");
    assert_eq!(j.percent(), 25);
    j.line("lightmaps: ascension BSP 2: baking at standard");
    assert_eq!(j.percent(), 25, "another BSP's line moves nothing");
    j.line("lightmaps: ascension BSP 1 standard: baked in 6.3 s, 5 bytes");
    j.exited(Exit::Ok);
    assert_eq!((j.bsp(), j.percent()), (Some(2), 50));
    assert!(j.holds("ascension", 1), "the hold lasts the whole bake");
    j.line("lightmaps: ascension BSP 2 standard: kept in 0.1 s, 5 bytes");
    j.exited(Exit::Ok);
    assert_eq!(j.results, [(1, "baked".to_owned()), (2, "kept".to_owned())]);
    assert_eq!(j.percent(), 99, "never 100 before the swap");
    // The player is on BSP 2: its world reloads.
    assert!(j.finish(false, Some(("ascension", 2))));
    assert_eq!((j.state, j.awaiting), (State::Reloading, Some(2)));
    assert!(!j.holds("ascension", 2), "the reload takes the new bundle, not retail");
    j.loaded("ascension", 1);
    assert_eq!(j.state, State::Reloading, "not the BSP awaited");
    j.loaded("ascension", 2);
    assert_eq!((j.state, j.percent()), (State::Done, 100));
    let v = j.json();
    assert_eq!(v["state"], "done");
    assert_eq!(v["running"], false);
    assert_eq!(v["log_tail"].as_array().unwrap().len(), 6);
    assert_eq!(v["retail_while_baking"], json!([]));
    assert_eq!(v["note"], Value::Null);
}

#[test]
fn the_active_bsp_not_baked_is_left_alone() {
    let mut j = Job::idle();
    j.start(&plan(&[1])).unwrap();
    j.exited(Exit::Ok);
    assert!(!j.finish(false, Some(("ascension", 0))), "BSP 0 draws its own bundle");
    assert_eq!(j.state, State::Done);
    let mut j = Job::idle();
    j.start(&plan(&[1])).unwrap();
    j.exited(Exit::Ok);
    assert!(!j.finish(false, Some(("lockout", 1))), "another map is loaded now");
    assert_eq!(j.state, State::Done);
}

/// A failed or crashed bake keeps the error and puts the held BSP back.
#[test]
fn a_failed_or_crashed_bake_says_why_and_lets_go() {
    let mut j = Job::idle();
    j.start(&plan(&[0, 1])).unwrap();
    j.line("lightmaps: ascension BSP 0: baking at standard");
    j.line("error: ascension BSP 0: transport and fit: out of GPU memory");
    j.exited(Exit::Status("exit status: 1".into()));
    assert_eq!(j.error.as_deref(), Some("BSP 0: ascension BSP 0: transport and fit: out of GPU memory"));
    // A crash says nothing: the exit status is the reason.
    j.exited(Exit::Status("signal: 11 (SIGSEGV)".into()));
    assert_eq!(j.results[1], (1, "failed".to_owned()));
    assert!(j.finish(false, Some(("ascension", 1))), "the held BSP reloads to what is on disk");
    assert_eq!(j.state, State::Failed);
    assert!(!j.holds("ascension", 1));
    assert_eq!(j.json()["error"], "BSP 0: ascension BSP 0: transport and fit: out of GPU memory");

    let mut j = Job::idle();
    j.start(&plan(&[3])).unwrap();
    j.exited(Exit::Status("signal: 9".into()));
    assert_eq!(j.error.as_deref(), Some("BSP 3: the bake ended (signal: 9)"));

    let mut j = Job::idle();
    j.start(&plan(&[3])).unwrap();
    j.exited(Exit::Spawn("No such file or directory".into()));
    assert!(j.error.as_deref().unwrap().contains("could not start"));
    j.finish(false, None);
    assert_eq!(j.state, State::Failed);
}

#[test]
fn a_cancel_goes_back_and_a_second_start_waits() {
    let mut j = Job::idle();
    j.start(&plan(&[1])).unwrap();
    let busy = j.start(&plan(&[2])).unwrap_err();
    assert!(busy.contains("lighting.rebake.cancel"), "{busy}");
    assert!(j.finish(true, Some(("ascension", 1))), "the held BSP goes back to its old bundle");
    assert_eq!(j.state, State::Cancelled);
    assert!(!j.holds("ascension", 1));
    assert!(!j.finish(true, None), "finished once");
    // A later bake starts over, even while a reload still waits.
    j.start(&plan(&[2])).unwrap();
    j.exited(Exit::Ok);
    j.finish(false, Some(("ascension", 2)));
    assert_eq!(j.state, State::Reloading);
    j.start(&plan(&[2])).unwrap();
    assert_eq!((j.state, j.results.len(), j.error.as_ref()), (State::Running, 0, None));
    assert!(Job::idle().start(&plan(&[])).is_err());
}

#[test]
fn the_tail_keeps_the_last_lines_cut_short() {
    let mut j = Job::idle();
    j.start(&plan(&[0])).unwrap();
    for n in 0..20 {
        j.line(&format!("line {n}"));
    }
    j.line(&"x".repeat(1000));
    j.line("   ");
    assert_eq!(j.log_tail.len(), TAIL);
    assert_eq!(j.log_tail.back().unwrap().len(), LINE_MAX);
    assert_eq!(j.log_tail.front().unwrap(), "line 9");
    // Lines after the bake ended are not the bake's.
    j.exited(Exit::Ok);
    j.finish(false, None);
    j.line("late");
    assert_ne!(j.log_tail.back().unwrap(), "late");
}

#[test]
fn the_bake_runs_niced_with_this_starts_paths() {
    let env = BakeEnv { exe: "/b/h2".into(), disc: "/d.iso".into(), data: "/data".into(), out: "/img".into(), tier: Some("clang".into()) };
    let c = command(&env, "ascension", 1, true, Some(std::path::Path::new("/t/p.pressure")));
    assert_eq!(c.get_program(), NICE_BIN);
    let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(&args[..4], ["-n", NICE, "/b/h2", "lighting"]);
    assert!(args.windows(2).any(|w| w == ["--memory", "low"]));
    assert!(args.windows(2).any(|w| w == ["--out", "/img"]));
    let tier: Vec<_> = c.get_envs().filter(|(k, _)| *k == "H2_TIER").map(|(_, v)| v).collect();
    assert_eq!(tier, [Some(std::ffi::OsStr::new("clang"))], "the bake boots the module the game runs");
    // Paced on the GPU, holding to the game's frame times.
    assert!(args.windows(2).any(|w| w == ["--gpu-share", "low"]));
    let pressure: Vec<_> = c.get_envs().filter(|(k, _)| *k == PRESSURE_ENV).map(|(_, v)| v).collect();
    assert_eq!(pressure, [Some(std::ffi::OsStr::new("/t/p.pressure"))]);
    let c = command(&env, "ascension", 1, false, None);
    assert_eq!(c.get_program(), "/b/h2");
}
