//! Tick phase 19, `0x1df500` (`state_4f55ec_update`), in Rust: the
//! repeating timers in the table at `[0x4f55ec]`. Each live timer counts
//! down its ticks; at 0 it either restarts from its period or, on its last
//! repeat, fires `0x1df9c0(timer, 0, 0)`: the pair's bits in both 16x16
//! bit tables are set and the AI hears of it (`0x1c9830`).
//!
//! The guest body (`0x1df500..0x1df556`). `S` is `[0x4f55ec]`, `(i16) S`
//! the timer count, timer `i` at `S + 4 + 0x14 * i`:
//!
//! | Step | Guest |
//! |---|---|
//! | 1 | `(i16) +0xe` at or under 0: next |
//! | 2 | `+0xe` falls by 1; not 0: next |
//! | 3 | `+0xc` falls by 1; 0: `0x1df9c0(timer, 0, 0)` and `S` read again; else `+0xe` = `+6` |
//! | 4 | the loop runs while `i < (i16) [S]` (signed, `S` as last read) |
//!
//! `0x1df9c0(timer, value, force)`, `ret 0xc`: unless `force`, a timer
//! whose byte `+0xa` is `value` returns. Otherwise `+0xa` = `value`; when
//! both `(i16) +0` = `a` and `(i16) +2` = `b` are under 16, bit `16a + b`
//! and `16b + a` of the table `S+0xa4` are set when `force` is 0 (cleared
//! otherwise), and of `S+0xc4` when `value` is 0 (`0x1dfaa0`); then
//! `+0xb` = 1 and the AI's `0x1c9830(a, b, value, force)` (`ret 0x10`).

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

/// The phase's guest entry.
pub const ENTRY: u32 = 0x001d_f500;
/// The table pointer.
pub const TABLE: u32 = 0x004f_55ec;
/// The timer's fire, ported.
pub const FIRE: u32 = 0x001d_f9c0;
/// The AI's notice of a fired pair (owned by the AI).
pub const AI_NOTICE: u32 = 0x001c_9830;
/// The AI's notice is the AI lane's.
pub const GUEST_CALLS: &[u32] = &[AI_NOTICE];
const STRIDE: u32 = 0x14;
const FIRST: u32 = 4;
/// The two bit tables in `S`.
const PAIRS_A: u32 = 0xa4;
const PAIRS_B: u32 = 0xc4;
/// The stack at the AI call below the driver's reserve: the phase's return
/// slot, its `esi` and `edi`, the fire's three arguments and return slot,
/// and the fire's `esi`.
const FRAME: u32 = 4 + 8 + 12 + 4 + 4;

/// `0x1dfaa0`: bit `bit` of the table at `at` set (`on`) or cleared.
pub fn mark(m: &mut dyn GuestMemory, at: u32, bit: i32, on: bool) -> Result<(), MemFault> {
    let word = at.wrapping_add(((bit >> 5) as u32).wrapping_mul(4));
    let mask = 1u32 << (bit & 31);
    let v = m.u32(word)?;
    m.set_u32(word, if on { v | mask } else { v & !mask })
}

