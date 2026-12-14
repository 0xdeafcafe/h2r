use super::*;

fn point(label: &str, goal: [f32; 3]) -> Leg {
    Leg {
        label: label.into(),
        goal,
        volume: None,
    }
}

/// Three points along x, 10 apart; reach 1.5, a window of 10 ticks.
fn three(looped: bool) -> Route {
    Route::new(
        vec![
            point("a", [10.0, 0.0, 0.0]),
            point("b", [20.0, 0.0, 0.0]),
            point("c", [30.0, 0.0, 0.0]),
        ],
        looped,
        1.5,
        10,
    )
}

#[test]
fn it_heads_for_each_waypoint_and_marks_it_reached() {
    let mut r = three(false);
    let c = r.step(1, Some(Position::test_point([0.0; 3])), false, false);
    assert_eq!(
        c,
        Command {
            goal: Some([10.0, 0.0, 0.0]),
            replan: false
        }
    );
    let s = r.status();
    assert_eq!((s.index, s.reached, s.total, s.done), (0, 0, 3, false));
    assert_eq!((s.target.as_deref(), s.distance), (Some("a"), Some(10.0)));
    // Within the reach across, and a little above: reached.
    let c = r.step(
        40,
        Some(Position::test_point([9.0, 1.0, 1.0])),
        false,
        false,
    );
    assert_eq!(c.goal, Some([20.0, 0.0, 0.0]));
    let s = r.status();
    assert_eq!((s.index, s.reached, s.last_reached_tick), (1, 1, Some(40)));
    // Too high above it is not reached.
    let c = r.step(
        41,
        Some(Position::test_point([20.0, 0.0, Z_BAND + 0.5])),
        false,
        false,
    );
    assert_eq!(c.goal, Some([20.0, 0.0, 0.0]));
    r.step(
        50,
        Some(Position::test_point([20.0, 0.5, 0.0])),
        false,
        false,
    );
    let c = r.step(
        60,
        Some(Position::test_point([29.0, 0.0, 0.0])),
        false,
        false,
    );
    assert_eq!(
        c,
        Command {
            goal: None,
            replan: false
        },
        "done: it plays free"
    );
    let s = r.status();
    assert_eq!(
        (s.index, s.reached, s.done, s.laps, s.skipped),
        (3, 3, true, 1, 0)
    );
    assert_eq!(s.target, None);
}

#[test]
fn a_loop_starts_again_and_counts_laps() {
    let mut r = three(true);
    for (tick, x) in [(1, 10.0), (2, 20.0), (3, 30.0)] {
        r.step(
            tick,
            Some(Position::test_point([x, 0.0, 0.0])),
            false,
            false,
        );
    }
    let s = r.status();
    assert_eq!((s.index, s.reached, s.laps, s.done), (0, 3, 1, false));
    assert_eq!(
        r.step(4, Some(Position::test_point([0.0; 3])), false, false)
            .goal,
        Some([10.0, 0.0, 0.0])
    );
}

#[test]
fn standing_on_several_reaches_them_all_but_one_lap_at_most() {
    let mut r = Route::new(
        vec![point("a", [0.0; 3]), point("b", [1.0, 0.0, 0.0])],
        true,
        1.5,
        10,
    );
    r.step(1, Some(Position::test_point([0.5, 0.0, 0.0])), false, false);
    let s = r.status();
    assert_eq!((s.reached, s.laps, s.index), (2, 1, 0));
}

#[test]
fn inside_a_trigger_volume_is_reached_far_from_its_floor() {
    let b = VolumeBox::new(
        [0.0; 3],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        [20.0, 20.0, 10.0],
    )
    .unwrap();
    let leg = Leg::from_resolved(Resolved {
        label: "trigger tv_hall".into(),
        at: b.centre(),
        volume: Some(b),
    });
    assert_eq!(
        leg.goal,
        [10.0, 10.0, 0.5],
        "it walks to the floor, not the middle"
    );
    let mut r = Route::new(vec![leg], false, 1.5, 10);
    // A single destination must enter the trigger, even if the caller
    // chose a radius large enough to reach beyond its walls.
    let mut direct = r.clone();
    direct.direct = true;
    direct.within = 12.0;
    direct.step(
        1,
        Some(Position::test_point([10.0, 10.0, -0.1])),
        false,
        false,
    );
    assert!(!direct.done());
    direct.step(2, Some(Position::test_point([1.0, 1.0, 8.0])), false, false);
    assert_eq!(direct.handback(false), Some("arrived"));
    r.step(1, Some(Position::test_point([1.0, 1.0, 8.0])), false, false);
    assert!(r.done());
    assert_eq!(r.status().reached, 1);
}

