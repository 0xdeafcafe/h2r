//! A kind's part of an object body (docs/rewrites/sim-world/sim-world-design.md,
//! "Objects in particular", step 2): the bytes after the core
//! ([`ObjectCore::SIZE`]) as one `record!` per type, offsets counted from
//! the start of the part. The record is copied out of the body and back
//! ([`ObjectRecord::part`], [`ObjectRecord::set_part`]); a field read or
//! written in place goes through [`ObjectRecord::part_field`] with the
//! record's own offset constant (`VehiclePart::SPEED`).

use guest_layout::{Field, Off, RecordImage};

use crate::object_core::ObjectCore;
use crate::table::ObjectRecord;

/// Where a kind's part starts in the body.
pub const PART: u32 = ObjectCore::SIZE as u32;

/// A part record's offset as the body's: the offset counted from the
/// start of the body.
pub const fn in_body<T>(field: Off<T>) -> Off<T> {
    Off::new(field.offset + PART)
}

impl ObjectRecord {
    /// One field of the kind's part, decoded in place. Panics when the
    /// body is shorter than the field's end.
    pub fn part_field<T: Field>(&self, field: Off<T>) -> T {
        self.field(in_body(field))
    }

    /// Sets one field of the kind's part in place. Panics as
    /// [`part_field`](Self::part_field) does.
    pub fn set_part_field<T: Field>(&mut self, field: Off<T>, v: T) {
        self.set_field(in_body(field), v)
    }

    /// The kind's part, copied. Panics when the body is shorter than the
    /// part's end.
    pub fn part<P: RecordImage>(&self) -> P {
        let end = PART as usize + P::SIZE;
        assert!(
            self.body.len() >= end,
            "ObjectRecord::part: a body of {} bytes is shorter than the {} part's end at {end:#x}",
            self.body.len(),
            P::NAME
        );
        P::from_retail(&self.body[PART as usize..end])
    }

    /// Replaces the kind's part; the core and the bytes after the part are
    /// untouched.
    pub fn set_part<P: RecordImage>(&mut self, part: &P) {
        let end = PART as usize + P::SIZE;
        assert!(
            self.body.len() >= end,
            "ObjectRecord::set_part: a body of {} bytes is shorter than the {} part's end at {end:#x}",
            self.body.len(),
            P::NAME
        );
        self.body[PART as usize..end].copy_from_slice(&part.to_retail());
    }
}
