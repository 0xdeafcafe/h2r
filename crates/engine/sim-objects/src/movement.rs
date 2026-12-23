//! The match's movement model and the one dispatch that picks a game's
//! step for a biped or vehicle (docs/games/h1/physics.md and
//! docs/games/h3/bipeds.md, "Which objects").
//!
//! The sandbox's `movement` field sets the model at game start
//! ([`start`]); a rules capability may replace it before the first tick
//! ([`rules_override`]); the first dispatch seals it. Each object then
//! asks [`route`] with the model and the data its definition has. The
//! model words are the sandbox's keys, data the engine owns. Every game
//! plugs its step in through [`crate::steps`], Halo 2's included: its
//! vehicle step is the engine's own update ([`crate::vehicle::Halo2Step`],
//! a native step, [`Route::Native`]); `h1-sim` and `h3-sim` register
//! theirs. The router has no game arm:
//!
//! | The model's registered step | A biped | A vehicle |
//! |---|---|---|
//! | serves the kind, the definition has its data | that step ([`Route::Registered`]); a native step runs the engine's own update in place ([`Route::Native`]) | the same |
//! | serves the kind, the definition lacks its data | that step on the match's numbers when the globals carry the model's table ([`Data::globals`]), else the actor rule below | a named gap, then Halo 2's update |
//! | does not serve the kind | Halo 2's update, no gap | the native step's claim ([`crate::steps::MovementSteps::vehicle_claim`]: the game's vehicles are in Halo 2's form) |
//! | none registered | a named gap, then Halo 2's update | a named gap, then Halo 2's update |
//!
//! A biped's step reads "the object's numbers, else the match's": a
//! definition without the model's game's data runs the step on the
//! movement table the match's globals carry for that game
//! ([`crate::steps::MovementTable`]), so Halo 2's Spartan moves by the
//! model's numbers. A vehicle keeps its own numbers (the match's table is
//! a biped's). Shields and damage follow the same model and the victim's
//! data.
//!
//! When the selected step serves bipeds but lacks both the definition
//! data and a match table, a unit bound to an actor and no player uses the
//! one registered biped step that claims its format. Without a unique
//! claim, or for a player or unattended unit, this remains a named gap
//! followed by Halo 2's update. See [`crate::biped::update`].
//!
//! A vehicle asks with the game
//! [`crate::steps::MovementSteps::vehicle_model`] picks: a sole registered
//! step that pins its format's vehicles ([`crate::steps::MovementStep::pins_vehicles`])
//! when the definition has no complete Halo 2 body
//! ([`crate::vehicle_body::Halo2Body::complete`]), else [`vehicle_game`]'s: the match's model,
//! or, when the sandbox's Gameplay is the level's own game
//! ([`start`]'s `own_game`) or a recording or scripted hover controls the
//! vehicle ([`crate::vehicle::scripted_motion`]), the definition's game. It
//! picks both the step and the vehicle behaviours
//! ([`crate::vehicle_behaviour`]). The step claims the definition by the
//! record it carries, never by its format
//! ([`crate::steps::MovementSteps::vehicle_claim`]):
//!
//! | Gameplay | A vehicle with that game's data | Without it |
//! |---|---|---|
//! | Halo 2 | Halo 2's step: its update | a named gap, then Halo 2's update |
//! | a game with a vehicle step (Halo 1) | that game's step | a named gap, then Halo 2's update |
//! | a game whose step moves bipeds only (Halo 3) | Halo 2's step, with the game's behaviours | a named gap, then Halo 2's update |
//! | a game with no step registered | a named gap, then Halo 2's update | |
//! | its own game | the game of its format, as above | |
//!
//! Halo 2's data is its drive: a definition with no friction and no hover
//! points that carries another game's record has none (no refit at level
//! build), and is a named gap ([`crate::vehicle::update`]).

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use sim_tags::formats::TagFormat;

/// Which game's movement the match runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum MovementModel {
    Halo1,
    #[default]
    Halo2,
    Halo3,
}

