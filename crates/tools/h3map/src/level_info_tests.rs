//! Tests: the level info chunks on invented files, and (ignored) the owner
//! disc's eleven multiplayer levels.

use crate::level_info::{LANGUAGES, LevelInfo, picture_jpeg, read_info, read_picture};
use crate::tests::image;

fn put_utf16(b: &mut [u8], at: usize, s: &str) {
    for (i, u) in s.encode_utf16().enumerate() {
        b[at + 2 * i..at + 2 * i + 2].copy_from_slice(&u.to_be_bytes());
    }
}

fn chunk(sig: &[u8; 4], version: (u16, u16), body: &[u8]) -> Vec<u8> {
    let mut c = sig.to_vec();
    c.extend((body.len() as u32 + 12).to_be_bytes());
    c.extend(version.0.to_be_bytes());
    c.extend(version.1.to_be_bytes());
    c.extend(body);
    c
}

fn blf(chunks: &[Vec<u8>]) -> Vec<u8> {
    let mut f = chunk(b"_blf", (1, 2), &[0; 0x24]);
    for c in chunks {
        f.extend(c);
    }
    f.extend(chunk(b"_eof", (1, 1), &[0; 8]));
    f
}

/// A `levl` body (after its 12-byte header) of an invented level.
fn level(id: u32) -> Vec<u8> {
    let mut b = vec![0u8; 0x1114 - 12];
    b[0..4].copy_from_slice(&id.to_be_bytes());
    put_utf16(&mut b, 0x14 - 12, "Test Yard");
    put_utf16(&mut b, 0x14 - 12 + 64, "Teststrasse");
    put_utf16(&mut b, 0x314 - 12, "A yard for tests. 2-8 players.");
    b[0xf14 - 12..0xf14 - 12 + 6].copy_from_slice(b"m_yard");
    b[0x1014 - 12..0x1014 - 12 + 4].copy_from_slice(b"yard");
    b
}

#[test]
fn a_level_chunk_reads_its_names_descriptions_and_picture_name() {
    let file = blf(&[chunk(b"levl", (3, 1), &level(77))]);
    let info = LevelInfo::parse(&file).unwrap();
    assert_eq!(info.map_id, 77);
    assert_eq!(info.names.len(), LANGUAGES.len());
    assert_eq!(LevelInfo::text(&info.names, "en"), Some("Test Yard"));
    assert_eq!(LevelInfo::text(&info.names, "ja"), Some("Teststrasse"));
    assert_eq!(LevelInfo::text(&info.names, "de"), None, "an empty slot is no text");
    assert_eq!(LevelInfo::text(&info.descriptions, "en"), Some("A yard for tests. 2-8 players."));
    assert_eq!((info.picture.as_str(), info.scenario.as_str()), ("m_yard", "yard"));
}

#[test]
fn a_level_chunk_is_found_after_other_chunks() {
    let file = blf(&[chunk(b"strt", (1, 0), &[1; 20]), chunk(b"levl", (3, 1), &level(5))]);
    assert_eq!(LevelInfo::parse(&file).unwrap().map_id, 5);
}

#[test]
fn level_info_refuses_what_it_does_not_know() {
    assert!(LevelInfo::parse(b"nope").is_err(), "no _blf");
    assert!(LevelInfo::parse(&blf(&[])).is_err(), "no levl chunk");
    let v2 = blf(&[chunk(b"levl", (2, 0), &level(1))]);
    assert!(LevelInfo::parse(&v2).unwrap_err().to_string().contains("version 2.0"));
    let short = blf(&[chunk(b"levl", (3, 1), &[0; 100])]);
    assert!(LevelInfo::parse(&short).is_err(), "a short chunk");
    let mut odd = level(1);
    odd[0x14 - 12..0x14 - 12 + 2].copy_from_slice(&0xd800u16.to_be_bytes());
    assert!(LevelInfo::parse(&blf(&[chunk(b"levl", (3, 1), &odd)])).is_err(), "a lone surrogate");
}

#[test]
fn a_picture_chunk_gives_its_jpeg() {
    let jpeg = [0xff, 0xd8, 0xff, 0xe0, 1, 2, 3, 0xff, 0xd9];
    let mut body = vec![0u8; 4];
    body.extend((jpeg.len() as u32).to_be_bytes());
    body.extend(jpeg);
    body.extend([0; 6]);
    let file = blf(&[chunk(b"mapi", (1, 1), &body)]);
    assert_eq!(picture_jpeg(&file).unwrap(), jpeg);
    let mut bad = body.clone();
    bad[8] = 0;
    assert!(picture_jpeg(&blf(&[chunk(b"mapi", (1, 1), &bad)])).is_err(), "not a JPEG");
    let mut long = body;
    long[4..8].copy_from_slice(&9999u32.to_be_bytes());
    assert!(picture_jpeg(&blf(&[chunk(b"mapi", (1, 1), &long)])).is_err(), "past the chunk");
}

/// The multiplayer levels of the disc and their English names.
const DISC_LEVELS: [(&str, &str); 11] = [
    ("guardian", "Guardian"),
    ("riverworld", "Valhalla"),
    ("cyberdyne", "The Pit"),
    ("shrine", "Sandtrap"),
    ("chill", "Narrows"),
    ("construct", "Construct"),
    ("deadlock", "High Ground"),
    ("isolation", "Isolation"),
    ("salvation", "Epitaph"),
    ("snowbound", "Snowbound"),
    ("zanzibar", "Last Resort"),
];

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_eleven_multiplayer_levels_have_their_names_descriptions_and_pictures() {
    for (stem, want) in DISC_LEVELS {
        let Some(img) = image() else { return };
        let info = read_info(img, stem).unwrap_or_else(|e| panic!("{stem}: {e}"));
        assert_eq!(LevelInfo::text(&info.names, "en"), Some(want), "{stem}");
        assert_eq!(info.scenario, stem, "{stem}");
        let description = LevelInfo::text(&info.descriptions, "en").unwrap_or_else(|| panic!("{stem} has no description"));
        assert!(!description.is_empty(), "{stem}");
        let jpeg = read_picture(image().unwrap(), &info).unwrap_or_else(|e| panic!("{stem}: {e}"));
        assert!(jpeg.len() > 10_000, "{stem}: a picture of {} bytes", jpeg.len());
        eprintln!("{stem}: {want} (id {}): {description}", info.map_id);
    }
}
