use serde_json::json;

use super::*;

fn dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("studio-profiler-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn window(from: u64, ms: &[f64]) -> Said {
    let spikes: Vec<Value> = ms
        .iter()
        .enumerate()
        .map(|(n, ms)| json!({"present": from + n as u64, "ms": ms, "map": "coagulation", "phases": {"cpu": ms / 2.0}, "counts": {"draws": 9}}))
        .collect();
    Said::Frames(json!({"frames": ms.len(), "spikes": spikes}))
}

fn moment(frames: f64, gather_ns: f64, ticks: u64, ai_ns: u64) -> Said {
    Said::Moment(vec![
        ("profile.counters", json!({"counts": {"sim_frame_count": frames, "sim_frame_gather_ns": gather_ns}})),
        ("sim.ledger", json!({"ticks": ticks, "phases": [{"name": "ai", "calls": ticks, "ns": ai_ns}]})),
        (agent_proto::method::HOST_MEMORY, json!({"footprint_bytes": 1000, "peak_bytes": 2000})),
    ])
}

fn playing() -> Profiler {
    let mut p = Profiler::default();
    p.follow(Some(1));
    p
}

#[test]
fn the_game_is_read_only_while_something_looks() {
    let t = Instant::now();
    let later = t + Duration::from_secs(5);
    let mut p = playing();
    assert!(!p.wants(t));
    p.look(t);
    assert!(p.wants(t));
    assert!(!p.wants(later), "the page is gone");
    p.look(t);
    p.hold(true);
    assert!(!p.wants(t), "a held strip asks for nothing");
    p.watch(t, Duration::from_secs(30));
    assert!(p.wants(later));
    p.watch(t, Duration::ZERO);
    assert!(!p.wants(t));
    p.record(t).unwrap();
    assert!(p.wants(later), "a recording goes on with the page closed");
}

#[test]
fn a_recording_holds_what_came_while_it_ran_and_opens_again() {
    let at = dir("record");
    let t = Instant::now();
    let mut p = playing();
    p.open_files(at.clone());
    assert!(p.keep_last().unwrap_err().contains("no frame"));
    p.take(window(1, &[8.0; 30]));
    p.record(t).unwrap();
    assert!(p.record(t).unwrap_err().contains("under way"));
    p.take(window(31, &[9.0; 10]));
    let id = p.stop().unwrap();
    assert_eq!(p.shown, Shown::Kept(id.clone()));
    assert_eq!(p.showing().unwrap().frames.len(), 10, "not what was there before");
    assert_eq!(p.files.entry(&id).unwrap().head.name, "coagulation");
    p.files.rename(&id, "Before").unwrap();
    p.files.settle();
    assert_eq!(p.files.trouble(), None);

    let mut again = Profiler::default();
    again.open_files(at.clone());
    assert_eq!(again.files.list()[0].head.name, "Before");
    again.show(Shown::Kept(id.clone()));
    assert!(again.showing().is_none(), "it is read off the window's thread");
    again.files.settle();
    assert_eq!(again.showing().unwrap().frames.len(), 10);
    again.delete(&id).unwrap();
    assert_eq!(again.shown, Shown::Live);
    again.files.settle();
    assert_eq!(std::fs::read_dir(&at).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|e| e == "h2perf")).count(), 0);
    let _ = std::fs::remove_dir_all(&at);
}

#[test]
fn a_recording_ends_by_itself_and_with_its_game() {
    let t = Instant::now();
    let mut p = playing();
    p.record(t).unwrap();
    p.take(window(1, &[8.0; 5]));
    p.turn(t + LONGEST);
    assert!(p.recording(t).is_none());
    p.record(t).unwrap();
    p.take(window(6, &[8.0; 5]));
    p.follow(None);
    assert!(p.recording(t).is_none());
    assert_eq!(p.files.list().len(), 2, "what came until then is kept");
    assert!(p.record(t).unwrap_err().contains("no game"));
}

#[test]
fn a_new_game_begins_its_own_strip() {
    let mut p = playing();
    p.take(window(900, &[8.0; 5]));
    p.follow(None);
    assert_eq!(p.showing().unwrap().frames.len(), 5, "the last game's strip stays to look at");
    p.follow(Some(2));
    assert!(p.showing().unwrap().frames.is_empty());
    p.take(window(1, &[8.0; 3]));
    assert_eq!(p.showing().unwrap().frames.len(), 3, "its numbers begin again");
}

