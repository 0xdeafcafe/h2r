//! The weapon's animation readiness `105e80` as a typed kernel
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Weapon update callees"), read at
//! its address with `h2 disasm`.
//!
//! `105e80 (stack: object) -> al`; `ret 4`. With the body's graph handle
//! `+250` and its word `+256` set, it builds two animation records in its
//! frame (`A` at `esp - 0x90`, `B` at `esp - 0xb0`, below the entry's
//! `esp`; the callees take their addresses): `A` by `1caed0`, then the
//! graph lookup `1cb0d0` with the handle; `B` by `1c62f0`; `A`'s word `+68`
//! names the action, which `1c6470` finds (`edx` `0x4201`, the body's `+254`
//! and four nones); `1c6560` is told the body's float `+258` scaled by
//! `[45dcfc]`; `1cb5b0` then runs the callback `105dd0` over `B`. The answer
//! is the negation of bit 3 of `B`'s byte `+11`, and the body's `+258` takes
//! `B`'s float `+1c` scaled by `[45dc6c]`. Any other end resets the graph
//! fields (`105be0`); `A` is always released (`1cb0a0`) once built. The
//! callees stay guest calls.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::NONE;
use crate::callout::Callout;
use crate::damage::guest::GuestMem;

/// The frame: `sub esp, b0` and the four pushes.
pub const FRAME: u32 = 0xc0;
/// `(eax: record) -> eax`, initialises the animation record `A`.
pub const READY_INIT_A: u32 = 0x001c_aed0;
/// `(esi: A, edx: none, edi: graph; stack: 1) -> al`; `ret 4`.
pub const READY_FIND_GRAPH: u32 = 0x001c_b0d0;
/// `(ecx: B)`, initialises the animation record `B`.
pub const READY_INIT_B: u32 = 0x001c_62f0;
/// `(eax: B, ecx: action, edx: 0x4201; stack: the body's +254, four nones) -> al`; `ret 14`.
pub const READY_FIND_ACTION: u32 = 0x001c_6470;
/// `(eax: B; stack: the float)`; `ret 4`.
pub const READY_SET_RATE: u32 = 0x001c_6560;
/// `(ecx: A, edx: B; stack: callback, object) -> al`; `ret 8`.
pub const READY_RUN: u32 = 0x001c_b5b0;
/// The callback `1cb5b0` runs.
pub const READY_CALLBACK: u32 = 0x0010_5dd0;
/// `(eax: object)`, resets the object's graph fields.
pub const READY_RESET: u32 = 0x0010_5be0;
/// `(eax: A)`, releases the animation record `A`.
pub const READY_RELEASE_A: u32 = 0x001c_b0a0;
/// `[45dcfc]` and `[45dc6c]`: the scales of the body's float going in and out.
pub const READY_SCALE_IN: u32 = 0x0045_dcfc;
pub const READY_SCALE_OUT: u32 = 0x0045_dc6c;

/// `105e80`.
pub async fn ready<H: Callout>(h: &mut H, entry_esp: u32, object: u32) -> u8 {
    h.enter(entry_esp.wrapping_sub(FRAME));
    let body = h.body(Datum(object));
    if h.read_u32(body.wrapping_add(0x250)) == NONE || h.read_u16(body.wrapping_add(0x256)) == 0xffff {
        return 0;
    }
    let (a, b) = (entry_esp.wrapping_sub(0x90), entry_esp.wrapping_sub(0xb0));
    let record_a = h.call("ready init a 1caed0", GuestCall::new(READY_INIT_A).eax(a)).await.eax;
    let graph = h.read_u32(body.wrapping_add(0x250));
    let found = h.call("ready find graph 1cb0d0", GuestCall::new(READY_FIND_GRAPH).edx(NONE).esi(record_a).edi(graph).args([1])).await;
    let mut ready = 0u8;
    if found.eax as u8 != 0 {
        h.call("ready init b 1c62f0", GuestCall::new(READY_INIT_B).ecx(b)).await;
        let action = h.read_u32(a.wrapping_add(0x68));
        let word = h.read_u32(body.wrapping_add(0x254));
        if action != NONE {
            let found = GuestCall::new(READY_FIND_ACTION).eax(b).ecx(action).edx(0x4201).args([word, NONE, NONE, NONE, NONE]);
            if h.call("ready find action 1c6470", found).await.eax as u8 != 0 {
                let rate = h.f32_at(body.wrapping_add(0x258)) * h.f32_at(READY_SCALE_IN);
                h.call("ready set rate 1c6560", GuestCall::new(READY_SET_RATE).eax(b).args([rate.to_bits()])).await;
                let run = GuestCall::new(READY_RUN).ecx(record_a).edx(b).args([READY_CALLBACK, object]);
                h.call("ready run 1cb5b0", run).await;
                let flags = h.read_u8(b.wrapping_add(0x11));
                let scaled = h.f32_at(b.wrapping_add(0x1c)) * h.f32_at(READY_SCALE_OUT);
                ready = u8::from((flags >> 3) & 1 == 0);
                h.put_f32(body.wrapping_add(0x258), scaled);
            }
        }
    }
    if ready == 0 {
        h.call("ready reset 105be0", GuestCall::new(READY_RESET).eax(object)).await;
    }
    h.call("ready release a 1cb0a0", GuestCall::new(READY_RELEASE_A).eax(a)).await;
    ready
}
