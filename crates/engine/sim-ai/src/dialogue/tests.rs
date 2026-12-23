//! Unit tests of the pattern island: each runs a port over objects it builds and guest bytes a
//! probe host holds (the tag index, definitions, the pattern and its vocalizations), with the
//! guest calls answered by the probe. The speaker searches are Rust (their own tests are in
//! `eligibility`, `nearby`, `groups` and `facts`); these tests cover the matching and the
//! candidate the pattern proposes and appends.

use std::collections::BTreeMap;

use sim_objects::ObjectRecord;
use sim_world::Handle;

use super::*;
use crate::entry::{Args, Ret};
use crate::records::Actor;
use crate::store::Ai;
use crate::dialogue::test_support::{with_engine_mode, GuestBytes};
use crate::x::{Host, HostFuture, Stores};

/// Where the probe's tag index and definitions live.
const TAGS: u32 = 0x0060_0000;
const DEFS: u32 = 0x0061_0000;
const PATTERN: u32 = 0x0062_0000;
const BLOCK: u32 = 0x0062_1000;
const VOCALIZATIONS: u32 = 0x0062_2000;
const OUT: u32 = 0x0062_3000;
const COUNT: u32 = 0x0062_4000;

#[derive(Default)]
struct Probe {
    calls: Vec<u32>,
    /// The registers each call set (those given a value other than zero), as the live-in table's mask.
    sets: Vec<(u32, u8)>,
    mem: BTreeMap<u32, u8>,
    /// Answers by callee: the return word, and the first word of each pointer block written.
    answers: BTreeMap<u32, (u32, Vec<u32>)>,
}

impl GuestBytes for Probe {
    fn bytes(&mut self) -> &mut BTreeMap<u32, u8> {
        &mut self.mem
    }
}

impl Host for Probe {
    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push(addr);
        let set = args.regs[..6].iter().enumerate().filter(|(_, v)| **v != 0).fold(0u8, |m, (i, _)| m | 1 << i);
        self.sets.push((addr, set));
        let (eax, words) = self.answers.get(&addr).cloned().unwrap_or((u32::MAX, Vec::new()));
        for (m, w) in args.mem.iter_mut().flatten().zip(words) {
            m.words[0] = w;
        }
        Box::pin(async move { Ret::eax(eax) })
    }

    fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
        self.read_bytes(addr, out);
    }

    fn write_mem(&mut self, addr: u32, bytes: &[u8]) {
        self.write_bytes(addr, bytes);
    }
}

type World = crate::dialogue::test_support::World<Probe>;

impl World {
    fn new() -> Self {
        let mut probe = Probe::default();
        probe.put32(TAG_INDEX, TAGS);
        World::from_parts(Ai::new(), probe)
    }

    /// A live object of `kind` (header and body), whose definition is the tag in slot `tag`; no
    /// parent, no child, no sibling, no seat, no actor and no player.
    fn object(&mut self, kind: u8, tag: u32) -> u32 {
        let mut body = vec![0u8; 0x400];
        body[0..4].copy_from_slice(&tag.to_le_bytes());
        body[0xc..0x10].copy_from_slice(&NONE.to_le_bytes());
        body[0x10..0x14].copy_from_slice(&NONE.to_le_bytes());
        body[0x14..0x18].copy_from_slice(&NONE.to_le_bytes());
        body[0xaa] = kind;
        body[0x12c..0x130].copy_from_slice(&NONE.to_le_bytes());
        body[0x13c..0x140].copy_from_slice(&NONE.to_le_bytes());
        body[0x1fc..0x1fe].copy_from_slice(&(-1i16).to_le_bytes());
        let record = ObjectRecord { kind, body_size: 0x400, body, ..ObjectRecord::default() };
        self.objects.alloc(record).expect("room").raw()
    }

