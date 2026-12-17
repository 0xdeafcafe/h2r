//! Offline paired trials. The four strategies see the same seeds and signals.
//! No host, game writes or saved training rows. The caller owns the output.
use super::super::{ATTEMPTS, Counts, place};
use super::*;
use std::io::{BufWriter, Write};

const PROFILES: [(&str, [f32; 6]); 6] = [
    ("neutral", [0.5, 0.5, 0., 0., 0., 0.]),
    ("high", [1., 1., 0., 0., 0., 0.]),
    ("low", [0., 1., 0., 0., 0., 0.]),
    ("explorer", [0.5, 0., 1., 0., 0., 0.]),
    ("yard", [0.5, 0., 0., 1., 0., 0.]),
    ("deck", [0.5, 0., 0., 0., 1., 1.]),
];
const ARMS: [(&str, Strategy); 4] = [
    ("A", Strategy::Novel),
    ("B", Strategy::Single),
    ("C", Strategy::Responsive),
    ("D", Strategy::Formula),
];

fn trial(seed: u32, canyon: &place::Place) -> Result<Vec<Value>, String> {
    let mut rows = Vec::new();
    let light = std::env::var_os("INCURSION_AUDIT_LIGHT_ONLY").is_some();
    let arms = if light {
        &[("C", Strategy::Light)][..]
    } else {
        &ARMS[..]
    };
    for &(arm, strategy) in arms {
        for (profile, signals) in PROFILES {
            let mut history = Vec::new();
            let mut previous = None;
            let mut last_task = None;
            let mut counts = Counts::default().including(canyon)?;
            for slot in 1..=MAX_INDEX {
                let mut rejections = Vec::new();
                let mut attempt = 0;
                let (design, next, total) = loop {
                    let plan = if attempt == ATTEMPTS {
                        Plan::default()
                    } else {
                        select(
                            seed,
                            slot,
                            signals,
                            &history,
                            attempt,
                            MenuOptions::default(),
                            last_task,
                            strategy,
                        )
                        .0
                    };
                    let prior = previous.as_ref().unwrap_or(canyon);
                    match counts.checked(prior, slot, &plan) {
                        Ok((next, total)) => {
                            last_task = Some(plan.sequence);
                            break (plan.design, next, total);
                        }
                        Err(error) if attempt < ATTEMPTS => rejections.push(error),
                        Err(error) => {
                            return Err(format!(
                                "invalid reserve: seed={seed} {arm}/{profile} slot={slot}: {error}"
                            ));
                        }
                    }
                    attempt += 1;
                };
                let solved = place::neural::inspect(&next, None)?;
                rows.push(json!({
                    "arm":arm, "seed":seed, "profile":profile, "slot":slot,
                    "signals":signals, "layout":format!("{:?}", layout(&design, slot)),
                    "projection":format!("{:?}", layout(&design, MAX_INDEX)),
                    "shape":design.shape, "features":solved["features"],
                    "attempt":attempt, "reserve":attempt==ATTEMPTS,
                    "rejections":rejections, "design":design
                }));
                history.push(design);
                previous = Some(next);
                counts = total;
            }
        }
    }
    Ok(rows)
}

#[test]
#[ignore = "set INCURSION_AUDIT_OUT to a new JSONL file for the four-arm geometry audit"]
fn audit_runs_slow() {
    fn number(name: &str, default: u32) -> u32 {
        std::env::var(name).map_or(default, |s| s.parse().unwrap())
    }
    let start = number("INCURSION_AUDIT_START", 0);
    let count = number("INCURSION_AUDIT_COUNT", 64);
    let jobs = number("INCURSION_AUDIT_JOBS", 1).clamp(1, 16) as usize;
    assert!(count > 0);
    let end = start.checked_add(count).unwrap();
    let path = std::env::var_os("INCURSION_AUDIT_OUT").expect("INCURSION_AUDIT_OUT");
    let mut out = BufWriter::new(std::fs::File::create_new(path).unwrap());
    let canyon = &place::canyon().unwrap();
    for base in (start..end).step_by(jobs) {
        let limit = base.saturating_add(jobs as u32).min(end);
        std::thread::scope(|scope| {
            let workers: Vec<_> = (base..limit)
                .map(|seed| scope.spawn(move || trial(seed, canyon)))
                .collect();
            for worker in workers {
                for row in worker.join().unwrap().unwrap() {
                    writeln!(out, "{row}").unwrap();
                }
            }
        });
        out.flush().unwrap();
        eprintln!("Incursion audit {}/{} seeds", limit - start, count);
    }
}

#[test]
fn no_evidence_keeps_novelty_and_opposed_road_choices_prefer_different_routes() {
    let mut plan = Plan::default();
    plan.design.shape = Some([127; 8]);
    let road = |yes| {
        if yes {
            Approach::Switchback
        } else {
            Approach::Split
        }
    };
    let score = |i: usize, high: bool| {
        let mut p = plan.clone();
        p.design.approach = road(high);
        affinity(&p, PROFILES[i].1)
    };
    assert_eq!(score(0, true), 0.);
    assert_eq!(score(0, false), 0.);
    assert!(score(1, true) > score(1, false));
    assert!(score(2, true) < score(2, false));
}

#[test]
fn gameplay_uses_responsive_selection_after_the_first_reveal() {
    let signals = PROFILES[5].1;
    let (first, _) = propose(10000, 1, signals, &[], 0);
    let history = [first.design];
    let choice = propose(10000, 2, signals, &history, 0);
    let arm = |strategy| {
        select(
            10000,
            2,
            signals,
            &history,
            0,
            MenuOptions::default(),
            None,
            strategy,
        )
    };
    assert_eq!(choice, arm(Strategy::Responsive));
    assert_ne!(choice.0.design, arm(Strategy::Novel).0.design);
    assert_eq!(choice.1["ranking"], "Responsive");
    assert!(choice.1["affinity"].is_number());
}
