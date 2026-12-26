//! The level's own objects on the host, by the names its scenario gives
//! them (`super::super::super::census`): a script finds a door by its name,
//! its handle reads and moves the object that is there now, and it enters
//! and leaves an area. Over `super::world`'s invented guest memory.

use guest_layout::Object;
use guest_layout::view::Datums;
use guest_layout::view::objects::{Body, Header};

use super::world::{BODIES, OBJECTS, SCNR, TERRITORY, global, tick, world};
use super::*;
use crate::rules::world::objects;

/// A machine's object type.
pub(super) const MACHINE: u8 = 7;
const NAMES_AT: u32 = SCNR + 0x800;

/// Writes the scenario's object names: each its text, object type and
/// placement.
pub(super) fn put_names(m: &mut FakeGuest, names: &[(&str, u8, u16)]) {
    use map::scenario_layout::{OBJECT_NAME_PLACEMENT, OBJECT_NAME_STRIDE, OBJECT_NAME_TYPE, OBJECT_NAMES};
    m.put_u32(SCNR + OBJECT_NAMES, names.len() as u32)
        .put_u32(SCNR + OBJECT_NAMES + 4, NAMES_AT);
    for (i, (text, kind, placement)) in names.iter().enumerate() {
        let e = NAMES_AT + i as u32 * OBJECT_NAME_STRIDE;
        m.put(e, text.as_bytes())
            .put_u16(e + OBJECT_NAME_TYPE as u32, u16::from(*kind))
            .put_u16(e + OBJECT_NAME_PLACEMENT as u32, *placement);
    }
}

/// A live object of type `kind` made from placement `placement`, at `at`,
/// after the two players' units, attached to nothing: its datum and its
/// body. `n` counts the objects the test makes.
pub(super) fn put_object(m: &mut FakeGuest, n: u32, kind: u8, placement: u16, at: [f32; 3]) -> (u32, Body) {
    let (datum, header) = fake::push(m, &Datums::<Header>::at(OBJECTS));
    let body = BODIES + (2 + n) * 0x400;
    m.map(body, 0x400);
    header.set_body(m, body).unwrap();
    header.set_kind(m, kind).unwrap();
    m.put_u16(body + Object::PLACEMENT_INDEX.offset, placement);
    let body = Body::at(body);
    body.set_parent(m, None).unwrap();
    body.set_position(m, at).unwrap();
    (datum.raw(), body)
}

const NAMED: &str = r#"
rules "Named" 1
type slayer
label site: zones at least 1 = "territory"
label big_door: object
global var x: fixed = 0.0
global var entered: int = 0
global var left: int = 0
global var is_door: int = 0
on enter(site z, o) {
    entered = entered + 1
    if o == big_door { is_door = is_door + 1 }
}
on leave(site z, o) { left = left + 1 }
on tick { x = big_door.position.x }
"#;

/// The scenario's `Big_Door` is `big_door` to a script. Its handle is the
/// placement's, so it reads the object that is there now, and an area says
/// it entered and left as the same thing.
#[test]
fn a_script_finds_the_levels_door_by_its_name() {
    let ir = ::rules::compile(NAMED).unwrap();
    assert_eq!(host_refusal(&ir), None);
    let flags = [([0.0, 0.0, 0.0], TERRITORY, 0)];
    let (mut m, s, _) = world(&ir, &flags, [[50.0, 0.0, 0.0], [60.0, 0.0, 0.0]]);
    put_names(&mut m, &[("Big_Door", MACHINE, 4), ("other", MACHINE, 5)]);
    let (door, body) = put_object(&mut m, 0, MACHINE, 4, [12.0, 0.0, 0.0]);
    let line = s.lock().start(&m, false);
    assert!(s.lock().state().running, "{line}");
    let handle = {
        let r = s.lock();
        let table = &r.running().unwrap().table;
        let handle = table.labelled("big_door")[0].object;
        assert_eq!(objects::named(&m, table, door), handle);
        handle
    };
    assert_eq!(objects::live(&m, handle), Some(door));
    assert_eq!(objects::live(&m, door), Some(door), "a datum is itself");

    tick(&s, &mut m, 1);
    assert_eq!((global(&s, "x"), global(&s, "entered")), (12 << 16, 0));
    body.set_position(&mut m, [0.2, 0.0, 0.2]).unwrap();
    tick(&s, &mut m, 2);
    tick(&s, &mut m, 3);
    assert_eq!((global(&s, "entered"), global(&s, "is_door")), (1, 1), "told once, as the door");
    body.set_position(&mut m, [9.0, 0.0, 0.0]).unwrap();
    tick(&s, &mut m, 4);
    assert_eq!(global(&s, "left"), 1);
}

/// A map with no object of that name does not start the script, by the
/// label's own text.
#[test]
fn a_level_without_the_named_door_is_refused_by_the_label() {
    let ir = ::rules::compile(NAMED).unwrap();
    let flags = [([0.0, 0.0, 0.0], TERRITORY, 0)];
    let (mut m, s, _) = world(&ir, &flags, [[50.0, 0.0, 0.0], [60.0, 0.0, 0.0]]);
    put_names(&mut m, &[("other", MACHINE, 5)]);
    let line = s.lock().start(&m, false);
    assert!(line.contains("big_door"), "{line}");
    assert!(s.lock().running().is_none());
}

const LEVER: &str = r#"
rules "Lever" 1
type slayer
label lever: object
global var presses: int = 0
global var lever_presses: int = 0
global var by: player? = none
on press(p, o) {
    presses = presses + 1
    if o == lever {
        lever_presses = lever_presses + 1
        by = p
    }
}
"#;

/// A press is told on the host with the player who made it, a client's
/// included, and the control by its label. A control with no label is a
/// press of something else.
#[test]
fn a_pressed_switch_is_told_by_its_name_and_its_player() {
    const CONTROL: u8 = 8;
    let ir = ::rules::compile(LEVER).unwrap();
    assert_eq!(host_refusal(&ir), None);
    let (mut m, s, units) = world(&ir, &[], [[0.0; 3]; 2]);
    put_names(&mut m, &[("Lever", CONTROL, 2)]);
    let (lever, _) = put_object(&mut m, 0, CONTROL, 2, [1.0, 0.0, 0.0]);
    let (other, _) = put_object(&mut m, 1, CONTROL, 3, [2.0, 0.0, 0.0]);
    // The network's device event names the client's unit, whose player
    // `CONTROL_PRESS`'s observer reads.
    let client = u32::from(1u16) | 0x8001_0000;
    m.put_u32(super::world::body_of(1).addr + crate::rules::objectives::UNIT_PLAYER, client);
    let player = crate::rules::objectives::player_of_unit(&m, units[1]).unwrap();
    assert_eq!(player, 1);
    let line = s.lock().start(&m, false);
    assert!(s.lock().state().running, "{line}");
    s.lock().press(&m, player, lever);
    s.lock().press(&m, 0, other);
    assert_eq!((global(&s, "presses"), global(&s, "lever_presses"), global(&s, "by")), (2, 1, 1));
}
