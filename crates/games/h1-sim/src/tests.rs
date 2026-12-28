//! The store, the lookup and the empty steps over invented tags (no game
//! data).

use h1_contract::physics::entry::{self, Entry, Kind};
use h1_contract::physics::{materials, tail, unit, vehicle};
use sim_objects::steps::{Marker, StepEvent};
use sim_tags::{Fault, TagBytes, TagLoc};

use crate::lookup::LookupError;
use crate::physics::Pose;
use crate::state::{BipedState, Body, H1Object, Kept, PointState, VehicleState};
use crate::store::Missing;
use crate::vehicle::{Input, Outcome};
use crate::world::Plane;
use crate::H1Store;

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
        let parts = [&e.phys, &e.words, &e.unit, &e.materials, &e.nodes, &e.player, &e.tail];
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
/// other part zero but the type word (the tail names nothing).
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
        player: Vec::new(),
        tail: vec![0u8; tail::HEAD_LEN],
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
const BIPD_ENTRY: u32 = 0xe400_000a;
const BIPD: u32 = 0xe500_000b;

fn tags() -> Tags {
    let mut t = Tags::default();
    t.entry(ENTRY, 0x10_0000, &vehicle_entry(1));
    t.tag(VEHI, *b"vehi", 0x20_0000, definition(Some(ENTRY)));
    t.tag(HALO2, *b"vehi", 0x30_0000, definition(None));
    t.entry(BIPD_ENTRY, 0x40_0000, &biped_entry());
    t.tag(BIPD, *b"bipd", 0x50_0000, definition(Some(BIPD_ENTRY)));
    t
}

/// A biped entry: every word zero, no contact points, and no `player`
/// part (an entry written before the converter kept it).
fn biped_entry() -> Entry {
    Entry {
        kind: Kind::Biped,
        phys: Vec::new(),
        words: vec![0u8; h1_contract::physics::biped::ROOT_LEN],
        unit: vec![0u8; unit::LEN],
        materials: vec![0u8; materials::TYPES * materials::WORDS_LEN],
        nodes: Vec::new(),
        player: Vec::new(),
        tail: Vec::new(),
    }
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
    assert_eq!(s.step(0x0001_0001, &Input::default(), &mut Plane::ground(0.0)), None);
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
    // Type 1, the wheeled control (slice 9): with the host's pose and no
    // `phys` the update runs, the physics skipped.
    s.objects.get_mut(&0x0002_0002).unwrap().pose = Some(Pose {
        position: [0.0, 0.0, 1.0],
        velocity: [0.0; 3],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        angular: [0.0; 3],
    });
    match s.step(0x0002_0002, &Input::default(), &mut Plane::ground(0.0)) {
        Some(Outcome::Ran(tail)) => assert!(!tail.physics),
        other => panic!("the wheeled update runs: {other:?}"),
    }
}

#[test]
fn a_mark_whose_entry_does_not_resolve_is_a_named_error() {
    let mut t = tags();
    // A mark naming a datum with no tag.
    t.tag(0xe400_001a, *b"vehi", 0x80_0000, definition(Some(0xe500_0042)));
    let mut s = H1Store::new();
    assert_eq!(s.create(&t, 1, loc(&t, 0xe400_001a)), Err(LookupError::NoTag { datum: 0xe500_0042 }));
    // A mark naming a tag of another group.
    t.tag(0xe600_001b, *b"vehi", 0x90_0000, definition(Some(HALO2)));
    assert_eq!(
        s.create(&t, 2, loc(&t, 0xe600_001b)),
        Err(LookupError::NotAnEntry { datum: HALO2, group: *b"vehi" })
    );
    // A mark naming an entry the converter would have refused.
    t.entry(0xe700_001c, 0xa0_0000, &vehicle_entry(9));
    t.tag(0xe800_001d, *b"vehi", 0xb0_0000, definition(Some(0xe700_001c)));
    assert!(matches!(
        s.create(&t, 3, loc(&t, 0xe800_001d)),
        Err(LookupError::Entry { datum: 0xe700_001c, why: h1_contract::physics::Error::UnknownType { word: 9 } })
    ));
    assert!(s.objects().next().is_none());
}

