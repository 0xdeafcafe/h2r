//! The biped routines on invented bipeds (no game data). The oracle
//! (`tests/h1_oracle_biped.rs`) holds them to Halo 1's own bit for bit.

use super::*;
use crate::physics::GRAVITY;
use crate::world::Plane;

/// A cyborg-like biped: the player bit and bit 9 only, turning at pi
/// radians a second, a stationary threshold of cos 30 degrees, a jump of
/// 0.08 a tick.
fn cyborg() -> Definition {
    Definition {
        flags: 0x202,
        unit_flags: 0,
        moving_turning_speed: std::f32::consts::PI,
        stationary_turning: 0.866_025_4,
        jump_velocity: 0.08,
        flight: [0.0; 4],
        angular_maximum: [0.0; 2],
    }
}

/// A sentinel-like flier: a bank of 0.6 eased over a second either way,
/// no pitch ratio, turning at most 3 radians a second (0.1 a tick) and
/// accelerating 18 (0.02 a tick squared).
fn flier() -> Definition {
    Definition {
        flags: definition_flag::FLYING,
        flight: [0.6, 1.0, 1.0, 0.0],
        angular_maximum: [3.0, 18.0],
        ..cyborg()
    }
}

fn standing() -> Biped {
    let mut b = Biped { frame: Frame::default(), state: BipedState::default() };
    b.frame.animation_state = 1;
    b
}

