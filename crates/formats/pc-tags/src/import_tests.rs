//! [`VistaImport`] and [`to_xbox_map_from`] on a Vista map of invented
//! tags under real group names, laid out with [`to_pc_set`] and read with
//! invented layouts; the base is an in-memory Xbox store.
use crate::disc_tests::{maps, source};
use crate::import::{VistaImport, from_base, to_xbox_map_from};
use crate::lay::{PcOptions, to_pc_set};
use crate::source::PcSource;
use map::{CacheType, FourCC, Map, TagGroup, TagId};
use map_pc::{PcKind, PcMap};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Cursor;
use std::path::PathBuf;
use tag_repo_build::build::BuildOptions;
use tags::repo::{Body, Error, LooseTag, Node, Origin, RawRes, Region, Result, TagKey, TagSource, Tree, Value, sha256};
use tags::schema::{Schema, hex_fourcc};

/// Invented Vista layouts under real group names. The `scnr` root is as
/// long as the Xbox map reader needs (its BSP table at `+0x210`); the
/// `shad` root is Vista's size, so the table's edit takes it to Xbox's.
const LAYOUTS: &str = "\
group matg 0x10 align 4
  0x0 string
  0xc raw
group scnr 0x218 align 4
  0x0 tagref
  0x8 tagref
group shad 0x5c align 4
  0x0 tagref
group spas 0x4 align 4
group mcsr 0x4 align 4
";

const RAW: &[u8] = b"invented raw bytes";

fn four(s: &str) -> FourCC {
    s.parse().unwrap()
}
fn key(group: &str, path: &str) -> TagKey {
    TagKey::new(four(group), path)
}
fn globals_key() -> TagKey {
    key("matg", "invented\\globals")
}
fn scenario_key() -> TagKey {
    key("scnr", "invented\\scenario")
}
fn shader_key() -> TagKey {
    key("shad", "invented\\shader")
}
fn pass_key() -> TagKey {
    key("spas", "invented\\pass")
}
fn cursor_key() -> TagKey {
    key("mcsr", "invented\\cursor")
}
fn strings_key() -> TagKey {
    key("unic", "invented\\shared strings")
}
fn put(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn raw() -> RawRes {
    RawRes {
        origin: Origin::Local,
        len: RAW.len() as u32,
        hash: sha256(RAW),
    }
}

/// A one-node tag of `bytes` with `fields`, and `raws`.
fn one(key: TagKey, bytes: Vec<u8>, fields: Vec<(u32, Value)>, raws: Vec<RawRes>) -> LooseTag {
    let size = bytes.len() as u32;
    LooseTag {
        key,
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![Node {
                bytes,
                count: 1,
                size,
                align: 4,
                fields,
            }],
            raws,
            losses: Vec::new(),
        }),
    }
}

/// A root of `size` bytes with a tag reference at each `(offset, key)`.
fn with_refs(key: TagKey, size: usize, refs: &[(usize, TagKey)]) -> LooseTag {
    let mut bytes = vec![0u8; size];
    let mut fields = Vec::new();
    for (at, target) in refs {
        put(&mut bytes, *at, target.group.as_u32());
        fields.push(((*at + 4) as u32, Value::Ref(target.clone())));
    }
    one(key, bytes, fields, Vec::new())
}

/// The Vista map's own tags.
fn vista_tags() -> Vec<LooseTag> {
    vec![
        one(
            globals_key(),
            vec![0; 0x10],
            vec![(0, Value::String("globals name".into())), (0xc, Value::Raw(0))],
            vec![raw()],
        ),
        with_refs(scenario_key(), 0x218, &[(0, shader_key()), (8, strings_key())]),
        with_refs(shader_key(), 0x5c, &[(0, pass_key())]),
        one(pass_key(), vec![1; 4], Vec::new(), Vec::new()),
        one(cursor_key(), vec![4; 4], Vec::new(), Vec::new()),
    ]
}

/// An in-memory tag store.
struct Mem {
    tags: Vec<LooseTag>,
    raws: HashMap<[u8; 32], Vec<u8>>,
}

impl TagSource for Mem {
    fn keys(&self) -> Vec<TagKey> {
        self.tags.iter().map(|t| t.key.clone()).collect()
    }
    fn read(&mut self, key: &TagKey) -> Result<Option<LooseTag>> {
        Ok(self.tags.iter().find(|t| &t.key == key).cloned())
    }
    fn raw(&mut self, r: &RawRes) -> Result<Vec<u8>> {
        self.raws
            .get(&r.hash)
            .cloned()
            .ok_or_else(|| Error::Invalid("no such raw".into()))
    }
    fn groups(&self) -> Vec<TagGroup> {
        map::target::retail_groups()
    }
}

