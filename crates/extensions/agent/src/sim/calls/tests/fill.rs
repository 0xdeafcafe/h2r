//! `world.placement.fill` over the fake guest: placements and netgame
//! equipment entries with no object get one, those with one are left, and a
//! second call makes nothing.
use super::*;
use guest_layout::points::NETGAME_ITEM_SPAWN;

const NETGAME_BLOCK: u32 = 0x120;
const NETGAME_RECORDS: u32 = 0x8120_0000;
const GLOBALS: u32 = 0x8130_0000;
const NETGAME_STRIDE: u32 = 0x90;
const STATE: u32 = GLOBALS + engine::game_shared::netgame::STATE;
const NG_BODY: u32 = 0x8140_0000;

/// The game's calls for a vehicle placement fill: the placement data and an
/// `object_new` that makes a vehicle carrying the index.
fn game(c: &GuestCall, m: &mut dyn GuestMemory, bodies: &mut Vec<u32>) -> Regs {
    match c.target {
        addr::PLACEMENT_NEW => al(0),
        addr::OBJECT_NEW => {
            let index = m.u16(SCRATCH + addr::PLACEMENT_INDEX).unwrap();
            let pool = objects::array(&*m).unwrap().unwrap();
            let h = pool.array.new_datum(m).unwrap().unwrap();
            let header = pool.get(m, h).unwrap().unwrap();
            let body = bodies.remove(0);
            header.set_kind(m, objects::VEHICLE).unwrap();
            header.set_body(m, body).unwrap();
            Body::at(body).set_parent(m, None).unwrap();
            Body::at(body).set_definition(m, Some(DatumHandle(TAG))).unwrap();
            m.set_u16(body + guest_layout::Object::PLACEMENT_INDEX.offset, index).unwrap();
            al(h.raw())
        }
        _ => panic!("unexpected guest call {:#x}", c.target),
    }
}

fn fill(w: World, callee: impl FnMut(&GuestCall, &mut dyn GuestMemory) -> Regs) -> (Value, Vec<GuestCall>, World) {
    let (player, unit) = (w.player, w.unit);
    let (out, calls, g) = one(w, Call::PlacementFill, callee);
    (out.unwrap(), calls, World { g, player, unit })
}

fn room(w: &mut World) {
    // The scenario root's other blocks are empty.
    w.g.map(0x8100_0000, 0x1000);
    // The game globals pointer is static data in a real game; zero until the
    // engine's globals exist, so no netgame state.
    w.g.map(engine::game_shared::GAME, 4);
}

#[test]
fn an_occupied_placement_is_left_alone() {
    let (mut w, _) = placed_vehicle();
    room(&mut w);
    let (out, calls, _) = fill(w, |_, _| panic!("an occupied placement reached the game"));
    assert!(calls.is_empty());
    assert_eq!(out["created"], 0);
    assert_eq!(out["blocks"]["vehicles"]["count"], 1);
    assert_eq!(out["blocks"]["vehicles"]["occupied"], 1);
    assert_eq!(out["blocks"]["vehicles"]["created"], 0);
}

#[test]
fn an_empty_placement_gets_a_linked_object_and_a_second_call_makes_nothing() {
    let (mut w, _) = placed_vehicle();
    room(&mut w);
    w.g.put_u16(UNIT_BODY + guest_layout::Object::PLACEMENT_INDEX.offset, u16::MAX);
    w.g.map(0x8032_0000, 0x400);
    let mut bodies = vec![0x8032_0000];
    let (out, calls, w) = fill(w, |c, m| game(c, m, &mut bodies));
    assert_eq!(calls.iter().map(|c| c.target).collect::<Vec<_>>(), [addr::PLACEMENT_NEW, addr::OBJECT_NEW]);
    assert_eq!(out["created"], 1);
    assert_eq!(out["blocks"]["vehicles"]["created"], 1);
    assert_eq!(out["blocks"]["vehicles"]["occupied"], 0);

    let (again, calls, _) = fill(w, |_, _| panic!("a second fill made an object"));
    assert!(calls.is_empty());
    assert_eq!(again["created"], 0);
    assert_eq!(again["blocks"]["vehicles"]["occupied"], 1);
}

