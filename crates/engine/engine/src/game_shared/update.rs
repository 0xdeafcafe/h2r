//! The engine update `0x15c150` (row 6, `game_engine`), in retail's order:
//!
//! | Step | Retail | Here |
//! |---|---|---|
//! | 1 | no engine in the table at `G+0xc14`: return | |
//! | 2 | the time limit `0x15be20`, the announcer queue `0x23f000` | [`timers::time_limit`], [`timers::announcer`] |
//! | 3 | the weapon and item timers `0x159ac0`, the netgame equipment `0x15ae70(G+0x7dc)` | [`PENDING_WEAPON_TIMERS`], [`netgame_equipment`] on [`netgame::STATE`] |
//! | 4 | the talk counters `0x162de0`; on a host the lights `0x19cd10` | [`voice::talk_counters`], [`PENDING_PLAYER_FLAGS`] |
//! | 5 | each player (`0x19f240`): an inactive one's unit float `+0xf0` cleared (`0x15eb20`); the trait step `0x15b270`, the per-player update `0x15bb20`, the view counter `0x161f30`, the engine's `+0x3c`, the counters `0x162a30` | [`step_player`] |
//! | 6 | `G+0xc0c` and `G+0xc10` bit 0 follow more than eight players; with teams, each team in play (`0x161e10`) is announced (`0x15ba90`) | |
//! | 7 | the engine's `+0x48` tick | the virtual |
//! | 8 | on a host: the speeds `0x15c000`, `0x15ba20`, `0x23f6e0` | [`timers::speeds`] |
//! | 9 | `0x15ebd0`, the entity refresh `0x15ece0`, the flags `0x15ed60` | |
//! | 10 | the idle counter `G+0xfa`; each local user's fade `G+0xe4+4*user` | [`fade_locals`] |

use std::sync::OnceLock;

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::{GuestMemory, MemFault};

use super::players::{self, Iter, Skip, following_user, takes_part, team_present};
use super::{BEGAN, ENGINE, GAME, INDEX, ONE, R, Rt, SCRIPT_INDEX, STATE, TIME, USERS, fistp, netgame, player_step, timers, voice};

/// `0x159ac0`: the weapon and item timers.
pub const PENDING_WEAPON_TIMERS: u32 = 0x0015_9ac0;
/// `0x15ae70 (stack: the state array)`: the netgame equipment update.
pub const PENDING_NETGAME: u32 = 0x0015_ae70;
/// `0x19cd10`: the players' lights and flags.
pub const PENDING_PLAYER_FLAGS: u32 = 0x0019_cd10;
/// `0x15ba20`: the round's last-player test.
pub const PENDING_LAST_PLAYER: u32 = 0x0015_ba20;

/// A host which deploys opponents in waves can opt out of the automatic
/// forfeit. Retail's 0x158d20 compares the original field with the current
/// one, so removing the last opponent after a contested round ends it
/// even with unlimited time, score and lives. Check the live session each
/// tick. Explicit ends, scoring, the clock and standings stay independent.
type KeepRound = dyn Fn(&dyn GuestMemory) -> bool + Send + Sync;
static KEEP_ROUND: OnceLock<Box<KeepRound>> = OnceLock::new();

/// Register the host's last-player exception once at game boot.
pub fn keep_round_open_when(test: impl Fn(&dyn GuestMemory) -> bool + Send + Sync + 'static) -> bool {
    KEEP_ROUND.set(Box::new(test)).is_ok()
}

/// `0x23f6e0`: the standings refresh.
pub const PENDING_STANDINGS: u32 = 0x0023_f6e0;
/// `0x15ebd0`: the local users' announcer refresh.
pub const PENDING_LOCAL_ANNOUNCE: u32 = 0x0015_ebd0;
/// `0x15ed60`: the players' state flags.
pub const PENDING_STATE_FLAGS: u32 = 0x0015_ed60;

/// The constants of the local fade: `[0x43ff08]` and `[0x45dbd4]`.
const FADE_START: u32 = 0x0043_ff08;
const FADE_STEP: u32 = 0x0045_dbd4;

/// Row 6's body, as the driver runs a `Port` row ([`crate::tick_phases::run`]).
pub async fn run(cx: &Cx, reserve: u32) -> Result<(), EntryError> {
    update(Rt { cx, reserve }).await
}

