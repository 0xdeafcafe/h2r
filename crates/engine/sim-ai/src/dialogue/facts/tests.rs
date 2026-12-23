//! The facts over actors, squads, objects and the guest's tables a probe host holds.

use std::collections::BTreeMap;

use sim_objects::ObjectRecord;
use sim_world::Handle;

use super::*;
use crate::entry::{Args, Ret};
use crate::records::{Actor, Squad, Vocalisation};
use crate::store::Ai;
use crate::tags::StyleTag;
use crate::dialogue::test_support::{with_engine_mode as with_cx, GuestBytes};
use crate::x::{Host, HostFuture, Stores};

/// The tag index and the dialogue definition.
const TAGS: u32 = 0x0060_0000;
const DEFINITION: u32 = 0x0061_0000;
const VOCALIZATIONS: u32 = 0x0061_1000;
/// The globals tag, its AI block and its one element.
const GLOBAL_TAG: u32 = 0x0062_0000;
const AI_BLOCK: u32 = 0x0062_1000;
/// The dialogue's tag handle: the slot 7.
const DIALOGUE: u32 = 0xe1a0_0007;
/// The kind rows, the scenario and its squads.
const ROWS: u32 = 0x0065_0000;
const SCENARIO_BLOCK: u32 = 0x0066_0000;
const SCENARIO_DATA: u32 = 0x0066_1000;
const STYLE: u32 = 0x0000_000a;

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
        let eax = self.answers.get(&addr).copied().unwrap_or(0);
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
        let mut ai = Ai::new();
        // An empty queue has no first vocalisation.
        for queue in 0..2 {
            ai.dialogue.set_head(queue, NONE);
        }
        World::from_parts(ai, Probe::default())
    }

    fn actor(&mut self, kind: i16) -> u32 {
        let h = self.ai.actors.alloc(Actor::default()).expect("room");
        self.ai.actors.get_mut(h).expect("live").set_o4(kind);
        h.raw()
    }

    /// A unit with team `team`.
    fn unit(&mut self, team: u16) -> u32 {
        let mut body = vec![0u8; 0x400];
        body[0x138..0x13a].copy_from_slice(&team.to_le_bytes());
        let record = ObjectRecord { kind: 0, body_size: 0x400, body, ..ObjectRecord::default() };
        self.objects.alloc(record).expect("room").raw()
    }

    /// The AI dialogue's tables: the globals tag, its AI block naming the dialogue tag, the tag
    /// index and the definition with its vocalizations block, and `delays` its vocalizations'
    /// delays.
    fn dialogue(&mut self, delays: &[f32]) {
        let p = &mut self.probe;
        p.put32(GLOBALS, GLOBAL_TAG);
        p.put32(GLOBAL_TAG + 0xc8, 1);
        p.put32(GLOBAL_TAG + 0xcc, AI_BLOCK);
        p.put32(AI_BLOCK + 0x64, DIALOGUE);
        p.put32(super::super::TAG_INDEX, TAGS);
        p.put32(TAGS + (DIALOGUE & 0xffff) * 16 + 8, DEFINITION);
        p.put32(DEFINITION + 4, VOCALIZATIONS);
        for (i, d) in delays.iter().enumerate() {
            p.putf(VOCALIZATIONS + i as u32 * 0x60 + 0x24, *d);
        }
    }

    /// A vocalisation of `unit`, queued for the game tick `time`.
    fn vocalisation(&mut self, unit: u32, time: i32) -> u32 {
        let h = self.ai.vocalisations.alloc(Vocalisation::default()).expect("room");
        let v = self.ai.vocalisations.get_mut(h).expect("live");
        v.set_speaker(unit);
        v.set_scheduled_tick(time);
        v.set_next(NONE);
        h.raw()
    }

    /// Queue `queue` holds `list`, in that order.
    fn queue(&mut self, queue: usize, list: &[u32]) {
        for pair in list.windows(2) {
            self.ai.vocalisations.get_mut(Handle::from_raw(pair[0])).expect("live").set_next(pair[1]);
        }
        self.ai.dialogue.set_head(queue, list.first().copied().unwrap_or(NONE));
    }
}


