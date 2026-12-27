//! A package's pictures as the game keeps them, on invented bitmaps.
use assets::bitmap::decode_bytes;
use map::build::{Block, FixupKind, RawRef, TagPayload, TagSet};
use tags::repo::TagKey;

use super::*;
use crate::bitmap_images::tests::retail;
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
        },
        Stored {
            format: Some(PixelFormat::Dxt5),
            copies: false,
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
    assert_eq!(got.len(), 6);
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
