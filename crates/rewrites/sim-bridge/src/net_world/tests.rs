use super::*;
use guest_layout::Datum;
use sim_net::space::Bsp;
use sim_net::wire::Header;
use sim_players::Player;

const HOST: [u8; 6] = [9; 6];
const GUEST: [u8; 6] = [1, 2, 3, 4, 5, 6];

fn space() -> Space<'static> {
    Space { bounds: [[-1000.0, 1000.0]; 3], bsp: Bsp { nodes: &[], planes: &[] } }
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
    assert_eq!(
        (0..13).map(entity_type).collect::<Vec<_>>(),
        [Some(9), Some(12), Some(14), Some(10), Some(10), Some(13), None, None, None, None, None, None, None]
    );
}

#[test]
fn objects_and_a_remote_player_become_entities_a_machine_and_a_packet() {
    let mut objects = ObjectTable::default();
    let car = objects.alloc(body(1, 10.0)).unwrap();
    let scenery = objects.alloc(body(6, 20.0)).unwrap();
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

#[test]
#[should_panic(expected = "the unit's own fields")]
fn a_units_own_fields_are_a_named_gap() {
    let mut objects = ObjectTable::default();
    let biped = objects.alloc(body(0, 10.0)).unwrap();
    let mut players = PlayersState::default();
    players.alloc(player(GUEST, biped.raw())).unwrap();
    let mut w = world();
    w.sync(&objects, &players);
    w.step(&objects, &space(), 1, 500);
}
