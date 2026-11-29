//! Update the roster's respawn restriction after a player spawns.

use sim_world::Handle;

use crate::Player;

use super::{NONE, Stores};

/// Rules and team configuration the respawn scan shares.
#[derive(Clone, Copy, Debug, Default)]
pub struct Limits {
    pub alive_limit: i32,
    pub life_limit: i32,
    pub team_play: bool,
    pub balance_teams: bool,
    pub enabled_teams: u16,
}

const RESPAWN_BLOCKED: u16 = 1 << 14;

impl Limits {
    fn no_lives(self, player: &Player) -> bool {
        self.life_limit > 0 && player.unit() == NONE && player.lives_left() == 0
    }

    fn alive_blocked(self, st: &Stores<'_>, subject: Handle, player: &Player) -> bool {
        if self.alive_limit <= 0 || player.unit() != NONE {
            return false;
        }
        let relevant = || {
            st.players.players.iter().filter(|(h, candidate)| {
                *h != subject && candidate.listed() && (!self.team_play || candidate.team() == player.team())
            })
        };
        let alive = relevant().filter(|(_, p)| p.unit() != NONE).count() as i32;
        let open = self.alive_limit - alive;
        if open <= 0 {
            return true;
        }
        let order = (player.respawn_order(), subject.index());
        let ahead = relevant().filter(|(h, p)| {
            p.unit() == NONE && !self.no_lives(p) && (p.respawn_order(), h.index()) <= order
        }).count() as i32;
        ahead >= open
    }

    fn balance_blocked(self, st: &Stores<'_>, subject: Handle, player: &Player) -> bool {
        if !self.team_play || !self.balance_teams || player.unit() != NONE {
            return false;
        }
        let mut counts = [0; 8];
        for (handle, candidate) in st.players.players.iter().filter(|(_, p)| p.listed()) {
            if candidate.team() == -1 {
                continue;
            }
            if !self.no_lives(candidate) && !self.alive_blocked(st, handle, candidate) {
                let team = usize::try_from(candidate.team()).expect("respawn balance requires a team index");
                counts[team] += 1;
            }
        }
        let smallest = counts.into_iter().enumerate()
            .filter(|(team, _)| self.enabled_teams & (1 << team) != 0)
            .map(|(_, count)| count)
            .min()
            .unwrap_or(16)
            .max(2);
        let team = usize::try_from(player.team()).expect("respawn balance requires a team index");
        if counts[team] <= smallest {
            return false;
        }

        let mut alive = 0;
        let mut ahead = 0;
        let order = (player.respawn_order(), subject.index());
        let others = st.players.players.iter().filter(|(h, candidate)| {
            *h != subject && candidate.listed() && candidate.team() == player.team()
        });
        for (handle, candidate) in others {
            if candidate.unit() != NONE {
                alive += 1;
            } else if !self.no_lives(candidate) && (candidate.respawn_order(), handle.index()) <= order {
                ahead += 1;
            }
        }
        let open = smallest - alive;
        open <= 0 || ahead >= open
    }
}

/// Update each listed player's restriction and return the changed slots for
/// the replication queue.
pub fn refresh(st: &mut Stores<'_>, limits: Limits) -> Vec<Handle> {
    let mut adjusted = Vec::new();
    let mut from = 0;
    while let Some(handle) = st.next_player(from) {
        from = i32::from(handle.index()) + 1;
        let player = st.player(handle).expect("respawn limit scan requires a live player");
        if !player.listed() {
            continue;
        }
        let restricted = limits.alive_blocked(st, handle, player) || limits.balance_blocked(st, handle, player);
        let old = player.flags();
        if restricted != (old & RESPAWN_BLOCKED != 0) {
            let flags = if restricted { old | RESPAWN_BLOCKED } else { old & !RESPAWN_BLOCKED };
            st.player_mut(handle).expect("respawn limit scan requires a live player").set_flags(flags);
            adjusted.push(handle);
        }
    }
    adjusted
}
