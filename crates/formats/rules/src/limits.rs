//! The counts the rules language and its hosts size by (docs/rewrites/sim-rewrite.md,
//! "Headroom"): a value the code takes, with the retail numbers in
//! [`Limits::RETAIL`]. No loop bound or mask in the VM or a host writes
//! the retail number itself.

/// How many players and teams a game holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Roster slots the VM addresses.
    pub players: usize,
    /// Team indices the VM addresses.
    pub teams: usize,
}

impl Limits {
    /// Retail: 16 players, 8 teams.
    pub const RETAIL: Limits = Limits { players: 16, teams: 8 };

    /// Whether `slot` names a roster slot.
    pub const fn has_player(self, slot: usize) -> bool {
        slot < self.players
    }

    /// Whether `team` names a team index.
    pub const fn has_team(self, team: usize) -> bool {
        team < self.teams
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retail_is_sixteen_players_and_eight_teams() {
        assert_eq!((Limits::RETAIL.players, Limits::RETAIL.teams), (16, 8));
        assert!(Limits::RETAIL.has_player(15) && !Limits::RETAIL.has_player(16));
        assert!(Limits::RETAIL.has_team(7) && !Limits::RETAIL.has_team(8));
    }
}