#[test]
fn stuck_it_replans_then_skips_with_a_note() {
    let mut r = three(false);
    let at = Some(Position::test_point([0.0; 3]));
    r.step(0, at, false, false);
    let mut replans = Vec::new();
    for tick in 1..=10 {
        if r.step(tick, at, false, false).replan {
            replans.push(tick);
        }
    }
    assert_eq!(replans, [10], "a replan after one window");
    let s = r.status();
    assert_eq!((s.replans, s.stuck_ticks, s.index), (1, 10, 0));
    assert!(s.notes[0].contains("replanned to 0 (a)"), "{:?}", s.notes);
    // Still nowhere after a second window: skipped, on to the next.
    let mut goal = None;
    for tick in 11..=20 {
        goal = r.step(tick, at, false, false).goal;
    }
    assert_eq!(goal, Some([20.0, 0.0, 0.0]));
    let s = r.status();
    assert_eq!((s.skipped, s.reached, s.index, s.stuck_ticks), (1, 0, 1, 0));
    assert!(s.notes[1].contains("skipped 0 (a)"), "{:?}", s.notes);
}

#[test]
fn getting_nearer_is_progress_and_starts_the_window_again() {
    let mut r = three(false);
    for tick in 0..=9 {
        r.step(tick, Some(Position::test_point([0.0; 3])), false, false);
    }
    assert_eq!(r.status().stuck_ticks, 9);
    // Nearer by more than PROGRESS: not stuck any more.
    r.step(
        10,
        Some(Position::test_point([1.0, 0.0, 0.0])),
        false,
        false,
    );
    assert_eq!(r.status().stuck_ticks, 0);
    // Nearer by less: still stuck.
    r.step(
        11,
        Some(Position::test_point([1.0 + PROGRESS / 2.0, 0.0, 0.0])),
        false,
        false,
    );
    assert_eq!(r.status().stuck_ticks, 1);
}

#[test]
fn a_fight_is_not_being_stuck_until_the_hard_limit() {
    let mut r = three(false);
    let at = Some(Position::test_point([0.0; 3]));
    r.step(0, at, true, false);
    let mut skipped_at = None;
    for tick in 1..=(HARD * 10 + 1) {
        let c = r.step(tick, at, true, false);
        assert!(!c.replan, "firing ticks don't count towards a replan");
        if skipped_at.is_none() && r.status().skipped == 1 {
            skipped_at = Some(tick);
        }
    }
    assert_eq!(skipped_at, Some(HARD * 10), "skipped at the hard limit");
}

#[test]
fn a_death_is_counted_once_and_the_goal_holds() {
    let mut r = three(false);
    r.step(0, Some(Position::test_point([0.0; 3])), false, false);
    for tick in 1..5 {
        let c = r.step(tick, None, false, false);
        assert_eq!(c.goal, Some([10.0, 0.0, 0.0]));
    }
    r.step(5, Some(Position::test_point([0.0; 3])), false, false);
    r.step(6, None, false, false);
    assert_eq!(r.status().deaths, 2);
}

#[test]
fn an_empty_route_is_done_at_once() {
    let mut r = Route::new(Vec::new(), true, 1.5, 10);
    assert!(r.done());
    assert_eq!(
        r.step(0, Some(Position::test_point([0.0; 3])), false, false),
        Command {
            goal: None,
            replan: false
        }
    );
    let s = r.status();
    assert_eq!((s.total, s.index, s.done), (0, 0, true));
}

#[test]
fn a_cutscene_is_not_being_stuck() {
    let mut r = three(false);
    let at = Some(Position::test_point([0.0; 3]));
    r.step(0, at, false, false);
    for tick in 1..=(HARD * 10 * 2) {
        assert!(!r.step(tick, at, false, true).replan);
    }
    let s = r.status();
    assert_eq!((s.stuck_ticks, s.skipped, s.index), (0, 0, 0));
    // Out of it, the stall counts again.
    r.step(200, at, false, false);
    assert_eq!(r.status().stuck_ticks, 1);
}

impl Position {
    pub(crate) fn test_point(origin: [f32; 3]) -> Self {
        Self {
            origin,
            centre: origin,
        }
    }
}

#[test]
fn trigger_arrival_uses_the_script_centre_even_inside_the_point_tolerance() {
    let volume = VolumeBox::new(
        [-4.446, 0., -4.599074],
        [1., 0., 0.],
        [0., 0., 1.],
        [4.287, 2., 1.],
    )
    .unwrap();
    let leg = Leg {
        label: "enc2_trigger".into(),
        goal: volume.floor(),
        volume: Some(volume),
    };
    for direct in [false, true] {
        let mut r = Route::new(vec![leg.clone()], false, 2., 10);
        r.direct = direct;
        let origin = [-2., 1., -4.97206];
        let sample = |z| {
            Some(Position {
                origin,
                centre: [-2., 1., z],
            })
        };
        r.step(1, sample(-4.612), false, false);
        assert_eq!(r.status().reached, 0);
        r.step(2, sample(-4.56), false, false);
        assert_eq!(r.status().reached, 1);
    }
}
