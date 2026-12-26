//! A script's squads by drop ship on the host
//! (`crate::rules::world::drop_ships`): the whole trip, the squads that
//! wait, what a round, a stop and a client do to it, and the maps that have
//! no ship, over the squads' invented guest memory with one ship of one seat.

use guest_layout::actor::Actor;
use guest_layout::{Datum, Object};

use super::level::{MACHINE, put_names, put_object};
use super::squads::{AI_BODIES, Engine, NOBODY, made, pair, put_actors, put_at, put_kit, tick_over};
use super::world::{SCNR, global, world};
use super::*;
use crate::firefight::guest::FAKE_TAGS;
use crate::firefight::ship::{FLY_TICKS, UNLOAD_TICKS};

const VEHICLE: u8 = 1;
const VEHICLES: u32 = 0x100a_5000;
const BOUNDS: u32 = 0x100a_6000;
const SHIP_TAG: u32 = 0x100a_8000;
const DOOR: [f32; 3] = [12.0, 0.0, 0.0];
const HOME: [f32; 3] = [30.0, 40.0, 60.0];
/// The way to the door: from the nearest side of the map, 6 over the door,
/// and on to the far side.
const RUN_IN: [f32; 3] = [12.0, -100.0, 46.0];
const HOVER: [f32; 3] = [12.0, 0.0, 6.0];
const RUN_OUT: [f32; 3] = [12.0, 100.0, 46.0];

/// The tick each part of the trip is on, from the tick it is sent.
const THERE: u32 = FLY_TICKS;
const LEAVES: u32 = THERE + UNLOAD_TICKS;
const PARKED: u32 = LEAVES + FLY_TICKS;

const HOST: Engine = Engine { authority: true, ground: true };

const DROP: &str = r#"
rules "Drop" 1
type slayer
requires ai.squads
label door: objects at least 1 = "west_door"
global var alive: int = 0
on round_start { drop_squad(squad(1), "elite", 2, door) }
on kill(v, k) { erase_squad(squad(1)) }
on tick { alive = squad_alive(squad(1)) }
"#;

struct Drop {
    m: FakeGuest,
    s: Arc<Shared>,
    actors: [Actor; 2],
    ship: u32,
}

/// The kit map with the door, its parked Phantom of one seat when `ship`,
/// and its bounds; the script not started.
fn map_of(src: &str, ship: bool) -> Drop {
    let ir = ::rules::compile(src).unwrap();
    assert_eq!(host_refusal(&ir), None);
    let (mut m, s, _) = world(&ir, &[], [[50.0, 0.0, 0.0], [60.0, 0.0, 0.0]]);
    let names = [("West_Door", MACHINE, 4), ("ff_ship_phantom", VEHICLE, 0)];
    put_names(&mut m, if ship { &names } else { &names[..1] });
    put_object(&mut m, 0, MACHINE, 4, DOOR);
    put_kit(&mut m);
    let actors = put_actors(&mut m);
    let (ship, body) = put_object(&mut m, 1, VEHICLE, 0, HOME);
    let body = Object::at(body.addr);
    body.set(&mut m, Object::UP, [0.0, 0.0, 1.0]).unwrap();
    body.set(&mut m, Object::DEFINITION, Datum(0xe174_0003)).unwrap();
    m.map(SHIP_TAG, 0x200).map(VEHICLES, 0x54).map(BOUNDS, 0x210);
    // Tag 3 of the table that holds the kit's character (`put_kit`).
    m.put_u32(FAKE_TAGS + 3 * 16 + 8, SHIP_TAG).put_u32(SHIP_TAG + 0x1c8, 1);
    pair(&mut m, SCNR + 0x70, 1, VEHICLES);
    m.put_u32(0x004e_0348, BOUNDS);
    let bounds = [-100.0, -100.0, -10.0, 200.0, 100.0, 90.0];
    for (at, v) in (BOUNDS + 0x1ec..).step_by(4).zip(bounds) {
        m.put_f32(at, v);
    }
    for (at, v) in (VEHICLES + 8..).step_by(4).zip(HOME) {
        m.put_f32(at, v);
    }
    Drop { m, s, actors, ship }
}

fn started(src: &str) -> Drop {
    let d = map_of(src, true);
    let line = d.s.lock().start(&d.m, false);
    assert!(d.s.lock().state().running, "{line}");
    d
}