/// `0x1df9c0`'s memory part: `Some((a, b))` when it goes on to the AI's
/// notice with the pair's raw words.
pub fn fire(
    m: &mut dyn GuestMemory,
    timer: u32,
    value: u8,
    force: u8,
) -> Result<Option<(u16, u16)>, MemFault> {
    if force == 0 && m.u8(timer.wrapping_add(0xa))? == value {
        return Ok(None);
    }
    let a = m.u16(timer)?;
    m.set_u8(timer.wrapping_add(0xa), value)?;
    if (a as i16) < 16 {
        let b = m.u16(timer.wrapping_add(2))?;
        if (b as i16) < 16 {
            // A timer past the eighth lies in the tables (`S + 0xa4`), so
            // a mark can change its words: the guest reads them again
            // for every mark after the first, and so does this.
            let s = m.u32(TABLE)?;
            let word = |m: &dyn GuestMemory, o: u32| -> Result<i32, MemFault> {
                Ok(i32::from(m.u16(timer.wrapping_add(o))? as i16))
            };
            let at = s.wrapping_add(PAIRS_A);
            let (a, b) = (i32::from(a as i16), i32::from(b as i16));
            mark(m, at, (a << 4).wrapping_add(b), force == 0)?;
            let (b, a) = (word(m, 2)?, word(m, 0)?);
            mark(m, at, (b << 4).wrapping_add(a), force == 0)?;
            let at = s.wrapping_add(PAIRS_B);
            let (b, a) = (word(m, 2)?, word(m, 0)?);
            mark(m, at, (a << 4).wrapping_add(b), value == 0)?;
            let (b, a) = (word(m, 2)?, word(m, 0)?);
            mark(m, at, (b << 4).wrapping_add(a), value == 0)?;
        }
    }
    let b = m.u16(timer.wrapping_add(2))?;
    let a = m.u16(timer)?;
    m.set_u8(timer.wrapping_add(0xb), 1)?;
    Ok(Some((a, b)))
}

/// One timer's tick: `true` when it fires.
fn tick(m: &mut dyn GuestMemory, timer: u32) -> Result<bool, MemFault> {
    let left = m.u16(timer.wrapping_add(0xe))?;
    if left as i16 <= 0 {
        return Ok(false);
    }
    let left = left.wrapping_sub(1);
    m.set_u16(timer.wrapping_add(0xe), left)?;
    if left != 0 {
        return Ok(false);
    }
    let repeats = m.u16(timer.wrapping_add(0xc))?.wrapping_sub(1);
    m.set_u16(timer.wrapping_add(0xc), repeats)?;
    if repeats == 0 {
        return Ok(true);
    }
    let period = m.u16(timer.wrapping_add(6))?;
    m.set_u16(timer.wrapping_add(0xe), period)?;
    Ok(false)
}

