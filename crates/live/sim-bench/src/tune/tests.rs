use super::*;
use crate::compare::ArmSample;

const SWEEP: &str = r#"
out = "results/tune"
batch = "tune-bots-batch.toml"
target = "bot"
objective = "win_kd"
seed = 9
confirm_maps = ["warlock"]
[bot_base]
aggression = 0.5
[[candidates]]
aggression = 0.8
[[candidates]]
aggression = 0.2
reaction = 6
[[candidates]]
reaction = 12
"#;

fn sweep(text: &str) -> Result<BotSweep, String> {
    plan_bot(toml::from_str(text).map_err(|e| e.to_string())?, Path::new("/s"))
}

#[test]
fn a_bot_sweep_file_reads_with_the_staged_defaults() {
    let s = sweep(SWEEP).unwrap();
    assert!(s.config.is_bot());
    assert_eq!(s.out, Path::new("/s/results/tune"));
    assert_eq!(s.kd_weight, 0.0, "K/D is a diagnostic unless weighted");
    assert_eq!(s.aa_seeds, 12);
    assert_eq!(s.stage_seeds, [12, 18, 24]);
    assert_eq!(s.stage_keep, [4, 2, 1]);
    assert_eq!(s.confirm_seeds, 24);
    assert_eq!(s.max_stuck_s, 2.0);
    assert_eq!(s.confirm_maps, ["warlock"]);
    assert_eq!(s.base.aggression, Some(0.5));
    let keys: Vec<&str> = s.candidates.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(
        keys,
        ["aggression=0.8", "reaction=6 aggression=0.2", "reaction=12 aggression=0.5"],
        "each lays over bot_base"
    );
    assert_eq!(s.candidates[0].id, "c001");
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
rounds = 2
method = "coordinate"
aa_seeds = 1
stage_seeds = [12, 18]
stage_keep = [4]
max_stuck_regression_s = -1.0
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
        "rounds",
        "coordinate",
        "aa_seeds",
        "stage_keep has 1 entries",
        "max_stuck_regression_s",
        "confirm_maps",
    ] {
        assert!(e.contains(want), "{want:?} missing from:\n{e}");
    }
    assert!(sweep("out = \"x\"\nbatch = \"b\"\ntarget = \"bot\"\nconfirm_maps = [\"m\"]\n")
        .unwrap_err()
        .contains("list at least one"));
    let dup = sweep(
        "out = \"x\"\nbatch = \"b\"\ntarget = \"bot\"\nconfirm_maps = [\"m\"]\n[bot_base]\naggression = 0.5\n[[candidates]]\naggression = 0.5\n[[candidates]]\nreaction = 6\n[[candidates]]\nreaction = 6\n",
    )
    .unwrap_err();
    assert!(dup.contains("candidates[0]: the baseline itself"), "{dup}");
    assert!(dup.contains("candidates[2]: the same as an earlier one"), "{dup}");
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
fn grid_and_random_candidates_draw_from_axes_when_none_are_listed() {
    let text = "out = \"o\"\nbatch = \"b\"\ntarget = \"bot\"\nconfirm_maps = [\"m\"]\n[bot_base]\naggression = 0.5\n[axes]\naggression = [0.2, 0.5, 0.8]\nreaction = [6, 12]\n";
    let mut c: SweepConfig = toml::from_str(text).unwrap();
    let s = plan_bot(c.clone(), Path::new("/s")).unwrap();
    // 3 x 2 = 6; reaction is unset on the base so none equals it.
    assert_eq!(s.candidates.len(), 6);
    c.method = Some("random".into());
    c.samples = Some(5);
    let s = plan_bot(c, Path::new("/s")).unwrap();
    let a = s.random();
    assert_eq!(a, s.random(), "seeded");
    assert_eq!(s.candidates, a);
    for cand in &a {
        let r = get(&cand.params, "reaction").unwrap();
        assert!((6.0..=12.0).contains(&r) && r.fract() == 0.0, "{r}");
    }
}

