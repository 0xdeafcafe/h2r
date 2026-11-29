//! Tick phase 7, `0x195ed0` (`stats_update` in the driver's table): the
//! engine's side of the post-game results. While the results are shown
//! (`0x510ca0` set, `0x510cb1` clear), the results block at `0x510cb0`
//! takes this tick's teams, players, standings and machines. The block is a
//! system over [`sim_game::results::State`] (docs/engine/sim-world.md, "The
//! game store").
//!
//! This module is the retail layout and the seams: [`import`] reads the
//! block's rows into the record and [`scatter`] writes them back (the
//! machine table at `block + 0xdc24`, `0xb` bytes a row; the team rows
//! `0x511a74`, `0x18` bytes; the player rows `0x511034`, `0xa4` bytes; the
//! player words `0x511bf4`, `0x36a` apart). The seams are other
//! subsystems' state read as [`Inputs`]: the game's teams and scores
//! (`0x161e60`, `0x1587f0`), the players array and their machines, the
//! network session and its peers; and the two guest calls, the CRT `time`
//! (`0x321aae`) and the standings (`0x23f3e0(1, 0)`, `ESI` = frame `+0x18`).
//!
//! The frame is where the guest keeps it, so the standings land where the
//! guest reads them.

use crate::post_game::{ENGINE, ENGINES, GAME};
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_game::results::{
    Id, Inputs, Machine, Net, PEERS, PLAYER_DATA, PLAYERS as PLAYER_SLOTS, Peer, PlayerIn, Session,
    Standings, State, TEAMS, TeamRow,
};

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0019_5ed0;
/// The CRT `time`: the kernel's clock.
pub const TIME: u32 = 0x0032_1aae;
/// The game engine's standings: players and teams sorted by the engine's
/// score (`0x13de30`, `0x13df80` with `0x15db30`, `0x15eaf0` under them).
pub const STANDINGS: u32 = 0x0023_f3e0;
/// Every function the phase calls as a guest call.
pub const GUEST_CALLS: &[u32] = &[TIME, STANDINGS];

/// The results are on screen.
pub const SHOW: u32 = crate::post_game::SHOW;
/// They are held.
pub const HELD: u32 = crate::post_game::HELD;
/// The block was opened.
pub const OPENED: u32 = 0x0051_1020;
/// When it was opened.
pub const OPENED_AT: u32 = 0x0051_1024;
/// The results block.
pub const BLOCK: u32 = 0x0051_0cb0;
/// Some team was marked.
pub const TEAMS_MARKED: u32 = 0x0051_0ddb;
/// The team rows, `0x18` bytes.
pub const TEAM_ROWS: u32 = 0x0051_1a74;
const TEAM_ROW: u32 = 0x18;
/// The player rows: `0xa4` bytes from `0x511035`.
pub const PLAYER_ROWS: u32 = 0x0051_1035;
const PLAYER_ROW: u32 = 0xa4;
/// Each player's word, `0x36a` apart.
pub const PLAYER_WORDS: u32 = 0x0051_1bf4;
const PLAYER_WORD: u32 = 0x36a;
/// Each ranked player's rank byte, by handle index.
pub const PLAYER_RANKS: u32 = 0x0051_10d4;
/// The players array pointer.
pub const PLAYERS: u32 = 0x004e_8c24;
/// The players globals pointer; `+0x30` the 16 machine ids.
pub const PLAYER_GLOBALS: u32 = 0x004e_8c20;
/// The machine rows' offset in the block: `0xb` bytes each, an id, used,
/// linked, local and opener.
const MACHINE_ROWS: u32 = 0xdc24;
const MACHINE: u32 = 0xb;
/// The local machine's id.
pub const LOCAL_ID: u32 = 0x004c_f7cc;
/// The network session pointer.
pub const SESSION: u32 = 0x004c_f780;
/// The players array header: count, element size, data.
const COUNT: u32 = 0x38;
const SIZE: u32 = 0x24;
const DATA: u32 = 0x44;
/// The frame: `sub esp, 0x74`, four pushes and the return address's slot.
const FRAME: u32 = 0x88;
/// The standings' place in the frame, above its bottom.
const STANDINGS_AT: u32 = 0x18;
/// `0x199460`'s depth at its `time` call: the frame before the pushes, its
/// return address and its `push esi`.
const OPEN_DEPTH: u32 = 0x80;

