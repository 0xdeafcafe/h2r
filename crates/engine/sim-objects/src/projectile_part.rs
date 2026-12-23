//! A projectile's own part of the body as a typed record
//! (docs/engine/sim-world/sim-world-design.md, "Objects in particular", step 2, kind
//! part; slice K6): the `0x84` bytes from `0x12c` to the body's end at
//! `0x1b0`, beside [`ObjectCore`](crate::ObjectCore). The step
//! (`projectile_step`) names a field here, not an offset; `projectile::Body`
//! stays the view over guest memory for the update and the timers.
//!
//! Offsets in the record count from [`PART_AT`]: a field at body `+0x130`
//! is at `0x4` here. The record is retail's layout in bytes
//! (`storage = bytes`); the bytes no field names are carried unchanged and
//! `sim-bridge/untyped-bytes.toml` bounds them.

use guest_layout::{Datum, Field, Off};

use crate::table::ObjectRecord;

/// Where the part starts in an object's body.
pub const PART_AT: usize = 0x12c;
/// The body's size: the part ends here.
pub const BODY_LEN: usize = 0x1b0;

guest_layout::record! {
    /// A projectile body's own fields (`0x84` bytes from body `+0x12c`).
    pub struct ProjectilePart: 0x84, storage = bytes {
        /// Body `+0x12c`: [`projectile::flags`](crate::projectile::flags)
        /// bits, and bit 3 (`STOPPED`), bit 8, bit 11 (a surface was hit)
        /// the step reads.
        flags @ 0x00: u32,
        /// Body `+0x130`: 0 flying, 1 ending (the age timer runs), 2 stopped.
        state @ 0x04: i16,
        /// Body `+0x132`: the material the projectile last hit, `0xffff`
        /// none; the detonation starts its material effects from it.
        material @ 0x06: u16,
        /// Body `+0x134`: the normal of the surface last hit (the hit
        /// writes it); the detonation hands its address to the material
        /// effects and the notice.
        impact_normal @ 0x08: [f32; 3],
        /// Body `+0x140`: set to none when a hit starts; a hit that slows
        /// on an object keeps the object hit here (`projectile_hit`).
        hit_marker @ 0x14: u32,
        /// Body `+0x144`: the homing target's handle, none for no homing.
        target @ 0x18: Datum,
        /// Body `+0x14c`: the attachment handle slot (`fd410` answers it).
        attachment @ 0x20: u32,
        /// Body `+0x150`: the unit a hit stunned (its handle).
        stun_object @ 0x24: u32,
        /// Body `+0x154`: the node of the stunned unit the hit struck.
        stun_node @ 0x28: u16,
        /// Body `+0x158`: the arming accumulator.
        arming @ 0x2c: f32,
        /// Body `+0x15c`.
        arming_rate @ 0x30: f32,
        /// Body `+0x160`: the age timer.
        age @ 0x34: f32,
        /// Body `+0x164`.
        age_step @ 0x38: f32,
        /// Body `+0x168`: the distance flown.
        travelled @ 0x3c: f32,
        /// Body `+0x16c`: scales the definition's acceleration `+0x18c`.
        accel_scale @ 0x40: f32,
        /// Body `+0x170`: the distance below which the end state is not
        /// raised.
        arm_distance @ 0x44: f32,
        /// Body `+0x174`: the spin's axis.
        spin_axis @ 0x48: [f32; 3],
        /// Body `+0x180` and `+0x184`: the spin's sine and cosine.
        spin_sin @ 0x54: f32,
        spin_cos @ 0x58: f32,
        /// Body `+0x188`: the damage scale; the hit fades it by distance
        /// and zeroes it, the detonation copies it into each damage packet.
        damage_scale @ 0x5c: f32,
        /// Body `+0x18c`: the homing turn rate, a second.
        turn_rate @ 0x60: f32,
        /// Body `+0x190`: the acceleration last tick.
        accel_last @ 0x64: f32,
        /// Body `+0x194`: the acceleration summed over the flight.
        accel_total @ 0x68: f32,
        /// Body `+0x1a8`: copied into each damage packet the detonation
        /// sends (`+0x7e`).
        packet_kind @ 0x7c: u16,
        /// Body `+0x1aa`: a step counter (wraps).
        steps @ 0x7e: u16,
    }
}