fn close(a: [f32; 3], b: [f32; 3], eps: f32) -> bool {
    a.iter().zip(&b).all(|(x, y)| (x - y).abs() <= eps)
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[test]
fn normalize_answers_zero_for_a_tiny_length_and_leaves_the_vector() {
    // `0x1114f`, `0x110f4`: under 1e-4 the length is dropped for 0.0.
    let mut v = [3e-5, 0.0, 4e-5];
    assert_eq!(vector::normalize(&mut v), 0.0);
    assert_eq!(v, [3e-5, 0.0, 4e-5]);
    let mut v = [3e-5, 4e-5, 9.0];
    assert_eq!(vector::normalize2(&mut v), 0.0);
    assert_eq!(v, [3e-5, 4e-5, 9.0]);
    let mut v = [3.0, 0.0, 4.0];
    assert_eq!(vector::normalize(&mut v), 5.0);
    assert_eq!(v, [0.6, 0.0, 0.8]);
    let mut v = [3.0, 4.0, 9.0];
    assert_eq!(vector::normalize2(&mut v), 5.0);
    assert_eq!(v, [0.6, 0.8, 9.0]);
}

#[test]
fn cross_is_the_second_operand_crossed_with_the_first() {
    // `0x11270`: `edx x ecx`.
    assert_eq!(vector::cross([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), [0.0, 0.0, 1.0]);
    assert_eq!(vector::cross([0.0, 1.0, 0.0], [1.0, 0.0, 0.0]), [0.0, 0.0, -1.0]);
}

#[test]
fn the_climbing_turn_is_ten_degrees_exactly_as_the_double_holds_it() {
    assert_eq!(f64::from(orient::CLIMB_TURN).to_bits(), 0x3fc6_5718_4000_0000);
}

#[test]
fn an_upright_biped_flattens_its_forward_and_stands_on_the_worlds_up() {
    let mut b = standing();
    b.frame.forward = [0.6, 0.0, 0.8];
    b.frame.up = [0.0, -0.8, 0.6];
    orient::orient(&mut b, &cyborg());
    assert_eq!(b.frame.forward, [1.0, 0.0, 0.0]);
    assert_eq!(b.frame.up, [0.0, 0.0, 1.0]);
    // Straight up: no length once flattened, the world's forward.
    b.frame.forward = [0.0, 0.0, 1.0];
    orient::orient(&mut b, &cyborg());
    assert_eq!(b.frame.forward, orient::FORWARD);
}

#[test]
fn a_limp_biped_on_the_ground_turns_up_onto_the_surface() {
    let mut b = standing();
    b.frame.limp = true;
    let n = [0.0, 0.6, 0.8];
    b.state.normal = n;
    orient::orient(&mut b, &cyborg());
    assert!(close(b.frame.up, n, 1e-5), "{:?}", b.frame.up);
    assert!(dot(b.frame.forward, b.frame.up).abs() < 1e-5);
    // Airborne, it stands upright instead.
    let mut b = standing();
    b.frame.limp = true;
    b.state.normal = n;
    b.state.flags = flag::AIRBORNE;
    b.frame.up = [0.0, 0.6, 0.8];
    orient::orient(&mut b, &cyborg());
    assert_eq!(b.frame.up, orient::UP);
}

#[test]
fn a_climbing_biped_turns_up_toward_its_surface_ten_degrees_a_tick() {
    let def = Definition { flags: definition_flag::CLIMBS, ..cyborg() };
    let mut b = standing();
    b.state.ground = 7;
    b.state.normal = [1.0, 0.0, 0.0];
    orient::orient(&mut b, &def);
    let turned = dot(b.frame.up, orient::UP).acos().to_degrees();
    assert!((turned - 10.0).abs() < 1e-3, "{turned}");
    assert!(dot(b.frame.forward, b.frame.up).abs() < 1e-5);
    // Eight more bring it onto the wall (to the rounding of nine turns).
    for _ in 0..8 {
        orient::orient(&mut b, &def);
    }
    let mut up = b.frame.up;
    vector::normalize(&mut up);
    assert!(close(up, [1.0, 0.0, 0.0], 1e-4), "{up:?}");
    // No surface: up stays as it is.
    let mut b = standing();
    b.frame.up = [0.0, 0.6, 0.8];
    b.frame.forward = [1.0, 0.0, 0.0];
    orient::orient(&mut b, &def);
    assert_eq!(b.frame.up, [0.0, 0.6, 0.8]);
}

#[test]
fn a_flying_biped_banks_its_up_about_forward() {
    let def = Definition { flags: definition_flag::FLYING, ..cyborg() };
    let mut b = standing();
    b.state.bank = std::f32::consts::FRAC_PI_6;
    orient::orient(&mut b, &def);
    // Forward x, up z: the side vector is forward x up (-y), and a
    // positive bank turns up toward it by 30 degrees.
    assert!(close(b.frame.up, [0.0, -0.5, 0.866_025_4], 1e-6), "{:?}", b.frame.up);
}

#[test]
fn the_turn_mode_follows_the_animation_turn_table() {
    let modes: Vec<u8> = (-1..=8).map(turn_mode).collect();
    assert_eq!(modes, [2, 0, 2, 0, 0, 1, 1, 1, 1, 2]);
}

#[test]
fn a_standing_biped_asks_to_turn_toward_a_facing_past_its_threshold() {
    let def = cyborg();
    let mut b = standing();
    // 90 degrees left of forward: forward is clockwise of it.
    b.frame.desired_facing = [0.0, 1.0, 0.0];
    let mut r = [0u8; 2];
    facing::facing(&mut b, &def, &mut r);
    assert_eq!(r[0], 2);
    assert_eq!(b.frame.forward, [1.0, 0.0, 0.0]);
    b.frame.desired_facing = [0.0, -1.0, 0.0];
    let mut r = [0u8; 2];
    facing::facing(&mut b, &def, &mut r);
    assert_eq!(r[0], 3);
    // Inside the threshold, or with nothing playing, no request.
    for (facing_to, state) in [([1.0, 0.1, 0.0], 1), ([0.0, 1.0, 0.0], 0), ([0.0, 1.0, 0.0], 5)] {
        b.frame.desired_facing = facing_to;
        b.frame.animation_state = state;
        let mut r = [0u8; 2];
        facing::facing(&mut b, &def, &mut r);
        assert_eq!(r[0], 0, "{facing_to:?} state {state}");
    }
    // Behind: the animation turn byte picks the side.
    b.frame.animation_state = 1;
    b.frame.desired_facing = [-1.0, 0.01, 0.0];
    b.frame.animation_turn = 3;
    let mut r = [0u8; 2];
    facing::facing(&mut b, &def, &mut r);
    assert_eq!(r[0], 3);
}

#[test]
fn a_moving_biped_turns_a_ticks_share_of_its_speed_and_snaps_on_arrival() {
    let def = cyborg();
    let mut b = standing();
    b.state.turn_mode = 1;
    b.frame.desired_facing = [0.0, 1.0, 0.0];
    let mut r = [0u8; 2];
    facing::facing(&mut b, &def, &mut r);
    assert_eq!(r[0], 0);
    let step = std::f32::consts::PI / 30.0;
    assert!(close(b.frame.forward, [step.cos(), step.sin(), 0.0], 1e-6), "{:?}", b.frame.forward);
    for _ in 0..20 {
        facing::facing(&mut b, &def, &mut r);
    }
    assert_eq!(b.frame.forward, [0.0, 1.0, 0.0]);
    assert_eq!(b.frame.up, orient::UP);
}

#[test]
fn a_flying_biped_turns_to_its_facing_within_its_maxima_and_stops_on_it() {
    let def = flier();
    let mut b = standing();
    b.frame.desired_facing = [0.0, 1.0, 0.0];
    let mut r = [0u8; 2];
    let mut ticks = 0;
    while b.frame.forward != [0.0, 1.0, 0.0] {
        let before = b.frame.forward;
        facing::facing(&mut b, &def, &mut r);
        ticks += 1;
        assert!(ticks < 40, "still turning: {:?}", b.frame);
        // Counterclockwise, about z, a tick's turn at most 0.1.
        let w = b.frame.angular;
        let spin = dot(w, w).sqrt();
        assert!(spin <= 0.1 + 1e-6 && w[2] >= 0.0, "tick {ticks}: {w:?}");
        let turned = dot(before, b.frame.forward).clamp(-1.0, 1.0).acos();
        assert!(turned <= 0.1 + 1e-4, "tick {ticks}: turned {turned}");
    }
    // A quarter turn at 0.1 a tick, 5 ticks each way to reach it: about
    // 21 ticks; on arrival the angular velocity stops.
    assert!((18..=24).contains(&ticks), "{ticks}");
    assert_eq!(b.frame.angular, [0.0; 3]);
    assert_eq!(r[0], 0, "a flier asks for no turn");
}

#[test]
fn a_still_flier_facing_inside_its_threshold_holds_its_forward() {
    let def = flier();
    let mut b = standing();
    b.frame.desired_facing = [0.95, 0.312_25, 0.0];
    facing::facing(&mut b, &def, &mut [0; 2]);
    assert_eq!(b.frame.forward, [1.0, 0.0, 0.0]);
    assert_eq!(b.frame.angular, [0.0; 3]);
    // Moving, it turns toward the facing.
    b.frame.velocity = [0.1, 0.0, 0.0];
    facing::facing(&mut b, &def, &mut [0; 2]);
    assert!(b.frame.forward[1] > 0.0, "{:?}", b.frame.forward);
}

#[test]
fn a_flier_banks_toward_the_side_of_its_facing_and_eases_back() {
    // No angular acceleration: forward takes the target at once.
    let def = Definition { angular_maximum: [3.0, 0.0], ..flier() };
    let mut b = standing();
    b.frame.desired_facing = [0.0, -1.0, 0.0];
    b.frame.throttle = [1.0, 0.0, 0.0];
    facing::facing(&mut b, &def, &mut [0; 2]);
    assert_eq!(b.frame.forward, [0.0, -1.0, 0.0]);
    // The share, 10/3 of the side, is held to 1.5: a goal of 0.9, a
    // thirtieth of the way there over the one-second apply time.
    assert!((b.state.bank - 0.03).abs() < 1e-7, "{}", b.state.bank);
    // Up is banked about the new forward (`0x478d0`).
    assert!(b.frame.up[0] != 0.0 && b.frame.up[2] > 0.99, "{:?}", b.frame.up);
    // Facing it now: no side, the bank eases a thirtieth back to 0.
    facing::facing(&mut b, &def, &mut [0; 2]);
    assert!((b.state.bank - 0.029).abs() < 1e-6, "{}", b.state.bank);
}

#[test]
fn a_profile_accelerates_coasts_and_brakes_and_mirrors_a_negative_error() {
    let p = facing::Profile::build(1.0, 0.0, 0.1, 0.02);
    assert!(!p.done);
    assert_eq!((p.a1, p.a2), (-0.02, 0.02));
    for (got, want) in [(p.t1, 5.0), (p.coast, 5.0), (p.t2, 5.0)] {
        assert!((got - want).abs() < 1e-5, "{p:?}");
    }
    let m = facing::Profile::build(-1.0, 0.0, 0.1, 0.02);
    assert_eq!((m.x0, m.a1, m.t1, m.coast, m.a2, m.t2), (-1.0, 0.02, p.t1, p.coast, -0.02, p.t2));
    // A tick of it from rest.
    let (done, x, v) = p.run(1.0, 1.0, 0.0);
    assert!(!done);
    assert!((x - 0.99).abs() < 1e-7 && (v + 0.02).abs() < 1e-7, "{x} {v}");
    // Rebuilt each tick, it settles in 16 and never passes the most rate.
    let (mut x, mut v) = (1.0, 0.0);
    let mut ticks = 0;
    loop {
        let (done, nx, nv) = facing::Profile::build(x, v, 0.1, 0.02).run(1.0, x, v);
        (x, v) = (nx, nv);
        ticks += 1;
        assert!(v.abs() <= 0.1 + 1e-6, "tick {ticks}: {v}");
        if done {
            break;
        }
        assert!(ticks < 30);
    }
    assert_eq!(ticks, 16);
    assert!(x.abs() < 1e-3 && v.abs() < 1e-3, "{x} {v}");
    // Settled from the start.
    assert!(facing::Profile::build(0.0005, -0.0005, 0.1, 0.02).run(1.0, 0.0005, -0.0005).0);
}

#[test]
fn the_shorter_profile_is_slowed_to_end_with_the_longer() {
    let mut p = facing::Profile::build(1.0, 0.0, 0.1, 0.02);
    let mut q = facing::Profile::build(0.25, 0.0, 0.1, 0.02);
    let total = |p: &facing::Profile| p.t1 + p.coast + p.t2;
    assert!(total(&q) < total(&p) - 7.0);
    facing::sync(&mut p, &mut q, 0.02);
    assert!((total(&q) - total(&p)).abs() < 1e-4, "{p:?} {q:?}");
    assert!(q.t1 < 1.0 && q.t1 == q.t2, "{q:?}");
}

#[test]
fn the_jump_lifts_the_velocity_along_up_to_the_jump_speed() {
    let def = cyborg();
    let mut b = standing();
    b.frame.velocity = [0.1, 0.0, -0.02];
    let mut stages = FreePlane::new(0.0);
    assert!(jump::jump(&mut b, &def, &Globals::default(), &mut stages));
    assert_eq!(b.frame.velocity, [0.1, 0.0, 0.08]);
    assert_eq!(b.state.flags & flag::AIRBORNE, flag::AIRBORNE);
    assert_eq!(b.state.ground, u32::MAX);
    assert_eq!(stages.effects, [0, 1]);
    // Airborne, or the word at 1: refused.
    assert!(!jump::jump(&mut b, &def, &Globals::default(), &mut stages));
    let mut b = standing();
    b.state.action = 1;
    assert!(!jump::jump(&mut b, &def, &Globals::default(), &mut stages));
    // Already rising faster: launched, the velocity kept.
    let mut b = standing();
    b.frame.velocity = [0.0, 0.0, 0.5];
    assert!(jump::jump(&mut b, &def, &Globals::default(), &mut stages));
    assert_eq!(b.frame.velocity, [0.0, 0.0, 0.5]);
}

#[test]
fn a_players_jump_loses_to_stun_and_the_cheat_multiplies_it() {
    let def = cyborg();
    let globals = Globals { jump_penalty: 0.5, super_jump: true, ..Globals::default() };
    let mut b = standing();
    // No player: neither applies.
    assert_eq!(jump::speed(&b, &def, &globals), 0.08);
    b.frame.player = 3;
    b.frame.stun = 0.5;
    assert_eq!(jump::speed(&b, &def, &globals), 0.08 * 0.75 * 4.0);
}

#[test]
fn the_step_with_unported_stages_changes_nothing() {
    let def = cyborg();
    let mut b = standing();
    b.frame.desired_facing = [0.0, -1.0, 0.0];
    let before = b;
    let mut copy = b;
    assert_eq!(update(&mut copy, &def, &Globals::default(), &mut Gaps, &mut Plane::ground(0.0)), Err(PHYSICS));
    b.frame.parented = true;
    assert_eq!(update(&mut b, &def, &Globals::default(), &mut Gaps, &mut Plane::ground(0.0)), Err(SEATED));
    assert_eq!(b.frame.forward, before.frame.forward);
}

#[test]
fn a_jump_on_the_free_plane_rises_and_lands_where_halo_1s_gravity_says() {
    let def = cyborg();
    let mut b = standing();
    let mut stages = FreePlane::new(0.0);
    let globals = Globals::default();
    let mut world = Plane::ground(0.0);
    // Tick 0 launches; from tick 1 the plane moves it.
    stages.jump = true;
    update(&mut b, &def, &globals, &mut stages, &mut world).unwrap();
    assert_eq!(b.frame.velocity[2], 0.08);
    let mut top = 0.0f32;
    let mut ticks = 0;
    while b.state.flags & flag::AIRBORNE != 0 {
        update(&mut b, &def, &globals, &mut stages, &mut world).unwrap();
        top = top.max(b.frame.position[2]);
        ticks += 1;
        assert!(ticks < 200, "never landed");
    }
    // About 2 v / g ticks up and down, and v^2 / 2g high.
    let flight = 2.0 * 0.08 / GRAVITY;
    assert!((ticks as f32 - flight).abs() <= 2.0, "{ticks} ticks, {flight} expected");
    let height = 0.08 * 0.08 / (2.0 * GRAVITY);
    // The ticks' sum falls short of the curve by about half a tick's rise.
    assert!((top - height).abs() < 0.06, "{top} high, {height} expected");
    assert_eq!(b.frame.position[2], 0.0);
    assert_eq!(stages.effects, [0, 1]);
}

/// A move block on flat ground at rest, with no slope effect at z 0.
fn flat_move() -> walk::Move {
    walk::Move {
        flags: 0,
        position: [0.0; 3],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        velocity: [0.0; 3],
        rise: 0.0,
        desired: [0.0; 3],
        blend: 0.0,
        acceleration: 1.0,
        air_acceleration: 0.0,
        height: 0.0,
        radius: 0.2,
        ledge: [f32::MAX, 0.0],
        slope: [0.5, -0.5, -0.7, 0.5, 0.5, 0.7, 0.25],
        normal: [0.0, 0.0, 1.0],
        ground: 1,
    }
}

#[test]
fn the_set_target_is_the_desired_velocity_turned_by_forward() {
    let m = walk::Move { flags: walk::flag::SET, forward: [0.0, 1.0, 0.0], desired: [1.0, 0.0, 0.5], ..flat_move() };
    let t = walk::target(&m);
    assert_eq!(t.velocity, [0.0, 1.0, 0.5]);
    assert_eq!(t.heading, [0.0, 1.0]);
    assert_eq!(t.flags, 0);
}

#[test]
fn in_the_air_the_change_is_held_to_the_air_acceleration_and_gravity_pulls() {
    let m = walk::Move {
        flags: walk::flag::AIRBORNE | walk::flag::SECOND,
        desired: [1.0, 0.0, 0.0],
        velocity: [0.0, 0.0, 0.05],
        air_acceleration: 0.1,
        ..flat_move()
    };
    let t = walk::target(&m);
    assert!(close(t.velocity, [0.1, 0.0, 0.05 - GRAVITY], 1e-7), "{:?}", t.velocity);
    assert_eq!(t.flags, walk::out::FALLS);
    assert_eq!(t.heading, [0.0; 2]);
}

#[test]
fn on_flat_ground_the_walk_reaches_the_desired_speed_and_pushes_into_the_ground() {
    let m = walk::Move { desired: [0.1, 0.0, 0.0], ..flat_move() };
    let t = walk::target(&m);
    assert!(close(t.velocity, [0.1, 0.0, -walk::PUSH], 1e-7), "{:?}", t.velocity);
    assert_eq!(t.flags, 0);
    assert!(close([t.heading[0], t.heading[1], 0.0], [0.1, 0.0, 0.0], 1e-7));
}

#[test]
fn the_walks_change_is_held_to_the_acceleration_and_may_fall() {
    let m = walk::Move { desired: [0.1, 0.0, 0.0], acceleration: 0.01, ..flat_move() };
    let t = walk::target(&m);
    assert!(close(t.velocity, [0.01, 0.0, -walk::PUSH], 1e-7), "{:?}", t.velocity);
    let m = walk::Move { flags: walk::flag::SECOND, ..m };
    let t = walk::target(&m);
    assert_eq!(t.flags, walk::out::FALLS);
    assert!(close(t.velocity, [0.01, 0.0, -walk::PUSH - GRAVITY], 1e-7), "{:?}", t.velocity);
}

#[test]
fn uphill_past_the_cutoff_the_speed_takes_the_uphill_scale() {
    // A 45 degree ramp rising along x: the way on is (1, 0, 1) / sqrt 2,
    // above the uphill cutoff's sine 0.7, so the speed is 0.1 x 0.25.
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let m = walk::Move { desired: [0.1, 0.0, 0.0], normal: [-s, 0.0, s], ..flat_move() };
    let t = walk::target(&m);
    let want = [0.025 * s + walk::PUSH * s, 0.0, 0.025 * s - walk::PUSH * s];
    assert!(close(t.velocity, want, 1e-6), "{:?} against {want:?}", t.velocity);
}

#[test]
fn a_flying_bipeds_target_is_the_desired_velocity_in_its_frame_with_no_gravity() {
    let m = walk::Move { flags: walk::flag::FLYING, desired: [0.1, 0.05, 0.02], ..flat_move() };
    let t = walk::target(&m);
    assert!(close(t.velocity, [0.1, 0.05, 0.02], 1e-7), "{:?}", t.velocity);
    assert_eq!((t.flags, t.heading), (walk::moved::NO_GROUND, [0.0; 2]));
    // Facing straight up, left comes from the world's forward (0x47eb7):
    // left is -y, up is x.
    assert_eq!(walk::frame([0.0, 0.0, 1.0]), ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0]));
    let m = walk::Move { forward: [0.0, 0.0, 1.0], desired: [0.1, 0.0, 0.0], acceleration: 0.04, ..m };
    let t = walk::target(&m);
    assert!(close(t.velocity, [0.0, 0.0, 0.04], 1e-7), "{:?}", t.velocity);
}

