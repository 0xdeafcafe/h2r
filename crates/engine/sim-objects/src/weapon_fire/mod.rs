//! The barrel fire `104150` and its callee tree as typed kernels
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"; the caller is the
//! deferred fire `fd910` -> `fd980`, docs/engine/sim-objects/object-update-bodies-core.md).
//! Each function is read at its address with `h2 disasm`. A callee that is
//! not ported stays one [`crate::callout::Callout`] with the registers and
//! stack arguments retail sets; the guest functions are in [`addr`].
//!
//! [`leaves`] holds the small callees, leaves first.

pub mod aim_source;
pub mod ammo;
pub mod barrel;
pub mod detach;
pub mod effects;
pub mod eye;
pub mod fan;
pub mod fire;
pub mod fp;
pub mod gate;
pub mod inputs;
pub mod leaves;
pub mod magazine;
pub mod origin;
pub mod overheat;
pub mod owner;
pub mod ready;
pub mod shots;
pub mod slot;
pub mod spread;
pub mod start;
pub mod step;
pub mod state;
pub mod states;
pub mod triggers;
pub mod support;

/// No handle.
pub const NONE: u32 = u32::MAX;

/// The guest functions the kernels call.
pub mod addr {
    /// `(object: eax, types: stack 0) -> eax`, the typed object lookup.
    pub const GET_TYPED: u32 = 0x000b_adc0;
    /// `(unit: eax) -> al`.
    pub const UNIT_CAN_ACT: u32 = 0x000c_d660;
    /// `(unit: eax, slot: cx) -> eax`, the weapon handle of a unit's slot.
    pub const UNIT_SLOT_WEAPON: u32 = 0x000c_bd50;
    /// `(weapon: eax) -> eax`, the holder (typed, `WEAPON_HOLDER`).
    pub const HOLDER: u32 = 0x0010_1ec0;
    /// `(instance: edi; stack: effect) -> al; ret 4`.
    pub const EFFECT_PROBE: u32 = 0x0017_b160;
    /// `(object: edx, vector: ebx, scale: xmm0; stack: effect, extra, 0, 0) -> eax; ret 10`.
    pub const EFFECT_SPAWN: u32 = 0x0017_6780;
    /// `(object: edx; stack: effect, 0, 0, 0) -> eax; ret 10`.
    pub const HOLDER_SPAWN: u32 = 0x0017_66b0;
    /// `(eax, ecx: the sound globals' words, ebx: sound; stack: attachment, none, scale); ret 0c`.
    pub const SOUND_START: u32 = 0x0018_9060;
    /// The words `189060` takes in `eax` and `ecx`.
    pub const SOUND_ARG_A: u32 = 0x0046_87a8;
    pub const SOUND_ARG_B: u32 = 0x0046_8788;
    /// `(object: eax)`, marks the object's data changed.
    pub const MARK_CHANGED: u32 = 0x000b_7360;
    /// `(weapon: eax) -> eax`, the held test (typed, `WEAPON_HELD_BY`).
    pub const HELD_BY: u32 = 0x0010_1f20;
    /// `(selector: eax, block: ecx; stack: 5 words) -> al; ret 14`, starts an animation block.
    pub const ANIMATION_START: u32 = 0x001c_d070;
    /// `(; stack: holder, weapon, state); ret 0c`, a holder's notice of a weapon state.
    pub const HOLDER_NOTICE: u32 = 0x000c_9d00;
    /// `(object, velocity ptr); ret 8`, the projectile step (typed, `PROJECTILE_STEP`).
    pub const PROJECTILE_STEP: u32 = 0x000f_8eb0;
    /// `(object: eax, out: esi)`, the object's world position (typed, `OBJECT_WORLD_POSITION`).
    pub const WORLD_POSITION: u32 = 0x000b_9dd0;
    /// `(code: ecx) -> eax`, the shot's statistics bucket (`WEAPON_STAT_BUCKET`).
    pub const SHOT_CODE: u32 = 0x0019_6ef0;
    /// `(eax: 4, ebx: 1, ecx: slot; stack: code); ret 4`, the netcode's record of a shot.
    pub const SHOT_TELL: u32 = 0x0019_6e60;
}

/// The weapon body's fields.
pub mod body {
    pub const TAG: u32 = 0x00;
    pub const PARENT: u32 = 0x14;
    /// The unit body's type byte.
    pub const TYPE: u32 = 0xaa;
    pub const ANIMATION: u32 = 0x12a;
    pub const FLAGS: u32 = 0x12c;
    pub const STATE: u32 = 0x178;
    pub const HOLDER: u32 = 0x154;
    pub const OWNER: u32 = 0x24c;
    pub const TRIGGER_STATE: u32 = 0x20c;
}
