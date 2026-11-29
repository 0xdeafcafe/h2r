//! The unit systems over a synthetic table and a recording host. Every
//! value is invented for the test.

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use guest_layout::Datum;

use super::*;
use crate::unit_part::UnitPart;
use crate::{ObjectCore, ObjectRecord};

/// Runs a future whose host never waits: every callout answers at once.
fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    match f.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("a recording host answers every callout at once"),
    }
}

#[derive(Default)]
struct Host {
    table: ObjectTable,
    log: Vec<String>,
    dt: f32,
    blend_rate: f32,
    assassins: bool,
    friendly: bool,
    state_yes: Option<u32>,
    weapon_yes: bool,
    untyped_yes: Option<Untyped>,
    player_team: i16,
    actor_team: i16,
    /// Seats the vehicle definition marks.
    primary: Vec<i16>,
}

impl UnitHost for Host {
    fn table(&self) -> &ObjectTable {
        &self.table
    }
    fn table_mut(&mut self) -> &mut ObjectTable {
        &mut self.table
    }
    fn tick_seconds(&self) -> f32 {
        self.dt
    }
    fn assassins(&self) -> bool {
        self.assassins
    }
    fn player_team(&self, _: Datum) -> i16 {
        self.player_team
    }
    fn actor_team(&self, _: Datum) -> i16 {
        self.actor_team
    }
    fn seat_is_primary(&self, _: Datum, seat: i16) -> bool {
        self.primary.contains(&seat)
    }
    fn camo_blend_rate(&self) -> f32 {
        self.blend_rate
    }
    fn camo_event_flags(&self) -> u32 {
        0x80_0000
    }
    async fn injury(&mut self, _: Datum, word: u16, amount: u32, source: Datum) {
        self.log.push(format!("injury({word},{amount:x},{:x})", source.raw()));
    }
    async fn delay_ended(&mut self, _: Datum) {
        self.log.push("delay".into());
    }
    async fn state_test(&mut self, _: Datum, state: u32) -> bool {
        self.log.push(format!("state({state})"));
        self.state_yes == Some(state)
    }
    async fn weapon_test(&mut self, weapon: Datum) -> bool {
        self.log.push(format!("weapon({:x})", weapon.raw()));
        self.weapon_yes
    }
    async fn friendly_to_player(&mut self, team: i16) -> bool {
        self.log.push(format!("friendly({team})"));
        self.friendly
    }
    async fn entity_event(&mut self, entity: u32, flags: u32) {
        self.log.push(format!("event({entity},{flags:x})"));
    }
    async fn untyped(&mut self, callee: Untyped, _: Datum) -> bool {
        self.log.push(format!("{callee:?}"));
        self.untyped_yes == Some(callee)
    }
}

impl Host {
    /// A live object of type `kind` with a body long enough for a unit and
    /// every link none.
    fn add(&mut self, kind: u8) -> Datum {
        let mut rec = ObjectRecord::with_core(0, kind, 0x400);
        rec.set_field(ObjectCore::BODY_KIND, kind);
        rec.set_unit_field(UnitPart::ACTOR, Datum::NONE);
        rec.set_unit_field(UnitPart::PLAYER, Datum::NONE);
        rec.set_unit_field(UnitPart::TEAM, -1);
        rec.set_unit_field(UnitPart::SEAT, -1);
        rec.set_unit_field(UnitPart::WEAPON_INDEX, -1);
        rec.set_unit_field(UnitPart::LEFT_WEAPON_INDEX, -1);
        rec.set_unit_field(UnitPart::WEAPONS, [Datum::NONE; 4]);
        rec.set_unit_field(UnitPart::INJURY_SOURCE, Datum::NONE);
        rec.set_field(ObjectCore::ENTITY, u32::MAX);
        Datum(self.table.alloc(rec).expect("a free slot").raw())
    }

    fn rec(&mut self, d: Datum) -> &mut ObjectRecord {
        rec_mut(&mut self.table, "test", d.raw())
    }
}