    fn body32(&mut self, object: u32, at: usize, v: u32) {
        self.objects.get_mut(Handle::from_raw(object)).expect("live").body[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn body16(&mut self, object: u32, at: usize, v: i16) {
        self.objects.get_mut(Handle::from_raw(object)).expect("live").body[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }

    /// The definition of tag slot `tag`, 0x400 bytes at its own address.
    fn def(&mut self, tag: u32) -> u32 {
        let at = DEFS + tag * 0x400;
        self.probe.put32(TAGS + tag * 16 + 8, at);
        at
    }

    /// `object` seated in `vehicle`.
    fn seat(&mut self, unit: u32, vehicle: u32) {
        self.body32(unit, 0x14, vehicle);
        self.body16(unit, 0x1fc, 0);
    }

    fn get32(&self, object: u32, at: usize) -> u32 {
        let body = &self.objects.get(Handle::from_raw(object)).expect("live").body;
        u32::from_le_bytes([body[at], body[at + 1], body[at + 2], body[at + 3]])
    }

    /// `unit` hung under `vehicle` as its last child, in seat `seat`: what `c8f60` walks.
    fn sit(&mut self, unit: u32, vehicle: u32, seat: i16) {
        self.body32(unit, 0x14, vehicle);
        self.body16(unit, 0x1fc, seat);
        let (mut at, mut link) = (vehicle, 0x10);
        while self.get32(at, link) != NONE {
            at = self.get32(at, link);
            link = 0xc;
        }
        self.body32(at, link, unit);
    }

    /// A vehicle of tag slot `tag` whose definition lists `seats` seats (`+0x1c8`): what `c8b80`
    /// lists.
    fn vehicle(&mut self, tag: u32, seats: u32) -> u32 {
        let def = self.def(tag);
        self.probe.put32(def + 0x1c8, seats);
        self.object(VEHICLE, tag)
    }
}

macro_rules! with_cx {
    ($w:expr, $cx:ident, $body:expr) => {
        with_engine_mode!($w, 1, $cx, $body)
    };
}

fn word(t: ObjectType) -> u16 {
    ObjectType::ALL.iter().position(|&k| k == t).expect("listed") as u16
}

#[test]
fn the_type_words_follow_the_tag_definitions_order() {
    assert_eq!(ObjectType::from_word(0), Some(ObjectType::None));
    assert_eq!(ObjectType::from_word(21), Some(ObjectType::LastManInVehicle));
    assert_eq!(ObjectType::from_word(24), Some(ObjectType::Grenade));
    assert_eq!(ObjectType::from_word(25), None);
    assert_eq!(ObjectType::from_word(0xffff), None);
    assert_eq!(SpeakerType::from_word(11), Some(SpeakerType::Peer));
    assert_eq!(SpeakerType::from_word(12), None);
    assert_eq!(SpeakerType::from_word(-1), None);
    assert_eq!(SpatialRelation::from_word(9), Some(SpatialRelation::Below));
    assert_eq!(SpatialRelation::from_word(10), None);
}

#[test]
fn no_object_is_only_of_type_none_and_none_scales_the_weight() {
    let mut w = World::new();
    let mut weight = 1.0;
    assert!(with_cx!(w, cx, matches_object_type(&mut cx, 0, NONE, Some(&mut weight)).await));
    assert_eq!(weight, 1.0, "no object leaves the weight");
    assert!(!with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Biped), NONE, None).await));
    let biped = w.object(BIPED, 1);
    assert!(with_cx!(w, cx, matches_object_type(&mut cx, 0, biped, Some(&mut weight)).await));
    assert_eq!(weight, 0.8);
    assert!(!with_cx!(w, cx, matches_object_type(&mut cx, 25, biped, None).await), "past the table");
}

#[test]
fn a_biped_is_a_body_once_dead() {
    let mut w = World::new();
    let biped = w.object(BIPED, 1);
    assert!(with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Biped), biped, None).await));
    assert!(!with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Body), biped, None).await));
    w.objects.get_mut(Handle::from_raw(biped)).expect("live").body[0x10a] = 4;
    assert!(!with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Biped), biped, None).await));
    assert!(with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Body), biped, None).await));
}