#[test]
fn a_named_placement_with_no_object_is_skipped_with_its_reason() {
    let (mut w, _) = placed_vehicle();
    room(&mut w);
    w.g.put_u16(UNIT_BODY + guest_layout::Object::PLACEMENT_INDEX.offset, u16::MAX);
    w.g.put_u16(ENTRY + 2, 3);
    let (out, calls, _) = fill(w, |_, _| panic!("a named placement reached the game"));
    assert!(calls.is_empty());
    assert_eq!(out["created"], 0);
    assert_eq!(out["blocks"]["vehicles"]["skipped"], 1);
    assert!(out["blocks"]["vehicles"]["skipped_named"][0]["why"].as_str().unwrap().contains("named"));
}

/// A game with two netgame equipment entries: entry 0 has its object out,
/// entry 1 has none and names an item.
fn netgame_world() -> (World, u32) {
    let (mut w, _) = placed_vehicle();
    room(&mut w);
    let root = 0x8100_0000;
    let g = &mut w.g;
    g.map(NETGAME_RECORDS, 2 * NETGAME_STRIDE);
    g.put_u32(root + NETGAME_BLOCK, 2).put_u32(root + NETGAME_BLOCK + 4, NETGAME_RECORDS);
    for i in 0..2 {
        // The item tag reference: group, then the datum.
        g.put_u32(NETGAME_RECORDS + i * NETGAME_STRIDE + 0x58, u32::from_be_bytes(*b"itmc"))
            .put_u32(NETGAME_RECORDS + i * NETGAME_STRIDE + 0x5c, TAG);
    }
    g.put_u32(engine::game_shared::GAME, GLOBALS);
    g.map(GLOBALS, engine::game_shared::netgame::STATE + 2 * engine::game_shared::netgame::STRIDE);
    let pool = objects::array(g).unwrap().unwrap();
    let (h, header) = fake::push(g, &pool);
    g.map(NG_BODY, 0x400);
    header.set_body(g, NG_BODY).unwrap();
    g.put_u32(STATE, h.raw()).put_u32(STATE + 8, u32::MAX);
    (w, h.raw())
}

#[test]
fn a_netgame_entry_with_no_object_is_made_by_the_engines_spawner_once() {
    let (w, first) = netgame_world();
    let mut spawned = Vec::new();
    let (out, calls, w) = fill(w, |c, m| {
        assert_eq!(c.target, NETGAME_ITEM_SPAWN.base);
        assert_eq!(c.args, [STATE, 1]);
        let pool = objects::array(&*m).unwrap().unwrap();
        let h = pool.array.new_datum(m).unwrap().unwrap();
        m.set_u32(STATE + 8, h.raw()).unwrap();
        spawned.push(h.raw());
        al(0)
    });
    assert_eq!(calls.len(), 1);
    let ng = &out["blocks"]["netgame_equipment"];
    assert_eq!((ng["count"].as_u64(), ng["occupied"].as_u64(), ng["created"].as_u64()), (Some(2), Some(1), Some(1)));
    assert_eq!(out["created"], 1);
    assert_ne!(spawned[0], first);

    let (again, calls, _) = fill(w, |_, _| panic!("a second fill spawned again"));
    assert!(calls.is_empty());
    assert_eq!(again["blocks"]["netgame_equipment"]["occupied"], 2);
    assert_eq!(again["created"], 0);
}

#[test]
fn a_netgame_entry_naming_no_item_is_skipped() {
    let (mut w, _) = netgame_world();
    w.g.put_u32(NETGAME_RECORDS + NETGAME_STRIDE + 0x5c, u32::MAX);
    let (out, calls, _) = fill(w, |_, _| panic!("an entry with no item reached the spawner"));
    assert!(calls.is_empty());
    assert_eq!(out["blocks"]["netgame_equipment"]["skipped"], 1);
    assert_eq!(out["created"], 0);
}