#[test]
fn the_seed_pool_is_drawn_once_and_no_slice_overlaps_another() {
    let s = sweep(SWEEP).unwrap();
    let plan = s.seed_plan(5);
    // 12, 18, 24 pairs over 5 maps: 3, 4, 5 seeds a map; the A/A 3;
    // the confirmation 24 over 1 map.
    assert_eq!(plan.aa.len(), 3);
    assert_eq!(
        plan.stages.iter().map(Vec::len).collect::<Vec<_>>(),
        [3, 4, 5]
    );
    assert_eq!(plan.confirm.len(), 24);
    let mut all: Vec<u64> = plan.aa.clone();
    all.extend(plan.stages.iter().flatten());
    all.extend(&plan.confirm);
    let n = all.len();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), n, "a seed in two slices");
    assert!(all.iter().all(|s| *s != 0));
    assert_eq!(plan, s.seed_plan(5), "seeded");
    // Pools of neighbouring sweep seeds are not shifted copies of each other.
    let a = crate::sweep::seed_pool(1, 40);
    let b = crate::sweep::seed_pool(2, 40);
    assert!(a.iter().all(|x| !b.contains(x)));
    assert_eq!(per_map(12, 5), 3);
    assert_eq!(per_map(24, 3), 8);
    assert!(check_confirm_maps(&["a".into(), "b".into()], &["c".into()]).is_ok());
    assert!(check_confirm_maps(&["a".into(), "b".into()], &["b".into()])
        .unwrap_err()
        .contains("b also"));
}

