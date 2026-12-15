//! Which objects float on a level's waves, and on what values
//! (docs/engine/native-render/water.md, "Waves as simulation state").
//!
//! The buoyancy step ([`crate::buoyancy`]) is plain maths over a
//! [`Floater`]. This module answers the other half: for a vehicle, a biped
//! or a crate of a level with registered bodies of water, what its
//! [`Floater`] is. The answer comes from the object's own definition, in
//! this order:
//!
//! | Order | From | When |
//! |---|---|---|
//! | 1 | the game's [`FloaterSource`] the shared router gives the definition's data ([`crate::object_floats::FloaterSources::claiming`], `object.floating`) | the source reads water values out of the definition: an engine extension a converter wrote, or the tag's own water fields |
//! | 2 | no lift ([`Source::Unlifted`]): the neutral box with [`NO_LIFT_DENSITY`], so the body takes drag and stands on the bottom | the source reads the definition and gives none: the definition's own game says it does not float (Halo 3's `none` class, a vehicle with no water drag or no body, Halo 1's part with no `phys`) |
//! | 3 | the named neutral default for the kind ([`neutral`]) | no source for the data's word: a named gap (a registry with no base source) |
//!
//! A level reads a definition of any game under any sandbox
//! (docs/games/h3/sandbox-audit.md): the format of the definition, not the
//! match's movement model, picks the source. A Halo 2 definition has no
//! water field at all (`obje`, `phmo` and `vehc` carry none), so the base
//! source ([`FloaterSources::base`], [`crate::phmo_floats::Halo2Floats`])
//! computes its density and box from the definition's physics model, and
//! gives the neutral default of the kind for a biped or a definition with
//! no physics body.
//!
//! The neutral default is one per kind, named and logged once per
//! definition ([`resolve`]):
//!
//! | Kind | Density against water's | Drag `k`, `q` | Why |
//! |---|---|---|---|
//! | vehicle | [`VEHICLE_DENSITY`] | [`VEHICLE_DRAG`] | floats half under, as a hull does |
//! | crate | [`CRATE_DENSITY`] | [`CRATE_DRAG`] | floats, mostly under |
//! | biped | [`BIPED_DENSITY`] | [`BIPED_DRAG`] | wading and swimming are not Halo 2: the lift is nil, drag alone slows it, and it stands on the bottom |
//!
//! The box is the cube inscribed in the object's bounding sphere
//! (`obje +0x4` radius, `+0x8` offset), the mass 1 (a mass cancels out of
//! the step: forces and inertia scale with it). A source that says a biped
//! floats (a density under 1) is believed.
//!
//! A source may also list [`ObjectKind::Item`], [`ObjectKind::Scenery`] and
//! [`ObjectKind::Machine`] ([`FloaterSource::kinds`]); the water phase then
//! asks it for the weapons, equipment, garbage, scenery and machines of the
//! definitions it claims (a machine only when it has a physics body: a
//! device moved by its position alone is not a candidate). No other
//! format's items are put through the phase.
//!
//! No game is named here: a game registers its source
//! ([`register`]) and the host asks [`resolve`].

use std::sync::{Arc, Mutex};

use sim_tags::TagBytes;
use sim_tags::formats::TagFormat;

use crate::bridge::{self, Capability, Entry, Registry, Route};
use crate::buoyancy::Floater;
use crate::movement::MovementModel;

/// The objects that float.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ObjectKind {
    Vehicle,
    Biped,
    Crate,
    /// A weapon, equipment or garbage object (header types 2, 3, 4).
    /// Only a source that lists it in [`FloaterSource::kinds`] is asked.
    Item,
    /// A scenery object (header type 6). As [`ObjectKind::Item`], opt-in.
    Scenery,
    /// A device machine (header type 7). As [`ObjectKind::Item`], opt-in.
    Machine,
}

impl ObjectKind {
    /// The kind of an object header's type byte (`obje +0x0`: biped 0,
    /// vehicle 1, crate 11); `None` for every other object.
    pub const fn of_header(kind: u8) -> Option<ObjectKind> {
        match kind {
            0 => Some(ObjectKind::Biped),
            1 => Some(ObjectKind::Vehicle),
            11 => Some(ObjectKind::Crate),
            _ => None,
        }
    }

