//! The `level` item on an invented scenario: rows, palettes, names and the
//! fields a document does not name, written into the block tree.
use super::*;
use crate::tests::{base, cc, pkg, target};
use crate::{Loaded, build, check_package};
use content::level_doc::file;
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
