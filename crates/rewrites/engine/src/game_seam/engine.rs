//! The game engine's seam (docs/rewrites/sim-world/sim-world.md, "Store slots"): the
//! words of the game globals `G` (`[0x4e9ae8]`) that `sim_game::engine::State`
//! holds, and the inputs rows 7, 17 and 22 read from the engine globals `E`
//! (`[0x4e6948]`), the engine table and the game time
//! (`sim_game::engine::Env`).
//!
//! | `G+` | Field | `G+` | Field |
//! |---|---|---|---|
//! | `0` | `flags` | `0x6c` | `state` (i16) |
//! | `0xe` | `teams` | `0x6e` | `round` (i16) |
//! | `0x24` | `object` | `0x70` | `played` |
//! | `0x2c + 4 * p` | `units` | `0x4c8 + 18 * t` | `scores` (i16) |
//! | `0xc00` | `countdown` | `0xc04` | `next` |
//! | `0xc08` | `ended` (byte) | `0xc14` | `index` |
//!
//! `[0x510ca1]` is `quiet`. The row 6 entry, `0x15c150`, is the engine's
//! update, the lifted shared steps row 6 calls
//! (the Port row in [`crate::game_shared`]); the game's rules are the rules host's,
//! and the row stops by name on a retail engine index
//! ([`SCRIPT_INDEX`]). [`import`] never faults: a part with no game
//! behind it is left as it was and its inputs are none, so a row over it
//! does nothing.

use std::sync::Mutex;

use guest_layout::memory::{GuestMemory, MemFault};
use sim_game::GameState;
use rules::Limits;
use sim_game::engine::{Env, State};

/// The row's guest entry: the engine's update (row 6).
pub const ENTRY: u32 = 0x0015_c150;
/// The engine index every multiplayer game plays on (`rules::SCRIPT_INDEX`,
/// which `crates/extensions/game-rules/src/rules/engine_object.rs` checks this
/// against): its engine object holds none of a retail engine's rules, so
/// row 6 runs no mode.
pub const SCRIPT_INDEX: u32 = 6;
/// The game globals pointer.
pub const GAME: u32 = 0x004e_9ae8;
/// The game engine globals pointer; byte `+0xc` is the machine's mode.
pub const ENGINE: u32 = 0x004e_6948;
/// The game engine table, indexed by `G+0xc14`: no engine, no round.
pub const ENGINES: u32 = 0x0055_e4d0;
/// The results are on screen.
pub const SHOW: u32 = 0x0051_0ca0;
/// They are held.
pub const HELD: u32 = 0x0051_0cb1;
/// The results' sound is held quiet.
pub const QUIET: u32 = 0x0051_0ca1;
/// The players array pointer.
pub const PLAYERS_ARRAY: u32 = 0x004e_8c24;

/// `E+0xc`'s value on a client.
const CLIENT: u8 = 4;
const FLAGS: u32 = 0;
const TEAMS_AT: u32 = 0xe;
const OBJECT: u32 = 0x24;
const UNITS: u32 = 0x2c;
const STATE: u32 = 0x6c;
const ROUND: u32 = 0x6e;
const PLAYED: u32 = 0x70;
const SCORES: u32 = 0x304 + 0x1c4;
const SCORE: u32 = 18;
const COUNTDOWN: u32 = 0xc00;
const NEXT: u32 = 0xc04;
const ENDED: u32 = 0xc08;
const INDEX: u32 = 0xc14;
/// `E+0x184`: bit 0, the game has teams.
const TEAMS_ON: u32 = 0x184;
/// `E+0x1b8`: the seat players are given.
const SEAT: u32 = 0x1b8;
/// The game time: `+2` the rate, `+8` the tick.
const TIME: u32 = guest_layout::points::GAME_TIME.base;
/// The image's multiplier of the rate for the last round's end countdown.
const END_SCALE: u32 = 0x0045_dda8;

