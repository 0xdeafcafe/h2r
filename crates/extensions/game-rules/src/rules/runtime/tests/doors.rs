//! The level's doors and lifts on the host (`crate::rules::world::machines`):
//! worked through the engine's own group set, locked, and given back to the
//! map with the round, a reload and the script's end. Over `super::world`'s
//! invented guest memory, with an automatic door that has a group of its own
//! and a lift, without power, on two groups the scenario names.

use ::rules::vm::Machine;
use guest_layout::datum::{self, DatumArray};
use guest_layout::view::objects::Body;
use guest_layout::GuestMemory;
use sim_bridge::sim_device::DEVICE_GROUPS;

use super::level::{MACHINE, put_names, put_object};
use super::world::{SCNR, tick, world};
use super::*;

const CRATE: u8 = 11;
const GROUPS: u32 = 0x100d_0100;
const PLACED: u32 = 0x100e_0000;
const GROUP_ROWS: u32 = 0x100e_1000;
const SET: u32 = points::DEVICE_GROUP_SET.base;

/// A group's flags, as the engine has them.
const ONCE: u16 = 1;
const CHANGED: u16 = 2;
const PRIVATE: u16 = 4;
const LOCKED: u16 = ONCE | CHANGED;
/// The door word's bit of a door that does not close by itself.
const STAYS: u32 = 2;

struct Level {
    m: FakeGuest,
    s: Arc<Shared>,
    door: (u32, Body),
    lift: (u32, Body),
    /// The groups: the lift's power, the lift's place, the door's place.
    groups: [u32; 3],
}

/// The engine's group set: whether it took the value.
fn engine_set(m: &mut dyn GuestMemory, group: u32, value: f32) -> bool {
    let at = record(m, group);
    let flags = m.u16(at + 2).unwrap();
    if m.f32(at + 4).unwrap() == value || flags & LOCKED == LOCKED {
        return false;
    }
    m.set_u16(at + 2, flags | CHANGED).unwrap();
    m.set_f32(at + 4, value).unwrap();
    true
}

fn record(m: &dyn GuestMemory, group: u32) -> u32 {
    DatumArray::at(GROUPS).get_absolute(m, (group & 0xffff) as i32).unwrap().unwrap()
}

/// The level with `src` started in it.
fn started(src: &str) -> Level {
    let ir = ::rules::compile(src).unwrap();
    assert_eq!(host_refusal(&ir), None);
    let (mut m, s, _) = world(&ir, &[], [[50.0, 0.0, 0.0], [60.0, 0.0, 0.0]]);
    put_names(&mut m, &[("Door", MACHINE, 0), ("Lift", MACHINE, 1), ("Crate", CRATE, 0)]);

    let array = DatumArray::at(GROUPS);
    m.put(GROUPS - 0x20, b"fake\0").put_u32(DEVICE_GROUPS, GROUPS);
    m.map(GROUPS, datum::layout::HEADER_SIZE + 4 + 8 * 0xc + datum::bitmap_bytes(8));
    array.initialize_contiguous(&mut m, GROUPS - 0x20, 8, 0xc, 2, 0).unwrap();
    array.make_valid(&mut m).unwrap();
    let groups = [0, 0, PRIVATE].map(|flags| {
        let datum = array.new_datum(&mut m).unwrap().unwrap().raw();
        let at = record(&m, datum);
        m.put_u16(at + 2, flags).put_f32(at + 4, 0.0);
        datum
    });
    // The scenario's machines, none with a flag, and its two device groups.
    m.map(PLACED, 2 * 0x48).map(GROUP_ROWS, 2 * 0x28);
    m.put_u32(SCNR + 0xa8, 2).put_u32(SCNR + 0xac, PLACED);
    m.put_u32(SCNR + 0xa0, 2).put_u32(SCNR + 0xa4, GROUP_ROWS);

    let mut place = |n: u32, power: u32, position: u32| {
        let made = put_object(&mut m, n, MACHINE, n as u16, [12.0, n as f32, 0.0]);
        m.put_u32(made.1.addr + 0x130, power).put_u32(made.1.addr + 0x13c, position);
        made
    };
    let door = place(0, u32::MAX, groups[2]);
    let lift = place(1, groups[0], groups[1]);
    put_object(&mut m, 2, CRATE, 0, [20.0, 0.0, 5.0]);
    let line = s.lock().start(&m, false);
    assert!(s.lock().state().running, "{line}");
    Level { m, s, door, lift, groups }
}

