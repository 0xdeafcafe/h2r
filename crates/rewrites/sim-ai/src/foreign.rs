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
/// Body `+12c`: flag bits; bit 0 is the swarm's hold, bit 5 "not a swarm member" (`28e390`, `28e5c0`, `28ff90`).
pub const SWARM_FLAGS_12C: Off<u8> = Off::new(0x12c);
/// Body `+13c`: the control packet of a swarm's object, 12 words (`28ff90`).
pub const OBJECT_PACKET_13C: Off<[u32; 12]> = Off::new(0x13c);
/// Body `+17c`: a byte `28e600` compares with 1.
pub const OBJECT_17C: Off<u8> = Off::new(0x17c);

/// The offset of the swarm block inside an object's body: where it holds the
/// links `+4`, `+8` and `+0xc` of the chain. None when the object has no block.
pub fn swarm_block(body: &sim_objects::ObjectRecord) -> Option<u32> {
    if body.field(SWARM_OBJECT_134) != 0 {
        None
    } else {
        Some(i32::from(body.field(SWARM_OBJECT_13A)) as u32)
    }
}

/// Body `+1f0`: the object's vector `28e600` copies into the block.
pub const OBJECT_VECTOR_1F0: Off<[f32; 3]> = Off::new(0x1f0);

/// Body `+aa`: a byte the actor's unit is tested by (`1e1a00`, `1e3b60`).
pub const OBJECT_AA: Off<u8> = Off::new(0xaa);
/// Unit body `+3d8`: the character the unit was driven as (`1e1a00`).
pub const UNIT_3D8: Off<u32> = Off::new(0x3d8);
/// Body `+12c` as a whole word (`1e1a00` sets it to none).
pub const BODY_12C_WORD: Off<u32> = Off::new(0x12c);

/// Body `+14`: a word `1c9c80` hands to `0xbaf40`.
pub const OBJECT_14: Off<u32> = Off::new(0x14);
/// Unit body `+1fc`: a word `1c9c80` tests against -1.
pub const OBJECT_1FC: Off<i16> = Off::new(0x1fc);

/// Unit body `+13c`: the actor that drives the unit, none when it has none.
pub const UNIT_ACTOR_13C: Off<u32> = Off::new(0x13c);
/// Unit body `+138`: the unit's team.
pub const UNIT_TEAM_138: Off<i16> = Off::new(0x138);
/// Vehicle body `+24c`: the handle `1c9580` prefers when asked to (`VehiclePart`).
pub const VEHICLE_24C: Off<u32> = Off::new(0x24c);

/// Body `+134` of a flock's object: 1 when it holds its block (`2955b0`, `293b30`).
pub const FLOCK_OBJECT_134: Off<u32> = Off::new(0x134);
/// Body `+13a` of a flock's object: the signed offset of that block (`2955b0`, `293b30`).
pub const FLOCK_OBJECT_13A: Off<i16> = Off::new(0x13a);

/// Body `+0`: the definition tag handle of an object (`1e3b60` indexes the definition table by it).
pub const OBJECT_DEFINITION: Off<u32> = Off::new(0);
/// Unit body `+3dc`: a byte `1e3b60` compares with 2.
pub const UNIT_3DC: Off<u8> = Off::new(0x3dc);
/// Unit body `+399`: a signed byte `1e3b60` scales by the tick's step.
pub const UNIT_399: Off<i8> = Off::new(0x399);
/// Unit body `+346`: the signed offset of a block whose word at `+0x36` `1e3b60` tests.
pub const UNIT_346: Off<i16> = Off::new(0x346);
/// Body `+168`: a vector `1e3b60` copies.
pub const OBJECT_168: Off<[u32; 3]> = Off::new(0x168);
/// Unit body `+18c`: a vector `1e3b60` copies.
pub const OBJECT_18C: Off<[u32; 3]> = Off::new(0x18c);
/// Unit body `+ec`, `+f0`, `+100` and `+fc`: words `1e3b60` copies into the actor.
pub const OBJECT_EC: Off<u32> = Off::new(0xec);
pub const OBJECT_F0: Off<u32> = Off::new(0xf0);
pub const OBJECT_100: Off<u32> = Off::new(0x100);
pub const OBJECT_FC: Off<u32> = Off::new(0xfc);

/// A field of the swarm block at `block`, `at` bytes in, as an absolute body offset.
pub fn block_at<T>(block: u32, at: u32) -> Off<T> {
    Off::new(block.wrapping_add(at))
}

/// A word of the swarm block at `block`, `at` bytes in.
pub fn block_word(block: u32, at: u32) -> Off<u32> {
    Off::new(block.wrapping_add(at))
}

/// Body `+70` and `+7c`: the vectors `28e770` copies into a swarm block.
pub const OBJECT_70: Off<[f32; 3]> = Off::new(0x70);
pub const OBJECT_7C: Off<[f32; 3]> = Off::new(0x7c);

/// Body `+10`: the first child of an object, none when it has none (`1ca130`).
pub const OBJECT_FIRST_CHILD: Off<u32> = Off::new(0x10);
/// Body `+c`: the next sibling of an object, none at the end of the list (`1ca130`).
pub const OBJECT_NEXT_SIBLING: Off<u32> = Off::new(0xc);
/// Body `+b4`: a word `1caa40` compares with none.
pub const OBJECT_B4: Off<u32> = Off::new(0xb4);
/// Body `+30`: the object's own position (`1caa40`).
pub const OBJECT_POSITION_30: Off<[f32; 3]> = Off::new(0x30);
/// Body `+13a`: the last notice's value (`1ca130`).
pub const OBJECT_NOTICE_13A: Off<i16> = Off::new(0x13a);
/// Body `+144`: the tick of the last notice (`1ca130`).
pub const OBJECT_NOTICE_TICK_144: Off<i32> = Off::new(0x144);
/// Body `+b1`: the signed variant type byte a unit of a character is counted by (`1e06b0`).
pub const OBJECT_B1: Off<i8> = Off::new(0xb1);
/// Body `+130`: the word `1c9f30` hands `a7bc0` when it deletes a unit.
pub const OBJECT_130: Off<u32> = Off::new(0x130);
/// Body `+b2`: flag bits; bit 1 `1c9f30` tests.
pub const OBJECT_B2: Off<u8> = Off::new(0xb2);
/// Vehicle body `+3a0`: a handle `1c9f30` hands `201a50` when it deletes a vehicle.
pub const VEHICLE_3A0: Off<u32> = Off::new(0x3a0);
