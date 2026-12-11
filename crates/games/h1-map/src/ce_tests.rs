//! Custom Edition maps: invented maps and resource maps built in memory,
//! and `#[ignore]`d walks of the owner's maps in `$H1_CE_DIR`
//! (the PC-exclusive `dangercanyon.map` and `timberland.map`, and the
//! shared `bitmaps.map`, `sounds.map`, `loc.map`). `bloodgulch.map` is not
//! used: it is also a Halo 1 retail map.

use crate::bitmap::*;
use crate::testing::*;
use crate::*;

const SOUND: &str = "sound\\test\\beep";
const BITMAP: &str = "levels\\test\\tiny\\bitmaps\\floor";
const TEXT: &str = "ui\\test\\strings";
/// Bytes of an invented permutation's samples.
const SAMPLES: u32 = 0x10;

fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

/// An invented `snd!` header: one pitch range at address 0, as the map holds it.
fn sound_header() -> Vec<u8> {
    let mut h = vec![0u8; crate::SND_HEADER_LEN];
    put(&mut h, 0x98, 1);
    h
}

fn ce_map() -> Built {
    build_with_extra_tags(
        &Opts {
            ce: true,
            ..Default::default()
        },
        vec![
            Spec {
                group: b"snd!",
                parent: None,
                name: SOUND,
                data: Some(sound_header()),
            },
            // Tag 7, wholly in loc.map.
            Spec {
                group: b"ustr",
                parent: None,
                name: TEXT,
                data: None,
            },
        ],
    )
}

fn filler(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| seed.wrapping_add(i as u8)).collect()
}

/// `bitmaps.map` for the fixture: entry 3 the pixels, entry 4 the `bitm`
/// whose one image points at them. Returns the map and the pixels' offset.
fn bitmaps_map() -> (Vec<u8>, u32) {
    let build = |pixel_at: u32| {
        let mut blob = vec![0u8; IMAGES + BLOCK_LEN + IMAGE_LEN];
        put(&mut blob, IMAGES, 1);
        put(&mut blob, IMAGES + 4, (IMAGES + BLOCK_LEN) as u32);
        let e = IMAGES + BLOCK_LEN;
        put(&mut blob, e, BITM.0);
        put16(&mut blob, e + 4, 8);
        put16(&mut blob, e + 6, 8);
        put16(&mut blob, e + 8, 1);
        put16(&mut blob, e + 0xc, PixelFormat::A8R8G8B8.raw());
        put16(&mut blob, e + 0xe, FLAG_POWER_OF_TWO | FLAG_EXTERNAL);
        put(&mut blob, e + 0x18, pixel_at);
        put(&mut blob, e + 0x1c, 0x40);
        crate::testing::resource_map(
            ResourceKind::Bitmaps,
            &[
                ("a", filler(8, 1)),
                ("b", filler(8, 2)),
                ("c", filler(8, 3)),
                (&format!("{BITMAP}__pixels"), filler(0x40, 0x80)),
                (BITMAP, blob),
                ("e", filler(8, 5)),
            ],
        )
    };
    let (_, offs) = build(0);
    let (file, _) = build(offs[3]);
    (file, offs[3])
}

/// `sounds.map`: the samples of two permutations, then the sound's resource
/// (a header copy with a stale block address, then at address 0 one pitch
/// range, two permutations and mouth data for the first). Returns the map
/// and the samples' offset.
fn sounds_map() -> (Vec<u8>, u32) {
    const PERMS: usize = 0x48;
    const MOUTH: usize = PERMS + 2 * 0x7c;
    let build = |samples_at: u32| {
        let mut rest = vec![0u8; MOUTH + 4];
        put(&mut rest, 0x3c, 2);
        put(&mut rest, 0x40, PERMS as u32);
        for k in 0..2usize {
            let p = PERMS + k * 0x7c;
            put(&mut rest, p + 0x40, SAMPLES);
            put(&mut rest, p + 0x44, 1);
            put(&mut rest, p + 0x48, samples_at + SAMPLES * k as u32);
        }
        put(&mut rest, PERMS + 0x54, 4);
        put(&mut rest, PERMS + 0x60, MOUTH as u32);
        rest[MOUTH..].copy_from_slice(&[9, 8, 7, 6]);
        let mut blob = sound_header();
        put(&mut blob, 0x9c, 0x2d58038); // stale in the resource's copy
        blob.extend(rest);
        crate::testing::resource_map(
            ResourceKind::Sounds,
            &[
                (
                    &format!("{SOUND}__permutations"),
                    filler(2 * SAMPLES as usize, 0x40),
                ),
                (SOUND, blob),
            ],
        )
    };
    let (_, offs) = build(0);
    let (file, _) = build(offs[0]);
    (file, offs[0])
}