/// `0x15c150`.
pub async fn update(rt: Rt<'_>) -> R<()> {
    let cx = rt.cx;
    let m = rt.mem();
    if m.engine_object()? == 0 {
        return Ok(());
    }
    let g = m.game()?;
    let index = m.u32(g.wrapping_add(INDEX))?;
    // No fallback to a retail engine's rules: a record the rules host did not
    // move onto the script index is a gap, named here.
    assert!(
        index == SCRIPT_INDEX,
        "row 6 game_engine: engine index {index} is a retail engine; every multiplayer record plays on the script index {SCRIPT_INDEX} (rules::record::move_onto_script_index)"
    );
    timers::time_limit(rt).await?;
    timers::announcer(rt).await?;
    cx.call(rt.call(PENDING_WEAPON_TIMERS)).await?;
    netgame_equipment(rt).await?;
    voice::talk_counters(rt).await?;
    if m.mode()? != 4 {
        cx.call(rt.call(PENDING_PLAYER_FLAGS)).await?;
    }
    let mut count = 0i32;
    let mut it = cx.read(|mm| Iter::new(mm))?;
    while cx.read(|mm| it.next(mm, Skip::Leaving))? {
        count += 1;
        step_player(rt, it.handle).await?;
    }
    let g = m.game()?;
    m.set_u32(g.wrapping_add(0xc0c), u32::from(count > 8))?;
    if count > 8 {
        let flags = m.u16(g.wrapping_add(0xc10))?;
        m.set_u16(g.wrapping_add(0xc10), flags | 1)?;
    } else {
        let flags = m.u8(g.wrapping_add(0xc10))?;
        m.set_u8(g.wrapping_add(0xc10), flags & 0xfe)?;
    }
    if m.engine_object()? != 0 {
        let e = m.engine_globals()?;
        if m.u8(e.wrapping_add(0x184))? & 1 != 0 {
            for team in 0..8 {
                if cx.read(|mm| team_present(mm, team))? {
                    cx.write(|mm| player_step::team_announcement(mm, team as u32))?;
                }
            }
        }
    }
    rt.vcall(0x48, &[]).await?;
    if m.mode()? != 4 {
        timers::speeds(rt).await?;
        if !KEEP_ROUND.get().is_some_and(|test| cx.read(|m| test(m))) {
            cx.call(rt.call(PENDING_LAST_PLAYER)).await?;
        }
        cx.call(rt.call(PENDING_STANDINGS)).await?;
    }
    cx.call(rt.call(PENDING_LOCAL_ANNOUNCE)).await?;
    cx.write(|mm| timers::player_entities(mm))?;
    cx.call(rt.call(PENDING_STATE_FLAGS)).await?;
    cx.write(|mm| fade_locals(mm))?;
    Ok(())
}

/// `0x15c184..0x15c189`: the netgame equipment update `0x15ae70` on the
/// state array, retail's `G+0x7dc` now [`netgame::STATE`]
/// (docs/engine/engine/netgame-equipment.md). A map with more entries
/// than [`netgame::LIMITS`] holds has no state for the rest; its update is
/// skipped and named once, never run past the array.
async fn netgame_equipment(rt: Rt<'_>) -> R<()> {
    let cx = rt.cx;
    let (state, overfull) = cx.read(|m| -> Result<_, MemFault> {
        Ok((netgame::state_array(m)?, netgame::overfull(m, netgame::LIMITS)?))
    })?;
    if let Some(count) = overfull {
        logging::error_once!(
            target: "netgame",
            "netgame equipment: the map has {count} entries and the engine holds {}; no item or vehicle spawns",
            netgame::LIMITS.netgame_equipment
        );
        return Ok(());
    }
    let Some(state) = state else { return Ok(()) };
    cx.call(rt.call(PENDING_NETGAME).args([state])).await?;
    Ok(())
}

/// One player's steps (`0x15c1d0..0x15c24c`), `handle` the player.
async fn step_player(rt: Rt<'_>, handle: u32) -> R<()> {
    let cx = rt.cx;
    let m = rt.mem();
    if !cx.read(|mm| players::active(mm, handle))? {
        let unit = m.u32(m.player(handle)?.wrapping_add(0x2c))?;
        if unit != u32::MAX {
            let o = m.object(unit)?;
            m.set_f32(o.wrapping_add(0xf0), 0.0)?;
        }
    }
    trait_step(rt, handle).await?;
    cx.write(|mm| player_step::player_update(mm, handle))?;
    cx.write(|mm| timers::view_counter(mm, handle))?;
    rt.vcall(0x3c, &[handle]).await?;
    cx.write(|mm| timers::counters(mm, handle))?;
    Ok(())
}

/// `0x15b270 (esi: player)`: with an engine, when the engine's trait query
/// (virtual `+0x8c`, `(player, 1)`) answers yes for a player with a unit, the
/// player's stat slot 0 is raised to `round(rate * [0x45dbbc])`.
pub async fn trait_step(rt: Rt<'_>, handle: u32) -> R<()> {
    let cx = rt.cx;
    let m = rt.mem();
    if m.engine_object()? == 0 {
        return Ok(());
    }
    let answer = rt.vcall(0x8c, &[handle, 1]).await?.eax;
    if answer & 0xff == 0 {
        return Ok(());
    }
    if m.u32(m.player(handle)?.wrapping_add(0x2c))? == u32::MAX {
        return Ok(());
    }
    let rate = m.rate()?;
    let k = f32::from_bits(m.u32(0x0045_dbbc)?);
    let value = fistp(rate as f32 * k);
    cx.write(|mm| players::slot_raise(mm, handle, 0, value as u16))?;
    Ok(())
}

