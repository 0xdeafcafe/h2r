//! The projectile seam (docs/dev/multi-game.md, "Seams"; docs/games/h3/weapon-sim.md,
//! "Grenade projectiles"): a game other than Halo 2 adds to the projectile
//! step ([`crate::projectile_step`]) through a [`ProjectileStep`] it
//! registers at startup. Halo 2's step runs unchanged; it asks the host six
//! questions at six points, and a host with no answer leaves Halo 2's
//! behaviour as it is.
//!
//! | Question | Where in the step | Halo 2's path the answer rides on |
//! |---|---|---|
//! | [`ProjectileStep::drag`] | after gravity, each sub-step | the new velocity |
//! | [`ProjectileStep::stick`] | after a hit | the hold bit (flags bit 3) the sticky plasma grenade is held by |
//! | [`ProjectileStep::detonation`] | before the end-state detonation | the detonation's effects and spawned projectiles, from the moved position |
//! | [`ProjectileStep::fuse`] | each tick, as the age timer advances | the age timer: held, or run out |
//! | [`ProjectileStep::follow`] | each tick of a held projectile | the position, carried with the object it stuck to |
//! | [`ProjectileStep::settle`] | each tick of a held projectile | the nose and roll of the stuck projectile |
//!
//! The engine names no game: a step is registered under its
//! [`MovementModel`] word, Halo 2's projectile update is the native entry
//! ([`crate::native`]), and a projectile routes through the shared router
//! ([`crate::bridge`], `projectile.flight`) by the match's model and its
//! definition's model word ([`step_for`]).

use std::sync::Arc;

use sim_tags::generated::Proj;
use sim_world::Store;

use crate::bridge::{self, Capability, Entry, Global, Registry};
use crate::movement::MovementModel;
pub use crate::weapon_steps::Unported;

/// A velocity, position or direction.
pub type Vec3 = [f32; 3];

/// What a sub-step's flight knows before the collision.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    /// The projectile's handle, the key of the game's per-projectile state.
    pub handle: u32,
    pub velocity: Vec3,
    pub forward: Vec3,
    /// The sub-step's time, seconds.
    pub time: f32,
    /// The projectile's step count (its age in ticks).
    pub ticks: u32,
}

/// A step's answer to [`Flight`]: the velocity after drag. `turn` (radians
/// the nose turns toward the velocity this sub-step) and `spin` (radians per
/// second about the nose) are applied by the Halo 2 step to a projectile
/// whose definition does not align it to the velocity itself (flags bit 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    pub velocity: Vec3,
    pub turn: f32,
    pub spin: f32,
}

/// An object's world frame: its position and its forward and up vectors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub position: Vec3,
    pub forward: Vec3,
    pub up: Vec3,
}

/// What a hit knows: the velocity at the hit, and what the host read from
/// the collision.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// The projectile's handle.
    pub handle: u32,
    pub velocity: Vec3,
    /// The projectile's nose.
    pub forward: Vec3,
    /// The projectile's position where the hit holds it.
    pub position: Vec3,
    /// The object the hit is on (the collision record's hit object), none
    /// for the level.
    pub object: Option<u32>,
    /// The hit surface's normal; zero when not read.
    pub normal: Vec3,
    /// The hit surface's material response says `attach`.
    pub surface_attaches: bool,
    /// The hit object is a player the rules protect from attaching grenades.
    pub protected: bool,
}

/// The projectile sticks: it is held where the hit left it (Halo 2's hold).
/// `spin` is the angular speed the settling starts with, rad/s; the held
/// projectile's [`Settle`] carries it on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stick {
    pub spin: f32,
}

/// The projectile ends: its detonation runs at `origin`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detonation {
    pub origin: Vec3,
}

/// What the fuse knows each tick, before the age timer advances.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tick {
    pub handle: u32,
    /// The projectile's speed at the start of the tick.
    pub speed: f32,
    /// The tick's length, seconds.
    pub time: f32,
}

