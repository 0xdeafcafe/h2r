//! [`to_vista_mcc_set`] on invented tags: built, parsed with [`VistaMccMap`] and read
//! back with [`VistaMccSource`] over invented layouts of real group names.
use crate::lay::{VistaMccOptions, vista_mcc_groups, to_vista_mcc_set};
use crate::source::VistaMccSource;
use map::{CacheType, FourCC, TagGroup, TagId};
use vista_mcc_map::build::VistaMccSet;
use vista_mcc_map::{VistaMccKind, VistaMccMap};
use tags::repo::{
    Body, Error, LooseTag, Node, Origin, RawRes, Region, Result, TagKey, TagSource, Tree, Value,
    sha256,
};
use tags::schema::Schema;

/// Invented layouts under real group names (the Vista/MCC group table holds
/// only those). `matg`: a string, a block of 8-byte elements (a string, a
/// datum) at align 16, a raw pointer. `scnr`: two tag references, two
/// blocks of one string, a data reference and a raw pointer.
const LAYOUTS: &str = "\
group matg 0x10 align 4
  0x0 string
  0x4 block 0x8 align 16
    0x0 string
    0x4 datum
  0xc raw
group scnr 0x30 align 4
  0x0 tagref
  0x8 tagref
  0x10 block 0x4 align 4
    0x0 string
  0x18 block 0x4 align 4
    0x0 string
  0x20 block 0x1 align 1
  0x28 raw
";

const RAW: &[u8] = b"invented raw bytes";
const PAYLOAD: &[u8] = b"payload";

