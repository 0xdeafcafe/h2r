//! Tick phase 19, `0x1df500` (`state_4f55ec_update`): the repeating timers
//! in the table at `[0x4f55ec]`, a system over [`sim_game::timers::State`]
//! (docs/engine/sim-world.md, "The phase stores"). This module is the retail
//! layout: [`import`] reads the table into the typed state, [`scatter`]
//! writes the fields the phase owns back, and the AI's notice of a fired
//! pair (`0x1c9830`, the AI's) stays a guest call, made after each timer
//! as the guest does.
//!
//! `S` is `[0x4f55ec]`, `(i16) S` the timer count, timer `i` at
//! `S + 4 + 0x14 * i`: `+0` and `+2` the pair, `+6` the period, `+0xa` the
//! value, `+0xb` fired, `+0xc` repeats, `+0xe` ticks left. The two 16x16
//! pair tables are at `S + 0xa4` and `S + 0xc4`, so the table holds
//! [`timers::MAX_TIMERS`] timers; a count past that panics by name.

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_game::timers::{self, MAX_TIMERS, PAIR_WORDS, Timer};

/// The phase's guest entry.
pub const ENTRY: u32 = 0x001d_f500;
/// The table pointer.
pub const TABLE: u32 = 0x004f_55ec;
/// The timer's fire, ported ([`timers::State::fire`]).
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

/// The address of timer `i` in the table at `s`.
fn timer_at(s: u32, i: usize) -> u32 {
    s.wrapping_add(FIRST + STRIDE * i as u32)
}

/// The table in the guest as typed state. A count at or under 0 is no
/// timers.
pub fn import(m: &dyn GuestMemory) -> Result<timers::State, MemFault> {
    let s = m.u32(TABLE)?;
    let n = (m.u16(s)? as i16).max(0) as usize;
    assert!(
        n <= MAX_TIMERS,
        "state_4f55ec: {n} timers run into the pair tables at S+0xa4"
    );
    let mut state = timers::State::default();
    for i in 0..n {
        let at = timer_at(s, i);
        state.timers.push(Timer {
            a: m.u16(at)? as i16,
            b: m.u16(at.wrapping_add(2))? as i16,
            period: m.u16(at.wrapping_add(6))?,
            value: m.u8(at.wrapping_add(0xa))?,
            fired: m.u8(at.wrapping_add(0xb))?,
            repeats: m.u16(at.wrapping_add(0xc))?,
            left: m.u16(at.wrapping_add(0xe))?,
        });
    }
    for k in 0..PAIR_WORDS {
        let off = 4 * k as u32;
        state.pairs_a[k] = m.u32(s.wrapping_add(PAIRS_A + off))?;
        state.pairs_b[k] = m.u32(s.wrapping_add(PAIRS_B + off))?;
    }
    Ok(state)
}

/// The fields the phase owns, back into the table: each timer's value,
/// fired, repeats and ticks left, and both pair tables.
pub fn scatter(m: &mut dyn GuestMemory, state: &timers::State) -> Result<(), MemFault> {
    let s = m.u32(TABLE)?;
    for (i, t) in state.timers.iter().enumerate() {
        let at = timer_at(s, i);
        m.set_u8(at.wrapping_add(0xa), t.value)?;
        m.set_u8(at.wrapping_add(0xb), t.fired)?;
        m.set_u16(at.wrapping_add(0xc), t.repeats)?;
        m.set_u16(at.wrapping_add(0xe), t.left)?;
    }
    for k in 0..PAIR_WORDS {
        let off = 4 * k as u32;
        m.set_u32(s.wrapping_add(PAIRS_A + off), state.pairs_a[k])?;
        m.set_u32(s.wrapping_add(PAIRS_B + off), state.pairs_b[k])?;
    }
    Ok(())
}

/// The phase in the driver, one timer at a time: the guest's AI notice
/// runs between timers and the table is read again after each. `record` is
/// the `EBX` the AI's notice sees.
pub async fn run(cx: &Cx, reserve: u32, record: u32) -> Result<(), EntryError> {
    let mut i = 0usize;
    loop {
        let mut state = cx.read(|m| import(m))?;
        if i >= state.timers.len() {
            return Ok(());
        }
        let notice = state.tick(i);
        cx.write(|m| scatter(m, &state))?;
        sim_game::lock(&sim_game::GAME).timers = state;
        if let Some(n) = notice {
            let timer = cx.read(|m| m.u32(TABLE))?;
            let call = GuestCall::new(AI_NOTICE)
                .reserve(reserve.wrapping_add(FRAME))
                .eax(0)
                .ecx(u32::from(n.b))
                .edx(u32::from(n.a))
                .ebx(record)
                .esi(timer_at(timer, n.timer))
                .edi(i as u16 as u32)
                .args([u32::from(n.a), u32::from(n.b), 0, 0]);
            cx.call(call).await?;
        }
        i += 1;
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
    fn import_reads_the_table_and_scatter_writes_the_owned_fields_back() {
        let g = guest(&[(5, 2, 9, 1, 2, 1), (1, 3, 7, -1, 4, 0)]);
        let state = import(&g).unwrap();
        assert_eq!(state.timers.len(), 2);
        assert_eq!(
            state.timers[1],
            Timer {
                a: -1,
                b: 4,
                period: 7,
                value: 0,
                fired: 0,
                repeats: 3,
                left: 1
            }
        );
        let mut out = FakeGuest::new();
        idle(&mut out);
        out.put_u16(S, 2);
        let mut state = state;
        state.timers[0].left = 4;
        state.pairs_a[1] = 0x55;
        scatter(&mut out, &state).unwrap();
        assert_eq!(out.u16(t(0) + 0xe).unwrap(), 4);
        assert_eq!(out.u32(S + PAIRS_A + 4).unwrap(), 0x55);
        assert_eq!(
            out.u16(t(0)).unwrap(),
            0,
            "the pair is not the phase's to write"
        );
    }

    #[test]
    fn the_last_repeat_fires_the_pair_and_the_ai_hears_it() {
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
    fn timers_count_down_without_a_call() {
        let r = tick_all(guest(&[(5, 2, 9, 1, 2, 1), (0, 1, 9, 1, 2, 1)]));
        assert!(r.calls.is_empty());
        assert_eq!(r.guest.u16(t(0) + 0xe).unwrap(), 4);
        assert_eq!(r.guest.u16(t(1) + 0xe).unwrap(), 0);
    }

    #[test]
    #[should_panic(expected = "run into the pair tables")]
    fn a_table_past_eight_timers_is_a_named_panic() {
        let mut g = guest(&[]);
        g.put_u16(S, 9);
        let _ = import(&g);
    }
}
