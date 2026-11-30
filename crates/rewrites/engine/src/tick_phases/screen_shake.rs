//! Tick phase 27, `0x153950` (`screen_shake_players`): the glue between
//! retail's layout and the screen store. The system is
//! [`sim_players::screen::Shake::step`] over the typed records
//! (docs/rewrites/sim-world/sim-world.md, "The phase stores"); this module is the
//! import (guest to typed), the scatter (typed to guest, owned fields
//! only) and the named seams (the screen effects' rows `D`).
//!
//! The guest body (`0x153950..0x153b70`, no calls). `A` is `[0x510c5c]`,
//! `D` `[0x502120]`, `t` the game time `[0x510c54]`:
//!
//! | Seam | Guest |
//! |---|---|
//! | reads | the local-user map `[0x4e8c20]+0xc+4i`, `t[+8]` (the tick, only while a hold is kept), `(i16) t[+2]` (only with a mapped user), `[0x45dc20]` the fade scale |
//! | writes | `D+0x228`, `+0x220`, `+0x224` = 0 when the countdown's flag clears; an unmapped user's record (`A+0x30+0xa0 i`, `0xa0` bytes) and row (`D+0x88 i`, `0x88` bytes) zeroed, then eight `(-1, -1, [0x45dbc0])` triples from the row; a mapped user's row `+0x80`, `+0x84` = 0 when its hold runs out |

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_players::screen::{SCREEN, Shake, ShakeInputs, ShakeOutputs, USERS, lock};
use sim_world::{Access, Tick};

use crate::sim_tick::{Callouts, RowFuture, WorldRow};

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
const USER_MAP: u32 = 0xc;
const RECORDS: u32 = 0x30;
const RECORD: u32 = 0xa0;
const SHAKE: u32 = 0x88;

/// The typed state the guest's block and records hold now.
pub fn import(m: &dyn GuestMemory) -> Result<Shake, MemFault> {
    let a = m.u32(BLOCK)?;
    let mut s = Shake {
        start: m.u32(a)?,
        hold: m.u16(a.wrapping_add(4))? as i16,
        held: m.u8(a.wrapping_add(6))?,
        count: m.u16(a.wrapping_add(0x24))? as i16,
        flags: m.u32(a.wrapping_add(0x28))?,
        users: Default::default(),
    };
    for (i, u) in s.users.iter_mut().enumerate() {
        let at = a.wrapping_add(RECORDS + RECORD * i as u32);
        for (k, w) in u.block.iter_mut().enumerate() {
            *w = m.u32(at.wrapping_add(0x6c + 4 * k as u32))?;
        }
        u.hold = m.u16(at.wrapping_add(0x7c))? as i16;
        for (k, t) in u.timers.iter_mut().enumerate() {
            *t = m.u16(at.wrapping_add(0x7e + 2 * k as u32))? as i16;
        }
        for (k, b) in u.fade.iter_mut().enumerate() {
            *b = m.u8(at.wrapping_add(0x84 + k as u32))?;
        }
        u.bits = m.u8(at.wrapping_add(0x88))?;
        u.byte89 = m.u8(at.wrapping_add(0x89))?;
    }
    Ok(s)
}

/// The owned fields back to the guest's layout; the rest of each record
/// is the screen effects'.
pub fn scatter(m: &mut dyn GuestMemory, s: &Shake) -> Result<(), MemFault> {
    let a = m.u32(BLOCK)?;
    m.set_u32(a, s.start)?;
    m.set_u16(a.wrapping_add(4), s.hold as u16)?;
    m.set_u8(a.wrapping_add(6), s.held)?;
    m.set_u16(a.wrapping_add(0x24), s.count as u16)?;
    m.set_u32(a.wrapping_add(0x28), s.flags)?;
    for (i, u) in s.users.iter().enumerate() {
        let at = a.wrapping_add(RECORDS + RECORD * i as u32);
        for (k, w) in u.block.iter().enumerate() {
            m.set_u32(at.wrapping_add(0x6c + 4 * k as u32), *w)?;
        }
        m.set_u16(at.wrapping_add(0x7c), u.hold as u16)?;
        for (k, t) in u.timers.iter().enumerate() {
            m.set_u16(at.wrapping_add(0x7e + 2 * k as u32), *t as u16)?;
        }
        for (k, b) in u.fade.iter().enumerate() {
            m.set_u8(at.wrapping_add(0x84 + k as u32), *b)?;
        }
        m.set_u8(at.wrapping_add(0x88), u.bits)?;
        m.set_u8(at.wrapping_add(0x89), u.byte89)?;
    }
    Ok(())
}

