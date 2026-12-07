//! The Halo 3 behaviours' maths on the Hornet's and Chopper's numbers
//! (Riverworld, docs/games/h3/notes/2026-12-06-hornet-chopper-research.md).

use super::*;

const DT: f32 = 1.0 / 30.0;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

fn near3(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|i| near(a[i], b[i]))
}

fn hornet() -> Extension {
    Extension {
        behaviours: VTOL,
        rise_target_lag: [0.15, 1.0],
        up_acceleration: [0.5, 19.0],
        drag: 0.075,
        constant_deceleration: 1.0,
        turn_acceleration_limit: 6.0,
        turn_gain: 10.0,
        rotor_damping: 2.25,
        righting_exponent: 1.15,
        righting_scale: 15.0,
        righting_k: 1.25,
        ..Extension::default()
    }
}

fn chopper() -> Extension {
    Extension {
        behaviours: CHOPPER,
        bank_slide_ratio: 6.0,
        bank_slide_exponent: 1.2,
        bank_turn_ratio: 3.1416,
        bank_turn_exponent: 1.1,
        bank_fraction: 0.65,
        bank_rate: 12.0,
        turning_scale: 0.7,
        turning_acceleration: 12.0,
        turning_maximum_velocity: 3.0,
        turning_exponent: 1.6,
        wheel_acceleration: 7.0,
        gyroscopic_damping: 3.0,
        boost_push: 6.0,
        wheel_circumference: 6.0,
        engine_maximum_angular_velocity: 6.5,
        ..Extension::default()
    }
}

/// The definition words as a converted Hornet holds them: read for a
/// Halo 3 definition only, whatever its `+0x300` word holds.
#[test]
fn the_extension_reads_for_a_halo3_definition_only() {
    use sim_tags::formats::TagFormat;
    let mut words = std::collections::BTreeMap::new();
    words.insert(0x304, VTOL);
    words.insert(0x338, 0.15f32.to_bits());
    words.insert(0x33c, 1.0f32.to_bits());
    words.insert(0x358, 2.25f32.to_bits());
    words.insert(0x39c, 6.0f32.to_bits());
    words.insert(0x264, 6.5f32.to_bits());
    let read = |f: TagFormat, w: &std::collections::BTreeMap<u32, u32>| {
        Extension::read(f, |at| w.get(&at).copied().unwrap_or(0))
    };
    let e = read(TagFormat::Halo3, &words).unwrap();
    assert_eq!(read(TagFormat::Halo3, &words), Some(e), "no signature word needed");
    words.insert(RETAIL, u32::from_le_bytes(*b"h2ex"));
    assert_eq!(read(TagFormat::Halo2, &words), None, "a Halo 2 definition: none, signature or not");
    assert_eq!(read(TagFormat::Halo1, &words), None);
    assert_eq!(e.behaviours, VTOL);
    assert_eq!(e.rise_target_lag, [0.15, 1.0]);
    assert_eq!(e.rotor_damping, 2.25);
    assert_eq!(e.boost_push, 6.0);
    assert_eq!(e.engine_maximum_angular_velocity, 6.5);
}

/// Below 1 / drag (13.3) the drag is the constant 1 times the speed: 9
/// forward meets 9 of drag, the Hornet's thrust.
#[test]
fn the_hornet_s_drag_meets_its_thrust_at_its_speed() {
    let h = hornet();
    assert!(near3(drag([9.0, 0.0, 0.0], h.drag, h.constant_deceleration, 30.0), [-9.0, 0.0, 0.0]));
    assert!(near3(drag([0.0, 6.0, 0.0], h.drag, h.constant_deceleration, 30.0), [0.0, -6.0, 0.0]));
    // Past 1 / drag the quadratic term rules: at 20, (0.075 * 20)^2 = 2.25.
    assert!(near3(drag([20.0, 0.0, 0.0], h.drag, h.constant_deceleration, 30.0), [-45.0, 0.0, 0.0]));
    assert_eq!(drag([0.0; 3], h.drag, h.constant_deceleration, 30.0), [0.0; 3]);
}

