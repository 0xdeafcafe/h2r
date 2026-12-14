//! The biped's fall impact `e4d90` and the effect spawner `188180` it ends
//! in, as typed kernels (docs/engine/sim-objects/object-update-bodies-units.md, "Biped
//! impact"), transcribed from `h2 disasm`. Every guest callee stays one
//! [`Callout`] with the registers and stack arguments retail sets; the
//! frames are retail's, so a callee handed a pointer into one reads what
//! retail wrote there.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | [`fall_impact`] (`e4d90`) | `edx` the marker slot (2), stack: object, kind, float; `ret 0c` | none |
//! | [`impact_effects`] (`188180`) | `eax` position, `ecx` vector; stack: effect, object, kind, byte, location word, forward, offset, float; `ret 20` | none |
//!
//! `e4d90` acts for a biped whose state byte (`+3dc`) is 1 and whose
//! definition has an effect (`+58`). The position is the marker `slot` of
//! the definition's list (`+2fc`, `b8d30`) on the object, else the object's
//! own position (`b9dd0`). With bit 6 of the body's `+c0` the position's
//! height is raised by `[47f05c]`, its leaf found (`11c120` over the body's
//! `+28`) and the effect spawned at the vector `+450`. Otherwise, for a body
//! with no parent (`+14` none) whose definition names a tag (`+38`) with a
//! count (`+78`) of at least one, the position is the object's `+28` offset
//! by `[4687b0] * [45dc68]`, swept (`1697c0`, flags `84000d`) along
//! `[4687bc]`, and a hit spawns the effect at the vector `[4687b0]`.
//!
//! `188180` offsets the position by the vector times `[45dc7c]`, asks
//! `1883e0` for up to three effect handles and three sound handles, spawns
//! a chain point for each effect (`1765e0`) and a sound for each of the
//! rest (`189400`) with the unit scale of the forward vector (`188dd0`).
//!
//! The frame of `e4d90` is `0x94` bytes of locals and four saved registers;
//! `188180`'s is `0x48` and four. `A` and `B` below are `ESP` after the
//! saved registers, and a retail `[esp + x]` there is `A + x` (less each
//! argument pushed since).

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use crate::callout::Callout;
use crate::sse::Sse;

const NONE: u32 = u32::MAX;

/// Bytes of `e4d90`'s frame below the entry's `ESP`: `0x94` of locals and
/// four saved registers.
pub const FALL_FRAME_BYTES: u32 = 0xa4;
/// Bytes of `188180`'s frame: `0x48` of locals and four saved registers.
pub const EFFECTS_FRAME_BYTES: u32 = 0x58;

/// The guest functions, globals and constants.
pub mod addr {
    pub const MARKER: u32 = 0x000b_8d30;
    pub const WORLD_POSITION: u32 = 0x000b_9dd0;
    pub const ROOT: u32 = 0x000b_8bd0;
    pub const LEAF: u32 = 0x0011_c120;
    pub const SWEEP: u32 = 0x0016_97c0;
    pub const EFFECTS: u32 = 0x0018_8180;
    pub const EFFECT_HANDLES: u32 = 0x0018_83e0;
    pub const CHAIN_POINT: u32 = 0x0017_65e0;
    pub const SOUND_SCALE: u32 = 0x0018_8dd0;
    pub const SOUND: u32 = 0x0018_9400;
    /// The pointer to the vector `e4d90` offsets (`[4687b0]`) and to the
    /// forward vector (`[4687bc]`), and the sound's vector (`[4687a4]`).
    pub const OFFSET_VECTOR: u32 = 0x0046_87b0;
    pub const FORWARD_VECTOR: u32 = 0x0046_87bc;
    pub const SOUND_VECTOR: u32 = 0x0046_87a4;
    /// The word `188180` hands `1883e0`: "no surface".
    pub const NO_SURFACE: u32 = 0x0047_d8e0;
    /// The lift of the leaf's position (`+47f05c`) and the scale of the
    /// sweep's offset (`+45dc68`) and of `188180`'s (`+45dc7c`).
    pub const K_LIFT: u32 = 0x0047_f05c;
    pub const K_OFFSET: u32 = 0x0045_dc68;
    pub const K_SPREAD: u32 = 0x0045_dc7c;
}
use addr::*;

