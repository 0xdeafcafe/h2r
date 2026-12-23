//! The drops over a fake game: the tag table and the game globals, one multiplayer globals tag
//! with its lists, and players on units.

use guest_layout::datum::layout as dl;
use guest_layout::handle::DatumHandle;
use guest_layout::object::Object;
use guest_layout::points::{GLOBALS_TAG, OBJECTS, PLAYERS};
use guest_layout::tags::{TAG_ENTRIES_GLOBAL, TAG_INDEX_GLOBAL};
use guest_layout::testing::FakeGuest;
use guest_layout::view::{Vec3, objects};

use super::*;

const fn group(c: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*c)
}

const MULG: u32 = group(b"mulg");
const WEAP: u32 = group(b"weap");
const VEHI: u32 = group(b"vehi");
const EQIP: u32 = group(b"eqip");

const INDEX: u32 = 0x0070_0000;
const ENTRIES: u32 = 0x0070_1000;
const GROUPS: u32 = 0x0070_2000;
const MATG: u32 = 0x0070_3000;
const RUNTIME: u32 = 0x0070_4000;
const LISTS: u32 = 0x0070_5000;
const DEFS: u32 = 0x0071_0000;
const DEF_STRIDE: u32 = 0x400;

const PLAYERS_H: u32 = 0x0060_0000;
const OBJECTS_H: u32 = 0x0061_0000;
const PLAYER_DATA: u32 = 0x0062_0000;
const OBJECT_DATA: u32 = 0x0063_0000;
const BODY: u32 = 0x0064_0000;
const VEHICLE_BODY: u32 = 0x0064_1000;
const PLAYER_STRIDE: u32 = 0x21c;
const UNIT: u32 = 0xe001_0000;
const VEHICLE: u32 = 0xe002_0001;

/// Where the vehicle's node matrices are in its body, and the node the unit rides.
const NODES_AT: u32 = 0x200;
const SEAT_NODE: u32 = 2;

/// A tag of the fake map.
#[derive(Clone, Copy)]
struct Def {
    group: u32,
    /// The definition's bounding radius.
    radius: f32,
    /// A vehicle's powered seats.
    seats: i32,
}

const fn weapon(radius: f32) -> Def {
    Def { group: WEAP, radius, seats: 0 }
}

const fn vehicle(radius: f32, seats: i32) -> Def {
    Def { group: VEHI, radius, seats }
}

/// The tag in slot `slot`: slot 0 is the multiplayer globals.
fn datum(slot: u32) -> u32 {
    0x7a00_0000 | slot
}

/// The fake map's tags (the multiplayer globals first), the game globals naming them, and a player
/// on a biped at (10, 20, 30) facing +y, upright.
fn game(defs: &[Def]) -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(0x004e_0000, 0x1_0000);
    g.map(INDEX, 0x1_0000);
    g.map(DEFS, 0x2_0000);
    for a in [PLAYERS_H, OBJECTS_H, PLAYER_DATA, OBJECT_DATA, BODY, VEHICLE_BODY] {
        g.map(a, 0x1000);
    }
    // The tags: the multiplayer globals, then the map's.
    let mut all = vec![Def { group: MULG, radius: 0.0, seats: 0 }];
    all.extend_from_slice(defs);
    g.put_u32(TAG_INDEX_GLOBAL, INDEX).put_u32(TAG_ENTRIES_GLOBAL, ENTRIES);
    g.put_u32(INDEX, GROUPS).put_u32(INDEX + 4, 7).put_u32(INDEX + 0x18, all.len() as u32);
    // The groups, in the order the game's search needs: each with its parent and grandparent.
    let none = u32::MAX;
    let item = group(b"item");
    let obje = group(b"obje");
    let unit = group(b"unit");
    for (i, (g0, p, gp)) in [
        (EQIP, item, obje),
        (item, obje, none),
        (MULG, none, none),
        (obje, none, none),
        (unit, obje, none),
        (VEHI, unit, obje),
        (WEAP, item, obje),
    ]
    .into_iter()
    .enumerate()
    {
        let at = GROUPS + 12 * i as u32;
        g.put_u32(at, g0).put_u32(at + 4, p).put_u32(at + 8, gp);
    }
    for (slot, d) in all.iter().enumerate() {
        let slot = slot as u32;
        let entry = ENTRIES + 16 * slot;
        let data = DEFS + DEF_STRIDE * slot;
        g.put_u32(entry, d.group).put_u32(entry + 4, datum(slot)).put_u32(entry + 8, data).put_u32(entry + 12, DEF_STRIDE);
        g.put_f32(data + 4, d.radius).put_u32(data + 0x1b8, d.seats as u32);
    }
    // The game globals name the multiplayer globals (slot 0), whose one runtime element holds the
    // lists at LISTS.
    g.put_u32(GLOBALS_TAG.base, MATG).put_u32(MATG + 0x16c, datum(0));
    g.put_u32(DEFS + 8, 1).put_u32(DEFS + 0xc, RUNTIME);
    g.put_u32(RUNTIME + 0x6c, LISTS).put_u32(RUNTIME + 0x74, LISTS + 0x100);
    // The player (datum slot 0) on a biped at (10, 20, 30) facing +y; a vehicle in the second
    // object slot, at (100, 200, 300) facing -x.
    g.put_u32(PLAYERS.base, PLAYERS_H).put_u32(OBJECTS.base, OBJECTS_H);
    for (h, size, data, high) in [(PLAYERS_H, PLAYER_STRIDE, PLAYER_DATA, 1), (OBJECTS_H, 0xc, OBJECT_DATA, 2)] {
        g.put_u32(h + dl::ELEMENT_SIZE, size).put_u32(h + dl::HIGH_WATER, high).put_u32(h + dl::DATA, data);
    }
    g.put_u16(PLAYER_DATA, 0xe0ff).put_u32(PLAYER_DATA + 0x2c, UNIT);
    g.put_u16(OBJECT_DATA, 0xe001).put_u8(OBJECT_DATA + 3, objects::BIPED).put_u32(OBJECT_DATA + 8, BODY);
    g.put_u16(OBJECT_DATA + 12, 0xe002).put_u8(OBJECT_DATA + 12 + 3, objects::VEHICLE).put_u32(OBJECT_DATA + 12 + 8, VEHICLE_BODY);
    body(&mut g, BODY, [10.0, 20.0, 30.0], [0.0, 1.0, 0.0]);
    body(&mut g, VEHICLE_BODY, [100.0, 200.0, 300.0], [-1.0, 0.0, 0.0]);
    g
}

