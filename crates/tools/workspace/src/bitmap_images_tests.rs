//! The `bitmap-images` builder on an invented map: a bitmap of two retail
//! images, art appended to it, and what happens when the art is missing.
use std::collections::BTreeMap;

use content::Sha256;
use content::package::{Kind, Lock, Manifest, Package};
use map::build::{Fixup, FixupKind, RawId, RawRef, TagPayload, TagSet};
use map::TagId;
use tags::rgba_bitmap::{argb8888_linear, install};

use super::*;
use crate::bitmap::template;
use crate::build::{Loaded, build};
use crate::fit::{Alpha, fit};
use crate::load::check_package;
use crate::tests::{base, target};

const PIC: &str = "invented\\ui\\pics";
const RECORD: usize = 0x74;

pub(crate) fn png_bytes(w: u32, h: u32, seed: u8) -> Vec<u8> {
    let rgba = pixels(w, h, seed);
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut writer = e.write_header().unwrap();
        writer.write_image_data(&rgba).unwrap();
        writer.finish().unwrap();
    }
    out
}

fn pixels(w: u32, h: u32, seed: u8) -> Vec<u8> {
    (0..w * h * 4)
        .map(|i| (i as u8).wrapping_mul(7).wrapping_add(seed))
        .collect()
}

/// A bitmap of `sizes.len()` images (ARGB8888, linear), each with its own
/// pixels as a raw resource and its runtime id, as a retail one has them.
pub(crate) fn retail(set: &mut TagSet, name: &str, sizes: &[(u16, u16)]) -> TagId {
    let (w0, h0) = sizes[0];
    let id = install(
        set,
        &template(),
        name,
        w0,
        h0,
        &vec![40u8; w0 as usize * h0 as usize * 4],
    )
    .unwrap();
    for &(w, h) in &sizes[1..] {
        let lod = argb8888_linear(w, h, &vec![40u8; w as usize * h as usize * 4]).unwrap();
        let size = (lod.len() as u32).to_le_bytes();
        let raw = set.add_raw(lod, tags::rebuild::BITMAP_RAW_ALIGN);
        let TagPayload::Built(root) = &mut set.tag_mut(id).unwrap().payload else {
            panic!("not built");
        };
        let fix = root.fixups.iter_mut().find(|f| f.offset == 0x44).unwrap();
        let FixupKind::Block { count, child } = &mut fix.kind else {
            panic!("not a block");
        };
        let mut record = child.bytes[..RECORD].to_vec();
        record[4..6].copy_from_slice(&w.to_le_bytes());
        record[6..8].copy_from_slice(&h.to_le_bytes());
        record[0x34..0x38].copy_from_slice(&size);
        let at = child.bytes.len() as u32;
        child.bytes.extend_from_slice(&record);
        let ids: Vec<Fixup> = child
            .fixups
            .iter()
            .filter(|f| f.offset < RECORD as u32 && matches!(f.kind, FixupKind::TagId(_)))
            .cloned()
            .collect();
        for f in ids {
            child.fixups.push(Fixup {
                offset: f.offset + at,
                kind: f.kind,
            });
        }
        child.fixups.push(Fixup {
            offset: at + 0x1c,
            kind: FixupKind::Raw(RawRef::Local(raw)),
        });
        *count += 1;
    }
    id
}

/// The images block of bitmap `id`: its count and its records' block.
fn images(set: &TagSet, id: TagId) -> (u32, map::build::Block) {
    let TagPayload::Built(root) = &set.tag(id).unwrap().payload else {
        panic!("not built");
    };
    root.fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Block { count, child } if f.offset == 0x44 => Some((*count, child.clone())),
            _ => None,
        })
        .expect("an images block")
}

/// A package of one `bitmap-images` item over `PIC`, with `files` in it.
fn package(ids: &[&str], like: Option<u32>, files: &[(&str, Vec<u8>)]) -> Loaded {
    let list: Vec<String> = ids.iter().map(|i| format!("\"art/{i}.png\"")).collect();
    let mut text = format!(
        "[package]\nformat = 1\nid = \"art\"\nname = \"art\"\n\n[[item]]\nkind = \"bitmap-images\"\ntag = '{PIC}'\ninputs = [{}]\n",
        list.join(", ")
    );
    if let Some(like) = like {
        text += &format!("like = {like}\n");
    }
    let manifest = Manifest::from_toml(&text).unwrap();
    let files: BTreeMap<String, Vec<u8>> = files
        .iter()
        .map(|(n, b)| ((*n).to_owned(), b.clone()))
        .collect();
    let lock = Lock::new(
        files
            .iter()
            .map(|(n, b)| (n.clone(), Sha256::of(b)))
            .collect(),
    );
    Loaded {
        package: Package::new(manifest, lock).unwrap(),
        files,
    }
}