/// `e4d90`; `entry` is the callee's `ESP` at its first instruction.
pub async fn fall_impact<H: Callout>(h: &mut H, entry: u32, slot: u32, object: u32, kind: u32, weight: u32) {
    // `sub esp, 94h`, then `ebp`, `esi`, `edi` and (past the gates) `ebx`.
    let a = entry.wrapping_sub(FALL_FRAME_BYTES);
    h.enter(a);
    let l = move |o: u32| a.wrapping_add(o);

    let header = h.header(Datum(object));
    let body = h.read_u32(header.wrapping_add(8));
    let def = h.definition(h.read_u32(body));
    // Stored before `ebx` is pushed: the definition at `[esp + 2c]`, which
    // is `A + 30` once it is.
    h.write_u32(l(0x30), def);
    if h.read_u8(body.wrapping_add(0x3dc)) != 1 {
        return;
    }
    let effect = h.read_u32(def.wrapping_add(0x58));
    if effect == NONE {
        return;
    }

    // The position at `l(10)`: the marker `slot`, else the object's own.
    let mut found = false;
    if (slot as i32) < h.read_u32(def.wrapping_add(0x2f8)) as i32 {
        let name = h.read_u32(h.read_u32(def.wrapping_add(0x2fc)).wrapping_add(slot.wrapping_mul(4)));
        let r = h
            .call(
                "biped impact marker b8d30",
                GuestCall::new(MARKER).ecx(object & !0xff).ebx(l(0x34)).args([object, name, 1]),
            )
            .await
            .eax;
        if r as u16 != 0 {
            for i in 0..3 {
                let v = h.read_u32(l(0x94 + 4 * i));
                h.write_u32(l(0x10 + 4 * i), v);
            }
            found = true;
        }
    }
    if !found {
        h.call("biped impact position b9dd0", GuestCall::new(WORLD_POSITION).eax(object).esi(l(0x10))).await;
    }

    if h.read_u8(body.wrapping_add(0xc0)) >> 6 & 1 != 0 {
        // The leaf at the position raised by the lift.
        let word = h.read_u16(body.wrapping_add(0x44c));
        h.write_u16(l(0x20), 0xffff);
        h.write_u16(l(0x1c), word);
        h.call("biped impact position b9dd0", GuestCall::new(WORLD_POSITION).eax(object).esi(l(0x24))).await;
        let raised = {
            let mut s = Sse::new();
            let (k, z) = (h.f32_at(K_LIFT), h.f32_at(l(0x2c)));
            s.add(k, z)
        };
        let node = body.wrapping_add(0x28);
        h.put_f32(l(0x2c), raised);
        let hit = h.call("biped impact leaf 11c120", GuestCall::new(LEAF).ecx(node).edi(l(0x24)).args([l(0x20)])).await.eax & 0xff != 0;
        if hit {
            let w = h.read_u16(l(0x20));
            h.write_u16(l(0x1c), w);
        }
        let (forward, location) = (h.read_u32(FORWARD_VECTOR), h.read_u32(l(0x1c)));
        let byte = u32::from(h.read_u8(def.wrapping_add(0x1a)));
        let effects = h.read_u32(def.wrapping_add(0x58));
        h.call(
            "biped impact effects 188180",
            GuestCall::new(EFFECTS)
                .eax(l(0x10))
                .ecx(body.wrapping_add(0x450))
                .args([effects, object, kind, byte, location, forward, node, weight]),
        )
        .await;
        return;
    }

    // A body with no parent whose definition's tag counts at least one.
    if h.read_u32(body.wrapping_add(0x14)) != NONE {
        return;
    }
    let tag_def = h.definition(h.read_u32(def.wrapping_add(0x38)));
    let count = h.read_u32(tag_def.wrapping_add(0x78)) as i32;
    if count.wrapping_sub(1) < 0 {
        return;
    }
    // `b8bd0`'s record: its `+28` the object's offset, copied.
    let root = h.call("biped impact root b8bd0", GuestCall::new(ROOT).eax(object).args([0])).await.eax;
    let offset = root.wrapping_add(0x28);
    for i in 0..3 {
        let v = h.read_u32(offset.wrapping_add(4 * i));
        h.write_u32(l(0x10 + 4 * i), v);
    }
    h.write_u16(l(0x58), 0xffff);
    // The entry of the definition's list named `060005ba` is searched for
    // and its index dropped: `eax` is overwritten before any use.
    {
        let mut s = Sse::new();
        let (vector, k) = (h.read_u32(OFFSET_VECTOR), h.f32_at(K_OFFSET));
        for i in 0..3u32 {
            let m = s.mul(h.f32_at(vector.wrapping_add(4 * i)), k);
            let sum = s.add(m, h.f32_at(l(0x10 + 4 * i)));
            h.put_f32(l(0x10 + 4 * i), sum);
        }
    }
    let forward = h.read_u32(FORWARD_VECTOR);
    for i in 0..3 {
        let v = h.read_u32(forward.wrapping_add(4 * i));
        h.write_u32(l(0x24 + 4 * i), v);
    }
    let hit = h
        .call(
            "biped impact sweep 1697c0",
            GuestCall::new(SWEEP).args([0x0084_000d, l(0x10), l(0x24), NONE, NONE, l(0x34)]),
        )
        .await
        .eax
        & 0xff
        != 0;
    if !hit {
        return;
    }
    let (vector, location) = (h.read_u32(OFFSET_VECTOR), h.read_u32(l(0x58)));
    let byte = u32::from(h.read_u8(def.wrapping_add(0x1a)));
    let effects = h.read_u32(def.wrapping_add(0x58));
    h.call(
        "biped impact effects 188180",
        GuestCall::new(EFFECTS).eax(l(0x10)).ecx(vector).args([effects, object, kind, byte, location, forward, body.wrapping_add(0x28), weight]),
    )
    .await;
}

