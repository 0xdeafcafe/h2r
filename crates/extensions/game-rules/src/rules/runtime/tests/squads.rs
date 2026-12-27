//! A script's squads on the host (`crate::rules::world::squads`): placed,
//! counted, told dead, removed with their round and with their script, over
//! invented guest memory with a Firefight kit of two slots and one class.

use guest_layout::actor::Actor;
use guest_layout::view::Datums;
use guest_layout::view::objects::Header;
use guest_layout::{Datum, Object, Unit};

use super::level::{MACHINE, put_names, put_object};
use super::world::{OBJECTS, SCNR, global, world};
use super::*;
use crate::rules::world::squads as host;

const AI: u32 = 0x100a_0000;
const SQUADS: u32 = 0x100a_1000;
pub(super) const STARTS: u32 = 0x100a_2000;
const PALETTE: u32 = 0x100a_3000;
const GROUND: u32 = 0x100a_4000;
const ACTORS: u32 = 0x100b_0000;
pub(super) const AI_BODIES: u32 = 0x100c_0000;
/// A squad no actor of the script's is in.
pub(super) const NOBODY: u32 = 0xffff;

const WAVE: &str = r#"
rules "Wave" 1
type slayer
requires ai.squads
label door: objects at least 1 = "west_door"
global var alive: int = 0
global var dead: int = 0
global var who: int = 0
on round_start { place_squad(squad(1), "elite", 2, door) }
on squad_dead(s) {
    dead = dead + 1
    if s == squad(1) { who = 1 }
}
on kill(v, k) { erase_squad(squad(1)) }
on tick { alive = squad_alive(squad(1)) }
"#;

pub(super) fn pair(m: &mut FakeGuest, at: u32, count: u32, address: u32) {
    m.put_u32(at, count).put_u32(at + 4, address);
}

/// The scenario's kit: `ff_slot_00`, `ff_slot_01` and the Elite's class
/// record, on the Covenant's team.
pub(super) fn put_kit(m: &mut FakeGuest) {
    pair(m, SCNR + 0x160, 3, SQUADS);
    m.map(SQUADS, 3 * 0x74);
    for (i, name) in ["ff_slot_00", "ff_slot_01", "ff_class_elite"].into_iter().enumerate() {
        let at = SQUADS + i as u32 * 0x74;
        m.put(at, name.as_bytes()).put_u16(at + 0x24, 3).put_u16(at + 0x36, 0);
    }
    pair(m, SQUADS + 0x74 + 0x48, 2, STARTS);
    m.map(STARTS, 2 * 0x64);
    pair(m, SCNR + 0x178, 1, PALETTE);
    crate::firefight::guest::fake_characters(m, PALETTE, 1);
    m.put_u32(points::AI_GLOBALS.base, AI).put_u8(AI, 0).put_u8(AI + 1, 1);
    m.map(GROUND, host::SCRATCH_SIZE);
    host::set_scratch(GROUND);
}

/// Two AI units in no squad: the ones a placement "makes".
pub(super) fn put_actors(m: &mut FakeGuest) -> [Actor; 2] {
    let pool = fake::datums::<Actor>(m, ACTORS, 8);
    m.put_u32(guest_layout::global::ACTORS.base, pool.array.addr)
        .put_u32(guest_layout::global::OBJECTS.base, OBJECTS);
    [0, 1].map(|i| {
        let (id, actor) = fake::push(m, &pool);
        let (unit, header) = fake::push(m, &Datums::<Header>::at(OBJECTS));
        let body = Object::at(AI_BODIES + i * 0x1000);
        m.map(body.addr, Unit::SIZE);
        header.set_body(m, body.addr).unwrap();
        actor.set_unit(m, Some(unit)).unwrap();
        actor.set_squad(m, NOBODY).unwrap();
        body.as_unit().set(m, Unit::ACTOR, Datum(id.raw())).unwrap();
        body.as_unit().set(m, Unit::PLAYER, Datum::NONE).unwrap();
        body.set(m, Object::ENTITY, u32::MAX).unwrap();
        body.set(m, Object::PARENT, Datum::NONE).unwrap();
        body.set(m, Object::POSITION, [0.0; 3]).unwrap();
        actor
    })
}