#[test]
fn a_vehicle_is_a_turret_by_its_definitions_type() {
    let mut w = World::new();
    let def = w.def(3);
    let vehicle = w.object(VEHICLE, 3);
    assert!(with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Vehicle), vehicle, None).await));
    w.probe.write_mem(def + 0x1f0, &6u16.to_le_bytes());
    assert!(with_cx!(w, cx, is_turret(&mut cx, vehicle)));
    assert!(!with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Vehicle), vehicle, None).await));
    // The turret type asks the root vehicle (`1caa10`): a vehicle with no parent is its own root.
    assert!(with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Turret), vehicle, None).await));
    // Attached (flags bit 26) to a vehicle that is no turret, the root is that vehicle.
    w.def(4);
    let carrier = w.object(VEHICLE, 4);
    w.body32(vehicle, 0x4, 1 << 26);
    w.body32(vehicle, 0x14, carrier);
    assert!(!with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Turret), vehicle, None).await));
    assert!(w.probe.calls.is_empty(), "the root walk reads the object bodies");
}

#[test]
fn a_seated_unit_is_driver_gunner_or_passenger() {
    let mut w = World::new();
    let vehicle = w.object(VEHICLE, 3);
    let (driver, gunner, passenger) = (w.object(BIPED, 1), w.object(BIPED, 1), w.object(BIPED, 1));
    for u in [driver, gunner, passenger] {
        w.seat(u, vehicle);
    }
    w.body32(vehicle, 0x248, driver);
    w.body32(vehicle, 0x24c, gunner);
    let is = |w: &mut World, t, o| with_cx!(*w, cx, matches_object_type(&mut cx, word(t), o, None).await);
    assert!(is(&mut w, ObjectType::UnitInVehicle, passenger));
    assert!(is(&mut w, ObjectType::Driver, driver) && !is(&mut w, ObjectType::Driver, gunner));
    assert!(is(&mut w, ObjectType::Gunner, gunner) && !is(&mut w, ObjectType::Gunner, passenger));
    assert!(is(&mut w, ObjectType::Passenger, passenger) && !is(&mut w, ObjectType::Passenger, driver));
    let walker = w.object(BIPED, 1);
    assert!(!is(&mut w, ObjectType::UnitInVehicle, walker) && !is(&mut w, ObjectType::Passenger, walker));
}

#[test]
fn the_last_man_operates_and_no_other_seat_holds_an_operator() {
    let mut w = World::new();
    // Three seats: the driver in 0, the gunner in 1, seat 2 empty.
    let vehicle = w.vehicle(8, 3);
    let (driver, gunner) = (w.object(BIPED, 1), w.object(BIPED, 1));
    w.sit(driver, vehicle, 0);
    w.sit(gunner, vehicle, 1);
    w.body32(vehicle, 0x248, driver);
    let last = |w: &mut World, unit: u32| with_cx!(*w, cx, matches_object_type(&mut cx, word(ObjectType::LastManInVehicle), unit, None).await);
    // The gunner sits but does not gun (`+0x24c` none).
    w.body32(vehicle, 0x24c, NONE);
    assert!(last(&mut w, driver));
    assert!(!last(&mut w, gunner), "a unit that operates nothing is no last man");
    // The gunner guns: another operator in a seat of the same vehicle.
    w.body32(vehicle, 0x24c, gunner);
    assert!(!last(&mut w, driver));
    // With one seat the vehicle lists only the driver's: the gunner's seat is not walked.
    w.probe.put32(DEFS + 8 * 0x400 + 0x1c8, 1);
    assert!(last(&mut w, driver));
    assert!(w.probe.calls.is_empty(), "the seats and their occupants are Rust's: {:x?}", w.probe.calls);
}