impl MovementModel {
    /// The sandbox word: `halo1`, `halo2`, `halo3`.
    pub const fn word(self) -> &'static str {
        match self {
            MovementModel::Halo1 => "halo1",
            MovementModel::Halo2 => "halo2",
            MovementModel::Halo3 => "halo3",
        }
    }

    /// The home word of a definition in `format`: the game whose data it
    /// carries (`sim_tags::formats`).
    pub const fn of_format(format: TagFormat) -> MovementModel {
        match format {
            TagFormat::Halo1 => MovementModel::Halo1,
            TagFormat::Halo2 => MovementModel::Halo2,
            TagFormat::Halo3 => MovementModel::Halo3,
        }
    }

    /// The model whose [`word`](Self::word) is `w`, any case.
    pub fn from_word(w: &str) -> Option<MovementModel> {
        [MovementModel::Halo1, MovementModel::Halo2, MovementModel::Halo3]
            .into_iter()
            .find(|m| m.word().eq_ignore_ascii_case(w.trim()))
    }
}

impl fmt::Display for MovementModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}

/// What kind of object asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Biped,
    Vehicle,
}

impl Kind {
    pub const fn word(self) -> &'static str {
        match self {
            Kind::Biped => "biped",
            Kind::Vehicle => "vehicle",
        }
    }
}

/// What the registered step for the model says about a definition
/// ([`crate::steps::MovementSteps::claim`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Claim {
    /// No step is registered for the model.
    #[default]
    NoStep,
    /// A step is registered but does not move this kind of object.
    NotServed,
    /// The step serves the kind and the definition lacks its data.
    Lacks,
    /// The step serves the kind and the definition has its data.
    Has,
}

/// The data one definition carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Data {
    /// The registered step's claim.
    pub claim: Claim,
    /// The match's globals carry the model's movement table, for a biped
    /// whose definition lacks the model's data
    /// ([`crate::steps::MovementTable`]).
    pub globals: bool,
    /// The claiming step is native: its run is the engine's own update
    /// ([`crate::steps::MovementStep::native`]).
    pub native: bool,
}

/// What an object runs this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Halo 2's update, no gap: a biped under a step that moves no bipeds.
    Halo2,
    /// The model's registered step ([`crate::steps`]); Halo 2's update
    /// runs when it is unported.
    Registered(MovementModel),
    /// The model's registered step is native: the engine's own update
    /// runs in place, with no step call (Halo 2's vehicle step,
    /// [`crate::vehicle::Halo2Step`]).
    Native(MovementModel),
    /// The model's game has no data in this definition, or no step for
    /// it: a named gap ([`Gaps::note`]), and Halo 2's update runs.
    Gap(MovementModel),
}

/// The dispatch table. It has no game arm: Halo 2's vehicles reach Halo
/// 2's update through its registered step, and a process that registers
/// no step routes every object to a gap.
pub fn route(model: MovementModel, kind: Kind, data: Data) -> Route {
    match data.claim {
        Claim::Has if data.native => Route::Native(model),
        Claim::Has => Route::Registered(model),
        Claim::Lacks if data.globals && kind == Kind::Biped => Route::Registered(model),
        // The step does not move bipeds: Halo 2's update, no gap. A
        // vehicle's game whose step moves no vehicles hands it to the
        // native step before it asks ([`crate::steps::MovementSteps::vehicle_claim`]).
        Claim::NotServed if kind == Kind::Biped => Route::Halo2,
        Claim::NotServed | Claim::Lacks | Claim::NoStep => Route::Gap(model),
    }
}

/// The game whose step and behaviours a vehicle in `format` runs: the
/// match's `model`, or, when the match plays the level's own game
/// (`own_game`), the game of the definition's format.
pub fn vehicle_game(model: MovementModel, own_game: bool, format: TagFormat) -> MovementModel {
    if own_game { MovementModel::of_format(format) } else { model }
}

/// One gap: a definition that lacks the model's data.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Gap {
    pub model: MovementModel,
    pub kind: Kind,
    /// The definition's salted datum.
    pub definition: u32,
}