/// The kit map with the script's door at (12, 0, 0), and the script started.
fn started(src: &str) -> (FakeGuest, Arc<Shared>, [Actor; 2]) {
    let ir = ::rules::compile(src).unwrap();
    assert_eq!(host_refusal(&ir), None);
    let (mut m, s, _) = world(&ir, &[], [[50.0, 0.0, 0.0], [60.0, 0.0, 0.0]]);
    put_names(&mut m, &[("West_Door", MACHINE, 4)]);
    put_object(&mut m, 0, MACHINE, 4, [12.0, 0.0, 0.0]);
    put_kit(&mut m);
    let actors = put_actors(&mut m);
    let line = s.lock().start(&m, false);
    assert!(s.lock().state().running, "{line}");
    (m, s, actors)
}

/// What the engine of [`tick_over`] answers.
#[derive(Clone, Copy)]
pub(super) struct Engine {
    pub authority: bool,
    /// There is ground at 0, else none anywhere.
    pub ground: bool,
}

/// One whole tick `n` over the host's engine, with ground everywhere.
fn whole_tick(s: &Arc<Shared>, m: &mut FakeGuest, actors: [Actor; 2], n: u32) -> Vec<GuestCall> {
    tick_over(s, m, actors, n, Engine { authority: true, ground: true })
}

/// Attaches the actor's unit `i` to `ship`, or to nothing.
fn seat(m: &mut dyn GuestMemory, i: usize, ship: u32) {
    Object::at(AI_BODIES + i as u32 * 0x1000).set(m, Object::PARENT, Datum(ship)).unwrap();
}

/// One whole tick `n`: the boundary's calls over an engine whose placement
/// puts idle actors in the squad, whose erase takes them out, whose load
/// seats the squad and whose put moves the object, then the tick's end.
/// Returns the calls it made.
pub(super) fn tick_over(
    s: &Arc<Shared>,
    m: &mut FakeGuest,
    actors: [Actor; 2],
    n: u32,
    engine: Engine,
) -> Vec<GuestCall> {
    m.put_u32(GAME_TIME + 8, TICK + n - 1);
    let work = s.lock().pre_tick(m);
    let mut calls = Vec::new();
    if let Some(work) = work {
        let shared = Arc::clone(s);
        let entry =
            move |cx: Cx| -> EntryFuture { Box::pin(run_work(cx, Arc::clone(&shared), work.clone(), 0)) };
        let guest = std::mem::replace(m, FakeGuest::new());
        let run = testing::run(&entry, guest, Regs::default(), |c, m| {
            let mut eax = u32::from(engine.authority && c.target == points::GAME_ENGINE_AUTHORITATIVE.base);
            if c.target == points::AI_SQUAD_PLACE.base {
                let idle: Vec<&Actor> = actors.iter().filter(|a| a.squad(&*m).unwrap() == NOBODY).collect();
                for a in idle.into_iter().take(c.eax.unwrap_or(0) as usize) {
                    a.set_squad(&mut *m, c.args[0]).unwrap();
                }
            } else if c.target == points::OBJECT_LIST_FROM_AI.base {
                // The list is the squad's own number here.
                eax = c.args[0];
            } else if c.target == points::VEHICLE_LOAD.base {
                for (i, a) in actors.iter().enumerate() {
                    if a.squad(&*m).unwrap() == c.args[1] {
                        seat(&mut *m, i, c.edx.unwrap());
                        eax += 1;
                    }
                }
            } else if c.target == points::VEHICLE_UNLOAD.base {
                for i in 0..actors.len() {
                    seat(&mut *m, i, u32::MAX);
                }
            } else if c.target == points::OBJECT_SET_TRANSFORM.base {
                let handle = guest_layout::DatumHandle::from_raw(c.args[0]).unwrap();
                let (_, body) = guest_layout::view::objects::get(&*m, handle).unwrap().unwrap();
                body.set_position(&mut *m, put_at(c)).unwrap();
                eax = 1;
            } else if c.target == points::AI_ERASE.base {
                for (i, a) in actors.iter().enumerate() {
                    if a.squad(&*m).unwrap() == c.args[0] {
                        a.set_squad(&mut *m, NOBODY).unwrap();
                        seat(&mut *m, i, u32::MAX);
                    }
                }
            } else if c.target == points::SIM_COLLISION_QUERY.base && engine.ground {
                let (start, record) = (c.args[1], c.args[5]);
                let [x, y, _] = m.vec3(start).unwrap();
                for (k, v) in [x, y, 0.0].into_iter().enumerate() {
                    m.set_f32(record + 8 + 4 * k as u32, v).unwrap();
                }
                eax = 1;
            }
            Regs { eax, ..Default::default() }
        });
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        calls = run.calls;
        *m = run.guest;
    }
    m.put_u32(GAME_TIME + 8, TICK + n);
    s.lock().post_tick(m, &[]);
    calls
}

