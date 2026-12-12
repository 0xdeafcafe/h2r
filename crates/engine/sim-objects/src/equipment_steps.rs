//! The equipment seam (docs/dev/multi-game.md, "Seams"; docs/games/h3/equipment.md):
//! a game other than Halo 2 runs a unit's deployable equipment (a bubble
//! shield, a trip mine, a regenerator) through an [`EquipmentStep`] it
//! registers at startup. Halo 2 has no equipment a unit carries and uses:
//! its `eqip` is a powerup or grenade pickup. The engine names no game: a
//! step says which [`MovementModel`] key it serves and claims a definition
//! by its format (rule 5, by content), as the weapon, grenade and projectile
//! steps do.
//!
//! The values cross as plain data. The host owns the world: it says who used
//! the equipment and what lies in reach, spawns the deployed object from the
//! equipment's own definition, and applies the [`Action`]s a tick answers.
//! The step keeps what a deployed item remembers (its age, a mine's trigger)
//! in its store ([`EquipmentStepHost::store`]).
//!
//! | Question | Who answers |
//! |---|---|
//! | the unit's use: whether and where an item deploys | [`EquipmentStep::deploy`] |
//! | the item the host made from the answer | the host; [`EquipmentStep::deployed`] starts its state |
//! | each tick of a deployed item | [`EquipmentStep::tick`]: the actions the host applies |
//! | what lies within a radius of the item | the host ([`EquipmentStepHost::near`]) |
//! | the item is deleted | [`EquipmentStep::forget`] |
//! | the unit's slot: taking an item up, what it holds, a charge spent | [`EquipmentStep::pickup`], [`EquipmentStep::held`], [`EquipmentStep::spent`] |
//!
//! [`crate::equipment_use`] is the host's side that needs no guest memory
//! (the use, the commit, the vitals' arithmetic), tested over a fake host.

use std::sync::{Arc, Mutex};

use sim_tags::formats::TagFormat;
use sim_world::Store;

use crate::movement::MovementModel;
pub use crate::weapon_steps::{Route, Unported};

/// A position, direction or velocity.
pub type Vec3 = [f32; 3];

/// A surface the unit's aim meets within reach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub position: Vec3,
    pub normal: Vec3,
}

/// A unit using the equipment it holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Use {
    /// The unit's handle.
    pub unit: u32,
    /// The unit's feet.
    pub position: Vec3,
    /// The unit's aim, horizontal.
    pub forward: Vec3,
    /// The surface the aim meets within the equipment's reach, if any.
    pub surface: Option<Surface>,
    /// The charges the unit holds of this equipment, this use included.
    pub charges: i16,
}

/// What a unit's slot holds: the equipment's definition and its charges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    /// The equipment's definition datum.
    pub definition: u32,
    pub charges: i16,
}

/// Why an item does not deploy or is not taken up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The definition is no deployable kind of the step's.
    NotDeployable,
    /// The unit holds no charge.
    NoCharges,
    /// The kind sticks to a surface and the aim meets none.
    NoSurface,
    /// The unit's slot already holds equipment.
    Holding,
}

/// An item that deploys: the host spawns an object of the equipment's own
/// definition here and starts it with [`EquipmentStep::deployed`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Deploy {
    pub position: Vec3,
    /// The object's up direction (a mine's is the wall's normal).
    pub up: Vec3,
    /// The ticks it lasts; 0 for until destroyed.
    pub lifetime: u32,
    /// The unit's charges after the use.
    pub charges: i16,
}

/// A deployed item as the host sees it this tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    /// The item object's handle, the key of the step's state.
    pub handle: u32,
    /// The equipment's definition datum.
    pub definition: u32,
    /// The unit that deployed it.
    pub owner: u32,
    pub position: Vec3,
    pub up: Vec3,
}

/// What a thing near an item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    Unit,
    Projectile,
}

/// A thing within reach of an item, as the host reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Near {
    pub handle: u32,
    pub body: Body,
    pub position: Vec3,
    /// World units a second.
    pub velocity: Vec3,
    /// A unit's aim; zero for a projectile.
    pub forward: Vec3,
    /// The thing is the item's owner, or on the owner's team in a team
    /// match; a projectile of an ally.
    pub allied: bool,
    /// A unit's shield and body, each a fraction of its maximum (1 is full).
    pub shield: f32,
    pub health: f32,
}

