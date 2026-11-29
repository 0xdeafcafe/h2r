//! Tick phase 20, `0x138e40` (`game_over_check`), in Rust: on a host or
//! single machine, the game-over flag follows the players' globals; when
//! it is first set its countdown starts and the save-gate counter steps
//! (`0x123ed0`); when the countdown runs out the end byte `0x547f6f` is set.
//!
//! The guest body (`0x138e40..0x138eab`). `E` is `[0x4e6948]`, `P` is
//! `[0x4e8c20]`:
//!
//! | Step | Guest |
//! |---|---|
//! | 1 | `E+8` not 1, or `E+0xc` 4 (a client): return |
//! | 2 | `over` = `P+5` when `E+0x134` is set and `0x1388a0` answers 0, else `P+4` |
//! | 3 | `0x138960(over)`: set, and `E+0x1121` clear: `E+0x1121` = 1, `E+0x1124` = `fistp((i16) [T+2] * [0x45dbf0])`, then `0x123ed0`; clear: `E+0x1121` = 0 |
//! | 4 | `E+0x1121` set (the first `E`): `E+0x1124` falls by 1 when over 0; at 0 the byte `0x547f6f` = 1 |
//!
//! `0x1388a0`: 1 unless `E+8` is 1 and (`[0x4f55e7]` set, or
//! `(i16) E+0x132` is 3).
//!
//! `0x123ed0` (the gate `0x4e3b62`, `0x4e3b63`): both set, and
//! `([T+8] - [0x4e6078]) * [T+4]` (the difference read as unsigned,
//! `fild` plus `[0x45dbb8]` when negative) under `[0x45dc18]`: the
//! counter `(u16) 0x4e607c` steps; at 5 the slot `(i16) 0x4e3b64` becomes
//! `(slot + 1) % 2`, `0x4e3b62` = 1, `0x4e3b63` = 0. Otherwise the counter
//! is 0. The x87 sum and product are at 53 bits, which `f64` is.

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::{GuestMemory, MemFault};

use super::fpu::fistp_f32;

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0013_8e40;
/// Nothing: every callee is ported.
pub const GUEST_CALLS: &[u32] = &[];
/// The game engine globals pointer.
pub const ENGINE: u32 = crate::post_game::ENGINE;
/// The players' globals pointer.
pub const PLAYERS: u32 = 0x004e_8c20;
/// The game time pointer.
pub const TIME: u32 = guest_layout::points::GAME_TIME.base;
/// `E+0x1121`: the game is over.
const OVER: u32 = 0x1121;
/// `E+0x1124`: ticks left in the after-game countdown.
const LEFT: u32 = 0x1124;
/// The countdown's length in seconds.
pub const COUNTDOWN_SECONDS: u32 = 0x0045_dbf0;
/// The byte set when the countdown runs out.
pub const ENDED: u32 = 0x0054_7f6f;
/// `0x1388a0`'s byte.
pub const HELD: u32 = 0x004f_55e7;
/// `0x123ed0`'s globals.
pub const GATE_ON: u32 = 0x004e_3b62;
pub const GATE_ARMED: u32 = 0x004e_3b63;
pub const GATE_SLOT: u32 = 0x004e_3b64;
pub const GATE_SINCE: u32 = 0x004e_6078;
pub const GATE_COUNT: u32 = 0x004e_607c;
/// `fild`'s unsigned correction (`2^32`).
pub const TWO_32: u32 = 0x0045_dbb8;
/// The gate's seconds.
pub const GATE_SECONDS: u32 = 0x0045_dc18;

/// `0x1388a0`.
pub fn not_held(m: &dyn GuestMemory) -> Result<bool, MemFault> {
    let e = m.u32(ENGINE)?;
    if m.u32(e.wrapping_add(8))? != 1 {
        return Ok(true);
    }
    if m.u8(HELD)? != 0 {
        return Ok(false);
    }
    Ok(m.u16(e.wrapping_add(0x132))? as i16 != 3)
}

