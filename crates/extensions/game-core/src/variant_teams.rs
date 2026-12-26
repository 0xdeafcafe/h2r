//! The game variant's team size (`Ext::team_size`, 0 any): the host keeps
//! each team of a lobby's team game at that many players
//! (docs/extensions/game/game-options-extension.md, "Team size").
//!
//! **Where.** Every console asks for a team in its players' requested
//! configuration; the host's configuration pass (`0x65cb0`,
//! [`SESSION_PLAYER_CONFIGS`](hooks::points::SESSION_PLAYER_CONFIGS)) turns
//! each request into the effective configuration, which the session's
//! membership update carries to every console. The pass takes a requested
//! team as it is. So a before hook writes the team we place each player on
//! into the requests, the game's own pass applies, compares and announces
//! them, and an after hook puts the requests back: a console compares its
//! profile with its request and would send it again for ever if it stayed
//! changed. No guest decides anything, so no two machines can differ.
//!
//! **Placement** ([`place`]). A player who asked for the same team as last
//! time stays where they were placed. Then each other player, in the
//! session's slot order, gets the team they ask for while it has room, and
//! the rest go to the smallest team with room. With more players than all
//! the teams hold nobody is left out: the smallest team goes over, and the
//! log says so.
//!
//! **When.** The host of an offline or Live lobby, in a team game. Not on
//! System Link (extras are off there), not in matchmaking (the server
//! makes those teams) and not in Firefight (its players' teams are its
//! own).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use bots::phantom::session::at;
use guest_layout::memory::{GuestMemory, MemFault};
use hooks::{BuildError, Builder, Flow, Manifest};
use variants::ext::{Ext, Mode};
use variants::record::{GameVariant, RECORD_SIZE};

use crate::variant_ext::{SESSION_NETWORK_CLASS, SYSTEM_LINK};

/// The feature id (`features.variant-teams` switches it).
pub const FEATURE: &str = "variant-teams";

/// The most teams the pass allows (it clamps a request to 0..7).
pub const TEAMS: usize = 8;
/// A configuration's team when it has none.
pub const NO_TEAM: u8 = 0xff;
/// The session's kind (`+0x14`): the pass takes the requests' teams only
/// when it is [`LOBBY`]; matchmaking leaves the effective ones alone.
const KIND: u32 = 0x14;
const LOBBY: u32 = 1;
/// [`at::STATE`] on the host, the only state the pass goes on in.
const HOST: u32 = 5;
/// The variant's team count (`+0xb4`, 0 the map's own).
const TEAM_COUNT: u32 = 0xb4;
const SLOTS: u32 = 16;

/// A player as the pass sees them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Player {
    pub slot: u32,
    /// The session's 12-byte id.
    pub id: [u8; 12],
    /// The team they ask for, or [`NO_TEAM`].
    pub asked: u8,
}

/// What a limit does in a lobby.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit {
    /// Players a team, 1 or more.
    pub size: usize,
    /// The teams players may be moved to.
    pub teams: usize,
}

/// Where each player was last placed: by slot and id, the team asked for
/// and the team given.
pub type Placed = HashMap<(u32, [u8; 12]), (u8, u8)>;

/// Each player's team under `limit`, given the last placement: `(slot,
/// team)` in the players' order. The same players and requests give the
/// same teams again.
pub fn place(players: &[Player], limit: Limit, last: &Placed) -> Vec<(u32, u8)> {
    let mut count = [0usize; TEAMS];
    let mut given: Vec<Option<u8>> = vec![None; players.len()];
    let kept = |p: &Player| {
        last.get(&(p.slot, p.id))
            .filter(|(asked, _)| *asked == p.asked)
            .map(|(_, team)| *team)
    };
    // Who stays, then who gets what they ask for.
    for wanted in [&kept as &dyn Fn(&Player) -> Option<u8>, &|p: &Player| Some(p.asked)] {
        for (p, g) in players.iter().zip(&mut given) {
            if p.asked == NO_TEAM || g.is_some() {
                continue;
            }
            // The pass reads a request past the eighth team as the eighth.
            let Some(team) = wanted(p).map(|t| t.min(TEAMS as u8 - 1)) else {
                continue;
            };
            if count[team as usize] < limit.size {
                count[team as usize] += 1;
                *g = Some(team);
            }
        }
    }
    let teams = limit.teams.clamp(1, TEAMS);
    for (p, g) in players.iter().zip(&mut given) {
        if p.asked == NO_TEAM || g.is_some() {
            continue;
        }
        // Red, blue and the teams in play before a new one; then the
        // smallest, then the lowest.
        let to = (0..teams)
            .min_by_key(|&t| (count[t] >= limit.size, t > 1 && count[t] == 0, count[t], t))
            .unwrap_or(0);
        count[to] += 1;
        *g = Some(to as u8);
    }
    players
        .iter()
        .zip(given)
        .map(|(p, g)| (p.slot, g.unwrap_or(NO_TEAM)))
        .collect()
}