/// A body at `at` facing `forward`, upright, with no parent.
fn body(g: &mut FakeGuest, at: u32, position: Vec3, forward: Vec3) {
    g.put_u32(at + objects::Body::PARENT, u32::MAX);
    for i in 0..3 {
        g.put_f32(at + objects::Body::POSITION + 4 * i, position[i as usize]);
        g.put_f32(at + objects::Body::FORWARD + 4 * i, forward[i as usize]);
        g.put_f32(at + objects::Body::UP + 4 * i, if i == 2 { 1.0 } else { 0.0 });
    }
}

/// The unit seated in the vehicle: attached to node [`SEAT_NODE`] of its [`NODES_AT`] matrices (four
/// nodes), whose matrix turns a quarter to the left (the x axis goes to +y, the y axis to -x) and
/// moves by (5, 6, 7), with scale `scale`. The unit's own place is relative to the node: (2, 0, 1),
/// facing +x, upright.
fn seat_the_unit(g: &mut FakeGuest, scale: f32) {
    g.put_u32(BODY + objects::Body::PARENT, VEHICLE).put_u8(BODY + Object::PARENT_NODE.offset, SEAT_NODE as u8);
    g.put_u32(BODY + objects::Body::POSITION, 2.0f32.to_bits()).put_f32(BODY + objects::Body::POSITION + 4, 0.0);
    g.put_f32(BODY + objects::Body::POSITION + 8, 1.0);
    g.put_f32(BODY + objects::Body::FORWARD, 1.0).put_f32(BODY + objects::Body::FORWARD + 4, 0.0);
    g.put_f32(BODY + objects::Body::FORWARD + 8, 0.0);
    g.put_u16(VEHICLE_BODY + Object::NODES_SIZE.offset, 4 * NODE_SIZE as u16);
    g.put_u16(VEHICLE_BODY + Object::NODES_OFFSET.offset, NODES_AT as u16);
    let node = VEHICLE_BODY + NODES_AT + SEAT_NODE * NODE_SIZE;
    g.put_f32(node, scale);
    for (at, v) in [
        (NODE_X, [0.0, 1.0, 0.0]),
        (NODE_Y, [-1.0, 0.0, 0.0]),
        (NODE_Z, [0.0, 0.0, 1.0]),
        (NODE_TRANSLATION, [5.0, 6.0, 7.0]),
    ] {
        for (i, c) in v.iter().enumerate() {
            g.put_f32(node + at + 4 * i as u32, *c);
        }
    }
}

