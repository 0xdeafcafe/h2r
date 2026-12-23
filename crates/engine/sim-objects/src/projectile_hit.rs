//! The projectile's hit `faa60` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Projectile hit"), transcribed from
//! `h2 disasm` by basic-block region. Every guest callee stays one
//! [`Callout`] with the registers and stack arguments retail sets; the frame
//! is retail's, so a callee that is handed a pointer into it reads what
//! retail wrote there.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `faa60` | `eax` velocity; stack: object, record, position, velocity argument, count; `ret 14` | the velocity, the position and the velocity argument |
//!
//! The record is the collision's (`fc030`'s): `+0` its kind (4 an object,
//! 1 and 3 a surface, 2 a device), `+8` the point, `+28` the normal, `+40`
//! the object hit. The hit, in order:
//!
//! | Region | Does |
//! |---|---|
//! | [`aim`] | the velocity's direction (the up vector when it has no length) and the strength, faded by the distance when the definition's flags bit 4 say so |
//! | [`damage`] | in the two campaign modes the stun mark on the object hit; the damage packet (`d6660`, `bc190`, `30bf0`, `d7b80`, `188690`), or in mode 4 the surface of the hit object's own definition |
//! | [`impact`] | the material response row (`fd4c0`), how square the hit is (a dot and an angle, each with a random spread), whether the surface row accepts it, and the row's choice of response, a word that the first jump table `0xfbd04` turns into an effect id for `fd7d0` |
//! | [`damage::second`] | a second packet on a surface hit that asks for one (`184060`) |
//! | [`response`] | the response by that word and the record's kind: the position out, the velocity reflected, scaled or replaced, the cone and speed spread (`146320`, `30bf0`), the speed clamps and the object's flags, the intensity |
//! | [`effects`] | the effect descriptor, the effect spawns (`175fa0`), the sounds (`188dd0`, `189fe0`), the notice (`a85c0`) and the end by the second jump table `0xfbd20` (`fd560`) |
//!
//! The frame of `faa60` is `0x218` bytes of locals and four saved registers
//! at `ESP - 0x228`; `s` below is that base, and a retail `[esp + x]` with
//! the four registers pushed is `s + x`. Each pushed argument moves a later
//! `[esp + x]` by four bytes; the notes say where. The image's xmm registers
//! hold constants across the callees (`xmm1` and `xmm5` zero, `xmm2` and
//! `xmm4` one, `xmm3` zero): the callees keep them, so the kernel uses the
//! constants.

use guest_layout::{Datum, Off};

use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;

pub use crate::projectile_detonate::{DamagePacket, EffectSpawn, SoundPlacement, SoundPlay};

pub mod aim;
pub mod damage;
pub mod effects;
pub mod fpu;
pub mod impact;
pub mod response;

pub(crate) const NONE: u32 = u32::MAX;

/// Bytes of `faa60`'s frame below its entry `ESP`: `0x218` of locals and
/// four saved registers.
pub const FRAME_BYTES: u32 = 0x228;

/// The guest functions the hit calls.
pub mod callee {
    /// The definition's material response row for a material; `eax`.
    pub const MATERIAL_RESPONSE: u32 = 0x000f_d4c0;
    /// Whether a material has a response; `eax`.
    pub const MATERIAL_KNOWN: u32 = 0x0018_8690;
    /// The angle between a normal (`ecx`) and a direction (`edx`); `xmm0`.
    pub const ANGLE: u32 = 0x0011_ce20;
    /// Fills the effect and sound arrays for an effect id and a material.
    pub const EFFECT_SET: u32 = 0x000f_d7d0;
    /// Runs the device response of the object in `eax`.
    pub const FLIP: u32 = 0x000f_bfd0;
    /// Closes the hit: the object hit, its node, the point and the
    /// record's location.
    pub const CLOSE: u32 = 0x000f_d560;
    /// Applies a damage packet to a surface.
    pub const SURFACE_DAMAGE: u32 = 0x0018_4060;
    /// Makes `eax`'s vector unit, or copies `ecx`'s when it is too short.
    pub const FACE: u32 = 0x0012_01a0;
    /// Tells the game of the hit's effects.
    pub const NOTICE: u32 = 0x000a_85c0;
    /// Makes `eax`'s vector unit; its length in `xmm0`.
    pub const NORMALIZE: u32 = 0x0003_0bf0;
    /// Turns a vector by a random angle in a cone.
    pub const CONE: u32 = 0x0014_6320;
    /// The replica settle.
    pub const REPLICA: u32 = 0x000b_9b90;
    /// Raises the projectile's state.
    pub const RAISE_STATE: u32 = 0x000f_aa30;
    /// Starts a damage packet at `edx` for a damage effect.
    pub const NEW_DAMAGE_PACKET: u32 = 0x000d_6660;
    /// Applies a damage packet to one object.
    pub const DAMAGE_OBJECT: u32 = 0x000d_7b80;
    /// Copies the object's damage owner (player, object, team) to `ecx`.
    pub const COPY_DAMAGE_OWNER: u32 = 0x000b_c190;
    /// The sound scale of a direction (`eax`).
    pub const SOUND_SCALE: u32 = 0x0018_8dd0;
    /// Spawns an effect from an [`super::EffectSpawn`] descriptor.
    pub const SPAWN: u32 = 0x0017_5fa0;
    /// Plays a sound from a [`super::SoundPlay`] at `eax`.
    pub const SOUND_PLAY: u32 = 0x0018_9fe0;
    /// Fills a chain point record at `eax` from a position and a direction.
    pub const CHAIN_POINT: u32 = 0x0017_63a0;
}