/// With no input the target is held within 0.15 of the body; with input
/// it is the height plus input times 1.
#[test]
fn the_rise_target_holds_or_reaches_by_its_lag() {
    let lag = hornet().rise_target_lag;
    assert!(near(rise_target(12.0, 10.0, 0.0, lag), 10.15));
    assert!(near(rise_target(9.0, 10.0, 0.0, lag), 9.85));
    assert!(near(rise_target(10.05, 10.0, 0.0, lag), 10.05));
    assert!(near(rise_target(0.0, 10.0, 1.0, lag), 11.0));
    assert!(near(rise_target(0.0, 10.0, -0.5, lag), 9.5));
    assert!(near(rise_target(0.0, 10.0, 3.0, lag), 11.0), "within the reach");
}

/// At rest on its target the Hornet wants the floor (0.5); a target 1
/// above or a fall to stop wants the ceiling (19).
#[test]
fn the_up_acceleration_stops_at_the_target_within_its_range() {
    let [lo, hi] = hornet().up_acceleration;
    let g = -4.0;
    assert!(near(up_acceleration(0.0, g, lo, hi, 0.0, DT), 0.5));
    assert!(near(up_acceleration(0.0, g, lo, hi, 1.0, DT), 19.0));
    assert!(near(up_acceleration(-2.0, g, lo, hi, 0.0, DT), 19.0));
    // Rising fast past the target: it wants the least it may.
    assert!(near(up_acceleration(5.0, g, lo, hi, -0.5, DT), 0.5));
}

/// Upright, nothing; tipped 0.1 about x, `1.25 (15 * 0.1)^1.15` back
/// about -x.
#[test]
fn the_self_righting_turns_up_back_to_world_up() {
    let h = hornet();
    let k = |up| righting(up, 1.0, h.righting_exponent, h.righting_scale, h.righting_k);
    assert_eq!(k([0.0, 0.0, 1.0]), [0.0; 3]);
    let a = 0.1f32;
    let got = k([0.0, -a.sin(), a.cos()]);
    let want = 1.25 * (15.0 * a).powf(1.15);
    assert!(near3(got, [-want, 0.0, 0.0]), "{got:?} {want}");
    assert!(near3(righting([0.0, -a.sin(), a.cos()], 0.0, 1.15, 15.0, 1.25), [0.0; 3]), "no power");
}

/// 2.25 a second over a tick takes 7.5% off roll and pitch; yaw keeps.
#[test]
fn rotor_damping_spares_the_yaw() {
    assert!(near3(rotor_damping([1.0, 2.0, 3.0], 2.25, 1.0, DT), [0.925, 1.85, 3.0]));
    assert!(near3(rotor_damping([1.0, 2.0, 3.0], 100.0, 1.0, DT), [0.0, 0.0, 3.0]), "at most all of it");
}

/// An error of 1 at the Chopper's numbers: `dv = dt * 1^1.6 * 12 = 0.4`,
/// far from stopping, so the full 0.4 against it; none at no error.
#[test]
fn the_magic_turning_pushes_against_the_error() {
    let c = chopper();
    let t = |x: f32| magic_turning(x, x, c.turning_acceleration, c.turning_exponent, DT);
    assert!(near(t(1.0), -0.4));
    assert!(near(t(-1.0), 0.4));
    assert_eq!(t(0.0), 0.0);
    // A small error close to stopping: sqrt(2 |x| dv), within dv.
    let x = 0.01f32;
    let dv = DT * x.powf(1.6) * 12.0;
    if dv > 1.0e-4 {
        assert!(t(x).abs() <= dv + 1e-6);
    } else {
        assert_eq!(t(x), 0.0);
    }
}

/// The boost pushes 6 a second along the heading; the gyroscope at the
/// engine's limit keeps 90% of the roll a tick (`1 - 6.5 * dt / 6.5 * 3`).
#[test]
fn the_chopper_boost_and_gyroscope() {
    assert!(near3(boost_push([1.0, 0.0, 0.0], 6.0, 1.0, DT), [0.2, 0.0, 0.0]));
    assert!(near(gyroscopic_scale(6.5, 6.5, 3.0, DT), 0.9));
    assert!(near(gyroscopic_scale(0.0, 6.5, 3.0, DT), 1.0));
    assert!(near(gyroscopic_scale(6.5, 0.0, 3.0, DT), 1.0), "no engine limit: no gyroscope");
}

