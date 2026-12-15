use super::*;
use crate::halo::{Fpu, callback};
use crate::mem::Words;
use std::collections::HashMap;

struct Mem(HashMap<u32, u32>);

impl Words for Mem {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.get(&addr).copied()
    }
}

const FPU: Fpu = Fpu { mxcsr: 0x1f80, control: 0x027f };
const VEHICLE: u8 = 1;
const BIPED: u8 = 0;
/// The definitions the tests' filter tells apart (the engine reads no format).
const GAME_A: u32 = 0xe001_0001;
const OTHER: u32 = 0xe002_0002;

const COMPONENT_HEADER: u32 = 0x1000;
const COMPONENT_DATA: u32 = 0x1100;
const OBJECT_HEADER: u32 = 0x2000;
const OBJECT_DATA: u32 = 0x2100;
const OBJECTS: u32 = 0x2400;
const EVENT: u32 = 0x9000;

/// A world with the two tables, no body yet.
fn world() -> Mem {
    let mut m = HashMap::new();
    m.insert(COMPONENTS, COMPONENT_HEADER);
    m.insert(COMPONENT_HEADER + 0x44, COMPONENT_DATA);
    m.insert(OBJECT_HEADERS, OBJECT_HEADER);
    m.insert(OBJECT_HEADER + 0x44, OBJECT_DATA);
    Mem(m)
}

/// An object `index` of `kind` and `definition`, its component `index`,
/// and a rigid body at `entity` that names the component.
fn owned(m: &mut Mem, index: u32, kind: u8, definition: u32, entity: u32) {
    let component = COMPONENT_DATA + index * 0xa0;
    let header = OBJECT_DATA + index * 12;
    let object = OBJECTS + index * 0x40;
    m.0.insert(component + 8, index);
    m.0.insert((header + 3) & !3, u32::from(kind) << 24);
    m.0.insert(header + 8, object);
    m.0.insert(object, definition);
    let props = entity + 0x200;
    m.0.insert(entity + 0x30, props);
    m.0.insert(entity + 0x34, 1);
    m.0.insert(props, 0x2001);
    m.0.insert(props + 4, index);
}

/// A rigid body with no properties: the structure.
fn structure(m: &mut Mem, entity: u32) {
    m.0.insert(entity + 0x34, 0);
}

/// A collidable at `entity + 0x100` that is a root whose entity is `entity`.
fn collidable(m: &mut Mem, entity: u32) -> u32 {
    let c = entity + 0x100;
    m.0.insert(c + 0x0c, 0);
    m.0.insert(c + 0x18, 1);
    m.0.insert(c + 0x20, entity);
    c
}

/// Rejects a pair of the structure and a vehicle of `GAME_A`.
struct Refuses(&'static str);

impl ContactFilter for Refuses {
    fn name(&self) -> &'static str {
        self.0
    }

    fn rejects(&self, a: Body, b: Body, _: &Journal) -> bool {
        let vehicle = |x: Body| matches!(x, Body::Object { kind: VEHICLE, definition: GAME_A, .. });
        (a == Body::Structure && vehicle(b)) || (b == Body::Structure && vehicle(a))
    }
}

fn filters() -> ContactFilters {
    let mut f = ContactFilters::default();
    f.register(Arc::new(Refuses("a")));
    f
}

const A: u32 = 0x4000;
const B: u32 = 0x5000;

#[test]
fn filter_tag_reads_check_slot_group_salt_and_address() {
    let mut m = world();
    m.0.extend([
        (0x0054_7f00, 0x6000),
        (0x6018, 2),
        (0x004e_3b44, 0x7000),
        (0x7010, u32::from_be_bytes(*b"vehi")),
        (0x7014, GAME_A),
        (0x7018, 0x8000),
    ]);
    let mut j = Journal::new(&m);
    assert_eq!(tag_data(&j, GAME_A, *b"vehi"), Some(0x8000));
    assert_eq!(tag_data(&j, GAME_A, *b"bipd"), None);
    assert_eq!(tag_data(&j, GAME_A ^ 0x10000, *b"vehi"), None);
    j.put(0x6018, 1).unwrap();
    assert_eq!(tag_data(&j, GAME_A, *b"vehi"), None);
    j.put(0x6018, 2).unwrap();
    j.put(0x7018, 0).unwrap();
    assert_eq!(tag_data(&j, GAME_A, *b"vehi"), None);
}

#[test]
fn a_body_with_no_owner_is_the_structure_and_an_owned_one_is_its_object() {
    let mut m = world();
    structure(&mut m, A);
    owned(&mut m, 3, VEHICLE, GAME_A, B);
    let j = Journal::new(&m);
    assert_eq!(classify(&j, A), Ok(Body::Structure));
    assert_eq!(classify(&j, B), Ok(Body::Object { kind: VEHICLE, definition: GAME_A, address: OBJECTS + 3 * 0x40 }));
}

