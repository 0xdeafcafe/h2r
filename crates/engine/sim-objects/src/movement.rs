//! The match's movement model and the one dispatch that picks a game's
//! step for a biped or vehicle (docs/games/h1/physics.md and
//! docs/games/h3/bipeds.md, "Which objects").
//!
//! The sandbox's `movement` field sets the model at game start
//! ([`start`]); a rules capability may replace it before the first tick
//! ([`rules_override`]); the first dispatch seals it. Each object then
//! asks [`route`] with the model and the data its definition has. The
//! model words are the sandbox's keys, data the engine owns; a game other
//! than Halo 2 plugs its step in through [`crate::steps`] (`h1-sim` and
//! `h3-sim` register theirs):
//!
//! | Model | Has that game's data | Lacks it |
//! |---|---|---|
//! | `halo2` | Halo 2's update | Halo 2's update |
//! | any other, a kind its registered step serves | that step ([`Route::Registered`]) | a biped: that step on the match's numbers when the globals carry the model's table ([`Data::globals`]), else the actor rule below; a vehicle: Halo 2's update, no gap |
//! | any other, a kind its step does not serve | Halo 2's update | |
//! | any other, no step registered | | a named gap, then Halo 2's update |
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
//! picks both the registered step and the vehicle behaviours
//! ([`crate::vehicle_behaviour`]). The step claims the definition by the
//! record it carries, never by its format
//! ([`crate::steps::MovementSteps::claim_vehicle`]):
//!
//! | Gameplay | A vehicle with that game's record | Without it |
//! |---|---|---|
//! | Halo 2 | Halo 2's update | Halo 2's update |
//! | a game with a vehicle step | that game's step | a named gap, then Halo 2's update |
//! | a game with none (Halo 3) | Halo 2's update with its behaviours | Halo 2's update, no gap |
//! | its own game | the game of its format, as above | |
//!
//! Halo 2's update reads the definition's Halo 2 drive. A vehicle with no
//! friction and no hover points that carries another game's record has
//! none (no refit at level build): a named gap ([`crate::vehicle::update`]).

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Mutex;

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
}

/// What an object runs this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Halo 2's update.
    Halo2,
    /// The model's registered step ([`crate::steps`]); Halo 2's update
    /// runs when it is unported.
    Registered(MovementModel),
    /// The model's game has no data in this definition: a named gap
    /// ([`Gaps::note`]), and Halo 2's update runs.
    Gap(MovementModel),
}

/// The dispatch table.
pub fn route(model: MovementModel, kind: Kind, data: Data) -> Route {
    match (model, kind) {
        (MovementModel::Halo2, _) => Route::Halo2,
        (model, _) => match data.claim {
            Claim::Has => Route::Registered(model),
            // The step does not move this kind: Halo 2's update, no gap
            // (a game's vehicles may stay Halo 2's, docs/games/h3/vehicles.md).
            Claim::NotServed => Route::Halo2,
            Claim::Lacks if data.globals && kind == Kind::Biped => Route::Registered(model),
            // A vehicle lacking the model's record (one the level build
            // made no record for) falls to the gap below.
            // A game with no vehicle step (Halo 3: behaviours on Halo 2's
            // update) moves its vehicles by Halo 2's update.
            Claim::NoStep if kind == Kind::Vehicle => Route::Halo2,
            Claim::Lacks | Claim::NoStep => Route::Gap(model),
        },
    }
}

/// The game whose step and behaviours a vehicle in `format` runs: the
/// match's `model`, or, when the match plays the level's own game
/// (`own_game`), the game of the definition's format.
pub fn vehicle_game(model: MovementModel, own_game: bool, format: TagFormat) -> MovementModel {
    if !own_game {
        return model;
    }
    match format {
        TagFormat::Halo1 => MovementModel::Halo1,
        TagFormat::Halo2 => MovementModel::Halo2,
        TagFormat::Halo3 => MovementModel::Halo3,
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
        f.write_str("the movement model is fixed once the first tick has run")
    }
}

impl std::error::Error for Sealed {}

/// One match's movement model: set at game start from the sandbox, open
/// to a rules override until the first dispatch.
#[derive(Debug, Default)]
pub struct Match {
    model: MovementModel,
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
    own_game: false,
    sealed: false,
    gaps: Gaps(BTreeSet::new()),
});

