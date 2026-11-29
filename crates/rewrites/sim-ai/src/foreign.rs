//! Fields of other groups' object bodies the AI reads, named once. Each is
//! an absolute body offset, as `sim-objects/src/vehicle_leaves.rs` names its
//! own; when the owning record (`UnitPart`, `VehiclePart`, `BipedPart`,
//! `WeaponPart`) declares the field, the use rebinds and the line goes.

use guest_layout::Off;

/// Unit body `+1fc`: the seat in the vehicle it rides, -1 none (`UnitPart::seat`).
pub const UNIT_SEAT: Off<i16> = Off::new(0x1fc);
/// Vehicle body `+248`: the carrier handle (`VehiclePart::carrier`).
pub const VEHICLE_CARRIER: Off<u32> = Off::new(0x248);
/// Vehicle body `+34c`: a state byte the AI mirrors into its player slot.
pub const VEHICLE_FIRST: Off<u8> = Off::new(0x34c);
/// Vehicle body `+34f`: a count; nonzero while the vehicle's input is live.
pub const VEHICLE_SECOND: Off<u8> = Off::new(0x34f);

/// Unit body `+23c`: a signed byte the character's block at `+0xdc` is keyed by (`1e2a90`).
pub const UNIT_23C: Off<i8> = Off::new(0x23c);
/// Unit body `+23e`: a word `1e2a90` clears.
pub const UNIT_23E: Off<i16> = Off::new(0x23e);
/// Body `+134` of the swarm's object: zero when it holds a block (`1e13f0`).
pub const SWARM_OBJECT_134: Off<u32> = Off::new(0x134);
/// Body `+13a` of the swarm's object: the signed offset of that block (`1e13f0`).
pub const SWARM_OBJECT_13A: Off<i16> = Off::new(0x13a);
/// `[players globals]+6`: a byte `1e4390` tests.
pub const PLAYERS_GLOBALS_BYTE_6: usize = 6;