fn machine_row(k: u32) -> u32 {
    BLOCK
        .wrapping_add(MACHINE_ROWS)
        .wrapping_add(MACHINE.wrapping_mul(k))
}

fn read_id(m: &dyn GuestMemory, at: u32) -> Result<Id, MemFault> {
    let mut id = [0; 6];
    m.read(at, &mut id)?;
    Ok(id)
}

/// The block's rows from the guest.
pub fn import(m: &dyn GuestMemory) -> Result<State, MemFault> {
    let mut s = State {
        opened: m.u8(OPENED)?,
        opened_at: m.u32(OPENED_AT)?,
        teams_marked: m.u8(TEAMS_MARKED)?,
        ..State::default()
    };
    for (t, row) in s.teams.iter_mut().enumerate() {
        let at = TEAM_ROWS + TEAM_ROW * t as u32;
        *row = TeamRow {
            flag: m.u8(at)?,
            rank: m.u8(at + 1)?,
            score: m.u16(at + 2)?,
        };
    }
    for (p, row) in s.players.iter_mut().enumerate() {
        let at = PLAYER_ROWS + PLAYER_ROW * p as u32;
        row.used = m.u8(at - 1)?;
        row.machine = m.u8(at)?;
        m.read(at + 0xf, &mut row.data)?;
        row.rank = m.u8(at + 0xf + PLAYER_DATA as u32)?;
    }
    for (p, w) in s.words.iter_mut().enumerate() {
        *w = m.u16(PLAYER_WORDS + PLAYER_WORD * p as u32)?;
    }
    for (k, row) in s.machines.iter_mut().enumerate() {
        let at = machine_row(k as u32);
        *row = Machine {
            id: read_id(m, at)?,
            used: m.u8(at + 6)?,
            linked: m.u8(at + 7)?,
            local: m.u8(at + 8)?,
            opener: m.u8(at + 9)?,
            extra: m.u8(at + 10)?,
        };
    }
    Ok(s)
}

/// The block's rows to the guest.
pub fn scatter(m: &mut dyn GuestMemory, s: &State) -> Result<(), MemFault> {
    m.set_u8(OPENED, s.opened)?;
    m.set_u32(OPENED_AT, s.opened_at)?;
    m.set_u8(TEAMS_MARKED, s.teams_marked)?;
    for (t, row) in s.teams.iter().enumerate() {
        let at = TEAM_ROWS + TEAM_ROW * t as u32;
        m.set_u8(at, row.flag)?;
        m.set_u8(at + 1, row.rank)?;
        m.set_u16(at + 2, row.score)?;
    }
    for (p, row) in s.players.iter().enumerate() {
        let at = PLAYER_ROWS + PLAYER_ROW * p as u32;
        m.set_u8(at - 1, row.used)?;
        m.set_u8(at, row.machine)?;
        m.write(at + 0xf, &row.data)?;
        m.set_u8(at + 0xf + PLAYER_DATA as u32, row.rank)?;
    }
    for (p, w) in s.words.iter().enumerate() {
        m.set_u16(PLAYER_WORDS + PLAYER_WORD * p as u32, *w)?;
    }
    for (k, row) in s.machines.iter().enumerate() {
        let at = machine_row(k as u32);
        m.write(at, &row.id)?;
        m.set_u8(at + 6, row.used)?;
        m.set_u8(at + 7, row.linked)?;
        m.set_u8(at + 8, row.local)?;
        m.set_u8(at + 9, row.opener)?;
        m.set_u8(at + 10, row.extra)?;
    }
    Ok(())
}

/// `0x161e60(team)`: whether the team plays. The game's own state.
pub fn team_present(m: &dyn GuestMemory, team: i32) -> Result<bool, MemFault> {
    let g = m.u32(GAME)?;
    let index = m.u32(g.wrapping_add(0xc14))?;
    if m.u32(ENGINES.wrapping_add(index.wrapping_mul(4)))? == 0 {
        return Ok(false);
    }
    let e = m.u32(ENGINE)?;
    if m.u8(e.wrapping_add(0x184))? & 1 == 0 || !(0..8).contains(&team) {
        return Ok(false);
    }
    Ok(u32::from(m.u16(g.wrapping_add(0xe))?) & (1 << team) != 0)
}

