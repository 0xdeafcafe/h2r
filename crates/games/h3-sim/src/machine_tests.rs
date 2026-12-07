//! The machine rules against hand-worked branches of the routines they
//! port (docs/engine/sim-objects/devices.md, "Slice 6"). Synthetic numbers;
//! no tag or map is read.

use crate::machine::door_flags::*;
use crate::machine::*;
use sim_objects::machine_rules::{Crosser, DoorFacts, DoorObstacle, MachineRulesSet, MobileObject, ObstacleDef, Plane};
use sim_tags::device::machine_flags as mf;

const OBSTACLE_WHEN_CLOSED: u16 = mf::PATHFINDING_OBSTACLE | mf::BUT_NOT_WHEN_OPEN;

fn def(flags: u16, machine_type: u16) -> ObstacleDef {
    ObstacleDef { flags, machine_type }
}

fn door() -> DoorFacts {
    DoorFacts { position: 0.5, power: 1.0, flags: 0, origin: [0.0; 3], radius: 1.0, has_mover: true }
}

fn run(d: &ObstacleDef, f: &DoorFacts) -> (DoorObstacle, u32) {
    let mut asked = 0;
    let got = door_obstacle(d, f, &mut || {
        asked += 1;
        true
    });
    (got, asked)
}

#[test]
fn a_machine_without_the_obstacle_bit_is_skipped() {
    for flags in [0, mf::BUT_NOT_WHEN_OPEN, mf::ELEVATOR, mf::H3_NOT_PATHFINDING_MOBILE] {
        assert_eq!(run(&def(flags, DOOR), &door()), (DoorObstacle::Skip, 0), "{flags:#x}");
    }
}

#[test]
fn an_obstacle_without_the_second_bit_leaves_the_flag_to_the_caller() {
    assert_eq!(run(&def(mf::PATHFINDING_OBSTACLE, DOOR), &door()), (DoorObstacle::Unset, 0));
    let closed = DoorFacts { position: 0.0, ..door() };
    assert_eq!(run(&def(mf::PATHFINDING_OBSTACLE, DOOR), &closed), (DoorObstacle::Unset, 0), "closed or not");
}

#[test]
fn a_platform_or_gear_leaves_the_flag_to_the_caller() {
    let closed = DoorFacts { position: 0.0, ..door() };
    for t in [1, 2] {
        assert_eq!(run(&def(OBSTACLE_WHEN_CLOSED, t), &closed), (DoorObstacle::Unset, 0), "type {t}");
    }
}

#[test]
fn a_closed_door_blocks_without_asking_the_crossing_question() {
    let closed = DoorFacts { position: 0.0, ..door() };
    assert_eq!(run(&def(OBSTACLE_WHEN_CLOSED, DOOR), &closed), (DoorObstacle::Blocking(true), 0));
    // Closed beats every other gate.
    let shut = DoorFacts { position: 0.0, flags: CROSSING_OFF, power: 0.0, has_mover: false, ..door() };
    assert_eq!(run(&def(OBSTACLE_WHEN_CLOSED, DOOR), &shut), (DoorObstacle::Blocking(true), 0));
}

#[test]
fn an_open_door_asks_the_crossing_question_and_takes_its_answer() {
    assert_eq!(run(&def(OBSTACLE_WHEN_CLOSED, DOOR), &door()), (DoorObstacle::Blocking(true), 1));
    let mut asked = 0;
    let got = door_obstacle(&def(OBSTACLE_WHEN_CLOSED, DOOR), &door(), &mut || {
        asked += 1;
        false
    });
    assert_eq!((got, asked), (DoorObstacle::Blocking(false), 1));
}

#[test]
fn an_open_door_asks_nothing_when_a_gate_fails() {
    let d = def(OBSTACLE_WHEN_CLOSED, DOOR);
    for f in [
        DoorFacts { flags: CROSSING_OFF, ..door() },
        DoorFacts { power: 0.0, ..door() },
        DoorFacts { power: -1.0, ..door() },
        DoorFacts { has_mover: false, ..door() },
    ] {
        assert_eq!(run(&d, &f), (DoorObstacle::Unset, 0), "{f:?}");
    }
    // Other placement bits do not gate the question.
    let f = DoorFacts { flags: BLOCKS_ALL | BLOCKS_HOLDERS | REFUSES_HOLDERS, ..door() };
    assert_eq!(run(&d, &f).1, 1);
}

#[test]
fn only_the_automatic_operation_bit_maps_into_the_door_word() {
    assert_eq!(door_flags_of_word(0), 0);
    assert_eq!(door_flags_of_word(1), CROSSING_OFF);
    // The sleep bit, the format code and the other placement bits do not.
    assert_eq!(door_flags_of_word(0x40 | 0x300 | 0x3e), 0);
    assert_eq!(door_flags_of_word(0x341), CROSSING_OFF);
}

