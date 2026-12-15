//! The grenade seam (docs/dev/multi-game.md, "Seams"; docs/games/h3/weapon-sim.md,
//! "Grenade slots"): a game other than Halo 2 runs a unit's grenade slots
//! through a [`GrenadeStep`] it registers at startup. Halo 2 has two slots,
//! kept as two signed bytes in the unit body (`unit_part` `grenade_counts`),
//! a selected byte and a wanted byte; a game with more slots keeps the rest
//! in its own store and answers for all of them. The engine names no game: a
//! step is registered under its [`MovementModel`] word, Halo 2's two slots
//! are the native entry ([`crate::native`]), and the unit update routes the
//! match's globals through the shared router ([`crate::bridge`],
//! `unit.grenades`, [`step_for`]) by the match's model and the globals'
//! model word, the way the weapon update does ([`crate::weapon_steps`]).
//!
//! The values cross as plain data. The host owns the unit's bytes: it passes
//! the held state ([`Held`]: selected, wanted, the first two counts) and
//! writes the answer's [`Slots`] back. The step reads the globals' grenade
//! table through the host ([`GrenadeStepHost::grenades`]) and keeps what the
//! body has no room for (the other counts, the throw in flight) in its store
//! ([`GrenadeStepHost::store`]).
//!
//! | Question | Who answers |
//! |---|---|
//! | the selected and wanted slot and the first two counts | the host, from the body ([`Held`]) |
//! | the slot to take (`cbec0`'s answer) | [`GrenadeStep::pick`] |
//! | a pickup, a throw's start and release, a death drop, a loadout | the step's other methods; each answers the unit's new [`Slots`] |
//! | the unit's mode, its weapon's flags and whether two weapons are held | the host ([`ThrowCtx`]) |
//! | spawning the grenade, starting the animation mode, creating a dropped item | the host, from the step's answer |

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use sim_tags::grenade::Grenades;
use sim_world::Store;

use crate::movement::MovementModel;
use crate::bridge::{self, Capability, Entry, Global, Registry, Route, Why};
pub use crate::weapon_steps::Unported;

/// The slots a unit may have across every game; Halo 2 uses the first two.
pub const SLOTS: usize = 4;

/// The unit's flag word bit a pickup sets (`0x820a8988(unit, 0x4000000)` in
/// Halo 3's pickup, docs/games/h3/notes/2026-12-06-h3-weapons-research.md).
pub const PICKUP_FLAG: u32 = 0x400_0000;

/// The animation mode a throw asks for (`grenade`, `0x22`), and the mode it
/// asks for first when the unit holds two weapons (`0x70`).
pub const MODE_THROW: u16 = 0x22;
pub const MODE_THROW_DUAL: u16 = 0x70;
/// The fallback state a refused throw falls back to (`0x8a`) when the unit's
/// weapon mode allows it.
pub const STATE_THROW_FALLBACK: u16 = 0x8a;

/// What the host reads from the unit's body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    /// The selected slot, `-1` for none.
    pub selected: i8,
    /// The wanted slot, `-1` for none.
    pub wanted: i8,
    /// The counts of slots 0 and 1, the body's two bytes.
    pub low: [i8; 2],
}

impl Held {
    /// A unit with no grenades and nothing selected.
    pub const NONE: Held = Held { selected: -1, wanted: -1, low: [0; 2] };
}

/// A unit's slots after a step: every slot's count, for the host to write
/// back (selected, wanted and [`Slots::low`] go to the body).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slots {
    pub selected: i8,
    pub wanted: i8,
    /// The count of each slot; slots 0 and 1 are the body's.
    pub counts: [i8; SLOTS],
}

impl Slots {
    /// The slots of a unit that holds `held` and whose other counts are
    /// `high` (slots 2 and 3).
    pub fn join(held: Held, high: [i8; SLOTS - 2]) -> Slots {
        Slots { selected: held.selected, wanted: held.wanted, counts: [held.low[0], held.low[1], high[0], high[1]] }
    }

