//! The weapon update's holder, fire and counter callees as typed entries
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon update callees"), over
//! `sim_objects::weapon_fire::{owner, fire}`.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `102f70` | `eax` weapon, `ecx` barrel | none |
//! | `106280` | `eax` weapon; stack: word out, byte out | `al` |
//! | `1061c0` | `eax` weapon; stack: handle out, byte out | `al` |
//! | `105fa0` | `ebx` weapon; stack: code | `eax` the feedback's |
//! | `103ce0` | `ecx` weapon; stack: trigger | `eax` the holder notice's, else none |
//! | `103e60` | `eax` weapon; stack: barrel | none |
//! | `103f60` | stack: weapon, barrel | none |
//! | `105e80` | stack: weapon | `al` |
//! | `10d4e0` | `edx` weapon | none |
//! | `102540` | stack: weapon, barrel, deferred | `al` |
//! | `1027b0` | `eax` trigger, `ecx` weapon; stack: three byte pointers | none |
//! | `102100` | `eax` barrel; stack: weapon, two byte pointers | `al` |
//! | `fdd50` | stack: weapon, magazine | `al` |
//! | `fdc70` | stack: weapon, magazine | `al`: the unit action's, else the body with `al` 0 |
//! | `102c60` | `eax` weapon, `esi` magazine; stack: flag byte | `eax` the slot installer's |
//! | `105be0` | `eax` weapon | `eax` the body |
//! | `105dd0` | stack: weapon, frame, event | `eax` the sound start's, else the entry's |
//! | `102fb0` | stack: weapon, barrel word | none |
//! | `ba7f0` | stack: owner, three words | `eax` the sender's, or all ones |

use super::*;
use sim_objects::weapon_fire::{detach, fire as fire_kernel, gate, inputs, magazine, overheat, ready, start, step};

/// `102f70 (eax: weapon, ecx: barrel)`. No caller reads `eax`.
pub async fn weapon_stop(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    owner_kernel::stop(&mut rt, e.eax, e.ecx);
    Ok(Ret::new(e.eax, 0))
}

/// `106280 (eax: weapon; stack: word out, byte out) -> al`; `ret 8`.
pub async fn owner_test(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (word, byte) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let ok = owner_kernel::owner_test(&mut rt, e.eax, word, byte).await;
    Ok(Ret::new(u32::from(ok), 8))
}

/// `1061c0 (eax: weapon; stack: handle out, byte out) -> al`; `ret 8`.
pub async fn owner_link(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (handle, byte) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let ok = owner_kernel::owner_link(&mut rt, e.eax, handle, byte).await;
    Ok(Ret::new(u32::from(ok), 8))
}

/// `105fa0 (ebx: weapon; stack: code)`; `ret 4`.
pub async fn feedback(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let code = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let eax = owner_kernel::notify(&mut rt, e.ebx, code).await;
    Ok(Ret::new(eax, 4))
}

/// `103ce0 (ecx: weapon; stack: trigger) -> eax`; `ret 4`.
pub async fn trigger_fire(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let trigger = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let eax = fire_kernel::fire(&mut rt, e.ecx, trigger).await;
    Ok(Ret::new(eax, 4))
}

/// `103e60 (eax: weapon; stack: barrel)`; `ret 4`. No caller reads `eax`.
pub async fn barrel_recover(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let barrel = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp);
    fire_kernel::recover(&mut rt, e.eax, barrel);
    Ok(Ret::new(e.eax, 4))
}

/// `103f60 (stack: weapon, barrel)`; `ret 8`. No caller reads `eax`.
pub async fn barrel_drain(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (weapon, barrel) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp);
    fire_kernel::drain(&mut rt, weapon, barrel);
    Ok(Ret::new(e.eax, 8))
}

