//! Tick phase 22, `0x226050` (`game_save_policy`), in Rust: when to take
//! the checkpoint a save request (`0x4701ec`) asks for. A request waits
//! until the game has been safe (`0x226190`) for three checks in a row,
//! one check every `[0x45e1f4]` seconds; a request of 3 or more saves at
//! once; a request lapses after `[0x45dc18]` seconds. Saving tops every
//! player's unit up to full shields (`0x2262d0`), takes the checkpoint
//! (`0x12b790`) and stamps its tick.
//!
//! The guest body (`0x226050..0x22618a`). `W` is `[0x510c50]`, `T` the game
//! time `[0x510c54]`, `E` `[0x4e6948]`; the request's globals are
//! `kind` `0x4701ec`, `wait` `0x4701f0`, `since` `0x4701f4`, `safe`
//! `(i16) 0x4701f8`:
//!
//! | Step | Guest |
//! |---|---|
//! | 1 | `W` and `W+5` set: `kind` 4 is a load-time save: `kind` = 0 and, unless `E+0x1121`, tail call `0x12b790`. Return |
//! | 2 | `kind` at or under 0: return |
//! | 3 | `kind` 3 or more: `E+0x1121` clear: save; set: `kind` = 0, then the lapse test |
//! | 4 | `wait` over 0: `wait` falls by 1, then (unless `kind` 2) the lapse test |
//! | 5 | else `safe` = `safe + 1` when `0x226190` answers yes (a save at 3), else 0; `wait` = `fistp((i16) [T+2] * [0x45e1f4])`; save, or (unless `kind` 2) the lapse test |
//! | save | `kind` = 0, `0x2262d0`, `0x12b790`, `[[0x51ebf8]]` = `[T+8]` |
//! | lapse | `([T+8] - since) * [T+4]` at or over `[0x45dc18]` (`comiss`, `jb`): `kind` = 0 |
//!
//! `0x226190`, the safety test: `[0x4701fc]` = -1; unsafe when the last
//! save was too recent (`0x226270`: `[[0x51ebf8]]` not -1 and `[T+8]` at
//! or under it plus `fistp((i16) [T+2] * [0x45dc00])`); else the AI's
//! `0x1ca2d0(0)` naming an actor stores that actor's `+0x18` (in the
//! `0x888`-byte rows of `[0x4f55f0]`) in `0x4701fc` and is unsafe; else
//! eight queries, each told `0x4701fc` (the `0x1778d0` one no argument),
//! any yes unsafe, with the players' `[0x4e8c20]+5` and `E+0x1121` between
//! the sixth and seventh.
//!
//! `0x2262d0`: for every live player (`[0x4e8c24]`) whose unit `+0x2c`
//! names a live object (`[0x4e0300]`, salt checked) of type 0 or 1
//! (biped, vehicle: `1 << +3` & 3), whose `+8` is set: when its `+0xec`
//! (`f32`) is under 1, `+0xec` = 1 and `(u16) +0x106` = 0.

use guest_layout::datum::DatumArray;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

use super::fpu::fistp_f32;

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0022_6050;
/// The checkpoint itself (the save module: sounds, UI, the save write).
pub const SAVE: u32 = 0x0012_b790;
/// The AI's actor that blocks a save.
pub const AI_BLOCKER: u32 = 0x001c_a2d0;
/// The safety queries, in call order: objects, projectiles, effects,
/// units, players, players, and the two after the players' byte.
pub const QUERIES: [u32; 8] = [
    0x000f_a9a0,
    0x0010_ca00,
    0x0017_78d0,
    0x000c_c170,
    0x0014_df40,
    0x0014_deb0,
    0x000f_7a60,
    0x000f_7ca0,
];
/// The save module, the AI's query and the other subsystems' queries.
pub const GUEST_CALLS: &[u32] = &[
    SAVE,
    AI_BLOCKER,
    0x000f_a9a0,
    0x0010_ca00,
    0x0017_78d0,
    0x000c_c170,
    0x0014_df40,
    0x0014_deb0,
    0x000f_7a60,
    0x000f_7ca0,
];
/// The queries without an argument.
const NO_ARG: u32 = 0x0017_78d0;
pub const WORLD: u32 = 0x0051_0c50;
pub const TIME: u32 = guest_layout::points::GAME_TIME.base;
pub const ENGINE: u32 = crate::post_game::ENGINE;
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
pub const PLAYERS: u32 = 0x004e_8c24;
pub const PLAYER_GLOBALS: u32 = 0x004e_8c20;
pub const OBJECTS: u32 = 0x004e_0300;
/// `E+0x1121`: the game is over.
const OVER: u32 = 0x1121;
/// The stack below the driver's reserve at the calls from the body: its
/// return slot, `sub esp, 8` and `edi`, `ebx`, `esi`.
const FRAME: u32 = 4 + 8 + 12;
/// At `0x226190`'s calls: the body's frame, the call's return slot and `ebx`.
const SAFETY_FRAME: u32 = FRAME + 4 + 4;

