//! The part of an object's body every type shares, as a typed record
//! (docs/rewrites/sim-world/sim-world-design.md, "Objects in particular", step 2): the
//! first `0x12c` bytes of [`ObjectRecord::body`](crate::ObjectRecord). The
//! readers and the table forms of the walks, the bounds and the wakes name
//! a field here, not an offset; `guest_layout::Object` stays the view over
//! guest memory for the register-level bodies and the lifted readers, and
//! a test keeps the two in step.
//!
//! The record is retail's layout in bytes (`storage = bytes`): bytes no
//! field names are carried unchanged, and `sim-bridge/untyped-bytes.toml`
//! bounds them.

use guest_layout::{Datum, Field, Off, RecordImage};

use crate::table::ObjectRecord;

guest_layout::record! {
    /// An object body's shared part (`0x12c` bytes), the same fields as
    /// `guest_layout::Object`.
    pub struct ObjectCore: 0x12c, storage = bytes {
        /// The definition tag's full salted datum.
        definition @ 0x00: Datum,
        /// Body flags. Bit 8 (`guest_layout::object::IN_PARTITION`):
        /// registered in the spatial partition.
        body_flags @ 0x04: u32,
        /// The next child of this object's parent, or none.
        next_sibling @ 0x0c: Datum,
        /// The first attached child, or none.
        first_child @ 0x10: Datum,
        /// The object this one is attached to; its transform is then
        /// parent-relative.
        parent @ 0x14: Datum,
        /// The node of the parent this object rides, signed.
        parent_node @ 0x18: i8,
        /// The byte after the first flag byte: bit 3 (`c58f0`).
        gate_flags @ 0x19: u8,
        /// The scenario placement index, -1 for objects it did not place.
        placement_index @ 0x1a: i16,
        /// The 8-byte structure BSP location record.
        location @ 0x28: [u8; 8],
        /// The bounding sphere's centre (world space) and radius.
        bound_center @ 0x30: [f32; 3],
        bound_radius @ 0x3c: f32,
        /// The sphere the spatial partition last registered.
        partition_center @ 0x40: [f32; 3],
        partition_radius @ 0x4c: f32,
        /// The second sphere.
        dynamic_center @ 0x50: [f32; 3],
        dynamic_radius @ 0x5c: f32,
        position @ 0x64: [f32; 3],
        forward @ 0x70: [f32; 3],
        up @ 0x7c: [f32; 3],
        /// World units a second, not a tick.
        velocity @ 0x88: [f32; 3],
        scale @ 0xa0: f32,
        /// The type again, as a byte (the header's is the one the walks read).
        body_kind @ 0xaa: u8,
        /// The netgame equipment entry that spawned the object, 0xff none
        /// (`guest_layout::object::netgame_entry`).
        netgame_equipment @ 0xaf: u8,
        /// Ticks the object stays awake with nothing to do.
        sleep_timer @ 0xb3: u8,
        /// The physics component index, -1 none.
        physics @ 0xb4: u32,
        /// The early mover whose sphere woke this object.
        woken_by @ 0xb8: Datum,
        /// `guest_layout::object::physics_flags`.
        physics_flags @ 0xc0: u8,
        /// Team credited for damage caused by this object.
        damage_owner_team @ 0xc2: i16,
        /// Player credited for damage caused by this object.
        damage_owner_player @ 0xc4: Datum,
        /// Object credited for damage caused by this object.
        damage_owner_object @ 0xc8: Datum,
        /// The render-state cache handle, all ones for none.
        render_state @ 0xcc: u32,
        /// Full replication entity index, or all ones until attachment.
        entity @ 0xd4: u32,
        /// Body vitality, 1.0 full.
        health @ 0xec: f32,
        /// Shield vitality, 1.0 full.
        shield @ 0xf0: f32,
        /// `guest_layout::object::{DEPLETED, OVERSHIELD}`.
        damage_flags @ 0x10a: u16,
        /// The node matrices' total size in bytes (`0x34` each).
        nodes_size @ 0x114: u16,
        /// The node matrices' offset from the body (signed).
        nodes_offset @ 0x116: i16,
        regions_size @ 0x118: u16,
        regions_offset @ 0x11a: i16,
        attachments_offset @ 0x11e: i16,
        /// The animation manager's offset from the body, -1 none.
        animation_manager @ 0x12a: i16,
    }
}

impl ObjectRecord {
    /// One field of the shared part, decoded in place: no copy of the core.
    /// Panics when the body is shorter than the field's end (a live
    /// object's body is at least [`ObjectCore::SIZE`] long).
    pub fn field<T: Field>(&self, field: Off<T>) -> T {
        let at = field.offset as usize;
        let end = at + T::SIZE;
        assert!(
            self.body.len() >= end,
            "ObjectRecord::field: a body of {} bytes has no field at {at:#x}..{end:#x}",
            self.body.len()
        );
        T::decode(&self.body[at..end])
    }

    /// Sets one field of the shared part in place. Panics as
    /// [`field`](Self::field) does.
    pub fn set_field<T: Field>(&mut self, field: Off<T>, v: T) {
        let at = field.offset as usize;
        let end = at + T::SIZE;
        assert!(
            self.body.len() >= end,
            "ObjectRecord::set_field: a body of {} bytes has no field at {at:#x}..{end:#x}",
            self.body.len()
        );
        v.encode(&mut self.body[at..end]);
    }

    /// The whole shared part, copied. Panics when the body is shorter than
    /// [`ObjectCore::SIZE`].
    pub fn core(&self) -> ObjectCore {
        assert!(
            self.body.len() >= ObjectCore::SIZE,
            "ObjectRecord::core: a body of {} bytes is shorter than the core's {:#x}",
            self.body.len(),
            ObjectCore::SIZE
        );
        ObjectCore::from_retail(&self.body[..ObjectCore::SIZE])
    }

    /// Replaces the shared part; the kind part of the body is untouched.
    pub fn set_core(&mut self, core: &ObjectCore) {
        assert!(
            self.body.len() >= ObjectCore::SIZE,
            "ObjectRecord::set_core: a body of {} bytes is shorter than the core's {:#x}",
            self.body.len(),
            ObjectCore::SIZE
        );
        self.body[..ObjectCore::SIZE].copy_from_slice(&core.bytes);
    }

    /// A record with a zeroed body of `body_size` bytes (at least the
    /// core's) and the links none: what `object_new` starts from.
    pub fn with_core(flags: u8, kind: u8, body_size: u16) -> Self {
        assert!(
            usize::from(body_size) >= ObjectCore::SIZE,
            "ObjectRecord::with_core: a body of {body_size:#x} bytes is shorter than the core's {:#x}",
            ObjectCore::SIZE
        );
        let mut rec = Self { flags, kind, cluster: 0, body_size, body_addr: 0, body: vec![0; usize::from(body_size)] };
        for link in [ObjectCore::DEFINITION, ObjectCore::NEXT_SIBLING, ObjectCore::FIRST_CHILD, ObjectCore::PARENT] {
            rec.set_field(link, Datum::NONE);
        }
        rec
    }
}

#[cfg(test)]
mod tests;