/// `0x1587f0` (`EDI` = team): the team's score `(i16) [G + 0x304 + 0x1c4 +
/// 18 * team]`, or -1.
pub fn team_score(m: &dyn GuestMemory, team: i32) -> Result<i32, MemFault> {
    let g = m.u32(GAME)?;
    let index = m.u32(g.wrapping_add(0xc14))?;
    if m.u32(ENGINES.wrapping_add(index.wrapping_mul(4)))? == 0 || g.wrapping_add(0x304) == 0 {
        return Ok(-1);
    }
    let e = m.u32(ENGINE)?;
    if m.u8(e.wrapping_add(0x184))? & 1 == 0 || !team_present(m, team)? {
        return Ok(-1);
    }
    let at = g
        .wrapping_add(0x304 + 0x1c4)
        .wrapping_add((team as u32).wrapping_mul(18));
    Ok(i32::from(m.u16(at)? as i16))
}

/// Player `p`'s datum when it is live.
fn player(m: &dyn GuestMemory, p: u32) -> Result<Option<u32>, MemFault> {
    let header = m.u32(PLAYERS)?;
    if p as i32 >= m.i32(header.wrapping_add(COUNT))? {
        return Ok(None);
    }
    let datum = m
        .u32(header.wrapping_add(SIZE))?
        .wrapping_mul(p)
        .wrapping_add(m.u32(header.wrapping_add(DATA))?);
    Ok(if m.u16(datum)? != 0 {
        Some(datum)
    } else {
        None
    })
}

/// What the block reads from the game and the players.
pub fn inputs(m: &dyn GuestMemory) -> Result<Inputs, MemFault> {
    let mut inp = Inputs::default();
    for (t, present) in inp.teams_present.iter_mut().enumerate() {
        *present = team_present(m, t as i32)?;
    }
    let mut named = false;
    for p in 0..PLAYER_SLOTS {
        let Some(datum) = player(m, p as u32)? else {
            continue;
        };
        let machine_index = m.u16(datum.wrapping_add(0x1a))?;
        named |= machine_index != 0xffff;
        let mut data = [0; PLAYER_DATA];
        m.read(datum.wrapping_add(0x44), &mut data)?;
        inp.players[p] = Some(PlayerIn {
            machine_index,
            data,
        });
    }
    if named {
        let ids = m.u32(PLAYER_GLOBALS)?.wrapping_add(0x30);
        for (k, id) in inp.machine_ids.iter_mut().enumerate() {
            *id = read_id(m, ids.wrapping_add(6 * k as u32))?;
        }
    }
    Ok(inp)
}

/// The standings `0x23f3e0` left in the frame at `s`.
pub fn standings_in(m: &dyn GuestMemory, s: u32) -> Result<Standings, MemFault> {
    let mut out = Standings::default();
    let teams = i32::from(m.u16(s.wrapping_add(0x6a))? as i16).max(0) as u32;
    let players = i32::from(m.u16(s.wrapping_add(0x68))? as i16).max(0) as u32;
    if teams > TEAMS as u32 || players > PLAYER_SLOTS as u32 {
        panic!(
            "tick_phases::game_results: the standings hold {teams} teams and {players} players, the frame has room for 16 of each"
        );
    }
    for i in 0..teams {
        let rank = m.u8(s.wrapping_add(0x60 + i))? as i8;
        let team = m.u16(s.wrapping_add(0x40 + 2 * i))? as i16;
        out.teams.push((team, rank));
    }
    for i in 0..players {
        let rank = m.u8(s.wrapping_add(0x50 + i))? as i8;
        let handle = (m.u32(s.wrapping_add(4 * i))? & 0xffff) as u16;
        out.players.push((handle, rank));
    }
    Ok(out)
}

/// The score of each team the standings rank (-1 for the rest).
fn scores(m: &dyn GuestMemory, s: &Standings) -> Result<[i32; TEAMS], MemFault> {
    let mut scores = [-1; TEAMS];
    for &(team, _) in &s.teams {
        if let Some(slot) = usize::try_from(team).ok().filter(|t| *t < TEAMS) {
            scores[slot] = team_score(m, i32::from(team))?;
        }
    }
    Ok(scores)
}

