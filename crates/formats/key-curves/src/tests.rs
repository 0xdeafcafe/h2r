use super::*;

/// The worst gap between two curves over a stretch of time, and where.
fn apart<V: Value>(a: &Curve<V>, b: &Curve<V>, from: f64, to: f64) -> (f64, f64) {
    let mut worst = (0.0, from);
    for i in 0..=400 {
        let t = from + (to - from) * f64::from(i) / 400.0;
        let (x, y) = (a.at(t), b.at(t));
        for p in 0..V::PARTS {
            let gap = (x.part(p) - y.part(p)).abs();
            if gap > worst.0 {
                worst = (gap, t);
            }
        }
    }
    worst
}

fn near(what: &str, got: f64, want: f64, limit: f64) {
    let off = (got - want).abs();
    assert!(
        off <= limit,
        "{what}: got {got}, want {want}, off by {off}, limit {limit}"
    );
}

fn two(ease: Ease) -> Curve<f64> {
    Curve::new(vec![Key::eased(10.0, 2.0, ease), Key::new(20.0, 6.0)]).unwrap()
}

/// Two parts over four keys, with a peak, a level stretch and uneven times.
fn hills(ease: Ease) -> Curve<[f64; 2]> {
    let key = |at, x, y| Key::eased(at, [x, y], ease);
    Curve::new(vec![
        key(0.0, 0.0, 5.0),
        key(10.0, 4.0, 5.0),
        key(25.0, 1.0, -3.0),
        key(30.0, 2.0, -8.0),
    ])
    .unwrap()
}

#[test]
fn each_ease_has_its_own_formula() {
    // A quarter of the way from 2 to 6.
    for (ease, part) in [
        (Ease::Step, 0.0),
        (Ease::Linear, 0.25),
        (Ease::Smooth, 0.25),
        (Ease::EaseIn, 0.0625),
        (Ease::EaseOut, 0.4375),
        (Ease::EaseInOut, 0.15625),
        (Ease::Free, 0.25),
    ] {
        near(ease.name(), two(ease).at(12.5), 2.0 + 4.0 * part, 1e-12);
        near("as a fade", ease.of(0.25), part, 0.0);
    }
}

#[test]
fn a_key_gives_its_own_value_exactly() {
    for ease in Ease::ALL {
        let mut c = hills(ease);
        for key in c.keys().to_vec() {
            assert_eq!(c.at(key.at), key.value, "{ease:?} at {}", key.at);
        }
        c.insert(13.7).unwrap();
        for key in c.keys().to_vec() {
            assert_eq!(c.at(key.at), key.value, "{ease:?} split, at {}", key.at);
        }
    }
}

#[test]
fn a_value_that_stays_the_same_never_wavers() {
    for ease in Ease::ALL {
        let c = Curve::new(vec![Key::eased(0.0, 0.1, ease), Key::new(3.0, 0.1)]).unwrap();
        for v in c.sample(0.0, 0.01, 301) {
            assert_eq!(v, 0.1, "{ease:?}");
        }
    }
}

#[test]
fn any_order_gives_the_same_values() {
    for ease in Ease::ALL {
        let c = hills(ease);
        let times: Vec<f64> = (0..500).map(|i| -5.0 + f64::from(i) * 0.081).collect();
        let forward: Vec<_> = times.iter().map(|t| c.at(*t)).collect();
        let mut backward: Vec<_> = times.iter().rev().map(|t| c.at(*t)).collect();
        backward.reverse();
        assert_eq!(forward, backward, "{ease:?}");
    }
}

#[test]
fn smooth_never_passes_a_key() {
    let c = hills(Ease::Smooth);
    for pair in c.keys().windows(2) {
        for i in 0..=200 {
            let t = pair[0].at + (pair[1].at - pair[0].at) * f64::from(i) / 200.0;
            for p in 0..2 {
                let (a, b) = (pair[0].value[p], pair[1].value[p]);
                let v = c.at(t)[p];
                assert!(
                    v >= a.min(b) - 1e-12 && v <= a.max(b) + 1e-12,
                    "part {p} at {t} is {v}, outside {a} to {b}"
                );
            }
        }
    }
}