impl Level {
    /// One whole tick `n`: the boundary's calls over the engine's group set,
    /// then the tick's end. The group sets it made.
    fn tick(&mut self, n: u32) -> Vec<(u32, f32)> {
        self.m.put_u32(GAME_TIME + 8, TICK + n - 1);
        let work = self.s.lock().pre_tick(&self.m);
        let mut calls = Vec::new();
        if let Some(work) = work {
            let shared = Arc::clone(&self.s);
            let entry =
                move |cx: Cx| -> EntryFuture { Box::pin(run_work(cx, Arc::clone(&shared), work.clone(), 0)) };
            let guest = std::mem::replace(&mut self.m, FakeGuest::new());
            let run = testing::run(&entry, guest, Regs::default(), |c, m| {
                let eax = match c.target {
                    SET => engine_set(m, c.args[0], f32::from_bits(c.args[1])),
                    t => t == points::GAME_ENGINE_AUTHORITATIVE.base,
                };
                Regs { eax: u32::from(eax), ..Default::default() }
            });
            assert_eq!(run.result, Ok(Ret::new(0, 0)));
            let sets = run.calls.iter().filter(|c| c.target == SET);
            calls = sets.map(|c| (c.args[0], f32::from_bits(c.args[1]))).collect();
            self.m = run.guest;
        }
        self.m.put_u32(GAME_TIME + 8, TICK + n);
        self.s.lock().post_tick(&self.m, &[]);
        calls
    }

    fn flags(&self, group: usize) -> u16 {
        self.m.u16(record(&self.m, self.groups[group]) + 2).unwrap()
    }

    fn value(&self, group: usize) -> f32 {
        self.m.f32(record(&self.m, self.groups[group]) + 4).unwrap()
    }

    fn door_stays(&self) -> bool {
        self.m.u32(self.door.1.addr + 0x1cc).unwrap() & STAYS != 0
    }

    fn pending(&self) -> Vec<Call> {
        self.s.lock().running().unwrap().pending().to_vec()
    }
}

/// `body` on every tick, `n` the tick, over the three labels.
fn script(body: &str) -> String {
    format!(
        "rules \"Doors\" 1\ntype slayer\nrequires objects.move\n\
         label door: object\nlabel lift: object\nlabel crate: object\n\
         global var n: int = 0\non tick {{\n    n = n + 1\n{body}\n}}\n"
    )
}

/// The door and the lift go by the call a switch makes, which the engine
/// sends to every client, and neither is moved as an object. A script that
/// asks every tick makes the call once, and a lift that is off is switched on
/// to go.
#[test]
fn a_script_works_the_levels_door_and_lift_as_their_switch_would() {
    let mut l = started(&script(
        "    if n < 5 { set_open(door, true) }\n    if n == 1 { set_position(lift, 0.5) }\n\
         \x20   if n == 5 { set_open(door, false) }",
    ));
    let [power, lift, door] = l.groups;
    assert!(l.tick(1).is_empty());
    assert_eq!(l.pending(), [
        Call::Machine(l.door.0, Machine::Open(true)),
        Call::Machine(l.lift.0, Machine::Position(1 << 15)),
    ]);
    assert_eq!(l.tick(2), [(door, 1.0), (power, 1.0), (lift, 0.5)]);
    assert!(l.door_stays(), "what the script opened does not close by itself");
    for n in 3..=5 {
        assert!(l.tick(n).is_empty(), "already open");
    }
    assert_eq!(l.tick(6), [(door, 0.0)]);
    assert!(!l.door_stays(), "automatic again, as the map has it");
    assert!(l.s.lock().state().errors.is_empty(), "{:?}", l.s.lock().state().errors);
    assert_eq!(l.door.1.position(&l.m).unwrap(), [12.0, 0.0, 0.0]);
    assert_eq!(l.lift.1.position(&l.m).unwrap(), [12.0, 1.0, 0.0]);
}

/// The engine refuses a switch, and an automatic door's own opening, while
/// the door is locked, and the script's own calls do nothing until it takes
/// the lock off.
#[test]
fn nothing_works_a_locked_door_until_it_is_unlocked() {
    let mut l = started(&script(
        "    if n == 1 { set_locked(door, true) }\n    if n < 3 { set_open(door, true) }\n\
         \x20   if n == 3 { set_locked(door, false)\n set_open(door, true) }",
    ));
    let door = l.groups[2];
    l.tick(1);
    assert_eq!(l.pending(), [Call::Machine(l.door.0, Machine::Locked(true))], "locked before it is asked to open");
    assert!(l.tick(2).is_empty());
    assert_eq!(l.flags(2), PRIVATE | LOCKED);
    assert!(!engine_set(&mut l.m, door, 1.0), "a switch on it");
    assert_eq!(l.value(2), 0.0);
    assert!(l.tick(3).is_empty());
    assert_eq!(l.tick(4), [(door, 1.0)]);
    assert_eq!(l.flags(2), PRIVATE | CHANGED);
}

