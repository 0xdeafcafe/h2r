//! The `level` item on an invented scenario: rows, palettes, names and the
//! fields a document does not name, written into the block tree.
use super::*;
use crate::tests::{base, cc, pkg, target};
use crate::{Loaded, build, check_package};
use content::level_doc::file;
use forge_doc::game_markers::record;
use forge_doc::record::ForgeRecord;
use map::build::TagPayload;

const SCENARIO: &str = "invented\\scenarios\\tiny";
const ROCK: &str = "invented\\scen\\rock";
const LOG: &str = "invented\\scen\\log";

fn shape(name: &str) -> (usize, &'static Shape) {
    let i = shapes().iter().position(|s| s.name == name).unwrap();
    (i, &shapes()[i])
}

/// A scenario of two rocks, the second with a pathfinding list and a
/// variant, and one object name on the second.
fn set() -> TagSet {
    let mut set = base();
    for g in [b"scnr", b"scen"] {
        set.add_group(cc(g), None, None);
    }
    let rock = set
        .add_tag(cc(b"scen"), ROCK, TagPayload::Built(Block::zeroed(0x10)))
        .unwrap();
    set.add_tag(cc(b"scen"), LOG, TagPayload::Built(Block::zeroed(0x10)))
        .unwrap();
    let (_, s) = shape("scenery");
    let stride = s.stride as usize;
    let mut rows = Block::zeroed(2 * stride);
    rows.put_u16(2, 0xffff).put_f32(8, 1.0);
    rows.put_u16(stride + 2, 0).put_f32(stride + 8, 2.0);
    rows.string_id(s.stride + 0x34, "mossy");
    rows.block(s.stride + 0x50, 1, Block::new(vec![7; 8]));
    let (palette_at, palette_stride) = s.palette.unwrap();
    let mut palette = Block::zeroed(palette_stride as usize);
    palette.tag_ref(0, rock);
    let mut names = Block::zeroed(NAME);
    names.bytes[..4].copy_from_slice(b"rock");
    names.put_u16(0x20, 6).put_u16(0x22, 1);
    let mut root = Block::zeroed(0x3e0);
    root.block(OBJECT_NAMES, 1, names)
        .block(s.root, 2, rows)
        .block(palette_at, 1, palette);
    set.add_tag(cc(b"scnr"), SCENARIO, TagPayload::Built(root))
        .unwrap();
    set
}

fn root(set: &TagSet) -> Block {
    let id = set.find(cc(b"scnr"), SCENARIO).unwrap();
    match &set.tag(id).unwrap().payload {
        TagPayload::Built(b) => b.clone(),
        other => panic!("not built: {other:?}"),
    }
}

fn level(set: &TagSet) -> Level {
    level_of(set, &root(set)).unwrap()
}

/// The package Studio saves for `now` over `set`'s own level.
fn saved(id: &str, set: &TagSet, now: &Level) -> Loaded {
    let doc = LevelDoc::of("tiny", &format!("scnr:{SCENARIO}"), &level(set), now, 9)
        .unwrap()
        .expect("the level changed");
    let text = doc.to_toml().unwrap();
    pkg(
        id,
        &[],
        &[("level", &file("tiny"), None, "[\"tiny\"]")],
        &[(&file("tiny"), text.as_bytes())],
    )
}

/// `now`'s rows as the map numbers them once built.
fn renumbered(mut now: Level) -> Level {
    for rows in &mut now.blocks {
        rows.ids = (0..rows.elements.len() as u32).map(RowId::Source).collect();
        for (i, e) in rows.elements.iter_mut().enumerate() {
            for row in e.lists.values_mut() {
                *row = i as u32;
            }
        }
    }
    now
}

fn put(e: &mut Element, at: usize, bytes: &[u8]) {
    e.bytes[at..at + bytes.len()].copy_from_slice(bytes);
}

#[test]
fn a_saved_level_is_in_the_built_scenario() {
    let mut on = set();
    let (scenery, _) = shape("scenery");
    let mut now = level(&on);
    let rows = &mut now.blocks[scenery];
    // Row 0 moves, a log is added in front of it like row 1, with row 1's
    // list and a variant of its own.
    put(&mut rows.elements[0], 8, &4.5f32.to_le_bytes());
    rows.palette.push(Some(format!("scen:{LOG}")));
    let mut log = rows.elements[1].clone();
    put(&mut log, 0, &1i16.to_le_bytes());
    put(&mut log, 2, &(-1i16).to_le_bytes());
    log.texts.insert(0x34, "burnt".into());
    rows.ids.push(RowId::Added(1));
    rows.elements.push(log);

    let package = saved("mine", &on, &now);
    assert!(check_package(&package).is_empty());
    let report = build(&mut on, &[package], &target(), None).unwrap();
    assert_eq!(report.changed.len(), 1);
    assert_eq!(level(&on), renumbered(now));

    let (_, s) = shape("scenery");
    let Some((3, child)) = array(&root(&on), s.root)
        .unwrap()
        .map(|(n, b)| (n, b.clone()))
    else {
        panic!("three rows");
    };
    let list = |row: u32| {
        child
            .fixups
            .iter()
            .find(|f| f.offset == row * s.stride + 0x50)
            .map(|f| f.kind.clone())
    };
    assert_eq!(list(0), None);
    assert!(list(1).is_some());
    assert_eq!(list(2), list(1), "the added row has the list it is like");
}

