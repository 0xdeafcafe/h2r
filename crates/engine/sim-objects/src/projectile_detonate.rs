//! The projectile's detonation (retail `fc330`) and the two functions it
//! runs, the detonation effect (`fcbc0`) and the material effects
//! (`fcea0`), as typed kernels
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Projectile detonation and hit"),
//! transcribed from `h2 disasm` by basic-block region. Every guest callee
//! stays one [`Callout`] with the registers and stack arguments retail
//! sets; the frames are retail's ([`Frame`], [`SpawnFrame`],
//! [`MaterialFrame`]), so a callee that is handed a pointer into one reads
//! what retail wrote there.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `fc330` | stack: object, effect-update flag byte, time left; `ret 0c` | none |
//! | `fcbc0` | `eax` position, `ecx` forward, `edx` tag, `esi` damage owner or 0; stack: super flag, airborne flag; `ret 8` | none |
//! | `fcea0` | `eax` tag; stack: position, forward, damage owner or 0, material, normal; `ret 14` | none |
//!
//! `fc330` is the end of a projectile's life. In order:
//!
//! | Region | Does |
//! |---|---|
//! | [`super_detonate`] | a parent with more of this projectile stuck in it than the definition's super detonation count: the surplus children's timers are scaled by random draws, the rest are spent and their positions averaged; the object leaves its parent for that point |
//! | [`detonate`] | the object's own transform, the detonation sound, the attached effect's update, the damage packet to the object it was stuck in, a short ground sweep that picks airborne or ground, the material effects and the detonation effect, the area damage and the end (the object's end and the AI noise) |
//!
//! The frame of `fc330` is `0x184` bytes of locals and four saved registers
//! at `ESP - 0x194`; [`Frame`] is that base, and a retail `[esp + x]` with
//! the four registers pushed is `Frame + x`. Each pushed argument moves a
//! later `[esp + x]` by four bytes; the notes say where.

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::Proj;

use crate::callout::{Callout, bit, f64_from_f80};
use crate::damage::guest::{GuestMem, MODE_RECORD, ONE, ZERO};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::projectile::Body as ProjectileBody;
use crate::projectile_part::ProjectilePart;
use crate::unit_part::UnitPart;

const NONE: u32 = u32::MAX;

/// Bytes of `fc330`'s frame below the entry's `ESP`: `0x184` of locals and
/// four saved registers.
pub const FRAME_BYTES: u32 = 0x194;
/// Bytes of `fcbc0`'s frame below its return address: `0xd0` of locals and
/// two saved registers.
pub const SPAWN_FRAME_BYTES: u32 = 0xd8;
/// Bytes of `fcea0`'s frame below its aligned base: `0x154` of locals and
/// three saved registers.
pub const SOUNDS_FRAME_BYTES: u32 = 0x160;

/// The guest functions the detonation calls.
pub mod callee {
    /// Draws a random real from the generator in `ecx`; the answer is in
    /// `st(0)`.
    pub const RANDOM: u32 = 0x0002_59a0;
    /// Writes the object's world position to `esi`.
    pub const WORLD_POSITION: u32 = 0x000b_9dd0;
    /// Writes the object's world forward to `esi` and up to `edi`.
    pub const WORLD_BASIS: u32 = 0x000b_9fc0;
    /// Detaches the object in `ebx` from its parent.
    pub const DETACH: u32 = 0x000b_9a90;
    /// Places the object at the position `eax` points to.
    pub const PLACE: u32 = 0x000b_75a0;
    /// Tests the path from the point `ecx` points to to the object; `al`.
    pub const CLEAR_PATH: u32 = 0x000b_c1d0;
    /// Copies the object's damage owner (player, object, team) to `ecx`.
    pub const COPY_DAMAGE_OWNER: u32 = 0x000b_c190;
    /// The sound scale of a forward vector (`eax`).
    pub const SOUND_SCALE: u32 = 0x0018_8dd0;
    /// Plays a sound at the placement `edx` points to.
    pub const PLAY_SOUND_AT: u32 = 0x0018_95f0;
    /// The object's attached effect, none for none.
    pub const ATTACHED_EFFECT: u32 = 0x000f_d410;
    /// Runs an effect (`esi`) on by a time.
    pub const UPDATE_EFFECT: u32 = 0x0017_bbd0;
    /// Starts a damage packet at `edx` for a damage effect.
    pub const NEW_DAMAGE_PACKET: u32 = 0x000d_6660;
    /// Applies a damage packet to one object.
    pub const DAMAGE_OBJECT: u32 = 0x000d_7b80;
    /// Applies a damage packet over its area.
    pub const DAMAGE_AREA: u32 = 0x000d_6c80;
    /// Sweeps a segment through the world; `al` is whether it hit.
    pub const GROUND_SWEEP: u32 = 0x0016_97c0;
    /// Tells the game what the detonation spawned (`ebx` the flags).
    pub const NOTICE: u32 = 0x000a_84e0;
    /// Copies the location of the object's root parent to `eax`.
    pub const ROOT_LOCATION: u32 = 0x000b_a300;
    /// Ends the object.
    pub const END_OBJECT: u32 = 0x000d_4900;
    /// Adds a noise to the AI's noise ring.
    pub const AI_NOISE: u32 = 0x001c_a690;
    /// Writes the location of the point `edx` points to to `esi`.
    pub const LOCATION: u32 = 0x0011_bed0;
    /// The effects and sounds a material names, into out slots.
    pub const MATERIAL_SLOTS: u32 = 0x000f_d740;
    /// Fills a chain point record at `eax` from a position and a direction.
    pub const CHAIN_POINT: u32 = 0x0017_63a0;
    /// Spawns an effect from an [`super::EffectSpawn`] descriptor.
    pub const SPAWN: u32 = 0x0017_5fa0;
    /// Plays a sound from a placement at `eax`.
    pub const SOUND_PLAY: u32 = 0x0018_9fe0;
}

