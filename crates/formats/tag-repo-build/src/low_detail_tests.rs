//! The build's low-detail region (docs/formats/tags/low-detail-region.md):
//! pictures cut out of each copy's own map region,
//! laid into the build's, offsets rewritten; a picture no region holds is
//! a named error; a retail rebuild with its own region keeps its bytes.
use crate::build::{BuildOptions, LOW_DETAIL_ALIGN, to_tag_set};
use std::collections::HashMap;
use tags::repo::*;
use map::build::{FixupKind, TagPayload, TagSet};
use map::{CacheType, FourCC};

fn g(s: &[u8; 4]) -> FourCC {
    FourCC(*s)
}

fn one_node(key: TagKey) -> LooseTag {
    LooseTag {
        key,
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![Node {
                bytes: vec![0; 4],
                count: 1,
                size: 4,
                align: 4,
                fields: Vec::new(),
            }],
            raws: Vec::new(),
            losses: Vec::new(),
        }),
    }
}

/// A bitmap whose images index pictures at `(offset, size)` of a region.
fn bitmap(path: &str, pictures: &[(u32, u32)]) -> LooseTag {
    let mut root = vec![0u8; 0x4c];
    root[0x44..0x48].copy_from_slice(&(pictures.len() as u32).to_le_bytes());
    let mut images = vec![0u8; 0x74 * pictures.len()];
    for (i, &(offset, size)) in pictures.iter().enumerate() {
        let e = &mut images[i * 0x74..(i + 1) * 0x74];
        e[0..4].copy_from_slice(b"mtib");
        e[0x60..0x64].copy_from_slice(&offset.to_le_bytes());
        e[0x64..0x68].copy_from_slice(&size.to_le_bytes());
    }
    LooseTag {
        key: TagKey::new(g(b"bitm"), path),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![
                Node {
                    bytes: root,
                    count: 1,
                    size: 0x4c,
                    align: 4,
                    fields: vec![(0x44, Value::Block(1))],
                },
                Node {
                    bytes: images,
                    count: pictures.len() as u32,
                    size: 0x74,
                    align: 4,
                    fields: Vec::new(),
                },
            ],
            raws: Vec::new(),
            losses: Vec::new(),
        }),
    }
}

/// A region of `len` bytes, each byte its offset's low bits plus `salt`.
fn region(len: usize, salt: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(3).wrapping_add(salt))
        .collect()
}

/// Tags with the region each copy came from.
struct Regions {
    tags: Vec<LooseTag>,
    regions: HashMap<TagKey, LowDetail>,
}

impl TagSource for Regions {
    fn keys(&self) -> Vec<TagKey> {
        self.tags.iter().map(|t| t.key.clone()).collect()
    }
    fn read(&mut self, key: &TagKey) -> Result<Option<LooseTag>> {
        Ok(self.tags.iter().find(|t| &t.key == key).cloned())
    }
    fn raw(&mut self, _: &RawRes) -> Result<Vec<u8>> {
        Err(Error::Invalid("no raw".into()))
    }
    fn groups(&self) -> Vec<map::TagGroup> {
        Vec::new()
    }
    fn low_detail_region(&mut self, key: &TagKey) -> Result<Option<LowDetail>> {
        Ok(self.regions.get(key).cloned())
    }
}

fn source(bitmaps: Vec<(LooseTag, Option<&LowDetail>)>) -> Regions {
    let mut tags = vec![
        one_node(TagKey::new(g(b"matg"), "globals\\globals")),
        one_node(TagKey::new(g(b"scnr"), "levels\\test\\test")),
    ];
    let mut regions = HashMap::new();
    for (t, r) in bitmaps {
        if let Some(r) = r {
            regions.insert(t.key.clone(), r.clone());
        }
        tags.push(t);
    }
    Regions { tags, regions }
}

fn options(low_detail: Option<Vec<u8>>) -> BuildOptions {
    BuildOptions {
        cache_type: CacheType::Multiplayer,
        name: "test".into(),
        scenario: TagKey::new(g(b"scnr"), "levels\\test\\test"),
        globals: TagKey::new(g(b"matg"), "globals\\globals"),
        strings: Vec::new(),
        header_template: None,
        low_detail,
        index_word_14: 0,
    }
}

fn build(src: &mut Regions, opts: &BuildOptions) -> Result<(TagSet, crate::build::BuildReport)> {
    let tags = src.tags.clone();
    to_tag_set(src, &tags, opts)
}

/// Each image's (offset, size) as the set holds it.
fn pictures(set: &TagSet, path: &str) -> Vec<(u32, u32)> {
    let id = set.find(g(b"bitm"), path).expect("in the set");
    let Some(TagPayload::Built(root)) = set.tag(id).map(|t| &t.payload) else {
        panic!("{path} is not built");
    };
    let images = root
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Block { child, .. } if f.offset == 0x44 => Some(child),
            _ => None,
        })
        .expect("an images block");
    let word = |o: usize| u32::from_le_bytes(images.bytes[o..o + 4].try_into().unwrap());
    (0..images.bytes.len() / 0x74)
        .map(|i| (word(i * 0x74 + 0x60), word(i * 0x74 + 0x64)))
        .collect()
}