#[test]
fn a_palette_that_keeps_its_datums_is_read_by_name() {
    let mut on = set();
    let was = level(&on);
    let id = on.find(cc(b"scnr"), SCENARIO).unwrap();
    let rock = on.find(cc(b"scen"), ROCK).unwrap();
    let TagPayload::Built(tree) = &mut on.tag_mut(id).unwrap().payload else {
        panic!("built");
    };
    let at = shape("scenery").1.palette.unwrap().0;
    let list = tree.fixups.iter_mut().find(|f| f.offset == at).unwrap();
    let FixupKind::Block { child, .. } = &mut list.kind else {
        panic!("an array");
    };
    // As a decomposed map's own scenario has it.
    child.fixups.clear();
    child.put_u32(4, rock.0);
    assert_eq!(level(&on), was);
}

#[test]
fn removing_every_row_empties_the_block() {
    let mut on = set();
    let (scenery, s) = shape("scenery");
    let mut now = level(&on);
    now.blocks[scenery].ids.clear();
    now.blocks[scenery].elements.clear();
    now.names[0][0x20..0x24].fill(0xff);
    let package = saved("mine", &on, &now);
    build(&mut on, &[package], &target(), None).unwrap();
    assert_eq!(level(&on), now);
    assert!(array(&root(&on), s.root).unwrap().is_none());
}

#[test]
fn a_row_in_an_empty_block_makes_one() {
    let mut on = set();
    let (flags, s) = shape("netgame_flags");
    let mut now = level(&on);
    let mut flag = Element {
        bytes: vec![0; s.stride as usize],
        ..Element::default()
    };
    put(&mut flag, 0, &3.0f32.to_le_bytes());
    now.blocks[flags].ids.push(RowId::Added(1));
    now.blocks[flags].elements.push(flag);
    let package = saved("mine", &on, &now);
    build(&mut on, &[package], &target(), None).unwrap();
    assert_eq!(level(&on), renumbered(now));
}

#[test]
fn fields_the_document_does_not_name_stay_the_maps() {
    let mut on = set();
    let id = on.find(cc(b"scnr"), SCENARIO).unwrap();
    let (scenery, s) = shape("scenery");
    // A string ID the document has no word for, on row 1.
    let mut tree = root(&on);
    for f in &mut tree.fixups {
        if f.offset == s.root
            && let FixupKind::Block { child, .. } = &mut f.kind
        {
            child.string_id(s.stride + 0x4c, "other");
            child.share = Some(5);
        }
    }
    on.tag_mut(id).unwrap().payload = TagPayload::Built(tree);
    let mut now = level(&on);
    now.blocks[scenery].ids.remove(0);
    now.blocks[scenery].elements.remove(0);
    now.names[0][0x22..0x24].copy_from_slice(&0i16.to_le_bytes());
    let package = saved("mine", &on, &now);
    build(&mut on, &[package], &target(), None).unwrap();
    let tree = root(&on);
    let (count, child) = array(&tree, s.root).unwrap().unwrap();
    assert_eq!((count, child.share), (1, None));
    assert!(child.fixups.contains(&Fixup {
        offset: 0x4c,
        kind: FixupKind::StringId("other".into()),
    }));
}

#[test]
fn a_level_for_another_map_or_a_second_one_is_refused() {
    let mut now = level(&set());
    let (scenery, _) = shape("scenery");
    put(
        &mut now.blocks[scenery].elements[0],
        8,
        &4.5f32.to_le_bytes(),
    );
    let mine = saved("mine", &set(), &now);

    // The map's rows are others than the ones it was edited over.
    let mut other = set();
    let id = other.find(cc(b"scnr"), SCENARIO).unwrap();
    let mut tree = root(&other);
    let (_, s) = shape("scenery");
    for f in &mut tree.fixups {
        if f.offset == s.root
            && let FixupKind::Block { child, .. } = &mut f.kind
        {
            child.put_f32(8, 9.0);
        }
    }
    other.tag_mut(id).unwrap().payload = TagPayload::Built(tree);
    let e = build(&mut other, std::slice::from_ref(&mine), &target(), None).unwrap_err();
    assert!(e.why.contains("not the ones"), "{e}");

    let mut twice = set();
    let theirs = saved("theirs", &set(), &now);
    let e = build(&mut twice, &[mine.clone(), theirs], &target(), None).unwrap_err();
    assert!(e.why.contains("a map takes one"), "{e}");
    assert_eq!(e.package, "theirs");

    let mut without = base();
    let e = build(&mut without, &[mine], &target(), None).unwrap_err();
    assert!(e.why.contains("does not have"), "{e}");
}

