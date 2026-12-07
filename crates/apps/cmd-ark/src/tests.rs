//! Fixtures are invented headers and discs written to a temp dir; no real
//! disc is read except by the `#[ignore]` test.

use std::path::Path;

use h1_map::testing::{SECTOR, table, xbe};

use super::*;

enum Node {
    File(&'static str, Vec<u8>),
    Dir(&'static str, Vec<Node>),
}

/// An XDVDFS image of `root`: one directory sector per folder.
fn image(root: &[Node]) -> Vec<u8> {
    fn lay(nodes: &[Node], next: &mut u32, writes: &mut Vec<(u32, Vec<u8>)>) -> Vec<u8> {
        let mut items: Vec<(&str, u32, u32, bool)> = Vec::new();
        for n in nodes {
            match n {
                Node::File(name, bytes) => {
                    items.push((name, *next, bytes.len() as u32, false));
                    writes.push((*next, bytes.clone()));
                    *next += bytes.len().div_ceil(SECTOR).max(1) as u32;
                }
                Node::Dir(name, kids) => {
                    let at = *next;
                    *next += 1;
                    let t = lay(kids, next, writes);
                    writes.push((at, t));
                    items.push((name, at, SECTOR as u32, true));
                }
            }
        }
        table(&items)
    }
    let mut next = 34;
    let mut writes = Vec::new();
    let root_table = lay(root, &mut next, &mut writes);
    writes.push((33, root_table));
    let mut img = vec![0u8; next as usize * SECTOR];
    let vd = 32 * SECTOR;
    img[vd..vd + 20].copy_from_slice(b"MICROSOFT*XBOX*MEDIA");
    img[vd + 20..vd + 24].copy_from_slice(&33u32.to_le_bytes());
    img[vd + 24..vd + 28].copy_from_slice(&(SECTOR as u32).to_le_bytes());
    for (s, b) in writes {
        let at = s as usize * SECTOR;
        img[at..at + b.len()].copy_from_slice(&b);
    }
    img
}

fn head(magic: &[u8; 4], version: u32) -> Vec<u8> {
    let mut b = vec![0u8; HEAD_LEN];
    b[0..4].copy_from_slice(magic);
    // The Xbox 360 (`head`) writes it big-endian, the Xbox (`daeh`) little.
    let v = if magic == b"head" { version.to_be_bytes() } else { version.to_le_bytes() };
    b[4..8].copy_from_slice(&v);
    b
}

fn h2_head(build: &str) -> Vec<u8> {
    let mut b = head(b"daeh", 8);
    b[H2_BUILD_AT..H2_BUILD_AT + build.len()].copy_from_slice(build.as_bytes());
    b
}

fn write(dir: &Path, name: &str, bytes: &[u8]) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(name), bytes).unwrap();
}

fn kinds(s: &Scan) -> Vec<Kind> {
    s.sources.iter().map(|s| s.kind).collect()
}

#[test]
fn discs_are_named_by_contents_not_file_names() {
    let d = tempfile::tempdir().unwrap();
    let map = || head(b"daeh", 8);
    // Names that lie: the Halo 1 disc is called halo3.iso, and so on.
    write(d.path(), "halo3.iso", &image(&[
        Node::File("default.xbe", xbe(0x4D53_0004)),
        Node::Dir("maps", vec![Node::File("a10.map", map()), Node::File("B30.MAP", map())]),
    ]));
    write(d.path(), "mappack.iso", &image(&[
        Node::File("default.xbe", xbe(HALO2_TITLE_ID)),
        Node::Dir("maps", vec![Node::File("lockout.map", map())]),
    ]));
    write(d.path(), "x.iso", &image(&[
        Node::File("default.xbe", xbe(HALO2_TITLE_ID)),
        Node::Dir("maps", vec![Node::File("lockout.map", map()), Node::File("zanzibar.map", map())]),
    ]));
    write(d.path(), "pack.iso", &image(&[
        Node::File("default.xbe", xbe(HALO2_TITLE_ID)),
        Node::Dir("demos", vec![Node::Dir("dlc", vec![Node::Dir("0000000a", vec![
            Node::File("ContentMeta.xbx", vec![1; 16]),
            Node::File("Backwash.map", map()),
        ])])]),
    ]));
    write(d.path(), "halo2.iso", &image(&[
        Node::File("default.xex", vec![7; 16]),
        Node::Dir("maps", vec![Node::File("guardian.map", head(b"head", 11))]),
    ]));

    let s = scan(d.path());
    assert!(s.unknown.is_empty(), "{:?}", s.unknown);
    let by = |n: &str| s.sources.iter().find(|x| x.path.ends_with(n)).unwrap();
    assert_eq!(by("halo3.iso").kind, Kind::Halo1Xbox);
    assert_eq!(by("halo3.iso").maps, ["a10", "b30"]);
    assert_eq!(by("mappack.iso").kind, Kind::Halo2Xbox);
    assert_eq!(by("x.iso").maps, ["lockout", "zanzibar"]);
    assert_eq!(by("pack.iso").kind, Kind::MapPack);
    assert_eq!(by("pack.iso").maps, ["backwash"]);
    assert_eq!(by("halo2.iso").kind, Kind::Halo3Xbox);
    assert_eq!(by("halo2.iso").maps, ["guardian"]);
    assert!(s.sources.iter().all(|x| x.bytes > 0 && x.kind.status() == Status::Supported));
}

