//! Differential cases for `dialogue`: the pattern island. `20c440` runs as its entry; its cases put
//! the pattern, the vocalizations block and its elements in the guest's memory (`Fixture::raw`)
//! and pass the candidate array and its count as pointer blocks. The matchers (`20bb70`, `20bbb0`,
//! `20c2f0`) run as the oracle's own entries; their cases name objects seeded as `seed::object`
//! lays them, with the definitions they read behind a tag index of their own over `[0x4e3b44]`.

use sim_ai::case::{Case, Cmp, Fixture, RAW_BASE};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::{Clump, Joint};
use sim_world::Handle;

use crate::seed::{self, NONE};

/// The pattern, the vocalizations block (`+0` the count, `+4` the address) and its elements.
const PATTERN: u32 = RAW_BASE;
const BLOCK: u32 = RAW_BASE + 0x100;
const ELEMENTS: u32 = RAW_BASE + 0x200;
/// The tag index the definition cases put over `[0x4e3b44]`, and the definitions it names.
const TAG_INDEX: u32 = 0x004e_3b44;
const TAGS: u32 = RAW_BASE + 0x1000;
const DEFS: u32 = RAW_BASE + 0x2000;

/// Tag slots of the definitions.
const UNIT_DEF: u32 = 1;
const VEHICLE_DEF: u32 = 2;
const PROJECTILE_DEF: u32 = 3;
const WEAPON_DEF: u32 = 4;
const DIALOGUE_DEF: u32 = 5;
/// The sound a vocalization names: its tag data's byte `+0xa` is 0, so `20b5c0` lets it play.
const SOUND_DEF: u32 = 6;
const DEF_SLOTS: u32 = 7;

/// The AI type names of the unit's, the vehicle's and the weapon's definitions.
const UNIT_NAME: u32 = 0x11;
const VEHICLE_NAME: u32 = 0x33;
const WEAPON_NAME: u32 = 0x22;

/// Object kinds.
const BIPED: u8 = 0;
const VEHICLE: u8 = 1;
const WEAPON: u8 = 2;
const PROJECTILE: u8 = 5;

/// What [`objects`] varies: the vehicle a turret, the projectile a grenade, the voice female.
const TURRET: u8 = 1;
const GRENADE: u8 = 2;
const FEMALE: u8 = 4;

/// Where the walker's dialogue block sits in its body (`+0x342` holds the offset).
const DIALOGUE_BLOCK: i16 = 0x380;

fn le16(v: u16) -> [u8; 2] {
    v.to_le_bytes()
}

