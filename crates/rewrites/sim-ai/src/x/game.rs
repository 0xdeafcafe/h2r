//! `x::game`: allegiance and game time, typed over the game store where it holds the data
//! and through [`Host`](super::Host) where a virtual call picks the code.

use super::{Word, call};
use crate::cx::AiCx;
use crate::fp;

/// `bfe60` (`edx` a bit index, stack 0 the pair table at `[0x4f55ec] + 0xc4`): whether the bit
/// is set. The table is the game store's second pair table (`sim_game::timers::State`).
pub fn fbfe60(cx: &mut AiCx, index: i32) -> bool {
    let words = &cx.game.timers.pairs_b;
    let word = words.get((index >> 5) as usize).copied();
    match word {
        Some(w) => w >> (index & 31) & 1 != 0,
        None => panic!("sim-ai: pair bit {index} lies outside the 16x16 table"),
    }
}

/// `15e020` (stack 0 and 1 two teams, `ret 8`): the game engine's own allegiance test, a virtual call
/// through the engine object for the running game type (`[0x55e4d0 + [0x4e9ae8]+0xc14 * 4]`). The
/// arguments are the whole stack words the caller pushed: a team's low word is the team, and its high
/// word is whatever the caller's register held (`265d30`'s is the reference's salt).
pub async fn f15e020(cx: &mut AiCx<'_>, a: impl Word, b: impl Word) -> bool {
    call(cx, 0x15e020, &[], &[a.word(), b.word()]).await.eax as u8 != 0
}

/// `20f040` (`ax` a team, `eax` the whole word the caller held): whether a clump's team counts for the side
/// the clump queries test. Team 1 and none are told first (0 and 1); in mode 1 the team's pair with 1 is the
/// bit `team * 16 + 1` of the game store's first pair table, set meaning 0 (a team outside 0 to 15 is 1); in
/// mode 2 it is `15e020(eax, 1)`, whose result is the answer; in any other mode it is 1. The mode 2 call is
/// made with the whole `eax`: a caller that sign extended the team passes it so.
pub async fn f20f040(cx: &mut AiCx<'_>, eax: u32) -> bool {
    let team = eax as u16 as i16;
    if team == 1 {
        return false;
    }
    if team == -1 {
        return true;
    }
    match cx.engine_mode() {
        1 => {
            if !(0..16).contains(&team) {
                return true;
            }
            let index = i32::from(team) * 16 + 1;
            let word = cx.game.timers.pairs_a.get((index >> 5) as usize).copied();
            match word {
                Some(w) => w >> (index & 31) & 1 == 0,
                None => panic!("sim-ai: pair bit {index} lies outside the 16x16 table"),
            }
        }
        2 => f15e020(cx, eax, 1u32).await,
        _ => true,
    }
}

/// `1df560` (`cx` a team, `si` another): whether the two stand apart. A team of none stands apart
/// from any; in mode 1 the pair is the clear bit `a * 16 + b` of `bfe60`'s table (both under 16,
/// else apart); in mode 2 it is `15e020(a, b)`; in any other mode the teams differ.
pub async fn f1df560(cx: &mut AiCx<'_>, a: i16, b: i16) -> bool {
    if a == -1 || b == -1 {
        return true;
    }
    match cx.engine_mode() {
        1 => {
            if !(0..16).contains(&a) || !(0..16).contains(&b) {
                return true;
            }
            !fbfe60(cx, i32::from(a) * 16 + i32::from(b))
        }
        2 => f15e020(cx, a, b).await,
        _ => a != b,
    }
}

/// `1469f0` (stack 0 a float): the whole ticks of `scale` seconds-worth: the tick rate as a float
/// times `scale`, stored as an `f32` and rounded to an integer by the x87 at the game's control word.
pub fn f1469f0(cx: &mut AiCx, scale: f32) -> i32 {
    let product = f32::from(cx.tick.rate_hz as i16) * scale;
    let x = fp::x87();
    x.fist32(fp::ld(&x, product))
}

/// `6b380`: whether this machine sends unit controls over the network. False under `TickInput`
/// (docs/rewrites/sim-ai/ai-port-plan.md, "Interfaces"; **S**).
pub fn net_unit_control_wanted(_cx: &mut AiCx) -> bool {
    false
}

/// `690d0` (`ecx` the session, `edx` a slot, stack 0 the packet): the network send of a unit control.
/// Not ported: it is reached only while [`net_unit_control_wanted`] holds, which it never does here.
pub fn f690d0(_cx: &mut AiCx, _packet: &crate::records::UnitControl) {}

/// `210850` (`eax` a pointer to three floats, written, `esi` a pointer to a scenario point of four words):
/// the point's place in the world: its three floats when its word `+0xc` is none, else carried by the
/// frame that word names.
pub async fn f210850(cx: &mut AiCx<'_>, point: [u32; 4]) -> [f32; 3] {
    crate::path::refs::f210850(cx, located(point)).await
}

/// A scenario point of four words as the port holds it: the floats, and the word at `+0xc` as the sector (all ones for
/// the world's own frame).
pub fn located(point: [u32; 4]) -> crate::path::refs::Located {
    crate::path::refs::Located { point: [f32::from_bits(point[0]), f32::from_bits(point[1]), f32::from_bits(point[2])], sector: point[3] as u16 as i16 }
}

/// `210a30` (`eax` and `edi` two scenario points of four words, read; the answer in `xmm0`): the squared distance
/// between the two places; the points are compared as they are when they name the same frame (word `+0xc`).
pub async fn f210a30(cx: &mut AiCx<'_>, a: [u32; 4], b: [u32; 4]) -> f32 {
    use crate::entry::{Mem, Reg, Slot};
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Eax), &a)), Some(Mem::new(Slot::Reg(Reg::Edi), &b))];
    super::call_mem(cx, 0x210a30, &[], &[], &mut mem).await.float
}