/// The Vista map: every tag of [`vista_tags`], and the strings tag in the
/// shared map.
fn vista_map() -> PcMap {
    let mut raws = Mem {
        tags: Vec::new(),
        raws: HashMap::from([(sha256(RAW), RAW.to_vec())]),
    };
    let slot = PcKind::Vista.shared_base() + 3;
    let opts = PcOptions {
        kind: PcKind::Vista,
        cache_type: CacheType::Multiplayer,
        name: "invented".into(),
        scenario: scenario_key(),
        globals: globals_key(),
        created: 0,
        strings: vec![Some(String::new())],
        shared: vec![(strings_key(), TagId((0x1234 << 16) | slot as u32))],
    };
    let set = to_pc_set(&mut raws, &vista_tags(), &opts).unwrap();
    PcMap::parse(set.build().unwrap()).unwrap()
}

fn base_pass() -> LooseTag {
    one(pass_key(), vec![2; 4], Vec::new(), Vec::new())
}
fn base_strings() -> LooseTag {
    one(strings_key(), vec![3; 4], Vec::new(), Vec::new())
}

/// The Xbox store: the `spas` (other bytes than Vista's) and the shared
/// strings tag, less `without`.
fn base(without: &[TagKey]) -> Mem {
    Mem {
        tags: [base_pass(), base_strings()]
            .into_iter()
            .filter(|t| !without.contains(&t.key))
            .collect(),
        raws: HashMap::new(),
    }
}

fn reader(map: &PcMap) -> PcSource<'_> {
    PcSource::with_schema(map, Schema::parse(LAYOUTS).unwrap()).unwrap()
}

fn template() -> BuildOptions {
    BuildOptions {
        cache_type: CacheType::Multiplayer,
        name: "template".into(),
        scenario: key("scnr", "template\\scenario"),
        globals: key("matg", "template\\globals"),
        strings: vec![Some(String::new())],
        header_template: None,
        low_detail: None,
        index_word_14: 0,
    }
}

#[test]
fn an_own_tag_converts_to_the_xbox_layout() {
    let map = vista_map();
    let mut store = base(&[]);
    let mut import = VistaImport::new(reader(&map), &mut store);
    let got = import.read(&shader_key()).unwrap().unwrap();
    let root = &got.tree().unwrap().nodes[0];
    assert_eq!((root.size, root.bytes.len()), (0x54, 0x54), "the Xbox `shad` root");
    assert_eq!(root.fields, [(4, Value::Ref(pass_key()))]);
    // A resource of an own tag is read from the Vista map.
    let globals = import.read(&globals_key()).unwrap().unwrap();
    let r = globals.tree().unwrap().raws[0].clone();
    assert_eq!(r.origin, Origin::Local);
    assert_eq!(import.raw(&r).unwrap(), RAW);
    let report = import.report();
    assert_eq!(report.converted, 2);
    assert_eq!(report.vista_shaders, [shader_key()]);
    assert!(report.from_base.is_empty() && report.refused.is_empty());
}

#[test]
fn a_shared_key_comes_from_the_base() {
    let map = vista_map();
    let mut store = base(&[]);
    let mut import = VistaImport::new(reader(&map), &mut store);
    assert_eq!(import.shared_keys(), [strings_key()]);
    assert_eq!(import.read(&strings_key()).unwrap().unwrap(), base_strings());
    assert_eq!(import.report().from_base, [strings_key()]);
}

#[test]
fn a_spas_comes_from_the_base() {
    let map = vista_map();
    let mut store = base(&[]);
    let mut import = VistaImport::new(reader(&map), &mut store);
    assert!(from_base(four("spas")) && from_base(four("vrtx")) && from_base(four("stem")));
    assert!(import.keys().contains(&pass_key()), "an own key");
    assert_eq!(import.read(&pass_key()).unwrap().unwrap(), base_pass());
    let report = import.report();
    assert_eq!((report.converted, report.from_base), (0, vec![pass_key()]));
}

#[test]
fn a_missing_base_tag_is_an_error_naming_it() {
    let map = vista_map();
    let mut store = base(&[pass_key()]);
    let mut import = VistaImport::new(reader(&map), &mut store);
    let err = import.read(&pass_key()).unwrap_err().to_string();
    assert!(err.contains(&pass_key().to_string()), "{err}");
    let report = import.report();
    assert_eq!(report.refused.len(), 1);
    assert_eq!(report.refused[0].0, pass_key());
}