/// `188180 (eax: position, ecx: vector; stack: effect, object, kind, byte,
/// location, forward, offset, float)`; `ret 20`. `entry` is the callee's
/// `ESP` at its first instruction.
#[allow(clippy::too_many_arguments)]
pub async fn impact_effects<H: Callout>(h: &mut H, entry: u32, position: u32, vector: u32, args: [u32; 8]) {
    let b = entry.wrapping_sub(EFFECTS_FRAME_BYTES);
    h.enter(b);
    let l = move |o: u32| b.wrapping_add(o);
    let [effect, object, kind, byte, location, forward, offset, weight] = args;

    // The point `vector * [45dc7c] + position` at `l(1c)`.
    {
        let mut s = Sse::new();
        let k = h.f32_at(K_SPREAD);
        for i in 0..3u32 {
            let m = s.mul(h.f32_at(vector.wrapping_add(4 * i)), k);
            let p = s.add(m, h.f32_at(position.wrapping_add(4 * i)));
            h.put_f32(l(0x1c + 4 * i), p);
        }
    }
    let surface = u32::from(h.read_u16(NO_SURFACE));
    for at in [0x10, 0x14, 0x18, 0x28, 0x2c, 0x30] {
        h.write_u32(l(at), NONE);
    }
    h.call(
        "biped impact handles 1883e0",
        // 188195 loads the first stack argument into EBX for 1883e0.
        GuestCall::new(EFFECT_HANDLES).ebx(effect).args([
            0,
            position,
            surface,
            location,
            kind,
            byte,
            l(0x28),
            l(0x10),
            l(0x2c),
            l(0x14),
            l(0x30),
            l(0x18),
        ]),
    )
    .await;

    // A chain point for each effect handle.
    for k in 0..3u32 {
        let handle = h.read_u32(l(0x10 + 4 * k));
        if handle == NONE {
            continue;
        }
        h.call(
            "biped impact chain point 1765e0",
            GuestCall::new(CHAIN_POINT).eax(vector).ebx(forward).esi(l(0x1c)).args([handle, 0, 0]),
        )
        .await;
    }

    // The sound block at `l(34)`: the point, the scale of the forward
    // vector, the sound vector and the offset's first two words.
    for i in 0..3 {
        let v = h.read_u32(l(0x1c + 4 * i));
        h.write_u32(l(0x34 + 4 * i), v);
    }
    let scale = h.call("biped impact scale 188dd0", GuestCall::new(SOUND_SCALE).eax(vector)).await.eax;
    h.write_u32(l(0x40), scale);
    let sound = h.read_u32(SOUND_VECTOR);
    for i in 0..3 {
        let v = h.read_u32(sound.wrapping_add(4 * i));
        h.write_u32(l(0x44 + 4 * i), v);
    }
    for i in 0..2 {
        let v = h.read_u32(offset.wrapping_add(4 * i));
        h.write_u32(l(0x50 + 4 * i), v);
    }
    for k in 0..3u32 {
        let handle = h.read_u32(l(0x28 + 4 * k));
        if handle == NONE {
            continue;
        }
        h.call("biped impact sound 189400", GuestCall::new(SOUND).ebx(l(0x34)).args([object, handle, weight])).await;
    }
}