fn art(id: &str, w: u32, h: u32, seed: u8) -> (String, Vec<u8>) {
    (format!("art/{id}.png"), png_bytes(w, h, seed))
}

fn with_art(entries: &[(String, Vec<u8>)]) -> Vec<(&str, Vec<u8>)> {
    entries.iter().map(|(n, b)| (n.as_str(), b.clone())).collect()
}

/// The bytes the build must write for a picture in an `w` by `h` ARGB8888
/// slot: Studio's fit, then the format's encoder.
fn expected(png: &[u8], w: u16, h: u16) -> Vec<u8> {
    let pic = decode(png).unwrap();
    let fitted = fit(
        &pic.rgba,
        u32::from(pic.width),
        u32::from(pic.height),
        u32::from(w),
        u32::from(h),
        Some(tags::PixelFormat::Argb8888),
        Alpha::Auto,
    )
    .unwrap();
    argb8888_linear(w, h, &fitted.rgba).unwrap()
}

fn set_with_retail(sizes: &[(u16, u16)]) -> (TagSet, TagId) {
    let mut set = base();
    let id = retail(&mut set, PIC, sizes);
    (set, id)
}

#[test]
fn images_append_after_the_retail_ones_in_list_order() {
    let (mut set, id) = set_with_retail(&[(8, 8), (8, 8)]);
    let raws = set.raw.len();
    let list = [
        art("a", 8, 8, 10),
        art("b", 8, 8, 90),
        art("c", 8, 8, 200),
    ];
    let p = package(&["a", "b", "c"], None, &with_art(&list));
    assert!(check_package(&p).is_empty());
    let report = build(&mut set, &[p], &target(), None).unwrap();

    // Retail count (2) plus the position in the list.
    let added: Vec<(&str, u32)> = report
        .images
        .iter()
        .map(|i| (i.id.as_str(), i.index))
        .collect();
    assert_eq!(added, [("a", 2), ("b", 3), ("c", 4)]);
    assert!(report.images.iter().all(|i| i.bitmap == PIC));
    assert!(report.skipped.is_empty());

    let (count, child) = images(&set, id);
    assert_eq!((count, child.bytes.len()), (5, 5 * RECORD));
    assert_eq!(set.raw.len(), raws + 3);
    for (n, (_, png)) in list.iter().enumerate() {
        assert_eq!(set.raw[raws + n].bytes, expected(png, 8, 8), "image {}", 2 + n);
        let at = ((2 + n) * RECORD + 0x1c) as u32;
        assert!(
            child
                .fixups
                .iter()
                .any(|f| f.offset == at && f.kind == FixupKind::Raw(RawRef::Local(RawId(raws + n)))),
            "image {} points at its pixels",
            2 + n
        );
        // The size of the LOD, and the image's own runtime id.
        let size = u32::from_le_bytes(child.bytes[(2 + n) * RECORD + 0x34..][..4].try_into().unwrap());
        assert_eq!(size as usize, set.raw[raws + n].bytes.len());
    }
    let runtime_ids = child
        .fixups
        .iter()
        .filter(|f| matches!(f.kind, FixupKind::TagId(t) if t == id))
        .count();
    assert_eq!(runtime_ids, 5);
}

