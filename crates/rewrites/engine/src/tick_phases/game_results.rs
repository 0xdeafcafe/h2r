//! Tick phase 7, `0x195ed0` (`stats_update` in the driver's table), in
//! Rust: while the post-game results are shown (`0x510ca0` set,
//! `0x510cb1` clear), the results block at `0x510cb0` takes this tick's
//! teams, players, standings and machines.
//!
//! The guest body, whole (`0x195ed0..0x196389`, frame `sub esp, 0x74` and
//! four pushes). `G` is `[0x4e9ae8]`, `E` `[0x4e6948]`, `P` the players
//! array `[0x4e8c24]`, `R` the block `0x510cb0`:
//!
//! | Step | Guest | Calls |
//! |---|---|---|
//! | 1 | `[0x510ca0]` clear or `[0x510cb1]` set: return | |
//! | 2 | `[0x511020]` clear: open the block (`0x199460`): the first machine row with `+6` and `+8` set (`0x199290`), `[0x511020]` = 1, `[0x511024]` = `time(0)`, that row's `+9` = 1 | `time` `0x321aae` |
//! | 3 | each team 0..16 present (`0x161e60`): its row `0x511a74 + 0x18 * t` byte 0 = 1 if clear, and `[0x510ddb]` = 1 if clear | |
//! | 4 | each player 0..16 live in `P`: `0x90` bytes from datum `+0x44` to `0x511044 + 0xa4 * p`, `0x511035 + 0xa4 * p` = `0xff`; with `[0x510ddb]` set, its team byte `+0x8b` not -1 and that team's row byte 0 clear: the row is `1, 0xff, 0u16`; then the word `0x511bf4 + 0x36a * p` = `(w & 0x8001) \| 1` | |
//! | 5 | `[G]` bit 5: the standings into the frame (`0x23f3e0(1, 0)`, `ESI` = frame `+0x18`); each ranked team's row `+1` = rank / 2 and `+2` its score (`0x1587f0`, inline twice), or 0; each ranked player's `0x5110d4 + 0xa4 * (handle & 0xffff)` = rank / 2 | `0x23f3e0` |
//! | 6 | the machines (`0x199310(R)`, with `0x199250` and `0x1991f0`) | |
//! | 7 | each of the 16 machine rows `0x51e8d4 + 0xb * k` with `+6` set: `+7`, `+8` = 1, 1 for the local machine's id `0x4cf7cc`; else `+8` = 0 and `+7` whether the session `[0x4cf780]` knows the id (`0x83b80`) and its peer table `[+8]` has it in state 7 (`0x75d30`) | |
//!
//! A read that faults is the guest's own. The frame is where the guest
//! keeps it, so the standings land where the guest reads them.

use crate::post_game::{ENGINE, ENGINES, GAME};
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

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
/// linked, peer and opened.
const MACHINES: u32 = 0xdc24;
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

/// `0x161e60(team)`: whether the team plays.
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

/// `0x1587f0` (`EDI` = team), and the phase's two inline copies of it: the
/// team's score `(i16) [G + 0x304 + 0x1c4 + 18 * team]`, or -1.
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