/// The words of `G` from the guest.
pub fn read(m: &dyn GuestMemory) -> Result<State, MemFault> {
    let g = m.u32(GAME)?;
    let mut s = State {
        flags: m.u32(g.wrapping_add(FLAGS))?,
        teams: m.u16(g.wrapping_add(TEAMS_AT))?,
        object: m.u32(g.wrapping_add(OBJECT))?,
        state: m.u16(g.wrapping_add(STATE))? as i16,
        round: m.u16(g.wrapping_add(ROUND))? as i16,
        played: m.u32(g.wrapping_add(PLAYED))?,
        countdown: m.u32(g.wrapping_add(COUNTDOWN))?,
        next: m.u32(g.wrapping_add(NEXT))?,
        ended: m.u8(g.wrapping_add(ENDED))?,
        index: m.u32(g.wrapping_add(INDEX))?,
        quiet: m.u8(QUIET)?,
        ..State::default()
    };
    for (p, unit) in s.units.iter_mut().enumerate().take(Limits::RETAIL.players) {
        *unit = m.u32(g.wrapping_add(UNITS + 4 * p as u32))?;
    }
    for (t, score) in s.scores.iter_mut().enumerate().take(Limits::RETAIL.teams) {
        *score = m.u16(g.wrapping_add(SCORES + SCORE * t as u32))? as i16;
    }
    Ok(s)
}

/// The words of `G` back into the guest.
pub fn scatter(m: &mut dyn GuestMemory, s: &State) -> Result<(), MemFault> {
    let g = m.u32(GAME)?;
    m.set_u32(g.wrapping_add(FLAGS), s.flags)?;
    m.set_u16(g.wrapping_add(TEAMS_AT), s.teams)?;
    m.set_u32(g.wrapping_add(OBJECT), s.object)?;
    for (p, unit) in s.units.iter().enumerate() {
        m.set_u32(g.wrapping_add(UNITS + 4 * p as u32), *unit)?;
    }
    m.set_u16(g.wrapping_add(STATE), s.state as u16)?;
    m.set_u16(g.wrapping_add(ROUND), s.round as u16)?;
    m.set_u32(g.wrapping_add(PLAYED), s.played)?;
    for (t, score) in s.scores.iter().enumerate() {
        m.set_u16(g.wrapping_add(SCORES + SCORE * t as u32), *score as u16)?;
    }
    m.set_u32(g.wrapping_add(COUNTDOWN), s.countdown)?;
    m.set_u32(g.wrapping_add(NEXT), s.next)?;
    m.set_u8(g.wrapping_add(ENDED), s.ended)?;
    m.set_u32(g.wrapping_add(INDEX), s.index)?;
    m.set_u8(QUIET, s.quiet)
}

/// What the rows read from `E`, the engine table and the game time. The
/// engine's virtual table and state virtual are read when the engine is
/// there; an unreadable one is 0, and the row that needs it panics naming
/// the engine.
pub fn env(m: &dyn GuestMemory) -> Result<Env, MemFault> {
    let game = m.u32(GAME)?;
    let globals = m.u32(ENGINE)?;
    let index = m.u32(game.wrapping_add(INDEX))?;
    let engine = m.u32(ENGINES.wrapping_add(index.wrapping_mul(4)))?;
    let vtable = if engine != 0 { m.u32(engine).unwrap_or(0) } else { 0 };
    let state_virtual = if vtable != 0 { m.u32(vtable.wrapping_add(sim_game::rounds::STATE_VIRTUAL)).unwrap_or(0) } else { 0 };
    let time = m.u32(TIME)?;
    Ok(Env {
        game,
        globals,
        client: m.u8(globals.wrapping_add(0xc))? == CLIENT,
        mode: m.u32(globals.wrapping_add(8))?,
        engine,
        vtable,
        state_virtual,
        teams_on: m.u8(globals.wrapping_add(TEAMS_ON))? & 1 != 0,
        seat: m.u32(globals.wrapping_add(SEAT))?,
        show: m.u8(SHOW)? != 0,
        held: m.u8(HELD)? != 0,
        rate: m.u16(time.wrapping_add(2))? as i16,
        now: m.u32(time.wrapping_add(8))?,
        // A constant of the image: unreadable is 0, which ends the last
        // round with no countdown.
        end_scale: m.u32(END_SCALE).unwrap_or(0),
    })
}