impl fmt::Display for Gap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "movement {}: the {} definition {:#010x} has no {} data; Halo 2's update runs",
            self.model,
            self.kind.word(),
            self.definition,
            self.model
        )
    }
}

/// The gaps of a match, each once per definition and model.
#[derive(Debug, Default)]
pub struct Gaps(BTreeSet<Gap>);

impl Gaps {
    /// Records `gap`; true the first time, which is when the caller logs.
    pub fn note(&mut self, gap: Gap) -> bool {
        self.0.insert(gap)
    }

    /// Every gap so far, in order, for `check.run`.
    pub fn list(&self) -> Vec<Gap> {
        self.0.iter().cloned().collect()
    }
}

/// A rules override came after the first tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sealed;

impl fmt::Display for Sealed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the movement model is fixed once the first tick has run")
    }
}

impl std::error::Error for Sealed {}

/// One match's movement model: set at game start from the sandbox, open
/// to a rules override until the first dispatch.
#[derive(Debug, Default)]
pub struct Match {
    model: MovementModel,
    /// Captured when the map is published, together with the bot profile.
    table: Option<(TagFormat, crate::steps::MovementTable)>,
    /// The sandbox's Gameplay is the level's own game: a vehicle runs the
    /// game of its format ([`vehicle_game`]).
    own_game: bool,
    sealed: bool,
    gaps: Gaps,
}

impl Match {
    /// A match starting with the sandbox's model; `own_game` when its
    /// Gameplay is the level's own game.
    pub fn start(model: MovementModel, own_game: bool) -> Self {
        Match { model, own_game, ..Self::default() }
    }

    /// A rules capability replaces the model (every vehicle then follows
    /// it too); refused after the first tick.
    pub fn rules_override(&mut self, model: MovementModel) -> Result<(), Sealed> {
        if self.sealed {
            return Err(Sealed);
        }
        self.model = model;
        self.own_game = false;
        Ok(())
    }

    /// The model, without sealing it (for display).
    pub fn model(&self) -> MovementModel {
        self.model
    }

    fn table(&self, claims: &dyn Fn(TagFormat) -> bool) -> Option<crate::steps::MovementTable> {
        let (format, table) = self.table?;
        claims(format).then_some(table)
    }

    /// Whether the match plays the level's own game.
    pub fn own_game(&self) -> bool {
        self.own_game
    }

    /// The model a dispatch uses: the first call seals it.
    pub fn resolve(&mut self) -> MovementModel {
        self.sealed = true;
        self.model
    }

    pub fn gaps(&mut self) -> &mut Gaps {
        &mut self.gaps
    }
}

static MATCH: Mutex<Match> = Mutex::new(Match {
    model: MovementModel::Halo2,
    table: None,
    own_game: false,
    sealed: false,
    gaps: Gaps(BTreeSet::new()),
});

// The match's model, its own-game flag and its seal, mirrored after each
// change under the lock: a dispatch reads them once per object per seam
// per tick, without the lock.
static MODEL: AtomicU8 = AtomicU8::new(MovementModel::Halo2 as u8);
static OWN_GAME: AtomicBool = AtomicBool::new(false);
static SEALED: AtomicBool = AtomicBool::new(false);

fn current_match<R>(f: impl FnOnce(&mut Match) -> R) -> R {
    let mut m = MATCH.lock().unwrap_or_else(|e| e.into_inner());
    let r = f(&mut m);
    MODEL.store(m.model as u8, Ordering::Release);
    OWN_GAME.store(m.own_game, Ordering::Release);
    SEALED.store(m.sealed, Ordering::Release);
    r
}

fn mirrored_model() -> MovementModel {
    match MODEL.load(Ordering::Acquire) {
        x if x == MovementModel::Halo1 as u8 => MovementModel::Halo1,
        x if x == MovementModel::Halo3 as u8 => MovementModel::Halo3,
        _ => MovementModel::Halo2,
    }
}