/// The guest globals and image constants the detonation reads.
pub mod global {
    /// The pointers to the image's vectors.
    pub const ZERO_VECTOR: u32 = 0x0046_8788;
    pub const SOUND_VECTOR: u32 = 0x0046_87a4;
    pub const UP_VECTOR: u32 = 0x0046_87b0;
    pub const SPAWN_VECTOR: u32 = 0x0046_87bc;
    /// The random generator's pointer.
    pub const RANDOM_STATE: u32 = 0x004e_7408;
    /// The clock record's pointer; its `+4` is the rate.
    pub const CLOCK: u32 = 0x0051_0c54;
    /// The word that marks "no surface" for the sweep's record.
    pub const NO_SURFACE: u32 = 0x0047_d8e0;
    /// Three `f32` of the ground sweep; the loop reads `[at - 8]`,
    /// `[at - 4]`, `[at]` for `at` from `SWEEP_TABLE`, a row of twelve
    /// bytes at a time.
    pub const SWEEP_TABLE: u32 = 0x0045_3274;
}

use callee::*;
use global::*;

/// The projectile definition's flags (`+0xbc`): bit 3, it has a super
/// detonation. The generated layout leaves this field out (`Obje`'s
/// `FLAGS` takes the name).
const PROJECTILE_FLAGS: Off<u32> = Off::new(0xbc);

/// Bits of [`ProjectilePart::FLAGS`] the detonation reads and sets.
mod flag {
    /// A super detonation took this child (no further one counts it).
    pub const SUPER_SPENT: u32 = 6;
    /// The material effects ran.
    pub const MATERIAL_DONE: u32 = 9;
    /// Detonated while boarding: the boarding damages.
    pub const BOARDING: u32 = 10;
    /// Detonated: a second detonation returns at once.
    pub const DETONATED: u32 = 12;
}

/// The sweep's collision flags.
const SWEEP_FLAGS: u32 = 0x2480_000f;

/// The chain points' names (string ids) of the detonation effect.
mod point_name {
    pub const FORWARD: u32 = 0x0700_054c;
    pub const SPAWN: u32 = 0x0700_00c0;
    pub const UP: u32 = 0x0200_00ca;
    pub const BACKWARD: u32 = 0x0800_0550;
}

/// The colour an effect descriptor starts with.
const WHITE_GREY: u32 = 0xff80_8080;

guest_layout::layout! {
    /// `fc330`'s frame (`ESP` after the four saved registers).
    pub struct Frame: 0x194 {
        /// The super detonation's matching children not yet seen.
        CHILDREN children @ 0x10: u32,
        /// The spawn flags handed to [`callee::NOTICE`]: 1 the effect, 2
        /// the super effect, 4 the material effects, 8 the sound.
        NOTICE_FLAGS notice_flags @ 0x10: u32,
        /// The parent the object left in a super detonation, none before.
        FORMER_PARENT former_parent @ 0x14: u32,
        /// The material under the object (`0xffff` none).
        MATERIAL material @ 0x14: u16,
        /// The material as the word the material effects are handed.
        MATERIAL_WORD material_word @ 0x14: u32,
        /// Whether a super detonation took the object.
        SUPER super_ @ 0x18: u8,
        /// The object's world forward.
        FORWARD forward @ 0x1c: [f32; 3],
        /// The super detonation's sum of child positions, then their mean.
        MEAN mean @ 0x1c: [f32; 3],
        /// The projectile's definition.
        DEFINITION definition @ 0x28: u32,
        /// Whether no ground was found under the object.
        AIRBORNE airborne @ 0x2c: u8,
        /// A child's world position in the super detonation.
        CHILD_POSITION child_position @ 0x30: [f32; 3],
        /// The object's damage owner, copied.
        OWNER owner @ 0x30: [u32; 3],
        /// The object's world position.
        POSITION position @ 0x3c: [f32; 3],
        /// [`ProjectilePart::DAMAGE_SCALE`], copied.
        DAMAGE_SCALE damage_scale @ 0x4c: u32,
        /// The sweep's length (the definition's material effect radius).
        SWEEP_LENGTH sweep_length @ 0x50: f32,
        /// The object's world up.
        UP up @ 0x54: [f32; 3],
        /// The sweep's segment.
        SWEEP sweep @ 0x54: [f32; 3],
    }
}

/// Where [`SoundPlacement`] sits in [`Frame`].
const SOUND_AT: u32 = 0x60;
/// Where the sweep's [`SweepHit`] and the area's [`DamagePacket`] sit in
/// [`Frame`].
const AREA_AT: u32 = 0x84;
/// Where the stuck object's [`DamagePacket`] sits in [`Frame`].
const PACKET_AT: u32 = 0x10c;

guest_layout::layout! {
    /// A damage owner as the body keeps it (`ObjectCore::DAMAGE_OWNER_*`)
    /// and the effects and packets copy it.
    pub struct DamageOwner: 0xc {
        PLAYER player @ 0x0: u32,
        OBJECT object @ 0x4: u32,
        TEAM team @ 0x8: u16,
    }
}

guest_layout::layout! {
    /// Where a sound plays: what [`callee::PLAY_SOUND_AT`] and
    /// [`callee::SOUND_PLAY`] read.
    pub struct SoundPlacement: 0x24 {
        POSITION position @ 0x00: [u32; 3],
        /// [`callee::SOUND_SCALE`]'s answer.
        SCALE scale @ 0x0c: u32,
        /// The image's sound vector, copied.
        VECTOR vector @ 0x10: [u32; 3],
        /// The location record.
        LOCATION location @ 0x1c: [u32; 2],
    }
}

guest_layout::layout! {
    /// The record [`callee::GROUND_SWEEP`] fills.
    pub struct SweepHit: 0x28 {
        /// The material hit.
        MATERIAL material @ 0x24: u16,
    }
}

