//! The part of a unit's body (a biped's or a vehicle's) that every unit
//! shares, as a typed record (docs/engine/sim-world-design.md, "Objects in
//! particular", step 2, slice K1): the bytes `0x12c..0x348` of
//! [`ObjectRecord::body`](crate::ObjectRecord), after the
//! [`ObjectCore`](crate::ObjectCore) and before the biped's or the
//! vehicle's own part.
//!
//! Offsets here are from the part's start, so a field is at body offset
//! `BODY_OFFSET + offset`; [`ObjectRecord::unit_field`] adds it. A test
//! keeps the names `guest_layout::Unit` declares in step with this record.
//! The record is retail's layout in bytes (`storage = bytes`): bytes no
//! field names are carried unchanged, and `sim-bridge/untyped-bytes.toml`
//! bounds them.

use guest_layout::{Datum, Field, Off, RecordImage};

use crate::table::ObjectRecord;

/// Where the unit part starts in an object's body: the core's size.
pub const BODY_OFFSET: usize = 0x12c;

guest_layout::record! {
    /// A unit body's shared part (`0x21c` bytes).
    pub struct UnitPart: 0x21c, storage = bytes {
        /// The campaign actor driving the unit, none for a player's or an
        /// unattended unit.
        actor @ 0x000: Datum,
        /// Unit flags. Bit 3: camouflaged by the Assassins skull. Bit 4:
        /// camouflage blend rising. Bit 15: camouflage toggle. Bit 23:
        /// crouch request. Bit 29: the light is on.
        flags @ 0x008: u32,
        /// The unit's team, -1 none.
        team @ 0x00c: i16,
        /// The controlling player, none for AI or an unattended unit.
        player @ 0x010: Datum,
        /// The control flags' byte. Bit 2: the light toggle (or the
        /// camouflage toggle for a unit with the player's flag or the Envy
        /// skull).
        control_flags @ 0x01c: u8,
        desired_facing @ 0x024: [f32; 3],
        desired_aim @ 0x030: [f32; 3],
        aim @ 0x03c: [f32; 3],
        desired_look @ 0x054: [f32; 3],
        look @ 0x060: [f32; 3],
        /// Forward, left and up throttle.
        throttle @ 0x084: [f32; 3],
        /// Ticks until the delayed effect (`cffc0`) runs; counts down.
        delay_ticks @ 0x0c8: u8,
        /// The seat in the vehicle it rides, -1 none.
        seat @ 0x0d0: i16,
        /// The dialogue's drift, moved toward zero each tick by a clamped
        /// step (`114c60`).
        dialogue_decay @ 0x0dc: f32,
        /// The held weapon's slot in `weapons`, -1 none.
        weapon_index @ 0x0e6: i8,
        /// The left-hand weapon's slot when dual wielding, -1 none.
        left_weapon_index @ 0x0e7: i8,
        weapons @ 0x0ec: [Datum; 4],
        grenade_index @ 0x110: i8,
        grenade_counts @ 0x112: [i8; 2],
        /// The driver's seat's occupant, none when empty.
        driver @ 0x11c: Datum,
        /// The gunner's seat's occupant, none when empty.
        gunner @ 0x120: Datum,
        /// How far each powered seat's power has risen, 0 to 1.
        seat_power @ 0x130: [f32; 2],
        /// The flashlight level, 0 off to 1 on.
        light_level @ 0x138: f32,
        /// Seconds the flashlight stays on (counts down).
        light_timer @ 0x13c: f32,
        /// Where the control frame put the unit at the last refresh
        /// (`ce0c0`), and its velocity then: the refresh differences them.
        control_position @ 0x144: [f32; 3],
        control_velocity @ 0x150: [f32; 3],
        /// The frame's response smoothed toward the latest, `ce0c0`'s blend.
        control_blend @ 0x15c: [f32; 3],
        /// The latest response: the acceleration along the frame's three
        /// axes, scaled.
        control_response @ 0x168: [f32; 3],
        /// Camouflage level, 0 visible to 1 cloaked.
        camo_level @ 0x184: f32,
        /// The second camouflage blend, 0 to 1.
        camo_blend @ 0x188: f32,
        /// Camouflage level change a second.
        camo_rate @ 0x18c: f32,
        /// The camouflage toggle's kind: 1 a `c5740` toggle, 2 a `c5890`
        /// state; 0 none.
        camo_mode @ 0x190: u8,
        /// Ticks the camouflage toggle has left.
        camo_ticks @ 0x192: i16,
        /// Crouch amount, 0 standing to 1 crouched.
        crouch @ 0x198: f32,
        /// The deferred injury notice: its first word, delay, amount and
        /// source (the victim's damage owner), none when idle.
        injury_word @ 0x19c: u16,
        injury_ticks @ 0x19e: i16,
        injury_amount @ 0x1a0: u32,
        injury_source @ 0x1a4: Datum,
        /// A timed value that is zeroed when `timed_ticks` runs out.
        timed_value @ 0x1b8: u32,
        timed_ticks @ 0x1bc: i16,
        /// The offset from the body of the unit's channels block (a signed
        /// distance; `111650`): its flags byte, the second channel's
        /// state at `+0x9c`, the third's at `+0xbc` and the first's at
        /// `+0xdc` ([`anim_channels`](crate::anim_channels)).
        channels_offset @ 0x212: i16,
        /// The offset from the body of the unit's dialogue block (a signed
        /// distance; `114c60`).
        dialogue_offset @ 0x216: i16,
        /// The offset from the body of the unit's record word (a signed
        /// distance; the word's bits 26 and 27 say it is out of play).
        record_offset @ 0x21a: i16,
    }
}