/// The limit the session at `s` plays, or `None` when the game's own rule
/// (any team, any size) holds. `firefight`: the lobby is set up for it.
pub fn limit(m: &dyn GuestMemory, s: u32, firefight: bool) -> Result<Option<Limit>, MemFault> {
    if firefight
        || m.u32(s + at::STATE)? != HOST
        || m.u32(s + KIND)? != LOBBY
        || m.u32(s + SESSION_NETWORK_CLASS)? == SYSTEM_LINK
        || m.u32(s + at::VARIANT + at::VARIANT_FLAGS)? & 1 == 0
    {
        return Ok(None);
    }
    let mut raw = [0u8; RECORD_SIZE];
    m.read(s + at::VARIANT, &mut raw)?;
    let Ok(record) = GameVariant::from_bytes(&raw) else {
        return Ok(None);
    };
    let e = Ext::in_effect(&crate::variant_quick::block_of(&record));
    if e.team_size == 0 || e.script.mode == Mode::Firefight {
        return Ok(None);
    }
    let teams = match m.u32(s + at::VARIANT + TEAM_COUNT)? {
        n @ 1..=8 => n as usize,
        _ => TEAMS,
    };
    Ok(Some(Limit {
        size: usize::from(e.team_size),
        teams,
    }))
}

fn requested_team(s: u32, slot: u32) -> u32 {
    s + at::PLAYERS + slot * at::PLAYER_SIZE + at::P_REQUESTED + at::CONFIG_TEAM as u32
}

/// The session's players and the teams they ask for, in slot order.
pub fn players(m: &dyn GuestMemory, s: u32) -> Result<Vec<Player>, MemFault> {
    let mask = m.u32(s + at::PLAYER_MASK)?;
    (0..SLOTS)
        .filter(|i| mask & (1 << i) != 0)
        .map(|slot| {
            let mut id = [0u8; 12];
            m.read(s + at::PLAYERS + slot * at::PLAYER_SIZE + at::P_ID, &mut id)?;
            Ok(Player {
                slot,
                id,
                asked: m.u8(requested_team(s, slot))?,
            })
        })
        .collect()
}

/// The host's placements, and the requests to put back.
#[derive(Default)]
pub struct State {
    last: Placed,
    /// The address and the team of each request changed for the pass.
    changed: Vec<(u32, u8)>,
    /// The last limit logged as too small for the players.
    over: Option<(usize, Limit)>,
}

impl State {
    /// Writes each player's placed team into their request. What to log.
    pub fn before(
        &mut self,
        m: &mut dyn GuestMemory,
        s: u32,
        firefight: bool,
    ) -> Result<Vec<String>, MemFault> {
        self.changed.clear();
        let Some(limit) = limit(m, s, firefight)? else {
            self.last.clear();
            self.over = None;
            return Ok(Vec::new());
        };
        let players = players(m, s)?;
        let teams = place(&players, limit, &self.last);
        let mut lines = Vec::new();
        let mut placed = Placed::new();
        for (p, &(slot, team)) in players.iter().zip(&teams) {
            let was = self.last.get(&(p.slot, p.id)).copied();
            placed.insert((p.slot, p.id), (p.asked, team));
            if team == p.asked {
                continue;
            }
            m.set_u8(requested_team(s, slot), team)?;
            self.changed.push((requested_team(s, slot), p.asked));
            if was != Some((p.asked, team)) {
                lines.push(format!(
                    "team size {}: the player in slot {slot} asked for {}, which is full; placed on {}",
                    limit.size,
                    name(p.asked),
                    name(team)
                ));
            }
        }
        self.last = placed;
        let seated = teams.iter().filter(|t| t.1 != NO_TEAM).count();
        let over = (seated > limit.size * limit.teams).then_some((seated, limit));
        if over != self.over
            && let Some((n, l)) = over
        {
            lines.push(format!(
                "team size {}: {n} players are more than {} teams of it hold; the smallest teams go over",
                l.size, l.teams
            ));
        }
        self.over = over;
        Ok(lines)
    }

    /// Puts the requests back as the players made them.
    pub fn after(&mut self, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
        for (at, team) in self.changed.drain(..) {
            m.set_u8(at, team)?;
        }
        Ok(())
    }
}

