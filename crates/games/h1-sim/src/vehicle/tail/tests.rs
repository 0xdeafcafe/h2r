//! The common tail and the coast on hand-worked numbers. Bit-for-bit
//! agreement with Halo 1 is the oracle's (`tests/h1_oracle_vehicle_tail.rs`).

use h1_contract::physics::phys::{MassPoint, PoweredPoint};
use h1_contract::physics::tail::Suspension;

use super::*;
use crate::world::Plane;

fn point(flags: u32, radius: f32) -> MassPoint {
    MassPoint {
        name: "p".into(),
        powered: -1,
        node: 0,
        flags,
        relative_mass: 1.0,
        mass: 10.0,
        relative_density: 1.0,
        density: 1.0,
        position: [0.0; 3],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        friction_type: 0,
        friction_parallel_scale: 1.0,
        friction_perpendicular_scale: 1.0,
        radius,
    }
}

fn phys(points: Vec<MassPoint>) -> Phys {
    Phys {
        radius: -1.0,
        moment_scale: 1.0,
        mass: 20.0,
        center_of_mass: [0.0; 3],
        density: 1.0,
        gravity_scale: 1.0,
        ground_friction: 0.2,
        ground_depth: 0.02,
        ground_damp_fraction: 0.05,
        ground_normal_k1: 0.7,
        ground_normal_k0: 0.5,
        water_friction: 0.05,
        water_depth: 0.25,
        water_density: 1.0,
        air_friction: 0.005,
        moments: [1.0; 3],
        inertial_matrices: vec![[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]; 2],
        powered: Vec::new(),
        points,
    }
}

fn upright(z: f32) -> Pose {
    Pose { position: [0.0, 0.0, z], velocity: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], angular: [0.0; 3] }
}

fn grounded() -> Record {
    Record { flags: flag::GROUND, ..Record::default() }
}

#[test]
fn the_counters_count_air_and_ground_ticks_to_255() {
    let mut s = VehicleState::at_rest(2);
    (s.air_ticks, s.ground_ticks) = (4, 9);
    // In the air: one more air tick, the ground ticks zeroed.
    counters(&mut s, &[Record::default(), Record::default()]);
    assert_eq!((s.air_ticks, s.ground_ticks), (5, 0));
    // Held up by the antigravity: no air ticks, and still no ground.
    counters(&mut s, &[Record { flags: flag::HOVER, ..Record::default() }, Record::default()]);
    assert_eq!((s.air_ticks, s.ground_ticks), (0, 0));
    // On the ground: the ground ticks count, saturating.
    s.ground_ticks = 254;
    counters(&mut s, &[Record::default(), grounded()]);
    assert_eq!((s.air_ticks, s.ground_ticks), (0, 255));
    counters(&mut s, &[grounded(), grounded()]);
    assert_eq!((s.air_ticks, s.ground_ticks), (0, 255));
    s.air_ticks = 255;
    counters(&mut s, &[]);
    assert_eq!((s.air_ticks, s.ground_ticks), (255, 0));
}

#[test]
fn quantize_truncates_then_steps_down_below_the_bytes_fraction() {
    assert_eq!(quantize(0.0), 0);
    assert_eq!(quantize(1.0), 255);
    // 127.5 truncated; 127 / 255 is below a half.
    assert_eq!(quantize(0.5), 127);
    assert_eq!(quantize(0.25), 63);
    // Twice the byte's step is byte 2 exactly.
    assert_eq!(quantize(st(2.0 * ld(BYTE))), 2);
    assert_eq!(quantize(f32::NAN), 0);
    assert_eq!(quantize(-0.5), 0);
}

/// One suspension animation on a point at the centre of mass: the ray
/// runs from `compression - extension` above the point (1 up from a pose
/// at 1, at 2) down `2 (extension - compression)` (1.5), to 0.5.
fn wheel() -> TailWords {
    TailWords {
        graph: true,
        suspension_sound: true,
        suspension: vec![Suspension { point: 0, animation: 3, extension: -0.5, compression: 0.25 }],
        ..TailWords::default()
    }
}

#[test]
fn a_suspension_byte_is_the_mean_of_its_compression_and_the_last() {
    let p = phys(vec![point(0, 0.25)]);
    let mut s = VehicleState::at_rest(1);
    let mut events = Vec::new();
    // Ground at 0.875: `t = 1.125 / 1.5 = 0.75`, compression `2 (1 - t)`
    // = 0.5, the byte the mean 0.25 of it and 0.
    let sounded = suspension(&mut s, &upright(1.0), Some(&p), &wheel(), &Plane::ground(0.875), &mut events);
    assert_eq!(s.suspension[0], 63);
    // The rise of 0.5 is past 0.3: the sound at `(0.5 - 0.3) / 0.6`.
    let scale = st((0.5 - ld(SOUND_RISE)) * ld(SOUND_SCALE));
    assert!((scale - 1.0 / 3.0).abs() < 1e-6);
    assert!(sounded);
    assert_eq!(events, vec![StepEvent::Sound { sound: StepSound::Suspension, scale }]);

    // Ground at 1.25: `t = 0.5`, fully compressed; the byte the mean with
    // 63's fraction, the sound scaled by the rise from it (about 0.75).
    events.clear();
    let prev = ld(st(63.0 * ld(BYTE)));
    assert!(suspension(&mut s, &upright(1.0), Some(&p), &wheel(), &Plane::ground(1.25), &mut events));
    assert_eq!(s.suspension[0], quantize(st((1.0 + prev) * 0.5)));
    assert_eq!(events, vec![StepEvent::Sound { sound: StepSound::Suspension, scale: st(clamp01((st(1.0 - prev) as f64 - 0.3f32 as f64) * ld(SOUND_SCALE))) }]);
}