#[test]
fn a_tag_the_map_lacks_is_named() {
    let mut on = set();
    let (scenery, _) = shape("scenery");
    let mut now = level(&on);
    now.blocks[scenery]
        .palette
        .push(Some("scen:invented\\scen\\missing".into()));
    let package = saved("mine", &on, &now);
    let e = build(&mut on, &[package], &target(), None).unwrap_err();
    assert!(e.why.contains("invented\\scen\\missing"), "{e}");
}

#[test]
fn a_level_places_a_tag_its_package_adds_after_it() {
    use crate::tests::{ADD_C, ADD_C_FILE, C};
    let mut on = set();
    let (scenery, _) = shape("scenery");
    let mut now = level(&on);
    now.blocks[scenery].palette.push(Some(format!("jpt!:{C}")));
    let doc = LevelDoc::of("tiny", &format!("scnr:{SCENARIO}"), &level(&on), &now, 9)
        .unwrap()
        .expect("the level changed");
    let text = doc.to_toml().unwrap();
    let source = file("tiny");
    let package = pkg(
        "mine",
        &[],
        &[
            ("level", &source, None, "[\"tiny\"]"),
            ("tag", ADD_C_FILE, Some(C), "[\"tiny\"]"),
        ],
        &[(&source, text.as_bytes()), (ADD_C_FILE, ADD_C.as_bytes())],
    );
    build(&mut on, &[package], &target(), None).unwrap();
    assert_eq!(level(&on), now);
}

#[test]
fn a_light_tag_is_built_with_its_flicker() {
    use tags::defs::{Val, from_built};
    let mut on = set();
    on.add_group(cc(b"ligh"), None, None);
    let text = "block:\n- path: brightness_animation\n  op: add\nfields:\n  kind: frustum\n  brightness: [0.5, 0.5]\n  brightness_animation[0].function#data: '0b0c0d'\n";
    let package = pkg(
        "mine",
        &[],
        &[("tag", "lamp.ligh.yaml", Some("lights\\lamp"), "all")],
        &[("lamp.ligh.yaml", text.as_bytes())],
    );
    assert!(check_package(&package).is_empty());
    build(&mut on, &[package], &target(), None).unwrap();
    let id = on.find(cc(b"ligh"), "lights\\lamp").unwrap();
    let TagPayload::Built(block) = &on.tag(id).unwrap().payload else {
        panic!("not built");
    };
    let rec = from_built(crate::edit::def_of(cc(b"ligh")).unwrap(), block).unwrap();
    let data = rec.at("brightness_animation[0].function");
    assert!(matches!(data, Some(Val::Data(b)) if b == &[0x0b, 0x0c, 0x0d]), "{data:?}");
}

const FLOOR: [f32; 3] = [0.0, 0.0, 1.0];

fn mark(normal: [f32; 3], at: [f32; 3]) -> Row {
    decal_rows::row(0, decal_rows::turn_onto(normal), at)
}

/// A level of one structure parted at `x = 0`, outside it below and in its
/// one cluster above, with a decal on the floor.
fn marked() -> (TagSet, TagId) {
    use crate::structures::{DESCRIPTOR, DESCRIPTORS, STRUCTURE};
    use map::build::BspField;
    use tags::collision::Bsp;
    let mut set = base();
    for g in [b"scnr", b"sbsp", b"deca"] {
        set.add_group(cc(g), None, None);
    }
    let mut add = |group, name, payload| set.add_tag(cc(group), name, payload).unwrap();
    let scenario = add(b"scnr", SCENARIO, TagPayload::Empty);
    let decal = add(b"deca", "invented\\mark", TagPayload::Built(Block::zeroed(0xac)));
    let mut planes = Block::zeroed(16);
    planes.put_f32(0, 1.0);
    let mut collision = Block::zeroed(Bsp::STRUCTURE_SIZE);
    collision
        .block(0, 1, Block::new(vec![0, 0, 0, 0, 0x80, 1, 0, 0x80]))
        .block(8, 1, planes)
        .block(16, 2, Block::zeroed(8));
    let mut leaves = Block::zeroed(16);
    leaves.put_u16(0, 0xffff);
    let mut cluster = Block::zeroed(0xb0);
    cluster.put_u16(decal_rows::RUN + 2, 1);
    let own = decal_rows::built(&mark(FLOOR, [4.0, 0.0, 0.0])).unwrap();
    let mut root = Block::zeroed(0x23c);
    root.block(tags::pathfinding::SBSP_COLLISION_FIELD as u32, 1, collision)
        .block(0x2c, 2, leaves)
        .block(decal_rows::CLUSTERS_FIELD as u32, 1, cluster)
        .block(decal_rows::FIELD as u32, 1, Block::new(own.to_vec()));
    let bsp = add(b"sbsp", SCENARIO, TagPayload::Built(root));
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
    let mut palette = Block::zeroed(8);
    palette.tag_ref(0, decal);
    let mut root = Block::zeroed(0x3e0);
    root.block(
        decal_rows::SCENARIO_FIELD as u32,
        1,
        Block::new(mark(FLOOR, [4.0, 0.0, 0.0]).to_vec()),
    )
    .block(0x140, 1, palette)
    .block(DESCRIPTORS, 1, descriptor);
    set.tag_mut(scenario).unwrap().payload = TagPayload::Built(root);
    set.scenario = scenario;
    set.globals = set.find(cc(b"matg"), "globals\\globals").unwrap();
    (set, bsp)
}

