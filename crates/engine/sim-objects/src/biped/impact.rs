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
//! The frame of `e4d90` is `0x94` bytes of locals and four saved registers
//! ([`FallFrame`]); `188180`'s is `0x48` and four ([`EffectsFrame`]). `A`
//! and `B` below are `ESP` after the saved registers, and a retail
//! `[esp + x]` there is `A + x` (less each argument pushed since).

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::Bipd;

use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::kinds::biped::BipedPart;
use crate::object_core::ObjectCore;
use crate::sse::Sse;

const NONE: u32 = u32::MAX;

/// Bytes of `e4d90`'s frame below the entry's `ESP`: `0x94` of locals and
/// four saved registers.
pub const FALL_FRAME_BYTES: u32 = 0xa4;
/// Bytes of `188180`'s frame: `0x48` of locals and four saved registers.
pub const EFFECTS_FRAME_BYTES: u32 = 0x58;

/// The guest functions.
pub mod callee {
    /// `b8d30`: finds a model marker on the object into the marker block.
    pub const MARKER: u32 = 0x000b_8d30;
    /// `b9dd0`: an object's world position into `esi`.
    pub const WORLD_POSITION: u32 = 0x000b_9dd0;
    /// `b8bd0`: the object's root record.
    pub const ROOT: u32 = 0x000b_8bd0;
    /// `11c120`: the structure leaf at a point into the stack word.
    pub const LEAF: u32 = 0x0011_c120;
    /// `1697c0`: casts a ray into a ray record.
    pub const SWEEP: u32 = 0x0016_97c0;
    /// `188180`: [`super::impact_effects`].
    pub const EFFECTS: u32 = 0x0018_8180;
    /// `1883e0`: up to three effect and three sound handles.
    pub const EFFECT_HANDLES: u32 = 0x0018_83e0;
    /// `1765e0`: spawns an effect's chain point.
    pub const CHAIN_POINT: u32 = 0x0017_65e0;
    /// `188dd0`: the unit scale of a vector.
    pub const SOUND_SCALE: u32 = 0x0018_8dd0;
    /// `189400`: plays a sound from the sound block.
    pub const SOUND: u32 = 0x0018_9400;
}
use callee::*;