/// `105e80 (stack: weapon) -> al`; `ret 4`.
pub async fn weapon_ready(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let weapon = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(ready::FRAME));
    let al = ready::ready(&mut rt, e.esp, weapon).await;
    Ok(Ret::new(u32::from(al), 4))
}

/// `10d4e0 (edx: weapon)`. `eax` is the last callee's, which no caller reads.
pub async fn weapon_detached(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(detach::FRAME));
    detach::detached(&mut rt, e.esp, e.edx).await;
    Ok(Ret::new(e.eax, 0))
}

/// `102540 (stack: weapon, barrel, deferred byte) -> al`; `ret 0c`.
pub async fn weapon_start(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (weapon, barrel, deferred) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(start::FRAME));
    let ok = start::start(&mut rt, e.esp, weapon, barrel, deferred).await;
    Ok(Ret::new(u32::from(ok), 12))
}

/// `1027b0 (eax: trigger, ecx: weapon; stack: first, second, third)`; `ret 0c`. `eax` is a leftover no caller reads.
pub async fn weapon_inputs(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let out = [cx.arg(0)?, cx.arg(1)?, cx.arg(2)?];
    let mut rt = Rt::new(&cx, e.esp);
    inputs::inputs(&mut rt, e.eax, e.ecx, out);
    Ok(Ret::new(e.eax, 12))
}

/// `102100 (eax: barrel; stack: weapon, first, second) -> al`; `ret 0c`.
pub async fn barrel_gate(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (weapon, first, second) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
    let mut rt = Rt::new(&cx, e.esp);
    let al = gate::gate(&mut rt, e.eax, weapon, first, second);
    Ok(Ret::new(u32::from(al), 12))
}

/// `fdd50 (stack: weapon, magazine) -> al`; `ret 8`.
pub async fn magazine_tick(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (weapon, slot) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(magazine::FRAME));
    let al = magazine::tick(&mut rt, e.esp, weapon, slot).await;
    Ok(Ret::new(u32::from(al), 8))
}

/// `fdc70 (stack: weapon, magazine) -> al`; `ret 8`. `eax` is the unit
/// action's, else the body's address with `al` 0.
pub async fn magazine_notice(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (weapon, slot) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let eax = magazine::notice(&mut rt, weapon, slot).await;
    Ok(Ret::new(eax, 8))
}

/// `102c60 (eax: weapon, esi: magazine; stack: flag byte) -> eax`; `ret 4`.
pub async fn magazine_finish(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let flag = cx.arg(0)? as u8;
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let eax = magazine::finish(&mut rt, e.eax, e.esi, flag).await;
    Ok(Ret::new(eax, 4))
}

/// `105be0 (eax: weapon) -> eax`, the body's address.
pub async fn ready_reset(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    Ok(Ret::new(ready::reset(&mut rt, e.eax), 0))
}

/// `105dd0 (stack: weapon, frame, event) -> eax`; `ret 0c`. `eax` is the
/// sound start's, or the entry's when no sound plays.
pub async fn ready_sound(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (weapon, event) = (cx.arg(0)?, cx.arg(2)?);
    // The frame, and the three stack words of its callees below it.
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(ready::SOUND_FRAME + 0xc));
    let eax = ready::sound(&mut rt, e.esp, e.ecx, weapon, event).await;
    Ok(Ret::new(eax.unwrap_or(e.eax), 12))
}

/// `102fb0 (stack: weapon, barrel word)`; `ret 8`. No caller reads `eax`.
pub async fn trigger_step(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (weapon, barrel) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(step::FRAME));
    step::step(&mut rt, e.esp, weapon, barrel).await;
    Ok(Ret::new(e.eax, 8))
}

/// `ba7f0 (stack: owner, a, b, c) -> eax`; `ret 10`.
pub async fn overheat_effect(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (owner, a, b, c) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(overheat::FRAME));
    let eax = overheat::overheat(&mut rt, e.esp, owner, a, b, c).await;
    Ok(Ret::new(eax, 16))
}