#[test]
fn the_plan_counts_every_match() {
    let s = sweep(SWEEP).unwrap();
    // 3 candidates, 5 maps. A/A: 3 seeds x 5 maps x 2 legs = 30.
    // Stage 1: 3 cands x 3 x 5 x 2 = 90; kept min(3, 4)=3.
    // Stage 2: 3 x 4 x 5 x 2 = 120, kept 2; stage 3: 2 x 5 x 5 x 2 = 100.
    // Confirmation: 24 x 1 x 2 = 48.
    assert_eq!(s.planned_matches(5, 1), 30 + 90 + 120 + 100 + 48);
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
    let c = &s.candidates[1];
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


fn arm(run: &str, arm: &str, win: f64, kd: f64, stuck: f64) -> ArmSample {
    ArmSample {
        run: run.into(),
        arm: arm.into(),
        bots: 2,
        values: BTreeMap::from([
            ("win".to_string(), win),
            ("kd".into(), kd),
            ("stuck_s".into(), stuck),
            ("grenades".into(), 1.0),
            ("shots".into(), 60.0),
            ("alive_s".into(), 60.0),
        ]),
    }
}

/// A comparison of `base` (A) and candidate `id` (B), with no legs yet.
fn empty(id: &str) -> Comparison {
    Comparison {
        arms: vec![BASE_ARM.into(), id.into()],
        ..Comparison::default()
    }
}

/// Adds one leg: the candidate's win (0, 0.5 or 1), K/Ds and stuck seconds.
fn leg(c: &mut Comparison, id: &str, run: &str, win: f64, kd: (f64, f64), stuck: (f64, f64)) {
    c.samples.push(arm(run, BASE_ARM, 1.0 - win, kd.1, stuck.1));
    c.samples.push(arm(run, id, win, kd.0, stuck.0));
    c.runs += 1;
}

/// A pair: two legs with the candidate's wins `a` and `b`, equal K/D.
fn pair(c: &mut Comparison, id: &str, key: &str, a: f64, b: f64, stuck: (f64, f64)) {
    leg(c, id, key, a, (1.0, 1.0), stuck);
    leg(c, id, &format!("{key}-swapped"), b, (1.0, 1.0), stuck);
}

fn cand(id: &str) -> BotCandidate {
    BotCandidate { id: id.into(), ..Default::default() }
}

/// Four pairs scoring 0, 0.5, 0.25, 0 (win - 0.5, K/D weight 0).
fn four_pairs(id: &str, stuck: (f64, f64)) -> Comparison {
    let mut c = empty(id);
    for (k, a, b) in [("m1-s1", 1.0, 0.0), ("m1-s2", 1.0, 1.0), ("m2-s1", 1.0, 0.5), ("m2-s2", 0.5, 0.5)] {
        pair(&mut c, id, k, a, b, stuck);
    }
    c
}

use std::collections::BTreeMap;

#[test]
fn a_pair_averages_its_two_legs_and_the_interval_is_over_pairs() {
    let c = four_pairs("c001", (2.0, 2.0));
    assert_eq!(pair_scores(&c, "c001", 0.0), [0.0, 0.5, 0.25, 0.0].map(|x| x));
    let sc = score(&cand("c001"), 0.0, 2.0, 4, &c).unwrap();
    assert_eq!(sc.pairs, 4);
    assert!((sc.score - 0.1875).abs() < 1e-9, "{}", sc.score);
    // sd of the four pair scores, t(3 df) = 3.182, over sqrt(4 pairs):
    // not 8 legs, and not a halved independent-arm interval.
    let sd = (0.171875f64 / 3.0).sqrt();
    let half = 3.182 * sd / 2.0;
    assert!((sc.sd - sd).abs() < 1e-9);
    assert!((sc.lower.unwrap() - (0.1875 - half)).abs() < 1e-3, "{:?}", sc.lower);
    assert!((sc.upper.unwrap() - (0.1875 + half)).abs() < 1e-3);
    assert!((sc.win - 0.6875).abs() < 1e-9, "{}", sc.win);
    assert!(sc.rejected.is_none());
    // The K/D weight enters per leg.
    let mut k = empty("c001");
    pair(&mut k, "c001", "a", 0.5, 0.5, (2.0, 2.0));
    leg(&mut k, "c001", "b", 0.5, (3.0, 1.0), (2.0, 2.0));
    leg(&mut k, "c001", "b-swapped", 0.5, (1.0, 1.0), (2.0, 2.0));
    // pair a: 0; pair b: legs 0.5*(3-1)=... weight 0.5: (1.0 + 0.0) / 2.
    let w = score(&cand("c001"), 0.5, 2.0, 2, &k).unwrap();
    assert!((w.score - 0.25).abs() < 1e-9, "{}", w.score);
    assert!((w.kd_diff - 0.5).abs() < 1e-9);
    // Wrong arms: nothing. A single pair: no interval.
    assert!(score(&cand("other"), 0.0, 2.0, 4, &c).is_none());
    let mut one = empty("c001");
    pair(&mut one, "c001", "m1-s1", 1.0, 0.0, (2.0, 2.0));
    let one = score(&cand("c001"), 0.0, 2.0, 1, &one).unwrap();
    assert!(one.lower.is_none());
    assert!(one.rejected.as_deref().unwrap().contains("too few pairs"));
}

#[test]
fn diagnostics_are_rates_a_minute_and_stay_out_of_the_score() {
    let sc = score(&cand("c001"), 0.0, 2.0, 4, &four_pairs("c001", (2.0, 2.0))).unwrap();
    // 1 grenade and 60 shots per 60 alive seconds, both arms.
    assert!((sc.diag.cand.grenades_per_min - 1.0).abs() < 1e-9);
    assert!((sc.diag.base.shots_per_min - 60.0).abs() < 1e-9);
}

#[test]
fn a_candidate_missing_a_planned_pair_is_excluded() {
    let mut c = four_pairs("c001", (2.0, 2.0));
    // A fifth pair with only one leg played, and a sixth planned.
    leg(&mut c, "c001", "m3-s1", 1.0, (1.0, 1.0), (2.0, 2.0));
    let sc = score(&cand("c001"), 0.0, 2.0, 6, &c).unwrap();
    assert_eq!(sc.pairs, 4, "a half pair is not a pair");
    assert!(sc.rejected.as_deref().unwrap().contains("4 of 6 planned"));
    let full = score(&cand("c002"), 0.0, 2.0, 4, &four_pairs("c002", (2.0, 2.0))).unwrap();
    // The incomplete candidate looks better by mean but never ranks or is kept.
    let mut hot = sc.clone();
    hot.score = 0.9;
    let mut all = vec![hot, full];
    rank(&mut all);
    assert_eq!(all[0].id, "c002");
    assert_eq!(all[1].rank, None);
    assert_eq!(kept(&all, 4), ["c002"]);
    // No pair at all: no score.
    assert!(score(&cand("c001"), 0.0, 2.0, 4, &empty("c001")).is_none());
}

#[test]
fn stuck_must_have_a_paired_upper_bound_within_the_limit() {
    // Candidate 1.0s more stuck in every pair, no spread: upper 1.0.
    let ok = score(&cand("c001"), 0.0, 2.0, 4, &four_pairs("c001", (3.0, 2.0))).unwrap();
    assert_eq!(ok.stuck_diff, Some(1.0));
    assert!((ok.stuck_diff_upper.unwrap() - 1.0).abs() < 1e-9);
    assert!(ok.rejected.is_none());
    // 2.5s more: over 2.0.
    let bad = score(&cand("c001"), 0.0, 2.0, 4, &four_pairs("c001", (4.5, 2.0))).unwrap();
    assert!(bad.rejected.as_deref().unwrap().contains("stuck regression"));
    // A limit raised to 3 accepts it.
    assert!(score(&cand("c001"), 0.0, 3.0, 4, &four_pairs("c001", (4.5, 2.0))).unwrap().rejected.is_none());
    // A missing metric rejects.
    let mut c = four_pairs("c001", (2.0, 2.0));
    for s in &mut c.samples {
        if s.run.starts_with("m2-s2") {
            s.values.remove("stuck_s");
        }
    }
    let miss = score(&cand("c001"), 0.0, 2.0, 4, &c).unwrap();
    assert!(miss.rejected.as_deref().unwrap().contains("stuck_s missing"));
    // A missing nav mesh rejects too.
    let mut c = four_pairs("c001", (2.0, 2.0));
    c.nav_missing = vec!["m1-s1".into()];
    assert!(score(&cand("c001"), 0.0, 2.0, 4, &c).unwrap().rejected.as_deref().unwrap().contains("nav"));
}

#[test]
fn a_stage_keeps_the_best_by_paired_mean_and_skips_the_rejected() {
    let mk = |id: &str, score: f64, rejected: Option<&str>| BotScore {
        id: id.into(),
        score,
        pairs: 12,
        planned: 12,
        lower: Some(score - 0.3),
        rejected: rejected.map(str::to_owned),
        ..BotScore::default()
    };
    let mut all = vec![
        mk("c001", 0.05, None),
        mk("c002", 0.40, Some("stuck regression")),
        mk("c003", 0.20, None),
        mk("c004", -0.10, None),
        mk("c005", 0.20, None),
        mk("c006", 0.12, None),
    ];
    rank(&mut all);
    let ids: Vec<&str> = all.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["c003", "c005", "c006", "c001", "c004", "c002"], "ties by id, rejected last");
    assert_eq!(all[0].rank, Some(1));
    assert_eq!(all[4].rank, Some(5));
    assert_eq!(all[5].rank, None);
    assert_eq!(kept(&all, 4), ["c003", "c005", "c006", "c001"]);
    assert_eq!(kept(&all, 2), ["c003", "c005"]);
    assert_eq!(kept(&all, 1), ["c003"]);
    assert!(kept(&[], 4).is_empty());
}