/// What a tick asks the host to do. A host that cannot do one logs the gap
/// once ([`note_host_gap`]) and goes on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Raise a unit's shield and body by these fractions of the maximum.
    Heal { unit: u32, shield: f32, health: f32 },
    /// Lower a unit's shield by a fraction of the maximum.
    DrainShield { unit: u32, fraction: f32 },
    /// Scale the recharge of the shield of a unit inside a bubble or a
    /// regenerator this tick: the delay's, the rate's and the ceiling's
    /// factors, a factor of zero or less meaning the tag set none (1).
    ScaleRecharge { unit: u32, delay: f32, rate: f32, ceiling: f32 },
    /// Add to a unit's velocity (world units a second).
    Impulse { unit: u32, velocity: Vec3 },
    /// A projectile that met a bubble: the host detonates it where it is
    /// (`detonate`) or deletes it.
    Stop { projectile: u32, detonate: bool },
    /// Whiten a unit's screen for `ticks`, `strength` of full.
    Blind { unit: u32, ticks: u32, strength: f32 },
    /// Blank a unit's motion tracker for `ticks`.
    Jam { unit: u32, ticks: u32 },
    /// The item's own detonation: its detonation damage effect where it
    /// stands, then it is deleted.
    Detonate,
    /// The item spawns its cover: the host makes an object of the
    /// definition `object` (all ones for none: a gap) where the item is,
    /// moving at `velocity` along its up. `radius` is the spawner's reach,
    /// which the host does not spread the object over.
    SpawnCover { object: u32, radius: f32, velocity: f32 },
    /// The item's own spawned object (a bubble's dome, a mine's body, a
    /// lift's column): the host makes an object of the definition `object`
    /// where the item is, facing as it does, tells the step
    /// ([`EquipmentStep::attached`]) and deletes it with the item. A tag
    /// that names none asks nothing.
    Attach { object: u32 },
    /// The item has run its course: the host deletes it.
    Expire,
}

/// What a step may reach beyond the item's handle; the host owns all of it.
pub trait EquipmentStepHost {
    /// The game's store of section `kind` in the host's world; a step
    /// downcasts it through [`Store::as_any_mut`].
    fn store(&mut self, kind: u16) -> Option<&mut dyn Store>;
    /// The units and projectiles within `radius` of `center`, each with its
    /// side relative to `owner`.
    fn near(&mut self, _owner: u32, _center: Vec3, _radius: f32) -> Vec<Near> {
        Vec::new()
    }
}

/// A host with nothing behind it: every step is unported there.
pub struct NoHost;

impl EquipmentStepHost for NoHost {
    fn store(&mut self, _: u16) -> Option<&mut dyn Store> {
        None
    }
}