/// The step: a level, still Hornet is left alone; a tipped one is turned
/// back and damped; a boosting Chopper at speed gains the push and loses
/// some of its roll, not its yaw.
#[test]
fn the_step_applies_each_vehicle_s_behaviours() {
    let level = Motion { linear: [0.0; 3], angular: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
    let tick = Tick { dt: DT, power: 1.0, ..Tick::default() };
    assert_eq!(step(&hornet(), level, tick), level);
    let a = 0.1f32;
    let tipped = Motion { up: [0.0, -a.sin(), a.cos()], ..level };
    let out = step(&hornet(), tipped, tick);
    assert!(out.angular[0] < 0.0 && out.linear == [0.0; 3], "{out:?}");

    let moving = Motion { linear: [6.3, 0.0, 0.0], angular: [1.0, 0.0, 0.5], ..level };
    let out = step(&chopper(), moving, Tick { boost: Some(1.0), ..tick });
    assert!(near(out.linear[0], 6.5), "{out:?}");
    assert!(near(out.angular[0], 0.9), "the engine at its limit: 90% of the roll");
    assert!(near(out.angular[2], 0.5), "yaw keeps");
    assert_eq!(step(&Extension::default(), moving, tick), moving, "no behaviour bits");
}

/// At rest on its target the Hornet adds nothing; with the stick up it
/// gains upward speed; released while rising it brakes; the speed it gains
/// in a tick is the thrust past gravity over the tick.
#[test]
fn the_hornet_hovers_and_rises_on_input() {
    let h = hornet();
    let g = -4.0;
    let rise = |input: f32| Rise { input, height: 10.0, gravity: g };
    // On its target and still, the wanted speed is nil: the floor thrust,
    // so it settles a little and the next tick's target pulls it back up.
    assert!(near(hover(0.0, rise(0.0), &h, DT), (0.5 + g) * DT), "hover: the floor thrust");
    // Stick up: target 1 above, the ceiling 19: (19 - 4) * dt.
    assert!(near(hover(0.0, rise(1.0), &h, DT), 15.0 * DT));
    // Stick down: the floor thrust 0.5 against gravity 4 falls.
    assert!(hover(0.0, rise(-1.0), &h, DT) < 0.0);
    // Released while rising fast: braked toward the hover (no more than
    // gravity lets it lose a tick, no less than the floor thrust's).
    let braking = hover(5.0, rise(0.0), &h, DT);
    assert!(braking < 0.0 && braking >= (0.5 + g) * DT - 1e-6, "{braking}");
    // No thrust range, no correction.
    assert_eq!(hover(0.0, rise(1.0), &Extension::default(), DT), 0.0);
}

/// A released stick keeps the target the climb set, within the hold lag of
/// the height: the Hornet keeps climbing a little, where a stateless target
/// would brake where it is. The step keeps it per object.
#[test]
fn a_released_stick_keeps_the_rise_target() {
    let h = hornet();
    let rise = |input: f32, height: f32| Rise { input, height, gravity: -4.0 };
    let (_, up) = hover_from(0.0, rise(1.0, 10.0), &h, DT, None);
    assert!(near(up, 11.0));
    let (dv, kept) = hover_from(0.0, rise(0.0, 10.2), &h, DT, Some(up));
    assert!(near(kept, 10.35), "held within 0.15 of the height: {kept}");
    assert!(dv > 0.0, "still wants up: {dv}");
    let (dv, _) = hover_from(0.0, rise(0.0, 10.2), &h, DT, None);
    assert!(dv < 0.0, "no kept target: settles on the height: {dv}");
    let (_, down) = hover_from(0.0, rise(-1.0, 10.0), &h, DT, None);
    let (dv, _) = hover_from(0.0, rise(0.0, 9.9), &h, DT, Some(down));
    assert!(dv < 0.0, "{dv}");
}

/// Through the step, the target survives between ticks of one object.
#[test]
fn the_step_keeps_the_target_per_object() {
    let level = Motion { linear: [0.0; 3], angular: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
    let go = |input: f32, height: f32, object: u32| {
        let rise = Rise { input, height, gravity: -4.0 };
        step(&hornet(), level, Tick { dt: DT, power: 1.0, rise: Some(rise), object, ..Tick::default() }).linear[2]
    };
    assert!(go(1.0, 10.0, 0x7001) > 0.0);
    assert!(go(0.0, 10.2, 0x7001) > 0.0, "kept target pulls up after release");
    assert!(go(0.0, 10.2, 0x7002) < 0.0, "another object keeps no target: it settles");
}

/// The step moves a vtol's vertical speed only with a rise to hold, and a
/// chopper never.
#[test]
fn the_step_hovers_a_vtol_with_a_rise_only() {
    let level = Motion { linear: [0.0; 3], angular: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
    let rise = Rise { input: 1.0, height: 10.0, gravity: -4.0 };
    let tick = Tick { dt: DT, power: 1.0, rise: Some(rise), ..Tick::default() };
    let out = step(&hornet(), level, tick);
    assert!(near(out.linear[2], 15.0 * DT), "{out:?}");
    assert_eq!(step(&hornet(), level, Tick { rise: None, ..tick }), level);
    assert_eq!(step(&chopper(), level, tick).linear[2], 0.0);
}

#[test]
fn the_hornet_turns_toward_the_aim_within_its_limit() {
    // 0.1 rad off at rest wants 1 rad/s, reached over 6 /s^2 in steps.
    assert!(near(hornet_yaw(0.1, 0.0, 10.0, 6.0, 1.0 / 30.0), 0.2));
    assert!(near(hornet_yaw(-0.1, 0.0, 10.0, 6.0, 1.0 / 30.0), -0.2));
    // Already at the wanted rate: no change; past it, a brake.
    assert!(near(hornet_yaw(0.1, 1.0, 10.0, 6.0, 1.0 / 30.0), 0.0));
    assert!(near(hornet_yaw(0.0, 1.0, 10.0, 6.0, 1.0 / 30.0), -0.2));
    let level = Motion { forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], ..Motion::default() };
    let tick = Tick { dt: 1.0 / 30.0, power: 1.0, aim: Some(Aim { yaw_error: 0.1 }), ..Tick::default() };
    let out = step(&hornet(), level, tick);
    assert!(out.angular[2] > 0.19 && out.angular[0].abs() < 1.0e-6);
    // No aim, no turn.
    assert_eq!(step(&hornet(), level, Tick { aim: None, ..tick }).angular[2], 0.0);
}

#[test]
fn the_chopper_turns_by_magic_and_banks_into_the_turn() {
    let level = Motion { linear: [5.0, 0.0, 0.0], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], ..Motion::default() };
    let tick = Tick { dt: 1.0 / 30.0, power: 1.0, aim: Some(Aim { yaw_error: 0.3 }), ..Tick::default() };
    let out = step(&chopper(), level, tick);
    // Aim to the left: yaw left (positive about up), lean left (negative roll).
    assert!(out.angular[2] > 0.0);
    assert!(out.angular[0] < 0.0);
    let right = step(&chopper(), level, Tick { aim: Some(Aim { yaw_error: -0.3 }), ..tick });
    assert!(near(right.angular[2], -out.angular[2]) && near(right.angular[0], -out.angular[0]));
    // On the aim and upright: nothing.
    let on = step(&chopper(), level, Tick { aim: Some(Aim { yaw_error: 0.0 }), ..tick });
    assert!(on.angular.iter().all(|w| w.abs() < 1.0e-6));
}

#[test]
fn the_bank_target_takes_the_larger_of_slide_and_turn() {
    let ext = chopper();
    // Turn only: 3.1416 * 0.1^1.1 = 0.25 of 0.65, into the turn (left).
    let t = bank_target(0.0, 10.0, 0.1, &ext);
    assert!(t < 0.0 && (t.abs() - 0.65 * 3.1416 * 0.1_f32.powf(1.1)).abs() < 1.0e-4);
    // A big slide to the right beats a small turn, and leans right.
    assert!(bank_target(5.0, 10.0, 0.01, &ext) > 0.0);
    // The most it leans is the fraction.
    assert!(near(bank_target(0.0, 10.0, 3.0, &ext), -0.65));
}

#[test]
fn the_aim_error_is_the_signed_yaw_between_forward_and_the_aim() {
    use sim_objects::vehicle_behaviour::aim_error;
    let (f, up) = ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    // Aim to +y is to the left of +x; pitch in the aim does not count.
    let e = aim_error([0.0, 1.0, 0.7], f, up).unwrap().yaw_error;
    assert!(near(e, std::f32::consts::FRAC_PI_2));
    assert!(near(aim_error([1.0, -1.0, 0.0], f, up).unwrap().yaw_error, -std::f32::consts::FRAC_PI_4));
    // Straight up has no heading.
    assert!(aim_error([0.0, 0.0, 1.0], f, up).is_none());
}

/// The leaning side loses `fraction * lean^2` of its friction, and the body
/// drifts toward the lean by that share of its speed; upright it does not.
#[test]
fn a_leaning_chopper_loses_friction_and_drifts_to_the_lean() {
    assert!(near(bank_friction_loss(0.0, 0.65), 0.0));
    assert!(near(bank_friction_loss(0.5, 0.65), 0.1625));
    assert!(near(bank_friction_loss(2.0, 0.65), 1.0), "within 0..1");
    assert!(near(bank_slip(0.5, 10.0, 0.65), 1.625) && near(bank_slip(-0.5, -10.0, 0.65), -1.625));
    // Leaning right (up tilted toward the right, -y for forward +x, up +z):
    // the right is forward x up, mostly -y, so the drift goes along -y.
    let a = 0.5f32;
    let leaning = Motion { linear: [10.0, 0.0, 0.0], forward: [1.0, 0.0, 0.0], up: [0.0, -a.sin(), a.cos()], ..Motion::default() };
    let tick = Tick { dt: 1.0 / 30.0, power: 1.0, aim: Some(Aim { yaw_error: 0.0 }), ..Tick::default() };
    let out = step(&chopper(), leaning, tick);
    assert!(out.linear[1] < 0.0, "{out:?}");
    let upright = Motion { up: [0.0, 0.0, 1.0], ..leaning };
    assert!(near(step(&chopper(), upright, tick).linear[1], 0.0));
}

fn banshee() -> Extension {
    Extension { behaviours: FIGHTER, trick_frequency: 2.0, loop_trick_duration: 1.0, roll_trick_duration: 0.5, ..Extension::default() }
}

fn level() -> Motion {
    Motion { linear: [20.0, 0.0, 0.0], angular: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] }
}

