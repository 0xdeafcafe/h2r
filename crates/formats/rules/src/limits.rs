//! The counts the rules language and its hosts size by (docs/engine/sim-rewrite.md,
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

/// A kind of write a script makes on the game or its viewers, with its caps
/// (docs/formats/rules/rules-world-limits.md, "Caps on every write"). The VM
/// counts them as the script calls, and a client counts the show cues it is
/// sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Write {
    /// `teleport`, one per object a tick.
    Teleport,
    /// `move_to`.
    Move,
    /// `set_open`, `set_locked` and `set_position`, when they change the door
    /// or the barrier.
    Gate,
    Push,
    /// `damage` of an object.
    Damage,
    /// `hunt`, one per squad a tick.
    Squad,
    /// `seat`, `eject`, `unload` and `place_squad_in`.
    Seat,
    /// A message, a sound, a spoken line, an announcement, or a change of the
    /// music or the time of day.
    Cue,
    /// A sound, which is a cue as well.
    Sound,
    /// A widget or waypoint call that changes the show state.
    Hud,
    /// An order to one bot.
    Bot,
    /// A walls, markers, music, clock, objective or picker cue on a client: the host sends each
    /// again while it stands, so no script call is one.
    Standing,
}

/// How many of a [`Write`] go through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cap {
    /// What the writes are, for the script error.
    pub what: &'static str,
    pub tick: u8,
    pub second: u8,
    /// A second's writes to, or orders for, one player.
    pub player: Option<u8>,
}

impl Write {
    pub const ALL: [Write; 12] = [
        Write::Teleport,
        Write::Move,
        Write::Gate,
        Write::Push,
        Write::Damage,
        Write::Squad,
        Write::Seat,
        Write::Cue,
        Write::Sound,
        Write::Hud,
        Write::Bot,
        Write::Standing,
    ];

    pub const fn cap(self) -> Cap {
        let (what, tick, second, player) = match self {
            Write::Teleport => ("teleports", 16, 64, None),
            Write::Move => ("object moves", 8, 32, None),
            Write::Gate => ("door and barrier changes", 32, 64, None),
            Write::Push => ("pushes", 16, 120, None),
            Write::Damage => ("damage calls", 32, 240, None),
            Write::Squad => ("squad orders", 16, 64, None),
            Write::Seat => ("seat changes", 8, 16, None),
            Write::Cue => ("messages and sounds", 32, 120, Some(32)),
            Write::Sound => ("sounds", 4, 120, Some(8)),
            Write::Hud => ("HUD changes", 32, 240, None),
            Write::Bot => ("bot orders", 16, 64, Some(4)),
            Write::Standing => ("standing cues", 64, 250, None),
        };
        Cap { what, tick, second, player }
    }
}

/// The ticks a second's cap counts over, from the first write in it.
const WINDOW: u32 = crate::caps::TICKS_PER_SECOND as u32;
const PLAYERS: usize = Limits::RETAIL.players;

/// The writes made this tick and this second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spent {
    /// The tick of the second's first write.
    since: u32,
    tick: [u8; Write::ALL.len()],
    second: [u8; Write::ALL.len()],
    /// The bots ordered this tick.
    ordered: u16,
    /// The second's cues and sounds to each player, and orders for each bot.
    players: [[u8; PLAYERS]; 3],
}

impl Spent {
    /// The bytes [`Spent::encode`] writes.
    pub const BYTES: usize = 4 + 2 * Write::ALL.len() + 2 + 3 * PLAYERS;

    /// Starts `tick`; a second that is over counts from nothing again.
    pub fn begin(&mut self, tick: u32) {
        self.begin_over(tick, WINDOW);
    }

    /// [`Spent::begin`] on a client, whose second is half as long: the cues a
    /// host spread over a whole one can come in less, one after another.
    pub fn begin_heard(&mut self, tick: u32) {
        self.begin_over(tick, WINDOW / 2);
    }

    fn begin_over(&mut self, tick: u32, window: u32) {
        if tick.wrapping_sub(self.since) >= window {
            *self = Spent::default();
        }
        self.tick = Default::default();
        self.ordered = 0;
    }

