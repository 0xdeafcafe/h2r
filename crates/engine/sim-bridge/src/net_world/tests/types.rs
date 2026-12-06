//! One writer per entity type retail replicates (17 types): the object-backed
//! ones from the objects store, the others from a `Record`.

use super::*;
use sim_net::device::{self, Device};
use sim_net::{globals, kinds, modes, player as net_player, statborg};

/// Writes entity `id`'s creation body with every field requested and
/// returns a reader over it and the fields written.
fn written_body(w: &NetWorld, objects: &ObjectTable, id: u32) -> (Stream, u32) {
    let sp = space();
    let mut bodies = WorldBodies {
        objects,
        by_entity: &w.by_entity,
        space: &sp,
        units: &w.units,
        items: &w.items,
        weapons: &w.weapons,
        attached: &w.attached,
        devices: &w.devices,
        records: &w.records,
        weapon_ids: &w.weapon_ids,
        defs: &*w.defs,
        wire: IdWire::of(w.layer.limits()),
    };
    let mut s = Stream::writer(512);
    let mut written = 0;
    assert!(bodies.create_body(id, u32::MAX, 0, &mut s, 0, &mut written), "the body fits");
    (Stream::reader(s.bytes()), written)
}

fn near(got: [f32; 3], x: f32) {
    assert!((got[0] - x).abs() < 0.5 && got[1].abs() < 0.5 && got[2].abs() < 0.5, "position {got:?} is not ({x}, 0, 0)");
}

/// Every object-backed type: the body is written from the store and the
/// type's own decode reads the shared fields back.
#[test]
fn every_object_backed_entity_type_round_trips_its_shared_fields() {
    let mut objects = ObjectTable::default();
    let mut w = world();
    w.set_definitions(Box::new(Magazines));
    let sp = space();
    let mut seen = Vec::new();
    let cases: [(u8, Option<u16>, f32); 8] = [
        (0, None, 1.0),
        (1, None, 2.0),
        (2, None, 3.0),
        (3, None, 4.0),
        (5, None, 5.0),
        (6, Some(TYPE_GENERIC), 6.0),
        (6, Some(TYPE_TURRET), 7.0),
        (7, Some(TYPE_DEVICE), 8.0),
    ];
    for (kind, attach, x) in cases {
        let h = objects.alloc(unit_body(kind, x)).unwrap();
        let id = match attach {
            Some(t) => w.attach(&objects, h.raw(), t),
            None => {
                w.sync(&objects, &PlayersState::default());
                w.entity_of(h.raw()).unwrap()
            }
        };
        if attach == Some(TYPE_DEVICE) {
            w.set_device(id, 1.0, 0.0);
        }
        w.sync(&objects, &PlayersState::default());
        let ty = w.layer().find(id).unwrap().kind;
        let (mut r, written) = written_body(&w, &objects, id);
        assert_eq!(written & 2, 2, "type {ty}: the position was written");
        match ty {
            9 => {
                let mut u = Unit::default();
                let d = unit::decode(&mut u, IdList(&[]), &sp, &mut r);
                assert_eq!(d.mask & 2, 2);
                near(u.object.position, x);
            }
            10 | 13 => {
                let mut it = Item::default();
                assert_eq!(kinds::decode_item(&mut it, &sp, &mut r).mask & 2, 2);
                near(it.object.position, x);
            }
            14 => {
                let mut wp = Weapon::default();
                assert_eq!(kinds::decode_weapon(&mut wp, &sp, &mut r).mask & 2, 2);
                near(wp.item.object.position, x);
            }
            11 | 12 | 15 => {
                let mut o = Object::default();
                assert_eq!(kinds::decode_generic(&mut o, &sp, &mut r).mask & 2, 2);
                near(o.position, x);
            }
            16 => {
                let mut d = Device::default();
                let dec = device::decode_device(&mut d, &sp, &mut r);
                assert_eq!(dec.mask & 0xc02, 0xc02, "the position and both fractions");
                near(d.object.position, x);
                assert_eq!((d.f90, d.f94), (1.0, 0.0));
            }
            t => panic!("type {t} is not object-backed"),
        }
        seen.push(ty);
    }
    seen.sort();
    assert_eq!(seen, [9, 10, 11, 12, 13, 14, 15, 16]);
}

#[test]
#[should_panic(expected = "no fractions")]
fn a_device_without_fractions_is_a_named_gap() {
    let mut objects = ObjectTable::default();
    let h = objects.alloc(unit_body(7, 1.0)).unwrap();
    let mut w = world();
    let id = w.attach(&objects, h.raw(), TYPE_DEVICE);
    written_body(&w, &objects, id);
}

