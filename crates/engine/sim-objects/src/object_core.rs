//! The part of an object's body every type shares, as a typed record
//! (docs/engine/sim-world/sim-world-design.md, "Objects in particular", step 2): the
//! first `0x12c` bytes of [`ObjectRecord::body`](crate::ObjectRecord). The
//! readers and the table forms of the walks, the bounds and the wakes name
//! a field here, not an offset; `guest_layout::Object` stays the view over
//! guest memory for the lifted readers, and
//! a test keeps the two in step.
//!
//! The record is retail's layout in bytes (`storage = bytes`): bytes no
//! field names are carried unchanged, and `sim-bridge/untyped-bytes.toml`
//! bounds them.

use guest_layout::{Datum, DatumArray, Field, ObjectHeader, Off, RecordImage, points};

use crate::damage::guest::GuestMem;
use crate::table::ObjectRecord;

/// Load the object header array at this point in the guest call sequence.
pub(crate) fn header_data(h: &impl GuestMem) -> u32 {
    h.read_u32(DatumArray::DATA.at(h.read_u32(points::OBJECTS.base)))
}

/// Re-read a body pointer using the byte offset saved in a guest frame.
pub(crate) fn slot_body(h: &impl GuestMem, offset: u32) -> u32 {
    h.read_u32(ObjectHeader::BODY.at(header_data(h).wrapping_add(offset)))
}

/// Byte offset of an object's slot. Inline guest lookups use the unsigned
/// low word even for stale salts. Some callers also pass this offset in a register.
pub(crate) const fn header_offset(object: u32) -> u32 {
    Datum(object).index() as u32 * ObjectHeader::SIZE
}

/// Address in a previously loaded header array. The object table can change
/// during a callout, so its owner chooses when to load it.
pub(crate) const fn header_address(data: u32, object: u32) -> u32 {
    data.wrapping_add(header_offset(object))
}

guest_layout::layout! {
    /// An object's physics component in the pool at `PHYSICS_COMPONENTS`.
    pub struct PhysicsComponent: 0xa0 {
        /// Bit 5 selects live components for release and shape probes.
        FLAGS flags @ 0x04: u32,
        /// Body selected for root velocity and vehicle sync, negative for none.
        NAMED_BODY named_body @ 0x18: i8,
        /// The component's hold list, all ones for none.
        HOLD_LIST hold_list @ 0x20: u32,
        /// First entry in the array of [`PhysicsBodyEntry`] records.
        BODIES bodies @ 0x70: u32,
        COUNT count @ 0x74: i32,
        /// The shape the anti-gravity probe casts against.
        SHAPE shape @ 0x9c: u32,
    }
}

impl PhysicsComponent {
    /// The pool uses the unsigned low word, even if the salt is stale.
    pub fn address(data: u32, handle: u32) -> u32 {
        data.wrapping_add(u32::from(Datum(handle).index()) * Self::SIZE)
    }
}

guest_layout::layout! {
    /// One body in a physics component's array.
    pub struct PhysicsBodyEntry: 0x60 {
        BODY body @ 0x40: u32,
    }
}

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
        /// The next root in the collector's list of root objects, or none.
        next_root @ 0x1c: Datum,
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
        /// Radians a second about each world axis.
        angular_velocity @ 0x94: [f32; 3],
        scale @ 0xa0: f32,
        /// The type again, as a byte (the header's is the one the walks read).
        body_kind @ 0xaa: u8,
        /// The netgame equipment entry that spawned the object, 0xff none
        /// (`guest_layout::object::netgame_entry`).
        netgame_equipment @ 0xaf: u8,
        /// Set to none when the object is deleted; what reads it is not named.
        slot_a4 @ 0xa4: u32,
        /// Set to none when the object is deleted.
        slot_a8 @ 0xa8: u16,
        /// Set to none when the object is deleted.
        slot_ab @ 0xab: u8,
        /// The model variant the object shows, signed.
        model_variant @ 0xb1: i8,
        /// Ticks the object stays awake with nothing to do.
        sleep_timer @ 0xb3: u8,
        /// The physics component index, -1 none.
        physics @ 0xb4: u32,
        /// The early mover whose sphere woke this object.
        woken_by @ 0xb8: Datum,
        /// The game tick the crate update last ran.
        updated_tick @ 0xbc: u32,
        /// `guest_layout::object::physics_flags`.
        physics_flags @ 0xc0: u8,
        /// The byte after `physics_flags`: bit 0 the physics state changed since it was last replicated (cleared when the component is released; the crate update stores its tick while it is clear), bit 4 the crate steps its physics component.
        physics_flags_2 @ 0xc1: u8,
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
        /// Bit 0: the object's replicated transform is yet to be read.
        replication @ 0xd8: u8,
        /// The body's maximum vitality: the damage scales by it, and a
        /// unit's team rate multiplies it.
        max_health @ 0xe4: f32,
        /// The shield's maximum vitality; zero for a body with no shield.
        max_shield @ 0xe8: f32,
        /// Body vitality, 1.0 full.
        health @ 0xec: f32,
        /// Shield vitality, 1.0 full.
        shield @ 0xf0: f32,
        /// Likely: body damage taken lately, the `recent_body_damage` function.
        recent_body_damage @ 0xf4: f32,
        /// Likely: shield damage taken lately, the `recent_shield_damage` function.
        recent_shield_damage @ 0xf8: f32,
        /// A float; its sum with `damage_b` above zero starts the unit's injury notice (`ca0b0`).
        damage_a @ 0xfc: f32,
        /// The float summed with `damage_a`.
        damage_b @ 0x100: f32,
        /// Ticks the shield stays stunned after a hit.
        shield_stun @ 0x104: u16,
        /// Ticks the body stays stunned after a hit.
        body_stun @ 0x106: u16,
        /// `guest_layout::object::{DEPLETED, OVERSHIELD}`.
        damage_flags @ 0x10a: u16,
        /// The node matrices' total size in bytes (`0x34` each).
        nodes_size @ 0x114: u16,
        /// The node matrices' offset from the body (signed).
        nodes_offset @ 0x116: i16,
        regions_size @ 0x118: u16,
        regions_offset @ 0x11a: i16,
        /// The attachment table's size in bytes (`8` each), signed.
        attachments_size @ 0x11c: i16,
        attachments_offset @ 0x11e: i16,
        /// The damage sections' records' size in bytes (8 a section).
        damage_sections_size @ 0x120: u16,
        /// The damage sections' records' offset from the body (signed).
        damage_sections_offset @ 0x122: i16,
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
