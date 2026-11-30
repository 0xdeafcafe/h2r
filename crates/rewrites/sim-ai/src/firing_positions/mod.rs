//! Firing positions (lane 2): `26c000` to `26e3d0`. The sets' functions (`26d9c0` to `26e370`) are in [`sets`].

pub mod sets;
#[cfg(test)]
mod sets_tests;

use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::l2;

const NONE: u32 = u32::MAX;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[(0x26dbd0, "firing_positions::f26dbd0"), (0x26def0, "firing_positions::f26def0")];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];

/// `26dbd0` (`ecx` an actor, `edx` a firing set): the actor takes the firing set (word `+0x3f4`), and the set
/// counts one more taker (the word at its `+0xa`). Nothing when the actor already has it. Retail does not
/// look at the set before it counts it: a none set that differs stops by name where retail writes through
/// the slot `0xffff`.
pub fn f26dbd0(cx: &mut AiCx<'_>, actor: Handle, set: u32) {
    if cx.actor(actor).o3f4() == set {
        return;
    }
    cx.actor_mut(actor).set_o3f4(set);
    let b = &mut l2::firing_set_mut(&mut cx.ai, set).bytes;
    let n = l2::rd16(b, 0xa).wrapping_add(1);
    l2::wr16(b, 0xa, n);
}

/// `26def0` (`eax` an actor, `edi` a firing position's word): the actor's word `+0x3f8` becomes `word`, its
/// counter `+0x3fc` zero, and the firing set the actor held (`+0x3f4`, when it holds one) is let go first
/// (`26dc20`). Nothing when the word is already `word`.
pub async fn f26def0(cx: &mut AiCx<'_>, actor: Handle, word: u32) {
    let (current, set) = {
        let a = cx.actor(actor);
        (a.o3f8(), a.o3f4())
    };
    if current == word {
        return;
    }
    if set != NONE {
        sets::f26dc20(cx, actor).await;
    }
    let a = cx.actor_mut(actor);
    a.set_o3f8(word);
    a.set_o3fc(0);
}