#[test]
fn an_explicit_none_is_unowned_but_a_missing_object_is_unreadable() {
    let mut m = world();
    owned(&mut m, 0, VEHICLE, GAME_A, A);
    m.0.insert(A + 0x204, u32::MAX);
    assert_eq!(classify(&Journal::new(&m), A), Ok(Body::Structure));
    owned(&mut m, 0, VEHICLE, GAME_A, A);
    m.0.insert(OBJECT_DATA + 8, 0);
    // The guest can answer a bad read with zero. Never ask for the
    // definition at the null address even when that read would succeed.
    m.0.insert(0, 0);
    assert_eq!(classify(&Journal::new(&m), A), Err(Fallback::Memory));
    m.0.insert(COMPONENT_DATA + 8, u32::MAX);
    assert_eq!(classify(&Journal::new(&m), A), Err(Fallback::Memory));
}

#[test]
fn an_owner_of_component_zero_is_not_the_structure() {
    let mut m = world();
    owned(&mut m, 0, BIPED, OTHER, A);
    let j = Journal::new(&m);
    assert_eq!(classify(&j, A), Ok(Body::Object { kind: BIPED, definition: OTHER, address: OBJECTS }));
}

#[test]
fn a_vehicle_against_the_structure_is_refused_in_either_order() {
    let mut m = world();
    structure(&mut m, A);
    owned(&mut m, 1, VEHICLE, GAME_A, B);
    let j = Journal::new(&m);
    assert_eq!(rejects_with(&filters(), &j, A, B), Ok(true));
    assert_eq!(rejects_with(&filters(), &j, B, A), Ok(true));
}

#[test]
fn a_vehicle_against_an_object_is_not_refused() {
    let mut m = world();
    owned(&mut m, 1, VEHICLE, GAME_A, A);
    owned(&mut m, 2, VEHICLE, GAME_A, B);
    owned(&mut m, 4, BIPED, OTHER, 0x6000);
    let j = Journal::new(&m);
    assert_eq!(rejects_with(&filters(), &j, A, B), Ok(false), "vehicle against vehicle");
    assert_eq!(rejects_with(&filters(), &j, A, 0x6000), Ok(false), "vehicle against biped");
}

#[test]
fn another_games_vehicle_and_the_structures_other_objects_are_not_refused() {
    let mut m = world();
    structure(&mut m, A);
    owned(&mut m, 1, VEHICLE, OTHER, B);
    owned(&mut m, 2, BIPED, GAME_A, 0x6000);
    let j = Journal::new(&m);
    assert_eq!(rejects_with(&filters(), &j, A, B), Ok(false), "a definition the filter does not claim");
    assert_eq!(rejects_with(&filters(), &j, A, 0x6000), Ok(false), "a biped");
}

#[test]
fn with_no_filter_nothing_is_read() {
    // The world holds no tables: any read would be a decline.
    let m = Mem(HashMap::new());
    let j = Journal::new(&m);
    assert_eq!(rejects_with(&ContactFilters::default(), &j, A, B), Ok(false));
}

#[test]
fn a_second_registration_of_a_name_is_ignored() {
    struct Never;
    impl ContactFilter for Never {
        fn name(&self) -> &'static str {
            "a"
        }
        fn rejects(&self, _: Body, _: Body, _: &Journal) -> bool {
            false
        }
    }
    let mut f = filters();
    f.register(Arc::new(Never));
    assert_eq!(f.0.len(), 1);
    assert!(f.rejects(Body::Structure, Body::Object { kind: VEHICLE, definition: GAME_A, address: OBJECTS }, &Journal::new(&world())));
}

/// The listener marks the event rejected for a refused pair and leaves it
/// alone for another (the registry is process-wide: this filter refuses
/// only `GAME_A`'s vehicles, which no other test builds).
#[test]
fn the_listener_rejects_a_refused_contact_and_only_that() {
    register(Arc::new(Refuses("listener-test")));
    let mut m = world();
    structure(&mut m, A);
    owned(&mut m, 1, VEHICLE, GAME_A, B);
    let (ca, cb) = (collidable(&mut m, A), collidable(&mut m, B));
    m.0.insert(EVENT + 0x08, ca);
    m.0.insert(EVENT + 0x0c, cb);
    m.0.insert(EVENT + 0x20, 0);
    let mut j = Journal::new(&m);
    assert_eq!(refuses_event(&j, EVENT), Ok(true), "the guest listener's hook");
    assert_eq!(callback::listener(&mut j, FPU, 0, EVENT, 0x8000), Ok(()));
    assert_eq!(j.get(EVENT + 0x20), Some(1), "the structure against the vehicle");
    assert_eq!(refuses_event(&j, EVENT), Ok(false), "already rejected");

    // The same body as a Halo 2 vehicle: the pair is left to Havok, and the
    // listener goes on (and declines for the world this test does not build).
    let mut m = world();
    structure(&mut m, A);
    owned(&mut m, 1, VEHICLE, OTHER, B);
    let (ca, cb) = (collidable(&mut m, A), collidable(&mut m, B));
    m.0.insert(EVENT + 0x08, ca);
    m.0.insert(EVENT + 0x0c, cb);
    m.0.insert(EVENT + 0x20, 0);
    let mut j = Journal::new(&m);
    assert_eq!(refuses_event(&j, EVENT), Ok(false));
    let _ = callback::listener(&mut j, FPU, 0, EVENT, 0x8000);
    assert_eq!(j.get(EVENT + 0x20), Some(0), "not rejected");
}
