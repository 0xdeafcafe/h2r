use super::*;
use guest_layout::Datum;
use sim_net::space::Bsp;
use sim_net::wire::Header;
use sim_players::Player;

const HOST: [u8; 6] = [9; 6];
const GUEST: [u8; 6] = [1, 2, 3, 4, 5, 6];

/// One node whose two children are leaf 1: the whole world is inside.
static NODES: [[u8; 8]; 1] = [[0, 0, 1, 0, 0x80, 1, 0, 0x80]];
static PLANES: [[f32; 4]; 1] = [[0.0, 0.0, 1.0, 0.0]];

fn space() -> Space<'static> {
    Space { bounds: [[-1000.0, 1000.0]; 3], bsp: Bsp { nodes: &NODES, planes: &PLANES } }
}

fn body(kind: u8, x: f32) -> ObjectRecord {
    let mut r = ObjectRecord::with_core(0, kind, 0x400);
    r.set_field(ObjectCore::BOUND_CENTER, [x, 0.0, 0.0]);
    r.set_field(ObjectCore::POSITION, [x, 0.0, 0.0]);
    r.set_field(ObjectCore::FORWARD, [1.0, 0.0, 0.0]);
    r.set_field(ObjectCore::UP, [0.0, 0.0, 1.0]);
    r.set_unit_field(UnitPart::DRIVER, Datum::NONE);
    r
}

fn player(machine: [u8; 6], unit: u32) -> Player {
    let mut p = Player::default();
    p.set_machine(machine);
    p.set_unit(unit);
    p
}

fn world() -> NetWorld {
    NetWorld::new(NetLimits::RETAIL, NetTuning::RETAIL, HostSettings::RETAIL, HOST)
}

fn ack(sequence: u16) -> Header {
    Header { sequence: 0, ack: sequence, ack_mask: 0, tick: 0, input: 0 }
}

#[test]
fn the_object_types_map_to_the_entity_types() {
    let at = |kind: u8, parent: bool| {
        let mut r = body(kind, 0.0);
        if parent {
            r.set_field(ObjectCore::PARENT, Datum(7));
        }
        entity_type(&r, &Magazines)
    };
    assert_eq!(
        (0..13).map(|k| at(k, false)).collect::<Vec<_>>(),
        [Some(9), Some(12), Some(14), Some(10), Some(10), Some(13), None, Some(16), Some(16), None, None, Some(11), None]
    );
    assert_eq!((at(1, true), at(2, true)), (Some(15), None), "a child vehicle is a turret and a carried weapon has no entity");
    let mut scenery = body(6, 0.0);
    scenery.set_body_u32(0, 0x5ce);
    assert_eq!(entity_type(&scenery, &Magazines), Some(11), "a scenery whose definition says so is generic");
}

#[test]
fn objects_and_a_remote_player_become_entities_a_machine_and_a_packet() {
    let mut objects = ObjectTable::default();
    let car = objects.alloc(body(1, 10.0)).unwrap();
    let scenery = objects.alloc(body(10, 20.0)).unwrap();
    let mut players = PlayersState::default();
    players.alloc(player(GUEST, car.raw())).unwrap();
    players.alloc(player(HOST, car.raw())).unwrap();
    let mut w = world();
    w.sync(&objects, &players);
    assert!(w.entity_of(car.raw()).is_some());
    assert!(w.entity_of(scenery.raw()).is_none(), "placed content is not replicated");
    let m = w.machine_of(&GUEST).expect("the remote machine has a view");
    assert!(w.machine_of(&HOST).is_none(), "the host's own players are not a view");
    let packets = w.step(&objects, &space(), 1, 500);
    assert_eq!(packets.len(), 1);
    assert_eq!(packets[0].machine, m);
    assert!(packets[0].bits > 0);
}

#[test]
fn a_changed_body_is_dirty_again_and_a_gone_object_is_deleted() {
    let mut objects = ObjectTable::default();
    let car = objects.alloc(body(1, 10.0)).unwrap();
    let mut players = PlayersState::default();
    players.alloc(player(GUEST, car.raw())).unwrap();
    let mut w = world();
    w.sync(&objects, &players);
    let id = w.entity_of(car.raw()).unwrap();
    let slot = (id & 0x3ff) as usize;
    let m = w.machine_of(&GUEST).unwrap();
    w.step(&objects, &space(), 1, 500);
    w.layer_mut().receive(m, &ack(0));
    w.sync(&objects, &players);
    assert_eq!(w.layer().machine(m).dirty(slot), 0, "nothing changed");
    objects.get_mut(car).unwrap().set_field(ObjectCore::POSITION, [11.0, 0.0, 0.0]);
    w.sync(&objects, &players);
    assert_ne!(w.layer().machine(m).dirty(slot), 0, "the body changed");
    objects.delete(car).unwrap();
    w.sync(&objects, &players);
    assert!(w.entity_of(car.raw()).is_none());
    assert!(w.layer().find(id).unwrap().deleted);
}

