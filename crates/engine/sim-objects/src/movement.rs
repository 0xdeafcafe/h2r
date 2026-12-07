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
//! | any other, a kind its registered step serves | that step ([`Route::Registered`]) | a biped: that step on the match's numbers when the globals carry the model's table ([`Data::globals`]), else a named gap, then Halo 2's update; a vehicle: a named gap, then Halo 2's update |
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

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Mutex;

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
            Claim::Lacks | Claim::NoStep => Route::Gap(model),
        },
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
    sealed: bool,
    gaps: Gaps,
}

impl Match {
    /// A match starting with the sandbox's model.
    pub fn start(model: MovementModel) -> Self {
        Match { model, ..Self::default() }
    }

    /// A rules capability replaces the model; refused after the first
    /// tick.
    pub fn rules_override(&mut self, model: MovementModel) -> Result<(), Sealed> {
        if self.sealed {
            return Err(Sealed);
        }
        self.model = model;
        Ok(())
    }

    /// The model, without sealing it (for display).
    pub fn model(&self) -> MovementModel {
        self.model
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
    sealed: false,
    gaps: Gaps(BTreeSet::new()),
});

fn current_match<R>(f: impl FnOnce(&mut Match) -> R) -> R {
    f(&mut MATCH.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Game start: the sandbox's `movement` becomes the match's model and the
/// gap list is emptied.
pub fn start(model: MovementModel) {
    current_match(|m| *m = Match::start(model));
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
        assert_eq!(route(m, Kind::Vehicle, LACKS_WITH_GLOBALS), Route::Gap(m), "a vehicle keeps its own numbers");
        assert_eq!(route(MovementModel::Halo2, Kind::Biped, LACKS_WITH_GLOBALS), Route::Halo2);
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
        let mut m = Match::start(MovementModel::Halo3);
        assert_eq!(m.model(), MovementModel::Halo3);
        assert_eq!(m.rules_override(MovementModel::Halo1), Ok(()));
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