/// The decals a built map's structure lists, and its cluster's run.
fn listed(file: &[u8], bsp: TagId) -> (Vec<Row>, Vec<[u8; 4]>) {
    let mut map = map::Map::from_reader(std::io::Cursor::new(file)).unwrap();
    let at = map.tag(bsp).unwrap().location.unwrap().address;
    let bytes = decal_rows::read_structure(&mut map, bsp).unwrap();
    let decals = StructureDecals::read(&tags::geometry::TagView::new(&bytes, at)).unwrap();
    (decals.rows(), decals.runs().unwrap())
}

#[test]
fn a_levels_decals_are_in_its_structure_too() {
    let (mut on, bsp) = marked();
    let original = on.build().unwrap().0;
    let (decals, _) = shape("decals");
    let mut now = level(&on);
    // One on a wall, and one where the level is not.
    let wall = mark([-1.0, 0.0, 0.0], [6.0, 0.0, 2.0]);
    for (id, row) in [(1, wall), (2, mark(FLOOR, [-6.0, 0.0, 0.0]))] {
        now.blocks[decals].ids.push(RowId::Added(id));
        now.blocks[decals].elements.push(Element {
            bytes: row.to_vec(),
            ..Element::default()
        });
    }
    let package = saved("mine", &on, &now);
    let expected = (
        [mark(FLOOR, [4.0, 0.0, 0.0]), wall].map(|r| decal_rows::built(&r).unwrap()).to_vec(),
        vec![[0, 0, 2, 0]],
    );
    // Over the map's file, then in a structure the build lays out itself.
    let (over, _) = crate::build_map(&original, std::slice::from_ref(&package), &target()).unwrap();
    assert_eq!(listed(&over, bsp), expected);
    let mut bare = level(&on);
    bare.blocks[decals].ids.clear();
    bare.blocks[decals].elements.clear();
    let bare = saved("mine", &on, &bare);
    let report = build(&mut on, &[package], &target(), None).unwrap();
    let [skipped] = report.skipped.as_slice() else {
        panic!("{:?}", report.skipped)
    };
    assert!(skipped.contains("1 of the new decals lie in no part"), "{skipped}");
    assert_eq!(listed(&on.build().unwrap().0, bsp), expected);

    let (none, _) = crate::build_map(&original, &[bare], &target()).unwrap();
    assert_eq!(listed(&none, bsp), (vec![], vec![[255, 255, 0, 0]]));
}

const GRUNT: &str = "invented\\char\\grunt";
const BRUTE: &str = "invented\\char\\brute";

fn at(name: &str) -> usize {
    lists().iter().position(|l| l.shape.name == name).unwrap()
}

