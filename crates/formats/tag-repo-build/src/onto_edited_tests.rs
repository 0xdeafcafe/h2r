//! `build::onto_edited` over a synthetic retail-shaped map: the globals sit
//! in slot 0 (pinned, as in retail) and carry the swapped arrays, a tag the
//! store holds with losses stays the disc's bytes, and the swapped
//! references point at the tags the edit adds.
use crate::{MapSource, SharedFiles, build};
use map::build::{Block, TagPayload, TagSet};
use map::{CacheType, FourCC, Map};
use std::io::Cursor;
use tags::repo::{
    Body, LooseTag, Node, RawRes, Region, Result, TagKey, TagSource, Tree, Value,
};
use tags::schema::Schema;

const MATG: FourCC = FourCC(*b"matg");
const SCNR: FourCC = FourCC(*b"scnr");
const WEAP: FourCC = FourCC(*b"weap");
const THNG: FourCC = FourCC(*b"thng");

const SCHEMA: &str = "\
group matg 0x18 align 4
  0x4 datum
  0x8 block 0x8 align 4
    0x0 tagref
  0x10 block 0x4 align 4
group scnr 0x218 align 4
  0x14 datum
group weap 0x8 align 4
  0x4 datum
group thng 0x10 align 4
  0x4 block 0x4 align 4
";

fn key(group: FourCC, path: &str) -> TagKey {
    TagKey::new(group, path)
}

/// A set of loose tags as a source.
struct Mem {
    tags: Vec<LooseTag>,
    groups: Vec<map::TagGroup>,
}

impl TagSource for Mem {
    fn keys(&self) -> Vec<TagKey> {
        self.tags.iter().map(|t| t.key.clone()).collect()
    }
    fn read(&mut self, key: &TagKey) -> Result<Option<LooseTag>> {
        Ok(self.tags.iter().find(|t| &t.key == key).cloned())
    }
    fn raw(&mut self, _: &RawRes) -> Result<Vec<u8>> {
        Err(tags::repo::Error::Invalid("no raw".into()))
    }
    fn groups(&self) -> Vec<map::TagGroup> {
        self.groups.clone()
    }
}

/// The retail-shaped map: globals (slot 0) with a palette of one weapon
/// (`weapons\a`) and two placements, a scenario naming a `thng` whose block
/// the store will hold emptied (a loss), and the weapon.
fn retail() -> Vec<u8> {
    let mut set = TagSet::new(CacheType::Multiplayer, "synthetic", "levels\\t\\t");
    for g in [MATG, SCNR, WEAP, THNG] {
        set.add_group(g, None, None);
    }
    let globals = set
        .add_tag(MATG, "globals\\globals", TagPayload::Empty)
        .unwrap();
    let scenario = set
        .add_tag(SCNR, "levels\\t\\t", TagPayload::Empty)
        .unwrap();
    set.globals = globals;
    set.scenario = scenario;
    let mut weapon = Block::zeroed(8);
    weapon.tag_id(4, globals);
    let a = set.add_tag(WEAP, "weapons\\a", TagPayload::Built(weapon)).unwrap();
    let mut thing = Block::zeroed(0x10);
    thing.put_u32(0, 5);
    thing.block(4, 2, Block::new([0x11u32, 0x22].iter().flat_map(|v| v.to_le_bytes()).collect()));
    let t = set.add_tag(THNG, "things\\lossy", TagPayload::Built(thing)).unwrap();
    let mut scnr = Block::zeroed(0x218);
    // An undescribed word: the schema does not know it, the bytes keep it.
    scnr.put_u32(0x18, 0xdead_beef);
    scnr.tag_id(0x14, t);
    set.tag_mut(scenario).unwrap().payload = TagPayload::Built(scnr);
    let mut palette = Block::zeroed(8);
    palette.tag_ref(0, a);
    let mut globals_root = Block::zeroed(0x18);
    globals_root.put_u32(0, 7);
    globals_root.tag_id(4, a);
    globals_root.block(8, 1, palette);
    globals_root.block(0x10, 2, Block::new(vec![0, 0, 0, 0, 0, 0, 0, 0]));
    set.tag_mut(globals).unwrap().payload = TagPayload::Built(globals_root);
    set.build().unwrap().0
}

