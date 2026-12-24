//! Firing positions (lane 2): `26c000` to `26e3d0`. The sets' functions (`26d9c0` to `26e370`) are in [`sets`].

pub mod sets;
#[cfg(test)]
mod sets_tests;

use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Args, Entry, Port, Reg, Ret, RetKind, Sig};
use crate::l2;

pub mod eval;

const NONE: u32 = u32::MAX;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[(0x26dbd0, "firing_positions::dynamic_firing_set_attach"), (0x26def0, "firing_positions::actor_dynamic_firing_set_support_object")];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[
    Entry::new(0x26dbd0, Sig::new(&[Reg::Ecx, Reg::Edx], 0, RetKind::None), thunk_dynamic_firing_set_attach).replaces_guest(),
    Entry::new(0x26def0, Sig::new(&[Reg::Eax, Reg::Edi], 0, RetKind::None), thunk_actor_dynamic_firing_set_support_object).replaces_guest(),
];

type Fut<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>>;

/// `26dbd0`.
fn thunk_dynamic_firing_set_attach<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        dynamic_firing_set_attach(cx, Handle::from_raw(args.ecx()), args.edx());
        Ret::none()
    })
}

/// `26def0`.
fn thunk_actor_dynamic_firing_set_support_object<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        actor_dynamic_firing_set_support_object(cx, Handle::from_raw(args.eax()), args.edi()).await;
        Ret::none()
    })
}

/// `26dbd0` (`ecx` an actor, `edx` a firing set): the actor takes the firing set (word `+0x3f4`), and the set
/// counts one more taker (the word at its `+0xa`). Nothing when the actor already has it. Retail does not
/// look at the set before it counts it: a none set that differs stops by name where retail writes through
/// the slot `0xffff`.
pub fn dynamic_firing_set_attach(cx: &mut AiCx<'_>, actor: Handle, set: u32) {
    if cx.actor(actor).o3f4() == set {
        return;
    }
    cx.actor_mut(actor).set_o3f4(set);
    let b = &mut l2::firing_set_mut(cx.ai, set).bytes;
    let n = l2::rd16(b, 0xa).wrapping_add(1);
    l2::wr16(b, 0xa, n);
}

/// `26def0` (`eax` an actor, `edi` a firing position's word): the actor's word `+0x3f8` becomes `word`, its
/// counter `+0x3fc` zero, and the firing set the actor held (`+0x3f4`, when it holds one) is let go first
/// (`26dc20`). Nothing when the word is already `word`.
pub async fn actor_dynamic_firing_set_support_object(cx: &mut AiCx<'_>, actor: Handle, word: u32) {
    let (current, set) = {
        let a = cx.actor(actor);
        (a.o3f8(), a.o3f4())
    };
    if current == word {
        return;
    }
    if set != NONE {
        sets::dynamic_firing_set_discard(cx, actor).await;
    }
    let a = cx.actor_mut(actor);
    a.set_o3f8(word);
    a.set_o3fc(0);
}
