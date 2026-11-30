//! Tick phase 7 (`0x195ed0`, `stats_update`): the post-game results the
//! game keeps while its results screen is up (docs/rewrites/sim-world/sim-world.md,
//! "The phase stores"). Teams, players, standings and machines are typed
//! rows; the engine's import fills [`Inputs`] from the guest's players,
//! teams and session, and its scatter writes the rows back at retail's
//! addresses (`0x510cb0`, the block, and the rows around it).
//!
//! A machine is one row of the block's table: its id, whether it is used,
//! linked, the local machine, and the machine that opened the block.

use sim_world::{Reader, Record, RestoreError, Writer};

/// Rows of each table the phase walks.
pub const TEAMS: usize = 16;
pub const PLAYERS: usize = 16;
pub const MACHINES: usize = 16;
/// Bytes of a player's data a row keeps (`datum + 0x44`).
pub const PLAYER_DATA: usize = 0x90;
/// The byte of a player's data that names its team.
pub const TEAM_BYTE: usize = 0x7c;
/// Peers a session lists.
pub const PEERS: usize = 15;

/// A machine's id: a `u32` and a `u16`.
pub type Id = [u8; 6];

/// One machine row (`0xb` bytes at `block + 0xdc24`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Machine {
    pub id: Id,
    pub used: u8,
    pub linked: u8,
    pub local: u8,
    pub opener: u8,
    pub extra: u8,
}

impl Machine {
    fn clear(&mut self) {
        *self = Self::default();
    }
}

/// One team row (`0x18` bytes at `0x511a74`; the phase owns the first four).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TeamRow {
    pub flag: u8,
    pub rank: u8,
    pub score: u16,
}

/// One player row (`0xa4` bytes from `0x511034`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerRow {
    /// `+0`: the row is used.
    pub used: u8,
    /// `+1`: the player's machine row, `0xff` for none.
    pub machine: u8,
    /// `+0x10`: the player datum's data.
    pub data: [u8; PLAYER_DATA],
    /// `+0xa0`: the player's rank, halved.
    pub rank: u8,
}

impl Default for PlayerRow {
    fn default() -> Self {
        Self {
            used: 0,
            machine: 0,
            data: [0; PLAYER_DATA],
            rank: 0,
        }
    }
}

/// The phase's state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    /// `0x511020`: the block was opened.
    pub opened: u8,
    /// `0x511024`: when (the clock's seconds).
    pub opened_at: u32,
    /// `0x510ddb`: some team was marked.
    pub teams_marked: u8,
    pub teams: [TeamRow; TEAMS],
    pub players: [PlayerRow; PLAYERS],
    /// `0x511bf4 + 0x36a * p`: each player's word.
    pub words: [u16; PLAYERS],
    pub machines: [Machine; MACHINES],
}

impl Default for State {
    fn default() -> Self {
        Self {
            opened: 0,
            opened_at: 0,
            teams_marked: 0,
            teams: [TeamRow::default(); TEAMS],
            players: std::array::from_fn(|_| PlayerRow::default()),
            words: [0; PLAYERS],
            machines: [Machine::default(); MACHINES],
        }
    }
}

impl Record for State {
    fn write(&self, w: &mut Writer) {
        w.u8(self.opened);
        w.u32(self.opened_at);
        w.u8(self.teams_marked);
        for t in &self.teams {
            w.u8(t.flag);
            w.u8(t.rank);
            w.u16(t.score);
        }
        for p in &self.players {
            w.u8(p.used);
            w.u8(p.machine);
            w.bytes(&p.data);
            w.u8(p.rank);
        }
        for &v in &self.words {
            w.u16(v);
        }
        for m in &self.machines {
            w.bytes(&m.id);
            w.u8(m.used);
            w.u8(m.linked);
            w.u8(m.local);
            w.u8(m.opener);
            w.u8(m.extra);
        }
    }

    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let mut s = Self {
            opened: r.u8()?,
            opened_at: r.u32()?,
            teams_marked: r.u8()?,
            ..Self::default()
        };
        for t in &mut s.teams {
            *t = TeamRow {
                flag: r.u8()?,
                rank: r.u8()?,
                score: r.u16()?,
            };
        }
        for p in &mut s.players {
            p.used = r.u8()?;
            p.machine = r.u8()?;
            p.data.copy_from_slice(r.take(PLAYER_DATA)?);
            p.rank = r.u8()?;
        }
        for v in &mut s.words {
            *v = r.u16()?;
        }
        for m in &mut s.machines {
            m.id.copy_from_slice(r.take(6)?);
            m.used = r.u8()?;
            m.linked = r.u8()?;
            m.local = r.u8()?;
            m.opener = r.u8()?;
            m.extra = r.u8()?;
        }
        Ok(s)
    }
}