#[test]
fn an_image_has_the_format_and_size_of_the_like_image() {
    let (mut set, id) = set_with_retail(&[(8, 8), (4, 2)]);
    let raws = set.raw.len();
    // A picture of another size and aspect is fitted to the slot.
    let list = [art("a", 8, 8, 5), art("b", 3, 5, 77)];
    let p = package(&["a", "b"], Some(1), &with_art(&list));
    build(&mut set, &[p], &target(), None).unwrap();

    let (count, child) = images(&set, id);
    assert_eq!(count, 4);
    let like = &child.bytes[RECORD..2 * RECORD];
    for n in 0..2 {
        let new = &child.bytes[(2 + n) * RECORD..(3 + n) * RECORD];
        // Width, height, depth, kind, format, flags and mips: like's.
        assert_eq!(new[4..0x10], like[4..0x10], "image {}", 2 + n);
        assert_eq!(new[0x14..0x16], like[0x14..0x16]);
        assert_eq!(u16::from_le_bytes([new[4], new[5]]), 4);
        assert_eq!(u16::from_le_bytes([new[6], new[7]]), 2);
        assert_eq!(
            u16::from_le_bytes([new[0xc], new[0xd]]),
            tags::rgba_bitmap::FORMAT_ARGB8888
        );
        // The texture cache handles are empty, the registration the centre.
        assert_eq!(new[0x28..0x34], [0xff; 12]);
        assert_eq!(u16::from_le_bytes([new[0x10], new[0x11]]), 2);
        assert_eq!(u16::from_le_bytes([new[0x12], new[0x13]]), 1);
    }
    assert_eq!(set.raw[raws].bytes, expected(&list[0].1, 4, 2));
    assert_eq!(set.raw[raws + 1].bytes, expected(&list[1].1, 4, 2));
}

#[test]
fn a_like_the_bitmap_lacks_is_an_error() {
    let (mut set, _) = set_with_retail(&[(8, 8), (8, 8)]);
    let p = package(&["a"], Some(5), &with_art(&[art("a", 8, 8, 1)]));
    let err = build(&mut set, &[p], &target(), None).unwrap_err();
    assert!(err.why.contains("like = 5"), "{err}");
}

#[test]
fn a_missing_file_is_an_error_naming_it() {
    let (mut set, id) = set_with_retail(&[(8, 8)]);
    let raws = set.raw.len();
    // a and c are there; b is listed and is not.
    let p = package(
        &["a", "b", "c"],
        None,
        &with_art(&[art("a", 8, 8, 1), art("c", 8, 8, 3)]),
    );
    let found = check_package(&p);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].what.contains("art/b.png"), "{found:?}");
    let err = build(&mut set, &[p], &target(), None).unwrap_err();
    assert!(err.why.contains("art/b.png"), "{err}");
    assert!(err.why.contains("not in the package"), "{err}");
    // Nothing of the item was written.
    assert_eq!(set.raw.len(), raws);
    assert_eq!(images(&set, id).0, 1);

    // A file that is not a PNG is named too.
    let (mut set, _) = set_with_retail(&[(8, 8)]);
    let p = package(
        &["a"],
        None,
        &[("art/a.png", b"not a png".to_vec())],
    );
    let err = build(&mut set, &[p], &target(), None).unwrap_err();
    assert!(err.why.contains("art/a.png") && err.why.contains("not a PNG"), "{err}");
}

#[test]
fn an_art_directory_with_no_png_skips_the_item_by_name() {
    let (mut set, id) = set_with_retail(&[(8, 8), (8, 8)]);
    let raws = set.raw.len();
    // The directory has a file, but no PNG: the generate list.
    let p = package(
        &["a", "b"],
        None,
        &[("art/generate.yaml", b"jobs: []\n".to_vec())],
    );
    assert!(check_package(&p).is_empty());
    let report = build(&mut set, &[p], &target(), None).unwrap();
    assert!(report.images.is_empty());
    assert_eq!(report.skipped.len(), 1, "{:?}", report.skipped);
    let why = &report.skipped[0];
    assert!(why.contains("bitmap-images") && why.contains(PIC), "{why}");
    assert!(why.contains("art/") && why.contains("2 images"), "{why}");
    assert_eq!(set.raw.len(), raws);
    assert_eq!(images(&set, id).0, 2);
}

#[test]
fn the_loader_leaves_out_art_that_is_not_there_and_reads_the_rest_of_the_directory() {
    let manifest = "[package]\nformat = 1\nid = \"art\"\nname = \"art\"\n\n[[item]]\nkind = \"bitmap-images\"\ntag = 'pics'\ninputs = [\"art/a.png\", \"art/b.png\"]\n";
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    files.insert("package.toml".into(), manifest.as_bytes().to_vec());
    // No PNG: loads, with none of the art in it.
    let none = Loaded::from_files("t", &files).unwrap();
    assert!(none.files.is_empty());

    // One of two, and a PNG nothing lists: both are in the package, so the
    // build sees a directory with art and asks for b.
    files.insert("art/a.png".into(), png_bytes(2, 2, 1));
    files.insert("art/extra.png".into(), png_bytes(2, 2, 2));
    let some = Loaded::from_files("t", &files).unwrap();
    assert_eq!(
        some.files.keys().map(String::as_str).collect::<Vec<_>>(),
        ["art/a.png", "art/extra.png"]
    );
}

