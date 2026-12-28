use super::level;
use crate::{Brush, Climber, Falloff, Ground, Op, Ramp, Side, Stroke};

fn who(slope: Option<f32>) -> Climber {
    Climber { name: "player".into(), width: 0.4, tall: Some(0.7), slope, step: None }
}

/// Two blocks by two with a bank 4 units high all the way round, 5 in from
/// the edge.
fn banked() -> Ground {
    let mut g = level(2);
    let mut bank = Stroke::new(
        Brush::Raise { by: 4.0 },
        vec![[8.0, 8.0], [56.0, 8.0], [56.0, 56.0], [8.0, 56.0], [8.0, 8.0]],
        2.0,
    );
    bank.falloff = Falloff::Constant;
    g.apply(&Op::Stroke(bank)).expect("a bank");
    g
}

#[test]
fn level_ground_lets_anyone_walk_off_it() {
    let off = level(1).way_off(&[[16.0, 16.0]], &who(Some(45.0)));
    let [x, y] = off.expect("known").expect("a way off");
    assert!([x, y].iter().any(|v| *v == 0.0 || *v == 31.5), "{x}, {y} is at the edge");
}

#[test]
fn a_bank_all_the_way_round_keeps_them_in_but_not_out() {
    let g = banked();
    assert_eq!(g.way_off(&[[32.0, 32.0]], &who(Some(45.0))), Some(None));
    // From the bank's own top they drop to either side.
    assert!(matches!(g.way_off(&[[8.0, 32.0]], &who(Some(45.0))), Some(Some(_))));
    // One start of two outside it is enough.
    assert!(matches!(g.way_off(&[[32.0, 32.0], [2.0, 2.0]], &who(Some(45.0))), Some(Some(_))));
}

#[test]
fn a_ramp_over_the_bank_is_a_way_off() {
    let mut g = banked();
    let path = vec![[20.0, 32.0, 0.0], [8.0, 32.0, 4.0]];
    g.apply(&Op::Ramp(Ramp { path, width: 4.0, soft: 0.5, side: Side::Both })).expect("a ramp");
    assert!(matches!(g.way_off(&[[32.0, 32.0]], &who(Some(45.0))), Some(Some(_))));
    assert_eq!(g.way_off(&[[32.0, 32.0]], &who(Some(10.0))), Some(None), "too steep for this one");
}

#[test]
fn it_is_not_told_without_a_start_or_a_slope() {
    let g = level(1);
    assert_eq!(g.way_off(&[], &who(Some(45.0))), None);
    assert_eq!(g.way_off(&[[500.0, 16.0]], &who(Some(45.0))), None);
    assert_eq!(g.way_off(&[[16.0, 16.0]], &who(None)), None);
    assert_eq!(g.slopes(&who(None)), None);
}

#[test]
fn each_steep_place_is_counted_once() {
    let mut g = level(2);
    assert_eq!(g.slopes(&who(Some(45.0))), Some(0));
    for at in [[16.0, 16.0], [44.0, 44.0]] {
        let mut hill = Stroke::new(Brush::Raise { by: 4.0 }, vec![at], 4.0);
        hill.falloff = Falloff::Constant;
        g.apply(&Op::Stroke(hill)).expect("a hill");
    }
    assert_eq!(g.slopes(&who(Some(45.0))), Some(2));
    assert_eq!(g.slopes(&who(Some(89.0))), Some(0));
}
