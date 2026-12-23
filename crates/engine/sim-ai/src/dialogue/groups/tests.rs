//! The group searches over objects, actors, joints and clumps a test store holds, with the guest's
//! tables (the tag index, unit definitions, behaviour descriptors, kind rows) in a probe host that
//! answers the guest calls. The members a search walks are checked through its walk's steps; the
//! searches end to end are run with a pattern no member can say, so they keep no one.

use std::collections::BTreeMap;

use sim_objects::ObjectRecord;
use sim_world::Handle;

use super::super::{BIPED, TAG_INDEX, VEHICLE};
use super::super::selection::Heard;
use super::*;
use crate::entry::{Args, Ret};
use crate::records::{Actor, Clump, Joint};
use crate::seats::{Seat, is_seated_kind, seat_occupant, unit_seats};
use crate::store::Ai;
use crate::dialogue::test_support::{with_engine_mode, GuestBytes};
use crate::x::{Host, HostFuture, Stores};

/// The tag index and the unit definitions, `0x400` bytes a tag slot.
const TAGS: u32 = 0x0060_0000;
const DEFS: u32 = 0x0061_0000;
/// The behaviour descriptors, `0x40` bytes a behaviour.
const DESCRIPTORS: u32 = 0x0062_0000;
/// The kind rows, `0x10` bytes a kind.
const ROWS: u32 = 0x0063_0000;
/// `[0x471088]`: the kind rows' pointers.
const KIND_ROWS: u32 = 0x0047_1088;
/// A pattern and vocalizations block no unit can say: the pattern's vocalization 0 is past the
/// empty block.
const PATTERN: u32 = 0x0064_0000;
const VOCALIZATIONS: u32 = 0x0064_1000;

#[derive(Default)]
struct Probe {
    calls: Vec<u32>,
    mem: BTreeMap<u32, u8>,
    answers: BTreeMap<u32, u32>,
}

impl GuestBytes for Probe {
    fn bytes(&mut self) -> &mut BTreeMap<u32, u8> {
        &mut self.mem
    }
}

impl Host for Probe {
    fn callout<'a>(&'a mut self, addr: u32, _args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push(addr);
        let eax = self.answers.get(&addr).copied().unwrap_or(NONE);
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

    /// A live object of `kind` whose definition is tag slot `tag` with `seats` seats: no parent,
    /// no children, no siblings, no seat, no actor, team 0.
    fn object(&mut self, kind: u8, tag: u32, seats: u32) -> u32 {
        let mut body = vec![0u8; 0x400];
        body[0..4].copy_from_slice(&tag.to_le_bytes());
        body[0xc..0x10].copy_from_slice(&NONE.to_le_bytes());
        body[0x10..0x14].copy_from_slice(&NONE.to_le_bytes());
        body[0x14..0x18].copy_from_slice(&NONE.to_le_bytes());
        body[0xaa] = kind;
        body[0x12c..0x130].copy_from_slice(&NONE.to_le_bytes());
        body[0x1fc..0x1fe].copy_from_slice(&(-1i16).to_le_bytes());
        let def = DEFS + tag * 0x400;
        self.probe.put32(TAGS + tag * 16 + 8, def);
        self.probe.put32(def + 0x1c8, seats);
        let record = ObjectRecord { kind, body_size: 0x400, body, ..ObjectRecord::default() };
        self.objects.alloc(record).expect("room").raw()
    }

