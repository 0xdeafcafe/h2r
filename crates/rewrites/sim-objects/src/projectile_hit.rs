//! The projectile's hit `faa60` as a typed kernel
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Projectile hit"), transcribed from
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
//! | [`aim`] | the velocity's direction (the up vector when it has no length) and the strength, faded by the distance when the definition's `+bc` bit 4 says so |
//! | [`damage`] | in the two campaign modes the stun mark on the object hit; the damage packet (`d6660`, `bc190`, `30bf0`, `d7b80`, `188690`), or in mode 4 the surface of the hit object's own definition |
//! | [`impact`] | the surface (`fd4c0`), how square the hit is (a dot and an angle, each with a random spread), whether the surface row accepts it, and the row's choice of response, a word that the first jump table `0xfbd04` turns into an effect id for `fd7d0` |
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

use guest_layout::Datum;

use crate::callout::Callout;
use crate::damage::guest::GuestMem;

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

/// The guest functions and tables.
pub mod addr {
    pub const SURFACE_ROW: u32 = 0x000f_d4c0;
    pub const SURFACE_OF: u32 = 0x0018_8690;
    pub const ANGLE: u32 = 0x0011_ce20;
    pub const EFFECT_SET: u32 = 0x000f_d7d0;
    pub const FLIP: u32 = 0x000f_bfd0;
    pub const CLOSE: u32 = 0x000f_d560;
    pub const SURFACE_DAMAGE: u32 = 0x0018_4060;
    pub const FACE: u32 = 0x0012_01a0;
    pub const NOTICE: u32 = 0x000a_85c0;
    pub const NORMALIZE: u32 = 0x0003_0bf0;
    pub const CONE: u32 = 0x0014_6320;
    pub const REPLICA: u32 = 0x000b_9b90;
    pub const RAISE_STATE: u32 = 0x000f_aa30;
    pub const DAMAGE_INIT: u32 = 0x000d_6660;
    pub const DAMAGE_INSTANCE: u32 = 0x000d_7b80;
    pub const MARKER_TRIPLE: u32 = 0x000b_c190;
    pub const SOUND_SCALE: u32 = 0x0018_8dd0;
    pub const SPAWN: u32 = 0x0017_5fa0;
    pub const SOUND_PLAY: u32 = 0x0018_9fe0;
    pub const CHAIN_POINT: u32 = 0x0017_63a0;

    /// The pointer to the image's random generator.
    pub const RANDOM_STATE: u32 = 0x004e_7408;
    /// The pointer to the up vector.
    pub const UP_VECTOR: u32 = 0x0046_87b0;
    /// The pointer to the down vector, `1201a0`'s fallback in `ecx`.
    pub const DOWN_VECTOR: u32 = 0x0046_87bc;
    /// The pointer to the sound vector, which a velocity is also set to.
    pub const SOUND_VECTOR: u32 = 0x0046_87a4;
    /// The word that marks "no surface".
    pub const NO_SURFACE: u32 = 0x0047_d8e0;
    /// The first jump table (`0xfb105`): seven code addresses by the row's
    /// response word.
    pub const JUMP_A: u32 = 0x000f_bd04;
    /// The second jump table (`0xfbc2f`).
    pub const JUMP_B: u32 = 0x000f_bd20;

    /// The image's `f32` constants.
    pub const RANDOM_SCALE: u32 = 0x0045_dc50;
    pub const NEGATIVE_FIX: u32 = 0x0045_dbb8;
    pub const ANGLE_BIAS: u32 = 0x0041_23ec;
    pub const PUSH_OUT: u32 = 0x0045_dc70;
    pub const SPEED_LIMIT: u32 = 0x0045_df88;
    pub const LIFT_LIMIT: u32 = 0x0044_ae90;
    pub const INTENSITY_SCALE: u32 = 0x0045_e26c;
    pub const DOT_LIMIT: u32 = 0x0045_dc20;
}

/// The first jump table's targets, from the image's table at `0xfbd04`: the
/// response word `0..=6` of the surface row.
pub const TABLE_A: [u32; 7] = [0x000f_b118, 0x000f_b129, 0x000f_b130, 0x000f_b137, 0x000f_b13e, 0x000f_b145, 0x000f_b145];
/// The second jump table's targets, from the image's table at `0xfbd20`.
pub const TABLE_B: [u32; 7] = [0x000f_bc6c, 0x000f_bc36, 0x000f_bcf6, 0x000f_bc9e, 0x000f_bcf6, 0x000f_bcf6, 0x000f_bc36];

/// The object's body's fields.
pub mod body {
    pub const FLAGS_WORD: u32 = 0x04;
    pub const POSITION: u32 = 0x64;
    pub const LINK_B8: u32 = 0xb8;
    pub const MARKER_X: u32 = 0xc4;
    pub const MARKER_Y: u32 = 0xc8;
    pub const MARKER_W: u32 = 0xc2;
    pub const LINK_D4: u32 = 0xd4;
    pub const POWER: u32 = 0xf0;
    pub const FLAGS_BYTE: u32 = 0x10a;
    pub const FLAGS: u32 = 0x12c;
    pub const STATE: u32 = 0x130;
    pub const SURFACE: u32 = 0x132;
    pub const NORMAL: u32 = 0x134;
    pub const HIT_OBJECT: u32 = 0x140;
    pub const STUN: u32 = 0x150;
    pub const STUN_NODE: u32 = 0x154;
    pub const FALLOFF: u32 = 0x168;
    pub const FALLOFF_RANGE: u32 = 0x170;
    pub const STRENGTH: u32 = 0x188;
    pub const TYPE_WORD: u32 = 0x1a8;
}