    /// The kind of an object header's type byte as a source that lists
    /// the opt-in kinds sees it: [`ObjectKind::of_header`] plus item
    /// (weapon, equipment, garbage), scenery and machine.
    pub const fn of_header_opt_in(kind: u8) -> Option<ObjectKind> {
        match kind {
            2..=4 => Some(ObjectKind::Item),
            6 => Some(ObjectKind::Scenery),
            7 => Some(ObjectKind::Machine),
            _ => Self::of_header(kind),
        }
    }

    pub const fn word(self) -> &'static str {
        match self {
            ObjectKind::Vehicle => "vehicle",
            ObjectKind::Biped => "biped",
            ObjectKind::Crate => "crate",
            ObjectKind::Item => "item",
            ObjectKind::Scenery => "scenery",
            ObjectKind::Machine => "machine",
        }
    }
}

/// A vehicle's neutral density against water's: half under.
pub const VEHICLE_DENSITY: f32 = 0.5;
/// A crate's neutral density: mostly under.
pub const CRATE_DENSITY: f32 = 0.7;
/// A biped's neutral density: so far over water's that the lift is nil.
pub const BIPED_DENSITY: f32 = 1000.0;
/// Neutral water drag `k`, `q` (the exponent is not applied).
pub const VEHICLE_DRAG: [f32; 3] = [0.5, 0.1, 1.0];
pub const CRATE_DRAG: [f32; 3] = [0.5, 0.1, 1.0];
pub const BIPED_DRAG: [f32; 3] = [1.0, 0.1, 1.0];
/// The density of a body its own game gives no lift in water: so far over
/// water's that it sinks.
pub const NO_LIFT_DENSITY: f32 = BIPED_DENSITY;
/// The bounding radius taken when a definition's is not a length.
pub const FALLBACK_RADIUS: f32 = 0.5;

/// A definition as a source reads it.
pub struct Definition<'a> {
    /// The definition tag's full datum.
    pub datum: u32,
    /// Where its data is in the tag source's address space.
    pub address: u32,
    /// Its format ([`sim_tags::formats::of`]).
    pub format: TagFormat,
    /// Its little-endian words by offset from `address`.
    pub word: &'a dyn Fn(u32) -> u32,
    /// The loaded map's tags, for a source that reads another tag (Halo 1's
    /// physics entry).
    pub tags: &'a dyn TagBytes,
}

/// A game's reader of the water values in its definitions.
pub trait FloaterSource: Send + Sync {
    /// The model word the source is registered under: a second source of
    /// the same word replaces the first.
    fn model(&self) -> MovementModel;
    /// What the definition floats on, `None` when it gives no water values
    /// for this kind.
    fn floater(&self, kind: ObjectKind, def: &Definition<'_>) -> Option<Floater>;
    /// The kinds this source answers for. The default is the three of
    /// [`ObjectKind::of_header`]; a source that lists [`ObjectKind::Item`],
    /// [`ObjectKind::Scenery`] or [`ObjectKind::Machine`] has them put
    /// through the water phase,
    /// for a definition whose data it reads.
    fn kinds(&self) -> &'static [ObjectKind] {
        &[ObjectKind::Vehicle, ObjectKind::Biped, ObjectKind::Crate]
    }
}

/// The registered sources, one per model word.
pub type FloaterSources = Registry<dyn FloaterSource>;

impl Registry<dyn FloaterSource> {
    /// The sources every process has: Halo 2's, which reads a definition's
    /// physics model ([`crate::phmo_floats`]).
    pub fn base() -> Self {
        let mut sources = Self::default();
        sources.register(Arc::new(crate::phmo_floats::Halo2Floats));
        sources
    }

    /// Registers `source` under its model word, replacing an earlier one.
    pub fn register(&mut self, source: Arc<dyn FloaterSource>) {
        self.insert(source.model(), Entry::Step(source));
    }

    /// The source for the definition `datum` whose data is in `data` (the
    /// shared router, `object.floating`: each object by its own data's
    /// word), if one reads it. A definition with no bridge is a named gap.
    pub fn claiming(&self, data: MovementModel, datum: u32) -> Option<&dyn FloaterSource> {
        match bridge::route_data(self, Capability::Floating, data, data, datum) {
            Route::Step(_, s) => Some(s),
            Route::Native(_) | Route::Off | Route::Gap(_) => None,
        }
    }
}