fn loc_map() -> Vec<u8> {
    let entries: Vec<(String, Vec<u8>)> = (0..8)
        .map(|i| {
            if i == 7 {
                (TEXT.to_string(), vec![7u8; 8])
            } else {
                (format!("f{i}"), vec![i as u8; 4])
            }
        })
        .collect();
    let refs: Vec<(&str, Vec<u8>)> = entries.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
    crate::testing::resource_map(ResourceKind::Loc, &refs).0
}

fn resources() -> ResourceMaps {
    ResourceMaps::from_bytes([
        (ResourceKind::Bitmaps, bitmaps_map().0),
        (ResourceKind::Sounds, sounds_map().0),
        (ResourceKind::Loc, loc_map()),
    ])
}

fn open() -> H1Map {
    H1Map::from_bytes(&ce_map().file)
        .unwrap()
        .with_resources(resources())
}

#[test]
fn a_custom_edition_map_reads_uncompressed() {
    let b = ce_map();
    let m = H1Map::from_bytes(&b.file).unwrap();
    assert_eq!(m.version(), Version::CustomEdition);
    assert_eq!(m.header().version, CE_VERSION);
    assert_eq!(m.metadata_base(), CE_METADATA_BASE);
    assert_eq!(m.bytes(), &b.file[..]);
    assert_eq!(m.index().len, 0x28);
    assert_eq!(m.tags().len(), 8);
    assert_eq!(m.scenario().group, Group::SCENARIO);
    // The Xbox maps are still Xbox.
    let x = build(&Opts::default());
    let m = H1Map::from_reader(std::io::Cursor::new(compress(&x.file))).unwrap();
    assert_eq!(m.version(), Version::Xbox);
    assert!(m.tags().iter().all(|t| t.resource.is_none()));
}

#[test]
fn indexed_tags_are_told_from_local_ones() {
    let m = open();
    let by = |n: &str| m.tags().iter().find(|t| t.name == n).unwrap();
    let bm = by(BITMAP);
    assert_eq!((bm.external, bm.resource, bm.data.is_none()), (true, Some(4), true));
    let text = by(TEXT);
    assert_eq!(text.resource, Some(7));
    assert!(by("ui\\test\\hud").data.is_some(), "the fixture's hmt is local");
    let snd = by(SOUND);
    assert_eq!((snd.external, snd.resource), (true, None));
    assert!(snd.data.is_some());
    assert!(by("levels\\test\\tiny\\shaders\\floor").data.is_some());
    assert_eq!(m.tag_data(text).unwrap(), &[7u8; 8]);
    assert!(matches!(
        m.tag_data(by("levels\\test\\tiny\\tiny_a")),
        Ok(b) if b == [1u8; 0x10]
    ));
}

#[test]
fn a_bitmap_in_bitmaps_map_reads_its_pixels_there() {
    let m = open();
    let tag = m.find(BITM, BITMAP).unwrap();
    let bm = Bitmap::read(&m, tag).unwrap();
    assert_eq!(bm.images.len(), 1);
    let img = &bm.images[0];
    assert!(img.external());
    assert_eq!((img.width, img.format), (8, PixelFormat::A8R8G8B8));
    let px = bm.pixels(&m, 0).unwrap();
    assert_eq!(px, &filler(0x40, 0x80)[..]);
    assert_eq!(m.image_pixels(img).unwrap(), px);
    assert_eq!(bitmaps_map().1, img.pixel_offset);
}