#[test]
fn timers_count_down_and_call_what_runs_out() {
    let mut h = Host::default();
    let u = h.add(0);
    let r = h.rec(u);
    r.set_unit_field(UnitPart::TIMED_TICKS, 1);
    r.set_unit_field(UnitPart::TIMED_VALUE, 5);
    r.set_unit_field(UnitPart::INJURY_TICKS, 1);
    r.set_unit_field(UnitPart::INJURY_WORD, 7);
    r.set_unit_field(UnitPart::INJURY_AMOUNT, 0x1234);
    r.set_unit_field(UnitPart::INJURY_SOURCE, Datum(9));
    r.set_unit_field(UnitPart::DELAY_TICKS, 1);
    assert!(block_on(timers(&mut h, u)));
    assert_eq!(h.log, ["injury(7,1234,9)", "delay"]);
    let r = h.rec(u);
    assert_eq!(r.unit_field(UnitPart::TIMED_TICKS), 0);
    assert_eq!(r.unit_field(UnitPart::TIMED_VALUE), 0);
    assert_eq!(r.unit_field(UnitPart::INJURY_TICKS), 0);
    assert_eq!(r.unit_field(UnitPart::INJURY_WORD), 0);
    assert_eq!(r.unit_field(UnitPart::INJURY_AMOUNT), 0);
    assert_eq!(r.unit_field(UnitPart::INJURY_SOURCE), Datum::NONE);
    assert_eq!(r.unit_field(UnitPart::DELAY_TICKS), 0);
}

#[test]
fn timers_leave_a_counter_at_or_under_zero_alone() {
    let mut h = Host::default();
    let u = h.add(0);
    let r = h.rec(u);
    r.set_unit_field(UnitPart::TIMED_TICKS, -3);
    r.set_unit_field(UnitPart::INJURY_TICKS, 0);
    assert!(!block_on(timers(&mut h, u)));
    assert!(h.log.is_empty());
    assert_eq!(h.rec(u).unit_field(UnitPart::TIMED_TICKS), -3);
    // A counter with ticks left runs and calls nothing.
    let r = h.rec(u);
    r.set_unit_field(UnitPart::INJURY_TICKS, 2);
    r.set_unit_field(UnitPart::DELAY_TICKS, 2);
    assert!(block_on(timers(&mut h, u)));
    assert!(h.log.is_empty());
    assert_eq!(h.rec(u).unit_field(UnitPart::INJURY_TICKS), 1);
    assert_eq!(h.rec(u).unit_field(UnitPart::DELAY_TICKS), 1);
}

#[test]
fn camo_cloaks_an_unfriendly_actor_and_moves_the_level_and_blend() {
    let mut h = Host { dt: 0.5, blend_rate: 1.0, assassins: true, ..Default::default() };
    let u = h.add(0);
    let r = h.rec(u);
    r.set_unit_field(UnitPart::ACTOR, Datum(7));
    r.set_unit_field(UnitPart::TEAM, 3);
    r.set_unit_field(UnitPart::CAMO_RATE, 0.5);
    r.set_unit_field(UnitPart::CAMO_BLEND, 0.75);
    block_on(camo(&mut h, u));
    assert_eq!(h.log, ["friendly(3)"]);
    let r = h.rec(u);
    assert_eq!(r.unit_field(UnitPart::FLAGS), 8);
    assert_eq!(r.unit_field(UnitPart::CAMO_LEVEL), 0.25);
    assert_eq!(r.unit_field(UnitPart::CAMO_BLEND), 0.25);
}