#[test]
fn the_rider_is_the_owner_moving_most_unlike_the_biped_and_a_ridable_machine_rides() {
    use crate::biped::collide::Record;
    use crate::world::{Contact, Feature, Hit, ObjectInfo, World};
    struct Objects;
    impl World for Objects {
        fn ray(&self, _: [f32; 3], _: [f32; 3]) -> Option<Hit> {
            None
        }
        fn gather(&mut self, _: [f32; 3], _: f32) -> bool {
            false
        }
        fn test(&self, _: [f32; 3]) -> Option<Contact> {
            None
        }
        fn sweep(&self, _: [f32; 3], _: [f32; 3]) -> Option<Hit> {
            None
        }
        fn water_depth(&self, _: [f32; 3]) -> Option<f32> {
            None
        }
        fn location(&self, _: [f32; 3]) -> (u32, i16) {
            (u32::MAX, -1)
        }
        fn bounds(&self) -> ([f32; 3], [f32; 3]) {
            ([0.0; 3], [0.0; 3])
        }
        fn object(&self, owner: u32) -> Option<ObjectInfo> {
            match owner {
                1 => Some(ObjectInfo { header_type: 6, kind: 0, velocity: [0.5, 0.0, 0.0], rides: false }),
                2 => Some(ObjectInfo { header_type: 7, kind: 1, velocity: [0.1, 0.0, 0.0], rides: true }),
                3 => Some(ObjectInfo { header_type: 6, kind: 0, velocity: [0.9, 0.0, 0.0], rides: false }),
                _ => None,
            }
        }
    }
    let rec = |owner| Record { t: 0.0, point: [0.0; 3], plane: [0.0, 0.0, 1.0, 0.0], feature: Feature { owner, ..Feature::STRUCTURE } };
    // Kind 1 is taken over a faster other, and kept over a later one.
    assert_eq!(walk::riding(&[rec(1), rec(2), rec(3), rec(9)], [0.0; 3], &Objects), (2, 2));
    assert_eq!(walk::riding(&[rec(1), rec(3)], [0.0; 3], &Objects), (3, u32::MAX));
    assert_eq!(walk::riding(&[rec(u32::MAX)], [0.0; 3], &Objects), (u32::MAX, u32::MAX));
}

