//! Tick phase 27, `0x153950` (`screen_shake_players`), in Rust: the
//! per-user screen records step. The block's hold ends when its time is
//! up; its countdown falls (or, at 0, its second flag clears the first and
//! zeroes three of `D`'s floats); then each local user's record fades its
//! five bytes, drops three flag bits and runs four timers down, and an
//! unmapped user's record and `D` row are reset.
//!
//! The guest body, whole (`0x153950..0x153b70`, no calls). `A` is
//! `[0x510c5c]`, `D` `[0x502120]`, `t` the game time `[0x510c54]`:
//!
//! | Step | Guest |
//! |---|---|
//! | 1 | `(i16) A+4` not -1, `t[+8] - A[+0]` over it (signed) and `A+6` clear: `A+4` = -1 |
//! | 2 | `A+0x28` bit 0: `(i16) A+0x24` over 0 falls by 1; else, with bit 1, bit 0 clears and `D+0x228`, `+0x220`, `+0x224` = 0 |
//! | 3 | for user `i` of four (`[0x4e8c20]+0xc+4i`; record `S = A+0x30+0xa0 i`, row `Q = D+0x88 i`): |
//! | 3a | mapped: `q = 255 / fistp((f32) (i16) t[+2] * [0x45dc20])` (x87, round to nearest; a 0 divisor is a divide error); bytes `S+0x84..0x88` over 0 become `max(b - q, 0)`, `S+0x89` over 0 loses `q`'s low byte; `S+0x88` loses bits 0, 1, 2; the `i16` timers `S+0x7e`, `S+0x80`, `S+0x82` over 0 fall by 1; `S+0x7c` over 0 falls, and at 0 `Q+0x80`, `Q+0x84` and `S+0x6c..0x7c` are 0 |
//! | 3b | unmapped: `S` (0xa0 bytes) and `Q` (0x88 bytes) zeroed, then eight `(-1, -1, [0x45dbc0])` triples from `Q` |

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::{GuestMemory, MemFault};

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0015_3950;
/// Nothing: the phase calls no function.
pub const GUEST_CALLS: &[u32] = &[];
/// The block's pointer.
pub const BLOCK: u32 = 0x0051_0c5c;
/// The rows' pointer.
pub const ROWS: u32 = 0x0050_2120;
pub const TIME: u32 = guest_layout::points::GAME_TIME.base;
pub const PLAYERS: u32 = guest_layout::points::PLAYER_GLOBALS.base;
/// The fade's scale and the reset triples' third word.
pub const SCALE: u32 = 0x0045_dc20;
pub const ONE: u32 = 0x0045_dbc0;
const USERS: u32 = 0xc;
const RECORDS: u32 = 0x30;
const RECORD: u32 = 0xa0;
const ROW: u32 = 0x88;

/// `fistp` of an f32 under round to nearest, all exceptions masked: the
/// integer indefinite for a NaN or a value out of range.
pub fn fistp(v: f32) -> i32 {
    if v.is_nan() {
        return i32::MIN;
    }
    let r = v.round_ties_even();
    if r >= 2_147_483_648.0 || r < -2_147_483_648.0 {
        i32::MIN
    } else {
        r as i32
    }
}

fn dec_i16(m: &mut dyn GuestMemory, at: u32) -> Result<(), MemFault> {
    let v = m.u16(at)?;
    if v as i16 > 0 {
        m.set_u16(at, v - 1)?;
    }
    Ok(())
}