#[test]
fn smooth_keeps_its_speed_through_a_key() {
    let c = Curve::new(vec![
        Key::eased(0.0, 0.0, Ease::Smooth),
        Key::eased(10.0, 10.0, Ease::Smooth),
        Key::eased(30.0, 90.0, Ease::Smooth),
    ])
    .unwrap();
    // Slopes 1 and 4 over 10 and 20: weights 50 and 40.
    let want = 90.0 / (50.0 / 1.0 + 40.0 / 4.0);
    near("leaving", c.slope(10.0), want, 1e-12);
    near("arriving", c.slope(10.0 - 1e-7), want, 1e-5);
}

#[test]
fn a_step_ends_a_smooth_run() {
    let c = Curve::new(vec![
        Key::eased(0.0, 0.0, Ease::Smooth),
        Key::eased(10.0, 10.0, Ease::Step),
        Key::new(20.0, -500.0),
    ])
    .unwrap();
    near("before the step", c.at(5.0), 5.0, 1e-12);
    assert_eq!(c.at(19.999), 10.0);
    assert_eq!(c.at(20.0), -500.0);
}

#[test]
fn handles_follow_the_css_ease_curve() {
    // cubic-bezier(0.25, 0.1, 0.25, 1), halfway in time.
    let mut from = Key::eased(0.0, 0.0, Ease::Free);
    from.after = Some(Handle {
        at: 0.25,
        value: 0.1,
    });
    let mut to = Key::new(1.0, 1.0);
    to.before = Some(Handle {
        at: -0.75,
        value: 0.0,
    });
    let c = Curve::new(vec![from, to]).unwrap();
    near("css ease", c.at(0.5), 0.802_403_387_584_857, 1e-12);
}

#[test]
fn handles_at_the_far_ends_still_solve() {
    let mut from = Key::eased(0.0, 0.0, Ease::Free);
    from.after = Some(Handle {
        at: 1.0,
        value: 0.0,
    });
    let mut to = Key::new(1.0, 1.0);
    to.before = Some(Handle {
        at: -1.0,
        value: 0.0,
    });
    let c = Curve::new(vec![from, to]).unwrap();
    near("the middle", c.at(0.5), 0.5, 1e-9);
    let values: Vec<f64> = c.sample(0.0, 0.001, 1001).collect();
    for (i, pair) in values.windows(2).enumerate() {
        assert!(
            pair[1] >= pair[0],
            "goes back at sample {i}: {} then {}",
            pair[0],
            pair[1]
        );
    }
}

#[test]
fn a_handle_past_the_next_key_is_shortened() {
    let with = |at, value| {
        let mut from = Key::eased(0.0, 0.0, Ease::Free);
        from.after = Some(Handle { at, value });
        Curve::new(vec![from, Key::new(10.0, 4.0)]).unwrap()
    };
    let (gap, at) = apart(&with(30.0, 6.0), &with(10.0, 2.0), 0.0, 10.0);
    assert!(gap <= 1e-12, "apart by {gap} at {at}, limit 1e-12");
}

#[test]
fn past_the_ends() {
    // From 0 to 5 over 10.
    let with = |beyond| {
        let mut c = Curve::new(vec![Key::new(0.0, 0.0), Key::new(10.0, 5.0)]).unwrap();
        (c.before, c.after) = (beyond, beyond);
        c
    };
    for (beyond, before, after, round) in [
        (Beyond::Hold, 0.0, 5.0, 5.0),
        (Beyond::CarryOn, -1.0, 6.0, 10.0),
        (Beyond::Repeat, 4.0, 1.0, 0.0),
        (Beyond::RepeatAdd, -1.0, 6.0, 10.0),
        (Beyond::PingPong, 1.0, 4.0, 0.0),
    ] {
        let c = with(beyond);
        near(&format!("{beyond:?} before"), c.at(-2.0), before, 1e-12);
        near(&format!("{beyond:?} after"), c.at(12.0), after, 1e-12);
        near(
            &format!("{beyond:?} twice as long"),
            c.at(20.0),
            round,
            1e-12,
        );
        assert_eq!(c.at(10.0), 5.0, "{beyond:?} at the last key");
        for t in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(c.at(t).is_finite(), "{beyond:?} at {t}");
        }
    }
    near(
        "ping pong runs back",
        with(Beyond::PingPong).slope(12.0),
        -0.5,
        1e-12,
    );
    near(
        "hold stands still",
        with(Beyond::Hold).slope(12.0),
        0.0,
        0.0,
    );
}