/// The last block of the update (`0x15c309..0x15c541`): the idle counter
/// `G+0xfa` (zero while the game is on its first round state with the round
/// begun or on a client, else one up), and for each local user's player the
/// fade `G+0xe4+4*user`: it fills by `1 / rate` a tick while the player
/// has been out for more than four seconds, or has no unit and may not
/// spawn, and drains by `[0x45dbd4] / rate` once the round is under way and
/// the player is waiting to spawn, both held to `[0, 1]`.
pub fn fade_locals(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let g = m.u32(GAME)?;
    let index = m.u32(g.wrapping_add(INDEX))?;
    let engine = m.u32(super::ENGINES.wrapping_add(index.wrapping_mul(4)))?;
    let e = m.u32(ENGINE)?;
    let counter = g.wrapping_add(0xfa);
    if engine != 0 && m.u16(g.wrapping_add(super::ROUND_STATE))? == 1 && (m.u8(e.wrapping_add(0xc))? == 4 || m.u32(g.wrapping_add(STATE))? == 1) {
        m.set_u16(counter, 0)?;
    } else {
        let n = m.u16(counter)?;
        m.set_u16(counter, n.wrapping_add(1))?;
    }
    let mut user = players::first_user(m)?;
    if user == -1 {
        return Ok(());
    }
    let one = f32::from_bits(m.u32(ONE)?);
    let held = |v: f32| if one > v { v } else { one };
    while user != -1 {
        let handle = m.u32(m.u32(USERS)?.wrapping_add(0xc).wrapping_add(4 * user as u32))?;
        if handle != u32::MAX {
            let array = m.u32(super::PLAYERS)?;
            let data = m.u32(array.wrapping_add(0x44))?;
            let ctr = i32::from(m.u16(counter)? as i16);
            let p = (handle & 0xffff).wrapping_mul(super::PLAYER).wrapping_add(data);
            let t = m.u32(TIME)?;
            let rate = i32::from(m.u16(t.wrapping_add(2))? as i16);
            let at = g.wrapping_add(0xe4).wrapping_add(4 * user as u32);
            let mut stored = false;
            if ctr > rate.wrapping_mul(4) {
                let v = one / rate as f32 + f32::from_bits(m.u32(at)?);
                m.set_u32(at, held(v).to_bits())?;
                stored = true;
            } else {
                let unit = m.u32(p.wrapping_add(0x2c))?;
                if unit == u32::MAX && (m.u32(p.wrapping_add(0x170))? as i32) <= 0 && takes_part(m, handle)? {
                    let t = m.u32(TIME)?;
                    let rate = i32::from(m.u16(t.wrapping_add(2))? as i16);
                    let v = one / rate as f32 + f32::from_bits(m.u32(at)?);
                    m.set_u32(at, held(v).to_bits())?;
                    stored = true;
                }
            }
            if !stored {
                let bit = m.u8(g.wrapping_add(0xf4))? & (1u8 << user) != 0;
                let mut proceed = true;
                if bit || m.u32(p.wrapping_add(0x2c))? == u32::MAX {
                    if m.u32(p.wrapping_add(0x2c))? != u32::MAX || takes_part(m, handle)? {
                        proceed = false;
                    } else {
                        let t = m.u32(TIME)?;
                        let since = (m.u32(t.wrapping_add(8))? as i32).wrapping_sub(m.u32(g.wrapping_add(BEGAN))? as i32).max(0);
                        let rate = i32::from(m.u16(t.wrapping_add(2))? as i16);
                        if since <= rate {
                            proceed = false;
                        }
                    }
                }
                if proceed {
                    let t = m.u32(TIME)?;
                    let rate = i32::from(m.u16(t.wrapping_add(2))? as i16);
                    let limit = fistp(rate as f32 * f32::from_bits(m.u32(FADE_START)?));
                    if (m.u32(t.wrapping_add(8))? as i32) > limit {
                        let rate = i32::from(m.u16(m.u32(TIME)?.wrapping_add(2))? as i16);
                        let drain = f32::from_bits(m.u32(FADE_STEP)?) / rate as f32;
                        let mut v = f32::from_bits(m.u32(at)?) - drain;
                        if 0.0 > v {
                            v = 0.0;
                        }
                        m.set_u32(at, v.to_bits())?;
                    }
                }
            }
        }
        user = following_user(m, user)?;
    }
    Ok(())
}
