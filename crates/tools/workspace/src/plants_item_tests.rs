//! The `plants` item on an invented level of one structure, one side of a
//! plane inside it: built whole, and laid over the file of a built map.
use std::io::Cursor;
use std::sync::Arc;

use content::plants_doc::{Plants, file};
use map::build::{BspField, TagPayload, TagSet};
use map::Map;
use tags::decorators::{Drawn, PlantKind, read_bsp};
use tags::geometry::TagView;

use super::*;
use crate::structures::{DESCRIPTOR, DESCRIPTORS, STRUCTURE};
use crate::tests::{base, cc, pkg, target};
use crate::{Loaded, build, build_map, check_package};

const SCENARIO: &str = "invented\\scenarios\\tiny";
const REEDS: &str = "invented\\plants\\reeds";
const MOSS: &str = "invented\\plants\\moss";

fn bytes(block: &mut Block, at: usize, bytes: &[u8]) {
    block.bytes[at..at + bytes.len()].copy_from_slice(bytes);
}

/// A structure whose collision parts at `x = 0`: the side below it is
/// outside, the other is cluster 3.
fn structure() -> Block {
    let mut nodes = Block::zeroed(8);
    // The plane, then the leaf behind it and the one before it.
    bytes(&mut nodes, 0, &[0, 0, 0, 0, 0x80, 1, 0, 0x80]);
    let mut planes = Block::zeroed(16);
    planes.put_f32(0, 1.0);
    let mut collision = Block::zeroed(Bsp::STRUCTURE_SIZE);
    collision
        .block(0, 1, nodes)
        .block(8, 1, planes)
        .block(16, 2, Block::zeroed(8));
    let mut leaves = Block::zeroed(2 * LEAF);
    leaves.put_u16(0, 0xffff).put_u16(LEAF, 3);
    let mut root = Block::zeroed(0x23c);
    root.block(tags::pathfinding::SBSP_COLLISION_FIELD as u32, 1, collision)
        .block(LEAVES as u32, 2, leaves);
    root
}

/// A set of one model to lay.
fn decorator() -> Block {
    let mut variant = Block::zeroed(0x28);
    bytes(&mut variant, 0xb, &[1]);
    variant.put_f32(0xc, 1.0).put_f32(0x10, 1.0);
    let mut class = Block::zeroed(0x14);
    class.block(0xc, 1, variant);
    let mut root = Block::zeroed(0x6c);
    root.block(0x10, 1, class);
    root
}

/// A level that lists one of the two sets it has.
fn level_set() -> (TagSet, TagId) {
    let mut set = base();
    for g in [b"scnr", b"sbsp", b"DECR"] {
        set.add_group(cc(g), None, None);
    }
    let mut add = |group, name, payload| set.add_tag(cc(group), name, payload).unwrap();
    let scenario = add(b"scnr", SCENARIO, TagPayload::Empty);
    let bsp = add(b"sbsp", SCENARIO, TagPayload::Built(structure()));
    let moss = add(b"DECR", MOSS, TagPayload::Built(decorator()));
    add(b"DECR", REEDS, TagPayload::Built(decorator()));
    let section = set.add_bsp(bsp, None);
    let mut descriptor = Block::zeroed(DESCRIPTOR);
    for (at, field) in [
        (0, BspField::FileOffset),
        (4, BspField::Size),
        (8, BspField::Address),
    ] {
        descriptor.fixup(at, FixupKind::Bsp { section, field });
    }
    descriptor
        .tag_ref(STRUCTURE as u32, bsp)
        .tag_ref(0x18, TagId::NULL);
    let mut palette = Block::zeroed(ENTRY);
    palette.tag_ref(0, moss);
    let mut root = Block::zeroed(0x3e0);
    root.block(DESCRIPTORS, 1, descriptor)
        .block(PALETTE, 1, palette);
    set.tag_mut(scenario).unwrap().payload = TagPayload::Built(root);
    set.scenario = scenario;
    set.globals = set.find(cc(b"matg"), "globals\\globals").unwrap();
    (set, bsp)
}

fn row(x: f32) -> PlantRow {
    PlantRow {
        at: [x, 1.0, 0.0],
        up: [0.0, 0.0, 1.0],
        turn: 0.0,
        size: 0.5,
        tint: 0.0,
    }
}

