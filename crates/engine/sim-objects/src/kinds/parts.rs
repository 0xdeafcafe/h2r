//! The kind parts of the types that had none (docs/engine/sim-world/sim-world-design.md,
//! "Objects in particular", step 2): one `record!` per type, the bytes
//! from the end of the core (`+12c`) to the end of the type's body
//! (docs/formats/tags/objects.md, "Type hierarchy"). Offsets count from the
//! start of the part ([`ObjectRecord::part_field`](crate::ObjectRecord::part_field));
//! the comment on each gives the body's. A field is named once a kernel
//! reads it; the rest of each part is untyped bytes, named by the slice
//! that rewrites that type's bodies.
//!
//! | Record | Type | Body | Part |
//! |---|---|---|---|
//! | [`EquipmentPart`] | `eqip` (3) | `0x184` | `0x58` |
//! | [`GarbagePart`] | `garb` (4) | `0x170` | `0x44` |
//! | [`SceneryPart`] | `scen` (6) | `0x13c` | `0x10` |
//! | [`MachinePart`] | `mach` (7) | `0x1e0` | `0xb4` |
//! | [`ControlPart`] | `ctrl` (8) | `0x1d4` | `0xa8` |
//! | [`LightFixturePart`] | `lifi` (9) | `0x1e4` | `0xb8` |
//! | [`SoundSceneryPart`] | `ssce` (10) | `0x148` | `0x1c` |
//! | [`CratePart`] | `bloc` (11) | `0x130` | `0x4` |
//! | [`CreaturePart`] | `crea` (12) | `0x208` | `0xdc` |

guest_layout::record! {
    /// An equipment body's kind part: `+12c` to `+184` (the item part to
    /// `+16c`, then the equipment's own).
    pub struct EquipmentPart: 0x58, storage = bytes {}
}

guest_layout::record! {
    /// A garbage body's kind part: `+12c` to `+170` (the item part to
    /// `+16c`, then the garbage's own word).
    pub struct GarbagePart: 0x44, storage = bytes {}
}

guest_layout::record! {
    /// A scenery body's kind part: `+12c` to `+13c`.
    pub struct SceneryPart: 0x10, storage = bytes {
        /// Body `+138`: the parent the after-root `10a390` composes under, none when absent.
        parent @ (0x138 - 0x12c): u32,
    }
}

guest_layout::record! {
    /// A machine body's kind part: `+12c` to `+1e0` (the device part to
    /// `+1cc` as in [`DeviceBody`](crate::device::DeviceBody), then the
    /// machine's door, [`MachineDoor`](crate::machine::MachineDoor)).
    pub struct MachinePart: 0xb4, storage = bytes {
        /// Body `+12c`: the device flags (`crate::device::flags`, `crate::machine::flags`).
        flags @ 0x00: u32,
        /// Body `+130`: the power group datum, all ones for none.
        power_group @ 0x04: u32,
        /// Body `+13c`: the position group datum, all ones for none.
        position_group @ 0x10: u32,
    }
}

guest_layout::record! {
    /// A control body's kind part: `+12c` to `+1d4` (the device part to
    /// `+1cc`, then the control's own).
    pub struct ControlPart: 0xa8, storage = bytes {
        /// Body `+12c`: the device flags (`crate::device::flags`).
        flags @ 0x00: u32,
        /// Body `+130`: the power group datum, all ones for none.
        power_group @ 0x04: u32,
        /// Body `+13c`: the position group datum, all ones for none.
        position_group @ 0x10: u32,
    }
}

guest_layout::record! {
    /// A light fixture body's kind part: `+12c` to `+1e4` (the device part
    /// to `+1cc`, then the fixture's own).
    pub struct LightFixturePart: 0xb8, storage = bytes {
        /// Body `+12c`: the device flags (`crate::device::flags`).
        flags @ 0x00: u32,
        /// Body `+130`: the power group datum, all ones for none.
        power_group @ 0x04: u32,
        /// Body `+13c`: the position group datum, all ones for none.
        position_group @ 0x10: u32,
    }
}

guest_layout::record! {
    /// A sound scenery body's kind part: `+12c` to `+148`.
    pub struct SoundSceneryPart: 0x1c, storage = bytes {}
}

guest_layout::record! {
    /// A crate body's kind part: `+12c` to `+130`. The crate update
    /// `11bce0` reads only the core.
    pub struct CratePart: 0x4, storage = bytes {}
}

guest_layout::record! {
    /// A creature body's kind part: `+12c` to `+208`, the fields the
    /// updates `118700` and `118b80` (`crate::creature`) name.
    pub struct CreaturePart: 0xdc, storage = bytes {
        /// Body `+12c`: bit 0 skips the frame copy, bit 4 the moving mark.
        flags @ 0x00: u8,
        /// Body `+130`: the byte counter that counts up to `fe`.
        counter @ (0x130 - 0x12c): u8,
        /// Body `+131`: the second byte counter.
        counter2 @ (0x131 - 0x12c): u8,
        /// Body `+204`: the byte timer, counted down and refilled from the tick rate, none when idle.
        timer @ (0x204 - 0x12c): u8,
        /// Body `+206`: the word timer.
        word_timer @ (0x206 - 0x12c): u16,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object_core::ObjectCore;

    /// Each part runs from the end of the core to the end of its type's
    /// body (docs/formats/tags/objects.md, "Type hierarchy").
    #[test]
    fn each_part_ends_at_its_bodys_end() {
        let core = ObjectCore::SIZE;
        for (size, body) in [
            (EquipmentPart::SIZE, 0x184),
            (GarbagePart::SIZE, 0x170),
            (SceneryPart::SIZE, 0x13c),
            (MachinePart::SIZE, 0x1e0),
            (ControlPart::SIZE, 0x1d4),
            (LightFixturePart::SIZE, 0x1e4),
            (SoundSceneryPart::SIZE, 0x148),
            (CratePart::SIZE, 0x130),
            (CreaturePart::SIZE, 0x208),
        ] {
            assert_eq!(core + size, body, "a part of {size:#x} bytes");
        }
    }
}
