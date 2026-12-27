//! How many play a playlist: how many teams, and the fewest and the most
//! players. The game starts a match only at the counts the start waits
//! allow and refuses a party that doesn't fit a team, so a change of size
//! carries both ([`set`]).

use live_proto::hopper::HopperType;
use live_proto::hopper::layout::{NEVER, start_waits};

use crate::model::EditHopper;

/// The most players a match holds.
pub const MOST: u32 = 16;
/// The longest wait for a match to fill, when the playlist has none to go
/// by: what the built-in small playlists wait.
const WAIT_MS: u32 = 30_000;

/// The sizes of a playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Players {
    /// Everyone for themselves: players a match.
    Alone { fewest: u32, most: u32 },
    /// Players a team.
    Teams { teams: u32, fewest: u32, most: u32 },
}

fn kind(h: &EditHopper) -> Option<HopperType> {
    HopperType::from_raw(h.hopper_type).filter(|_| !crate::model::is_unused(h))
}

/// What sort of playlist it is, as a person says it: "Ranked teams".
pub fn sort(h: &EditHopper) -> &'static str {
    match kind(h) {
        Some(HopperType::UnrankedFreeForAll) => "Free for all",
        Some(HopperType::RankedFreeForAll) => "Ranked free for all",
        Some(HopperType::UnrankedTeams) => "Teams",
        Some(HopperType::RankedTeams) => "Ranked teams",
        Some(HopperType::Clan) => "Clan match",
        None => "Not a playlist",
    }
}

/// The sizes of `h`; `None` for an unused slot.
pub fn of(h: &EditHopper) -> Option<Players> {
    let [a, b, c] = h.ranges;
    Some(if kind(h)?.teams() {
        Players::Teams { teams: a, fewest: b, most: c }
    } else {
        Players::Alone { fewest: a, most: b }
    })
}

fn span(fewest: u32, most: u32) -> String {
    if fewest == most { most.to_string() } else { format!("{fewest} to {most}") }
}

impl Players {
    /// "4 to 8 players", "2 teams of 3 to 4".
    pub fn words(self) -> String {
        match self {
            Players::Alone { fewest, most } => format!("{} players", span(fewest, most)),
            Players::Teams { teams, fewest, most } => format!("{teams} teams of {}", span(fewest, most)),
        }
    }

    /// The fewest and the most players a match has.
    pub fn in_all(self) -> (u32, u32) {
        match self {
            Players::Alone { fewest, most } => (fewest, most),
            Players::Teams { teams, fewest, most } => (teams.saturating_mul(fewest), teams.saturating_mul(most)),
        }
    }

    /// Why a playlist of `kind` can't have these.
    fn refusal(self, kind: HopperType) -> Option<String> {
        let (fewest, most) = match self {
            Players::Alone { .. } if kind.teams() => return Some("This playlist is played in teams, so say how many teams".into()),
            Players::Teams { .. } if !kind.teams() => return Some("This playlist is a free for all, so it has no teams".into()),
            Players::Alone { fewest, most } => {
                if most > MOST {
                    return Some(format!("A match holds {MOST} players, not {most}"));
                }
                (fewest, most)
            }
            Players::Teams { teams, fewest, most } => {
                if !(2..=MOST).contains(&teams) {
                    return Some(format!("There can be 2 to {MOST} teams, not {teams}"));
                }
                if most > MOST / teams {
                    return Some(format!("{teams} teams of {most} don't fit: a match holds {MOST} players, so a team has at most {}", MOST / teams));
                }
                (fewest, most)
            }
        };
        let least = if kind == HopperType::RankedTeams { 2 } else { 1 };
        if fewest < least {
            return Some(if least == 2 { "A ranked team has at least 2 players".into() } else { "It takes at least 1 player".into() });
        }
        (fewest > most).then(|| format!("The fewest, {fewest}, is more than the most, {most}"))
    }
}

/// Gives `h` the sizes `to`, with the waits and the party sizes that go
/// with them. Refused in words when the game would not take them.
pub fn set(h: &mut EditHopper, to: Players) -> Result<(), String> {
    let Some(kind) = kind(h) else {
        return Err("This slot is unused: make it a playlist first".into());
    };
    if let Some(why) = to.refusal(kind) {
        return Err(why);
    }
    let was = h.ranges;
    h.ranges = match to {
        // The third is not read without teams.
        Players::Alone { fewest, most } => [fewest, most, h.ranges[2]],
        Players::Teams { teams, fewest, most } => [teams, fewest, most],
    };
    follow(h, was);
    Ok(())
}