/// A block of tag references at `at`: the count, the elements' address and the elements (a group,
/// then the datum; `NONE` for an empty entry).
fn block(g: &mut FakeGuest, count_at: u32, elements: u32, tags: &[u32]) {
    g.put_u32(count_at, tags.len() as u32).put_u32(count_at + 4, elements);
    for (i, t) in tags.iter().enumerate() {
        let at = elements + 8 * i as u32;
        g.put_u32(at, if *t == u32::MAX { u32::MAX } else { WEAP }).put_u32(at + 4, *t);
    }
}

fn weapons_list(g: &mut FakeGuest, tags: &[u32]) {
    block(g, RUNTIME + 0x68, LISTS, tags);
}

fn vehicles_list(g: &mut FakeGuest, tags: &[u32]) {
    block(g, RUNTIME + 0x70, LISTS + 0x100, tags);
}

const NONE: u32 = u32::MAX;

fn near(a: Vec3, b: Vec3) {
    for i in 0..3 {
        assert!((a[i] - b[i]).abs() < 1e-3, "{a:?} is not {b:?}");
    }
}

fn handle(raw: u32) -> DatumHandle {
    DatumHandle::from_raw(raw).unwrap()
}

/// What `action` makes.
fn made(g: &FakeGuest, action: Action) -> Plan {
    plan(g, action).unwrap().unwrap_or_else(|why| panic!("{action:?} makes nothing: {why}"))
}

/// Why `action` makes nothing.
fn why(g: &FakeGuest, action: Action) -> Unavailable {
    plan(g, action).unwrap().expect_err("a plan where there should be none")
}

#[test]
fn the_drops_call_the_games_placement_and_object_new() {
    assert_eq!(GUEST_CALLS, &[addr::PLACEMENT_NEW, addr::OBJECT_NEW]);
}

#[test]
fn weapons_ring_the_player_by_the_multiplayer_globals_list() {
    let mut g = game(&[weapon(0.5), weapon(2.0), weapon(1.0)]);
    weapons_list(&mut g, &[datum(1), NONE, datum(2)]);
    let plan = made(&g, Action::AllWeapons);
    // Facing +y: the ring starts at angle zero, along +x. Radius 2.0 + 1.5; an empty entry takes
    // its slot (thirds of a turn) but makes nothing.
    assert_eq!(plan.forward, [0.0, 1.0, 0.0]);
    assert_eq!(plan.up, [0.0, 0.0, 1.0]);
    assert_eq!(plan.drops.len(), 2);
    assert_eq!(plan.drops[0].tag, datum(1));
    near(plan.drops[0].at, [13.5, 20.0, 30.8]);
    assert_eq!(plan.drops[1].tag, datum(2));
    near(plan.drops[1].at, [10.0 - 1.75, 20.0 - 3.5 * 0.866_025_4, 30.8]);
}

#[test]
fn the_ring_starts_at_the_angle_of_atan2_of_forward_x_then_y() {
    let mut g = game(&[weapon(1.0), weapon(1.0)]);
    weapons_list(&mut g, &[datum(1), datum(2)]);
    // Forward +x: atan2(1, 0) is a quarter turn, so the first object is along +y.
    body(&mut g, BODY, [10.0, 20.0, 30.0], [1.0, 0.0, 0.0]);
    let plan = made(&g, Action::AllWeapons);
    near(plan.drops[0].at, [10.0, 22.5, 30.8]);
    // The second is half a turn on.
    near(plan.drops[1].at, [10.0, 17.5, 30.8]);
}

#[test]
fn vehicles_come_from_the_vehicles_list() {
    let mut g = game(&[weapon(9.0), vehicle(3.0, 1)]);
    weapons_list(&mut g, &[datum(1)]);
    vehicles_list(&mut g, &[datum(2)]);
    let plan = made(&g, Action::AllVehicles);
    assert_eq!(plan.drops.len(), 1);
    assert_eq!(plan.drops[0].tag, datum(2));
    // Its own radius, not the weapon's: 3.0 + 1.5 along +x.
    near(plan.drops[0].at, [14.5, 20.0, 30.8]);
}

#[test]
fn a_tag_that_is_no_object_takes_a_slot_and_makes_nothing() {
    let mut g = game(&[weapon(1.0)]);
    // Slot 0 is the multiplayer globals: not an object definition.
    weapons_list(&mut g, &[datum(0), datum(1)]);
    let plan = made(&g, Action::AllWeapons);
    assert_eq!(plan.drops.len(), 1);
    // The second of two: half a turn on, at the radius of the one definition.
    near(plan.drops[0].at, [7.5, 20.0, 30.8]);
}