fn press(forward: f32, left: f32) -> TrickInput {
    TrickInput { pressed: true, forward, left }
}

/// The extension reads a fighter's trick numbers from `+0x348..+0x350`.
#[test]
fn the_extension_reads_the_trick_numbers() {
    use sim_tags::formats::TagFormat;
    let e = Extension::read(TagFormat::Halo3, |at| match at {
        0x304 => FIGHTER,
        0x348 => 1.5f32.to_bits(),
        0x34c => 1.2f32.to_bits(),
        0x350 => 0.8f32.to_bits(),
        _ => 0,
    })
    .unwrap();
    assert_eq!((e.behaviours, e.trick_frequency, e.loop_trick_duration, e.roll_trick_duration), (FIGHTER, 1.5, 1.2, 0.8));
}

/// The stick picks the trick: sideways rolls that way, back loops nose up,
/// forward loops nose down, neutral rolls right.
#[test]
fn the_stick_picks_the_trick() {
    assert_eq!(trick_choice(press(0.0, 1.0)), (TrickKind::Roll, -1.0), "left rolls left");
    assert_eq!(trick_choice(press(0.0, -1.0)), (TrickKind::Roll, 1.0));
    assert_eq!(trick_choice(press(-1.0, 0.0)), (TrickKind::Loop, 1.0), "back: nose up");
    assert_eq!(trick_choice(press(1.0, 0.0)), (TrickKind::Loop, -1.0));
    assert_eq!(trick_choice(press(0.0, 0.0)), (TrickKind::Roll, 1.0));
}

