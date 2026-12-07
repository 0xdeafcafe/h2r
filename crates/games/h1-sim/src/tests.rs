//! The store, the lookup and the empty steps over invented tags (no game
//! data).

use h1_contract::physics::entry::{self, Entry, Kind};
use h1_contract::physics::{materials, unit, vehicle};
use sim_tags::{Fault, TagBytes, TagLoc};

use crate::lookup::LookupError;
use crate::state::{BipedState, Body, H1Object, PointState, VehicleState};
use crate::world::Plane;
use crate::{H1Store, Step};

/// Invented tags: each a datum, a group and its bytes at an address, and
/// loose data (the entry's parts) at addresses of their own.
#[derive(Default)]
struct Tags {
    tags: Vec<TagLoc>,
    memory: Vec<(u32, Vec<u8>)>,
}

impl Tags {
    fn tag(&mut self, datum: u32, group: [u8; 4], address: u32, bytes: Vec<u8>) {
        self.tags.push(TagLoc { datum, group, address });
        self.memory.push((address, bytes));
    }

    /// The entry laid out as a build lays it: root at `address`, each part
    /// after it, the root's data fields naming them.
    fn entry(&mut self, datum: u32, address: u32, e: &Entry) {
        let mut root = e.root();
        let parts = [&e.phys, &e.words, &e.unit, &e.materials, &e.nodes];
        for (i, (at, p)) in entry::PARTS.iter().zip(parts).enumerate() {
            let a = address + 0x1_0000 * (i as u32 + 1);
            root[at + 4..at + 8].copy_from_slice(&a.to_le_bytes());
            if !p.is_empty() {
                self.memory.push((a, p.clone()));
            }
        }
        self.tag(datum, entry::GROUP, address, root);
    }
}

impl TagBytes for Tags {
    fn tag_count(&self) -> u32 {
        0x100
    }
    fn locate(&self, index: u16) -> Result<Option<TagLoc>, Fault> {
        Ok(self.tags.iter().copied().find(|t| t.datum as u16 == index))
    }
    fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), Fault> {
        let fault = Fault::Read { at, len: buf.len() as u32 };
        let (base, bytes) = self.memory.iter().find(|(a, b)| *a <= at && at - *a < b.len() as u32).ok_or(fault)?;
        let from = (at - base) as usize;
        let src = bytes.get(from..from + buf.len()).ok_or(fault)?;
        buf.copy_from_slice(src);
        Ok(())
    }
}

/// A vehicle entry of type `kind` with no `phys` (no mass points), every
/// other part zero but the type word.
fn vehicle_entry(kind: u16) -> Entry {
    let mut words = vec![0u8; vehicle::LEN];
    words[vehicle::TYPE..vehicle::TYPE + 2].copy_from_slice(&kind.to_le_bytes());
    Entry {
        kind: Kind::Vehicle,
        phys: Vec::new(),
        words,
        unit: vec![0u8; unit::LEN],
        materials: vec![0u8; materials::TYPES * materials::WORDS_LEN],
        nodes: Vec::new(),
    }
}

/// An object definition (`obje` root), carrying the mark naming `entry`
/// when it is `Some`.
fn definition(entry: Option<u32>) -> Vec<u8> {
    let mut d = vec![0u8; 0xbc];
    if let Some(datum) = entry {
        entry::write_mark(&mut d);
        d[entry::ID_AT..entry::ID_AT + 4].copy_from_slice(&datum.to_le_bytes());
    }
    d
}

const ENTRY: u32 = 0xe100_0007;
const VEHI: u32 = 0xe200_0008;
const HALO2: u32 = 0xe300_0009;

fn tags() -> Tags {
    let mut t = Tags::default();
    t.entry(ENTRY, 0x10_0000, &vehicle_entry(1));
    t.tag(VEHI, *b"vehi", 0x20_0000, definition(Some(ENTRY)));
    t.tag(HALO2, *b"vehi", 0x30_0000, definition(None));
    t
}

fn loc(t: &Tags, datum: u32) -> TagLoc {
    t.locate(datum as u16).unwrap().unwrap()
}

#[test]
fn a_halo_2_definition_makes_no_halo_1_object() {
    let t = tags();
    let mut s = H1Store::new();
    assert_eq!(s.create(&t, 0x0001_0001, loc(&t, HALO2)), Ok(false));
    assert!(s.get(0x0001_0001).is_none());
    assert_eq!(s.step(0x0001_0001, &mut Plane::ground(0.0)), None);
}

