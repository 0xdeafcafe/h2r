//! Row 22's seam, `0x226050` (`game_save_policy`): the engine's side of the
//! checkpoint policy. The policy is `sim_game::save_policy::State`
//! (docs/engine/sim-world/sim-world.md, "Store slots"): a save request
//! (`0x4701ec`) waits until the game has been safe for three checks, one
//! every `[0x45e1f4]` seconds; a request of 3 or more saves at once; a
//! request lapses after `[0x45dc18]` seconds. The row's steps are
//! `sim_game::rows::save_*`.
//!
//! This module is the retail layout: [`read`] and [`scatter`] move the
//! request's words and the tick of the last save (the save module's cell,
//! `[[0x51ebf8]]`), and [`env`] is what the row reads from the clock, the
//! constants and the guest's flags. The seams of the row's body are the
//! other subsystems' work, its callees ([`super::rows`]): the AI's
//! `0x1ca2d0` and three subsystems' safety queries, each told `0x4701fc`,
//! which they write (of the eight, `queries` answers four over the objects
//! and players, and the effects' `0x1778d0` is `sim_effects::safety`, told
//! nothing); and the save module (`0x12b790`, retail's checkpoint,
//! until the hash and save cutover). The shield top-up of every player's
//! unit (`0x2262d0`) is [`top_up`], a write into the players' and objects'
//! memory made in the call's frame until the objects are the World's.

use std::sync::Mutex;

use guest_layout::datum::DatumArray;
use guest_layout::memory::{GuestMemory, MemFault};
use sim_game::GameState;
use sim_game::inputs::Save;
use sim_game::save_policy::{Inputs, State};

/// Queue the same revert as the script builtin `game_revert` (0x2a9a10).
/// The game loop picks the slot and restores the simulation. A request
/// alone does not imply a successful restore.
pub fn request_revert(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    for addr in [0x0054_7f6f, 0x0054_7f75, 0x0054_7f74] {
        m.set_u8(addr, 1)?;
    }
    Ok(())
}

/// The row's guest entry.
pub const ENTRY: u32 = 0x0022_6050;
/// The checkpoint itself (the save module: sounds, UI, the save write).
pub const SAVE: u32 = 0x0012_b790;
/// The AI's actor that blocks a save.
pub const AI_BLOCKER: u32 = 0x001c_a2d0;
/// The safety queries, in call order: objects, projectiles, effects,
/// units, players, players, and the two after the players' byte.
pub const QUERIES: [u32; 8] = [0x000f_a9a0, 0x0010_ca00, 0x0017_78d0, 0x000c_c170, 0x0014_df40, 0x0014_deb0, 0x000f_7a60, 0x000f_7ca0];
/// The effects query's place in [`QUERIES`]: `sim_effects::safety`, not a
/// guest call.
pub const EFFECTS_QUERY: usize = 2;
pub const WORLD: u32 = 0x0051_0c50;
pub const TIME: u32 = guest_layout::points::GAME_TIME.base;
pub const ENGINE: u32 = super::engine::ENGINE;
pub const KIND: u32 = 0x0047_01ec;
pub const WAIT: u32 = 0x0047_01f0;
pub const SINCE: u32 = 0x0047_01f4;
pub const SAFE: u32 = 0x0047_01f8;
/// The safety test's out word.
pub const BLOCKER: u32 = 0x0047_01fc;
/// The pointer to the last save's tick.
pub const LAST_SAVE: u32 = 0x0051_ebf8;
/// Seconds between safety checks.
pub const CHECK_SECONDS: u32 = 0x0045_e1f4;
/// Seconds before a request lapses.
pub const LAPSE_SECONDS: u32 = 0x0045_dc18;
/// Seconds a save must be apart.
pub const APART_SECONDS: u32 = 0x0045_dc00;
/// The AI's actor rows.
pub const ACTORS: u32 = 0x004f_55f0;
pub const PLAYERS: u32 = super::engine::PLAYERS_ARRAY;
pub const PLAYER_GLOBALS: u32 = 0x004e_8c20;
pub const OBJECTS: u32 = 0x004e_0300;
/// `E+0x1121`: the game is over.
const OVER: u32 = 0x1121;
/// The stack below the driver's reserve at the calls from the body: its
/// return slot, `sub esp, 8` and `edi`, `ebx`, `esi`.
pub const FRAME: u32 = 4 + 8 + 12;
/// At `0x226190`'s calls: the body's frame, the call's return slot and `ebx`.
pub const SAFETY_FRAME: u32 = FRAME + 4 + 4;

/// The save module's cell: the tick of the last save, `-1` for none. A null
/// pointer is no save module.
fn cell(m: &dyn GuestMemory) -> Option<u32> {
    let at = m.u32(LAST_SAVE).ok().filter(|&at| at != 0)?;
    m.u32(at).ok()
}

