//! The damage record `d7b80` and its callees read and write: the `0x88`
//! bytes of a hit (what hit, who by, where, how strongly), built by the
//! damage's sender and passed by address down the chain.

use guest_layout::Datum;

guest_layout::layout! {
    /// A damage record. Offsets are the ones the kernels name.
    pub struct DamageRecord: 0x88 {
        /// The damage definition's tag (`Jpt`).
        DEFINITION definition @ 0x00: u32,
        /// Behaviour bits: bit 0 hits the victim alone (no walk up its
        /// parents, the report's direction is to the object's centre),
        /// bit 2 and bit 9 too; bit 4 and bit 7 and bit 13 are carried to
        /// the report; bit 6 marks the record as having hit a marker;
        /// bit 9 (byte 1 bit 1), bit 10 (byte 1 bit 2): see the kernels.
        FLAGS flags @ 0x04: u32,
        /// The same word's low byte.
        FLAG_BYTE flag_byte @ 0x04: u8,
        /// The player who caused the damage.
        OWNER_PLAYER owner_player @ 0x08: Datum,
        /// The object (a unit) who caused the damage, or none.
        OWNER_OBJECT owner_object @ 0x0c: Datum,
        /// The team of the one who caused the damage, or `-1`.
        OWNER_TEAM owner_team @ 0x10: i16,
        /// The handle a notice pass skips among the victim's children.
        SKIPPED_OBJECT skipped_object @ 0x18: Datum,
        /// Where `ba300` puts the object's place (eight bytes).
        PLACE place @ 0x1c: u32,
        /// The area pass's copy of the point.
        AREA_POINT area_point @ 0x24: [f32; 3],
        /// Where the damage hit.
        POINT point @ 0x30: [f32; 3],
        /// The unit vector from the point to the victim's nearest point.
        TO_NEAR to_near @ 0x3c: [f32; 3],
        /// The direction from the point to the victim's centre.
        TO_CENTRE to_centre @ 0x48: [f32; 3],
        /// How much of the damage's drawn amount the hit keeps (the
        /// falloff's weight, unless the definition's flag bit 0 is set).
        SHARE share @ 0x54: f32,
        /// The weight the falloff gave the hit (the report's second float).
        WEIGHT weight @ 0x58: f32,
        /// The amount's multiplier: the cone's weight, 0 once the falloff
        /// clamped.
        MULTIPLIER multiplier @ 0x5c: f32,
        /// The distance from the point to the victim's nearest point.
        DISTANCE distance @ 0x60: f32,
        /// The falloff's weight, as the area pass leaves it.
        FALLOFF falloff @ 0x64: f32,
        /// A byte the area pass sets to whether the victim is inside the
        /// definition's emp radius, and the scale clears when the relation
        /// scales the damage to nothing; the shield damage reads it.
        EMP emp @ 0x68: u8,
        /// The cone's direction: the unit vector the cone is measured from.
        CONE_DIRECTION cone_direction @ 0x6c: [f32; 3],
        /// What the last link left of its vitality (the shield's, or the
        /// health's clamped to `0..1`).
        VITALITY vitality @ 0x78: f32,
        /// The global material the last link hit, `-1` for none.
        MATERIAL material @ 0x7c: u16,
        /// A marker word the apply ends (`15cd90`).
        MARKER marker @ 0x7e: u16,
        /// Bits 0 to 5 are the team test's, bit 6 is set by the instance.
        TEAM_BYTE team_byte @ 0x84: u8,
    }
}

/// How far into a damage definition (`Jpt`) the block lies that the
/// instance's callees are handed.
pub const BLOCK_OFFSET: u32 = 0x10;

guest_layout::layout! {
    /// The instance's `0x34`-byte frame, which the callees read and write
    /// (`d7b80`'s frame).
    pub struct InstanceFrame: 0x34 {
        /// The victim's global material row the hit named (a `HlmtMaterials`
        /// element), or 0.
        MATERIAL material @ 0x00: u32,
        /// The victim's damage information.
        INFO info @ 0x04: u32,
        /// The section the hit landed on, `ffff` for none.
        SECTION section @ 0x08: u16,
        /// The part the hit named, `-1` below the first object.
        PART part @ 0x0c: u32,
        /// The node the hit named, `-1` below the first object.
        NODE node @ 0x10: u32,
        /// An extra word, 0 below the first object.
        EXTRA extra @ 0x14: u32,
        /// The first scale (`d9b60`'s).
        FIRST_SCALE first_scale @ 0x18: f32,
        /// This object's scale: the previous one's times `dc230`.
        SCALE scale @ 0x1c: f32,
        /// What the shield took.
        SHIELD_TAKEN shield_taken @ 0x20: f32,
        /// A float the shield damage leaves.
        LEFT_OVER left_over @ 0x24: f32,
        /// What the body took.
        BODY_TAKEN body_taken @ 0x28: f32,
        /// The words `dbc80` is told.
        WORD_A word_a @ 0x2c: u16,
        WORD_B word_b @ 0x2e: u16,
        /// Both words as one.
        WORDS words @ 0x2c: u32,
        /// Frame flags: `0x200` first object, `0x20` `d9b60`'s, `0x10` team,
        /// `0x41` depleted, `4` delete.
        FLAGS flags @ 0x30: u32,
        /// The flags' low byte.
        FLAG_BYTE flag_byte @ 0x30: u8,
    }
}

/// The global materials table's pointer (`[0x4e034c]`).
pub const MATERIALS: u32 = 0x004e_034c;

guest_layout::layout! {
    /// The global materials table the pointer at [`MATERIALS`] names.
    pub struct MaterialTable: 0x158 {
        /// How many rows it holds.
        COUNT count @ 0x150: i32,
        /// The first row, [`MaterialRow::SIZE`] apiece.
        ROWS rows @ 0x154: u32,
    }
}

guest_layout::layout! {
    /// A global material's row: the two words `d5bc0` is handed with the
    /// damage definition's general and specific damage.
    pub struct MaterialRow: 0xb4 {
        /// The first word.
        FIRST first @ 0x10: u32,
        /// The second word.
        SECOND second @ 0x14: u32,
    }
}

guest_layout::layout! {
    /// The child iterator `d05c0` steps: the object's children in order.
    pub struct ChildIterator: 0x10 {
        /// The object whose children it walks.
        OBJECT object @ 0x00: u32,
        /// The child it stopped at, all ones before the first.
        CHILD child @ 0x04: u32,
        /// The child's word (a seat) it stopped at, `ffff` before the first.
        WORD word @ 0x08: u16,
        /// The next child.
        NEXT next @ 0x0c: u32,
    }
}

/// The record's flag bits the kernels name.
pub mod flags {
    /// Bit 0 and bit 2: the damage stays on the victim (no walk up its
    /// parents).
    pub const STAYS_ON_VICTIM: u32 = 0b101;
    /// Bit 9: set on the area pass's copy; also keeps the damage on the
    /// victim.
    pub const AREA_PASS: u32 = 0x200;
}