fn four(s: &str) -> FourCC {
    s.parse().unwrap()
}
fn key(group: &str, path: &str) -> TagKey {
    TagKey::new(four(group), path)
}
fn id(slot: usize) -> TagId {
    TagId((((0xe174 + slot as u32) & 0xffff) << 16) | slot as u32)
}
fn put(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn schema() -> Schema {
    Schema::parse(LAYOUTS).unwrap()
}
fn globals_key() -> TagKey {
    key("matg", "invented\\globals")
}
fn scenario_key() -> TagKey {
    key("scnr", "invented\\scenario")
}
fn raw() -> RawRes {
    RawRes {
        origin: Origin::Local,
        len: RAW.len() as u32,
        hash: sha256(RAW),
    }
}
fn tree(nodes: Vec<Node>, raws: Vec<RawRes>) -> Body {
    Body::Tree(Tree {
        region: Region::Metadata,
        format: Default::default(),
        nodes,
        raws,
        losses: Vec::new(),
    })
}

/// Serves [`RAW`] by its hash; holds no tags.
struct Raws;

impl TagSource for Raws {
    fn keys(&self) -> Vec<TagKey> {
        Vec::new()
    }
    fn read(&mut self, _: &TagKey) -> Result<Option<LooseTag>> {
        Ok(None)
    }
    fn raw(&mut self, r: &RawRes) -> Result<Vec<u8>> {
        if r.hash == sha256(RAW) {
            Ok(RAW.to_vec())
        } else {
            Err(Error::Invalid("no such raw".into()))
        }
    }
    fn groups(&self) -> Vec<TagGroup> {
        Vec::new()
    }
}

/// The globals: a block of two elements naming the scenario and itself,
/// and the raw resource.
fn globals() -> LooseTag {
    let mut root = vec![0u8; 0x10];
    put(&mut root, 4, 2);
    LooseTag {
        key: globals_key(),
        body: tree(
            vec![
                Node {
                    bytes: root,
                    count: 1,
                    size: 0x10,
                    align: 4,
                    fields: vec![
                        (0, Value::String("globals name".into())),
                        (4, Value::Block(1)),
                        (0xc, Value::Raw(0)),
                    ],
                },
                Node {
                    bytes: vec![0; 0x10],
                    count: 2,
                    size: 8,
                    align: 16,
                    fields: vec![
                        (0, Value::String("first".into())),
                        (4, Value::Ref(scenario_key())),
                        (8, Value::String("second".into())),
                        (0xc, Value::Ref(globals_key())),
                    ],
                },
            ],
            vec![raw()],
        ),
    }
}

/// The scenario: a reference to `target`, a null one, a block of one
/// string (at `+0x10`, and at `+0x18` too when `twice`: the same node), a
/// data reference and the globals' raw resource.
fn scenario(target: &TagKey, twice: bool) -> LooseTag {
    let mut root = vec![0u8; 0x30];
    put(&mut root, 0, target.group.as_u32());
    put(&mut root, 8, u32::MAX);
    put(&mut root, 0xc, u32::MAX);
    put(&mut root, 0x10, 1);
    put(&mut root, 0x20, PAYLOAD.len() as u32);
    let mut fields = vec![(4, Value::Ref(target.clone())), (0x10, Value::Block(1))];
    if twice {
        put(&mut root, 0x18, 1);
        fields.push((0x18, Value::Block(1)));
    }
    fields.push((0x20, Value::Data(2)));
    fields.push((0x28, Value::Raw(0)));
    LooseTag {
        key: scenario_key(),
        body: tree(
            vec![
                Node {
                    bytes: root,
                    count: 1,
                    size: 0x30,
                    align: 4,
                    fields,
                },
                Node {
                    bytes: vec![0; 4],
                    count: 1,
                    size: 4,
                    align: 4,
                    fields: vec![(0, Value::String("only".into()))],
                },
                Node {
                    bytes: PAYLOAD.to_vec(),
                    count: PAYLOAD.len() as u32,
                    size: 1,
                    align: 1,
                    fields: Vec::new(),
                },
            ],
            vec![raw()],
        ),
    }
}

fn opts(kind: VistaMccKind, shared: Vec<(TagKey, TagId)>) -> VistaMccOptions {
    VistaMccOptions {
        kind,
        cache_type: CacheType::Multiplayer,
        name: "invented".into(),
        scenario: scenario_key(),
        globals: globals_key(),
        created: 0,
        strings: vec![Some(String::new())],
        shared,
    }
}

/// `tags` built and parsed.
fn build(kind: VistaMccKind, tags: &[LooseTag], shared: Vec<(TagKey, TagId)>) -> (VistaMccSet, VistaMccMap) {
    let set = to_vista_mcc_set(&mut Raws, tags, &opts(kind, shared)).unwrap();
    let map = VistaMccMap::parse(set.build().unwrap()).unwrap();
    (set, map)
}

fn root(map: &VistaMccMap, id: TagId) -> Vec<u8> {
    let tag = *map.tag(id).unwrap();
    map.tag_bytes(&tag).unwrap().unwrap().to_vec()
}

#[test]
fn a_two_tag_set_reads_back_as_its_trees() {
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let want = [scenario(&globals_key(), false), globals()];
        let (_, map) = build(kind, &want, Vec::new());
        assert_eq!(map.header().mask, 0, "{kind}");
        assert_eq!(map.tag(id(0)).unwrap().group, four("matg"), "{kind}: globals first");
        assert_eq!(map.tag(id(1)).unwrap().group, four("scnr"), "{kind}");
        assert_eq!(map.groups(), vista_mcc_groups(), "{kind}");
        let mut src = VistaMccSource::with_schema(&map, schema()).unwrap();
        assert_eq!(src.keys(), [globals_key(), scenario_key()], "{kind}");
        for tag in &want {
            let got = src.read(&tag.key).unwrap().unwrap();
            assert_eq!(&got, tag, "{kind}");
        }
        assert_eq!(src.raw(&raw()).unwrap(), RAW, "{kind}");
    }
}

