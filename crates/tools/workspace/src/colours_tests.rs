//! The `colours` item on an invented map: a picture of two images, one of
//! them with a small copy for far away, and one whose pixels are in a file
//! the levels share.
use std::collections::BTreeSet;
use std::io::Cursor;
use std::path::Path;

use content_hash::Sha256;
use map::Map;
use map::build::{RawId, TagPayload, TagSet};
use tags::PixelFormat;
use tags::geometry::TagView;
use tags::repo::store::Manifest;
use tags::repo::{Body, LooseTag, Node, Origin, RawRes, TagRepo, Tree, sha256};

use super::*;
use crate::assets::{Assets, OfMap, SharedPlace};
use crate::far_copies::RECORD as FAR;
use crate::bitmap_images::tests::retail;
use crate::tests::{base, cc, pkg, target};
use crate::{Loaded, build, build_map_settled, check_package};

const WALL: &str = "invented\\walls\\stone";

fn night() -> Recolour {
    Recolour {
        hue: -30.0,
        light: -0.5,
        contrast: 0.2,
        tint: Some(Tint { colour: [0.1, 0.5, 0.6], how_far: 0.4, keep_brightness: true }),
        gradient: Some(Ramp { stops: vec![(0.0, [0.0, 0.01, 0.02]), (1.0, [0.7, 0.9, 1.0])], how_far: 0.25 }),
        ..Recolour::default()
    }
}

fn doc(how: Recolour) -> ColoursDoc {
    ColoursDoc {
        map: "tiny".into(),
        pictures: [(format!("bitm:{WALL}"), how)].into(),
    }
}

fn package(doc: &ColoursDoc) -> Loaded {
    let name = file("tiny");
    let text = doc.to_toml().unwrap();
    pkg("mine", &[], &[("colours", &name, None, "[\"tiny\"]")], &[(&name, text.as_bytes())])
}

fn images(set: &mut TagSet) -> &mut map::build::Block {
    let id = set.find(cc(b"bitm"), WALL).unwrap();
    let TagPayload::Built(root) = &mut set.tag_mut(id).unwrap().payload else {
        panic!("not built");
    };
    let found = root.fixups.iter_mut().find_map(|f| match &mut f.kind {
        FixupKind::Block { child, .. } if f.offset == IMAGES => Some(child),
        _ => None,
    });
    found.expect("an images block")
}

/// The raw each image's first size names.
fn raws(set: &mut TagSet) -> Vec<RawRef> {
    let images = images(set);
    let at = |n: usize| (n * IMAGE_LEN + LOD_POINTERS) as u32;
    (0..images.bytes.len() / IMAGE_LEN)
        .map(|n| {
            let found = images.fixups.iter().find_map(|f| match f.kind {
                FixupKind::Raw(r) if f.offset == at(n) => Some(r),
                _ => None,
            });
            found.expect("pixels")
        })
        .collect()
}

fn turned(mut bytes: Vec<u8>) -> Vec<u8> {
    stored_colours::recolour(PixelFormat::Argb8888, &mut bytes, &night()).unwrap();
    bytes
}

#[test]
fn a_document_reads_back_and_leaves_out_what_changes_nothing() {
    let mut d = doc(night());
    d.pictures.insert("bitm:invented\\walls\\plain".into(), Recolour::default());
    let text = d.to_toml().unwrap();
    assert!(!text.contains("plain") && !text.contains("richness"), "{text}");
    assert_eq!(ColoursDoc::parse(&text).unwrap(), doc(night()));

    let of = |s: &str| ColoursDoc::parse(s).unwrap_err();
    let head = "version = 1\nmap = \"tiny\"\n";
    let twice = "[[picture]]\ntag = 'bitm:a'\nhue = 1\n";
    assert!(of(&format!("{head}{twice}{twice}")).contains("twice"));
    assert!(of(&format!("{head}[[picture]]\ntag = 'shad:a'\n")).contains("not a picture"));
    assert!(of(&format!("{head}[[picture]]\ntag = 'bitm:a'\nlight = 9\n")).contains("the light is 9"));
    assert!(of("version = 9\nmap = \"tiny\"\n").contains("version 9"));
}