impl ObjectRecord {
    /// One field of the unit part, decoded in place. Panics when the body
    /// is shorter than the part's end (a unit's body is at least
    /// `BODY_OFFSET + UnitPart::SIZE` long).
    pub fn unit_field<T: Field>(&self, field: Off<T>) -> T {
        let at = BODY_OFFSET + field.offset as usize;
        let end = at + T::SIZE;
        assert!(
            self.body.len() >= end,
            "ObjectRecord::unit_field: a body of {} bytes (type {}) has no unit field at {at:#x}..{end:#x}",
            self.body.len(),
            self.kind
        );
        T::decode(&self.body[at..end])
    }

    /// Sets one field of the unit part in place. Panics as
    /// [`unit_field`](Self::unit_field) does.
    pub fn set_unit_field<T: Field>(&mut self, field: Off<T>, v: T) {
        let at = BODY_OFFSET + field.offset as usize;
        let end = at + T::SIZE;
        assert!(
            self.body.len() >= end,
            "ObjectRecord::set_unit_field: a body of {} bytes (type {}) has no unit field at {at:#x}..{end:#x}",
            self.body.len(),
            self.kind
        );
        v.encode(&mut self.body[at..end]);
    }

    /// The whole unit part, copied. Panics when the body is shorter than
    /// `BODY_OFFSET + UnitPart::SIZE`.
    pub fn unit_part(&self) -> UnitPart {
        let end = BODY_OFFSET + UnitPart::SIZE;
        assert!(
            self.body.len() >= end,
            "ObjectRecord::unit_part: a body of {} bytes (type {}) is shorter than the unit part's end {end:#x}",
            self.body.len(),
            self.kind
        );
        UnitPart::from_retail(&self.body[BODY_OFFSET..end])
    }

    /// Replaces the unit part; the core and the type's own part are
    /// untouched.
    pub fn set_unit_part(&mut self, part: &UnitPart) {
        let end = BODY_OFFSET + UnitPart::SIZE;
        assert!(
            self.body.len() >= end,
            "ObjectRecord::set_unit_part: a body of {} bytes (type {}) is shorter than the unit part's end {end:#x}",
            self.body.len(),
            self.kind
        );
        self.body[BODY_OFFSET..end].copy_from_slice(&part.to_retail());
    }
}

#[cfg(test)]
mod tests;
