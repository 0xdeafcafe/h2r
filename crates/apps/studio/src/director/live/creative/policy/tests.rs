use super::*;
use std::collections::BTreeSet;

const NEUTRAL: [f32; 6] = [0.5, 0.5, 0., 0., 0., 0.];

#[test]
fn fresh_fit_replays_and_generalizes_to_unseen_procedural_targets() {
    let (_, receipt) = propose(42, 1, NEUTRAL, &[], 0);
    let model = fit::train();
    assert_eq!(model.metrics, receipt["metrics"]);
    let before = &model.metrics["initial_held_out"];
    let after = &model.metrics["held_out"];
    assert_eq!(after["rows"], 96);
    let error = after["control_mae_bytes"].as_f64().unwrap();
    assert!(error < 24. && error < before["control_mae_bytes"].as_f64().unwrap());
    assert!(after["head_accuracy"].as_f64().unwrap() > 0.8);
}

#[test]
fn same_seed_responds_to_the_observed_route_and_voluntary_interest() {
    let mut rise = 0;
    let mut span = 0;
    let mut link = 0;
    let mut objective = 0;
    for seed in 0..32 {
        let plan = |signals| propose(seed, 1, signals, &[], 0).0;
        let control = |signals, i: usize| i32::from(plan(signals).design.shape.unwrap()[i]);
        rise += control([1., 0.5, 0., 0., 0., 0.], 3) - control([0., 0.5, 0., 0., 0., 0.], 3);
        span += control([0.5, 1., 0., 0., 0., 0.], 0) - control([0.5, 0., 0., 0., 0., 0.], 0);
        link += control([0.5, 0.5, 1., 0., 0., 1.], 6) - control(NEUTRAL, 6);
        let deck = plan([0.5, 0.5, 0., 0., 1., 0.]);
        let yard = plan([0.5, 0.5, 0., 1., 0., 0.]);
        objective += i32::from(deck.objective == Zone::Deck && yard.objective == Zone::Yard);
    }
    assert!(rise > 32 * 60 && span > 32 * 45 && link > 32 * 45);
    assert!(objective >= 24);
}

#[test]
fn retries_are_stable_and_only_committed_history_changes_the_next_draw() {
    let request = |history: &[Design], attempt| propose(42, 2, NEUTRAL, history, attempt);
    let first = request(&[], 0);
    let retries: BTreeSet<_> = (0..4)
        .map(|i| request(&[], i).0.design.shape.unwrap())
        .collect();
    assert_eq!(retries.len(), 4);
    assert_eq!(first, request(&[], 0));
    let history = [first.0.design];
    let next = request(&history, 0);
    assert_ne!(first.0.design, next.0.design);
    assert_eq!(next, request(&history, 0));
    assert!(next.1["nearest_separation"].as_f64().unwrap() > 0.2);
    assert_eq!(
        serde_json::from_value::<Plan>(json!(next.0)).unwrap(),
        next.0
    );
}

#[test]
fn different_seeds_reach_distinct_layouts_and_objectives_without_a_slot_schedule() {
    let mut shapes = BTreeSet::new();
    let mut roofs = BTreeSet::new();
    let mut links = BTreeSet::new();
    let mut sequences = Vec::new();
    for seed in 0..64 {
        let (p, _) = propose(seed, 1, NEUTRAL, &[], 0);
        let x = p.design.shape.unwrap();
        shapes.insert(x);
        roofs.insert((x[7] / 85).min(2));
        links.insert(x[6] >= 128);
        if !sequences.contains(&p.sequence) {
            sequences.push(p.sequence);
        }
    }
    assert_eq!(shapes.len(), 64);
    assert_eq!(roofs.len(), 3);
    assert_eq!(links.len(), 2);
    assert!(sequences.len() >= 2);
}