guest_layout::layout! {
    /// A damage packet [`callee::NEW_DAMAGE_PACKET`] starts.
    pub struct DamagePacket: 0x88 {
        /// The damage effect.
        EFFECT effect @ 0x00: u32,
        FLAGS flags @ 0x04: u32,
        /// The damage owner ([`callee::COPY_DAMAGE_OWNER`] writes it).
        OWNER owner @ 0x08: [u32; 3],
        /// The location of the object's root parent.
        LOCATION location @ 0x1c: [u32; 2],
        /// Where the damage starts.
        ORIGIN origin @ 0x24: [u32; 3],
        /// Where the damage is.
        POSITION position @ 0x30: [u32; 3],
        /// Its direction.
        DIRECTION direction @ 0x3c: [u32; 3],
        /// [`ProjectilePart::DAMAGE_SCALE`].
        SCALE scale @ 0x54: u32,
        /// The lift the applied packet answers.
        LIFT lift @ 0x78: u32,
        /// `0xffff` before the packet is applied.
        MATERIAL material @ 0x7c: u16,
        /// [`ProjectilePart::PACKET_KIND`].
        KIND kind @ 0x7e: u16,
        /// The material response row of a surface packet.
        ROW row @ 0x80: u32,
        /// The definition's damage reporting type, low six bits; bit 7 for
        /// the packet to the stuck object.
        REPORTING reporting @ 0x84: u8,
    }
}

guest_layout::layout! {
    /// The `0x60`-byte descriptor [`callee::SPAWN`] spawns an effect from
    /// (shared with the hit's, `projectile_hit/effects.rs`).
    pub struct EffectSpawn: 0x60 {
        /// Bit 0 the object hit is named, bit 2 the effect is the surface's.
        FLAGS flags @ 0x00: u32,
        EFFECT effect @ 0x04: u32,
        /// The object hit, none for none.
        OBJECT object @ 0x08: u32,
        /// The damage owner: player, object, team.
        OWNER_PLAYER owner_player @ 0x0c: u32,
        OWNER owner @ 0x0c: [u32; 3],
        OWNER_OBJECT owner_object @ 0x10: u32,
        OWNER_TEAM owner_team @ 0x14: u16,
        /// The node of the object hit, `0xffff` none.
        NODE node @ 0x18: u16,
        /// The chain point records.
        POINTS points @ 0x1c: u32,
        POINT_COUNT point_count @ 0x20: u32,
        /// Cleared again after the clear.
        CLEARED_30 cleared_30 @ 0x30: u32,
        CLEARED_34 cleared_34 @ 0x34: u32,
        CLEARED_38 cleared_38 @ 0x38: u32,
        CLEARED_3C cleared_3c @ 0x3c: u16,
        INTENSITY intensity @ 0x40: u32,
        LIFT lift @ 0x44: u32,
        COLOUR_A colour_a @ 0x54: u32,
        COLOUR_B colour_b @ 0x58: u32,
        /// The collision record of a hit, 0 for none.
        RECORD record @ 0x5c: u32,
    }
}

guest_layout::layout! {
    /// A chain point of the detonation effect.
    pub struct ChainPoint: 0x1c {
        POSITION position @ 0x00: [f32; 3],
        DIRECTION direction @ 0x0c: [f32; 3],
        /// The point's name, a string id.
        NAME name @ 0x18: u32,
    }
}

guest_layout::layout! {
    /// `fcbc0`'s frame (below its two saved registers).
    pub struct SpawnFrame: 0xd8 {
        /// The four chain points: forward, spawn, up and backward.
        POINTS points @ 0x08: [u32; 28],
    }
}

/// Where [`EffectSpawn`] sits in [`SpawnFrame`].
const SPAWN_DESCRIPTOR_AT: u32 = 0x78;

guest_layout::layout! {
    /// `fcea0`'s frame (below its three saved registers).
    pub struct MaterialFrame: 0x160 {
        /// The position's location.
        LOCATION location @ 0x10: [u32; 2],
        /// The material's sounds, none for an empty slot.
        SOUNDS sounds @ 0x7c: [u32; 3],
        /// The material's chain effects, none for an empty slot.
        CHAIN_EFFECTS chain_effects @ 0x88: [u32; 3],
    }
}

/// Where the chain effect's [`EffectSpawn`] and the sound's placement record
/// sit in [`MaterialFrame`].
const MATERIAL_SPAWN_AT: u32 = 0x18;
/// Where the sound's [`SoundPlacement`] is gathered in [`MaterialFrame`].
const MATERIAL_SOUND_AT: u32 = 0x94;
/// Where the chain point record sits in [`MaterialFrame`].
const MATERIAL_POINT_AT: u32 = 0xb8;

guest_layout::layout! {
    /// The record [`callee::SOUND_PLAY`] plays from.
    pub struct SoundPlay: 0x58 {
        KIND kind @ 0x00: u16,
        BYTE_2 byte_2 @ 0x02: u8,
        /// `0x11`.
        CLASS class @ 0x03: u8,
        GAIN gain @ 0x04: u32,
        WORD_8 word_8 @ 0x08: u32,
        /// The placement, copied.
        PLACEMENT placement @ 0x0c: [u32; 9],
        WORD_44 word_44 @ 0x44: u32,
        WORD_48 word_48 @ 0x48: u32,
        WORD_4C word_4c @ 0x4c: u32,
        WORD_50 word_50 @ 0x50: u32,
        WORD_54 word_54 @ 0x54: u32,
    }
}

fn copy3<H: GuestMem + ?Sized>(h: &mut H, from: u32, to: u32) {
    for i in 0..3 {
        let v = h.read_u32(from.wrapping_add(4 * i));
        h.write_u32(to.wrapping_add(4 * i), v);
    }
}

