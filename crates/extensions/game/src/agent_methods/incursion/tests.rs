use super::*;

fn plan() -> Plan {
    let p = json!({"action":"start","epoch":5,"index":1,"yard":[3,4,1],"deck":[6,9,5],
        "exit":[24,4,1],"arrivals":[[0,0,1],[4,0,1]],"squad_size":2,
        "target":"yard","objective":"deck","to_deck":[[3,4,1],[6,9,5]]});
    let Request::Start(p) = serde_json::from_value(p).unwrap() else {
        panic!("wrong request")
    };
    p
}

#[test]
fn bounded_start_forbids_overlaps_and_client_authored_progress() {
    let mut p = plan();
    p.check().unwrap();
    p.squad_size = 5;
    assert!(p.check().is_err());
    p.squad_size = 2;
    p.arrivals[1] = p.arrivals[0];
    assert!(p.check().is_err());
    assert!(
        serde_json::from_value::<Request>(json!({
            "action":"redirect","epoch":5,"index":1,"target":"deck","objective_complete":true
        }))
        .is_err()
    );
}

#[test]
fn only_a_continuous_hold_counts_and_success_survives_a_death() {
    let mut e = Encounter::new(plan(), 1, 1);
    let deck = e.plan.deck;
    assert!(!e.progress(Some([deck[0], deck[1], 1.])));
    assert_eq!(e.held, 0);
    for _ in 1..HOLD {
        assert!(!e.progress(Some(deck)))
    }
    assert!(!e.progress(None));
    assert_eq!(e.held, 0);
    for _ in 1..HOLD {
        assert!(!e.progress(Some(deck)))
    }
    assert!(e.progress(Some(deck)));
    assert!(!e.progress(None));
    assert!(e.complete());
    assert!(!e.progress(Some(deck)));
    assert_eq!(e.view()["reward"], "exit");
}

#[test]
fn a_redirect_reverses_the_ramp_without_revisiting_the_far_end() {
    let mut p = plan();
    let middle = [3., 8., 3.];
    p.to_deck = vec![p.yard, middle, p.deck];
    let here = [3.2, 7.9, 3.];
    assert_eq!(p.approach(here), VecDeque::from([middle, p.yard]));
    p.target = Zone::Deck;
    assert_eq!(p.approach(here), VecDeque::from([middle, p.deck]));
    p.to_deck.resize(25, middle);
    assert!(p.check().is_err());
}

#[test]
fn withdrawal_leaves_a_real_objective_to_capture() {
    let mut e = Encounter::new(plan(), 1, 1);
    e.arrival_error = Some("no squad seat".into());
    assert_eq!(e.view()["phase"], "cleared");
    assert_eq!(e.view()["objective_complete"], false);
    assert_eq!(e.view()["alive"], 0);
    for _ in 0..HOLD {
        e.progress(Some(e.plan.deck));
    }
    assert_eq!(e.view()["objective_complete"], true);
}