/// The cyborg's move words, invented.
fn cyborg_tag() -> drive::Tag {
    drive::Tag {
        maximum_velocity: 0.1,
        sidestep_velocity: 0.08,
        acceleration: 0.5,
        deceleration: 0.25,
        crouch_velocity: 0.5,
        slope: [0.5, -0.5, -0.7, 0.5, 0.5, 0.7, 0.25],
        collision: [0.7, 0.4, 0.2],
        crouch_transition: 0.25,
        hurt: 0.0,
        // Soft and hard landing times; soft, hard and hardest speeds.
        landing: [0.5, 1.0, 3.0, 6.0, 12.0],
    }
}

fn run_globals() -> Globals {
    let mut g = Globals::default();
    g.player.run = [2.0, 1.0, 1.5];
    g.player.sneak = [1.0, 0.5, 0.75];
    g.player.run_acceleration = 3.0;
    g.player.sneak_acceleration = 1.5;
    g.player.airborne_acceleration = 0.6;
    g.player.walking_speed = 1.0;
    g
}

fn block(b: &mut Biped, def: &Definition, requests: &mut Requests) -> Result<Option<walk::Move>, &'static str> {
    drive::block(b, def, &cyborg_tag(), &run_globals(), 7, requests, &mut FreePlane::new(0.0))
}