#[test]
fn a_falling_compression_or_no_sound_answers_0() {
    let p = phys(vec![point(0, 0.25)]);
    let mut s = VehicleState::at_rest(1);
    s.suspension[0] = 0xff;
    let mut events = Vec::new();
    // No ground: `t` 1, compression 0; 255 is exactly 1, the mean a half.
    assert!(!suspension(&mut s, &upright(1.0), Some(&p), &wheel(), &Plane::ground(-10.0), &mut events));
    assert_eq!(s.suspension[0], 127);
    // A rise with no sound named.
    s.suspension[0] = 0;
    let quiet = TailWords { suspension_sound: false, ..wheel() };
    assert!(!suspension(&mut s, &upright(1.0), Some(&p), &quiet, &Plane::ground(1.25), &mut events));
    assert_eq!(s.suspension[0], 127);
    assert_eq!(events, vec![]);
}

#[test]
fn a_skipped_suspension_entry_keeps_its_byte() {
    let p = phys(vec![point(0, 0.25)]);
    let mut s = VehicleState::at_rest(1);
    s.suspension = [9; 8];
    let mut t = wheel();
    t.suspension = vec![
        Suspension { point: -1, ..t.suspension[0] },
        Suspension { point: 1, ..t.suspension[0] },
        Suspension { animation: -1, ..t.suspension[0] },
        t.suspension[0],
    ];
    let mut events = Vec::new();
    suspension(&mut s, &upright(1.0), Some(&p), &t, &Plane::ground(0.875), &mut events);
    // The fourth: compression 0.5, meaned with byte 9's fraction.
    let fourth = quantize(st((0.5 + fraction(9)) * 0.5));
    assert_eq!(fourth, 68);
    assert_eq!(s.suspension, [9, 9, 9, fourth, 9, 9, 9, 9]);
    // No graph, or no phys: nothing read.
    let mut s = VehicleState::at_rest(1);
    assert!(!suspension(&mut s, &upright(1.0), Some(&p), &TailWords { graph: false, ..wheel() }, &Plane::ground(0.875), &mut events));
    assert!(!suspension(&mut s, &upright(1.0), None, &wheel(), &Plane::ground(0.875), &mut events));
    assert_eq!(s.suspension, [0; 8]);
}

#[test]
fn a_sharp_change_on_the_ground_crashes() {
    let both = TailWords { crash_damage: true, crash_sound: true, ..TailWords::default() };
    let mut events = Vec::new();
    // From 0.03 down to still: the change past 0.02, times 45.45.
    let pose = upright(0.0);
    crash(&pose, [0.0, 0.0, 0.03], &[Record::default(), grounded()], &both, &mut events);
    let scale = st((ld(0.03f32) - ld(CRASH)) * ld(CRASH_SCALE));
    assert!((scale - 0.4545).abs() < 1e-3);
    assert_eq!(
        events,
        vec![StepEvent::CollisionDamage { scale }, StepEvent::Sound { sound: StepSound::Crash, scale }]
    );
    // A large change is 1; the sound alone when the globals name no damage.
    events.clear();
    let sound = TailWords { crash_damage: false, ..both.clone() };
    crash(&pose, [1.0, 0.0, 0.0], &[grounded()], &sound, &mut events);
    assert_eq!(events, vec![StepEvent::Sound { sound: StepSound::Crash, scale: 1.0 }]);
    // In the air, under 0.02, or nothing named: none.
    events.clear();
    crash(&pose, [1.0, 0.0, 0.0], &[Record::default()], &both, &mut events);
    crash(&pose, [0.0, 0.0, 0.015], &[grounded()], &both, &mut events);
    crash(&pose, [1.0, 0.0, 0.0], &[grounded()], &TailWords::default(), &mut events);
    assert_eq!(events, vec![]);
}