#[test]
fn a_list_of_no_objects_says_so() {
    let mut g = game(&[weapon(1.0)]);
    weapons_list(&mut g, &[datum(0), NONE]);
    assert_eq!(why(&g, Action::AllWeapons), Unavailable::NoDefinitions(Kind::Weapons));
}

#[test]
fn powerups_are_the_game_globals_block_and_empty_in_retail_maps() {
    let mut g = game(&[Def { group: EQIP, radius: 0.25, seats: 0 }]);
    assert_eq!(why(&g, Action::AllPowerups), Unavailable::Empty(Kind::Powerups));
    // The reason is one a player can read: the map, the list and that the original does the same.
    let said = Unavailable::Empty(Kind::Powerups).to_string();
    assert!(said.contains("no powerups") && said.contains("original"), "{said}");
    // A map that names one: the globals' block, not the multiplayer globals'.
    block(&mut g, MATG + 0x120, LISTS + 0x200, &[datum(1)]);
    let plan = made(&g, Action::AllPowerups);
    assert_eq!(plan.drops.len(), 1);
    assert_eq!(plan.drops[0].tag, datum(1));
    near(plan.drops[0].at, [11.75, 20.0, 30.8]);
}

#[test]
fn without_a_multiplayer_reference_the_maps_own_tags_are_listed() {
    let mut g = game(&[weapon(1.0), vehicle(1.0, 0), weapon(1.0), vehicle(1.0, 2)]);
    g.put_u32(MATG + 0x16c, NONE);
    assert_eq!(weapon_tags(&g).unwrap(), vec![Some(handle(datum(1))), Some(handle(datum(3)))]);
    // Only the vehicles that have a powered seat.
    assert_eq!(vehicle_tags(&g).unwrap(), vec![Some(handle(datum(4)))]);
    // And the commands drop them.
    let plan = made(&g, Action::AllWeapons);
    assert_eq!(plan.drops.iter().map(|d| d.tag).collect::<Vec<_>>(), vec![datum(1), datum(3)]);
    let plan = made(&g, Action::AllVehicles);
    assert_eq!(plan.drops.iter().map(|d| d.tag).collect::<Vec<_>>(), vec![datum(4)]);
}

#[test]
fn a_map_with_no_tags_to_fall_back_on_says_so() {
    let mut g = game(&[vehicle(1.0, 0)]);
    g.put_u32(MATG + 0x16c, NONE);
    // The one vehicle has no powered seat; there are no weapons.
    assert_eq!(why(&g, Action::AllVehicles), Unavailable::NoTags(Kind::Vehicles));
    assert_eq!(why(&g, Action::AllWeapons), Unavailable::NoTags(Kind::Weapons));
}

#[test]
fn the_maps_own_tags_stop_at_sixteen() {
    let mut g = game(&[weapon(1.0); 20]);
    g.put_u32(MATG + 0x16c, NONE);
    let weapons = weapon_tags(&g).unwrap();
    assert_eq!(weapons.len(), 16);
    assert_eq!(weapons[15], Some(handle(datum(16))));
}

#[test]
fn a_multiplayer_reference_that_lists_nothing_does_not_fall_back() {
    let g = game(&[weapon(1.0)]);
    // The lists are empty: the map's weapon is not dropped.
    assert_eq!(why(&g, Action::AllWeapons), Unavailable::Empty(Kind::Weapons));
    assert_eq!(why(&g, Action::AllVehicles), Unavailable::Empty(Kind::Vehicles));
}

#[test]
fn multiplayer_globals_that_are_not_loaded_or_have_no_element_say_so() {
    let mut g = game(&[weapon(1.0)]);
    weapons_list(&mut g, &[datum(1)]);
    g.put_u32(DEFS + 8, 0);
    assert_eq!(why(&g, Action::AllWeapons), Unavailable::MultiplayerGlobalsEmpty);
    // A reference to a tag that is not there (a stale salt).
    g.put_u32(MATG + 0x16c, 0x7b00_0000);
    assert_eq!(why(&g, Action::AllWeapons), Unavailable::MultiplayerGlobalsNotLoaded);
}

#[test]
fn no_game_globals_list_nothing() {
    let mut g = game(&[weapon(1.0)]);
    weapons_list(&mut g, &[datum(1)]);
    g.put_u32(GLOBALS_TAG.base, 0);
    assert_eq!(why(&g, Action::AllWeapons), Unavailable::NoGlobals);
    assert_eq!(why(&g, Action::AllPowerups), Unavailable::NoGlobals);
}

