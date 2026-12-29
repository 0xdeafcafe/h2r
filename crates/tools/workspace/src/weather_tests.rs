//! A document's rain on an invented level of three clusters, one of them
//! indoors: built whole, laid over the map's file, and laid again.
use std::io::Cursor;

use map::Map;
use map::build::{BspField, TagPayload};
use sky_edit::air::{Shape, Volume};
use skybox::carried::Carried as Held;
use tags::decorators::read_bsp;
use tags::repo::{RawRes, Region, Tree};

use super::*;
use crate::structures::{DESCRIPTOR, DESCRIPTORS, STRUCTURE};
use crate::tests::{base, cc};

const SCENARIO: &str = "invented\\scenarios\\tiny";
const OWN: &str = "invented\\weather\\own";

/// The disc's weather of an invented disc: a plate and a particle system.
struct Disc(LooseTag);

impl TagSource for Disc {
    fn keys(&self) -> Vec<TagKey> {
        vec![self.0.key.clone()]
    }
    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        Ok((*key == self.0.key).then(|| self.0.clone()))
    }
    fn raw(&mut self, _: &RawRes) -> tags::repo::Result<Vec<u8>> {
        Err(tags::repo::Error::Invalid("no raw here".into()))
    }
    fn groups(&self) -> Vec<map::TagGroup> {
        vec![map::TagGroup { class: WEAT, parent: None, grandparent: None }]
    }
}

fn node(size: usize, count: u32, fields: Vec<(u32, Value)>) -> Node {
    let mut bytes = vec![0; size * count as usize];
    for (at, _) in &fields {
        bytes[*at as usize] = 1;
    }
    Node { bytes, count, size: size as u32, align: 4, fields }
}