/// [`set`] with a squad of grunts of one named start, a zone of an area
/// with a list nobody edits and a position in it, and an order to go there.
fn fight() -> TagSet {
    let mut set = set();
    set.add_group(cc(b"char"), None, None);
    let grunt = set
        .add_tag(cc(b"char"), GRUNT, TagPayload::Built(Block::zeroed(0x10)))
        .unwrap();
    set.add_tag(cc(b"char"), BRUTE, TagPayload::Built(Block::zeroed(0x10)))
        .unwrap();
    let block = |name: &str, label: &[u8]| {
        let mut b = Block::zeroed(lists()[at(name)].shape.stride as usize);
        b.bytes[..label.len()].copy_from_slice(label);
        b
    };
    let mut palette = Block::zeroed(8);
    palette.tag_ref(0, grunt);
    let mut start = Block::zeroed(0x64);
    start.string_id(0, "door").string_id(0x30, "minor");
    start.put_f32(4, 3.0);
    let mut squad = block("squads", b"grunts");
    squad.block(0x48, 1, start);
    let mut area = Block::zeroed(0x88);
    area.bytes[..5].copy_from_slice(b"front");
    area.block(0x80, 1, Block::new(vec![9; 4]));
    let mut zone = block("zones", b"yard");
    zone.block(0x28, 1, Block::zeroed(0x20)).block(0x30, 1, area);
    let mut order = block("orders", b"advance");
    order.block(0x54, 1, Block::zeroed(8)).block(0x6c, 1, Block::new(vec![5; 4]));
    let id = set.find(cc(b"scnr"), SCENARIO).unwrap();
    let TagPayload::Built(root) = &mut set.tag_mut(id).unwrap().payload else {
        panic!("built");
    };
    root.block(CHARACTERS.0, 1, palette)
        .block(0x160, 1, squad)
        .block(0x168, 1, zone)
        .block(0x240, 1, order);
    set
}

fn encounters(set: &TagSet) -> Encounters {
    encounters_of(set, &root(set)).unwrap()
}

fn fought(set: &TagSet, now: &Encounters) -> Loaded {
    let none = Palettes { characters: &[], weapons: &[], vehicles: &[] };
    let mut doc = LevelDoc::blank("tiny", &format!("scnr:{SCENARIO}"), 0);
    doc.encounters = content::level_doc::EncountersDoc::of(&encounters(set), now, none).unwrap();
    let text = doc.to_toml().unwrap();
    pkg(
        "mine",
        &[],
        &[("level", &file("tiny"), None, "[\"tiny\"]")],
        &[(&file("tiny"), text.as_bytes())],
    )
}

fn placed_in(rows: &mut [Entry]) {
    for (i, row) in rows.iter_mut().enumerate() {
        row.id = RowId::Source(i as u32);
        row.nested.iter_mut().for_each(|n| placed_in(n));
    }
}

/// A squad of brutes with a start like the grunts', and an area put in the
/// zone in front of nothing: the first area and the order keep the lists no
/// document says.
#[test]
fn squads_and_zones_are_in_the_built_scenario() {
    let (mut one, mut two) = (fight(), fight());
    let mut now = encounters(&one);
    let mut squad = now.lists[at("squads")][0].clone();
    squad.id = RowId::Added(1);
    squad.element.texts.insert(0, "brutes".into());
    squad.element.bytes[0x36..0x38].copy_from_slice(&1i16.to_le_bytes());
    let start = &mut squad.nested[0][0];
    start.id = RowId::Added(0);
    start.element.texts.remove(&0);
    start.element.bytes[4..8].copy_from_slice(&8.5f32.to_le_bytes());
    now.characters.push(Some(format!("char:{BRUTE}")));
    now.lists[at("squads")].push(squad);
    let zone = &mut now.lists[at("zones")][0];
    let mut area = zone.nested[1][0].clone();
    area.id = RowId::Added(1);
    area.element.texts.insert(0, "back".into());
    zone.nested[1].push(area);
    zone.nested[0].clear();
    let order = &mut now.lists[at("orders")][0];
    order.element.bytes[0x24] = 3;

    let package = fought(&one, &now);
    assert!(check_package(&package).is_empty());
    build(&mut one, std::slice::from_ref(&package), &target(), None).unwrap();
    let mut placed = now.clone();
    placed.lists.iter_mut().for_each(|rows| placed_in(rows));
    assert_eq!(encounters(&one), placed);

    let kept = |set: &TagSet, name: &str, inner: u32| {
        let shape = &lists()[at(name)].shape;
        let rows = elements(&root(set), shape.root, shape.stride).unwrap();
        let fixups = rows[0].1.clone();
        fixups.into_iter().find(|f| f.offset == inner).map(|f| f.kind)
    };
    let Some(FixupKind::Block { count: 1, child }) = kept(&one, "orders", 0x6c) else {
        panic!("the order's own list stays");
    };
    assert_eq!(child.bytes, [5; 4]);
    let Some(FixupKind::Block { count: 2, child }) = kept(&one, "zones", 0x30) else {
        panic!("two areas");
    };
    let hints: Vec<_> = child.fixups.iter().map(|f| f.offset).collect();
    assert_eq!(hints, [0x80], "an added area has none");

    build(&mut two, &[package], &target(), None).unwrap();
    assert_eq!(root(&one), root(&two), "built twice, the same");
}

#[test]
fn a_squad_of_a_character_the_map_lacks_is_refused() {
    let mut on = fight();
    let mut now = encounters(&on);
    now.characters.push(Some("char:invented\\char\\gone".into()));
    let package = fought(&on, &now);
    let e = build(&mut on, &[package], &target(), None).unwrap_err();
    assert!(e.why.contains("gone"), "{e}");
}