    /// Slots 0 and 1: the body's bytes.
    pub fn low(&self) -> [i8; 2] {
        [self.counts[0], self.counts[1]]
    }

    /// Slots 2 and 3: the store's.
    pub fn high(&self) -> [i8; SLOTS - 2] {
        [self.counts[2], self.counts[3]]
    }

    /// The body's three bytes.
    pub fn held(&self) -> Held {
        Held { selected: self.selected, wanted: self.wanted, low: self.low() }
    }
}

/// A pickup that was taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pickup {
    /// The slot that gained one.
    pub slot: u8,
    /// The unit's slots after the pickup.
    pub slots: Slots,
    /// The unit's flag word bits to set ([`PICKUP_FLAG`]); the host consumes
    /// the item.
    pub flags: u32,
}

/// What the host knows of the unit when a throw is asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThrowCtx {
    /// The unit's weapon mode (`+0x166`).
    pub weapon_mode: i16,
    /// The unit holds two weapons.
    pub dual: bool,
    /// The held weapon's `prevents_grenade_throwing` flag.
    pub prevents: bool,
    /// The match's unlimited-grenades setting: a throw takes none.
    pub unlimited: bool,
}

impl ThrowCtx {
    /// What a host knows of a unit's throw, with the match's
    /// unlimited-grenades setting ([`unlimited`]) added.
    pub fn of_match(weapon_mode: i16, dual: bool, prevents: bool) -> ThrowCtx {
        ThrowCtx { weapon_mode, dual, prevents, unlimited: unlimited() }
    }
}

static UNLIMITED: AtomicBool = AtomicBool::new(false);

/// The match's unlimited-grenades setting: the variant's flag (its
/// extension block, docs/extensions/game/game-options-extension.md) as the
/// game layer reads it. The game layer sets it each tick ([`set_unlimited`]);
/// a throw reads it through [`ThrowCtx::of_match`]. The engine reads no
/// variant: the setting is above it.
pub fn unlimited() -> bool {
    UNLIMITED.load(Ordering::Relaxed)
}

/// Sets the match's unlimited-grenades setting.
pub fn set_unlimited(on: bool) {
    UNLIMITED.store(on, Ordering::Relaxed);
}

/// Why a throw did not start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// No slot is selected, or the selected slot has none left.
    NoGrenade,
    /// The held weapon prevents throwing.
    Weapon,
}

/// A throw that starts: the host asks the animation graph for `mode` and, if
/// the graph refuses, for `fallback`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThrowStart {
    pub slot: u8,
    /// [`MODE_THROW_DUAL`] when two weapons are held, else [`MODE_THROW`].
    pub mode: u16,
    /// The mode and fallback state to try when the graph refuses `mode`:
    /// only when the unit's weapon mode is 0 or 7.
    pub fallback: Option<(u16, u16)>,
}

/// A grenade released: the host spawns `projectile` at the release event's
/// position along its direction, plays `effect`, and writes `slots` back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Release {
    pub slot: u8,
    /// The slot's `throwing_effect` and `projectile` tag datums (none is
    /// `0xffff_ffff`).
    pub effect: u32,
    pub projectile: u32,
    pub slots: Slots,
}

/// An item a dying unit drops: one per grenade it carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dropped {
    pub slot: u8,
    /// The slot's pickup `eqip` datum.
    pub equipment: u32,
}

/// What a unit is created or loaded with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Loadout {
    /// The biped definition's grenade type (`0` to `3`) and count.
    pub kind: i16,
    pub count: i16,
    /// The variant's four counts, if it has them.
    pub variant: Option<[i8; SLOTS]>,
}

/// What a step may reach beyond its unit handle; the host owns all of it.
pub trait GrenadeStepHost {
    /// The game's store of section `kind` in the host's world; a step
    /// downcasts it through [`Store::as_any_mut`].
    fn store(&mut self, kind: u16) -> Option<&mut dyn Store>;
    /// The match's globals' grenade table (`sim_tags::grenade`), `None` for
    /// globals not in the step's format.
    fn grenades(&mut self) -> Option<Arc<Grenades>>;
}

