//! The net levels' fall, `0x225730` (retail's tick phase 25,
//! `net_flag_decay`), a frame service ([`super`]): for the first local user
//! with a player whose `+0x24` is set, two timed levels fall on the
//! kernel's millisecond clock.
//!
//! The system is `sim_world::net::Net` (docs/rewrites/sim-world/sim-world.md, "The net
//! store"). This module is its import and scatter, and the seams: the
//! kernel clock, the local users and their players (the players' memory),
//! the net byte the low mark clears and the net update `0x18fe9e` (the
//! network's, a guest call). The guest body is `0x225730..0x22587f`; `now`
//! is `0x3314b0`'s `[[0x411690]]` (`KeTickCount`), `P` the player globals
//! `[0x4e8c20]`:
//!
//! | Step | Guest |
//! |---|---|
//! | 1 | the first user `i` of four with `P+0xc+4i` not -1; none: return |
//! | 2 | from it on, the first user whose player (`[[0x4e8c24]+0x44] + 0x21c * (index & 0xffff)`) has `+0x24` not -1; none: return |
//! | 3 | the level's fall ([`Net::step_level`]); under the low mark, byte `0x54ed4c + 0xc70 * player[+0x24]` = 0 and `0x18fe9e` (`EDI` = `player[+0x24]`) |
//! | 4 | the count's fall, then `[0x502130] = now` ([`Net::step_count`]) |

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_world::net::{self, LevelInputs, Net};

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0022_5730;
/// The player's net record update (`EDI` = the player's net index).
pub const NET_UPDATE: u32 = 0x0018_fe9e;
pub const GUEST_CALLS: &[u32] = &[NET_UPDATE];
/// `KeTickCount`'s import slot (`0x3314b0` reads `[[it]]`).
pub const CLOCK: u32 = guest_layout::points::KERNEL_TICK_COUNT_IMPORT.base;
pub const PLAYERS: u32 = guest_layout::points::PLAYER_GLOBALS.base;
/// The players array's pointer; `+0x44` its data.
pub const PLAYER_ARRAY: u32 = 0x004e_8c24;
const USERS: u32 = 0xc;
const PLAYER: u32 = 0x21c;
const NET: u32 = 0x24;
pub const LEVEL: u32 = 0x0051_0a0c;
pub const LEVEL_AT: u32 = 0x0050_2124;
pub const LEVEL_EVERY: u32 = 0x004c_f74c;
pub const LEVEL_LOW: u32 = 0x004c_f754;
pub const ONE: u32 = 0x0045_dbc0;
pub const COUNT: u32 = 0x0051_0a10;
pub const COUNT_AT: u32 = 0x0050_2128;
pub const COUNT_EVERY: u32 = 0x004c_f750;
pub const CHANGED: u32 = 0x0051_0819;
pub const LAST: u32 = 0x0050_2130;
/// The per-player net bytes, `0xc70` apart.
pub const NET_BYTES: u32 = 0x0054_ed4c;
const NET_RECORD: u32 = 0xc70;
/// The frame below the return address: `ebx`, `ebp`, `edi` and the
/// return address's own slot.
const FRAME: u32 = 0x10;

/// The first local user's player with a net index, from steps 1 and 2: the
/// net index. A seam into the players' memory.
fn player_net(m: &dyn GuestMemory) -> Result<Option<u32>, MemFault> {
    let p = m.u32(PLAYERS)?;
    let user = |m: &dyn GuestMemory, i: u32| m.u32(p.wrapping_add(USERS + 4 * i));
    let mut i = None;
    for k in 0..4 {
        if user(m, k)? != u32::MAX {
            i = Some(k);
            break;
        }
    }
    let Some(mut i) = i else { return Ok(None) };
    let data = m.u32(m.u32(PLAYER_ARRAY)?.wrapping_add(0x44))?;
    loop {
        let index = user(m, i)?;
        let record = data.wrapping_add((index & 0xffff).wrapping_mul(PLAYER));
        if index != u32::MAX {
            let net = m.u32(record.wrapping_add(NET))?;
            if net != u32::MAX {
                return Ok(Some(net));
            }
        }
        let mut next = None;
        for k in i + 1..4 {
            if user(m, k)? != u32::MAX {
                next = Some(k);
                break;
            }
        }
        match next {
            Some(k) => i = k,
            None => return Ok(None),
        }
    }
}

