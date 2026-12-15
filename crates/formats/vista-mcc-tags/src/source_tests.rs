//! [`VistaMccSource`] on invented maps built with `vista_mcc_map::build`, and on the
//! owner's Vista maps (ignored).
use crate::source::VistaMccSource;
use map::build::{Block, RawId, RawRef};
use map::{CacheType, FourCC, ResourceFile, TagGroup, TagId};
use vista_mcc_map::build::{VistaMccPayload, VistaMccSet, VistaMccSlot};
use vista_mcc_map::{VistaMccKind, VistaMccMap};
use std::collections::BTreeMap;
use tags::repo::{Body, LooseTag, Node, Origin, RawRes, Region, TagKey, TagSource, Tree, Value, sha256};
use tags::schema::{Schema, hex_fourcc};

const MASK: u32 = 0x0140_0000;

/// Invented layouts. `test`: a string, a block of 0x10-byte elements (a
/// string, a data reference, a datum), two tag references, a raw pointer
/// with its size and a plain word. `othr`: a string and a raw pointer with
/// no size. `badd`: a datum.
const LAYOUTS: &str = "\
group test 0x28 align 4
  0x0 string
  0x4 block 0x10 align 4
    0x0 string
    0x4 block 0x1 align 1
    0xc datum
  0xc tagref
  0x14 tagref
  0x1c raw
  0x20 size 0x1c
group othr 0x8 align 4
  0x0 string
  0x4 raw
group badd 0x4 align 4
  0x0 datum
";

