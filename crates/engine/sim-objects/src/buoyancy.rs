//! The buoyancy step (docs/engine/native-render/water.md, "Waves as
//! simulation state"): a body whose definition gives a [`Floater`] is
//! pushed up by the water it stands in and slowed by it, each tick, from
//! the wave surface at that game tick ([`sim_core::water`]).
//!
//! The step is plain maths over plain values, no game type: a game's
//! vehicle behaviour ([`crate::vehicle_behaviour::VehicleBehaviour::floater`])
//! reads its definition's water fields into a [`Floater`], the host calls
//! [`step_in`] with the level's bodies of water, and the answer is the
//! motion after the tick. With no body of water registered the motion is
//! returned as it came, so a level with no waves (every Halo 2 level) is
//! untouched; a Halo 2 definition has no vehicle behaviour to read
//! one from ([`crate::vehicle_behaviour::VehicleBehaviours::for_vehicle`]),
//! its floater is computed from its physics model
//! ([`crate::phmo_floats`]).
//!
//! The body is stood on [`POINTS`] points, the corners of its water box
//! ([`Floater::min`], [`Floater::max`], object space: x forward, y left,
//! z up), each carrying an eighth of the mass. A point under the surface
//! at `depth` gets a share `frac = min(depth / height, 1)` of the box's
//! height, the rule Halo 1's point physics uses
//! (`h1_sim::physics::forces`, `lift = mass / density * water_density *
//! frac * gravity`, water density 1): a force of
//! `share / density * frac * gravity` along the wave's normal, plus a drag
//! against the point's own velocity through the water, which carries what
//! floats downstream where it flows ([`Sample::flow`]). The forces sum to a push on the
//! centre of mass and a torque about it, the torque over a box's inertia
//! (`m / 12` of the other two sides squared). Nothing here reads a clock:
//! the tick is the caller's game tick, so every peer gets the same step.

pub use sim_core::water::Sample;
use sim_core::water::Bodies;

use crate::vehicle_behaviour::Motion;

/// The points a body floats on: the corners of its water box.
pub const POINTS: usize = 8;

/// What floats: a body's mass, density and water box, as its definition
/// gives them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Floater {
    /// The body's mass.
    pub mass: f32,
    /// The body's density against water's (1): under 1 it floats, over 1
    /// it sinks.
    pub density: f32,
    /// Water drag: `k` on the speed and `q` on its square (the third
    /// value of the material's drag, the exponent, is not applied).
    pub drag: [f32; 3],
    /// The water box's corners, object space.
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// The centre of mass, object space.
    pub center_of_mass: [f32; 3],
}

impl Floater {
    /// Whether the values describe a body that can float: a mass, a
    /// density and a box with a height.
    pub fn is_valid(&self) -> bool {
        let finite = |v: &[f32; 3]| v.iter().all(|x| x.is_finite());
        self.mass.is_finite()
            && self.mass > 0.0
            && self.density.is_finite()
            && self.density > 0.0
            && finite(&self.min)
            && finite(&self.max)
            && finite(&self.center_of_mass)
            && finite(&self.drag)
            && self.max[2] > self.min[2]
    }

