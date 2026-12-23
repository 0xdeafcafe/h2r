//! The item contact `0x10c880` (`ITEM_CONTACT`) as a typed kernel over a
//! [`Callout`], transcribed from the disassembly
//! (docs/engine/sim-objects/object-update.md, "The item follow"): the
//! effect and the sound of an item's hit, which the follow reports for
//! every hit before it answers it.
//!
//! The velocity (`ecx`) is copied to the frame's `+18` and `1201a0` weighs
//! it against the vector `[4687bc]`; a third of its `xmm0`, clamped to
//! `0..1`, is the strength (`+0c`). With the definition's effect `+58` not
//! none, `188180` plays it at J's record (`esi`: its point `+8`, normal
//! `+28`, surface word `+24`) with the smaller of the definitions' `+1a`
//! bytes (the item's, and the hit object's for a record of kind 4). With
//! its sound `+100` not none, the sound record at `+24` (the next
//! position, `188dd0`'s material for the normal, the zero vector
//! `[4687a4]` and the body's `+28` and `+2c`) goes to `1895f0` at the
//! strength.
//!
//! The frame is retail's, `0x48` bytes below the entry's `ESP` (after
//! `sub esp, 3c` and three pushes). Every callee is one guest call at the
//! `ESP` retail's call gives it, with the registers it has there; `edx`
//! and `xmm5` live across `188dd0`, which keeps them, as retail's code
//! assumes.

use guest_layout::entry::GuestCall;
use guest_layout::{DatumArray, ObjectHeader, TagEntry, points};
use sim_tags::generated::layout::{Item, Obje};

use super::follow::{above, mul};
use crate::callout::Callout;
use crate::fields::Fields;
use crate::object_core::ObjectCore;

/// The frame below the entry's `ESP`.
pub const FRAME: u32 = 0x48;

guest_layout::layout! {
    /// The frame's slots, from `E - 48`.
    struct Frame: 0x48 {
        /// The strength.
        STRENGTH strength @ 0x0c: f32,
        /// The definition.
        DEFINITION definition @ 0x10: u32,
        /// The definition's material effect.
        EFFECT effect @ 0x14: u32,
        /// The velocity's copy.
        VELOCITY velocity @ 0x18: u32,
        /// The sound record: the next position (`+0`), the material (`+c`),
        /// the zero vector (`+10`) and the body's location (`+1c`, `+20`).
        SOUND sound @ 0x24: u32,
    }
}

guest_layout::layout! {
    /// The sound record `1895f0` is handed, in the frame.
    struct SoundRecord: 0x24 {
        /// The next position.
        POSITION position @ 0x00: u32,
        /// The material `188dd0` answers for the normal.
        MATERIAL material @ 0x0c: u32,
        /// The zero vector.
        ZERO zero @ 0x10: u32,
        /// The body's location words.
        LOCATION location @ 0x1c: u32,
    }
}

guest_layout::layout! {
    /// The collision record the follow hands in (`esi`).
    struct Hit: 0x44 {
        /// The record's kind; 4 is a hit on an object.
        KIND kind @ 0x00: u32,
        /// The point of contact.
        POINT point @ 0x08: [f32; 3],
        /// The record's words handed to the effect (`+1c`).
        EFFECT_ARGUMENT effect_argument @ 0x1c: u32,
        /// The surface of the hit.
        SURFACE surface @ 0x24: u16,
        /// The surface normal.
        NORMAL normal @ 0x28: [f32; 3],
        /// The object hit.
        OBJECT object @ 0x40: u32,
    }
}

/// The guest functions the kernel calls.
pub mod callee {
    /// `eax` `&velocity`, `ecx` the vector `[4687bc]`: `xmm0`.
    pub const WEIGH_VELOCITY: u32 = 0x0012_01a0;
    /// `eax` `&point`, `ecx` `&normal`, `edx` the effect; `(effect,
    /// object, byte + 10, byte, surface, &velocity, &record[1c],
    /// strength)`; `ret 0x20`.
    pub const PLAY_EFFECT: u32 = 0x0018_8180;
    /// `eax` `&normal`: `eax` the material.
    pub const SURFACE_MATERIAL: u32 = 0x0018_8dd0;
    /// `edx` `&record`, `xmm0` the strength; `(sound)`; `ret 4`
    /// (`SOUND_START_AT_POINT`).
    pub const START_SOUND: u32 = 0x0018_95f0;
}

/// The image's words, by address.
pub mod global {
    /// The tag entries' table.
    pub const TAG_ENTRIES: u32 = guest_layout::points::TAG_ENTRIES.base;
    /// The vector `1201a0` weighs the velocity against (`[4687bc]`).
    pub const WEIGH_VECTOR: u32 = 0x0046_87bc;
    /// The zero vector (`[4687a4]`).
    pub const ZERO_VECTOR: u32 = 0x0046_87a4;
}

pub use callee::*;
pub use global::*;

/// Every guest function the kernel calls.
pub const GUEST_CALLS: &[u32] = &[callee::WEIGH_VELOCITY, callee::PLAY_EFFECT, callee::SURFACE_MATERIAL, callee::START_SOUND];

const NONE: u32 = u32::MAX;
/// The hit record's kind for a hit on an object.
const HIT_OBJECT: u32 = 4;
/// `[45dc64]`, `1/3`, and `[45dbc0]`, `1.0`.
const THIRD: u32 = 0x3eaa_aaab;
const ONE: u32 = 0x3f80_0000;

