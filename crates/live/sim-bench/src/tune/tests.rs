use super::*;
use crate::compare::{Diff, Stat};

const SWEEP: &str = r#"
out = "results/tune"
batch = "tune-bots-batch.toml"
target = "bot"
objective = "win_kd"
rounds = 3
seed = 9
holdout_maps = ["warlock"]
[bot_base]
aggression = 0.5
[axes]
aggression = [0.2, 0.5, 0.8]
reaction = [6, 12]
"#;

fn sweep(text: &str) -> Result<BotSweep, String> {
    plan_bot(toml::from_str(text).map_err(|e| e.to_string())?, Path::new("/s"))
}

#[test]
fn a_bot_sweep_file_reads() {
    let s = sweep(SWEEP).unwrap();
    assert!(s.config.is_bot());
    assert_eq!(s.method, Method::Coordinate);
    assert_eq!(s.out, Path::new("/s/results/tune"));
    assert_eq!(s.rounds(), 3);
    assert_eq!(s.kd_weight, KD_WEIGHT);
    assert_eq!(s.config.holdout_maps, ["warlock"]);
    let names: Vec<&str> = s.axes.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["reaction", "aggression"], "schema order");
    assert_eq!(s.base.aggression, Some(0.5));
}

#[test]
fn a_bad_bot_sweep_names_every_problem() {
    let e = sweep(
        r#"
out = "x"
batch = "b.toml"
target = "bot"
objective = "speed"
kd_weight = -1.0
seeds_per_round = 0
[axes]
wobble = [1.0]
aggression = [2.0]
reaction = []
"#,
    )
    .unwrap_err();
    for want in [
        "unknown objective",
        "axes.wobble: not a bot field",
        "axes.aggression: 2 is not 0 to 1",
        "axes.reaction: no values",
        "kd_weight",
        "seeds_per_round",
    ] {
        assert!(e.contains(want), "{want:?} missing from:\n{e}");
    }
    assert!(sweep("out = \"x\"\nbatch = \"b\"\ntarget = \"bot\"\n[axes]\n")
        .unwrap_err()
        .contains("at least one bot field"));
}

#[test]
fn the_bounce_plan_keeps_its_path_and_refuses_the_bot_target() {
    let c: SweepConfig = toml::from_str(SWEEP).unwrap();
    assert!(crate::sweep::plan(c, Path::new("/s")).unwrap_err().contains("plan_bot"));
    let b: SweepConfig =
        toml::from_str("out = \"x\"\nbatch = \"b\"\ntarget = \"bounce\"\n[axes]\ndrift = [0.1]\n")
            .unwrap();
    assert!(crate::sweep::plan(b, Path::new("/s")).is_ok());
}

#[test]
fn a_round_moves_one_axis_at_a_time_over_the_centre() {
    let s = sweep(SWEEP).unwrap();
    let r = s.round(&s.base, 1);
    // aggression 0.5 is the centre's own; reaction is unset so both play.
    let keys: Vec<&str> = r.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "reaction=6 aggression=0.5",
            "reaction=12 aggression=0.5",
            "aggression=0.2",
            "aggression=0.8"
        ]
    );
    assert_eq!(r[0].id, "r1c001");
    let mut centre = s.base.clone();
    set(&mut centre, "aggression", 0.8);
    let r2 = s.round(&centre, 2);
    assert_eq!(r2.len(), 4);
    assert_eq!(r2[3].id, "r2c004");
    assert!(r2.iter().all(|c| !same_play(&c.params, &centre)));
}

#[test]
fn grid_and_random_candidates_leave_out_the_base() {
    let mut c: SweepConfig = toml::from_str(SWEEP).unwrap();
    c.method = Some("grid".into());
    let s = plan_bot(c.clone(), Path::new("/s")).unwrap();
    // 3 aggression x 2 reaction = 6, minus none equal to the base (reaction set).
    assert_eq!(s.grid().len(), 6);
    c.method = Some("random".into());
    c.samples = Some(5);
    let s = plan_bot(c, Path::new("/s")).unwrap();
    let a = s.random();
    assert_eq!(a, s.random(), "seeded");
    for cand in &a {
        let r = get(&cand.params, "reaction").unwrap();
        assert!((6.0..=12.0).contains(&r) && r.fract() == 0.0, "{r}");
    }
}

#[test]
fn seeds_are_fresh_each_round_and_the_same_within_one() {
    let s = sweep(SWEEP).unwrap();
    let r1 = s.seeds(1, 3);
    assert_eq!(r1.len(), 3);
    assert_eq!(r1, s.seeds(1, 3));
    assert_ne!(r1, s.seeds(2, 3));
    assert_eq!(s.seeds(1, 0).len(), SEEDS);
}

#[test]
fn a_candidate_plays_arm_b_against_the_baseline_in_an_arm_swap() {
    let s = sweep(SWEEP).unwrap();
    let orig: BatchConfig = toml::from_str(
        r#"
out = "results/old"
match = "m.toml"
maps = ["midship", "lockout"]
seeds = [1]
mode = "versus"
[a]
params = "p.toml"
[a.tuning]
skill = "heroic"
caution = 0.3
[b]
name = "ignored"
"#,
    )
    .unwrap();
    let c = &s.round(&s.base, 1)[2];
    let b = candidate_batch(&orig, Path::new("/dir"), &s.base, c, &[7, 8], None);
    assert_eq!(b.out, Path::new("."));
    assert_eq!(b.mode.as_deref(), Some("arm_swap"));
    assert_eq!(b.seeds, [7, 8]);
    assert_eq!(b.maps, ["midship", "lockout"]);
    assert_eq!(b.match_file, Path::new("/dir/m.toml"));
    assert_eq!(b.a.name.as_deref(), Some(BASE_ARM));
    let ta = b.a.tuning.as_ref().unwrap();
    assert_eq!(ta.aggression, Some(0.5));
    assert_eq!(ta.skill.as_deref(), Some("heroic"), "the batch's own tuning stays");
    let bb = b.b.as_ref().unwrap();
    assert_eq!(bb.name.as_deref(), Some(c.id.as_str()));
    assert_eq!(bb.params.as_deref(), Some(Path::new("/dir/p.toml")));
    let tb = bb.tuning.as_ref().unwrap();
    assert_eq!(tb.aggression, Some(0.2));
    assert_eq!(tb.caution, Some(0.3));
    let h = candidate_batch(&orig, Path::new("/dir"), &s.base, c, &[1], Some(&["warlock".to_string()]));
    assert_eq!(h.maps, ["warlock"]);
}

