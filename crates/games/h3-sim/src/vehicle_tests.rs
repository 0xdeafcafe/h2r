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
        rotor_damping: 2.25,
        righting_exponent: 1.15,
        righting_scale: 15.0,
        righting_k: 1.25,
        ..Extension::default()
    }
}

#[allow(clippy::approx_constant)] // 3.1416 is the Chopper tag's bank_to_turn_ratio, kept as stored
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
#[allow(clippy::approx_constant)] // 3.1416 is the Chopper tag's bank_to_turn_ratio, kept as stored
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

fn level() -> Motion {
    Motion { linear: [20.0, 0.0, 0.0], angular: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] }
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

fn at_rest() -> Motion {
    Motion { linear: [0.0; 3], ..level() }
}

/// A Halo 3 vehicle's definition words with the buoyancy bit and a water
/// box (a 4 by 2 by 1 body of 100, half as dense as water, centre of mass
/// at the origin), by offset.
fn floating_words() -> std::collections::HashMap<u32, u32> {
    let mut w = std::collections::HashMap::new();
    w.insert(0x304u32, BUOYANT);
    for (at, v) in [
        (0x3a0u32, 0.5f32),
        (0x3a4, 0.1),
        (0x3a8, 0.2),
        (0x3ac, 2.0),
        (0x3b0, -2.0),
        (0x3b4, -1.0),
        (0x3b8, -0.5),
        (0x3bc, 2.0),
        (0x3c0, 1.0),
        (0x3c4, 0.5),
        (0x3d4, 100.0),
    ] {
        w.insert(at, v.to_bits());
    }
    w
}

/// The extension reads the water fields at their offsets, and a vehicle
/// with the bit and a box has a floater of exactly those numbers.
#[test]
fn the_extension_reads_a_floater_from_its_water_fields() {
    let words = floating_words();
    let word = |at: u32| words.get(&at).copied().unwrap_or(0);
    let e = Extension::read(sim_tags::formats::TagFormat::Halo3, word).unwrap();
    let f = e.floater().expect("the bit and a box");
    assert_eq!(f.density, 0.5);
    assert_eq!(f.mass, 100.0);
    assert_eq!(f.drag, [0.1, 0.2, 2.0]);
    assert_eq!((f.min, f.max), ([-2.0, -1.0, -0.5], [2.0, 1.0, 0.5]));
    assert_eq!(f.center_of_mass, [0.0; 3]);
    // No bit, no floater; a bit with no box, none either.
    assert!(Extension { behaviours: 0, ..e }.floater().is_none());
    assert!(Extension { water_max: e.water_min, ..e }.floater().is_none());
    assert!(Extension::default().floater().is_none());
}

/// The buoyancy bit is no behaviour of the update: it leaves the vehicle
/// out of `applies`, so a floater alone changes nothing off the water.
#[test]
fn the_buoyancy_bit_is_no_behaviour_of_the_update() {
    use sim_objects::vehicle_behaviour::VehicleBehaviour;
    let words = floating_words();
    let word = |at: u32| words.get(&at).copied().unwrap_or(0);
    let b = crate::seam::Halo3Vehicle;
    assert!(!b.applies(&word), "only the buoyancy bit");
    let mut with_boost = words.clone();
    with_boost.insert(0x304, BUOYANT | BOOST);
    assert!(b.applies(&|at| with_boost.get(&at).copied().unwrap_or(0)), "a behaviour beside it still applies");
    // The update itself leaves the motion alone for the bit alone.
    let m = at_rest();
    assert_eq!(step(&Extension::read(sim_tags::formats::TagFormat::Halo3, word).unwrap(), m, Tick::default()), m);
}

/// The floater the tag fields give rises in water at a fixed tick: its
/// push is `g / density` a second at full depth.
#[test]
fn a_vehicle_with_the_water_fields_rises_in_water_and_not_out_of_it() {
    let words = floating_words();
    let word = |at: u32| words.get(&at).copied().unwrap_or(0);
    let f = Extension::read(sim_tags::formats::TagFormat::Halo3, word).unwrap().floater().unwrap();
    let under = |_: [f32; 3]| Some(sim_objects::buoyancy::Sample { height: 20.0, normal: [0.0, 0.0, 1.0] });
    let out = sim_objects::buoyancy::step(&f, [0.0, 0.0, 10.0], at_rest(), DT, 4.1712, &under);
    assert!(near(out.linear[2], 4.1712 / 0.5 * DT), "{out:?}");
    assert_eq!(sim_objects::buoyancy::step(&f, [0.0, 0.0, 10.0], at_rest(), DT, 4.1712, &|_| None), at_rest());
}