    /// Counts one `write` at `tick`, to the players (or bots) whose bits `to`
    /// has. Whether every cap holds; a write over one is not counted.
    pub fn take(&mut self, write: Write, to: u16, tick: u32) -> bool {
        let (i, cap) = (write as usize, write.cap());
        let row = match write {
            Write::Cue => 0,
            Write::Sound => 1,
            _ => 2,
        };
        let hit = |p: &usize| cap.player.is_some() && to & (1 << p) != 0;
        let over = |n: u8| cap.player.is_some_and(|most| n >= most);
        if self.tick[i] >= cap.tick
            || self.second[i] >= cap.second
            || (0..PLAYERS).filter(hit).any(|p| over(self.players[row][p]))
            || (write == Write::Bot && self.ordered & to != 0)
        {
            return false;
        }
        if self.second == [0; Write::ALL.len()] {
            self.since = tick;
        }
        self.tick[i] += 1;
        self.second[i] += 1;
        for p in (0..PLAYERS).filter(hit) {
            self.players[row][p] += 1;
        }
        if write == Write::Bot {
            self.ordered |= to;
        }
        true
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.since.to_le_bytes());
        out.extend_from_slice(&self.tick);
        out.extend_from_slice(&self.second);
        out.extend_from_slice(&self.ordered.to_le_bytes());
        for row in &self.players {
            out.extend_from_slice(row);
        }
    }

    /// Reads what [`Spent::encode`] wrote.
    pub fn decode(bytes: &[u8; Spent::BYTES]) -> Spent {
        const KINDS: usize = Write::ALL.len();
        let mut s = Spent {
            since: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            ..Spent::default()
        };
        let rest = &bytes[4..];
        s.tick.copy_from_slice(&rest[..KINDS]);
        s.second.copy_from_slice(&rest[KINDS..2 * KINDS]);
        let rest = &rest[2 * KINDS..];
        s.ordered = u16::from_le_bytes([rest[0], rest[1]]);
        for (row, from) in s.players.iter_mut().zip(rest[2..].chunks_exact(PLAYERS)) {
            row.copy_from_slice(from);
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_stop_at_the_ticks_cap_and_the_seconds() {
        for write in Write::ALL {
            let cap = write.cap();
            let mut s = Spent::default();
            let mut all = 0u32;
            for tick in 100..100 + WINDOW {
                s.begin(tick);
                let made = (0..200).filter(|_| s.take(write, 0, tick)).count() as u32;
                assert!(made <= u32::from(cap.tick), "{write:?}");
                all += made;
            }
            assert_eq!(all, u32::from(cap.second), "{write:?}");
            s.begin(100 + WINDOW);
            assert!(s.take(write, 0, 100 + WINDOW), "{write:?}: a new second");
        }
    }

    #[test]
    fn one_players_cap_leaves_the_others_theirs() {
        let mut s = Spent::default();
        s.begin(1);
        assert!(s.take(Write::Bot, 1, 1));
        assert!(!s.take(Write::Bot, 1, 1), "one order a bot a tick");
        assert!(s.take(Write::Bot, 2, 1));
        let sounds = (2..12).filter(|&t| {
            s.begin(t);
            s.take(Write::Sound, 1, t)
        });
        assert_eq!(sounds.count(), 8);
        assert!(s.take(Write::Sound, 2, 11));
        assert!(!s.take(Write::Sound, u16::MAX, 11), "everyone includes the first player");
        let mut bytes = Vec::new();
        s.encode(&mut bytes);
        assert_eq!(Spent::decode(&bytes.try_into().unwrap()), s);
    }

    #[test]
    fn retail_is_sixteen_players_and_eight_teams() {
        assert_eq!((Limits::RETAIL.players, Limits::RETAIL.teams), (16, 8));
        assert!(Limits::RETAIL.has_player(15) && !Limits::RETAIL.has_player(16));
        assert!(Limits::RETAIL.has_team(7) && !Limits::RETAIL.has_team(8));
    }
}
