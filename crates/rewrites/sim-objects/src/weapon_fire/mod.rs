//! The barrel fire `104150` and its callee tree as typed kernels
//! (docs/engine/lifted-to-rust-map.md, "Weapon fire"; the caller is the
//! deferred fire `fd910` -> `fd980`, docs/engine/object-update-bodies-core.md).
//! Each function is read at its address with `h2 disasm`. A callee that is
//! not ported stays one [`crate::callout::Callout`] with the registers and
//! stack arguments retail sets; the guest functions are in [`addr`].
//!
//! [`leaves`] holds the small callees, leaves first.

pub mod leaves;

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
}

/// The weapon body's fields.
pub mod body {
    pub const TAG: u32 = 0x00;
    pub const PARENT: u32 = 0x14;
    /// The unit body's type byte.
    pub const TYPE: u32 = 0xaa;
    pub const FLAGS: u32 = 0x12c;
    pub const HOLDER: u32 = 0x154;
    pub const OWNER: u32 = 0x24c;
    pub const TRIGGER_STATE: u32 = 0x20c;
}
