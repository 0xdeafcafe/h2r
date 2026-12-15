//! [`VistaImport`] and [`to_xbox_map_from`] on a Vista map of invented
//! tags under real group names, laid out with [`to_vista_mcc_set`] and read with
//! invented layouts; the base is an in-memory Xbox store.
use crate::disc_tests::{maps, source};
use crate::import::{VistaImport, from_base, region_bsps, to_xbox_map_from, to_xbox_map_over_store};
use crate::import_shaders::How;
use crate::lay::{VistaMccOptions, to_vista_mcc_set};
use crate::source::VistaMccSource;
use map::{CacheType, FourCC, Map, TagGroup, TagId};
use vista_mcc_map::{VistaMccKind, VistaMccMap};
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
  0x20 block 0x7c align 4
group stem 0x60 align 4
  0x0 tagref
  0x58 block 0x28 align 4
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
fn stem_key() -> TagKey {
    key("stem", "invented\\template")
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

/// `tag` with one zeroed element of `size` bytes in the block at `at` of
/// its root.
fn with_block(mut tag: LooseTag, at: u32, size: usize) -> LooseTag {
    let Body::Tree(t) = &mut tag.body else { unreachable!() };
    put(&mut t.nodes[0].bytes, at as usize, 1);
    t.nodes[0].fields.push((at, Value::Block(1)));
    t.nodes[0].fields.sort_by_key(|f| f.0);
    t.nodes.push(Node {
        bytes: vec![0; size],
        count: 1,
        size: size as u32,
        align: 4,
        fields: Vec::new(),
    });
    tag
}

/// The template, alike on both sides: it names the pass and has an empty
/// compiled part.
fn stem_tag() -> LooseTag {
    with_block(with_refs(stem_key(), 0x60, &[(0, pass_key())]), 0x58, 0x28)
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
        with_block(with_refs(shader_key(), 0x5c, &[(0, stem_key())]), 0x20, 0x7c),
        stem_tag(),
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
fn vista_map() -> VistaMccMap {
    let mut raws = Mem {
        tags: Vec::new(),
        raws: HashMap::from([(sha256(RAW), RAW.to_vec())]),
    };
    let slot = VistaMccKind::Vista.shared_base() + 3;
    let opts = VistaMccOptions {
        kind: VistaMccKind::Vista,
        cache_type: CacheType::Multiplayer,
        name: "invented".into(),
        scenario: scenario_key(),
        globals: globals_key(),
        created: 0,
        strings: vec![Some(String::new())],
        shared: vec![(strings_key(), TagId((0x1234 << 16) | slot as u32))],
    };
    let set = to_vista_mcc_set(&mut raws, &vista_tags(), &opts).unwrap();
    VistaMccMap::parse(set.build().unwrap()).unwrap()
}

fn base_pass() -> LooseTag {
    one(pass_key(), vec![2; 4], Vec::new(), Vec::new())
}
fn base_strings() -> LooseTag {
    one(strings_key(), vec![3; 4], Vec::new(), Vec::new())
}

/// The Xbox store: the `spas` (other bytes than Vista's), the template and
/// the shared strings tag, less `without`.
fn base(without: &[TagKey]) -> Mem {
    Mem {
        tags: [base_pass(), stem_tag(), base_strings()]
            .into_iter()
            .filter(|t| !without.contains(&t.key))
            .collect(),
        raws: HashMap::new(),
    }
}

fn reader(map: &VistaMccMap) -> VistaMccSource<'_> {
    VistaMccSource::with_schema(map, Schema::parse(LAYOUTS).unwrap()).unwrap()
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
    assert_eq!(root.fields, [(4, Value::Ref(stem_key())), (0x20, Value::Block(1))]);
    // A resource of an own tag is read from the Vista map.
    let globals = import.read(&globals_key()).unwrap().unwrap();
    let r = globals.tree().unwrap().raws[0].clone();
    assert_eq!(r.origin, Origin::Local);
    assert_eq!(import.raw(&r).unwrap(), RAW);
    let report = import.report();
    assert_eq!(report.converted, 2);
    assert_eq!(report.vista_shaders, [(shader_key(), How::Copied)]);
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
    let mut store = base(&[pass_key(), stem_key()]);
    let err = to_xbox_map_from(reader(&map), &mut store, &template()).unwrap_err().to_string();
    // The shader fails for its template; the walk goes no further down it.
    assert!(err.contains(&shader_key().to_string()) && err.contains(&stem_key().to_string()), "{err}");
    assert!(err.contains("1 tags do not import"), "{err}");
    let mut store = base(&[pass_key()]);
    let err = to_xbox_map_from(reader(&map), &mut store, &template()).unwrap_err().to_string();
    assert!(err.contains(&pass_key().to_string()) && err.contains("1 tags do not import"), "{err}");
}

/// A tag only Vista's shared map holds: the map builds without it, the
/// reference to it is null and the report names it with the tag naming it.
#[test]
fn a_tag_in_neither_the_map_nor_the_base_is_left_out_and_reported() {
    let map = vista_map();
    let mut store = base(&[strings_key()]);
    let (bytes, report) = to_xbox_map_from(reader(&map), &mut store, &template()).unwrap();
    assert_eq!(report.absent, [(strings_key(), scenario_key())]);
    assert!(report.refused.is_empty());
    let mut xbox = Map::from_reader(Cursor::new(bytes)).unwrap();
    assert!(xbox.tags().iter().all(|t| t.group != strings_key().group), "the absent tag is not in the map");
    let scenario = xbox.scenario().unwrap().id;
    let data = xbox.read_tag_bytes(scenario).unwrap();
    assert_eq!(data[8 + 4..8 + 8], [0xff; 4], "the reference to it is null");
    assert_ne!(data[4..8], [0xff; 4], "the reference to the shader is kept");
}

/// Vista holds a structure BSP as an ordinary tag under a zeroed
/// descriptor. The import marks the BSP and its lightmap as a region's and
/// gives each scenario element that names a BSP its descriptor back, for
/// the builder to fill; an element naming none keeps its zeros.
#[test]
fn a_structure_bsp_goes_back_into_a_region_the_scenario_names() {
    let (bsp, lightmap) = (key("sbsp", "invented\\structure"), key("ltmp", "invented\\lightmap"));
    for k in [&bsp, &lightmap] {
        let mut tag = one(k.clone(), vec![0; 0x10], Vec::new(), Vec::new());
        region_bsps(&mut tag);
        assert_eq!(tag.tree().unwrap().region, Region::Bsp, "{k}");
    }
    let mut shader = one(shader_key(), vec![0; 0x10], Vec::new(), Vec::new());
    region_bsps(&mut shader);
    assert_eq!(shader.tree().unwrap().region, Region::Metadata);

    // The Xbox scenario: its descriptors are the 0x44-byte elements at
    // +0x210, the references at +0x10 and +0x18 of each.
    let mut scenario = with_block(one(scenario_key(), vec![0; 0x3e0], Vec::new(), Vec::new()), 0x210, 2 * 0x44);
    {
        let Body::Tree(t) = &mut scenario.body else { unreachable!() };
        put(&mut t.nodes[0].bytes, 0x210, 2);
        t.nodes[1].count = 2;
        t.nodes[1].size = 0x44;
        t.nodes[1].fields = vec![(0x14, Value::Ref(bsp.clone())), (0x1c, Value::Ref(lightmap.clone()))];
    }
    region_bsps(&mut scenario);
    let fields = &scenario.tree().unwrap().nodes[1].fields;
    assert_eq!(*fields, [(0, Value::Bsp), (0x14, Value::Ref(bsp)), (0x1c, Value::Ref(lightmap))]);
    let once = scenario.clone();
    region_bsps(&mut scenario);
    assert_eq!(scenario, once, "a descriptor already there is left alone");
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
    let want: BTreeSet<TagKey> = [globals_key(), scenario_key(), shader_key(), stem_key(), pass_key(), strings_key()]
        .into_iter()
        .collect();
    assert_eq!(got, want);
    assert_eq!(xbox.scenario().unwrap().group, four("scnr"));
    assert_eq!(xbox.globals().unwrap().group, four("matg"));
    assert_eq!(report.converted, 3);
    assert_eq!(report.from_base, [pass_key(), stem_key(), strings_key()]);
    assert_eq!(report.dropped, [cursor_key()]);
    assert_eq!(report.vista_shaders, [(shader_key(), How::Copied)]);
    assert!(report.refused.is_empty() && report.absent.is_empty());
}

/// Groups with tags the owner's maps do not import yet. Filled from the
/// runs of the test below.
const KNOWN_REFUSED: &[&str] = &[];

/// The owner's Vista maps over the Xbox tag store: every key of each map
/// that is not a main menu or shared cache read through [`VistaImport`].
/// Prints per group the tags converted, taken from the base and refused,
/// with the first reason. Fails only on a refusal other than the raw
/// step's "no conversion yet".
#[test]
#[ignore = "needs H2_VISTA_MAPS (Halo 2 Vista maps) and H2_TAGS (the Xbox tag store)"]
fn the_owners_multiplayer_maps_import() {
    let store = std::env::var_os("H2_TAGS").expect("H2_TAGS: the Xbox tag store");
    let mut repo = tags::repo::TagRepo::open(PathBuf::from(store)).unwrap();
    let (paths, caches) = maps();
    let mut bad: Vec<String> = Vec::new();
    for path in &paths {
        let map = VistaMccMap::open(path).unwrap();
        if matches!(
            map.header().cache_type,
            CacheType::MainMenu | CacheType::Shared | CacheType::SinglePlayerShared
        ) {
            continue;
        }
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let mut import = VistaImport::new(source(&map, &caches), &mut repo);
        let own: HashSet<TagKey> = import.keys().into_iter().collect();
        let roots = import.roots().unwrap();
        let reached = import.closure(&roots);
        // Per group: converted, from base, refused, first reason.
        let mut groups: BTreeMap<String, (usize, usize, usize, Option<String>)> = BTreeMap::new();
        let report = import.report();
        let based: HashSet<&TagKey> = report.from_base.iter().collect();
        for tag in &reached.tags {
            let g = groups.entry(hex_fourcc(tag.key.group)).or_default();
            if based.contains(&tag.key) { g.1 += 1 } else { g.0 += 1 }
        }
        for (key, why) in &reached.failed {
            let g = groups.entry(hex_fourcc(key.group)).or_default();
            g.2 += 1;
            g.3.get_or_insert_with(|| why.clone());
            if !KNOWN_REFUSED.contains(&hex_fourcc(key.group).as_str()) {
                bad.push(format!("{stem}: {key}: {why}"));
            }
        }
        println!(
            "{stem}: {} own tags; the closure reaches {} tags, {} do not import, {} are absent",
            own.len(),
            reached.tags.len(),
            reached.failed.len(),
            reached.absent.len()
        );
        let mut absent: BTreeMap<String, usize> = BTreeMap::new();
        for (key, _) in &reached.absent {
            *absent.entry(hex_fourcc(key.group)).or_default() += 1;
        }
        println!("absent by group: {absent:?}");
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
        "{} refusals outside the known groups:\n{}",
        bad.len(),
        bad.iter().take(40).cloned().collect::<Vec<_>>().join("\n")
    );
}

/// The owner's Vista multiplayer maps built over the Xbox tag store
/// ([`to_xbox_map_over_store`]): each must build and read back as an Xbox
/// map with a scenario and globals. Prints the size, the tag count and the
/// report's counts.
#[test]
#[ignore = "needs H2_VISTA_MAPS (Halo 2 Vista maps) and H2_TAGS (the Xbox tag store)"]
fn the_owners_multiplayer_maps_build_over_the_store() {
    let store = PathBuf::from(std::env::var_os("H2_TAGS").expect("H2_TAGS: the Xbox tag store"));
    let (paths, caches) = maps();
    let caches: Vec<(map::ResourceFile, &VistaMccMap)> = caches.iter().map(|(f, m)| (*f, m)).collect();
    let mut bad: Vec<String> = Vec::new();
    let mut built = 0;
    for path in &paths {
        let map = VistaMccMap::open(path).unwrap();
        if map.header().cache_type != CacheType::Multiplayer {
            continue;
        }
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let (bytes, report) = match to_xbox_map_over_store(&map, &caches, &store) {
            Ok(done) => done,
            Err(e) => {
                bad.push(format!("{stem}: {e}"));
                continue;
            }
        };
        let mut xbox = Map::from_reader(Cursor::new(&bytes[..])).unwrap();
        assert!(xbox.scenario().is_some() && xbox.globals().is_some(), "{stem}");
        // The level's structure BSP is a region its scenario names: the
        // game stops the level on a zero descriptor.
        let scenario = xbox.scenario().unwrap();
        let (id, base) = (scenario.id, scenario.location.unwrap().address);
        let root = xbox.read_tag_bytes(id).unwrap();
        let word = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let (count, at) = (word(&root, 0x210), (word(&root, 0x214) - base) as usize);
        assert!(count > 0, "{stem}: no structure BSP");
        for i in 0..count as usize {
            let e = at + i * 0x44;
            assert!(
                (0..3).all(|k| word(&root, e + k * 4) != 0),
                "{stem}: BSP descriptor {i} is {:x?}",
                &root[e..e + 12]
            );
        }
        let (blocks, unreadable) = geometry_blocks_read_back(&bytes);
        bad.extend(unreadable.into_iter().map(|e| format!("{stem}: {e}")));
        let mut how: BTreeMap<String, usize> = BTreeMap::new();
        for (_, h) in &report.vista_shaders {
            *how.entry(format!("{h:?}")).or_default() += 1;
        }
        let mut absent: BTreeMap<String, usize> = BTreeMap::new();
        for (key, _) in &report.absent {
            *absent.entry(hex_fourcc(key.group)).or_default() += 1;
        }
        println!(
            "{stem}: {} bytes, {} tags, {blocks} geometry blocks read back; {} converted, {} from the store, {} sounds settled, {} from other Xbox maps, shaders {how:?}, absent {absent:?}",
            bytes.len(),
            xbox.tags().len(),
            report.converted,
            report.from_base.len(),
            report.sounds,
            report.store_sounds
        );
        built += 1;
    }
    assert!(bad.is_empty(), "{} maps do not build:\n{}", bad.len(), bad.join("\n"));
    assert!(built > 0, "no multiplayer map in H2_VISTA_MAPS");
}

/// Every geometry block of the own tags of the five geometry groups in a
/// built Xbox map (`bytes`), read as the export reads it: each block info
/// whose raw is the map's own, parsed with `LoadedBlock::parse` against
/// the tag's info; then each `sbsp` and `ltmp` (every raw its own)
/// through `convert::to_vista_mcc` and `raws::to_vista_mcc`, which parse every block
/// again. The count of blocks parsed, and each failure.
fn geometry_blocks_read_back(bytes: &[u8]) -> (usize, Vec<String>) {
    use tags::geometry::{BlockResource, GeometryBlockInfo, LoadedBlock, ResourceKind};
    let mut files = tag_repo_build::SharedFiles::default();
    let map = Map::from_reader(Cursor::new(bytes)).unwrap();
    let mut src = tag_repo_build::MapSource::new(Schema::builtin(), map, &mut files).unwrap();
    let groups: Vec<FourCC> = [b"mode", b"sbsp", b"ltmp", b"PRTM", b"DECR"].iter().map(|g| FourCC(**g)).collect();
    let word = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let half = |b: &[u8], o: usize| u16::from_le_bytes(b[o..o + 2].try_into().unwrap());
    let (mut blocks, mut bad) = (0, Vec::new());
    for key in src.keys().into_iter().filter(|k| groups.contains(&k.group)) {
        let tag = match src.read(&key) {
            Ok(Some(t)) => t,
            Ok(None) => continue,
            Err(e) => {
                bad.push(format!("{key}: {e}"));
                continue;
            }
        };
        let Some(tree) = tag.tree() else { continue };
        let mut all_local = true;
        for (n, node) in tree.nodes.iter().enumerate() {
            for (o, v) in &node.fields {
                let Value::Raw(r) = *v else { continue };
                let table = node.fields.iter().find_map(|(f, v)| match v {
                    Value::Block(c) if *f == o + 0x10 => Some(&tree.nodes[*c as usize]),
                    _ => None,
                });
                let Some(table) = table.filter(|t| t.size == BlockResource::SIZE as u32) else { continue };
                let raw = &tree.raws[r as usize];
                if raw.origin != Origin::Local {
                    all_local = false;
                    continue;
                }
                let at = *o as usize;
                let mut block = src.raw(raw).unwrap();
                block.truncate(word(&node.bytes, at + 4) as usize);
                if block.len() < 4 || FourCC::from_u32(word(&block, 0)) != FourCC(*b"blkh") {
                    continue;
                }
                let resources = table
                    .bytes
                    .chunks_exact(BlockResource::SIZE)
                    .take(table.count as usize)
                    .map(|e| {
                        let offset = word(e, 0xc);
                        BlockResource {
                            kind: match e[0] {
                                0 => ResourceKind::Block,
                                1 => ResourceKind::Data,
                                _ => ResourceKind::VertexBuffer,
                            },
                            unknown_1: e[1],
                            unknown_2: half(e, 2),
                            field_offset: half(e, 4),
                            secondary: half(e, 6),
                            size: word(e, 8),
                            offset: (offset != u32::MAX).then_some(offset),
                        }
                    })
                    .collect();
                let info = GeometryBlockInfo {
                    block: None,
                    block_size: word(&node.bytes, at + 4),
                    section_size: word(&node.bytes, at + 8),
                    resource_size: word(&node.bytes, at + 0xc),
                    resources,
                    owner: TagId::NULL,
                    runtime_block_offset: 0,
                    runtime_loaded: 0,
                    unknown_1f: 0,
                    runtime_cache_handle: u32::MAX,
                };
                blocks += 1;
                if let Err(e) = LoadedBlock::parse(&info, block) {
                    bad.push(format!("{key}: geometry block at node {n} {o:#x}: {e}"));
                }
            }
        }
        if all_local && (key.group == FourCC(*b"sbsp") || key.group == FourCC(*b"ltmp")) {
            let conv = crate::convert::to_vista_mcc(&tag, VistaMccKind::Vista, &mut |r: &RawRes| src.raw(r).ok());
            let back = match conv {
                Ok(c) => crate::raws::to_vista_mcc(&c.tag, VistaMccKind::Vista, &mut |r: &RawRes| src.raw(r)).map(drop),
                Err(e) => Err(e),
            };
            if let Err(e) = back {
                bad.push(format!("{key}: back to Vista: {e}"));
            }
        }
    }
    (blocks, bad)
}
