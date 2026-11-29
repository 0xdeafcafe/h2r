//! Tick phase 23, `0x13c680` (`time_clock_13c680`), in Rust: the timed
//! block at `[0x510c50]` steps by the tick length: its countdown at `+0x1c`
//! runs out to zero, its level at `+0` ramps up to 1 while `+4` is set and
//! down to 0 otherwise, and each of its four timed slots expires (back to
//! -1) once its ticks reach the length its table row names.
//!
//! The guest body, whole (`0x13c680..0x13c77a`, no calls). `B` is
//! `[0x510c50]`, `L` the tick length `[[0x510c54] + 4]`, `T` `[0x4e0350]`:
//!
//! | Step | Guest |
//! |---|---|
//! | 1 | `B+0x18` set: `B+0x1c -= L`; at or under 0 (ordered), `B+0x18` and `B+0x1c` = 0 |
//! | 2 | `B` 0: return (step 1 has read `B+0x18` already) |
//! | 3 | `B+4` set: `B = L + B`, then `B = 1` (`[0x45dbc0]`) when over it |
//! | 3b | `B+4` clear and `B > 0`: `B -= L`, then 0 unless over 0 |
//! | 4 | for the four `i16` pairs at `B+8`: a slot `s` in `0..[T+0x1f0]` has its ticks `+2` rise by 1; at `(f32) ticks * L >= row[+0x20] + row[+0x1c]` (row `[T+0x1f4] + 36 s`) both words are `0xffff` |
//!
//! The SSE arithmetic goes through `simd` under a masked MXCSR, so a NaN
//! comes out as the guest's.

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::{GuestMemory, MemFault};

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0013_c680;
/// Nothing: the phase calls no function.
pub const GUEST_CALLS: &[u32] = &[];
/// The block's pointer.
pub const BLOCK: u32 = 0x0051_0c50;
/// The game time pointer; `+4` is the tick length.
pub const TIME: u32 = guest_layout::points::GAME_TIME.base;
/// The table's pointer: `+0x1f0` the row count, `+0x1f4` the rows.
pub const TABLE: u32 = 0x004e_0350;
/// The level's top.
pub const ONE: u32 = 0x0045_dbc0;
const COUNTING: u32 = 0x18;
const COUNTDOWN: u32 = 0x1c;
const RISING: u32 = 4;
const SLOTS: u32 = 8;
const ROW_COUNT: u32 = 0x1f0;
const ROWS: u32 = 0x1f4;
const ROW: u32 = 36;

const MXCSR: u32 = 0x1f80;

fn sse(op: fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>, a: u32, b: u32) -> u32 {
    let mut m = MXCSR;
    op(&mut m, u128::from(a), b).expect("time_clock: masked SSE") as u32
}

fn f(bits: u32) -> f32 {
    f32::from_bits(bits)
}

