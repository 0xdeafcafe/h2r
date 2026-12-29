//! Whose mind he borrows (docs/apps/studio/spark.md, "The first time"): what
//! his box shows for how each of the three stands, and which of them it
//! offers first. Nothing here looks for a program: `ick` says how they stand.

/// Somebody who can answer for him, in the order his box lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mind {
    Codex,
    Claude,
    Ollama,
}

impl Mind {
    pub const ALL: [Mind; 3] = [Mind::Codex, Mind::Claude, Mind::Ollama];

    pub fn name(self) -> &'static str {
        match self {
            Mind::Codex => "Codex",
            Mind::Claude => "Claude",
            Mind::Ollama => "Ollama",
        }
    }

    pub fn of(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name().eq_ignore_ascii_case(name))
    }
}

/// How one of them stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stands {
    #[default]
    Looking,
    Missing,
    SignedOut,
    /// Installed, and it does not run.
    Asleep,
    /// It runs, and has no model that can do this.
    NoModel,
    Ready,
}

/// What somebody did in his box so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Meets {
    /// The one they are getting ready.
    pub picked: Option<Mind>,
    /// They want to see all three, though one can answer.
    pub all: bool,
    /// A question waits to be answered.
    pub kept: bool,
}

/// What his box shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scene {
    /// He says who he is, and offers nobody: his answers are not to use one.
    Alone,
    /// He says who he is and asks whose mind he may borrow.
    #[default]
    First,
    /// He says who he is and through whom he answers.
    Through,
    /// It is being installed, and he looks for it.
    Waits(Mind),
    /// Installed, signed out.
    SignIn(Mind),
    /// Installed, not running.
    Wakes(Mind),
    /// Running, with no model.
    NeedsModel(Mind),
    /// It answers now.
    Connected,
    /// A question he cannot answer alone.
    Kept,
}

impl Scene {
    /// Its name in the API.
    pub fn word(self) -> &'static str {
        match self {
            Scene::Alone => "alone",
            Scene::First => "first",
            Scene::Through => "ready",
            Scene::Waits(_) => "get",
            Scene::SignIn(_) => "sign-in",
            Scene::Wakes(_) => "asleep",
            Scene::NeedsModel(_) => "model",
            Scene::Connected => "connected",
            Scene::Kept => "question",
        }
    }
}

/// What his box shows. `answers` is whether somebody can answer for him now,
/// and `stands` is how each of [`Mind::ALL`] stands.
pub fn scene(meets: &Meets, answers: bool, stands: [Stands; 3]) -> Scene {
    if let Some(mind) = meets.picked {
        return match stands[mind as usize] {
            Stands::Looking | Stands::Missing => Scene::Waits(mind),
            Stands::SignedOut => Scene::SignIn(mind),
            Stands::Asleep => Scene::Wakes(mind),
            Stands::NoModel => Scene::NeedsModel(mind),
            Stands::Ready => Scene::Connected,
        };
    }
    match (meets.kept, answers && !meets.all) {
        (true, true) => Scene::Connected,
        (true, false) => Scene::Kept,
        (false, true) => Scene::Through,
        (false, false) => Scene::First,
    }
}

/// The one whose button is offered first: the first that is ready, else the
/// first that is installed, else Codex.
pub fn first(stands: [Stands; 3]) -> Mind {
    let at = |fits: fn(Stands) -> bool| Mind::ALL.into_iter().find(|m| fits(stands[*m as usize]));
    at(|s| s == Stands::Ready).or_else(|| at(|s| !matches!(s, Stands::Looking | Stands::Missing))).unwrap_or(Mind::Codex)
}

/// `new`, but where it is being looked up again what was known before.
pub fn follow(old: [Stands; 3], new: [Stands; 3]) -> [Stands; 3] {
    std::array::from_fn(|n| if new[n] == Stands::Looking { old[n] } else { new[n] })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Stands::*;

    const ALL: [Stands; 6] = [Looking, Missing, SignedOut, Asleep, NoModel, Ready];

    #[test]
    fn every_standing_of_the_one_picked_has_its_own_page() {
        for (mind, stands) in Mind::ALL.into_iter().flat_map(|m| ALL.map(|s| (m, s))) {
            let mut all = [Missing; 3];
            all[mind as usize] = stands;
            let meets = Meets { picked: Some(mind), ..Meets::default() };
            let wants = match stands {
                Looking | Missing => Scene::Waits(mind),
                SignedOut => Scene::SignIn(mind),
                Asleep => Scene::Wakes(mind),
                NoModel => Scene::NeedsModel(mind),
                Ready => Scene::Connected,
            };
            // Another one that can answer does not end the wait for this one.
            for answers in [false, true] {
                assert_eq!(scene(&meets, answers, all), wants, "{mind:?} {stands:?}");
                assert_eq!(scene(&Meets { kept: true, ..meets }, answers, all), wants, "{mind:?} {stands:?}, with a question");
            }
        }
    }

    #[test]
    fn with_nobody_picked_it_is_about_whether_somebody_answers() {
        let meets = |all, kept| Meets { picked: None, all, kept };
        assert_eq!(scene(&meets(false, false), false, [Missing; 3]), Scene::First);
        assert_eq!(scene(&meets(false, false), true, [Ready, Missing, Missing]), Scene::Through);
        assert_eq!(scene(&meets(true, false), true, [Ready, Missing, Missing]), Scene::First, "Use another");
        assert_eq!(scene(&meets(false, true), false, [SignedOut, Missing, Missing]), Scene::Kept);
        assert_eq!(scene(&meets(false, true), true, [Missing, Ready, Missing]), Scene::Connected, "it signed in elsewhere");
        assert_eq!(scene(&meets(true, true), true, [Missing, Ready, Missing]), Scene::Kept, "Pick another");
    }

    #[test]
    fn the_first_button_is_of_one_that_is_ready_then_installed_then_codex() {
        for (stands, mind) in [
            ([Missing, Missing, Missing], Mind::Codex),
            ([Looking, Looking, Looking], Mind::Codex),
            ([Missing, SignedOut, Missing], Mind::Claude),
            ([Missing, SignedOut, Ready], Mind::Ollama),
            ([SignedOut, Ready, Ready], Mind::Claude),
            ([Missing, Missing, Asleep], Mind::Ollama),
            ([Missing, Missing, NoModel], Mind::Ollama),
            ([Ready, Ready, Ready], Mind::Codex),
        ] {
            assert_eq!(first(stands), mind, "{stands:?}");
        }
    }

    #[test]
    fn looking_again_changes_nothing_until_it_is_known() {
        assert_eq!(follow([SignedOut, Missing, Looking], [Looking, Ready, Looking]), [SignedOut, Ready, Looking]);
    }

    #[test]
    fn a_name_is_read_back() {
        for mind in Mind::ALL {
            assert_eq!(Mind::of(&mind.name().to_lowercase()), Some(mind));
            assert_eq!(Mind::ALL[mind as usize], mind);
        }
        assert_eq!(Mind::of("rush"), None);
    }
}
