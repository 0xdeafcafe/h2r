//! Halo 1's water values for the objects of a Halo 1 definition that float on
//! a level's waves (docs/games/h1/physics.md, "Water"; the engine side is
//! `sim_objects::object_floats`).
//!
//! A level of another game plays Halo 1's vehicles and bipeds under any
//! sandbox (docs/games/h1/asset-store.md, "Mixed sandboxes"). Their `phys`
//! entry holds what Halo 1's own point physics reads in water
//! ([`crate::physics::forces`]): the lift of a point is
//! `mass / density * water_density * frac * gravity` with `frac` the share
//! of the `water_depth` it is under. The engine's step has the same rule
//! with one density against water's, so:
//!
//! | `Floater` | From `phys` |
//! |---|---|
//! | `mass`, `center_of_mass` | `mass`, `center_of_mass` |
//! | `density` | the points' mean density `sum(mass) / sum(mass / density)` (the part's `density` with no point), over `water_density` |
//! | box height | `water_depth`, centred on the centre of mass |
//! | box width and length | the mass points' span (position and radius), else the part's radius |
//! | drag `k` | `water_friction`; `q` is 0 (Halo 1's drag has another form, not reproduced) |
//!
//! A part whose points have no density, or whose `water_depth` or
//! `water_density` is not over 0, has no lift in Halo 1 either: it is
//! given a density that sinks it. A definition with no `h1mv` entry, or an
//! entry with no `phys`, gives no values, and the engine gives it no lift
//! (`sim_objects::object_floats::Source::Unlifted`): Halo 1's own point
//! physics has none either. Halo 1 has no crate entry, so a crate of a Halo
//! 1 definition has none.

use h1_contract::physics::phys::Phys;
use sim_objects::buoyancy::Floater;
use sim_objects::object_floats::{BIPED_DENSITY, Definition, FloaterSource, ObjectKind};
use sim_tags::formats::TagFormat;

/// The density of a part Halo 1 gives no lift in water: it sinks.
pub const NO_LIFT_DENSITY: f32 = BIPED_DENSITY;

/// Halo 1's floater source, registered with the movement.
pub struct Halo1Floats;

impl FloaterSource for Halo1Floats {
    fn id(&self) -> &'static str {
        "halo1"
    }

    fn claims(&self, format: TagFormat) -> bool {
        format == TagFormat::Halo1
    }

    fn floater(&self, kind: ObjectKind, def: &Definition<'_>) -> Option<Floater> {
        if kind == ObjectKind::Crate {
            return None;
        }
        let datum = crate::lookup::marked(def.tags, def.address).ok()??;
        let (_, read) = crate::lookup::entry(def.tags, datum).ok()?;
        of_phys(read.phys.as_ref()?)
    }
}

/// What a `phys` part floats on, `None` for a part with no mass.
pub fn of_phys(p: &Phys) -> Option<Floater> {
    if !(p.mass.is_finite() && p.mass > 0.0) {
        return None;
    }
    let weighed = p.points.iter().filter(|q| q.mass > 0.0 && q.density > 0.0);
    let (mass, volume) = weighed.fold((0.0f32, 0.0f32), |(m, v), q| (m + q.mass, v + q.mass / q.density));
    let body = if volume > 0.0 { mass / volume } else { p.density };
    let lifts = body > 0.0 && p.water_density > 0.0 && p.water_depth > 0.0;
    let density = if lifts { body / p.water_density } else { NO_LIFT_DENSITY };
    let radius = p.radius.abs();
    let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for q in &p.points {
        for axis in 0..2 {
            lo[axis] = lo[axis].min(q.position[axis] - q.radius.abs());
            hi[axis] = hi[axis].max(q.position[axis] + q.radius.abs());
        }
    }
    for axis in 0..2 {
        if !(hi[axis] - lo[axis] > 1.0e-3) {
            (lo[axis], hi[axis]) = (-radius, radius);
        }
    }
    let height = if p.water_depth > 0.0 { p.water_depth } else { 1.0e-3 };
    let c = p.center_of_mass;
    Some(Floater {
        mass: p.mass,
        density,
        drag: [p.water_friction.max(0.0), 0.0, 1.0],
        min: [lo[0], lo[1], c[2] - height / 2.0],
        max: [hi[0], hi[1], c[2] + height / 2.0],
        center_of_mass: c,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use h1_contract::physics::phys::MassPoint;

    fn point(position: [f32; 3], mass: f32, density: f32) -> MassPoint {
        MassPoint {
            name: "p".into(),
            powered: -1,
            node: 0,
            flags: 0,
            relative_mass: 1.0,
            mass,
            relative_density: 1.0,
            density,
            position,
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            friction_type: 0,
            friction_parallel_scale: 1.0,
            friction_perpendicular_scale: 1.0,
            radius: 0.5,
        }
    }

    fn phys(points: Vec<MassPoint>) -> Phys {
        Phys {
            radius: -1.0,
            moment_scale: 1.0,
            mass: 20.0,
            center_of_mass: [0.0, 0.0, 0.25],
            density: 1.0,
            gravity_scale: 1.0,
            ground_friction: 0.2,
            ground_depth: 0.02,
            ground_damp_fraction: 0.05,
            ground_normal_k1: 0.7,
            ground_normal_k0: 0.5,
            water_friction: 0.05,
            water_depth: 0.5,
            water_density: 1.0,
            air_friction: 0.005,
            moments: [1.0; 3],
            inertial_matrices: Vec::new(),
            powered: Vec::new(),
            points,
        }
    }

    #[test]
    fn a_light_part_floats_a_dense_one_sinks_and_the_box_follows_the_points() {
        let light = phys(vec![point([1.0, 0.0, 0.0], 10.0, 0.5), point([-1.0, 0.0, 0.0], 10.0, 0.5)]);
        let f = of_phys(&light).expect("a mass");
        assert!((f.density - 0.5).abs() < 1e-6, "{}", f.density);
        assert!(f.is_valid());
        assert_eq!((f.min[0], f.max[0]), (-1.5, 1.5));
        assert_eq!((f.min[2], f.max[2]), (0.0, 0.5));
        assert_eq!(f.drag[0], 0.05);
        let dense = phys(vec![point([0.0; 3], 10.0, 3.0)]);
        assert!(of_phys(&dense).unwrap().density > 1.0);
        // The water's own density scales it: a lighter water is a denser body.
        let mut thin = light.clone();
        thin.water_density = 0.5;
        assert!((of_phys(&thin).unwrap().density - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_part_halo_1_gives_no_lift_sinks_and_one_with_no_mass_gives_nothing() {
        let mut p = phys(vec![point([0.0; 3], 10.0, 0.5)]);
        p.water_depth = 0.0;
        let f = of_phys(&p).unwrap();
        assert_eq!(f.density, NO_LIFT_DENSITY);
        assert!(f.is_valid(), "still a body the step can drag");
        p.mass = 0.0;
        assert!(of_phys(&p).is_none());
        // No points: the part's own density and radius.
        let bare = phys(Vec::new());
        let f = of_phys(&bare).unwrap();
        assert_eq!(f.density, 1.0);
        assert_eq!((f.min[0], f.max[0]), (-1.0, 1.0));
    }
}