/// A host with nothing behind it: every step is unported there.
pub struct NoHost;

impl GrenadeStepHost for NoHost {
    fn store(&mut self, _: u16) -> Option<&mut dyn Store> {
        None
    }
    fn grenades(&mut self) -> Option<Arc<Grenades>> {
        None
    }
}

/// A game's grenade behaviour for the matches whose globals carry its data.
pub trait GrenadeStep: Send + Sync {
    /// The model word this step is registered under ([`MovementModel::word`]).
    fn model(&self) -> MovementModel;
    /// `cbec0`'s question: the slot to take walking from `want` (`-1` is 0),
    /// all ones for none; `third` is the walk's direction (zero keeps `want`
    /// when it has grenades).
    fn pick(&self, unit: u32, want: i16, third: i16, held: Held, host: &mut dyn GrenadeStepHost)
    -> Result<u16, Unported>;
    /// The unit touches the item whose definition is `item`: the slot it
    /// fills and the new slots, `None` when no slot takes it or the slot is
    /// full.
    fn pickup(&self, unit: u32, item: u32, held: Held, host: &mut dyn GrenadeStepHost)
    -> Result<Option<Pickup>, Unported>;
    /// The throw input: whether and how a throw starts. The count is not
    /// touched until the release.
    fn start(&self, unit: u32, ctx: ThrowCtx, held: Held, host: &mut dyn GrenadeStepHost)
    -> Result<Result<ThrowStart, Refused>, Unported>;
    /// The release event for `slot`: the count falls and the grenade is
    /// spawned. `None` when no throw of that slot was started or none is
    /// left.
    fn release(&self, unit: u32, slot: u8, ctx: ThrowCtx, held: Held, host: &mut dyn GrenadeStepHost)
    -> Result<Option<Release>, Unported>;
    /// The unit dies: the items it drops, and its slots (empty).
    fn drops(&self, unit: u32, held: Held, host: &mut dyn GrenadeStepHost) -> Result<(Vec<Dropped>, Slots), Unported>;
    /// The unit is created or its loadout is loaded: its slots.
    fn loadout(&self, unit: u32, load: Loadout, held: Held, host: &mut dyn GrenadeStepHost) -> Result<Slots, Unported>;
    /// The unit is deleted: its state is dropped.
    fn forget(&self, unit: u32, host: &mut dyn GrenadeStepHost);
}

/// The registered entries, one per model word.
pub type GrenadeSteps = Registry<dyn GrenadeStep>;

impl Registry<dyn GrenadeStep> {
    /// Registers `step` under its model word, replacing an earlier entry.
    pub fn register(&mut self, step: Arc<dyn GrenadeStep>) {
        self.insert(step.model(), Entry::Step(step));
    }
}

/// The step a match's grenade slots take when its globals' data is in
/// `data` and its movement model is `model`: the data and the model must
/// both be the game's. Halo 2's slots are the native entry (`None`, Halo
/// 2's path); another game's table is a named gap.
pub fn step_for(steps: &GrenadeSteps, model: MovementModel, data: MovementModel) -> Option<(MovementModel, &dyn GrenadeStep)> {
    match bridge::route_data(steps, Capability::Grenades, model, data, 0) {
        Route::Step(m, s) => Some((m, s)),
        // A named gap (a test run panics on it, `H2_GAPS=panic`).
        Route::Gap(m) if m.why == Why::Refused => {
            logging::gap!(None, "{model} grenades: the match has another game's grenade table and its movement model does not enable it")
        }
        Route::Native(_) | Route::Off | Route::Gap(_) => None,
    }
}

static REGISTERED: Global<dyn GrenadeStep> = Global::new();

/// The process's registry, which the composition root fills at startup
/// ([`register`], [`register_entry`]); the hosts' default `grenade_steps`.
pub fn registered() -> Arc<GrenadeSteps> {
    REGISTERED.get()
}

/// Registers `step` in the process's registry.
pub fn register(step: Arc<dyn GrenadeStep>) {
    REGISTERED.insert(step.model(), Entry::Step(step));
}