#[test]
fn a_changed_device_fraction_marks_its_field_only() {
    let mut objects = ObjectTable::default();
    let h = objects.alloc(unit_body(7, 1.0)).unwrap();
    let mut players = PlayersState::default();
    players.alloc(player(GUEST, u32::MAX)).unwrap();
    let mut w = world();
    let id = w.attach(&objects, h.raw(), TYPE_DEVICE);
    w.set_device(id, 0.0, 0.0);
    w.sync(&objects, &players);
    let m = w.machine_of(&GUEST).unwrap();
    let slot = (id & 0x3ff) as usize;
    w.step(&objects, &space(), 1, 500);
    w.layer_mut().receive(m, &ack(0));
    w.set_device(id, 0.0, 0.5);
    assert_eq!(w.layer().machine(m).dirty(slot) & 0xc00, 0x800, "the power is field 11");
}

/// The records with no object: each type's fields round-trip through its
/// own decode, and all nine types are covered.
#[test]
fn every_record_entity_type_round_trips_its_fields() {
    let mut st = statborg::Statborg::new(statborg::Shape::RETAIL);
    st.players[3] = [1, 2, 3, 4, 5, 6, 7, 8, 9];
    st.teams[1] = [90, 80, 70, 60, 50, 40, 30, 20, 10];
    let common = globals::Common {
        w0: 0xf0,
        w2: 0b101,
        w4: 0x30,
        w6: 0x10,
        w8: 0x30,
        wa: [3, -1, 7, -1, -1, -1, -1, -1, -1],
        b1c: 2,
        b1d: true,
        w1e: 19,
        w20: 1234,
    };
    let pl = net_player::PlayerFields { b0: 5, d4: 1000, b18: true, w20: 300, b22: true, ..Default::default() };
    let records = [
        Record::Slayer(common),
        Record::Ctf(modes::Ctf { common, a24: 3, a28: 77, ..Default::default() }),
        Record::Oddball(common),
        Record::King(modes::King { common, a24: 2, a26: 900 }),
        Record::Territories(modes::Territories { common, ..Default::default() }),
        Record::Juggernaut(modes::Juggernaut { common, a24: 4321 }),
        Record::Player(pl),
        Record::Statborg(st.clone()),
        Record::Breakable(device::Breakable { bits: 0xdead_beef }),
    ];
    let mut w = world();
    let objects = ObjectTable::default();
    for (key, record) in records.iter().enumerate() {
        let id = w.set_record(key as u32, record.clone());
        assert_eq!(w.layer().find(id).unwrap().kind, key as u16, "{record:?} is entity type {key}");
        let (mut r, written) = written_body(&w, &objects, id);
        assert_eq!(written & record.fields(), record.fields(), "every field of type {key} was written");
        match record {
            Record::Slayer(c) | Record::Oddball(c) => {
                let mut got = globals::Common::default();
                assert_eq!(globals::decode(&mut got, &mut r).mask, 0x1f);
                assert_eq!(&got, c);
            }
            Record::Ctf(c) => {
                let mut got = modes::Ctf::default();
                assert!(modes::decode_ctf(&mut got, &mut r).ok());
                assert_eq!(&got, c);
            }
            Record::King(c) => {
                let mut got = modes::King::default();
                assert!(modes::decode_king(&mut got, &mut r).ok());
                assert_eq!(&got, c);
            }
            Record::Territories(c) => {
                let mut got = modes::Territories::default();
                assert!(modes::decode_territories(&mut got, &mut r).ok());
                assert_eq!(&got, c);
            }
            Record::Juggernaut(c) => {
                let mut got = modes::Juggernaut::default();
                assert!(modes::decode_juggernaut(&mut got, &mut r).ok());
                assert_eq!(&got, c);
            }
            Record::Player(p) => {
                let mut got = net_player::PlayerFields::default();
                assert_eq!(net_player::decode(&mut got, &mut r), record.fields());
                assert_eq!(&got, p);
            }
            Record::Statborg(s) => {
                let mut got = statborg::Statborg::new(statborg::Shape::RETAIL);
                assert_eq!(u64::from(record.fields()), statborg::decode(&mut got, &mut r));
                assert_eq!(&got, s);
            }
            Record::Breakable(b) => {
                let mut got = device::Breakable::default();
                assert_eq!(device::decode_breakable(&mut got, &mut r), 1);
                assert_eq!(&got, b);
            }
        }
    }
}

#[test]
fn a_changed_record_marks_the_fields_that_moved() {
    let mut w = world();
    let blank = statborg::Statborg::new(statborg::Shape::RETAIL);
    let id = w.set_record(7, Record::Statborg(blank.clone()));
    let mut st = blank.clone();
    st.players[2][0] = 5;
    st.teams[0][4] = 9;
    let new = Record::Statborg(st);
    assert_eq!(new.changed(&Record::Statborg(blank)), 1 << 2 | 1 << 16);
    assert_eq!(w.set_record(7, new), id, "the same key keeps its entity");
    w.clear_record(7);
    assert!(w.layer().find(id).unwrap().deleted);
}