/// `fc330 (stack: object, effect-update flag byte, time left)`; `ret 0c`.
/// `entry` is the entry's `ESP`.
pub async fn detonate<H: Callout>(h: &mut H, entry: u32, object: u32, update_effect: u32, time_left: u32) {
    let frame = entry.wrapping_sub(FRAME_BYTES);
    h.enter(frame);

    let me = h.body(Datum(object));
    let projectile = kind_part(me);
    let flags = h.field(projectile, ProjectilePart::FLAGS);
    if bit(flags, flag::DETONATED) {
        return;
    }
    let tag = h.field(me, ObjectCore::DEFINITION).0;
    let d = h.definition(tag);
    let scale = h.read_u32(ProjectilePart::DAMAGE_SCALE.at(projectile));
    h.set_field(projectile, ProjectilePart::FLAGS, flags | 1 << flag::DETONATED);
    h.set_field(frame, Frame::DEFINITION, d);
    h.set_field(frame, Frame::SUPER, 0);
    h.set_field(frame, Frame::FORMER_PARENT, NONE);
    h.set_field(frame, Frame::AIRBORNE, 1);
    h.set_field(frame, Frame::DAMAGE_SCALE, scale);

    let parent = h.field(me, ObjectCore::PARENT).0;
    let flags = flags | 1 << flag::DETONATED;
    if bit(h.field(d, PROJECTILE_FLAGS), 3) && !bit(flags, flag::SUPER_SPENT) && parent != NONE {
        super_detonate(h, frame, object, me, d, tag, parent).await;
    }

    // `fc62f`: the object's transform.
    let (position, forward, up) = (Frame::POSITION.at(frame), Frame::FORWARD.at(frame), Frame::UP.at(frame));
    h.call("projectile world position b9dd0", GuestCall::new(WORLD_POSITION).eax(object).esi(position)).await;
    h.call("projectile world basis b9fc0", GuestCall::new(WORLD_BASIS).eax(object).esi(forward).edi(up)).await;

    detonation_sound(h, frame, me, d).await;

    // The attached effect runs on to now.
    if update_effect as u8 != 0 {
        let effect = h.call("projectile attachment fd410", GuestCall::new(ATTACHED_EFFECT).eax(object)).await.eax;
        if effect != NONE {
            let clock = h.read_u32(CLOCK);
            let elapsed = h.f32_at(clock.wrapping_add(4)) - f32::from_bits(time_left);
            h.call("projectile attachment update 17bbd0", GuestCall::new(UPDATE_EFFECT).esi(effect).args([0, elapsed.to_bits()])).await;
        }
    }

    // Not in mode 4.
    if h.mode() != 4 {
        damage_stuck_object(h, frame, object, me, d).await;
    }

    // `fc823`: the material under the object, and the spawns.
    let material = h.field(projectile, ProjectilePart::MATERIAL);
    let length = h.read_u32(Proj::MATERIAL_EFFECT_RADIUS.at(d));
    h.set_field(frame, Frame::MATERIAL, material);
    h.write_u32(Frame::SWEEP_LENGTH.at(frame), length);
    h.set_field(frame, Frame::NOTICE_FLAGS, 0);
    let has_radius = f32::from_bits(length) != h.f32_at(ZERO);
    let sweeps = has_radius
        && h.field(me, ObjectCore::PARENT).0 == NONE
        && !bit(u32::from(h.field(me, ProjectileBody::LATCH)), 0);
    if sweeps {
        ground_sweep(h, frame, object).await;
    } else {
        h.set_field(frame, Frame::AIRBORNE, 0);
    }

    let super_ = h.field(frame, Frame::SUPER) != 0;
    let spawn = if super_ {
        h.field(d, Proj::SUPER_DETONATION).0
    } else if h.field(frame, Frame::AIRBORNE) != 0 {
        h.field(d, Proj::AIRBORNE_DETONATION_EFFECT).0
    } else {
        h.field(d, Proj::GROUND_DETONATION_EFFECT).0
    };
    copy_damage_owner(h, object, Frame::OWNER.at(frame));
    let owner = Frame::OWNER.at(frame);
    let normal = ProjectilePart::IMPACT_NORMAL.at(projectile);
    let material = h.field(frame, Frame::MATERIAL);
    if material != 0xffff && !bit(h.field(projectile, ProjectilePart::FLAGS), flag::MATERIAL_DONE) {
        let f = h.field(projectile, ProjectilePart::FLAGS);
        let material_word = h.field(frame, Frame::MATERIAL_WORD);
        h.set_field(projectile, ProjectilePart::FLAGS, f | 1 << flag::MATERIAL_DONE);
        h.set_field(frame, Frame::NOTICE_FLAGS, 4);
        let t = h.field(me, ObjectCore::DEFINITION).0;
        // Five pushed arguments and the return address.
        material_effects(h, frame.wrapping_sub(24), t, position, forward, owner, material_word, normal).await;
    }
    if spawn != NONE {
        let acc = h.field(frame, Frame::NOTICE_FLAGS) | if super_ { 2 } else { 1 };
        h.set_field(frame, Frame::NOTICE_FLAGS, acc);
        let (a, b) = (h.read_u32(Frame::SUPER.at(frame)), h.read_u32(Frame::AIRBORNE.at(frame)));
        let t = h.field(me, ObjectCore::DEFINITION).0;
        // Two pushed arguments and the return address.
        spawn_effect(h, frame.wrapping_sub(12), position, forward, t, d, owner, a, b).await;
    }
    let mut acc = h.field(frame, Frame::NOTICE_FLAGS);
    if !h.field(d, Proj::DETONATION_SOUND).is_none() {
        acc |= 8;
    }
    let mode = h.mode() as i8;
    if mode != 2 && mode != 4 && acc != 0 {
        let call = GuestCall::new(NOTICE).ebx(acc).args([object, Frame::MATERIAL.at(frame), normal]);
        h.call("projectile notice a84e0", call).await;
    }

    if h.mode() != 4 {
        damage_area(h, frame, object, me, d).await;
    }

    // The end.
    h.call("projectile end d4900", GuestCall::new(END_OBJECT).args([object])).await;
    let noise = u32::from(h.field(d, Proj::DETONATION_NOISE));
    h.call("projectile end effect 1ca690", GuestCall::new(AI_NOISE).args([object, position, 3, noise, 1])).await;
}

/// The definition's detonation sound at the object's position.
async fn detonation_sound<H: Callout>(h: &mut H, frame: u32, me: u32, d: u32) {
    let sound = h.field(d, Proj::DETONATION_SOUND).0;
    if sound == NONE {
        return;
    }
    let placement = frame.wrapping_add(SOUND_AT);
    let [x, y, z] = h.field::<[u32; 3]>(frame, retyped(Frame::POSITION));
    let at = SoundPlacement::POSITION.at(placement);
    h.write_u32(at.wrapping_add(8), z);
    h.write_u32(at, x);
    h.write_u32(at.wrapping_add(4), y);
    let scale = h.call("projectile sound scale 188dd0", GuestCall::new(SOUND_SCALE).eax(Frame::FORWARD.at(frame))).await.eax;
    h.set_field(placement, SoundPlacement::SCALE, scale);
    let v = h.read_u32(SOUND_VECTOR);
    copy3(h, v, SoundPlacement::VECTOR.at(placement));
    let location = h.field::<[u32; 2]>(me, retyped(ObjectCore::LOCATION));
    h.set_field(placement, SoundPlacement::LOCATION, location);
    let one = u128::from(h.read_u32(ONE));
    h.call("projectile sound start 1895f0", GuestCall::new(PLAY_SOUND_AT).edx(placement).xmm0(one).args([sound])).await;
}