#[test]
fn a_marked_definition_reads_its_entry_and_starts_at_rest() {
    let t = tags();
    let mut s = H1Store::new();
    assert_eq!(s.create(&t, 0x0002_0002, loc(&t, VEHI)), Ok(true));
    let o = s.get(0x0002_0002).unwrap();
    assert_eq!(o.entry, ENTRY);
    assert_eq!(o.force, [0.0; 3]);
    let Body::Vehicle(v) = &o.body else { panic!("a vehicle entry makes a vehicle") };
    assert!(v.points.is_empty() && v.speed == 0.0);
    assert_eq!(
        s.step(0x0002_0002, &mut Plane::ground(0.0)),
        Some(Step::Unported(crate::vehicle::UNPORTED))
    );
}

#[test]
fn a_mark_whose_entry_does_not_resolve_is_a_named_error() {
    let mut t = tags();
    // A mark naming a datum with no tag.
    t.tag(0xe400_000a, *b"vehi", 0x40_0000, definition(Some(0xe500_0042)));
    let mut s = H1Store::new();
    assert_eq!(s.create(&t, 1, loc(&t, 0xe400_000a)), Err(LookupError::NoTag { datum: 0xe500_0042 }));
    // A mark naming a tag of another group.
    t.tag(0xe600_000b, *b"vehi", 0x50_0000, definition(Some(HALO2)));
    assert_eq!(
        s.create(&t, 2, loc(&t, 0xe600_000b)),
        Err(LookupError::NotAnEntry { datum: HALO2, group: *b"vehi" })
    );
    // A mark naming an entry the converter would have refused.
    t.entry(0xe700_000c, 0x60_0000, &vehicle_entry(9));
    t.tag(0xe800_000d, *b"vehi", 0x70_0000, definition(Some(0xe700_000c)));
    assert!(matches!(
        s.create(&t, 3, loc(&t, 0xe800_000d)),
        Err(LookupError::Entry { datum: 0xe700_000c, why: h1_contract::physics::Error::UnknownType { word: 9 } })
    ));
    assert!(s.objects().next().is_none());
}

fn a_vehicle(handle: u32) -> H1Object {
    H1Object {
        handle,
        entry: ENTRY,
        force: [1.0, -2.5, 3.25],
        torque: [0.0, f32::MIN_POSITIVE, -0.0],
        body: Body::Vehicle(VehicleState {
            speed: 0.75,
            slide: -0.125,
            turn: 0.5,
            control: [1, 2, 3, 4, 5, 6, 7, 8],
            points: vec![
                PointState::REST,
                PointState { flags: 0x8001, depth: 0.03125, material: 31, spin: 6.5 },
            ],
        }),
    }
}

fn a_biped(handle: u32) -> H1Object {
    H1Object {
        handle,
        entry: ENTRY,
        force: [0.0; 3],
        torque: [0.0; 3],
        body: Body::Biped(BipedState {
            flags: 3,
            turn_mode: 1,
            ground: 0x0007_0001,
            airborne_ticks: 9,
            state_ticks: 2,
            landing: 1,
            action: 1,
            bank: -0.25,
            normal: [0.0, 0.6, 0.8],
        }),
    }
}

#[test]
fn a_save_restores_byte_equal_and_into_the_same_objects() {
    let mut s = H1Store::new();
    for o in [a_vehicle(0x0003_0001), a_biped(0x0004_0002)] {
        s.objects.insert(o.handle, o);
    }
    let mut world = sim_world::World::new(7);
    world.attach(Box::new(s)).unwrap();
    let saved = world.save();

    let mut back = sim_world::World::new(7);
    back.attach(Box::new(H1Store::new())).unwrap();
    back.restore_into(&saved).unwrap();
    assert_eq!(back.save(), saved);
    let h1 = back.get::<H1Store>();
    assert_eq!(h1.get(0x0003_0001), Some(&a_vehicle(0x0003_0001)));
    assert_eq!(h1.get(0x0004_0002), Some(&a_biped(0x0004_0002)));
    // The entries are derived: a restored store steps nothing until its
    // objects' entries are read again.
    assert_eq!(back.get_mut::<H1Store>().step(0x0003_0001, &mut Plane::ground(0.0)), None);
}

#[test]
fn a_section_with_a_bad_body_or_order_is_refused() {
    use sim_world::Store;
    let s = H1Store::new();
    let mut w = sim_world::Writer::new();
    w.u32(2);
    a_vehicle(5).write(&mut w);
    a_vehicle(4).write(&mut w);
    assert!(s.decode(crate::store::VERSION, &w.finish()).is_err());
    let mut w = sim_world::Writer::new();
    w.u32(1);
    a_biped(5).write(&mut w);
    let mut body = w.finish();
    let kind_at = 4 + 4 + 4 + 24;
    body[kind_at] = 2;
    assert!(s.decode(crate::store::VERSION, &body).is_err());
    assert!(s.decode(crate::store::VERSION + 1, &[0, 0, 0, 0]).is_err());
}