static REGISTERED: Mutex<Option<Arc<FloaterSources>>> = Mutex::new(None);

/// The process's sources: [`FloaterSources::base`] and what the
/// composition root registers at startup ([`register`]).
pub fn registered() -> Arc<FloaterSources> {
    REGISTERED.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_else(|| Arc::new(FloaterSources::base()))
}

/// Registers `source` in the process's registry.
pub fn register(source: Arc<dyn FloaterSource>) {
    let mut g = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = g.as_deref().cloned().unwrap_or_else(FloaterSources::base);
    all.register(source);
    *g = Some(Arc::new(all));
}

/// Where a floater's values came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The definition's own water values, read by a game's source.
    Definition,
    /// The named neutral default of the kind ([`neutral`]).
    Neutral,
    /// A source claimed the definition's format and gave no values: no lift.
    Unlifted,
}

/// A resolved floater.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resolved {
    pub floater: Floater,
    pub source: Source,
}

fn float_at(def: &Definition<'_>, at: u32) -> f32 {
    f32::from_bits((def.word)(at))
}

/// The neutral default of `kind` for a definition whose `obje` header
/// (bounding radius `+0x4`, offset `+0x8`) is read through `def`.
pub fn neutral(kind: ObjectKind, def: &Definition<'_>) -> Floater {
    let radius = float_at(def, 0x4);
    let radius = if radius.is_finite() && radius > 0.0 { radius } else { FALLBACK_RADIUS };
    let offset = [0x8, 0xc, 0x10].map(|at| float_at(def, at));
    let offset = if offset.iter().all(|v| v.is_finite()) { offset } else { [0.0; 3] };
    // The cube inscribed in the bounding sphere.
    let half = radius / 3.0f32.sqrt();
    let (density, drag) = match kind {
        ObjectKind::Vehicle => (VEHICLE_DENSITY, VEHICLE_DRAG),
        ObjectKind::Crate => (CRATE_DENSITY, CRATE_DRAG),
        ObjectKind::Biped => (BIPED_DENSITY, BIPED_DRAG),
        ObjectKind::Item | ObjectKind::Scenery | ObjectKind::Machine => (NO_LIFT_DENSITY, [0.0, 0.0, 1.0]),
    };
    Floater {
        mass: 1.0,
        density,
        drag,
        min: offset.map(|c| c - half),
        max: offset.map(|c| c + half),
        center_of_mass: offset,
    }
}