/// The damage packet to the object the projectile was stuck in (the
/// former parent after a super detonation).
async fn damage_stuck_object<H: Callout>(h: &mut H, frame: u32, object: u32, me: u32, d: u32) {
    let projectile = kind_part(me);
    let super_ = h.field(frame, Frame::SUPER) != 0;
    let boarding = bit(h.field(projectile, ProjectilePart::FLAGS), flag::BOARDING);
    let effect = if boarding {
        h.field(d, Proj::BOARDING_ATTACHED_DETONATION_DAMAGE).0
    } else if super_ {
        h.field(d, Proj::ATTACHED_SUPER_DETONATION_DAMAGE).0
    } else {
        h.field(d, Proj::ATTACHED_DETONATION_DAMAGE).0
    };
    let who = if super_ { h.field(frame, Frame::FORMER_PARENT) } else { h.field(me, ObjectCore::PARENT).0 };
    if who == NONE || effect == NONE {
        return;
    }
    let packet = frame.wrapping_add(PACKET_AT);
    h.set_field(packet, DamagePacket::MATERIAL, 0xffff);
    h.call("projectile damage init d6660", GuestCall::new(NEW_DAMAGE_PACKET).edx(packet).args([effect])).await;
    let reporting = h.field(d, Proj::DAMAGE_REPORTING_TYPE);
    // `d6660` writes the effect at `+0` and clears the rest.
    let flags = h.field(packet, DamagePacket::FLAGS);
    let source = h.field(frame, Frame::DAMAGE_SCALE);
    h.set_field(packet, DamagePacket::REPORTING, (reporting & 0x3f) | 0x80);
    h.set_field(packet, DamagePacket::SCALE, source);
    h.set_field(packet, DamagePacket::FLAGS, flags | 0x1008);
    let (origin, direction) = (DamagePacket::ORIGIN.at(packet), DamagePacket::DIRECTION.at(packet));
    h.call("projectile world basis b9fc0", GuestCall::new(WORLD_BASIS).eax(object).esi(direction).edi(0)).await;
    h.call("projectile world position b9dd0", GuestCall::new(WORLD_POSITION).eax(object).esi(origin)).await;
    let [x, y, z] = h.field(packet, DamagePacket::ORIGIN);
    let at = DamagePacket::POSITION.at(packet);
    h.write_u32(at, x);
    let kind = h.field(kind_part(me), ProjectilePart::PACKET_KIND);
    h.write_u32(at.wrapping_add(8), z);
    h.set_field(packet, DamagePacket::KIND, kind);
    h.write_u32(at.wrapping_add(4), y);
    let owner = h.call("projectile marker triple bc190", GuestCall::new(COPY_DAMAGE_OWNER).eax(object).ecx(DamagePacket::OWNER.at(packet))).await;
    // fc809..fc81a retains the owner call's registers and the origin.
    let damage = GuestCall::new(DAMAGE_OBJECT)
        .eax(owner.eax)
        .ecx(owner.ecx)
        .esi(origin)
        .args([packet, who, NONE, NONE, NONE, 0]);
    h.call("projectile damage instance d7b80", damage).await;
}

/// The sweep down the image's sweep rows (one row) for ground under the
/// object; a hit takes its material and clears [`Frame::AIRBORNE`].
async fn ground_sweep<H: Callout>(h: &mut H, frame: u32, object: u32) {
    let hit_record = frame.wrapping_add(AREA_AT);
    let none = h.read_u16(NO_SURFACE);
    h.set_field(frame, Frame::MATERIAL, none);
    let mut row = 0u32;
    let mut at = SWEEP_TABLE;
    loop {
        let x = h.field(frame, Frame::SWEEP_LENGTH);
        let v = [h.f32_at(at.wrapping_sub(8)) * x, h.f32_at(at.wrapping_sub(4)) * x, h.f32_at(at) * x];
        h.set_field(frame, Frame::SWEEP, v);
        h.set_field(hit_record, SweepHit::MATERIAL, 0xffff);
        let args = [SWEEP_FLAGS, Frame::POSITION.at(frame), Frame::SWEEP.at(frame), object, NONE, hit_record];
        let hit = h.call("projectile ground sweep 1697c0", GuestCall::new(GROUND_SWEEP).args(args)).await.eax & 0xff != 0;
        if hit {
            let material = h.field(hit_record, SweepHit::MATERIAL);
            h.set_field(frame, Frame::MATERIAL, material);
            h.set_field(frame, Frame::AIRBORNE, 0);
            return;
        }
        row += 0xc;
        at = at.wrapping_add(0xc);
        if row >= 0xc {
            return;
        }
    }
}

/// [`callee::COPY_DAMAGE_OWNER`] as retail inlines it: the body's damage
/// owner object, player and team into `to`.
fn copy_damage_owner<H: Callout>(h: &mut H, object: u32, to: u32) {
    let body = h.body(Datum(object));
    let (owner_object, owner_player, owner_team) = (
        h.field(body, ObjectCore::DAMAGE_OWNER_OBJECT),
        h.field(body, ObjectCore::DAMAGE_OWNER_PLAYER),
        h.field(body, ObjectCore::DAMAGE_OWNER_TEAM),
    );
    h.set_field(to, DamageOwner::OBJECT, owner_object.0);
    h.set_field(to, DamageOwner::PLAYER, owner_player.0);
    h.set_field(to, DamageOwner::TEAM, owner_team as u16);
}