pub(super) fn made(calls: &[GuestCall], target: u32) -> Vec<GuestCall> {
    calls.iter().filter(|c| c.target == target).cloned().collect()
}

/// Where a put puts its object: the pose rides under the nine arguments.
pub(super) fn put_at(put: &GuestCall) -> [f32; 3] {
    [9, 10, 11].map(|i| f32::from_bits(put.args[i]))
}

#[test]
fn a_scripts_squad_is_placed_at_its_door_counted_and_told_dead_once() {
    let (mut m, s, actors) = started(WAVE);
    let calls = whole_tick(&s, &mut m, actors, 1);
    assert!(s.lock().state().errors.is_empty(), "{:?}", s.lock().state().errors);
    // Slot 1 is the scenario's squad 1; two actors, on the kit's team.
    assert_eq!(made(&calls, points::AI_SQUAD_PLACE.base), [
        GuestCall::new(points::AI_SQUAD_PLACE.base).eax(2).args([1, u32::MAX, 0, 1]),
    ]);
    assert_eq!(made(&calls, points::AI_SET_TEAM.base), [
        GuestCall::new(points::AI_SET_TEAM.base).eax(1).ebx(3),
    ]);
    assert_eq!(m.u8(AI).unwrap(), 1, "the first squad switches the match's AI on");
    assert_eq!(m.vec3(STARTS + 4).unwrap(), [12.0, 0.0, 0.0], "the first start is the door's place");
    assert_eq!((global(&s, "alive"), global(&s, "dead")), (2, 0));

    // One dies: counted, and nothing is told.
    actors[0].set_squad(&mut m, NOBODY).unwrap();
    whole_tick(&s, &mut m, actors, 2);
    assert_eq!((global(&s, "alive"), global(&s, "dead")), (1, 0));
    // The last dies: told once, with its slot.
    actors[1].set_squad(&mut m, NOBODY).unwrap();
    whole_tick(&s, &mut m, actors, 3);
    whole_tick(&s, &mut m, actors, 4);
    assert_eq!((global(&s, "alive"), global(&s, "dead"), global(&s, "who")), (0, 1, 1));
}

#[test]
fn a_squad_the_script_removes_is_not_told_dead() {
    let (mut m, s, actors) = started(WAVE);
    whole_tick(&s, &mut m, actors, 1);
    s.lock().kill(&m, 1, Some(0));
    let calls = whole_tick(&s, &mut m, actors, 2);
    assert_eq!(made(&calls, points::AI_ERASE.base), [GuestCall::new(points::AI_ERASE.base).args([1])]);
    whole_tick(&s, &mut m, actors, 3);
    assert_eq!((global(&s, "alive"), global(&s, "dead")), (0, 0));
}

/// A new round starts with none of the last round's squads, and the round's
/// own come after they are gone.
#[test]
fn a_rounds_squads_go_before_the_next_rounds_come() {
    let (mut m, s, actors) = started(WAVE);
    whole_tick(&s, &mut m, actors, 1);
    s.lock().round_start(&m);
    let calls = whole_tick(&s, &mut m, actors, 2);
    let order: Vec<u32> = calls
        .iter()
        .map(|c| c.target)
        .filter(|t| [points::AI_ERASE.base, points::AI_SQUAD_PLACE.base].contains(t))
        .collect();
    assert_eq!(order, [points::AI_ERASE.base, points::AI_SQUAD_PLACE.base]);
    assert_eq!((global(&s, "alive"), global(&s, "dead")), (2, 0));
}

/// A reload keeps the squads for a script that still has squads, and
/// removes them for one that does not.
#[test]
fn a_reload_keeps_the_squads_a_script_still_knows() {
    let (mut m, s, actors) = started(WAVE);
    whole_tick(&s, &mut m, actors, 1);
    let louder = WAVE.replace("dead = dead + 1", "dead = dead + 10");
    s.lock().swap(::rules::compile(&louder).unwrap()).unwrap();
    assert!(s.lock().running().unwrap().pending().is_empty());
    for a in actors {
        a.set_squad(&mut m, NOBODY).unwrap();
    }
    whole_tick(&s, &mut m, actors, 2);
    assert_eq!(global(&s, "dead"), 10, "the squad's death reaches the new program");

    let (mut m, s, actors) = started(WAVE);
    whole_tick(&s, &mut m, actors, 1);
    let none = WAVE
        .replace("on round_start { place_squad(squad(1), \"elite\", 2, door) }\n", "")
        .replace("on kill(v, k) { erase_squad(squad(1)) }\n", "")
        .replace("on squad_dead(s) {\n    dead = dead + 1\n    if s == squad(1) { who = 1 }\n}\n", "")
        .replace("alive = squad_alive(squad(1))", "alive = alive + 0");
    s.lock().swap(::rules::compile(&none).unwrap()).unwrap();
    assert_eq!(s.lock().running().unwrap().pending(), [Call::EraseSquad(1)]);
    // A script that places what the map's kit lacks is refused, and the one
    // that runs goes on.
    let whales = WAVE.replace("\"elite\"", "\"whale\"");
    let why = s.lock().swap(::rules::compile(&whales).unwrap()).unwrap_err();
    assert!(why.contains("whale") && why.contains("elite"), "{why}");
}