/// The floater of a `kind` definition: the claiming source's values when
/// it gives valid ones; when a source claims the format and gives none (or
/// invalid ones) the neutral box with no lift ([`Source::Unlifted`]); with
/// no source for the format the neutral default, logged once per
/// definition.
pub fn resolve(sources: &FloaterSources, kind: ObjectKind, def: &Definition<'_>) -> Resolved {
    let claiming = sources.claiming(bridge::home(def.format), def.datum);
    if let Some(floater) = claiming.and_then(|s| s.floater(kind, def)).filter(Floater::is_valid) {
        return Resolved { floater, source: Source::Definition };
    }
    if let Some(source) = claiming {
        // The definition's own game was asked and says it does not float:
        // a vehicle with the `none` class, no water drag or no physics
        // body must not ride the neutral half-under default.
        let floater = Floater { density: NO_LIFT_DENSITY, ..neutral(kind, def) };
        logging::log_once!(
            warn,
            target: "buoyancy",
            key: format_args!("{} {:#x}", kind.word(), def.datum),
            "{} definition {:#x} ({:?}, source {}) gives no water values: no lift (density {}, drag {:?})",
            kind.word(),
            def.datum,
            def.format,
            source.model(),
            floater.density,
            &floater.drag[..2]
        );
        return Resolved { floater, source: Source::Unlifted };
    }
    let floater = neutral(kind, def);
    logging::log_once!(
        warn,
        target: "buoyancy",
        key: format_args!("{} {:#x}", kind.word(), def.datum),
        "{} definition {:#x} ({:?}) gives no water values: the neutral default (density {}, drag {:?}, the box inscribed in its bounding sphere)",
        kind.word(),
        def.datum,
        def.format,
        floater.density,
        &floater.drag[..2]
    );
    Resolved { floater, source: Source::Neutral }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buoyancy::{Sample, step_in};
    use crate::vehicle_behaviour::Motion;
    use sim_core::water::{Bodies, WaveSurfaces};
    use sim_tags::{Fault, TagLoc};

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
            Some(Sample { height: 10.0, normal: [0.0, 0.0, 1.0] })
        }
    }

    fn bodies() -> Bodies {
        let b = Bodies::default();
        b.register(Arc::new(Flat));
        b
    }

    /// A definition whose bounding sphere has radius 3 about the root.
    fn words(at: u32) -> u32 {
        match at {
            0x4 => 3.0f32.to_bits(),
            _ => 0,
        }
    }

    fn def(format: TagFormat) -> Definition<'static> {
        Definition { datum: 0xe1e1_0042, address: 0x1000, format, word: &words, tags: &NoTags }
    }

    fn still() -> Motion {
        Motion { linear: [0.0; 3], angular: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] }
    }

    /// The motion after a tick of the floater, its centre at z 8 (the
    /// box wholly under the surface at 10), moving at `velocity`.
    fn tick(r: &Resolved, bodies: &Bodies, velocity: [f32; 3]) -> Motion {
        let m = Motion { linear: velocity, ..still() };
        step_in(bodies, 1, &r.floater, [0.0, 0.0, 8.0], m, DT, G)
    }

    struct Fake(TagFormat, Option<Floater>);

    impl FloaterSource for Fake {
        fn model(&self) -> MovementModel {
            MovementModel::of_format(self.0)
        }
        fn floater(&self, _: ObjectKind, _: &Definition<'_>) -> Option<Floater> {
            self.1
        }
    }

    #[test]
    fn the_header_kinds_that_float_are_biped_vehicle_and_crate() {
        assert_eq!(ObjectKind::of_header(0), Some(ObjectKind::Biped));
        assert_eq!(ObjectKind::of_header(1), Some(ObjectKind::Vehicle));
        assert_eq!(ObjectKind::of_header(11), Some(ObjectKind::Crate));
        for other in [2u8, 3, 4, 5, 6, 7, 8, 9, 10, 12, 200] {
            assert_eq!(ObjectKind::of_header(other), None, "{other}");
        }
        // A source that opts in also sees items and scenery.
        for item in [2u8, 3, 4] {
            assert_eq!(ObjectKind::of_header_opt_in(item), Some(ObjectKind::Item));
        }
        assert_eq!(ObjectKind::of_header_opt_in(6), Some(ObjectKind::Scenery));
        assert_eq!(ObjectKind::of_header_opt_in(7), Some(ObjectKind::Machine));
        assert_eq!(ObjectKind::of_header(7), None);
        assert_eq!(ObjectKind::of_header_opt_in(1), Some(ObjectKind::Vehicle));
        assert_eq!(ObjectKind::of_header_opt_in(5), None);
    }

    /// The neutral box is the cube in the bounding sphere, valid, and
    /// centred on the offset.
    #[test]
    fn the_neutral_floater_is_valid_and_boxed_in_the_bounding_sphere() {
        let words = |at: u32| match at {
            0x4 => 3.0f32.to_bits(),
            0x8 => 1.0f32.to_bits(),
            _ => 0,
        };
        let d = Definition { word: &words, ..def(TagFormat::Halo2) };
        for kind in [ObjectKind::Vehicle, ObjectKind::Biped, ObjectKind::Crate, ObjectKind::Item, ObjectKind::Scenery, ObjectKind::Machine] {
            let f = neutral(kind, &d);
            assert!(f.is_valid(), "{kind:?}");
            assert_eq!(f.center_of_mass, [1.0, 0.0, 0.0]);
            let half = 3.0 / 3.0f32.sqrt();
            assert!((f.max[0] - f.min[0] - 2.0 * half).abs() < 1e-5);
            assert!((f.max[0] + f.min[0] - 2.0).abs() < 1e-5);
        }
        // A radius that is no length takes the fallback.
        let none = |_: u32| 0u32;
        let d = Definition { word: &none, ..def(TagFormat::Halo2) };
        let f = neutral(ObjectKind::Vehicle, &d);
        assert!(f.is_valid());
        assert!((f.max[2] - f.min[2] - 2.0 * FALLBACK_RADIUS / 3.0f32.sqrt()).abs() < 1e-5);
    }

    /// Per object kind, in water: a vehicle and a crate are lifted, a
    /// biped is not and is slowed.
    #[test]
    fn a_vehicle_and_a_crate_float_and_a_biped_stands_on_the_bottom() {
        let sources = FloaterSources::default();
        let b = bodies();
        let lift = |kind| {
            let r = resolve(&sources, kind, &def(TagFormat::Halo2));
            assert_eq!(r.source, Source::Neutral, "{kind:?}");
            tick(&r, &b, [0.0; 3]).linear[2]
        };
        let vehicle = lift(ObjectKind::Vehicle);
        let crate_ = lift(ObjectKind::Crate);
        let biped = lift(ObjectKind::Biped);
        assert!(vehicle > 0.0 && crate_ > 0.0, "{vehicle} {crate_}");
        assert!(vehicle > crate_, "a denser crate rides lower: {vehicle} {crate_}");
        assert!(biped >= 0.0 && biped < vehicle * 1.0e-3, "no lift for a biped: {biped}");
        // Half under (the box is centred on the surface), the lift is the
        // same submerged share over each density: lift x density matches.
        assert!((vehicle * VEHICLE_DENSITY - crate_ * CRATE_DENSITY).abs() < 1e-3 * vehicle, "{vehicle} {crate_}");
        // The lighter vehicle's half-under lift already beats gravity.
        assert!(vehicle / DT > G, "{}", vehicle / DT);
        // Drag slows a wading biped, a drop in its speed and none in height.
        let r = resolve(&sources, ObjectKind::Biped, &def(TagFormat::Halo2));
        let moving = tick(&r, &b, [4.0, 0.0, 0.0]);
        assert!(moving.linear[0] < 4.0 && moving.linear[0] > 0.0, "{:?}", moving.linear);
    }

    /// A Warthog of a Halo 2 definition (no water values, no source) on a
    /// level with a wave body rises; with no body it is untouched.
    #[test]
    fn a_halo_2_warthog_on_a_wave_body_rises_and_with_no_body_is_untouched() {
        let sources = FloaterSources::default();
        let r = resolve(&sources, ObjectKind::Vehicle, &def(TagFormat::Halo2));
        assert_eq!(r.source, Source::Neutral);
        let out = tick(&r, &bodies(), [0.0; 3]);
        assert!(out.linear[2] > 0.0, "{out:?}");
        let empty = Bodies::default();
        assert_eq!(tick(&r, &empty, [0.0; 3]), still());
        assert_eq!(tick(&r, &empty, [3.0, 0.0, -1.0]).linear, [3.0, 0.0, -1.0]);
    }

    /// A source that claims the format gives the values; one that gives
    /// none, or invalid ones, or another format's, leaves the default.
    #[test]
    fn a_claiming_source_gives_its_values_and_otherwise_the_default_stands() {
        let sink = Floater {
            mass: 10.0,
            density: 4.0,
            drag: [0.0; 3],
            min: [-1.0, -1.0, -1.0],
            max: [1.0, 1.0, 1.0],
            center_of_mass: [0.0; 3],
        };
        let mut sources = FloaterSources::default();
        sources.register(Arc::new(Fake(TagFormat::Halo3, Some(sink))));
        let from = resolve(&sources, ObjectKind::Vehicle, &def(TagFormat::Halo3));
        assert_eq!((from.source, from.floater), (Source::Definition, sink));
        let b = bodies();
        let neutral_lift = tick(&resolve(&sources, ObjectKind::Vehicle, &def(TagFormat::Halo2)), &b, [0.0; 3]).linear[2];
        let sunk = tick(&from, &b, [0.0; 3]).linear[2];
        assert!(sunk < neutral_lift, "denser: less lift {sunk} {neutral_lift}");
        // Another format: not claimed.
        assert_eq!(resolve(&sources, ObjectKind::Vehicle, &def(TagFormat::Halo1)).source, Source::Neutral);
    }

    /// A claimed definition that gives no values, or values that cannot
    /// float, has no lift: it is not the half-under neutral default. Per
    /// kind, in water, with numbers.
    #[test]
    fn a_claimed_definition_with_no_values_has_no_lift() {
        let b = bodies();
        let mut none = FloaterSources::default();
        none.register(Arc::new(Fake(TagFormat::Halo3, None)));
        let mut bad = FloaterSources::default();
        bad.register(Arc::new(Fake(TagFormat::Halo3, Some(Floater::default()))));
        for sources in [&none, &bad] {
            for kind in [ObjectKind::Vehicle, ObjectKind::Crate, ObjectKind::Biped] {
                let r = resolve(sources, kind, &def(TagFormat::Halo3));
                assert_eq!(r.source, Source::Unlifted, "{kind:?}");
                assert_eq!(r.floater.density, NO_LIFT_DENSITY);
                assert!(r.floater.is_valid(), "still a body the step can drag");
                // At most 4.1712 / 1000 a second of lift (the share under
                // is at most 1), where the neutral vehicle's is 8.34.
                let lift = tick(&r, &b, [0.0; 3]).linear[2];
                assert!(lift >= 0.0 && lift / DT < G / 900.0, "{kind:?}: {}", lift / DT);
            }
        }
        // The neutral vehicle's push at the same depth is 2000 times a
        // no-lift body's (density 0.5 against 1000).
        let neutral_vehicle = resolve(&FloaterSources::default(), ObjectKind::Vehicle, &def(TagFormat::Halo3));
        assert_eq!(neutral_vehicle.source, Source::Neutral);
        let none_lift = tick(&resolve(&none, ObjectKind::Vehicle, &def(TagFormat::Halo3)), &b, [0.0; 3]).linear[2];
        let ratio = tick(&neutral_vehicle, &b, [0.0; 3]).linear[2] / none_lift;
        assert!((ratio - BIPED_DENSITY / VEHICLE_DENSITY).abs() < 1.0, "{ratio}");
        // Drag still slows it.
        let r = resolve(&none, ObjectKind::Vehicle, &def(TagFormat::Halo3));
        assert!(tick(&r, &b, [4.0, 0.0, 0.0]).linear[0] < 4.0);
    }

    /// A source that says a biped floats is believed.
    #[test]
    fn a_biped_whose_tag_says_it_floats_floats() {
        let float = Floater { density: 0.5, ..neutral(ObjectKind::Vehicle, &def(TagFormat::Halo3)) };
        let mut sources = FloaterSources::default();
        sources.register(Arc::new(Fake(TagFormat::Halo3, Some(float))));
        let r = resolve(&sources, ObjectKind::Biped, &def(TagFormat::Halo3));
        assert_eq!(r.source, Source::Definition);
        assert!(tick(&r, &bodies(), [0.0; 3]).linear[2] > 0.0);
    }

    #[test]
    fn floating_routes_by_the_shared_table() {
        bridge::check_table::<dyn FloaterSource>(Capability::Floating, || Arc::new(Fake(TagFormat::Halo1, None)));
    }

    #[test]
    fn a_second_source_of_the_same_model_replaces_the_first_and_each_object_takes_its_own() {
        let mut sources = FloaterSources::default();
        let float = Floater { density: 0.5, ..neutral(ObjectKind::Vehicle, &def(TagFormat::Halo3)) };
        sources.register(Arc::new(Fake(TagFormat::Halo3, None)));
        sources.register(Arc::new(Fake(TagFormat::Halo3, Some(float))));
        sources.register(Arc::new(Fake(TagFormat::Halo1, None)));
        let h3 = sources.claiming(MovementModel::Halo3, 1).expect("Halo 3's source");
        assert!(h3.floater(ObjectKind::Vehicle, &def(TagFormat::Halo3)).is_some(), "the second replaced the first");
        assert!(sources.claiming(MovementModel::Halo1, 1).is_some());
        assert!(sources.claiming(MovementModel::Halo2, 1).is_none(), "nothing for Halo 2 here: a gap");
    }
}
