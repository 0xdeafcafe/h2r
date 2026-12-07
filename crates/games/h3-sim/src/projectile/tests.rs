//! The spike's and the firebomb's rules over the retail numbers of the
//! research note (`claymore_grenade`'s `brute_grenade`, the firebomb's
//! `fire_bomb_grenade`).

use super::*;

/// The Brute spike's block as retail has it.
fn spike() -> Spike {
    Spike {
        min_spin: 20.944,
        max_spin: 20.944,
        settle_spin: -2.618,
        spin_damping: 10.0,
        drag_angle_k: 6.0,
        drag_speed_k: -3.0,
        drag_exponent: 1.0,
        sample_radius: 0.05,
        attach_k: 24.0,
        attach_s: 80.0,
        attach_e: 1.0,
        attach_damping: 20.0,
    }
}

const DT: f32 = 1.0 / 30.0;

#[test]
fn drag_slows_the_spike_by_k_times_its_speed() {
    // 10 u/s, k = -3, e = 1: the speed falls 3 * 10 / 30 = 1 per tick.
    let v = spike().drag_velocity([10.0, 0.0, 0.0], DT);
    assert!((v[0] - 9.0).abs() < 1e-5 && v[1] == 0.0 && v[2] == 0.0, "{v:?}");
}

#[test]
fn drag_keeps_the_direction() {
    let v = spike().drag_velocity([0.0, 6.0, 8.0], DT);
    assert!((v[1] / v[2] - 0.75).abs() < 1e-5);
    assert!(len(v) < 10.0 && len(v) > 8.9);
}

#[test]
fn drag_never_reverses_the_spike() {
    // A long step: k * s * t would be past zero.
    assert_eq!(spike().drag_velocity([1.0, 0.0, 0.0], 10.0), [0.0, 0.0, 0.0]);
    assert_eq!(spike().drag_velocity([0.0; 3], DT), [0.0; 3]);
}

#[test]
fn a_larger_exponent_drags_a_fast_spike_harder() {
    let mut s = spike();
    s.drag_exponent = 2.0;
    // 10 u/s: 3 * 100 / 30 = 10 per tick, to zero.
    assert!(len(s.drag_velocity([10.0, 0.0, 0.0], DT)) < 1e-4);
    // 1 u/s: 3 * 1 / 30 = 0.1.
    let v = s.drag_velocity([1.0, 0.0, 0.0], DT);
    assert!((v[0] - 0.9).abs() < 1e-5);
}