/// A press starts a roll: a whole turn about the heading over the roll's
/// seconds, until they pass; held through, it does not start another.
#[test]
fn a_press_rolls_the_banshee_a_whole_turn() {
    let m = level();
    let (s, a) = trick(None, &banshee(), press(0.0, -1.0), m, DT);
    assert!(near(a[0], std::f32::consts::TAU / 0.5), "{a:?}");
    assert!(near(a[1], 0.0) && near(a[2], 0.0));
    let mut s = s;
    let mut ticks = 1;
    // The button stays down: the roll ends after its 0.5 s and is not restarted.
    while let (Some(next), a) = trick(s, &banshee(), press(0.0, -1.0), m, DT) {
        s = Some(next);
        ticks += 1;
        if next.kind.is_none() {
            assert_eq!(a, [0.0; 3]);
            break;
        }
        assert!(ticks < 40);
    }
    assert!((14..=18).contains(&ticks), "0.5 s at 30 Hz: {ticks}");
}

/// A loop spins about the right (nose up for the back stick), and the
/// frequency limit holds a second press off until its seconds pass.
#[test]
fn a_loop_lifts_the_nose_and_tricks_are_spaced() {
    let m = level();
    let (s, a) = trick(None, &banshee(), press(-1.0, 0.0), m, DT);
    // The right of forward x, up z is -y; nose up is a turn about it.
    assert!(near(a[1], -std::f32::consts::TAU), "{a:?}");
    // Release and the loop runs out; a press inside the 2 s limit starts nothing.
    let mut s = s;
    for _ in 0..31 {
        s = trick(s, &banshee(), TrickInput::default(), m, DT).0;
    }
    assert_eq!(s.and_then(|s| s.kind), None);
    let (s2, a) = trick(s, &banshee(), press(0.0, 1.0), m, DT);
    assert_eq!(a, [0.0; 3], "inside the frequency limit");
    assert_eq!(s2.and_then(|s| s.kind), None);
    let mut s = s2;
    for _ in 0..31 {
        s = trick(s, &banshee(), TrickInput::default(), m, DT).0;
    }
    let (_, a) = trick(s, &banshee(), press(0.0, 1.0), m, DT);
    assert!(a[0] < 0.0, "left rolls left once the seconds pass: {a:?}");
}