/// The network as step 7 reads it: the local id, and the session's mask of
/// machines and peer table. A null session has no peers.
pub fn net(m: &dyn GuestMemory) -> Result<Net, MemFault> {
    let session_at = m.u32(SESSION)?;
    let mut session = Session::default();
    if session_at != 0 {
        let mask = m.u32(session_at.wrapping_add(0x1c))?;
        for (k, slot) in session.machines.iter_mut().enumerate() {
            if mask & (1 << k) != 0 {
                *slot = Some(read_id(m, session_at.wrapping_add(0x24 + 6 * k as u32))?);
            }
        }
        let peers = m.u32(session_at.wrapping_add(8))?;
        if peers != 0 {
            let mut table = [Peer::default(); PEERS];
            for (k, peer) in table.iter_mut().enumerate() {
                let at = peers.wrapping_add(0x528 * k as u32);
                *peer = Peer {
                    state: m.u32(at.wrapping_add(0xa8))?,
                    flags: m.u8(at.wrapping_add(0xb1))?,
                    id: read_id(m, at.wrapping_add(0xc6))?,
                };
            }
            session.peers = Some(table);
        }
    }
    Ok(Net {
        local_id: read_id(m, LOCAL_ID)?,
        session,
    })
}

/// Whether the phase runs (step 1).
pub fn shown(m: &dyn GuestMemory) -> Result<bool, MemFault> {
    Ok(m.u8(SHOW)? != 0 && m.u8(HELD)? == 0)
}

/// The phase in the driver. `reserve` is the stack the driver keeps below
/// its entry.
pub async fn run(cx: &Cx, reserve: u32, _record: u32) -> Result<(), EntryError> {
    if !cx.read(|m| shown(m))? {
        return Ok(());
    }
    let mut state = cx.read(|m| import(m))?;
    step(cx, reserve, &mut state).await?;
    sim_game::lock(&sim_game::GAME).results = state;
    Ok(())
}