/// A game's equipment behaviour for the definitions it claims. `word` reads
/// the definition's root by offset, as the vehicle and water readers do.
pub trait EquipmentStep: Send + Sync {
    /// The sandbox key this step runs under ([`MovementModel::word`]).
    fn model(&self) -> MovementModel;
    /// Whether definitions in `format` carry this game's equipment data.
    fn claims(&self, format: TagFormat) -> bool;
    /// Whether the definition is a deployable kind of this game.
    fn deployable(&self, format: TagFormat, word: &dyn Fn(u32) -> u32) -> bool;
    /// The use input: whether and where the item deploys.
    fn deploy(
        &self,
        format: TagFormat,
        word: &dyn Fn(u32) -> u32,
        request: &Use,
        host: &mut dyn EquipmentStepHost,
    ) -> Result<Result<Deploy, Refused>, Unported>;
    /// The host made the item object of a [`Deploy`]: its state starts.
    fn deployed(
        &self,
        format: TagFormat,
        word: &dyn Fn(u32) -> u32,
        item: &Item,
        host: &mut dyn EquipmentStepHost,
    ) -> Result<(), Unported>;
    /// One tick of a deployed item. An item with no state (a pickup lying
    /// on the ground) answers nothing.
    fn tick(
        &self,
        format: TagFormat,
        word: &dyn Fn(u32) -> u32,
        item: &Item,
        host: &mut dyn EquipmentStepHost,
    ) -> Result<Vec<Action>, Unported>;
    /// The item is deleted, or the unit is: its state is dropped, and a
    /// unit's slot with it.
    fn forget(&self, item: u32, host: &mut dyn EquipmentStepHost);
    /// The host made the object an [`Action::Attach`] or [`Action::SpawnCover`]
    /// asked for: the step keeps its handle against the item's end.
    fn attached(&self, _item: u32, _object: u32, _host: &mut dyn EquipmentStepHost) {}
    /// The objects the item spawned and still owns; the host deletes them
    /// when it ends the item, before [`EquipmentStep::forget`].
    fn children(&self, _item: u32, _host: &mut dyn EquipmentStepHost) -> Vec<u32> {
        Vec::new()
    }
    /// The unit takes the item of `definition` up into its slot: what the
    /// slot holds after, or why not. A step with no slot answers unported.
    fn pickup(
        &self,
        _format: TagFormat,
        _word: &dyn Fn(u32) -> u32,
        _unit: u32,
        _definition: u32,
        _host: &mut dyn EquipmentStepHost,
    ) -> Result<Result<Held, Refused>, Unported> {
        Err(NO_SLOT)
    }
    /// What the unit's slot holds, `None` when it is empty.
    fn held(&self, _unit: u32, _host: &mut dyn EquipmentStepHost) -> Result<Option<Held>, Unported> {
        Err(NO_SLOT)
    }
    /// The unit's slot after a use: `charges` left (0 empties it).
    fn spent(&self, _unit: u32, _charges: i16, _host: &mut dyn EquipmentStepHost) -> Result<(), Unported> {
        Err(NO_SLOT)
    }
}

/// The gap of a step that keeps no equipment slot.
pub const NO_SLOT: Unported = "the step keeps no equipment slot";

/// A unit whose motion tracker is blanked, by the game tick it is blanked
/// until (exclusive). Process state, not saved: a jam is a few ticks long.
static JAMMED: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());

/// Blanks `unit`'s motion tracker until game tick `until`, never earlier
/// than it already is.
pub fn jam(unit: u32, until: u32) {
    let mut g = JAMMED.lock().unwrap_or_else(|e| e.into_inner());
    match g.iter_mut().find(|(u, _)| *u == unit) {
        Some((_, t)) => *t = (*t).max(until),
        None => g.push((unit, until)),
    }
}

/// Whether `unit`'s motion tracker is blanked at game tick `now`; the HUD
/// reads it. Entries that have run out are dropped.
pub fn jammed(unit: u32, now: u32) -> bool {
    let mut g = JAMMED.lock().unwrap_or_else(|e| e.into_inner());
    g.retain(|(_, t)| *t > now);
    g.iter().any(|(u, _)| *u == unit)
}

/// The registered steps, one per model key.
#[derive(Clone, Default)]
pub struct EquipmentSteps(Vec<Arc<dyn EquipmentStep>>);

impl EquipmentSteps {
    /// Registers `step`, replacing an earlier step for the same model.
    pub fn register(&mut self, step: Arc<dyn EquipmentStep>) {
        self.0.retain(|s| s.model() != step.model());
        self.0.push(step);
    }

    /// The step `model` runs under, if one is registered.
    pub fn for_model(&self, model: MovementModel) -> Option<&dyn EquipmentStep> {
        self.0.iter().find(|s| s.model() == model).map(|s| &**s)
    }

    /// Whether no step is registered: every match is Halo 2's.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether any registered step claims definitions in `format`.
    pub fn claims_any(&self, format: TagFormat) -> bool {
        self.0.iter().any(|s| s.claims(format))
    }

    /// What a match with equipment in `format` runs under `model`: the data
    /// and the model must both be the game's. An empty registry, or data no
    /// step claims, is Halo 2's with no gap.
    pub fn route(&self, model: MovementModel, format: TagFormat) -> Route {
        if !self.claims_any(format) {
            return Route::Halo2;
        }
        match self.for_model(model) {
            Some(s) if s.claims(format) => Route::Registered(model),
            _ => Route::Gap(model),
        }
    }
}

static REGISTERED: Mutex<Option<Arc<EquipmentSteps>>> = Mutex::new(None);