fn a_vehicle(handle: u32) -> H1Object {
    H1Object {
        handle,
        entry: ENTRY,
        force: [1.0, -2.5, 3.25],
        torque: [0.0, f32::MIN_POSITIVE, -0.0],
        flags: 0x0100_0022,
        pose: Some(Pose {
            position: [1.0, 2.0, 3.0],
            velocity: [0.125, 0.0, -0.25],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            angular: [0.0, -0.0, 0.0625],
        }),
        body: Body::Vehicle(VehicleState {
            speed: 0.75,
            slide: -0.125,
            turn: 0.5,
            flags: 0x19,
            rest_ticks: -3,
            air_ticks: 255,
            flip_kind: 3,
            flip_ticks: 29,
            ground_ticks: 7,
            travel: [0.25, -0.0, 0.5],
            hover: 0.375,
            flight: -0.625,
            suspension: [0, 1, 0x7f, 0x80, 0xfe, 0xff, 3, 9],
            seed: 0x8000_0001,
            points: vec![PointState::REST, PointState { flags: 0x8001, depth: 0.03125, material: 31 }],
        }),
    }
}

fn a_biped(handle: u32) -> H1Object {
    H1Object {
        handle,
        entry: ENTRY,
        force: [0.0; 3],
        torque: [0.0; 3],
        flags: 0,
        pose: None,
        body: Body::Biped(BipedState {
            next_crouch: true,
            flags: 3,
            turn_mode: 1,
            ground: 0x0007_0001,
            airborne_ticks: 9,
            state_ticks: 2,
            landing: 1,
            action: 1,
            bank: -0.25,
            normal: [0.0, 0.6, 0.8],
            kept: Kept {
                action_ticks: [2, 9],
                probe_time: 77,
                settle_ticks: 3,
                melee: [4, 5],
                ragdoll: [1, 6],
                ride_ticks: -3,
                ride_unit: 0x0008_0001,
                ground_object: 0x0009_0002,
                last_position: [1.5, -2.0, 0.25],
                ground_d: 0.75,
                riding: u32::MAX,
                bump_object: 0x000a_0003,
                bump_ticks: 4,
            },
        }),
    }
}

#[test]
fn the_kept_words_go_into_the_frame_and_come_back_whole() {
    let Body::Biped(state) = a_biped(1).body else { panic!("a biped") };
    let mut frame = crate::biped::Frame::default();
    state.kept.load(&mut frame);
    assert_eq!((frame.ride_ticks, frame.bump_object, frame.last_position), (-3, 0x000a_0003, [1.5, -2.0, 0.25]));
    assert_eq!(Kept::keep(&frame), state.kept);
    assert_eq!(Kept::default(), Kept::keep(&crate::biped::Frame::default()));
}

#[test]
fn a_save_restores_byte_equal_and_into_the_same_objects() {
    let mut s = H1Store::new();
    for o in [a_vehicle(0x0003_0001), a_biped(0x0004_0002)] {
        s.objects.insert(o.handle, o);
    }
    s.seed = 0x3c6e_f35f;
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
    assert_eq!(h1.seed, 0x3c6e_f35f);
    // The entries are derived: a restored store steps nothing until its
    // objects' entries are read again.
    assert_eq!(back.get_mut::<H1Store>().step(0x0003_0001, &Input::default(), &mut Plane::ground(0.0)), None);
    assert_eq!(back.get_mut::<H1Store>().missing(0x0003_0001), Missing::Entry(ENTRY));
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
    // Count, handle, entry, force and torque, flags, the pose marker (no
    // pose): then the body's kind.
    let kind_at = 4 + 4 + 4 + 24 + 4 + 1;
    body[kind_at] = 2;
    assert!(s.decode(crate::store::VERSION, &body).is_err());
    // A pose marker that is neither 0 nor 1.
    body[kind_at] = 1;
    body[kind_at - 1] = 2;
    assert!(s.decode(crate::store::VERSION, &body).is_err());
    assert!(s.decode(crate::store::VERSION + 1, &[0, 0, 0, 0]).is_err());
}

