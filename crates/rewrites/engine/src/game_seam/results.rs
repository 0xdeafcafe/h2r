//! Row 7's seam, `0x195ed0` (`stats_update` in the driver's table): the
//! engine's side of the post-game results. While the results are shown
//! (`0x510ca0` set, `0x510cb1` clear), the results block at `0x510cb0`
//! takes this tick's teams, players, standings and machines. The block is
//! `sim_game::results::State` (docs/rewrites/sim-world/sim-world.md, "Store slots"),
//! and the row's steps are `sim_game::rows::results_*`.
//!
//! This module is the retail layout: [`read`] and [`scatter`] move the
//! block's rows (the machine table at `block + 0xdc24`, `0xb` bytes a row;
//! the team rows `0x511a74`, `0x18` bytes; the player rows `0x511034`,
//! `0xa4` bytes; the player words `0x511bf4`, `0x36a` apart), [`inputs`] and
//! [`net`] are what the row reads from the players and the network session,
//! and [`import`] puts them in the store while the results are shown. The
//! teams that play and their scores are the engine's words
//! (`sim_game::engine`). The row's two guest calls are the CRT `time`
//! (`0x321aae`) and the standings (`0x23f3e0(1, 0)`, `ESI` = the frame's
//! standings block, read back with [`standings_in`]).

use std::sync::Mutex;

use guest_layout::memory::{GuestMemory, MemFault};
use sim_game::GameState;
use sim_game::inputs::Results;
use sim_game::results::{
    Id, Inputs, Machine, Net, PEERS, PLAYER_DATA, PLAYERS as PLAYER_SLOTS, Peer, PlayerIn, Session, Standings, State, TEAMS, TeamRow,
};

/// The row's guest entry.
pub const ENTRY: u32 = 0x0019_5ed0;
/// The CRT `time`: the kernel's clock.
pub const TIME: u32 = 0x0032_1aae;
/// The game engine's standings: players and teams sorted by the engine's
/// score (`0x13de30`, `0x13df80` with `0x15db30`, `0x15eaf0` under them).
pub const STANDINGS: u32 = 0x0023_f3e0;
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
pub const PLAYERS: u32 = super::engine::PLAYERS_ARRAY;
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
/// The frame the standings call is made in: `sub esp, 0x74`, four pushes and
/// the return address's slot.
pub const FRAME: u32 = 0x88;
/// The standings' place in the frame, above its bottom.
pub const STANDINGS_AT: u32 = 0x18;
/// `0x199460`'s depth at its `time` call: the frame before the pushes, its
/// return address and its `push esi`.
pub const OPEN_DEPTH: u32 = 0x80;

fn machine_row(k: u32) -> u32 {
    BLOCK.wrapping_add(MACHINE_ROWS).wrapping_add(MACHINE.wrapping_mul(k))
}

fn read_id(m: &dyn GuestMemory, at: u32) -> Result<Id, MemFault> {
    let mut id = [0; 6];
    m.read(at, &mut id)?;
    Ok(id)
}

/// The block's rows from the guest.
pub fn read(m: &dyn GuestMemory) -> Result<State, MemFault> {
    let mut s = State { opened: m.u8(OPENED)?, opened_at: m.u32(OPENED_AT)?, teams_marked: m.u8(TEAMS_MARKED)?, ..State::default() };
    for (t, row) in s.teams.iter_mut().enumerate() {
        let at = TEAM_ROWS + TEAM_ROW * t as u32;
        *row = TeamRow { flag: m.u8(at)?, rank: m.u8(at + 1)?, score: m.u16(at + 2)? };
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

/// Player `p`'s datum when it is live.
fn player(m: &dyn GuestMemory, p: u32) -> Result<Option<u32>, MemFault> {
    let header = m.u32(PLAYERS)?;
    if p as i32 >= m.i32(header.wrapping_add(COUNT))? {
        return Ok(None);
    }
    let datum = m.u32(header.wrapping_add(SIZE))?.wrapping_mul(p).wrapping_add(m.u32(header.wrapping_add(DATA))?);
    Ok(if m.u16(datum)? != 0 { Some(datum) } else { None })
}

/// What the block reads from the players: each live player's data and the
/// machine ids. The teams that play are the engine's.
pub fn inputs(m: &dyn GuestMemory) -> Result<Inputs, MemFault> {
    let mut inp = Inputs::default();
    let mut named = false;
    for p in 0..PLAYER_SLOTS {
        let Some(datum) = player(m, p as u32)? else {
            continue;
        };
        let machine_index = m.u16(datum.wrapping_add(0x1a))?;
        named |= machine_index != 0xffff;
        let mut data = [0; PLAYER_DATA];
        m.read(datum.wrapping_add(0x44), &mut data)?;
        inp.players[p] = Some(PlayerIn { machine_index, data });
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
        panic!("game_seam::results: the standings hold {teams} teams and {players} players, the frame has room for 16 of each");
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
                *peer = Peer { state: m.u32(at.wrapping_add(0xa8))?, flags: m.u8(at.wrapping_add(0xb1))?, id: read_id(m, at.wrapping_add(0xc6))? };
            }
            session.peers = Some(table);
        }
    }
    Ok(Net { local_id: read_id(m, LOCAL_ID)?, session })
}

