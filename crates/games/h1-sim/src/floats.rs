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
//! given a density that sinks it.
//!
//! What floats in Halo 1 is what has a `phys` (docs/games/h1/physics.md,
//! "Water"). Water enters Halo 1's data in two places only: the `phys`
//! water words above, and a projectile's water gravity scale and water
//! damage range (a grenade's fall in water, not a lift). No `obje`, `item`,
//! `weap`, `eqip`, `garb`, `scen`, `bipd` or `vehi` field names a density,
//! a buoyancy or a drag in water.
//!
//! | Halo 1 object | Water behaviour | Answer |
//! |---|---|---|
//! | vehicle with a `phys` | per mass point lift and drag (`0x83970`) | the `phys` floater ([`of_phys`]) |
//! | vehicle with no `phys`, or no `h1mv` entry | Halo 1 runs no physics for it | none: the engine's no-lift default (`Source::Unlifted`) |
//! | biped | the walk step reads no water depth: no lift, no drag, it wades at full speed | [`inert`] |
//! | weapon, equipment, garbage, crate | none of its own: it is a loose body, so the water's rule applies | its converted physics model's ([`Halo2Floats`]) |
//! | scenery | no motion in water: no water term | [`inert`] |
//!
//! An inert floater is a box over a density no lift reaches and no drag,
//! so the engine's step leaves the object's motion as its own game's rules
//! give it. The water that asks is never Halo 1's own (only Halo 3's
//! registers bodies), so a loose body, which Halo 1 has no answer for, floats
//! by the weight and volume of the model the converter gave it.
//!
//! Under Halo 1's physics a vehicle is not asked for a floater at all: its
//! own step reads the depth of each mass point
//! ([`crate::structure::Structure`]'s water depth) and lifts it.
//!
//! The rows for a biped, an item and scenery are read from the data
//! (nothing names water for them) and the biped step's own port, not from
//! a run of the retail executable: **S** in the physics page's grading.

use h1_contract::physics::phys::Phys;
use sim_objects::buoyancy::Floater;
use sim_objects::phmo_floats::Halo2Floats;
use sim_objects::object_floats::{BIPED_DENSITY, Definition, FloaterSource, ObjectKind, neutral};

/// The density of a part Halo 1 gives no lift in water: it sinks.
pub const NO_LIFT_DENSITY: f32 = BIPED_DENSITY;

/// The density of a body Halo 1 has no water physics for: so far over
/// water's that the lift is under a billionth of gravity.
pub const INERT_DENSITY: f32 = 1.0e9;

/// Halo 1's floater source, registered with the movement.
pub struct Halo1Floats;

impl FloaterSource for Halo1Floats {
    fn model(&self) -> sim_objects::movement::MovementModel {
        sim_objects::movement::MovementModel::Halo1
    }

    fn kinds(&self) -> &'static [ObjectKind] {
        &[ObjectKind::Vehicle, ObjectKind::Biped, ObjectKind::Crate, ObjectKind::Item, ObjectKind::Scenery]
    }

    fn floater(&self, kind: ObjectKind, def: &Definition<'_>) -> Option<Floater> {
        match kind {
            ObjectKind::Crate | ObjectKind::Item => return Halo2Floats.floater(kind, def),
            ObjectKind::Scenery => return Some(inert(kind, def)),
            _ => {}
        }
        let from_phys = Self::phys_floater(def);
        match kind {
            ObjectKind::Biped => Some(from_phys.unwrap_or_else(|| inert(kind, def))),
            _ => from_phys,
        }
    }
}

impl Halo1Floats {
    fn phys_floater(def: &Definition<'_>) -> Option<Floater> {
        let datum = crate::lookup::marked(def.tags, def.address).ok()??;
        let (_, read) = crate::lookup::entry(def.tags, datum).ok()?;
        of_phys(read.phys.as_ref()?)
    }
}

