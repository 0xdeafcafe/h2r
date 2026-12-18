use super::*;
use std::collections::BTreeSet;

const NEUTRAL: [f32; 6] = [0.5, 0.5, 0., 0., 0., 0.];

#[test]
fn coastal_cut_selects_two_different_biomes_without_changing_the_pier_route() {
    let mut scores = [0.; 22];
    scores[9] = 1.;
    for (cut, biome) in [(-0.4, Environment::Seafront), (0.4, Environment::Island)] {
        scores[5] = cut;
        let design = decode(&scores, 1, None).design;
        assert_eq!(design.kind, Kind::Shore);
        assert_eq!(design.environment, Some(biome));
        assert!(decode(&scores, 0, None).design.environment.is_none());
    }
}

#[test]
fn an_island_follows_only_a_seafront_and_a_run_raises_at_most_one() {
    let mut scores = [0.; 22];
    scores[9] = 1.;
    scores[5] = 0.4;
    let island = decode(&scores, 2, None).design;
    assert_eq!(island.environment, Some(Environment::Island));
    let leg = |environment| Design {
        environment: Some(environment),
        shape: Some([128; 8]),
        ..Design::default()
    };
    let (seafront, gorge) = (leg(Environment::Seafront), leg(Environment::Gorge));
    let routed = |history: &[Design], slot| {
        let mut d = island;
        follow_route(&mut d, &scores, slot, history);
        d
    };
    assert_eq!(routed(&[seafront], 2), island);
    // Without a seafront before it, the island cut becomes a seafront.
    for history in [&[gorge][..], &[leg(Environment::Ridge)][..], &[opening(7, 0).0][..]] {
        let d = routed(history, history.len() as u32 + 1);
        assert_eq!(d.environment, Some(Environment::Seafront));
        assert_eq!((d.shape, d.kind), (island.shape, island.kind));
    }
    // A second island is refused, and so is a second seafront in a row:
    // the next strongest head decides.
    let d = routed(&[island, seafront], 3);
    assert_eq!((d.environment, d.kind), (Some(Environment::Gorge), Kind::Freight));
    assert_eq!(d.shape, island.shape);

    let mut raised = 0;
    for seed in 0..48 {
        let mut history = vec![opening(seed, 0).0];
        for slot in 1..=MAX_INDEX {
            let signals = [0.5, 1., 0., 0., 0., 0.];
            let (plan, _) = propose(seed, slot, signals, &history, 0);
            history.push(plan.design);
        }
        let islands = history
            .iter()
            .filter(|d| d.environment == Some(Environment::Island))
            .count();
        assert!(islands <= 1, "seed {seed}: {islands} islands");
        raised += islands;
    }
    assert!(raised > 0);
}

#[test]
fn the_last_leg_differs_from_the_first_in_environment_or_template() {
    let ridge = Design {
        environment: Some(Environment::Ridge),
        kind: Kind::Landing,
        shape: Some([128; 8]),
        ..Design::default()
    };
    let gorge = Design {
        environment: Some(Environment::Gorge),
        kind: Kind::Freight,
        ..ridge
    };
    let history = [ridge, gorge, Design { environment: Some(Environment::Seafront), ..ridge }];
    assert!(!route_allows(&ridge, MAX_INDEX, &history));
    let wide = Design { scale: Scale::Wide, ..ridge };
    let switchback = Design { approach: Approach::Switchback, ..ridge };
    assert!(route_allows(&wide, MAX_INDEX, &history));
    assert!(route_allows(&switchback, MAX_INDEX, &history));
    assert!(route_allows(&gorge, MAX_INDEX, &history));
    // Only the first and last legs are compared.
    assert!(route_allows(&ridge, 3, &history[..2]));
    let mut scores = [0.; 22];
    scores[10] = 1.;
    let mut d = decode(&scores, MAX_INDEX, None).design;
    assert_eq!(template(&d), template(&ridge));
    follow_route(&mut d, &scores, MAX_INDEX, &history);
    assert_ne!(d.environment, Some(Environment::Ridge));
    assert!(route_allows(&d, MAX_INDEX, &history));
}