/// The seam reads: the user map, the game time and the fade scale. The
/// time words are read only when the system uses them, as the guest does.
pub fn inputs(m: &dyn GuestMemory, s: &Shake) -> Result<ShakeInputs, MemFault> {
    let scale = m.f32(SCALE)?;
    let map = m.u32(PLAYERS)?.wrapping_add(USER_MAP);
    let mut mapped = [false; USERS];
    for (i, v) in mapped.iter_mut().enumerate() {
        *v = m.u32(map.wrapping_add(4 * i as u32))? != u32::MAX;
    }
    let now = if s.hold != -1 {
        m.u32(m.u32(TIME)?.wrapping_add(8))?
    } else {
        0
    };
    let ticks = if mapped.contains(&true) {
        m.u16(m.u32(TIME)?.wrapping_add(2))? as i16
    } else {
        0
    };
    Ok(ShakeInputs {
        mapped,
        now,
        ticks,
        scale,
    })
}

/// The seam writes into the screen effects' rows.
pub fn apply(m: &mut dyn GuestMemory, out: &ShakeOutputs) -> Result<(), MemFault> {
    let a = m.u32(BLOCK)?;
    let d = m.u32(ROWS)?;
    if out.clear_floats {
        for o in [0x228, 0x220, 0x224] {
            m.set_u32(d.wrapping_add(o), 0)?;
        }
    }
    let one = m.u32(ONE)?;
    for i in 0..USERS as u32 {
        let q = d.wrapping_add(SHAKE * i);
        if out.reset_users[i as usize] {
            m.fill(a.wrapping_add(RECORDS + RECORD * i), RECORD, 0)?;
            m.fill(q, SHAKE, 0)?;
            for k in 0..8 {
                let t = q.wrapping_add(0xc * k);
                m.set_u32(t, u32::MAX)?;
                m.set_u32(t.wrapping_add(4), u32::MAX)?;
                m.set_u32(t.wrapping_add(8), one)?;
            }
        }
        if out.clear_rows[i as usize] {
            m.set_u32(q.wrapping_add(0x80), 0)?;
            m.set_u32(q.wrapping_add(0x84), 0)?;
        }
    }
    Ok(())
}

/// The `World` row: no callee. It reads the user map, the game time and the
/// fade scale, and writes the seats' screen records (`StoreId::Seats`, held
/// in the process's [`SCREEN`] and the guest's block, rows and records),
/// through the row's callout handle.
pub const ROW: WorldRow = WorldRow { body: row_body, callees: &[] };

fn row_body<'a>(_: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        // The state is imported at each run (the guest's other code writes
        // the records), and the store keeps the result.
        let mut shake = c.read(|m| import(m))?;
        let inp = c.read(|m| inputs(m, &shake))?;
        let out = shake.step(&inp).unwrap_or_else(|_| {
            panic!("screen_shake_players 0x153a41: idiv by 0 (the guest's divide error)")
        });
        c.frame(|m| -> Result<(), MemFault> {
            scatter(m, &shake)?;
            apply(m, &out)
        })?;
        lock(&SCREEN).shake = shake;
        Ok(())
    })
}