/// The phase on `m`. A fault is the guest's own.
pub fn step(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let b = m.u32(BLOCK)?;
    let counting = m.u32(b.wrapping_add(COUNTING))?;
    let time = m.u32(TIME)?;
    if counting != 0 {
        let left = sse(
            simd::subss,
            m.u32(b.wrapping_add(COUNTDOWN))?,
            m.u32(time.wrapping_add(4))?,
        );
        m.set_u32(b.wrapping_add(COUNTDOWN), left)?;
        // `comiss 0, left; jb`: kept while `0 < left` or unordered.
        if 0.0 >= f(left) {
            m.set_u32(b.wrapping_add(COUNTING), 0)?;
            m.set_u32(b.wrapping_add(COUNTDOWN), 0)?;
        }
    }
    if b == 0 {
        return Ok(());
    }
    let rising = m.u8(b.wrapping_add(RISING))? != 0;
    let table = m.u32(TABLE)?;
    if rising {
        let level = sse(simd::addss, m.u32(time.wrapping_add(4))?, m.u32(b)?);
        let one = m.u32(ONE)?;
        m.set_u32(b, level)?;
        m.set_u32(b, if f(level) > f(one) { one } else { level })?;
    } else if m.f32(b)? > 0.0 {
        let level = sse(simd::subss, m.u32(b)?, m.u32(time.wrapping_add(4))?);
        m.set_u32(b, level)?;
        m.set_u32(b, if f(level) > 0.0 { level } else { 0 })?;
    }
    for k in 0..4 {
        let at = b.wrapping_add(SLOTS + 4 * k);
        let slot = m.u16(at)? as i16;
        if slot < 0 {
            continue;
        }
        let last = m.i32(table.wrapping_add(ROW_COUNT))?.wrapping_sub(1);
        let clamped = if i32::from(slot) > last {
            last
        } else {
            i32::from(slot)
        };
        if clamped != i32::from(slot) {
            continue;
        }
        let row = m
            .u32(table.wrapping_add(ROWS))?
            .wrapping_add(ROW.wrapping_mul(slot as u32));
        let ticks = m.u16(at.wrapping_add(2))?.wrapping_add(1);
        m.set_u16(at.wrapping_add(2), ticks)?;
        let length = sse(
            simd::addss,
            m.u32(row.wrapping_add(0x20))?,
            m.u32(row.wrapping_add(0x1c))?,
        );
        let mut mx = MXCSR;
        let ticks = simd::cvtsi2ss(&mut mx, 0, ticks as i16 as i32 as u32)
            .expect("time_clock: masked SSE") as u32;
        let spent = sse(simd::mulss, ticks, m.u32(time.wrapping_add(4))?);
        // `comiss spent, length; jb`: kept while under it or unordered.
        if f(spent) >= f(length) {
            m.set_u16(at, 0xffff)?;
            m.set_u16(at.wrapping_add(2), 0xffff)?;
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

    const B: u32 = 0x0065_0000;
    const G: u32 = 0x0065_1000;
    const T: u32 = 0x0065_2000;
    const R: u32 = 0x0065_3000;

    /// A block with no countdown, at level 0 and falling, all slots -1.
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.map(B, 0x100)
            .map(BLOCK & !0xfff, 0x1000)
            .map(TABLE & !0xfff, 0x1000)
            .map(T, 0x1000);
        g.map(TIME & !0xfff, 0x1000);
        g.put_u32(BLOCK, B).put_u32(TABLE, T);
        for k in 0..4 {
            g.put_u32(B + SLOTS + 4 * k, u32::MAX);
        }
    }

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(G, 0x10).put_u32(TIME, G).put_f32(G + 4, 0.25);
        idle(&mut g);
        g.put_f32(ONE, 1.0);
        g.map(R, 0x1000)
            .put_u32(T + ROW_COUNT, 3)
            .put_u32(T + ROWS, R);
        // Row 2: 0.5 + 0.25 s.
        g.put_f32(R + 2 * ROW + 0x1c, 0.25)
            .put_f32(R + 2 * ROW + 0x20, 0.5);
        g
    }

    #[test]
    fn idle_does_nothing() {
        let mut g = guest();
        step(&mut g).unwrap();
        assert_eq!(g.u32(B).unwrap(), 0);
        assert_eq!(g.u32(B + SLOTS).unwrap(), u32::MAX);
    }

    #[test]
    fn the_countdown_runs_out_to_zero() {
        let mut g = guest();
        g.put_u32(B + COUNTING, 1).put_f32(B + COUNTDOWN, 0.4);
        step(&mut g).unwrap();
        assert_eq!(
            (g.u32(B + COUNTING).unwrap(), g.f32(B + COUNTDOWN).unwrap()),
            (1, 0.4 - 0.25)
        );
        step(&mut g).unwrap();
        assert_eq!(
            (g.u32(B + COUNTING).unwrap(), g.u32(B + COUNTDOWN).unwrap()),
            (0, 0)
        );
    }

    #[test]
    fn the_level_ramps_and_clamps() {
        let mut g = guest();
        g.put_u8(B + RISING, 1).put_f32(B, 0.9);
        step(&mut g).unwrap();
        assert_eq!(g.f32(B).unwrap(), 1.0);
        g.put_u8(B + RISING, 0).put_f32(B, 0.3);
        step(&mut g).unwrap();
        assert_eq!(g.f32(B).unwrap(), 0.3 - 0.25);
        step(&mut g).unwrap();
        assert_eq!(g.u32(B).unwrap(), 0);
    }

    #[test]
    fn a_slot_expires_at_its_rows_length() {
        let mut g = guest();
        // Slot 0 on row 2 at tick 1; slot 1 past the rows; slot 2 free.
        g.put_u16(B + SLOTS, 2).put_u16(B + SLOTS + 2, 1);
        g.put_u16(B + SLOTS + 4, 3).put_u16(B + SLOTS + 6, 9);
        step(&mut g).unwrap();
        assert_eq!(g.u16(B + SLOTS + 2).unwrap(), 2, "0.5 s is under 0.75 s");
        assert_eq!(
            (g.u16(B + SLOTS + 4).unwrap(), g.u16(B + SLOTS + 6).unwrap()),
            (3, 9),
            "no row 3"
        );
        step(&mut g).unwrap();
        assert_eq!(
            (g.u16(B + SLOTS).unwrap(), g.u16(B + SLOTS + 2).unwrap()),
            (0xffff, 0xffff),
            "0.75 s"
        );
    }
}
