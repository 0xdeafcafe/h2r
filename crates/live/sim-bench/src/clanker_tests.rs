use super::*;
use crate::config::plan;
use crate::metrics::{End, MatchResult, PlayerReport, Wall, Winner};

fn setup() -> Setup {
    Setup { maps: vec!["halo2/lockout".into()], tries: 4, rounds: 2, steps: 3, ..Setup::default() }
}

/// What the game's own bot plays by, invented.
fn built_in() -> BotParams {
    BotParams { reaction: Some(7), awareness: Some(0.85), aggression: Some(0.5), grenades_per_minute: Some(2.0), ..BotParams::default() }
}

fn run() -> Run {
    Run::new("test", setup(), &built_in(), 7)
}

fn bot(index: u8, arm: &str, team: i32, kills: i32) -> PlayerReport {
    PlayerReport { index, name: format!("b{index}"), bot: true, arm: Some(arm.into()), team: Some(team), kills, score: kills, ..PlayerReport::default() }
}

/// A round `kills` to `lost`, from red or blue.
fn round(id: &str, red: bool, kills: i32, lost: i32) -> (String, Report) {
    let (mine, theirs) = if red { (0, 1) } else { (1, 0) };
    let winner = (kills != lost).then(|| Winner::Team(if kills > lost { mine } else { theirs }));
    let report = Report {
        format: crate::metrics::FORMAT.into(),
        match_: serde_json::Value::Null,
        result: MatchResult { end: End::GameOver, winner, teams: vec![] },
        ticks: 0,
        state_hashes_v1: Vec::new(),
        state_components_v1: None,
        state_digest_v1: None,
        game_seconds: 0.0,
        wall: Wall::default(),
        players: vec![bot(0, LEARNER, mine, kills), bot(1, RIVAL, theirs, lost)],
        kills: vec![],
        nav: "loaded".into(),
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
    (id.into(), report)
}

fn scored(one: &Try, reward: f64) -> Scored {
    Scored { id: one.id.clone(), params: one.params.clone(), reward, ..Scored::default() }
}

#[test]
fn a_new_run_has_a_number_for_all_that_may_change() {
    let run = run();
    assert_eq!(run.now.awareness, Some(0.85), "the game's own");
    assert_eq!(run.now.caution, Some(0.5), "half way when nothing says");
    assert_eq!(run.now.reaction, None, "aim is not trained unless it is asked for");
    let own = Player { params: BotParams { aggression: Some(0.9), ..BotParams::default() }, ..Player::of(Skill::Heroic) };
    let run = Run::new("test", Setup { learner: own, ..setup() }, &built_in(), 7);
    assert_eq!(run.now.aggression, Some(0.9), "its own over the game's");
}

#[test]
fn a_step_plays_the_clanker_and_its_tries_within_their_ends() {
    let mut run = run();
    run.width = 0.3;
    let now = run.now.clone();
    let doing = run.begin().clone();
    assert_eq!((doing.n, doing.seeds.len(), doing.tries.len()), (1, 2, 5));
    assert_eq!((doing.tries[0].id.as_str(), &doing.tries[0].params), ("s1-t0", &now));
    for one in &doing.tries[1..] {
        assert_ne!(one.params, now);
        assert!(one.params.problems("try").is_empty());
        for m in MOVES.iter().filter(|m| m.part == Part::Play) {
            let v = get(&one.params, m.key).unwrap();
            assert!((m.min - 1e-6..=m.max + 1e-6).contains(&v), "{} {v}", m.key);
        }
    }
    assert_eq!(run.begin(), &doing, "asked for again it is the same step");
    let mut again = self::run();
    again.width = 0.3;
    assert_eq!(again.begin(), &doing, "drawn from the seed alone");
}

#[test]
fn a_number_past_its_end_is_folded_back() {
    assert_eq!([0.25, 1.25, -0.25, 2.25].map(reflected), [0.25, 0.75, 0.25, 0.25]);
    let ticks = move_of("reaction").unwrap();
    assert_eq!(ticks.at(0.5), 13.0);
    assert_eq!(ticks.at(0.51).fract(), 0.0);
}

#[test]
fn the_clanker_goes_to_the_tries_that_beat_it() {
    let mut run = run();
    let doing = run.begin().clone();
    let before = run.now.clone();
    let mut up = doing.tries.clone();
    for (i, one) in up.iter_mut().enumerate() {
        one.params.aggression = Some([0.5, 0.9, 0.7, 0.1, 0.2][i]);
    }
    run.doing.as_mut().unwrap().tries = up.clone();
    for (one, reward) in up.iter().zip([0.0, 0.3, 0.1, -0.5, -0.2]) {
        run.take(scored(one, reward));
    }
    let step = run.steps.last().expect("the last score finishes it");
    assert_eq!((step.n, step.better, step.best().reward), (1, 2, 0.3));
    // Three parts of the first to one of the second.
    let to = f64::from(run.now.aggression.unwrap());
    assert!((to - 0.85).abs() < 1e-6, "{to}");
    assert!(run.width > WIDTH, "more than one in five beat it: look further");
    assert_eq!(run.begin().n, 2);
    assert_ne!(run.now, before);
}

#[test]
fn a_step_no_try_wins_leaves_it_and_looks_closer() {
    let mut run = run();
    let before = run.now.clone();
    let doing = run.begin().clone();
    for (i, one) in doing.tries.iter().enumerate() {
        run.take(scored(one, -(i as f64)));
    }
    assert_eq!(run.now, before);
    assert!(run.width < WIDTH);
    assert_eq!(run.steps[0].best().id, "s1-t0");
}

#[test]
fn a_score_is_taken_once() {
    let mut run = run();
    let doing = run.begin().clone();
    run.take(scored(&doing.tries[1], 1.0));
    run.take(scored(&doing.tries[1], 2.0));
    run.take(Scored { id: "s9-t1".into(), ..Scored::default() });
    let done = &run.doing.as_ref().unwrap().done;
    assert_eq!((done.len(), done[0].reward), (1, 1.0));
}

#[test]
fn the_files_are_a_batch_the_sim_can_play() {
    let run = run();
    let one = Try { id: "s1-t1".into(), params: BotParams { aggression: Some(0.8), ..run.now.clone() } };
    let play = |side| {
        let run = Run { setup: Setup { side, ..run.setup.clone() }, ..run.clone() };
        let (m, b) = run.files(&one, &[4, 5], 2);
        let none = |_: &std::path::Path| Err("it names no file".to_owned());
        plan(b, m, &none, &none, std::path::Path::new("/tmp")).unwrap()
    };
    let both = play(Side::Both);
    let ids: Vec<&str> = both.runs.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids.len(), 4);
    assert!(ids.iter().filter(|id| id.ends_with("-swapped")).count() == 2, "{ids:?}");
    for (side, team) in [(Side::Red, 0), (Side::Blue, 1)] {
        let batch = play(side);
        assert_eq!(batch.runs.len(), 2);
        for bot in &batch.runs[0].config.bots {
            let mine = bot.team == Some(team);
            assert_eq!(bot.arm.as_deref(), Some(if mine { LEARNER } else { RIVAL }));
            assert_eq!(bot.tuning.as_ref().unwrap().aggression, mine.then_some(0.8));
        }
    }
}