fn stat(n: usize, mean: f64, sd: f64) -> Stat {
    Stat { n, mean, sd }
}

/// A comparison of `base` (A) and candidate `id` (B).
fn cmp(id: &str, win: f64, win_ci: Option<f64>, kd: f64, kd_ci: Option<f64>, stuck: f64) -> Comparison {
    let mut c = Comparison {
        runs: 40,
        arms: vec![BASE_ARM.into(), id.into()],
        ..Comparison::default()
    };
    c.stats.insert(BASE_ARM.into(), BTreeMap::from([("stuck_s".into(), stat(40, 2.0, 1.0))]));
    c.stats.insert(
        id.into(),
        BTreeMap::from([
            ("win".into(), stat(40, win, 0.5)),
            ("stuck_s".into(), stat(40, stuck, 1.0)),
        ]),
    );
    let d = |diff, ci95: Option<f64>| Diff {
        diff,
        ci95,
        significant: ci95.is_some_and(|c| diff.abs() > c),
    };
    c.diff.insert("win".into(), d((win - 0.5) * 2.0, win_ci));
    c.diff.insert("kd".into(), d(kd, kd_ci));
    c
}

use std::collections::BTreeMap;

#[test]
fn a_score_is_the_win_margin_plus_the_weighted_kd_with_a_lower_bound() {
    let cand = BotCandidate { id: "r1c001".into(), ..Default::default() };
    let sc = score(&cand, 0.1, &cmp("r1c001", 0.6, Some(0.1), 0.5, Some(0.2), 2.0)).unwrap();
    assert!((sc.score - (0.1 + 0.05)).abs() < 1e-9, "{}", sc.score);
    // 0.1 - 0.05 + 0.1 * (0.5 - 0.2)
    assert!((sc.lower.unwrap() - 0.08).abs() < 1e-9, "{:?}", sc.lower);
    assert!(sc.rejected.is_none());
    // Too few runs for an interval: no bound.
    let none = score(&cand, 0.1, &cmp("r1c001", 0.6, None, 0.5, None, 2.0)).unwrap();
    assert!(none.lower.is_none());
    // Wrong arms: nothing.
    assert!(score(&cand, 0.1, &cmp("other", 0.6, Some(0.1), 0.0, Some(0.1), 2.0)).is_none());
}

#[test]
fn a_candidate_stuck_past_the_baselines_upper_bound_is_rejected_and_never_leads() {
    let a = BotCandidate { id: "r1c001".into(), ..Default::default() };
    let b = BotCandidate { id: "r1c002".into(), ..Default::default() };
    let c = BotCandidate { id: "r1c003".into(), ..Default::default() };
    // Baseline stuck 2.0 +- 1.96 * 1 / sqrt(40) = 2.31.
    let ok = score(&a, 0.1, &cmp("r1c001", 0.55, Some(0.05), 0.0, Some(0.05), 2.2)).unwrap();
    assert!(ok.rejected.is_none());
    let stuck = score(&b, 0.1, &cmp("r1c002", 0.9, Some(0.05), 1.0, Some(0.05), 2.4)).unwrap();
    assert!(stuck.rejected.as_deref().unwrap().contains("upper bound"));
    assert!(stuck.score > ok.score);
    let weak = score(&c, 0.1, &cmp("r1c003", 0.5, Some(0.2), 0.0, Some(0.1), 1.0)).unwrap();
    let mut all = vec![stuck, weak, ok];
    rank(&mut all);
    let ids: Vec<&str> = all.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["r1c001", "r1c003", "r1c002"]);
    assert_eq!(all[0].rank, Some(1));
    assert_eq!(all[2].rank, None);
    assert_eq!(leader(&all, 0.0).unwrap().id, "r1c001");
    // The weak one's bound is under 0: nobody leads over a higher bar.
    assert!(leader(&all, 0.5).is_none());
    assert!(leader(&all[1..], 0.0).is_none(), "an interval over 0 is needed");
}

#[test]
fn params_write_as_a_bot_params_toml_that_reads_back() {
    let mut p = BotParams::default();
    set(&mut p, "aggression", 0.75);
    set(&mut p, "reaction", 9.4);
    let text = params_toml(&p).unwrap();
    let back: BotParams = toml::from_str(&text).unwrap();
    assert_eq!(back, p);
    assert_eq!(key(&p), "reaction=9 aggression=0.75");
}

#[test]
fn every_bot_field_reads_back_what_it_set() {
    for f in BOT_FIELDS {
        let mut p = BotParams::default();
        assert!(get(&p, f.name).is_none());
        assert!(set(&mut p, f.name, f.max));
        assert_eq!(get(&p, f.name).map(|v| v as f32), Some(f.max as f32), "{}", f.name);
    }
    assert!(!set(&mut BotParams::default(), "nope", 1.0));
}
