//! A package's pictures as the game keeps them, on invented bitmaps.
use assets::bitmap::decode_bytes;
use map::build::{Block, FixupKind, RawRef, TagPayload, TagSet};
use tags::repo::TagKey;

use super::*;
use crate::bitmap_images::tests::retail;
use crate::bumps::tests::{invented, with};
use crate::pixels::encode_png;
use crate::tests::{base, cc, pkg, target};
use crate::{Loaded, build, check_package};

const WALL: &str = "invented\\walls\\stone";
const GREY: [u8; 4] = [90, 100, 110, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

fn flat(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> {
    encode_png(w, h, &c.repeat((w * h) as usize)).unwrap()
}

/// A package of one `bitmap` item at [`WALL`], its files the first the
/// source.
fn picture(like: Option<u32>, files: &[(&str, &[u8])]) -> Loaded {
    let source = files[0].0;
    let mut p = pkg("art", &[], &[("bitmap", source, Some(WALL), "all")], files);
    let item = &mut p.package.manifest.items[0];
    item.like = like;
    item.inputs = files[1..].iter().map(|(f, _)| (*f).to_owned()).collect();
    p
}

/// The images block of [`WALL`].
fn images(set: &TagSet) -> &Block {
    let id = set.find(cc(b"bitm"), WALL).unwrap();
    let TagPayload::Built(root) = &set.tag(id).unwrap().payload else {
        panic!("not built");
    };
    let found = root.fixups.iter().find_map(|f| match &f.kind {
        FixupKind::Block { child, .. } if f.offset == 0x44 => Some(child),
        _ => None,
    });
    found.expect("an images block")
}

/// Image `n` of [`WALL`] and each level its first size has.
fn levels(set: &TagSet, n: usize) -> (Image, Vec<assets::bitmap::Level>) {
    let block = images(set);
    let from = n * IMAGE_LEN;
    let (image, sizes) = image_of(&block.bytes[from..from + IMAGE_LEN]).unwrap();
    let raw = block.fixups.iter().find_map(|f| match f.kind {
        FixupKind::Raw(RawRef::Local(id)) if f.offset as usize == from + 0x1c => Some(id),
        _ => None,
    });
    let bytes = &set.raw[raw.expect("pixels").0].bytes;
    assert_eq!(bytes.len(), sizes[0] as usize);
    let desc = texture_desc(&image, 0).unwrap();
    (image, decode_bytes(&desc, bytes).unwrap())
}

fn is_all(level: &assets::bitmap::Level, c: [u8; 4]) -> bool {
    level
        .rgba
        .chunks_exact(4)
        .all(|p| p.iter().zip(c).all(|(a, b)| a.abs_diff(b) <= 8))
}

#[test]
fn the_settings_read_back_and_the_usual_ones_follow_the_picture() {
    for stored in [
        Stored::WHOLE,
        Stored {
            format: None,
            copies: true,
            ..Stored::WHOLE
        },
        Stored {
            format: Some(PixelFormat::Dxt5),
            copies: false,
            ..Stored::WHOLE
        },
    ] {
        assert_eq!(Stored::parse(&stored.to_toml()).unwrap(), stored);
    }
    assert!(
        Stored::parse("version = 9\nformat = \"auto\"\ncopies = true\n")
            .unwrap_err()
            .contains("version 9")
    );
    assert!(
        Stored::parse("version = 1\nformat = \"gif\"\ncopies = true\n")
            .unwrap_err()
            .contains("gif")
    );

    let made = Stored {
        format: None,
        copies: true,
        ..Stored::WHOLE
    };
    assert_eq!(Stored::usual(WALL, [64, 32]), made);
    assert_eq!(Stored::usual(WALL, [60, 32]), Stored::WHOLE);
    assert_eq!(
        Stored::usual("ui\\hud\\bitmaps\\cross", [64, 64]),
        Stored::WHOLE
    );
    assert_eq!(
        Stored::usual("objects\\fruit\\peel", [64, 64]),
        made,
        "`ui` is a folder, not two letters"
    );

    assert_eq!(copy_file("bitmaps/moss.png", 3), "bitmaps/moss.copy3.png");
    assert_eq!(copy_of("bitmaps/moss.copy3.png"), Some(3));
    assert_eq!(
        [
            copy_of("bitmaps/moss.png"),
            copy_of("a.copy0.png"),
            copy_of("a.copyx.png")
        ],
        [None; 3]
    );
}

#[test]
fn a_new_picture_is_compressed_with_its_smaller_copies() {
    let p = picture(None, &[("bitmaps/stone.png", &flat(32, 16, GREY))]);
    assert!(check_package(&p).is_empty());
    let mut set = base();
    let report = build(&mut set, &[p], &target(), None).unwrap();
    assert_eq!(report.added, [TagKey::new(cc(b"bitm"), WALL)]);
    let (image, got) = levels(&set, 0);
    assert_eq!((image.format, image.mip_count), (PixelFormat::Dxt1, 5));
    assert_eq!(
        image.wire.flags.0, 0x203,
        "as the game's compressed textures say"
    );
    // The game counts copies down to one texel and keeps those down to one
    // block of 4 by 4: 32 by 16, 16 by 8, 8 by 4 and 4 by 2.
    let sizes: Vec<_> = got.iter().map(|l| (l.width, l.height)).collect();
    assert_eq!(sizes, [(32, 16), (16, 8), (8, 4), (4, 2)]);
    assert!(got.iter().all(|l| is_all(l, GREY)));
    assert_eq!(
        bytes_of(&image).unwrap(),
        images(&set).bytes[0x34..0x38]
            .iter()
            .rev()
            .fold(0, |n, b| n << 8 | u64::from(*b))
    );

    // What can be seen through a little needs the larger one.
    let p = picture(
        None,
        &[("bitmaps/stone.png", &flat(16, 16, [9, 9, 9, 100]))],
    );
    let mut set = base();
    build(&mut set, &[p], &target(), None).unwrap();
    assert_eq!(levels(&set, 0).0.format, PixelFormat::Dxt5);
}

#[test]
fn a_picture_matches_the_source_slots_format_mip_count_and_usage() {
    let stored = Stored {
        format: Some(PixelFormat::Dxt5),
        copies: true,
        mip_count: Some(2),
        usage: Some(3),
    };
    assert_eq!(Stored::parse(&stored.to_toml()).unwrap(), stored);
    let png = flat(32, 16, GREY);
    let settings = stored.to_toml();
    let package = picture(None, &[("a.png", &png), ("a.stored.toml", settings.as_bytes())]);
    let mut set = base();
    build(&mut set, &[package], &target(), None).unwrap();
    let id = set.find(cc(b"bitm"), WALL).unwrap();
    let TagPayload::Built(header) = &set.tag(id).unwrap().payload else {
        panic!("it has no bitmap header");
    };
    assert_eq!(&header.bytes[4..6], &3u16.to_le_bytes());
    let (image, got) = levels(&set, 0);
    assert_eq!((image.format, image.mip_count, got.len()), (PixelFormat::Dxt5, 2, 3));
}

#[test]
fn a_smaller_copy_painted_by_hand_is_the_one_that_is_kept() {
    let png = flat(32, 32, GREY);
    let p = picture(
        None,
        &[
            ("bitmaps/stone.png", &png),
            ("bitmaps/stone.copy2.png", &flat(8, 8, RED)),
        ],
    );
    assert!(check_package(&p).is_empty());
    let mut set = base();
    build(&mut set, &[p], &target(), None).unwrap();
    let (_, got) = levels(&set, 0);
    for (n, level) in got.iter().enumerate() {
        assert!(is_all(level, if n == 2 { RED } else { GREY }), "copy {n}");
    }

    let says = |files: &[(&str, &[u8])]| check_package(&picture(None, files))[0].what.clone();
    let wrong = says(&[("a.png", &png), ("a.copy2.png", &png)]);
    assert!(wrong.contains("is 8 by 8, this is 32 by 32"), "{wrong}");
    assert!(says(&[("a.png", &png), ("a.txt", b"x")]).contains(".copy<n>.png"));
}

#[test]
fn what_is_asked_for_is_what_it_is_kept_as() {
    let ask = Stored {
        format: Some(PixelFormat::Argb8888),
        copies: true,
        ..Stored::WHOLE
    }
    .to_toml();
    let p = picture(
        None,
        &[
            ("a.png", &flat(8, 8, GREY)),
            ("a.stored.toml", ask.as_bytes()),
        ],
    );
    let mut set = base();
    build(&mut set, &[p], &target(), None).unwrap();
    let (image, got) = levels(&set, 0);
    assert_eq!(
        (image.format, image.wire.flags.0, got.len()),
        (PixelFormat::Argb8888, 0x209, 4)
    );
    // Blocks need sides that halve evenly.
    let ask = Stored {
        format: Some(PixelFormat::Dxt1),
        copies: false,
        ..Stored::WHOLE
    }
    .to_toml();
    let p = picture(
        None,
        &[
            ("a.png", &flat(6, 8, GREY)),
            ("a.stored.toml", ask.as_bytes()),
        ],
    );
    let why = build(&mut base(), &[p], &target(), None)
        .unwrap_err()
        .to_string();
    assert!(why.contains("power of two"), "{why}");
}

#[test]
fn a_picture_painted_over_the_maps_takes_that_images_place() {
    let mut set = base();
    retail(&mut set, WALL, &[(8, 8), (4, 4)]);
    let before = images(&set).clone();
    let p = picture(Some(1), &[("sources/stone.image1.png", &flat(4, 4, RED))]);
    assert!(check_package(&p).is_empty());
    let report = build(&mut set, &[p], &target(), None).unwrap();
    assert!(report.added.is_empty());
    assert_eq!(report.changed.len(), 1);
    let (image, got) = levels(&set, 1);
    assert_eq!(
        (image.format, got.len()),
        (PixelFormat::Argb8888, 1),
        "as the map had it"
    );
    assert!(is_all(&got[0], RED));
    let after = images(&set);
    assert_eq!(
        after.bytes[..IMAGE_LEN],
        before.bytes[..IMAGE_LEN],
        "the other image stays"
    );
    assert_eq!(after.bytes.len(), before.bytes.len());

    // At another size its record says so.
    let mut set = base();
    retail(&mut set, WALL, &[(8, 8)]);
    let p = picture(Some(0), &[("sources/stone.png", &flat(16, 8, RED))]);
    build(&mut set, &[p], &target(), None).unwrap();
    assert_eq!(levels(&set, 0).0.dimensions, [16, 8, 1]);
}

#[test]
fn a_picture_painted_over_another_bitmap_than_the_maps_is_refused() {
    let made = || {
        let mut set = base();
        let id = retail(&mut set, WALL, &[(8, 8), (4, 4)]);
        (set, id)
    };
    let (set, id) = made();
    let hash = crate::tag_hash(&set, id).unwrap().to_string();
    let over = |image: u32, was: &str| {
        let mut p = picture(Some(image), &[("a.png", &flat(4, 4, RED))]);
        p.package.manifest.items[0].was = Some(was.to_owned());
        p
    };
    // Two of its images: the second was painted over the same bitmap, and
    // the first one's picture does not make it a stale one.
    let mut two = over(1, &hash);
    let mut other = two.package.manifest.items[0].clone();
    other.like = Some(0);
    two.package.manifest.items.push(other);
    assert!(check_package(&two).is_empty());
    let (mut set, _) = made();
    build(&mut set, &[two], &target(), None).unwrap();
    for image in 0..2 {
        assert!(is_all(&levels(&set, image).1[0], RED), "image {image}");
    }

    let (mut set, _) = made();
    let why = build(&mut set, &[over(1, &"9b".repeat(32))], &target(), None)
        .unwrap_err()
        .to_string();
    assert!(why.contains("stale edit") && why.contains(&hash), "{why}");
}

/// The first image of the bitmap `id`, to be changed.
fn first(set: &mut TagSet, id: map::TagId) -> &mut [u8] {
    let TagPayload::Built(root) = &mut set.tag_mut(id).unwrap().payload else {
        panic!("not built");
    };
    let fix = root.fixups.iter_mut().find(|f| f.offset == 0x44).unwrap();
    let FixupKind::Block { child, .. } = &mut fix.kind else {
        panic!("not a block");
    };
    &mut child.bytes[..IMAGE_LEN]
}

#[test]
fn the_small_copy_for_far_away_is_made_from_the_new_picture() {
    // A swizzled picture of 32 by 16, and one of 8 by 4 for far away.
    let made = |flags: u16| {
        let mut set = base();
        let id = retail(&mut set, WALL, &[(32, 16)]);
        let region = set.add_raw((0..0xa0).collect(), 0x200);
        set.low_detail = Some(region);
        let image = first(&mut set, id);
        image[0xe..0x10].copy_from_slice(&flags.to_le_bytes());
        for (at, n) in [(0x60, 0x20u32), (0x64, 0x80)] {
            image[at..at + 4].copy_from_slice(&n.to_le_bytes());
        }
        for (at, n) in [(0x68, 11u16), (0x6a, 8), (0x6c, 4), (0x6e, 1)] {
            image[at..at + 2].copy_from_slice(&n.to_le_bytes());
        }
        (set, region.0)
    };
    let word = |set: &TagSet, at: usize| {
        let b = &images(set).bytes[at..at + 4];
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    };
    let half = |set: &TagSet, at: usize| word(set, at & !3) >> (8 * (at & 3)) & 0xffff;
    // What the game reads of it: its place, format and size.
    let small = |set: &TagSet, region: usize| {
        let (at, len) = (word(set, 0x60) as usize, word(set, 0x64) as usize);
        let (mut image, _) = image_of(&images(set).bytes[..IMAGE_LEN]).unwrap();
        assert_eq!(half(set, 0x68), u32::from(image.wire.format.0));
        image.dimensions = [half(set, 0x6a) as u16, half(set, 0x6c) as u16, 1];
        image.mip_count = 0;
        let bytes = &set.raw[region].bytes[at..at + len];
        let desc = texture_desc(&image, 0).unwrap();
        let level = decode_bytes(&desc, bytes).unwrap().remove(0);
        (at, image.dimensions, level)
    };

    let (mut set, region) = made(0x209);
    let was = set.raw[region].bytes.clone();
    let p = picture(Some(0), &[("a.png", &flat(32, 16, RED))]);
    build(&mut set, &[p], &target(), None).unwrap();
    let (at, size, level) = small(&set, region);
    assert_eq!((at, size), (0x100, [8, 4, 1]));
    assert!(is_all(&level, RED));
    let whole = &set.raw[region].bytes;
    assert_eq!(whole[..0xa0], was, "another picture may have the copy too");

    // One of another shape and format, whose smaller copy was painted: that
    // copy is the one that is seen from far away.
    let ask = Stored {
        format: Some(PixelFormat::Dxt1),
        copies: true,
        ..Stored::WHOLE
    };
    let (mut set, region) = made(0x209);
    let p = picture(
        Some(0),
        &[
            ("a.png", &flat(16, 32, GREY)),
            ("a.copy2.png", &flat(4, 8, RED)),
            ("a.stored.toml", ask.to_toml().as_bytes()),
        ],
    );
    build(&mut set, &[p], &target(), None).unwrap();
    assert_eq!(levels(&set, 0).0.format, PixelFormat::Dxt1);
    let (_, size, level) = small(&set, region);
    assert_eq!(size, [4, 8, 1]);
    assert!(is_all(&level, RED));

    // Bumps in the game's list are numbers from far away too.
    let ask = Stored {
        format: Some(PixelFormat::P8Bump),
        copies: true,
        ..Stored::WHOLE
    };
    let (mut set, region) = made(0x209);
    let p = picture(
        Some(0),
        &[
            ("a.png", &flat(32, 16, [210, 128, 210, 255])),
            ("a.stored.toml", ask.to_toml().as_bytes()),
        ],
    );
    with(invented(), || build(&mut set, &[p], &target(), None)).unwrap();
    let (_, size, level) = small(&set, region);
    assert_eq!((size, number(&level)), ([8, 4, 1], Some(20)));

    // The game cannot read one kept in rows, as this picture has to be.
    let (mut set, region) = made(0x209);
    let was = set.raw[region].bytes.clone();
    let p = picture(Some(0), &[("a.png", &flat(30, 16, RED))]);
    build(&mut set, &[p], &target(), None).unwrap();
    assert_eq!([0x60, 0x64, 0x68, 0x6c].map(|at| word(&set, at)), [0; 4]);
    assert_eq!(set.raw[region].bytes, was);
}

/// A map whose [`WALL`] is bumps kept as numbers, 8 by 8.
fn numbered() -> TagSet {
    let mut set = base();
    let id = retail(&mut set, WALL, &[(8, 8)]);
    let image = first(&mut set, id);
    image[0x0c..0x0e].copy_from_slice(&17u16.to_le_bytes());
    image[0x0e..0x10].copy_from_slice(&13u16.to_le_bytes());
    set
}

/// Which number every pixel of a level of a `P8Bump` image is.
fn number(level: &assets::bitmap::Level) -> Option<u8> {
    let first = level.rgba[0];
    let same = level.rgba.chunks_exact(4).all(|p| p[0] == first);
    same.then_some(first)
}

#[test]
fn bumps_kept_as_numbers_are_kept_whole_with_no_list_of_directions() {
    let mut set = numbered();
    let leans = [218, 128, 218, 255];
    let p = picture(Some(0), &[("sources/stone.png", &flat(8, 8, leans))]);
    let report = build(&mut set, &[p], &target(), None).unwrap();
    let (image, got) = levels(&set, 0);
    assert_eq!(image.format, PixelFormat::Argb8888);
    assert_eq!(image.wire.flags.0 & 4, 0, "it has no list of colours");
    assert!(is_all(&got[0], leans));
    assert_eq!(report.notes.len(), 1, "{:?}", report.notes);
    assert!(report.notes[0].contains("kept whole"), "{:?}", report.notes);
}

#[test]
fn bumps_are_kept_as_numbers_where_the_list_of_directions_is() {
    // The nearest of the invented list to each is 20, and 30.
    let (east, west) = ([210, 128, 210, 255], [46, 128, 210, 255]);
    with(invented(), || {
        // At its size and at another.
        for (w, h) in [(8, 8), (16, 4)] {
            let mut set = numbered();
            let p = picture(Some(0), &[("a.png", &flat(w, h, east))]);
            let report = build(&mut set, &[p], &target(), None).unwrap();
            assert!(report.notes.is_empty(), "{:?}", report.notes);
            let (image, got) = levels(&set, 0);
            assert_eq!(image.format, PixelFormat::P8Bump);
            assert_eq!(image.wire.flags.0 & 13, 13);
            assert_eq!(number(&got[0]), Some(20));
        }
        // Whole when that is asked for.
        let mut set = numbered();
        let whole = Stored::WHOLE.to_toml();
        let p = picture(
            Some(0),
            &[
                ("a.png", &flat(8, 8, east)),
                ("a.stored.toml", whole.as_bytes()),
            ],
        );
        let report = build(&mut set, &[p], &target(), None).unwrap();
        assert!(report.notes.is_empty(), "{:?}", report.notes);
        let (image, got) = levels(&set, 0);
        assert_eq!(image.format, PixelFormat::Argb8888);
        assert!(is_all(&got[0], east));
        // A picture of the package's own, with a smaller copy that was
        // painted by hand.
        let ask = Stored {
            format: Some(PixelFormat::P8Bump),
            copies: true,
            ..Stored::WHOLE
        };
        let mut set = base();
        let p = picture(
            None,
            &[
                ("a.png", &flat(8, 8, east)),
                ("a.copy1.png", &flat(4, 4, west)),
                ("a.stored.toml", ask.to_toml().as_bytes()),
            ],
        );
        build(&mut set, &[p], &target(), None).unwrap();
        let (image, got) = levels(&set, 0);
        assert_eq!(image.format, PixelFormat::P8Bump);
        let numbers = [0, 1, 2].map(|n| number(&got[n]));
        assert_eq!(numbers, [Some(20), Some(30), Some(20)]);
    });
}

#[test]
fn a_map_built_with_the_list_of_directions_is_another_map() {
    let grey = flat(8, 8, GREY);
    let whole = Stored::WHOLE.to_toml();
    let key = |p: &Loaded| {
        let base = content_hash::Sha256::of(b"base");
        crate::cache_key(&base, std::slice::from_ref(p), &target())
    };
    let same = |p: Loaded| key(&p) == with(invented(), || key(&p));
    assert!(!same(picture(Some(0), &[("a.png", &grey)])));
    let said = [
        ("a.png", grey.as_slice()),
        ("a.stored.toml", whole.as_bytes()),
    ];
    assert!(!same(picture(None, &said)));
    // One that is of no bumps is the same with it and without.
    assert!(same(picture(None, &[("a.png", &grey)])));
}

#[test]
fn what_bumps_take_is_known_before_they_are_built() {
    let bumps = Stored::usual("walls\\brick_bump", [64, 64]);
    assert_eq!(bumps.format, Some(PixelFormat::P8Bump));
    assert_eq!(Stored::parse(&bumps.to_toml()).unwrap(), bumps);
    let one = kept_as([64, 64], bumps, &[], Some(&invented())).unwrap();
    assert_eq!((one.format, one.copies), (PixelFormat::P8Bump, 6));
    let four = kept_as([64, 64], bumps, &[], None).unwrap();
    assert_eq!((four.format, four.copies), (PixelFormat::Argb8888, 6));
    assert!(one.bytes * 3 < four.bytes, "{one:?} {four:?}");
    let why = kept_as([60, 64], bumps, &[], Some(&invented())).unwrap_err();
    assert!(why.contains("the game's list"), "{why}");
    let uneven = Stored::usual("walls\\brick_bump", [60, 64]);
    assert_eq!(uneven, Stored::WHOLE);
}

#[test]
fn a_picture_painted_over_one_that_is_not_there_is_refused() {
    let red = flat(4, 4, RED);
    let why = |set: &mut TagSet, image: u32| {
        let p = picture(Some(image), &[("a.png", &red)]);
        build(set, &[p], &target(), None).unwrap_err().to_string()
    };
    let mut set = base();
    let gone = why(&mut set, 0);
    assert!(gone.contains("does not have"), "{gone}");
    let mut set = base();
    retail(&mut set, WALL, &[(8, 8)]);
    let past = why(&mut set, 3);
    assert!(past.contains("it has 1 images"), "{past}");
}

#[test]
fn what_a_picture_takes_is_known_before_it_is_built() {
    let auto = Stored {
        format: None,
        copies: true,
        ..Stored::WHOLE
    };
    let is = kept_as([8, 8], auto, &GREY.repeat(64), None).unwrap();
    assert_eq!((is.format, is.copies), (PixelFormat::Dxt1, 3));
    let half = [90, 100, 110, 128].repeat(64);
    let soft = kept_as([8, 8], auto, &half, None).unwrap();
    assert_eq!(soft.format, PixelFormat::Dxt5);
    let whole = kept_as([8, 8], Stored::WHOLE, &[], None).unwrap();
    assert_eq!((whole.format, whole.copies), (PixelFormat::Argb8888, 0));
    assert!(whole.bytes >= 8 * 8 * 4);
    let why = kept_as([6, 8], auto, &GREY.repeat(48), None).unwrap_err();
    assert!(why.contains("cannot have smaller copies"), "{why}");
    assert!(Stored::WHOLE.suits([6, 8]).is_ok());
}

#[test]
fn what_goes_with_a_picture_is_written_and_named_or_nothing_is() {
    let dir = std::env::temp_dir().join(format!("h2-stored-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bitmaps")).unwrap();
    std::fs::write(dir.join("bitmaps/a.png"), flat(4, 4, GREY)).unwrap();
    let manifest = "[package]\nformat = 1\nid = \"mine\"\nname = \"mine\"\n\n[[item]]\nkind = \"bitmap\"\nsource = \"bitmaps/a.png\"\ntag = \"walls\\\\a\"\n";
    std::fs::write(dir.join(MANIFEST_FILE), manifest).unwrap();
    let inputs = || {
        let text = std::fs::read_to_string(dir.join(MANIFEST_FILE)).unwrap();
        Manifest::from_toml(&text).unwrap().items[0].inputs.clone()
    };

    let file = settings_file("bitmaps/a.png");
    let files = Files {
        write: vec![(file.clone(), Stored::WHOLE.to_toml().into_bytes())],
        inputs: vec![file.clone()],
        gone: vec!["bitmaps/never.png".to_owned()],
    };
    keep(&dir, 0, files).unwrap();
    assert_eq!(inputs(), [file.clone()]);
    let loaded = Loaded::from_dir(&dir).unwrap();
    assert!(loaded.files.contains_key(&file));

    // One that names a file nobody wrote leaves it all as it was.
    let files = Files {
        inputs: vec!["bitmaps/never.png".to_owned()],
        gone: vec![file.clone()],
        ..Files::default()
    };
    assert!(keep(&dir, 0, files).is_err());
    assert_eq!(inputs(), [file.clone()]);
    assert!(dir.join(&file).exists());

    let files = Files {
        gone: vec![file.clone()],
        ..Files::default()
    };
    keep(&dir, 0, files).unwrap();
    assert!(inputs().is_empty() && !dir.join(&file).exists());
    let _ = std::fs::remove_dir_all(&dir);
}