#[test]
fn player_physics_turns_the_throttle_into_the_run_speed_a_tick() {
    let def = cyborg();
    let mut b = standing();
    b.frame.animation_state = 0;
    b.frame.throttle = [1.0, 0.0, 0.0];
    b.frame.desired_facing = [0.0, 1.0, 0.0];
    b.frame.position = [1.0, 2.0, 3.0];
    b.frame.player = 1;
    let mut requests = [0, 0];
    let m = block(&mut b, &def, &mut requests).unwrap().unwrap();
    assert_eq!(requests[0], 4);
    assert!(close(m.desired, [2.0 / 30.0, 0.0, 0.0], 1e-7), "{:?}", m.desired);
    assert!((m.acceleration - 3.0 / 30.0).abs() < 1e-7);
    assert!((m.air_acceleration - 0.6 / 30.0).abs() < 1e-7);
    // Control flag bit 8 clear: the frame is the desired facing.
    assert_eq!(m.forward, [0.0, 1.0, 0.0]);
    // The pill: the centre raised by the radius; a player's height
    // between the spheres.
    assert!(close(m.position, [1.0, 2.0, 3.2], 1e-6), "{:?}", m.position);
    assert!((m.height - (0.7 - 0.4)).abs() < 1e-6, "{}", m.height);
    assert_eq!(m.flags, 0);
    // In animation state 1 the forward speed is the walking speed.
    b.frame.animation_state = 1;
    let m = block(&mut b, &def, &mut requests).unwrap().unwrap();
    assert!(close(m.desired, [1.0 / 30.0, 0.0, 0.0], 1e-7), "{:?}", m.desired);
}

