//! The `fog` item on an invented level of one structure with four clusters:
//! built whole, laid over the file of a built map, and laid again.
use std::io::Cursor;

use content::fog_doc::{Body, DriftSheets, LevelFog, LevelMist, by_hours, file};
use map::Map;
use map::build::{BspField, TagPayload, TagSet};
use tags::decorators::read_bsp;
use tags::geometry::TagView;

use super::*;
use crate::structures::{DESCRIPTOR, DESCRIPTORS, STRUCTURE};
use crate::tests::{base, cc, pkg, target};
use crate::{Loaded, build, build_map, check_package};

const SCENARIO: &str = "invented\\scenarios\\tiny";
const SPARE: &str = "invented\\fog\\water";
const DRIFTS: &str = "invented\\fog\\drifts";
/// A sky with a fog, and one with none.
const OUT: &str = "invented\\skies\\out";
const IN: &str = "invented\\skies\\in";
/// Each cluster's bottom and top. The last has a fog of its own.
const HEIGHTS: [[f32; 2]; 4] = [[-9.0, -5.0], [-2.0, 6.0], [3.0, 9.0], [-9.0, 9.0]];

fn structure() -> Block {
    let mut water = Block::zeroed(PLANE);
    water.put_f32(0xc, 1.0).put_f32(0x10, -8.0);
    let mut clusters = Block::zeroed(CLUSTER * HEIGHTS.len());
    for (i, [bottom, top]) in HEIGHTS.into_iter().enumerate() {
        let at = i * CLUSTER;
        clusters.put_f32(at + BOTTOM, bottom).put_f32(at + TOP, top);
        clusters.bytes[at + LIES_IN] = if i == 3 { THROUGH } else { NONE };
        clusters.bytes[at + LIES_IN + 1] = if i == 3 { 0 } else { NONE };
    }
    let mut root = Block::zeroed(0x23c);
    root.block(FOG_PLANES as u32, 1, water)
        .block(CLUSTERS as u32, HEIGHTS.len() as u32, clusters);
    root
}

fn sky(foggy: bool) -> Block {
    let mut root = Block::zeroed(0xac);
    if foggy {
        root.block(SKY_FOGS[1], 1, Block::zeroed(SKY_FOG));
    }
    root
}

/// A level with a water of its own in its list of fogs.
fn level_set() -> (TagSet, TagId) {
    let mut set = base();
    for g in [b"scnr", b"sbsp", b"fog ", b"fpch", b"sky "] {
        set.add_group(cc(g), None, None);
    }
    let mut add = |group, name, payload| set.add_tag(cc(group), name, payload).unwrap();
    let scenario = add(b"scnr", SCENARIO, TagPayload::Empty);
    let bsp = add(b"sbsp", SCENARIO, TagPayload::Built(structure()));
    let water = add(b"fog ", SPARE, TagPayload::Built(Block::zeroed(0x60)));
    add(b"fpch", DRIFTS, TagPayload::Built(Block::zeroed(0x50)));
    let skies = [(IN, false), (OUT, true)]
        .map(|(name, foggy)| add(b"sky ", name, TagPayload::Built(sky(foggy))));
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
    let mut palette = Block::zeroed(PALETTE.1 as usize);
    palette.tag_ref(ENTRY_TAG, water);
    let mut root = Block::zeroed(0x3e0);
    let mut listed = Block::zeroed(2 * SKIES.1 as usize);
    listed.tag_ref(0, skies[0]).tag_ref(SKIES.1, skies[1]);
    root.block(DESCRIPTORS, 1, descriptor)
        .block(SKIES.0, 2, listed)
        .block(PALETTE.0, 1, palette);
    set.tag_mut(scenario).unwrap().payload = TagPayload::Built(root);
    set.scenario = scenario;
    set.globals = set.find(cc(b"matg"), "globals\\globals").unwrap();
    (set, bsp)
}

