//! `0x162de0`: the local users' talk counters.

use super::players::{Iter, Skip, first_user, following_user};
use super::timers::VOICE_TALKING;
use super::{R, Rt, USERS};

/// The counters: `0x20` bytes a local user from `0x4e9b38`, a halfword per
/// player slot.
const COUNTERS: u32 = 0x004e_9b38;
/// The network's talking flags: a switch byte and two 32-bit masks per
/// player slot (`0x527108`, `0x5271d0`, `0x527210`), read for a talker.
const SWITCH: u32 = 0x0052_7108;
const MASK_A: u32 = 0x0052_71d0;
const MASK_B: u32 = 0x0052_7210;
/// The two voice switches the check starts with.
const VOICE_ON: u32 = 0x004c_99b8;
const VOICE_READY: u32 = 0x0047_6fcc;

/// `0x162de0`: for each local user with a player, every player other than
/// the user's own with no user slot (`+0x28` is -1) that the network says is
/// talking (`0x53750(index)`, with the voice switches on) and that the
/// user's masks pick (`1 << index` in `[0x5271d0 + 4 * user_slot] |
/// [0x527210 + 4 * user_slot]`) adds one to the user's counter for that
/// player. A counter for a player not talking to the user goes to zero; a
/// user with no counters at all has its `0x20` bytes cleared.
pub async fn talk_counters(rt: Rt<'_>) -> R<()> {
    let cx = rt.cx;
    let m = rt.mem();
    let mut touched: u32 = 0;
    let mut user = cx.read(|mm| first_user(mm))?;
    while user != -1 {
        let me = m.u32(m.u32(USERS)?.wrapping_add(0xc).wrapping_add(4 * user as u32))?;
        let mut talked: u32 = 0;
        let mut it = cx.read(|mm| Iter::new(mm))?;
        while cx.read(|mm| it.next(mm, Skip::Leaving))? {
            let index = it.handle & 0xffff;
            let player = it.cur;
            if it.handle == me || m.u16(player.wrapping_add(0x28))? != 0xffff {
                continue;
            }
            if m.u8(VOICE_ON)? == 0 || m.u8(VOICE_READY)? == 0 {
                continue;
            }
            let talking = cx.call(rt.call(VOICE_TALKING).esi(index)).await?.eax & 0xff != 0;
            if !talking {
                continue;
            }
            let me_slot = me & 0xffff;
            let on = m.u8(SWITCH)? != 0;
            let a = if on { m.u32(MASK_A.wrapping_add(me_slot.wrapping_mul(4)))? } else { 0 };
            let b = if on { m.u32(MASK_B.wrapping_add(me_slot.wrapping_mul(4)))? } else { 0 };
            if (1u32 << (index & 31)) & (a | b) == 0 {
                continue;
            }
            let at = COUNTERS.wrapping_add((((user as u32) << 4).wrapping_add(index)).wrapping_mul(2));
            let n = m.u16(at)?;
            m.set_u16(at, n.wrapping_add(1))?;
            talked |= 1 << (index & 31);
        }
        for slot in 0..16u32 {
            if talked & 0xffff & (1 << slot) == 0 {
                let at = COUNTERS.wrapping_add((((user as u32) << 4).wrapping_add(slot)).wrapping_mul(2));
                m.set_u16(at, 0)?;
            }
        }
        touched |= 1 << user;
        user = cx.read(|mm| following_user(mm, user))?;
    }
    for user in 0..4u32 {
        if touched & 0xffff & (1 << user) == 0 {
            let at = COUNTERS.wrapping_add(0x20 * user);
            for word in 0..8 {
                m.set_u32(at.wrapping_add(4 * word), 0)?;
            }
        }
    }
    Ok(())
}