/// The block and its inputs into the store while the results are shown. Not
/// shown, or no game behind it, leaves the record as it was and the inputs
/// none, so row 7 does nothing.
pub fn import(m: &dyn GuestMemory, g: &Mutex<GameState>) -> Result<(), MemFault> {
    let shown = sim_game::lock(g).inputs.engine.is_some_and(|e| e.shown());
    let got = if shown {
        match (read(m), inputs(m), net(m)) {
            (Ok(state), Ok(inputs), Ok(net)) => Some((state, Results { inputs, net })),
            _ => None,
        }
    } else {
        None
    };
    let mut g = sim_game::lock(g);
    match got {
        Some((state, results)) => {
            g.results = state;
            g.inputs.results = Some(results);
        }
        None => g.inputs.results = None,
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    pub(crate) const HDR: u32 = 0x0064_4000;
    const PDATA: u32 = 0x0064_5000;
    const PG: u32 = 0x0064_8000;
    const SESS: u32 = 0x0064_9000;
    const PEERS_AT: u32 = 0x0065_0000;

    /// Players 0 (machine 1) and 3 (machine 0) live, a session; the block's
    /// pages and the engine's mapped.
    pub(crate) fn guest() -> FakeGuest {
        let mut g = super::super::engine::tests::guest();
        g.map(HDR, 0x100).map(PDATA, 0x2000).map(PG, 0x100).map(SESS, 0x100).map(PEERS_AT, 0x528 * 15);
        g.map(0x004c_f000, 0x1000);
        g.put_u32(PLAYERS, HDR).put_u32(HDR + COUNT, 4).put_u32(HDR + SIZE, 0x200).put_u32(HDR + DATA, PDATA);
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

    #[test]
    fn the_block_reads_and_scatters_round_trip() {
        let mut g = guest();
        g.put_u32(OPENED_AT, 99).put_u8(TEAMS_MARKED, 1);
        g.put_u8(TEAM_ROWS + 0x18, 1).put_u8(TEAM_ROWS + 0x19, 3).put_u16(TEAM_ROWS + 0x1a, 12);
        g.put_u8(PLAYER_ROWS - 1 + 0xa4, 1).put_u8(PLAYER_ROWS + 0xa4 + 0xf, 0x55).put_u8(PLAYER_RANKS + 0xa4, 4);
        g.put_u16(PLAYER_WORDS + PLAYER_WORD, 0x8001);
        let m2 = machine_row(2);
        g.put_u16(m2, 0x1001).put_u8(m2 + 6, 1).put_u8(m2 + 9, 1).put_u8(m2 + 10, 7);
        let s = read(&g).unwrap();
        assert_eq!((s.opened_at, s.teams_marked, s.teams[1]), (99, 1, TeamRow { flag: 1, rank: 3, score: 12 }));
        assert_eq!((s.players[1].used, s.players[1].data[0], s.players[1].rank), (1, 0x55, 4));
        assert_eq!((s.words[1], s.machines[2].used, s.machines[2].opener, s.machines[2].extra), (0x8001, 1, 1, 7));
        let mut h = guest();
        scatter(&mut h, &s).unwrap();
        assert_eq!(read(&h).unwrap(), s);
        assert_eq!(h.u8(PLAYER_RANKS + 0xa4).unwrap(), 4);
        assert_eq!(h.u16(m2).unwrap(), 0x1001);
    }

    #[test]
    fn the_inputs_are_the_live_players_and_the_machines() {
        let i = inputs(&guest()).unwrap();
        assert_eq!(i.players[0].as_ref().map(|p| (p.machine_index, p.data[0])), Some((1, 0xa0)));
        assert_eq!(i.players[3].as_ref().map(|p| (p.machine_index, p.data[0])), Some((0, 0xa3)));
        assert!(i.players[1].is_none() && i.players[2].is_none());
        assert_eq!(i.machine_ids[2], [0x02, 0x10, 0, 0, 0, 0]);
    }

    #[test]
    fn the_results_import_only_while_shown() {
        let shared = Mutex::new(GameState::default());
        let mut g = guest();
        sim_game::lock(&shared).inputs.engine = super::super::engine::env(&g).ok();
        import(&g, &shared).unwrap();
        assert!(sim_game::lock(&shared).inputs.results.is_none(), "not shown");
        g.put_u8(SHOW_AT, 1).put_u32(OPENED_AT, 5);
        sim_game::lock(&shared).inputs.engine = super::super::engine::env(&g).ok();
        import(&g, &shared).unwrap();
        let held = sim_game::lock(&shared);
        assert!(held.inputs.results.is_some());
        assert_eq!(held.results.opened_at, 5);
    }

    const SHOW_AT: u32 = super::super::engine::SHOW;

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
            g.put_u32(p + 0xa8, state).put_u8(p + 0xb1, 8).put_u16(p + 0xc6, id);
        }
        let net = net(&g).unwrap();
        assert_eq!(net.local_id[..2], 0x42u16.to_le_bytes());
        assert_eq!(net.session.machines[1], Some([0x44, 0, 0, 0, 0, 0]));
        assert_eq!(net.session.peers.unwrap()[4], Peer { state: 7, flags: 8, id: [0x43, 0, 0, 0, 0, 0] });
        let mut s = read(&g).unwrap();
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
        g.put_u16(0x1000 + 0x6a, 1).put_u16(0x1040, 3).put_u8(0x1060, 0xfd);
        g.put_u16(0x1000 + 0x68, 1).put_u32(0x1000, 0x8003_0005).put_u8(0x1050, 4);
        assert_eq!(standings_in(&g, 0x1000).unwrap(), Standings { teams: vec![(3, -3)], players: vec![(5, 4)] });
    }
}