/// The phase on `m`. A fault is the guest's own.
pub fn step(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let a = m.u32(BLOCK)?;
    let hold = m.u16(a.wrapping_add(4))? as i16;
    if hold != -1 {
        let now = m.u32(m.u32(TIME)?.wrapping_add(8))?;
        let since = now.wrapping_sub(m.u32(a)?) as i32;
        if since > i32::from(hold) && m.u8(a.wrapping_add(6))? == 0 {
            m.set_u16(a.wrapping_add(4), 0xffff)?;
        }
    }
    let flags = m.u32(a.wrapping_add(0x28))?;
    let d = m.u32(ROWS)?;
    if flags & 1 != 0 {
        let count = m.u16(a.wrapping_add(0x24))?;
        if count as i16 > 0 {
            m.set_u16(a.wrapping_add(0x24), count - 1)?;
        } else if flags & 2 != 0 {
            m.set_u32(a.wrapping_add(0x28), flags & !1)?;
            for o in [0x228, 0x220, 0x224] {
                m.set_u32(d.wrapping_add(o), 0)?;
            }
        }
    }
    let scale = m.f32(SCALE)?;
    let one = m.u32(ONE)?;
    let users = m.u32(PLAYERS)?.wrapping_add(USERS);
    for i in 0..4 {
        let s = a.wrapping_add(RECORDS + RECORD * i);
        let q = d.wrapping_add(ROW * i);
        if m.u32(users.wrapping_add(4 * i))? == u32::MAX {
            m.fill(s, RECORD, 0)?;
            m.fill(q, ROW, 0)?;
            for k in 0..8 {
                let t = q.wrapping_add(0xc * k);
                m.set_u32(t, u32::MAX)?;
                m.set_u32(t.wrapping_add(4), u32::MAX)?;
                m.set_u32(t.wrapping_add(8), one)?;
            }
            continue;
        }
        let ticks = m.u16(m.u32(TIME)?.wrapping_add(2))? as i16;
        let n = fistp(f32::from(ticks) * scale);
        if n == 0 {
            panic!("screen_shake_players 0x153a41: idiv by 0 (the guest's divide error)");
        }
        let fall = 255 / n;
        for b in 0x84..0x88 {
            let v = m.u8(s.wrapping_add(b))?;
            if v != 0 {
                let left = i32::from(v).wrapping_sub(fall);
                m.set_u8(s.wrapping_add(b), if left < 0 { 0 } else { left as u8 })?;
            }
        }
        let v = m.u8(s.wrapping_add(0x89))?;
        if v != 0 {
            m.set_u8(s.wrapping_add(0x89), v.wrapping_sub(fall as u8))?;
        }
        let bits = m.u8(s.wrapping_add(0x88))?;
        m.set_u8(s.wrapping_add(0x88), bits & 0xfe)?;
        dec_i16(m, s.wrapping_add(0x7e))?;
        m.set_u8(s.wrapping_add(0x88), bits & 0xfc)?;
        dec_i16(m, s.wrapping_add(0x80))?;
        m.set_u8(s.wrapping_add(0x88), bits & 0xf8)?;
        dec_i16(m, s.wrapping_add(0x82))?;
        let v = m.u16(s.wrapping_add(0x7c))?;
        if v as i16 > 0 {
            m.set_u16(s.wrapping_add(0x7c), v - 1)?;
            if v - 1 == 0 {
                m.set_u32(q.wrapping_add(0x80), 0)?;
                m.set_u32(q.wrapping_add(0x84), 0)?;
                m.fill(s.wrapping_add(0x6c), 0x10, 0)?;
            }
        }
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

    const A: u32 = 0x0067_0000;
    const D: u32 = 0x0067_1000;
    const P: u32 = 0x0067_2000;
    const T: u32 = 0x0067_3000;

    /// No hold, no countdown; the users as another phase's idle left them
    /// (all unmapped resets the records, which writes but calls nothing).
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.map(BLOCK & !0xfff, 0x1000)
            .map(ROWS & !0xfff, 0x1000)
            .map(PLAYERS & !0xfff, 0x1000);
        g.map(SCALE & !0xfff, 0x1000).map(TIME & !0xfff, 0x1000);
        g.map(A, 0x1000).put_u32(BLOCK, A).put_u16(A + 4, 0xffff);
        if g.u32(ROWS).unwrap() == 0 {
            g.put_u32(ROWS, D);
        }
        let d = g.u32(ROWS).unwrap();
        g.map(d, 0x300);
        if g.u32(PLAYERS).unwrap() == 0 {
            g.map(P, 0x100).put_u32(PLAYERS, P);
            for i in 0..4 {
                g.put_u32(P + USERS + 4 * i, u32::MAX);
            }
        }
        let p = g.u32(PLAYERS).unwrap();
        g.map(p, 0x20);
    }

    /// User 0 mapped, the rest not; 4 game ticks at a scale of 2: a fall
    /// of 255 / 8 = 31.
    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        idle(&mut g);
        g.put_u32(P + USERS, 0x8000_0000);
        g.map(T, 0x10)
            .put_u32(TIME, T)
            .put_u16(T + 2, 4)
            .put_u32(T + 8, 100);
        g.put_f32(SCALE, 2.0).put_f32(ONE, 1.0);
        g
    }

    const S0: u32 = A + RECORDS;

    #[test]
    fn fistp_rounds_to_even_and_saturates() {
        assert_eq!((fistp(2.5), fistp(3.5), fistp(-2.5)), (2, 4, -2));
        assert_eq!(
            (fistp(f32::NAN), fistp(3e9), fistp(-3e9)),
            (i32::MIN, i32::MIN, i32::MIN)
        );
    }

    #[test]
    fn the_hold_ends_when_its_time_is_up() {
        for (start, held, want) in [(90u32, 0u8, 0xffffu16), (95, 0, 5), (90, 1, 5)] {
            let mut g = guest();
            g.put_u32(A, start).put_u16(A + 4, 5).put_u8(A + 6, held);
            step(&mut g).unwrap();
            assert_eq!(g.u16(A + 4).unwrap(), want, "{start} {held}");
        }
    }

    #[test]
    fn the_countdown_then_the_second_flag() {
        let mut g = guest();
        g.put_u32(A + 0x28, 3)
            .put_u16(A + 0x24, 1)
            .put_f32(D + 0x220, 5.0);
        step(&mut g).unwrap();
        assert_eq!((g.u16(A + 0x24).unwrap(), g.u32(A + 0x28).unwrap()), (0, 3));
        step(&mut g).unwrap();
        assert_eq!(
            (g.u32(A + 0x28).unwrap(), g.u32(D + 0x220).unwrap()),
            (2, 0)
        );
    }

    #[test]
    fn a_mapped_user_fades_and_counts_down() {
        let mut g = guest();
        g.put(S0 + 0x84, &[0, 10, 200, 31, 0xff, 5]);
        g.put_u16(S0 + 0x7c, 1)
            .put_u16(S0 + 0x7e, 2)
            .put_u16(S0 + 0x80, 0)
            .put_u16(S0 + 0x82, 0x8000);
        g.put_u32(S0 + 0x6c, 9).put_u32(D + 0x80, 9);
        step(&mut g).unwrap();
        assert_eq!(
            g.bytes(S0 + 0x84, 6).unwrap(),
            [0, 0, 169, 0, 0xf8, (5u8).wrapping_sub(31)]
        );
        assert_eq!(g.u16(S0 + 0x7e).unwrap(), 1);
        assert_eq!(
            (g.u16(S0 + 0x80).unwrap(), g.u16(S0 + 0x82).unwrap()),
            (0, 0x8000)
        );
        assert_eq!(
            (
                g.u16(S0 + 0x7c).unwrap(),
                g.u32(S0 + 0x6c).unwrap(),
                g.u32(D + 0x80).unwrap()
            ),
            (0, 0, 0)
        );
    }

    #[test]
    fn an_unmapped_user_is_reset() {
        let mut g = guest();
        g.put_u32(A + RECORDS + RECORD + 0x10, 9)
            .put_u32(D + ROW + 0x70, 9);
        step(&mut g).unwrap();
        assert_eq!(g.u32(A + RECORDS + RECORD + 0x10).unwrap(), 0);
        assert_eq!(g.u32(D + ROW + 0x70).unwrap(), 0);
        let triple = [
            g.u32(D + ROW).unwrap(),
            g.u32(D + ROW + 4).unwrap(),
            g.u32(D + ROW + 8).unwrap(),
        ];
        assert_eq!(triple, [u32::MAX, u32::MAX, 1.0f32.to_bits()]);
        assert_eq!(
            g.u32(D + ROW + 0x5c).unwrap(),
            1.0f32.to_bits(),
            "the eighth triple's end"
        );
        assert_eq!(g.u32(D + ROW + 0x60).unwrap(), 0);
    }

    #[test]
    #[should_panic(expected = "idiv by 0")]
    fn a_zero_divisor_is_the_guests_divide_error() {
        let mut g = guest();
        g.put_u16(T + 2, 0);
        let _ = step(&mut g);
    }
}