#[test]
fn a_finalist_is_promoted_only_over_the_bound_and_the_guard() {
    let good = score(&cand("c001"), 0.0, 2.0, 4, &{
        let mut c = empty("c001");
        for k in 0..6 {
            pair(&mut c, "c001", &format!("m-s{k}"), 1.0, 0.5 + (k % 2) as f64 * 0.5, (2.0, 2.0));
        }
        c
    })
    .unwrap();
    assert!(good.lower.unwrap() > 0.0);
    assert!(promotion(&good, 0.0).is_ok());
    // Over a higher bar it is not.
    assert!(promotion(&good, 0.9).unwrap_err().contains("not over"));
    // A level result is not.
    let level = score(&cand("c001"), 0.0, 2.0, 4, &four_pairs("c001", (2.0, 2.0))).unwrap();
    assert!(level.lower.unwrap() < 0.0);
    assert!(promotion(&level, 0.0).is_err());
    // Strong but stuck: vetoed.
    let mut stuck = good.clone();
    stuck.rejected = Some("stuck regression upper bound 3.00s over the limit 2.00s".into());
    assert!(promotion(&stuck, 0.0).unwrap_err().contains("confirmation rejected"));
    // No interval: vetoed.
    let mut none = good;
    none.lower = None;
    assert!(promotion(&none, 0.0).is_err());
}

