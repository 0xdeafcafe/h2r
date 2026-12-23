//! A weapon's own part of the body as a typed record
//! (docs/engine/sim-world/sim-world-design.md, "Objects in particular", step 2, kind
//! part; slice K5): the `0x11c` bytes from `0x12c` to the body's end at
//! `0x248` ([`BODY_MIN`](super::BODY_MIN)), beside
//! [`ObjectCore`](crate::ObjectCore). The writers ([`writers`](super::writers))
//! name a field here, not an offset. The update's kernels keep their
//! absolute offsets over [`ObjectRecord`] ([`body`](super::body)).
//!
//! Offsets in the record count from [`PART`](crate::kind_part::PART): a
//! field at body `+0x1a8` is at `0x7c` here. The record is retail's layout
//! in bytes (`storage = bytes`); the bytes no field names are carried
//! unchanged and `sim-bridge/untyped-bytes.toml` bounds them. The barrel
//! states (`0x34` bytes apiece from body `+1a4`) and the magazine states
//! (`0x10` bytes apiece from body `+224`) are arrays of the definition's
//! records; the fields below are the first element's, and [`barrel`] and
//! [`magazine`] place the others.

use guest_layout::{Field, Off};

use crate::table::ObjectRecord;

/// A barrel's state: `0x34` bytes at body `+1a4 + 34 * index`.
pub const BARREL_SIZE: u32 = 0x34;
/// A magazine's state: `0x10` bytes at body `+224 + 10 * index`.
pub const MAGAZINE_SIZE: u32 = 0x10;

/// Where barrel 0's state starts in a weapon's body.
pub const BARREL_STATES: u32 = 0x1a4;

/// The address of barrel `index`'s state ([`BarrelState`]) in the body at
/// `body`; `index` is the sign-extended word retail multiplies.
pub const fn barrel_state(body: u32, index: u32) -> u32 {
    body.wrapping_add(BARREL_STATES).wrapping_add(index.wrapping_mul(BARREL_SIZE))
}

guest_layout::layout! {
    /// A barrel's state in a weapon's body ([`barrel_state`]); the
    /// kernels that address it as guest memory name its fields here.
    pub struct BarrelState: 0x34 {
        /// A byte the trigger step clears each time it runs.
        LATCH latch @ 0x00: u8,
        /// The barrel's state byte (0 idle, 1 firing; 2 and 3 wait on
        /// [`BarrelState::COOLDOWN`]).
        STATE state @ 0x01: u8,
        /// Ticks left before the state moves on.
        COOLDOWN cooldown @ 0x02: i16,
        /// Flag bits: bit 0 started, bit 1 fired a shot that was not a
        /// misfire, bit 2 holds the shot back, bit 3 overheated, bit 5 the
        /// shot's error goes to the one marker the seed picks, bits 6 and 7
        /// set by a step that did not fire.
        FLAGS flags @ 0x04: u8,
        /// The rounds fired, each shot adding its count.
        ROUNDS_FIRED rounds_fired @ 0x06: u16,
        /// The firing effects already drawn (a bit per entry).
        EFFECT_MASK effect_mask @ 0x08: u16,
        /// The firing effect entry in use.
        EFFECT_CURSOR effect_cursor @ 0x0a: u16,
        /// Shots left on that entry.
        EFFECT_SHOTS effect_shots @ 0x0c: i16,
        /// The rounds fired since the last tracer, against the record's
        /// rounds between tracers.
        ROUNDS_SINCE_TRACER rounds_since_tracer @ 0x0e: u16,
        /// A fraction that rises while the barrel fires and falls after
        /// (`weapon::barrels`' heat); while it is zero every round is a
        /// tracer.
        FIRING firing @ 0x10: f32,
        /// The ejection port and illumination fractions, set to one by a
        /// shot whose record has a recovery time.
        EJECTION ejection @ 0x14: f32,
        ILLUMINATION illumination @ 0x18: f32,
        /// The error fraction the shot's error and spread blend by.
        ERROR error @ 0x1c: f32,
        /// The angle change fraction (`weapon::barrels`' spin), through
        /// the record's angle change function.
        ANGLE_CHANGE angle_change @ 0x20: f32,
        /// Whole rounds owed beyond one per shot, a fraction.
        ROUNDS_OWED rounds_owed @ 0x24: f32,
        /// The fraction of a round the recovery has accumulated (`103e60`).
        RECOVERY_FRACTION recovery_fraction @ 0x28: f32,
        /// Shots queued on top of the next one: it fires one more than this
        /// times the count, and clears it.
        EXTRA_SHOTS extra_shots @ 0x2c: u16,
        /// Counts the shots; with a record's bit 12, the marker that fires
        /// is this modulo the markers.
        MARKER_PICK marker_pick @ 0x2e: u8,
        /// The firing effect's instance (`1039a0`).
        EFFECT_INSTANCE effect_instance @ 0x30: u32,
    }
}

