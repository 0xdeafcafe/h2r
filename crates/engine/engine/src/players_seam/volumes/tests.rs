use super::*;
use guest_layout::{Datum, testing::FakeGuest};
use sim_objects::ObjectTable;
use sim_players::{Player, PlayersState};
use sim_world::Rng;

const ROOT: u32 = 0x1000;
const VOLUME: u32 = 0x2000;

fn guest() -> FakeGuest {
    let mut m = FakeGuest::new();
    let mut row = [0; cluster_switch::SIZE];
    assert!(cluster_switch::mark(&mut row, 12..20));
    m.put_u32(SCENARIO, ROOT)
        .put_u32(ROOT + 0x10c, VOLUME)
        .put(VOLUME, &row)
        .put_u16(BSP_INDEX, 2)
        .put_u8(BSP_PENDING, 0);
    m
}

fn location(cluster: u16, bsp: u16) -> [u8; 8] {
    let [lo, hi] = cluster.to_le_bytes();
    let [a, b] = bsp.to_le_bytes();
    [1, 0, 0, 0, lo, hi, a, b]
}

fn object(st: &mut Stores<'_>, cluster: u16) -> u32 {
    let mut o = ObjectRecord::with_core(1, 0, 0x140);
    o.set_field(ObjectCore::LOCATION, location(cluster, 2));
    st.objects.alloc(o).unwrap().raw()
}

fn player(st: &mut Stores<'_>, unit: u32) {
    let mut p = Player::default();
    p.set_unit(unit);
    st.players.alloc(p).unwrap();
}

#[test]
fn split_players_wait_then_request_once_and_respect_the_loaded_bsp() {
    let mut m = guest();
    let (mut ps, mut os, mut rng) = (PlayersState::default(), ObjectTable::default(), Rng::new(7));
    let mut st = Stores::new(&mut ps, &mut os, &mut rng);
    let a = object(&mut st, 12);
    let b = object(&mut st, 20);
    player(&mut st, NONE);
    player(&mut st, a);
    player(&mut st, b);
    assert!(!inside(&m, &st, 0, a).unwrap());
    assert!(!inside(&m, &st, 0, b).unwrap());
    st.object_mut(b)
        .unwrap()
        .set_field(ObjectCore::LOCATION, location(19, 2));
    assert!(inside(&m, &st, 0, a).unwrap());
    assert!(!inside(&m, &st, 0, b).unwrap());
    m.put_u8(BSP_PENDING, 1);
    assert!(!inside(&m, &st, 0, a).unwrap());
    m.put_u8(BSP_PENDING, 0).put_u16(BSP_INDEX, 1);
    assert!(!inside(&m, &st, 0, a).unwrap());
    m.put_u16(BSP_INDEX, 2);
    st.object_mut(b)
        .unwrap()
        .set_field(ObjectCore::LOCATION, location(u16::MAX, 2));
    assert!(!inside(&m, &st, 0, a).unwrap());
}

#[test]
fn mounted_player_uses_the_vehicle_and_rejects_stale_parent_handles() {
    let m = guest();
    let (mut ps, mut os, mut rng) = (PlayersState::default(), ObjectTable::default(), Rng::new(7));
    let mut st = Stores::new(&mut ps, &mut os, &mut rng);
    let unit = object(&mut st, 0);
    let vehicle = object(&mut st, 13);
    player(&mut st, unit);
    st.object_mut(unit)
        .unwrap()
        .set_field(ObjectCore::PARENT, Datum(vehicle));
    assert!(inside(&m, &st, 0, unit).unwrap());
    st.object_mut(unit)
        .unwrap()
        .set_field(ObjectCore::PARENT, Datum(vehicle ^ 0x10000));
    assert!(!inside(&m, &st, 0, unit).unwrap());
}

