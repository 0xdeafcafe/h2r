//! Tick phase 25, `0x225730` (`net_flag_decay`), in Rust: for the first
//! local user with a player whose `+0x24` is set, two timed levels fall on
//! the kernel's millisecond clock: the f32 at `0x510a0c` by 1 per
//! `[0x4cf74c]` ms (under `[0x4cf754]` it clears that player's net byte and
//! calls `0x18fe9e`), and the count at `0x510a10` by 1 per `[0x4cf750]` ms.
//!
//! The guest body, whole (`0x225730..0x22587f`). `now` is `0x3314b0`'s
//! `[[0x411690]]` (`KeTickCount`), `P` the player globals `[0x4e8c20]`:
//!
//! | Step | Guest |
//! |---|---|
//! | 1 | the first user `i` of four with `P+0xc+4i` not -1; none: return |
//! | 2 | from it on, the first user whose player (`[[0x4e8c24]+0x44] + 0x21c * (index & 0xffff)`) has `+0x24` not -1; none: return |
//! | 3 | `[0x510a0c] > 0` and `now - [0x502124] > [0x4cf74c]` (unsigned): it falls by `[0x45dbc0]` to no less than 0, `[0x502124] = now`, `[0x510819] = 1`; under `[0x4cf754]`, byte `0x54ed4c + 0xc70 * player[+0x24]` = 0 and `0x18fe9e` (`EDI` = `player[+0x24]`) |
//! | 4 | `(i32) [0x510a10] > 0` and `now - [0x502128] > [0x4cf750]`: it falls by 1 (to 0 at or under 0), `[0x502128] = now`, `[0x510819] = 1` |
//! | 5 | `[0x502130] = now` |
//!
//! `0x18fe9e` is the player's net record update (`0x54e8e0 + 0xc70 i`,
//! through `0x18fd94`, `0x54f40` and `0x64840`): the network's, so a guest
//! call.

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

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

/// The first local user's player with a net index, from step 1 and 2.
fn player(m: &dyn GuestMemory) -> Result<Option<u32>, MemFault> {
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
        if index != u32::MAX && m.u32(record.wrapping_add(NET))? != u32::MAX {
            return Ok(Some(record));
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

/// Step 3: the level's fall; `Some(EDI)` for the net update.
fn level(m: &mut dyn GuestMemory, now: u32, record: u32) -> Result<Option<u32>, MemFault> {
    let level = m.u32(LEVEL)?;
    if !(f32::from_bits(level) > 0.0) {
        return Ok(None);
    }
    if now.wrapping_sub(m.u32(LEVEL_AT)?) <= m.u32(LEVEL_EVERY)? {
        return Ok(None);
    }
    let mut mx = 0x1f80;
    let fell = simd::subss(&mut mx, u128::from(level), m.u32(ONE)?)
        .expect("net_flag_decay: masked SSE") as u32;
    let fell = if f32::from_bits(fell) > 0.0 { fell } else { 0 };
    let low = m.f32(LEVEL_LOW)?;
    m.set_u32(LEVEL_AT, now)?;
    m.set_u32(LEVEL, fell)?;
    m.set_u8(CHANGED, 1)?;
    if !(low > f32::from_bits(fell)) {
        return Ok(None);
    }
    let net = m.u32(record.wrapping_add(NET))?;
    m.set_u8(NET_BYTES.wrapping_add(net.wrapping_mul(NET_RECORD)), 0)?;
    Ok(Some(m.u32(record.wrapping_add(NET))?))
}

/// Steps 4 and 5.
fn count(m: &mut dyn GuestMemory, now: u32) -> Result<(), MemFault> {
    let count = m.i32(COUNT)?;
    if count > 0 && now.wrapping_sub(m.u32(COUNT_AT)?) > m.u32(COUNT_EVERY)? {
        let left = count - 1;
        m.set_u32(COUNT_AT, now)?;
        m.set_u8(CHANGED, 1)?;
        m.set_i32(COUNT, if left <= 0 { 0 } else { left })?;
    }
    m.set_u32(LAST, now)
}

/// The phase in the driver.
pub async fn run(cx: &Cx, reserve: u32, _record: u32) -> Result<(), EntryError> {
    let (now, record) =
        cx.read(|m| -> Result<_, MemFault> { Ok((m.u32(m.u32(CLOCK)?)?, player(m)?)) })?;
    let Some(record) = record else { return Ok(()) };
    if let Some(net) = cx.write(|m| level(m, now, record))? {
        cx.call(
            GuestCall::new(NET_UPDATE)
                .reserve(reserve.wrapping_add(FRAME))
                .edi(net),
        )
        .await?;
    }
    cx.write(|m| count(m, now))?;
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
            |_, _| Regs::default(),
        )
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
    fn no_player_with_a_net_index_does_nothing() {
        let mut g = guest(4.0, 3);
        g.put_u32(D + 5 * PLAYER + NET, u32::MAX);
        let r = tick(g);
        assert!(r.calls.is_empty());
        assert_eq!(r.guest.u32(LAST).unwrap(), 0);
    }

    #[test]
    fn both_levels_fall_on_the_clock() {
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
    fn under_the_low_mark_the_net_update_runs() {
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