#[test]
fn the_last_man_walk_passes_over_a_child_that_is_no_unit_and_the_carried_vehicles() {
    let mut w = World::new();
    let vehicle = w.vehicle(8, 2);
    let driver = w.object(BIPED, 1);
    w.sit(driver, vehicle, 0);
    w.body32(vehicle, 0x248, driver);
    // A projectile hung first under the vehicle with seat word 1, then the gunner in seat 1.
    let projectile = w.object(PROJECTILE, 5);
    w.sit(projectile, vehicle, 1);
    let gunner = w.object(BIPED, 1);
    w.sit(gunner, vehicle, 1);
    w.body32(vehicle, 0x24c, gunner);
    let last = |w: &mut World| with_cx!(*w, cx, matches_object_type(&mut cx, word(ObjectType::LastManInVehicle), driver, None).await);
    assert!(!last(&mut w), "the gunner behind the projectile is found");
    // A turret the vehicle carries (`+0x4` bit 26) lists its own seat; its operator counts.
    w.body32(vehicle, 0x24c, NONE);
    assert!(last(&mut w));
    let turret = w.vehicle(9, 1);
    w.sit(turret, vehicle, -1);
    w.body32(turret, 0x4, 1 << 26);
    let operator = w.object(BIPED, 1);
    w.sit(operator, turret, 0);
    w.body32(turret, 0x248, operator);
    assert!(!last(&mut w), "the turret's driver operates it");
    // Unlisted, the turret's seat is not walked.
    w.body32(turret, 0x4, 0);
    assert!(last(&mut w));
}

#[test]
fn a_heretic_is_an_actor_of_team_six() {
    let mut w = World::new();
    let biped = w.object(BIPED, 1);
    let a = w.ai.actors.alloc(Actor::default()).expect("room");
    w.body32(biped, 0x12c, a.raw());
    w.ai.actors.get_mut(a).expect("live").set_team(6);
    assert!(with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Heretic), biped, None).await));
    assert!(with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Actor), biped, None).await));
    w.ai.actors.get_mut(a).expect("live").set_team(3);
    assert!(!with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Heretic), biped, None).await));
}

#[test]
fn grenades_and_female_voices_read_their_definitions() {
    let mut w = World::new();
    let def = w.def(5);
    let projectile = w.object(PROJECTILE, 5);
    assert!(with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Projectile), projectile, None).await));
    assert!(!with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Grenade), projectile, None).await));
    w.probe.write_mem(def + 0x128, &[0x16]);
    assert!(with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Grenade), projectile, None).await));

    let udlg = w.def(6);
    let biped = w.object(BIPED, 1);
    w.body16(biped, 0x342, 0x380);
    w.body32(biped, 0x380, 6);
    assert!(with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Male), biped, None).await));
    w.probe.write_mem(udlg + 8, &[1]);
    assert!(with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Female), biped, None).await));
    assert!(!with_cx!(w, cx, matches_object_type(&mut cx, word(ObjectType::Male), biped, None).await));
}

#[test]
fn an_ai_type_name_matches_the_object_then_its_weapon_and_doubles_the_weight() {
    let mut w = World::new();
    let (unit_def, weapon_def) = (w.def(1), w.def(2));
    let biped = w.object(BIPED, 1);
    let weapon = w.object(2, 2);
    for (def, name) in [(unit_def, 0x11), (weapon_def, 0x22)] {
        w.probe.put32(def + 0x5c, 1);
        w.probe.put32(def + 0x60, def + 0x200);
        w.probe.put32(def + 0x204, name);
    }
    let mut weight = 1.0;
    assert!(with_cx!(w, cx, matches_ai_type_name(&mut cx, biped, 0x11, Some(&mut weight)).await));
    assert_eq!(weight, 2.0);
    // Slot 0 (`+0x212`) holds the weapon (`+0x218`), read from the body with no call.
    w.body32(biped, 0x218, weapon);
    assert!(with_cx!(w, cx, matches_ai_type_name(&mut cx, biped, 0x22, Some(&mut weight)).await));
    assert_eq!(weight, 4.0);
    assert!(!with_cx!(w, cx, matches_ai_type_name(&mut cx, biped, 0x33, Some(&mut weight)).await));
    assert_eq!(weight, 4.0);
    assert!(!with_cx!(w, cx, matches_ai_type_name(&mut cx, NONE, 0x11, None).await));
    assert!(w.probe.calls.is_empty(), "the names and the weapon are read with no call");
}