impl Drop {
    fn tick(&mut self, n: u32) -> Vec<GuestCall> {
        self.tick_with(n, HOST)
    }

    fn tick_with(&mut self, n: u32, engine: Engine) -> Vec<GuestCall> {
        tick_over(&self.s, &mut self.m, self.actors, n, engine)
    }

    fn errors(&self) -> Vec<String> {
        self.s.lock().state().errors.into_iter().map(|e| format!("{}: {}", e.call, e.error)).collect()
    }
}

/// Where the ship is put, in order.
fn puts(calls: &[GuestCall]) -> Vec<[f32; 3]> {
    made(calls, points::OBJECT_SET_TRANSFORM.base).iter().map(put_at).collect()
}

/// The squad's first member rides in; the second, who had no seat, is put on
/// the ground as the ship unloads; the ship goes home.
#[test]
fn a_squad_comes_by_ship_unloads_and_the_ship_goes_home() {
    let mut d = started(DROP);
    let calls = d.tick(1);
    assert_eq!(d.errors(), [""; 0]);
    assert_eq!(puts(&calls), [RUN_IN]);
    assert_eq!(made(&calls, points::VEHICLE_HOVER.base), [
        GuestCall::new(points::VEHICLE_HOVER.base).eax(d.ship).ecx(1),
    ]);
    assert_eq!(made(&calls, points::VEHICLE_LOAD.base).len(), 1);
    assert_eq!(global(&d.s, "alive"), 1, "who is aboard is alive");
    assert!(d.s.lock().snapshot_blocker().is_some());

    for n in 2..=THERE {
        let calls = d.tick(n);
        assert_eq!(puts(&calls).len(), 1, "tick {n}");
        assert!(made(&calls, points::VEHICLE_UNLOAD.base).is_empty(), "tick {n}");
    }
    let calls = d.tick(1 + THERE);
    assert_eq!(puts(&calls), [HOVER]);
    assert_eq!(made(&calls, points::VEHICLE_UNLOAD.base), [
        GuestCall::new(points::VEHICLE_UNLOAD.base).edx(d.ship).ecx(u32::MAX),
    ]);
    assert_eq!(global(&d.s, "alive"), 2, "the one with no seat stands under the ship");

    for n in 2 + THERE..=LEAVES {
        assert!(puts(&d.tick(n)).is_empty(), "tick {n}: it holds over the door");
    }
    for n in 1 + LEAVES..=PARKED {
        assert_eq!(puts(&d.tick(n)).len(), 1, "tick {n}");
    }
    assert_eq!(puts(&d.tick(1 + PARKED)), [RUN_OUT, HOME]);
    assert!(puts(&d.tick(2 + PARKED)).is_empty());
    assert_eq!(d.errors(), [""; 0]);
    assert!(d.s.lock().snapshot_blocker().is_none());
}

/// What reaches a client: each put asks the engine to send the ship's place,
/// and the riders are among the actors the host sends, at their place in the
/// world. A client that runs the script's record moves nothing itself.
#[test]
fn clients_are_sent_the_ship_and_its_riders_and_fly_nothing() {
    let mut d = started(DROP);
    let rider = Object::at(AI_BODIES);
    rider.set(&mut d.m, Object::ENTITY, 0xa100_0010).unwrap();
    rider.set(&mut d.m, Object::BOUND_CENTER, RUN_IN).unwrap();
    for n in 1..4 {
        for put in made(&d.tick(n), points::OBJECT_SET_TRANSFORM.base) {
            assert_eq!(put.args[6], 1, "tick {n}: the put marks the ship as moved");
        }
    }
    assert_eq!(rider.get(&d.m, Object::PARENT).unwrap(), Datum(d.ship));
    let mut sent = Vec::new();
    sim_state::visit_actors(&d.m, false, |a| sent.push((a.entity, a.position))).unwrap();
    assert_eq!(sent, [(0xa100_0010, RUN_IN)]);

    let mut client = started(DROP);
    for n in 1..4 {
        let calls = client.tick_with(n, Engine { authority: false, ground: true });
        assert!(puts(&calls).is_empty(), "tick {n}");
        assert!(made(&calls, points::AI_SQUAD_PLACE.base).is_empty(), "tick {n}");
    }
    assert!(client.s.lock().running().is_none());
}