/// An AI biped (the campaign Elite, no player bit) moves by the root
/// motion; with a player in it, it takes the player's run speed.
#[test]
fn a_player_in_an_ai_biped_runs_at_the_players_speed() {
    let def = Definition { flags: 0x200, ..cyborg() };
    let throttle = |player| {
        let mut b = standing();
        b.frame.animation_state = 0;
        b.frame.throttle = [1.0, 0.0, 0.0];
        b.frame.desired_facing = [0.0, 1.0, 0.0];
        b.frame.player = player;
        let m = block(&mut b, &def, &mut [0, 0]).unwrap().unwrap();
        (m.desired, m.acceleration)
    };
    let (desired, acceleration) = throttle(u32::MAX);
    assert_eq!(desired, [0.0; 3], "no root motion, no player: no speed");
    assert_eq!(acceleration, f32::MAX);
    let (desired, acceleration) = throttle(1);
    assert!(close(desired, [2.0 / 30.0, 0.0, 0.0], 1e-7), "{desired:?}");
    assert!((acceleration - 3.0 / 30.0).abs() < 1e-7);
}

#[test]
fn the_move_request_follows_the_throttle_and_the_stun() {
    let def = cyborg();
    let mut b = standing();
    b.frame.throttle = [0.1, -0.5, 0.0];
    let mut requests = [0, 0];
    block(&mut b, &def, &mut requests).unwrap();
    assert_eq!(requests[0], 7);
    b.frame.stun = 0.5;
    block(&mut b, &def, &mut requests).unwrap();
    assert_eq!(requests[0], 11);
    b.frame.throttle = [-0.5, 0.1, 0.0];
    b.frame.stun = 0.0;
    block(&mut b, &def, &mut requests).unwrap();
    assert_eq!(requests[0], 5);
}