/// A script that stops in the middle of a game takes its squads with it.
#[test]
fn a_stopped_scripts_squads_are_removed_at_the_next_boundary() {
    let (mut m, s, actors) = started(WAVE);
    whole_tick(&s, &mut m, actors, 1);
    s.lock().store.remove();
    whole_tick(&s, &mut m, actors, 2);
    assert!(s.lock().running().is_none());
    let calls = whole_tick(&s, &mut m, actors, 3);
    assert_eq!(made(&calls, points::AI_ERASE.base), [GuestCall::new(points::AI_ERASE.base).args([1])]);
    assert!(whole_tick(&s, &mut m, actors, 4).is_empty(), "once");
}

#[test]
fn a_map_with_no_kit_or_not_the_class_blocks_the_script_by_name() {
    let ir = ::rules::compile(WAVE).unwrap();
    let door = |m: &mut FakeGuest| put_names(m, &[("West_Door", MACHINE, 4)]);
    let (mut m, s, _) = world(&ir, &[], [[0.0; 3]; 2]);
    door(&mut m);
    s.lock().start(&m, false);
    assert_eq!(s.lock().blocked().unwrap(), [host::NO_KIT]);

    let ir = ::rules::compile(&WAVE.replace("\"elite\"", "\"whale\"")).unwrap();
    let (mut m, s, _) = world(&ir, &[], [[0.0; 3]; 2]);
    door(&mut m);
    put_kit(&mut m);
    s.lock().start(&m, false);
    let problems = s.lock().blocked().unwrap().join("; ");
    assert!(problems.contains("elite") && problems.contains("whale"), "{problems}");
}

/// The host sends its players at most 32 actors, so a squad past that is
/// refused where it is placed, not sent to some of them.
#[test]
fn a_squad_past_what_a_match_can_send_is_refused() {
    let (mut m, s, actors) = started(&WAVE.replace("\"elite\", 2", "\"elite\", 33"));
    let calls = whole_tick(&s, &mut m, actors, 1);
    assert!(made(&calls, points::AI_SQUAD_PLACE.base).is_empty());
    let errors = s.lock().state().errors;
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].call, "place_squad");
    assert!(errors[0].error.contains("over the 32"), "{}", errors[0].error);
}

const HALL: &str = r#"
rules "Hall" 1
type slayer
requires ai.squads
global var alive: int = 0
global var who: int = 0
on round_start {
    spawn_squad(level_squad("hall_elites"))
    order_squad(level_squad("hall_elites"), "hold_hall")
}
on squad_dead(s) { if s == level_squad("hall_elites") { who = 1 } }
on kill(v, k) { erase_squad(level_squad("hall_elites")) }
on tick { alive = squad_alive(level_squad("hall_elites")) }
"#;
const ORDERS: u32 = 0x100a_5000;

/// A level with squads and orders of its own and no kit: the Grunts, who
/// have no starting location, and the Elites, two on the Flood's team.
fn put_level(m: &mut FakeGuest) {
    pair(m, SCNR + 0x160, 2, SQUADS);
    m.map(SQUADS, 2 * 0x74);
    m.put(SQUADS, b"hall_grunts");
    let elites = SQUADS + 0x74;
    m.put(elites, b"Hall_Elites").put_u16(elites + 0x24, 4).put_u16(elites + 0x2c, 2).put_u16(elites + 0x36, 0);
    pair(m, elites + 0x48, 2, STARTS);
    m.map(STARTS, 2 * 0x64);
    // The first is of the squad's character, the other says so itself.
    m.put_u16(STARTS + 0x20, u16::MAX);
    pair(m, SCNR + 0x240, 2, ORDERS);
    m.map(ORDERS, 2 * 0x7c);
    m.put(ORDERS, b"attack").put(ORDERS + 0x7c, b"hold_hall");
    pair(m, SCNR + 0x178, 1, PALETTE);
    crate::firefight::guest::fake_characters(m, PALETTE, 1);
    m.put_u32(points::AI_GLOBALS.base, AI).put_u8(AI, 0).put_u8(AI + 1, 1);
}