fn region_of(set: &TagSet) -> &[u8] {
    &set.raw[set.low_detail.expect("a region").0].bytes
}

/// Two maps' copies, no region of the build's own: the pictures are cut
/// out of each map's region and laid into a new one, each content once.
#[test]
fn pictures_of_two_maps_make_the_build_region() {
    let a = LowDetail::new(region(0x400, 1));
    let b = LowDetail::new(region(0x300, 2));
    let mut src = source(vec![
        (bitmap("x\\a", &[(0x100, 0x80), (0x200, 0x100)]), Some(&a)),
        (bitmap("x\\b", &[(0x80, 0x80)]), Some(&b)),
        // The same picture as x\a's first, from the same region.
        (bitmap("x\\c", &[(0x100, 0x80)]), Some(&a)),
        // No picture: needs no region.
        (bitmap("x\\d", &[(0, 0)]), None),
    ]);
    let (set, report) = build(&mut src, &options(None)).unwrap();
    let built = region_of(&set).to_vec();
    assert_eq!(report.low_detail_moved, (3, 0x200));
    let want: [(&str, Vec<(u32, u32)>, Vec<&[u8]>); 3] = [
        (
            "x\\a",
            pictures(&set, "x\\a"),
            vec![&a.bytes[0x100..0x180], &a.bytes[0x200..0x300]],
        ),
        ("x\\b", pictures(&set, "x\\b"), vec![&b.bytes[0x80..0x100]]),
        ("x\\c", pictures(&set, "x\\c"), vec![&a.bytes[0x100..0x180]]),
    ];
    for (path, placed, bytes) in want {
        for ((offset, size), picture) in placed.iter().zip(bytes) {
            assert_eq!(*offset as usize % LOW_DETAIL_ALIGN, 0, "{path}");
            assert_eq!(
                &built[*offset as usize..(*offset + *size) as usize],
                picture,
                "{path}"
            );
        }
    }
    assert_eq!(pictures(&set, "x\\a")[0], pictures(&set, "x\\c")[0]);
    assert_eq!(pictures(&set, "x\\d"), [(0, 0)]);
    assert_eq!(built.len(), 0x200);
}

/// A retail rebuild with its own region: every copy's region is that
/// region, so the offsets and the region stay and the map's bytes are the
/// ones a build that only passes the region makes.
#[test]
fn a_retail_rebuild_with_its_own_region_keeps_its_bytes() {
    let own = region(0x400, 7);
    let r = LowDetail::new(own.clone());
    let tags = [
        bitmap("x\\a", &[(0x100, 0x80), (0x200, 0x100)]),
        bitmap("x\\b", &[(0x380, 0x80)]),
    ];
    let mut with = source(tags.iter().map(|t| (t.clone(), Some(&r))).collect());
    let mut without = source(tags.iter().map(|t| (t.clone(), None)).collect());
    let (set, report) = build(&mut with, &options(Some(own.clone()))).unwrap();
    let (plain, _) = build(&mut without, &options(Some(own.clone()))).unwrap();
    assert_eq!(report.low_detail_moved, (0, 0));
    assert_eq!(region_of(&set), own.as_slice());
    assert_eq!(pictures(&set, "x\\a"), [(0x100, 0x80), (0x200, 0x100)]);
    assert_eq!(set.build().unwrap().0, plain.build().unwrap().0);
}

/// Another map's copy in a build that starts from a region: its picture
/// is laid after the base, which keeps its bytes.
#[test]
fn another_maps_picture_goes_after_the_base() {
    let own = region(0x210, 3);
    let base = LowDetail::new(own.clone());
    let other = LowDetail::new(region(0x200, 9));
    let mut src = source(vec![
        (bitmap("x\\own", &[(0x80, 0x80)]), Some(&base)),
        (bitmap("x\\other", &[(0x100, 0x80)]), Some(&other)),
    ]);
    let (set, _) = build(&mut src, &options(Some(own.clone()))).unwrap();
    let built = region_of(&set);
    assert_eq!(&built[..own.len()], own.as_slice());
    assert_eq!(pictures(&set, "x\\own"), [(0x80, 0x80)]);
    assert_eq!(pictures(&set, "x\\other"), [(0x280, 0x80)]);
    assert_eq!(&built[0x280..0x300], &other.bytes[0x100..0x180]);
}