/// Registers `model`'s entry other than a step ([`Entry::Native`]: the
/// engine's two slots; [`Entry::Host`]: the native entry's).
pub fn register_entry(model: MovementModel, entry: Entry<dyn GrenadeStep>) {
    REGISTERED.insert(model, entry);
}

/// What a throw's start (`e7730`) does with the unit's counts and which
/// projectile it makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begin {
    /// Halo 2's own path: the caller indexes the body's two count bytes by
    /// the selected slot and reads the globals' retail grenade block.
    Halo2,
    /// Nothing is thrown; the unit's throw state becomes "refused".
    Refused,
    /// The grenade is made from `projectile`. `slots` go back to the body
    /// (and the counts' net word is marked) when `Some`.
    Made { projectile: u32, slots: Option<Slots> },
}

/// The throw's start through a registered step: Halo 2's start takes the
/// count when the grenade is made, so the step's start (which only checks)
/// and its release (which takes the count and names the projectile) run
/// together here. `counts_apply` is Halo 2's own condition for taking a count
/// at all (a unit in no vehicle whose throw state byte `+0x0d` is 0); without
/// it the grenade is made and no count falls. `step` is `None` when no step
/// serves the match or it is unported, and Halo 2's path answers.
pub fn begin(
    step: Option<(MovementModel, &dyn GrenadeStep)>,
    unit: u32,
    ctx: ThrowCtx,
    held: Held,
    counts_apply: bool,
    host: &mut dyn GrenadeStepHost,
) -> Begin {
    let Some((model, step)) = step else { return Begin::Halo2 };
    let started = match ran(step.start(unit, ctx, held, host), model) {
        Some(s) => s,
        None => return Begin::Halo2,
    };
    let Ok(throw) = started else { return Begin::Refused };
    let ctx = ThrowCtx { unlimited: ctx.unlimited || !counts_apply, ..ctx };
    match ran(step.release(unit, throw.slot, ctx, held, host), model) {
        Some(Some(r)) if r.projectile != u32::MAX => {
            Begin::Made { projectile: r.projectile, slots: counts_apply.then_some(r.slots) }
        }
        Some(_) => Begin::Refused,
        None => Begin::Halo2,
    }
}

/// A step's answer: the value when it ran. An unported step logs its gap
/// once and answers `None`, and the caller runs Halo 2's code.
pub fn ran<T>(answer: Result<T, Unported>, model: MovementModel) -> Option<T> {
    match answer {
        Ok(v) => Some(v),
        Err(why) => {
            crate::steps::note_unported(model, "grenade", why);
            logging::gap!(None, "{model} grenades: {why}")
        }
    }
}

/// What a grenade's release reads of the unit that throws it, in world
/// axes: the host fills it at the release event. A game whose release
/// places and launches the grenade by its own rule answers a [`Launch`]
/// ([`LaunchStep`]); the counts stay with [`GrenadeStep`] or Halo 2's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Throwing {
    /// The unit's handle and its definition's datum.
    pub unit: u32,
    pub definition: u32,
    /// The unit's origin, its aim (a unit vector) and its crouch (0 to 1).
    pub origin: [f32; 3],
    pub aim: [f32; 3],
    pub crouch: f32,
    /// The unit is a player's; it has an actor (an AI's).
    pub player: bool,
    pub actor: bool,
    /// The unit stands on its own: no parent and not limp.
    pub standing: bool,
    /// The grenade's velocity as it rides the hand (world units a second).
    pub held_velocity: [f32; 3],
    /// The throw was cut short under a full share: how far it got.
    pub dropped: Option<DropShare>,
}

/// A release cut short (the unit dropped the grenade mid-throw): the
/// share of the throw done (under 1), and a draw from the game's random
/// stream (0 to 1) the step may spend on the drop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropShare {
    pub share: f32,
    pub draw: f32,
}

/// Where a released grenade is placed and the velocity it leaves with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Launch {
    /// The grenade's new position; `None` leaves it where the hand put it.
    pub position: Option<[f32; 3]>,
    /// World units a second.
    pub velocity: [f32; 3],
}