#[test]
fn the_surface_filter_follows_the_blocking_flag() {
    assert!(surface_considered(false, 0));
    assert!(surface_considered(false, SURFACE_DOOR));
    assert!(!surface_considered(true, 0));
    assert!(!surface_considered(true, 0x6));
    assert!(surface_considered(true, SURFACE_DOOR));
    assert!(surface_considered(true, 0xffff));
}

#[test]
fn the_sphere_gate_is_the_squared_distance_against_the_squared_radii() {
    let d = DoorFacts { origin: [1.0, 2.0, 3.0], radius: 1.5, ..door() };
    // Distance 5 (3, 4, 0 off the origin) against radii 1.5 + 3.5.
    assert!(in_reach(&d, [4.0, 6.0, 3.0], 3.5), "touching counts");
    assert!(!in_reach(&d, [4.0, 6.0, 3.0], 3.4));
    assert!(in_reach(&d, [1.0, 2.0, 3.0], 0.0), "on the centre");
    // The z offset counts.
    assert!(!in_reach(&d, [1.0, 2.0, 9.0], 1.0));
    assert!(in_reach(&d, [1.0, 2.0, 9.0], 4.5));
}

fn plane() -> Plane {
    Plane { point: [10.0, 0.0, 0.0], normal: [1.0, 0.0, 0.0] }
}

fn walker() -> Crosser {
    Crosser { body_type: 0, header_type: 0, position: [9.0, 0.0, 0.0], word_17c: u32::MAX, ..Crosser::default() }
}

fn closed(flags: u32) -> DoorFacts {
    DoorFacts { position: 0.0, flags, ..door() }
}

#[test]
fn the_crossing_question_needs_a_crosser_and_a_door_that_answers() {
    assert!(!crossing(&door(), &plane(), &[]), "nobody");
    assert!(crossing(&door(), &plane(), &[walker()]));
    let off = DoorFacts { flags: CROSSING_OFF, ..door() };
    assert!(!crossing(&off, &plane(), &[walker()]), "bit 0 ends it");
}

#[test]
fn only_bipeds_vehicles_and_giants_cross() {
    for t in 0..40u8 {
        let c = Crosser { body_type: t, header_type: 0, ..walker() };
        let counts = matches!(t, 0 | 1 | 12);
        assert_eq!(crossing(&door(), &plane(), &[c]), counts, "body type {t}");
    }
}

#[test]
fn a_vehicle_crosses_only_with_its_definitions_bit() {
    let v = Crosser { body_type: 1, header_type: 1, def_vehicle_flags: 0, ..walker() };
    assert!(!crossing(&door(), &plane(), &[v]));
    assert!(crossing(&door(), &plane(), &[Crosser { def_vehicle_flags: 0x2, ..v }]));
    assert!(!crossing(&door(), &plane(), &[Crosser { def_vehicle_flags: 0xfd, ..v }]));
    // The definition word is read for vehicles only.
    assert!(crossing(&door(), &plane(), &[Crosser { header_type: 0, ..v }]));
}

#[test]
fn the_body_and_definition_no_crossing_bits_drop_a_crosser() {
    assert!(!crossing(&door(), &plane(), &[Crosser { word_114: 0x4, ..walker() }]));
    assert!(!crossing(&door(), &plane(), &[Crosser { def_flags: 0x4000, ..walker() }]));
    assert!(crossing(&door(), &plane(), &[Crosser { word_114: !0x4, def_flags: !0x4000, ..walker() }]));
}

#[test]
fn a_closed_blocking_door_drops_a_crosser_in_front_of_the_plane() {
    let front = Crosser { position: [11.0, 0.0, 0.0], ..walker() };
    let behind = Crosser { position: [9.0, 0.0, 0.0], ..walker() };
    let on = Crosser { position: [10.0, 5.0, 5.0], ..walker() };
    assert!(!crossing(&closed(BLOCKS_ALL), &plane(), &[front]));
    assert!(crossing(&closed(BLOCKS_ALL), &plane(), &[behind]));
    assert!(crossing(&closed(BLOCKS_ALL), &plane(), &[on]), "on the plane is not in front");
    // Not blocking, or not closed: the plane is not asked.
    assert!(crossing(&closed(0), &plane(), &[front]));
    let open = DoorFacts { position: 0.25, flags: BLOCKS_ALL, ..door() };
    assert!(crossing(&open, &plane(), &[front]));
}