/// No tags to lend a floater source that reads a definition's words alone.
struct NoTags;

impl sim_tags::TagBytes for NoTags {
    fn tag_count(&self) -> u32 {
        0
    }
    fn locate(&self, _: u16) -> Result<Option<sim_tags::TagLoc>, sim_tags::Fault> {
        Ok(None)
    }
    fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), sim_tags::Fault> {
        Err(sim_tags::Fault::Read { at, len: buf.len() as u32 })
    }
}

/// The Halo 3 source gives a vehicle its extension's floater and claims no
/// other format. A biped or a crate has its own area (`crate::water`): a
/// definition with no bit set in it (a vehicle's words, which hold nothing
/// at those offsets) gets none and no lift.
#[test]
fn the_halo_3_floater_source_reads_each_kinds_own_area() {
    use sim_objects::object_floats::{Definition, FloaterSource, ObjectKind};
    use sim_tags::formats::TagFormat;
    let words = floating_words();
    let word = |at: u32| words.get(&at).copied().unwrap_or(0);
    let def = Definition { datum: 1, address: 0, format: TagFormat::Halo3, word: &word, tags: &NoTags };
    let s = crate::seam::Halo3Floats;
    assert!(s.claims(TagFormat::Halo3) && !s.claims(TagFormat::Halo2) && !s.claims(TagFormat::Halo1));
    let f = s.floater(ObjectKind::Vehicle, &def).expect("the bit and a box");
    assert_eq!(f.density, 0.5);
    assert!(s.floater(ObjectKind::Biped, &def).is_none());
    assert!(s.floater(ObjectKind::Crate, &def).is_none());
    // A biped's area at 0x360 and a crate's at 0xc4 give theirs.
    for (kind, at) in [(ObjectKind::Biped, 0x360u32), (ObjectKind::Crate, 0xc4), (ObjectKind::Scenery, 0xc8), (ObjectKind::Machine, 0x13c)] {
        let mut own = std::collections::HashMap::new();
        own.insert(at, 1u32);
        for (o, v) in [(4u32, 0.7f32), (0x14, -1.0), (0x18, -1.0), (0x1c, -1.0), (0x20, 1.0), (0x24, 1.0), (0x28, 1.0), (0x38, 5.0)] {
            own.insert(at + o, v.to_bits());
        }
        let word = |a: u32| own.get(&a).copied().unwrap_or(0);
        let def = Definition { word: &word, ..def };
        assert_eq!(s.floater(kind, &def).map(|f| (f.density, f.mass)), Some((0.7, 5.0)), "{kind:?}");
        assert!(s.floater(ObjectKind::Vehicle, &def).is_none(), "a vehicle's extension is elsewhere");
    }
    // Asked through the engine, none of them is given the half-under neutral
    // default: a claimed definition with no values has no lift.
    let sources = {
        let mut all = sim_objects::object_floats::FloaterSources::default();
        all.register(std::sync::Arc::new(crate::seam::Halo3Floats));
        all
    };
    for kind in [ObjectKind::Biped, ObjectKind::Crate, ObjectKind::Scenery, ObjectKind::Machine, ObjectKind::Item] {
        let r = sim_objects::object_floats::resolve(&sources, kind, &def);
        assert_eq!(r.source, sim_objects::object_floats::Source::Unlifted, "{kind:?}");
    }
    let blank = |_: u32| 0u32;
    let none = Definition { word: &blank, ..def };
    let r = sim_objects::object_floats::resolve(&sources, ObjectKind::Vehicle, &none);
    assert_eq!(r.source, sim_objects::object_floats::Source::Unlifted, "class none: not neutral");
    assert_eq!(r.floater.density, sim_objects::object_floats::NO_LIFT_DENSITY);
    // A vehicle of the extension at its defaults has none.
    let blank = |_: u32| 0u32;
    let def = Definition { word: &blank, ..def };
    assert!(s.floater(ObjectKind::Vehicle, &def).is_none());
}
