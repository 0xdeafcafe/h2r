//! Which of the things a game is played with came along with a placed
//! structure (docs/apps/studio/whole-levels.md, "Whole levels").

use serde::{Deserialize, Serialize};

use crate::along::ThingKind;

/// One of the three choices.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Share {
    /// Weapons, vehicles, grenades and what else is picked up.
    Weapons,
    /// Where players start.
    Starts,
    /// Flags and the other places a game is played at.
    Flags,
}

impl Share {
    pub const ALL: [Share; 3] = [Share::Weapons, Share::Starts, Share::Flags];

    pub fn key(self) -> &'static str {
        match self {
            Share::Weapons => "weapons",
            Share::Starts => "starts",
            Share::Flags => "flags",
        }
    }

    /// The choice a kind of thing falls under; none of what always comes.
    pub fn of(kind: ThingKind) -> Option<Share> {
        match kind {
            ThingKind::Weapon | ThingKind::Vehicle | ThingKind::Equipment | ThingKind::Pickup => Some(Share::Weapons),
            ThingKind::Start => Some(Share::Starts),
            ThingKind::Flag => Some(Share::Flags),
            _ => None,
        }
    }
}

/// What came along of each. In words it is `true` for all of them, `false`
/// for none, or a list of [`Share`]s.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Said", into = "Said")]
pub struct Played {
    pub weapons: bool,
    pub starts: bool,
    pub flags: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum Said {
    All(bool),
    Some(Vec<Share>),
}

impl From<bool> for Played {
    fn from(all: bool) -> Played {
        Played { weapons: all, starts: all, flags: all }
    }
}

impl From<Said> for Played {
    fn from(said: Said) -> Played {
        match said {
            Said::All(all) => all.into(),
            Said::Some(list) => list.into_iter().fold(Played::default(), |had, share| had.with(share, true)),
        }
    }
}

impl From<Played> for Said {
    fn from(played: Played) -> Said {
        let some: Vec<Share> = Share::ALL.into_iter().filter(|s| played.has(*s)).collect();
        match some.len() {
            0 => Said::All(false),
            n if n == Share::ALL.len() => Said::All(true),
            _ => Said::Some(some),
        }
    }
}

impl Played {
    pub fn has(self, share: Share) -> bool {
        match share {
            Share::Weapons => self.weapons,
            Share::Starts => self.starts,
            Share::Flags => self.flags,
        }
    }

    pub fn with(mut self, share: Share, on: bool) -> Played {
        match share {
            Share::Weapons => self.weapons = on,
            Share::Starts => self.starts = on,
            Share::Flags => self.flags = on,
        }
        self
    }

    /// Whether a thing of `kind` comes along.
    pub fn brings(self, kind: ThingKind) -> bool {
        Share::of(kind).is_none_or(|share| self.has(share))
    }

    pub fn is_none(self) -> bool {
        self == Played::default()
    }

    /// As `placed.toml` has it.
    pub(crate) fn to_toml(self) -> String {
        let words: Vec<String> = Share::ALL.into_iter().filter(|s| self.has(*s)).map(|s| format!("\"{}\"", s.key())).collect();
        if words.len() == Share::ALL.len() {
            return "true".into();
        }
        format!("[{}]", words.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_none_and_some_are_written_and_read_back() {
        let some = Played { starts: true, flags: true, ..Played::default() };
        for (played, words) in [(Played::from(true), "true"), (Played::default(), "false"), (some, r#"["starts","flags"]"#)] {
            assert_eq!(serde_json::to_string(&played).unwrap(), words);
            assert_eq!(serde_json::from_str::<Played>(words).unwrap(), played);
        }
        assert_eq!(some.to_toml(), r#"["starts", "flags"]"#);
        assert!(serde_json::from_str::<Played>(r#"["lifts"]"#).is_err());
    }

    #[test]
    fn a_door_comes_whatever_is_chosen() {
        assert!(Played::default().brings(ThingKind::Machine));
        assert!(!Played::default().brings(ThingKind::Vehicle));
        let weapons = Played::default().with(Share::Weapons, true);
        assert!(weapons.brings(ThingKind::Pickup) && !weapons.brings(ThingKind::Start));
        for kind in [ThingKind::Start, ThingKind::Flag, ThingKind::Vehicle, ThingKind::Weapon, ThingKind::Equipment, ThingKind::Pickup] {
            assert!(kind.is_played() && Share::of(kind).is_some(), "{kind:?}");
        }
    }
}