/// The areas of two flags follow the map in its file, over a map's own file
/// as over an invented set, however the build reads it.
#[test]
fn the_areas_of_the_flags_are_at_the_end_of_the_built_map() {
    use content::level_doc::{AreaDoc, LabelDoc};
    let mut set = base();
    set.add_group(cc(b"scnr"), None, None);
    let mut flags = Block::zeroed(2 * 0x20);
    flags.put_f32(0x20, 4.5).put_u16(0x30, 11).put_u16(0x34, 2);
    let mut root = Block::zeroed(0x3e0);
    root.block(0x118, 2, flags);
    // Five spawners of no collection, for what Forge says of the last one.
    let (_, spawners) = shape("netgame_equipment");
    let mut rows = Block::zeroed(5 * spawners.stride as usize);
    for row in rows.bytes.chunks_exact_mut(spawners.stride as usize) {
        row[0x58..0x60].fill(0xff);
    }
    root.block(spawners.root, 5, rows);
    set.scenario = set.add_tag(cc(b"scnr"), SCENARIO, TagPayload::Built(root)).unwrap();
    set.globals = set.find(cc(b"matg"), "globals\\globals").unwrap();
    let original = set.build().unwrap().0;

    let mut doc = LevelDoc::blank("tiny", &format!("scnr:{SCENARIO}"), 1);
    let area = |flag: &str, area: &str| AreaDoc { flag: flag.into(), area: area.into() };
    doc.areas = vec![area("1", "radius 3 below 0.5 above 1.5"), area("0", "sphere 2")];
    let of = |doc: &LevelDoc| {
        let text = doc.to_toml().unwrap();
        pkg("mine", &[], &[("level", &file("tiny"), None, "[\"tiny\"]")], &[(&file("tiny"), text.as_bytes())])
    };
    let packages = [of(&doc)];
    assert!(check_package(&packages[0]).is_empty());
    let (built, report) = crate::build_map(&original, &packages, &target()).unwrap();
    assert!(built.ends_with(&report.tail));
    let rows = record::read_tail(&mut std::io::Cursor::new(&built)).unwrap().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0].index, &rows[0].area), (0, &Some(Area::sphere(2.0))));
    assert_eq!((rows[1].flag_type, rows[1].identifier, rows[1].at), (11, 2, [4.5, 0.0, 0.0]));

    let again = crate::build_map(&original, &packages, &target()).unwrap().0;
    assert!(built == again, "built twice, the same");
    let streamed = crate::build_map_streamed((&original).into(), &packages, &target(), None, None).unwrap();
    assert!(streamed.overlay.materialise(original.clone()) == built, "and read by offset");

    // What a flag marks for the AI has no place in the map.
    doc.labels = vec![LabelDoc { flag: "1".into(), label: "ff_drop".into(), phase: None }];
    assert!(crate::build_map(&original, &[of(&doc)], &target()).unwrap().0 == built);
    doc.labels[0].flag = "+9".into();
    let e = crate::build_map(&original, &[of(&doc)], &target()).unwrap_err();
    assert!(e.contains("netgame_flags:+9"), "{e}");
    doc.labels.clear();

    // Over a map that has areas of its own, and what Forge says of its
    // spawners: they stay, the level's lie over them, and an area it takes
    // off goes.
    let mut own = built.clone();
    let forge = ForgeRecord { spare_clips: [(4, 2)].into(), ..ForgeRecord::default() };
    own.truncate(built.len() - report.tail.len());
    own.extend(forge.encode());
    own.extend(&report.tail);
    let read = |built: &[u8]| record::read_tail(&mut std::io::Cursor::new(built)).unwrap().unwrap_or_default();
    let radii = |built: &[u8]| read(built).into_iter().map(|r| (r.index, r.area.unwrap())).collect::<Vec<_>>();
    let untouched = crate::build_map(&own, &[pkg("bare", &[], &[], &[])], &target()).unwrap().0;
    assert_eq!(read(&untouched), read(&built));
    assert_eq!(ForgeRecord::read_tail(&mut std::io::Cursor::new(&untouched)).unwrap(), Some(forge.clone()));
    doc.areas = vec![area("0", "sphere 5")];
    let (over, _) = crate::build_map(&own, &[of(&doc)], &target()).unwrap();
    assert_eq!(radii(&over), [(0, Area::sphere(5.0)), (1, rows[1].area.clone().unwrap())]);
    assert_eq!(ForgeRecord::read_tail(&mut std::io::Cursor::new(&over)).unwrap(), Some(forge));
    assert!(crate::build_map(&own, &[of(&doc)], &target()).unwrap().0 == over, "built twice, the same");
    let streamed = crate::build_map_streamed((&own).into(), &[of(&doc)], &target(), None, None).unwrap();
    assert!(streamed.overlay.materialise(own.clone()) == over, "and read by offset");
    doc.areas = vec![area("0", "none")];
    let (off, _) = crate::build_map(&own, &[of(&doc)], &target()).unwrap();
    assert_eq!(read(&off).iter().map(|r| r.index).collect::<Vec<_>>(), [1]);

    // An area of a flag the level lacks, and one that is none.
    for (flag, text, why) in [("5", "sphere 2", "no netgame_flags:5"), ("0", "cone 2", "not an area")] {
        doc.areas = vec![area(flag, text)];
        let e = crate::build_map(&original, &[of(&doc)], &target()).unwrap_err();
        assert!(e.contains(why), "{e}");
    }
}