/// The process's registry, filled at startup ([`register`]).
pub fn registered() -> Arc<EquipmentSteps> {
    REGISTERED.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// Registers `step` in the process's registry.
pub fn register(step: Arc<dyn EquipmentStep>) {
    let mut g = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
    let mut steps = g.as_deref().cloned().unwrap_or_default();
    steps.register(step);
    *g = Some(Arc::new(steps));
}

/// A step's answer: the value when it ran; an unported step logs its gap
/// once and answers `None`, and the item does nothing.
pub fn ran<T>(answer: Result<T, Unported>, model: MovementModel) -> Option<T> {
    match answer {
        Ok(v) => Some(v),
        Err(why) => {
            crate::steps::note_unported(model, "equipment", why);
            logging::log_once!(warn, target: "gap", key: format_args!("equipment {model} {why}"), "{model} equipment: {why}");
            None
        }
    }
}

/// A host that cannot apply an [`Action`] says so here: logged once per
/// action and reason, never a panic.
pub fn note_host_gap(action: &'static str, why: &'static str) {
    logging::log_once!(warn, target: "gap", key: format_args!("equipment action {action}"), "equipment: the host does not apply `{action}`: {why}");
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;

    impl EquipmentStep for Fake {
        fn model(&self) -> MovementModel {
            MovementModel::Halo3
        }
        fn claims(&self, format: TagFormat) -> bool {
            format == TagFormat::Halo3
        }
        fn deployable(&self, _: TagFormat, _: &dyn Fn(u32) -> u32) -> bool {
            true
        }
        fn deploy(
            &self,
            _: TagFormat,
            _: &dyn Fn(u32) -> u32,
            _: &Use,
            _: &mut dyn EquipmentStepHost,
        ) -> Result<Result<Deploy, Refused>, Unported> {
            Err("fake")
        }
        fn deployed(&self, _: TagFormat, _: &dyn Fn(u32) -> u32, _: &Item, _: &mut dyn EquipmentStepHost) -> Result<(), Unported> {
            Ok(())
        }
        fn tick(&self, _: TagFormat, _: &dyn Fn(u32) -> u32, _: &Item, _: &mut dyn EquipmentStepHost) -> Result<Vec<Action>, Unported> {
            Ok(vec![Action::Expire])
        }
        fn forget(&self, _: u32, _: &mut dyn EquipmentStepHost) {}
    }

    #[test]
    fn an_empty_registry_is_halo_twos() {
        let steps = EquipmentSteps::default();
        assert!(steps.is_empty());
        assert_eq!(steps.route(MovementModel::Halo3, TagFormat::Halo3), Route::Halo2);
    }

    #[test]
    fn a_claimed_format_runs_the_registered_step_and_another_model_is_a_gap() {
        let mut steps = EquipmentSteps::default();
        steps.register(Arc::new(Fake));
        assert_eq!(steps.route(MovementModel::Halo3, TagFormat::Halo3), Route::Registered(MovementModel::Halo3));
        assert_eq!(steps.route(MovementModel::Halo2, TagFormat::Halo3), Route::Gap(MovementModel::Halo2));
        assert_eq!(steps.route(MovementModel::Halo3, TagFormat::Halo2), Route::Halo2);
    }

    #[test]
    fn registering_a_model_twice_keeps_one_step() {
        let mut steps = EquipmentSteps::default();
        steps.register(Arc::new(Fake));
        steps.register(Arc::new(Fake));
        assert_eq!(steps.0.len(), 1);
    }

    #[test]
    fn a_step_with_no_slot_answers_unported_not_a_panic() {
        let mut host = NoHost;
        assert_eq!(Fake.held(1, &mut host), Err(NO_SLOT));
        assert_eq!(Fake.spent(1, 0, &mut host), Err(NO_SLOT));
    }

    #[test]
    fn a_jam_lasts_until_its_tick_and_never_shortens() {
        jam(0x7001_0001, 40);
        jam(0x7001_0001, 30);
        assert!(jammed(0x7001_0001, 39));
        assert!(!jammed(0x7001_0001, 40));
        assert!(!jammed(0x7001_0002, 0));
    }

    #[test]
    fn an_unported_answer_is_none_not_a_panic() {
        assert_eq!(ran::<u8>(Err("no store"), MovementModel::Halo3), None);
        assert_eq!(ran(Ok(3), MovementModel::Halo3), Some(3));
    }
}