/// The area damage of the detonation (the super, boarding or plain
/// damage effect).
async fn damage_area<H: Callout>(h: &mut H, frame: u32, object: u32, me: u32, d: u32) {
    let projectile = kind_part(me);
    let super_ = h.field(frame, Frame::SUPER) != 0;
    let effect = if super_ {
        h.field(d, Proj::SUPER_DETONATION_DAMAGE).0
    } else if bit(h.field(projectile, ProjectilePart::FLAGS), flag::BOARDING) {
        h.field(d, Proj::BOARDING_DETONATION_DAMAGE).0
    } else {
        h.field(d, Proj::DETONATION_DAMAGE).0
    };
    if effect == NONE {
        return;
    }
    let packet = frame.wrapping_add(AREA_AT);
    h.set_field(packet, DamagePacket::MATERIAL, 0xffff);
    h.call("projectile damage init d6660", GuestCall::new(NEW_DAMAGE_PACKET).edx(packet).args([effect])).await;
    let reporting = h.field(d, Proj::DAMAGE_REPORTING_TYPE);
    h.set_field(packet, DamagePacket::REPORTING, reporting & 0x3f);
    copy_damage_owner(h, object, DamagePacket::OWNER.at(packet));
    let source = h.field(frame, Frame::DAMAGE_SCALE);
    h.set_field(packet, DamagePacket::SCALE, source);
    let location = DamagePacket::LOCATION.at(packet);
    h.call("projectile root position ba300", GuestCall::new(ROOT_LOCATION).eax(location).ecx(object)).await;
    let [px, py, pz] = h.field::<[u32; 3]>(frame, retyped(Frame::POSITION));
    let (origin, position, direction) =
        (DamagePacket::ORIGIN.at(packet), DamagePacket::POSITION.at(packet), DamagePacket::DIRECTION.at(packet));
    let forward = Frame::FORWARD.at(frame);
    h.write_u32(position.wrapping_add(8), pz);
    h.write_u32(origin.wrapping_add(8), pz);
    let fy = h.read_u32(forward.wrapping_add(4));
    h.write_u32(position.wrapping_add(4), py);
    h.write_u32(origin.wrapping_add(4), py);
    let fx = h.read_u32(forward);
    h.write_u32(direction.wrapping_add(4), fy);
    h.write_u32(position, px);
    h.write_u32(origin, px);
    let fz = h.read_u32(forward.wrapping_add(8));
    h.write_u32(direction, fx);
    let kind = h.field(projectile, ProjectilePart::PACKET_KIND);
    h.write_u32(direction.wrapping_add(8), fz);
    h.set_field(packet, DamagePacket::KIND, kind);
    h.call("projectile damage area d6c80", GuestCall::new(DAMAGE_AREA).args([packet, NONE])).await;
}

/// `fc3d8..fc62f`: the super detonation. The parent's surplus children
/// of this projectile have their arming and age scaled by random draws;
/// the rest are spent and their positions averaged; the object leaves the
/// parent and is placed at that mean. `me` is the object's body, `d` its
/// definition.
async fn super_detonate<H: Callout>(h: &mut H, frame: u32, object: u32, me: u32, d: u32, tag: u32, parent: u32) {
    let pb = h.body(Datum(parent));
    h.set_field(frame, Frame::CHILDREN, 0);
    let mut count = 0u32;
    // The parent's damage flags, low byte: bit 2.
    if !bit(u32::from(h.read_u8(ObjectCore::DAMAGE_FLAGS.at(pb))), 2) {
        let mut c = h.field(pb, ObjectCore::FIRST_CHILD).0;
        while c != NONE {
            let cb = h.body(Datum(c));
            if h.field(cb, ObjectCore::DEFINITION).0 == tag
                && !bit(h.field(kind_part(cb), ProjectilePart::FLAGS), flag::SUPER_SPENT)
            {
                count = count.wrapping_add(1);
            }
            c = h.field(cb, ObjectCore::NEXT_SIBLING).0;
        }
    }
    h.set_field(frame, Frame::CHILDREN, count);
    // Only a parent of body kind 0 (a biped).
    if h.field(pb, ObjectCore::BODY_KIND) != 0 {
        return;
    }
    let keep = h.field(d, Proj::SUPER_DETONATION_PROJECTILE_COUNT);
    if keep == 0 || (count as u16 as i16) <= keep {
        return;
    }
    if h.field(kind_part(pb), UnitPart::PLAYER).0 != NONE {
        let mode = h.read_u32(MODE_RECORD);
        if h.read_u32(mode.wrapping_add(8)) == 1 {
            return;
        }
    }

    // The children: the surplus scaled, the rest summed and spent.
    let mut esi = pb;
    let zero = h.read_u32(ZERO_VECTOR);
    copy3(h, zero, Frame::MEAN.at(frame));
    let mut c = h.field(pb, ObjectCore::FIRST_CHILD).0;
    while c != NONE {
        let cb = h.body(Datum(c));
        let child = kind_part(cb);
        if h.field(cb, ObjectCore::DEFINITION) == h.field(me, ObjectCore::DEFINITION)
            && !bit(h.field(child, ProjectilePart::FLAGS), flag::SUPER_SPENT)
        {
            if (count as u16 as i16) > keep {
                let state = h.read_u32(RANDOM_STATE);
                esi = state; // fc558
                for timer in [ProjectilePart::ARMING, ProjectilePart::AGE] {
                    let r = h.call("projectile random 259a0", GuestCall::new(RANDOM).ecx(state)).await;
                    let r = f64_from_f80(r.st0.unwrap_or_else(|| panic!("projectile detonate: 259a0 left nothing in st(0)")));
                    let v = f64::from(h.field(child, timer));
                    h.set_field(child, timer, (r * v) as f32);
                }
            } else {
                let f = h.field(child, ProjectilePart::FLAGS) | 1 << flag::SUPER_SPENT;
                h.set_field(child, ProjectilePart::FLAGS, f);
                h.set_field(child, ProjectilePart::FLAGS, f | 1 << flag::DETONATED);
                h.write_u32(ProjectilePart::ARMING.at(child), 0);
                h.write_u32(ProjectilePart::AGE.at(child), 0);
                esi = Frame::CHILD_POSITION.at(frame); // fc507
                h.call("projectile world position b9dd0", GuestCall::new(WORLD_POSITION).eax(c).esi(esi)).await;
                let (a, p) = (h.field(frame, Frame::MEAN), h.field(frame, Frame::CHILD_POSITION));
                h.set_field(frame, Frame::MEAN, [a[0] + p[0], a[1] + p[1], a[2] + p[2]]);
            }
            count = count.wrapping_sub(1);
            h.set_field(frame, Frame::CHILDREN, count);
        }
        c = h.field(cb, ObjectCore::NEXT_SIBLING).0;
    }

    // The sum averaged over the super detonation count; the object leaves
    // its parent and is placed there.
    let n = i32::from(h.field(d, Proj::SUPER_DETONATION_PROJECTILE_COUNT));
    let inv = h.f32_at(ONE) / n as f32;
    let a = h.field(frame, Frame::MEAN);
    h.set_field(frame, Frame::MEAN, [a[0] * inv, a[1] * inv, a[2] * inv]);
    let was = h.field(me, ObjectCore::PARENT).0;
    h.set_field(frame, Frame::FORMER_PARENT, was);
    h.call("projectile detach b9a90", GuestCall::new(DETACH).ebx(object)).await;
    copy3(h, ObjectCore::POSITION.at(me), Frame::CHILD_POSITION.at(frame));
    let place = GuestCall::new(PLACE).eax(Frame::MEAN.at(frame)).ecx(0).edx(0).args([object, 0, 0]);
    h.call("projectile place b75a0", place).await;
    let now = h.field(me, ObjectCore::PARENT).0;
    let path = GuestCall::new(CLEAR_PATH)
        .ecx(Frame::CHILD_POSITION.at(frame))
        .ebx(object)
        .esi(esi)
        .edi(object)
        .args([now]);
    h.call("projectile relative bc1d0", path).await;
    h.set_field(frame, Frame::SUPER, 1);
}