/// The request's words from the guest. The last save's tick is the save
/// module's cell; with none readable, the stored one stands.
pub fn read(m: &dyn GuestMemory, stored: &State) -> Result<State, MemFault> {
    Ok(State {
        kind: m.i32(KIND)?,
        wait: m.i32(WAIT)?,
        since: m.i32(SINCE)?,
        safe: m.u16(SAFE)?,
        blocker: m.u32(BLOCKER)?,
        last_save: cell(m).unwrap_or(stored.last_save),
    })
}

/// The request's words to the guest, and the tick of the last save to the
/// save module's cell when there is one and a save has been made.
pub fn scatter(m: &mut dyn GuestMemory, s: &State) -> Result<(), MemFault> {
    m.set_i32(KIND, s.kind)?;
    m.set_i32(WAIT, s.wait)?;
    m.set_i32(SINCE, s.since)?;
    m.set_u16(SAFE, s.safe)?;
    m.set_u32(BLOCKER, s.blocker)?;
    if s.last_save != u32::MAX {
        if let Some(at) = m.u32(LAST_SAVE).ok().filter(|&at| at != 0) {
            m.set_u32(at, s.last_save)?;
        }
    }
    Ok(())
}

/// The clock and the constants the policy reads.
fn clock(m: &dyn GuestMemory) -> Result<Inputs, MemFault> {
    let t = m.u32(TIME)?;
    Ok(Inputs {
        now: m.i32(t.wrapping_add(8))?,
        rate: m.u16(t.wrapping_add(2))? as i16,
        tick_length: m.f32(t.wrapping_add(4))?,
        check_seconds: m.f32(CHECK_SECONDS)?,
        lapse_seconds: m.f32(LAPSE_SECONDS)?,
        apart_seconds: m.f32(APART_SECONDS)?,
    })
}

/// What the row reads: the clock, the constants, the loading and game-over
/// flags and the players' byte. A fault is no inputs.
pub fn env(m: &dyn GuestMemory) -> Result<Save, MemFault> {
    let world = m.u32(WORLD)?;
    let loading = world != 0 && m.u8(world.wrapping_add(5))? != 0;
    let e = m.u32(ENGINE)?;
    Ok(Save {
        loading,
        over: m.u8(e.wrapping_add(OVER))? != 0,
        players_blocked: m.u8(m.u32(PLAYER_GLOBALS)?.wrapping_add(5))? != 0,
        clock: clock(m)?,
        cell: cell(m),
    })
}

/// The request and its inputs into the store. A game that is not there
/// leaves the record as it was and the inputs none, so row 22 does nothing.
pub fn import(m: &dyn GuestMemory, g: &Mutex<GameState>) -> Result<(), MemFault> {
    let stored = sim_game::lock(g).save_policy;
    let state = read(m, &stored).ok();
    let env = env(m).ok();
    let mut g = sim_game::lock(g);
    if let Some(state) = state {
        g.save_policy = state;
    }
    g.inputs.save = env;
    Ok(())
}