/// The definition's fields.
pub mod def {
    pub const FLAGS: u32 = 0xbc;
    pub const RAISE: u32 = 0xd8;
    pub const SPEED_MIN: u32 = 0xdc;
    pub const NOTICE_EFFECT: u32 = 0xec;
    pub const PACKET_BYTE: u32 = 0x128;
    pub const SURFACE_EFFECT: u32 = 0x144;
    pub const IMPACT_EFFECT: u32 = 0x14c;
    /// The definition a definition links to (`+38`): its block (`+60` count,
    /// `+64` data) has a word at `+cc`.
    pub const LINK: u32 = 0x38;
    pub const LINK_COUNT: u32 = 0x60;
    pub const LINK_DATA: u32 = 0x64;
    pub const LINK_WORD: u32 = 0xcc;
}

/// The collision record's fields (`fc030`'s).
pub mod rec {
    pub const KIND: u32 = 0x00;
    pub const POSITION: u32 = 0x08;
    pub const WORD_1C: u32 = 0x1c;
    pub const WORD_20: u32 = 0x20;
    pub const MATERIAL: u32 = 0x24;
    pub const NORMAL: u32 = 0x28;
    pub const NORMAL_Z: u32 = 0x30;
    pub const WORD_3C: u32 = 0x3c;
    pub const HANDLE: u32 = 0x40;
    pub const WORD_44: u32 = 0x44;
    pub const NODE: u32 = 0x46;
    pub const WORD_50: u32 = 0x50;
    pub const FLAGS: u32 = 0x58;
    pub const BYTE_59: u32 = 0x59;
    pub const WORD_5A: u32 = 0x5a;
}

/// The surface row's fields (`fd4c0` answers one, `0xb4` bytes apart).
pub mod row {
    pub const FIRST: u32 = 0x02;
    pub const SECOND: u32 = 0x14;
    pub const FLAGS: u32 = 0x16;
    pub const CHANCE: u32 = 0x18;
    pub const ANGLE_LOW: u32 = 0x1c;
    pub const ANGLE_HIGH: u32 = 0x20;
    pub const SPEED_LOW: u32 = 0x24;
    pub const SPEED_HIGH: u32 = 0x28;
    pub const INTENSITY: u32 = 0x34;
    pub const CONE: u32 = 0x38;
    pub const SPREAD: u32 = 0x3c;
    pub const DAMP: u32 = 0x48;
    pub const TANGENT: u32 = 0x50;
    pub const NORMAL_KEEP: u32 = 0x54;
}

/// The frame's slots, `s + x`.
pub mod slot {
    /// The velocity's length, then the response word.
    pub const SELECTOR: u32 = 0x10;
    pub const ROW: u32 = 0x14;
    pub const INTENSITY: u32 = 0x1c;
    /// The angle, then its flag byte (`+20`) and the response flags (`+1a`,
    /// `+1b`, `+33`).
    pub const ANGLE: u32 = 0x20;
    pub const DEFINITION: u32 = 0x24;
    pub const STRENGTH: u32 = 0x28;
    pub const BODY_OFFSET: u32 = 0x2c;
    pub const LIFT: u32 = 0x34;
    pub const DIRECTION: u32 = 0x38;
    pub const SURFACE: u32 = 0x44;
    pub const SCRATCH: u32 = 0x48;
    pub const COPY: u32 = 0x4c;
    pub const DOT: u32 = 0x58;
    pub const BODY: u32 = 0x5c;
    /// The packet, then the spawn descriptor (`+60`).
    pub const PACKET: u32 = 0x60;
    pub const EFFECTS_A: u32 = 0xe8;
    pub const EFFECTS_B: u32 = 0xf4;
    pub const OBJECT: u32 = 0x22c;
    pub const RECORD: u32 = 0x230;
    pub const POSITION: u32 = 0x234;
    pub const VELOCITY_ARG: u32 = 0x238;
    pub const COUNT: u32 = 0x23c;
}

/// One call of `faa60`: its arguments and the pointers it reads often.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    /// The frame's base, `ESP - FRAME_BYTES`.
    pub s: u32,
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
    /// The frame's address `s + x`.
    pub fn l(&self, x: u32) -> u32 {
        self.s.wrapping_add(x)
    }

    /// The record's field at `x`.
    pub fn r(&self, x: u32) -> u32 {
        self.record.wrapping_add(x)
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
    let s = entry.wrapping_sub(FRAME_BYTES);
    h.enter(s);
    let me = h.body(Datum(object));
    let tag = h.read_u32(me);
    let def = h.definition(tag);
    let c = Hit { s, object, record, velocity, position, vel_arg, count, me, def };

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