/// Clears the `0x60` bytes of a descriptor, a dword at a time.
fn clear_descriptor<H: GuestMem + ?Sized>(h: &mut H, at: u32) {
    for i in 0..EffectSpawn::SIZE / 4 {
        h.write_u32(at.wrapping_add(4 * i), 0);
    }
}

/// `fcbc0 (eax: position, ecx: forward, edx: tag, esi: damage owner or 0;
/// stack: super flag, airborne flag)`; `ret 8`: spawns the projectile's
/// detonation effect, `entry` being the callee's `ESP` at its first
/// instruction.
#[allow(clippy::too_many_arguments)]
pub async fn spawn_effect<H: Callout>(
    h: &mut H,
    entry: u32,
    position: u32,
    forward: u32,
    tag: u32,
    saved_ebx: u32,
    owner: u32,
    super_: u32,
    airborne: u32,
) {
    let frame = entry.wrapping_sub(SPAWN_FRAME_BYTES);
    h.enter(frame);
    let d = h.definition(tag);
    let points = SpawnFrame::POINTS.at(frame);
    let point = |k: u32| points.wrapping_add(ChainPoint::SIZE * k);

    let p = h.field::<[f32; 3]>(position, Off::new(0));
    for k in (0..4).rev() {
        h.set_field(point(k), ChainPoint::POSITION, p);
    }
    let f = h.field::<[f32; 3]>(forward, Off::new(0));
    h.set_field(point(0), ChainPoint::DIRECTION, f);
    let v = h.read_u32(SPAWN_VECTOR);
    copy3(h, v, ChainPoint::DIRECTION.at(point(1)));
    let up = h.read_u32(UP_VECTOR);
    copy3(h, up, ChainPoint::DIRECTION.at(point(2)));
    h.set_field(point(3), ChainPoint::DIRECTION, [0.0f32 - f[0], 0.0f32 - f[1], 0.0f32 - f[2]]);
    h.set_field(point(0), ChainPoint::NAME, point_name::FORWARD);
    h.set_field(point(1), ChainPoint::NAME, point_name::SPAWN);
    h.set_field(point(2), ChainPoint::NAME, point_name::UP);
    h.set_field(point(3), ChainPoint::NAME, point_name::BACKWARD);

    let effect = if super_ as u8 != 0 {
        h.field(d, Proj::SUPER_DETONATION).0
    } else if airborne as u8 != 0 {
        h.field(d, Proj::AIRBORNE_DETONATION_EFFECT).0
    } else {
        h.field(d, Proj::GROUND_DETONATION_EFFECT).0
    };
    let desc = frame.wrapping_add(SPAWN_DESCRIPTOR_AT);
    clear_descriptor(h, desc);
    h.set_field(desc, EffectSpawn::NODE, 0xffff);
    h.set_field(desc, EffectSpawn::OBJECT, NONE);
    h.set_field(desc, EffectSpawn::OWNER_OBJECT, NONE);
    h.set_field(desc, EffectSpawn::OWNER_PLAYER, NONE);
    h.set_field(desc, EffectSpawn::OWNER_TEAM, 0xffff);
    h.set_field(desc, EffectSpawn::COLOUR_A, WHITE_GREY);
    h.set_field(desc, EffectSpawn::COLOUR_B, WHITE_GREY);
    h.set_field(desc, EffectSpawn::CLEARED_34, 0);
    h.set_field(desc, EffectSpawn::CLEARED_38, 0);
    h.set_field(desc, EffectSpawn::CLEARED_3C, 0);
    h.set_field(desc, EffectSpawn::CLEARED_30, 0);
    h.set_field(desc, EffectSpawn::RECORD, 0);
    let one = h.read_u32(ONE);
    h.set_field(desc, EffectSpawn::INTENSITY, one);
    h.set_field(desc, EffectSpawn::LIFT, one);
    h.set_field(desc, EffectSpawn::EFFECT, effect);
    h.set_field(desc, EffectSpawn::POINT_COUNT, 4);
    h.set_field(desc, EffectSpawn::POINTS, points);
    h.set_field(desc, EffectSpawn::FLAGS, 4);
    if owner != 0 {
        copy3(h, owner, EffectSpawn::OWNER.at(desc));
    }
    // fcd96 restores the caller's ebx before the call at fcdb8.
    h.call("projectile spawn 175fa0", GuestCall::new(SPAWN).ebx(saved_ebx).args([desc])).await;
}