fn current_match<R>(f: impl FnOnce(&mut Match) -> R) -> R {
    f(&mut MATCH.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Game start: the sandbox's `movement` becomes the match's model, with
/// `own_game` when its Gameplay is the level's own game, and the gap list
/// is emptied.
pub fn start(model: MovementModel, own_game: bool) {
    current_match(|m| *m = Match::start(model, own_game));
    crate::steps::clear_unported();
}

/// A rules capability's override of the model, before the first tick.
pub fn rules_override(model: MovementModel) -> Result<(), Sealed> {
    current_match(|m| m.rules_override(model))
}

/// The model the dispatch uses; the first call seals it.
pub fn resolve() -> MovementModel {
    current_match(Match::resolve)
}

/// The model without sealing it.
pub fn model() -> MovementModel {
    current_match(|m| m.model())
}

/// Whether the match plays the level's own game ([`vehicle_game`]).
pub fn own_game() -> bool {
    current_match(|m| m.own_game())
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

    const NONE: Data = Data { claim: Claim::NoStep, globals: false };
    const HAS: Data = Data { claim: Claim::Has, globals: false };
    const LACKS: Data = Data { claim: Claim::Lacks, globals: false };
    const LACKS_WITH_GLOBALS: Data = Data { claim: Claim::Lacks, globals: true };
    const NOT_SERVED: Data = Data { claim: Claim::NotServed, globals: false };

    #[test]
    fn halo_2_runs_halo_2s_update_whatever_the_data() {
        for kind in [Kind::Biped, Kind::Vehicle] {
            for data in [NONE, HAS, LACKS, NOT_SERVED] {
                assert_eq!(route(MovementModel::Halo2, kind, data), Route::Halo2);
            }
        }
    }

    #[test]
    fn a_registered_step_runs_for_a_claimed_definition_and_a_lacking_one_is_a_gap() {
        let m = MovementModel::Halo3;
        assert_eq!(route(m, Kind::Biped, HAS), Route::Registered(m));
        assert_eq!(route(m, Kind::Biped, LACKS), Route::Gap(m));
        assert_eq!(route(m, Kind::Biped, NONE), Route::Gap(m), "no step registered");
    }

    #[test]
    fn a_biped_lacking_the_data_runs_the_step_on_the_matchs_numbers_when_the_globals_carry_them() {
        let m = MovementModel::Halo3;
        assert_eq!(route(m, Kind::Biped, LACKS_WITH_GLOBALS), Route::Registered(m));
        assert_eq!(route(m, Kind::Vehicle, LACKS_WITH_GLOBALS), Route::Gap(m), "a vehicle never takes the globals' numbers");
        assert_eq!(route(MovementModel::Halo2, Kind::Biped, LACKS_WITH_GLOBALS), Route::Halo2);
    }

    /// The vehicle's game and its route for each Gameplay, over a step
    /// that claims the vehicles whose definition carries its record (as
    /// `h1-sim`'s does): `record` says whether this one does, whatever its
    /// format.
    fn vehicle_route(model: MovementModel, own_game: bool, format: TagFormat, record: bool) -> Route {
        let game = vehicle_game(model, own_game, format);
        let claim = match game {
            MovementModel::Halo1 if record => Claim::Has,
            MovementModel::Halo1 => Claim::Lacks,
            // Halo 3's step moves bipeds; its vehicles are behaviours.
            _ => Claim::NotServed,
        };
        route(game, Kind::Vehicle, Data { claim, globals: false })
    }

    #[test]
    fn gameplay_halo_2_runs_halo_2s_vehicle_update_for_every_vehicle() {
        for format in TagFormat::ALL {
            assert_eq!(vehicle_game(MovementModel::Halo2, false, format), MovementModel::Halo2);
            for record in [false, true] {
                assert_eq!(vehicle_route(MovementModel::Halo2, false, format, record), Route::Halo2);
            }
        }
    }

    #[test]
    fn gameplay_halo_1_runs_halo_1s_step_on_every_vehicle_with_a_record_and_names_the_rest() {
        let m = MovementModel::Halo1;
        for format in TagFormat::ALL {
            assert_eq!(vehicle_route(m, false, format, true), Route::Registered(m), "{format:?}, native or made");
            assert_eq!(vehicle_route(m, false, format, false), Route::Gap(m), "{format:?}, no record");
        }
    }

    #[test]
    fn gameplay_halo_3_names_halo_3_for_every_vehicle_and_its_update_is_halo_2s() {
        for format in TagFormat::ALL {
            assert_eq!(vehicle_game(MovementModel::Halo3, false, format), MovementModel::Halo3);
            for record in [false, true] {
                assert_eq!(vehicle_route(MovementModel::Halo3, false, format, record), Route::Halo2);
            }
            // With no vehicle step registered at all, too: no gap.
            assert_eq!(route(MovementModel::Halo3, Kind::Vehicle, NONE), Route::Halo2);
        }
    }

    #[test]
    fn its_own_game_runs_each_vehicle_by_its_format_whatever_the_model() {
        for model in [MovementModel::Halo1, MovementModel::Halo2, MovementModel::Halo3] {
            assert_eq!(vehicle_game(model, true, TagFormat::Halo1), MovementModel::Halo1);
            assert_eq!(vehicle_game(model, true, TagFormat::Halo2), MovementModel::Halo2);
            assert_eq!(vehicle_game(model, true, TagFormat::Halo3), MovementModel::Halo3);
            assert_eq!(vehicle_route(model, true, TagFormat::Halo1, true), Route::Registered(MovementModel::Halo1));
            assert_eq!(vehicle_route(model, true, TagFormat::Halo2, true), Route::Halo2);
        }
    }

    #[test]
    fn a_kind_the_registered_step_does_not_serve_runs_halo_2s_update_with_no_gap() {
        assert_eq!(route(MovementModel::Halo3, Kind::Vehicle, NOT_SERVED), Route::Halo2);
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