#[test]
fn camo_clamps_at_one_and_tells_the_entity_and_a_friend_stays_visible() {
    let mut h = Host { dt: 1.0, blend_rate: 1.0, assassins: true, friendly: true, ..Default::default() };
    let u = h.add(0);
    let r = h.rec(u);
    r.set_unit_field(UnitPart::FLAGS, 8 | 16);
    r.set_unit_field(UnitPart::CAMO_RATE, 0.5);
    r.set_unit_field(UnitPart::CAMO_LEVEL, 0.75);
    r.set_unit_field(UnitPart::CAMO_BLEND, 0.5);
    r.set_field(ObjectCore::ENTITY, 5);
    block_on(camo(&mut h, u));
    assert_eq!(h.log, ["event(5,800000)"], "no actor: no gate, the entity is told");
    let r = h.rec(u);
    assert_eq!(r.unit_field(UnitPart::CAMO_LEVEL), 1.0);
    assert_eq!(r.unit_field(UnitPart::CAMO_BLEND), 1.0);
    // An actor on a team the player's is friendly to is not cloaked.
    h.log.clear();
    let r = h.rec(u);
    r.set_unit_field(UnitPart::FLAGS, 0);
    r.set_unit_field(UnitPart::CAMO_LEVEL, 0.25);
    r.set_unit_field(UnitPart::ACTOR, Datum(7));
    r.set_unit_field(UnitPart::TEAM, 1);
    block_on(camo(&mut h, u));
    assert_eq!(h.log, ["friendly(1)", "event(5,800000)"], "falling to 0 tells the entity as well");
    assert_eq!(h.rec(u).unit_field(UnitPart::FLAGS), 0);
    assert_eq!(h.rec(u).unit_field(UnitPart::CAMO_LEVEL), 0.0);
    // A team out of range is not asked.
    h.log.clear();
    let r = h.rec(u);
    r.set_unit_field(UnitPart::TEAM, 16);
    block_on(camo(&mut h, u));
    assert_eq!(h.rec(u).unit_field(UnitPart::FLAGS) & 8, 8);
    assert!(!h.log.contains(&"friendly(16)".to_string()));
}

#[test]
fn idle_asks_the_states_then_the_weapons_and_stops_at_the_first_yes() {
    let mut h = Host::default();
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::RECORD_OFFSET, 0x300);
    h.rec(u).set_unit_field(UnitPart::WEAPON_INDEX, 1);
    h.rec(u).set_unit_field(UnitPart::WEAPONS, [Datum::NONE, Datum(0x42), Datum::NONE, Datum::NONE]);
    assert!(block_on(idle(&mut h, u)));
    assert_eq!(
        h.log,
        ["state(22)", "state(8)", "state(18)", "state(0)", "state(1)", "state(10)", "state(11)", "weapon(42)"]
    );
    h.log.clear();
    h.state_yes = Some(0);
    assert!(!block_on(idle(&mut h, u)));
    assert_eq!(h.log, ["state(22)", "state(8)", "state(18)", "state(0)"]);
    h.log.clear();
    h.state_yes = None;
    h.weapon_yes = true;
    assert!(!block_on(idle(&mut h, u)));
    assert_eq!(h.log.last().unwrap(), "weapon(42)");
}

#[test]
fn idle_is_no_for_a_parent_or_a_record_word_bit_and_asks_nothing() {
    let mut h = Host::default();
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::RECORD_OFFSET, 0x300);
    h.rec(u).body[0x304..0x308].copy_from_slice(&(1u32 << 27).to_le_bytes());
    assert!(!block_on(idle(&mut h, u)));
    h.rec(u).body[0x304..0x308].copy_from_slice(&0u32.to_le_bytes());
    h.rec(u).set_field(ObjectCore::PARENT, Datum(0x8001_0003));
    assert!(!block_on(idle(&mut h, u)));
    assert!(h.log.is_empty());
}

#[test]
#[should_panic(expected = "unit_update::idle: the record word at body+0x504 is outside the 0x400-byte body")]
fn idle_names_a_record_word_outside_the_body() {
    let mut h = Host::default();
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::RECORD_OFFSET, 0x500);
    block_on(idle(&mut h, u));
}

