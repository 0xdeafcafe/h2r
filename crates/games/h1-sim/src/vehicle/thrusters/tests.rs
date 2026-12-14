//! The thrusters, their generator and their sphere on hand-worked
//! numbers. Bit-for-bit agreement with Halo 1's table is the oracle's
//! (`tests/h1_oracle_vehicle_tail.rs`).

use super::*;
use crate::world::{Contact, Hit, Surface};

/// A world whose every ray hits at `t`, at `point`, on a surface facing up.
struct Always(Hit);

impl Always {
    fn at(t: f32) -> Self {
        Always(Hit { t, point: [1.0, 2.0, 0.0], surface: Surface { normal: [0.0, 0.0, 1.0], d: 0.0, material: None } })
    }
}

impl World for Always {
    fn ray(&self, _: [f32; 3], _: [f32; 3]) -> Option<crate::world::Hit> {
        Some(self.0)
    }
    fn gather(&mut self, _: [f32; 3], _: f32) -> bool {
        false
    }
    fn test(&self, _: [f32; 3]) -> Option<Contact> {
        None
    }
    fn sweep(&self, _: [f32; 3], _: [f32; 3]) -> Option<crate::world::Hit> {
        None
    }
    fn water_depth(&self, _: [f32; 3]) -> Option<f32> {
        None
    }
    fn location(&self, _: [f32; 3]) -> (u32, i16) {
        (u32::MAX, -1)
    }
    fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        ([f32::MIN; 3], [f32::MAX; 3])
    }
}

fn down(n: usize) -> Vec<Marker> {
    vec![Marker { position: [0.0, 0.0, 1.0], forward: [0.0, 0.0, -1.0] }; n]
}

#[test]
fn the_generator_is_halo_1s_linear_congruence() {
    let mut s = 0;
    assert_eq!(next(&mut s), 0x3c6e_f35f);
    assert_eq!(s, 0x3c6e_f35f);
    let mut s = 1;
    // 0x19660d + 0x3c6ef35f.
    assert_eq!(next(&mut s), 0x3c88_596c);
    let mut s = u32::MAX;
    // -0x19660d + 0x3c6ef35f, wrapped.
    assert_eq!(next(&mut s), 0x3c55_8d52);
}

#[test]
fn the_sphere_is_the_octahedron_split_sixteen_ways() {
    let t = sphere();
    // `4 n^2 + 2` vertices for 16 divisions: every one the allocation
    // holds is made (the build checks the count).
    assert_eq!(t.len(), 1026);
    assert_eq!(&t[..6], &OCTAHEDRON);
    for v in t {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        assert!((l - 1.0).abs() < 1e-6, "{v:?} is a unit vector");
    }
    // The first face (0, 1, 2) asks first for the edge 0..2 (`0xb8580`,
    // column 0, row 1): its first inner vertex, 1/16 of the way from the
    // pole to +x.
    let l = (0.0625f64 * 0.0625 + 0.9375 * 0.9375).sqrt();
    assert!((f64::from(t[6][0]) - 0.0625 / l).abs() < 1e-7 && t[6][1] == 0.0);
    assert!((f64::from(t[6][2]) - 0.9375 / l).abs() < 1e-7);
    // The edge's fifteen run on toward +x; the next edge, 0..1, follows.
    assert!(t[20][0] > 0.99 && t[20][2] > 0.0);
    assert!(t[21][1] > 0.0 && t[21][0] == 0.0);
}

#[test]
fn a_random_direction_turns_the_forward_about_a_square_axis() {
    let mut seed = 7;
    let f = [0.0, 0.0, -1.0];
    let d = random_direction(f, &mut seed, LOW, HIGH);
    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    assert!((l - 1.0).abs() < 1e-5, "a turned unit vector stays unit: {d:?}");
    // One draw for the axis and one for the angle, unless the axis has no
    // length (the entry parallel to the forward).
    let mut once = 7;
    next(&mut once);
    let mut twice = once;
    next(&mut twice);
    assert!(seed == twice || (seed == once && d == f));

    // No forward, no axis: the forward back, one draw.
    let mut seed = 7;
    assert_eq!(random_direction([0.0; 3], &mut seed, LOW, HIGH), [0.0; 3]);
    assert_eq!(seed, once);
}

#[test]
fn each_hit_plays_the_effect_scaled_by_the_fall_power_and_nearness() {
    let mut seed = 3;
    let mut events = Vec::new();
    // `-forward.z (1 - t)` times the power: 1 (1 - 0.5) 1.
    thrusters(true, 1.0, &down(2), &mut seed, &Always::at(0.5), &mut events);
    let mut expected_seed = 3;
    let mut effect = |scale| StepEvent::Effect {
        position: [1.0, 2.0, 0.0],
        forward: random_direction([0.0, 0.0, -1.0], &mut expected_seed, LOW, HIGH),
        normal: [0.0, 0.0, 1.0],
        scale,
    };
    assert_eq!(events, vec![effect(0.5), effect(0.5)]);

    // Past 1 is 1.
    events.clear();
    thrusters(true, 4.0, &down(1), &mut seed, &Always::at(0.5), &mut events);
    assert_eq!(events, vec![effect(1.0)]);

    // A marker facing up, or a hit at the ray's end, plays nothing.
    events.clear();
    let up = [Marker { position: [0.0; 3], forward: [0.0, 0.0, 1.0] }];
    thrusters(true, 1.0, &up, &mut seed, &Always::at(0.5), &mut events);
    thrusters(true, 1.0, &down(1), &mut seed, &Always::at(1.0), &mut events);
    assert_eq!(events, vec![]);

    // At most fifteen markers.
    thrusters(true, 1.0, &down(20), &mut seed, &Always::at(0.25), &mut events);
    assert_eq!(events.len(), MOST);
}

#[test]
fn no_effect_or_no_power_draws_nothing() {
    let mut events = Vec::new();
    for (effect, power) in [(false, 1.0), (true, 0.0), (true, -1.0), (true, f32::NAN)] {
        let mut seed = 3;
        thrusters(effect, power, &down(3), &mut seed, &Always::at(0.5), &mut events);
        assert_eq!(seed, 3, "the generator does not move");
    }
    assert_eq!(events, vec![]);
}