#[test]
fn a_failed_confirmation_exports_the_original_baseline() {
    let s = sweep(SWEEP).unwrap();
    let finalist = s.candidates[0].params.clone();
    let conf = |promoted: bool| Confirmation {
        maps: vec!["warlock".into()],
        seeds: vec![1],
        score: BotScore::default(),
        promoted,
        reason: "confirmation lower bound -0.100 is not over +0.000".into(),
    };
    let lost = BotResult::new(&s, vec![], Some(conf(false)), Some(finalist.clone()), None, 10);
    assert!(!lost.promoted);
    assert_eq!(lost.best, s.base);
    assert!(lost.reason.contains("not over"));
    let won = BotResult::new(&s, vec![], Some(conf(true)), Some(finalist.clone()), None, 10);
    assert!(won.promoted && won.reason.is_empty());
    assert_eq!(won.best, finalist);
    // No finalist (every candidate was excluded): the baseline.
    let none = BotResult::new(&s, vec![], None, None, Some("no candidate completed".into()), 10);
    assert_eq!(none.best, s.base);
    assert_eq!(none.reason, "no candidate completed");
    let md = markdown(&lost, 5);
    assert!(md.contains("Not promoted") && md.contains("original baseline"), "{md}");
}

#[test]
fn the_aa_stage_fails_a_biased_or_blind_harness() {
    let aa = |c: &Comparison, planned| score(&cand(AA_ID), 0.0, 2.0, planned, c).unwrap();
    // Level: 0 inside the interval.
    let mut level = empty(AA_ID);
    for (k, a, b) in [("a", 1.0, 0.0), ("b", 0.0, 1.0), ("c", 0.5, 0.5), ("d", 1.0, 0.0)] {
        pair(&mut level, AA_ID, k, a, b, (2.0, 2.0));
    }
    assert!(aa_check(&aa(&level, 4)).is_ok());
    // Biased: the first arm wins every leg it plays.
    let mut biased = empty(AA_ID);
    for k in 0..6 {
        pair(&mut biased, AA_ID, &format!("p{k}"), 1.0, 1.0, (2.0, 2.0));
    }
    let e = aa_check(&aa(&biased, 6)).unwrap_err();
    assert!(e.contains("excludes 0"), "{e}");
    // Missing pairs, a missing nav mesh, too few pairs.
    assert!(aa_check(&aa(&level, 6)).unwrap_err().contains("4 of 6"));
    let mut nav = level.clone();
    nav.nav_missing = vec!["a".into()];
    assert!(aa_check(&aa(&nav, 4)).unwrap_err().contains("nav"));
    let mut one = empty(AA_ID);
    pair(&mut one, AA_ID, "a", 1.0, 0.0, (2.0, 2.0));
    assert!(aa_check(&aa(&one, 1)).unwrap_err().contains("too few"));
}

#[test]
fn a_pair_is_a_run_and_its_swapped_leg() {
    assert_eq!(pair_key("midship-s7"), "midship-s7");
    assert_eq!(pair_key("midship-s7-swapped"), "midship-s7");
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