/// The phase alone, on `cx`: the row ([`ROW`]) over the tests' lender, for
/// the differential test and the module's own.
pub async fn run(cx: &Cx, _reserve: u32, _record: u32) -> Result<(), EntryError> {
    crate::sim_tick::run_row_alone(cx, ENTRY, &Tick::new(0, 30)).await
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::entry::{self, EntryFuture, Regs, Ret};
    use guest_layout::testing::FakeGuest;

    const A: u32 = 0x0067_0000;
    const D: u32 = 0x0067_1000;
    const P: u32 = 0x0067_2000;
    const T: u32 = 0x0067_3000;
    const S0: u32 = A + RECORDS;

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
                g.put_u32(P + USER_MAP + 4 * i, u32::MAX);
            }
        }
        let p = g.u32(PLAYERS).unwrap();
        g.map(p, 0x20);
    }

    /// User 0 mapped, the rest not; 4 game ticks at a scale of 2.
    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        idle(&mut g);
        g.put_u32(P + USER_MAP, 0x8000_0000);
        g.map(T, 0x10)
            .put_u32(TIME, T)
            .put_u16(T + 2, 4)
            .put_u32(T + 8, 100);
        g.put_f32(SCALE, 2.0).put_f32(ONE, 1.0);
        g
    }

    fn run_phase(g: FakeGuest) -> FakeGuest {
        let f = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                run(&cx, 0x40, 0).await?;
                Ok(Ret::new(0, 0))
            })
        };
        let r = entry::testing::run(
            &f,
            g,
            Regs {
                esp: 0x0030_0000,
                ..Default::default()
            },
            |_, _| Regs::default(),
        );
        assert!(r.result.is_ok() && r.calls.is_empty());
        r.guest
    }

    #[test]
    fn import_reads_the_layout_and_scatter_writes_owned_fields_back() {
        let mut g = guest();
        g.put_u32(A, 90)
            .put_u16(A + 4, 5)
            .put_u8(A + 6, 1)
            .put_u16(A + 0x24, 7)
            .put_u32(A + 0x28, 3);
        g.put(S0 + 0x84, &[1, 2, 3, 4, 0xf, 6]);
        g.put_u16(S0 + 0x7c, 8)
            .put_u16(S0 + 0x7e, 9)
            .put_u32(S0 + 0x6c, 0x55);
        g.put_u8(S0 + 0x20, 0xee);
        let s = import(&g).unwrap();
        assert_eq!(
            (s.start, s.hold, s.held, s.count, s.flags),
            (90, 5, 1, 7, 3)
        );
        let u = &s.users[0];
        assert_eq!(
            (u.fade, u.bits, u.byte89, u.hold, u.timers[0], u.block[0]),
            ([1, 2, 3, 4], 0xf, 6, 8, 9, 0x55)
        );
        let mut back = guest();
        scatter(&mut back, &s).unwrap();
        assert_eq!(back.bytes(A, 0x40).unwrap(), g.bytes(A, 0x40).unwrap());
        assert_eq!(
            back.bytes(S0 + 0x6c, 0x20).unwrap(),
            g.bytes(S0 + 0x6c, 0x20).unwrap()
        );
        assert_eq!(
            back.u8(S0 + 0x20).unwrap(),
            0,
            "an unowned byte is not written"
        );
    }

    #[test]
    fn an_unmapped_user_is_reset_in_the_guest_and_the_store_keeps_the_result() {
        let mut g = guest();
        g.put_u32(A + RECORDS + RECORD + 0x10, 9)
            .put_u32(D + SHAKE + 0x70, 9);
        let g = run_phase(g);
        assert_eq!(g.u32(A + RECORDS + RECORD + 0x10).unwrap(), 0);
        assert_eq!(g.u32(D + SHAKE + 0x70).unwrap(), 0);
        let triple = [
            g.u32(D + SHAKE).unwrap(),
            g.u32(D + SHAKE + 4).unwrap(),
            g.u32(D + SHAKE + 8).unwrap(),
        ];
        assert_eq!(triple, [u32::MAX, u32::MAX, 1.0f32.to_bits()]);
        assert_eq!(
            g.u32(D + SHAKE + 0x5c).unwrap(),
            1.0f32.to_bits(),
            "the eighth triple's end"
        );
        assert_eq!(g.u32(D + SHAKE + 0x60).unwrap(), 0);
    }

    #[test]
    fn the_countdown_flag_clears_the_rows_floats_through_the_seam() {
        let mut g = guest();
        g.put_u32(A + 0x28, 3)
            .put_u16(A + 0x24, 0)
            .put_f32(D + 0x220, 5.0);
        let g = run_phase(g);
        assert_eq!(
            (g.u32(A + 0x28).unwrap(), g.u32(D + 0x220).unwrap()),
            (2, 0)
        );
    }

    #[test]
    fn the_time_words_are_read_only_when_used() {
        let mut g = FakeGuest::new();
        idle(&mut g);
        g.put_f32(SCALE, 2.0).put_f32(ONE, 1.0);
        let s = import(&g).unwrap();
        assert_eq!(
            inputs(&g, &s).unwrap().mapped,
            [false; 4],
            "no hold and no mapped user: [TIME] is never read"
        );
    }
}