/// `fcea0 (eax: tag; stack: position, forward, damage owner or 0,
/// material, normal)`; `ret 14`: the chain effects and the sounds the
/// material names, `entry` being the callee's `ESP` at its first
/// instruction.
#[allow(clippy::too_many_arguments)]
pub async fn material_effects<H: Callout>(
    h: &mut H,
    entry: u32,
    tag: u32,
    position: u32,
    forward: u32,
    owner: u32,
    material: u32,
    normal: u32,
) {
    // `push ebp; mov ebp, esp; and esp, -8; sub esp, 154h`, then three
    // saved registers.
    let base = entry.wrapping_sub(4) & !7;
    let frame = base.wrapping_sub(SOUNDS_FRAME_BYTES);
    h.enter(frame);
    let d = h.definition(tag);
    let location = MaterialFrame::LOCATION.at(frame);
    let sounds = MaterialFrame::SOUNDS.at(frame);
    let chain = MaterialFrame::CHAIN_EFFECTS.at(frame);
    let desc = frame.wrapping_add(MATERIAL_SPAWN_AT);
    let point = frame.wrapping_add(MATERIAL_POINT_AT);

    h.call("projectile location 11bed0", GuestCall::new(LOCATION).edx(position).esi(location)).await;
    let slots = GuestCall::new(MATERIAL_SLOTS)
        .ecx(chain.wrapping_add(4))
        .edx(chain.wrapping_add(8))
        .esi(sounds)
        .edi(sounds.wrapping_add(4))
        .args([position, d, 0x0f, material, chain, sounds.wrapping_add(8)]);
    h.call("projectile sound slots fd740", slots).await;

    // The three chain effects.
    for i in 0..3u32 {
        let slot = h.element(frame, MaterialFrame::CHAIN_EFFECTS, i);
        if slot == NONE {
            continue;
        }
        let call = GuestCall::new(CHAIN_POINT).eax(point).ecx(position).edx(forward).args([normal]);
        h.call("projectile chain point 1763a0", call).await;
        let one = h.read_u32(ONE);
        clear_descriptor(h, desc);
        h.set_field(desc, EffectSpawn::NODE, 0xffff);
        h.set_field(desc, EffectSpawn::OBJECT, NONE);
        h.set_field(desc, EffectSpawn::OWNER_OBJECT, NONE);
        h.set_field(desc, EffectSpawn::OWNER_PLAYER, NONE);
        h.set_field(desc, EffectSpawn::OWNER_TEAM, 0xffff);
        h.set_field(desc, EffectSpawn::COLOUR_A, WHITE_GREY);
        h.set_field(desc, EffectSpawn::COLOUR_B, WHITE_GREY);
        h.set_field(desc, EffectSpawn::POINTS, point);
        h.set_field(desc, EffectSpawn::CLEARED_34, 0);
        h.set_field(desc, EffectSpawn::CLEARED_38, 0);
        h.set_field(desc, EffectSpawn::INTENSITY, one);
        h.set_field(desc, EffectSpawn::LIFT, one);
        h.set_field(desc, EffectSpawn::CLEARED_3C, 0);
        h.set_field(desc, EffectSpawn::CLEARED_30, 0);
        h.set_field(desc, EffectSpawn::RECORD, 0);
        h.set_field(desc, EffectSpawn::EFFECT, slot);
        h.set_field(desc, EffectSpawn::POINT_COUNT, 6);
        h.set_field(desc, EffectSpawn::FLAGS, 4);
        if owner != 0 {
            copy3(h, owner, EffectSpawn::OWNER.at(desc));
        }
        h.call("projectile spawn 175fa0", GuestCall::new(SPAWN).ebx(0).args([desc])).await;
    }

    // The three sounds.
    let placement = frame.wrapping_add(MATERIAL_SOUND_AT);
    let play = desc;
    for i in 0..3u32 {
        let slot = h.element(frame, MaterialFrame::SOUNDS, i);
        if slot == NONE {
            continue;
        }
        let at = SoundPlacement::POSITION.at(placement);
        let p = h.read_u32(position);
        h.write_u32(at, p);
        let py = h.read_u32(position.wrapping_add(4));
        let pz = h.read_u32(position.wrapping_add(8));
        h.write_u32(at.wrapping_add(8), pz);
        h.write_u32(at.wrapping_add(4), py);
        let scale = h.call("projectile sound scale 188dd0", GuestCall::new(SOUND_SCALE).eax(forward)).await.eax;
        let one = h.read_u32(ONE);
        h.set_field(placement, SoundPlacement::SCALE, scale);
        let v = h.read_u32(SOUND_VECTOR);
        copy3(h, v, SoundPlacement::VECTOR.at(placement));
        let [loc_a, loc_b] = h.field(frame, MaterialFrame::LOCATION);
        h.set_field(placement, SoundPlacement::LOCATION, [loc_a, loc_b]);
        h.set_field(play, SoundPlay::BYTE_2, 0);
        h.set_field(play, SoundPlay::KIND, 0);
        let words: [u32; 9] = h.field(placement, Off::new(0));
        h.set_field(play, SoundPlay::PLACEMENT, words);
        h.set_field(play, SoundPlay::WORD_48, NONE);
        h.set_field(play, SoundPlay::WORD_44, NONE);
        h.set_field(play, SoundPlay::GAIN, one);
        h.set_field(play, SoundPlay::CLASS, 0x11);
        h.set_field(play, SoundPlay::WORD_8, 0);
        h.set_field(play, SoundPlay::WORD_50, 0);
        h.set_field(play, SoundPlay::WORD_4C, 0);
        h.set_field(play, SoundPlay::WORD_54, 0);
        h.call("projectile sound play 189fe0", GuestCall::new(SOUND_PLAY).eax(play).args([slot])).await;
    }
}

/// A field read as another type of the same size (a vector as its words,
/// for a copy without arithmetic).
const fn retyped<A, B>(f: Off<A>) -> Off<B> {
    Off::new(f.offset)
}