impl ObjectRecord {
    /// One field of the projectile part, decoded in place. Panics when
    /// the body is shorter than the field's end (a projectile's body is
    /// [`BODY_LEN`] long).
    pub fn projectile_field<T: Field>(&self, field: Off<T>) -> T {
        let at = PART_AT + field.offset as usize;
        let end = at + T::SIZE;
        assert!(
            self.body.len() >= end,
            "ObjectRecord::projectile_field: a body of {} bytes has no projectile field at {at:#x}..{end:#x}",
            self.body.len()
        );
        T::decode(&self.body[at..end])
    }

    /// Sets one field of the projectile part in place. Panics as
    /// [`projectile_field`](Self::projectile_field) does.
    pub fn set_projectile_field<T: Field>(&mut self, field: Off<T>, v: T) {
        let at = PART_AT + field.offset as usize;
        let end = at + T::SIZE;
        assert!(
            self.body.len() >= end,
            "ObjectRecord::set_projectile_field: a body of {} bytes has no projectile field at {at:#x}..{end:#x}",
            self.body.len()
        );
        v.encode(&mut self.body[at..end]);
    }

    /// The whole projectile part, copied. Panics when the body is shorter
    /// than [`BODY_LEN`].
    pub fn projectile(&self) -> ProjectilePart {
        use guest_layout::RecordImage;
        assert!(
            self.body.len() >= BODY_LEN,
            "ObjectRecord::projectile: a body of {} bytes is shorter than a projectile's {BODY_LEN:#x}",
            self.body.len()
        );
        ProjectilePart::from_retail(&self.body[PART_AT..BODY_LEN])
    }

    /// Replaces the projectile part; the core is untouched.
    pub fn set_projectile(&mut self, part: &ProjectilePart) {
        assert!(
            self.body.len() >= BODY_LEN,
            "ObjectRecord::set_projectile: a body of {} bytes is shorter than a projectile's {BODY_LEN:#x}",
            self.body.len()
        );
        self.body[PART_AT..BODY_LEN].copy_from_slice(&part.bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projectile::Body;

    /// The part and `projectile::Body` name the fields they share at the
    /// same body offsets, so the two views of one body cannot drift.
    #[test]
    fn the_part_names_the_offsets_the_body_view_names() {
        fn at<T>(o: Off<T>) -> u32 {
            PART_AT as u32 + o.offset
        }
        assert_eq!(at(ProjectilePart::FLAGS), Body::FLAGS.offset);
        assert_eq!(at(ProjectilePart::STATE), Body::STATE.offset);
        assert_eq!(at(ProjectilePart::ATTACHMENT), Body::ATTACHMENT.offset);
        assert_eq!(at(ProjectilePart::ARMING), Body::ARMING.offset);
        assert_eq!(at(ProjectilePart::ARMING_RATE), Body::ARMING_RATE.offset);
        assert_eq!(at(ProjectilePart::AGE), Body::AGE.offset);
        assert_eq!(at(ProjectilePart::AGE_STEP), Body::AGE_STEP.offset);
        assert_eq!(at(ProjectilePart::STEPS), Body::STEPS.offset);
        assert_eq!(ProjectilePart::SIZE, BODY_LEN - PART_AT);
    }

    #[test]
    fn a_field_reads_and_writes_the_body_in_place() {
        let mut rec = ObjectRecord::with_core(0, 5, BODY_LEN as u16);
        rec.set_projectile_field(ProjectilePart::STATE, 2);
        rec.set_projectile_field(ProjectilePart::TRAVELLED, 1.5);
        assert_eq!(rec.body[0x130..0x132], [2, 0]);
        assert_eq!(rec.projectile_field(ProjectilePart::TRAVELLED), 1.5);
        let p = rec.projectile();
        assert_eq!((p.state(), p.travelled()), (2, 1.5));
        let mut q = p;
        q.set_age(0.25);
        rec.set_projectile(&q);
        assert_eq!(rec.projectile_field(ProjectilePart::AGE), 0.25);
    }

    #[test]
    fn the_untyped_remainder_is_what_no_field_names() {
        assert_eq!(ProjectilePart::UNTYPED, 0x84 - 106);
    }
}