/// A script the author changed is in the built map beside the ones they left:
/// what it names is where the level has it, a string it says is a string of
/// the map, and one that does not compile builds nothing.
#[test]
fn the_levels_scripts_are_compiled_into_the_built_map() {
    use crate::level_scripts::{compile, said};
    let none = |_: &str, _: &str| -> Option<u32> { None };
    let mut set = base();
    set.add_group(cc(b"scnr"), None, None);
    let mut root = Block::zeroed(0x3e0);
    let mut named = Block::zeroed(NAME);
    named.bytes[..4].copy_from_slice(b"rock");
    named.put_u16(0x20, 6);
    let (_, s) = shape("scenery");
    let mut rocks = Block::zeroed(s.stride as usize);
    rocks.put_u16(0, 0xffff);
    root.block(OBJECT_NAMES, 1, named).block(s.root, 1, rocks);
    let own = "(script static void opening (begin (object_create rock) (sleep 30)))
        (script static void kept (objects_attach rock mossy rock mossy))";
    let scripts = Scripts::read(&root).unwrap();
    let rock = |ty: u16, _: &str, token: &[u8]| match token {
        b"rock" if ty == hs::type_names::OBJECT_NAME => Some(0xffff_0000),
        b"mossy" => Some(0),
        _ => None,
    };
    let options = hs::Options { resolve: Some(&rock), ..hs::Options::default() };
    let catalog = hs::Catalog::of_map(&scripts.all).unwrap();
    let after = hs::compile(&scripts.all, &catalog, own, &options).unwrap().scenario;
    scripts.write(&after, &|_, _| None, &mut root).unwrap();
    set.scenario = set.add_tag(cc(b"scnr"), SCENARIO, TagPayload::Built(root)).unwrap();
    set.globals = set.find(cc(b"matg"), "globals\\globals").unwrap();
    let original = set.build().unwrap().0;
    let read = |bytes: &[u8]| {
        let mut map = map::Map::from_reader(std::io::Cursor::new(bytes.to_vec())).unwrap();
        hs::Scenario::read(&mut map).unwrap()
    };
    let words = |s: &hs::Scenario, name: &str| {
        let all = s.decompile_each(&hs::Catalog::of_map(s).unwrap()).unwrap();
        let text = all.into_iter().find(|d| d.name == name).unwrap().source;
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    // The word each literal `token` holds.
    let data = |s: &hs::Scenario, token: &str| -> Vec<u32> {
        let says = |n: &&hs::Node| n.live() && n.atom() && s.string(n.string_offset()).is_ok_and(|t| t == token);
        s.nodes().iter().filter(says).map(hs::Node::data).collect()
    };

    // The rock is a boulder in the level, and the scripts say so.
    let was = read(&original);
    let boulder = |ty: &str, name: &str| (ty == "object_name" && name == "boulder").then_some(0xffff_0000);
    let edit = "(script static void opening
            (begin (object_create boulder) (sleep 5) (objects_attach boulder mossy boulder mossy) (extra)))
        (script static void extra (sleep 1))";
    let resolve = |_: u16, ty: &str, token: &[u8]| boulder(ty, std::str::from_utf8(token).ok()?);
    let options = hs::Options { resolve: Some(&resolve), ..hs::Options::default() };
    let catalog = hs::Catalog::of_map(&was).unwrap();
    let edited = hs::compile(&was, &catalog, edit, &options).unwrap().scenario;
    let catalog = hs::Catalog::of_map(&edited).unwrap();
    let (scripts, made) = said(&was, &edited, &catalog, &boulder).unwrap();
    let shipped = level(&set);
    let mut now = shipped.clone();
    now.names[0][..7].copy_from_slice(b"boulder");
    let mut doc = LevelDoc::of("tiny", &format!("scnr:{SCENARIO}"), &shipped, &now, 1).unwrap().unwrap();
    doc.scripts = scripts;
    let of = |doc: &LevelDoc| {
        let text = doc.to_toml().unwrap();
        pkg("mine", &[], &[("level", &file("tiny"), None, "[\"tiny\"]")], &[(&file("tiny"), text.as_bytes())])
    };
    let package = of(&doc);
    assert!(check_package(&package).is_empty());
    let (built, _) = crate::build_map(&original, std::slice::from_ref(&package), &target()).unwrap();
    let there = read(&built);
    for name in ["opening", "extra", "kept"] {
        assert_eq!(words(&there, name), words(&made, name), "as the editor has it");
    }
    assert!(words(&there, "opening").contains("(object_create boulder)"));
    assert_eq!(data(&there, "boulder"), [0xffff_0000; 3]);
    let mossy = data(&there, "mossy");
    assert_eq!(mossy.len(), 4);
    assert!(mossy[0] != 0 && mossy.iter().all(|id| *id == mossy[0]), "one string of the map: {mossy:x?}");
    let again = crate::build_map(&original, std::slice::from_ref(&package), &target()).unwrap().0;
    assert!(built == again, "built twice, the same");

    // Nothing in it is a line of the map's. With one, the package and the map
    // built with it are the disc's in part.
    let marked = |bytes: &[u8]| content::disc_mark::holds(bytes);
    assert!(!marked(&built));
    let mut lined = doc.clone();
    lined.scripts.as_mut().unwrap().defines[0].kept = 1;
    let lined = of(&lined);
    assert!(lined.files.values().any(|bytes| marked(bytes)));
    assert!(marked(&crate::build_map(&original, &[lined], &target()).unwrap().0));

    // Without its new name the script says nothing the level has.
    let mut unnamed = doc.clone();
    (unnamed.names, unnamed.names_hash, unnamed.named) = (None, None, Vec::new());
    let e = crate::build_map(&original, &[of(&unnamed)], &target()).unwrap_err();
    assert!(e.contains("the script opening does not compile") && e.contains("boulder"), "{e}");
    // Built already, the map is not the one the level was edited over.
    let e = crate::build_map(&built, &[of(&doc)], &target()).unwrap_err();
    assert!(e.contains("not the one"), "{e}");
    assert!(compile(&was, doc.scripts.as_ref().unwrap(), &none).is_err());
}