/// Every tag of `bytes`, read with the schema.
fn read_all(bytes: &[u8]) -> Mem {
    let schema = Schema::parse(SCHEMA).unwrap();
    let map = Map::from_reader(Cursor::new(bytes.to_vec())).unwrap();
    let groups = map.groups().to_vec();
    let mut shared = SharedFiles::default();
    shared.unread_ok = true;
    let mut src = MapSource::new(&schema, map, &mut shared).unwrap();
    let mut tags = Vec::new();
    for k in src.keys() {
        if let Some(t) = src.read(&k).unwrap() {
            tags.push(t);
        }
    }
    Mem { tags, groups }
}

fn tree_mut(t: &mut LooseTag) -> &mut Tree {
    match &mut t.body {
        Body::Tree(tr) => tr,
        Body::Alias { .. } => panic!("a tree"),
    }
}

/// The store's view of a lossy tag: its block left empty, one line of
/// losses. Building it would drop the block.
fn lose(t: &mut LooseTag) {
    let tr = tree_mut(t);
    tr.nodes.truncate(1);
    tr.nodes[0].fields.clear();
    tr.nodes[0].bytes[4..8].fill(0);
    tr.losses.push("block +0x4 (2 elements) left empty".into());
}

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn pinned_of(set: &TagSet, k: &TagKey) -> (u32, Vec<u8>) {
    let id = set.find(k.group, &k.path).unwrap_or_else(|| panic!("{k} in the map"));
    match &set.tag(id).unwrap().payload {
        TagPayload::Pinned { address, bytes } => (*address, bytes.clone()),
        other => panic!("{k} is not pinned: {other:?}"),
    }
}