/// Game start: the sandbox's `movement` becomes the match's model, with
/// `own_game` when its Gameplay is the level's own game, and the gap list
/// is emptied.
pub fn start(model: MovementModel, own_game: bool, table: Option<(TagFormat, crate::steps::MovementTable)>) {
    current_match(|m| *m = Match { table, ..Match::start(model, own_game) });
    crate::steps::clear_unported();
    crate::bridge::clear_gaps();
}

/// The fallback numbers for a biped lacking the match model's data.
/// A rules override can only use a table its new step claims.
pub fn table(claims: &dyn Fn(TagFormat) -> bool) -> Option<crate::steps::MovementTable> {
    MATCH.lock().unwrap_or_else(|e| e.into_inner()).table(claims)
}

/// A rules capability's override of the model, before the first tick.
pub fn rules_override(model: MovementModel) -> Result<(), Sealed> {
    current_match(|m| m.rules_override(model))
}

/// The model the dispatch uses; the first call seals it.
pub fn resolve() -> MovementModel {
    if SEALED.load(Ordering::Acquire) {
        return mirrored_model();
    }
    current_match(Match::resolve)
}

/// The model without sealing it.
pub fn model() -> MovementModel {
    mirrored_model()
}

/// Whether the match plays the level's own game ([`vehicle_game`]).
pub fn own_game() -> bool {
    OWN_GAME.load(Ordering::Acquire)
}

/// Records and logs (once per definition and model) that `definition`
/// lacks `model`'s data. A logged line, not a panic: it is content, not
/// unported code.
pub fn note_gap(model: MovementModel, kind: Kind, definition: u32) {
    let gap = Gap { model, kind, definition };
    if current_match(|m| m.gaps().note(gap.clone())) {
        logging::log_once!(error, target: "gap", key: format_args!("movement {model} {} {definition:#x}", kind.word()), "{gap}");
    }
}