const TWO: &str = r#"
rules "Two" 1
type slayer
requires ai.squads
label door: objects at least 1 = "west_door"
on round_start {
    drop_squad(squad(1), "elite", 1, door)
    drop_squad(squad(0), "elite", 1, door)
}
on kill(v, k) { erase_squad(squad(0)) }
"#;

/// One ship carries one squad at a time: the next leaves as it is home, and
/// one the script removes meanwhile is not sent.
#[test]
fn a_squad_waits_for_the_ship_that_is_out() {
    let mut d = started(TWO);
    for n in 1..=PARKED {
        d.tick(n);
    }
    assert_eq!(d.actors[1].squad(&d.m).unwrap(), NOBODY, "the second waits");
    assert_eq!(puts(&d.tick(1 + PARKED)), [RUN_OUT, HOME, RUN_IN]);
    assert_eq!(d.actors[1].squad(&d.m).unwrap(), 0);

    let mut d = started(TWO);
    d.tick(1);
    d.s.lock().kill(&d.m, 1, Some(0));
    for n in 2..=PARKED {
        d.tick(n);
    }
    assert_eq!(puts(&d.tick(1 + PARKED)), [RUN_OUT, HOME]);
}

/// A new round takes the squad and parks the ship before its own squads
/// come, and a script that stops does the same.
#[test]
fn a_ship_that_is_out_goes_home_with_its_round_and_its_script() {
    let mut d = started(DROP);
    for n in 1..100 {
        d.tick(n);
    }
    d.s.lock().round_start(&d.m);
    let calls = d.tick(100);
    assert_eq!(made(&calls, points::AI_ERASE.base).len(), 1);
    assert_eq!(puts(&calls), [HOME, RUN_IN]);
    assert_eq!(d.errors(), [""; 0]);

    d.s.lock().store.remove();
    d.tick(101);
    assert!(d.s.lock().running().is_none());
    let calls = d.tick(102);
    assert_eq!(made(&calls, points::AI_ERASE.base).len(), 1);
    assert_eq!(puts(&calls), [HOME]);
    assert!(d.tick(103).is_empty(), "once");
}

/// A reload keeps the trip for a script that still has squads, and ends it
/// for one that has none.
#[test]
fn a_reload_keeps_the_trip_of_a_script_that_still_has_squads() {
    let mut d = started(DROP);
    d.tick(1);
    let other = DROP.replace("erase_squad(squad(1))", "hunt(squad(1))");
    d.s.lock().swap(::rules::compile(&other).unwrap()).unwrap();
    assert_eq!(puts(&d.tick(2)).len(), 1, "it flies on");

    let none = DROP
        .replace("on round_start { drop_squad(squad(1), \"elite\", 2, door) }\n", "")
        .replace("on kill(v, k) { erase_squad(squad(1)) }\n", "")
        .replace("alive = squad_alive(squad(1))", "alive = alive + 0");
    d.s.lock().swap(::rules::compile(&none).unwrap()).unwrap();
    assert_eq!(puts(&d.tick(3)), [HOME]);
    assert!(puts(&d.tick(4)).is_empty());
}

/// Nowhere to land: the reason is in the log, nobody is placed and the ship
/// is ready for the next squad.
#[test]
fn a_place_with_no_ground_is_refused_and_the_ship_stays_home() {
    let mut d = started(DROP);
    let calls = d.tick_with(1, Engine { authority: true, ground: false });
    assert!(puts(&calls).is_empty() && made(&calls, points::AI_SQUAD_PLACE.base).is_empty());
    let errors = d.errors();
    assert!(matches!(&errors[..], [e] if e.starts_with("drop_squad: no ground")), "{errors:?}");
    assert_eq!(puts(&d.tick(2)), [HOME]);
    assert!(puts(&d.tick(3)).is_empty());
    assert_eq!(d.errors().len(), 1);
}

#[test]
fn a_map_with_no_ship_for_the_class_blocks_the_script_by_name() {
    let d = map_of(DROP, false);
    d.s.lock().start(&d.m, false);
    let problems = d.s.lock().blocked().unwrap().join("; ");
    assert_eq!(problems, "this map has no phantom to bring \"elite\": place the squad on foot");
}