#[test]
fn the_spatial_relations_band_the_squared_distance() {
    let at = |x: f32| [x, 0.0, 0.0];
    let ahead = [1.0, 0.0, 0.0];
    assert!(SpatialRelation::VeryNear.holds(at(1.0), ahead));
    assert!(!SpatialRelation::Near.holds(at(1.0), ahead) && SpatialRelation::Near.holds(at(2.5), ahead));
    assert!(SpatialRelation::MediumRange.holds(at(5.0), ahead) && !SpatialRelation::MediumRange.holds(at(2.5), ahead));
    assert!(SpatialRelation::Far.holds(at(10.0), ahead) && SpatialRelation::VeryFar.holds(at(10.5), ahead));
    assert!(SpatialRelation::InFrontOf.holds(at(2.0), ahead) && !SpatialRelation::InFrontOf.holds(at(3.0), ahead));
    assert!(SpatialRelation::Behind.holds(at(-2.0), ahead) && !SpatialRelation::Behind.holds(at(2.0), ahead));
    assert!(SpatialRelation::Above.holds([0.0, 0.0, 1.5], ahead) && !SpatialRelation::Above.holds([0.0, 0.0, 1.0], ahead));
    assert!(SpatialRelation::Below.holds([0.0, 0.0, -1.5], ahead) && !SpatialRelation::Below.holds([0.0, 0.0, -1.0], ahead));
    assert!(!SpatialRelation::VeryNear.holds([f32::NAN, 0.0, 0.0], ahead));
}

#[test]
fn open_keys_scale_and_set_keys_must_match() {
    let mut weight = 1.0;
    assert!(exact_key(0, 0xffff, &mut weight) && exact_key(0, 0, &mut weight));
    assert_eq!(weight, 1.0);
    assert!(exact_key(0, 4, &mut weight));
    assert_eq!(weight, 0.8);
    assert!(exact_key(4, 4, &mut weight) && !exact_key(4, 3, &mut weight));
    let mut weight = 1.0;
    assert!(actor_type_key(0, 0xffff, &mut weight));
    assert_eq!(weight, 1.0);
    assert!(actor_type_key(0, 2, &mut weight));
    assert_eq!(weight, 0.6);
    assert!(actor_type_key(3, 2, &mut weight) && !actor_type_key(3, 1, &mut weight) && !actor_type_key(3, 0xffff, &mut weight));
}

/// The pattern: vocalization 1, the subject speaks to the cause, every key open, the types none.
fn pattern(w: &mut World, speaker: i16, relation: i16) {
    let mut b = [0u8; 0x40];
    b[0x2..0x4].copy_from_slice(&1i16.to_le_bytes());
    b[0x8..0xa].copy_from_slice(&speaker.to_le_bytes());
    b[0xc..0xe].copy_from_slice(&1i16.to_le_bytes());
    b[0x2c..0x2e].copy_from_slice(&relation.to_le_bytes());
    w.probe.write_mem(PATTERN, &b);
    w.probe.put32(BLOCK, 2);
    w.probe.put32(BLOCK + 4, VOCALIZATIONS);
    w.probe.put32(VOCALIZATIONS + 0x60 + 0x34, 0.5f32.to_bits());
}