#[test]
fn map_folders_are_classified_by_cache_header() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    write(&p.join("h1pc"), "a10.map", &head(b"daeh", 7));
    write(&p.join("h1pc"), "bitmaps.map", &head(b"daeh", 7));
    write(&p.join("h1pcce"), "Custom.map", &head(b"daeh", 0x261));
    write(&p.join("h2x"), "derelict.map", &h2_head(map::build::BUILD_STRING));
    write(&p.join("vista"), "lockout.map", &h2_head("11.08.30.00000"));

    let s = scan(p);
    assert!(s.unknown.is_empty(), "{:?}", s.unknown);
    let by = |k: Kind| s.sources.iter().find(|x| x.kind == k).unwrap();
    assert_eq!(by(Kind::Halo1Pc).maps, ["a10", "bitmaps"]);
    assert!(by(Kind::Halo1Pc).path.ends_with("h1pc"));
    assert_eq!(by(Kind::Halo1Ce).maps, ["custom"]);
    assert_eq!(by(Kind::Halo2XboxDlc).maps, ["derelict"]);
    assert_eq!(by(Kind::Halo2Pc).maps, ["lockout"]);
    assert_eq!(by(Kind::Halo2Pc).kind.status(), Status::Unsupported);
    assert_eq!(by(Kind::Halo1Pc).bytes, 2 * HEAD_LEN as u64);
}

#[test]
fn one_folder_with_two_kinds_gives_two_sources() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "a.map", &head(b"daeh", 7));
    write(d.path(), "b.map", &head(b"daeh", 0x261));
    assert_eq!(kinds(&scan(d.path())), [Kind::Halo1Pc, Kind::Halo1Ce]);
}

#[test]
fn unrecognised_files_are_listed_with_a_reason() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    write(p, "junk.iso", b"not a disc");
    write(p, "empty.map", b"");
    write(p, "text.map", &vec![b'x'; 4096]);
    write(p, "xbox1.map", &head(b"daeh", 5));
    write(p, "h3.map", &head(b"head", 11));
    write(p, "odd.map", &head(b"daeh", 99));
    write(p, "readme.txt", b"ignored: neither a disc nor a map");
    write(p, "other.iso", &image(&[Node::File("default.xbe", xbe(0x1234_5678))]));
    let s = scan(p);
    assert!(s.sources.is_empty(), "{:?}", s.sources);
    let reasons: Vec<(String, &str)> = s
        .unknown
        .iter()
        .map(|u| (u.path.file_name().unwrap().to_string_lossy().into_owned(), u.reason.as_str()))
        .collect();
    let names: Vec<&str> = reasons.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(names, ["empty.map", "h3.map", "junk.iso", "odd.map", "other.iso", "text.map", "xbox1.map"]);
    assert!(reasons.iter().all(|r| !r.1.is_empty()));
    assert!(reasons.iter().any(|r| r.0 == "other.iso" && r.1.contains("12345678")));
    assert!(reasons.iter().any(|r| r.0 == "xbox1.map" && r.1.contains("Halo 1 disc")));
}

#[test]
fn halo1_pc_resource_files_are_neither_maps_nor_unknown() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    write(p, "a10.map", &head(b"daeh", 7));
    for name in ["bitmaps.map", "Sounds.map", "loc.map"] {
        write(p, name, &[1, 0, 0, 0, 0x10, 0, 0, 0]);
    }
    let s = scan(p);
    assert_eq!(kinds(&s), [Kind::Halo1Pc]);
    assert_eq!(s.sources[0].maps, ["a10"]);
    assert!(s.unknown.is_empty(), "{:?}", s.unknown);
}

#[test]
fn fingerprint_is_stable_and_changes_with_the_folder() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    write(&p.join("h1pc"), "a10.map", &head(b"daeh", 7));
    let before = scan(p).fingerprint();
    assert_eq!(before, scan(p).fingerprint());

    write(&p.join("h1pc"), "a30.map", &head(b"daeh", 7));
    let added = scan(p).fingerprint();
    assert_ne!(before, added);

    // A new unrecognised file is not a source.
    write(p, "readme.txt", b"hello");
    write(p, "junk.iso", b"x");
    assert_eq!(added, scan(p).fingerprint());

    // A disc appearing is.
    write(p, "h2.iso", &image(&[Node::File("default.xbe", xbe(HALO2_TITLE_ID))]));
    assert_ne!(added, scan(p).fingerprint());
}

#[test]
fn every_kind_has_a_slug_that_names_it_and_a_game() {
    for k in Kind::ALL {
        assert_eq!(Kind::from_slug(k.slug()), Some(k), "{k:?}");
    }
    assert_eq!(Kind::MapPack.game(), Game::Halo2);
    assert_eq!(Kind::Halo1Ce.game(), Game::Halo1);
    assert_eq!(Kind::from_slug("nope"), None);
}

#[test]
fn missing_folder_is_an_empty_scan() {
    let s = scan(Path::new("/nonexistent/h2-ark-test"));
    assert!(s.sources.is_empty() && s.unknown.is_empty());
}

/// `H2_DISC=disc/halo2.iso cargo xtask test -p cmd-ark -- --ignored`
#[test]
#[ignore = "reads the real disc folder named by H2_DISC"]
fn real_disc_folder() {
    let disc = std::env::var_os("H2_DISC").expect("set H2_DISC");
    let dir = Path::new(&disc).parent().unwrap();
    let s = scan(dir);
    for x in &s.sources {
        eprintln!("{:?} {} ({} maps, {} bytes)", x.kind, x.path.display(), x.maps.len(), x.bytes);
    }
    for u in &s.unknown {
        eprintln!("unknown {}: {}", u.path.display(), u.reason);
    }
    assert!(s.sources.iter().any(|x| x.kind == Kind::Halo2Xbox));
}