async fn step(cx: &Cx, reserve: u32, state: &mut State) -> Result<(), EntryError> {
    if state.opened == 0 {
        let row = state.begin_open();
        cx.write(|m| scatter(m, state))?;
        let now = cx
            .call(
                GuestCall::new(TIME)
                    .reserve(reserve.wrapping_add(OPEN_DEPTH))
                    .args([0]),
            )
            .await?
            .eax;
        state.finish_open(now, row);
    }
    let inp = cx.read(|m| inputs(m))?;
    state.teams_and_players(&inp);
    cx.write(|m| scatter(m, state))?;
    let ranked = cx.read(|m| -> Result<bool, MemFault> { Ok(m.u32(m.u32(GAME)?)? & 0x20 != 0) })?;
    if ranked {
        let below = reserve.wrapping_add(FRAME);
        let s = cx
            .entry()
            .esp
            .wrapping_sub(below)
            .wrapping_add(STANDINGS_AT);
        cx.call(GuestCall::new(STANDINGS).reserve(below).args([1, 0]).esi(s))
            .await?;
        let (ranks, scores) = cx.read(|m| -> Result<_, MemFault> {
            let ranks = standings_in(m, s)?;
            let scores = scores(m, &ranks)?;
            Ok((ranks, scores))
        })?;
        state.standings(&ranks, &scores);
    }
    state.machines(&inp);
    // The session is read only when some machine row is in use.
    let net = if state.machines.iter().any(|row| row.used != 0) {
        cx.read(|m| net(m))?
    } else {
        Net::default()
    };
    state.links(&net);
    cx.write(|m| scatter(m, state))?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::entry::{self, EntryFuture, Regs, Ret};
    use guest_layout::testing::FakeGuest;

    const STACK: u32 = 0x0030_0000;
    const G: u32 = 0x0064_0000;
    const E: u32 = 0x0064_2000;
    const HDR: u32 = 0x0064_4000;
    const PDATA: u32 = 0x0064_5000;
    const PG: u32 = 0x0064_8000;
    const SESS: u32 = 0x0064_9000;
    const PEERS_AT: u32 = 0x0065_0000;

    /// The results not shown.
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.map(SHOW & !0xfff, 0x1000);
    }

    /// Shown and opened, a game engine, teams 0 and 2 playing, players 0
    /// (team 2, machine 1) and 3 (team 0, machine 0) live, 0x200-byte
    /// players.
    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x8000, 0x10000)
            .map(0x0051_0000, 0x10000)
            .map(0x004e_6000, 0x4000)
            .map(0x004c_f000, 0x1000);
        g.map(ENGINES & !0xfff, 0x1000)
            .map(G, 0x2000)
            .map(E, 0x1000)
            .map(HDR, 0x100)
            .map(PDATA, 0x2000);
        g.map(PG, 0x100).map(SESS, 0x100).map(PEERS_AT, 0x528 * 15);
        g.put_u8(SHOW, 1).put_u8(OPENED, 1);
        g.put_u32(GAME, G)
            .put_u32(G + 0xc14, 1)
            .put_u32(ENGINES + 4, 1)
            .put_u16(G + 0xe, 0b101);
        g.put_u32(ENGINE, E).put_u8(E + 0x184, 1);
        g.put_u32(PLAYERS, HDR)
            .put_u32(HDR + COUNT, 4)
            .put_u32(HDR + SIZE, 0x200)
            .put_u32(HDR + DATA, PDATA);
        for (p, machine, team) in [(0u32, 1u16, 2u8), (3, 0, 0)] {
            let d = PDATA + 0x200 * p;
            g.put_u16(d, 0x8000 + p as u16).put_u16(d + 0x1a, machine);
            g.put_u8(d + 0x44 + 0x7c, team);
            g.put_u8(d + 0x44, 0xa0 + p as u8);
        }
        g.put_u32(PLAYER_GLOBALS, PG);
        for k in 0..16u32 {
            g.put_u16(PG + 0x30 + 6 * k, 0x1000 + k as u16);
        }
        g.put_u32(SESSION, SESS);
        g
    }

    fn tick(
        g: FakeGuest,
        answer: impl FnMut(&GuestCall, &mut dyn GuestMemory) -> Regs,
    ) -> entry::testing::Run {
        let f = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                run(&cx, 0x40, 0).await?;
                Ok(Ret::new(0, 0))
            })
        };
        entry::testing::run(
            &f,
            g,
            Regs {
                esp: STACK,
                ..Default::default()
            },
            answer,
        )
    }

    #[test]
    fn the_block_imports_and_scatters_round_trip() {
        let mut g = guest();
        g.put_u32(OPENED_AT, 99).put_u8(TEAMS_MARKED, 1);
        g.put_u8(TEAM_ROWS + 0x18, 1)
            .put_u8(TEAM_ROWS + 0x19, 3)
            .put_u16(TEAM_ROWS + 0x1a, 12);
        g.put_u8(PLAYER_ROWS - 1 + 0xa4, 1)
            .put_u8(PLAYER_ROWS + 0xa4 + 0xf, 0x55)
            .put_u8(PLAYER_RANKS + 0xa4, 4);
        g.put_u16(PLAYER_WORDS + PLAYER_WORD, 0x8001);
        let m2 = machine_row(2);
        g.put_u16(m2, 0x1001)
            .put_u8(m2 + 6, 1)
            .put_u8(m2 + 9, 1)
            .put_u8(m2 + 10, 7);
        let s = import(&g).unwrap();
        assert_eq!(
            (s.opened_at, s.teams_marked, s.teams[1]),
            (
                99,
                1,
                TeamRow {
                    flag: 1,
                    rank: 3,
                    score: 12
                }
            )
        );
        assert_eq!(
            (s.players[1].used, s.players[1].data[0], s.players[1].rank),
            (1, 0x55, 4)
        );
        assert_eq!(
            (
                s.words[1],
                s.machines[2].used,
                s.machines[2].opener,
                s.machines[2].extra
            ),
            (0x8001, 1, 1, 7)
        );
        let mut h = guest();
        scatter(&mut h, &s).unwrap();
        assert_eq!(import(&h).unwrap(), s);
        assert_eq!(h.u8(PLAYER_RANKS + 0xa4).unwrap(), 4);
        assert_eq!(h.u16(m2).unwrap(), 0x1001);
    }

    #[test]
    fn hidden_or_held_does_nothing() {
        let mut g = FakeGuest::new();
        idle(&mut g);
        let r = tick(g, |_, _| Regs::default());
        assert!(r.result.is_ok() && r.calls.is_empty());
        let mut g = guest();
        g.put_u8(HELD, 1);
        let r = tick(g, |_, _| Regs::default());
        assert!(r.calls.is_empty());
        assert_eq!(r.guest.u8(PLAYER_ROWS).unwrap(), 0);
    }

    #[test]
    fn opening_stamps_the_time_and_the_first_open_machine() {
        let mut g = guest();
        g.put_u8(OPENED, 0);
        let m2 = machine_row(2);
        // Row 2 is player 0's machine (1), so the machine step keeps it.
        g.put_u16(m2, 0x1001).put_u8(m2 + 6, 1).put_u8(m2 + 8, 1);
        g.put_u8(BLOCK + 0x384, 1);
        let r = tick(g, |c, _| Regs {
            eax: if c.target == TIME { 0x1234_5678 } else { 0 },
            ..Default::default()
        });
        assert_eq!(r.calls.iter().map(|c| c.target).collect::<Vec<_>>(), [TIME]);
        assert_eq!(r.calls[0].args, [0]);
        assert_eq!(r.calls[0].reserve, 0x40 + OPEN_DEPTH);
        assert_eq!(
            (r.guest.u8(OPENED).unwrap(), r.guest.u32(OPENED_AT).unwrap()),
            (1, 0x1234_5678)
        );
        assert_eq!(r.guest.u8(m2 + 9).unwrap(), 1);
    }

    #[test]
    fn teams_and_players_are_copied_and_marked() {
        let mut g = guest();
        g.put_u16(PLAYER_WORDS + PLAYER_WORD * 3, 0xffff);
        let r = tick(g, |_, _| Regs::default());
        assert!(r.calls.is_empty(), "bit 5 of [G] clear: no standings");
        let g = r.guest;
        assert_eq!(
            (
                g.u8(TEAM_ROWS).unwrap(),
                g.u8(TEAM_ROWS + 0x18).unwrap(),
                g.u8(TEAM_ROWS + 0x30).unwrap()
            ),
            (1, 0, 1)
        );
        assert_eq!(g.u8(TEAMS_MARKED).unwrap(), 1);
        assert_eq!(
            g.u8(PLAYER_ROWS + 0xa4 * 3 + 0x8b).unwrap(),
            0,
            "player 3's team byte"
        );
        assert_eq!(g.u8(PLAYER_ROWS + 0xa4).unwrap(), 0, "player 1 is not live");
        assert_eq!(g.u16(PLAYER_WORDS + PLAYER_WORD * 3).unwrap(), 0x8001);
        assert_eq!(g.u16(PLAYER_WORDS).unwrap(), 1);
        // Player 0 named machine 1: with no row for it, it takes row 0.
        assert_eq!(g.u8(PLAYER_ROWS).unwrap(), 0);
        assert_eq!(
            (
                g.u16(machine_row(0)).unwrap(),
                g.u8(machine_row(0) + 6).unwrap()
            ),
            (0x1001, 1)
        );
    }

    #[test]
    fn standings_rank_teams_and_players() {
        let mut g = guest();
        g.put_u32(G, 0x20);
        // Team 2's score, 7; team 1 is not playing.
        g.put_u16(G + 0x304 + 0x1c4 + 36, 7)
            .put_u16(G + 0x304 + 0x1c4 + 18, 9);
        let r = tick(g, |c, m| {
            if c.target == STANDINGS {
                let s = c.esi.unwrap();
                m.set_u16(s + 0x6a, 2).unwrap();
                m.set_u16(s + 0x40, 2).unwrap();
                m.set_u16(s + 0x42, 1).unwrap();
                m.set_u8(s + 0x60, 5).unwrap();
                m.set_u8(s + 0x61, 0xfd).unwrap();
                m.set_u16(s + 0x68, 1).unwrap();
                m.set_u32(s, 0x8003_0003).unwrap();
                m.set_u8(s + 0x50, 4).unwrap();
            }
            Regs::default()
        });
        let c = &r.calls[0];
        assert_eq!(
            (c.target, c.args.clone(), c.reserve),
            (STANDINGS, vec![1, 0], 0x40 + FRAME)
        );
        assert_eq!(c.esi, Some(STACK - 0x40 - FRAME + STANDINGS_AT));
        let g = r.guest;
        assert_eq!(
            (
                g.u8(TEAM_ROWS + 0x31).unwrap(),
                g.u16(TEAM_ROWS + 0x32).unwrap()
            ),
            (2, 7)
        );
        assert_eq!(
            (
                g.u8(TEAM_ROWS + 0x19).unwrap(),
                g.u16(TEAM_ROWS + 0x1a).unwrap()
            ),
            (0xff, 0),
            "-3 / 2 is -1"
        );
        assert_eq!(g.u8(PLAYER_RANKS + 0xa4 * 3).unwrap(), 2);
    }

    #[test]
    fn machines_get_rows_and_unnamed_rows_clear() {
        let mut g = guest();
        // Row 5 holds machine 0's id and is used; row 9 used by no one.
        let r5 = machine_row(5);
        g.put_u16(r5, 0x1000).put_u8(r5 + 6, 1);
        let r9 = machine_row(9);
        g.put_u16(r9, 0x7777).put_u8(r9 + 6, 1).put_u8(r9 + 10, 3);
        // Player rows are used.
        for p in [0u32, 3] {
            g.put_u8(BLOCK + 0x384 + 0xa4 * p, 1);
        }
        let r = tick(g, |_, _| Regs::default());
        let g = r.guest;
        assert_eq!(
            g.u8(BLOCK + 0x385 + 0xa4 * 3).unwrap(),
            5,
            "player 3 on machine 0, row 5"
        );
        assert_eq!(
            g.u8(BLOCK + 0x385).unwrap(),
            0,
            "player 0's machine 1 takes the first free row"
        );
        assert_eq!(
            (
                g.u16(machine_row(0)).unwrap(),
                g.u8(machine_row(0) + 6).unwrap()
            ),
            (0x1001, 1)
        );
        assert_eq!(
            g.bytes(r9, 11).unwrap(),
            [0; 11],
            "row 9 was named by no player"
        );
        assert_eq!(g.u8(r5 + 6).unwrap(), 1);
    }

    #[test]
    fn links_mark_the_local_machine_and_known_peers() {
        let mut g = guest();
        g.put_u16(LOCAL_ID, 0x42);
        for (k, id) in [(0u32, 0x42u16), (1, 0x43), (2, 0x44)] {
            g.put_u16(machine_row(k), id).put_u8(machine_row(k) + 6, 1);
        }
        // The session knows 0x43 and 0x44; peer 4 has 0x43 in state 7,
        // peer 6 has 0x44 in state 2.
        g.put_u32(SESS + 8, PEERS_AT).put_u32(SESS + 0x1c, 0b11);
        g.put_u16(SESS + 0x24, 0x43).put_u16(SESS + 0x2a, 0x44);
        for (k, id, state) in [(4u32, 0x43u16, 7u32), (6, 0x44, 2)] {
            let p = PEERS_AT + 0x528 * k;
            g.put_u32(p + 0xa8, state)
                .put_u8(p + 0xb1, 8)
                .put_u16(p + 0xc6, id);
        }
        let net = net(&g).unwrap();
        assert_eq!(net.local_id[..2], 0x42u16.to_le_bytes());
        assert_eq!(net.session.machines[1], Some([0x44, 0, 0, 0, 0, 0]));
        assert_eq!(
            net.session.peers.unwrap()[4],
            Peer {
                state: 7,
                flags: 8,
                id: [0x43, 0, 0, 0, 0, 0]
            }
        );
        let mut s = import(&g).unwrap();
        s.links(&net);
        let state = |k: usize| (s.machines[k].linked, s.machines[k].local);
        assert_eq!((state(0), state(1), state(2)), ((1, 1), (1, 0), (0, 0)));
    }

    #[test]
    fn a_null_session_has_no_peers() {
        let mut g = guest();
        g.put_u32(SESSION, 0);
        assert_eq!(net(&g).unwrap().session, Session::default());
    }

    #[test]
    fn the_standings_read_the_frame_counts() {
        let mut g = FakeGuest::new();
        g.map(0x1000, 0x100);
        g.put_u16(0x1000 + 0x6a, 1)
            .put_u16(0x1040, 3)
            .put_u8(0x1060, 0xfd);
        g.put_u16(0x1000 + 0x68, 1)
            .put_u32(0x1000, 0x8003_0005)
            .put_u8(0x1050, 4);
        assert_eq!(
            standings_in(&g, 0x1000).unwrap(),
            Standings {
                teams: vec![(3, -3)],
                players: vec![(5, 4)]
            }
        );
    }
}