#[test]
fn an_object_the_step_meets_first_is_filled_from_its_entry() {
    let t = tags();
    let mut s = H1Store::new();
    assert_eq!(s.missing(0x0009_0001), Missing::Object);
    let (_, read) = crate::lookup::entry(&t, ENTRY).unwrap();
    s.fill(0x0009_0001, ENTRY, read);
    assert_eq!(s.missing(0x0009_0001), Missing::Nothing);
    let o = s.get(0x0009_0001).unwrap();
    assert_eq!((o.entry, o.pose, o.flags), (ENTRY, None, 0));
    // A second fill keeps the state.
    s.objects.get_mut(&0x0009_0001).unwrap().flags = 0x20;
    let (_, read) = crate::lookup::entry(&t, ENTRY).unwrap();
    s.fill(0x0009_0001, ENTRY, read);
    assert_eq!(s.get(0x0009_0001).unwrap().flags, 0x20);
}

/// A host over the invented tags: its store, the body it reads, the body,
/// gaps and events the step hands it, the markers it answers and the
/// structure it lends, if any.
struct Host {
    store: Option<H1Store>,
    tags: Tags,
    definition: u32,
    body: sim_objects::steps::Body,
    placed: Option<sim_objects::steps::Body>,
    gaps: Vec<&'static str>,
    events: Vec<(u32, StepEvent)>,
    markers: Vec<String>,
    structure: Option<Lent>,
    motion: Option<sim_objects::steps::Motion>,
    moved: Option<sim_objects::steps::Motion>,
}

/// A structure a host lends: a BSP with no records in a made-up image,
/// and its materials' names.
struct Lent {
    image: sim_collision::synth::Image,
    bsp: sim_collision::Bsp,
    materials: Vec<Option<String>>,
    generation: u64,
}

const BSP_AT: u32 = 0x1000;

fn lent(materials: &[Option<&str>], generation: u64) -> Lent {
    use sim_collision::synth::{Builder, CONSTS, Image};
    let mut image = Image::new(BSP_AT, 0x400);
    Builder::default().write(BSP_AT, |at, b| image.put(at, b));
    let header = sim_collision::Bsp::read_header(&image, BSP_AT).unwrap();
    let bsp = sim_collision::Bsp::decode(&image, BSP_AT, header, &CONSTS).unwrap();
    let materials = materials.iter().map(|m| m.map(str::to_owned)).collect();
    Lent { image, bsp, materials, generation }
}

impl Lent {
    fn view(&self) -> sim_objects::steps::StructureView<'_> {
        sim_objects::steps::StructureView {
            bsp: &self.bsp,
            memory: &self.image,
            generation: self.generation,
            structure: BSP_AT,
            leaf_clusters: &[],
            materials: &self.materials,
            intact: None,
            world_bounds: ([-100.0; 3], [100.0; 3]),
            vehicle_limits: (0.0, 0.0),
        }
    }
}

impl Host {
    fn new(definition: u32) -> Self {
        Host {
            store: Some(H1Store::new()),
            tags: tags(),
            definition,
            body: sim_objects::steps::Body {
                position: [1.0, 2.0, 3.0],
                forward: [1.0, 0.0, 0.0],
                up: [0.0, 0.0, 1.0],
                ..Default::default()
            },
            placed: None,
            gaps: Vec::new(),
            events: Vec::new(),
            markers: Vec::new(),
            structure: None,
            motion: None,
            moved: None,
        }
    }
}