/// The words and the inputs into the store. A game that is not there (no
/// map) leaves the words as they were and the inputs none.
pub fn import(m: &dyn GuestMemory, g: &Mutex<GameState>) -> Result<(), MemFault> {
    let env = env(m).ok();
    let state = read(m).ok();
    let mut g = sim_game::lock(g);
    g.inputs.engine = env;
    if let Some(state) = state {
        g.engine = state;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    pub(crate) const G: u32 = 0x0064_0000;
    pub(crate) const E: u32 = 0x0064_2000;
    const T: u32 = 0x0064_4000;
    const ENGINE_AT: u32 = 0x0064_5000;
    const VTABLE: u32 = 0x0064_6000;

    /// A game with engine 1 at [`ENGINE_AT`] whose state virtual is `0x5555`.
    pub(crate) fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(0x0051_0000, 0x1_0000).map(0x004e_6000, 0x4000).map(ENGINES & !0xfff, 0x1000);
        g.map(G, 0x2000).map(E, 0x2000).map(T, 0x100).map(ENGINE_AT, 0x100).map(VTABLE, 0x100);
        g.put_u32(GAME, G).put_u32(ENGINE, E).put_u32(TIME, T);
        g.put_u32(G + INDEX, 1).put_u32(ENGINES + 4, ENGINE_AT).put_u32(ENGINE_AT, VTABLE).put_u32(VTABLE + 0x90, 0x5555);
        g.put_u16(T + 2, 30).put_u32(T + 8, 77);
        g
    }

    #[test]
    fn the_words_import_and_scatter_round_trip() {
        let mut g = guest();
        g.put_u32(G, 0x21).put_u16(G + TEAMS_AT, 5).put_u32(G + OBJECT, 9).put_u32(G + UNITS + 8, 0xabcd_0002);
        g.put_u16(G + STATE, 2).put_u16(G + ROUND, 3).put_u32(G + PLAYED, 40).put_u16(G + SCORES + 18, 0xfffe);
        g.put_u32(G + COUNTDOWN, 5).put_u32(G + NEXT, 3).put_u8(G + ENDED, 1).put_u8(QUIET, 1);
        let s = read(&g).unwrap();
        assert_eq!((s.flags, s.teams, s.object, s.units[2], s.state, s.round, s.played), (0x21, 5, 9, 0xabcd_0002, 2, 3, 40));
        assert_eq!((s.scores[1], s.countdown, s.next, s.ended, s.index, s.quiet), (-2, 5, 3, 1, 1, 1));
        let mut h = guest();
        scatter(&mut h, &s).unwrap();
        assert_eq!(read(&h).unwrap(), s);
    }

    #[test]
    fn the_inputs_follow_the_engine_the_machine_and_the_clock() {
        let mut g = guest();
        g.put_u8(E + 0xc, 4).put_u8(E + TEAMS_ON, 3).put_u32(E + SEAT, 6).put_u8(SHOW, 1);
        let e = env(&g).unwrap();
        assert_eq!((e.game, e.globals, e.client, e.engine, e.vtable, e.state_virtual), (G, E, true, ENGINE_AT, VTABLE, 0x5555));
        assert_eq!((e.teams_on, e.seat, e.show, e.held, e.rate, e.now), (true, 6, true, false, 30, 77));
        assert!(e.shown());
        g.put_u8(HELD, 1);
        assert!(!env(&g).unwrap().shown());
        g.put_u32(G + INDEX, 0);
        let e = env(&g).unwrap();
        assert_eq!((e.engine, e.vtable, e.state_virtual), (0, 0, 0), "no engine in slot 0");
    }

    #[test]
    fn the_end_scale_is_the_images_constant_and_zero_when_unreadable() {
        let mut g = guest();
        assert_eq!(env(&g).unwrap().end_scale, 0, "its page is not mapped");
        g.put_f32(END_SCALE, 2.5);
        assert_eq!(f32::from_bits(env(&g).unwrap().end_scale), 2.5);
    }

    #[test]
    fn a_game_that_is_not_there_is_no_inputs_and_no_fault() {
        let shared = Mutex::new(GameState::default());
        sim_game::lock(&shared).inputs.engine = Some(Env::default());
        import(&FakeGuest::new(), &shared).unwrap();
        assert!(sim_game::lock(&shared).inputs.engine.is_none());
        import(&guest(), &shared).unwrap();
        assert_eq!(sim_game::lock(&shared).inputs.engine.map(|e| e.engine), Some(ENGINE_AT));
    }
}
