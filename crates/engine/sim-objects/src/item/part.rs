//! The item base as a typed record (docs/engine/sim-world/sim-world-design.md,
//! "Objects in particular", step 2): the `0x44` bytes from body `+12c` to
//! `+170` that weapons, equipment and garbage share (the item part
//! [`GarbagePart`](crate::kinds::parts::GarbagePart) and
//! [`EquipmentPart`](crate::kinds::parts::EquipmentPart) begin with, and
//! [`WeaponPart`](crate::weapon::part::WeaponPart) overlays). Offsets count
//! from [`PART`](crate::kind_part::PART); the comment on each gives the
//! body's. The kernels of this module read them in place with
//! [`in_body`](crate::kind_part::in_body) (the `Off` constants of
//! [`super`]); `sim-bridge/untyped-bytes.toml` bounds the bytes no field
//! names, and a test keeps the fields [`WeaponPart`] names in step.

guest_layout::record! {
    /// The item base of a body: `0x44` bytes from `+12c`.
    pub struct ItemPart: 0x44, storage = bytes {
        /// Body `+12c`: flag bits. 0 the item is held (a weapon: in a
        /// holder's hand), 1 held by a second hand, 3 its holder has a
        /// player, 4 it spins or turns about [`ItemPart::AXIS`], 5 it rests
        /// on a surface, 6 it rides its holder's node.
        flags @ 0x00: u16,
        /// Body `+12e`: the timer; while above zero it counts down, and at
        /// zero the item deletes itself (a garbage's lifetime, a counted
        /// item's count).
        timer @ 0x02: u16,
        /// Body `+130`: the hit's special word, compared with the image's
        /// while the item rests.
        special @ 0x04: u16,
        /// Body `+132`: the hit's object instance (the ground test's
        /// second argument).
        ground_b @ 0x06: i16,
        /// Body `+134`: the hit's surface.
        surface @ 0x08: u16,
        /// Body `+136`: the hit's first byte; bit 3 lets the ground test run.
        mode @ 0x0a: u8,
        /// Body `+137`: the ground test's first argument.
        ground_a @ 0x0b: u8,
        /// Body `+13a`: the bounces counted, up to four, before the item rests.
        bounces @ 0x0e: u8,
        /// Body `+13b`: the node of the holder the item rides.
        node @ 0x0f: u8,
        /// Body `+13c`: the object the item rests on or rides, none for none.
        rests_on @ 0x10: u32,
        /// Body `+140`: the point the item's transform is made at (the
        /// transform `142570` reads from here).
        transform_point @ 0x14: [f32; 3],
        /// Body `+14c`: the object the item's collision queries ignore.
        ignore @ 0x20: u32,
        /// Body `+150`: the game time the item was dropped.
        drop_time @ 0x24: u32,
        /// Body `+154`: the unit holding the item, none for none.
        holder @ 0x28: u32,
        /// Body `+158`: the axis the item turns about.
        axis @ 0x2c: [f32; 3],
        /// Body `+164`: the sine of the turn each tick.
        turn_sin @ 0x38: f32,
        /// Body `+168`: the cosine of the turn each tick.
        turn_cos @ 0x3c: f32,
        /// Body `+16c`: flag bits; bit 6 a multiplayer pickup notice.
        notice_flags @ 0x40: u8,
    }
}

impl ItemPart {
    /// Bits of the low flag byte shared by spin, follow and rest bookkeeping.
    pub(super) const TURNING: u8 = 1 << 4;
    pub(super) const RESTING_ON_SURFACE: u8 = 1 << 5;
    pub(super) const RESTING_ON_OBJECT: u8 = 1 << 6;

    /// Body `+12c`: the flag word's low byte, which the guest kernels read
    /// and write a byte at a time ([`ItemPart::FLAGS`] is the word).
    pub const FLAG_BYTE: guest_layout::Off<u8> = guest_layout::Off::new(0);
    /// Body `+12d`: the flag word's high byte; bit 0 stops a held multiplayer
    /// weapon from being told it may be kept.
    pub const FLAG_HIGH: guest_layout::Off<u8> = guest_layout::Off::new(1);
}