/// A game's grenade release, routed by the thrower's definition's model
/// word ([`launch_for`]).
pub trait LaunchStep: Send + Sync {
    /// The model word this step is registered under.
    fn model(&self) -> MovementModel;
    /// The release's placement and velocity; `Ok(None)` keeps the host's.
    fn launch(&self, thrower: &Throwing, host: &mut dyn GrenadeStepHost) -> Result<Option<Launch>, Unported>;
}

static LAUNCHES: Global<dyn LaunchStep> = Global::new();

/// Registers `step`, replacing an earlier entry for the same model.
pub fn register_launch(step: Arc<dyn LaunchStep>) {
    LAUNCHES.insert(step.model(), Entry::Step(step));
}

/// Registers `model`'s launch entry other than a step ([`Entry::Native`]:
/// the engine's release; [`Entry::Host`]: the native entry's).
pub fn register_launch_entry(model: MovementModel, entry: Entry<dyn LaunchStep>) {
    LAUNCHES.insert(model, entry);
}

/// The process's launch registry.
pub fn launches() -> Arc<Registry<dyn LaunchStep>> {
    LAUNCHES.get()
}

/// Whether any game registered a launch step of its own: a host asks
/// before it reads the thrower's definition.
pub fn has_launches() -> bool {
    LAUNCHES.load().has_steps()
}