#[test]
fn slope_matches_the_values() {
    for ease in Ease::ALL {
        let c = hills(ease);
        for t in [1.0, 7.3, 12.0, 24.0, 27.5] {
            let (a, b, s) = (c.at(t - 1e-5), c.at(t + 1e-5), c.slope(t));
            for p in 0..2 {
                near(
                    &format!("{ease:?} at {t}"),
                    s[p],
                    (b[p] - a[p]) / 2e-5,
                    1e-6,
                );
            }
        }
    }
}

#[test]
fn bounds_reach_past_the_keys() {
    let mut from = Key::eased(0.0, 0.0, Ease::Free);
    from.after = Some(Handle {
        at: 1.0,
        value: 1.0,
    });
    let mut to = Key::new(3.0, 0.0);
    to.before = Some(Handle {
        at: -1.0,
        value: 1.0,
    });
    let c = Curve::new(vec![from, to]).unwrap();
    let (low, high) = c.bounds();
    near("low", low, 0.0, 0.0);
    near("high", high, 0.75, 1e-12);
    let (low, high) = hills(Ease::Smooth).bounds();
    for (what, got, want) in [
        ("low x", low[0], 0.0),
        ("low y", low[1], -8.0),
        ("high x", high[0], 4.0),
        ("high y", high[1], 5.0),
    ] {
        near(what, got, want, 1e-12);
    }
}

#[test]
fn inserting_a_key_keeps_the_shape() {
    for ease in Ease::ALL {
        for at in [4.0, 14.0, 29.0] {
            let was = hills(ease);
            let mut c = was.clone();
            let i = c.insert(at).unwrap();
            assert_eq!((c.keys().len(), c.keys()[i].at), (5, at));
            let (gap, t) = apart(&was, &c, -5.0, 35.0);
            assert!(
                gap <= 1e-9,
                "{ease:?} split at {at}: apart by {gap} at {t}, limit 1e-9"
            );
            assert_eq!(c.insert(at), Some(i), "a second time finds the same key");
        }
    }
}

#[test]
fn inserting_outside_the_keys() {
    for beyond in [Beyond::Hold, Beyond::CarryOn] {
        let mut was = hills(Ease::Smooth);
        (was.before, was.after) = (beyond, beyond);
        let mut c = was.clone();
        assert_eq!(c.insert(-4.0), Some(0));
        assert_eq!(c.insert(40.0), Some(5));
        let (gap, t) = apart(&was, &c, -10.0, 50.0);
        assert!(gap <= 1e-9, "{beyond:?}: apart by {gap} at {t}, limit 1e-9");
    }
    let mut c = hills(Ease::Linear);
    c.after = Beyond::Repeat;
    assert_eq!(c.insert(40.0), None);
}

#[test]
fn setting_changes_or_adds_a_key() {
    let mut c = two(Ease::EaseIn);
    assert_eq!(c.set(10.0, 3.0), Ok(0));
    assert_eq!(c.set(15.0, 9.0), Ok(1));
    assert_eq!(c.keys()[1].ease, Ease::EaseIn);
    assert_eq!(c.at(15.0), 9.0);
    assert!(c.set(f64::NAN, 1.0).is_err());
    assert!(c.set(1.0, f64::INFINITY).is_err());
    assert_eq!(c.keys().len(), 3);
}

#[test]
fn the_last_key_stays() {
    let mut c = two(Ease::Linear);
    assert!(c.remove(0));
    assert!(!c.remove(0));
    assert_eq!(c.at(0.0), 6.0);
}

#[test]
fn moved_keys_stop_at_the_ones_that_stay() {
    let mut c = hills(Ease::Linear);
    assert_eq!(c.shift(&[1, 2], 20.0, 1.0), 4.0);
    assert_eq!(
        c.keys().iter().map(|k| k.at).collect::<Vec<_>>(),
        [0.0, 14.0, 29.0, 30.0]
    );
    assert_eq!(c.shift(&[1, 2], -50.0, 1.0), -13.0);
    assert_eq!(c.shift(&[0], 5.0, 1.0), 0.0);
    // Nothing is in the way of all of them.
    assert_eq!(c.shift(&[0, 1, 2, 3], -100.0, 1.0), -100.0);
}

