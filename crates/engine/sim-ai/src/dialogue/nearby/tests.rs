//! The speaker searches' walks and their answers over stores the tests build, with the guest's
//! scenario and kind rows in a probe host's memory. Searches that reach a candidate's line are
//! covered with the line's search (`eligibility`); these cover who the candidates are and what a
//! search writes when none speaks.

use std::collections::BTreeMap;

use sim_objects::ObjectRecord;
use sim_world::Handle;

use super::around::{NearbyActors, Side};
use super::walk::{actor_handle, AiActors};
use super::*;
use crate::actors::{actor_iterator_next, ActorIter};
use crate::dialogue::SpeakerSearch;
use crate::entry::{Args, Ret};
use crate::records::{Actor, Clump, Squad, SquadGroup};
use crate::store::Ai;
use crate::dialogue::test_support::{with_engine_mode, GuestBytes};
use crate::x::{Host, HostFuture, Stores};

/// The scenario, its squads block and a squad's starting locations.
const SCENARIO_TAG: u32 = 0x0060_0000;
const SCENARIO_SQUADS: u32 = 0x0061_0000;
const LOCATIONS: u32 = 0x0062_0000;
/// `[0x471088]`'s kind rows and one row.
const KIND_ROWS: u32 = 0x0047_1088;
const ROW: u32 = 0x0063_0000;

#[derive(Default)]
struct Probe {
    calls: Vec<u32>,
    mem: BTreeMap<u32, u8>,
}

impl GuestBytes for Probe {
    fn bytes(&mut self) -> &mut BTreeMap<u32, u8> {
        &mut self.mem
    }
}

impl Host for Probe {
    fn callout<'a>(&'a mut self, addr: u32, _args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push(addr);
        Box::pin(async move { Ret::eax(0) })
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
    /// The AI on, no records.
    fn new() -> Self {
        let mut ai = Ai::new();
        ai.globals.set_enabled(1);
        World::from_parts(ai, Probe::default())
    }

    /// An actor of `team` driving `unit`, at `at`, in no squad and no clump.
    fn actor(&mut self, team: i16, unit: u32, at: [f32; 3]) -> u32 {
        let h = self.ai.actors.alloc(Actor::default()).expect("room");
        let a = self.ai.actors.get_mut(h).expect("live");
        a.set_team(team);
        a.set_unit(unit);
        a.set_o238(at);
        a.set_next_in_squad(NONE);
        a.set_next_in_clump(NONE);
        h.raw()
    }

    fn actor_mut(&mut self, actor: u32) -> &mut Actor {
        self.ai.actors.get_mut(Handle::from_raw(actor)).expect("live")
    }

    /// A squad whose actors are `actors`, chained in that order, and no next squad.
    fn squad(&mut self, actors: &[u32]) -> u32 {
        let h = self.ai.squads.alloc(Squad::default()).expect("room");
        let s = self.ai.squads.get_mut(h).expect("live");
        s.set_first_actor(actors.first().copied().unwrap_or(NONE));
        s.bytes[0x74..0x76].copy_from_slice(&(-1i16).to_le_bytes());
        for pair in actors.windows(2) {
            self.actor_mut(pair[0]).set_next_in_squad(pair[1]);
        }
        h.raw()
    }

    /// Chains `next` after `squad` in its group (`+0x74`, the slot).
    fn squad_next(&mut self, squad: u32, next: u32) {
        let s = self.ai.squads.get_mut(Handle::from_raw(squad)).expect("live");
        s.bytes[0x74..0x76].copy_from_slice(&(next as u16).to_le_bytes());
    }

    /// A squad group with no links.
    fn group(&mut self) -> u32 {
        let h = self.ai.squad_groups.alloc(SquadGroup::default()).expect("room");
        for at in [4, 8, 0xc, 0x10] {
            self.group_link(h.raw(), at, NONE);
        }
        h.raw()
    }