#[test]
fn swapped_references_point_at_added_tags_and_lossy_tags_stay_the_disc_bytes() {
    let disc = retail();
    let mut plain = read_all(&disc);
    plain.tags.iter_mut().filter(|t| t.key.group == THNG).for_each(lose);
    let globals = key(MATG, "globals\\globals");
    let a = key(WEAP, "weapons\\a");
    let b = key(WEAP, "weapons\\b");

    // The edit: the palette gains `weapons\b` first, the placements are
    // renumbered and one dropped, a scalar changes, the globals name `b`.
    let mut edited = Mem {
        tags: plain.tags.clone(),
        groups: plain.groups.clone(),
    };
    {
        let g = edited.tags.iter_mut().find(|t| t.key == globals).unwrap();
        let tr = tree_mut(g);
        tr.nodes[0].bytes[0..4].copy_from_slice(&9u32.to_le_bytes());
        let slot = |tr: &Tree, at: u32| -> usize {
            match tr.nodes[0].fields.iter().find(|f| f.0 == at).unwrap().1 {
                Value::Block(i) => i as usize,
                ref v => panic!("{v:?}"),
            }
        };
        let (palette, placements) = (slot(tr, 8), slot(tr, 0x10));
        let one = tr.nodes[palette].bytes.clone();
        let both = Node {
            bytes: [one.clone(), one].concat(),
            count: 2,
            size: 8,
            align: 4,
            fields: vec![(4, Value::Ref(b.clone())), (12, Value::Ref(a.clone()))],
        };
        tr.nodes[palette] = both;
        tr.nodes[placements] = Node {
            bytes: 1u32.to_le_bytes().to_vec(),
            count: 1,
            size: 4,
            align: 4,
            fields: Vec::new(),
        };
        tr.nodes[0].bytes[8..12].copy_from_slice(&2u32.to_le_bytes());
        tr.nodes[0].bytes[0x10..0x14].copy_from_slice(&1u32.to_le_bytes());
        for f in &mut tr.nodes[0].fields {
            if f.0 == 4 {
                f.1 = Value::Ref(b.clone());
            }
        }
    }
    let weapon_b = LooseTag {
        key: b.clone(),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            nodes: vec![Node {
                bytes: vec![0; 8],
                count: 1,
                size: 8,
                align: 4,
                fields: vec![(4, Value::Ref(globals.clone()))],
            }],
            ..Tree::default()
        }),
    };
    edited.tags.push(weapon_b);

    let schema = Schema::parse(SCHEMA).unwrap();
    let roots = [globals.clone(), key(SCNR, "levels\\t\\t")];
    let retail_map = Map::from_reader(Cursor::new(disc.clone())).unwrap();
    let (set, done) =
        build::onto_edited(&schema, retail_map, &mut plain, &mut edited, &roots).unwrap();

    // What was changed: the globals and the added weapon, not the lossy tag.
    assert_eq!(done.changed, [globals.clone(), b.clone()]);
    assert_eq!(done.onto.added, std::slice::from_ref(&b));
    assert_eq!(done.patched.len(), 1, "the globals stayed pinned and were patched");
    assert_eq!(done.patched[0].arrays, [8, 0x10]);
    assert_eq!(done.patched[0].words, 1, "the globals' datum field");
    assert_eq!(done.patched[0].bytes, 1, "the scalar 7 to 9");
    assert!(set.pinned.as_ref().unwrap().grown.iter().any(|g| g.replaced.len() == 2));

    let built = set.build().unwrap().0;
    let disc_set = TagSet::from_map(&mut Map::from_reader(Cursor::new(disc.clone())).unwrap()).unwrap();
    let mut out_map = Map::from_reader(Cursor::new(built)).unwrap();
    let out = TagSet::from_map(&mut out_map).unwrap();

    // The lossy tag and the scenario are byte-identical to the disc's.
    for k in [key(THNG, "things\\lossy"), key(SCNR, "levels\\t\\t"), a.clone()] {
        assert_eq!(pinned_of(&out, &k), pinned_of(&disc_set, &k), "{k} is the disc's");
    }

    // The globals: the scalar, the datum and both arrays.
    let b_id = out.find(WEAP, "weapons\\b").expect("the weapon was added").0;
    let a_id = out.find(WEAP, "weapons\\a").unwrap().0;
    let (_, root) = pinned_of(&out, &globals);
    assert_eq!(word(&root, 0), 9);
    assert_eq!(word(&root, 4), b_id, "the globals name the new weapon");
    assert_eq!(word(&root, 8), 2);
    assert_eq!(word(&root, 0x10), 1);
    let read = |m: &mut Map<Cursor<Vec<u8>>>, at: u32, n: u32| {
        let off = m.file_offset(at, n).unwrap();
        m.read_file_range(off, n.into()).unwrap()
    };
    let palette = read(&mut out_map, word(&root, 0xc), 16);
    assert_eq!(word(&palette, 4), b_id, "the first entry is the swapped weapon");
    assert_eq!(word(&palette, 12), a_id);
    assert_eq!(&palette[0..4], &palette[8..12], "both entries are weapons");
    let placements = read(&mut out_map, word(&root, 0x14), 4);
    assert_eq!(word(&placements, 0), 1);
    // The weapon added points back at the globals.
    let (_, weapon) = {
        let id = out.find(WEAP, "weapons\\b").unwrap();
        match &out.tag(id).unwrap().payload {
            TagPayload::Pinned { address, bytes } => (*address, bytes.clone()),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(word(&weapon, 4), out.find(MATG, "globals\\globals").unwrap().0);
}

/// A tag the edit adds that lists losses (a converted tag's sort at build)
/// is added as a fresh build adds it; one in a BSP region is refused.
#[test]
fn an_added_tag_with_losses_is_added_and_a_bsp_region_one_is_refused() {
    let disc = retail();
    let mut plain = read_all(&disc);
    let globals = key(MATG, "globals\\globals");
    let extra = key(THNG, "things\\new");
    let mut lossy = plain.tags.iter().find(|t| t.key.group == THNG).unwrap().clone();
    lossy.key = extra.clone();
    lose(&mut lossy);
    let mut edited = Mem {
        tags: plain.tags.clone(),
        groups: plain.groups.clone(),
    };
    edited.tags.push(lossy);
    // The scenario names it.
    {
        let s = edited.tags.iter_mut().find(|t| t.key.group == SCNR).unwrap();
        for f in &mut tree_mut(s).nodes[0].fields {
            if f.0 == 0x14 {
                f.1 = Value::Ref(extra.clone());
            }
        }
    }
    let schema = Schema::parse(SCHEMA).unwrap();
    let roots = [globals, key(SCNR, "levels\\t\\t")];
    let retail_map = Map::from_reader(Cursor::new(disc.clone())).unwrap();
    let (set, done) =
        build::onto_edited(&schema, retail_map, &mut plain, &mut edited, &roots).unwrap();
    assert_eq!(done.onto.added, std::slice::from_ref(&extra));
    assert!(set.find(THNG, "things\\new").is_some());
    set.build().unwrap();
    // A BSP-region tag is still refused by name.
    for t in edited.tags.iter_mut().filter(|t| t.key == extra) {
        tree_mut(t).region = Region::Bsp;
    }
    let retail_map = Map::from_reader(Cursor::new(disc)).unwrap();
    let err = build::onto_edited(&schema, retail_map, &mut plain, &mut edited, &roots)
        .unwrap_err()
        .to_string();
    assert!(err.contains("things\\new") && err.contains("not held exactly"), "{err}");
}