fn event(subject: u32, cause: u32) -> PatternEvent {
    PatternEvent {
        vocalizations: BLOCK,
        subject,
        cause,
        parent: NONE,
        ai: NONE,
        hostility: 0xffff,
        subject_actor_type: 0xffff,
        cause_actor_type: 0xffff,
        damage_type: 0xffff,
    }
}

/// What a speaker search wrote: vocalization 7, found word 9, weight 0.25, and the given player weighting.
fn found(player_weight: f32) -> SpeakerSearch {
    SpeakerSearch { found: 9, vocalization: 7, weight: 0.25, player_weight }
}

#[test]
fn a_player_weighting_of_zero_or_no_speaker_proposes_nothing() {
    assert_eq!(proposal(0x11, 0x22, &found(0.0), 0.8 * 0.8 * 0.5), None, "a player weighting of 0 proposes nothing");
    assert_eq!(proposal(NONE, 0x22, &found(0.75), 0.8 * 0.8 * 0.5), None, "no speaker proposes nothing");
    assert_eq!(proposal(0x11, 0x22, &found(0.75), 0.0), None, "a pattern weight of 0 proposes nothing");
}

/// An actor for `unit`, its player weighting cached as `weighting` when given.
fn speaking_actor(w: &mut World, unit: u32, weighting: Option<f32>) {
    let a = w.ai.actors.alloc(Actor::default()).expect("room");
    w.body32(unit, 0x12c, a.raw());
    if let Some(weighting) = weighting {
        let record = w.ai.actors.get_mut(a).expect("live");
        record.bytes[0x2e0] = 1;
        record.bytes[0x2e4..0x2e8].copy_from_slice(&weighting.to_bits().to_le_bytes());
    }
}

#[test]
fn a_found_speaker_proposes_its_line_weighted_by_the_player_and_the_pattern() {
    // The none types scale the pattern twice by 0.8, then the vocalization's 0.5.
    let pattern_weight = 0.8 * 0.8 * 0.5;
    let expected = Candidate { vocalization: 7, speaker: 0x11, listener: 0x22, found: 9, weight: 0.75 * 0.25 * pattern_weight };
    assert_eq!(proposal(0x11, 0x22, &found(0.75), pattern_weight), Some(expected));
}

#[test]
fn a_subject_with_a_cached_player_weighting_weighs_its_line_with_no_weighting_call() {
    let mut w = World::new();
    let subject = w.object(BIPED, 1);
    speaking_actor(&mut w, subject, Some(0.75));
    assert_eq!(with_cx!(w, cx, player_weighting(&mut cx, subject).await), 0.75);
    assert!(w.probe.calls.is_empty());
}

#[test]
fn an_uncached_player_weighting_asks_the_guest() {
    let mut w = World::new();
    let unit = w.object(BIPED, 1);
    speaking_actor(&mut w, unit, None);
    assert_eq!(with_cx!(w, cx, player_weighting(&mut cx, unit).await), 0.0);
    assert_eq!(w.probe.calls, [0x20e190]);
    let cached = w.object(BIPED, 1);
    speaking_actor(&mut w, cached, Some(1.25));
    w.probe.calls.clear();
    assert_eq!(with_cx!(w, cx, player_weighting(&mut cx, cached).await), 1.25);
    assert!(w.probe.calls.is_empty());
}

#[test]
fn an_appended_candidate_fills_the_element_at_the_count_and_counts_it() {
    let mut w = World::new();
    let (cause, speaker) = (w.object(BIPED, 1), w.object(BIPED, 1));
    w.probe.write_mem(COUNT, &3i16.to_le_bytes());
    // The none types scale the weight twice: 0.8 * 0.8, then the vocalization's 0.5.
    let candidate = proposal(speaker, cause, &found(2.0), 0.8 * 0.8 * 0.5).expect("a candidate");
    with_cx!(w, cx, candidate.append(&mut cx, OUT, COUNT));
    assert!(w.probe.calls.is_empty());
    let at = OUT + 3 * 0x14;
    assert_eq!(w.probe.get32(at) & 0xffff, 7);
    assert_eq!((w.probe.get32(at + 4), w.probe.get32(at + 8), w.probe.get32(at + 0xc)), (speaker, cause, 9));
    assert_eq!(f32::from_bits(w.probe.get32(at + 0x10)), 2.0 * 0.25 * (0.8 * 0.8 * 0.5));
    assert_eq!(w.probe.get32(COUNT) & 0xffff, 4);
}