    /// The box's corners, object space.
    pub fn corners(&self) -> [[f32; 3]; POINTS] {
        std::array::from_fn(|i| {
            [
                if i & 1 == 0 { self.min[0] } else { self.max[0] },
                if i & 2 == 0 { self.min[1] } else { self.max[1] },
                if i & 4 == 0 { self.min[2] } else { self.max[2] },
            ]
        })
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}

/// The motion after one tick of `dt` seconds of the water at `water` (the
/// surface over or under a world point), for a body at `position` with
/// the motion `m`. `gravity` is the downward acceleration's magnitude.
/// A body with no point under the surface, or an invalid floater, comes
/// back as it was.
pub fn step(
    f: &Floater,
    position: [f32; 3],
    m: Motion,
    dt: f32,
    gravity: f32,
    water: &dyn Fn([f32; 3]) -> Option<Sample>,
) -> Motion {
    if !f.is_valid() || !(dt.is_finite() && dt > 0.0) || !(gravity.is_finite() && gravity > 0.0) {
        return m;
    }
    let left = cross(m.up, m.forward);
    let height = f.max[2] - f.min[2];
    let share = f.mass / POINTS as f32;
    let mut force = [0.0f32; 3];
    let mut torque = [0.0f32; 3];
    let mut wet = false;
    for corner in f.corners() {
        let object = [corner[0] - f.center_of_mass[0], corner[1] - f.center_of_mass[1], corner[2] - f.center_of_mass[2]];
        // The point's arm from the centre of mass, and its place.
        let arm = add(add(scale(m.forward, object[0]), scale(left, object[1])), scale(m.up, object[2]));
        let at = add(add(add(scale(m.forward, corner[0]), scale(left, corner[1])), scale(m.up, corner[2])), position);
        let Some(surface) = water(at) else { continue };
        let depth = surface.height - at[2];
        if !(depth.is_finite() && depth > 0.0) {
            continue;
        }
        wet = true;
        let frac = (depth / height).min(1.0);
        let lift = share / f.density * frac * gravity;
        let mut push = scale(surface.normal, lift);
        // Drag against the point's velocity through the water: its linear
        // and the spin's, less the water's own flow, so what floats is
        // carried along.
        let v = add(add(m.linear, cross(m.angular, arm)), scale(surface.flow, -1.0));
        let speed = dot(v, v).sqrt();
        if speed > 1.0e-6 {
            let decel = (frac * (f.drag[0] * speed + f.drag[1] * speed * speed)).min(speed / dt);
            if decel > 0.0 {
                push = add(push, scale(v, -share * decel / speed));
            }
        }
        force = add(force, push);
        torque = add(torque, cross(arm, push));
    }
    if !wet {
        return m;
    }
    let mut out = m;
    out.linear = add(m.linear, scale(force, dt / f.mass));
    // The torque in the body's axes over the box's inertia about each.
    let side = [f.max[0] - f.min[0], f.max[1] - f.min[1], height];
    let inertia = [
        f.mass / 12.0 * (side[1] * side[1] + side[2] * side[2]),
        f.mass / 12.0 * (side[0] * side[0] + side[2] * side[2]),
        f.mass / 12.0 * (side[0] * side[0] + side[1] * side[1]),
    ];
    if inertia.iter().all(|i| *i > 1.0e-6) {
        let local = [dot(torque, m.forward) / inertia[0], dot(torque, left) / inertia[1], dot(torque, m.up) / inertia[2]];
        let spin = add(add(scale(m.forward, local[0]), scale(left, local[1])), scale(m.up, local[2]));
        out.angular = add(m.angular, scale(spin, dt));
    }
    out
}

/// [`step`] over the level's bodies of water at game tick `tick`: the
/// motion unchanged when none is registered.
pub fn step_in(
    bodies: &Bodies,
    tick: u32,
    f: &Floater,
    position: [f32; 3],
    m: Motion,
    dt: f32,
    gravity: f32,
) -> Motion {
    if bodies.is_empty() {
        return m;
    }
    // A corner out of the water is skipped by `step` whatever its normal, so
    // it is asked for under the surface only (one height query, not five).
    step(f, position, m, dt, gravity, &|p| bodies.sample_under(p, tick))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_core::water::WaveSurfaces;
    use std::sync::Arc;

    const DT: f32 = 1.0 / 30.0;
    const G: f32 = 4.1712;

    /// A body 4 long, 2 wide, 1 high, 100 heavy, half as dense as water.
    fn float() -> Floater {
        Floater {
            mass: 100.0,
            density: 0.5,
            drag: [0.0; 3],
            min: [-2.0, -1.0, -0.5],
            max: [2.0, 1.0, 0.5],
            center_of_mass: [0.0; 3],
        }
    }

    fn still() -> Motion {
        Motion { linear: [0.0; 3], angular: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] }
    }

    /// Water that flows carries what floats up to its own speed and no
    /// faster; still water leaves it where it is.
    #[test]
    fn a_flow_carries_what_floats_downstream() {
        let mut f = float();
        f.drag = [4.0, 0.0, 0.0];
        let run = |flow: [f32; 3]| {
            let (mut at, mut m) = ([0.0f32, 0.0, 10.0], still());
            for _ in 0..300 {
                m = step(&f, at, m, DT, G, &|_| Some(Sample { height: 10.0, normal: [0.0, 0.0, 1.0], flow }));
                m.linear[2] -= G * DT;
                for (p, v) in at.iter_mut().zip(m.linear) {
                    *p += v * DT;
                }
            }
            (at, m.linear)
        };
        let (at, v) = run([0.0, -0.5, 0.0]);
        assert!(at[1] < -3.0 && at[0].abs() < 1e-3, "{at:?}");
        assert!((v[1] + 0.5).abs() < 0.05, "{v:?}");
        let (at, _) = run([0.0; 3]);
        assert!(at[0].abs() < 1e-3 && at[1].abs() < 1e-3, "{at:?}");
    }

    /// Flat water at `height`.
    fn flat(height: f32) -> impl Fn([f32; 3]) -> Option<Sample> {
        move |_| Some(Sample { height, normal: [0.0, 0.0, 1.0], ..Default::default() })
    }

    /// A body under the surface is pushed up: the accelerations sum to
    /// `g / density` at full submersion, straight up on level water.
    #[test]
    fn a_body_under_the_surface_gets_an_upward_force() {
        // Its box spans z 9.5..10.5; water at 20 covers all of it.
        let out = step(&float(), [0.0, 0.0, 10.0], still(), DT, G, &flat(20.0));
        let up = out.linear[2];
        assert!(up > 0.0, "{out:?}");
        assert!((up - G / 0.5 * DT).abs() < 1e-4, "g / density a second, a tick of it: {up}");
        assert!(out.linear[0].abs() < 1e-6 && out.linear[1].abs() < 1e-6);
        assert!(out.angular.iter().all(|w| w.abs() < 1e-5), "level and even: no torque {:?}", out.angular);
    }