/// The phase in the driver. `record` is the `EBX` the AI's notice sees.
pub async fn run(cx: &Cx, reserve: u32, record: u32) -> Result<(), EntryError> {
    let mut s = cx.read(|m| m.u32(TABLE))?;
    if cx.read(|m| m.u16(s))? as i16 <= 0 {
        return Ok(());
    }
    let mut i: u16 = 0;
    let mut timer = s.wrapping_add(FIRST);
    loop {
        if cx.write(|m| tick(m, timer))? {
            if let Some((a, b)) = cx.write(|m| fire(m, timer, 0, 0))? {
                let call = GuestCall::new(AI_NOTICE)
                    .reserve(reserve.wrapping_add(FRAME))
                    .eax(0)
                    .ecx(u32::from(b))
                    .edx(u32::from(a))
                    .ebx(record)
                    .esi(timer)
                    .edi(u32::from(i))
                    .args([u32::from(a), u32::from(b), 0, 0]);
                cx.call(call).await?;
            }
            s = cx.read(|m| m.u32(TABLE))?;
        }
        i = i.wrapping_add(1);
        timer = timer.wrapping_add(STRIDE);
        if (i as i16) >= cx.read(|m| m.u16(s))? as i16 {
            return Ok(());
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::entry::{self, EntryFuture, Regs, Ret};
    use guest_layout::testing::FakeGuest;

    const S: u32 = 0x0063_8000;
    const STACK: u32 = 0x0030_0000;

    /// No timers.
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.map(S, 0x200);
        g.put_u32(TABLE, S);
    }

    fn t(i: u32) -> u32 {
        S + FIRST + STRIDE * i
    }

    /// `n` timers, each `(left, repeats, period, a, b, value)`.
    fn guest(timers: &[(i16, i16, u16, i16, i16, u8)]) -> FakeGuest {
        let mut g = FakeGuest::new();
        idle(&mut g);
        g.map(STACK - 0x8000, 0x10000);
        g.put_u16(S, timers.len() as u16);
        for (i, &(left, repeats, period, a, b, value)) in timers.iter().enumerate() {
            let at = t(i as u32);
            g.put_u16(at, a as u16)
                .put_u16(at + 2, b as u16)
                .put_u16(at + 6, period);
            g.put_u8(at + 0xa, value)
                .put_u16(at + 0xc, repeats as u16)
                .put_u16(at + 0xe, left as u16);
        }
        g
    }

    fn tick_all(g: FakeGuest) -> entry::testing::Run {
        let f = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                run(&cx, 0x40, 0x1234).await?;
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
            |_, _| Regs::default(),
        )
    }

    fn bit(g: &FakeGuest, table: u32, n: u32) -> bool {
        g.u32(S + table + 4 * (n / 32)).unwrap() & (1 << (n % 32)) != 0
    }

    #[test]
    fn timers_count_down_and_restart() {
        let r = tick_all(guest(&[
            (5, 2, 9, 1, 2, 1),
            (1, 3, 9, 1, 2, 1),
            (0, 1, 9, 1, 2, 1),
            (-4, 1, 9, 1, 2, 1),
        ]));
        assert!(r.calls.is_empty());
        let g = &r.guest;
        assert_eq!(g.u16(t(0) + 0xe).unwrap(), 4);
        assert_eq!(
            (g.u16(t(1) + 0xe).unwrap(), g.u16(t(1) + 0xc).unwrap()),
            (9, 2),
            "restarted"
        );
        assert_eq!(g.u16(t(2) + 0xe).unwrap(), 0, "stopped");
        assert_eq!(g.u16(t(3) + 0xe).unwrap() as i16, -4);
    }

    #[test]
    fn the_last_repeat_fires_the_pair() {
        let r = tick_all(guest(&[(3, 1, 9, 0, 0, 0), (1, 1, 9, 2, 5, 1)]));
        assert_eq!(r.calls.len(), 1);
        let c = &r.calls[0];
        assert_eq!(
            (c.target, c.args.clone(), c.esi, c.edi),
            (AI_NOTICE, vec![2, 5, 0, 0], Some(t(1)), Some(1))
        );
        let g = &r.guest;
        assert_eq!(
            (g.u8(t(1) + 0xa).unwrap(), g.u8(t(1) + 0xb).unwrap()),
            (0, 1)
        );
        for table in [PAIRS_A, PAIRS_B] {
            assert!(bit(g, table, 2 * 16 + 5) && bit(g, table, 5 * 16 + 2));
        }
        assert_eq!(g.u16(t(1) + 0xc).unwrap(), 0);
    }

    #[test]
    fn a_timer_already_at_its_value_fires_nothing() {
        let r = tick_all(guest(&[(1, 1, 9, 2, 5, 0)]));
        assert!(r.calls.is_empty());
        assert!(!bit(&r.guest, PAIRS_A, 2 * 16 + 5));
        assert_eq!(r.guest.u8(t(0) + 0xb).unwrap(), 0);
    }

    #[test]
    fn a_pair_off_the_table_notices_without_bits() {
        let r = tick_all(guest(&[(1, 1, 9, 16, 5, 1)]));
        assert_eq!(r.calls.len(), 1);
        assert_eq!(r.calls[0].args, [16, 5, 0, 0]);
        assert!(!bit(&r.guest, PAIRS_A, 5 * 16));
    }

    #[test]
    fn force_clears_the_first_table() {
        let mut g = guest(&[(1, 1, 9, 1, 1, 0)]);
        g.put_u32(S + PAIRS_A, u32::MAX);
        let out = fire(&mut g, t(0), 1, 1).unwrap();
        assert_eq!(out, Some((1, 1)));
        assert!(!bit(&g, PAIRS_A, 17));
        assert!(
            !bit(&g, PAIRS_B, 17),
            "value 1: the second table clears too"
        );
        assert_eq!(g.u8(t(0) + 0xa).unwrap(), 1);
    }
}