#[test]
fn the_nose_turns_a_fraction_of_the_angle_toward_the_velocity() {
    // 90 degrees apart, k * t = 0.2.
    let turn = spike().drag_turn([1.0, 0.0, 0.0], [0.0, 5.0, 0.0], DT);
    assert!((turn - std::f32::consts::FRAC_PI_2 * 0.2).abs() < 1e-5, "{turn}");
    // Aligned, or no velocity: no turn.
    assert_eq!(spike().drag_turn([1.0, 0.0, 0.0], [3.0, 0.0, 0.0], DT), 0.0);
    assert_eq!(spike().drag_turn([1.0, 0.0, 0.0], [0.0; 3], DT), 0.0);
    // A long step turns it all the way, no further.
    let all = spike().drag_turn([1.0, 0.0, 0.0], [0.0, 5.0, 0.0], 10.0);
    assert!((all - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
}

#[test]
fn the_flight_spin_is_between_the_bounds() {
    let mut s = spike();
    s.min_spin = 10.0;
    s.max_spin = 30.0;
    assert_eq!(s.start_spin(0.0), 10.0);
    assert_eq!(s.start_spin(0.5), 20.0);
    assert_eq!(s.start_spin(1.0), 30.0);
    assert_eq!(s.start_spin(7.0), 30.0);
}

#[test]
fn the_settled_spin_damps_to_zero() {
    let s = spike();
    assert_eq!(s.settled_spin(0.0), -2.618);
    assert!((s.settled_spin(0.05) - -1.309).abs() < 1e-5);
    assert_eq!(s.settled_spin(0.1), 0.0);
    assert_eq!(s.settled_spin(5.0), 0.0);
}

#[test]
fn settling_pulls_the_error_to_rest() {
    let s = spike();
    let (mut err, mut omega) = (0.5_f32, 0.0_f32);
    let mut last = err.abs();
    for _ in 0..300 {
        (err, omega) = s.settle(err, omega, DT);
        // The error never grows past where it began.
        assert!(err.abs() <= 0.5 + 1e-6);
        last = err.abs();
        if err == 0.0 && omega == 0.0 {
            break;
        }
    }
    assert!(last < 1e-3, "{last}");
    assert_eq!(s.settle(0.0, 0.0, DT), (0.0, 0.0));
}

#[test]
fn the_spring_is_capped_by_k() {
    // err 1: s * err = 80, capped to k = 24; one tick from rest.
    let (err, omega) = spike().settle(1.0, 0.0, DT);
    assert!((omega - -24.0 * DT).abs() < 1e-5, "{omega}");
    assert!((err - (1.0 - 24.0 * DT * DT)).abs() < 1e-5, "{err}");
}

#[test]
fn a_spike_sticks_on_an_attach_surface_but_not_to_a_protected_player() {
    let s = spike();
    assert!(s.attaches(true, false));
    assert!(!s.attaches(false, false));
    assert!(!s.attaches(true, true));
}

#[test]
fn the_firebomb_detonates_the_offset_from_the_hit_along_the_normal() {
    let f = Firebomb { projection_offset: 1.0 };
    assert_eq!(f.origin([1.0, 2.0, 3.0], [0.0, 0.0, -9.0], Some([0.0, 0.0, 2.0])), [1.0, 2.0, 4.0]);
}

#[test]
fn without_a_normal_the_offset_runs_back_along_the_velocity() {
    let f = Firebomb { projection_offset: 1.0 };
    assert_eq!(f.origin([0.0; 3], [0.0, 0.0, -9.0], None), [0.0, 0.0, 1.0]);
    // A zero normal is no normal.
    assert_eq!(f.origin([0.0; 3], [4.0, 0.0, 0.0], Some([0.0; 3])), [-1.0, 0.0, 0.0]);
}

#[test]
fn with_neither_the_detonation_stays_put() {
    let f = Firebomb { projection_offset: 1.0 };
    assert_eq!(f.origin([5.0, 6.0, 7.0], [0.0; 3], None), [5.0, 6.0, 7.0]);
}

#[test]
fn the_offset_scales() {
    let f = Firebomb { projection_offset: 2.5 };
    assert_eq!(f.origin([0.0; 3], [0.0; 3], Some([1.0, 0.0, 0.0])), [2.5, 0.0, 0.0]);
}

#[test]
fn the_step_claims_halo_3_data_under_the_halo_3_model() {
    assert_eq!(Halo3Projectile.model(), MovementModel::Halo3);
    assert!(Halo3Projectile.claims(TagFormat::Halo3));
    assert!(!Halo3Projectile.claims(TagFormat::Halo2));
}

#[test]
fn a_host_with_no_record_is_a_named_gap() {
    let flight = Flight { handle: 1, velocity: [1.0, 0.0, 0.0], forward: [1.0, 0.0, 0.0], time: DT, ticks: 0 };
    let mut host = sim_objects::projectile_steps::NoHost;
    assert_eq!(Halo3Projectile.drag(1, &flight, &mut host), Err(NO_DEFINITION));
    let contact = Contact { handle: 1, velocity: [1.0, 0.0, 0.0], forward: [1.0, 0.0, 0.0], position: [0.0; 3], object: None, normal: [0.0; 3], surface_attaches: true, protected: false };
    assert_eq!(Halo3Projectile.stick(1, &contact, &mut host), Err(NO_DEFINITION));
    assert_eq!(Halo3Projectile.detonation(1, [0.0; 3], [0.0; 3], None, &mut host), Err(NO_DEFINITION));
}

fn timers(starts: u16) -> Timers {
    Timers { starts, minimum_velocity: 0.0, timer_max: 0.65, max_if_attached: false }
}

fn flying() -> state::ProjectileState {
    state::ProjectileState::new(1, 0.0)
}

#[test]
fn a_timer_that_starts_at_rest_holds_until_the_spike_rests_or_sticks() {
    let t = timers(2);
    let mut st = flying();
    assert_eq!(t.fuse(&mut st, 10.0, DT), Fuse::Hold);
    // Two ticks of no motion start it.
    assert_eq!(t.fuse(&mut st, 0.0, DT), Fuse::Hold);
    assert_eq!(t.fuse(&mut st, 0.0, DT), Fuse::Run);
    // Moving again resets the rest.
    assert_eq!(t.fuse(&mut st, 10.0, DT), Fuse::Hold);
    // Stuck starts it at once.
    st.attached = true;
    assert_eq!(t.fuse(&mut st, 10.0, DT), Fuse::Run);
}

#[test]
fn a_timer_after_the_first_bounce_holds_until_one() {
    let t = timers(3);
    let mut st = flying();
    assert_eq!(t.fuse(&mut st, 10.0, DT), Fuse::Hold);
    st.bounced = true;
    assert_eq!(t.fuse(&mut st, 10.0, DT), Fuse::Run);
    // An immediate timer never holds.
    assert_eq!(timers(0).fuse(&mut flying(), 10.0, DT), Fuse::Run);
}

#[test]
fn a_bounce_slower_than_the_minimum_velocity_detonates_once() {
    let t = Timers { minimum_velocity: 100.0, ..timers(3) };
    let mut st = flying();
    // Flying: nothing yet.
    assert_eq!(t.fuse(&mut st, 50.0, DT), Fuse::Hold);
    // The hit leaves it at 50: it detonates, whatever the timer's rule.
    st.bounced = true;
    st.fresh = true;
    assert_eq!(t.fuse(&mut st, 50.0, DT), Fuse::Now);
    assert!(!st.fresh);
    // A bounce that leaves it fast runs the timer, and slowing later does not detonate.
    st.fresh = true;
    assert_eq!(t.fuse(&mut st, 150.0, DT), Fuse::Run);
    assert_eq!(t.fuse(&mut st, 50.0, DT), Fuse::Run);
    // The rule does not matter: an immediate timer detonates on the bounce too.
    let mut st = flying();
    st.fresh = true;
    assert_eq!(Timers { starts: 0, ..t }.fuse(&mut st, 10.0, DT), Fuse::Now);
}

#[test]
fn an_attached_spike_runs_out_after_the_timers_upper_bound() {
    let t = Timers { max_if_attached: true, ..timers(2) };
    let mut st = flying();
    st.attached = true;
    // 0.65 s at 30 ticks a second is 19.5 ticks: the twentieth.
    for _ in 0..19 {
        assert_eq!(t.fuse(&mut st, 0.0, DT), Fuse::Run);
    }
    assert_eq!(t.fuse(&mut st, 0.0, DT), Fuse::Now);
}

#[test]
fn the_projectile_state_round_trips_and_rolls_deterministically() {
    let mut st = flying();
    st.attached = true;
    st.target = [0.0, 0.0, -1.0];
    st.omega = 2.5;
    st.object = 0xe001_0003;
    st.local = [1.0, -2.0, 0.5];
    let mut w = sim_world::Writer::new();
    st.write(&mut w);
    let bytes = w.finish();
    let mut r = sim_world::Reader::new(&bytes);
    assert_eq!(state::ProjectileState::read(&mut r), Ok(st));
    assert_eq!(state::ProjectileState::roll(7), state::ProjectileState::roll(7));
    assert!((0.0..1.0).contains(&state::ProjectileState::roll(0xe001_0007)));
}

#[test]
fn a_store_keeps_projectile_state_through_a_save_and_drops_it_on_delete() {
    use sim_world::Store;
    let mut h3 = crate::H3Store::new();
    {
        let st = h3.projectile_mut(5, || 3.0);
        st.bounced = true;
        st.fresh = true;
    }
    assert_eq!(h3.projectile(5).map(|p| p.spin), Some(3.0));
    let bytes = h3.encode();
    let back = h3.decode(crate::store::VERSION, &bytes).expect("decodes");
    let mut other = crate::H3Store::new();
    other.install(back);
    assert_eq!(other.projectile(5), h3.projectile(5));
    other.remove(5);
    assert!(other.projectile(5).is_none());
}

#[test]
fn a_stuck_spikes_nose_settles_toward_the_surface() {
    let s = spike();
    let (mut err, mut omega) = (1.0f32, 0.0f32);
    for _ in 0..300 {
        (err, omega) = s.settle(err, omega, DT);
    }
    assert!(err.abs() < 1e-3, "{err}");
    assert_eq!(angle_between([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), std::f32::consts::FRAC_PI_2);
}

fn frame(position: Vec3, forward: Vec3, up: Vec3) -> Frame {
    Frame { position, forward, up }
}

#[test]
fn a_point_keeps_its_offset_in_the_objects_frame() {
    // Facing +y, up +z: left is up crossed with forward, which is -x.
    let f = frame([10.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    let local = local_in(&f, [9.0, 2.0, 0.5]);
    assert_eq!(local, [2.0, 1.0, 0.5]);
    assert_eq!(world_of(&f, local), [9.0, 2.0, 0.5]);
}

#[test]
fn the_offset_follows_the_object_as_it_moves_and_turns() {
    let before = frame([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    let local = local_in(&before, [1.0, 0.5, 0.25]);
    // Moved by (5, 5, 0) and turned a quarter turn to face +y.
    let after = frame([5.0, 5.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    let world = world_of(&after, local);
    let want = [4.5, 6.0, 0.25];
    for i in 0..3 {
        assert!((world[i] - want[i]).abs() < 1e-6, "{world:?}");
    }
}

#[test]
fn a_stuck_spike_s_nose_target_turns_with_the_object() {
    // Stuck to a wall facing +x; the nose settles into it, along -x.
    let before = frame([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    let local = local_dir(&before, [-1.0, 0.0, 0.0]);
    assert_eq!(world_dir(&before, local), [-1.0, 0.0, 0.0]);
    // The object turns a quarter turn to face +y: the target turns to -y.
    let after = frame([5.0, 5.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    let world = world_dir(&after, local);
    let want = [0.0, -1.0, 0.0];
    for i in 0..3 {
        assert!((world[i] - want[i]).abs() < 1e-6, "{world:?}");
    }
    // A direction ignores the frame's position.
    assert_eq!(local_dir(&frame([9.0, 9.0, 9.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]), [0.0, 0.0, -1.0]), [0.0, 0.0, -1.0]);
}

#[test]
fn a_new_projectile_is_stuck_to_no_object() {
    let st = flying();
    assert_eq!(st.object, state::NO_OBJECT);
    assert_eq!(st.local, [0.0; 3]);
}

#[test]
fn a_host_with_no_record_cannot_follow() {
    let mut host = sim_objects::projectile_steps::NoHost;
    assert_eq!(Halo3Projectile.follow(1, 1, &mut host), Err(NO_DEFINITION));
}