#[test]
fn costs_are_held_against_the_level_s_last_good_recording() {
    let mut p = playing();
    p.take(window(1, &[8.0; 30]));
    let good = p.keep_last().unwrap();
    p.mark_good(true).unwrap();
    assert_eq!(p.against_id(), None, "not against itself");
    p.show(Shown::Live);
    assert!(p.mark_good(true).is_err(), "the strip moves on");
    p.take(window(31, &[24.0; 30]));
    assert_eq!(p.against_id(), Some(good.clone()));
    let told = p.told();
    let row = &told.costs[0];
    assert_eq!((row.cost.name.as_str(), row.was, row.change()), ("Game", Some(4.0), Some(4.0)));
    assert_eq!(told.over, 30);
    p.hold_against(Against::Nothing);
    assert_eq!(p.told().costs[0].was, None);
    p.hold_against(Against::Kept(good));
    assert!(p.told().costs[0].was.is_some());
}

#[test]
fn totals_are_over_the_frames_between_two_reads() {
    let mut p = playing();
    p.take(moment(100.0, 1_000_000.0, 50, 10_000_000));
    p.kind = Some(Kind::System);
    assert!(p.told().costs.is_empty(), "one reading is no stretch of time");
    p.take(window(1, &[8.0; 20]));
    p.take(moment(120.0, 1_000_000.0, 60, 30_000_000));
    assert_eq!(p.told().costs[0].cost.mean, 1.0, "20 ms over 20 frames");
    p.kind = Some(Kind::Step);
    assert_eq!(p.told().costs[0].cost.name, "Gather");
    // The reads stopped: what ran unseen is not counted.
    p.pause();
    p.take(moment(900.0, 1_000_000.0, 600, 900_000_000));
    p.kind = Some(Kind::System);
    assert_eq!(p.told().costs[0].cost.mean, 1.0);
    assert_eq!(p.showing().unwrap().memory.len(), 3);
}

#[test]
fn hitches_stay_when_the_strip_has_moved_on() {
    let at = dir("hitches");
    let mut p = playing();
    p.open_files(at.clone());
    let mut ms = [8.0; 40];
    ms[30] = 90.0;
    p.take(window(1, &ms));
    p.take(window(41, &[8.0; 40]));
    let kept = p.hitches();
    assert_eq!(kept.iter().map(|h| (h.frame.number, h.usual_ms)).collect::<Vec<_>>(), [(31, 8.0)]);
    assert!(kept[0].at > 0);
    p.turn(Instant::now());
    p.files.settle();
    let mut again = Profiler::default();
    again.open_files(at.clone());
    assert_eq!(again.hitches(), kept);
    again.clear_hitches();
    assert!(again.hitches().is_empty());
    let _ = std::fs::remove_dir_all(&at);
}

#[test]
fn looking_at_a_frame_stops_the_strip_unless_it_is_recorded() {
    let t = Instant::now();
    let mut p = playing();
    p.take(window(1, &[8.0; 5]));
    p.pick(Some(3));
    assert!(p.held());
    p.hold(false);
    assert_eq!(p.picked, None);
    p.record(t).unwrap();
    p.pick(Some(3));
    assert!(!p.held());
}

#[test]
fn a_gpu_that_cannot_be_timed_says_why_and_the_rest_goes_on() {
    let mut p = playing();
    p.take(Said::Failed { what: Reader::Gpu, why: "the adapter has no timestamps".into() });
    p.take(window(1, &[8.0; 5]));
    p.kind = Some(Kind::Stage);
    let told = p.told();
    assert_eq!(told.lacks.as_deref(), Some("the adapter has no timestamps"));
    assert_eq!(told.spread.unwrap().frames, 5);
    assert_eq!((p.trouble(Reader::Gpu).is_some(), p.trouble(Reader::Frames)), (true, None));
}

#[test]
fn another_folder_s_file_is_opened_and_only_forgotten() {
    let at = dir("elsewhere");
    std::fs::create_dir_all(&at).unwrap();
    let file = at.join("frames.csv");
    std::fs::write(&file, "frame,total_us,cpu_us\n1,8000,4000\n2,9000,4000\n").unwrap();
    let mut p = Profiler::default();
    let id = p.files.open_elsewhere(&file);
    p.show(Shown::Kept(id.clone()));
    p.files.settle();
    assert_eq!((p.showing().unwrap().frames.len(), p.files.list()[0].head.name.as_str()), (2, "frames"));
    assert!(p.files.rename(&id, "x").unwrap_err().contains("another folder"));
    p.delete(&id).unwrap();
    assert!(file.exists());
    let id = p.files.open_elsewhere(&at.join("none.csv"));
    p.show(Shown::Kept(id));
    p.files.settle();
    assert!(p.files.trouble().unwrap().contains("none.csv"));
    let _ = std::fs::remove_dir_all(&at);
}