#[test]
fn a_sound_reads_its_blocks_and_samples_from_sounds_map() {
    let m = open();
    let tag = m.find(Group::SOUND, SOUND).unwrap();
    let h = m.read(tag.data_address, SND_HEADER_LEN).unwrap();
    let blocks = m.sound_blocks(tag).unwrap().expect("custom edition");
    let pr = Block::read(h, 0x98).unwrap();
    assert_eq!((pr.count, pr.address), (1, 0));
    let range = blocks.block(pr, 0x48).unwrap();
    let perms = blocks.block(Block::read(range, 0x3c).unwrap(), 0x7c).unwrap();
    assert_eq!(perms.len(), 2 * 0x7c);
    for (k, p) in perms.chunks_exact(0x7c).enumerate() {
        let (size, flags, offset) = (
            u32_at(p, 0x40).unwrap(),
            u32_at(p, 0x44).unwrap(),
            u32_at(p, 0x48).unwrap(),
        );
        assert_eq!((size, flags & 1), (SAMPLES, 1));
        let got = m.resource_bytes(ResourceKind::Sounds, offset, size).unwrap();
        assert_eq!(got, &filler(2 * SAMPLES as usize, 0x40)[SAMPLES as usize * k..][..SAMPLES as usize]);
    }
    let mouth = Block {
        count: u32_at(&perms[..0x7c], 0x54).unwrap(),
        address: u32_at(&perms[..0x7c], 0x60).unwrap(),
    };
    assert_eq!(blocks.block(mouth, 1).unwrap(), &[9, 8, 7, 6]);
}

#[test]
fn xbox_sound_blocks_are_in_the_tag_data() {
    let x = build(&Opts::default());
    let m = H1Map::from_decompressed(x.file).unwrap();
    assert!(m.sound_blocks(m.scenario()).unwrap().is_none());
}

#[test]
fn a_map_without_its_resource_maps_says_which() {
    let m = H1Map::from_bytes(&ce_map().file).unwrap();
    let tag = m.find(BITM, BITMAP).unwrap();
    let e = Bitmap::read(&m, tag).unwrap_err().to_string();
    assert!(e.contains("bitmaps.map"), "{e}");
    let e = m.sound_blocks(m.find(Group::SOUND, SOUND).unwrap()).unwrap_err();
    assert!(e.to_string().contains("sounds.map"), "{e}");
}

#[test]
fn a_map_counts_the_tags_each_resource_map_holds() {
    let m = H1Map::from_bytes(&ce_map().file).unwrap();
    assert_eq!(
        m.resource_tags(),
        [
            (ResourceKind::Bitmaps, 1),
            (ResourceKind::Sounds, 1),
            (ResourceKind::Loc, 1)
        ]
    );
    let x = build(&Opts::default());
    let m = H1Map::from_decompressed(x.file).unwrap();
    assert!(m.resource_tags().is_empty(), "an Xbox map uses none");
}