#[test]
fn ordinary_switches_still_use_the_individual_units_strict_box_test() {
    let mut m = guest();
    // An unmarked world-space volume with unit axes and unit extents.
    m.put_u16(VOLUME + 6, u16::MAX)
        .put_u16(VOLUME + 0x42, 0)
        .put_f32(ONE, 1.0)
        .put_f32(VOLUME + 0xc, 1.0)
        .put_f32(VOLUME + 0x20, 1.0);
    for k in 0..3 {
        m.put_f32(VOLUME + 0x30 + 4 * k, 1.0);
    }
    let (mut ps, mut os, mut rng) = (PlayersState::default(), ObjectTable::default(), Rng::new(7));
    let mut st = Stores::new(&mut ps, &mut os, &mut rng);
    let a = object(&mut st, 1);
    let b = object(&mut st, 12);
    player(&mut st, a);
    player(&mut st, b);
    st.object_mut(a)
        .unwrap()
        .set_field(ObjectCore::BOUND_CENTER, [0.5; 3]);
    st.object_mut(b)
        .unwrap()
        .set_field(ObjectCore::BOUND_CENTER, [0.5, 0.5, 1.0]);
    assert!(inside(&m, &st, 0, a).unwrap());
    assert!(!inside(&m, &st, 0, b).unwrap());
}

#[test]
fn transfer_tests_the_mounted_root_or_pedestrian_and_guards_separated_players() {
    let mut m = guest();
    let mut row = [0; cluster_switch::SIZE];
    row[4..6].fill(0xff);
    row[0x40..0x42].fill(0xff);
    assert!(cluster_switch::mark_transfer(&mut row, 12..20));
    m.put(VOLUME, &row)
        .put_f32(ONE, 1.)
        .put_f32(VOLUME + 0xc, 1.)
        .put_f32(VOLUME + 0x20, 1.);
    for i in 0..3 {
        m.put_f32(VOLUME + 0x30 + 4 * i, 1.);
    }
    let (mut ps, mut os, mut rng) = (PlayersState::default(), ObjectTable::default(), Rng::new(7));
    let mut st = Stores::new(&mut ps, &mut os, &mut rng);
    let walker = object(&mut st, 11);
    let rider = object(&mut st, 0);
    let vehicle = object(&mut st, 12);
    player(&mut st, walker);
    player(&mut st, rider);
    st.object_mut(rider)
        .unwrap()
        .set_field(ObjectCore::PARENT, Datum(vehicle));
    for id in [walker, rider] {
        st.object_mut(id)
            .unwrap()
            .set_field(ObjectCore::BOUND_CENTER, [2.; 3]);
    }
    st.object_mut(vehicle)
        .unwrap()
        .set_field(ObjectCore::BOUND_CENTER, [0.5; 3]);
    assert!(!inside(&m, &st, 0, rider).unwrap());
    st.object_mut(walker)
        .unwrap()
        .set_field(ObjectCore::LOCATION, location(13, 2));
    // The second player alone enters, while the first is safely outside
    // the box on the shared member.
    assert!(inside(&m, &st, 0, rider).unwrap());
    assert!(!inside(&m, &st, 0, walker).unwrap());
    st.object_mut(vehicle)
        .unwrap()
        .set_field(ObjectCore::BOUND_CENTER, [1.; 3]);
    st.object_mut(rider)
        .unwrap()
        .set_field(ObjectCore::BOUND_CENTER, [0.5; 3]);
    assert!(!inside(&m, &st, 0, rider).unwrap());
    st.object_mut(walker)
        .unwrap()
        .set_field(ObjectCore::BOUND_CENTER, [0.5; 3]);
    assert!(inside(&m, &st, 0, walker).unwrap());
    m.put_u8(BSP_PENDING, 1);
    assert!(!inside(&m, &st, 0, walker).unwrap());
    m.put_u8(BSP_PENDING, 0);
    st.object_mut(vehicle)
        .unwrap()
        .set_field(ObjectCore::PARENT, Datum(rider));
    assert!(!inside(&m, &st, 0, walker).unwrap());
}