/// A closure added from another map to a set with its own region (a
/// starter's import): the donor's picture is laid after the set's region
/// and repointed; a copy from the set's own region keeps its offset. Onto
/// a set with no region the donor's offsets stay as they were.
#[test]
fn an_added_closure_lays_another_maps_picture_into_the_sets_region() {
    let own = region(0x210, 3);
    let base = LowDetail::new(own.clone());
    let donor = LowDetail::new(region(0x400, 9));
    let mut first = source(Vec::new());
    let (mut set, _) = build(&mut first, &options(Some(own.clone()))).unwrap();
    let mut src = source(vec![
        (bitmap("x\\own", &[(0x80, 0x80)]), Some(&base)),
        (bitmap("x\\moss", &[(0x300, 0x80)]), Some(&donor)),
    ]);
    let roots = [TagKey::new(g(b"bitm"), "x\\own"), TagKey::new(g(b"bitm"), "x\\moss")];
    crate::build::add_closure(&mut set, &mut src, &roots, None).unwrap();
    let built = region_of(&set);
    assert_eq!(&built[..own.len()], own.as_slice());
    assert_eq!(pictures(&set, "x\\own"), [(0x80, 0x80)]);
    assert_eq!(pictures(&set, "x\\moss"), [(0x280, 0x80)]);
    assert_eq!(&built[0x280..0x300], &donor.bytes[0x300..0x380]);
    // No region of the set's own: pinned, as extracted.
    let (mut bare, _) = build(&mut source(Vec::new()), &options(None)).unwrap();
    let mut src = source(vec![(bitmap("x\\moss", &[(0x300, 0x80)]), Some(&donor))]);
    crate::build::add_closure(&mut bare, &mut src, &roots[1..], None).unwrap();
    assert_eq!(pictures(&bare, "x\\moss"), [(0x300, 0x80)]);
    assert!(bare.low_detail.is_none());
}

/// A picture with no region to come from fails, naming the tag.
#[test]
fn a_picture_no_region_holds_is_a_named_error() {
    let mut src = source(vec![(bitmap("x\\attenuation", &[(0x80, 0x80)]), None)]);
    let e = build(&mut src, &options(None)).unwrap_err().to_string();
    assert!(e.contains("x\\attenuation"), "{e}");
    assert!(e.contains("no region holds it"), "{e}");
}

/// A picture past the end of its map's region fails, naming the tag.
#[test]
fn a_picture_outside_its_region_is_a_named_error() {
    let r = LowDetail::new(region(0x100, 1));
    let mut src = source(vec![(bitmap("x\\far", &[(0x100, 0x80)]), Some(&r))]);
    let e = build(&mut src, &options(None)).unwrap_err().to_string();
    assert!(
        e.contains("x\\far") && e.contains("outside its map's region"),
        "{e}"
    );
}

struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A repository names, for each copy of a bitmap, the region of the map
/// that lists it: the map it was opened for, else the first map in
/// extraction order that lists that copy.
#[test]
fn a_repository_names_the_region_of_the_map_that_lists_the_copy() {
    let dir = Dir(std::env::temp_dir().join(format!("h2-low-detail-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    let mut repo = TagRepo::create(&dir.0).unwrap();
    let main = bitmap("x\\a", &[(0x80, 0x80)]);
    let other = bitmap("x\\a", &[(0x100, 0x80)]);
    assert_eq!(repo.put(&main).unwrap(), store::Stored::New);
    let store::Stored::Variant(v) = repo.put(&other).unwrap() else {
        panic!("not a variant");
    };
    let region_of = |repo: &mut TagRepo, salt| {
        let bytes = region(0x200, salt);
        (repo.put_raw(&bytes).unwrap(), bytes)
    };
    let (shared, shared_bytes) = region_of(&mut repo, 1);
    let (alpha, alpha_bytes) = region_of(&mut repo, 2);
    let (beta, beta_bytes) = region_of(&mut repo, 3);
    for (map, region, variant) in [
        ("zeta", &alpha, None),
        ("shared", &shared, None),
        ("alpha", &alpha, Some(v.clone())),
        ("beta", &beta, Some(v.clone())),
    ] {
        let m = store::Manifest {
            map: map.into(),
            low_detail: Some(region.clone()),
            tags: vec![(main.key.clone(), variant)],
            ..Default::default()
        };
        repo.put_manifest(&m, &[0; 0x800]).unwrap();
    }
    // Main file: the shared cache comes first in extraction order.
    let got = repo.low_detail_region(&main.key).unwrap().unwrap();
    assert_eq!(*got.bytes, shared_bytes);
    // The variant: alpha before beta.
    let got = repo.low_detail_of(&main.key, Some(&v)).unwrap().unwrap();
    assert_eq!(*got.bytes, alpha_bytes);
    // Opened for beta: beta's own region.
    let mut b = TagRepo::for_map(&dir.0, "beta").unwrap();
    assert_eq!(
        *b.low_detail_region(&main.key).unwrap().unwrap().bytes,
        beta_bytes
    );
    // A copy no manifest lists.
    assert!(
        repo.low_detail_of(&main.key, Some("000000000000"))
            .unwrap()
            .is_none()
    );
}
