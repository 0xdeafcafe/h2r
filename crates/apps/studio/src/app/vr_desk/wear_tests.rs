use super::*;
use crate::app::vr_desk::dials::dial;

const DT: f32 = 1.0 / 60.0;

fn stood() -> Wear {
    let mut w = Wear::default();
    w.stand(1, [10.0, 20.0, 5.0], 0.0);
    w
}

fn near(a: V3, b: V3) -> bool {
    long(sub(a, b)) < 1e-4
}

fn flat(_: V3) -> Option<f32> {
    Some(5.0)
}

fn grip(name: &str) -> VrGripDoc {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/vr/grips");
    workspace::vr_grip::parse(&std::fs::read_to_string(root.join(format!("{name}.grip.yaml"))).unwrap()).unwrap()
}

#[test]
fn the_two_eyes_are_as_far_apart_as_the_tuning_says_and_look_the_same_way() {
    let (t, w) = (Tuning::default(), stood());
    let [l, r] = <[Eye; 2]>::try_from(w.eyes(&t)).unwrap();
    assert!((long(sub(r.at, l.at)) * M - 0.064).abs() < 1e-5);
    assert!(l.at[1] > r.at[1], "facing along x, the left eye is towards y");
    assert_eq!((l.forward, l.up, l.lens), (r.forward, r.up, r.lens));
    assert!(l.problem().is_none());
    assert!((l.lens[1] - 0.92_f32.tan()).abs() < 1e-6);
    let one = Wear { both: false, ..w };
    assert_eq!(one.eyes(&t), [l]);
}

#[test]
fn a_place_is_seen_where_a_drag_moves_it() {
    let (t, mut w) = (Tuning::default(), stood());
    w.look(0.4, -0.2);
    let eye = w.eyes(&t)[0];
    let ahead = add(eye.at, by(eye.forward, 2.0));
    let mid = seen(&eye, ahead).unwrap();
    assert!((mid[0] - 0.5).abs() < 1e-5 && (mid[1] - 0.5).abs() < 1e-5);
    assert!(seen(&eye, add(eye.at, by(eye.forward, -1.0))).is_none(), "behind");
    let to = seen(&eye, add(ahead, dragged(&eye, ahead, [0.1, 0.2]))).unwrap();
    assert!((to[0] - 0.6).abs() < 1e-4 && (to[1] - 0.7).abs() < 1e-4, "{to:?}");
}

#[test]
fn sitting_lowers_the_eyes_until_the_view_is_centred_and_no_lower_than_a_crouch() {
    let (t, mut w) = (Tuning::default(), stood());
    let stands = w.eyes_m(&t);
    assert!((stands - 0.6 * M).abs() < 1e-5);
    w.sit(true);
    assert!((stands - w.eyes_m(&t) - SITS_M).abs() < 1e-5);
    w.head_m = -2.0;
    assert!((stands - w.eyes_m(&t) - t.eye_height.below_m).abs() < 1e-5);
    assert!(w.held_at(&t).is_some());
    w.centre();
    assert!((w.eyes_m(&t) - stands).abs() < 1e-5, "seated and centred is as high as standing");
    let up = dial("lift_cm").unwrap().put(&t, 20.0).unwrap();
    assert!((w.eyes_m(&up) - stands - 0.2).abs() < 1e-5);
}

#[test]
fn the_stick_turns_smoothly_or_once_a_push() {
    let (t, mut w) = (Tuning::default(), stood());
    let right = Sticks { turn: 1.0, ..Sticks::default() };
    for _ in 0..60 {
        w.step(&t, right, DT, flat);
    }
    assert!((w.heading + t.hand_aim.turn_rate).abs() < 1e-3, "a second to the right: {}", w.heading);

    let (t, mut w) = (dial("turn").unwrap().put(&t, 1.0).unwrap(), stood());
    for _ in 0..60 {
        w.step(&t, right, DT, flat);
    }
    assert!((w.heading.to_degrees() + 30.0).abs() < 1e-3, "held over it steps once");
    w.step(&t, Sticks::default(), DT, flat);
    w.step(&t, right, DT, flat);
    assert!((w.heading.to_degrees() + 60.0).abs() < 1e-3);
}

#[test]
fn walking_goes_where_the_head_looks_or_the_hand_points_and_stays_on_the_floor() {
    let t = Tuning::default();
    let ahead = Sticks { ahead: 1.0, ..Sticks::default() };
    let mut w = stood();
    w.look(-PI / 2.0, 0.0);
    for _ in 0..60 {
        w.step(&t, ahead, DT, flat);
    }
    let gone = sub(w.feet.unwrap(), [10.0, 20.0, 5.0]);
    assert!(gone[0].abs() < 1e-3 && (gone[1] - WALKS).abs() < 1e-3, "{gone:?}");

    let by_hand = dial("walk_by").unwrap().put(&t, 1.0).unwrap();
    let mut w = stood();
    w.look(-PI / 2.0, 0.0);
    w.step(&by_hand, ahead, DT, |_| Some(4.9));
    let feet = w.feet.unwrap();
    assert!(feet[0] > 10.0 && (feet[1] - 20.0).abs() < 1e-5 && feet[2] == 4.9);
    w.step(&t, ahead, DT, |_| None);
    assert_eq!(w.feet, Some(feet), "with no floor ahead it stays");
}