    fn group_link(&mut self, group: u32, at: usize, v: u32) {
        let g = self.ai.squad_groups.get_mut(Handle::from_raw(group)).expect("live");
        g.bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// A clump of `team` centred at `centre` whose actors are `actors`, chained in that order.
    fn clump(&mut self, team: i16, centre: [f32; 3], actors: &[u32]) -> u32 {
        let h = self.ai.clumps.alloc(Clump::default()).expect("room");
        let c = self.ai.clumps.get_mut(h).expect("live");
        c.set_team(team);
        c.set_centre(centre);
        c.set_first_actor(actors.first().copied().unwrap_or(NONE));
        for pair in actors.windows(2) {
            self.actor_mut(pair[0]).set_next_in_clump(pair[1]);
        }
        h.raw()
    }

    /// A unit of `team` with the actor `actor`.
    fn unit(&mut self, team: i16, actor: u32) -> u32 {
        let mut body = vec![0u8; 0x400];
        body[0x14..0x18].copy_from_slice(&NONE.to_le_bytes());
        body[0x12c..0x130].copy_from_slice(&actor.to_le_bytes());
        body[0x138..0x13a].copy_from_slice(&team.to_le_bytes());
        let record = ObjectRecord { kind: 0, body_size: 0x400, body, ..ObjectRecord::default() };
        self.objects.alloc(record).expect("room").raw()
    }
}

/// An engine mode other than 1 and 2: teams stand apart when they differ (`1df560`).
const PLAIN_MODE: u32 = 0;

macro_rules! with_cx {
    ($w:expr, $cx:ident, $body:expr) => {
        with_engine_mode!($w, PLAIN_MODE, $cx, $body)
    };
}

/// Every actor the AI index names, in the walk's order.
fn walked(w: &mut World, ai: u32) -> Vec<u32> {
    with_cx!(*w, cx, {
        let mut walk = AiActors::new(&mut cx, ai);
        std::iter::from_fn(|| walk.step(&cx)).map(Handle::raw).collect::<Vec<_>>()
    })
}

/// Every actor near `centre` on `side` of `team`.
fn around(w: &mut World, centre: [f32; 3], team: i16, side: Side) -> Vec<u32> {
    with_cx!(*w, cx, {
        let mut nearby = NearbyActors::new(centre, RADIUS, team, side);
        let mut found = Vec::new();
        while let Some(actor) = nearby.step(&mut cx).await {
            found.push(actor.raw());
        }
        found
    })
}

const SQUAD_INDEX: u32 = 0;
const GROUP_INDEX: u32 = 1 << 30;
const ACTOR_INDEX: u32 = 2 << 30;
const LOCATION_INDEX: u32 = 3 << 30;

#[test]
fn a_squad_index_walks_the_squads_actor_chain() {
    let mut w = World::new();
    let a = w.actor(1, 10, [0.0; 3]);
    let b = w.actor(1, 11, [0.0; 3]);
    let squad = w.squad(&[a, b]);
    assert_eq!(walked(&mut w, SQUAD_INDEX | (squad & 0xffff)), vec![a, b]);
}

#[test]
fn a_group_index_walks_each_squad_of_its_subtree_children_first() {
    let mut w = World::new();
    let actors: Vec<u32> = (0..4).map(|i| w.actor(1, 10 + i, [0.0; 3])).collect();
    let squads: Vec<u32> = actors.iter().map(|&a| w.squad(&[a])).collect();
    // The root has the children `first` (two squads) and `second` (one), and a squad of its own.
    let (root, first, second) = (w.group(), w.group(), w.group());
    w.group_link(root, 4, first);
    w.group_link(first, 0xc, second);
    w.group_link(first, 0x10, root);
    w.group_link(second, 0x10, root);
    w.group_link(first, 8, squads[0]);
    w.squad_next(squads[0], squads[1]);
    w.group_link(second, 8, squads[2]);
    w.group_link(root, 8, squads[3]);
    assert_eq!(walked(&mut w, GROUP_INDEX | (root & 0xffff)), actors);
    // A child's index walks its subtree alone.
    assert_eq!(walked(&mut w, GROUP_INDEX | (second & 0xffff)), vec![actors[2]]);
}

#[test]
fn an_actor_index_names_the_slot_with_its_salt() {
    let mut w = World::new();
    let a = w.actor(1, 10, [0.0; 3]);
    assert_eq!(walked(&mut w, ACTOR_INDEX | (a & 0xffff)), vec![a]);
    // A free slot's salt is 0.
    assert_eq!(with_cx!(w, cx, actor_handle(&mut cx, ACTOR_INDEX | 7)), 7);
}

#[test]
fn a_location_index_names_the_squads_first_actor_placed_there() {
    let mut w = World::new();
    let a = w.actor(1, 10, [0.0; 3]);
    let b = w.actor(1, 11, [0.0; 3]);
    w.actor_mut(a).bytes[0x38..0x3c].copy_from_slice(&0x55u32.to_le_bytes());
    w.actor_mut(b).bytes[0x38..0x3c].copy_from_slice(&0x66u32.to_le_bytes());
    let squad = w.squad(&[a, b]);
    assert_eq!(squad & 0xffff, 0, "the scenario squad's index is its slot");
    let p = &mut w.probe;
    p.put32(0x004e_0350, SCENARIO_TAG);
    p.put32(SCENARIO_TAG + 0x160, 1);
    p.put32(SCENARIO_TAG + 0x164, SCENARIO_SQUADS);
    p.put32(SCENARIO_SQUADS + 0x48, 2);
    p.put32(SCENARIO_SQUADS + 0x4c, LOCATIONS);
    p.put32(LOCATIONS, 0x55);
    p.put32(LOCATIONS + 0x64, 0x66);
    assert_eq!(walked(&mut w, LOCATION_INDEX | 1), vec![b]);
    assert_eq!(walked(&mut w, LOCATION_INDEX), vec![a]);
    // A location past the squad's, and a squad past the scenario's, name none.
    assert_eq!(walked(&mut w, LOCATION_INDEX | 2), Vec::<u32>::new());
    assert_eq!(walked(&mut w, LOCATION_INDEX | 1 << 16), Vec::<u32>::new());
}

#[test]
fn no_actor_is_walked_while_the_ai_is_off() {
    let mut w = World::new();
    let a = w.actor(1, 10, [0.0; 3]);
    let squad = w.squad(&[a]);
    w.ai.globals.set_enabled(0);
    assert_eq!(walked(&mut w, SQUAD_INDEX | (squad & 0xffff)), Vec::<u32>::new());
}

#[test]
fn the_nearby_actors_are_those_of_the_sides_clumps_within_the_radius() {
    let mut w = World::new();
    let near = w.actor(1, 10, [3.0, 0.0, 0.0]);
    let outside = w.actor(1, 11, [9.0, 0.0, 0.0]);
    let also = w.actor(1, 12, [0.0, -2.0, 0.0]);
    w.clump(1, [2.0, 0.0, 0.0], &[near, outside, also]);
    let enemy = w.actor(2, 13, [1.0, 1.0, 0.0]);
    w.clump(2, [1.0, 1.0, 0.0], &[enemy]);
    assert_eq!(around(&mut w, [0.0; 3], 1, Side::Friends), vec![near, also]);
    assert_eq!(around(&mut w, [0.0; 3], 1, Side::Enemies), vec![enemy]);
}

#[test]
fn a_clump_is_looked_in_within_the_radius_and_six_of_its_centre() {
    let mut w = World::new();
    // Each clump's actor is near; only the first clump's centre is within 8 + 6.
    let a = w.actor(1, 10, [7.0, 0.0, 0.0]);
    w.clump(1, [13.9, 0.0, 0.0], &[a]);
    let b = w.actor(1, 11, [0.0, 7.0, 0.0]);
    w.clump(1, [0.0, 14.1, 0.0], &[b]);
    assert_eq!(around(&mut w, [0.0; 3], 1, Side::Friends), vec![a]);
}

#[test]
fn nearness_falls_from_one_and_a_half_to_one_over_sixty_four() {
    assert_eq!(nearness(0.0), 1.5);
    assert_eq!(nearness(32.0), 1.25);
    assert_eq!(nearness(64.0), 1.0);
    assert_eq!(nearness(100.0), 1.0);
    assert_eq!(nearness(-1.0), 1.5);
    assert!(nearness(f32::NAN).is_nan());
}

#[test]
fn a_leader_or_peer_tie_reads_the_kinds() {
    let mut w = World::new();
    let subject = w.actor(1, 10, [0.0; 3]);
    let leader = w.actor(1, 11, [0.0; 3]);
    let peer = w.actor(1, 12, [0.0; 3]);
    w.actor_mut(subject).set_o4(3);
    w.actor_mut(leader).set_o4(5);
    w.actor_mut(peer).set_o4(3);
    // Kind 3's row names kind 5 as its leader.
    w.probe.put32(KIND_ROWS + 3 * 4, ROW);
    w.probe.write_mem(ROW + 6, &5i16.to_le_bytes());
    let ties = with_cx!(w, cx, {
        [leader, peer].map(|a| [Tie::Any, Tie::Leader, Tie::Peer].map(|t| tied(&mut cx, t, subject, Handle::from_raw(a))))
    });
    assert_eq!(ties, [[true, true, false], [true, false, true]]);
}

/// A search's values before it runs, each told apart from what a search writes.
fn started() -> SpeakerSearch {
    SpeakerSearch { found: 5, vocalization: 0x1234_5678, weight: 3.0, player_weight: 4.0 }
}

/// What a search that found no one writes: the vocalization's high word stays.
fn none_found() -> SpeakerSearch {
    SpeakerSearch { found: NONE, vocalization: 0x1234_ffff, weight: 0.0, player_weight: 0.0 }
}

#[test]
fn no_subject_and_no_ai_index_find_no_one_and_write_nothing() {
    let mut w = World::new();
    let mut s = started();
    let speaker = with_cx!(w, cx, dialogue_find_speaker(&mut cx, true, NONE, 0, 0, NONE, NONE, NONE, (false, false), &mut s).await);
    assert_eq!((speaker, s), (NONE, started()));
    assert!(w.probe.calls.is_empty());
}

#[test]
fn an_ai_index_with_no_units_finds_no_one_and_writes_so() {
    let mut w = World::new();
    let a = w.actor(1, NONE, [0.0; 3]);
    let squad = w.squad(&[a]);
    let mut s = started();
    let speaker = with_cx!(w, cx, {
        dialogue_find_speaker(&mut cx, true, SQUAD_INDEX | (squad & 0xffff), 0, 0, NONE, NONE, NONE, (false, false), &mut s).await
    });
    assert_eq!((speaker, s), (NONE, none_found()));
    assert!(w.probe.calls.is_empty());
}

#[test]
fn the_enemy_search_passes_over_its_own_team_and_actors_with_no_unit() {
    let mut w = World::new();
    let ours = w.actor(1, 10, [0.0; 3]);
    let unitless = w.actor(2, NONE, [0.0; 3]);
    // The enemy search walks the active actors, so both are active; it is of the first's team.
    w.actor_mut(ours).set_active(1);
    w.actor_mut(unitless).set_active(1);
    let squad = w.squad(&[ours]);
    // The walk reaches the one of team 2 (the teams stand apart in this mode), so only its missing
    // unit keeps it from being asked.
    let (visited, apart) = with_cx!(w, cx, {
        let mut all = ActorIter::new(true);
        let visited = std::iter::from_fn(|| actor_iterator_next(&mut cx, &mut all)).map(Handle::raw).collect::<Vec<_>>();
        (visited, crate::x::game::game_team_is_enemy(&mut cx, 1, 2).await)
    });
    assert_eq!(visited, vec![ours, unitless]);
    assert!(apart);
    let mut s = started();
    let speaker = with_cx!(w, cx, {
        dialogue_find_speaker(&mut cx, false, SQUAD_INDEX | (squad & 0xffff), 0, 0, NONE, NONE, NONE, (false, false), &mut s).await
    });
    assert_eq!((speaker, s), (NONE, none_found()));
    // The one of team 1 is never asked for a line, the one of team 2 has no unit to ask.
    assert!(w.probe.calls.is_empty());
}

#[test]
fn a_subject_with_no_one_near_reads_its_position_from_its_body_and_finds_no_one() {
    let mut w = World::new();
    let subject = w.unit(1, NONE);
    let far = w.actor(1, 10, [100.0, 0.0, 0.0]);
    w.clump(1, [100.0, 0.0, 0.0], &[far]);
    // The subject's body holds its position (no parent): the search reads it there, not through the guest.
    let body = &mut w.objects.get_mut(Handle::from_raw(subject)).expect("live").body;
    for (i, v) in [3.0f32, -2.0, 1.5].into_iter().enumerate() {
        body[0x64 + 4 * i..0x68 + 4 * i].copy_from_slice(&v.to_le_bytes());
    }
    let mut s = started();
    let speaker = with_cx!(w, cx, {
        dialogue_find_speaker(&mut cx, true, NONE, 0, 0, subject, NONE, NONE, (false, false), &mut s).await
    });
    assert_eq!((speaker, s), (NONE, none_found()));
    assert!(w.probe.calls.is_empty(), "the position is read from the body: {:x?}", w.probe.calls);
}