#[test]
fn a_resource_map_missing_from_its_folder_is_named_with_what_it_holds() {
    let d = std::env::temp_dir().join(format!("h1_map-no-loc-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("bitmaps.map"), bitmaps_map().0).unwrap();
    std::fs::write(d.join("sounds.map"), sounds_map().0).unwrap();
    let m = H1Map::from_bytes(&ce_map().file)
        .unwrap()
        .with_resources(ResourceMaps::dir(&d));
    let bitmap = Bitmap::read(&m, m.find(BITM, BITMAP).unwrap()).map(|_| ());
    let text = m.tags().iter().find(|t| t.name == TEXT).unwrap();
    let e = m.tag_data(text).map(|_| ()).unwrap_err().to_string();
    let direct = ResourceMaps::dir(&d).get(ResourceKind::Loc).map(|_| ()).unwrap_err().to_string();
    let _ = std::fs::remove_dir_all(&d);
    assert!(bitmap.is_ok(), "{bitmap:?}");
    assert!(e.contains("loc.map is not there") && e.contains("no inline copy has it"), "{e}");
    // The same tag is named as a text no source has; a bitmap is not text.
    let missing = m.missing_text(text).expect("no source has the text");
    assert!(missing.contains("no inline copy has it"), "{missing}");
    assert_eq!(m.missing_text(m.find(BITM, BITMAP).unwrap()), None);
    assert!(direct.contains("no loc.map in "), "{direct}");
    assert!(direct.contains("text tags (font, ustr, hmt)"), "{direct}");
}

/// The tag stores index 7 into loc.map; this loc.map holds the tag's path
/// at index 2 and something else at 7: the path wins.
#[test]
fn a_resource_held_tag_is_found_by_its_path_not_its_index() {
    let entries: Vec<(String, Vec<u8>)> = (0..8)
        .map(|i| match i {
            2 => (TEXT.to_string(), vec![2u8; 8]),
            _ => (format!("other{i}"), vec![i as u8; 4]),
        })
        .collect();
    let refs: Vec<(&str, Vec<u8>)> = entries.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
    let loc = crate::testing::resource_map(ResourceKind::Loc, &refs).0;
    let m = H1Map::from_bytes(&ce_map().file)
        .unwrap()
        .with_resources(ResourceMaps::from_bytes([(ResourceKind::Loc, loc)]));
    let text = m.tags().iter().find(|t| t.name == TEXT).unwrap();
    assert_eq!(text.resource, Some(7));
    assert_eq!(m.tag_data(text).unwrap(), &[2u8; 8]);
    // A bitmap whose path the bitmaps.map lacks is a named error, never
    // the resource at its index.
    let shifted = crate::testing::resource_map(
        ResourceKind::Bitmaps,
        &(0..6).map(|i| ("not it", vec![i as u8; 4])).collect::<Vec<_>>(),
    )
    .0;
    let m = m.with_resources(ResourceMaps::from_bytes([(ResourceKind::Bitmaps, shifted)]));
    let e = m.tag_data(m.find(BITM, BITMAP).unwrap()).unwrap_err().to_string();
    assert!(e.contains(BITMAP) && e.contains("no resource by that path"), "{e}");
}

/// Without a loc.map, a text tag is the first donor's inline copy of the
/// same group and path; with none holding it, a named error.
#[test]
fn a_text_tag_without_loc_map_comes_from_a_donors_inline_copy() {
    let donor = build_with_extra_tags(
        &Opts {
            ce: true,
            ..Default::default()
        },
        vec![Spec {
            group: b"ustr",
            parent: None,
            name: TEXT,
            data: Some(vec![5u8; 0x10]),
        }],
    );
    let donor = H1Map::from_bytes(&donor.file).unwrap();
    let donors = std::sync::Arc::new(vec![TextDonor {
        label: "h1pc/ui.map".into(),
        map: donor,
    }]);
    let res = ResourceMaps::from_bytes([
        (ResourceKind::Bitmaps, bitmaps_map().0),
        (ResourceKind::Sounds, sounds_map().0),
    ]);
    let m = H1Map::from_bytes(&ce_map().file)
        .unwrap()
        .with_resources(res.clone().with_text_donors(donors));
    let text = m.tags().iter().find(|t| t.name == TEXT).unwrap();
    assert!(m.tag_data(text).unwrap().starts_with(&[5u8; 0x10]));
    assert_eq!(m.missing_text(text), None);
    let (space, at) = m.tag_view(text).unwrap();
    assert_eq!(space.at(at, 4).unwrap(), &[5u8; 4]);
    let r = m.resource_report();
    assert!(r.unresolved.is_empty(), "{r:?}");
    assert!(r.resolved.contains(&("h1pc/ui.map (inline)".to_string(), 1)), "{r:?}");
    assert!(r.line().ends_with("0 unresolved"), "{}", r.line());

    let alone = H1Map::from_bytes(&ce_map().file).unwrap().with_resources(res);
    let e = alone.tag_data(text).unwrap_err().to_string();
    assert!(e.contains(TEXT) && e.contains("no inline copy has it"), "{e}");
    let r = alone.resource_report();
    assert_eq!(r.unresolved.len(), 1, "{r:?}");
    assert!(r.menu_text.is_empty(), "{r:?}");
}

/// Halo PC's shell menu text is the `ui\shell\` folder; a level's own text is not.
#[test]
fn pc_menu_text_is_the_shell_folder() {
    use crate::reader::is_pc_menu_name;
    for n in [
        "ui\\shell\\solo_game\\pause_game\\pause_game_options",
        "UI\\Shell\\multiplayer_game\\pause_game\\pause_game_options",
        "ui\\shell\\multiplayer_game\\slayer_edit\\var_kill_penalty",
    ] {
        assert!(is_pc_menu_name(n), "{n}");
    }
    for n in [TEXT, "ui\\hud\\hud messages", "ui\\shellfish"] {
        assert!(!is_pc_menu_name(n), "{n}");
    }
    let m = H1Map::from_bytes(&ce_map().file).unwrap();
    assert!(!m.is_pc_menu_text(m.tags().iter().find(|t| t.name == TEXT).unwrap()));
}

#[test]
fn a_resource_map_is_checked() {
    let (good, _) = bitmaps_map();
    assert!(ResourceMap::parse(ResourceKind::Bitmaps, good.clone()).is_ok());
    let e = ResourceMap::parse(ResourceKind::Sounds, good.clone()).unwrap_err();
    assert!(matches!(e, Error::Invalid(_)), "{e}");
    let mut bad = good.clone();
    put(&mut bad, 0xc, 0x2_0000);
    assert!(ResourceMap::parse(ResourceKind::Bitmaps, bad).is_err());
    let cut = good[..good.len() - 4].to_vec();
    assert!(ResourceMap::parse(ResourceKind::Bitmaps, cut).is_err());
    let r = ResourceMap::parse(ResourceKind::Bitmaps, good).unwrap();
    assert_eq!(r.resources().len(), 6);
    assert_eq!(r.find("LEVELS\\test\\tiny\\bitmaps\\FLOOR"), Some(4));
    assert!(r.resource(6).is_err());
    assert!(r.range(u32::MAX, 8).is_err());
}

#[test]
fn a_pixel_range_past_the_resource_map_is_refused() {
    let m = open();
    let tag = m.find(BITM, BITMAP).unwrap();
    let mut bm = Bitmap::read(&m, tag).unwrap();
    bm.images[0].pixel_size = 0x1000_0000;
    assert!(matches!(bm.pixels(&m, 0), Err(Error::Bounds { .. })));
}

#[test]
fn pc_retail_and_short_maps_stay_refused() {
    let mut v = ce_map().file;
    put(&mut v, 4, PC_RETAIL_VERSION);
    let e = H1Map::from_decompressed(v).unwrap_err();
    assert!(matches!(&e, Error::Unsupported(m) if m.contains("retail Halo PC")), "{e}");
    let mut v = ce_map().file;
    let n = v.len();
    v.truncate(n - 1);
    assert!(H1Map::from_bytes(&v).is_err());
}

#[test]
fn trailing_bytes_after_a_custom_edition_map_are_ignored() {
    let b = ce_map();
    let mut v = b.file.clone();
    v.extend([0xee; 16]);
    assert_eq!(H1Map::from_bytes(&v).unwrap().bytes(), &b.file[..]);
}

// The owner's Custom Edition maps, from `$H1_CE_DIR`.

fn ce_dir() -> std::path::PathBuf {
    std::env::var_os("H1_CE_DIR")
        .map(Into::into)
        .expect("H1_CE_DIR names the directory of the Custom Edition maps")
}

/// Walks every tag of one real map and reads what a converter reads.
fn walk(name: &str) {
    let dir = ce_dir();
    let m = H1Map::open_ce(dir.join(name), &dir).unwrap();
    assert_eq!(m.version(), Version::CustomEdition, "{name}");
    assert_eq!(m.metadata_base(), CE_METADATA_BASE, "{name}");
    assert!(!m.tags().is_empty());
    assert!(!m.structure_bsps().unwrap().is_empty(), "{name}");
    assert!(m.index().vertex_data() > 0 && m.index().index_data() > 0);

    let (mut tags, mut local, mut text) = (0, 0, 0);
    let (mut images, mut pixel_bytes, mut external) = (0usize, 0usize, 0usize);
    let (mut sounds, mut perms, mut sample_bytes, mut mouth) = (0usize, 0usize, 0usize, 0usize);
    for t in m.tags() {
        tags += 1;
        match &t.group.to_string()[..] {
            "bitm" => {
                let bm = Bitmap::read(&m, t).unwrap_or_else(|e| panic!("{name}: {}: {e}", t.name));
                assert!(!bm.images.is_empty(), "{}", t.name);
                for i in 0..bm.images.len() {
                    let px = bm.pixels(&m, i).unwrap();
                    assert!(!px.is_empty(), "{}", t.name);
                    pixel_bytes += px.len();
                    images += 1;
                    external += usize::from(bm.images[i].external());
                }
            }
            "snd!" => {
                sounds += 1;
                let h = m.read(t.data_address, SND_HEADER_LEN).unwrap();
                let blocks = m.sound_blocks(t).unwrap().unwrap();
                let pr = Block::read(h, 0x98).unwrap();
                assert!(pr.count > 0, "{}", t.name);
                for r in blocks.block(pr, 0x48).unwrap().chunks_exact(0x48) {
                    let ps = blocks.block(Block::read(r, 0x3c).unwrap(), 0x7c).unwrap();
                    assert!(!ps.is_empty(), "{}", t.name);
                    for p in ps.chunks_exact(0x7c) {
                        let (size, flags, at) = (
                            u32_at(p, 0x40).unwrap(),
                            u32_at(p, 0x44).unwrap(),
                            u32_at(p, 0x48).unwrap(),
                        );
                        let bytes = if flags & 1 != 0 {
                            m.resource_bytes(ResourceKind::Sounds, at, size).unwrap()
                        } else {
                            &m.bytes()[at as usize..][..size as usize]
                        };
                        assert_eq!(bytes.len(), size as usize);
                        perms += 1;
                        sample_bytes += bytes.len();
                        let ms = u32_at(p, 0x54).unwrap();
                        if ms > 0 {
                            let block = Block { count: ms, address: u32_at(p, 0x60).unwrap() };
                            assert_eq!(blocks.block(block, 1).unwrap().len(), ms as usize);
                            mouth += 1;
                        }
                    }
                }
            }
            "font" | "ustr" | "hmt " => {
                assert!(t.resource.is_some(), "{}", t.name);
                assert!(!m.tag_data(t).unwrap().is_empty(), "{}", t.name);
                text += 1;
            }
            // A structure BSP's data is its own region, read with `structure_bsps`.
            "sbsp" => {}
            _ => {
                assert!(!t.external, "{}: {}", name, t.name);
                m.tag_data(t).unwrap_or_else(|e| panic!("{name}: {} {}: {e}", t.group, t.name));
                local += 1;
            }
        }
    }
    eprintln!(
        "{name}: {tags} tags ({local} local, {text} text), {images} images ({external} external, \
         {pixel_bytes} B), {sounds} sounds, {perms} permutations ({sample_bytes} B, {mouth} with mouth)"
    );
    for n in [tags, local, text, images, pixel_bytes, sounds, perms, sample_bytes] {
        assert!(n > 0, "{name}: a count is zero");
    }
    assert_eq!(external, images, "every CE bitmap's pixels are in bitmaps.map");
}

#[test]
#[ignore = "needs the Custom Edition maps in $H1_CE_DIR"]
fn timberland_reads_every_tag_pixel_and_permutation() {
    walk("timberland.map");
}

#[test]
#[ignore = "needs the Custom Edition maps in $H1_CE_DIR"]
fn dangercanyon_reads_every_tag_pixel_and_permutation() {
    walk("dangercanyon.map");
}

#[test]
#[ignore = "needs the Custom Edition maps in $H1_CE_DIR"]
fn the_resource_maps_name_the_tags_that_point_into_them() {
    let dir = ce_dir();
    let m = H1Map::open(dir.join("dangercanyon.map")).unwrap();
    for t in m.tags().iter().filter(|t| t.resource.is_some()) {
        let kind = ResourceKind::of_group(t.group).unwrap();
        let map = m.resources().get(kind).unwrap();
        assert_eq!(map.resource(t.resource.unwrap()).unwrap().name, t.name);
    }
    for t in m.tags().iter().filter(|t| t.group == Group::SOUND) {
        assert!(m.resources().get(ResourceKind::Sounds).unwrap().find(&t.name).is_some());
    }
}

/// Yoyorast Island V2, a protected community map: `h1pcce` beside
/// `$H1_CE_DIR`, read with that folder's resource maps. Every group comes
/// back (docs/games/h1/assets/map-format.md, "Protected maps"), and every
/// bitmap, the 141 local ones put back by reference among them, reads.
#[test]
#[ignore = "needs the Custom Edition maps in $H1_CE_DIR and h1pcce beside it"]
fn yoyorast_island_v2_gets_every_group_back_and_its_bitmaps_read() {
    let dir = ce_dir();
    let file = dir.join("../h1pcce/Yoyorast Island V2.map");
    let m = H1Map::open_ce(&file, &dir).unwrap();
    let p = m.protection().expect("a protected map");
    eprintln!("{}", p.line());
    assert_eq!(p.regrouped.len(), 1300);
    assert!(p.unknown.is_empty());
    assert_eq!(p.renamed.len(), 1838);
    assert_eq!(m.scenario().group, Group::SCENARIO);
    assert_eq!(m.structure_bsps().unwrap().len(), 1);
    for t in m.tags() {
        assert!(crate::protect::is_group(t.group), "{} {}", t.id, t.group);
        if t.group == BITM {
            let bm = Bitmap::read(&m, t).unwrap_or_else(|e| panic!("{} {}: {e}", t.id, t.name));
            for i in 0..bm.images.len() {
                bm.pixels(&m, i).unwrap_or_else(|e| panic!("{} {}: {e}", t.id, t.name));
            }
        }
    }
}