#[test]
fn a_remote_machine_that_left_is_dropped() {
    let objects = ObjectTable::default();
    let mut players = PlayersState::default();
    let h = players.alloc(player(GUEST, u32::MAX)).unwrap();
    let mut w = world();
    w.sync(&objects, &players);
    let m = w.machine_of(&GUEST).unwrap();
    players.delete(h).unwrap();
    w.sync(&objects, &players);
    assert!(w.machine_of(&GUEST).is_none());
    assert!(!w.layer().machine(m).active);
}

#[test]
#[should_panic(expected = "co-op on the layer needs")]
fn co_op_on_the_layer_is_a_named_gap() {
    require_built(Mode::Coop);
}

#[test]
#[should_panic(expected = "multiplayer on the layer needs")]
fn multiplayer_on_the_layer_is_a_named_gap() {
    require_built(Mode::Multiplayer);
}

/// A body whose unit part says nothing is set (retail's none values).
fn unit_body(kind: u8, x: f32) -> ObjectRecord {
    let mut r = body(kind, x);
    r.set_body_u32(0x14, u32::MAX);
    r.set_body_u32(0x13c, u32::MAX);
    r.set_body_u16(0x130, 0xffff);
    r.set_body_u16(0x1fc, 0xffff);
    for i in 0..4 {
        r.set_body_u32(0x218 + 4 * i, u32::MAX);
    }
    r.set_body_u32(0x214, u32::MAX);
    r.set_body_u32(0x15c, 1.0f32.to_bits());
    r
}

struct Magazines;

impl Definitions for Magazines {
    fn flags_word(&self, _: u32) -> u16 {
        1
    }
    fn magazines(&self, _: u32) -> i32 {
        1
    }
    fn magazine_capacity(&self, _: u32) -> i16 {
        8
    }
    fn scenery_replicates(&self, definition: u32) -> bool {
        definition == 0x5ce
    }
}

#[test]
fn a_unit_an_item_a_weapon_and_a_projectile_are_written_from_the_store() {
    let mut objects = ObjectTable::default();
    let biped = objects.alloc(unit_body(0, 10.0)).unwrap();
    let weapon = objects.alloc(unit_body(2, 11.0)).unwrap();
    let item = objects.alloc(unit_body(3, 12.0)).unwrap();
    let projectile = objects.alloc(unit_body(5, 13.0)).unwrap();
    let mut players = PlayersState::default();
    players.alloc(player(GUEST, biped.raw())).unwrap();
    let mut w = world();
    w.set_definitions(Box::new(Magazines));
    w.sync(&objects, &players);
    for h in [biped, weapon, item, projectile] {
        assert!(w.entity_of(h.raw()).is_some());
    }
    let packets = w.step(&objects, &space(), 1, 500);
    assert_eq!(packets.len(), 1);
    assert!(packets[0].bits > 0);
}

#[test]
fn a_units_own_field_that_moves_is_dirty_for_that_field_only() {
    let mut objects = ObjectTable::default();
    let biped = objects.alloc(unit_body(0, 10.0)).unwrap();
    let mut players = PlayersState::default();
    players.alloc(player(GUEST, biped.raw())).unwrap();
    let mut w = world();
    w.set_definitions(Box::new(Magazines));
    w.sync(&objects, &players);
    let id = w.entity_of(biped.raw()).unwrap();
    let slot = (id & 0x3ff) as usize;
    let m = w.machine_of(&GUEST).unwrap();
    w.step(&objects, &space(), 1, 500);
    w.layer_mut().receive(m, &ack(0));
    w.sync(&objects, &players);
    assert_eq!(w.layer().machine(m).dirty(slot), 0);
    objects.get_mut(biped).unwrap().set_body_u16(0x214, 7);
    w.sync(&objects, &players);
    assert_eq!(w.layer().machine(m).dirty(slot) & 0x00ff_fc00, 1 << 13, "the weapon word is field 13");
}

#[test]
#[should_panic(expected = "no `Definitions` was given")]
fn a_weapon_without_definitions_is_a_named_gap() {
    let mut objects = ObjectTable::default();
    objects.alloc(unit_body(2, 11.0)).unwrap();
    let mut w = world();
    w.sync(&objects, &PlayersState::default());
}

mod types;