/// A vehicle with two seated bipeds: seat 0 (marked) on team `a`, seat 1 on
/// team `b`.
fn seated(h: &mut Host, a: i16, b: i16) -> (Datum, [Datum; 2]) {
    let v = h.add(1);
    let (u0, u1) = (h.add(0), h.add(0));
    for (u, seat, team) in [(u0, 0, a), (u1, 1, b)] {
        let r = h.rec(u);
        r.set_unit_field(UnitPart::SEAT, seat);
        r.set_unit_field(UnitPart::TEAM, team);
        r.set_field(ObjectCore::PARENT, v);
    }
    h.rec(v).set_field(ObjectCore::FIRST_CHILD, u0);
    h.rec(u0).set_field(ObjectCore::NEXT_SIBLING, u1);
    h.primary = vec![0];
    (v, [u0, u1])
}

#[test]
fn the_seat_walk_finds_the_seated_units_in_sibling_order() {
    let mut h = Host::default();
    let (v, [u0, u1]) = seated(&mut h, 2, 2);
    let mut walk = SeatWalk::begin(h.table(), u1.raw());
    // A unit not carried by its parent is its own top.
    assert_eq!((walk.root, walk.cur), (u1.raw(), u1.raw()));
    assert!(!walk.next(h.table()));
    let mut walk = SeatWalk::begin(h.table(), v.raw());
    assert!(walk.next(h.table()));
    assert_eq!((walk.found, walk.seat, walk.parent), (u0.raw(), 0, v.raw()));
    assert!(walk.next(h.table()));
    assert_eq!((walk.found, walk.seat), (u1.raw(), 1));
    assert!(!walk.next(h.table()));
}

#[test]
fn a_vehicles_team_is_what_its_seated_units_agree_on() {
    let mut h = Host::default();
    let (v, _) = seated(&mut h, 2, 2);
    team(&mut h, v);
    assert_eq!(h.rec(v).unit_field(UnitPart::TEAM), 2);
    let (v, _) = seated(&mut h, 3, 2);
    team(&mut h, v);
    assert_eq!(h.rec(v).unit_field(UnitPart::TEAM), -1, "the two disagree");
    // Only the unmarked seat is taken: its team stands.
    let (v, [u0, _]) = seated(&mut h, 3, 2);
    h.rec(u0).set_unit_field(UnitPart::SEAT, -1);
    team(&mut h, v);
    assert_eq!(h.rec(v).unit_field(UnitPart::TEAM), 2);
    // Nobody is seated.
    let v = h.add(1);
    h.rec(v).set_unit_field(UnitPart::TEAM, 5);
    team(&mut h, v);
    assert_eq!(h.rec(v).unit_field(UnitPart::TEAM), -1);
}

#[test]
fn a_units_team_is_its_players_or_its_actors_and_damage_bit_2_holds_it() {
    let mut h = Host { player_team: 4, actor_team: 6, ..Default::default() };
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::ACTOR, Datum(1));
    team(&mut h, u);
    assert_eq!(h.rec(u).unit_field(UnitPart::TEAM), 6);
    h.rec(u).set_unit_field(UnitPart::PLAYER, Datum(2));
    team(&mut h, u);
    assert_eq!(h.rec(u).unit_field(UnitPart::TEAM), 4);
    h.player_team = 9;
    h.rec(u).set_field(ObjectCore::DAMAGE_FLAGS, 4);
    team(&mut h, u);
    assert_eq!(h.rec(u).unit_field(UnitPart::TEAM), 4);
}

#[test]
fn the_update_calls_every_callee_in_order_and_ors_the_first_five() {
    let mut h = Host { untyped_yes: Some(Untyped::Seats), ..Default::default() };
    let u = h.add(0);
    assert!(block_on(update(&mut h, u)));
    assert_eq!(h.log, ["Control", "State", "Movement", "Seats", "Dialogue", "Light"]);
    let mut h = Host { untyped_yes: Some(Untyped::Light), ..Default::default() };
    let u = h.add(0);
    assert!(!block_on(update(&mut h, u)), "the light answers nothing");
    let mut h = Host::default();
    let u = h.add(0);
    h.rec(u).set_unit_field(UnitPart::DELAY_TICKS, 1);
    assert!(block_on(update(&mut h, u)), "a delayed effect counts");
    assert_eq!(h.log.iter().filter(|l| *l == "delay").count(), 1);
}