impl sim_objects::steps::StepHost for Host {
    fn store(&mut self, kind: u16) -> Option<&mut dyn sim_world::Store> {
        if kind != crate::store::KIND {
            return None;
        }
        self.store.as_mut().map(|s| s as &mut dyn sim_world::Store)
    }
    fn motion(&mut self, _: u32) -> Option<sim_objects::steps::Motion> {
        self.motion
    }
    fn set_motion(&mut self, _: u32, m: &sim_objects::steps::Motion) {
        self.moved = Some(*m);
    }
    fn biped(&mut self, _: u32) -> Option<std::sync::Arc<sim_tags::generated::Bipd>> {
        None
    }
    fn definition(&mut self, _: u32) -> Option<u32> {
        Some(self.definition)
    }
    fn with_tags(&mut self, f: &mut dyn FnMut(&dyn TagBytes)) -> bool {
        f(&self.tags);
        true
    }
    fn body(&mut self, _: u32) -> Option<sim_objects::steps::Body> {
        Some(self.body)
    }
    fn set_body(&mut self, _: u32, body: &sim_objects::steps::Body) {
        self.placed = Some(*body);
    }
    fn with_structure(&mut self, f: &mut dyn FnMut(&sim_objects::steps::StructureView<'_>)) -> bool {
        let Some(lent) = &self.structure else {
            return false;
        };
        f(&lent.view());
        true
    }
    fn note_gap(&mut self, why: &'static str) {
        self.gaps.push(why);
    }
    fn event(&mut self, object: u32, event: &StepEvent) {
        self.events.push((object, event.clone()));
    }
    fn markers(&mut self, _: u32, name: &str) -> Option<Vec<Marker>> {
        self.markers.push(name.to_owned());
        Some(Vec::new())
    }
}

#[test]
fn the_seam_reads_a_vehicle_it_meets_first_into_the_hosts_store() {
    use sim_objects::movement::Kind;
    use sim_objects::steps::{MovementStep, Step};
    let step = crate::seam::Halo1Movement;

    // No store: the composition root did not register it.
    let mut host = Host::new(VEHI);
    host.store = None;
    assert_eq!(step.step(Kind::Vehicle, 0x000a_0001, &mut host), Step::Unported(crate::seam::NO_STORE));

    // The store reads the entry the definition marks; with no structure
    // lent the step stops there and the state stays.
    let mut host = Host::new(VEHI);
    assert_eq!(step.step(Kind::Vehicle, 0x000a_0001, &mut host), Step::Unported(crate::seam::NO_STRUCTURE));
    let o = host.store.as_ref().unwrap().get(0x000a_0001).expect("the store holds the object");
    assert_eq!(o.entry, ENTRY);
    assert_eq!(host.store.as_mut().unwrap().missing(0x000a_0001), Missing::Nothing);
    assert!(host.placed.is_none() && host.gaps.is_empty());

    // A Halo 2 definition carries no mark.
    let mut host = Host::new(HALO2);
    assert_eq!(step.step(Kind::Vehicle, 0x000b_0001, &mut host), Step::Unported(crate::seam::NO_ENTRY));
    assert!(host.store.as_ref().unwrap().objects().next().is_none());

    // A biped reads the host's motion first: a host with none stops there,
    // its state back in the store.
    let mut host = Host::new(VEHI);
    assert_eq!(step.step(Kind::Biped, 0x000c_0001, &mut host), Step::Unported(crate::seam::NO_MOTION));
    assert!(host.store.as_ref().unwrap().get(0x000c_0001).is_some());
    // Halo 1's biped turns itself; its vehicles do not take the host's facing.
    assert!(step.owns_facing(Kind::Biped) && !step.owns_facing(Kind::Vehicle));
    assert!(!step.needs_biped_ground());
}

#[test]
fn a_rewound_handle_uses_its_live_definition_even_when_both_entries_are_cached() {
    use sim_objects::movement::Kind;
    use sim_objects::steps::{MovementStep, Step};
    let step = crate::seam::Halo1Movement;
    let mut host = Host::new(VEHI);
    let handle = 0x000a_0001;
    assert_eq!(step.step(Kind::Vehicle, handle, &mut host), Step::Unported(crate::seam::NO_STRUCTURE));
    host.store.as_mut().unwrap().objects.get_mut(&handle).unwrap().flags = 0x20;
    host.definition = BIPD;
    assert_eq!(step.step(Kind::Biped, handle, &mut host), Step::Unported(crate::seam::NO_MOTION));
    let crew = host.store.as_ref().unwrap().get(handle).unwrap();
    assert_eq!((crew.entry, crew.flags, crew.pose), (BIPD_ENTRY, 0, None));
    assert!(matches!(crew.body, Body::Biped(_)));

    host.store.as_mut().unwrap().objects.get_mut(&handle).unwrap().flags = 0x20;
    assert_eq!(step.step(Kind::Biped, handle, &mut host), Step::Unported(crate::seam::NO_MOTION));
    assert_eq!(host.store.as_ref().unwrap().get(handle).unwrap().flags, 0x20);
    host.definition = VEHI;
    assert_eq!(step.step(Kind::Vehicle, handle, &mut host), Step::Unported(crate::seam::NO_STRUCTURE));
    let vehicle = host.store.as_ref().unwrap().get(handle).unwrap();
    assert_eq!((vehicle.entry, vehicle.flags), (ENTRY, 0));
    assert!(matches!(vehicle.body, Body::Vehicle(_)));

    host.definition = HALO2;
    assert_eq!(step.step(Kind::Vehicle, handle, &mut host), Step::Unported(crate::seam::NO_ENTRY));
}

#[test]
fn a_players_biped_whose_entry_holds_no_player_information_is_its_gap() {
    use sim_objects::movement::Kind;
    use sim_objects::steps::{Motion, MovementStep, Step};
    let step = crate::seam::Halo1Movement;
    let mut host = Host::new(BIPD);
    host.motion = Some(Motion { position: [0.0, 0.0, 1.0], player: true, ..Motion::default() });
    // No structure lent: the step stops there, the biped back in the store.
    assert_eq!(step.step(Kind::Biped, 0x000f_0001, &mut host), Step::Unported(crate::seam::NO_STRUCTURE));
    let o = host.store.as_ref().unwrap().get(0x000f_0001).expect("the store holds the biped");
    assert_eq!(o.entry, BIPD_ENTRY);
    // With the structure, a player's biped needs the matg's player words.
    host.structure = Some(lent(&[Some("hard_terrain_stone")], 0));
    assert_eq!(step.step(Kind::Biped, 0x000f_0001, &mut host), Step::Unported(crate::host::NO_PLAYER_INFORMATION));
    assert!(host.moved.is_none(), "a step that did not run writes nothing back");
}

#[test]
fn a_fixed_seat_animates_without_driving_its_host_body() {
    let mut t = tags();
    t.entry(0xe900_0010, 0x80_0000, &vehicle_entry(6));
    let (_, read) = crate::lookup::entry(&t, 0xe900_0010).unwrap();
    let mut o = H1Object::at_rest(0x000d_0001, 0xe900_0010, &read);
    let head = Host::new(VEHI).body;
    let control = sim_objects::steps::Control::default();
    let (outcome, placed) = crate::seam::tick(&mut o, &read, &head, &control, &[], &[], &mut Plane::ground(0.0));
    // No `phys`: the physics does not run; no graph, no animation; the
    // blur turns on (a blur speed of 0 is reached at rest).
    let tail = crate::vehicle::Tail { events: vec![StepEvent::Blur { on: true }], physics: false };
    assert_eq!(outcome, Outcome::Ran(tail));
    // The outputs are published: the export's sources are all 0, so the
    // inputs start at 0; the blur bit is set.
    let out = crate::outputs::read(0x000d_0001).expect("a tick publishes");
    assert_eq!((out.inputs, out.suspension, out.blur), ([0.0; 4], [0; 8], true));
    assert_eq!(o.pose.unwrap().position, head.position);
    assert!(placed.is_none());

    // The host moved the seat by less than the reconcile tolerance.
    // Opening still runs, with no impulse back to the closed pose.
    let mut read = read;
    read.tail.graph = true;
    let mut moved = head;
    moved.position[2] -= 0.004635;
    let (outcome, placed) = crate::seam::tick(&mut o, &read, &moved, &control, &[], &[], &mut Plane::ground(0.0));
    let Outcome::Ran(tail) = outcome else { panic!("seat step did not run") };
    assert!(!tail.physics && tail.events.contains(&StepEvent::Animate));
    assert_eq!(o.pose.unwrap().position, moved.position);
    assert!(placed.is_none());

    // An attached vehicle is its parent's to place.
    let attached = sim_objects::steps::Body { attached: true, ..head };
    let (_, placed) = crate::seam::tick(&mut o, &read, &attached, &control, &[], &[], &mut Plane::ground(0.0));
    assert!(placed.is_none());
}

#[test]
fn a_lent_structure_carries_the_step_past_the_structure_gap() {
    use sim_objects::movement::Kind;
    use sim_objects::steps::{MovementStep, Step};
    let step = crate::seam::Halo1Movement;
    let mut host = Host::new(VEHI);
    host.structure = Some(lent(&[Some("hard_terrain_stone")], 0));
    // The entry is type 1: the step runs on into the wheeled control
    // (slice 9), not stopping at the structure's gap.
    assert_ne!(step.step(Kind::Vehicle, 0x000e_0001, &mut host), Step::Unported(crate::seam::NO_STRUCTURE));
    assert!(host.store.as_ref().unwrap().get(0x000e_0001).is_some(), "the state went back to the store");
    // The tick's events reach the host; a definition naming no thruster
    // effect asks for no markers.
    assert_eq!(host.events, vec![(0x000e_0001, StepEvent::Blur { on: true })]);
    assert!(host.markers.is_empty());
}

#[test]
fn material_types_map_names_once_per_generation() {
    use h1_contract::physics::h2_materials::types::{METAL_THICK, STONE};
    let names = [Some("hard_terrain_stone"), None, Some("no_such_material")];
    let a = lent(&names, 41);
    assert_eq!(&*crate::seam::material_types(&a.view()), &[Some(STONE), None, None]);
    // The same generation keeps the first mapping (the tables did not
    // change, by the view's promise).
    let b = lent(&[Some("hard_metal_thick")], 41);
    assert_eq!(crate::seam::material_types(&b.view()).len(), 3);
    // A new generation maps anew; 0 always does.
    let c = lent(&[Some("hard_metal_thick")], 42);
    assert_eq!(&*crate::seam::material_types(&c.view()), &[Some(METAL_THICK)]);
    let d = lent(&[Some("hard_terrain_stone")], 0);
    assert_eq!(&*crate::seam::material_types(&d.view()), &[Some(STONE)]);
}

/// A Halo 2 vehicle definition the level build made an `h1mv` record for:
/// it carries the mark naming the entry, as a converted one does.
const MADE: u32 = 0xe600_000c;

/// The route the vehicle `definition` in `format` takes under the
/// sandbox's Gameplay (`model`, `own_game`) with Halo 1's step registered.
fn vehicle_route(
    model: sim_objects::movement::MovementModel,
    own_game: bool,
    format: sim_tags::formats::TagFormat,
    definition: u32,
) -> sim_objects::movement::Route {
    vehicle_route_body(model, own_game, format, definition, false)
}

/// A step that moves bipeds only, as Halo 3's: its vehicles are in Halo 2's
/// form, and Halo 2's step drives them.
struct BipedsOnly;

impl sim_objects::steps::MovementStep for BipedsOnly {
    fn model(&self) -> sim_objects::movement::MovementModel {
        sim_objects::movement::MovementModel::Halo3
    }
    fn serves(&self, kind: sim_objects::movement::Kind) -> bool {
        kind == sim_objects::movement::Kind::Biped
    }
    fn claims(&self, format: sim_tags::formats::TagFormat) -> bool {
        format == sim_tags::formats::TagFormat::Halo3
    }
    fn step(&self, _: sim_objects::movement::Kind, _: u32, _: &mut dyn sim_objects::steps::StepHost) -> sim_objects::steps::Step {
        sim_objects::steps::Step::Unported("bipeds only")
    }
}

/// [`vehicle_route`] for a definition with or without a complete Halo 2
/// body (`sim_objects::vehicle_body::Halo2Body::complete`).
fn vehicle_route_body(
    model: sim_objects::movement::MovementModel,
    own_game: bool,
    format: sim_tags::formats::TagFormat,
    definition: u32,
    halo2_body: bool,
) -> sim_objects::movement::Route {
    use sim_objects::movement::route;
    let mut steps = sim_objects::steps::MovementSteps::default();
    steps.register(std::sync::Arc::new(sim_objects::vehicle::Halo2Step));
    crate::seam::register_in(&mut steps);
    steps.register(std::sync::Arc::new(BipedsOnly));
    let mut host = Host::new(definition);
    host.tags.tag(MADE, *b"vehi", 0x60_0000, self::definition(Some(ENTRY)));
    let game = steps.vehicle_model(model, own_game, format, halo2_body);
    let (driver, data) = steps.vehicle_claim(game, definition, &mut host);
    route(driver, sim_objects::movement::Kind::Vehicle, data)
}

#[test]
fn gameplay_and_the_definitions_record_pick_whether_halo_1s_step_moves_a_vehicle() {
    use sim_objects::movement::MovementModel::{Halo1, Halo2, Halo3};
    use sim_objects::movement::Route;
    use sim_tags::formats::TagFormat;
    // Halo 1: its step on every vehicle that names an entry, native or
    // made; one that names none is a gap.
    assert_eq!(vehicle_route(Halo1, false, TagFormat::Halo1, VEHI), Route::Registered(Halo1));
    assert_eq!(vehicle_route(Halo1, false, TagFormat::Halo2, MADE), Route::Registered(Halo1));
    for format in [TagFormat::Halo2, TagFormat::Halo3] {
        assert_eq!(vehicle_route(Halo1, false, format, HALO2), Route::Gap(Halo1), "{format:?}");
    }
    // Halo 2 and Halo 3: a Halo 1 vehicle with no complete Halo 2 body is
    // pinned to Halo 1's step; one with it (a refit drive, wheel phantom
    // and all) and the rest run Halo 2's step, its update (Halo 3's
    // step moves bipeds only and hands its vehicles to it).
    for model in [Halo2, Halo3] {
        assert_eq!(vehicle_route(model, false, TagFormat::Halo1, VEHI), Route::Registered(Halo1), "{model}");
        assert_eq!(vehicle_route_body(model, false, TagFormat::Halo1, VEHI, true), Route::Native(Halo2), "{model}");
        assert_eq!(vehicle_route_body(Halo1, false, TagFormat::Halo1, VEHI, true), Route::Registered(Halo1));
        assert_eq!(vehicle_route(model, false, TagFormat::Halo1, HALO2), Route::Gap(Halo1), "{model}: no entry");
        for definition in [MADE, HALO2] {
            assert_eq!(vehicle_route(model, false, TagFormat::Halo2, definition), Route::Native(Halo2), "{model}");
        }
    }
    // Its own game: a Halo 1 vehicle runs Halo 1's step whatever the model.
    for model in [Halo1, Halo2, Halo3] {
        assert_eq!(vehicle_route(model, true, TagFormat::Halo1, VEHI), Route::Registered(Halo1));
        let want = if model == Halo1 { Route::Registered(Halo1) } else { Route::Native(Halo2) };
        assert_eq!(vehicle_route(model, true, TagFormat::Halo2, MADE), want);
    }
}

#[test]
fn a_vehicle_claim_reads_the_mark_once_into_the_store() {
    use sim_objects::steps::MovementStep;
    let step = crate::seam::Halo1Movement;
    let mut host = Host::new(VEHI);
    assert!(step.claims_vehicle(VEHI, &mut host));
    // The store answers next time, with the tags gone.
    host.tags = Tags::default();
    assert!(step.claims_vehicle(VEHI, &mut host));
    assert!(!step.claims_vehicle(HALO2, &mut host));
    // Another game's record: Halo 1's step names the vehicle Halo 1's.
    let mut steps = sim_objects::steps::MovementSteps::default();
    crate::seam::register_in(&mut steps);
    let h2 = sim_objects::movement::MovementModel::Halo2;
    assert_eq!(steps.vehicle_record(h2, VEHI, &mut host), Some(sim_objects::movement::MovementModel::Halo1));
    assert_eq!(steps.vehicle_record(h2, HALO2, &mut host), None);
}


/// Halo 2's hover hold (`vehicle_hover`, a `recording_play_and_hover`'s
/// end) sets Halo 1's plane hold on the vehicle, and its release clears it.
#[test]
fn halo2_hover_is_the_plane_hold() {
    let mut t = tags();
    t.entry(0xe900_0010, 0x80_0000, &vehicle_entry(6));
    let (_, read) = crate::lookup::entry(&t, 0xe900_0010).unwrap();
    let mut o = H1Object::at_rest(0x000d_0002, 0xe900_0010, &read);
    let head = Host::new(VEHI).body;
    let held = |o: &H1Object| match &o.body {
        crate::state::Body::Vehicle(v) => v.flags & crate::vehicle::plane::HELD != 0,
        _ => panic!("a vehicle"),
    };
    let hover = sim_objects::steps::Control { hover: true, ..Default::default() };
    crate::seam::tick(&mut o, &read, &head, &hover, &[], &[], &mut Plane::ground(0.0));
    assert!(held(&o));
    let free = sim_objects::steps::Control::default();
    crate::seam::tick(&mut o, &read, &head, &free, &[], &[], &mut Plane::ground(0.0));
    assert!(!held(&o));
}

#[test]
fn deletion_forgets_only_the_salted_object_including_its_exports() {
    let old = 0xff01_0234;
    let new = 0xff02_0234;
    let mut store = H1Store::new();
    for h in [old, new] {
        store.put(a_vehicle(h));
        crate::outputs::publish(h, crate::outputs::Outputs::default());
        crate::reconcile::note_throttle(h, [1.0, 0.0]);
    }
    store.remove(old);
    assert_eq!(store.get(old), None);
    assert_eq!(crate::outputs::read(old), None);
    assert_eq!(crate::reconcile::noted(old), None);
    assert_eq!(store.get(new), Some(&a_vehicle(new)));
    assert!(crate::outputs::read(new).is_some());
    assert!(crate::reconcile::noted(new).is_some());
    store.remove(new);
}

#[test]
fn only_a_salted_player_record_routes_foreign_players_to_the_match_step() {
    use sim_objects::movement::{route, Data, Kind, MovementModel::Halo1, Route};
    use sim_tags::formats::TagFormat;
    let mut steps = sim_objects::steps::MovementSteps::default();
    crate::seam::register_in(&mut steps);
    let mut tags = tags();
    assert!(!crate::lookup::player_record(&tags, BIPD));
    let mut e = biped_entry();
    e.player.resize(h1_contract::physics::player::FULL, 0);
    tags.entry(0x7000_001a, 0x70_0000, &e);
    tags.tag(MADE, *b"bipd", 0x60_0000, definition(Some(0x7000_001a)));
    assert!(!crate::lookup::player_record(&tags, MADE ^ 0x10000));
    for format in [TagFormat::Halo2, TagFormat::Halo3] {
        let claim = steps.claim(Halo1, Kind::Biped, format);
        for (id, want) in [(MADE, Route::Registered(Halo1)), (BIPD, Route::Gap(Halo1))] {
            let data = Data { claim, globals: crate::lookup::player_record(&tags, id), native: false };
            assert_eq!(route(Halo1, Kind::Biped, data), want, "{format:?}");
        }
    }
}