    /// Out of water, and over it, nothing changes.
    #[test]
    fn a_body_out_of_the_water_gets_none() {
        let m = still();
        assert_eq!(step(&float(), [0.0, 0.0, 10.0], m, DT, G, &|_| None), m, "over no water");
        assert_eq!(step(&float(), [0.0, 0.0, 10.0], m, DT, G, &flat(5.0)), m, "above the surface");
    }

    /// The share submerged scales the push: a box half under is pushed
    /// half as hard by the points under, and only those points.
    #[test]
    fn the_push_grows_with_the_depth_and_tilts_a_body_that_is_half_in() {
        let half = step(&float(), [0.0, 0.0, 10.0], still(), DT, G, &flat(10.0));
        // Corners at z 9.5 are 0.5 deep (frac 0.5); at 10.5 they are dry.
        assert!((half.linear[2] - G / 0.5 * 0.25 * DT).abs() < 1e-4, "{half:?}");
        let full = step(&float(), [0.0, 0.0, 10.0], still(), DT, G, &flat(20.0));
        assert!(full.linear[2] > half.linear[2]);
        // Water that is higher at the front (x > 0) than the back turns
        // the nose up.
        let slope = |p: [f32; 3]| Some(Sample { height: 10.0 + p[0] * 0.5, normal: [0.0, 0.0, 1.0], ..Default::default() });
        let pitched = step(&float(), [0.0, 0.0, 10.0], still(), DT, G, &slope);
        assert!(pitched.angular[1] < 0.0, "the front is pushed up: pitch about left {:?}", pitched.angular);
    }

    /// The push follows the wave's normal.
    #[test]
    fn the_push_follows_the_waves_normal() {
        let n = [0.6, 0.0, 0.8];
        let tilted = |_: [f32; 3]| Some(Sample { height: 20.0, normal: n, ..Default::default() });
        let out = step(&float(), [0.0, 0.0, 10.0], still(), DT, G, &tilted);
        assert!((out.linear[0] / out.linear[2] - 0.75).abs() < 1e-4, "{out:?}");
    }

    /// Drag slows a body moving through water, never past rest.
    #[test]
    fn drag_slows_a_body_and_never_reverses_it() {
        let mut f = float();
        f.density = 1.0;
        f.drag = [2.0, 0.0, 0.0];
        let moving = Motion { linear: [3.0, 0.0, 0.0], ..still() };
        let out = step(&f, [0.0, 0.0, 10.0], moving, DT, G, &flat(20.0));
        assert!(out.linear[0] < 3.0 && out.linear[0] > 0.0, "{out:?}");
        f.drag = [1.0e6, 0.0, 0.0];
        let out = step(&f, [0.0, 0.0, 10.0], moving, DT, G, &flat(20.0));
        assert!(out.linear[0] >= -1e-4, "stopped, not reversed: {out:?}");
    }

    /// An invalid floater (no mass, no density, no box height) does nothing.
    #[test]
    fn a_floater_without_values_does_nothing() {
        let m = still();
        for f in [
            Floater::default(),
            Floater { mass: 0.0, ..float() },
            Floater { density: 0.0, ..float() },
            Floater { max: float().min, ..float() },
        ] {
            assert_eq!(step(&f, [0.0, 0.0, 10.0], m, DT, G, &flat(20.0)), m);
        }
    }

    /// A surface whose height depends on the tick only.
    struct Bob;

    impl WaveSurfaces for Bob {
        fn sample(&self, _: [f32; 3], tick: u32) -> Option<Sample> {
            Some(Sample { height: 10.0 + (tick % 4) as f32, normal: [0.0, 0.0, 1.0], ..Default::default() })
        }
    }

    /// The level's bodies at a fixed tick: the same tick gives the same
    /// step, another tick another, and no registered body none at all.
    #[test]
    fn the_step_reads_the_bodies_at_the_game_tick_and_none_changes_nothing() {
        let bodies = Bodies::default();
        let m = still();
        let at = |tick| step_in(&bodies, tick, &float(), [0.0, 0.0, 10.0], m, DT, G);
        assert_eq!(at(3), m, "no body of water registered: untouched");
        bodies.register(Arc::new(Bob));
        assert_eq!(at(1), at(1), "one tick, one step");
        assert_eq!(at(1), at(5), "the surface repeats every four ticks");
        assert_ne!(at(0), at(2), "another tick, another surface");
        // The surface at tick 0 is at the body's centre (frac 0.5 for the
        // lower four corners), at tick 2 it covers the whole box.
        assert!(at(2).linear[2] > at(0).linear[2]);
    }
}