fn mist(height: f32) -> LevelMist {
    LevelMist {
        hidden: false,
        height: height.into(),
        colour: [0.4, 0.6, 0.2].into(),
        thickest: 0.75,
        sight: 9.0.into(),
        amount: 1.0.into(),
        deep: 2.5,
        sheets: None,
        body: Body::default(),
    }
}

fn lays(id: &str, mist: LevelMist) -> Loaded {
    gives(
        id,
        LevelFog {
            mist: Some(mist),
            ..LevelFog::default()
        },
    )
}

fn gives(id: &str, fog: LevelFog) -> Loaded {
    let doc = FogDoc {
        map: "tiny".into(),
        scenario: format!("scnr:{SCENARIO}"),
        fog,
    };
    pkg(
        id,
        &[],
        &[("fog", &file("tiny"), None, "[\"tiny\"]")],
        &[(&file("tiny"), doc.to_toml().unwrap().as_bytes())],
    )
}

/// What a built map has of its mist.
#[derive(Debug, PartialEq)]
struct Lies {
    /// The names of the fogs the scenario lists.
    listed: Vec<String>,
    /// Each fog plane's place in that list, and how high it is.
    planes: Vec<(u16, f32)>,
    /// Each cluster's two bytes.
    clusters: Vec<[u8; 2]>,
}

fn lies(file: &[u8], bsp: TagId) -> Lies {
    let mut map = Map::from_reader(Cursor::new(file)).unwrap();
    let scenario = map
        .tags()
        .iter()
        .find(|t| t.group == cc(b"scnr"))
        .unwrap()
        .clone();
    let from = scenario.location.unwrap().address;
    let bytes = map.read_tag_bytes(scenario.id).unwrap();
    let list = TagView::new(&bytes, from);
    let list = list
        .block(
            list.at(0, 0x3e0).unwrap(),
            PALETTE.0 as usize,
            PALETTE.1 as usize,
        )
        .unwrap();
    let named = list.iter().map(|e| {
        let id = TagId(u32::from_le_bytes(e[8..12].try_into().unwrap()));
        map.tag(id).unwrap().name.clone().unwrap()
    });
    let listed = named.collect();
    let root = map.tag(bsp).unwrap().location.unwrap().address;
    let mut bytes = read_bsp(&mut map, bsp).unwrap();
    // What a build put in the ordinary metadata for it lies past its own.
    let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let (count, at) = (word(&bytes, FOG_PLANES), word(&bytes, FOG_PLANES + 4));
    let from = (at - root) as usize;
    if from + count as usize * PLANE > bytes.len() {
        let space = map.metadata_space().unwrap();
        let offset = space.file_offset + u64::from(at - space.virtual_base);
        let own = map
            .read_file_range(offset, u64::from(count) * PLANE as u64)
            .unwrap();
        bytes.resize(from + own.len(), 0);
        bytes[from..].copy_from_slice(&own);
    }
    let view = TagView::new(&bytes, root);
    let root = view.at(0, CLUSTERS + 8).unwrap();
    let planes = view.block(root, FOG_PLANES, PLANE).unwrap();
    let clusters = view.block(root, CLUSTERS, CLUSTER).unwrap();
    Lies {
        listed,
        planes: planes
            .iter()
            .map(|p| {
                assert_eq!(p[4..12], [0; 8], "it lies level");
                assert_eq!(p[12..16], 1.0f32.to_le_bytes());
                (
                    u16::from_le_bytes([p[0], p[1]]),
                    f32::from_le_bytes(p[16..20].try_into().unwrap()),
                )
            })
            .collect(),
        clusters: clusters
            .iter()
            .map(|c| [c[LIES_IN], c[LIES_IN + 1]])
            .collect(),
    }
}

/// Mist up to 2 on [`structure`]: over the first cluster, through the
/// second, under the third, and the fourth keeps its water.
fn up_to_two() -> Lies {
    Lies {
        listed: vec![SPARE.into(), "invented\\scenarios\\level_mist".into()],
        planes: vec![(0, -8.0), (1, 2.0)],
        clusters: vec![[1, 1], [THROUGH | 1, 1], [NONE, 1], [THROUGH, 0]],
    }
}