/// Where magazine 0's state starts in a weapon's body.
pub const MAGAZINE_STATES: u32 = 0x224;

/// The address of magazine `index`'s state ([`MagazineState`]) in the body
/// at `body`.
pub const fn magazine_state(body: u32, index: u32) -> u32 {
    body.wrapping_add(index << 4).wrapping_add(MAGAZINE_STATES)
}

guest_layout::layout! {
    /// A magazine's state in a weapon's body ([`magazine_state`]).
    pub struct MagazineState: 0x10 {
        /// The slot's state (0 idle; 1 to 3 refill, 5 begin, 6 install).
        STATE state @ 0x00: i16,
        /// Ticks left in the slot's state.
        COUNTDOWN countdown @ 0x02: i16,
        /// The rounds in the magazine's inventory (`1008f0` counts them).
        ROUNDS_TOTAL rounds_total @ 0x06: i16,
        /// The rounds loaded.
        ROUNDS_LOADED rounds_loaded @ 0x08: u16,
        /// The fraction of a round the reload has added, in ticks of the rate.
        FRACTION fraction @ 0x0a: i16,
        /// Ticks left before the slot's fill.
        HOLD hold @ 0x0c: i16,
        /// The slot installer's second copy of the handle word.
        HOLD_COPY hold_copy @ 0x0e: i16,
    }
}

guest_layout::record! {
    /// A weapon body's own fields (`0x11c` bytes from body `+0x12c`).
    pub struct WeaponPart: 0x11c, storage = bytes {
        /// Body `+12c`: bit 0 the weapon is in a holder's hand, bit 3 the
        /// magazines report their rounds (`102b90` tells `100b80`).
        flags @ 0x00: u32,
        /// Body `+154`: the unit holding the weapon, read when
        /// [`WeaponPart::FLAGS`] bit 0 is set.
        holder @ 0x28: u32,
        /// Body `+16c`: flag bits the trigger step sets: bit 0 on a shot that
        /// is not a misfire, bit 3 on the second barrel's shot of a weapon of
        /// type 3. The deferred fire `fd910` fires the weapons whose
        /// bit 0 is set at the end of the tick.
        fired_flags @ 0x40: u8,
        /// Body `+16e`: flag bits; with bit 6 set a barrel record's bit 5
        /// skips the shot's cone, and bit 5 keeps a starting magazine from
        /// being told to the holder.
        shot_flags @ 0x42: u8,
        /// Body `+170`: the trigger input held this tick.
        input_held @ 0x44: u8,
        /// Body `+171`: the input held last tick.
        input_last @ 0x45: u8,
        /// Body `+172`: the input at the last edge.
        input_mark @ 0x46: u8,
        /// Body `+173`: the edge: 0 none, 1 down, 255 up.
        input_edge @ 0x47: u8,
        /// Body `+174`: the ticks the input has been held.
        input_count @ 0x48: u8,
        /// Body `+175`: a byte that follows the heat (`weapon::barrels`: the
        /// heat scaled by the barrel's weight and range, plus itself scaled).
        heat_byte @ 0x49: u8,
        /// Body `+177`: the node of [`WeaponPart::TARGET`], a signed byte.
        target_node @ 0x4b: i8,
        /// Body `+180`: the heat, raised by each round and held to the
        /// overheated threshold (or one).
        heat @ 0x54: f32,
        /// Body `+178`: the weapon's state (`1058b0`).
        state @ 0x4c: i32,
        /// Body `+17c`: ticks counted down each update; while above zero the
        /// weapon is not ready.
        busy_ticks @ 0x50: i16,
        /// Body `+17e`: a slot of the multiplayer game, all ones for none.
        net_slot @ 0x52: u16,
        /// Body `+184`: the age, against the definition's misfire start.
        age @ 0x58: f32,
        /// Body `+188`: nonzero holds the heat (no cooling); cleared each update.
        heat_hold @ 0x5c: f32,
        /// Body `+18c`: a value that moves toward [`WeaponPart::VALUE_GOAL`] by
        /// the definition's rate each tick.
        value @ 0x60: f32,
        /// Body `+190`: where [`WeaponPart::VALUE`] is headed (toggled between
        /// 0 and 1 by [`WeaponPart::SHOT_FLAGS`] bit 0).
        value_goal @ 0x64: f32,
        /// Body `+194`: the object the weapon's shots aim at, none for none.
        target @ 0x68: u32,
        /// Body `+19e`: a countdown; at zero it sets bit 5 of [`WeaponPart::FIRED_FLAGS`].
        countdown @ 0x72: u16,
        /// Body `+1c8`: the handle of the object the weapon is linked to
        /// (`1061c0`), none for none.
        link_handle @ 0x9c: u32,
        /// Body `+1cc`: the index of the linked object's target record.
        link_index @ 0xa0: u32,
        /// Body `+1e4`: how far the link is charged, 0 to 1.
        link_charge @ 0xb8: f32,
        /// Body `+1a2`: the shots queued for the second barrel's projectile;
        /// the first barrel fires that many of it and clears the word.
        queued_shots @ 0x76: i16,
        /// Body `+1a8`: the first barrel's flag bits. Bit 2 is set by
        /// `100390`, bit 5 by `1003e0`.
        barrel_flags @ 0x7c: u8,
        /// Body `+224`: the first magazine's state word (0 idle, 4 and 5
        /// are the reload states `102a80` and `102cc0` test).
        magazine_state @ 0xf8: i16,
        /// Body `+22c`: the first magazine's rounds.
        magazine_rounds @ 0x100: u16,
        /// Body `+230`, `+232`: set to none by `102b90`.
        magazine_hold @ 0x104: i16,
        magazine_hold_2 @ 0x106: i16,
        /// Body `+244`: the effect handle the update keeps.
        effect @ 0x118: u32,
    }
}

