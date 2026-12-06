//! Seeds shared by the cases that need objects, tags and a character: the unit path of `1e3b60`
//! and the modes of `28e770`. A seed fills the typed [`Fixture`]; the harness writes the same
//! data into the guest (the object bodies, the actor, and the tags the `AiTags` views stand for:
//! scenario `+0x350`, the structure bsp's blocks, the vehicle definitions, the character's blocks
//! at `+0x34` and `+0x64`) before it runs the lifted function, then compares as the case lists.

use guest_layout::Off;
use sim_ai::case::Fixture;
use sim_ai::records::{Actor, Swarm};
use sim_ai::tags::{CharBlock68, CharacterTag};
use sim_objects::ObjectRecord;
use sim_world::Handle;

pub const NONE: u32 = u32::MAX;

/// The character tag every case uses (slot 7).
pub const CHAR: u32 = 0xe001_0007;
/// A vehicle definition (slot 9).
pub const VEHICLE_DEF: u32 = 0xe002_0009;

/// The body size of a seeded object: past the unit part's `+0x3dc` and the vehicle part's `+0x34f`.
const BODY: usize = 0x400;

/// A live object: `kind` in the header and at body `+0xaa`, `definition` at `+0`, no parent (`+0x14`),
/// no seat (`+0x1fc`).
pub fn object(f: &mut Fixture, kind: u8, definition: u32) -> Handle {
    let mut body = vec![0u8; BODY];
    body[0..4].copy_from_slice(&definition.to_le_bytes());
    body[0x14..0x18].copy_from_slice(&NONE.to_le_bytes());
    body[0xaa] = kind;
    body[0x1fc..0x1fe].copy_from_slice(&(-1i16).to_le_bytes());
    let record = ObjectRecord { kind, body_size: BODY as u16, body, ..ObjectRecord::default() };
    f.objects.alloc(record).expect("the table has room")
}

pub fn set_u32(f: &mut Fixture, object: Handle, at: u32, v: u32) {
    f.objects.get_mut(object).expect("live").set_field(Off::<u32>::new(at), v);
}

pub fn set_i16(f: &mut Fixture, object: Handle, at: u32, v: i16) {
    f.objects.get_mut(object).expect("live").set_field(Off::<i16>::new(at), v);
}

pub fn set_u8(f: &mut Fixture, object: Handle, at: u32, v: u8) {
    f.objects.get_mut(object).expect("live").set_field(Off::<u8>::new(at), v);
}

/// AI on, and one active actor in slot 0 driving `unit` as `character`.
pub fn actor(f: &mut Fixture, unit: u32, character: u32) -> Handle {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    let h = f.ai.actors.alloc(Actor::default()).expect("room");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_active(1);
    a.set_unit(unit);
    a.set_character(character);
    a.set_other(NONE);
    a.set_clump(NONE);
    a.set_o254(-1);
    h
}

/// The character tag with a `+0x34` block whose first element's flags are `flags`, or none.
pub fn character(flags: Option<u32>) -> CharacterTag {
    CharacterTag { general_flags: flags, ..CharacterTag::default() }
}

/// A swarm in slot 0, the actor in slot 0 that drives it as `CHAR`, and the character's block at
/// `+0x68` with one element; no object yet (`swarm_object` adds it).
pub fn swarm_actor(f: &mut Fixture, with_block: bool) -> Handle {
    let sw = f.ai.swarms.alloc(Swarm::default()).expect("room");
    let ah = actor(f, NONE, CHAR);
    f.ai.swarms.get_mut(sw).expect("live").set_actor(ah.raw());
    f.ai.actors.get_mut(ah).expect("live").set_other(sw.raw());
    let swarm = if with_block {
        vec![CharBlock68 { f00: 3.0, f04: 4.0, f0c: 2.0, f10: 1.0, f14: 2.5, f18: 1.0, f1c: 2.0, f20: 3.0, f24: 4.0 }]
    } else {
        Vec::new()
    };
    f.tags = std::mem::take(&mut f.tags).with_character(CHAR, CharacterTag { swarm, ..character(Some(0)) });
    ah
}

/// The offset of a seeded swarm object's block inside its body.
pub const SWARM_BLOCK: i16 = 0x200;

/// The swarm object: an object with its block (body `+0x134` zero, the block's offset at `+0x13a`),
/// no pending object (`block+0x50`) and the swarm's actor as owner.
pub fn swarm_object(f: &mut Fixture, actor: Handle) -> Handle {
    let o = object(f, 0, 0);
    set_i16(f, o, 0x13a, SWARM_BLOCK);
    set_u32(f, o, 0x134, 0);
    set_u32(f, o, SWARM_BLOCK as u32 + 0x50, NONE);
    let sw = f.ai.actors.get(actor).expect("live").other();
    f.ai.swarms.get_mut(Handle::from_raw(sw)).expect("live").set_object(o.raw());
    o
}

/// Set the actor's mode byte (`+0x4a4`), kind (`+0x4a5`) and target (`+0x4a8`).
pub fn actor_mode(f: &mut Fixture, actor: Handle, mode: i8, kind: i8, target: u32) {
    let a = f.ai.actors.get_mut(actor).expect("live");
    a.bytes[0x4a4] = mode as u8;
    a.bytes[0x4a5] = kind as u8;
    a.bytes[0x4a8..0x4ac].copy_from_slice(&target.to_le_bytes());
}