/// A live player the phase reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerIn {
    /// The player datum's machine index (`+0x1a`), `0xffff` for none.
    pub machine_index: u16,
    pub data: [u8; PLAYER_DATA],
}

/// What steps 3, 4 and 6 read from the game and the players.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inputs {
    /// `0x161e60(team)` for each team.
    pub teams_present: [bool; TEAMS],
    /// Each player slot's datum when live.
    pub players: [Option<PlayerIn>; PLAYERS],
    /// The players' globals' 16 machine ids (`+0x30`, 6 bytes each).
    pub machine_ids: [Id; 16],
}

impl Default for Inputs {
    fn default() -> Self {
        Self {
            teams_present: [false; TEAMS],
            players: std::array::from_fn(|_| None),
            machine_ids: [[0; 6]; 16],
        }
    }
}

/// The standings `0x23f3e0` leaves: each ranked team and player with its
/// rank, best first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Standings {
    /// A team index and its rank.
    pub teams: Vec<(i16, i8)>,
    /// A player's datum index (its handle's low half) and its rank.
    pub players: Vec<(u16, i8)>,
}

/// One peer of the session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Peer {
    /// `+0xa8`: its state; 0 is a free slot.
    pub state: u32,
    /// `+0xb1`: its flag bits.
    pub flags: u8,
    /// `+0xc6`: its machine id.
    pub id: Id,
}

/// The network session as step 7 reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    /// The machines in the session's mask, by slot.
    pub machines: [Option<Id>; 16],
    /// The peer table, `None` when the session has none.
    pub peers: Option<[Peer; PEERS]>,
}

/// What step 7 reads from the network.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Net {
    /// The local machine's id.
    pub local_id: Id,
    pub session: Session,
}

/// A peer state that counts as linked.
pub const PEER_LINKED: u32 = 7;
/// The flag bit a peer needs to be looked up.
pub const PEER_BIT: u32 = 3;

impl State {
    /// `0x199290`: the first machine row used and local.
    pub fn first_open(&self) -> Option<usize> {
        self.machines
            .iter()
            .position(|m| m.used != 0 && m.local != 0)
    }

    /// Step 2, before the clock: the first open row, and the block opened.
    pub fn begin_open(&mut self) -> Option<usize> {
        let k = self.first_open();
        self.opened = 1;
        k
    }

    /// Step 2, after the clock read `now`.
    pub fn finish_open(&mut self, now: u32, row: Option<usize>) {
        self.opened_at = now;
        if let Some(k) = row {
            self.machines[k].opener = 1;
        }
    }

    /// `0x199250`: the first used machine row holding `id`.
    pub fn find_machine(&self, id: &Id) -> Option<usize> {
        self.machines
            .iter()
            .position(|m| m.used != 0 && m.id == *id)
    }

    /// `0x1991f0`: the first free machine row takes `id`.
    fn add_machine(&mut self, id: Id) -> Option<usize> {
        let k = self.machines.iter().position(|m| m.used == 0)?;
        self.machines[k].clear();
        self.machines[k].used = 1;
        self.machines[k].id = id;
        Some(k)
    }

