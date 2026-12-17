//! The weapon's animation readiness `105e80` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon update callees"), read at
//! its address with `h2 disasm`.
//!
//! `105e80 (stack: object) -> al`; `ret 4`. With the body's graph handle
//! `+250` and its word `+256` set, it builds two animation records in its
//! frame (`A` at `esp - 0x90`, `B` at `esp - 0xb0`, below the entry's
//! `esp`; the callees take their addresses): `A` by `1caed0`, then the
//! graph lookup `1cb0d0` with the handle; `B` by `1c62f0`; `A`'s word `+68`
//! names the action, which `1c6470` finds (`edx` `0x4201`, the body's `+254`
//! and four nones); `1c6560` is told the body's float `+258` scaled by
//! `[45dcfc]`; `1cb5b0` then runs the event callback `105dd0` over `B`. The
//! answer is the negation of bit 3 of `B`'s byte `+11`, and the body's
//! `+258` takes `B`'s float `+1c` scaled by `[45dc6c]`. Any other end
//! resets the graph fields ([`reset`], `105be0`, called as Rust); `A` is
//! always released (`1cb0a0`) once built. The animation callees stay guest
//! calls.
//!
//! The callback `105dd0` ([`sound`]) is a kernel here too: the animation
//! manager's event dispatch (`engine::animation_manager::dispatch`) calls it
//! by the pointer `ready` hands `1cb5b0`, and reaches it through its hook.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::{NONE, addr};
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
/// The callback `1cb5b0` runs: [`sound`] (typed, `WEAPON_READY_SOUND`).
pub const READY_CALLBACK: u32 = 0x0010_5dd0;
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
                h.call("ready set rate 1c6560", GuestCall::new(READY_SET_RATE).eax(b).esi(record_a).args([rate.to_bits()])).await;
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
        reset(h, object);
    }
    h.call("ready release a 1cb0a0", GuestCall::new(READY_RELEASE_A).eax(a)).await;
    ready
}

/// `105be0 (eax: object) -> eax`: the body's graph fields reset (the words
/// `+254` and `+256` all ones, the float `+258` zero, the handle `+250`
/// none, in that order). `eax` is the body's address.
pub fn reset<H: GuestMem + ?Sized>(h: &mut H, object: u32) -> u32 {
    let body = h.body(Datum(object));
    h.write_u16(body.wrapping_add(0x254), 0xffff);
    h.write_u16(body.wrapping_add(0x256), 0xffff);
    h.put_f32(body.wrapping_add(0x258), 0.0);
    h.write_u32(body.wrapping_add(0x250), NONE);
    body
}

/// The callback's frame: `sub esp, 70` and the three pushes.
pub const SOUND_FRAME: u32 = 0x7c;
/// The event record's marker word that names no marker.
pub const NO_MARKER: u32 = 0x0600_008a;
/// `(cl: 0, ebx: out; stack: object, marker, count) -> ax; ret 0c`, the marker transforms.
pub const SOUND_MARKER: u32 = 0x000b_8d30;
/// `1.0`, the sound's scale.
const ONE_BITS: u32 = 0x3f80_0000;

/// `105dd0 (stack: object, frame, event) -> eax`; `ret 0c`: an animation
/// event's sound. `ecx` is the entry's (its low byte cleared for the marker
/// lookup). Only an event of kind 1 (word `+0`) with a sound (`+4`) plays:
/// the marker `+10` (none and `0x600008a` name none) is looked up into the
/// `0x70`-byte record at `S = esp - 0x70` (`b8d30`, one record); without
/// one found, `S`'s word `+0` is 0 and its vectors `+8` and `+2c` are
/// `[4687a8]`'s and `[468788]`'s. The sound start `189060` takes the
/// object, `S`'s dword `+0` (the word above the zero is the frame's own)
/// and 1.0, with `eax` `S + 8`, `ecx` `S + 2c` and `ebx` the sound. `None`
/// when no sound plays (`eax` is the entry's), else the start's `eax`.
pub async fn sound<H: Callout>(h: &mut H, entry_esp: u32, ecx: u32, object: u32, event: u32) -> Option<u32> {
    h.enter(entry_esp.wrapping_sub(SOUND_FRAME));
    if h.read_u16(event) != 1 || h.read_u32(event.wrapping_add(4)) == NONE {
        return None;
    }
    let s = entry_esp.wrapping_sub(0x70);
    let marker = h.read_u32(event.wrapping_add(0x10));
    let mut found = false;
    if marker != NONE && marker != NO_MARKER {
        let call = GuestCall::new(SOUND_MARKER).ecx(ecx & !0xff).ebx(s).args([object, marker, 1]);
        found = (h.call("ready sound marker b8d30", call).await.eax as u16 as i16) >= 1;
    }
    if !found {
        // Retail's order: `[468788]`'s vector to `S + 2c`, `[4687a8]`'s to `S + 8`.
        let b = h.read_u32(addr::SOUND_ARG_B);
        h.write_u16(s, 0);
        for i in 0..3 {
            let v = h.read_u32(b.wrapping_add(4 * i));
            h.write_u32(s.wrapping_add(0x2c + 4 * i), v);
        }
        let a = h.read_u32(addr::SOUND_ARG_A);
        for i in 0..3 {
            let v = h.read_u32(a.wrapping_add(4 * i));
            h.write_u32(s.wrapping_add(8 + 4 * i), v);
        }
    }
    let word = h.read_u32(s);
    let sound = h.read_u32(event.wrapping_add(4));
    let call = GuestCall::new(addr::SOUND_START)
        .eax(s.wrapping_add(8))
        .ecx(s.wrapping_add(0x2c))
        .edx(word)
        .ebx(sound)
        .esi(event)
        .edi(object)
        .args([object, word, ONE_BITS]);
    Some(h.call("ready sound start 189060", call).await.eax)
}