fn four(s: &str) -> FourCC {
    s.parse().unwrap()
}
fn group(class: &str) -> TagGroup {
    TagGroup {
        class: four(class),
        parent: None,
        grandparent: None,
    }
}
fn id(slot: usize) -> TagId {
    TagId((((0xe174 + slot as u32) & 0xffff) << 16) | slot as u32)
}
fn put(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn schema() -> Schema {
    Schema::parse(LAYOUTS).unwrap()
}
fn key(group: &str, path: &str) -> TagKey {
    TagKey::new(four(group), path)
}

const RAW: &[u8] = b"raw bytes";
const PAYLOAD: &[u8] = b"payload";
const SHARED_RAW: &[u8] = b"bytes kept in the shared cache";

/// A shared cache with one raw resource and no tags; the resource's offset.
fn cache(kind: VistaMccKind) -> (VistaMccMap, u32) {
    let set = VistaMccSet {
        kind,
        cache_type: CacheType::Shared,
        name: "cache".into(),
        scenario_path: String::new(),
        created: 0,
        mask: MASK,
        groups: Vec::new(),
        strings: vec![Some(String::new())],
        slots: Vec::new(),
        scenario: TagId::NULL,
        globals: TagId::NULL,
        raws: vec![SHARED_RAW.to_vec()],
        header: Vec::new(),
    };
    let map = VistaMccMap::parse(set.build().unwrap()).unwrap();
    let at = map.header().raw_table.0;
    (map, at)
}

/// A level: `test` in slot 0 pointing at everything, `othr` in slot 1
/// with a pointer into the shared cache at `shared_raw`, `badd` in slot 2
/// with a datum naming no tag, and a tag of the shared map.
fn level(kind: VistaMccKind, shared_raw: u32) -> VistaMccMap {
    let shared = kind.shared_base();
    let mut elements = Block::zeroed(0x20);
    elements
        .string_id(0, "first")
        .data(4, Block::new(PAYLOAD.to_vec()))
        .tag_id(0xc, id(1))
        .string_id(0x10, "second")
        .tag_id(0x1c, TagId::NULL);
    let mut test = Block::zeroed(0x28);
    put(&mut test.bytes, 0x20, RAW.len() as u32);
    put(&mut test.bytes, 0x24, 0x1234_5678);
    test.string_id(0, "root name")
        .block(4, 2, elements)
        .tag_ref(0xc, id(shared))
        .tag_ref(0x14, id(1))
        .raw(0x1c, RawRef::Local(RawId(0)));
    let mut other = Block::zeroed(8);
    other.string_id(0, "other").raw(
        4,
        RawRef::External {
            file: ResourceFile::Shared,
            offset: shared_raw,
        },
    );
    let mut bad = Block::zeroed(4);
    put(&mut bad.bytes, 0, id(7).0);

    let built = |slot: usize, class: &str, name: &str, root: Block| {
        Some(VistaMccSlot {
            group: four(class),
            id: id(slot),
            name: Some(name.into()),
            payload: VistaMccPayload::Built(root),
        })
    };
    let mut slots = vec![None; shared + 1];
    slots[0] = built(0, "test", "invented\\test", test);
    slots[1] = built(1, "othr", "invented\\other", other);
    slots[2] = built(2, "badd", "invented\\bad", bad);
    slots[shared] = Some(VistaMccSlot {
        group: four("shrd"),
        id: id(shared),
        name: Some("invented\\shared".into()),
        payload: VistaMccPayload::Shared,
    });
    let set = VistaMccSet {
        kind,
        cache_type: CacheType::Multiplayer,
        name: "level".into(),
        scenario_path: "invented\\test".into(),
        created: 0,
        mask: MASK,
        groups: vec![group("test"), group("othr"), group("badd"), group("shrd")],
        strings: vec![Some(String::new())],
        slots,
        scenario: TagId::NULL,
        globals: TagId::NULL,
        raws: vec![RAW.to_vec()],
        header: Vec::new(),
    };
    VistaMccMap::parse(set.build().unwrap()).unwrap()
}

/// What `test` reads as: every field blanked but a block's count, a data
/// reference's length, a tag reference's group, a null datum and the
/// plain words.
fn expected_test() -> LooseTag {
    let mut root = vec![0u8; 0x28];
    put(&mut root, 4, 2);
    put(&mut root, 0xc, four("shrd").as_u32());
    put(&mut root, 0x14, four("othr").as_u32());
    put(&mut root, 0x20, RAW.len() as u32);
    put(&mut root, 0x24, 0x1234_5678);
    let mut elements = vec![0u8; 0x20];
    put(&mut elements, 4, PAYLOAD.len() as u32);
    put(&mut elements, 0x1c, u32::MAX);
    LooseTag {
        key: key("test", "invented\\test"),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![
                Node {
                    bytes: root,
                    count: 1,
                    size: 0x28,
                    align: 4,
                    fields: vec![
                        (0, Value::String("root name".into())),
                        (4, Value::Block(1)),
                        (0x10, Value::Ref(key("shrd", "invented\\shared"))),
                        (0x18, Value::Ref(key("othr", "invented\\other"))),
                        (0x1c, Value::Raw(0)),
                    ],
                },
                Node {
                    bytes: elements,
                    count: 2,
                    size: 0x10,
                    align: 4,
                    fields: vec![
                        (0, Value::String("first".into())),
                        (4, Value::Data(2)),
                        (0xc, Value::Ref(key("othr", "invented\\other"))),
                        (0x10, Value::String("second".into())),
                    ],
                },
                Node {
                    bytes: PAYLOAD.to_vec(),
                    count: PAYLOAD.len() as u32,
                    size: 1,
                    align: 1,
                    fields: Vec::new(),
                },
            ],
            raws: vec![RawRes {
                origin: Origin::Local,
                len: RAW.len() as u32,
                hash: sha256(RAW),
            }],
            losses: Vec::new(),
        }),
    }
}

#[test]
fn a_tag_reads_as_its_tree() {
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let map = level(kind, 0x40);
        let mut src = VistaMccSource::with_schema(&map, schema()).unwrap();
        let tag = src.read(&key("test", "invented\\test")).unwrap().unwrap();
        assert_eq!(tag, expected_test(), "{kind}");
        let raw = &tag.tree().unwrap().raws[0];
        assert_eq!(src.raw(raw).unwrap(), RAW, "{kind}");
    }
}

