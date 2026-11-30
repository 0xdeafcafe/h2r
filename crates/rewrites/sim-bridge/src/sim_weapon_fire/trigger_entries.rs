//! The trigger and barrel callees of the weapon update as typed entries
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), over
//! `sim_objects::weapon_fire::triggers`.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `102d60` | `eax` weapon, `ecx` trigger | `eax` the overheat state's |
//! | `102e10` | `eax` weapon, `edx` trigger | none |
//! | `102f10` | `eax` weapon, `edx` trigger | none |
//! | `103dd0` | `eax` weapon; stack: barrel | none |
//! | `104030` | `esi` weapon | `eax` the deletion's |
//!
//! No caller reads `eax` of the ones that answer none.

use super::*;

/// `102d60 (eax: weapon, ecx: trigger)`.
pub async fn trigger_arm(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let eax = triggers::arm(&mut rt, e.eax, e.ecx).await;
    Ok(Ret::new(eax, 0))
}

/// `102e10 (eax: weapon, edx: trigger)`.
pub async fn trigger_release(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    triggers::release(&mut rt, e.eax, e.edx);
    Ok(Ret::new(e.eax, 0))
}

/// `102f10 (eax: weapon, edx: trigger)`.
pub async fn trigger_dispatch(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    triggers::dispatch(&mut rt, e.eax, e.edx).await;
    Ok(Ret::new(e.eax, 0))
}

/// `103dd0 (eax: weapon; stack: barrel)`; `ret 4`.
pub async fn barrel_clear(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let barrel = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp);
    triggers::barrel_clear(&mut rt, e.eax, barrel);
    Ok(Ret::new(e.eax, 4))
}

/// `103c40 (eax: weapon; stack: trigger)`; `ret 4`.
pub async fn trigger_charge(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let trigger = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let eax = triggers::charge(&mut rt, e.eax, trigger).await;
    Ok(Ret::new(eax, 4))
}

/// `1023d0 (eax: barrel; stack: object) -> al`; `ret 4`.
pub async fn barrel_magazine(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let ok = triggers::magazine_start(&mut rt, e.eax, object).await;
    Ok(Ret::new(u32::from(ok), 4))
}

/// `104030 (esi: weapon) -> eax`.
pub async fn destroy(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let eax = triggers::destroy(&mut rt, e.esi).await;
    Ok(Ret::new(eax, 0))
}