fn name(team: u8) -> &'static str {
    const NAMES: [&str; TEAMS] = [
        "Red", "Blue", "Yellow", "Green", "Purple", "Orange", "Brown", "Pink",
    ];
    NAMES.get(usize::from(team)).copied().unwrap_or("no team")
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Why `variant-teams` can't be snapshotted now: the players' requests
/// hold our teams and the after hook has not put them back.
pub fn live() -> Option<String> {
    state()
        .as_ref()
        .is_some_and(|s| !s.changed.is_empty())
        .then(|| "the lobby's team requests are changed for the host's configuration pass".into())
}

/// Keeps a lobby's teams at the variant's team size.
pub struct Teams;

impl hooks::Feature for Teams {
    fn manifest(&self) -> Manifest {
        Manifest::new(FEATURE, "Game variant team size")
            .doc("docs/extensions/game/game-options-extension.md")
    }
    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        use hooks::points::SESSION_PLAYER_CONFIGS;
        b.raw()
            .before(&SESSION_PLAYER_CONFIGS, "place the players under the team size", |c| {
                let rt = Arc::clone(c.ctx.runtime());
                let mut mem = rt.memory();
                let m: &mut dyn GuestMemory = &mut *mem;
                let Ok(s) = m.u32(c.cpu.esp + 4) else {
                    return Ok(Flow::Continue);
                };
                let firefight = bots::firefight::seat_teams().is_some();
                let mut state = state();
                match state.get_or_insert_default().before(m, s, firefight) {
                    Ok(lines) => {
                        for line in lines {
                            logging::info!(target: "variant_options", "{line}");
                        }
                    }
                    Err(e) => {
                        logging::warn!(target: "variant_options", "team size not applied: {e:?}");
                    }
                }
                Ok(Flow::Continue)
            });
        b.raw()
            .after(&SESSION_PLAYER_CONFIGS, "put the players' own team requests back", |c| {
                let rt = Arc::clone(c.ctx.runtime());
                let mut mem = rt.memory();
                if let Some(s) = state().as_mut()
                    && let Err(e) = s.after(&mut *mem)
                {
                    logging::warn!(target: "variant_options", "a team request was not put back: {e:?}");
                }
                Ok(())
            });
        b.snapshot(hooks::SnapshotPolicy::forbid_while(live));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use variants::ext;

    const S: u32 = 0x0060_0000;

    fn ask(asked: &[u8]) -> Vec<Player> {
        asked
            .iter()
            .enumerate()
            .map(|(i, &asked)| Player {
                slot: i as u32,
                id: [i as u8 + 1; 12],
                asked,
            })
            .collect()
    }

    fn teams(v: &[(u32, u8)]) -> Vec<u8> {
        v.iter().map(|t| t.1).collect()
    }

    fn remember(players: &[Player], given: &[(u32, u8)]) -> Placed {
        players
            .iter()
            .zip(given)
            .map(|(p, g)| ((p.slot, p.id), (p.asked, g.1)))
            .collect()
    }

    const TWOS: Limit = Limit { size: 2, teams: 8 };

    #[test]
    fn a_full_team_sends_the_next_player_to_the_smallest_with_room() {
        let none = Placed::new();
        assert_eq!(teams(&place(&ask(&[0, 0, 1]), TWOS, &none)), [0, 0, 1]);
        assert_eq!(teams(&place(&ask(&[0, 0, 0]), TWOS, &none)), [0, 0, 1]);
        // Red and blue full: a new team, the lowest.
        assert_eq!(
            teams(&place(&ask(&[0, 0, 0, 0, 0]), TWOS, &none)),
            [0, 0, 1, 1, 2]
        );
        // A team in play comes before a new one.
        assert_eq!(
            teams(&place(&ask(&[0, 0, 1, 1, 5, 0]), TWOS, &none)),
            [0, 0, 1, 1, 5, 5]
        );
        // A request with room is met before a displaced player takes it.
        assert_eq!(
            teams(&place(&ask(&[0, 0, 0, 1, 1]), TWOS, &none)),
            [0, 0, 2, 1, 1]
        );
        // No team stays none, and counts on none.
        assert_eq!(
            teams(&place(&ask(&[NO_TEAM, 0, 0]), TWOS, &none)),
            [NO_TEAM, 0, 0]
        );
        // Past the eighth team the game reads the eighth.
        assert_eq!(teams(&place(&ask(&[9]), TWOS, &none)), [7]);
    }

    #[test]
    fn a_placed_player_stays_until_they_ask_again() {
        let first = ask(&[0, 0, 0]);
        let given = place(&first, TWOS, &Placed::new());
        let last = remember(&first, &given);
        assert_eq!(place(&first, TWOS, &last), given, "the same again");
        // The first player leaves: the third stays on blue.
        assert_eq!(teams(&place(&first[1..], TWOS, &last)), [0, 1]);
        // The third asks for red's room by asking for another team.
        let mut again = first[1..].to_vec();
        again[1].asked = 3;
        assert_eq!(teams(&place(&again, TWOS, &last)), [0, 3]);
        // Someone else in the slot is placed afresh.
        let mut other = first[1..].to_vec();
        other[1].id = [9; 12];
        assert_eq!(teams(&place(&other, TWOS, &last)), [0, 0]);
        // A smaller size keeps who fits.
        let one = Limit { size: 1, teams: 8 };
        assert_eq!(teams(&place(&first, one, &last)), [0, 2, 1]);
    }