#[test]
fn the_shared_maps_tags_are_keys_but_not_read() {
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let map = level(kind, 0x40);
        let mut src = VistaMccSource::with_schema(&map, schema()).unwrap();
        let shared = key("shrd", "invented\\shared");
        assert_eq!(src.shared_keys(), std::slice::from_ref(&shared), "{kind}");
        assert_eq!(
            src.keys(),
            [
                key("test", "invented\\test"),
                key("othr", "invented\\other"),
                key("badd", "invented\\bad"),
            ],
            "{kind}"
        );
        assert_eq!(src.read(&shared).unwrap(), None, "{kind}");
        assert_eq!(src.groups(), map.groups(), "{kind}");
    }
}

#[test]
fn a_raw_pointer_into_a_cache_not_given_is_a_loss() {
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let (_, at) = cache(kind);
        let map = level(kind, at);
        let mut src = VistaMccSource::with_schema(&map, schema()).unwrap();
        let tag = src.read(&key("othr", "invented\\other")).unwrap().unwrap();
        let tree = tag.tree().unwrap();
        let mut bytes = vec![0u8; 8];
        put(&mut bytes, 4, u32::MAX);
        assert_eq!(tree.nodes.len(), 1, "{kind}");
        assert_eq!(tree.nodes[0].bytes, bytes, "{kind}");
        assert_eq!(tree.nodes[0].fields, [(0, Value::String("other".into()))], "{kind}");
        assert!(tree.raws.is_empty(), "{kind}");
        let pointer = (2u32 << 30) | at;
        assert_eq!(
            tree.losses,
            [format!(
                "root +0x4: raw pointer {pointer:#010x} left empty: its cache was not given"
            )],
            "{kind}"
        );
    }
}

#[test]
fn a_raw_pointer_into_a_given_cache_reads_from_it() {
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let (shared, at) = cache(kind);
        let map = level(kind, at);
        let mut src = VistaMccSource::with_schema(&map, schema()).unwrap();
        src.set_cache(ResourceFile::Shared, &shared);
        let tag = src.read(&key("othr", "invented\\other")).unwrap().unwrap();
        let tree = tag.tree().unwrap();
        assert!(tree.losses.is_empty(), "{kind}: {:?}", tree.losses);
        let want = RawRes {
            origin: Origin::External {
                file: ResourceFile::Shared,
                offset: at,
            },
            len: SHARED_RAW.len() as u32,
            hash: sha256(SHARED_RAW),
        };
        assert_eq!(tree.raws, std::slice::from_ref(&want), "{kind}");
        assert_eq!(tree.nodes[0].fields[1], (4, Value::Raw(0)), "{kind}");
        assert_eq!(src.raw(&want).unwrap(), SHARED_RAW, "{kind}");
    }
}

#[test]
fn a_datum_naming_no_tag_is_an_error_naming_the_tag_and_field() {
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let map = level(kind, 0x40);
        let mut src = VistaMccSource::with_schema(&map, schema()).unwrap();
        let err = src.read(&key("badd", "invented\\bad")).unwrap_err().to_string();
        assert!(err.starts_with("invented\\bad.badd: root +0x0: datum "), "{kind}: {err}");
        assert!(err.ends_with("names no tag"), "{kind}: {err}");
    }
}

#[test]
fn a_group_with_no_layout_is_an_error() {
    let map = level(VistaMccKind::Vista, 0x40);
    let mut layouts = schema();
    layouts.groups.remove(&four("othr"));
    let mut src = VistaMccSource::with_schema(&map, layouts).unwrap();
    let err = src.read(&key("othr", "invented\\other")).unwrap_err().to_string();
    assert_eq!(err, "invented\\other.othr: root: no layout for the group");
}

/// Layouts for a length the element states but the schema does not pair:
/// a bitmap image element as the root (`0x74` bytes, LOD 0 at `+0x1c`, its
/// length at `+0x34`), and a tag whose raw pointer lands inside that LOD.
const STATED: &str = "\
group bitm 0x74 align 4
  0x1c raw
group othr 0x8 align 4
  0x4 raw
";

const LOD: &[u8] = b"an invented stream standing in for zlib";