    fn body32(&mut self, object: u32, at: usize, v: u32) {
        self.objects.get_mut(Handle::from_raw(object)).expect("live").body[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn body16(&mut self, object: u32, at: usize, v: u16) {
        self.objects.get_mut(Handle::from_raw(object)).expect("live").body[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn body8(&mut self, object: u32, at: usize, v: u8) {
        self.objects.get_mut(Handle::from_raw(object)).expect("live").body[at] = v;
    }

    /// `child` hung under `parent` as its last child; `listed` sets the flag `c8a40` asks of it.
    fn attach(&mut self, parent: u32, child: u32, listed: bool) {
        self.body32(child, 0x14, parent);
        self.body32(child, 0x4, if listed { 1 << 26 } else { 0 });
        let first = l2_body32(self, parent, 0x10);
        if first == NONE {
            self.body32(parent, 0x10, child);
            return;
        }
        let mut at = first;
        while l2_body32(self, at, 0xc) != NONE {
            at = l2_body32(self, at, 0xc);
        }
        self.body32(at, 0xc, child);
    }

    /// `unit` seated in seat 0 of `vehicle`.
    fn seat(&mut self, unit: u32, vehicle: u32) {
        self.body32(unit, 0x14, vehicle);
        self.body16(unit, 0x1fc, 0);
    }

    /// An actor of `kind` driving `unit` (none for none), in no clump.
    fn actor(&mut self, unit: u32, kind: i16) -> u32 {
        let h = self.ai.actors.alloc(Actor::default()).expect("room");
        let a = self.ai.actors.get_mut(h).expect("live");
        a.set_o4(kind);
        a.set_unit(unit);
        a.set_clump(NONE);
        a.set_next_in_clump(NONE);
        a.set_stack_top(-1);
        if unit != NONE {
            self.body32(unit, 0x12c, h.raw());
        }
        h.raw()
    }

    /// Pushes a layer running behaviour `id` with joint `joint` on `actor`'s stack.
    fn layer(&mut self, actor: u32, id: i16, joint: u32) {
        let a = self.ai.actors.get_mut(Handle::from_raw(actor)).expect("live");
        let top = a.stack_top() + 1;
        a.set_stack_top(top);
        let layer = a.layer_mut(top);
        layer[0..2].copy_from_slice(&id.to_le_bytes());
        layer[0x10..0x14].copy_from_slice(&joint.to_le_bytes());
    }

    /// Behaviour `id`'s descriptor: its type word and its joint byte.
    fn behaviour(&mut self, id: i16, kind: u16, joint: bool) {
        let at = DESCRIPTORS + id as u32 * 0x40;
        self.probe.put32(BEHAVIOURS + id as u32 * 4, at);
        self.probe.put16(at + 2, kind);
        self.probe.write_mem(at + 0x3c, &[u8::from(joint)]);
    }

    /// A joint whose member entries are `members`, `(actor, state)` from slot 0, the rest free.
    fn joint(&mut self, members: &[(u32, u16)]) -> u32 {
        let mut j = Joint::default();
        for slot in 0..10 {
            let (actor, state) = members.get(slot).copied().unwrap_or((NONE, 1));
            j.bytes[slot * 12 + 4..slot * 12 + 8].copy_from_slice(&actor.to_le_bytes());
            j.bytes[slot * 12 + 8..slot * 12 + 10].copy_from_slice(&state.to_le_bytes());
        }
        self.ai.joints.alloc(j).expect("room").raw()
    }

    /// A clump of `actors` in order, each actor's clump set to it.
    fn clump(&mut self, actors: &[u32]) -> u32 {
        let h = self.ai.clumps.alloc(Clump::default()).expect("room");
        self.ai.clumps.get_mut(h).expect("live").set_first_actor(actors.first().copied().unwrap_or(NONE));
        for (i, &a) in actors.iter().enumerate() {
            let record = self.ai.actors.get_mut(Handle::from_raw(a)).expect("live");
            record.set_clump(h.raw());
            record.set_next_in_clump(actors.get(i + 1).copied().unwrap_or(NONE));
        }
        h.raw()
    }

    /// Kind `kind`'s row names `led` as the kind it leads.
    fn leads(&mut self, kind: i16, led: i16) {
        let row = ROWS + kind as u32 * 0x10;
        self.probe.put32(KIND_ROWS + kind as u32 * 4, row);
        self.probe.put16(row + 6, led as u16);
    }
}

fn l2_body32(w: &World, object: u32, at: usize) -> u32 {
    let body = &w.objects.get(Handle::from_raw(object)).expect("live").body;
    u32::from_le_bytes([body[at], body[at + 1], body[at + 2], body[at + 3]])
}

/// Runs `$body` with a context over the world; engine mode 0, where two teams are enemies when
/// they differ.
macro_rules! with_cx {
    ($w:expr, $cx:ident, $body:expr) => {
        with_engine_mode!($w, 0, $cx, $body)
    };
}

fn heard(vocalization: u16, found: u32, weight: f32, player_weight: f32) -> Heard {
    Heard { vocalization, found, weight, player_weight }
}

fn search() -> SpeakerSearch {
    SpeakerSearch { found: 0x11, vocalization: 0xabcd_0007, weight: 9.0, player_weight: 9.0 }
}

#[test]
fn a_search_that_keeps_no_one_answers_none_and_leaves_the_high_word() {
    let mut s = search();
    assert_eq!(Best::new().answer(&mut s), NONE);
    assert_eq!(s, SpeakerSearch { found: NONE, vocalization: 0xabcd_ffff, weight: 0.0, player_weight: 0.0 });
}

#[test]
fn the_group_score_is_the_player_weighting_times_the_weight_and_the_first_of_equals_stays() {
    let mut best = Best::new();
    let a = heard(3, 0x30, 0.5, 2.0);
    assert_eq!(a.score(), 1.0);
    best.offer(0x100, a, a.score());
    let b = heard(4, 0x40, 0.25, 4.0);
    best.offer(0x200, b, b.score());
    assert_eq!(best.unit, 0x100, "an equal score does not replace the kept one");
    let c = heard(5, 0x50, 1.0, 1.5);
    best.offer(0x300, c, c.score());
    let mut s = search();
    assert_eq!(best.answer(&mut s), 0x300);
    assert_eq!(s, SpeakerSearch { found: 0x50, vocalization: 0xabcd_0005, weight: 1.0, player_weight: 1.5 });
}

#[test]
fn a_zero_or_nan_score_is_never_kept() {
    let mut best = Best::new();
    let zero = heard(1, 1, 0.5, 0.0);
    best.offer(0x100, zero, zero.score());
    let nan = heard(1, 1, f32::NAN, 1.0);
    best.offer(0x200, nan, nan.score());
    assert_eq!(best, Best::new());
}

#[test]
fn the_seats_are_the_units_own_then_its_listed_childrens_depth_first() {
    let mut w = World::new();
    let vehicle = w.object(VEHICLE, 1, 2);
    let turret = w.object(VEHICLE, 2, 1);
    let gunner = w.object(BIPED, 3, 1);
    let loose = w.object(VEHICLE, 4, 3);
    let crate_ = w.object(5, 5, 3);
    let rider = w.object(BIPED, 6, 1);
    w.attach(vehicle, turret, true);
    w.attach(turret, gunner, true);
    w.attach(vehicle, loose, false);
    w.attach(vehicle, crate_, true);
    w.attach(vehicle, rider, true);
    let seats = with_cx!(w, cx, unit_seats(&mut cx, vehicle));
    let got: Vec<(u32, u16)> = seats.iter().map(|s| (s.unit, s.seat)).collect();
    assert_eq!(got, [(vehicle, 0), (vehicle, 1), (turret, 0), (gunner, 0), (rider, 0)]);
}

#[test]
fn a_dead_unit_lists_no_seats_but_its_children_still_do() {
    let mut w = World::new();
    let vehicle = w.object(VEHICLE, 1, 2);
    let turret = w.object(VEHICLE, 2, 1);
    w.attach(vehicle, turret, true);
    w.body8(vehicle, 0x10a, 1 << 2);
    let seats = with_cx!(w, cx, unit_seats(&mut cx, vehicle));
    assert_eq!(seats, [Seat { unit: turret, seat: 0 }]);
}

#[test]
fn the_seat_list_stops_at_sixty_four() {
    let mut w = World::new();
    let vehicle = w.object(VEHICLE, 1, 70);
    let turret = w.object(VEHICLE, 2, 1);
    w.attach(vehicle, turret, true);
    let seats = with_cx!(w, cx, unit_seats(&mut cx, vehicle));
    assert_eq!(seats.len(), 64);
    assert!(seats.iter().all(|s| s.unit == vehicle));
    assert_eq!(seats[63].seat, 63);
}

#[test]
fn a_kind_counts_by_its_low_five_bits_as_shl_takes_them() {
    assert!(is_seated_kind(BIPED));
    assert!(is_seated_kind(VEHICLE));
    assert!(!is_seated_kind(2));
    assert!(is_seated_kind(32), "1 << 32 is 1 << 0 to `shl`");
    assert!(!is_seated_kind(0xff));
}

#[test]
fn an_occupant_speaks_unless_subject_cause_enemy_or_actorless() {
    let mut w = World::new();
    let subject = w.object(BIPED, 1, 1);
    let cause = w.object(BIPED, 1, 1);
    let friend = w.object(BIPED, 1, 1);
    let enemy = w.object(BIPED, 1, 1);
    let empty = w.object(BIPED, 1, 1);
    w.actor(friend, 0);
    w.actor(enemy, 0);
    w.body16(enemy, 0x138, 3);
    let line = Line { cause, vocalizations: VOCALIZATIONS, pattern: PATTERN, subject, parent: NONE };
    for (occupant, speaks) in [(subject, false), (cause, false), (NONE, false), (enemy, false), (empty, false), (friend, true)] {
        assert_eq!(with_cx!(w, cx, may_speak_in_vehicle(&mut cx, &line, occupant).await), speaks, "{occupant:#x}");
    }
    // Team -1 is an enemy of every team (`1df560`).
    w.body16(friend, 0x138, 0xffff);
    assert!(!with_cx!(w, cx, may_speak_in_vehicle(&mut cx, &line, friend).await));
}

/// `unit` hung under `vehicle` (unlisted) in seat `seat`.
fn sit(w: &mut World, unit: u32, vehicle: u32, seat: u16) {
    w.attach(vehicle, unit, false);
    w.body16(unit, 0x1fc, seat);
}

#[test]
fn the_occupant_is_the_first_child_that_is_a_unit_in_the_seat() {
    let mut w = World::new();
    let vehicle = w.object(VEHICLE, 1, 3);
    let turret = w.object(VEHICLE, 2, 1);
    w.attach(vehicle, turret, true);
    let crate_ = w.object(5, 5, 0);
    sit(&mut w, crate_, vehicle, 1);
    let gunner = w.object(BIPED, 3, 1);
    sit(&mut w, gunner, vehicle, 1);
    let driver = w.object(BIPED, 3, 1);
    sit(&mut w, driver, vehicle, 0);
    let late = w.object(BIPED, 3, 1);
    sit(&mut w, late, vehicle, 0);
    let occupants = with_cx!(w, cx, (0..4).map(|seat| seat_occupant(&cx, vehicle, seat)).collect::<Vec<_>>());
    // Seat 1: the crate before the gunner is no unit; seat 0: the first of two; seat 2 and 3: none.
    assert_eq!(occupants, [driver, gunner, NONE, NONE]);
    // The turret's seat word is -1, and its own seat is its own child's to fill.
    assert_eq!(with_cx!(w, cx, seat_occupant(&cx, vehicle, 0xffff)), turret);
    assert_eq!(with_cx!(w, cx, seat_occupant(&cx, turret, 0)), NONE, "no children");
    assert!(w.probe.calls.is_empty(), "no guest call");
}

#[test]
fn the_occupant_needs_neither_life_nor_the_listed_flag_and_a_kind_counts_mod_32() {
    let mut w = World::new();
    let vehicle = w.object(VEHICLE, 1, 2);
    let dead = w.object(BIPED, 3, 1);
    sit(&mut w, dead, vehicle, 0);
    w.body8(dead, 0x10a, 1 << 2);
    let wrapped = w.object(BIPED, 3, 1);
    sit(&mut w, wrapped, vehicle, 1);
    w.body8(wrapped, 0xaa, 33);
    assert_eq!(with_cx!(w, cx, seat_occupant(&cx, vehicle, 0)), dead);
    assert_eq!(with_cx!(w, cx, seat_occupant(&cx, vehicle, 1)), wrapped, "1 << 33 is 1 << 1 to `shl`");
    w.body8(wrapped, 0xaa, 2);
    assert_eq!(with_cx!(w, cx, seat_occupant(&cx, vehicle, 1)), NONE, "a weapon is no unit");
}

#[test]
fn a_vehicle_search_asks_the_occupant_of_each_seat_of_the_outermost_vehicle() {
    let mut w = World::new();
    let outer = w.object(VEHICLE, 1, 2);
    let inner = w.object(VEHICLE, 2, 1);
    w.attach(outer, inner, true);
    let subject = w.object(BIPED, 3, 1);
    sit(&mut w, subject, inner, 0);
    let friend = w.object(BIPED, 3, 1);
    sit(&mut w, friend, outer, 1);
    w.actor(friend, 0);
    let listed = with_cx!(w, cx, unit_seats(&mut cx, outer).iter().map(|s| seat_occupant(&cx, s.unit, s.seat)).collect::<Vec<_>>());
    assert_eq!(listed, [NONE, friend, subject], "the outer vehicle's two seats, then the inner one's");
    let mut s = search();
    let speaker = with_cx!(w, cx, dialogue_find_speaker_vehicle(&mut cx, VOCALIZATIONS, PATTERN, subject, NONE, NONE, &mut s).await);
    assert!(w.probe.calls.is_empty(), "the seats and their occupants are Rust's: {:x?}", w.probe.calls);
    assert_eq!(speaker, NONE, "the friend can say nothing of the pattern");
    assert_eq!(s, SpeakerSearch { found: NONE, vocalization: 0xabcd_ffff, weight: 0.0, player_weight: 0.0 });
}

#[test]
fn a_subject_with_no_parent_no_seat_or_a_parent_not_a_vehicle_asks_no_seat() {
    let mut w = World::new();
    let vehicle = w.object(VEHICLE, 1, 2);
    let scenery = w.object(6, 2, 0);
    let on_foot = w.object(BIPED, 3, 1);
    let unseated = w.object(BIPED, 3, 1);
    w.body32(unseated, 0x14, vehicle);
    let on_scenery = w.object(BIPED, 3, 1);
    w.seat(on_scenery, scenery);
    for subject in [on_foot, unseated, on_scenery] {
        let mut s = search();
        let speaker = with_cx!(w, cx, dialogue_find_speaker_vehicle(&mut cx, VOCALIZATIONS, PATTERN, subject, NONE, NONE, &mut s).await);
        assert_eq!(speaker, NONE);
        assert_eq!(s.vocalization, 0xabcd_ffff);
    }
    assert!(w.probe.calls.is_empty());
}

#[test]
fn the_joint_is_the_topmost_layers_whose_behaviour_runs_one() {
    let mut w = World::new();
    let subject = w.object(BIPED, 1, 1);
    let actor = w.actor(subject, 0);
    // From the bottom: an action that runs a joint, a selector that does not, a type-3 behaviour
    // with the joint byte set, and no behaviour.
    w.behaviour(1, 2, true);
    w.behaviour(2, 1, false);
    w.behaviour(3, 3, true);
    w.layer(actor, 1, 0x1111);
    w.layer(actor, 2, 0x2222);
    w.layer(actor, 3, 0x3333);
    w.layer(actor, -1, 0x4444);
    assert_eq!(with_cx!(w, cx, subject_joint(&mut cx, subject)), Some(0x1111));
    // A selector with its joint byte above it wins.
    w.behaviour(4, 1, true);
    w.layer(actor, 4, 0x5555);
    assert_eq!(with_cx!(w, cx, subject_joint(&mut cx, subject)), Some(0x5555));
}

#[test]
fn no_subject_no_actor_or_no_joint_layer_is_no_joint() {
    let mut w = World::new();
    let actorless = w.object(BIPED, 1, 1);
    let idle = w.object(BIPED, 1, 1);
    w.actor(idle, 0);
    assert_eq!(with_cx!(w, cx, subject_joint(&mut cx, NONE)), None);
    assert_eq!(with_cx!(w, cx, subject_joint(&mut cx, actorless)), None);
    assert_eq!(with_cx!(w, cx, subject_joint(&mut cx, idle)), None, "an empty stack");
}

#[test]
fn a_joint_member_speaks_when_joined_has_a_unit_and_is_not_the_subjects_actor() {
    let mut w = World::new();
    let subject = w.object(BIPED, 1, 1);
    let own = w.actor(subject, 0);
    let unit = w.object(BIPED, 1, 1);
    let member = w.actor(unit, 0);
    let waiting_unit = w.object(BIPED, 1, 1);
    let waiting = w.actor(waiting_unit, 0);
    let unitless = w.actor(NONE, 0);
    let joint = w.joint(&[(NONE, 3), (waiting, 1), (own, 3), (unitless, 3), (member, 3)]);
    let units: Vec<Option<u32>> =
        with_cx!(w, cx, (0..10).map(|slot| joint_member_unit(&mut cx, joint, slot, subject, false)).collect());
    assert_eq!(units, [None, None, None, None, Some(unit), None, None, None, None, None]);
}

#[test]
fn with_leader_only_the_kinds_the_subjects_kind_leads_speak() {
    let mut w = World::new();
    let subject = w.object(BIPED, 1, 1);
    w.actor(subject, 2);
    let led_unit = w.object(BIPED, 1, 1);
    let led = w.actor(led_unit, 5);
    let other_unit = w.object(BIPED, 1, 1);
    let other = w.actor(other_unit, 6);
    w.leads(2, 5);
    let joint = w.joint(&[(other, 3), (led, 3)]);
    let leader: Vec<Option<u32>> =
        with_cx!(w, cx, (0..2).map(|slot| joint_member_unit(&mut cx, joint, slot, subject, true)).collect());
    assert_eq!(leader, [None, Some(led_unit)]);
    let anyone: Vec<Option<u32>> =
        with_cx!(w, cx, (0..2).map(|slot| joint_member_unit(&mut cx, joint, slot, subject, false)).collect());
    assert_eq!(anyone, [Some(other_unit), Some(led_unit)]);
}

#[test]
fn a_joint_search_keeps_no_one_when_no_member_says_the_line() {
    let mut w = World::new();
    let subject = w.object(BIPED, 1, 1);
    let actor = w.actor(subject, 0);
    let unit = w.object(BIPED, 1, 1);
    let member = w.actor(unit, 0);
    let joint = w.joint(&[(member, 3)]);
    w.behaviour(1, 2, true);
    w.layer(actor, 1, joint);
    let mut s = search();
    let speaker =
        with_cx!(w, cx, dialogue_find_speaker_joint(&mut cx, subject, VOCALIZATIONS, PATTERN, NONE, NONE, false, &mut s).await);
    assert_eq!(speaker, NONE);
    assert_eq!(s, SpeakerSearch { found: NONE, vocalization: 0xabcd_ffff, weight: 0.0, player_weight: 0.0 });
    assert!(w.probe.calls.is_empty(), "the joint search makes no guest call of its own");
}

#[test]
fn the_clump_is_the_subject_actors_and_its_search_walks_it_in_order() {
    let mut w = World::new();
    let subject = w.object(BIPED, 1, 1);
    let own = w.actor(subject, 0);
    let unit = w.object(BIPED, 1, 1);
    let member = w.actor(unit, 0);
    let unitless = w.actor(NONE, 0);
    let clump = w.clump(&[member, unitless, own]);
    assert_eq!(with_cx!(w, cx, subject_clump(&cx, subject)), Some(clump));
    assert_eq!(with_cx!(w, cx, subject_clump(&cx, NONE)), None);
    let alone = w.object(BIPED, 1, 1);
    w.actor(alone, 0);
    assert_eq!(with_cx!(w, cx, subject_clump(&cx, alone)), None, "an actor in no clump");
    let mut s = search();
    let speaker = with_cx!(w, cx, dialogue_find_speaker_clump(&mut cx, VOCALIZATIONS, PATTERN, subject, NONE, NONE, &mut s).await);
    assert_eq!(speaker, NONE);
    assert_eq!(s.found, NONE);
    assert!(w.probe.calls.is_empty());
}

#[test]
fn in_a_campaign_the_occupants_team_row_of_the_pair_table_allies_it_with_the_subjects() {
    let mut w = World::new();
    let subject = w.object(BIPED, 1, 1);
    let gunner = w.object(BIPED, 1, 1);
    w.actor(gunner, 0);
    w.body16(gunner, 0x138, 1);
    let line = Line { cause: NONE, vocalizations: VOCALIZATIONS, pattern: PATTERN, subject, parent: NONE };
    // Bit 16 = 1 * 16 + 0: the gunner's team 1 row, the subject's team 0 column: allied, so it may speak.
    assert!(with_engine_mode!(w, 1, pairs: [16], cx, may_speak_in_vehicle(&mut cx, &line, gunner).await));
    // Bit 1 = 0 * 16 + 1: only the subject's row names the gunner's team; `1df560` reads the occupant's row, so an enemy.
    assert!(!with_engine_mode!(w, 1, pairs: [1], cx, may_speak_in_vehicle(&mut cx, &line, gunner).await));
    assert!(!with_engine_mode!(w, 1, cx, may_speak_in_vehicle(&mut cx, &line, gunner).await));
}