#[test]
fn every_tag_that_does_not_import_is_listed() {
    let map = vista_map();
    let mut store = base(&[pass_key(), strings_key()]);
    let err = to_xbox_map_from(reader(&map), &mut store, &template()).unwrap_err().to_string();
    for k in [pass_key(), strings_key()] {
        assert!(err.contains(&k.to_string()), "{k} missing from: {err}");
    }
    assert!(err.contains("2 tags do not import"), "{err}");
}

#[test]
fn mcsr_is_dropped() {
    let map = vista_map();
    let mut store = base(&[]);
    let mut import = VistaImport::new(reader(&map), &mut store);
    assert!(!import.keys().contains(&cursor_key()));
    assert_eq!(import.read(&cursor_key()).unwrap(), None);
    assert_eq!(import.report().dropped, [cursor_key()]);
}

#[test]
fn the_built_map_parses_and_lists_its_tags() {
    let map = vista_map();
    let mut store = base(&[]);
    let (bytes, report) = to_xbox_map_from(reader(&map), &mut store, &template()).unwrap();
    let xbox = Map::from_reader(Cursor::new(bytes)).unwrap();
    assert_eq!(xbox.header().name, "invented", "the Vista header's name");
    let got: BTreeSet<TagKey> = xbox
        .tags()
        .iter()
        .filter_map(|t| Some(TagKey::new(t.group, t.name.clone()?)))
        .collect();
    let want: BTreeSet<TagKey> = [globals_key(), scenario_key(), shader_key(), pass_key(), strings_key()]
        .into_iter()
        .collect();
    assert_eq!(got, want);
    assert_eq!(xbox.scenario().unwrap().group, four("scnr"));
    assert_eq!(xbox.globals().unwrap().group, four("matg"));
    assert_eq!(report.converted, 3);
    assert_eq!(report.from_base, [pass_key(), strings_key()]);
    assert_eq!(report.dropped, [cursor_key()]);
    assert_eq!(report.vista_shaders, [shader_key()]);
    assert!(report.refused.is_empty());
}

/// The owner's Vista maps over the Xbox tag store: every key of each map
/// that is not a main menu or shared cache read through [`VistaImport`].
/// Prints per group the tags converted, taken from the base and refused,
/// with the first reason. Fails only on a refusal other than the raw
/// step's "no conversion yet".
#[test]
#[ignore = "needs H2_PC_MAPS (Halo 2 Vista maps) and H2_TAGS (the Xbox tag store)"]
fn the_owners_multiplayer_maps_import() {
    let store = std::env::var_os("H2_TAGS").expect("H2_TAGS: the Xbox tag store");
    let mut repo = tags::repo::TagRepo::open(PathBuf::from(store)).unwrap();
    let (paths, caches) = maps();
    let mut bad: Vec<String> = Vec::new();
    for path in &paths {
        let map = PcMap::open(path).unwrap();
        if matches!(
            map.header().cache_type,
            CacheType::MainMenu | CacheType::Shared | CacheType::SinglePlayerShared
        ) {
            continue;
        }
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let src = source(&map, &caches);
        let shared = src.shared_keys().to_vec();
        let mut import = VistaImport::new(src, &mut repo);
        let own: HashSet<TagKey> = import.keys().into_iter().collect();
        let mut keys = import.keys();
        keys.extend(shared);
        // Per group: converted, from base, refused, first reason.
        let mut groups: BTreeMap<String, (usize, usize, usize, Option<String>)> = BTreeMap::new();
        for key in &keys {
            let g = groups.entry(hex_fourcc(key.group)).or_default();
            let why = match import.read(key) {
                Ok(Some(_)) if own.contains(key) && !from_base(key.group) => {
                    g.0 += 1;
                    continue;
                }
                Ok(Some(_)) => {
                    g.1 += 1;
                    continue;
                }
                Ok(None) => format!("{key}: not in the Xbox tag store"),
                Err(e) => e.to_string(),
            };
            g.2 += 1;
            if !why.contains("no conversion yet") {
                bad.push(format!("{stem}: {why}"));
            }
            g.3.get_or_insert(why);
        }
        println!("{stem}: {} own tags, {} shared, {} dropped", own.len(), keys.len() - own.len(), import.report().dropped.len());
        println!("group  converted  from base  refused  first reason");
        for (group, (converted, based, refused, why)) in &groups {
            println!(
                "{group:<6} {converted:>9} {based:>10} {refused:>8}  {}",
                why.as_deref().unwrap_or("")
            );
        }
    }
    assert!(
        bad.is_empty(),
        "{} refusals other than \"no conversion yet\":\n{}",
        bad.len(),
        bad.iter().take(20).cloned().collect::<Vec<_>>().join("\n")
    );
}