#[test]
fn a_mist_lies_in_every_cluster_under_its_height() {
    let (mut set, bsp) = level_set();
    let mine = lays("mine", mist(2.0));
    assert!(check_package(&mine).is_empty());
    let report = build(&mut set, &[mine], &target(), None).unwrap();
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    let fog = set.find(FOG, "invented\\scenarios\\level_mist").unwrap();
    let TagPayload::Built(fog) = &set.tag(fog).unwrap().payload else {
        panic!("it was built")
    };
    let float = |at: usize| f32::from_le_bytes(fog.bytes[at..at + 4].try_into().unwrap());
    assert_eq!(
        [0xc, 0x10, 0x14, 0x24, 0x28, 0x2c].map(float),
        [0.75, 9.0, 2.5, 0.4, 0.6, 0.2]
    );
    assert_eq!(lies(&set.build().unwrap().0, bsp), up_to_two());
}

#[test]
fn a_mist_is_laid_over_a_maps_own_file_and_takes_the_place_of_its_last() {
    let (set, bsp) = level_set();
    let original = set.build().unwrap().0;
    let over = |file: &[u8], height| {
        build_map(file, &[lays("mine", mist(height))], &target())
            .unwrap()
            .0
    };
    let once = over(&original, 2.0);
    assert_eq!(lies(&once, bsp), up_to_two());
    let twice = lies(&over(&once, -6.0), bsp);
    assert_eq!(twice.listed.len(), 2, "{twice:?}");
    assert_eq!(twice.planes, [(0, -8.0), (1, -6.0)]);
    let lie_in: Vec<u8> = twice.clusters.iter().map(|c| c[0]).collect();
    assert_eq!(lie_in, [THROUGH | 1, NONE, NONE, THROUGH]);

    // A document with no mist takes it off, and so does one that is hidden.
    let hidden = LevelMist {
        hidden: true,
        ..mist(2.0)
    };
    for package in [gives("mine", LevelFog::default()), lays("mine", hidden)] {
        let bare = build_map(&once, &[package], &target()).unwrap().0;
        let bare = lies(&bare, bsp).clusters;
        assert_eq!(bare, [[NONE; 2], [NONE; 2], [NONE; 2], [THROUGH, 0]]);
    }
}

#[test]
fn a_mist_with_keys_lies_all_day_as_when_there_is_most_of_it() {
    let dawn = LevelMist {
        height: by_hours(&[(5.0, 2.0), (12.0, 9.0)]),
        amount: by_hours(&[(5.0, 1.0), (12.0, 0.0), (20.0, 0.0)]),
        ..mist(0.0)
    };
    let (mut set, bsp) = level_set();
    build(&mut set, &[lays("mine", dawn)], &target(), None).unwrap();
    assert_eq!(lies(&set.build().unwrap().0, bsp), up_to_two());
}

#[test]
fn a_map_s_file_takes_a_document_by_itself() {
    let (set, bsp) = level_set();
    let original = set.build().unwrap().0;
    let doc = |fog: LevelFog| FogDoc {
        map: "tiny".into(),
        scenario: format!("scnr:{SCENARIO}"),
        fog,
    };
    let none = doc(LevelFog::default());
    assert!(lay_fog(&original, &none).unwrap().is_none());
    let lain = doc(LevelFog {
        mist: Some(mist(2.0)),
        ..LevelFog::default()
    });
    let built = lay_fog(&original, &lain).unwrap().unwrap();
    assert_eq!(lies(&built.bytes, bsp), up_to_two());
    let off = lay_fog(&built.bytes, &none).unwrap().unwrap();
    assert_eq!(lies(&off.bytes, bsp).clusters[0], [NONE; 2]);
    assert!(lay_fog(&off.bytes, &none).unwrap().is_none());
}