/// The guest globals and image constants the hit reads.
pub mod global {
    /// The pointer to the image's random generator.
    pub const RANDOM_STATE: u32 = 0x004e_7408;
    /// The pointer to the up vector.
    pub const UP_VECTOR: u32 = 0x0046_87b0;
    /// The pointer to the down vector, [`super::callee::FACE`]'s fallback.
    pub const DOWN_VECTOR: u32 = 0x0046_87bc;
    /// The pointer to the sound vector, which a velocity is also set to.
    pub const SOUND_VECTOR: u32 = 0x0046_87a4;
    /// The word that marks "no surface".
    pub const NO_SURFACE: u32 = 0x0047_d8e0;

    /// A random draw (a 16-bit integer) to `0..1`.
    pub const RANDOM_SCALE: u32 = 0x0045_dc50;
    /// `2^32`: added to a draw that loads negative.
    pub const NEGATIVE_FIX: u32 = 0x0045_dbb8;
    /// Taken from the angle.
    pub const ANGLE_BIAS: u32 = 0x0041_23ec;
    /// How far a device hit pushes the point out along the normal.
    pub const PUSH_OUT: u32 = 0x0045_dc70;
    /// The speed squared under which the projectile is at rest.
    pub const SPEED_LIMIT: u32 = 0x0045_df88;
    /// The normal's z over which a surface faces up.
    pub const LIFT_LIMIT: u32 = 0x0044_ae90;
    /// The angle to the intensity.
    pub const INTENSITY_SCALE: u32 = 0x0045_e26c;
    /// The dot over which the hit's effects spawn.
    pub const DOT_LIMIT: u32 = 0x0045_dc20;
}

/// The projectile definition's flags (`+0xbc`): bit 4 the strength fades
/// by distance, bit 5 a unit hit is stunned. The generated layout leaves
/// this field out (`Obje`'s `FLAGS` takes the name).
pub(crate) const PROJECTILE_FLAGS: Off<u32> = Off::new(0xbc);

guest_layout::layout! {
    /// The collision record (`fc030`'s).
    pub struct CollisionRecord: 0x5c {
        /// 4 an object, 1 and 3 a surface, 2 a device.
        KIND kind @ 0x00: u32,
        POSITION position @ 0x08: [f32; 3],
        /// The point's location record.
        LOCATION location @ 0x1c: [u32; 2],
        MATERIAL material @ 0x24: u16,
        NORMAL normal @ 0x28: [f32; 3],
        /// Handed to [`callee::SURFACE_DAMAGE`] in `eax`.
        SURFACE surface @ 0x3c: u32,
        /// The object hit, none for none.
        OBJECT object @ 0x40: u32,
        /// Handed to [`callee::DAMAGE_OBJECT`] after the node.
        PART part @ 0x44: u16,
        /// The node of the object hit.
        NODE node @ 0x46: u16,
        /// Handed to [`callee::SURFACE_DAMAGE`] last.
        SURFACE_INDEX surface_index @ 0x50: u32,
        /// Bit 3: a surface hit raises a second packet.
        FLAGS flags @ 0x58: u8,
        /// Handed to [`callee::SURFACE_DAMAGE`] first.
        SURFACE_BYTE surface_byte @ 0x59: u8,
        /// Handed to [`callee::DAMAGE_OBJECT`] last but one.
        MARKER marker @ 0x5a: u16,
    }
}