#[test]
fn stretching_spreads_keys_and_handles() {
    let mut c = two(Ease::EaseInOut);
    c.set_ease(0, Ease::Free);
    let was = c.clone();
    assert!(c.stretch(&[0, 1], 10.0, 2.0));
    assert_eq!(c.span(), (10.0, 30.0));
    for t in [11.0, 14.0, 18.5] {
        near("half speed", c.at(10.0 + (t - 10.0) * 2.0), was.at(t), 1e-9);
    }
    let mut c = hills(Ease::Linear);
    let was = c.clone();
    assert!(!c.stretch(&[0, 1], 0.0, 3.0), "would pass the key at 25");
    assert_eq!(c, was);
}

#[test]
fn reversed_twice_is_the_same() {
    for ease in Ease::ALL {
        let was = hills(ease);
        let mut c = was.clone();
        c.reverse();
        if ease != Ease::Step {
            for i in 0..=300 {
                let t = f64::from(i) / 10.0;
                for p in 0..2 {
                    near(
                        &format!("{ease:?} at {t}"),
                        c.at(30.0 - t)[p],
                        was.at(t)[p],
                        1e-9,
                    );
                }
            }
        }
        c.reverse();
        assert_eq!(c, was, "{ease:?}");
    }
}

#[test]
fn copied_keys_land_where_they_are_pasted() {
    let mut c = hills(Ease::EaseOut);
    let copied = c.copy(&[2, 1]);
    assert_eq!(copied.iter().map(|k| k.at).collect::<Vec<_>>(), [0.0, 15.0]);
    assert_eq!(c.paste(&copied, 30.0), Ok(vec![3, 4]));
    assert_eq!(c.keys().len(), 5);
    assert_eq!(c.at(30.0), [4.0, 5.0]);
    assert_eq!(c.at(45.0), [1.0, -3.0]);
    assert!(c.paste(&copied, f64::NAN).is_err());
}

#[test]
fn going_free_keeps_the_shape_and_leaving_drops_the_handles() {
    for ease in [
        Ease::Linear,
        Ease::Smooth,
        Ease::EaseIn,
        Ease::EaseOut,
        Ease::EaseInOut,
    ] {
        let was = hills(ease);
        let mut c = was.clone();
        for i in 0..4 {
            c.set_ease(i, Ease::Free);
        }
        let (gap, t) = apart(&was, &c, 0.0, 30.0);
        assert!(gap <= 1e-9, "{ease:?}: apart by {gap} at {t}, limit 1e-9");
        for i in 0..4 {
            c.set_ease(i, ease);
        }
        assert!(
            c.keys()
                .iter()
                .all(|k| k.before.is_none() && k.after.is_none() && !k.split)
        );
        let (gap, t) = apart(&was, &c, 0.0, 30.0);
        assert!(gap == 0.0, "{ease:?} back again: apart by {gap} at {t}");
    }
}

#[test]
fn handles_stay_in_line_until_split() {
    let mut c = Curve::new(vec![
        Key::eased(0.0, 0.0, Ease::Smooth),
        Key::eased(10.0, 10.0, Ease::Smooth),
        Key::new(20.0, 20.0),
    ])
    .unwrap();
    assert!(c.set_handle(
        1,
        Side::After,
        Handle {
            at: 5.0,
            value: 10.0
        }
    ));
    let before = c.keys()[1].before.unwrap();
    near("the other handle's time", before.at, -10.0 / 3.0, 1e-12);
    near("the other handle's value", before.value, -20.0 / 3.0, 1e-12);

    c.set_split(1, true);
    assert!(c.set_handle(
        1,
        Side::After,
        Handle {
            at: 5.0,
            value: 0.0
        }
    ));
    assert_eq!(c.keys()[1].before, Some(before));
    c.set_split(1, false);
    near("joined again", c.keys()[1].before.unwrap().value, 0.0, 0.0);

    // Nothing before the first key or after the last, and none backwards.
    assert!(!c.set_handle(
        0,
        Side::Before,
        Handle {
            at: -1.0,
            value: 0.0
        }
    ));
    assert!(!c.set_handle(
        2,
        Side::After,
        Handle {
            at: 1.0,
            value: 0.0
        }
    ));
    assert!(c.set_handle(
        0,
        Side::After,
        Handle {
            at: -4.0,
            value: 1.0
        }
    ));
    assert_eq!(c.keys()[0].after.unwrap().at, 0.0);
}