#[test]
fn an_actor_leads_the_kinds_its_kind_row_names() {
    let mut w = World::new();
    let (a, b, c, none) = (w.actor(3), w.actor(5), w.actor(3), w.actor(-1));
    // The kind 3's row names the kind 5; the kind 5's names none (-1).
    w.probe.put32(KIND_ROWS + 3 * 4, ROWS);
    w.probe.put32(KIND_ROWS + 5 * 4, ROWS + 8);
    w.probe.put16(ROWS + 6, 5);
    w.probe.put16(ROWS + 8 + 6, 0xffff);
    assert!(with_cx!(w, 1, cx, actor_is_leader(&mut cx, a, b)));
    assert!(!with_cx!(w, 1, cx, actor_is_leader(&mut cx, a, c)), "the actor's own kind is not the row's");
    assert!(!with_cx!(w, 1, cx, actor_is_leader(&mut cx, a, none)));
    // The word is compared whole, so the none of a row meets the none of a kind.
    assert!(with_cx!(w, 1, cx, actor_is_leader(&mut cx, b, none)));
    assert!(!with_cx!(w, 1, cx, actor_is_leader(&mut cx, b, a)));
}

#[test]
fn a_kind_past_the_table_reads_the_guest_beyond_it() {
    let mut w = World::new();
    let (a, b) = (w.actor(12), w.actor(9));
    w.probe.put32(KIND_ROWS + 12 * 4, ROWS);
    w.probe.put16(ROWS + 6, 9);
    assert!(with_cx!(w, 1, cx, actor_is_leader(&mut cx, a, b)));
}

#[test]
fn an_attitude_is_the_word_of_the_squads_style_or_zero() {
    let mut w = World::new();
    let style = StyleTag { word_24: 0xfffe, ..StyleTag::default() };
    w.tags = std::mem::take(&mut w.tags).with_styles(vec![STYLE], vec![0], vec![(STYLE, style)]);
    let squad = w.ai.squads.alloc(Squad::default()).expect("room");
    w.ai.squads.get_mut(squad).expect("live").set_scenario_squad(0);
    let (with, without) = (w.actor(0), w.actor(0));
    for (actor, squad) in [(with, squad.raw()), (without, NONE)] {
        let h = Handle::from_raw(actor);
        w.ai.actors.get_mut(h).expect("live").set_command_script(NONE);
        w.ai.actors.get_mut(h).expect("live").set_squad(squad);
    }
    assert_eq!(with_cx!(w, 1, cx, actor_get_attitude(&mut cx, with)), -2, "the word is signed");
    assert_eq!(with_cx!(w, 1, cx, actor_get_attitude(&mut cx, without)), 0, "an actor with no style");
}

#[test]
fn a_squads_orders_are_its_scenario_entry() {
    let mut w = World::new();
    w.probe.put32(SCENARIO, SCENARIO_BLOCK);
    w.probe.put32(SCENARIO_BLOCK + 0x244, SCENARIO_DATA);
    let (some, none) = (w.ai.squads.alloc(Squad::default()).expect("room"), w.ai.squads.alloc(Squad::default()).expect("room"));
    w.ai.squads.get_mut(some).expect("live").set_scenario_squad(3);
    w.ai.squads.get_mut(none).expect("live").set_scenario_squad(-1);
    assert_eq!(with_cx!(w, 1, cx, squad_get_orders(&mut cx, some.raw())), SCENARIO_DATA + 3 * 0x7c);
    assert_eq!(with_cx!(w, 1, cx, squad_get_orders(&mut cx, none.raw())), 0);
    assert!(w.probe.calls.is_empty(), "no guest call");
}

/// The tick is 100 at 30 a second; a vocalization's delay of `d` seconds is `30 d` ticks.
#[test]
fn a_queue_weighs_by_the_last_entry_due_before_the_deadline() {
    let mut w = World::new();
    let (u, v) = (w.unit(1), w.unit(1));
    w.dialogue(&[2.0, 1.0, 0.5]);
    // Team 1 is the first queue. Vocalisations at 120 (u), 150 (v) and 200 (u), in order.
    let (a, b, c) = (w.vocalisation(u, 120), w.vocalisation(v, 150), w.vocalisation(u, 200));
    w.queue(0, &[a, b, c]);
    // Two seconds: the deadline is 160, so the one at 150 (v's) is the last due.
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, u, 0).await), OPEN_WEIGHT);
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, v, 0).await), QUEUED_WEIGHT);
    // One second: the deadline is 130, so the one at 120 (u's).
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, u, 1).await), QUEUED_WEIGHT);
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, v, 1).await), OPEN_WEIGHT);
    // Half a second: the deadline is 115, and nothing is due.
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, u, 2).await), OPEN_WEIGHT);
    assert!(w.probe.calls.is_empty(), "no guest call in the campaign");
}