/// Makes the waits and the party sizes go with the sizes `h` has, which
/// were `was`. Sizes the game would not take are left for its own check.
pub(crate) fn follow(h: &mut EditHopper, was: [u32; 3]) {
    let (Some(kind), Some(now)) = (kind(h), of(h)) else { return };
    if h.ranges == was || now.refusal(kind).is_some() {
        return;
    }
    let (teams, size) = match now {
        Players::Alone { fewest, most } => (1, (fewest, most)),
        Players::Teams { teams, fewest, most } => (teams, (fewest, most)),
    };
    // The first is the longest wait, then one for each number of players.
    if h.dwords.len() > MOST as usize {
        let fewest = if kind.teams() { was[0].saturating_mul(was[1]) } else { was[0] };
        let before = (fewest as usize).checked_sub(1).and_then(|k| h.dwords[1..=MOST as usize].get(k)).copied();
        let wait = before.filter(|w| (1..NEVER).contains(w)).unwrap_or(WAIT_MS);
        h.dwords[1..=MOST as usize].copy_from_slice(&start_waits(wait, teams, size));
    }
    let (fewest, most) = size;
    // `Rules::params`: `[3]` the size difference, `[4]` and `[5]` the party
    // sizes, `[7]` and `[8]` those of a party kept together as a team.
    match kind {
        HopperType::RankedTeams => {
            h.limits[0] = h.limits[0].min(most - fewest);
            // A party as big as a team still is one.
            for (low, high) in [(1, 2), (4, 5)] {
                if h.limits[high] == was[2] || h.limits[high] > most {
                    h.limits[high] = most;
                }
                h.limits[low] = h.limits[low].min(h.limits[high]);
            }
        }
        HopperType::Clan => h.limits[0] = h.limits[0].min(most - fewest),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use live_proto::hopper::{HopperFile, check_descriptor, defaults};

    use super::*;
    use crate::model::{self, create_playlist};

    /// Playlist 1 of the built-in lineup made one of template `id`'s kind.
    fn playlist(id: u32) -> (HopperFile, Vec<EditHopper>) {
        let f = HopperFile::default_set();
        let mut m = model::load(&f);
        assert!(create_playlist(&mut m[0], id));
        (f, m)
    }

    /// A template of each type.
    fn templates() -> Vec<u32> {
        (1..=5)
            .filter_map(|t| defaults::templates().iter().find(|d| d.rules.hopper_type().raw() == t).map(|d| d.playlist_id))
            .collect()
    }

    #[test]
    fn a_size_is_read_and_said_as_a_person_does() {
        assert_eq!(Players::Alone { fewest: 4, most: 8 }.words(), "4 to 8 players");
        assert_eq!(Players::Teams { teams: 2, fewest: 4, most: 4 }.words(), "2 teams of 4");
        assert_eq!(Players::Teams { teams: 2, fewest: 3, most: 4 }.in_all(), (6, 8));
        let f = HopperFile::default_set();
        let all = model::load(&f);
        for h in all.iter().filter(|h| !model::is_unused(h)) {
            let d = f.descriptor(h.index).unwrap();
            let (fewest, most) = of(h).unwrap().in_all();
            assert_eq!((Some(fewest), Some(most)), (d.min_players(), d.max_players()), "{}", h.title);
        }
    }

    #[test]
    fn a_new_size_is_one_the_game_takes_and_starts() {
        assert!(templates().len() >= 3, "{:?}", templates());
        for id in templates() {
            let (f, mut m) = playlist(id);
            let h = &mut m[0];
            let to = match of(h).unwrap() {
                Players::Alone { .. } => Players::Alone { fewest: 3, most: 5 },
                Players::Teams { .. } => Players::Teams { teams: 3, fewest: 2, most: 3 },
            };
            set(h, to).unwrap();
            assert_eq!(of(h), Some(to));
            let out = model::apply(&f, &m).unwrap();
            let d = out.descriptor(0).unwrap();
            assert_eq!(check_descriptor(&d), vec![], "template {id}");
            let (fewest, most) = to.in_all();
            assert_eq!((d.min_players(), d.max_players()), (Some(fewest), Some(most)));
            for n in 1..=MOST {
                let starts = d.start_wait_ms[n as usize - 1] != NEVER;
                assert_eq!(starts, (fewest..=most).contains(&n), "template {id} with {n} players");
            }
            assert!(d.start_wait_ms[fewest as usize - 1] > 0, "it waits for more");
            assert_eq!(d.start_wait_ms[most as usize - 1], 0, "a full match starts at once");
            // Read back it is the same playlist.
            assert_eq!(of(&model::load(&out)[0]), Some(to));
        }
    }

    #[test]
    fn a_size_the_game_would_not_take_is_refused_in_words() {
        let alone = templates()[0];
        let (_, mut m) = playlist(alone);
        let was = m[0].clone();
        let h = &mut m[0];
        assert_eq!(set(h, Players::Alone { fewest: 2, most: 17 }).unwrap_err(), "A match holds 16 players, not 17");
        assert_eq!(set(h, Players::Alone { fewest: 0, most: 4 }).unwrap_err(), "It takes at least 1 player");
        assert_eq!(set(h, Players::Alone { fewest: 5, most: 4 }).unwrap_err(), "The fewest, 5, is more than the most, 4");
        assert!(set(h, Players::Teams { teams: 2, fewest: 1, most: 1 }).unwrap_err().contains("free for all"));
        assert_eq!(*h, was, "a refusal changes nothing");

        let ranked = defaults::templates().iter().find(|t| t.rules.hopper_type() == HopperType::RankedTeams).unwrap().playlist_id;
        let (_, mut m) = playlist(ranked);
        let h = &mut m[0];
        assert_eq!(set(h, Players::Teams { teams: 2, fewest: 1, most: 4 }).unwrap_err(), "A ranked team has at least 2 players");
        assert!(set(h, Players::Teams { teams: 4, fewest: 2, most: 5 }).unwrap_err().ends_with("at most 4"));
        assert!(set(h, Players::Teams { teams: 1, fewest: 2, most: 4 }).unwrap_err().contains("2 to 16 teams"));
        assert!(set(h, Players::Alone { fewest: 2, most: 4 }).unwrap_err().contains("how many teams"));
        h.clear = true;
        assert!(set(h, Players::Teams { teams: 2, fewest: 2, most: 4 }).unwrap_err().contains("unused"));
        assert_eq!((sort(h), of(h)), ("Not a playlist", None));
    }
}
