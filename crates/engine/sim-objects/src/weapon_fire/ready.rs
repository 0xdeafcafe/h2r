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

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};

use super::barrel::words;
use super::{NONE, callee as shared, global as shared_global};
use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::fields::Fields;
use crate::weapon::part::{WeaponTail, tail};

/// The frame: `sub esp, b0` and the four pushes.
pub const FRAME: u32 = 0xc0;
/// Where the animation record `A` (`esp - 0x90`) starts in the frame.
const RECORD_A: u32 = FRAME - 0x90;
/// Where the animation record `B` (`esp - 0xb0`) starts in the frame.
const RECORD_B: u32 = FRAME - 0xb0;

/// The guest functions the readiness test calls.
pub mod callee {
    /// `(eax: record) -> eax`, initialises the animation record `A`.
    pub const INIT_A: u32 = 0x001c_aed0;
    /// `(esi: A, edx: none, edi: graph; stack: 1) -> al`; `ret 4`.
    pub const FIND_GRAPH: u32 = 0x001c_b0d0;
    /// `(ecx: B)`, initialises the animation record `B`.
    pub const INIT_B: u32 = 0x001c_62f0;
    /// `(eax: B, ecx: action, edx: 0x4201; stack: the body's +254, four nones) -> al`; `ret 14`.
    pub const FIND_ACTION: u32 = 0x001c_6470;
    /// `(eax: B; stack: the float)`; `ret 4`.
    pub const SET_RATE: u32 = 0x001c_6560;
    /// `(ecx: A, edx: B; stack: callback, object) -> al`; `ret 8`.
    pub const RUN: u32 = 0x001c_b5b0;
    /// The callback `1cb5b0` runs: [`sound`](super::sound) (typed, `WEAPON_READY_SOUND`).
    pub const CALLBACK: u32 = 0x0010_5dd0;
    /// `(eax: A)`, releases the animation record `A`.
    pub const RELEASE_A: u32 = 0x001c_b0a0;
    /// `(cl: 0, ebx: out; stack: object, marker, count) -> ax; ret 0c`, the marker transforms.
    pub const SOUND_MARKER: u32 = 0x000b_8d30;
}

/// The guest globals the readiness test reads.
pub mod global {
    /// `[45dcfc]`: the scale of the body's float going into the record.
    pub const SCALE_IN: u32 = 0x0045_dcfc;
    /// `[45dc6c]`: the scale of the record's float coming out.
    pub const SCALE_OUT: u32 = 0x0045_dc6c;
}

use callee::*;
use global::*;

guest_layout::layout! {
    /// The animation record `A` the graph lookup fills.
    pub struct RecordA: 0x6c {
        /// The action the graph names.
        ACTION action @ 0x68: u32,
    }
}

guest_layout::layout! {
    /// The animation record `B` the action lookup fills.
    pub struct RecordB: 0x20 {
        /// Flag bits; bit 3 set means the animation is not ready.
        FLAGS flags @ 0x11: u8,
        /// The playback rate, scaled out to the body.
        RATE rate @ 0x1c: f32,
    }
}

/// [`RecordB::FLAGS`] bit 3: the animation is not ready.
const NOT_READY: u8 = 1 << 3;

/// `105e80`.
pub async fn ready<H: Callout>(h: &mut H, entry_esp: u32, object: u32) -> u8 {
    let s = entry_esp.wrapping_sub(FRAME);
    h.enter(s);
    let tail = tail(h.body(Datum(object)));
    if h.field(tail, WeaponTail::GRAPH) == NONE || h.field(tail, WeaponTail::ACTION_HIGH) == 0xffff {
        return 0;
    }
    let (a, b) = (s.wrapping_add(RECORD_A), s.wrapping_add(RECORD_B));
    let record_a = h.call("ready init a 1caed0", GuestCall::new(INIT_A).eax(a)).await.eax;
    let graph = h.field(tail, WeaponTail::GRAPH);
    let found = h.call("ready find graph 1cb0d0", GuestCall::new(FIND_GRAPH).edx(NONE).esi(record_a).edi(graph).args([1])).await;
    let mut ready = 0u8;
    if found.eax as u8 != 0 {
        h.call("ready init b 1c62f0", GuestCall::new(INIT_B).ecx(b)).await;
        let action = h.field(a, RecordA::ACTION);
        let word = h.field(tail, WeaponTail::ACTION);
        if action != NONE {
            let found = GuestCall::new(FIND_ACTION).eax(b).ecx(action).edx(0x4201).args([word, NONE, NONE, NONE, NONE]);
            if h.call("ready find action 1c6470", found).await.eax as u8 != 0 {
                let rate = h.field(tail, WeaponTail::RATE) * h.f32_at(SCALE_IN);
                h.call("ready set rate 1c6560", GuestCall::new(SET_RATE).eax(b).esi(record_a).args([rate.to_bits()])).await;
                let run = GuestCall::new(RUN).ecx(record_a).edx(b).args([CALLBACK, object]);
                h.call("ready run 1cb5b0", run).await;
                let flags = h.field(b, RecordB::FLAGS);
                let scaled = h.field(b, RecordB::RATE) * h.f32_at(SCALE_OUT);
                ready = u8::from(flags & NOT_READY == 0);
                h.set_field(tail, WeaponTail::RATE, scaled);
            }
        }
    }
    if ready == 0 {
        reset(h, object);
    }
    h.call("ready release a 1cb0a0", GuestCall::new(RELEASE_A).eax(a)).await;
    ready
}