#[test]
fn the_vocalization_index_is_a_signed_word_and_the_deadline_is_rounded_to_nearest() {
    let mut w = World::new();
    let u = w.unit(1);
    w.dialogue(&[]);
    // The index 0xffff (the word -1) reads the element before the block's first; 0.5 seconds at
    // 30 a second is 15 ticks, but 0.05 is 1.5, which rounds to the even 2.
    w.probe.putf(VOCALIZATIONS - 0x60 + 0x24, 0.05);
    let due = w.vocalisation(u, 102);
    w.queue(0, &[due]);
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, u, 0xffff).await), QUEUED_WEIGHT, "102 is due by 100 + 2");
    w.ai.vocalisations.get_mut(Handle::from_raw(due)).expect("live").set_scheduled_tick(103);
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, u, 0xffff).await), OPEN_WEIGHT);
}

#[test]
fn a_tick_before_the_deadline_is_signed() {
    let mut w = World::new();
    let (u, other) = (w.unit(1), w.unit(1));
    w.dialogue(&[1.0]);
    // A tick of -1 (as a signed word) is long past; 0x8000_0000 is the most negative.
    let (past, far) = (w.vocalisation(u, -1), w.vocalisation(u, i32::MIN));
    let later = w.vocalisation(other, 1000);
    w.queue(0, &[far, past, later]);
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, u, 0).await), QUEUED_WEIGHT);
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, other, 0).await), OPEN_WEIGHT);
}

#[test]
fn the_unit_team_picks_the_queue() {
    let mut w = World::new();
    // Team 1 is the first queue; the team of none (0xffff) the second.
    let (one, none) = (w.unit(1), w.unit(0xffff));
    w.dialogue(&[10.0]);
    let (a, b) = (w.vocalisation(one, 100), w.vocalisation(none, 100));
    w.queue(0, &[a]);
    w.queue(1, &[b]);
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, one, 0).await), QUEUED_WEIGHT);
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, none, 0).await), QUEUED_WEIGHT);
    // The units are in each other's queues, which they do not own.
    w.ai.vocalisations.get_mut(Handle::from_raw(a)).expect("live").set_speaker(none);
    w.ai.vocalisations.get_mut(Handle::from_raw(b)).expect("live").set_speaker(one);
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, one, 0).await), OPEN_WEIGHT);
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, none, 0).await), OPEN_WEIGHT);
}

#[test]
fn in_a_multiplayer_game_the_engine_picks_the_queue() {
    let mut w = World::new();
    let u = w.unit(4);
    w.dialogue(&[10.0]);
    // Only the second queue is not empty.
    let second = w.vocalisation(u, 100);
    w.queue(1, &[second]);
    w.probe.answers.insert(0x15e020, 1);
    assert_eq!(with_cx!(w, 2, cx, queue_weight(&mut cx, u, 0).await), QUEUED_WEIGHT);
    assert_eq!(w.probe.calls, [0x15e020]);
    w.probe.answers.insert(0x15e020, 0);
    assert_eq!(with_cx!(w, 2, cx, queue_weight(&mut cx, u, 0).await), OPEN_WEIGHT, "the first queue is empty");
}

#[test]
fn what_the_tags_leave_out_is_the_open_weight() {
    let mut w = World::new();
    let u = w.unit(1);
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, u, 0).await), OPEN_WEIGHT, "no globals tag");
    w.dialogue(&[1.0]);
    let entry = w.vocalisation(u, 100);
    w.queue(0, &[entry]);
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, u, 0).await), QUEUED_WEIGHT);
    w.probe.put32(GLOBAL_TAG + 0xc8, 0);
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, u, 0).await), OPEN_WEIGHT, "no AI block");
    w.probe.put32(GLOBAL_TAG + 0xc8, 1);
    w.probe.put32(AI_BLOCK + 0x64, NONE);
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, u, 0).await), OPEN_WEIGHT, "no dialogue tag");
    w.probe.put32(AI_BLOCK + 0x64, DIALOGUE);
    w.probe.put32(TAGS + (DIALOGUE & 0xffff) * 16 + 8, 0);
    assert_eq!(with_cx!(w, 1, cx, queue_weight(&mut cx, u, 0).await), OPEN_WEIGHT, "no definition");
}