/// The launch step a thrower whose definition `definition` (its full
/// datum) has its data in `data` takes under the match's `model` (the
/// shared router, `grenade.launch`); `None` keeps the engine's release (the
/// native entry's, or a named gap).
pub fn launch_for(model: MovementModel, data: MovementModel, definition: u32) -> Option<Arc<dyn LaunchStep>> {
    let all = LAUNCHES.load();
    let (model, _) = bridge::step_of_data(&all, Capability::GrenadeLaunch, model, data, definition)?;
    all.step_arc(model)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Launcher;

    impl LaunchStep for Launcher {
        fn model(&self) -> MovementModel {
            MovementModel::Halo1
        }
        fn launch(&self, t: &Throwing, _: &mut dyn GrenadeStepHost) -> Result<Option<Launch>, Unported> {
            Ok(Some(Launch { position: None, velocity: t.aim }))
        }
    }

    #[test]
    fn a_launch_step_is_found_by_model_and_the_throwers_data() {
        register_launch(Arc::new(Launcher));
        register_launch_entry(MovementModel::Halo2, Entry::Native);
        assert!(launch_for(MovementModel::Halo1, MovementModel::Halo2, 1).is_none());
        assert!(launch_for(MovementModel::Halo2, MovementModel::Halo1, 1).is_none());
        assert!(launch_for(MovementModel::Halo2, MovementModel::Halo2, 1).is_none(), "the engine's release");
        let step = launch_for(MovementModel::Halo1, MovementModel::Halo1, 1).expect("registered");
        let t = Throwing {
            unit: 1,
            definition: 2,
            origin: [0.0; 3],
            aim: [1.0, 0.0, 0.0],
            crouch: 0.0,
            player: true,
            actor: false,
            standing: true,
            held_velocity: [0.0; 3],
            dropped: None,
        };
        assert_eq!(step.launch(&t, &mut NoHost), Ok(Some(Launch { position: None, velocity: [1.0, 0.0, 0.0] })));
    }

    struct Fake(MovementModel);

    impl GrenadeStep for Fake {
        fn model(&self) -> MovementModel {
            self.0
        }
        fn pick(&self, _: u32, _: i16, _: i16, _: Held, _: &mut dyn GrenadeStepHost) -> Result<u16, Unported> {
            Ok(3)
        }
        fn pickup(&self, _: u32, _: u32, _: Held, _: &mut dyn GrenadeStepHost) -> Result<Option<Pickup>, Unported> {
            Err("fake")
        }
        fn start(
            &self,
            _: u32,
            _: ThrowCtx,
            _: Held,
            _: &mut dyn GrenadeStepHost,
        ) -> Result<Result<ThrowStart, Refused>, Unported> {
            Err("fake")
        }
        fn release(
            &self,
            _: u32,
            _: u8,
            _: ThrowCtx,
            _: Held,
            _: &mut dyn GrenadeStepHost,
        ) -> Result<Option<Release>, Unported> {
            Err("fake")
        }
        fn drops(&self, _: u32, _: Held, _: &mut dyn GrenadeStepHost) -> Result<(Vec<Dropped>, Slots), Unported> {
            Err("fake")
        }
        fn loadout(&self, _: u32, _: Loadout, _: Held, _: &mut dyn GrenadeStepHost) -> Result<Slots, Unported> {
            Err("fake")
        }
        fn forget(&self, _: u32, _: &mut dyn GrenadeStepHost) {}
    }

    #[test]
    fn grenades_route_by_the_shared_table() {
        bridge::check_table::<dyn GrenadeStep>(Capability::Grenades, || Arc::new(Fake(MovementModel::Halo1)));
    }

    #[test]
    fn the_grenade_launch_routes_by_the_shared_table() {
        bridge::check_table::<dyn LaunchStep>(Capability::GrenadeLaunch, || Arc::new(Launcher));
    }

    #[test]
    fn globals_with_a_games_data_need_the_model_that_enables_it() {
        use MovementModel::{Halo1, Halo2, Halo3};
        let mut steps = GrenadeSteps::default();
        steps.insert(Halo2, Entry::Native);
        steps.insert(Halo1, Entry::Host);
        steps.register(Arc::new(Fake(Halo3)));
        assert_eq!(step_for(&steps, Halo3, Halo3).map(|(m, _)| m), Some(Halo3));
        assert!(matches!(steps.route(Halo2, Halo3), bridge::Route::Gap(m) if m.why == bridge::Why::Refused));
        assert!(matches!(steps.route(Halo3, Halo2), bridge::Route::Gap(m) if m.why == bridge::Why::Apart));
        for (want, data) in [(Halo2, Halo2), (Halo1, Halo1), (Halo1, Halo2), (Halo2, Halo1)] {
            assert!(matches!(steps.route(want, data), bridge::Route::Native(Halo2)), "{want} {data}: Halo 2's slots");
        }
    }

    #[test]
    fn a_second_step_for_a_model_replaces_the_first() {
        let mut steps = GrenadeSteps::default();
        steps.register(Arc::new(Fake(MovementModel::Halo3)));
        steps.register(Arc::new(Fake(MovementModel::Halo3)));
        assert_eq!(steps.steps().count(), 1);
        let step = steps.step(MovementModel::Halo3).unwrap();
        assert_eq!(step.pick(1, 0, 0, Held::NONE, &mut NoHost), Ok(3));
        assert_eq!(step.pickup(1, 2, Held::NONE, &mut NoHost), Err("fake"));
    }

    #[test]
    fn a_throw_reads_the_match_s_unlimited_setting() {
        // One test owns the process flag, so no other test sees it move.
        set_unlimited(false);
        assert_eq!(
            ThrowCtx::of_match(7, true, false),
            ThrowCtx { weapon_mode: 7, dual: true, prevents: false, unlimited: false }
        );
        set_unlimited(true);
        assert!(unlimited() && ThrowCtx::of_match(0, false, true).unlimited);
        set_unlimited(false);
    }

    #[test]
    fn a_registry_is_empty_until_a_step_is_registered() {
        let mut steps = GrenadeSteps::default();
        assert!(steps.is_empty());
        steps.register(Arc::new(Fake(MovementModel::Halo3)));
        assert!(!steps.is_empty());
    }

    #[test]
    fn the_slots_join_the_body_s_two_counts_to_the_store_s_two() {
        let held = Held { selected: 1, wanted: 2, low: [3, 4] };
        let s = Slots::join(held, [5, 6]);
        assert_eq!(s.counts, [3, 4, 5, 6]);
        assert_eq!((s.low(), s.high(), s.held()), ([3, 4], [5, 6], held));
    }

    /// A step that answers a throw: slot 2 with `left` grenades and a
    /// projectile, or a refusal.
    struct Thrower {
        refuse: Option<Refused>,
        projectile: u32,
        unported: bool,
    }

    impl GrenadeStep for Thrower {
        fn model(&self) -> MovementModel {
            MovementModel::Halo3
        }
        fn pick(&self, _: u32, _: i16, _: i16, _: Held, _: &mut dyn GrenadeStepHost) -> Result<u16, Unported> {
            Ok(0)
        }
        fn pickup(&self, _: u32, _: u32, _: Held, _: &mut dyn GrenadeStepHost) -> Result<Option<Pickup>, Unported> {
            Ok(None)
        }
        fn start(
            &self,
            _: u32,
            ctx: ThrowCtx,
            _: Held,
            _: &mut dyn GrenadeStepHost,
        ) -> Result<Result<ThrowStart, Refused>, Unported> {
            if self.unported {
                return Err("thrower");
            }
            Ok(match self.refuse {
                Some(r) => Err(r),
                None => Ok(ThrowStart { slot: 2, mode: if ctx.dual { MODE_THROW_DUAL } else { MODE_THROW }, fallback: None }),
            })
        }
        fn release(
            &self,
            _: u32,
            slot: u8,
            ctx: ThrowCtx,
            held: Held,
            _: &mut dyn GrenadeStepHost,
        ) -> Result<Option<Release>, Unported> {
            let mut slots = Slots::join(held, [3, 0]);
            if !ctx.unlimited {
                slots.counts[usize::from(slot)] -= 1;
            }
            Ok(Some(Release { slot, effect: u32::MAX, projectile: self.projectile, slots }))
        }
        fn drops(&self, _: u32, _: Held, _: &mut dyn GrenadeStepHost) -> Result<(Vec<Dropped>, Slots), Unported> {
            Err("thrower")
        }
        fn loadout(&self, _: u32, _: Loadout, _: Held, _: &mut dyn GrenadeStepHost) -> Result<Slots, Unported> {
            Err("thrower")
        }
        fn forget(&self, _: u32, _: &mut dyn GrenadeStepHost) {}
    }

    const HELD: Held = Held { selected: 2, wanted: 2, low: [1, 1] };

    fn begin_with(step: Option<&Thrower>, counts_apply: bool, unlimited: bool) -> Begin {
        let ctx = ThrowCtx { weapon_mode: 0, dual: false, prevents: false, unlimited };
        begin(step.map(|s| (MovementModel::Halo3, s as &dyn GrenadeStep)), 9, ctx, HELD, counts_apply, &mut NoHost)
    }

    #[test]
    fn a_throw_with_no_step_is_halo_2_s() {
        assert_eq!(begin_with(None, true, false), Begin::Halo2);
    }

    #[test]
    fn a_throw_takes_the_count_and_names_the_projectile() {
        let step = Thrower { refuse: None, projectile: 0x1234, unported: false };
        assert_eq!(
            begin_with(Some(&step), true, false),
            Begin::Made { projectile: 0x1234, slots: Some(Slots::join(HELD, [2, 0])) }
        );
    }

    #[test]
    fn a_throw_that_takes_no_count_writes_nothing_back() {
        let step = Thrower { refuse: None, projectile: 0x1234, unported: false };
        assert_eq!(begin_with(Some(&step), false, false), Begin::Made { projectile: 0x1234, slots: None });
    }

    #[test]
    fn a_refused_throw_and_a_missing_projectile_make_nothing() {
        let step = Thrower { refuse: Some(Refused::NoGrenade), projectile: 1, unported: false };
        assert_eq!(begin_with(Some(&step), true, false), Begin::Refused);
        let none = Thrower { refuse: None, projectile: u32::MAX, unported: false };
        assert_eq!(begin_with(Some(&none), true, false), Begin::Refused);
    }

    #[test]
    #[should_panic(expected = "grenades: thrower")]
    fn an_unported_step_leaves_the_throw_to_halo_2() {
        let step = Thrower { refuse: None, projectile: 1, unported: true };
        assert_eq!(begin_with(Some(&step), true, false), Begin::Halo2);
    }
}