fn in_the_hall(src: &str) -> (FakeGuest, Arc<Shared>, [Actor; 2]) {
    let ir = ::rules::compile(src).unwrap();
    assert_eq!(host_refusal(&ir), None);
    let (mut m, s, _) = world(&ir, &[], [[50.0, 0.0, 0.0], [60.0, 0.0, 0.0]]);
    put_level(&mut m);
    let actors = put_actors(&mut m);
    s.lock().start(&m, false);
    (m, s, actors)
}

#[test]
fn a_squad_of_the_level_comes_out_as_the_level_has_it_with_no_kit() {
    let (mut m, s, actors) = in_the_hall(HALL);
    assert!(s.lock().state().running, "{:?}", s.lock().blocked());
    let calls = whole_tick(&s, &mut m, actors, 1);
    assert!(s.lock().state().errors.is_empty(), "{:?}", s.lock().state().errors);
    assert_eq!(made(&calls, points::AI_SQUAD_PLACE.base), [
        GuestCall::new(points::AI_SQUAD_PLACE.base).eax(2).args([1, u32::MAX, 0, 1]),
    ]);
    assert_eq!(made(&calls, points::AI_SET_TEAM.base), [
        GuestCall::new(points::AI_SET_TEAM.base).eax(1).ebx(4),
    ]);
    assert_eq!(made(&calls, points::AI_SET_ORDERS.base), [
        GuestCall::new(points::AI_SET_ORDERS.base).eax(1).ecx(1),
    ]);
    assert_eq!(m.u8(AI).unwrap(), 1, "the match's AI is on");
    assert_eq!(global(&s, "alive"), 2);
    // Every member dies, and the script is told which squad it was.
    for a in actors {
        a.set_squad(&mut m, NOBODY).unwrap();
    }
    whole_tick(&s, &mut m, actors, 2);
    assert_eq!((global(&s, "alive"), global(&s, "who")), (0, 1));
}

/// A program swapped in that names another squad first finds each under the
/// number it had, and a new round removes what was out.
#[test]
fn a_squad_of_the_level_keeps_its_number_over_a_reload() {
    let two = HALL.replace("on squad_dead(s) {", "on squad_dead(s) {\n    if s == level_squad(\"attackers\") { who = 2 }\n   ");
    let (mut m, s, actors) = in_the_hall(HALL);
    whole_tick(&s, &mut m, actors, 1);
    let why = s.lock().swap(::rules::compile(&two).unwrap()).unwrap_err();
    assert!(why.contains("no squad \"attackers\""), "{why}");
    let louder = HALL.replace("who = 1", "who = 10");
    s.lock().swap(::rules::compile(&louder).unwrap()).unwrap();
    assert!(s.lock().running().unwrap().pending().is_empty());
    s.lock().round_start(&m);
    let calls = whole_tick(&s, &mut m, actors, 2);
    assert_eq!(made(&calls, points::AI_ERASE.base), [GuestCall::new(points::AI_ERASE.base).args([1])]);
    assert_eq!((global(&s, "alive"), global(&s, "who")), (2, 0), "a squad that is removed is not told dead");
}

#[test]
fn a_map_without_the_squad_or_the_order_blocks_the_script_by_name() {
    for (from, to, says) in [
        ("hall_elites", "hall_brutes", "no squad \"hall_brutes\""),
        ("hall_elites", "hall_grunts", "\"hall_grunts\" has no starting location"),
        ("hold_hall", "hold_roof", "no order \"hold_roof\""),
    ] {
        let (_, s, _) = in_the_hall(&HALL.replace(from, to));
        let problems = s.lock().blocked().expect("it does not start").join("; ");
        assert!(problems.contains(says), "{problems}");
    }
    // The kit's own calls still need a kit.
    let door = "label door: objects = \"door\"\nglobal var alive";
    let placing = HALL
        .replace("global var alive", door)
        .replace("on tick {", "on round_start { place_squad(squad(1), \"elite\", 1, door) }\non tick {");
    let (_, s, _) = in_the_hall(&placing);
    assert!(s.lock().blocked().unwrap().contains(&host::NO_KIT.to_string()));
}
