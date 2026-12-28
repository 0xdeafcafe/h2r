//! The match's physics and the one dispatch that picks a game's step for a
//! biped or vehicle (docs/games/h1/physics.md and docs/games/h3/bipeds.md,
//! "Which objects").
//!
//! A match has two words, each set once at game start ([`start`]):
//!
//! | Word | What reads it |
//! |---|---|
//! | the rules ([`model`]) | shields, damage, melee, weapons, equipment, the grenade slots |
//! | the physics ([`physics`]) | everything that moves: players, AI, every vehicle, the grenade throw, the gravity of loose objects |
//!
//! There is one physics for the whole match, whatever game each object
//! came from: nothing here reads an object's own game to choose it. A rules
//! capability may replace it before the first tick ([`rules_override`]);
//! the first dispatch seals it.
//!
//! One place turns the game asked for into the physics that runs
//! ([`crate::steps::MovementSteps::whole`]). Halo 1's and Halo 2's move
//! players and vehicles by one game's steps. Halo 3's step moves only
//! bipeds, so Halo 2's vehicle step stands in for its vehicles, with Halo
//! 3's behaviours on top ([`crate::vehicle_behaviour`]), until `h3-sim`
//! registers one that serves them.
//!
//! Each object then asks [`route`] with the physics and the data its
//! definition has. Every game plugs its step in through [`crate::steps`],
//! Halo 2's included: its vehicle step is the engine's own update
//! ([`crate::vehicle::Halo2Step`], a native step, [`Route::Native`]) and its
//! biped update is the one that runs when no step serves bipeds;
//! `h1-sim` and `h3-sim` register theirs. The router has no game arm:
//!
//! | The physics' registered step | A biped | A vehicle |
//! |---|---|---|
//! | serves the kind, the definition has its data | that step ([`Route::Registered`]); a native step runs the engine's own update in place ([`Route::Native`]) | the same |
//! | serves the kind, the definition lacks its data | that step on the record the level build gave the unit, or on the match's numbers when the globals carry the game's table ([`Data::globals`]); else a named gap and it does not move | a named gap |
//! | does not serve the kind | Halo 2's update, no gap | the native step, Halo 2's; a named gap with none, or when the physics needs its own records |
//! | none registered | a named gap, then Halo 2's update | a named gap, then Halo 2's update |
//!
//! A level build gives every unit what its physics needs: Halo 1's record
//! to every biped and vehicle, Halo 2's drive to every converted vehicle
//! (docs/dev/cross-game-data.md, "`vehicle.drive`"). The step claims a
//! vehicle by the record it carries, never by its format
//! ([`crate::steps::MovementSteps::vehicle_claim`]). A turret has no drive in
//! any game, so one with no record is no gap: only its seat's part of the
//! update runs.
//!
//! Halo 2's data is its drive: a definition with no friction and no hover
//! points that carries another game's record has none, and is a named gap
//! ([`crate::vehicle::update`]).

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use sim_tags::formats::TagFormat;

/// A game's word, for the rules and the physics a match runs.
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
        // The native set's bipeds run the engine's own update, no gap.
        Claim::NotServed if kind == Kind::Biped => Route::Halo2,
        Claim::NotServed | Claim::Lacks | Claim::NoStep => Route::Gap(model),
    }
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
        f.write_str("the match's physics is fixed once the first tick has run")
    }
}

impl std::error::Error for Sealed {}

/// One match's rules and physics: set at game start, the physics open to a
/// rules override until the first dispatch.
#[derive(Debug, Default)]
pub struct Match {
    model: MovementModel,
    /// What everything that moves runs, already whole
    /// ([`crate::steps::MovementSteps::whole`]).
    physics: MovementModel,
    /// Captured when the map is published, together with the bot profile.
    table: Option<(TagFormat, crate::steps::MovementTable)>,
    sealed: bool,
    gaps: Gaps,
}

impl Match {
    /// A match on `model`'s rules and `physics`, as
    /// [`crate::steps::MovementSteps::whole`] gave it.
    pub fn start(model: MovementModel, physics: MovementModel) -> Self {
        Match { model, physics, ..Self::default() }
    }

    /// A rules capability replaces the physics of everything at once;
    /// refused after the first tick.
    pub fn rules_override(&mut self, physics: MovementModel) -> Result<(), Sealed> {
        if self.sealed {
            return Err(Sealed);
        }
        self.physics = physics;
        Ok(())
    }