/// The offset in the part of byte `at` of barrel `index`'s state (`at` from
/// the state's start); `index` is the signed value retail multiplies, so a
/// negative one wraps.
pub const fn barrel(index: i32, at: u32) -> u32 {
    0x78u32.wrapping_add((index.wrapping_mul(BARREL_SIZE as i32)) as u32).wrapping_add(at)
}

/// The offset in the part of byte `at` of magazine `index`'s state.
pub const fn magazine(index: i32, at: u32) -> u32 {
    0xf8u32.wrapping_add((index.wrapping_mul(MAGAZINE_SIZE as i32)) as u32).wrapping_add(at)
}

impl ObjectRecord {
    /// A field of the weapon part at the part offset `at` (see [`barrel`],
    /// [`magazine`]). Panics when the body does not reach it.
    pub fn weapon_at<T: Field>(&self, at: u32) -> T {
        self.part_field(Off::<T>::new(at))
    }

    /// Sets a field of the weapon part at the part offset `at`.
    pub fn set_weapon_at<T: Field>(&mut self, at: u32, v: T) {
        self.set_part_field(Off::<T>::new(at), v)
    }
}

/// Where trigger 0's state starts in a weapon's body.
pub const TRIGGER_STATES: u32 = 0x20c;

/// The address of trigger `index`'s state ([`TriggerState`]) in the body
/// at `body`; `index` is the sign-extended word retail multiplies.
pub const fn trigger_state(body: u32, index: u32) -> u32 {
    body.wrapping_add(index.wrapping_mul(TriggerState::SIZE)).wrapping_add(TRIGGER_STATES)
}

guest_layout::layout! {
    /// A trigger's state in a weapon's body ([`trigger_state`]).
    pub struct TriggerState: 0xc {
        /// The trigger's state byte (0 idle, 2 charged, 4 spewing, 5
        /// charging).
        STATE state @ 0x00: u8,
        /// Ticks left in the state.
        DELAY delay @ 0x02: u16,
        /// Flag bits; a release clears bits 3 and 4.
        FLAGS flags @ 0x04: u32,
        /// The effect instance the trigger started (`1039a0`).
        EFFECT effect @ 0x08: u32,
    }
}

/// The address of a weapon's tail in the body at `body`: the fields past
/// the part ([`BODY_MIN`](super::BODY_MIN)) the weapon fire keeps.
pub const fn tail(body: u32) -> u32 {
    body.wrapping_add(super::BODY_MIN as u32)
}

guest_layout::layout! {
    /// The weapon body's fields past [`WeaponPart`] ([`tail`]).
    pub struct WeaponTail: 0x14 {
        /// Body `+248`: the game time of the weapon's last shot.
        LAST_FIRED last_fired @ 0x00: u32,
        /// Body `+24c`: the game time the owner test counts ticks from.
        OWNER_TIME owner_time @ 0x04: u32,
        /// Body `+250`: the animation graph handle the readiness test
        /// plays, none for none.
        GRAPH graph @ 0x08: u32,
        /// Body `+254`: the action word of the graph; its halves are
        /// reset to all ones when the graph is dropped.
        ACTION action @ 0x0c: u32,
        ACTION_LOW action_low @ 0x0c: u16,
        ACTION_HIGH action_high @ 0x0e: u16,
        /// Body `+258`: the graph's playback rate, scaled in and out of
        /// the animation record.
        RATE rate @ 0x10: f32,
    }
}