#[test]
fn playing_itself_the_rival_is_the_clanker_as_it_stands() {
    let run = Run::new("test", Setup { itself: true, ..setup() }, &built_in(), 7);
    assert_eq!(run.rival().params, run.now);
    assert_eq!(self::run().rival(), Player::of(Skill::Heroic));
}

#[test]
fn a_reward_is_what_it_did_less_what_its_rival_did() {
    let only = |key: &str, w: f64| Setup { rewards: [(key.to_owned(), w)].into(), rounds: 1, ..setup() };
    let one = Try { id: "s1-t0".into(), params: BotParams::default() };
    let rounds = [round("lockout-s1", true, 15, 5), round("lockout-s1-swapped", false, 10, 10)];
    let kills = score(&only("kills", 2.0), &one, &rounds).unwrap();
    // 10 more and none more: 5 on average, one unit, twice paid.
    assert_eq!((kills.reward, kills.seeds, kills.planned), (2.0, 1, 1));
    assert_eq!((kills.mine["kills"], kills.theirs["kills"]), (12.5, 7.5));
    let win = score(&only("win", 1.0), &one, &rounds).unwrap();
    assert_eq!((win.reward, win.win), (0.5, 0.75), "one won and one drawn");
    let lost = score(&only("deaths", -1.0), &one, &rounds).unwrap();
    assert_eq!(lost.reward, 0.0);
}

#[test]
fn a_seed_with_a_round_missing_does_not_count() {
    let one = Try { id: "s1-t0".into(), params: BotParams::default() };
    let rounds = [round("a-s1", true, 5, 0), round("a-s2", true, 5, 0), round("a-s2-swapped", false, 5, 0)];
    let s = score(&setup(), &one, &rounds).unwrap();
    assert_eq!((s.seeds, s.planned, s.played.len()), (1, 2, 2));
    assert_eq!(score(&setup(), &one, &rounds[..1]), None);
}

#[test]
fn a_run_reads_back_and_goes_on_the_same() {
    let mut run = run();
    let doing = run.begin().clone();
    run.take(scored(&doing.tries[0], 0.1));
    let mut back = Run::read(&serde_json::to_string(&run).unwrap()).unwrap();
    assert_eq!(back, run);
    for run in [&mut run, &mut back] {
        for one in &doing.tries[1..] {
            run.take(scored(one, 0.2));
        }
    }
    assert_eq!(back.begin(), run.begin());
    assert!(Run::read(r#"{"format":"other"}"#).is_err());
}

#[test]
fn a_setup_says_what_is_wrong_with_it() {
    assert!(setup().problems().is_empty());
    let bad = Setup { maps: Vec::new(), game_type: "juggernaut".into(), tries: 0, moves: vec!["stick_step".into()], rewards: BTreeMap::new(), ..setup() };
    let why = bad.problems().join("\n");
    for part in ["Pick a map", "no teams", "0 tries", "stick_step", "every weight is 0"] {
        assert!(why.contains(part), "{part}: {why}");
    }
    assert_eq!((setup().rounds_a_try(), setup().rounds_a_step()), (4, 20));
    assert!(Skill::parse(&Player::of(Skill::Legendary).skill).is_ok());
}

#[test]
fn what_is_trained_is_a_field_a_sweep_knows() {
    for m in MOVES {
        let field = crate::tune::bot_field(m.key).expect(m.key);
        assert!(field.min <= m.min && m.max <= field.max, "{}", m.key);
        assert_eq!(field.whole, m.whole, "{}", m.key);
    }
    for r in REWARDS {
        assert!(crate::compare::METRICS.contains(&r.key), "{}", r.key);
    }
}
