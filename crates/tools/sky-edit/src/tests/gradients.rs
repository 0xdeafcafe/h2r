//! The colours from the horizon to straight up, stop by stop.

use super::{bright, near};
use crate::gradient::MAX_STOPS;
use crate::{Backdrop, Gradient, Op, Sky, Stop};

fn many() -> Gradient {
    Gradient {
        top: [0.02, 0.01, 0.06].into(),
        // Out of order, as a drag of one past another leaves them.
        stops: vec![
            Stop::new(34.0, [0.08, 0.03, 0.1]),
            Stop::new(15.0, [0.4, 0.12, 0.08]),
            Stop::new(20.0, [0.2, 0.06, 0.09]),
        ],
        horizon: [0.6, 0.25, 0.06].into(),
        ..Gradient::default()
    }
}

#[test]
fn every_stop_is_where_it_says_whatever_their_order() {
    let g = many();
    for (up, want) in
        [(0.0, [0.6, 0.25, 0.06]), (15.0, [0.4, 0.12, 0.08]), (20.0, [0.2, 0.06, 0.09]), (90.0, [0.02, 0.01, 0.06])]
    {
        assert!(near(g.colour(up, 12.0), want, 1e-4), "{up}: {:?}", g.colour(up, 12.0));
    }
}

#[test]
fn between_two_stops_it_neither_passes_them_nor_has_a_corner() {
    let g = many();
    let red: Vec<f32> = (0..=900).map(|k| g.colour(k as f32 / 10.0, 12.0)[0]).collect();
    assert!(red.windows(2).all(|w| w[1] <= w[0] + 1e-6), "red only falls from 0.6 to 0.02");
    // A corner is a jump of its slope from one tenth of a degree to the next.
    let steps: Vec<f32> = red.windows(2).map(|w| w[1] - w[0]).collect();
    let most = steps.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let jump = steps.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(jump < most * 0.12, "{jump} of {most}");
}

#[test]
fn a_stop_is_added_without_a_change_to_be_seen_and_taken_away_again() {
    let g = many();
    let more = g.with_stop(50.0, 12.0).expect("room");
    assert_eq!(more.stops.len(), 4);
    for k in 0..=90 {
        let (was, is) = (g.colour(k as f32, 12.0), more.colour(k as f32, 12.0));
        assert!(near(was, is, 0.01), "{k}: {was:?} and {is:?}");
    }
    assert_eq!(more.without_stop(3).expect("it is there"), g);
    assert!(g.without_stop(3).is_err());
    let full = (0..MAX_STOPS).try_fold(Gradient { stops: Vec::new(), ..g }, |g, k| g.with_stop(k as f32 * 9.0, 0.0));
    let full = full.expect("as many as it holds");
    assert!(full.with_stop(80.0, 0.0).is_err());
    // A file may not have more either.
    let mut over = full;
    over.stops.push(Stop::new(1.0, [0.0; 3]));
    assert!(Sky::default().apply(&Op::Backdrop { backdrop: Backdrop::Gradient(over) }).is_err());
}

#[test]
fn a_stop_has_its_own_dials_and_keys() {
    let mut sky = Sky { backdrop: Backdrop::Gradient(many()), ..Sky::default() };
    sky.apply(&Op::Colour { name: "sky.stop2".into(), value: [1.0, 0.0, 0.0].into() }).expect("a dial");
    sky.apply(&Op::Number { name: "sky.stop2_up".into(), value: 10.0.into() }).expect("a dial");
    assert!(sky.apply(&Op::Number { name: "sky.stop4_up".into(), value: 10.0.into() }).is_err());
    assert!(sky.apply(&Op::Number { name: "sky.stop1_up".into(), value: 90.0.into() }).is_err());
    let Backdrop::Gradient(g) = &sky.backdrop else { panic!("a gradient") };
    assert!(near(g.colour(10.0, 12.0), [1.0, 0.0, 0.0], 1e-4));
    // Two at one height are one after the other, and nothing is not a number.
    let same = Gradient { stops: vec![Stop::new(40.0, [1.0; 3]), Stop::new(40.0, [0.0; 3])], ..many() };
    assert!((0..=900).all(|k| bright(same.colour(k as f32 / 10.0, 0.0)).is_finite()));
}
