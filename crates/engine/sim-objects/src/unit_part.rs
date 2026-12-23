//! The part of a unit's body (a biped's or a vehicle's) that every unit
//! shares, as a typed record (docs/engine/sim-world/sim-world-design.md, "Objects in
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
        /// The unit's slot in the controllers' table (`a9500` takes one, `a7bc0`
        /// gives it back), none when it has none.
        control_slot @ 0x004: Datum,
        /// Unit flags. Bit 3: camouflaged by the Assassins skull. Bit 4:
        /// camouflage blend rising. Bit 15: camouflage toggle. Bit 23:
        /// crouch request. Bit 29: the light is on.
        flags @ 0x008: u32,
        /// The unit's team, -1 none.
        team @ 0x00c: i16,
        /// The controlling player, none for AI or an unattended unit.
        player @ 0x010: Datum,
        /// The control flags (the word; the light toggle is in its low
        /// byte). Bits 16 to 20 and 30 are the first held weapon's request,
        /// 21 to 25 and 31 the second's, 29 both; bit 27 picks the sprint
        /// gate (`113df0`), 28 sets states 0 and 10. Bit 2: the light toggle (or the
        /// camouflage toggle for a unit with the player's flag or the Envy
        /// skull).
        control_flags @ 0x01c: u32,
        /// The unit-control packet header.
        control_header @ 0x020: u32,
        desired_facing @ 0x024: [f32; 3],
        desired_aim @ 0x030: [f32; 3],
        aim @ 0x03c: [f32; 3],
        aim_velocity @ 0x048: [f32; 3],
        desired_look @ 0x054: [f32; 3],
        look @ 0x060: [f32; 3],
        look_velocity @ 0x06c: [f32; 3],
        /// The gaze vector supplied by the unit-control packet.
        control_gaze @ 0x078: [f32; 3],
        /// Forward, left and up throttle.
        throttle @ 0x084: [f32; 3],
        /// Animation selector supplied by the unit-control packet.
        control_animation @ 0x090: u8,
        /// The value `100430` gets for the first and the second held
        /// weapon (`c58f0`).
        weapon_value @ 0x094: [f32; 2],
        /// The shot assist's target object (the packet's aim-assist first
        /// word, body `+0x1c8`), or none.
        shot_assist_target @ 0x09c: Datum,
        /// The rest of the unit-control packet's aim-assist data.
        control_aim_assist @ 0x0a0: [u32; 6],
        /// The shot assist's primary score, 0 to 1 (body `+0x1e4`).
        shot_assist_score @ 0x0b8: f32,
        /// The aim-assist data's last word.
        control_aim_assist_tail @ 0x0bc: u32,
        /// A count; while above 0 the held weapons are not ready (`c58f0`).
        weapon_count @ 0x0c0: i32,
        /// Control flag bits ORed in as `weapon_count` falls (`c49b0`);
        /// bit 16 is the toggle's.
        timed_bits @ 0x0c4: u32,
        /// Ticks until the delayed effect (`cffc0`) runs; counts down.
        delay_ticks @ 0x0c8: u8,
        /// Counts down; running out sets states 0x13 and 9 (`c58f0`).
        timer_a @ 0x0c9: u8,
        /// Movement's pitch fraction, exposed as `horizontal_aiming_change` by `c6b90`.
        horizontal_aiming_change @ 0x0cc: u8,
        /// Count down to 0 (`c58f0`).
        timer_b @ 0x0ce: u8,
        timer_c @ 0x0cf: u8,
        /// The seat in the vehicle it rides, -1 none.
        seat @ 0x0d0: i16,
        /// The dialogue's drift, moved toward zero each tick by a clamped
        /// step (`114c60`).
        dialogue_decay @ 0x0dc: f32,
        /// The held weapon's slot in `weapons`, -1 none.
        weapon_index @ 0x0e6: i8,
        /// The left-hand weapon's slot when dual wielding, -1 none.
        left_weapon_index @ 0x0e7: i8,
        /// The requested primary and secondary weapon slots.
        weapon_request @ 0x0e8: [i8; 2],
        /// The weapon slots as of the last state update (`c58f0` compares
        /// them with `weapon_index` and `left_weapon_index`).
        held_last @ 0x0ea: [i8; 2],
        weapons @ 0x0ec: [Datum; 4],
        /// Per slot, the game time the slot was last held.
        weapon_stamps @ 0x0fc: [u32; 4],
        grenade_index @ 0x110: i8,
        /// The grenade slot wanted, -1 none.
        grenade_want @ 0x111: i8,
        grenade_counts @ 0x112: [i8; 2],
        /// The game time a control flag of the high half was last set
        /// (`c49b0`).
        control_stamp @ 0x118: u32,
        /// The driver's seat's occupant, none when empty.
        driver @ 0x11c: Datum,
        /// The link tested by `gunner_seat_occupied` at `c6d76`.
        /// The weapon owner lookup also follows this link.
        gunner @ 0x120: Datum,
        /// Current and requested zoom levels, -1 for no zoom.
        zoom_level @ 0x114: i8,
        zoom_level_want @ 0x115: i8,
        /// Movement's yaw fraction, exposed as `aiming_change` by `c6b90`.
        aiming_change @ 0x117: u8,
        /// How far each powered seat's power has risen, 0 to 1.
        seat_power @ 0x130: [f32; 2],
        /// The flashlight level, 0 off to 1 on.
        light_level @ 0x138: f32,
        /// Seconds the flashlight stays on (counts down).
        light_timer @ 0x13c: f32,
        /// Zeroed on zoom out (`c58f0`).
        zoom_phase @ 0x140: f32,
        /// Where the control frame put the unit at the last refresh
        /// (`ce0c0`), and its velocity then: the refresh differences them.
        control_position @ 0x144: [f32; 3],
        control_velocity @ 0x150: [f32; 3],
        /// The frame's response smoothed toward the latest, `ce0c0`'s blend.
        control_blend @ 0x15c: [f32; 3],
        /// The latest response: the acceleration along the frame's three
        /// axes, scaled.
        control_response @ 0x168: [f32; 3],
        /// The parent and seat the control had at the last `d0c10`.
        last_parent @ 0x174: Datum,
        last_seat @ 0x178: i16,
        /// The player and the controller slot `d0d20` last bound the unit to.
        last_player @ 0x17c: Datum,
        last_control_slot @ 0x180: Datum,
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
        /// The seat facing's wander (`d0080`): a yaw folded into one turn,
        /// and its rate a second, stepped by a random draw each update.
        wander_yaw @ 0x1ac: f32,
        wander_rate @ 0x1b0: f32,
        /// The ticks the unit's player has held the action in a detachable
        /// turret (`unit_update::detach`); Halo 2's code leaves these bytes
        /// alone, and nothing writes them for a game with no detach rule.
        detach_ticks @ 0x1c0: u16,
        /// A timed value that is zeroed when `timed_ticks` runs out.
        timed_value @ 0x1b8: u32,
        timed_ticks @ 0x1bc: i16,
        /// Two floats the definition's ramp moves (`c49b0`): the level and
        /// the hold.
        ramp_a @ 0x208: f32,
        ramp_b @ 0x20c: f32,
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