/// A pattern of vocalization `VOC`, speaker type `SPEAKER`, the cause listening, the cause and
/// subject types `CAUSE` and `SUBJECT`, hostility `HOSTILITY` and spatial relation `RELATION`;
/// two vocalizations, the second of weight 0.5.
fn pattern_bytes(voc: i16, speaker: i16, cause: u16, subject: u16, hostility: u16, relation: i16) -> Vec<(u32, Vec<u8>)> {
    let mut p = vec![0u8; 0x40];
    p[0x2..0x4].copy_from_slice(&voc.to_le_bytes());
    p[0x8..0xa].copy_from_slice(&speaker.to_le_bytes());
    p[0xc..0xe].copy_from_slice(&le16(1));
    p[0x14..0x16].copy_from_slice(&le16(hostility));
    p[0x24..0x26].copy_from_slice(&le16(cause));
    p[0x26..0x28].copy_from_slice(&le16(subject));
    p[0x2c..0x2e].copy_from_slice(&relation.to_le_bytes());
    // The actor mask (`+0x3c`) every actor's `1a7ad0` bits satisfy.
    p[0x3c..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
    let mut block = Vec::new();
    block.extend_from_slice(&2u32.to_le_bytes());
    block.extend_from_slice(&ELEMENTS.to_le_bytes());
    let mut elements = vec![0u8; 2 * 0x60];
    // No redirect (`+0x8`): a vocalization the unit cannot say ends the search instead of following it.
    elements[0x8..0xa].copy_from_slice(&le16(0xffff));
    elements[0x60 + 0x8..0x60 + 0xa].copy_from_slice(&le16(0xffff));
    elements[0x34..0x38].copy_from_slice(&1.0f32.to_bits().to_le_bytes());
    elements[0x60 + 0x34..0x60 + 0x38].copy_from_slice(&0.5f32.to_bits().to_le_bytes());
    vec![(PATTERN, p), (BLOCK, block), (ELEMENTS, elements)]
}

/// Gives the definition in slot `slot` one AI properties element named `name`.
fn ai_name(defs: &mut [u8], slot: u32, name: u32) {
    let def = (0x400 * slot) as usize;
    defs[def + 0x5c..def + 0x60].copy_from_slice(&1u32.to_le_bytes());
    defs[def + 0x60..def + 0x64].copy_from_slice(&(DEFS + 0x400 * slot + 0x200).to_le_bytes());
    defs[def + 0x204..def + 0x208].copy_from_slice(&name.to_le_bytes());
}

/// The tag index over `[0x4e3b44]` and the definitions: the unit's, the vehicle's (of type 6, a
/// turret, with [`TURRET`]) and the weapon's with their AI type names, the projectile's (a grenade's
/// detonation byte with [`GRENADE`]) and the `udlg` (its female bit with [`FEMALE`]).
fn definitions(f: &mut Fixture, flags: u8) {
    let mut index = vec![0u8; (16 * DEF_SLOTS) as usize];
    for slot in 1..DEF_SLOTS {
        let at = (16 * slot + 8) as usize;
        index[at..at + 4].copy_from_slice(&(DEFS + 0x400 * slot).to_le_bytes());
    }
    let mut defs = vec![0u8; (0x400 * DEF_SLOTS) as usize];
    ai_name(&mut defs, UNIT_DEF, UNIT_NAME);
    ai_name(&mut defs, VEHICLE_DEF, VEHICLE_NAME);
    ai_name(&mut defs, WEAPON_DEF, WEAPON_NAME);
    let vehicle = (0x400 * VEHICLE_DEF) as usize;
    defs[vehicle + 0x1f0..vehicle + 0x1f2].copy_from_slice(&le16(if flags & TURRET != 0 { 6 } else { 0 }));
    defs[(0x400 * PROJECTILE_DEF) as usize + 0x128] = if flags & GRENADE != 0 { 0x15 } else { 0 };
    let dialogue = (0x400 * DIALOGUE_DEF) as usize;
    defs[dialogue + 8] = u8::from(flags & FEMALE != 0);
    // The `udlg`'s block (`+0xc` the count, `+0x10` the address) has an element of 16 bytes for
    // each of the vocalizations (the patterns say 0 and 1), whose `+0xc` is the sound's handle:
    // `1144a0` refuses an index past the block.
    defs[dialogue + 0xc..dialogue + 0x10].copy_from_slice(&2u32.to_le_bytes());
    defs[dialogue + 0x10..dialogue + 0x14].copy_from_slice(&(DEFS + 0x400 * DIALOGUE_DEF + 0x100).to_le_bytes());
    for element in 0..2 {
        let at = dialogue + 0x100 + 0x10 * element + 0xc;
        defs[at..at + 4].copy_from_slice(&SOUND_DEF.to_le_bytes());
    }
    f.raw.push((TAG_INDEX, TAGS.to_le_bytes().to_vec()));
    f.raw.push((TAGS, index));
    f.raw.push((DEFS, defs));
}

/// The seeded objects, in the order a seed allocates them (see [`obj`]).
struct Seeded {
    walker: Handle,
    vehicle: Handle,
    driver: Handle,
    gunner: Handle,
    passenger: Handle,
}

/// Objects 0 a live biped (the walker) holding the weapon 6 in slot 0 and speaking by the `udlg`;
/// 1 a vehicle that biped 2 drives, biped 4 guns and biped 5 rides in; 3 a projectile. The other
/// units hold no weapon.
fn seeded(f: &mut Fixture, flags: u8) -> Seeded {
    definitions(f, flags);
    let walker = seed::object(f, BIPED, UNIT_DEF);
    let vehicle = seed::object(f, VEHICLE, VEHICLE_DEF);
    let driver = seed::object(f, BIPED, UNIT_DEF);
    seed::object(f, PROJECTILE, PROJECTILE_DEF);
    let gunner = seed::object(f, BIPED, UNIT_DEF);
    let passenger = seed::object(f, BIPED, UNIT_DEF);
    let weapon = seed::object(f, WEAPON, WEAPON_DEF);
    for o in [walker, vehicle, driver, gunner, passenger] {
        seed::set_u32(f, o, 0x12c, NONE);
        seed::set_u32(f, o, 0x13c, NONE);
        seed::set_u32(f, o, 0x218, NONE);
    }
    for (seat, unit) in [driver, gunner, passenger].into_iter().enumerate() {
        seed::set_u32(f, unit, 0x14, vehicle.raw());
        seed::set_i16(f, unit, 0x1fc, seat as i16);
    }
    seed::set_u32(f, vehicle, 0x248, driver.raw());
    seed::set_u32(f, vehicle, 0x24c, gunner.raw());
    seed::set_u32(f, walker, 0x218, weapon.raw());
    seed::set_i16(f, walker, 0x342, DIALOGUE_BLOCK);
    seed::set_u32(f, walker, DIALOGUE_BLOCK as u32, DIALOGUE_DEF);
    Seeded { walker, vehicle, driver, gunner, passenger }
}

/// [`seeded`] with the flags `FLAGS`.
fn objects<const FLAGS: u8>(f: &mut Fixture) {
    seeded(f, FLAGS);
}

/// [`objects`] and the walker dead (its unit flags' bit 2).
fn dead_walker(f: &mut Fixture) {
    let s = seeded(f, 0);
    seed::set_u8(f, s.walker, 0x10a, 4);
}

/// [`objects`] and the walker a player's unit (`+0x13c` player 0).
fn player_walker(f: &mut Fixture) {
    let s = seeded(f, 0);
    seed::set_u32(f, s.walker, 0x13c, 0);
}

/// [`objects`] and the walker driven by an actor of team `TEAM`, in a clump whose word `+0x26` is
/// `CLUMP_STATE` (no clump for -1).
fn actor_walker<const TEAM: i16, const CLUMP_STATE: i16>(f: &mut Fixture) {
    let walker = seeded(f, 0).walker;
    let actor = seed::actor(f, walker.raw(), seed::CHAR);
    seed::set_u32(f, walker, 0x12c, actor.raw());
    let clump = if CLUMP_STATE < 0 {
        NONE
    } else {
        let h = f.ai.clumps.alloc(Clump::default()).expect("room");
        let c = f.ai.clumps.get_mut(h).expect("live");
        c.set_first_prop(NONE);
        c.set_first_actor(NONE);
        c.set_o26(CLUMP_STATE);
        h.raw()
    };
    let a = f.ai.actors.get_mut(actor).expect("live");
    a.set_team(TEAM);
    a.set_clump(clump);
}

/// [`objects`] and a pattern of the given words.
fn evaluated<const VOC: i16, const SPEAKER: i16, const CAUSE: u16, const SUBJECT: u16, const HOSTILITY: u16, const RELATION: i16>(
    f: &mut Fixture,
) {
    objects::<0>(f);
    f.raw.extend(pattern_bytes(VOC, SPEAKER, CAUSE, SUBJECT, HOSTILITY, RELATION));
}

/// The raw handle of the object a seed allocates `i`th: the table's first salt (`"ob" | 0x8000`) and one more
/// for each allocation before, slot `i`.
const fn obj(i: u32) -> u32 {
    (0xe26f + i) << 16 | i
}

/// `20bbb0`'s arguments: the type word, the object and the weight block.
fn type_args(kind: u16, object: u32) -> Args {
    Args::none().with_stack(0, u32::from(kind)).with_stack(1, object).with_mem(Slot::Stack(2), &[1.0f32.to_bits()])
}

/// `20c2f0`'s arguments: the object, the name and the weight block.
fn name_args(object: u32, name: u32) -> Args {
    Args::none().with_stack(0, object).with_stack(1, name).with_mem(Slot::Stack(2), &[1.0f32.to_bits()])
}

/// `20c440`'s arguments: the event of subject `subject` and cause `cause` with hostility `hostility`,
/// and a candidate array of four elements with `count` counted.
fn event_args(subject: u32, cause: u32, hostility: u32) -> Args {
    Args::none()
        .with_reg(Reg::Edi, PATTERN)
        .with_stack(0, BLOCK)
        .with_stack(1, subject)
        .with_stack(2, cause)
        .with_stack(3, NONE)
        .with_stack(4, NONE)
        .with_stack(5, hostility)
        .with_stack(6, 0xffff)
        .with_stack(7, 0xffff)
        .with_stack(8, 0xffff)
        .with_mem(Slot::Stack(9), &[0x5555_5555; 4 * 5])
        .with_mem(Slot::Stack(10), &[1])
}

// ---- The speaker searches --------------------------------------------------------------------
//
// Every search ends in `20d8c0` (can this unit say it), which a seeded unit passes when it is
// *voiced* (see [`voice`]); the lifted callee runs behind the port's guest calls, so the original
// searches, iterators and `20d8c0` itself answer for what the port leaves to the guest.

/// The behaviour table (`[0x46eeb8 + id * 4]`) entry the joint cases point at a descriptor, and the
/// kind table (`[0x471088 + kind * 4]`, `277790`) entry they point at a row.
const BEHAVIOURS: u32 = 0x0046_eeb8;
const DESCRIPTOR: u32 = RAW_BASE + 0x4000;
const KIND_ROWS: u32 = 0x0047_1088;
const ROW: u32 = RAW_BASE + 0x5000;
/// The kind word the row names as the leader's.
const LEADER_KIND: i16 = 5;

/// The AI index of an actor by slot (type 2 of the index's top bits: `272b70` names one actor).
const ACTOR_INDEX: u32 = 0x8000_0000;

/// Both dialogue queues empty (their list heads none, not zero).
fn queues(f: &mut Fixture) {
    for entry in 0..2 {
        f.ai.dialogue.set_head(entry, NONE);
    }
}

/// [`seeded`] with empty queues and the pattern of speaker type `SPEAKER`.
fn speaking<const SPEAKER: i16>(f: &mut Fixture) -> Seeded {
    let s = seeded(f, 0);
    queues(f);
    f.raw.extend(pattern_bytes(1, SPEAKER, 0, 0, 0, 0));
    s
}

/// What `20d8c0` asks of a unit that is no actor's: voice answer `0xffff` (so no pair table is
/// read), no player and the `udlg` the unit speaks by.
fn voice(f: &mut Fixture, unit: Handle) {
    seed::set_i16(f, unit, 0x138, -1);
    seed::set_u32(f, unit, 0x13c, NONE);
    seed::set_i16(f, unit, 0x342, DIALOGUE_BLOCK);
    seed::set_u32(f, unit, DIALOGUE_BLOCK as u32, DIALOGUE_DEF);
}

/// [`voice`] and an actor of `unit` whose player weighting `20e190` has cached (`+0x2e0` set,
/// `+0x2e4` the weight): the walk of the players, which the case seeds none for, is not asked.
/// Its command script and squad are none, as `272ab0` and `272a00` need.
fn speaker(f: &mut Fixture, unit: Handle, percent: u32) -> Handle {
    voice(f, unit);
    let actor = seed::actor(f, unit.raw(), seed::CHAR);
    seed::set_u32(f, unit, 0x12c, actor.raw());
    let a = f.ai.actors.get_mut(actor).expect("live");
    a.set_command_script(NONE);
    a.set_squad(NONE);
    a.set_next_in_clump(NONE);
    a.bytes[0x2e0] = 1;
    a.bytes[0x2e4..0x2e8].copy_from_slice(&(percent as f32 / 100.0).to_bits().to_le_bytes());
    actor
}

/// The walker is the subject and speaks, no actor of its own.
fn subject_plain<const SPEAKER: i16>(f: &mut Fixture) {
    let s = speaking::<SPEAKER>(f);
    voice(f, s.walker);
}

/// The walker speaks as an actor of weighting `PERCENT`/100.
fn subject_actor<const SPEAKER: i16, const PERCENT: u32>(f: &mut Fixture) {
    let s = speaking::<SPEAKER>(f);
    speaker(f, s.walker, PERCENT);
}

/// The walker speaks as an actor of weighting 1 whose unit is none: an AI index names the actor
/// (`272b70` masks the index to its low word and reads that slot, so no index is "none"; a slot
/// that lists no unit is what the searches pass over).
fn actor_without_unit<const SPEAKER: i16>(f: &mut Fixture) {
    let s = speaking::<SPEAKER>(f);
    let actor = speaker(f, s.walker, 100);
    f.ai.actors.get_mut(actor).expect("live").set_unit(NONE);
}

/// The walker is an actor but its `udlg` handle is none.
fn subject_mute<const SPEAKER: i16>(f: &mut Fixture) {
    let s = speaking::<SPEAKER>(f);
    speaker(f, s.walker, 100);
    seed::set_u32(f, s.walker, DIALOGUE_BLOCK as u32, NONE);
}

/// The walker is a player's (`+0x13c` player 0).
fn subject_player<const SPEAKER: i16>(f: &mut Fixture) {
    let s = speaking::<SPEAKER>(f);
    speaker(f, s.walker, 100);
    seed::set_u32(f, s.walker, 0x13c, 0);
}

/// The driver (the cause) speaks as an actor of weighting `PERCENT`/100; the walker has none.
fn cause_actor<const SPEAKER: i16, const PERCENT: u32>(f: &mut Fixture) {
    let s = speaking::<SPEAKER>(f);
    speaker(f, s.driver, PERCENT);
}

/// The walker and the driver are actors of one clump, the walker first, of weightings `FIRST` and
/// `SECOND` per cent; `SECOND` 0 leaves the clump the walker alone, `UNIT` false leaves the second
/// actor no unit.
fn clump_speakers<const FIRST: u32, const SECOND: u32, const UNIT: bool>(f: &mut Fixture) {
    let s = speaking::<10>(f);
    let first = speaker(f, s.walker, FIRST);
    let mut actors = vec![first];
    if SECOND != 0 {
        let second = speaker(f, s.driver, SECOND);
        f.ai.actors.get_mut(first).expect("live").set_next_in_clump(second.raw());
        if !UNIT {
            f.ai.actors.get_mut(second).expect("live").set_unit(NONE);
        }
        actors.push(second);
    }
    let clump = f.ai.clumps.alloc(Clump::default()).expect("room");
    let c = f.ai.clumps.get_mut(clump).expect("live");
    c.set_first_prop(NONE);
    c.set_first_actor(first.raw());
    c.set_o26(1);
    for actor in actors {
        f.ai.actors.get_mut(actor).expect("live").set_clump(clump.raw());
    }
}

/// The walker is an actor in a joint with the driver, an actor of weighting 100/100 and kind
/// `MEMBER`. The walker's layer 0 runs behaviour 0 on the joint, unless `LAYER` is `0xffff`; the
/// behaviour's descriptor is of kind word 1 and its byte `+0x3c` is `FLAG`. `ALONE` leaves the
/// joint only the walker. The kind table's row for kind 0 names [`LEADER_KIND`] as the leader's.
fn joint_members<const SPEAKER: i16, const MEMBER: i16, const FLAG: u8, const LAYER: u16, const ALONE: bool>(f: &mut Fixture) {
    let s = speaking::<SPEAKER>(f);
    let subject = speaker(f, s.walker, 100);
    let member = speaker(f, s.driver, 100);
    f.ai.actors.get_mut(member).expect("live").set_o4(MEMBER);
    let joint = f.ai.joints.alloc(Joint::default()).expect("room");
    let j = f.ai.joints.get_mut(joint).expect("live");
    let mut members = vec![subject];
    if !ALONE {
        members.push(member);
    }
    for (i, actor) in members.into_iter().enumerate() {
        let at = 4 + 0xc * i;
        j.bytes[at..at + 4].copy_from_slice(&actor.raw().to_le_bytes());
        j.bytes[at + 4..at + 8].copy_from_slice(&3u32.to_le_bytes());
    }
    let a = f.ai.actors.get_mut(subject).expect("live");
    a.set_stack_top(0);
    a.bytes[0x90..0x92].copy_from_slice(&LAYER.to_le_bytes());
    a.bytes[0xa0..0xa4].copy_from_slice(&joint.raw().to_le_bytes());
    let mut descriptor = vec![0u8; 0x40];
    descriptor[2..4].copy_from_slice(&le16(1));
    descriptor[0x3c] = FLAG;
    let mut row = vec![0u8; 0x10];
    row[6..8].copy_from_slice(&LEADER_KIND.to_le_bytes());
    f.raw.push((BEHAVIOURS, DESCRIPTOR.to_le_bytes().to_vec()));
    f.raw.push((DESCRIPTOR, descriptor));
    f.raw.push((KIND_ROWS, ROW.to_le_bytes().to_vec()));
    f.raw.push((ROW, row));
}

/// The pair table `[0x4f55ec]` points at: `0xc4` bytes in, the bit vector `1df560` reads (bit
/// `occupant * 16 + subject`, set when the pair may speak), and at `0xa4` the one `20f040` reads.
const PAIRS: u32 = RAW_BASE + 0x6000;
/// The vehicle definition's seat elements (`0xb0` bytes each, `+0x1c8` the count, `+0x1cc` the address).
const SEATS: u32 = RAW_BASE + 0x7000;

/// The vehicle's children chained as the seat walks read them (`+0x10` the first, `+0xc` the
/// next): the driver, the gunner and the passenger in seats 0, 1 and 2, none after the passenger,
/// and no other object of the five with a child or a sibling (a zero word would name object 0, the
/// walker, and the walk would loop). The vehicle's definition has `count` seats (`+0x1c8`), their
/// elements at [`SEATS`]. `c8b80`/`c8a40` list the seats and `c8f60` finds each one's occupant;
/// the lifted callers run them nested, the ports walk the same bodies in Rust.
fn seat_chain(f: &mut Fixture, s: &Seeded, count: u32) {
    for unit in [s.walker, s.vehicle, s.driver, s.gunner, s.passenger] {
        seed::set_u32(f, unit, 0xc, NONE);
        seed::set_u32(f, unit, 0x10, NONE);
    }
    seed::set_u32(f, s.vehicle, 0x10, s.driver.raw());
    seed::set_u32(f, s.driver, 0xc, s.gunner.raw());
    seed::set_u32(f, s.gunner, 0xc, s.passenger.raw());
    let mut seats = Vec::new();
    seats.extend_from_slice(&count.to_le_bytes());
    seats.extend_from_slice(&SEATS.to_le_bytes());
    f.raw.push((DEFS + 0x400 * VEHICLE_DEF + 0x1c8, seats));
    f.raw.push((SEATS, vec![0u8; 4 * 0xb0]));
}

/// The last-man matcher (`20bbb0`, type 21) over [`seat_chain`] with `SEAT_COUNT` seats: the
/// driver operates the vehicle (`+0x248`) and, with `GUNNER`, the gunner too (`+0x24c`, else
/// none). With `DECOY` the projectile hangs first under the vehicle with seat word 1: `c8f60`
/// passes over a child that is no unit and finds the gunner behind it.
fn last_man<const SEAT_COUNT: u32, const GUNNER: bool, const DECOY: bool>(f: &mut Fixture) {
    let s = seeded(f, 0);
    seat_chain(f, &s, SEAT_COUNT);
    if !GUNNER {
        seed::set_u32(f, s.vehicle, 0x24c, NONE);
    }
    if DECOY {
        let projectile = Handle::from_raw(obj(3));
        seed::set_u32(f, projectile, 0x10, NONE);
        seed::set_u32(f, projectile, 0x14, s.vehicle.raw());
        seed::set_i16(f, projectile, 0x1fc, 1);
        seed::set_u32(f, projectile, 0xc, s.driver.raw());
        seed::set_u32(f, s.vehicle, 0x10, projectile.raw());
    }
}

/// [`last_man`] of three seats with the driver gone from the vehicle's word (`+0x248` none) but
/// still in seat 0: the gunner, the one operator, is the last man.
fn last_man_gunner(f: &mut Fixture) {
    last_man::<3, true, false>(f);
    seed::set_u32(f, Handle::from_raw(obj(1)), 0x248, NONE);
}

/// The subject (the driver, seat 0) rides in a vehicle of `SEAT_COUNT` seats with the gunner
/// (seat 1, voice word 1) and the passenger (seat 2, voice word `0xffff`), chained as
/// [`seat_chain`] has them (a fourth seat sits empty; one seat lists only the subject's). `20ea60` asks each
/// seat's occupant but the subject and the cause (the walker): the gunner speaks when it is an
/// actor (`ACTOR`) and the pair table lets the pair of voices speak (`PAIRED`, all bits set or none).
fn seated_occupants<const SEAT_COUNT: u32, const PAIRED: bool, const ACTOR: bool>(f: &mut Fixture) {
    let s = speaking::<5>(f);
    seat_chain(f, &s, SEAT_COUNT);
    f.raw.push((0x004f_55ec, PAIRS.to_le_bytes().to_vec()));
    f.raw.push((PAIRS, vec![if PAIRED { 0xff } else { 0 }; 0x200]));
    if ACTOR {
        speaker(f, s.gunner, 100);
    } else {
        voice(f, s.gunner);
    }
    seed::set_i16(f, s.gunner, 0x138, 1);
    seed::set_i16(f, s.passenger, 0x138, -1);
}

/// `20c440`'s event as [`event_args`] with the AI index `ai` (the squad search's, stack word 4).
fn event_ai(subject: u32, cause: u32, ai: u32) -> Args {
    event_args(subject, cause, 0xffff).with_stack(4, ai)
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    let (walker, vehicle, driver, projectile, gunner, passenger, weapon) = (obj(0), obj(1), obj(2), obj(3), obj(4), obj(5), obj(6));
    let cases = vec![
        sim_ai::case!(0x20bb70, "a vehicle whose type is not a turret", seed: objects::<0>, args: Args::none().with_reg(Reg::Ecx, vehicle), compare: [Ret]),
        sim_ai::case!(0x20bb70, "a turret", seed: objects::<TURRET>, args: Args::none().with_reg(Reg::Ecx, vehicle), compare: [Ret]),
        sim_ai::case!(0x20bbb0, "no object is of type none, the weight kept", seed: objects::<0>, args: type_args(0, NONE), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "no object is no biped", seed: objects::<0>, args: type_args(3, NONE), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "type none scales the weight", seed: objects::<0>, args: type_args(0, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a unit with no player is no player", seed: objects::<0>, args: type_args(1, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a player's unit", seed: player_walker, args: type_args(1, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a player's unit is an actor or player", seed: player_walker, args: type_args(7, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a unit with no actor is no actor", seed: objects::<0>, args: type_args(2, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "an actor's unit", seed: actor_walker::<3, -1>, args: type_args(2, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "an actor's unit is an actor or player", seed: actor_walker::<3, -1>, args: type_args(7, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a live biped", seed: objects::<0>, args: type_args(3, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a live biped is no body", seed: objects::<0>, args: type_args(4, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a dead biped is a body", seed: dead_walker, args: type_args(4, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a dead biped is no biped", seed: dead_walker, args: type_args(3, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a vehicle that is no turret", seed: objects::<0>, args: type_args(5, vehicle), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a turret is no vehicle", seed: objects::<TURRET>, args: type_args(5, vehicle), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a turret by its root vehicle", seed: objects::<TURRET>, args: type_args(8, vehicle), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a vehicle that is no turret is no turret", seed: objects::<0>, args: type_args(8, vehicle), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a projectile", seed: objects::<0>, args: type_args(6, projectile), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a projectile that is no grenade", seed: objects::<0>, args: type_args(24, projectile), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a grenade", seed: objects::<GRENADE>, args: type_args(24, projectile), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a unit with no player or actor", seed: objects::<0>, args: type_args(7, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a seated unit is in a vehicle", seed: objects::<0>, args: type_args(9, driver), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a walker is in no vehicle", seed: objects::<0>, args: type_args(9, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "the driver of a turret is in a turret", seed: objects::<TURRET>, args: type_args(10, driver), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "the driver of a vehicle is in no turret", seed: objects::<0>, args: type_args(10, driver), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "the driver", seed: objects::<0>, args: type_args(11, driver), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "the driver is no gunner", seed: objects::<0>, args: type_args(12, driver), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "the gunner", seed: objects::<0>, args: type_args(12, gunner), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "the driver is no passenger", seed: objects::<0>, args: type_args(13, driver), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "the passenger", seed: objects::<0>, args: type_args(13, passenger), compare: [Ret, Mem]),
        // The last man in a vehicle (type 21): the lifted `20bbb0` lists the seats (`c8b80`) and asks
        // each occupant (`c8f60`) of the seeded chain; the port walks the same bodies.
        sim_ai::case!(0x20bbb0, "the last man: no other seat holds an operator", seed: last_man::<3, false, false>, args: type_args(21, driver), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "not the last man: the gunner's seat holds an operator", seed: last_man::<3, true, false>, args: type_args(21, driver), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "the last man: a fourth seat no child sits in", seed: last_man::<4, false, false>, args: type_args(21, driver), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "not the last man: an operator behind a fourth, empty seat", seed: last_man::<4, true, false>, args: type_args(21, driver), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "the last man: the gunner's seat is past the vehicle's one seat", seed: last_man::<1, true, false>, args: type_args(21, driver), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "not the last man: a child that is no unit in the gunner's seat is passed over", seed: last_man::<3, true, true>, args: type_args(21, driver), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "the last man: a child that is no unit in the gunner's seat", seed: last_man::<3, false, true>, args: type_args(21, driver), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "the passenger operates nothing: no last man", seed: last_man::<3, false, false>, args: type_args(21, passenger), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "the gunner is the last man when the driver is gone", seed: last_man_gunner, args: type_args(21, gunner), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "an actor out of a clump is not postcombat", seed: actor_walker::<3, -1>, args: type_args(14, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "an actor in a clump of state 1 is postcombat", seed: actor_walker::<3, 1>, args: type_args(14, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "an actor in a clump of state 2 is not postcombat", seed: actor_walker::<3, 2>, args: type_args(14, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a unit with no actor is no heretic", seed: objects::<0>, args: type_args(19, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "an actor of team 6 is a heretic", seed: actor_walker::<6, -1>, args: type_args(19, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "an actor of team 3 is no heretic", seed: actor_walker::<3, -1>, args: type_args(19, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a male voice", seed: objects::<0>, args: type_args(22, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a male voice is not female", seed: objects::<0>, args: type_args(23, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a female voice", seed: objects::<FEMALE>, args: type_args(23, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20bbb0, "a type word past the table", seed: objects::<0>, args: type_args(25, walker), compare: [Ret, Mem]),
        sim_ai::case!(0x20c2f0, "no object has no name", seed: objects::<0>, args: name_args(NONE, UNIT_NAME), compare: [Ret, Mem]),
        sim_ai::case!(0x20c2f0, "the unit's own AI type name doubles the weight", seed: objects::<0>, args: name_args(walker, UNIT_NAME), compare: [Ret, Mem]),
        sim_ai::case!(0x20c2f0, "the name of the weapon in the unit's slot", seed: objects::<0>, args: name_args(walker, WEAPON_NAME), compare: [Ret, Mem]),
        sim_ai::case!(0x20c2f0, "the name of the vehicle the unit rides in", seed: objects::<0>, args: name_args(driver, VEHICLE_NAME), compare: [Ret, Mem]),
        sim_ai::case!(0x20c2f0, "a name neither the unit, its vehicle nor its weapon has", seed: objects::<0>, args: name_args(driver, 0x44), compare: [Ret, Mem]),
        sim_ai::case!(0x20c2f0, "a vehicle's own name", seed: objects::<0>, args: name_args(vehicle, VEHICLE_NAME), compare: [Ret, Mem]),
        sim_ai::case!(0x20c2f0, "a weapon is no unit: only its own name", seed: objects::<0>, args: name_args(weapon, UNIT_NAME), compare: [Ret, Mem]),
        sim_ai::case!(0x20c2f0, "a projectile has no AI properties", seed: objects::<0>, args: name_args(projectile, UNIT_NAME), compare: [Ret, Mem]),
        sim_ai::case!(0x20c440, "a vocalization index past the block", seed: evaluated::<2, 10, 0, 0, 0, 0>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects]),
        sim_ai::case!(0x20c440, "a negative vocalization index", seed: evaluated::<-1, 10, 0, 0, 0, 0>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects]),
        sim_ai::case!(0x20c440, "a hostility the event does not name", seed: evaluated::<1, 10, 0, 0, 3, 0>, args: event_args(walker, driver, 4), compare: [Mem, Raw, Objects]),
        sim_ai::case!(0x20c440, "a cause that is not the driver", seed: evaluated::<1, 10, 11, 0, 0, 0>, args: event_args(walker, walker, 0xffff), compare: [Mem, Raw, Objects]),
        sim_ai::case!(0x20c440, "the target speaker finds no one", seed: evaluated::<1, 3, 11, 3, 0, 0>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects]),
        sim_ai::case!(0x20c440, "a subject with no actor has no clump to speak", seed: evaluated::<1, 10, 11, 3, 0, 0>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects]),
        sim_ai::case!(0x20c440, "a subject with no actor has no joint to speak", seed: evaluated::<1, 6, 0, 0, 0, 0>, args: event_args(walker, driver, 2), compare: [Mem, Raw, Objects]),
        sim_ai::case!(0x20c440, "no subject: the vehicle search is not asked", seed: evaluated::<1, 5, 0, 0, 0, 0>, args: event_args(NONE, driver, 0xffff), compare: [Mem, Raw, Objects]),
        sim_ai::case!(0x20c440, "no AI index: the squad search is not asked", seed: evaluated::<1, 7, 0, 0, 0, 0>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects]),
        sim_ai::case!(0x20c440, "a spatial relation reads both positions", seed: evaluated::<1, 10, 0, 0, 0, 1>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects]),
        sim_ai::case!(0x20c440, "a spatial relation past the table", seed: evaluated::<1, 10, 0, 0, 0, 10>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects]),
        sim_ai::case!(0x20c440, "a spatial relation with no subject", seed: evaluated::<1, 10, 0, 0, 0, 6>, args: event_args(NONE, driver, 0xffff), compare: [Mem, Raw, Objects]),
        // The speaker searches, through `20c440`: the subject, the cause, the clump, the joint's
        // members, the vehicle's occupants, an AI index's actors. The seeded units answer `20d8c0`
        // (the lifted callee runs it behind the port), the compared state is the whole AI store,
        // the objects, the candidate array and the random stream's draws.
        sim_ai::case!(0x20c440, "the subject speaks: no actor, so no weight and no candidate", seed: subject_plain::<0>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the subject speaks: an actor of weight 1", seed: subject_actor::<0, 100>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the subject speaks: an actor of weight 3", seed: subject_actor::<0, 300>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the subject's weight of 0 makes no candidate", seed: subject_actor::<0, 0>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the subject has no dialogue to speak by", seed: subject_mute::<0>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the subject is a player's unit", seed: subject_player::<0>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the cause speaks: an actor", seed: cause_actor::<1, 100>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the cause speaks: a unit with no actor", seed: subject_plain::<1>, args: event_args(driver, walker, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the cause speaks: no unit speaks for a vehicle", seed: cause_actor::<1, 100>, args: event_args(walker, vehicle, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the cause speaks: the subject is the cause", seed: subject_actor::<1, 100>, args: event_args(walker, walker, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "a clump of one actor", seed: clump_speakers::<100, 0, true>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "a clump whose second actor outweighs the first", seed: clump_speakers::<100, 200, true>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "a clump whose first actor outweighs the second", seed: clump_speakers::<200, 100, true>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "a clump actor with no unit is passed over", seed: clump_speakers::<100, 300, false>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "a clump of one actor weighing nothing", seed: clump_speakers::<0, 0, true>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "a joint member speaks", seed: joint_members::<6, 0, 1, 0, false>, args: event_args(walker, vehicle, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "a joint of the subject alone has no one to speak", seed: joint_members::<6, 0, 1, 0, true>, args: event_args(walker, vehicle, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "a joint behaviour layer that is none is passed over", seed: joint_members::<6, 0, 1, 0xffff, false>, args: event_args(walker, vehicle, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "a behaviour that is no joint's is passed over", seed: joint_members::<6, 0, 0, 0, false>, args: event_args(walker, vehicle, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the joint's leader speaks", seed: joint_members::<9, 5, 1, 0, false>, args: event_args(walker, vehicle, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "a joint member that is no leader does not speak as one", seed: joint_members::<9, 6, 1, 0, false>, args: event_args(walker, vehicle, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "a member of another kind speaks as a member", seed: joint_members::<6, 6, 1, 0, false>, args: event_args(walker, vehicle, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the joint leader of a subject with no actor", seed: evaluated::<1, 9, 0, 0, 0, 0>, args: event_args(walker, driver, 2), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the vehicle search of a seated subject (a vehicle with no seats)", seed: seated_occupants::<0, true, true>, args: event_args(driver, walker, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the vehicle search: another occupant speaks", seed: seated_occupants::<3, true, true>, args: event_args(driver, walker, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the vehicle search: a fourth seat no child sits in", seed: seated_occupants::<4, true, true>, args: event_args(driver, walker, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the vehicle search: the gunner's seat is not listed", seed: seated_occupants::<1, true, true>, args: event_args(driver, walker, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the vehicle search: an occupant with no actor is passed over", seed: seated_occupants::<3, true, false>, args: event_args(driver, walker, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the vehicle search: a pair of voices that may not speak", seed: seated_occupants::<3, false, true>, args: event_args(driver, walker, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the vehicle search: the cause is the occupant", seed: seated_occupants::<3, true, true>, args: event_args(driver, gunner, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the vehicle search of a subject that sits in nothing", seed: evaluated::<1, 5, 0, 0, 0, 0>, args: event_args(walker, driver, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the vehicle search of a vehicle subject", seed: evaluated::<1, 5, 0, 0, 0, 0>, args: event_args(vehicle, driver, 0xffff), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the squad search names an actor by its index", seed: subject_actor::<7, 100>, args: event_ai(walker, driver, ACTOR_INDEX), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the squad search names an actor with no unit", seed: actor_without_unit::<7>, args: event_ai(walker, driver, ACTOR_INDEX), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "the squad search of an actor weighing nothing", seed: subject_actor::<7, 0>, args: event_ai(walker, driver, ACTOR_INDEX), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "a friend, no subject, an actor's index", seed: subject_actor::<2, 100>, args: event_ai(NONE, driver, ACTOR_INDEX), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "a friend, no subject, no index", seed: subject_actor::<2, 100>, args: event_ai(NONE, driver, NONE), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "an enemy, no subject, no index", seed: subject_actor::<4, 100>, args: event_ai(NONE, driver, NONE), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "a leader, no subject, no index", seed: subject_actor::<8, 100>, args: event_ai(NONE, driver, NONE), compare: [Mem, Raw, Objects, Actors, Rng]),
        sim_ai::case!(0x20c440, "a peer, no subject, no index", seed: subject_actor::<11, 100>, args: event_ai(NONE, driver, NONE), compare: [Mem, Raw, Objects, Actors, Rng]),
    ];
    for (name, _) in EXPECTED {
        assert!(cases.iter().any(|c| c.name == *name), "dialogue: the expectation names no case: {name:?}");
    }
    cases
}

/// What the lifted original does for a speaker case: it appends one candidate, whose speaker is
/// the unit, or none. A case that passes by both sides appending nothing proves nothing, so the
/// harness checks the original's own output ([`check_original`]) before it compares the port.
#[derive(Clone, Copy)]
enum Outcome {
    /// The candidate array's second element (the count 1 became 2) names this speaker, the sound
    /// handle the `udlg` gives and a weight above 0; the original drew from the stream.
    Speaks(u32),
    /// No candidate (the count stays 1, the array as seeded). `Some(true)` also says the original
    /// drew from the stream, so `20d8c0` ran its checks to the end of its vocalization draw;
    /// `Some(false)` that it drew none.
    Silent(Option<bool>),
}

const fn walker_speaks() -> Outcome {
    Outcome::Speaks(obj(0))
}

const fn driver_speaks() -> Outcome {
    Outcome::Speaks(obj(2))
}

/// The speaker cases whose result the original's output decides. The silent cases name why they
/// are: a unit that is no actor weighs 0, an actor weighing 0, a gate before any search.
const EXPECTED: &[(&str, Outcome)] = &[
    ("the subject speaks: no actor, so no weight and no candidate", Outcome::Silent(Some(true))),
    ("the subject speaks: an actor of weight 1", walker_speaks()),
    ("the subject speaks: an actor of weight 3", walker_speaks()),
    ("the subject's weight of 0 makes no candidate", Outcome::Silent(Some(true))),
    ("the subject has no dialogue to speak by", Outcome::Silent(None)),
    ("the subject is a player's unit", Outcome::Silent(None)),
    ("the cause speaks: an actor", driver_speaks()),
    ("the cause speaks: a unit with no actor", Outcome::Silent(Some(true))),
    ("the cause speaks: no unit speaks for a vehicle", Outcome::Silent(None)),
    ("the cause speaks: the subject is the cause", walker_speaks()),
    ("a clump of one actor", walker_speaks()),
    ("a clump whose second actor outweighs the first", driver_speaks()),
    ("a clump whose first actor outweighs the second", walker_speaks()),
    ("a clump actor with no unit is passed over", walker_speaks()),
    ("a clump of one actor weighing nothing", Outcome::Silent(Some(true))),
    ("a joint member speaks", driver_speaks()),
    ("a joint of the subject alone has no one to speak", Outcome::Silent(None)),
    ("a joint behaviour layer that is none is passed over", Outcome::Silent(None)),
    ("a behaviour that is no joint's is passed over", Outcome::Silent(None)),
    ("the joint's leader speaks", driver_speaks()),
    ("a joint member that is no leader does not speak as one", Outcome::Silent(None)),
    ("a member of another kind speaks as a member", driver_speaks()),
    ("the joint leader of a subject with no actor", Outcome::Silent(None)),
    ("the vehicle search of a seated subject (a vehicle with no seats)", Outcome::Silent(Some(false))),
    ("the vehicle search: another occupant speaks", Outcome::Speaks(obj(4))),
    ("the vehicle search: an occupant with no actor is passed over", Outcome::Silent(Some(false))),
    ("the vehicle search: a pair of voices that may not speak", Outcome::Silent(Some(false))),
    ("the vehicle search: the cause is the occupant", Outcome::Silent(Some(false))),
    ("the vehicle search of a subject that sits in nothing", Outcome::Silent(None)),
    ("the vehicle search of a vehicle subject", Outcome::Silent(None)),
    ("the squad search names an actor by its index", walker_speaks()),
    ("the squad search names an actor with no unit", Outcome::Silent(Some(false))),
    ("the squad search of an actor weighing nothing", Outcome::Silent(Some(true))),
    ("a friend, no subject, an actor's index", walker_speaks()),
    ("a friend, no subject, no index", Outcome::Silent(None)),
    ("an enemy, no subject, no index", Outcome::Silent(None)),
    ("a leader, no subject, no index", Outcome::Silent(None)),
    ("a peer, no subject, no index", Outcome::Silent(None)),
];

/// Whether `c`, a case of the module `module`, is one of this module's speaker cases (`20c440`): the
/// only cases [`check_original`] and [`seed_game`] act on. Every other module's cases, and the
/// matchers of this one, run as they were.
pub fn is_speaker_case(module: &str, c: &Case) -> bool {
    module == "dialogue" && c.addr == 0x20c440
}

/// The harness's check of what the lifted original left, for a case of [`EXPECTED`]: `oargs` the
/// arguments as the original left them (the candidate array, then its count), `drew` whether it
/// drew from the random stream. A check that fails is added to `failures`, not raised: the port is
/// still compared with the original (strictly), and [`report_original_failures`] fails the run
/// once, with every case that did not do what its seed says.
pub fn check_original(c: &Case, oargs: &Args, drew: bool, failures: &mut Vec<String>) {
    let Some(&(_, outcome)) = EXPECTED.iter().find(|(name, _)| *name == c.name) else { return };
    let block = |i: usize| &oargs.mem[i].as_ref().expect("the event passes the candidate array and its count").words;
    let (candidates, count) = (block(0), block(1)[0]);
    let mut problems = Vec::new();
    match outcome {
        Outcome::Speaks(unit) => {
            if count != 2 {
                problems.push(format!("the original appended no candidate (count {count}, expected 2)"));
            }
            let element = &candidates[5..10];
            if element[0] & 0xffff != 1 {
                problems.push(format!("the original's vocalization {:#x}, expected 1", element[0] & 0xffff));
            }
            if element[1] != unit {
                problems.push(format!("the original's speaker {:#x}, expected {unit:#x}", element[1]));
            }
            if element[3] != SOUND_DEF {
                problems.push(format!("the original's sound {:#x}, expected {SOUND_DEF:#x}", element[3]));
            }
            if !(f32::from_bits(element[4]) > 0.0) {
                problems.push(format!("the original's weight {}, expected above 0", f32::from_bits(element[4])));
            }
            if !drew {
                problems.push("the original drew nothing from the stream".to_string());
            }
        }
        Outcome::Silent(draw) => {
            if count != 1 {
                problems.push(format!("the original appended a candidate (count {count}, expected 1)"));
            }
            if !candidates.iter().all(|&w| w == 0x5555_5555) {
                problems.push("the original wrote the candidate array".to_string());
            }
            if let Some(draw) = draw {
                if drew != draw {
                    problems.push(format!("the original's draw from the stream was {drew}, expected {draw}"));
                }
            }
        }
    }
    if !problems.is_empty() {
        let line = format!("{:?}: {}", c.name, problems.join("; "));
        eprintln!("dialogue original: {line}");
        failures.push(line);
    }
}

/// Fails once, after the cases ran, with every case [`check_original`] added to `failed`.
pub fn report_original_failures(failed: &[String]) {
    assert!(
        failed.is_empty(),
        "{} speaker case(s) where the lifted original did not do what the seed says:\n  {}",
        failed.len(),
        failed.join("\n  ")
    );
}

/// The game store's pair tables for a case that seeds the guest's (`[0x4f55ec]`, the block at
/// [`PAIRS`]). The original reads the bits from guest memory; the port reads them from the game
/// store (`x::game::fbfe60` the table at `+0xc4`, `dialogue_team_get` the one at `+0xa4`), which `Fixture::raw`
/// does not reach. Both stores start from the same bytes.
pub fn seed_game(f: &Fixture, game: &mut sim_game::GameState) {
    let Some((_, table)) = f.raw.iter().find(|(at, _)| *at == PAIRS) else { return };
    let words = |from: usize| std::array::from_fn(|i| u32::from_le_bytes(table[from + 4 * i..from + 4 * i + 4].try_into().expect("a word")));
    game.timers.pairs_a = words(0xa4);
    game.timers.pairs_b = words(0xc4);
}