/// No duration, no trick; the state is dropped when idle.
#[test]
fn a_tag_without_the_trick_does_nothing() {
    let none = Extension { behaviours: FIGHTER, ..Extension::default() };
    let (s, a) = trick(None, &none, press(0.0, 1.0), level(), DT);
    assert_eq!(a, [0.0; 3]);
    assert!(s.is_some_and(|s| s.kind.is_none()), "the press is remembered, nothing runs");
    let (s, _) = trick(s, &none, TrickInput::default(), level(), DT);
    assert_eq!(s, None);
}

/// The step keeps each vehicle's trick by its object; a vehicle without the
/// bit, or without a driver, is left alone.
#[test]
fn the_fighter_step_keeps_a_trick_per_vehicle() {
    let t = |object, input| Tick { dt: DT, power: 1.0, object, trick: input, ..Tick::default() };
    let m = level();
    let out = fighter_step(&banshee(), m, t(0xb4_0001, Some(press(0.0, -1.0))));
    assert!(out.angular[0] > 1.0, "{out:?}");
    let other = fighter_step(&banshee(), m, t(0xb4_0002, Some(TrickInput::default())));
    assert_eq!(other, m, "another vehicle's tick");
    let on = fighter_step(&banshee(), m, t(0xb4_0001, Some(TrickInput::default())));
    assert!(on.angular[0] > 1.0, "the roll runs on after the release: {on:?}");
    assert_eq!(fighter_step(&banshee(), m, t(0xb4_0001, None)), m, "no driver");
    assert_eq!(fighter_step(&chopper(), m, t(0xb4_0003, Some(press(0.0, -1.0)))), m, "no fighter bit");
}

fn mongoose() -> Extension {
    Extension { behaviours: BOOST, boost_peak: 1.5, maximum_forward_speed: 20.0, ..Extension::default() }
}

/// A boosting jeep gains forward speed toward `maximum * peak` and no more;
/// not boosting, reversing or at the limit it gains none.
#[test]
fn a_boosting_jeep_climbs_to_its_boosted_limit() {
    let fwd = [1.0, 0.0, 0.0];
    let at = |vf: f32| Motion { linear: [vf, 0.0, 0.0], ..level() };
    let boost = |vf: f32, f: Option<f32>| step(&mongoose(), at(vf), Tick { dt: 0.1, boost: f, ..Tick::default() }).linear[0];
    // The rate is 20 * 0.5 = 10 a second: 1 a tick of 0.1.
    assert!(near(boost(20.0, Some(1.0)), 21.0));
    assert!(near(boost(29.5, Some(1.0)), 30.0), "stops at the limit, 30");
    assert!(near(boost(30.0, Some(1.0)), 30.0));
    assert!(near(boost(20.0, None), 20.0));
    assert!(near(boost(-5.0, Some(1.0)), -5.0));
    assert!(near(boost(20.0, Some(0.5)), 20.5), "half the cycle, half the rate");
    assert!(near3(jeep_boost(fwd, 20.0, 20.0, 1.0, 1.0, 0.1), [0.0; 3]), "a peak of 1 is no boost");
}

/// The bit alone runs the boost: a Halo 3 vehicle of it applies.
#[test]
fn the_boost_bit_alone_applies_a_behaviour() {
    let mut words = std::collections::HashMap::new();
    words.insert(0x304u32, BOOST);
    let word = |at: u32| words.get(&at).copied().unwrap_or(0);
    let e = Extension::read(sim_tags::formats::TagFormat::Halo3, word).unwrap();
    assert_eq!(e.behaviours, BOOST);
}