#[test]
fn every_image_is_recoloured_where_it_is_and_the_first_pixels_stay() {
    let mut set = base();
    retail(&mut set, WALL, &[(8, 8), (4, 4)]);
    let was = raws(&mut set);
    let records = images(&mut set).bytes.clone();
    let of = |set: &TagSet, r: RawRef| match r {
        RawRef::Local(id) => set.raw[id.0].bytes.clone(),
        other => panic!("{other:?}"),
    };
    let first: Vec<_> = was.iter().map(|r| of(&set, *r)).collect();
    let mine = package(&doc(night()));
    assert!(check_package(&mine).is_empty());
    let report = build(&mut set, &[mine], &target(), None).unwrap();
    assert_eq!(report.changed.len(), 1);
    assert_eq!(images(&mut set).bytes, records, "its size, format and flags are its own");
    let now = raws(&mut set);
    for ((was, now), first) in was.iter().zip(&now).zip(first) {
        assert_ne!(was, now);
        assert_eq!(of(&set, *was), first);
        assert_eq!(of(&set, *now), turned(first));
    }
}

#[test]
fn a_small_copy_for_far_away_is_a_new_one() {
    let mut set = base();
    retail(&mut set, WALL, &[(8, 8)]);
    let region: Vec<u8> = (0..0x90u32).map(|i| (i * 5) as u8).collect();
    let id = set.add_raw(region.clone(), 0x200);
    set.low_detail = Some(id);
    let far = [0x40u32.to_le_bytes(), 0x20u32.to_le_bytes()].concat();
    let place = FAR.start..FAR.start + 8;
    images(&mut set).bytes[place.clone()].copy_from_slice(&far);
    build(&mut set, &[package(&doc(night()))], &target(), None).unwrap();
    assert_eq!(set.low_detail, Some(id));
    let bytes = &set.raw[id.0].bytes;
    assert_eq!(bytes[..0x90], region, "another picture may have the copy too");
    assert_eq!(bytes[0x100..], turned(region[0x40..0x60].to_vec()));
    let record = &images(&mut set).bytes;
    assert_eq!(record[place], [0x100u32.to_le_bytes(), 0x20u32.to_le_bytes()].concat());
}

struct Files(Vec<u8>);

impl Assets for Files {
    fn hash(&mut self, _: &TagKey) -> Result<Option<Sha256>, String> {
        Ok(None)
    }
    fn hash_of(&mut self, _: &LooseTag) -> Result<Sha256, String> {
        Err("none".into())
    }
    fn shared(&mut self, key: &TagKey, map: &str, place: SharedPlace) -> Result<Vec<u8>, String> {
        assert_eq!((key.path.as_str(), map), (WALL, "tiny"));
        assert_eq!(place, (ResourceFile::Shared, 0x4000, self.0.len() as u32));
        Ok(self.0.clone())
    }
}

/// The pixels a built map names for its picture's first size.
fn built(file: &[u8]) -> Vec<u8> {
    let mut map = Map::from_reader(Cursor::new(file)).unwrap();
    let tag = map.tags().iter().find(|t| t.group == cc(b"bitm")).unwrap().clone();
    let from = tag.location.unwrap().address;
    let bytes = map.read_tag_bytes(tag.id).unwrap();
    let view = TagView::new(&bytes, from);
    let list = view.block(view.at(0, 0x4c).unwrap(), IMAGES as usize, IMAGE_LEN).unwrap();
    let word = |at: usize| u32::from_le_bytes(list[0][at..at + 4].try_into().unwrap());
    let (at, len) = (word(LOD_POINTERS), word(0x34) as usize);
    assert_eq!(at >> 30, 0, "the pixels are in the map's own file");
    file[at as usize..at as usize + len].to_vec()
}