/// What a game's step does to the age timer (the fuse) this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fuse {
    /// Halo 2's timer runs as it is.
    Run,
    /// The timer does not advance this tick (it has not started).
    Hold,
    /// The timer is out: the projectile ends and detonates.
    Now,
}

/// One tick of a held (stuck) projectile settling: the nose turns `turn`
/// radians toward `target`, then rolls `roll` radians about itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settle {
    pub target: Vec3,
    pub turn: f32,
    pub roll: f32,
}

/// What a step may reach beyond the projectile's handle; the host owns it.
pub trait ProjectileStepHost {
    /// The `proj` record of `definition`.
    fn projectile(&mut self, definition: u32) -> Option<Arc<Proj>>;
    /// The world's store of `kind`, where a game keeps per-projectile state;
    /// `None` when the host has no world behind it.
    fn store(&mut self, _kind: u16) -> Option<&mut dyn Store> {
        None
    }
    /// The world frame of a live `object`; `None` when it is gone.
    fn object_frame(&mut self, _object: u32) -> Option<Frame> {
        None
    }
}

/// A host with nothing behind it: every question is unported there.
pub struct NoHost;

impl ProjectileStepHost for NoHost {
    fn projectile(&mut self, _: u32) -> Option<Arc<Proj>> {
        None
    }
}

/// A game's projectile behaviour for the definitions that carry its data.
pub trait ProjectileStep: Send + Sync {
    /// The model word the step is registered under.
    fn model(&self) -> MovementModel;
    /// Drag in flight; `None` when the definition has none.
    fn drag(&self, definition: u32, flight: &Flight, host: &mut dyn ProjectileStepHost)
    -> Result<Option<Drag>, Unported>;
    /// Whether a hit sticks.
    fn stick(&self, definition: u32, contact: &Contact, host: &mut dyn ProjectileStepHost)
    -> Result<Option<Stick>, Unported>;
    /// Where the detonation plays; `None` leaves the projectile's position.
    /// `position` and `velocity` are the projectile's; `normal` the last hit's.
    fn detonation(
        &self,
        definition: u32,
        position: Vec3,
        velocity: Vec3,
        normal: Option<Vec3>,
        host: &mut dyn ProjectileStepHost,
    ) -> Result<Option<Detonation>, Unported>;
    /// The fuse this tick: when the timer starts, and when an attached or
    /// slow projectile runs it out. The default leaves Halo 2's timer.
    fn fuse(&self, _handle: u32, _definition: u32, _tick: &Tick, _host: &mut dyn ProjectileStepHost) -> Result<Fuse, Unported> {
        Ok(Fuse::Run)
    }
    /// Where a held projectile that stuck to an object is this tick (world
    /// position), from the object's frame; `None` keeps it where it is.
    fn follow(&self, _handle: u32, _definition: u32, _host: &mut dyn ProjectileStepHost) -> Result<Option<Vec3>, Unported> {
        Ok(None)
    }
    /// A held projectile's settling this tick, from its nose `forward`;
    /// `None` when it has none.
    fn settle(
        &self,
        _handle: u32,
        _definition: u32,
        _time: f32,
        _forward: Vec3,
        _host: &mut dyn ProjectileStepHost,
    ) -> Result<Option<Settle>, Unported> {
        Ok(None)
    }
}

/// The registered entries, one per model word.
pub type ProjectileSteps = Registry<dyn ProjectileStep>;

impl Registry<dyn ProjectileStep> {
    /// Registers `step` under its model word, replacing an earlier entry.
    pub fn register(&mut self, step: Arc<dyn ProjectileStep>) {
        self.insert(step.model(), Entry::Step(step));
    }
}