    /// The rules' word, without sealing the physics.
    pub fn model(&self) -> MovementModel {
        self.model
    }

    /// The physics, without sealing it (for display).
    pub fn physics(&self) -> MovementModel {
        self.physics
    }

    fn table(&self, claims: &dyn Fn(TagFormat) -> bool) -> Option<crate::steps::MovementTable> {
        let (format, table) = self.table?;
        claims(format).then_some(table)
    }

    /// The physics a dispatch uses: the first call seals it.
    pub fn resolve_physics(&mut self) -> MovementModel {
        self.sealed = true;
        self.physics
    }

    pub fn gaps(&mut self) -> &mut Gaps {
        &mut self.gaps
    }
}

static MATCH: Mutex<Match> = Mutex::new(Match {
    model: MovementModel::Halo2,
    physics: MovementModel::Halo2,
    table: None,
    sealed: false,
    gaps: Gaps(BTreeSet::new()),
});

// The match's rules, its physics and its seal, mirrored after each
// change under the lock: a dispatch reads them once per object per seam
// per tick, without the lock.
static MODEL: AtomicU8 = AtomicU8::new(MovementModel::Halo2 as u8);
static PHYSICS: AtomicU8 = AtomicU8::new(MovementModel::Halo2 as u8);
static SEALED: AtomicBool = AtomicBool::new(false);

fn current_match<R>(f: impl FnOnce(&mut Match) -> R) -> R {
    let mut m = MATCH.lock().unwrap_or_else(|e| e.into_inner());
    let r = f(&mut m);
    MODEL.store(m.model as u8, Ordering::Release);
    PHYSICS.store(m.physics as u8, Ordering::Release);
    SEALED.store(m.sealed, Ordering::Release);
    r
}

fn mirrored(word: &AtomicU8) -> MovementModel {
    match word.load(Ordering::Acquire) {
        x if x == MovementModel::Halo1 as u8 => MovementModel::Halo1,
        x if x == MovementModel::Halo3 as u8 => MovementModel::Halo3,
        _ => MovementModel::Halo2,
    }
}

/// Game start: the match runs `model`'s rules and `physics`
/// ([`crate::steps::MovementSteps::whole`]) for everything that moves, and
/// the gap list is emptied. Returns the physics it runs.
pub fn start(model: MovementModel, physics: MovementModel, table: Option<(TagFormat, crate::steps::MovementTable)>) -> MovementModel {
    let physics = crate::steps::registered().whole(physics);
    current_match(|m| *m = Match { table, ..Match::start(model, physics) });
    crate::steps::clear_unported();
    crate::bridge::clear_gaps();
    physics
}

/// The fallback numbers for a biped lacking the physics' data.
/// A rules override can only use a table its new step claims.
pub fn table(claims: &dyn Fn(TagFormat) -> bool) -> Option<crate::steps::MovementTable> {
    MATCH.lock().unwrap_or_else(|e| e.into_inner()).table(claims)
}

/// A rules capability's override of the whole match's physics, before the
/// first tick.
pub fn rules_override(physics: MovementModel) -> Result<(), Sealed> {
    let physics = crate::steps::registered().whole(physics);
    current_match(|m| m.rules_override(physics))
}

/// The match's rules: shields, damage, melee, weapons and equipment.
pub fn model() -> MovementModel {
    mirrored(&MODEL)
}

/// The rules as a step seam's dispatch asks for them ([`model`]).
pub fn resolve() -> MovementModel {
    model()
}

/// The physics everything that moves runs; the first call seals it.
pub fn resolve_physics() -> MovementModel {
    if SEALED.load(Ordering::Acquire) {
        return mirrored(&PHYSICS);
    }
    current_match(Match::resolve_physics)
}