#[test]
fn the_crouch_moves_by_its_transition_and_sets_the_block_flags() {
    let def = cyborg();
    let mut b = standing();
    b.frame.animation_state = 3;
    let m = block(&mut b, &def, &mut [0, 0]).unwrap().unwrap();
    assert_eq!(b.frame.crouch, 0.25);
    assert_eq!(m.flags, walk::flag::CROUCHING | walk::flag::CROUCH_ONLY);
    // In the air the crouch moves the centre.
    b.state.flags |= flag::AIRBORNE;
    let m = block(&mut b, &def, &mut [0, 1]).unwrap().unwrap();
    assert_eq!(b.frame.crouch, 0.5);
    assert!((m.rise - 0.3 * 0.25).abs() < 1e-7, "{}", m.rise);
    assert_eq!(m.flags, walk::flag::CROUCHING | walk::flag::AIRBORNE);
}

#[test]
fn a_live_frame_with_the_crouch_held_crouches_and_released_stands_again() {
    use sim_objects::steps::Motion;
    let def = cyborg();
    let mut b = standing();
    // The host's crouch request is Halo 1's crouch state (3): the crouch
    // rises by the `bipd`'s transition, with nothing of Halo 2's added.
    b.frame.animation_state = crate::host::frame(&Motion { crouch_held: true, ..Motion::default() }).animation_state;
    block(&mut b, &def, &mut [0, 1]).unwrap().unwrap();
    block(&mut b, &def, &mut [0, 1]).unwrap().unwrap();
    assert_eq!(b.frame.crouch, 0.5);
    b.frame.animation_state = crate::host::frame(&Motion::default()).animation_state;
    block(&mut b, &def, &mut [0, 0]).unwrap().unwrap();
    assert_eq!(b.frame.crouch, 0.25, "released: back toward standing");
}