/// The floater of a body Halo 1 has no water physics for: the box in its
/// bounding sphere, [`INERT_DENSITY`], no drag.
pub fn inert(kind: ObjectKind, def: &Definition<'_>) -> Floater {
    Floater { density: INERT_DENSITY, drag: [0.0, 0.0, 1.0], ..neutral(kind, def) }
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
    use sim_core::water::{Bodies, WaveSurfaces};
    use sim_objects::buoyancy::{Sample, step_in};
    use sim_objects::object_floats::{FloaterSources, Source, resolve};
    use sim_objects::vehicle_behaviour::Motion;
    use sim_tags::{Fault, TagBytes, TagLoc};
    use std::sync::Arc;

    const DT: f32 = 1.0 / 30.0;
    const G: f32 = 4.1712;

    struct NoTags;

    impl TagBytes for NoTags {
        fn tag_count(&self) -> u32 {
            0
        }
        fn locate(&self, _: u16) -> Result<Option<TagLoc>, Fault> {
            Ok(None)
        }
        fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), Fault> {
            Err(Fault::Read { at, len: buf.len() as u32 })
        }
    }

    /// Flat water at z 10.
    struct Flat;

    impl WaveSurfaces for Flat {
        fn sample(&self, _: [f32; 3], _: u32) -> Option<Sample> {
            Some(Sample { height: 10.0, normal: [0.0, 0.0, 1.0], ..Default::default() })
        }
    }

    /// The motion after one tick of `f` with its origin at z 8, wholly under
    /// the surface at 10, moving at `velocity`.
    fn tick(f: &Floater, velocity: [f32; 3]) -> [f32; 3] {
        let bodies = Bodies::default();
        bodies.register(Arc::new(Flat));
        let m = Motion { linear: velocity, angular: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
        step_in(&bodies, 1, f, [0.0, 0.0, 8.0], m, DT, G).linear
    }

    fn halo_1_def(radius: f32) -> impl Fn(u32) -> u32 {
        move |at| if at == 0x4 { radius.to_bits() } else { 0 }
    }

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

    /// A stand-in part (invented values shaped like Halo 1's): every mass
    /// point has `density`, the water is `water_density` thick over
    /// `depth`.
    fn part(mass: f32, density: f32, depth: f32) -> Phys {
        let mut p = phys(vec![point([0.0; 3], mass, density)]);
        p.mass = mass;
        p.water_depth = depth;
        p
    }

    /// Wholly under, a point's lift is `mass / density * water_density *
    /// gravity` (`0x83970`), so a body gains `gravity / (density / water
    /// density)` a second: the engine's step has the same.
    #[test]
    fn a_warthog_a_ghost_and_a_banshee_gain_their_phys_lift() {
        // (stand-in phys, density against water's)
        for (name, p, density) in [
            ("warthog", part(1400.0, 0.5, 0.6), 0.5),
            ("ghost", part(450.0, 0.8, 0.3), 0.8),
            ("banshee", part(900.0, 1.6, 0.4), 1.6),
        ] {
            let f = of_phys(&p).expect(name);
            assert!((f.density - density).abs() < 1e-6, "{name} {}", f.density);
            let gain = tick(&f, [0.0; 3])[2];
            assert!((gain - G / density * DT).abs() < 1e-4, "{name} {gain}");
            // Net of Halo 1's own gravity over the tick: the light two rise.
            let net = gain - G * DT;
            assert_eq!(net > 0.0, density < 1.0, "{name} {net}");
        }
        // Halo 1's own water: the warthog at density 0.5 gains 8.3424 a second.
        assert!((G / 0.5 - 8.3424).abs() < 1e-4);
    }

    /// The Halo 1 source answers an object Halo 1 gives no water physics:
    /// the engine's lookup resolves it as the definition's own answer and
    /// the step leaves its motion alone, wet or not.
    #[test]
    fn a_biped_and_a_scenery_barrel_have_no_water_term() {
        let mut sources = FloaterSources::default();
        sources.register(Arc::new(Halo1Floats));
        assert!(Halo1Floats.kinds().contains(&ObjectKind::Item));
        assert!(Halo1Floats.kinds().contains(&ObjectKind::Scenery));
        // A biped (radius 0.7) and a barrel (0.6).
        for (name, kind, radius) in [("biped", ObjectKind::Biped, 0.7), ("barrel", ObjectKind::Scenery, 0.6)] {
            let word = halo_1_def(radius);
            let def = Definition { datum: 0xe1e1_0001, address: 0x1000, format: sim_tags::formats::TagFormat::Halo1, word: &word, tags: &NoTags };
            let r = resolve(&sources, kind, &def);
            assert_eq!(r.source, Source::Definition, "{name}");
            assert_eq!(r.floater.density, INERT_DENSITY, "{name}");
            assert_eq!(r.floater.drag[..2], [0.0, 0.0], "{name}");
            let half = radius / 3.0f32.sqrt();
            assert!((r.floater.max[0] - r.floater.min[0] - 2.0 * half).abs() < 1e-5, "{name}");
            // At rest: under a billionth of a tick's gravity. Moving: untouched.
            let gain = tick(&r.floater, [0.0; 3])[2];
            assert!((0.0..1.0e-6).contains(&gain), "{name} {gain}");
            assert_eq!(tick(&r.floater, [4.0, 0.0, -2.0])[0], 4.0, "{name}");
        }
    }

    /// A loose body Halo 1 has no water rule for takes the water's: a crate
    /// rises, and a weapon whose model gives no weight sinks, not hangs.
    #[test]
    fn a_loose_body_floats_by_its_model() {
        let word = halo_1_def(0.5);
        let def = Definition { datum: 0xe1e1_0003, address: 0x1000, format: sim_tags::formats::TagFormat::Halo1, word: &word, tags: &NoTags };
        let lift = |kind| tick(&Halo1Floats.floater(kind, &def).unwrap(), [0.0; 3])[2];
        assert!(lift(ObjectKind::Crate) > 0.01, "{}", lift(ObjectKind::Crate));
        assert!(lift(ObjectKind::Item) < 0.001, "{}", lift(ObjectKind::Item));
    }

    /// A vehicle with no `phys` (or no entry) is one Halo 1 runs no physics
    /// for: the engine's no-lift default, as before.
    #[test]
    fn a_vehicle_with_no_phys_resolves_unlifted() {
        let mut sources = FloaterSources::default();
        sources.register(Arc::new(Halo1Floats));
        let word = halo_1_def(2.0);
        let def = Definition { datum: 0xe1e1_0002, address: 0x1000, format: sim_tags::formats::TagFormat::Halo1, word: &word, tags: &NoTags };
        let r = resolve(&sources, ObjectKind::Vehicle, &def);
        assert_eq!(r.source, Source::Unlifted);
        assert_eq!(r.floater.density, NO_LIFT_DENSITY);
    }
}