#[test]
fn a_bitmap_images_item_needs_a_tag_and_inputs() {
    let manifest = |item: &str| {
        let text = format!("[package]\nformat = 1\nid = \"art\"\nname = \"art\"\n\n[[item]]\nkind = \"bitmap-images\"\n{item}");
        let m = Manifest::from_toml(&text).unwrap();
        Loaded {
            package: Package::new(m, Lock::new(BTreeMap::new())).unwrap(),
            files: BTreeMap::new(),
        }
    };
    let found = check_package(&manifest("inputs = [\"art/a.png\"]\n"));
    assert!(found[0].what.contains("needs `tag`"), "{found:?}");
    let found = check_package(&manifest("tag = 'pics'\n"));
    assert!(found[0].what.contains("needs `inputs`"), "{found:?}");
    let found = check_package(&manifest("tag = 'pics'\ninputs = [\"art/a.txt\"]\n"));
    assert!(found[0].what.contains("a PNG"), "{found:?}");
    let found = check_package(&manifest("tag = 'pics'\ninputs = [\"art/a.png\", \"more/b.png\"]\n"));
    assert!(found[0].what.contains("one directory"), "{found:?}");
}

#[test]
fn a_bare_bitmap_name_finds_the_one_bitmap_that_ends_so() {
    let mut set = base();
    let id = retail(&mut set, "invented\\ui\\alpha\\pics", &[(8, 8)]);
    let manifest = Manifest::from_toml(
        "[package]\nformat = 1\nid = \"art\"\nname = \"art\"\n\n[[item]]\nkind = \"bitmap-images\"\ntag = 'pics'\ninputs = [\"art/a.png\"]\n",
    )
    .unwrap();
    let files: BTreeMap<String, Vec<u8>> = [art("a", 8, 8, 1)].into_iter().collect();
    let lock = Lock::new(files.iter().map(|(n, b)| (n.clone(), Sha256::of(b))).collect());
    let p = Loaded {
        package: Package::new(manifest, lock).unwrap(),
        files,
    };
    let report = build(&mut set, &[p.clone()], &target(), None).unwrap();
    assert_eq!(report.images[0].bitmap, "invented\\ui\\alpha\\pics");
    assert_eq!(images(&set, id).0, 2);

    // Two bitmaps end so: the item names neither.
    retail(&mut set, "invented\\ui\\beta\\pics", &[(8, 8)]);
    let err = build(&mut set, &[p], &target(), None).unwrap_err();
    assert!(err.why.contains("2 bitmaps end"), "{err}");
}

/// The UI package's `bitmap-images` items and the game's tables
/// (`game::ui_art`) list the same ids in the same order, so an index the
/// game reads is the image the build appends.
#[test]
fn the_ui_package_lists_the_art_the_game_reads() {
    let text = include_str!("../../../../content/ui/package.toml");
    let manifest = Manifest::from_toml(text).unwrap();
    let items: Vec<_> = manifest
        .items
        .iter()
        .filter(|i| i.kind == Kind::BitmapImages)
        .collect();
    assert_eq!(items.len(), game::ui_art::ALL.len());
    for (item, art) in items.iter().zip(game::ui_art::ALL) {
        let bare = art.bitmap.rsplit('\\').next().unwrap();
        assert_eq!(item.tag.as_deref(), Some(art.bitmap), "{bare}");
        let dir = if art.bitmap == game::ui_art::VR_CONTROLS.bitmap {
            "art/vr-controls"
        } else {
            "art"
        };
        let want: Vec<String> = art.ids.iter().map(|id| format!("{dir}/{id}.png")).collect();
        assert_eq!(item.inputs, want, "{bare}");
    }
    // The game's retail counts and the images they put in the panes.
    let live = &game::ui_art::XBOX_LIVE;
    assert_eq!(live.image("live-forge"), Some(10));
    assert_eq!(game::ui_art::SETTINGS.image("picture-video"), Some(3));
    assert_eq!(
        game::ui_art::xbox_live_image("live-browser"),
        live.retail_images.unwrap() + 4
    );
}