fn same_id(m: &dyn GuestMemory, a: u32, b: u32) -> Result<bool, MemFault> {
    for o in [0, 2, 4] {
        if m.u16(a.wrapping_add(o))? != m.u16(b.wrapping_add(o))? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn machine(block: u32, k: u32) -> u32 {
    block
        .wrapping_add(MACHINES)
        .wrapping_add(MACHINE.wrapping_mul(k))
}

fn zero_machine(m: &mut dyn GuestMemory, at: u32) -> Result<(), MemFault> {
    m.set_u32(at, 0)?;
    m.set_u32(at.wrapping_add(4), 0)?;
    m.set_u16(at.wrapping_add(8), 0)?;
    m.set_u8(at.wrapping_add(10), 0)
}

/// `0x199290(EDX = block)`: the first machine row with `+6` and `+8` set.
pub fn first_open(m: &dyn GuestMemory, block: u32) -> Result<i32, MemFault> {
    for k in 0..16 {
        let at = machine(block, k);
        if m.u8(at.wrapping_add(6))? != 0 && m.u8(at.wrapping_add(8))? != 0 {
            return Ok(k as i32);
        }
    }
    Ok(-1)
}

/// `0x199250(EDX = block, id)`: the first used machine row holding `id`.
pub fn find_machine(m: &dyn GuestMemory, block: u32, id: u32) -> Result<i32, MemFault> {
    for k in 0..16 {
        let at = machine(block, k);
        if m.u8(at.wrapping_add(6))? != 0 && same_id(m, at, id)? {
            return Ok(k as i32);
        }
    }
    Ok(-1)
}

/// `0x1991f0(EDX = block, EDI = id)`: the first free machine row takes
/// `id`, or -1.
pub fn add_machine(m: &mut dyn GuestMemory, block: u32, id: u32) -> Result<i32, MemFault> {
    for k in 0..16 {
        let at = machine(block, k);
        if m.u8(at.wrapping_add(6))? == 0 {
            zero_machine(m, at)?;
            m.set_u8(at.wrapping_add(6), 1)?;
            let lo = m.u32(id)?;
            m.set_u32(at, lo)?;
            let hi = m.u16(id.wrapping_add(4))?;
            m.set_u16(at.wrapping_add(4), hi)?;
            return Ok(k as i32);
        }
    }
    Ok(-1)
}

/// The machine id `0x199310` copies to its frame for player machine
/// `index`: the guest reads its copy of the players globals' 16 ids, the
/// same bytes.
fn machine_id(m: &dyn GuestMemory, index: u16) -> Result<u32, MemFault> {
    let index = index as i16;
    if !(0..16).contains(&index) {
        panic!(
            "tick_phases::game_results: 0x199310 reads machine {index}, past its 16-id frame copy"
        );
    }
    Ok(m.u32(PLAYER_GLOBALS)?
        .wrapping_add(0x30)
        .wrapping_add(6 * index as u32))
}

/// `0x199310(block)`: each live player's machine row (`block + 0x385 +
/// 0xa4 * p`), the rows no player names cleared, and a row for each
/// player's machine that has none.
pub fn machines(m: &mut dyn GuestMemory, block: u32) -> Result<(), MemFault> {
    let row = |p: u32| {
        block
            .wrapping_add(0x385)
            .wrapping_add(PLAYER_ROW.wrapping_mul(p))
    };
    let mut named = 0u32;
    for p in 0..16 {
        let at = row(p);
        if let Some(datum) = player(m, p)? {
            let index = m.u16(datum.wrapping_add(0x1a))?;
            if index != 0xffff {
                let id = machine_id(m, index)?;
                let k = find_machine(m, block, id)?;
                m.set_u8(at, k as u8)?;
            }
        }
        if m.u8(at.wrapping_sub(1))? != 0 {
            let k = m.u8(at)?;
            if k != 0xff {
                named |= 1 << (k & 31);
            }
        }
    }
    for k in 0..16 {
        if named & (1 << k) == 0 {
            zero_machine(m, machine(block, k))?;
        }
    }
    for p in 0..16 {
        let at = row(p);
        let Some(datum) = player(m, p)? else { continue };
        let index = m.u16(datum.wrapping_add(0x1a))?;
        if index == 0xffff || m.u8(at)? != 0xff {
            continue;
        }
        let id = machine_id(m, index)?;
        let k = find_machine(m, block, id)?;
        m.set_u8(at, k as u8)?;
        if k as u8 == 0xff {
            let id = machine_id(m, m.u16(datum.wrapping_add(0x1a))?)?;
            let k = add_machine(m, block, id)?;
            m.set_u8(at, k as u8)?;
        }
    }
    Ok(())
}

/// `0x83b80(ECX = session, id)`: the last of the session's 16 machines in
/// its mask `+0x1c` with `id` (`+0x24`, 6 bytes each), or -1.
pub fn session_machine(m: &dyn GuestMemory, session: u32, id: u32) -> Result<i32, MemFault> {
    let mask = m.u32(session.wrapping_add(0x1c))?;
    let mut found = -1;
    for k in 0..16u32 {
        if mask & (1 << k) != 0 && same_id(m, session.wrapping_add(0x24 + 6 * k), id)? {
            found = k as i32;
        }
    }
    Ok(found)
}

/// `0x75d30(EDX = peers, EBX = id, bit)`: the first of 15 peers (`0x528`
/// bytes) with `+0xa8` set, `bit` set in `+0xb1` and `id` at `+0xc6`, or -1.
pub fn peer(m: &dyn GuestMemory, peers: u32, id: u32, bit: u32) -> Result<i32, MemFault> {
    for k in 0..15u32 {
        let at = peers.wrapping_add(0x528 * k);
        if m.u32(at.wrapping_add(0xa8))? == 0 {
            continue;
        }
        if m.u8(at.wrapping_add(0xb1))? & ((1u32 << (bit & 31)) as u8) == 0 {
            continue;
        }
        if same_id(m, id, at.wrapping_add(0xc6))? {
            return Ok(k as i32);
        }
    }
    Ok(-1)
}

/// Whether the phase runs (step 1).
pub fn shown(m: &dyn GuestMemory) -> Result<bool, MemFault> {
    Ok(m.u8(SHOW)? != 0 && m.u8(HELD)? == 0)
}

/// Step 3 and 4.
pub fn teams_and_players(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    for t in 0..16u32 {
        if team_present(m, t as i32)? {
            let row = TEAM_ROWS + TEAM_ROW * t;
            if m.u8(row)? == 0 {
                m.set_u8(row, 1)?;
            }
            if m.u8(TEAMS_MARKED)? == 0 {
                m.set_u8(TEAMS_MARKED, 1)?;
            }
        }
    }
    for p in 0..16u32 {
        let Some(datum) = player(m, p)? else { continue };
        let row = PLAYER_ROWS + PLAYER_ROW * p;
        let data = m.bytes(datum.wrapping_add(0x44), 0x90)?;
        m.write(row + 0xf, &data)?;
        m.set_u8(row, 0xff)?;
        if m.u8(TEAMS_MARKED)? != 0 {
            let team = i32::from(m.u8(row + 0x8b)? as i8);
            if team != -1 {
                let at = TEAM_ROWS.wrapping_add((team as u32).wrapping_mul(TEAM_ROW));
                if m.u8(at)? == 0 {
                    m.set_u8(at, 1)?;
                    m.set_u16(at.wrapping_add(2), 0)?;
                    m.set_u8(at.wrapping_add(1), 0xff)?;
                }
            }
        }
        let word = PLAYER_WORDS + PLAYER_WORD * p;
        let w = m.u16(word)?;
        m.set_u16(word, (w & 0x8001) | 1)?;
    }
    Ok(())
}

/// Step 5 after the standings call: the standings at `s`.
pub fn standings(m: &mut dyn GuestMemory, s: u32) -> Result<(), MemFault> {
    let teams = i32::from(m.u16(s.wrapping_add(0x6a))? as i16);
    for i in 0..teams.max(0) as u32 {
        let rank = i32::from(m.u8(s.wrapping_add(0x60 + i))? as i8);
        let team = i32::from(m.u16(s.wrapping_add(0x40 + 2 * i))? as i16);
        let row = TEAM_ROWS.wrapping_add((team as u32).wrapping_mul(TEAM_ROW));
        m.set_u8(row.wrapping_add(1), (rank / 2) as u8)?;
        let score = team_score(m, team)?;
        m.set_u16(
            row.wrapping_add(2),
            if score >= 0 { score as u16 } else { 0 },
        )?;
    }
    let players = i32::from(m.u16(s.wrapping_add(0x68))? as i16);
    for i in 0..players.max(0) as u32 {
        let rank = i32::from(m.u8(s.wrapping_add(0x50 + i))? as i8);
        let handle = m.u32(s.wrapping_add(4 * i))? & 0xffff;
        m.set_u8(
            PLAYER_RANKS.wrapping_add(handle * PLAYER_ROW),
            (rank / 2) as u8,
        )?;
    }
    Ok(())
}

/// Step 7.
pub fn links(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    for k in 0..16 {
        let at = machine(BLOCK, k);
        if m.u8(at.wrapping_add(6))? == 0 {
            continue;
        }
        if same_id(m, LOCAL_ID, at)? {
            m.set_u8(at.wrapping_add(8), 1)?;
            m.set_u8(at.wrapping_add(7), 1)?;
            continue;
        }
        let session = m.u32(SESSION)?;
        m.set_u8(at.wrapping_add(8), 0)?;
        let peers = m.u32(session.wrapping_add(8))?;
        let mut linked = false;
        if peers != 0 && session_machine(m, session, at)? != -1 {
            let k = peer(m, peers, at, 3)?;
            if k != -1 {
                linked = m.u32(
                    (k as u32)
                        .wrapping_mul(0x528)
                        .wrapping_add(peers)
                        .wrapping_add(0xa8),
                )? == 7;
            }
        }
        m.set_u8(at.wrapping_add(7), u8::from(linked))?;
    }
    Ok(())
}

/// The phase in the driver. `reserve` is the stack the driver keeps below
/// its entry.
pub async fn run(cx: &Cx, reserve: u32, _record: u32) -> Result<(), EntryError> {
    if !cx.read(|m| shown(m))? {
        return Ok(());
    }
    if cx.read(|m| m.u8(OPENED))? == 0 {
        let k = cx.write(|m| -> Result<i32, MemFault> {
            let k = first_open(m, BLOCK)?;
            m.set_u8(OPENED, 1)?;
            Ok(k)
        })?;
        let now = cx
            .call(
                GuestCall::new(TIME)
                    .reserve(reserve.wrapping_add(OPEN_DEPTH))
                    .args([0]),
            )
            .await?
            .eax;
        cx.write(|m| -> Result<(), MemFault> {
            m.set_u32(OPENED_AT, now)?;
            if k != -1 {
                m.set_u8(machine(BLOCK, k as u32).wrapping_add(9), 1)?;
            }
            Ok(())
        })?;
    }
    cx.write(|m| teams_and_players(m))?;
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
        cx.write(|m| standings(m, s))?;
    }
    cx.write(|m| -> Result<(), MemFault> {
        machines(m, BLOCK)?;
        links(m)
    })?;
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
    const PEERS: u32 = 0x0065_0000;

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
        g.map(PG, 0x100).map(SESS, 0x100).map(PEERS, 0x528 * 15);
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
        let m2 = BLOCK + MACHINES + 2 * MACHINE;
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
        // Step 4 writes 0xff to the row's byte 0, which is also the player's
        // machine row (`block + 0x385`): step 6 then overwrites it. Players
        // 0 and 3 find no row and take the first two free ones.
        assert_eq!(g.u8(PLAYER_ROWS).unwrap(), 0);
        assert_eq!(g.u8(PLAYER_ROWS + 0xa4 * 3).unwrap(), 1);
        assert_eq!(g.u8(PLAYER_ROWS + 0xf).unwrap(), 0xa0);
        assert_eq!(
            g.u8(PLAYER_ROWS + 0xa4 * 3 + 0x8b).unwrap(),
            0,
            "player 3's team byte"
        );
        assert_eq!(g.u8(PLAYER_ROWS + 0xa4).unwrap(), 0, "player 1 is not live");
        assert_eq!(g.u16(PLAYER_WORDS + PLAYER_WORD * 3).unwrap(), 0x8001);
        assert_eq!(g.u16(PLAYER_WORDS).unwrap(), 1);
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
        let r5 = BLOCK + MACHINES + 5 * MACHINE;
        g.put_u16(r5, 0x1000).put_u8(r5 + 6, 1);
        let r9 = BLOCK + MACHINES + 9 * MACHINE;
        g.put_u16(r9, 0x7777).put_u8(r9 + 6, 1).put_u8(r9 + 10, 3);
        // Player rows are used.
        for p in [0u32, 3] {
            g.put_u8(BLOCK + 0x384 + 0xa4 * p, 1);
        }
        machines(&mut g, BLOCK).unwrap();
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
                g.u16(BLOCK + MACHINES).unwrap(),
                g.u8(BLOCK + MACHINES + 6).unwrap()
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
        let row = |k: u32| BLOCK + MACHINES + k * MACHINE;
        g.put_u16(LOCAL_ID, 0x42);
        for (k, id) in [(0u32, 0x42u16), (1, 0x43), (2, 0x44)] {
            g.put_u16(row(k), id).put_u8(row(k) + 6, 1);
        }
        // The session knows 0x43 and 0x44; peer 4 has 0x43 in state 7,
        // peer 6 has 0x44 in state 2.
        g.put_u32(SESS + 8, PEERS).put_u32(SESS + 0x1c, 0b11);
        g.put_u16(SESS + 0x24, 0x43).put_u16(SESS + 0x2a, 0x44);
        for (k, id, state) in [(4u32, 0x43u16, 7u32), (6, 0x44, 2)] {
            let p = PEERS + 0x528 * k;
            g.put_u32(p + 0xa8, state)
                .put_u8(p + 0xb1, 8)
                .put_u16(p + 0xc6, id);
        }
        links(&mut g).unwrap();
        let state = |g: &FakeGuest, k: u32| (g.u8(row(k) + 7).unwrap(), g.u8(row(k) + 8).unwrap());
        assert_eq!(state(&g, 0), (1, 1));
        assert_eq!(state(&g, 1), (1, 0));
        assert_eq!(state(&g, 2), (0, 0));
    }

    #[test]
    fn the_session_lookup_keeps_the_last_match() {
        let mut g = guest();
        g.put_u32(SESS + 0x1c, 0x8001)
            .put_u16(SESS + 0x24, 0x43)
            .put_u16(SESS + 0x24 + 6 * 15, 0x43);
        g.put_u16(0x0064_8800, 0x43);
        assert_eq!(session_machine(&g, SESS, 0x0064_8800).unwrap(), 15);
        g.put_u32(SESS + 0x1c, 0);
        assert_eq!(session_machine(&g, SESS, 0x0064_8800).unwrap(), -1);
    }
}