/// The gaps of this match, for `check.run`.
pub fn gaps() -> Vec<Gap> {
    current_match(|m| m.gaps().list())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steps::{MovementStep, MovementSteps, NoHost, Step, StepHost};
    use std::sync::Arc;

    /// The route table, the same for every model (the router has no game
    /// arm): `R` the model's step, `N` the engine's own update through a
    /// native step, `H` Halo 2's update with no gap, `G` a named gap.
    const TABLE: [(Claim, bool, bool, char, char); 12] = [
        // claim, globals, native: biped, vehicle
        (Claim::Has, false, false, 'R', 'R'),
        (Claim::Has, true, false, 'R', 'R'),
        (Claim::Has, false, true, 'N', 'N'),
        (Claim::Has, true, true, 'N', 'N'),
        (Claim::Lacks, false, false, 'G', 'G'),
        (Claim::Lacks, true, false, 'R', 'G'),
        (Claim::Lacks, false, true, 'G', 'G'),
        (Claim::NotServed, false, false, 'H', 'G'),
        (Claim::NotServed, true, false, 'H', 'G'),
        (Claim::NoStep, false, false, 'G', 'G'),
        (Claim::NoStep, true, false, 'G', 'G'),
        (Claim::NoStep, false, true, 'G', 'G'),
    ];

    const MODELS: [MovementModel; 3] = [MovementModel::Halo1, MovementModel::Halo2, MovementModel::Halo3];

    #[test]
    fn the_route_table_is_the_same_for_every_model_claim_and_kind() {
        for model in MODELS {
            for (claim, globals, native, biped, vehicle) in TABLE {
                for (kind, want) in [(Kind::Biped, biped), (Kind::Vehicle, vehicle)] {
                    let want = match want {
                        'R' => Route::Registered(model),
                        'N' => Route::Native(model),
                        'H' => Route::Halo2,
                        _ => Route::Gap(model),
                    };
                    let data = Data { claim, globals, native };
                    assert_eq!(route(model, kind, data), want, "{model} {kind:?} {data:?}");
                }
            }
        }
    }

    /// A vehicle definition that carries [`Record`]'s data.
    const RECORD: u32 = 0x8000_0000;

    /// A game with a vehicle step (as `h1-sim`'s): it claims the vehicles
    /// whose definition carries its record, whatever their format.
    struct Record;

    impl MovementStep for Record {
        fn model(&self) -> MovementModel {
            MovementModel::Halo1
        }
        fn serves(&self, _: Kind) -> bool {
            true
        }
        fn claims(&self, format: TagFormat) -> bool {
            format == TagFormat::Halo1
        }
        fn claims_vehicle(&self, definition: u32, _: &mut dyn StepHost) -> bool {
            definition & RECORD != 0
        }
        fn step(&self, _: Kind, _: u32, _: &mut dyn StepHost) -> Step {
            Step::Ran
        }
    }

    /// A game whose step moves bipeds only (as `h3-sim`'s): its vehicles
    /// are in Halo 2's form.
    struct BipedsOnly;

    impl MovementStep for BipedsOnly {
        fn model(&self) -> MovementModel {
            MovementModel::Halo3
        }
        fn serves(&self, kind: Kind) -> bool {
            kind == Kind::Biped
        }
        fn claims(&self, format: TagFormat) -> bool {
            format == TagFormat::Halo3
        }
        fn step(&self, _: Kind, _: u32, _: &mut dyn StepHost) -> Step {
            Step::Ran
        }
    }

    /// The registry with `halo2` (Halo 2's vehicle step) and the two fakes.
    fn all() -> MovementSteps {
        let mut steps = MovementSteps::default();
        steps.register(Arc::new(crate::vehicle::Halo2Step));
        steps.register(Arc::new(Record));
        steps.register(Arc::new(BipedsOnly));
        steps
    }

    /// The route of a vehicle in `format` under the sandbox's Gameplay
    /// (`model`, `own_game`), with or without [`Record`]'s data.
    fn vehicle_route(steps: &MovementSteps, model: MovementModel, own_game: bool, format: TagFormat, record: bool) -> Route {
        let game = steps.vehicle_model(model, own_game, format, true);
        let definition = if record { RECORD | 1 } else { 1 };
        let (driver, data) = steps.vehicle_claim(game, definition, &mut NoHost);
        route(driver, Kind::Vehicle, data)
    }

    #[test]
    fn gameplay_halo_2_runs_every_vehicle_through_halo_2s_registered_step() {
        let steps = all();
        for format in TagFormat::ALL {
            for record in [false, true] {
                assert_eq!(
                    vehicle_route(&steps, MovementModel::Halo2, false, format, record),
                    Route::Native(MovementModel::Halo2),
                    "{format:?} {record}"
                );
            }
        }
    }

    #[test]
    fn gameplay_halo_1_runs_its_step_on_every_vehicle_with_its_record_and_names_the_rest() {
        let steps = all();
        let m = MovementModel::Halo1;
        for format in TagFormat::ALL {
            assert_eq!(vehicle_route(&steps, m, false, format, true), Route::Registered(m), "{format:?}, native or made");
            assert_eq!(vehicle_route(&steps, m, false, format, false), Route::Gap(m), "{format:?}, no record");
        }
    }

    #[test]
    fn a_game_whose_step_moves_no_vehicles_hands_them_to_halo_2s_step() {
        let steps = all();
        for format in TagFormat::ALL {
            for record in [false, true] {
                let r = vehicle_route(&steps, MovementModel::Halo3, false, format, record);
                assert_eq!(r, Route::Native(MovementModel::Halo2), "{format:?} {record}");
            }
        }
    }

    #[test]
    fn its_own_game_runs_each_vehicle_by_its_format() {
        let steps = all();
        for model in MODELS {
            assert_eq!(vehicle_route(&steps, model, true, TagFormat::Halo1, true), Route::Registered(MovementModel::Halo1));
            assert_eq!(vehicle_route(&steps, model, true, TagFormat::Halo1, false), Route::Gap(MovementModel::Halo1));
            for format in [TagFormat::Halo2, TagFormat::Halo3] {
                assert_eq!(vehicle_route(&steps, model, true, format, true), Route::Native(MovementModel::Halo2));
            }
        }
    }

    #[test]
    fn without_halo_2s_step_halo_2s_and_hosted_vehicles_are_gaps() {
        let mut steps = MovementSteps::default();
        steps.register(Arc::new(Record));
        steps.register(Arc::new(BipedsOnly));
        for format in TagFormat::ALL {
            let r = vehicle_route(&steps, MovementModel::Halo2, false, format, false);
            assert_eq!(r, Route::Gap(MovementModel::Halo2), "{format:?}");
            let r = vehicle_route(&steps, MovementModel::Halo3, false, format, false);
            assert_eq!(r, Route::Gap(MovementModel::Halo3), "{format:?}");
        }
    }

    #[test]
    fn with_no_game_registered_every_route_is_a_gap() {
        let steps = MovementSteps::default();
        for model in MODELS {
            for format in TagFormat::ALL {
                for own_game in [false, true] {
                    let r = vehicle_route(&steps, model, own_game, format, true);
                    assert!(matches!(r, Route::Gap(_)), "vehicle {model} {format:?} {own_game}: {r:?}");
                }
                let data = Data { claim: steps.claim(model, Kind::Biped, format), ..Data::default() };
                assert_eq!(route(model, Kind::Biped, data), Route::Gap(model), "biped {model} {format:?}");
            }
        }
    }

    #[test]
    fn halo_2s_step_moves_no_bipeds_so_a_biped_keeps_halo_2s_update_with_no_gap() {
        let steps = all();
        for format in TagFormat::ALL {
            let claim = steps.claim(MovementModel::Halo2, Kind::Biped, format);
            assert_eq!(claim, Claim::NotServed);
            assert_eq!(route(MovementModel::Halo2, Kind::Biped, Data { claim, ..Data::default() }), Route::Halo2);
        }
        // It claims no format, so a format's sole vehicle owner stays sole.
        assert_eq!(steps.model_for(Kind::Vehicle, TagFormat::Halo1), Some(MovementModel::Halo1));
        // And it carries no record: a definition's other record is never Halo 2's.
        assert_eq!(steps.vehicle_record(MovementModel::Halo3, 1, &mut NoHost), None);
        assert_eq!(steps.vehicle_record(MovementModel::Halo2, RECORD | 1, &mut NoHost), Some(MovementModel::Halo1));
    }

    #[test]
    fn a_gap_is_new_once_per_definition_and_model() {
        let mut g = Gaps::default();
        let gap = |model, definition| Gap { model, kind: Kind::Biped, definition };
        assert!(g.note(gap(MovementModel::Halo3, 7)));
        assert!(!g.note(gap(MovementModel::Halo3, 7)));
        assert!(g.note(gap(MovementModel::Halo3, 8)));
        assert!(g.note(gap(MovementModel::Halo1, 7)));
        assert_eq!(g.list().len(), 3);
        assert!(g.list()[0].to_string().contains("movement halo1"));
    }

    #[test]
    fn the_sandbox_model_starts_the_match_and_rules_may_override_it_before_the_first_tick() {
        let mut m = Match::start(MovementModel::Halo3, true);
        assert_eq!(m.model(), MovementModel::Halo3);
        assert!(m.own_game());
        assert_eq!(m.rules_override(MovementModel::Halo1), Ok(()));
        assert!(!m.own_game(), "a rules override names the vehicles' game too");
        assert_eq!(m.resolve(), MovementModel::Halo1);
        assert_eq!(m.rules_override(MovementModel::Halo2), Err(Sealed));
        assert_eq!(m.resolve(), MovementModel::Halo1);
    }

    #[test]
    fn a_match_with_no_sandbox_word_runs_halo_2() {
        assert_eq!(Match::default().model(), MovementModel::Halo2);
    }

    #[test]
    fn the_words_parse_in_any_case_and_refuse_others() {
        assert_eq!(MovementModel::from_word("halo1"), Some(MovementModel::Halo1));
        assert_eq!(MovementModel::from_word("Halo3"), Some(MovementModel::Halo3));
        assert_eq!(MovementModel::from_word("halo4"), None);
    }
}