/// A package that lays `tag` at each of `xs`.
fn lays(id: &str, tag: &str, xs: &[f32]) -> Loaded {
    let doc = doc_of(tag, xs);
    pkg(
        id,
        &[],
        &[("plants", &file("tiny"), None, "[\"tiny\"]")],
        &[(&file("tiny"), doc.to_toml().unwrap().as_bytes())],
    )
}

fn doc_of(tag: &str, xs: &[f32]) -> PlantsDoc {
    PlantsDoc {
        map: "tiny".into(),
        scenario: format!("scnr:{SCENARIO}"),
        plants: Plants(vec![Stand {
            set: format!("DECR:{tag}"),
            plants: Arc::new(xs.iter().copied().map(row).collect()),
        }]),
        whole: false,
    }
}

/// The bytes of a map file, as its caches name them.
struct Local<'a>(&'a [u8]);

impl RawSource for Local<'_> {
    fn read_raw(&mut self, pointer: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        assert_eq!(pointer.file, ResourceFile::Local);
        let at = pointer.offset as usize;
        Ok(self.0[at..at + size as usize].to_vec())
    }
}

/// The sets the map lists, and each plant's set and `x`, west to east.
fn stood(file: &[u8], bsp: TagId) -> (Vec<Option<String>>, Vec<(i8, f32)>) {
    let mut map = Map::from_reader(Cursor::new(file)).unwrap();
    let scenario = map.tags().iter().find(|t| t.group == cc(b"scnr")).unwrap().clone();
    let from = scenario.location.unwrap().address;
    let bytes = map.read_tag_bytes(scenario.id).unwrap();
    let list = TagView::new(&bytes, from);
    let list = list.block(list.at(0, 0x3e0).unwrap(), PALETTE as usize, ENTRY).unwrap();
    let named = list.iter().map(|e| {
        let id = TagId(u32::from_le_bytes(e[4..8].try_into().unwrap()));
        map.tag(id).unwrap().name.clone()
    });
    let named = named.collect();
    let root = map.tag(bsp).unwrap().location.unwrap().address;
    let bytes = read_bsp(&mut map, bsp).unwrap();
    let grid = PlantGrid::read(&TagView::new(&bytes, root)).unwrap();
    let stood = grid.map(|mut g| g.positions(&mut Local(file)).unwrap());
    let mut stood: Vec<_> = stood.into_iter().flatten().map(|(set, at)| (set, at[0])).collect();
    stood.sort_by(|a, b| a.1.total_cmp(&b.1));
    (named, stood)
}

fn is_near(stood: &[(i8, f32)], want: &[(i8, f32)]) {
    assert_eq!(stood.len(), want.len(), "{stood:?}");
    for (a, b) in stood.iter().zip(want) {
        assert!(a.0 == b.0 && (a.1 - b.1).abs() < 0.01, "{stood:?}");
    }
}

#[test]
fn plants_are_laid_in_the_structure_a_build_makes() {
    let (mut set, bsp) = level_set();
    let mine = lays("mine", REEDS, &[2.0, -5.0, 9.0]);
    assert!(check_package(&mine).is_empty());
    let report = build(&mut set, &[mine], &target(), None).unwrap();
    let [skipped] = report.skipped.as_slice() else {
        panic!("{:?}", report.skipped)
    };
    assert!(skipped.contains("1 of the plants stand in no part"), "{skipped}");
    let (named, stood) = stood(&set.build().unwrap().0, bsp);
    assert_eq!(named, [Some(MOSS.to_owned()), Some(REEDS.to_owned())]);
    is_near(&stood, &[(1, 2.0), (1, 9.0)]);
}

#[test]
fn plants_are_laid_over_a_maps_own_file() {
    let (set, bsp) = level_set();
    let original = set.build().unwrap().0;
    let of = |tag, xs: &[f32]| build_map(&original, &[lays("mine", tag, xs)], &target()).unwrap().0;
    let moss = of(MOSS, &[4.0]);
    let (named, plants) = stood(&moss, bsp);
    assert_eq!(named, [Some(MOSS.to_owned())], "a set the map lists is not listed again");
    is_near(&plants, &[(0, 4.0)]);
    let (named, plants) = stood(&of(REEDS, &[7.0, 1.0]), bsp);
    assert_eq!(named, [Some(MOSS.to_owned()), Some(REEDS.to_owned())]);
    is_near(&plants, &[(1, 1.0), (1, 7.0)]);

    // Over a map that has plants, the new ones join them.
    let again = build_map(&moss, &[lays("mine", REEDS, &[6.0])], &target()).unwrap().0;
    is_near(&stood(&again, bsp).1, &[(0, 4.0), (1, 6.0)]);
}