/// `0x123ed0`.
pub fn gate_step(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    if m.u8(GATE_ON)? == 0 || m.u8(GATE_ARMED)? == 0 {
        return m.set_u16(GATE_COUNT, 0);
    }
    let t = m.u32(TIME)?;
    let since = m.i32(t.wrapping_add(8))?.wrapping_sub(m.i32(GATE_SINCE)?);
    let mut x = f64::from(since);
    if since < 0 {
        x += f64::from(m.f32(TWO_32)?);
    }
    x *= f64::from(m.f32(t.wrapping_add(4))?);
    // `fld limit; fcomip; jbe`: on only when `limit > x`, ordered.
    if !(f64::from(m.f32(GATE_SECONDS)?) > x) {
        return m.set_u16(GATE_COUNT, 0);
    }
    let count = m.u16(GATE_COUNT)?.wrapping_add(1);
    m.set_u16(GATE_COUNT, count)?;
    if (count as i16) < 5 {
        return Ok(());
    }
    let slot = (i32::from(m.u16(GATE_SLOT)? as i16) + 1) % 2;
    m.set_u16(GATE_SLOT, slot as u16)?;
    m.set_u8(GATE_ON, 1)?;
    m.set_u8(GATE_ARMED, 0)
}

/// `0x138960(over)`.
pub fn set_over(m: &mut dyn GuestMemory, over: bool) -> Result<(), MemFault> {
    let e = m.u32(ENGINE)?;
    let was = m.u8(e.wrapping_add(OVER))?;
    if !over {
        if was != 0 {
            m.set_u8(e.wrapping_add(OVER), 0)?;
        }
        return Ok(());
    }
    if was != 0 {
        return Ok(());
    }
    let t = m.u32(TIME)?;
    m.set_u8(e.wrapping_add(OVER), 1)?;
    let rate = m.u16(t.wrapping_add(2))? as i16;
    let ticks = fistp_f32(f32::from(rate) * m.f32(COUNTDOWN_SECONDS)?);
    m.set_i32(e.wrapping_add(LEFT), ticks)?;
    gate_step(m)
}

/// The phase on `m`. A fault is the guest's own.
pub fn step(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let e = m.u32(ENGINE)?;
    if m.u32(e.wrapping_add(8))? != 1 || m.u8(e.wrapping_add(0xc))? == 4 {
        return Ok(());
    }
    let late = m.u8(e.wrapping_add(0x134))? != 0 && !not_held(m)?;
    let p = m.u32(PLAYERS)?;
    let over = m.u8(p.wrapping_add(if late { 5 } else { 4 }))?;
    set_over(m, over != 0)?;
    if m.u8(e.wrapping_add(OVER))? == 0 {
        return Ok(());
    }
    let left = m.i32(e.wrapping_add(LEFT))?;
    if left > 0 {
        m.set_i32(e.wrapping_add(LEFT), left - 1)?;
    }
    if m.i32(e.wrapping_add(LEFT))? == 0 {
        m.set_u8(ENDED, 1)?;
    }
    Ok(())
}