/// The camera points an author moved are where the level has them in the
/// built map, and the others where they were.
#[test]
fn the_camera_points_are_moved_in_the_built_map() {
    let mut set = base();
    set.add_group(cc(b"scnr"), None, None);
    let mut root = Block::zeroed(0x3e0);
    let stride = POINTS.1 as usize;
    let mut points = Block::zeroed(2 * stride);
    for (i, name) in [b"cam_a", b"cam_b"].into_iter().enumerate() {
        points.bytes[i * stride + 4..i * stride + 9].copy_from_slice(name);
        points.put_f32(i * stride + PLACE, 1.0);
    }
    root.block(POINTS.0, 2, points);
    set.scenario = set.add_tag(cc(b"scnr"), SCENARIO, TagPayload::Built(root.clone())).unwrap();
    set.globals = set.find(cc(b"matg"), "globals\\globals").unwrap();
    let original = set.build().unwrap().0;

    let was = cameras_of(&root).unwrap();
    let mut now = was.clone();
    now[1][PLACE..PLACE + 4].copy_from_slice(&7.5f32.to_le_bytes());
    let mut doc = LevelDoc::blank("tiny", &format!("scnr:{SCENARIO}"), 1);
    doc.cameras = CamerasDoc::of(&was, &now).unwrap();
    let of = |doc: &LevelDoc| {
        let text = doc.to_toml().unwrap();
        pkg("mine", &[], &[("level", &file("tiny"), None, "[\"tiny\"]")], &[(&file("tiny"), text.as_bytes())])
    };
    let package = of(&doc);
    assert!(check_package(&package).is_empty());
    let build = |map: &[u8], package: &Loaded| crate::build_map(map, std::slice::from_ref(package), &target());
    let built = build(&original, &package).unwrap().0;
    let there = |bytes: &[u8]| {
        let mut view = map::Map::from_reader(std::io::Cursor::new(bytes.to_vec())).unwrap();
        let at = view.scenario().unwrap().location.unwrap();
        let head = view.read_file_range(at.file_offset().unwrap() + u64::from(POINTS.0), 8).unwrap();
        let word = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap());
        let from = view.file_offset(word(4), word(0) * POINTS.1).unwrap();
        let bytes = view.read_file_range(from, u64::from(word(0) * POINTS.1)).unwrap();
        bytes.chunks_exact(stride).map(<[u8]>::to_vec).collect::<Vec<_>>()
    };
    assert_eq!(there(&original), was);
    assert_eq!(there(&built), now);
    assert!(built == build(&original, &package).unwrap().0, "built twice, the same");
    let e = build(&built, &package).unwrap_err();
    assert!(e.contains("camera points are not those"), "{e}");
}