/// `105be0 (eax: object) -> eax`: the body's graph fields reset (the words
/// `+254` and `+256` all ones, the float `+258` zero, the handle `+250`
/// none, in that order). `eax` is the body's address.
pub fn reset<H: GuestMem + ?Sized>(h: &mut H, object: u32) -> u32 {
    let body = h.body(Datum(object));
    let tail = tail(body);
    h.set_field(tail, WeaponTail::ACTION_LOW, 0xffff);
    h.set_field(tail, WeaponTail::ACTION_HIGH, 0xffff);
    h.set_field(tail, WeaponTail::RATE, 0.0);
    h.set_field(tail, WeaponTail::GRAPH, NONE);
    body
}

/// The callback's frame: `sub esp, 70` and the three pushes.
pub const SOUND_FRAME: u32 = 0x7c;
/// The event record's marker word that names no marker.
pub const NO_MARKER: u32 = 0x0600_008a;
/// `1.0`, the sound's scale.
const ONE_BITS: u32 = 0x3f80_0000;

guest_layout::layout! {
    /// The callback's marker record the lookup `b8d30` fills.
    pub struct SoundRecord: 0x70 {
        /// The marker's node, zero when none was found.
        NODE node @ 0x00: u16,
        /// The record's first word, the sound start's third argument.
        WORD word @ 0x00: u32,
        /// The vector the sound start takes in `eax` (`[4687a8]`'s when no
        /// marker was found).
        FIRST first @ 0x08: [f32; 3],
        /// The vector the sound start takes in `ecx` (`[468788]`'s when no
        /// marker was found).
        SECOND second @ 0x2c: [f32; 3],
    }
}

guest_layout::layout! {
    /// An animation event ([`sound`] plays its sound).
    pub struct Event: 0x14 {
        /// The event's kind; 1 plays a sound.
        KIND kind @ 0x00: u16,
        /// The sound, none for none.
        SOUND sound @ 0x04: u32,
        /// The marker, none or [`NO_MARKER`] for none.
        MARKER marker @ 0x10: u32,
    }
}

/// A vector's words in guest memory.
const VECTOR: Off<[u32; 3]> = Off::new(0);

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
    if h.field(event, Event::KIND) != 1 || h.field(event, Event::SOUND) == NONE {
        return None;
    }
    let s = entry_esp.wrapping_sub(0x70);
    let marker = h.field(event, Event::MARKER);
    let mut found = false;
    if marker != NONE && marker != NO_MARKER {
        let call = GuestCall::new(SOUND_MARKER).ecx(ecx & !0xff).ebx(s).args([object, marker, 1]);
        found = (h.call("ready sound marker b8d30", call).await.eax as u16 as i16) >= 1;
    }
    if !found {
        // Retail's order: `[468788]`'s vector to `S + 2c`, `[4687a8]`'s to `S + 8`.
        let b = h.read_u32(shared_global::SOUND_ARG_B);
        h.set_field(s, SoundRecord::NODE, 0);
        for i in 0..3 {
            let v = h.element(b, VECTOR, i);
            h.set_element(s, words(SoundRecord::SECOND), i, v);
        }
        let a = h.read_u32(shared_global::SOUND_ARG_A);
        for i in 0..3 {
            let v = h.element(a, VECTOR, i);
            h.set_element(s, words(SoundRecord::FIRST), i, v);
        }
    }
    let word = h.field(s, SoundRecord::WORD);
    let sound = h.field(event, Event::SOUND);
    let call = GuestCall::new(shared::SOUND_START)
        .eax(SoundRecord::FIRST.at(s))
        .ecx(SoundRecord::SECOND.at(s))
        .edx(word)
        .ebx(sound)
        .esi(event)
        .edi(object)
        .args([object, word, ONE_BITS]);
    Some(h.call("ready sound start 189060", call).await.eax)
}