/// `0x226270`: the last save was too recent.
pub fn too_soon(m: &dyn GuestMemory) -> Result<bool, MemFault> {
    let last = m.u32(m.u32(LAST_SAVE)?)?;
    if last == u32::MAX {
        return Ok(false);
    }
    let t = m.u32(TIME)?;
    let now = m.i32(t.wrapping_add(8))?;
    let rate = m.u16(t.wrapping_add(2))? as i16;
    let apart = fistp_f32(f32::from(rate) * m.f32(APART_SECONDS)?);
    Ok(now <= (last as i32).wrapping_add(apart))
}

/// `0x226190`.
pub async fn safe(cx: &Cx, reserve: u32) -> Result<bool, EntryError> {
    let below = reserve.wrapping_add(SAFETY_FRAME);
    cx.write(|m| m.set_u32(BLOCKER, u32::MAX))?;
    if cx.read(|m| too_soon(m))? {
        return Ok(false);
    }
    let actor = cx
        .call(GuestCall::new(AI_BLOCKER).reserve(below).args([0]))
        .await?
        .eax;
    if actor != u32::MAX {
        cx.write(|m| -> Result<(), MemFault> {
            let rows = m.u32(m.u32(ACTORS)?.wrapping_add(0x44))?;
            let v = m.u32(
                (actor & 0xffff)
                    .wrapping_mul(0x888)
                    .wrapping_add(rows)
                    .wrapping_add(0x18),
            )?;
            m.set_u32(BLOCKER, v)
        })?;
        return Ok(false);
    }
    for (n, query) in QUERIES.iter().enumerate() {
        if n == 6 {
            let blocked = cx.read(|m| -> Result<bool, MemFault> {
                if m.u8(m.u32(PLAYER_GLOBALS)?.wrapping_add(5))? != 0 {
                    return Ok(true);
                }
                Ok(m.u8(m.u32(ENGINE)?.wrapping_add(OVER))? != 0)
            })?;
            if blocked {
                return Ok(false);
            }
        }
        let call = GuestCall::new(*query).reserve(below);
        let call = if *query == NO_ARG {
            call
        } else {
            call.args([BLOCKER])
        };
        if cx.call(call).await?.eax & 0xff != 0 {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `0x2262d0`.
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
        let player =
            (size.wrapping_mul(at) as u32).wrapping_add(m.u32(players.addr.wrapping_add(0x44))?);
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
        let header =
            (size.wrapping_mul(index) as u32).wrapping_add(m.u32(objects.wrapping_add(0x44))?);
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

/// The lapse test.
fn lapse(m: &mut dyn GuestMemory, t: u32) -> Result<(), MemFault> {
    let span = m.i32(t.wrapping_add(8))?.wrapping_sub(m.i32(SINCE)?);
    let seconds = span as f32 * m.f32(t.wrapping_add(4))?;
    // `comiss seconds, limit; jb`: lapses only at or over, ordered.
    if seconds >= m.f32(LAPSE_SECONDS)? {
        m.set_u32(KIND, 0)?;
    }
    Ok(())
}

/// What the body does after its gates.
enum Then {
    Save,
    Lapse,
    /// The lapse test unless `kind` is 2.
    LapseUnless2,
}

/// The phase in the driver.
pub async fn run(cx: &Cx, reserve: u32, _record: u32) -> Result<(), EntryError> {
    let world = cx.read(|m| m.u32(WORLD))?;
    if world != 0 && cx.read(|m| m.u8(world.wrapping_add(5)))? != 0 {
        if cx.read(|m| m.u32(KIND))? != 4 {
            return Ok(());
        }
        let over = cx.write(|m| -> Result<u8, MemFault> {
            let over = m.u8(m.u32(ENGINE)?.wrapping_add(OVER))?;
            m.set_u32(KIND, 0)?;
            Ok(over)
        })?;
        if over == 0 {
            cx.call(GuestCall::new(SAVE).reserve(reserve)).await?;
        }
        return Ok(());
    }
    let kind = cx.read(|m| m.i32(KIND))?;
    if kind <= 0 {
        return Ok(());
    }
    let t = cx.read(|m| m.u32(TIME))?;
    let then = if kind >= 3 {
        let over =
            cx.read(|m| -> Result<u8, MemFault> { m.u8(m.u32(ENGINE)?.wrapping_add(OVER)) })?;
        if over == 0 {
            Then::Save
        } else {
            cx.write(|m| m.set_u32(KIND, 0))?;
            Then::Lapse
        }
    } else if cx.read(|m| m.i32(WAIT))? > 0 {
        cx.write(|m| -> Result<(), MemFault> {
            let w = m.i32(WAIT)?;
            m.set_i32(WAIT, w - 1)
        })?;
        Then::LapseUnless2
    } else {
        let yes = safe(cx, reserve).await?;
        let now = cx.write(|m| -> Result<bool, MemFault> {
            let mut now = false;
            if yes {
                let n = m.u16(SAFE)?.wrapping_add(1);
                m.set_u16(SAFE, n)?;
                now = (n as i16) >= 3;
            } else {
                m.set_u16(SAFE, 0)?;
            }
            let rate = m.u16(t.wrapping_add(2))? as i16;
            m.set_i32(WAIT, fistp_f32(f32::from(rate) * m.f32(CHECK_SECONDS)?))?;
            Ok(now)
        })?;
        if now { Then::Save } else { Then::LapseUnless2 }
    };
    match then {
        Then::Save => {
            cx.write(|m| m.set_u32(KIND, 0))?;
            cx.write(|m| top_up(m))?;
            cx.call(GuestCall::new(SAVE).reserve(reserve.wrapping_add(FRAME)))
                .await?;
            cx.write(|m| -> Result<(), MemFault> {
                let t = m.u32(TIME)?;
                let now = m.u32(t.wrapping_add(8))?;
                m.set_u32(m.u32(LAST_SAVE)?, now)
            })?;
        }
        Then::Lapse => cx.write(|m| lapse(m, t))?,
        Then::LapseUnless2 => {
            if cx.read(|m| m.u32(KIND))? != 2 {
                cx.write(|m| lapse(m, t))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::entry::{self, EntryFuture, Regs, Ret};
    use guest_layout::testing::FakeGuest;

    const STACK: u32 = 0x0030_0000;
    const T: u32 = 0x0064_0000;
    const E: u32 = 0x0064_1000;
    const W: u32 = 0x0064_2000;
    const LAST: u32 = 0x0064_3000;

    /// No world, no request.
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.map(WORLD, 4).map(KIND, 4);
    }

    fn guest(kind: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x8000, 0x10000)
            .map(0x0047_0000, 0x1000)
            .map(0x0045_d000, 0x2000)
            .map(E, 0x2000);
        g.map(T, 0x100).map(W, 0x100).map(LAST, 4);
        g.put_u32(WORLD, 0)
            .put_u32(TIME, T)
            .put_u32(ENGINE, E)
            .put_u32(LAST_SAVE, LAST);
        g.put_u16(T + 2, 30)
            .put_f32(T + 4, 1.0 / 30.0)
            .put_u32(T + 8, 1000);
        g.put_f32(CHECK_SECONDS, 0.5)
            .put_f32(LAPSE_SECONDS, 10.0)
            .put_f32(APART_SECONDS, 5.0);
        g.put_f32(0x0045_dbc0, 1.0);
        g.put_u32(LAST, u32::MAX)
            .put_u32(KIND, kind)
            .put_u32(SINCE, 1000);
        g.map(PLAYER_GLOBALS, 4).put_u32(PLAYER_GLOBALS, W);
        // No players.
        g.map(0x0064_4000, 0x100)
            .put_u32(PLAYERS, 0x0064_4000)
            .put_u32(OBJECTS, 0x0064_4000);
        g
    }

    fn tick(g: FakeGuest, answer: impl Fn(u32) -> u32 + 'static) -> entry::testing::Run {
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
            move |c, _| Regs {
                eax: answer(c.target),
                ..Default::default()
            },
        )
    }

    fn safe_answers(t: u32) -> u32 {
        if t == AI_BLOCKER { u32::MAX } else { 0 }
    }

    fn targets(r: &entry::testing::Run) -> Vec<u32> {
        r.calls.iter().map(|c| c.target).collect()
    }

    #[test]
    fn no_request_does_nothing() {
        let r = tick(guest(0), safe_answers);
        assert!(r.calls.is_empty());
    }

    #[test]
    fn a_load_time_request_saves_unless_the_game_is_over() {
        let mut g = guest(4);
        g.put_u32(WORLD, W).put_u8(W + 5, 1);
        let r = tick(g, safe_answers);
        assert_eq!((targets(&r), r.guest.u32(KIND).unwrap()), (vec![SAVE], 0));
        let mut g = guest(4);
        g.put_u32(WORLD, W).put_u8(W + 5, 1).put_u8(E + OVER, 1);
        let r = tick(g, safe_answers);
        assert_eq!((targets(&r), r.guest.u32(KIND).unwrap()), (vec![], 0));
        let mut g = guest(1);
        g.put_u32(WORLD, W).put_u8(W + 5, 1);
        assert_eq!(tick(g, safe_answers).guest.u32(KIND).unwrap(), 1);
    }

    #[test]
    fn three_safe_checks_save_and_stamp() {
        let mut g = guest(1);
        g.put_u16(SAFE, 2);
        let r = tick(g, safe_answers);
        let mut want = vec![AI_BLOCKER];
        want.extend(QUERIES);
        want.push(SAVE);
        assert_eq!(targets(&r), want);
        assert_eq!(
            r.calls[3].args,
            Vec::<u32>::new(),
            "the effects query takes nothing"
        );
        assert_eq!(r.calls[1].args, [BLOCKER]);
        let g = &r.guest;
        assert_eq!(
            (
                g.u32(KIND).unwrap(),
                g.u32(WAIT).unwrap(),
                g.u32(LAST).unwrap()
            ),
            (0, 15, 1000)
        );
    }

    #[test]
    fn an_unsafe_check_resets_the_run_and_waits() {
        let mut g = guest(1);
        g.put_u16(SAFE, 2);
        let r = tick(g, |t| {
            if t == AI_BLOCKER {
                u32::MAX
            } else {
                u32::from(t == QUERIES[1])
            }
        });
        assert_eq!(targets(&r), [AI_BLOCKER, QUERIES[0], QUERIES[1]]);
        assert_eq!(
            (
                r.guest.u16(SAFE).unwrap(),
                r.guest.u32(WAIT).unwrap(),
                r.guest.u32(KIND).unwrap()
            ),
            (0, 15, 1)
        );
    }

    #[test]
    fn a_waiting_request_lapses_after_its_seconds() {
        let mut g = guest(1);
        g.put_u32(WAIT, 4).put_u32(SINCE, 700);
        let r = tick(g, safe_answers);
        assert!(r.calls.is_empty());
        assert_eq!(
            (r.guest.u32(WAIT).unwrap(), r.guest.u32(KIND).unwrap()),
            (3, 0)
        );
        let mut g = guest(2);
        g.put_u32(WAIT, 4).put_u32(SINCE, 700);
        assert_eq!(
            tick(g, safe_answers).guest.u32(KIND).unwrap(),
            2,
            "kind 2 never lapses here"
        );
    }

    #[test]
    fn a_recent_save_is_unsafe_and_an_ai_actor_names_itself() {
        let mut g = guest(1);
        g.put_u32(LAST, 900);
        let r = tick(g, safe_answers);
        assert!(r.calls.is_empty(), "100 ticks after a save, 150 needed");
        let mut g = guest(1);
        g.map(0x0064_5000, 0x2000)
            .put_u32(ACTORS, 0x0064_5000)
            .put_u32(0x0064_5000 + 0x44, 0x0064_5100);
        g.put_u32(0x0064_5100 + 0x888 + 0x18, 77);
        let r = tick(g, |t| if t == AI_BLOCKER { 0x8000_0001 } else { 0 });
        assert_eq!(targets(&r), [AI_BLOCKER]);
        assert_eq!(r.guest.u32(BLOCKER).unwrap(), 77);
    }

    #[test]
    fn a_request_of_three_saves_now_and_tops_up_units() {
        let mut g = guest(3);
        const PL: u32 = 0x0064_6000;
        const OB: u32 = 0x0064_7000;
        const UNIT: u32 = 0x0064_8000;
        g.map(PL, 0x1000).map(OB, 0x1000).map(UNIT, 0x200);
        g.put_u32(PLAYERS, PL)
            .put_u32(PL + 0x24, 0x40)
            .put_u32(PL + 0x38, 1)
            .put_u32(PL + 0x44, PL + 0x100);
        g.put_u32(PL + 0x48, PL + 0x80)
            .put_u32(PL + 0x80, 1)
            .put_u32(PL + 0x100 + 0x2c, 0x8003_0002);
        g.put_u32(OBJECTS, OB)
            .put_u32(OB + 0x38, 4)
            .put_u32(OB + 0x24, 0xc)
            .put_u32(OB + 0x44, OB + 0x100);
        g.put_u16(OB + 0x100 + 0x18, 0x8003)
            .put_u8(OB + 0x100 + 0x18 + 3, 1)
            .put_u32(OB + 0x100 + 0x18 + 8, UNIT);
        g.put_f32(UNIT + 0xec, 0.25).put_u16(UNIT + 0x106, 9);
        let r = tick(g, safe_answers);
        assert_eq!(targets(&r), [SAVE]);
        assert_eq!(
            (
                r.guest.f32(UNIT + 0xec).unwrap(),
                r.guest.u16(UNIT + 0x106).unwrap()
            ),
            (1.0, 0)
        );
    }
}