/// `0x2262d0`: every live player's unit, biped or vehicle, is topped up to
/// full shields. A write into the players' and objects' memory.
pub fn top_up(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let one = m.f32(0x0045_dbc0)?;
    let objects = m.u32(OBJECTS)?;
    let mut i = 0i32;
    loop {
        let players = DatumArray::at(m.u32(PLAYERS)?);
        let Some(at) = players.next_index(m, i)? else {
            return Ok(());
        };
        let players = DatumArray::at(m.u32(PLAYERS)?);
        let size = m.i32(players.addr.wrapping_add(0x24))?;
        let player = (size.wrapping_mul(at) as u32).wrapping_add(m.u32(players.addr.wrapping_add(0x44))?);
        if player == 0 {
            return Ok(());
        }
        i = at.wrapping_add(1);
        if i < 0 {
            return Ok(());
        }
        let unit = m.u32(player.wrapping_add(0x2c))?;
        if unit == u32::MAX {
            continue;
        }
        let index = (unit & 0xffff) as i32;
        if index >= m.i32(objects.wrapping_add(0x38))? {
            continue;
        }
        let size = m.i32(objects.wrapping_add(0x24))?;
        let header = (size.wrapping_mul(index) as u32).wrapping_add(m.u32(objects.wrapping_add(0x44))?);
        let salt = m.u16(header)?;
        if salt == 0 || i32::from(salt as i16) != (unit as i32) >> 16 {
            continue;
        }
        if (1u32 << (m.u8(header.wrapping_add(3))? & 31)) & 3 == 0 {
            continue;
        }
        let object = m.u32(header.wrapping_add(8))?;
        if object == 0 {
            continue;
        }
        if one > m.f32(object.wrapping_add(0xec))? {
            m.set_f32(object.wrapping_add(0xec), one)?;
            m.set_u16(object.wrapping_add(0x106), 0)?;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const T: u32 = 0x0064_0000;
    const E: u32 = 0x0064_1000;
    const W: u32 = 0x0064_2000;
    const LAST: u32 = 0x0064_3000;

    /// A game at 30 Hz, tick 1000, the request `kind`, a save module whose
    /// cell holds no save, no players, and the constants of retail.
    pub(crate) fn guest(kind: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(0x0047_0000, 0x1000).map(0x0045_d000, 0x2000).map(E, 0x2000);
        g.map(T, 0x100).map(W, 0x100).map(LAST, 4);
        g.put_u32(WORLD, 0).put_u32(TIME, T).put_u32(ENGINE, E).put_u32(LAST_SAVE, LAST);
        g.put_u16(T + 2, 30).put_f32(T + 4, 1.0 / 30.0).put_u32(T + 8, 1000);
        g.put_f32(CHECK_SECONDS, 0.5).put_f32(LAPSE_SECONDS, 10.0).put_f32(APART_SECONDS, 5.0);
        g.put_f32(0x0045_dbc0, 1.0);
        g.put_u32(LAST, u32::MAX).put_u32(KIND, kind).put_u32(SINCE, 1000);
        g.map(PLAYER_GLOBALS, 4).put_u32(PLAYER_GLOBALS, W);
        // No players.
        g.map(0x0064_4000, 0x100).put_u32(PLAYERS, 0x0064_4000).put_u32(OBJECTS, 0x0064_4000);
        g
    }

    #[test]
    fn the_words_read_and_scatter_round_trip() {
        let mut g = guest(2);
        g.put_u32(WAIT, 7).put_u32(SINCE, 900).put_u16(SAFE, 1).put_u32(BLOCKER, 33);
        let s = read(&g, &State::default()).unwrap();
        assert_eq!((s.kind, s.wait, s.since, s.safe, s.blocker, s.last_save), (2, 7, 900, 1, 33, u32::MAX));
        let mut h = guest(0);
        scatter(&mut h, &s).unwrap();
        assert_eq!(read(&h, &State::default()).unwrap(), s);
    }

    #[test]
    fn a_save_stamps_the_modules_cell_and_none_leaves_it() {
        let mut g = guest(0);
        let mut s = State::default();
        scatter(&mut g, &s).unwrap();
        assert_eq!(g.u32(LAST).unwrap(), u32::MAX, "never saved: the cell is not written");
        s.last_save = 1000;
        scatter(&mut g, &s).unwrap();
        assert_eq!(g.u32(LAST).unwrap(), 1000);
        assert_eq!(read(&g, &State::default()).unwrap().last_save, 1000);
        g.put_u32(LAST_SAVE, 0);
        assert_eq!(read(&g, &s).unwrap().last_save, 1000, "no module: the stored one stands");
        scatter(&mut g, &s).unwrap();
    }

    #[test]
    fn the_inputs_are_the_clock_the_constants_and_the_flags() {
        let mut g = guest(1);
        g.put_u32(WORLD, W).put_u8(W + 5, 1).put_u8(E + OVER, 1);
        let e = env(&g).unwrap();
        // The players' globals share the world's page here, so its `+5` is set too.
        assert!(e.loading && e.over && e.players_blocked);
        assert_eq!((e.clock.now, e.clock.rate, e.clock.check_seconds, e.clock.lapse_seconds, e.clock.apart_seconds), (1000, 30, 0.5, 10.0, 5.0));
        assert_eq!(e.cell, Some(u32::MAX));
    }

    #[test]
    fn a_game_that_is_not_there_is_no_inputs() {
        let shared = Mutex::new(GameState::default());
        sim_game::lock(&shared).inputs.save = Some(Save::default());
        import(&FakeGuest::new(), &shared).unwrap();
        assert!(sim_game::lock(&shared).inputs.save.is_none());
        import(&guest(1), &shared).unwrap();
        assert_eq!(sim_game::lock(&shared).save_policy.kind, 1);
        assert!(sim_game::lock(&shared).inputs.save.is_some());
    }

    #[test]
    fn the_top_up_fills_a_live_units_shields() {
        let mut g = guest(3);
        const PL: u32 = 0x0064_6000;
        const OB: u32 = 0x0064_7000;
        const UNIT: u32 = 0x0064_8000;
        g.map(PL, 0x1000).map(OB, 0x1000).map(UNIT, 0x200);
        g.put_u32(PLAYERS, PL).put_u32(PL + 0x24, 0x40).put_u32(PL + 0x38, 1).put_u32(PL + 0x44, PL + 0x100);
        g.put_u32(PL + 0x48, PL + 0x80).put_u32(PL + 0x80, 1).put_u32(PL + 0x100 + 0x2c, 0x8003_0002);
        g.put_u32(OBJECTS, OB).put_u32(OB + 0x38, 4).put_u32(OB + 0x24, 0xc).put_u32(OB + 0x44, OB + 0x100);
        g.put_u16(OB + 0x100 + 0x18, 0x8003).put_u8(OB + 0x100 + 0x18 + 3, 1).put_u32(OB + 0x100 + 0x18 + 8, UNIT);
        g.put_f32(UNIT + 0xec, 0.25).put_u16(UNIT + 0x106, 9);
        top_up(&mut g).unwrap();
        assert_eq!((g.f32(UNIT + 0xec).unwrap(), g.u16(UNIT + 0x106).unwrap()), (1.0, 0));
    }
}
