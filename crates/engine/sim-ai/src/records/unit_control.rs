//! The unit-control packet the AI builds and hands a unit (`c6ef0` lays the
//! empty packet, `c6de0` applies it to the unit): `0x7c` bytes on the stack
//! of `1e4390` and `1e31b0`.

guest_layout::record! {
    /// One unit-control packet, `0x7c` bytes. The fields are the words the
    /// AI writes (`1e4390`, `1e31b0`); `c6ef0` lays the rest.
    pub struct UnitControl: 0x7c, storage = bytes {
        /// The animation mode (the actor's `animation_mode`).
        animation_mode @ 0x0: u32,
        /// The actor's `o80c` word.
        word_4 @ 0x4: u16,
        /// The actor's `o810` word.
        flags @ 0x10: u32,
        /// The actor's `o814` vector.
        vector_14 @ 0x14: [f32; 3],
        /// The actor's `o820` float.
        float_20 @ 0x20: f32,
        /// The actor's `o824` float.
        float_24 @ 0x24: f32,
        /// The actor's `control_a` vector.
        vector_28 @ 0x28: [f32; 3],
        /// The actor's `control_b` vector.
        vector_34 @ 0x34: [f32; 3],
        /// The actor's `control_c` vector.
        vector_40 @ 0x40: [f32; 3],
        /// The actor's `control_d` vector.
        vector_4c @ 0x4c: [f32; 3],
    }
}