#[test]
fn the_plane_dot_uses_all_three_axes() {
    let p = Plane { point: [1.0, 2.0, 3.0], normal: [0.0, 0.0, 1.0] };
    let above = Crosser { position: [-5.0, -5.0, 3.5], ..walker() };
    let below = Crosser { position: [-5.0, -5.0, 2.5], ..walker() };
    assert!(!crossing(&closed(BLOCKS_ALL), &p, &[above]));
    assert!(crossing(&closed(BLOCKS_ALL), &p, &[below]));
    let p = Plane { point: [0.0; 3], normal: [0.0, -1.0, 0.0] };
    let c = Crosser { position: [0.0, -2.0, 0.0], ..walker() };
    assert!(!crossing(&closed(BLOCKS_ALL), &p, &[c]), "a negative normal faces the other way");
}

#[test]
fn the_holders_bit_blocks_only_a_crosser_with_a_set_word() {
    let holder = Crosser { word_17c: 7, position: [11.0, 0.0, 0.0], ..walker() };
    let free = Crosser { position: [11.0, 0.0, 0.0], ..walker() };
    // Bit 3: a closed door blocks a holder in front, not a free crosser.
    assert!(!crossing(&closed(BLOCKS_HOLDERS), &plane(), &[holder]));
    assert!(crossing(&closed(BLOCKS_HOLDERS), &plane(), &[free]));
    // Bit 7: a holder never crosses, open or closed, in front or behind.
    assert!(!crossing(&DoorFacts { flags: REFUSES_HOLDERS, ..door() }, &plane(), &[Crosser { position: [9.0, 0.0, 0.0], ..holder }]));
    assert!(!crossing(&DoorFacts { flags: REFUSES_HOLDERS, ..door() }, &plane(), &[holder]));
    assert!(crossing(&DoorFacts { flags: REFUSES_HOLDERS, ..door() }, &plane(), &[free]));
}

#[test]
fn one_crosser_left_makes_the_answer_true() {
    let front = Crosser { position: [11.0, 0.0, 0.0], ..walker() };
    let behind = Crosser { position: [9.0, 0.0, 0.0], ..walker() };
    assert!(!crossing(&closed(BLOCKS_ALL), &plane(), &[front, front]));
    assert!(crossing(&closed(BLOCKS_ALL), &plane(), &[front, behind, front]));
}

#[test]
fn a_crate_is_mobile() {
    assert_eq!(pathfinding_mobile(MobileObject::Crate), Some(true));
}

#[test]
fn a_machine_is_mobile_when_it_is_not_a_door_and_lacks_bit_4() {
    for (t, want) in [(0, false), (1, true), (2, true)] {
        assert_eq!(pathfinding_mobile(MobileObject::Machine(def(0, t))), Some(want), "type {t}");
        // Halo 2's three bits do not change it.
        assert_eq!(pathfinding_mobile(MobileObject::Machine(def(mf::SHARED, t))), Some(want), "type {t}");
        // The other Halo 3 bits do not either.
        let other = mf::H3_PORTAL_BLOCKER | mf::H3_DEFAULT_OCCLUSION_BOUNDS;
        assert_eq!(pathfinding_mobile(MobileObject::Machine(def(other, t))), Some(want), "type {t}");
    }
}

#[test]
fn a_machine_with_bit_4_and_any_other_object_have_no_answer() {
    for t in [0, 1, 2] {
        let d = def(mf::H3_NOT_PATHFINDING_MOBILE, t);
        assert_eq!(pathfinding_mobile(MobileObject::Machine(d)), None, "type {t}");
    }
    assert_eq!(pathfinding_mobile(MobileObject::Other), None);
}

#[test]
fn the_rules_serve_only_a_machine_marked_halo_3() {
    let mut set = MachineRulesSet::default();
    crate::seam::register_machines_in(&mut set);
    let h3 = u32::from(sim_tags::formats::TagFormat::Halo3.code()) << sim_objects::machine_slots::FORMAT_SHIFT;
    let h1 = u32::from(sim_tags::formats::TagFormat::Halo1.code()) << sim_objects::machine_slots::FORMAT_SHIFT;
    assert!(set.for_word(h3 | 0x40).is_some());
    assert!(set.for_word(0x40).is_none(), "a Halo 2 machine keeps Halo 2's behaviour");
    assert!(set.for_word(h1).is_none());
    let rules = set.for_word(h3).unwrap();
    assert_eq!(rules.pathfinding_mobile(MobileObject::Crate), Some(true));
    assert_eq!(rules.door_obstacle(&def(0, DOOR), &door(), &mut || true), DoorObstacle::Skip);
}