#[test]
fn sustained_travel_still_allows_changes_of_scale() {
    for (signals, preferred) in [
        ([1., 1., 0., 0., 0., 0.], Scale::Wide),
        ([0., 0., 1., 0., 0., 0.], Scale::Compact),
    ] {
        let mut varied = 0;
        for seed in 0..32 {
            let mut history = vec![opening(seed, 0).0];
            let mut task = None;
            for slot in 1..=MAX_INDEX {
                let (plan, _) = propose_with_menu(seed, slot, signals, &history, 0, MenuOptions::default(), task);
                if slot == 1 {
                    assert_eq!(plan.design.scale, preferred);
                    history.clear();
                }
                history.push(plan.design);
                task = Some(plan.sequence);
            }
            varied += usize::from(history.iter().any(|d| d.scale != preferred));
        }
        assert!(varied >= 24, "{preferred:?}: {varied} varied journeys");
    }
}

#[test]
fn menu_constrains_candidates_before_ranking_and_preserves_the_terminal() {
    for bits in 0u32..12 {
        let menu = MenuOptions::try_from(bits).unwrap();
        let mut history = Vec::new();
        for slot in 1..=MAX_INDEX {
            let (plan, receipt) = propose_with_menu(42, slot, NEUTRAL, &history, 0, menu, None);
            let scores: Output = serde_json::from_value(receipt["head_scores"].clone()).unwrap();
            let raw = decode(&scores, slot, receipt["cover_prior"].as_f64());
            let mut expected = raw.clone();
            if bits & 3 != 0 {
                expected.sequence = SEQUENCES[((bits & 3) - 1) as usize];
            }
            if slot < MAX_INDEX {
                match bits >> 2 {
                    1 => {
                        expected.design.exit = Exit::Tunnel;
                        expected.design.section = Some(section(&scores));
                    }
                    2 => {
                        expected.design.exit = Exit::Pass;
                        expected.design.section = None;
                    }
                    _ => {}
                }
            }
            follow_route(&mut expected.design, &scores, slot, &history);
            let island = coast(&expected.design, slot, &history).map(|design| Plan {
                design,
                ..expected.clone()
            });
            assert!(
                plan == expected || Some(&plan) == island.as_ref(),
                "bits {bits}, slot {slot}: {plan:?} vs {expected:?}"
            );
            if bits == 0 {
                assert_eq!(
                    propose(42, slot, NEUTRAL, &history, 0),
                    (plan.clone(), receipt.clone())
                );
            }
            let (repeats, _) = novelty(&plan.design, &history, slot);
            assert_eq!(receipt["layout_repeats"], repeats);
            history.push(plan.design);
        }
    }
    for invalid in [12, 13, 14, 15, 16, u32::MAX] {
        assert!(MenuOptions::try_from(invalid).is_err());
    }
}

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
        link += control([0.5, 0.5, 1., 1., 0., 1.], 6) - control(NEUTRAL, 6);
        let deck = plan([0.5, 0.5, 1., 0., 1., 0.]);
        let yard = plan([0.5, 0.5, 1., 1., 0., 0.]);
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
    assert_eq!(next.1["layout_repeats"], 0);
    assert_ne!(layout(&first.0.design, 2), layout(&next.0.design, 2));
    assert_eq!(
        serde_json::from_value::<Plan>(json!(next.0)).unwrap(),
        next.0
    );
}

#[test]
fn a_new_physical_combination_beats_a_distant_reskin() {
    let old = Design {
        shape: Some([0, 0, 0, 0, 0, 0, 127, 84]),
        ..Design::default()
    };
    let reskin = Design {
        kind: Kind::Shore,
        side: Side::South,
        ..old
    };
    assert_eq!(novelty(&reskin, &[old], 2), (1, Some(0.)));
    let far = Design {
        shape: Some([255, 255, 255, 255, 255, 255, 0, 0]),
        ..reskin
    };
    let repeated = novelty(&far, &[old], 2);
    assert_eq!(repeated.0, 1);
    let pass = Design {
        exit: Exit::Pass,
        ..old
    };
    for different in [
        pass,
        Design {
            approach: Approach::Switchback,
            ..old
        },
        Design {
            shape: Some([0, 0, 0, 0, 0, 0, 128, 84]),
            ..old
        },
        Design {
            shape: Some([0, 0, 0, 0, 0, 0, 127, 85]),
            ..old
        },
    ] {
        let fresh = novelty(&different, &[old], 2);
        assert_eq!(fresh.0, 0);
        assert!(prefer(&fresh, &repeated).is_gt());
        assert_eq!(novelty(&old, &[old, different], 3).0, 1);
    }
    assert_eq!(novelty(&pass, &[old], MAX_INDEX).0, 1);
}