/// The step a projectile of `definition` (its full datum) takes under the
/// match's `model`: the data and the model must both be the game's;
/// otherwise Halo 2's update (native, or a named gap).
pub fn step_for(steps: &ProjectileSteps, model: MovementModel, definition: u32) -> Option<(MovementModel, &dyn ProjectileStep)> {
    bridge::step_of(steps, Capability::Projectiles, model, definition)
}

static REGISTERED: Global<dyn ProjectileStep> = Global::new();

/// The process's registry, filled at startup ([`register`], [`register_entry`]).
pub fn registered() -> Arc<ProjectileSteps> {
    REGISTERED.get()
}

/// Registers `step` in the process's registry.
pub fn register(step: Arc<dyn ProjectileStep>) {
    REGISTERED.insert(step.model(), Entry::Step(step));
}

/// Registers `model`'s entry other than a step ([`Entry::Native`]: the
/// engine's projectile update; [`Entry::Host`]: the native entry's).
pub fn register_entry(model: MovementModel, entry: Entry<dyn ProjectileStep>) {
    REGISTERED.insert(model, entry);
}

/// A step's answer: the value when it ran; an unported step logs its gap and
/// answers `None`, and Halo 2's step runs as it is.
pub fn ran<T>(answer: Result<T, Unported>, model: MovementModel) -> Option<T> {
    match answer {
        Ok(v) => Some(v),
        Err(why) => {
            crate::steps::note_unported(model, "projectile", why);
            logging::gap!(None, "{model} projectiles: {why}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;

    impl ProjectileStep for Fake {
        fn model(&self) -> MovementModel {
            MovementModel::Halo3
        }
        fn drag(&self, _: u32, _: &Flight, _: &mut dyn ProjectileStepHost) -> Result<Option<Drag>, Unported> {
            Err("fake")
        }
        fn stick(&self, _: u32, _: &Contact, _: &mut dyn ProjectileStepHost) -> Result<Option<Stick>, Unported> {
            Ok(None)
        }
        fn detonation(
            &self,
            _: u32,
            _: Vec3,
            _: Vec3,
            _: Option<Vec3>,
            _: &mut dyn ProjectileStepHost,
        ) -> Result<Option<Detonation>, Unported> {
            Ok(None)
        }
    }

    #[test]
    fn projectiles_route_by_the_shared_table() {
        bridge::check_table::<dyn ProjectileStep>(Capability::Projectiles, || Arc::new(Fake));
    }

    #[test]
    fn a_projectiles_data_needs_the_model_that_enables_it() {
        use MovementModel::{Halo1, Halo2, Halo3};
        let mut steps = ProjectileSteps::default();
        steps.insert(Halo2, Entry::Native);
        steps.insert(Halo1, Entry::Host);
        steps.register(Arc::new(Fake));
        let route = |want, data| match steps.route(want, data) {
            bridge::Route::Step(m, _) => format!("step {m}"),
            other => format!("{other:?}"),
        };
        assert_eq!(route(Halo3, Halo3), "step halo3");
        assert_eq!(route(Halo2, Halo2), "Native(halo2)");
        assert_eq!(route(Halo1, Halo1), "Native(halo2)", "Halo 1's projectiles take Halo 2's update");
        assert_eq!(route(Halo2, Halo1), "Native(halo2)");
        assert!(route(Halo2, Halo3).starts_with("Gap"), "Halo 3's data under Halo 2's match");
        assert!(route(Halo3, Halo2).starts_with("Gap"), "Halo 2's data under Halo 3's match");
    }

    #[test]
    fn a_second_step_for_a_model_replaces_the_first() {
        let mut steps = ProjectileSteps::default();
        steps.register(Arc::new(Fake));
        steps.register(Arc::new(Fake));
        assert_eq!(steps.steps().count(), 1);
        let flight = Flight { handle: 1, velocity: [0.0; 3], forward: [1.0, 0.0, 0.0], time: 0.1, ticks: 0 };
        assert_eq!(steps.step(MovementModel::Halo3).unwrap().drag(1, &flight, &mut NoHost), Err("fake"));
    }
}