    /// Steps 3 and 4: the teams that play are marked, and each live
    /// player's data is copied into its row.
    pub fn teams_and_players(&mut self, inp: &Inputs) {
        for (t, present) in inp.teams_present.iter().enumerate() {
            if *present {
                if self.teams[t].flag == 0 {
                    self.teams[t].flag = 1;
                }
                if self.teams_marked == 0 {
                    self.teams_marked = 1;
                }
            }
        }
        for (p, live) in inp.players.iter().enumerate() {
            let Some(live) = live else { continue };
            let row = &mut self.players[p];
            row.data = live.data;
            row.machine = 0xff;
            if self.teams_marked != 0 {
                let team = i32::from(row.data[TEAM_BYTE] as i8);
                if team != -1 {
                    let Some(t) = usize::try_from(team).ok().filter(|t| *t < TEAMS) else {
                        panic!("game results: player {p} names team {team}, past the 16 team rows");
                    };
                    let t = &mut self.teams[t];
                    if t.flag == 0 {
                        t.flag = 1;
                        t.score = 0;
                        t.rank = 0xff;
                    }
                }
            }
            self.words[p] = (self.words[p] & 0x8001) | 1;
        }
    }

    /// Step 5 after `0x23f3e0`: each ranked team's rank and score
    /// (`scores` is `0x1587f0` per team, -1 for none), and each ranked
    /// player's rank.
    pub fn standings(&mut self, s: &Standings, scores: &[i32; TEAMS]) {
        for &(team, rank) in &s.teams {
            let Some(t) = usize::try_from(team).ok().filter(|t| *t < TEAMS) else {
                panic!("game results: the standings rank team {team}, past the 16 team rows");
            };
            self.teams[t].rank = (i32::from(rank) / 2) as u8;
            let score = scores[t];
            self.teams[t].score = if score >= 0 { score as u16 } else { 0 };
        }
        for &(player, rank) in &s.players {
            let Some(row) = self.players.get_mut(usize::from(player)) else {
                panic!("game results: the standings rank player {player}, past the 16 player rows");
            };
            row.rank = (i32::from(rank) / 2) as u8;
        }
    }

    /// Step 6, `0x199310`: each live player's machine row; rows no player
    /// names are cleared, and a player's machine with no row gets one.
    pub fn machines(&mut self, inp: &Inputs) {
        let machine_id = |index: u16| -> Id {
            let i = index as i16;
            if !(0..16).contains(&i) {
                panic!("game results: 0x199310 reads machine {i}, past its 16-id frame copy");
            }
            inp.machine_ids[i as usize]
        };
        let mut named = 0u32;
        for p in 0..PLAYERS {
            if let Some(live) = &inp.players[p] {
                if live.machine_index != 0xffff {
                    let k = self.find_machine(&machine_id(live.machine_index));
                    self.players[p].machine = k.map_or(0xff, |k| k as u8);
                }
            }
            if self.players[p].used != 0 {
                let k = self.players[p].machine;
                if k != 0xff {
                    named |= 1 << (k & 31);
                }
            }
        }
        for (k, m) in self.machines.iter_mut().enumerate() {
            if named & (1 << k) == 0 {
                m.clear();
            }
        }
        for p in 0..PLAYERS {
            let Some(live) = &inp.players[p] else {
                continue;
            };
            if live.machine_index == 0xffff || self.players[p].machine != 0xff {
                continue;
            }
            let id = machine_id(live.machine_index);
            let k = self.find_machine(&id);
            self.players[p].machine = k.map_or(0xff, |k| k as u8);
            if k.is_none() {
                let k = self.add_machine(id);
                self.players[p].machine = k.map_or(0xff, |k| k as u8);
            }
        }
    }

    /// Step 7: each used machine's link state.
    pub fn links(&mut self, net: &Net) {
        for m in &mut self.machines {
            if m.used == 0 {
                continue;
            }
            if net.local_id == m.id {
                m.local = 1;
                m.linked = 1;
                continue;
            }
            m.local = 0;
            let mut linked = false;
            if let Some(peers) = &net.session.peers {
                if net.session.machines.iter().flatten().any(|id| *id == m.id) {
                    let peer = peers
                        .iter()
                        .find(|p| p.state != 0 && p.flags & (1 << PEER_BIT) != 0 && p.id == m.id);
                    linked = peer.is_some_and(|p| p.state == PEER_LINKED);
                }
            }
            m.linked = u8::from(linked);
        }
    }
}

#[cfg(test)]
mod tests;