#[test]
fn the_gun_hangs_from_the_right_hand_and_the_left_one_turns_it() {
    let t = Tuning::default();
    let rifle = grip("battle_rifle");
    let mut w = stood();
    let gun = w.gun(&t, &grip("smg"));
    assert_eq!(gun.left, None, "one hand");
    assert!(near(gun.at(grip("smg").grip.p), w.hand(&t, 1)));

    // The left hand on the palm's place, then raised a little.
    let palm = rifle.grip.support.as_ref().unwrap().palm();
    w.hands[0] = w.hands[1];
    w.move_hand(0, [palm[0] - rifle.grip.p[0], palm[1] - rifle.grip.p[1], palm[2] - rifle.grip.p[2]]);
    let straight = w.gun(&t, &rifle);
    assert!(straight.left.unwrap() > 0.99 && near(straight.forward, [1.0, 0.0, 0.0]), "{straight:?}");
    w.move_hand(0, [0.0, 0.0, 0.05 / M]);
    let raised = w.gun(&t, &rifle);
    assert!(raised.left.unwrap() > 0.99 && raised.forward[2] > 0.1);
    assert!(near(raised.at(rifle.grip.p), w.hand(&t, 1)), "it still hangs from the right hand");
    w.move_hand(0, [0.0, 0.0, 0.5 / M]);
    let free = w.gun(&t, &rifle);
    assert_eq!(free.left, Some(0.0));
    assert!(near(free.forward, [1.0, 0.0, 0.0]), "too far off to hold it");
}

#[test]
fn a_hand_goes_no_further_than_an_arm() {
    let (t, mut w) = (Tuning::default(), stood());
    w.move_hand(1, [3.0, 0.0, 0.0]);
    assert!((long(w.hands[1].at) - ARM).abs() < 1e-5);
    assert!(long(sub(w.hand(&t, 1), w.head(&t))) * M <= ARM + 1e-4);
    w.rest();
    assert_eq!(w.hands, REST);
}

#[test]
fn the_menu_stands_where_the_tuning_has_it_and_comes_round_after_a_while() {
    let t = Tuning::default();
    let mut w = stood();
    assert!(w.panel(&t).is_none());
    w.show(Shows::Menu);
    let p = w.panel(&t).unwrap();
    let mid = by(add(p[0], p[2]), 0.5);
    assert!((long(sub(mid, w.head(&t))) * M - t.menu.distance_m).abs() < 1e-3);
    assert!((long(sub(p[1], p[0])) * M - t.menu.width_m).abs() < 1e-3);
    assert!((long(sub(p[1], p[0])) / long(sub(p[2], p[1])) - Wear::shape(&t)).abs() < 1e-3);
    let [from, _] = w.laser(&t).unwrap();
    assert!(near(from, w.hand(&t, 1)));
    let left = dial("laser").unwrap().put(&t, 1.0).unwrap();
    assert!(near(w.laser(&left).unwrap()[0], w.hand(&left, 0)));

    w.look(1.2, 0.0);
    let run = |w: &mut Wear, s: f32| (0..(s * 60.0) as usize).for_each(|_| drop(w.step(&t, Sticks::default(), DT, flat)));
    run(&mut w, 1.4);
    assert_eq!(w.panel(&t).unwrap(), p, "it waits");
    assert!(w.moves());
    run(&mut w, 0.7);
    assert!((wrap(w.panel - w.yaw)).abs() < 1e-3 && !w.moves(), "and is ahead again");
}

#[test]
fn the_hud_turns_with_the_head_and_is_as_wide_as_it_says() {
    let (t, mut w) = (Tuning::default(), stood());
    w.look(0.9, 0.3);
    let hud = w.hud(&t);
    let eye = Wear { both: false, ..w }.eyes(&t)[0];
    let [a, b] = [hud[0], hud[1]].map(|p| seen(&eye, p).unwrap());
    assert!((a[1] - b[1]).abs() < 1e-4, "level in the picture however the head is turned");
    let wide = (long(sub(hud[1], hud[0])) * 0.5 / long(sub(by(add(hud[0], hud[2]), 0.5), w.head(&t)))).atan() * 2.0;
    assert!((wide.to_degrees() - t.hud.width_deg).abs() < 1e-2);
}
