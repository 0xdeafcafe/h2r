//! Where his answers come from (docs/apps/studio/spark.md, "The first
//! time"): the guide or an AI, and what his box shows for how each of the
//! three AIs stands. Nothing here looks for a program: `ick` says how they
//! stand.

use serde::{Deserialize, Serialize};

/// Where the person has his answers come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// He searches the guide.
    #[default]
    Guide,
    /// An AI the person chose answers.
    Ai,
}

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
    /// They chose to choose one.
    pub chooses: bool,
    /// They took one that can answer already.
    pub taken: bool,
}

/// What his box shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scene {
    /// He says who he is, and asks where his answers are to come from.
    #[default]
    First,
    /// The three AIs there are.
    Choose,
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
}

impl Scene {
    /// Its name in the API.
    pub fn word(self) -> &'static str {
        match self {
            Scene::First => "first",
            Scene::Choose => "choose",
            Scene::Waits(_) => "get",
            Scene::SignIn(_) => "sign-in",
            Scene::Wakes(_) => "asleep",
            Scene::NeedsModel(_) => "model",
            Scene::Connected => "connected",
        }
    }
}

/// What his box shows. `stands` is how each of [`Mind::ALL`] stands.
pub fn scene(meets: &Meets, stands: [Stands; 3]) -> Scene {
    if let Some(mind) = meets.picked {
        return match stands[mind as usize] {
            Stands::Looking | Stands::Missing => Scene::Waits(mind),
            Stands::SignedOut => Scene::SignIn(mind),
            Stands::Asleep => Scene::Wakes(mind),
            Stands::NoModel => Scene::NeedsModel(mind),
            Stands::Ready => Scene::Connected,
        };
    }
    match meets {
        Meets { taken: true, .. } => Scene::Connected,
        Meets { chooses: true, .. } => Scene::Choose,
        _ => Scene::First,
    }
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
            assert_eq!(scene(&meets, all), wants, "{mind:?} {stands:?}");
            assert_eq!(scene(&Meets { chooses: true, ..meets }, all), wants, "{mind:?} {stands:?}, from the three");
        }
    }

    #[test]
    fn with_nobody_picked_he_asks_and_takes_none_by_himself() {
        for all in [[Missing; 3], [Ready; 3], [SignedOut, Ready, Asleep]] {
            assert_eq!(scene(&Meets::default(), all), Scene::First, "{all:?}");
            assert_eq!(scene(&Meets { chooses: true, ..Meets::default() }, all), Scene::Choose, "{all:?}");
            assert_eq!(scene(&Meets { taken: true, ..Meets::default() }, all), Scene::Connected, "{all:?}");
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