/// The levels as the guest holds them.
pub fn import(m: &dyn GuestMemory) -> Result<Net, MemFault> {
    Ok(Net {
        level: m.f32(LEVEL)?,
        level_at: m.u32(LEVEL_AT)?,
        count: m.i32(COUNT)?,
        count_at: m.u32(COUNT_AT)?,
        changed: m.u8(CHANGED)? != 0,
        last: m.u32(LAST)?,
    })
}

/// Step 3's writes: the level, its stamp and the changed byte.
fn scatter_level(m: &mut dyn GuestMemory, n: &Net) -> Result<(), MemFault> {
    m.set_u32(LEVEL_AT, n.level_at)?;
    m.set_u32(LEVEL, n.level.to_bits())?;
    m.set_u8(CHANGED, 1)
}

/// Step 4's writes: the count and its stamp (and the changed byte when it
/// fell), then the step's own stamp.
fn scatter_count(m: &mut dyn GuestMemory, n: &Net, fell: bool) -> Result<(), MemFault> {
    if fell {
        m.set_u32(COUNT_AT, n.count_at)?;
        m.set_u8(CHANGED, 1)?;
        m.set_i32(COUNT, n.count)?;
    }
    m.set_u32(LAST, n.last)
}

/// The service in the frame step.
pub async fn run(cx: &Cx, reserve: u32) -> Result<(), EntryError> {
    let (now, player) =
        cx.read(|m| -> Result<_, MemFault> { Ok((m.u32(m.u32(CLOCK)?)?, player_net(m)?)) })?;
    let Some(player) = player else { return Ok(()) };
    let (mut state, every, low, one) = cx.read(|m| -> Result<_, MemFault> {
        Ok((
            import(m)?,
            m.u32(LEVEL_EVERY)?,
            m.f32(LEVEL_LOW)?,
            m.f32(ONE)?,
        ))
    })?;
    if let Some(under) = state.step_level(LevelInputs {
        now,
        every,
        low,
        one,
    }) {
        cx.write(|m| scatter_level(m, &state))?;
        if under {
            cx.write(|m| m.set_u8(NET_BYTES.wrapping_add(player.wrapping_mul(NET_RECORD)), 0))?;
            cx.call(
                GuestCall::new(NET_UPDATE)
                    .reserve(reserve.wrapping_add(FRAME))
                    .edi(player),
            )
            .await?;
        }
    }
    let count_every = cx.read(|m| m.u32(COUNT_EVERY))?;
    let fell = state.step_count(now, count_every);
    cx.write(|m| scatter_count(m, &state, fell))?;
    *net::lock(&net::NET) = state;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::entry::{self, EntryFuture, Regs, Ret};
    use guest_layout::testing::FakeGuest;

    const STACK: u32 = 0x0030_0000;
    const P: u32 = 0x0066_0000;
    const A: u32 = 0x0066_1000;
    const D: u32 = 0x0066_2000;
    const K: u32 = 0x0066_8000;

    /// No local user. The player globals are left as another phase's idle
    /// set them, with every user slot made -1.
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.map(CLOCK & !0xfff, 0x1000)
            .map(K, 0x10)
            .map(PLAYERS & !0xfff, 0x1000);
        g.put_u32(CLOCK, K);
        if g.u32(PLAYERS).unwrap() == 0 {
            g.map(P, 0x100).put_u32(PLAYERS, P);
        }
        let p = g.u32(PLAYERS).unwrap();
        for i in 0..4 {
            g.put_u32(p + USERS + 4 * i, u32::MAX);
        }
    }

    /// Users 1 and 3 mapped to players 2 and 5; player 5 has net index 1.
    fn guest(level: f32, count: i32) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x8000, 0x10000);
        idle(&mut g);
        g.put_u32(K, 10_000);
        g.put_u32(P + USERS + 4, 0x8000_0002)
            .put_u32(P + USERS + 12, 0x8000_0005);
        g.put_u32(PLAYER_ARRAY, A).put_u32(A + 0x44, D);
        g.map(D, 0x1000);
        g.put_u32(D + 2 * PLAYER + NET, u32::MAX)
            .put_u32(D + 5 * PLAYER + NET, 1);
        g.put_f32(LEVEL, level)
            .put_u32(LEVEL_AT, 9_000)
            .put_u32(LEVEL_EVERY, 500);
        g.put_f32(LEVEL_LOW, 2.0).put_f32(ONE, 1.0);
        g.put_u32(COUNT, count as u32)
            .put_u32(COUNT_AT, 9_800)
            .put_u32(COUNT_EVERY, 100);
        g.put_u8(NET_BYTES + NET_RECORD, 7);
        g
    }

    fn tick(g: FakeGuest) -> entry::testing::Run {
        let f = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                run(&cx, 0x40).await?;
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

    #[test]
    fn the_first_player_with_a_net_index_is_the_seam() {
        let g = guest(4.0, 3);
        assert_eq!(player_net(&g).unwrap(), Some(1));
        let mut g = guest(4.0, 3);
        g.put_u32(D + 5 * PLAYER + NET, u32::MAX);
        assert_eq!(player_net(&g).unwrap(), None);
        let mut g = FakeGuest::new();
        idle(&mut g);
        assert_eq!(player_net(&g).unwrap(), None);
    }

    #[test]
    fn the_levels_import_from_their_addresses() {
        let mut g = guest(4.0, 3);
        g.put_u8(CHANGED, 2).put_u32(LAST, 77);
        assert_eq!(
            import(&g).unwrap(),
            Net {
                level: 4.0,
                level_at: 9_000,
                count: 3,
                count_at: 9_800,
                changed: true,
                last: 77
            }
        );
    }

    #[test]
    fn no_user_does_nothing() {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x8000, 0x10000).map(LAST & !0xfff, 0x1000);
        idle(&mut g);
        let r = tick(g);
        assert_eq!(r.result, Ok(Ret::new(0, 0)));
        assert!(r.calls.is_empty());
        assert_eq!(r.guest.u32(LAST).unwrap(), 0);
    }

    #[test]
    fn both_levels_scatter_after_the_clock() {
        let r = tick(guest(4.0, 3));
        assert!(r.calls.is_empty(), "3 is not under 2");
        let g = &r.guest;
        assert_eq!(
            (g.f32(LEVEL).unwrap(), g.u32(LEVEL_AT).unwrap()),
            (3.0, 10_000)
        );
        assert_eq!(
            (g.i32(COUNT).unwrap(), g.u32(COUNT_AT).unwrap()),
            (2, 10_000)
        );
        assert_eq!((g.u8(CHANGED).unwrap(), g.u32(LAST).unwrap()), (1, 10_000));
    }

    #[test]
    fn under_the_low_mark_the_net_byte_clears_and_the_update_is_called() {
        let r = tick(guest(1.5, 1));
        assert_eq!(
            r.calls
                .iter()
                .map(|c| (c.target, c.edi))
                .collect::<Vec<_>>(),
            [(NET_UPDATE, Some(1))]
        );
        let g = &r.guest;
        assert_eq!(
            (g.u32(LEVEL).unwrap(), g.u8(NET_BYTES + NET_RECORD).unwrap()),
            (0x3f00_0000, 0)
        );
        assert_eq!(g.i32(COUNT).unwrap(), 0);
    }

    #[test]
    fn too_soon_only_stamps_the_last() {
        let mut g = guest(4.0, 3);
        g.put_u32(LEVEL_AT, 9_600).put_u32(COUNT_AT, 9_950);
        let r = tick(g);
        assert_eq!(
            (r.guest.f32(LEVEL).unwrap(), r.guest.i32(COUNT).unwrap()),
            (4.0, 3)
        );
        assert_eq!(
            (r.guest.u8(CHANGED).unwrap(), r.guest.u32(LAST).unwrap()),
            (0, 10_000)
        );
    }
}