/// The physics without sealing it.
pub fn physics() -> MovementModel {
    mirrored(&PHYSICS)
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

    /// A game whose step moves bipeds only (as `h3-sim`'s).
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

    /// The route of a biped in `format` in a match that asks for `asked`,
    /// `given` when the level build gave it the game's record.
    fn biped_route(steps: &MovementSteps, asked: MovementModel, format: TagFormat, given: bool) -> Route {
        let physics = steps.whole(asked);
        let data = Data { claim: steps.claim(physics, Kind::Biped, format), globals: given, native: false };
        route(physics, Kind::Biped, data)
    }

    /// The route of a vehicle in a match that asks for `asked`, with or
    /// without [`Record`]'s data. Its format is not asked.
    fn vehicle_route(steps: &MovementSteps, asked: MovementModel, record: bool) -> Route {
        let definition = if record { RECORD | 1 } else { 1 };
        let (driver, data) = steps.vehicle_claim(steps.whole(asked), definition, &mut NoHost);
        route(driver, Kind::Vehicle, data)
    }

    /// Players, actors and vehicles of every game run the match's one
    /// physics: Halo 1's own, Halo 2's, and Halo 3's, whose step moves
    /// bipeds only and whose vehicles Halo 2's step drives.
    #[test]
    fn bipeds_and_vehicles_of_every_game_run_the_same_physics() {
        let steps = all();
        let [h1, h2, h3] = MODELS;
        let runs = [
            (h1, Route::Registered(h1), Route::Registered(h1)),
            (h2, Route::Halo2, Route::Native(h2)),
            (h3, Route::Registered(h3), Route::Native(h2)),
        ];
        for (asked, biped, vehicle) in runs {
            assert_eq!(steps.whole(asked), asked);
            for format in TagFormat::ALL {
                let got = (biped_route(&steps, asked, format, true), vehicle_route(&steps, asked, true));
                assert_eq!(got, (biped, vehicle), "{asked} {format:?}");
            }
        }
    }

    #[test]
    fn a_unit_with_no_record_names_the_gap_under_a_game_that_needs_one() {
        let steps = all();
        let m = MovementModel::Halo1;
        assert_eq!(vehicle_route(&steps, m, false), Route::Gap(m));
        assert_eq!(biped_route(&steps, m, TagFormat::Halo1, false), Route::Registered(m), "its own format carries it");
        for format in [TagFormat::Halo2, TagFormat::Halo3] {
            assert_eq!(biped_route(&steps, m, format, false), Route::Gap(m), "{format:?}");
        }
    }

    #[test]
    fn with_no_native_set_every_vehicle_a_game_cannot_move_is_a_gap() {
        let mut steps = MovementSteps::default();
        steps.register(Arc::new(Record));
        steps.register(Arc::new(BipedsOnly));
        for asked in [MovementModel::Halo2, MovementModel::Halo3] {
            assert_eq!(vehicle_route(&steps, asked, false), Route::Gap(asked));
        }
        let none = MovementSteps::default();
        for asked in MODELS {
            assert_eq!(vehicle_route(&none, asked, true), Route::Gap(asked), "vehicle");
            assert_eq!(biped_route(&none, asked, TagFormat::Halo2, false), Route::Gap(asked), "biped");
        }
    }

    #[test]
    fn halo_2s_step_moves_no_bipeds_so_a_biped_keeps_halo_2s_update_with_no_gap() {
        let steps = all();
        for format in TagFormat::ALL {
            assert_eq!(steps.claim(MovementModel::Halo2, Kind::Biped, format), Claim::NotServed);
            assert_eq!(biped_route(&steps, MovementModel::Halo2, format, false), Route::Halo2);
        }
        // It carries no record: a definition's other record is never Halo 2's.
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
    fn a_match_starts_with_its_rules_and_physics_and_a_script_may_replace_the_physics_before_the_first_tick() {
        let mut m = Match::start(MovementModel::Halo3, MovementModel::Halo2);
        assert_eq!((m.model(), m.physics()), (MovementModel::Halo3, MovementModel::Halo2));
        assert_eq!(m.rules_override(MovementModel::Halo1), Ok(()));
        assert_eq!(m.model(), MovementModel::Halo3, "the rules stay");
        assert_eq!(m.resolve_physics(), MovementModel::Halo1);
        assert_eq!(m.rules_override(MovementModel::Halo2), Err(Sealed));
        assert_eq!(m.resolve_physics(), MovementModel::Halo1);
    }

    #[test]
    fn a_match_with_no_sandbox_word_runs_halo_2() {
        let m = Match::default();
        assert_eq!((m.model(), m.physics()), (MovementModel::Halo2, MovementModel::Halo2));
    }

    #[test]
    fn the_words_parse_in_any_case_and_refuse_others() {
        assert_eq!(MovementModel::from_word("halo1"), Some(MovementModel::Halo1));
        assert_eq!(MovementModel::from_word("Halo3"), Some(MovementModel::Halo3));
        assert_eq!(MovementModel::from_word("halo4"), None);
    }
}