/// The phase in the driver.
pub async fn run(cx: &Cx, _reserve: u32, _record: u32) -> Result<(), EntryError> {
    cx.write(|m| step(m))?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const E: u32 = 0x0063_4000;
    const P: u32 = 0x0063_6000;
    const T: u32 = 0x0063_7000;

    /// Not a host or single machine (`E+8` not 1): the phase returns at
    /// once, as every other phase's layout here expects of `E+8`.
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.map(E, 0x2000);
        g.put_u32(ENGINE, E).put_u32(E + 8, 0);
    }

    /// A host at 30 Hz with a 3 s countdown and a gate at 10 s.
    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(E, 0x2000)
            .map(P, 0x100)
            .map(T, 0x100)
            .map(0x0045_d000, 0x1000)
            .map(0x004e_3000, 0x4000);
        g.map(0x004f_5000, 0x1000).map(0x0054_7000, 0x1000);
        g.put_u32(ENGINE, E).put_u32(E + 8, 1).put_u8(E + 0xc, 1);
        g.put_u32(PLAYERS, P).put_u32(TIME, T);
        g.put_u16(T + 2, 30)
            .put_f32(T + 4, 1.0 / 30.0)
            .put_u32(T + 8, 100);
        g.put_f32(COUNTDOWN_SECONDS, 3.0)
            .put_f32(TWO_32, 4_294_967_296.0)
            .put_f32(GATE_SECONDS, 10.0);
        g
    }

    #[test]
    fn a_client_or_a_non_host_does_nothing() {
        let mut g = guest();
        g.put_u8(P + 4, 1).put_u8(E + 0xc, 4);
        step(&mut g).unwrap();
        assert_eq!(g.u8(E + OVER).unwrap(), 0);
        g.put_u8(E + 0xc, 1).put_u32(E + 8, 2);
        step(&mut g).unwrap();
        assert_eq!(g.u8(E + OVER).unwrap(), 0);
    }

    #[test]
    fn the_game_ending_starts_the_countdown_and_steps_it() {
        let mut g = guest();
        g.put_u8(P + 4, 1);
        step(&mut g).unwrap();
        assert_eq!(g.u8(E + OVER).unwrap(), 1);
        assert_eq!(
            g.i32(E + LEFT).unwrap(),
            89,
            "fistp(30 * 3) less this tick's step"
        );
        g.put_u32(E + LEFT, 1);
        step(&mut g).unwrap();
        assert_eq!((g.i32(E + LEFT).unwrap(), g.u8(ENDED).unwrap()), (0, 1));
    }

    #[test]
    fn the_flag_clears_with_the_players_globals() {
        let mut g = guest();
        g.put_u8(E + OVER, 1).put_u32(E + LEFT, 7);
        step(&mut g).unwrap();
        assert_eq!((g.u8(E + OVER).unwrap(), g.i32(E + LEFT).unwrap()), (0, 7));
    }

    #[test]
    fn a_late_round_reads_the_other_byte() {
        let mut g = guest();
        g.put_u8(E + 0x134, 1).put_u8(HELD, 1).put_u8(P + 5, 1);
        step(&mut g).unwrap();
        assert_eq!(g.u8(E + OVER).unwrap(), 1, "held: +5");
        let mut g = guest();
        g.put_u8(E + 0x134, 1).put_u8(P + 5, 1);
        step(&mut g).unwrap();
        assert_eq!(g.u8(E + OVER).unwrap(), 0, "not held: +4");
        let mut g = guest();
        g.put_u8(E + 0x134, 1)
            .put_u16(E + 0x132, 3)
            .put_u8(P + 5, 1);
        step(&mut g).unwrap();
        assert_eq!(g.u8(E + OVER).unwrap(), 1, "state 3 holds");
    }

    #[test]
    fn the_gate_counts_to_five_then_flips_the_slot() {
        let mut g = guest();
        g.put_u8(GATE_ON, 1)
            .put_u8(GATE_ARMED, 1)
            .put_u32(GATE_SINCE, 0)
            .put_u16(GATE_SLOT, 1);
        for n in 1..5u16 {
            gate_step(&mut g).unwrap();
            assert_eq!(g.u16(GATE_COUNT).unwrap(), n);
        }
        gate_step(&mut g).unwrap();
        assert_eq!(g.u16(GATE_SLOT).unwrap(), 0);
        assert_eq!((g.u8(GATE_ON).unwrap(), g.u8(GATE_ARMED).unwrap()), (1, 0));
        gate_step(&mut g).unwrap();
        assert_eq!(g.u16(GATE_COUNT).unwrap(), 0, "disarmed resets");
    }

    #[test]
    fn the_gate_resets_past_its_seconds_and_reads_a_negative_span_unsigned() {
        let mut g = guest();
        g.put_u8(GATE_ON, 1)
            .put_u8(GATE_ARMED, 1)
            .put_u16(GATE_COUNT, 3);
        g.put_u32(GATE_SINCE, 100u32.wrapping_sub(300));
        gate_step(&mut g).unwrap();
        assert_eq!(
            g.u16(GATE_COUNT).unwrap(),
            0,
            "300 ticks is 10 s: not under"
        );
        g.put_u16(GATE_COUNT, 3).put_u32(GATE_SINCE, 101);
        gate_step(&mut g).unwrap();
        assert_eq!(g.u16(GATE_COUNT).unwrap(), 0, "-1 is 2^32 - 1 ticks");
        g.put_u16(GATE_COUNT, 3).put_u32(GATE_SINCE, 99);
        gate_step(&mut g).unwrap();
        assert_eq!(g.u16(GATE_COUNT).unwrap(), 4);
    }
}