/// `0x10c880 (velocity: ecx, record: esi, object: stack 0, next: stack 1)
/// -> eax`; `ret 8`. `esp` is the entry's. Its `eax`: the last callee's,
/// or the effect word (none) when neither plays.
pub async fn contact<H: Callout>(h: &mut H, esp: u32, velocity: u32, record: u32, object: u32, next: u32) -> u32 {
    let f = esp.wrapping_sub(FRAME);
    h.enter(f);
    let tags = h.read_u32(global::TAG_ENTRIES);
    let headers = h.field(h.read_u32(points::OBJECTS.base), DatumArray::DATA);
    // An object's body and its definition's tag data.
    let definition_of = |h: &H, handle: u32| {
        let body = h.field(headers.wrapping_add((handle & 0xffff).wrapping_mul(ObjectHeader::SIZE)), ObjectHeader::BODY);
        let tag = h.field(body, ObjectCore::DEFINITION).raw() & 0xffff;
        (body, h.field(tags.wrapping_add(tag << 4), TagEntry::ADDRESS))
    };
    let (body, definition) = definition_of(&*h, object);
    let v = [0, 4, 8].map(|o| h.read_u32(velocity.wrapping_add(o)));
    let copy = Frame::VELOCITY.at(f);
    h.write_u32(copy, v[0]);
    h.set_field(f, Frame::DEFINITION, definition);
    let vector = h.read_u32(global::WEIGH_VECTOR);
    h.write_u32(copy.wrapping_add(8), v[2]);
    h.write_u32(copy.wrapping_add(4), v[1]);
    let call = GuestCall::new(callee::WEIGH_VELOCITY).eax(copy).ecx(vector).edx(v[1]).ebx(body).esi(record).edi(headers);
    let weight = f32::from_bits(h.call("item contact 1201a0", call).await.xmm0 as u32);

    // `10c8d9`: a third, clamped to `0..1`.
    let one = f32::from_bits(ONE);
    let mut strength = mul(weight, f32::from_bits(THIRD));
    h.put_f32(Frame::STRENGTH.at(f), strength);
    if above(0.0, strength) {
        strength = 0.0;
        h.put_f32(Frame::STRENGTH.at(f), strength);
    } else if above(strength, one) {
        strength = one;
        h.put_f32(Frame::STRENGTH.at(f), strength);
    }

    let effect = h.field(definition, Obje::MATERIAL_EFFECTS).raw();
    h.set_field(f, Frame::EFFECT, effect);
    let mut eax = effect;
    let mut edi = headers;
    if effect != NONE {
        let mine = h.field(definition, Obje::EFFECT_SIZE_CLASS);
        let byte = if h.field(record, Hit::KIND) == HIT_OBJECT {
            let (_, other) = definition_of(&*h, h.field(record, Hit::OBJECT));
            let theirs = h.field(other, Obje::EFFECT_SIZE_CLASS);
            if mine > theirs { theirs } else { mine }
        } else {
            mine
        };
        let byte = u32::from(byte);
        let bits = h.read_u32(Frame::STRENGTH.at(f));
        edi = u32::from(h.field(record, Hit::SURFACE));
        let effect = h.field(f, Frame::EFFECT);
        let call = GuestCall::new(callee::PLAY_EFFECT)
            .eax(Hit::POINT.at(record))
            .ecx(Hit::NORMAL.at(record))
            .edx(effect)
            .ebx(body)
            .esi(record)
            .edi(edi)
            .args([effect, object, byte + 10, byte, edi, copy, Hit::EFFECT_ARGUMENT.at(record), bits]);
        eax = h.call("item contact 188180", call).await.eax;
        strength = h.f32_at(Frame::STRENGTH.at(f));
    }

    // `10c986`.
    if h.field(definition, Item::COLLISION_SOUND).raw() != NONE {
        let n = [0, 4, 8].map(|o| h.read_u32(next.wrapping_add(o)));
        let sound = Frame::SOUND.at(f);
        h.write_u32(SoundRecord::POSITION.at(sound), n[0]);
        h.write_u32(SoundRecord::POSITION.at(sound).wrapping_add(8), n[2]);
        h.write_u32(SoundRecord::POSITION.at(sound).wrapping_add(4), n[1]);
        let call = GuestCall::new(callee::SURFACE_MATERIAL)
            .eax(Hit::NORMAL.at(record))
            .ecx(n[1])
            .edx(definition)
            .ebx(body)
            .esi(record)
            .edi(edi);
        let material = h.call("item contact 188dd0", call).await.eax;
        let zero = h.read_u32(global::ZERO_VECTOR);
        let tag = h.field(definition, Item::COLLISION_SOUND).raw();
        h.write_u32(SoundRecord::MATERIAL.at(sound), material);
        let z = [0, 4, 8].map(|o| h.read_u32(zero.wrapping_add(o)));
        h.write_u32(SoundRecord::ZERO.at(sound), z[0]);
        h.write_u32(SoundRecord::ZERO.at(sound).wrapping_add(4), z[1]);
        let location = ObjectCore::LOCATION.at(body);
        let (b28, b2c) = (h.read_u32(location), h.read_u32(location.wrapping_add(4)));
        h.write_u32(SoundRecord::ZERO.at(sound).wrapping_add(8), z[2]);
        h.write_u32(SoundRecord::LOCATION.at(sound), b28);
        h.write_u32(SoundRecord::LOCATION.at(sound).wrapping_add(4), b2c);
        let call = GuestCall::new(callee::START_SOUND)
            .eax(b28)
            .ecx(b2c)
            .edx(sound)
            .ebx(body)
            .esi(record)
            .edi(edi)
            .xmm0(u128::from(strength.to_bits()))
            .args([tag]);
        eax = h.call("item contact 1895f0", call).await.eax;
    }
    eax
}
