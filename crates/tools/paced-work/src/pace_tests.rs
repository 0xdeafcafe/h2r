use super::*;

const fn s(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

/// A plugged-in machine of ten cores that nobody touches.
fn quiet() -> Facts {
    Facts { touched: Some(s(60)), cores: 10, load: Some(0.1), memory: Some(40 * GIB), memory_total: Some(64 * GIB), disk: Some(300 * GIB), ..Facts::default() }
}

fn ask(mode: Mode) -> Ask {
    Ask { mode, ..Ask::default() }
}

/// The pace after `long` of the same.
fn after(ask: Ask, facts: &Facts, long: u64) -> Pace {
    let (_, ramp) = pace(ask, facts, Ramp::default(), s(1000));
    pace(ask, facts, ramp, s(1000 + long)).0
}

/// Every reason, in each mode: the workers of what nobody waits for and of
/// what somebody does, after two minutes of it.
#[test]
fn the_table_of_reasons() {
    use Mode::{Automatic, WhenAsked, WhenQuiet};
    let with = |change: fn(&mut Facts)| {
        let mut facts = quiet();
        change(&mut facts);
        facts
    };
    let cases: &[(&str, Facts, [[u32; 2]; 3], &str)] = &[
        ("quiet", quiet(), [[7, 7], [7, 7], [0, 7]], "Full speed: nothing else is using this Mac"),
        ("working", with(|f| f.touched = Some(s(2))), [[1, 2], [0, 2], [0, 2]], "Going slowly while you work"),
        ("flying", with(|f| f.flying = true), [[1, 2], [0, 2], [0, 2]], "Going slowly while you fly through the level"),
        ("game", with(|f| f.game = true), [[1, 1], [0, 1], [0, 1]], "Going slowly while the game runs"),
        ("building", with(|f| f.building = true), [[1, 1], [0, 1], [0, 1]], "Going slowly while something is built"),
        ("busy", with(|f| f.load = Some(0.9)), [[1, 2], [0, 2], [0, 2]], "Going slowly: this Mac is busy with something else"),
        ("warm", with(|f| f.heat = Heat::Warm), [[1, 1], [1, 1], [0, 1]], "Going slowly: this Mac is warm"),
        ("battery", with(|f| f.battery = true), [[0, 1], [0, 1], [0, 1]], "Waiting: on battery"),
        ("saving", with(|f| (f.battery, f.saving) = (true, true)), [[0, 1], [0, 1], [0, 1]], "Waiting: low power mode is on"),
        ("hot", with(|f| f.heat = Heat::Hot), [[0, 0], [0, 0], [0, 0]], "Waiting: this Mac is hot"),
        ("pressed", with(|f| f.pressed = true), [[0, 0], [0, 0], [0, 0]], "Waiting: this Mac has little memory free"),
        ("little memory", with(|f| f.memory = Some(7 * GIB)), [[0, 0], [0, 0], [0, 0]], "Waiting: this Mac has little memory free"),
        ("full disk", with(|f| f.disk = Some(3_200_000_000)), [[0, 0], [0, 0], [0, 0]], "Stopped: the disk has only 3.2 GB free"),
        ("nothing is known", Facts { cores: 10, ..Facts::default() }, [[7, 7], [7, 7], [0, 7]], "Full speed: nothing else is using this Mac"),
    ];
    for (name, facts, workers, line) in cases {
        for (mode, workers) in [Automatic, WhenQuiet, WhenAsked].into_iter().zip(workers) {
            let pace = after(ask(mode), facts, 120);
            assert_eq!([pace.all.workers, pace.wanted.workers], *workers, "{name}, {mode:?}");
        }
        assert_eq!(after(ask(Automatic), facts, 120).line(""), *line, "{name}");
    }
    assert_eq!(after(ask(WhenQuiet), &with(|f| f.touched = Some(s(2))), 120).line(""), "Waiting while you work");
    assert_eq!(after(ask(WhenAsked), &quiet(), 120).line(""), "Waiting until you ask for one");
    let paused = Ask { paused: true, wanted: true, ..Ask::default() };
    let pace = after(paused, &quiet(), 120);
    assert_eq!((pace.all.workers, pace.wanted.workers, pace.line("Palettes")), (0, 0, "Paused".into()));
}

/// Step by step to three of every four cores, and back within one decision.
#[test]
fn it_speeds_up_by_steps_and_backs_off_at_once() {
    let mut ramp = Ramp::default();
    let mut at = |facts: &Facts, now: u64| {
        let (pace, next) = pace(ask(Mode::Automatic), facts, ramp, s(now));
        ramp = next;
        (pace.all.workers, pace.all.rest, pace.why)
    };
    let steps: Vec<_> = [0, 9, 10, 20, 30, 300].into_iter().map(|now| at(&quiet(), now)).collect();
    assert_eq!(steps, [(1, 0, Why::Speeding), (1, 0, Why::Speeding), (2, 0, Why::Speeding), (4, 0, Why::Speeding), (7, 0, Why::Full), (7, 0, Why::Full)]);
    let touched = Facts { touched: Some(s(0)), ..quiet() };
    assert_eq!(at(&touched, 301), (1, 3, Why::Working));
    assert_eq!(at(&quiet(), 310), (1, 0, Why::Speeding), "from the first step again");
    assert_eq!(at(&quiet(), 320).0, 2);
    assert_eq!(at(&Facts { battery: true, ..quiet() }, 321).0, 0);
}

/// Its own work on the cores is not another program's.
#[test]
fn its_own_load_does_not_slow_it() {
    let mut ramp = Ramp::default();
    let mut load = 0.05f32;
    let mut running = 0;
    for now in 0..600 {
        // What the system would say: a minute's lag behind the workers.
        load += (running as f32 / 10.0 + 0.05 - load) * (1.0 - (-1.0f32 / 60.0).exp());
        let (pace, next) = pace(Ask { running, ..Ask::default() }, &Facts { load: Some(load), ..quiet() }, ramp, s(now));
        (ramp, running) = (next, pace.all.workers);
        assert_ne!(pace.why, Why::Busy, "at {now} s, load {load}");
    }
    assert_eq!(running, 7);
    let (pace, _) = pace(Ask { running, ..Ask::default() }, &Facts { load: Some(load + 0.6), ..quiet() }, ramp, s(600));
    assert_eq!(pace.why, Why::Busy);
}

/// Somebody who waits is told so, and gets more.
#[test]
fn a_piece_that_is_waited_for_goes_faster() {
    let working = Facts { touched: Some(s(1)), ..quiet() };
    let pace = after(Ask { wanted: true, ..Ask::default() }, &working, 60);
    assert_eq!((pace.wanted.workers, pace.wanted.rest, pace.wanted.behind), (2, 0, false));
    assert_eq!((pace.all.workers, pace.all.rest, pace.all.behind), (1, 3, true));
    assert_eq!(pace.line("Palettes"), "Going faster: you are waiting for Palettes");
    let full = after(Ask { wanted: true, ..Ask::default() }, &quiet(), 60);
    assert_eq!(full.why, Why::Full, "it could go no faster");
}

/// The room for the units is what is free over what the machine keeps.
#[test]
fn the_machine_keeps_an_eighth_of_its_memory() {
    assert_eq!(after(Ask::default(), &quiet(), 0).room, Some(32 * GIB));
    let small = Facts { memory: Some(4 * GIB), memory_total: Some(8 * GIB), ..quiet() };
    assert_eq!(after(Ask::default(), &small, 0).room, Some(GIB));
    assert_eq!(after(Ask::default(), &Facts::default(), 0).room, None);
}

#[test]
fn a_machine_of_one_core_has_a_worker() {
    assert_eq!([0, 1, 2, 4, 10, 16].map(most), [1, 1, 1, 3, 7, 12]);
}

#[test]
fn a_mode_is_kept_by_its_key() {
    for mode in Mode::ALL {
        assert_eq!(Mode::of(mode.key()), Some(mode));
    }
    assert_eq!(Mode::of("never"), None);
}