/// The engine puts the doors back as a round begins; the lock and the open
/// door's word go too, before the round's own handlers lock what they want.
#[test]
fn a_rounds_locks_go_before_the_next_rounds_come() {
    let src = script("    if n == 1 { set_open(door, true)\n set_locked(door, true)\n set_locked(lift, true) }")
        + "global var rounds: int = 0\n\
           on round_start { rounds = rounds + 1\n if rounds == 2 { set_locked(lift, true) } }\n";
    let mut l = started(&src);
    l.tick(1);
    l.tick(2);
    assert_eq!((l.flags(1), l.flags(2), l.door_stays()), (LOCKED, PRIVATE | LOCKED, true));
    for group in l.groups {
        let at = record(&l.m, group);
        let flags = l.m.u16(at + 2).unwrap();
        l.m.put_u16(at + 2, flags & !CHANGED).put_f32(at + 4, 0.0);
    }
    l.s.lock().round_start(&l.m);
    assert_eq!(l.pending(), [
        Call::FreeMachines { doors: true },
        Call::Machine(l.lift.0, Machine::Locked(true)),
    ]);
    l.tick(3);
    assert_eq!((l.flags(1), l.flags(2), l.door_stays()), (LOCKED, PRIVATE, false));
}

/// A reload keeps the locks of a script that can take them off, and no
/// other's; the doors stay where they are.
#[test]
fn a_reload_keeps_the_locks_a_script_can_still_take_off() {
    let locks = script("    if n == 1 { set_open(door, true)\n set_locked(door, true) }");
    let held = || {
        let mut l = started(&locks);
        l.tick(1);
        l.tick(2);
        assert_eq!(l.flags(2), PRIVATE | LOCKED);
        l
    };
    let swap = |l: &Level, src: &str| l.s.lock().swap(::rules::compile(src).unwrap()).unwrap();

    let l = held();
    swap(&l, &locks.replace("n + 1", "n + 2"));
    assert!(l.pending().is_empty());

    let mut l = held();
    swap(&l, &script("    if n == 99 { set_open(door, false) }"));
    assert_eq!(l.pending(), [Call::FreeMachines { doors: false }]);
    l.tick(3);
    assert_eq!((l.flags(2), l.value(2), l.door_stays()), (PRIVATE, 1.0, true));

    let mut l = held();
    swap(&l, &script(""));
    l.tick(3);
    assert_eq!((l.flags(2), l.value(2), l.door_stays()), (PRIVATE, 1.0, false));
}

/// A script that stops in the middle of a game leaves no door locked.
#[test]
fn a_stopped_scripts_locks_go_at_the_next_boundary() {
    let mut l = started(&script("    if n == 1 { set_locked(door, true) }"));
    l.tick(1);
    l.tick(2);
    l.s.lock().store.remove();
    l.tick(3);
    assert!(l.s.lock().running().is_none());
    l.tick(4);
    assert_eq!(l.flags(2), PRIVATE);
}

/// The map's own word is kept: a group it lets change once a round does
/// again when it is unlocked, and a door it has stay open is left so.
#[test]
fn an_unlocked_machine_has_the_maps_own_rule_again() {
    let mut l = started(&script(
        "    if n == 1 { set_locked(lift, true) }\n    if n == 2 { set_locked(lift, false)\n set_open(door, false) }",
    ));
    l.m.put_u32(GROUP_ROWS + 0x28 + 0x24, 1).put_u32(PLACED + 0x3c, 0x20);
    let at = record(&l.m, l.groups[1]);
    l.m.put_u16(at + 2, ONCE).put_u32(l.door.1.addr + 0x1cc, STAYS);
    l.tick(1);
    l.tick(2);
    assert_eq!(l.flags(1), LOCKED);
    l.tick(3);
    assert_eq!((l.flags(1), l.door_stays()), (ONCE, true));
}

/// A crate is a barrier: `set_open` puts it out of the way, a lock is
/// nothing to it, and it has no way of its own to go.
#[test]
fn an_object_that_is_no_machine_is_a_barrier_and_goes_nowhere_by_itself() {
    let mut l = started(&script("    if n == 1 { set_open(crate, true)\n set_locked(crate, true) }"));
    tick(&l.s, &mut l.m, 1);
    let pending = l.pending();
    assert!(matches!(&pending[..], [Call::Put(p)] if p.at == [20.0, 0.0, -59.0]), "{pending:?}");

    let mut l = started(&script("    if n == 1 { set_position(crate, 0.5) }"));
    l.tick(1);
    assert!(l.tick(2).is_empty());
    let errors = l.s.lock().state().errors;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].call, "set_position");
    assert!(errors[0].error.contains("no door or lift"), "{}", errors[0].error);
}