#[test]
fn a_handle_leaves_a_straight_neighbour_straight() {
    let mut c = hills(Ease::Linear);
    assert!(c.set_handle(
        1,
        Side::After,
        Handle {
            at: 5.0,
            value: [3.0, 0.0]
        }
    ));
    assert_eq!(c.keys()[0].ease, Ease::Linear);
    assert_eq!(c.keys()[1].ease, Ease::Free);
    near("halfway up", c.at(5.0)[0], 2.0, 1e-12);
}

#[test]
fn samples_become_few_keys_near_enough() {
    let samples: Vec<[f32; 2]> = (0..2000)
        .map(|i| {
            let x = i as f32 / 1000.0 - 1.0;
            [x * x * x - 0.5 * x, 3.0 * x]
        })
        .collect();
    let c = Curve::from_samples(100.0, 5.0, &samples, [0.01, 0.01]).unwrap();
    assert_eq!(c.span(), (100.0, 100.0 + 5.0 * 1999.0));
    let mut worst = 0.0_f64;
    for (i, want) in samples.iter().enumerate() {
        let got = c.at(100.0 + 5.0 * i as f64);
        for p in 0..2 {
            worst = worst.max((got.part(p) - want.part(p)).abs());
        }
    }
    assert!(worst <= 0.010_001, "worst {worst}, limit 0.010001");
    assert!(c.keys().len() < 40, "{} keys, limit 40", c.keys().len());
}

#[test]
fn few_samples_and_none() {
    let ramp: Vec<f64> = (0..50).map(f64::from).collect();
    assert_eq!(
        Curve::from_samples(0.0, 1.0, &ramp, 0.001)
            .unwrap()
            .keys()
            .len(),
        2
    );
    assert_eq!(
        Curve::from_samples(3.0, 1.0, &[7.0], 0.0).unwrap().span(),
        (3.0, 3.0)
    );
    assert_eq!(
        Curve::<f64>::from_samples(0.0, 1.0, &[], 0.0),
        Err(Problem::Empty)
    );
    assert!(Curve::from_samples(0.0, 0.0, &ramp, 0.0).is_err());
}

#[test]
fn angles_go_the_short_way() {
    assert_eq!(nearest_turn(350.0, 10.0, 360.0), 370.0);
    assert_eq!(nearest_turn(-170.0, 170.0, 360.0), -190.0);
    let mut c = Curve::new(vec![
        Key::new(0.0, [350.0, 1.0]),
        Key::new(1.0, [10.0, 2.0]),
        Key::new(2.0, [200.0, 3.0]),
    ])
    .unwrap();
    c.unwind(0, 360.0);
    let turned: Vec<_> = c.keys().iter().map(|k| k.value).collect();
    assert_eq!(turned, [[350.0, 1.0], [370.0, 2.0], [200.0, 3.0]]);
}

#[test]
fn a_file_reads_and_writes_the_same() {
    let text = concat!(
        r#"{"keys":[{"at":0.0,"value":[1.0,2.0],"ease":"free","after":{"at":3.0,"value":[0.5,0.0]}},"#,
        r#"{"at":10.0,"value":[4.0,2.0],"ease":"ease_in_out","before":{"at":-2.0,"value":[0.0,1.0]},"split":true},"#,
        r#"{"at":20.0,"value":[0.0,0.0]}],"after":"ping_pong"}"#
    );
    let c: Curve<[f32; 2]> = serde_json::from_str(text).unwrap();
    assert_eq!(c.after, Beyond::PingPong);
    assert_eq!(serde_json::to_string(&c).unwrap(), text);
}