#[test]
fn repeated_inputs_vary_physical_layouts_and_allow_consecutive_open_forks() {
    let mut consecutive_open = false;
    for signals in [NEUTRAL, [0., 1., 0., 0., 0., 0.], [1., 0., 1., 0., 1., 1.]] {
        for seed in 0..32 {
            let mut history: Vec<Design> = Vec::new();
            for slot in 1..=MAX_INDEX {
                let (plan, receipt) = propose(seed, slot, signals, &history, 0);
                let d = plan.design;
                let (count, _) = novelty(&d, &history, slot);
                assert_eq!(receipt["layout_repeats"], count);
                if let Some(last) = history.last() {
                    consecutive_open |= last.shape.unwrap()[7] < 85 && d.shape.unwrap()[7] < 85;
                }
                history.push(d);
            }
            // Conservatively ignore exits for this whole-journey comparison.
            let first = layout(&history[0], MAX_INDEX);
            assert!(
                history.iter().any(|d| layout(d, MAX_INDEX) != first),
                "seed {seed}, signals {signals:?}, history {history:?}"
            );
        }
    }
    assert!(consecutive_open);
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

#[test]
fn tunnel_outputs_follow_the_player_and_committed_sections() {
    let model = fit::train();
    let mae = |key: &str| model.metrics[key]["section_mae_bytes"].as_f64().unwrap();
    assert!(mae("held_out") < 24. && mae("held_out") < mae("initial_held_out"));
    let mut deltas = [0i32; 3];
    let mut history_effect = [0i32; 3];
    let mut variations = BTreeSet::new();
    for seed in 0..96 {
        let predict = |signals, history: &[Design]| {
            let mut x = context(signals, history);
            vary(&mut x, &mut Stream(seed << 32));
            section(&model.predict(&x))
        };
        let observed = predict([1., 0., 1., 0., 1., 1.], &[]);
        let drive = predict([0., 1., 0., 1., 0., 0.], &[]);
        let history = |value| {
            predict(
                NEUTRAL,
                &[Design {
                    section: Some([value; 3]),
                    ..Design::default()
                }],
            )
        };
        let low = history(0);
        let high = history(255);
        for i in 0..3 {
            deltas[i] += i32::from(observed[i]) - i32::from(drive[i]);
            history_effect[i] += i32::from(low[i]) - i32::from(high[i]);
        }
        let (p, r) = propose(seed as u32, 1, NEUTRAL, &[], 0);
        assert_eq!(p.design.section.is_some(), p.design.exit == Exit::Tunnel);
        assert_eq!(r["section"], json!(p.design.section));
        if let Some(section) = p.design.section {
            variations.insert(section);
        }
        assert!(
            propose(seed as u32, MAX_INDEX, NEUTRAL, &[], 0)
                .0
                .design
                .section
                .is_none()
        );
    }
    assert!(variations.len() > 8);
    assert!(deltas.iter().all(|&d| d > 96 * 10), "{deltas:?}");
    assert!(
        history_effect.iter().all(|&d| d > 96 * 15),
        "{history_effect:?}"
    );
}

#[test]
fn same_seed_changes_the_built_section_even_when_both_routes_choose_a_tunnel() {
    let mut matched = 0;
    let mut stronger_projection = 0;
    let mut moved_skylight = 0;
    for seed in 0..256 {
        let tunnel = |signals| propose(seed, 1, signals, &[], 0).0.design.section;
        if let (Some(drive), Some(walk)) = (
            tunnel([0.5, 1., 0., 0., 0., 0.]),
            tunnel([1., 0., 1., 0., 1., 1.]),
        ) {
            matched += 1;
            stronger_projection += i32::from(walk[0] > drive[0]);
            moved_skylight += i32::from((walk[1] / 85).min(2) != (drive[1] / 85).min(2));
        }
    }
    assert!(matched >= 20 && stronger_projection * 2 > matched && moved_skylight >= 5);
}

#[test]
fn local_cover_matches_go_and_only_tips_close_exit_decisions() {
    // scripts/incursion/space/local: net.predict(observe(...).x)
    for (rays, expected) in [
        ([7.4, 7.4], 0.32871961307110376),
        ([1.25, 9.5], 0.6222426271946638),
        ([34., 2.], 0.44728821703594696),
    ] {
        assert!((local_cover(rays) - expected).abs() < 1e-12);
    }
    let prior = Some(local_cover([7.4, 7.4]));
    let mut scores = [0.; 22];
    for raw in [-0.9, 0.9] {
        scores[14] = raw;
        assert_eq!(decode(&scores, 1, prior), decode(&scores, 1, None));
    }
    scores[14] = 0.02;
    let tunnel = decode(&scores, 1, None);
    let pass = decode(&scores, 1, prior);
    assert_eq!(tunnel.design.exit, Exit::Tunnel);
    assert!(tunnel.design.section.is_some());
    assert_eq!(pass.design.exit, Exit::Pass);
    assert!(pass.design.section.is_none());
    assert_eq!(tunnel.design.shape, pass.design.shape);
}

#[test]
fn proposal_exposes_the_raw_and_effective_exit_scores() {
    let (terminal, receipt) = propose(12, MAX_INDEX, NEUTRAL, &[], 0);
    assert!(receipt["cover_prior"].is_null());
    assert_eq!(receipt["effective_exit_logit"], receipt["head_scores"][14]);
    assert!(terminal.design.section.is_none());
    let mut changed = 0;
    for seed in 0..256 {
        let (plan, r) = propose(seed, 1, NEUTRAL, &[], 0);
        let raw = r["head_scores"][14].as_f64().unwrap();
        let p = r["cover_prior"].as_f64().unwrap();
        let effective = r["effective_exit_logit"].as_f64().unwrap();
        assert!((effective - raw - 0.2 * (p - 0.5)).abs() < 1e-6);
        assert_eq!(plan.design.exit == Exit::Tunnel, effective > 0.);
        changed += usize::from((raw > 0.) != (effective > 0.));
    }
    assert!(changed > 0 && changed < 256);
}

#[test]
fn contrast_rewards_a_change_of_scale_and_respects_forced_tasks() {
    let compact = Design::default();
    let wide = Design {
        scale: Scale::Wide,
        ..compact
    };
    assert_eq!(contrast(&wide, &[]), 0.);
    assert_eq!(contrast(&compact, &[compact]), 0.);
    assert!(contrast(&wide, &[compact]) > 0.);
    assert!(contrast(&wide, &[compact, compact]) > contrast(&wide, &[compact]));
    let menu = MenuOptions::try_from(2).unwrap();
    let (plan, receipt) =
        propose_with_menu(42, 2, NEUTRAL, &[wide], 0, menu, Some(Sequence::Relay));
    assert_eq!(plan.sequence, Sequence::Relay);
    assert_eq!(receipt["previous_task"], "relay");
}

#[test]
fn passage_ranking_responds_to_the_previous_exit_and_mode_of_travel() {
    let throat = Design {
        scale: Scale::Wide,
        shape: Some([128; 8]),
        section: Some([255, 255, 0]),
        ..Design::default()
    };
    let roomy = Design {
        section: Some([0, 0, 255]),
        ..throat
    };
    let open = Design {
        section: None,
        exit: Exit::Pass,
        ..roomy
    };
    let small = Design {
        scale: Scale::Compact,
        ..open
    };
    let drive = [0.5, 1., 0., 0., 0., 0.];
    let explore = [0.5, 0., 1., 0., 0., 1.];
    let score = |design, signals| passage_response(&design, &[open], signals);
    assert!(score(roomy, drive) > score(throat, drive));
    assert!(score(roomy, explore) < score(throat, explore));
    assert!(score(small, NEUTRAL) > score(open, NEUTRAL));
    assert!(
        passage_response(&open, &[throat], NEUTRAL) > passage_response(&small, &[throat], NEUTRAL)
    );
    assert_eq!(passage_response(&throat, &[], explore), 0.);
}

#[test]
fn stores_response_tracks_the_opening_travel_and_last_built_aisle() {
    let aisle = |timing| {
        let mut shape = [128; 8];
        shape[2] = timing;
        Design {
            shape: Some(shape),
            scale: Scale::Compact,
            exit: Exit::Tunnel,
            ..Design::default()
        }
    };
    let early = aisle(32);
    let late = aisle(224);
    let open = Design {
        scale: Scale::Wide,
        ..early
    };
    let first = |d, start, travel| stores_response(&d, 1, &[start], travel);
    assert!(first(early, open, NEUTRAL) > first(late, open, NEUTRAL));
    assert!(first(early, early, NEUTRAL) < first(late, early, NEUTRAL));
    for opening in [early, open] {
        let drive = [0.5, 1., 0., 0., 0., 0.];
        let walk = [0.5, 0., 0., 0., 0., 0.];
        assert!(first(early, opening, walk) > first(late, opening, walk));
        assert!(first(early, opening, drive) < first(late, opening, drive));
    }
    let next = |signals| stores_response(&late, 3, &[late, early], signals);
    assert!(next(NEUTRAL) > stores_response(&early, 3, &[late, early], NEUTRAL));
    assert!(next([0.5, 0.5, 1., 0., 0., 0.]) > next(NEUTRAL));
    assert!(next([0.5, 0.5, 0., 0., 0., 1.]) > next(NEUTRAL));
    assert_eq!(stores_response(&early, 1, &[], NEUTRAL), 0.);
    assert_eq!(first(early, Design::default(), NEUTRAL), 0.);
}

#[test]
fn responsive_stores_use_the_winning_neural_draw_at_every_destination() {
    let mut timings = BTreeSet::new();
    for seed in 0..32 {
        let mut history = vec![opening(seed, 0).0];
        let mut task = None;
        for slot in 1..=MAX_INDEX {
            let signals = match slot {
                1 => NEUTRAL,
                2 => [0.5, 1., 0., 0., 0., 0.],
                _ => [0.5, 0., 1., 0., 0., 1.],
            };
            let (plan, report) = propose_with_menu(
                seed,
                slot,
                signals,
                &history,
                0,
                MenuOptions::default(),
                task,
            );
            let scores: Output = serde_json::from_value(report["head_scores"].clone()).unwrap();
            assert_eq!(plan.design.shape, Some(shape(&scores)));
            let response = stores_response(&plan.design, slot, &history, signals);
            assert_eq!(report["stores_response"], json!(response));
            let expected = affinity(&plan, signals)
                + passage_response(&plan.design, &history, signals)
                + response;
            assert_eq!(report["affinity"], json!(expected));
            if slot == 1 {
                timings.insert(shape(&scores)[2]);
                history.clear();
            }
            history.push(plan.design);
            task = Some(plan.sequence);
        }
    }
    assert!(timings.len() > 8, "first-site timings: {timings:?}");
}

#[test]
fn route_preferences_distinguish_the_walk_from_the_roof() {
    let mut plan = Plan::default();
    plan.design.shape = Some([128; 8]);
    let mut rank = |env, signals| {
        plan.design.environment = Some(env);
        affinity(&plan, signals)
    };
    use Environment::*;
    let driving = [0.5, 1., 0., 0., 0., 0.];
    let walking = [0.5, 0., 1., 0., 0., 1.];
    let valley = [0., 0.5, 0., 0., 0., 0.];
    assert!(rank(Island, driving) > rank(Ridge, driving));
    assert!(rank(Ridge, walking) > rank(Gorge, walking));
    assert!(rank(Gorge, valley) > rank(Island, valley));
    let recent = plan.design;
    let mut next = recent;
    next.shape = Some([0; 8]);
    assert!(repeated_environment(&next, &[recent]) > 0.);
    next.environment = Some(Gorge);
    assert_eq!(repeated_environment(&next, &[recent]), 0.);
}

// Compose 500 seeds the way `compose` does (the opening stands in for
// history only before the first leg) with varied play, then check the
// route rules leg by leg, independently of `route_allows`, and keep the
// spread of environments per leg from collapsing.
#[test]
fn five_hundred_routes_keep_the_rules_and_their_variety() {
    use Environment::*;
    const ENVS: [Environment; 4] = [Gorge, Island, Seafront, Ridge];
    let mut table = [[0usize; 4]; MAX_INDEX as usize];
    for seed in 0..500u32 {
        let mut rng = Stream(u64::from(seed).wrapping_mul(0x2545f4914f6cdd1d));
        let mut unit = || (rng.signed() + 1.) / 2.;
        let start = opening(seed, 0).0;
        let mut history: Vec<Design> = Vec::new();
        let mut task = None;
        for slot in 1..=MAX_INDEX {
            let bit = |u: f32| if u >= 0.5 { 1. } else { 0. };
            let signals = [unit(), unit(), unit(), bit(unit()), bit(unit()), bit(unit())];
            let context = if history.is_empty() { std::slice::from_ref(&start) } else { &history };
            let (plan, _) = propose_with_menu(seed, slot, signals, context, 0, MenuOptions::default(), task);
            history.push(plan.design);
            task = Some(plan.sequence);
        }
        let envs: Vec<_> = history
            .iter()
            .map(|d| d.environment.unwrap_or_else(|| panic!("seed {seed}: leg without environment")))
            .collect();
        let why = format!("seed {seed}: {envs:?}");
        for (i, env) in envs.iter().enumerate() {
            table[i][ENVS.iter().position(|e| e == env).unwrap()] += 1;
            if i > 0 {
                assert_ne!(envs[i - 1], *env, "{why}: repeated environment");
            }
            if *env == Island {
                assert!(i > 0 && envs[i - 1] == Seafront, "{why}: island not after a seafront");
            }
        }
        assert!(envs.iter().filter(|e| **e == Island).count() <= 1, "{why}: two islands");
        let (first, last) = (history[0], history[MAX_INDEX as usize - 1]);
        assert!(
            first.environment != last.environment
                || (first.approach, first.scale) != (last.approach, last.scale),
            "{why}: legs 1 and 4 share environment and template"
        );
    }
    eprintln!("environments per leg (gorge, island, seafront, ridge): {table:?}");
    for (leg, row) in table.iter().enumerate() {
        assert_eq!(row.iter().sum::<usize>(), 500);
        for (env, &n) in ENVS.iter().zip(row) {
            if *env == Island && leg == 0 {
                assert_eq!(n, 0, "an island at leg 1");
                continue;
            }
            // Floors and a ceiling well inside the spread on 2026-12-18:
            // [[174, 0, 145, 181], [116, 26, 149, 209], [155, 50, 184, 111],
            // [111, 103, 93, 193]].
            let floor = if *env == Island { 15 } else { 75 };
            assert!(n >= floor, "leg {}: {env:?} {n}/500 of {row:?}", leg + 1);
            assert!(n <= 260, "leg {}: {env:?} {n}/500 of {row:?}", leg + 1);
        }
    }
    let islands: usize = table.iter().map(|row| row[1]).sum();
    assert!(islands >= 100, "{islands} islands in 500 runs");
}

#[test]
fn a_forced_island_or_causeway_follows_a_forced_seafront_for_every_seed() {
    use crate::director::live::creative::{ATTEMPTS, Counts, fallbacks, opening};
    use crate::director::live::place::Place;
    fn build(seed: u32, slot: u32, history: &[Design], previous: &Place, counts: Counts, menu: MenuOptions) -> (Plan, Place, Counts) {
        (0..ATTEMPTS)
            .find_map(|attempt| {
                let (plan, _) = propose_with_menu(seed, slot, NEUTRAL, history, attempt, menu, None);
                let (place, total) = counts.checked(previous, slot, &plan).ok()?;
                Some((plan, place, total))
            })
            .unwrap_or_else(|| panic!("seed {seed} rejected every forced slot {slot}"))
    }
    for causeway in [false, true] {
        let menu = MenuOptions::default().with_forced_coast(!causeway, causeway);
        for seed in [0, 1, 7, 42, 1234, 0xdead_beef] {
            let (start, opening_design) = opening(seed).unwrap();
            let counts = Counts::default().including(&start).unwrap();
            let (first, shore, counts) = build(seed, 1, &[opening_design], &start, counts, menu);
            assert_eq!(first.design.environment, Some(Environment::Seafront), "{seed}");
            assert!(first.design.shape.unwrap()[5] < 128);
            let history = [first.design];
            let (second, island, _) = build(seed, 2, &history, &shore, counts, menu);
            assert_eq!(second.design.environment, Some(Environment::Island), "{seed}");
            assert_eq!(second.design.shape.unwrap()[1] & 64 != 0, causeway, "{seed}");
            assert!(route_allows(&second.design, 2, &history));
            let via = &island.report["checks"]["sea_drive"]["via"];
            assert_eq!(via == "causeway", causeway, "{seed}: {via}");
        }
    }
    let forced = MenuOptions::default().with_forced_coast(true, false);
    // A destination 1 fallback still keeps the island slot valid.
    let ladder = fallbacks(1, &[], forced);
    assert_eq!(ladder[0].design.environment, Some(Environment::Seafront));
    let mut island = Plan::default().design;
    forced.force_coast(2, &mut island, &[ladder[0].design]);
    assert_eq!(island.environment, Some(Environment::Island));
    // Never against the rules: no island after a gorge, nothing past slot 2.
    let gorge = Design { environment: Some(Environment::Gorge), ..Plan::default().design };
    let mut design = gorge;
    forced.force_coast(2, &mut design, &[gorge]);
    assert_eq!(design, gorge);
    forced.force_coast(3, &mut design, &[island]);
    assert_eq!(design, gorge);
}