#[test]
fn a_shared_reference_lands_on_its_slot() {
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let slot = kind.shared_base() + 3;
        let shared = TagId((0x1234 << 16) | slot as u32);
        let bitmap = key("bitm", "invented\\shared bitmap");
        let tags = [globals(), scenario(&bitmap, false)];
        let (_, map) = build(kind, &tags, vec![(bitmap.clone(), shared)]);
        let mask = match kind {
            VistaMccKind::Vista => 0x0140_0000,
            VistaMccKind::Mcc => 0x0320_0000,
        };
        assert_eq!(map.header().mask, mask, "{kind}");
        let entry = map.slots()[slot].unwrap();
        assert!(entry.external(), "{kind}");
        assert_eq!(entry.group, four("bitm"), "{kind}");
        assert_eq!(word(&root(&map, id(1)), 4), shared.0, "{kind}");
        let mut src = VistaMccSource::with_schema(&map, schema()).unwrap();
        assert_eq!(src.shared_keys(), std::slice::from_ref(&bitmap), "{kind}");
        let got = src.read(&scenario_key()).unwrap().unwrap();
        assert_eq!(got, tags[1], "{kind}");
    }
}

#[test]
fn a_node_reached_twice_is_placed_once() {
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let (_, map) = build(kind, &[globals(), scenario(&globals_key(), true)], Vec::new());
        let r = root(&map, id(1));
        assert_ne!(word(&r, 0x14), 0, "{kind}");
        assert_eq!(word(&r, 0x14), word(&r, 0x1c), "{kind}");
    }
}

#[test]
fn a_local_raw_resource_is_in_the_file_at_the_pointer() {
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let (set, map) = build(kind, &[globals(), scenario(&globals_key(), false)], Vec::new());
        assert_eq!(set.raws, [RAW.to_vec()], "{kind}: one copy per hash");
        let at = word(&root(&map, id(0)), 0xc);
        assert_eq!(word(&root(&map, id(1)), 0x28), at, "{kind}");
        assert_eq!(map.file_range(at, RAW.len() as u32).unwrap(), RAW, "{kind}");
    }
}

#[test]
fn a_reference_to_no_tag_is_refused() {
    let missing = key("bitm", "invented\\missing");
    let err = to_vista_mcc_set(
        &mut Raws,
        &[globals(), scenario(&missing, false)],
        &opts(VistaMccKind::Vista, Vec::new()),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains(&scenario_key().to_string()), "{err}");
    assert!(err.contains(&missing.to_string()), "{err}");
}

#[test]
fn an_alias_takes_its_owners_address_and_no_size() {
    let alias = |owner: TagKey, offset| LooseTag {
        key: key("matg", "invented\\alias"),
        body: Body::Alias { owner, offset },
    };
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let want = alias(globals_key(), 0);
        let tags = [globals(), scenario(&globals_key(), false), want.clone()];
        let (_, map) = build(kind, &tags, Vec::new());
        let (owner, tag) = (*map.tag(id(0)).unwrap(), *map.tag(id(2)).unwrap());
        assert_eq!((tag.address, tag.size), (owner.address, 0), "{kind}");
        let mut src = VistaMccSource::with_schema(&map, schema()).unwrap();
        assert_eq!(src.read(&want.key).unwrap().unwrap(), want, "{kind}");
    }
    // Part of a tag, or a tag outside the set, has no Vista/MCC form.
    for bad in [alias(globals_key(), 4), alias(key("matg", "invented\\absent"), 0)] {
        let tags = [globals(), scenario(&globals_key(), false), bad.clone()];
        let err = to_vista_mcc_set(&mut Raws, &tags, &opts(VistaMccKind::Mcc, Vec::new())).unwrap_err().to_string();
        assert!(err.contains(&bad.key.to_string()), "{err}");
    }
}

#[test]
fn the_vista_mcc_group_table_is_the_retail_one_less_fkcu_plus_two() {
    let groups = vista_mcc_groups();
    let has = |c: &[u8; 4]| groups.iter().any(|g| g.class.0 == *c);
    assert!(!has(b"fkcu"));
    assert!(has(b"pixl") && has(b"mcsr") && has(b"scnr"));
    assert!(groups.windows(2).all(|w| w[0].class.0 < w[1].class.0));
    assert_eq!(groups.len(), map::target::retail_groups().len() + 1);
}
