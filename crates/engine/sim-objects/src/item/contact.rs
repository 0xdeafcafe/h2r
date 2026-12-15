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

use super::follow::{above, mul};
use crate::callout::Callout;

/// The frame below the entry's `ESP`.
pub const FRAME: u32 = 0x48;

/// The frame's slots.
pub mod slot {
    /// The strength.
    pub const STRENGTH: u32 = 0x0c;
    /// The definition.
    pub const DEFINITION: u32 = 0x10;
    /// The definition's effect `+58`.
    pub const EFFECT: u32 = 0x14;
    /// The velocity's copy.
    pub const VELOCITY: u32 = 0x18;
    /// The sound record: the next position, the material, the zero vector
    /// and the body's `+28` and `+2c`.
    pub const SOUND: u32 = 0x24;
}
use slot::*;

/// The guest functions the kernel calls.
pub mod addr {
    /// `eax` `&velocity`, `ecx` the vector `[4687bc]`: `xmm0`.
    pub const WEIGH: u32 = 0x0012_01a0;
    /// `eax` `&point`, `ecx` `&normal`, `edx` the effect; `(effect,
    /// object, byte + 10, byte, surface, &velocity, &record[1c],
    /// strength)`; `ret 0x20`.
    pub const EFFECT: u32 = 0x0018_8180;
    /// `eax` `&normal`: `eax` the material.
    pub const MATERIAL: u32 = 0x0018_8dd0;
    /// `edx` `&record`, `xmm0` the strength; `(sound)`; `ret 4`
    /// (`SOUND_START_AT_POINT`).
    pub const SOUND: u32 = 0x0018_95f0;
}

/// Every guest function the kernel calls.
pub const GUEST_CALLS: &[u32] = &[addr::WEIGH, addr::EFFECT, addr::MATERIAL, addr::SOUND];

const NONE: u32 = u32::MAX;
const OBJECTS: u32 = 0x004e_0300;
const TAG_ENTRIES: u32 = 0x004e_3b44;
/// The vector `1201a0` weighs the velocity against (`[4687bc]`).
const WEIGH_VECTOR: u32 = 0x0046_87bc;
/// The zero vector (`[4687a4]`).
const ZERO_VECTOR: u32 = 0x0046_87a4;
/// `[45dc64]`, `1/3`, and `[45dbc0]`, `1.0`.
const THIRD: u32 = 0x3eaa_aaab;
const ONE: u32 = 0x3f80_0000;

/// `0x10c880 (velocity: ecx, record: esi, object: stack 0, next: stack 1)
/// -> eax`; `ret 8`. `esp` is the entry's. Its `eax`: the last callee's,
/// or the effect word (none) when neither plays.
pub async fn contact<H: Callout>(h: &mut H, esp: u32, velocity: u32, record: u32, object: u32, next: u32) -> u32 {
    let f = esp.wrapping_sub(FRAME);
    h.enter(f);
    let tags = h.read_u32(TAG_ENTRIES);
    let headers = h.read_u32(h.read_u32(OBJECTS).wrapping_add(0x44));
    let definition_of = |h: &H, handle: u32| {
        let body = h.read_u32(headers.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(8));
        (body, h.read_u32(((h.read_u32(body) & 0xffff) << 4).wrapping_add(tags).wrapping_add(8)))
    };
    let (body, definition) = definition_of(&*h, object);
    let v = [0, 4, 8].map(|o| h.read_u32(velocity.wrapping_add(o)));
    h.write_u32(f + VELOCITY, v[0]);
    h.write_u32(f + DEFINITION, definition);
    let vector = h.read_u32(WEIGH_VECTOR);
    h.write_u32(f + VELOCITY + 8, v[2]);
    h.write_u32(f + VELOCITY + 4, v[1]);
    let call =
        GuestCall::new(addr::WEIGH).eax(f + VELOCITY).ecx(vector).edx(v[1]).ebx(body).esi(record).edi(headers);
    let weight = f32::from_bits(h.call("item contact 1201a0", call).await.xmm0 as u32);

    // `10c8d9`: a third, clamped to `0..1`.
    let one = f32::from_bits(ONE);
    let mut strength = mul(weight, f32::from_bits(THIRD));
    h.put_f32(f + STRENGTH, strength);
    if above(0.0, strength) {
        strength = 0.0;
        h.put_f32(f + STRENGTH, strength);
    } else if above(strength, one) {
        strength = one;
        h.put_f32(f + STRENGTH, strength);
    }

    let effect = h.read_u32(definition.wrapping_add(0x58));
    h.write_u32(f + EFFECT, effect);
    let mut eax = effect;
    let mut edi = headers;
    if effect != NONE {
        let mine = h.read_u8(definition.wrapping_add(0x1a));
        let byte = if h.read_u32(record) == 4 {
            let (_, other) = definition_of(&*h, h.read_u32(record.wrapping_add(0x40)));
            let theirs = h.read_u8(other.wrapping_add(0x1a));
            if mine > theirs { theirs } else { mine }
        } else {
            mine
        };
        let byte = u32::from(byte);
        let bits = h.read_u32(f + STRENGTH);
        edi = u32::from(h.read_u16(record.wrapping_add(0x24)));
        let effect = h.read_u32(f + EFFECT);
        let call = GuestCall::new(addr::EFFECT)
            .eax(record.wrapping_add(8))
            .ecx(record.wrapping_add(0x28))
            .edx(effect)
            .ebx(body)
            .esi(record)
            .edi(edi)
            .args([effect, object, byte + 10, byte, edi, f + VELOCITY, record.wrapping_add(0x1c), bits]);
        eax = h.call("item contact 188180", call).await.eax;
        strength = h.f32_at(f + STRENGTH);
    }

    // `10c986`.
    if h.read_u32(definition.wrapping_add(0x100)) != NONE {
        let n = [0, 4, 8].map(|o| h.read_u32(next.wrapping_add(o)));
        h.write_u32(f + SOUND, n[0]);
        h.write_u32(f + SOUND + 8, n[2]);
        h.write_u32(f + SOUND + 4, n[1]);
        let call = GuestCall::new(addr::MATERIAL)
            .eax(record.wrapping_add(0x28))
            .ecx(n[1])
            .edx(definition)
            .ebx(body)
            .esi(record)
            .edi(edi);
        let material = h.call("item contact 188dd0", call).await.eax;
        let zero = h.read_u32(ZERO_VECTOR);
        let sound = h.read_u32(definition.wrapping_add(0x100));
        h.write_u32(f + SOUND + 0xc, material);
        let z = [0, 4, 8].map(|o| h.read_u32(zero.wrapping_add(o)));
        h.write_u32(f + SOUND + 0x10, z[0]);
        h.write_u32(f + SOUND + 0x14, z[1]);
        let (b28, b2c) = (h.read_u32(body.wrapping_add(0x28)), h.read_u32(body.wrapping_add(0x2c)));
        h.write_u32(f + SOUND + 0x18, z[2]);
        h.write_u32(f + SOUND + 0x1c, b28);
        h.write_u32(f + SOUND + 0x20, b2c);
        let call = GuestCall::new(addr::SOUND)
            .eax(b28)
            .ecx(b2c)
            .edx(f + SOUND)
            .ebx(body)
            .esi(record)
            .edi(edi)
            .xmm0(u128::from(strength.to_bits()))
            .args([sound]);
        eax = h.call("item contact 1895f0", call).await.eax;
    }
    eax
}