    #[test]
    fn more_players_than_the_teams_hold_go_over_evenly() {
        let two = Limit { size: 1, teams: 2 };
        let p = ask(&[0, 0, 0, 0, 0]);
        let given = place(&p, two, &Placed::new());
        assert_eq!(teams(&given), [0, 1, 0, 1, 0]);
    }

    /// A lobby: the host's session, a team game with `size`, and players
    /// asking for `asked`.
    fn lobby(size: u8, asked: &[u8]) -> FakeGuest {
        let mut m = FakeGuest::new();
        m.map(S, 0x8000);
        m.put_u32(S + at::STATE, HOST);
        m.put_u32(S + KIND, LOBBY);
        m.put_u32(S + SESSION_NETWORK_CLASS, 2);
        m.put_u32(S + at::VARIANT + at::VARIANT_FLAGS, 1);
        let e = Ext {
            team_size: size,
            ..Ext::default()
        };
        m.put(S + at::VARIANT + ext::AT as u32, &e.encode());
        m.put_u32(S + at::PLAYER_MASK, (1 << asked.len()) - 1);
        for p in ask(asked) {
            m.put(S + at::PLAYERS + p.slot * at::PLAYER_SIZE, &p.id);
            m.put_u8(requested_team(S, p.slot), p.asked);
        }
        m
    }

    fn requests(m: &FakeGuest) -> Vec<u8> {
        players(m, S).unwrap().iter().map(|p| p.asked).collect()
    }

    #[test]
    fn the_requests_change_for_the_pass_only() {
        let mut m = lobby(1, &[0, 0, 1]);
        let mut s = State::default();
        let lines = s.before(&mut m, S, false).unwrap();
        assert_eq!(requests(&m), [0, 2, 1]);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("slot 1 asked for Red") && lines[0].contains("placed on Yellow"));
        s.after(&mut m).unwrap();
        assert_eq!(requests(&m), [0, 0, 1]);
        // The next pass places them the same and says nothing more.
        assert!(s.before(&mut m, S, false).unwrap().is_empty());
        assert_eq!(requests(&m), [0, 2, 1]);
        s.after(&mut m).unwrap();
        // More than two teams of one hold: said once.
        m.put_u32(S + at::VARIANT + TEAM_COUNT, 2);
        let mut s = State::default();
        let lines = s.before(&mut m, S, false).unwrap();
        assert!(lines.last().unwrap().contains("3 players are more than 2 teams"));
        s.after(&mut m).unwrap();
        assert!(s.before(&mut m, S, false).unwrap().is_empty());
    }

    #[test]
    fn only_a_hosts_lobby_team_game_with_a_size_is_limited() {
        let on = |m: &FakeGuest| limit(m, S, false).unwrap();
        assert_eq!(on(&lobby(4, &[])), Some(Limit { size: 4, teams: 8 }));
        assert_eq!(on(&lobby(0, &[])), None, "any size");
        assert_eq!(limit(&lobby(4, &[]), S, true).unwrap(), None, "Firefight");
        for (at, v, what) in [
            (at::STATE, 6, "a guest"),
            (KIND, 2, "matchmaking"),
            (SESSION_NETWORK_CLASS, SYSTEM_LINK, "System Link"),
            (at::VARIANT + at::VARIANT_FLAGS, 0, "free for all"),
        ] {
            let mut m = lobby(4, &[0, 0]);
            m.put_u32(S + at, v);
            assert_eq!(on(&m), None, "{what}");
            let mut s = State::default();
            assert!(s.before(&mut m, S, false).unwrap().is_empty());
            assert_eq!(requests(&m), [0, 0], "{what}");
        }
        let mut m = lobby(4, &[]);
        m.put_u32(S + at::VARIANT + TEAM_COUNT, 3);
        assert_eq!(on(&m), Some(Limit { size: 4, teams: 3 }));
    }

    #[test]
    fn the_pass_is_hooked_on_both_sides() {
        let mut r = hooks::Registry::new(hooks::Switches::defaults());
        r.add(&Teams).unwrap();
        let text = r.build(&hooks::Base).unwrap().text();
        assert!(text.contains("SESSION_PLAYER_CONFIGS: before [variant-teams:"), "{text}");
        assert!(text.contains("variant-teams:put the players' own team requests back"), "{text}");
    }
}