#[test]
fn the_word_at_one_wants_no_velocity() {
    let def = cyborg();
    let mut b = standing();
    b.state.action = 1;
    b.frame.throttle = [1.0, 0.0, 0.0];
    let mut requests = [0, 0];
    let m = block(&mut b, &def, &mut requests).unwrap().unwrap();
    assert_eq!((m.desired, m.blend, requests[0]), ([0.0; 3], 1.0, 0));
}

#[test]
fn the_speed_variance_scales_by_the_difficulty_row_and_a_held_limp_biped_does_nothing() {
    let def = Definition { flags: cyborg().flags | drive::tag_flag::RANDOM_SPEED, ..cyborg() };
    let mut b = standing();
    // No difficulty table: `0xfaed0` answers 1, the variance is the
    // handle's share.
    assert!(block(&mut b, &def, &mut [0, 0]).is_ok());
    b.frame.variance_off = true;
    assert!(block(&mut b, &def, &mut [0, 0]).is_ok());
    let mut b = standing();
    (b.frame.limp, b.frame.at_rest, b.frame.held) = (true, true, true);
    assert_eq!(block(&mut b, &cyborg(), &mut [0, 0]), Ok(None));
}

#[test]
fn the_walk_stage_moves_the_biped_along_the_ground_and_keeps_it_on_it() {
    let def = cyborg();
    let mut b = standing();
    b.frame.throttle = [1.0, 0.0, 0.0];
    let z = b.frame.position[2];
    let mut host = FreePlane::new(0.0);
    let mut stages = Walk { tag: cyborg_tag(), globals: run_globals(), handle: 7, host: &mut host };
    for _ in 0..10 {
        assert_eq!(update(&mut b, &def, &Globals::default(), &mut stages, &mut Plane::ground(z)), Ok(()));
    }
    assert!(b.frame.velocity[0] > 0.0, "{:?}", b.frame.velocity);
    assert!((b.frame.position[2] - z).abs() < 0.01, "{:?}", b.frame.position);
    assert_eq!(b.state.flags & flag::AIRBORNE, 0);
}