/// A level with the image in slot 0 and, in slot 1, a raw pointer `inside`.
fn stated_level(inside: u32) -> VistaMccMap {
    let mut image = Block::zeroed(0x74);
    put(&mut image.bytes, 0x34, LOD.len() as u32);
    image.raw(0x1c, RawRef::Local(RawId(0)));
    let mut other = Block::zeroed(8);
    put(&mut other.bytes, 4, inside);
    let built = |slot: usize, class: &str, name: &str, root: Block| {
        Some(VistaMccSlot {
            group: four(class),
            id: id(slot),
            name: Some(name.into()),
            payload: VistaMccPayload::Built(root),
        })
    };
    let set = VistaMccSet {
        kind: VistaMccKind::Vista,
        cache_type: CacheType::Multiplayer,
        name: "level".into(),
        scenario_path: "invented\\image".into(),
        created: 0,
        mask: MASK,
        groups: vec![group("bitm"), group("othr")],
        strings: vec![Some(String::new())],
        slots: vec![
            built(0, "bitm", "invented\\image", image),
            built(1, "othr", "invented\\other", other),
        ],
        scenario: TagId::NULL,
        globals: TagId::NULL,
        raws: vec![LOD.to_vec()],
        header: Vec::new(),
    };
    VistaMccMap::parse(set.build().unwrap()).unwrap()
}

#[test]
fn a_bitmap_lod_reads_its_stated_length_past_a_start_inside_it() {
    let at = stated_level(0).header().raw_table.0;
    let map = stated_level(at + 4);
    let mut src = VistaMccSource::with_schema(&map, Schema::parse(STATED).unwrap()).unwrap();
    let tag = src.read(&key("bitm", "invented\\image")).unwrap().unwrap();
    let raw = &tag.tree().unwrap().raws[0];
    assert_eq!(raw.len, LOD.len() as u32);
    assert_eq!(src.raw(raw).unwrap(), LOD);
}

/// Groups whose tags the owner's maps are known not to read yet. Filled
/// from the first run of the test below.
const KNOWN_UNREAD: &[&str] = &[];

/// The shared caches a level's raw pointers may name, by file name.
const CACHES: [(&str, ResourceFile); 3] = [
    ("mainmenu.map", ResourceFile::MainMenu),
    ("shared.map", ResourceFile::Shared),
    ("single_player_shared.map", ResourceFile::SinglePlayerShared),
];

#[test]
#[ignore = "needs the owner's Vista maps"]
fn every_own_tag_of_the_owners_maps_reads() {
    let dir = std::path::PathBuf::from(
        std::env::var_os("H2_VISTA_MAPS").expect("H2_VISTA_MAPS: a folder of Halo 2 Vista maps"),
    );
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("map")))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no .map files in {}", dir.display());
    let caches: Vec<(ResourceFile, VistaMccMap)> = CACHES
        .iter()
        .filter_map(|(name, file)| VistaMccMap::open(dir.join(name)).ok().map(|m| (*file, m)))
        .collect();
    // Per group: tags read, tags failed, losses, the first failure.
    let mut groups: BTreeMap<String, (usize, usize, usize, Option<String>)> = BTreeMap::new();
    for path in &paths {
        let map = VistaMccMap::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut src = VistaMccSource::new(&map).unwrap();
        for (file, cache) in &caches {
            src.set_cache(*file, cache);
        }
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        for key in src.keys() {
            let g = groups.entry(hex_fourcc(key.group)).or_default();
            match src.read(&key) {
                Ok(Some(tag)) => {
                    g.0 += 1;
                    g.2 += tag.tree().map_or(0, |t| t.losses.len());
                }
                Ok(None) => panic!("{stem}: {key} is listed but reads as none"),
                Err(e) => {
                    g.1 += 1;
                    g.3.get_or_insert_with(|| format!("{stem}: {e}"));
                }
            }
        }
    }
    println!("group  read  failed  losses  first failure");
    for (group, (read, failed, losses, first)) in &groups {
        println!(
            "{group:<6} {read:>5} {failed:>7} {losses:>7}  {}",
            first.as_deref().unwrap_or("")
        );
    }
    let unread: Vec<&String> = groups
        .iter()
        .filter(|(g, v)| v.1 > 0 && !KNOWN_UNREAD.contains(&g.as_str()))
        .map(|(g, _)| g)
        .collect();
    assert!(unread.is_empty(), "groups with tags that fail to read: {unread:?}");
}