#[test]
fn pixels_the_levels_share_become_the_maps_own() {
    let mut set = base();
    retail(&mut set, WALL, &[(8, 8)]);
    let RawRef::Local(RawId(raw)) = raws(&mut set)[0] else {
        panic!("not the map's own");
    };
    let pixels = set.raw[raw].bytes.clone();
    let own = set.build().unwrap().0;
    for f in &mut images(&mut set).fixups {
        if let FixupKind::Raw(r @ RawRef::Local(_)) = &mut f.kind {
            *r = RawRef::External { file: ResourceFile::Shared, offset: 0x4000 };
        }
    }
    let shared = set.build().unwrap().0;
    let mine = [package(&doc(night()))];
    let build = |bytes: &[u8], assets: &mut dyn Assets| {
        build_map_settled(bytes, &mine, &target(), &BTreeSet::new(), Some(assets)).unwrap()
    };
    let mut files = Files(pixels.clone());
    let done = build(&shared, &mut files);
    assert!(done.report.refused.is_empty(), "{:?}", done.report.refused);
    assert_eq!(built(&done.bytes), turned(pixels.clone()));
    assert_eq!(built(&build(&own, &mut files).bytes), turned(pixels), "as from the map's own file");

    // With nothing to read them from, the package is off and says why.
    let done = build(&shared, &mut OfMap::of_map(&shared));
    let why = &done.report.refused[0].why;
    assert!(why.contains("tag tree") && why.contains("stone"), "{why}");
}

#[test]
fn the_tag_tree_has_the_pixels_the_levels_share() {
    let root = std::env::temp_dir().join(format!("workspace-colours-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let key = TagKey::new(cc(b"bitm"), WALL);
    let pixels = vec![7u8; 60];
    let raw = |offset| RawRes {
        origin: Origin::External { file: ResourceFile::Shared, offset },
        len: 60,
        hash: sha256(&pixels),
    };
    let tag = LooseTag {
        key: key.clone(),
        body: Body::Tree(Tree {
            nodes: vec![Node { bytes: vec![0; 4], count: 1, size: 4, align: 4, fields: Vec::new() }],
            raws: vec![raw(0x4000)],
            ..Tree::default()
        }),
    };
    let mut repo = TagRepo::create(&root).unwrap();
    repo.put_raw(&pixels).unwrap();
    repo.put(&tag).unwrap();
    let manifest = Manifest {
        map: "tiny".into(),
        name: "tiny".into(),
        tags: vec![(key.clone(), None)],
        ..Default::default()
    };
    repo.put_manifest(&manifest, b"header").unwrap();
    let bytes = base().build().unwrap().0;
    let ask = |tree: Option<&Path>, offset| {
        let mut assets = OfMap::of_map(&bytes).with_tree(tree);
        assets.shared(&key, "tiny", (ResourceFile::Shared, offset, 64))
    };
    let mut padded = pixels.clone();
    padded.resize(64, 0);
    assert_eq!(ask(Some(&root), 0x4000), Ok(padded));
    assert!(ask(Some(&root), 0x8000).unwrap_err().contains("other pixels"));
    assert!(ask(None, 0x4000).unwrap_err().contains("tag tree"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_picture_that_is_not_there_or_has_no_colours_is_named() {
    let err = build(&mut base(), &[package(&doc(night()))], &target(), None).unwrap_err();
    assert!(err.why.contains("which the map does not have"), "{err}");
    let mut set = base();
    retail(&mut set, WALL, &[(8, 8)]);
    // Greys alone.
    images(&mut set).bytes[0xc..0xe].copy_from_slice(&1u16.to_le_bytes());
    let err = build(&mut set, &[package(&doc(night()))], &target(), None).unwrap_err();
    assert!(err.why.contains("greys"), "{err}");
}