/// The guest globals and image constants.
pub mod global {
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
use global::*;

/// The ray's collision flags.
const RAY_FLAGS: u32 = 0x0084_000d;
/// Body `+44c`: the location word the leaf starts from.
const LEAF_LOCATION: Off<u16> = Off::new(0x44c);
/// Body `+450`: the vector a body with physics flags bit 6 spawns at.
const IMPACT_VECTOR: u32 = 0x450;
/// The model's count the ray needs at least one of (`+78`).
const MODEL_COUNT: u32 = 0x78;
/// The root record's offset vector (`+28`).
const ROOT_OFFSET: u32 = 0x28;

guest_layout::layout! {
    /// `e4d90`'s frame at `A`.
    pub struct FallFrame: 0xa4 {
        /// The impact's position.
        POSITION position @ 0x10: [f32; 3],
        /// The location word handed to the effects.
        LOCATION location @ 0x1c: u32,
        LOCATION_WORD location_word @ 0x1c: u16,
        /// The leaf [`callee::LEAF`] answers, all ones before.
        LEAF leaf @ 0x20: u16,
        /// The position the leaf is found at, raised by the lift.
        PROBE probe @ 0x24: [f32; 3],
        /// The ray's vector.
        DIRECTION direction @ 0x24: [f32; 3],
        /// The definition.
        DEFINITION definition @ 0x30: u32,
        /// The marker block [`callee::MARKER`] fills, and the ray record
        /// [`callee::SWEEP`] fills.
        MARKER marker @ 0x34: [u32; 27],
        /// The ray record's location word (its `+24`), all ones before.
        RAY_LOCATION ray_location @ 0x58: u32,
        RAY_MARK ray_mark @ 0x58: u16,
        /// The marker's position (the block's `+60`).
        MARKER_POSITION marker_position @ 0x94: [u32; 3],
    }
}

guest_layout::layout! {
    /// `188180`'s frame at `B`.
    pub struct EffectsFrame: 0x58 {
        /// The effect handles [`callee::EFFECT_HANDLES`] answers.
        EFFECTS effects @ 0x10: [u32; 3],
        /// The point: the position offset along the vector.
        POINT point @ 0x1c: [f32; 3],
        /// The sound handles.
        SOUNDS sounds @ 0x28: [u32; 3],
        /// The sound block ([`SoundBlock`]).
        SOUND sound @ 0x34: [u32; 9],
    }
}

guest_layout::layout! {
    /// The block [`callee::SOUND`] takes, in [`EffectsFrame`].
    pub struct SoundBlock: 0x24 {
        POINT point @ 0x00: [u32; 3],
        /// The forward vector's unit scale.
        SCALE scale @ 0x0c: u32,
        VECTOR vector @ 0x10: [u32; 3],
        /// The offset's first two words.
        OFFSET offset @ 0x1c: [u32; 2],
    }
}

/// Word `k` of the field `f` of the structure at `base`.
fn word<const N: usize, T>(base: u32, f: Off<[T; N]>, k: u32) -> u32 {
    f.at(base).wrapping_add(4 * k)
}

/// `e4d90`; `entry` is the callee's `ESP` at its first instruction.
pub async fn fall_impact<H: Callout>(h: &mut H, entry: u32, slot: u32, object: u32, kind: u32, weight: u32) {
    // `sub esp, 94h`, then `ebp`, `esi`, `edi` and (past the gates) `ebx`.
    let a = entry.wrapping_sub(FALL_FRAME_BYTES);
    h.enter(a);

    let header = h.header(Datum(object));
    let body = h.read_u32(header.wrapping_add(8));
    let def = h.definition(h.read_u32(body));
    // Stored before `ebx` is pushed: the definition at `[esp + 2c]`, which
    // is `A + 30` once it is.
    h.set_field(a, FallFrame::DEFINITION, def);
    if h.field(kind_part(body), BipedPart::STATE) != 1 {
        return;
    }
    let effect = h.field(def, Bipd::MATERIAL_EFFECTS).0;
    if effect == NONE {
        return;
    }

    // The position: the marker `slot`, else the object's own.
    let mut found = false;
    if (slot as i32) < h.field(def, Bipd::CONTACT_POINTS_COUNT) {
        let name = h.read_u32(h.field(def, Bipd::CONTACT_POINTS).wrapping_add(slot.wrapping_mul(4)));
        let r = h
            .call(
                "biped impact marker b8d30",
                GuestCall::new(MARKER).ecx(object & !0xff).ebx(FallFrame::MARKER.at(a)).args([object, name, 1]),
            )
            .await
            .eax;
        if r as u16 != 0 {
            for i in 0..3 {
                let v = h.read_u32(word(a, FallFrame::MARKER_POSITION, i));
                h.write_u32(word(a, FallFrame::POSITION, i), v);
            }
            found = true;
        }
    }
    if !found {
        h.call("biped impact position b9dd0", GuestCall::new(WORLD_POSITION).eax(object).esi(FallFrame::POSITION.at(a))).await;
    }

    if h.field(body, ObjectCore::PHYSICS_FLAGS) >> 6 & 1 != 0 {
        // The leaf at the position raised by the lift.
        let start = h.field(body, LEAF_LOCATION);
        h.set_field(a, FallFrame::LEAF, 0xffff);
        h.set_field(a, FallFrame::LOCATION_WORD, start);
        h.call("biped impact position b9dd0", GuestCall::new(WORLD_POSITION).eax(object).esi(FallFrame::PROBE.at(a))).await;
        let raised = {
            let mut s = Sse::new();
            let (k, z) = (h.f32_at(K_LIFT), h.f32_at(word(a, FallFrame::PROBE, 2)));
            s.add(k, z)
        };
        let node = ObjectCore::LOCATION.at(body);
        h.put_f32(word(a, FallFrame::PROBE, 2), raised);
        let hit = h.call("biped impact leaf 11c120", GuestCall::new(LEAF).ecx(node).edi(FallFrame::PROBE.at(a)).args([FallFrame::LEAF.at(a)])).await.eax & 0xff != 0;
        if hit {
            let w = h.field(a, FallFrame::LEAF);
            h.set_field(a, FallFrame::LOCATION_WORD, w);
        }
        let (forward, location) = (h.read_u32(FORWARD_VECTOR), h.field(a, FallFrame::LOCATION));
        let byte = u32::from(h.field(def, Bipd::EFFECT_SIZE_CLASS));
        let effects = h.field(def, Bipd::MATERIAL_EFFECTS).0;
        h.call(
            "biped impact effects 188180",
            GuestCall::new(EFFECTS)
                .eax(FallFrame::POSITION.at(a))
                .ecx(body.wrapping_add(IMPACT_VECTOR))
                .args([effects, object, kind, byte, location, forward, node, weight]),
        )
        .await;
        return;
    }

    // A body with no parent whose definition's tag counts at least one.
    if h.field(body, ObjectCore::PARENT).0 != NONE {
        return;
    }
    let tag_def = h.definition(h.field(def, Bipd::MODEL).0);
    let count = h.read_u32(tag_def.wrapping_add(MODEL_COUNT)) as i32;
    if count.wrapping_sub(1) < 0 {
        return;
    }
    // `b8bd0`'s record: its `+28` the object's offset, copied.
    let root = h.call("biped impact root b8bd0", GuestCall::new(ROOT).eax(object).args([0])).await.eax;
    let offset = root.wrapping_add(ROOT_OFFSET);
    for i in 0..3 {
        let v = h.read_u32(offset.wrapping_add(4 * i));
        h.write_u32(word(a, FallFrame::POSITION, i), v);
    }
    h.set_field(a, FallFrame::RAY_MARK, 0xffff);
    // The entry of the definition's list named `060005ba` is searched for
    // and its index dropped: `eax` is overwritten before any use.
    {
        let mut s = Sse::new();
        let (vector, k) = (h.read_u32(OFFSET_VECTOR), h.f32_at(K_OFFSET));
        for i in 0..3u32 {
            let m = s.mul(h.f32_at(vector.wrapping_add(4 * i)), k);
            let sum = s.add(m, h.f32_at(word(a, FallFrame::POSITION, i)));
            h.put_f32(word(a, FallFrame::POSITION, i), sum);
        }
    }
    let forward = h.read_u32(FORWARD_VECTOR);
    for i in 0..3 {
        let v = h.read_u32(forward.wrapping_add(4 * i));
        h.write_u32(word(a, FallFrame::DIRECTION, i), v);
    }
    let hit = h
        .call(
            "biped impact sweep 1697c0",
            GuestCall::new(SWEEP).args([RAY_FLAGS, FallFrame::POSITION.at(a), FallFrame::DIRECTION.at(a), NONE, NONE, FallFrame::MARKER.at(a)]),
        )
        .await
        .eax
        & 0xff
        != 0;
    if !hit {
        return;
    }
    let (vector, location) = (h.read_u32(OFFSET_VECTOR), h.field(a, FallFrame::RAY_LOCATION));
    let byte = u32::from(h.field(def, Bipd::EFFECT_SIZE_CLASS));
    let effects = h.field(def, Bipd::MATERIAL_EFFECTS).0;
    h.call(
        "biped impact effects 188180",
        GuestCall::new(EFFECTS).eax(FallFrame::POSITION.at(a)).ecx(vector).args([effects, object, kind, byte, location, forward, ObjectCore::LOCATION.at(body), weight]),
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
    let sound_block = EffectsFrame::SOUND.at(b);
    let [effect, object, kind, byte, location, forward, offset, weight] = args;

    // The point `vector * [45dc7c] + position`.
    {
        let mut s = Sse::new();
        let k = h.f32_at(K_SPREAD);
        for i in 0..3u32 {
            let m = s.mul(h.f32_at(vector.wrapping_add(4 * i)), k);
            let p = s.add(m, h.f32_at(position.wrapping_add(4 * i)));
            h.put_f32(word(b, EffectsFrame::POINT, i), p);
        }
    }
    let surface = u32::from(h.read_u16(NO_SURFACE));
    for handles in [EffectsFrame::EFFECTS, EffectsFrame::SOUNDS] {
        h.set_field(b, handles, [NONE; 3]);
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
            word(b, EffectsFrame::SOUNDS, 0),
            word(b, EffectsFrame::EFFECTS, 0),
            word(b, EffectsFrame::SOUNDS, 1),
            word(b, EffectsFrame::EFFECTS, 1),
            word(b, EffectsFrame::SOUNDS, 2),
            word(b, EffectsFrame::EFFECTS, 2),
        ]),
    )
    .await;