#[test]
fn a_bad_file_says_what_is_wrong() {
    for (text, want) in [
        (r#"{"keys":[]}"#, "at least one key"),
        (
            r#"{"keys":[{"at":5,"value":1},{"at":5,"value":2}]}"#,
            "two keys are at 5",
        ),
        (
            r#"{"keys":[{"at":5,"value":1},{"at":4,"value":2}]}"#,
            "after a later key",
        ),
        (
            r#"{"keys":[{"at":5,"value":1,"after":{"at":-1,"value":0}}]}"#,
            "wrong side",
        ),
        (r#"{"keys":[{"at":5,"value":1,"speed":2}]}"#, "speed"),
        (r#"{"keys":[{"at":5,"value":1,"ease":"bouncy"}]}"#, "bouncy"),
    ] {
        let curve = serde_json::from_str::<Curve<f64>>(text)
            .unwrap_err()
            .to_string();
        assert!(curve.contains(want), "{text}: {curve}");
        let keyed = serde_json::from_str::<Keyed<f64>>(text)
            .unwrap_err()
            .to_string();
        assert!(keyed.contains(want), "{text}: {keyed}");
    }
}

#[test]
fn a_fixed_value_is_written_as_itself() {
    let focal: Keyed<f32> = serde_json::from_str("35").unwrap();
    assert_eq!(focal, Keyed::Fixed(35.0));
    assert_eq!(serde_json::to_string(&focal).unwrap(), "35.0");
    let place: Keyed<[f32; 3]> = serde_json::from_str("[1.5,2,-3]").unwrap();
    assert_eq!(place, Keyed::Fixed([1.5, 2.0, -3.0]));
    let keyed: Keyed<f32> = serde_json::from_str(r#"{"keys":[{"at":0,"value":1}]}"#).unwrap();
    assert!(keyed.is_keyed());
    assert!(serde_json::from_str::<Keyed<[f32; 3]>>("[1,2]").is_err());
    assert!(serde_json::from_str::<Keyed<f32>>(r#""wide""#).is_err());
}

#[test]
fn a_value_gains_and_loses_its_keys() {
    let mut v = Keyed::from(3.0);
    v.set(5.0, 4.0).unwrap();
    assert_eq!(v, Keyed::Fixed(4.0));
    v.key(10.0).unwrap();
    v.set(20.0, 8.0).unwrap();
    near("between the keys", v.at(15.0), 6.0, 1e-12);
    v.key(15.0).unwrap();
    assert_eq!(v.curve().unwrap().keys().len(), 3);
    assert!(!v.unkey(11.0));
    assert!(v.unkey(15.0) && v.unkey(10.0) && v.unkey(20.0));
    assert_eq!(v, Keyed::Fixed(8.0));
    assert!(v.set(0.0, f64::NAN).is_err());
    v.key(0.0).unwrap();
    v.fix(0.0);
    assert!(!v.is_keyed());
}

#[test]
fn steps_hold_until_the_next() {
    let mut s = Steps::default();
    assert_eq!(s.at(0.0), None);
    s.set(10.0, "chief").unwrap();
    s.set(5.0, "door").unwrap();
    s.set(10.0, "cortana").unwrap();
    assert_eq!(s.keys().len(), 2);
    assert_eq!(
        (s.at(4.9), s.at(5.0), s.at(9.9)),
        (None, Some(&"door"), Some(&"door"))
    );
    assert_eq!(s.at(99.0), Some(&"cortana"));
    // Playing from 5 to 10 passes the one at 10 and not the one at 5.
    assert_eq!(s.between(5.0, 10.0).len(), 1);
    assert_eq!(s.between(10.0, 5.0).len(), 0);
    assert!(s.set(f64::NAN, "nowhere").is_err());
    assert_eq!(s.remove(0).map(|k| k.value), Some("door"));
    assert!(s.remove(4).is_none());

    let text = r#"[{"at":1.0,"value":true},{"at":2.0,"value":false}]"#;
    let flags: Steps<bool> = serde_json::from_str(text).unwrap();
    assert_eq!(serde_json::to_string(&flags).unwrap(), text);
    let late = r#"[{"at":2,"value":true},{"at":1,"value":false}]"#;
    assert!(serde_json::from_str::<Steps<bool>>(late).is_err());
}

#[test]
fn a_day_s_last_key_leads_into_its_first() {
    let keys = vec![Key::new(6.0, 1.0f32), Key::new(18.0, 0.0)];
    let day = Keyed::Curve(Curve::new(keys).unwrap());
    let at = |t: f64| day.at_round(t, 24.0);
    assert_eq!((at(6.0), at(18.0)), (1.0, 0.0));
    assert!((at(0.0) - at(24.0)).abs() < 1e-6);
    assert!((at(0.0) - 0.5).abs() < 1e-3 && at(3.0) > at(0.0));
    let one = Keyed::Curve(Curve::one(9.0, 0.25f32).unwrap());
    assert_eq!(
        (
            one.at_round(3.0, 24.0),
            Keyed::Fixed(2.0f32).at_round(1.0, 24.0)
        ),
        (0.25, 2.0)
    );
}