/// A map has one such tag, so clouds are not laid over clouds.
#[test]
fn a_map_s_own_clouds_with_depth_are_laid_once() {
    let original = level_set().0.build().unwrap().0;
    let text = "fields:\n  coverage: 0.6\n  sun_tint: [1.0, 0.5, 0.27]\n";
    let built = lay_clouds(&original, "tiny", text).unwrap();
    let there = |file: &[u8]| {
        let map = Map::from_reader(Cursor::new(file.to_vec())).unwrap();
        map.tags().iter().any(|t| t.group == cc(b"clds") && t.name.as_deref() == Some("sky\\clouds"))
    };
    assert!(!there(&original) && there(&built.bytes));
    assert!(lay_clouds(&built.bytes, "tiny", text).is_err());
    assert!(lay_clouds(&original, "tiny", "fields:\n  soup: 1.0\n").is_err());
}

#[test]
fn a_mist_under_the_level_is_said_and_one_that_cannot_be_built_is_refused() {
    let (mut set, _) = level_set();
    let report = build(&mut set, &[lays("mine", mist(-20.0))], &target(), None).unwrap();
    assert!(
        report.skipped[0].contains("lower than all of"),
        "{:?}",
        report.skipped
    );

    let refused = |packages: &[Loaded], why: &str| {
        let e = build(&mut level_set().0, packages, &target(), None).unwrap_err();
        assert!(e.why.contains(why), "{e}");
    };
    let two = [lays("mine", mist(1.0)), lays("theirs", mist(2.0))];
    refused(&two, "a map takes one fog document");
    let like = |like: &str| LevelMist {
        sheets: Some(DriftSheets {
            like: like.into(),
            amount: 0.5,
            far: 20.0,
            speed: 0.25,
        }),
        ..mist(1.0)
    };
    refused(
        &[lays("mine", like("fpch:invented\\lost"))],
        "which the map does not have",
    );
}

#[test]
fn the_air_goes_in_the_skies_that_have_a_fog() {
    let near = AirFog {
        colour: [0.4, 0.3, 0.2],
        starts: 12.0,
        full: 190.0,
        thickest: 0.75,
    };
    let (mut set, _) = level_set();
    let air = LevelAir {
        near: Some(near),
        beyond: None,
        shafts: false,
        takes: 1.0,
    };
    build(
        &mut set,
        &[gives(
            "mine",
            LevelFog {
                air: Some(air),
                ..LevelFog::default()
            },
        )],
        &target(),
        None,
    )
    .unwrap();
    let fogs = |name: &str| {
        let id = set.find(FourCC(*b"sky "), name).unwrap();
        let TagPayload::Built(sky) = &set.tag(id).unwrap().payload else {
            panic!("it was built")
        };
        SKY_FOGS.map(|at| {
            let rows = elements(sky, at, SKY_FOG as u32).unwrap();
            let row = rows.first().map(|(bytes, _)| bytes.clone())?;
            Some(
                row.chunks_exact(4)
                    .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                    .collect::<Vec<_>>(),
            )
        })
    };
    assert_eq!(
        fogs(OUT),
        [Some(vec![0.4, 0.3, 0.2, 0.75, 12.0, 190.0]), None],
        "the one it had is gone"
    );
    assert_eq!(fogs(IN), [None, None]);
}

#[test]
fn drifting_sheets_have_a_wind_of_their_own() {
    let (mut set, _) = level_set();
    let mut mist = mist(1.0);
    let like = format!("fpch:{DRIFTS}");
    mist.sheets = Some(DriftSheets {
        like,
        amount: 0.5,
        far: 20.0,
        speed: 0.25,
    });
    build(&mut set, &[lays("mine", mist)], &target(), None).unwrap();
    let wind = |name: &str| {
        let id = set.find(DRIFT, name).unwrap();
        let TagPayload::Built(tag) = &set.tag(id).unwrap().payload else {
            panic!("it was built")
        };
        f32::from_le_bytes(tag.bytes[WIND..WIND + 4].try_into().unwrap())
    };
    assert_eq!(
        (wind(DRIFTS), wind("invented\\scenarios\\level_mist")),
        (0.0, 0.25)
    );
}
