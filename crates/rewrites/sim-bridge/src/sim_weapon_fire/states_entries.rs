//! The weapon update's state callees as typed entries
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), over
//! `sim_objects::weapon_fire::states`. Their guest callees are the holder's
//! notice `c86e0`, the state setter `1058b0` and the effect start `1039a0`
//! (the last two typed entries, reached through their hooks).
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `103a90` | `eax` weapon; stack: trigger | `al` may fire |
//! | `103b10`, `103b70`, `103bd0` | `eax` weapon; stack: trigger | `eax` the holder's notice, else none |
//! | `105740` | `eax` weapon | `eax` the body |
//! | `105800` | `ecx` weapon | `eax` the setter's, else the state |
//! | `105840` | `ecx` weapon | `eax` the effect start's, else the last word read |

use super::*;
use sim_objects::weapon_fire::states;

/// `103a90 (eax: weapon; stack: trigger) -> al`; `ret 4`.
pub async fn can_fire(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let trigger = cx.arg(0)?;
    let rt = Rt::new(&cx, e.esp);
    let al = states::can_fire(&rt, e.eax, trigger);
    Ok(Ret::new(u32::from(al), 4))
}

async fn mark(cx: Cx, state: u8, with_word: bool) -> EntryResult {
    let e = cx.entry();
    let trigger = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let eax = states::mark_trigger(&mut rt, e.eax, trigger, state, with_word).await;
    Ok(Ret::new(eax, 4))
}

/// `103b10 (eax: weapon; stack: trigger)`; `ret 4`.
pub async fn mark_3(cx: Cx) -> EntryResult {
    mark(cx, 3, false).await
}

/// `103b70 (eax: weapon; stack: trigger)`; `ret 4`.
pub async fn mark_7(cx: Cx) -> EntryResult {
    mark(cx, 7, false).await
}

/// `103bd0 (eax: weapon; stack: trigger)`; `ret 4`.
pub async fn mark_6(cx: Cx) -> EntryResult {
    mark(cx, 6, true).await
}

/// `105740 (eax: weapon)`.
pub async fn flash(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    let eax = states::flash(&mut rt, e.eax);
    Ok(Ret::new(eax, 0))
}

/// `105800 (ecx: weapon)`.
pub async fn reset_state(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let eax = states::reset(&mut rt, e.ecx).await;
    Ok(Ret::new(eax, 0))
}

/// `105840 (ecx: weapon)`.
pub async fn idle_effect(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let eax = states::idle_effect(&mut rt, e.ecx).await;
    Ok(Ret::new(eax, 0))
}