#[test]
fn the_first_player_with_a_unit_is_the_one_ringed() {
    let mut g = game(&[weapon(1.0)]);
    weapons_list(&mut g, &[datum(1)]);
    // A first player with no unit, then the one on the biped.
    g.put_u32(PLAYER_DATA + 0x2c, NONE);
    g.put_u32(PLAYERS_H + dl::HIGH_WATER, 2);
    let second = PLAYER_DATA + PLAYER_STRIDE;
    g.put_u16(second, 0xe0fe).put_u32(second + 0x2c, UNIT);
    assert_eq!(anchor(&g).unwrap().unwrap().origin, [10.0, 20.0, 30.0]);
    // None has one: nothing to ring, and the reason says who is missing.
    g.put_u32(second + 0x2c, NONE);
    assert_eq!(anchor(&g).unwrap(), Err(Unavailable::NoPlayerUnit));
    assert_eq!(why(&g, Action::AllWeapons), Unavailable::NoPlayerUnit);
    let said = Unavailable::NoPlayerUnit.to_string();
    assert!(said.contains("no player has a unit"), "{said}");
}

#[test]
fn a_seated_unit_is_ringed_where_the_seat_node_puts_it() {
    let mut g = game(&[weapon(1.0)]);
    weapons_list(&mut g, &[datum(1)]);
    seat_the_unit(&mut g, 1.0);
    let anchor = anchor(&g).unwrap().expect("an anchor");
    // The unit's (2, 0, 1) through the node: 2 along the node's x (+y), 1 along its z, then (5, 6, 7).
    near(anchor.origin, [5.0, 8.0, 8.0]);
    // Its forward +x is the node's x axis, +y; its up is still up.
    near(anchor.forward, [0.0, 1.0, 0.0]);
    near(anchor.up, [0.0, 0.0, 1.0]);
    // Facing +y, the one object is along +x: radius 1.0 + 1.5.
    let plan = made(&g, Action::AllWeapons);
    near(plan.drops[0].at, [7.5, 8.0, 8.8]);
}

#[test]
fn a_node_that_is_not_one_scales_the_position_only() {
    let mut g = game(&[weapon(1.0)]);
    seat_the_unit(&mut g, 2.0);
    let anchor = anchor(&g).unwrap().expect("an anchor");
    // (4, 0, 2) through the node, then (5, 6, 7): the directions are not scaled.
    near(anchor.origin, [5.0, 10.0, 9.0]);
    near(anchor.forward, [0.0, 1.0, 0.0]);
}

#[test]
fn a_seat_that_cannot_be_found_says_which_part() {
    let mut g = game(&[weapon(1.0)]);
    weapons_list(&mut g, &[datum(1)]);
    seat_the_unit(&mut g, 1.0);
    // A node past the parent's matrices, and a negative one.
    g.put_u8(BODY + Object::PARENT_NODE.offset, 4);
    assert_eq!(anchor(&g).unwrap(), Err(Unavailable::NoParentNode));
    g.put_u8(BODY + Object::PARENT_NODE.offset, 0xff);
    assert_eq!(why(&g, Action::AllWeapons), Unavailable::NoParentNode);
    // A parent that is not a live object (a stale salt).
    g.put_u8(BODY + Object::PARENT_NODE.offset, SEAT_NODE as u8);
    g.put_u32(BODY + objects::Body::PARENT, 0xe003_0001);
    assert_eq!(anchor(&g).unwrap(), Err(Unavailable::ParentNotLive));
}

#[test]
fn the_other_commands_are_not_ours() {
    let mut g = game(&[weapon(1.0)]);
    weapons_list(&mut g, &[datum(1)]);
    assert_eq!(why(&g, Action::TeleportToCamera), Unavailable::NotADrop);
    assert_eq!(why(&g, Action::ActiveCamouflage), Unavailable::NotADrop);
    assert_eq!(why(&g, Action::DisableCamouflage), Unavailable::NotADrop);
}

#[test]
fn every_reason_reads_as_a_sentence_for_the_cheat_list() {
    for why in [
        Unavailable::NotADrop,
        Unavailable::NoGlobals,
        Unavailable::MultiplayerGlobalsNotLoaded,
        Unavailable::MultiplayerGlobalsEmpty,
        Unavailable::Empty(Kind::Weapons),
        Unavailable::Empty(Kind::Vehicles),
        Unavailable::Empty(Kind::Powerups),
        Unavailable::NoTags(Kind::Weapons),
        Unavailable::NoDefinitions(Kind::Vehicles),
        Unavailable::NoPlayerUnit,
        Unavailable::ParentNotLive,
        Unavailable::NoParentNode,
    ] {
        let said = why.to_string();
        assert!(said.len() > 20 && !said.ends_with('.') && said == said.trim(), "{why:?}: {said:?}");
    }
}
