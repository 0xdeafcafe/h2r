//! When a hint may come: never twice, never in the way, and not often.

use serde::{Deserialize, Serialize};

use crate::lines::{HINTS, Hint};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Speaks {
    #[default]
    On,
    /// Only when something is wrong.
    Faults,
    Off,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Often {
    Rarely,
    #[default]
    Sometimes,
    Often,
}

impl Often {
    /// The least seconds between two hints.
    pub fn apart(self) -> u64 {
        60 * match self {
            Often::Rarely => 30,
            Often::Sometimes => 10,
            Often::Often => 3,
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Often::Rarely => "At most one hint in 30 minutes",
            Often::Sometimes => "At most one hint in 10 minutes",
            Often::Often => "At most one hint in 3 minutes",
        }
    }
}

/// A hint that was shown: when, in seconds since 1970, and what was pressed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    pub id: String,
    pub at: u64,
    #[serde(default)]
    pub pressed: String,
}

/// What the person is in the middle of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Busy {
    pub typing: bool,
    pub dragging: bool,
    pub dialog: bool,
    pub playing: bool,
    pub filming: bool,
    /// The window is not in front.
    pub away: bool,
}

impl Busy {
    pub fn any(self) -> bool {
        self != Self::default()
    }
}

/// The hint to show now, of those whose moment it is (`due`, by id).
pub fn next(speaks: Speaks, often: Often, seen: &[Shown], busy: Busy, now: u64, due: &[&str]) -> Option<&'static Hint> {
    if speaks != Speaks::On || busy.any() {
        return None;
    }
    // A clock that was put back does not hold him quiet for ever.
    if seen.iter().any(|s| s.at <= now && now - s.at < often.apart()) {
        return None;
    }
    HINTS.iter().find(|h| due.contains(&h.id) && !seen.iter().any(|s| s.id == h.id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(id: &str, at: u64) -> Shown {
        Shown { id: id.into(), at, pressed: String::new() }
    }

    #[test]
    fn a_hint_comes_once_and_not_soon_after_another() {
        let next = |seen: &[Shown], now| next(Speaks::On, Often::Sometimes, seen, Busy::default(), now, &["place", "sky"]).map(|h| h.id);
        assert_eq!(next(&[], 1000), Some("place"));
        let seen = [shown("place", 1000)];
        assert_eq!(next(&seen, 1599), None);
        assert_eq!(next(&seen, 1600), Some("sky"));
        assert_eq!(next(&[shown("place", 1), shown("sky", 2)], 9000), None);
        assert_eq!(next(&[shown("home", 9000)], 10), Some("place"), "the clock went back");
    }

    #[test]
    fn never_in_the_way() {
        let quiet = Busy::default();
        for busy in [
            Busy { typing: true, ..quiet }, Busy { dragging: true, ..quiet }, Busy { dialog: true, ..quiet },
            Busy { playing: true, ..quiet }, Busy { filming: true, ..quiet }, Busy { away: true, ..quiet },
        ] {
            assert!(next(Speaks::On, Often::Often, &[], busy, 0, &["sky"]).is_none(), "{busy:?}");
        }
        for speaks in [Speaks::Faults, Speaks::Off] {
            assert!(next(speaks, Often::Often, &[], quiet, 0, &["sky"]).is_none(), "{speaks:?}");
        }
    }
}