#[test]
fn a_pattern_past_the_vocalizations_or_unmatched_proposes_nothing() {
    let mut w = World::new();
    let (subject, cause) = (w.object(BIPED, 1), w.object(BIPED, 1));
    pattern(&mut w, 6, 0);
    w.probe.put32(BLOCK, 1);
    assert_eq!(with_cx!(w, cx, pattern_candidate(&mut cx, PATTERN, &event(subject, cause)).await), None);
    pattern(&mut w, 6, 0);
    // The pattern wants hostility 3; the event names 4.
    w.probe.write_mem(PATTERN + 0x14, &3u16.to_le_bytes());
    let mut e = event(subject, cause);
    e.hostility = 4;
    assert_eq!(with_cx!(w, cx, pattern_candidate(&mut cx, PATTERN, &e).await), None);
    // The target speaker type finds no one: no search is called.
    pattern(&mut w, 3, 0);
    assert_eq!(with_cx!(w, cx, pattern_candidate(&mut cx, PATTERN, &event(subject, cause)).await), None);
    assert!(w.probe.calls.is_empty());
}

#[test]
fn a_spatial_relation_reads_both_positions_and_scales_by_one_and_a_half() {
    let mut w = World::new();
    let (subject, cause) = (w.object(BIPED, 1), w.object(BIPED, 1));
    pattern(&mut w, 10, 1);
    // Both bodies hold the same position, so the cause is very near the subject; the origin is read from the bodies
    // (no parent), not called out to the guest.
    for object in [subject, cause] {
        for (i, v) in [12.5f32, -3.0, 40.0].into_iter().enumerate() {
            w.body32(object, 0x64 + 4 * i, v.to_bits());
        }
    }
    let weight = with_cx!(w, cx, {
        let at = Pattern::read(&mut cx, PATTERN);
        pattern_weight(&mut cx, &at, &event(subject, cause), VOCALIZATIONS + 0x60).await
    });
    assert!(w.probe.calls.is_empty(), "the positions are read from the bodies: {:x?}", w.probe.calls);
    assert_eq!(weight, Some(0.8 * 0.8 * 1.5 * 0.5));
    // A relation word past the table fails after the positions are read, as retail's does.
    w.probe.calls.clear();
    w.probe.write_mem(PATTERN + 0x2c, &10i16.to_le_bytes());
    let weight = with_cx!(w, cx, {
        let at = Pattern::read(&mut cx, PATTERN);
        pattern_weight(&mut cx, &at, &event(subject, cause), VOCALIZATIONS + 0x60).await
    });
    assert_eq!(weight, None);
    assert!(w.probe.calls.is_empty(), "both positions are still read from the bodies: {:x?}", w.probe.calls);
}

/// The one guest call the island still makes sets exactly the registers its function reads (the
/// live-in table less its documented saves), given a value other than zero here; none is set to
/// imitate a caller.
#[test]
fn the_guest_call_sets_exactly_the_registers_its_function_reads() {
    use guest_layout::entry::live_in::{EAX, LiveIn, missing};
    let mut w = World::new();
    with_cx!(w, cx, {
        x::ai::dialogue_player_weighting(&mut cx, 0x11).await;
    });
    assert_eq!(w.probe.sets, [(0x20e190, EAX)]);
    for &(addr, set) in &w.probe.sets {
        assert_eq!(missing(addr, set), LiveIn::default(), "{addr:#x} reads a register its call leaves unset");
    }
}