    // A chain point for each effect handle.
    for k in 0..3u32 {
        let handle = h.read_u32(word(b, EffectsFrame::EFFECTS, k));
        if handle == NONE {
            continue;
        }
        h.call(
            "biped impact chain point 1765e0",
            GuestCall::new(CHAIN_POINT).eax(vector).ebx(forward).esi(EffectsFrame::POINT.at(b)).args([handle, 0, 0]),
        )
        .await;
    }

    // The sound block: the point, the scale of the forward
    // vector, the sound vector and the offset's first two words.
    for i in 0..3 {
        let v = h.read_u32(word(b, EffectsFrame::POINT, i));
        h.write_u32(word(sound_block, SoundBlock::POINT, i), v);
    }
    let scale = h.call("biped impact scale 188dd0", GuestCall::new(SOUND_SCALE).eax(vector)).await.eax;
    h.set_field(sound_block, SoundBlock::SCALE, scale);
    let sound = h.read_u32(SOUND_VECTOR);
    for i in 0..3 {
        let v = h.read_u32(sound.wrapping_add(4 * i));
        h.write_u32(word(sound_block, SoundBlock::VECTOR, i), v);
    }
    for i in 0..2 {
        let v = h.read_u32(offset.wrapping_add(4 * i));
        h.write_u32(word(sound_block, SoundBlock::OFFSET, i), v);
    }
    for k in 0..3u32 {
        let handle = h.read_u32(word(b, EffectsFrame::SOUNDS, k));
        if handle == NONE {
            continue;
        }
        h.call("biped impact sound 189400", GuestCall::new(SOUND).ebx(sound_block).args([object, handle, weight])).await;
    }
}