/// A map built with a package, opened while the package is on: the picture
/// draws the map's own plants without those the document opened with, and
/// the document's beside them.
#[test]
fn a_built_map_opened_with_its_package_on_has_each_plant_once() {
    let (set, bsp) = level_set();
    let original = set.build().unwrap().0;
    let ships = build_map(&original, &[lays("ships", MOSS, &[4.0, 1.004])], &target()).unwrap().0;
    let mine = lays("mine", REEDS, &[1.004, 2.345, 13.777]);
    let built = build_map(&ships, std::slice::from_ref(&mine), &target()).unwrap().0;
    assert_eq!(stood(&built, bsp).1.len(), 5);

    let text = std::str::from_utf8(&mine.files[&file("tiny")]).unwrap();
    let doc = PlantsDoc::parse(text).unwrap();
    let rows = &doc.plants.0[0].plants;
    let mut map = Map::from_reader(Cursor::new(&built[..])).unwrap();
    let root = map.tag(bsp).unwrap().location.unwrap().address;
    let bytes = read_bsp(&mut map, bsp).unwrap();
    let mut grid = PlantGrid::read(&TagView::new(&bytes, root)).unwrap().unwrap();
    let own = grid.drawn(&|_, _| Some(PlantKind::Model), &mut Local(&built)).unwrap();
    let count = |own: &[Drawn]| own.iter().map(Drawn::count).sum::<usize>();
    assert_eq!(count(&own) + rows.len(), 8, "drawn as they are, the three are there twice");
    let theirs: Places = rows.iter().map(|p| p.at).collect();
    let left: Vec<_> = own.iter().map(|d| if d.set == 1 { d.without(&theirs) } else { d.clone() }).collect();
    assert_eq!(count(&left) + rows.len(), 5);

    // Built again over the built map, they are laid no second time, and
    // what is new to the document is.
    let again = build_map(&built, std::slice::from_ref(&mine), &target()).unwrap().0;
    assert_eq!(stood(&again, bsp).1.len(), 5);
    let more = lays("mine", REEDS, &[1.004, 2.345, 9.5, 13.777]);
    let more = build_map(&built, &[more], &target()).unwrap().0;
    assert_eq!(stood(&more, bsp).1.len(), 6);
}

#[test]
fn a_document_of_all_the_plants_takes_the_others_off() {
    let (set, bsp) = level_set();
    let original = set.build().unwrap().0;
    let whole = |tag, xs: &[f32]| PlantsDoc { whole: true, ..doc_of(tag, xs) };
    let one = lay_plants(&original, &whole(REEDS, &[7.0, 1.0])).unwrap().bytes;
    is_near(&stood(&one, bsp).1, &[(1, 1.0), (1, 7.0)]);
    let other = lay_plants(&one, &whole(MOSS, &[4.0])).unwrap().bytes;
    is_near(&stood(&other, bsp).1, &[(0, 4.0)]);
    let none = PlantsDoc { plants: Plants::default(), ..whole(MOSS, &[]) };
    let none = lay_plants(&other, &none).unwrap().bytes;
    assert!(stood(&none, bsp).1.is_empty());
    let again = lay_plants(&none, &whole(REEDS, &[2.0])).unwrap().bytes;
    is_near(&stood(&again, bsp).1, &[(1, 2.0)]);
}

#[test]
fn plants_that_cannot_be_laid_are_refused_by_name() {
    let refused = |mut set: TagSet, packages: &[Loaded], why: &str| {
        let e = build(&mut set, packages, &target(), None).unwrap_err();
        assert!(e.why.contains(why), "{e}");
    };
    let mine = lays("mine", MOSS, &[1.0]);
    let theirs = lays("theirs", REEDS, &[2.0]);
    refused(level_set().0, &[mine.clone(), theirs], "a map takes one plants document");
    let lost = lays("mine", "invented\\plants\\lost", &[1.0]);
    refused(level_set().0, &[lost], "which the map does not have");
    refused(base(), &[mine], "which the map does not have");
}