fn floats(node: &mut Node, of: &[(usize, f32)]) {
    for (at, v) in of {
        node.bytes[*at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
}

fn disc(sky: &Sky) -> Held {
    let mut root = node(0xb0, 1, vec![(PARTICLES, Value::Block(1)), (PLATES, Value::Block(2))]);
    floats(&mut root, &[(0x28, 2.0)]);
    let mut drops = node(0x8c, 1, Vec::new());
    floats(&mut drops, &[(0x18, 10.0), (0x24, 0.5), (0x70, 0.5)]);
    let mut plates = node(0x3a8, 1, Vec::new());
    floats(&mut plates, &[(0x24, 4.0), (0x48, 1.0), (0x88, 0.5), (0x98, 0.8), (0x9c, 0.8), (0xa0, 0.8)]);
    let (_, key) = weather_source(sky).unwrap();
    let tree = Tree { region: Region::Metadata, nodes: vec![root, drops, plates], raws: Vec::new(), losses: Vec::new(), format: Default::default() };
    let mut out = Held::default();
    out.take(&mut Disc(LooseTag { key: key.clone(), body: Body::Tree(tree) }), &key).unwrap();
    out
}

/// Three clusters side by side, ten units wide each. The last is indoors.
/// With `own`, the level has weather of its own in the second.
fn structure(own: Option<TagId>) -> Block {
    let mut clusters = Block::zeroed(3 * CLUSTER);
    for i in 0..3 {
        let at = i * CLUSTER;
        let left = 10.0 * i as f32;
        for (n, v) in [left, left + 10.0, 0.0, 10.0, 0.0, 10.0].into_iter().enumerate() {
            clusters.put_f32(at + BOUNDS + 4 * n, v);
        }
        clusters.bytes[at + SKY] = if i == 2 { 0xff } else { 0 };
        let wet = own.is_some() && i == 1;
        clusters.bytes[at + WEATHER..at + WEATHER + 2].copy_from_slice(&if wet { 0i16 } else { -1 }.to_le_bytes());
    }
    let mut root = Block::zeroed(0x23c);
    root.block(CLUSTERS as u32, 3, clusters);
    if let Some(own) = own {
        root.block(PALETTE as u32, 1, entry(own, "own"));
        let place = Place { centre: [15.0, 5.0, 5.0], radius: 1.0, planes: vec![[0.0, 0.0, 1.0, 7.0]] };
        root.block(POLYHEDRA as u32, 1, polyhedron(&place));
    }
    root
}

/// The level's file, and its structure.
fn level(rains: bool) -> (Vec<u8>, TagId) {
    let mut set = base();
    for g in [b"scnr", b"sbsp", b"weat"] {
        set.add_group(cc(g), None, None);
    }
    let mut add = |group, name, payload| set.add_tag(cc(group), name, payload).unwrap();
    let scenario = add(b"scnr", SCENARIO, TagPayload::Empty);
    let own = rains.then(|| add(b"weat", OWN, TagPayload::Built(Block::zeroed(0xb0))));
    let bsp = add(b"sbsp", SCENARIO, TagPayload::Built(structure(own)));
    let section = set.add_bsp(bsp, None);
    let mut descriptor = Block::zeroed(DESCRIPTOR);
    for (at, field) in [(0, BspField::FileOffset), (4, BspField::Size), (8, BspField::Address)] {
        descriptor.fixup(at, FixupKind::Bsp { section, field });
    }
    descriptor.tag_ref(STRUCTURE as u32, bsp).tag_ref(0x18, TagId::NULL);
    let mut root = Block::zeroed(0x3e0);
    root.block(DESCRIPTORS, 1, descriptor);
    set.tag_mut(scenario).unwrap().payload = TagPayload::Built(root);
    set.scenario = scenario;
    set.globals = set.find(cc(b"matg"), "globals\\globals").unwrap();
    (set.build().unwrap().0, bsp)
}

/// What a built map has of its weather.
#[derive(Clone, Debug, PartialEq)]
struct Lies {
    /// The names of the weather tags its palette lists.
    listed: Vec<String>,
    /// Each cluster's place in that list.
    clusters: Vec<i16>,
    /// Each dry place's middle and its planes.
    dry: Vec<([f32; 3], usize)>,
}

fn lies(file: &[u8], bsp: TagId) -> Lies {
    let mut map = Map::from_reader(Cursor::new(file)).unwrap();
    let at = map.tag(bsp).unwrap().location.unwrap().address;
    let mut bytes = read_bsp(&mut map, bsp).unwrap();
    // What a build put in the ordinary metadata lies past the structure.
    let space = map.metadata_space().unwrap();
    let from = space.virtual_base - at;
    let more = map.read_file_range(space.file_offset, space.size.into()).unwrap();
    bytes.resize(from as usize, 0);
    bytes.extend(more);
    let view = TagView::new(&bytes, at);
    let root = view.at(0, CLUSTERS + 8).unwrap();
    let listed = view.block(root, PALETTE, ENTRY).unwrap();
    let listed = listed.iter().map(|e| {
        let id = TagId(u32::from_le_bytes(e[0x24..0x28].try_into().unwrap()));
        map.tag(id).unwrap().name.clone().unwrap()
    });
    let float = |b: &[u8], at: usize| f32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    Lies {
        listed: listed.collect(),
        clusters: view.block(root, CLUSTERS, CLUSTER).unwrap().iter().map(|c| i16::from_le_bytes([c[WEATHER], c[WEATHER + 1]])).collect(),
        dry: view
            .block(root, POLYHEDRA, POLYHEDRON)
            .unwrap()
            .iter()
            .map(|p| (std::array::from_fn(|i| float(p, 4 * i)), view.block(p, PLANES as usize, PLANE).unwrap().len()))
            .collect(),
    }
}

fn rain(amount: f32) -> Sky {
    let mut sky = Sky::default();
    sky.weather.rain.amount = amount.into();
    sky
}

/// A dry box in the first cluster.
fn hut() -> Volume {
    Volume { shape: Shape::Round { at: [5.0, 5.0], size: [4.0, 4.0], turn: 0.0 }, floor: 0.0, ceiling: 4.0 }
}

fn laid(base: &[u8], sky: &Sky) -> BuiltMap {
    lay_weather(base, "tiny", sky, &disc(sky)).unwrap().unwrap()
}

/// The document a built map carries.
fn carried(file: &[u8]) -> Option<Carried> {
    let mut map = Map::from_reader(Cursor::new(file)).unwrap();
    crate::xbox::carried_weather(&mut map).map(Result::unwrap)
}

/// The game reads the root by hand, so it is what the definition says.
#[test]
fn the_definition_is_the_layout() {
    let def = tags::defs::Defs::builtin().group(cc(&carried::GROUP)).expect("a wthr definition");
    assert_eq!(def.size as usize, carried::ROOT);
    let [document] = &def.fields[..] else { panic!("{} fields", def.fields.len()) };
    assert_eq!((document.name.as_str(), document.offset), ("document", 0));
}

/// One document, and both kinds of weather made from it.
#[test]
fn the_document_goes_across_whole_beside_the_games_own() {
    let (file, bsp) = level(false);
    let mut sky = rain(0.5);
    sky.weather.ash.amount = 0.2.into();
    sky.weather.lightning.often = 4.0.into();
    sky.weather.dry = vec![hut()];
    let built = laid(&file, &sky);
    let is = carried(&built.bytes).unwrap();
    assert_eq!((&is.weather, &is.wind), (&sky.weather, &sky.wind));
    assert_eq!(is.legacy, Legacy { falls: Some("rain".into()), why: None, left_out: vec!["ash".into()], dry: [1, 1] });
    assert_eq!(lies(&built.bytes, bsp).listed.len(), 1);
    // Another sky over it takes its place.
    sky.weather.rain.amount = 0.9.into();
    let again = laid(&built.bytes, &sky);
    assert_eq!(carried(&again.bytes).unwrap().weather, sky.weather);
    let map = Map::from_reader(Cursor::new(&again.bytes[..])).unwrap();
    assert_eq!(map.tags().iter().filter(|t| t.group == cc(&carried::GROUP)).count(), 1);
}

#[test]
fn lightning_alone_goes_across_with_none_of_the_games_own() {
    let (file, bsp) = level(false);
    let mut sky = Sky::default();
    sky.weather.lightning.often = 4.0.into();
    let built = lay_weather(&file, "tiny", &sky, &Held::default()).unwrap().unwrap();
    assert!(built.report.skipped.is_empty(), "{:?}", built.report.skipped);
    assert_eq!(carried(&built.bytes).unwrap().legacy, Legacy::default());
    assert_eq!(lies(&built.bytes, bsp), lies(&file, bsp));
}

#[test]
fn rain_falls_in_the_clusters_under_the_sky_and_not_in_a_dry_place() {
    let (file, bsp) = level(false);
    let mut sky = rain(0.5);
    sky.weather.dry = vec![hut()];
    let built = laid(&file, &sky);
    assert!(built.report.skipped.is_empty(), "{:?}", built.report.skipped);
    let now = lies(&built.bytes, bsp);
    assert_eq!(now.listed, [weather_source(&sky).unwrap().1.path]);
    assert_eq!(now.clusters, [0, 0, -1]);
    assert_eq!(now.dry.len(), 1, "{now:?}");
    let [x, y, _] = now.dry[0].0;
    assert!((x - 5.0).abs() < 0.1 && (y - 5.0).abs() < 0.1, "{now:?}");
    assert!(now.dry[0].1 >= 5, "a side at least each way and a lid: {now:?}");
}

#[test]
fn a_level_keeps_the_weather_it_has_where_it_has_it() {
    let (file, bsp) = level(true);
    let mut sky = rain(0.5);
    sky.weather.dry = vec![hut()];
    let now = lies(&laid(&file, &sky).bytes, bsp);
    assert_eq!(now.listed, [OWN, &weather_source(&sky).unwrap().1.path]);
    assert_eq!(now.clusters, [-1, 1, -1]);
    assert_eq!(now.dry.len(), 2);
    assert_eq!(now.dry[0], ([15.0, 5.0, 5.0], 1));
}

/// The count is the build's own, before one and after it.
#[test]
fn the_dry_places_are_counted_as_a_build_lays_them() {
    let count = |file: &[u8]| dry_places(&mut Map::from_reader(Cursor::new(file)).unwrap(), &[hut()]).unwrap();
    for rains in [false, true] {
        let (file, bsp) = level(rains);
        let mut sky = rain(0.5);
        sky.weather.dry = vec![hut()];
        let built = laid(&file, &sky);
        let has = lies(&built.bytes, bsp).dry.len();
        assert_eq!((count(&file), count(&built.bytes)), (has, has), "with its own: {rains}");
    }
}

#[test]
fn a_document_with_no_weather_changes_nothing() {
    let (file, _) = level(true);
    assert!(lay_weather(&file, "tiny", &rain(0.0), &disc(&rain(1.0))).unwrap().is_none());
}

#[test]
fn a_disc_without_the_weather_says_so_and_leaves_the_level() {
    let (file, bsp) = level(false);
    let built = lay_weather(&file, "tiny", &rain(0.5), &Held::default()).unwrap().unwrap();
    let [said] = &built.report.skipped[..] else { panic!("{:?}", built.report.skipped) };
    assert!(said.contains("no rain falls"), "{said}");
    let is = carried(&built.bytes).unwrap();
    assert_eq!(is.legacy.falls.as_deref(), Some("rain"));
    assert!(is.legacy.why.is_some(), "our own look has it all the same");
    assert_eq!(lies(&built.bytes, bsp), lies(&file, bsp));
}

#[test]
fn the_tag_has_the_documents_numbers() {
    let read = |amount: f32| {
        let (file, _) = level(false);
        let mut sky = rain(amount);
        sky.weather.tint = Some([1.0, 0.0, 0.0].into());
        let mut map = Map::from_reader(Cursor::new(laid(&file, &sky).bytes)).unwrap();
        let tag = map.tags().iter().find(|t| t.group == WEAT).unwrap().clone();
        let bytes = map.read_tag_bytes(tag.id).unwrap();
        let view = TagView::new(&bytes, tag.location.unwrap().address);
        let root = view.at(0, 0xb0).unwrap();
        let plate = view.block(root, PLATES as usize, 0x3a8).unwrap()[0];
        let float = |at: usize| f32::from_le_bytes(plate[at..at + 4].try_into().unwrap());
        (tag.name.unwrap(), float(0x88), [0x98, 0x9c, 0xa0].map(float))
    };
    let (light, seen, tint) = read(0.2);
    assert!(tint[0] > tint[1], "{tint:?}");
    let (heavier, more, _) = read(0.25);
    assert_eq!(light, heavier);
    assert!(more > seen, "{more} over {seen}");
}

/// Retail closes a level with surfaces of no material: they are its sky.
#[test]
fn rain_falls_through_the_sky_that_closes_a_level() {
    use tags::collision::{Edge, Plane, Surface, Vertex};
    let surface = |material: u16, flags: u8| Surface { plane: 0x8000, first_edge: 0, flags, breakable_surface: 0xff, material };
    let edge = |n: u16| Edge { start_vertex: n, end_vertex: (n + 1) % 3, forward_edge: (n + 1) % 3, reverse_edge: 0, left_surface: 0, right_surface: 9 };
    let corner = |x: f32, y: f32| Vertex { point: [x, y, 9.0], edge: 0 };
    let made = |material, flags| Bsp {
        planes: vec![Plane([0.0, 0.0, 1.0, 9.0])],
        surfaces: vec![surface(material, flags)],
        edges: (0..3).map(edge).collect(),
        vertices: vec![corner(0.0, 0.0), corner(1.0, 0.0), corner(0.0, 1.0)],
        ..Bsp::default()
    };
    assert_eq!(faces_of(&made(4, 0)).len(), 1, "a ceiling");
    assert!(faces_of(&made(NO_MATERIAL, 0)).is_empty(), "the sky");
    assert!(faces_of(&made(4, INVISIBLE)).is_empty(), "a wall no one sees");
}