#[test]
fn a_sliding_grounded_point_plays_its_materials_effect() {
    // The first point a hull's (metallic, no powered mass point), the
    // second a wheel's (ground friction), the third a lifting point's
    // (antigravity): no wheel.
    let mut p = phys(vec![
        point(1, 0.25),
        MassPoint { powered: 0, ..point(0, 0.25) },
        MassPoint { powered: 1, ..point(0, 0.25) },
    ]);
    p.powered = vec![
        PoweredPoint { name: "wheel".into(), flags: 1, antigravity: [0.0; 6] },
        PoweredPoint { name: "lift".into(), flags: 1 | 1 << 6, antigravity: [0.0; 6] },
    ];
    let t = TailWords { material_effects: true, ..TailWords::default() };
    // Sliding at 1.25 along (0.6, 0.8), 0.1 into flat stone at z 2.
    let slide = Record {
        flags: flag::GROUND,
        position: [1.0, 1.0, 2.0],
        tangent: [0.75, 1.0, 0.0],
        plane: [0.0, 0.0, 1.0, 2.0],
        material: 2,
        depth: 0.1,
        ..Record::default()
    };
    let slow = Record { tangent: [0.01, 0.0, 0.0], ..slide };
    let air = Record { flags: 0, ..slide };
    let still = [0.0; 3];
    let mut events = Vec::new();
    material_effects(&[slide, slide, slide], &p, still, &t, &mut events);
    material_effects(&[slow, air, air], &p, still, &t, &mut events);
    assert_eq!(events.len(), 3);
    let StepEvent::MaterialEffect { material, position, direction, scale, wheel, .. } = events[0].clone() else {
        panic!("a material effect: {:?}", events[0]);
    };
    assert_eq!(material, Some("hard_terrain_stone"));
    // Just above the surface: `(depth - radius) + 0.003` along the normal.
    let e = (ld(0.1f32) - ld(0.25f32)) + ld(LIFT);
    assert_eq!(position, [1.0, 1.0, st(e + 2.0)]);
    assert!((position[2] - 1.853).abs() < 1e-6);
    // Half the normal, and the slide's direction times `cos 30`.
    assert!((direction[0] - 0.866_025_4 * 0.6).abs() < 1e-6 && (direction[1] - 0.866_025_4 * 0.8).abs() < 1e-6);
    assert_eq!(direction[2], 0.5);
    assert_eq!((scale, wheel), (1.0, None), "the hull point rides no powered mass point");
    let StepEvent::MaterialEffect { metallic, .. } = events[0].clone() else { panic!() };
    assert!(metallic, "the hull point is metallic: `0x37330` plays its kind 10");
    let StepEvent::MaterialEffect { wheel, metallic, .. } = events[1].clone() else { panic!() };
    assert_eq!(wheel, Some(0), "the first wheel");
    assert!(!metallic, "a tyre plays kind 9");
    let StepEvent::MaterialEffect { wheel, .. } = events[2].clone() else { panic!() };
    assert_eq!(wheel, None, "a lifting point is no wheel");

    // The slide across the forward and the vehicle's speed, per second.
    events.clear();
    let along = Record { forward: [0.6, 0.8, 0.0], ..slide };
    let athwart = Record { forward: [0.8, -0.6, 0.0], ..slide };
    material_effects(&[slide, along], &p, [0.3, 0.4, 0.0], &t, &mut events);
    material_effects(&[slide, athwart], &p, [0.3, 0.4, 0.0], &t, &mut events);
    let read: Vec<(u8, f32, f32)> = events
        .iter()
        .map(|e| match e {
            StepEvent::MaterialEffect { point, slip, speed, .. } => (*point, *slip, *speed),
            _ => panic!("{e:?}"),
        })
        .collect();
    assert_eq!(read.iter().map(|r| r.0).collect::<Vec<_>>(), [0, 1, 0, 1], "each effect names its mass point");
    assert!(read.iter().all(|r| (r.2 - 15.0).abs() < 1e-4), "0.5 a tick is 15 a second: {read:?}");
    assert!(read[1].1.abs() < 1e-4, "along its forward, no slide across it: {read:?}");
    assert!((read[3].1 - 37.5).abs() < 1e-3, "athwart, all 1.25 a tick across it: {read:?}");

    // None named: nothing.
    events.clear();
    material_effects(&[slide, slide], &p, still, &TailWords::default(), &mut events);
    assert_eq!(events, vec![]);
}

#[test]
fn the_coast_damps_moves_and_turns_until_the_timer_runs_out() {
    let mut s = VehicleState::at_rest(0);
    s.rest_ticks = 2;
    let mut pose = upright(1.0);
    pose.velocity = [1.0, 0.0, 0.0];
    pose.angular = [0.0, 0.0, 0.5];
    coast(&mut s, &mut pose);
    let k = ld(COAST);
    assert_eq!(s.rest_ticks, 1);
    assert_eq!(pose.velocity, [st(k), 0.0, 0.0]);
    assert_eq!(pose.angular, [0.0, 0.0, st(0.5 * k)]);
    assert_eq!(pose.position, [st(k), 0.0, 1.0]);
    // A turn of `0.5 k` about up: forward swings left, up stays.
    let a = f64::from(st(0.5 * k));
    assert!((f64::from(pose.forward[0]) - a.cos()).abs() < 1e-6 && (f64::from(pose.forward[1]) - a.sin()).abs() < 1e-6);
    assert_eq!(pose.up, [0.0, 0.0, 1.0]);

    // The last tick zeroes the velocities after moving by them.
    coast(&mut s, &mut pose);
    assert_eq!(s.rest_ticks, 0);
    assert_eq!((pose.velocity, pose.angular), ([0.0; 3], [0.0; 3]));
    assert_eq!(pose.position[0], st(ld(st(k * k)) + k));
}