guest_layout::layout! {
    /// `faa60`'s frame (`ESP` after the four saved registers).
    pub struct Frame: 0x240 {
        /// The velocity's length.
        SPEED speed @ 0x10: f32,
        /// The response word, after the impact.
        RESPONSE response @ 0x10: u32,
        /// The material response row.
        ROW row @ 0x14: u32,
        /// Whether the response word is 3.
        WORD_IS_3 word_is_3 @ 0x1a: u8,
        /// Whether the response word is 0.
        WORD_IS_0 word_is_0 @ 0x1b: u8,
        INTENSITY intensity @ 0x1c: f32,
        /// The angle between the normal and the direction.
        ANGLE angle @ 0x20: f32,
        /// Whether the projectile is at rest after the hit.
        AT_REST at_rest @ 0x20: u8,
        DEFINITION definition @ 0x24: u32,
        STRENGTH strength @ 0x28: f32,
        /// The object's index times twelve (its header's offset).
        HEADER_OFFSET header_offset @ 0x2c: u32,
        /// Whether the object is not a mode-4 replica.
        NOT_REPLICA not_replica @ 0x33: u8,
        LIFT lift @ 0x34: f32,
        /// The velocity's direction.
        DIRECTION direction @ 0x38: [f32; 3],
        MATERIAL material @ 0x44: u16,
        /// A random draw's integer.
        SCRATCH scratch @ 0x48: u32,
        /// The direction copied, then the reflected velocity.
        COPY copy @ 0x4c: [f32; 3],
        /// How square the hit is.
        DOT dot @ 0x58: f32,
        BODY body @ 0x5c: u32,
        /// The material's sounds, none for an empty slot.
        SOUNDS sounds @ 0xe8: [u32; 3],
        /// The material's effects, none for an empty slot.
        EFFECTS effects @ 0xf4: [u32; 3],
        /// A second draw's integer.
        SCRATCH_2 scratch_2 @ 0x124: u32,
    }
}

/// Where the [`DamagePacket`], then the [`EffectSpawn`], sit in [`Frame`].
pub const PACKET_AT: u32 = 0x60;
/// Where the sound's [`SoundPlacement`] is gathered in [`Frame`].
pub const SOUND_AT: u32 = 0x100;
/// Where the [`SoundPlay`] sits in [`Frame`].
pub const SOUND_PLAY_AT: u32 = 0x128;
/// Where the chain point record sits in [`Frame`].
pub const CHAIN_POINT_AT: u32 = 0x180;

/// One call of `faa60`: its arguments and the pointers it reads often.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    /// The frame's base ([`Frame`]), `ESP - FRAME_BYTES`.
    pub frame: u32,
    /// The object's handle.
    pub object: u32,
    /// The collision record (`ebp`).
    pub record: u32,
    /// The velocity (`esi`).
    pub velocity: u32,
    /// Where the hit point goes out.
    pub position: u32,
    /// The velocity argument's vector.
    pub vel_arg: u32,
    /// The count argument.
    pub count: u32,
    /// The object's body (`ebx`).
    pub me: u32,
    /// The object's definition (`[esp + 24h]`).
    pub def: u32,
}

impl Hit {
    /// The projectile part of the object's body.
    pub fn projectile(&self) -> u32 {
        kind_part(self.me)
    }

    /// An address in the frame.
    pub fn at(&self, offset: u32) -> u32 {
        self.frame.wrapping_add(offset)
    }
}

/// The body of the object a handle names.
pub(crate) fn body_of<H: GuestMem + ?Sized>(h: &H, handle: u32) -> u32 {
    h.body(Datum(handle))
}

/// The type byte of the object a handle names (its header's `+3`).
pub(crate) fn type_of<H: GuestMem + ?Sized>(h: &H, handle: u32) -> u8 {
    h.read_u8(h.header(Datum(handle)).wrapping_add(3))
}

/// `comiss`-clamp: below `lo` is `lo`, above `hi` is `hi`, else (a NaN
/// included) the value itself, as retail's `comiss`/`jbe` pairs choose.
pub(crate) fn clamp(v: f32, lo: f32, hi: f32) -> f32 {
    if lo > v {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// `faa60 (eax: velocity; stack: object, record, position, velocity
/// argument, count)`; `ret 14`. `entry` is the entry's `ESP`.
#[allow(clippy::too_many_arguments)]
pub async fn hit<H: Callout>(h: &mut H, entry: u32, velocity: u32, object: u32, record: u32, position: u32, vel_arg: u32, count: u32) {
    let frame = entry.wrapping_sub(FRAME_BYTES);
    h.enter(frame);
    let me = h.body(Datum(object));
    let tag = h.field(me, ObjectCore::DEFINITION).0;
    let def = h.definition(tag);
    let c = Hit { frame, object, record, velocity, position, vel_arg, count, me, def };

    aim::aim(h, &c);
    damage::damage(h, &c).await;
    let row = impact::surface(h, &c).await;
    let ok = impact::accepts(h, &c, row);
    let word = impact::choose(h, &c, row, ok);
    impact::arms(h, &c, word).await;
    damage::second(h, &c).await;
    response::respond(h, &c, row).await;
    response::spread(h, &c, row).await;
    response::settle(h, &c).await;
    response::intensity(h, &c, row);
    effects::effects(h, &c).await;
}
