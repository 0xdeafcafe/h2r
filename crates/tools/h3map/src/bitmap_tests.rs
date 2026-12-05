//! Tests of [`crate::bitmap`] and [`crate::texel`] on invented images, then
//! every Guardian bitmap on the owner's disc.

use super::*;
use crate::resource::{Page, ResourceEntry, Segment};
use crate::tests::iso_path;
use crate::xenos::{self, LevelPlan};

/// An invented image.
fn image(kind: Kind, format: Format, w: u32, h: u32, mips: u32) -> Image {
    Image {
        width: w,
        height: h,
        depth: 1,
        kind,
        format,
        more_flags: 0x3e,
        curve: 0,
        flags: 3,
        mip_count: mips,
        low_offset: 0,
        low_size: 0,
        high_offset: 0,
        high_size: 0,
        interleaved: (-1, 0),
    }
}

/// Block data that tells blocks, levels and faces apart.
fn blocks(len: usize, seed: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 7 + seed * 41 + i / 5) as u8).collect()
}

/// The chain of `img` as the 360 stores it: for each planned level, a block
/// image of [`blocks`] tiled into the level's surface, bytes in big-endian
/// order. Returns the chain and each level's blocks in the usual order.
fn chain(img: &Image, first: u32) -> (Vec<u8>, Vec<Vec<u8>>) {
    let shape = img.format.shape();
    let plan = xenos::plan_levels(shape, img.width, img.height, img.mip_count, first);
    let end = plan.iter().map(|p: &LevelPlan| p.offset + xenos::surface_bytes(p.pitch, 32, shape.bytes)).max().unwrap_or(0);
    let mut bytes = vec![0xcd; end + 64];
    let mut native = Vec::new();
    for p in &plan {
        let (bw, bh) = (p.blocks_wide(shape), p.blocks_high(shape));
        let rows = blocks(bw as usize * bh as usize * shape.bytes, p.level as usize);
        let mut stored = rows.clone();
        native_order(img.format, &mut stored);
        xenos::tile(&mut bytes, p.offset, p.at, bw, p.pitch, shape.bytes, &stored);
        native.push(rows);
    }
    (bytes, native)
}

#[test]
fn format_numbers_round_trip_and_names_are_unique() {
    let mut names = std::collections::HashSet::new();
    let mut n = 0;
    for raw in 0..64 {
        if let Some(f) = Format::from_raw(raw) {
            assert_eq!(f.raw() as i64, raw);
            assert!(names.insert(f.name()), "{} twice", f.name());
            n += 1;
        }
    }
    assert_eq!(n, 32);
    assert!(Format::from_raw(5).is_none() && Format::from_raw(40).is_none());
}

#[test]
fn shapes_match_the_formats() {
    assert_eq!(Format::Dxt1.shape(), Shape { block: 4, bytes: 8 });
    assert_eq!(Format::Dxn.shape(), Shape { block: 4, bytes: 16 });
    assert_eq!(Format::Ctx1.shape(), Shape { block: 4, bytes: 8 });
    assert_eq!(Format::A8R8G8B8.shape(), Shape { block: 1, bytes: 4 });
    assert_eq!(Format::AbgrFp16.shape(), Shape { block: 1, bytes: 8 });
    assert!(!Format::Y8.is_block() && Format::Dxt5A.is_block());
}

/// A DXT1 image with mips, all in the required data, comes out level by level
/// as the blocks that were put in, through plain surfaces and the mip tail.
#[test]
fn a_2d_chain_in_the_required_data_untiles_level_by_level() {
    let img = image(Kind::D2, Format::Dxt1, 128, 64, 5);
    let (bytes, native) = chain(&img, 0);
    let levels = img.levels(Some(&bytes), None).unwrap();
    assert_eq!(levels.len(), native.len());
    // 128x64, wide: levels 0 and 1 have surfaces, 2 (32x16) to 4 share the tail.
    assert!(levels.len() >= 5, "{} levels", levels.len());
    for (l, want) in levels.iter().zip(&native) {
        assert_eq!(&l.data, want, "level {}", l.level);
        assert_eq!((l.width, l.height), ((128u32 >> l.level).max(1), (64u32 >> l.level).max(1)));
    }
    assert_eq!(levels[0].level, 0);
}

/// With high resolution data, level 0 is read from it and the chain starts
/// at level 1.
#[test]
fn high_resolution_data_gives_level_zero() {
    let img = image(Kind::D2, Format::Dxt5, 64, 64, 3);
    let (low, native) = chain(&img, 1);
    let one = image(Kind::D2, Format::Dxt5, 64, 64, 0);
    let (high, base) = chain(&one, 0);
    let levels = img.levels(Some(&low), Some(&high)).unwrap();
    assert_eq!(levels[0].level, 0);
    assert_eq!(levels[0].data, base[0]);
    assert_eq!(levels[1].level, 1);
    assert_eq!(levels[1].data, native[0]);
    assert_eq!(levels.len(), 1 + native.len());
    // The high data alone is enough for a texture with no mips.
    assert_eq!(one.levels(None, Some(&high)).unwrap().len(), 1);
    // The low data is not optional when levels follow.
    assert!(img.levels(None, Some(&high)).is_err());
}

/// An uncompressed texel image has its texels reversed from the 360's word
/// order, and a texel decodes to its channels.
#[test]
fn an_uncompressed_image_reads_big_endian_texels() {
    let img = image(Kind::D2, Format::A8R8G8B8, 4, 2, 0);
    let shape = img.format.shape();
    let plan = xenos::plan_levels(shape, 4, 2, 0, 0);
    let mut bytes = vec![0u8; 4096];
    // Texel (1, 0): A=0x11 R=0x22 G=0x33 B=0x44, stored A, R, G, B.
    xenos::tile(&mut bytes, 0, (1, 0), 1, plan[0].pitch, 4, &[0x11, 0x22, 0x33, 0x44]);
    let l = &img.levels(Some(&bytes), None).unwrap()[0];
    assert_eq!(&l.data[4..8], &[0x44, 0x33, 0x22, 0x11]);
    assert_eq!(&l.to_rgba8().unwrap()[4..8], &[0x22, 0x33, 0x44, 0x11]);
}

/// A cube map's faces follow each other, one padded surface apiece.
/// A face smaller than one 32-block tile (32 x 32 texels of DXT5 is 8 x 8
/// blocks of 16 bytes) is still one padded tiled surface per face.
#[test]
fn a_cube_face_smaller_than_a_tile_untiles() {
    let img = image(Kind::Cube, Format::Dxt5, 32, 32, 0);
    let shape = img.format.shape();
    let plan = xenos::plan_levels(shape, 32, 32, 0, 0)[0];
    assert_eq!(plan.pitch, 32);
    let stride = xenos::surface_bytes(plan.pitch, 8, shape.bytes);
    let mut bytes = vec![0u8; stride * 6];
    let mut want = Vec::new();
    for face in 0..6 {
        let rows = blocks(8 * 8 * 16, face);
        let mut stored = rows.clone();
        native_order(Format::Dxt5, &mut stored);
        xenos::tile(&mut bytes, stride * face, (0, 0), 8, plan.pitch, 16, &stored);
        want.push(rows);
    }
    let levels = img.levels(Some(&bytes), None).unwrap();
    assert_eq!(levels.len(), 6);
    for (i, l) in levels.iter().enumerate() {
        assert_eq!(l.data, want[i], "face {i}");
    }
}

/// An image without the tiled flag is plain rows in a resource of exactly its
/// size, whatever its size or format (a 256 x 1 strip tiled would need 28 KB).
#[test]
fn an_image_without_the_tiled_flag_is_plain_rows() {
    for (format, w, h) in [(Format::A8R8G8B8, 256u32, 1u32), (Format::A8R8G8B8, 32, 31), (Format::Dxt1, 256, 1), (Format::Dxt5, 64, 32), (Format::Dxt5, 148, 20)] {
        let mut img = image(Kind::D2, format, w, h, 0);
        img.more_flags &= !MORE_TILED;
        assert!(!img.is_tiled());
        let s = format.shape();
        let len = (w.div_ceil(s.block) * h.div_ceil(s.block)) as usize * s.bytes;
        let bytes = blocks(len, 3);
        let levels = img.levels(Some(&bytes), None).unwrap();
        assert_eq!(levels.len(), 1);
        let mut want = bytes.clone();
        native_order(format, &mut want);
        assert_eq!(levels[0].data, want, "{} {w}x{h}", format.name());
        // One byte short is a bounds error, not a zero fill.
        assert!(matches!(img.levels(Some(&bytes[..len - 1]), None), Err(Error::Bounds { .. })));
    }
    // With the flag, the same small size is a tiled surface.
    assert!(image(Kind::D2, Format::Dxt5, 64, 32, 0).is_tiled());
}

#[test]
fn a_cube_gives_six_faces_of_its_base_level() {
    let img = image(Kind::Cube, Format::Dxt1, 64, 64, 6);
    let shape = img.format.shape();
    let plan = xenos::plan_levels(shape, 64, 64, 0, 0)[0];
    let stride = xenos::surface_bytes(plan.pitch, 16, shape.bytes);
    let mut bytes = vec![0u8; stride * 6];
    let mut want = Vec::new();
    for face in 0..6 {
        let rows = blocks(16 * 16 * 8, face);
        let mut stored = rows.clone();
        native_order(Format::Dxt1, &mut stored);
        xenos::tile(&mut bytes, stride * face, (0, 0), 16, plan.pitch, 8, &stored);
        want.push(rows);
    }
    let levels = img.levels(Some(&bytes), None).unwrap();
    assert_eq!(levels.len(), 6);
    for (i, l) in levels.iter().enumerate() {
        assert_eq!((l.face, l.level), (i as u32, 0));
        assert_eq!(l.data, want[i]);
    }
    // An array is slices of the same layout; a volume is refused by name.
    let mut array = img.clone();
    array.kind = Kind::Array;
    array.depth = 2;
    assert_eq!(array.levels(Some(&bytes), None).unwrap().len(), 2);
    let mut volume = img.clone();
    volume.kind = Kind::D3;
    assert!(matches!(volume.levels(Some(&bytes), None), Err(Error::Unsupported(_))));
}

#[test]
fn short_pixel_data_is_an_error() {
    let img = image(Kind::D2, Format::Dxt1, 64, 64, 0);
    let (bytes, _) = chain(&img, 0);
    assert!(matches!(img.levels(Some(&bytes[..1000]), None), Err(Error::Bounds { .. })));
    let mut cube = img.clone();
    cube.kind = Kind::Cube;
    assert!(cube.levels(Some(&bytes), None).is_err(), "six faces do not fit one");
}

fn level(format: Format, w: u32, h: u32, data: &[u8]) -> Level {
    Level { level: 0, face: 0, width: w, height: h, format, data: data.to_vec() }
}

#[test]
fn dxt1_decodes_its_four_colours() {
    // Endpoints red and blue, codes 0, 1, 2, 3 across the first row.
    let mut b = vec![0x00, 0xf8, 0x1f, 0x00];
    b.extend_from_slice(&0xe4u32.to_le_bytes());
    let px = level(Format::Dxt1, 4, 4, &b).to_rgba8().unwrap();
    assert_eq!(&px[0..4], &[255, 0, 0, 255]);
    assert_eq!(&px[4..8], &[0, 0, 255, 255]);
    assert_eq!(&px[8..12], &[170, 0, 85, 255]);
    assert_eq!(&px[12..16], &[85, 0, 170, 255]);
    // c0 <= c1: code 3 is transparent black.
    let mut t = vec![0x1f, 0x00, 0x00, 0xf8];
    t.extend_from_slice(&0xc0u32.to_le_bytes());
    let px = level(Format::Dxt1, 4, 4, &t).to_rgba8().unwrap();
    assert_eq!(&px[12..16], &[0, 0, 0, 0]);
}

#[test]
fn bc4_alpha_and_normals_decode() {
    // 255 -> 0: code 2 is 218, code 7 is 36.
    let bc4 = [255u8, 0, 2 | (7 << 3), 0, 0, 0, 0, 0];
    let px = level(Format::Dxt5AMono, 4, 4, &bc4).to_rgba8().unwrap();
    assert_eq!(&px[0..4], &[218, 218, 218, 255]);
    assert_eq!(&px[4..8], &[36, 36, 36, 255]);
    let px = level(Format::Dxt5AAlpha, 4, 4, &bc4).to_rgba8().unwrap();
    assert_eq!(&px[0..4], &[255, 255, 255, 218]);
    // Two blocks: x then y.
    let mut dxn = bc4.to_vec();
    dxn.extend_from_slice(&[0, 255, 1, 0, 0, 0, 0, 0]);
    let px = level(Format::Dxn, 4, 4, &dxn).to_rgba8().unwrap();
    assert_eq!(&px[0..4], &[218, 255, 0, 255]);
    let px = level(Format::DxnMonoAlpha, 4, 4, &dxn).to_rgba8().unwrap();
    assert_eq!(&px[0..4], &[218, 218, 218, 255]);
    // CTX1: endpoints (0, 255) and (255, 0); code 2 is a third of the way.
    let mut ctx = vec![0u8, 255, 255, 0];
    ctx.extend_from_slice(&2u32.to_le_bytes());
    let px = level(Format::Ctx1, 4, 4, &ctx).to_rgba8().unwrap();
    assert_eq!(&px[0..4], &[85, 170, 0, 255]);
}

#[test]
fn dxt3_and_dxt5_take_their_alpha_from_the_first_half() {
    let mut b = vec![0u8; 16];
    b[0] = 0xf0; // DXT3: texel 0 alpha 0, texel 1 alpha 15 -> 255
    b[8..12].copy_from_slice(&[0, 0, 0, 0]);
    let px = level(Format::Dxt3, 4, 4, &b).to_rgba8().unwrap();
    assert_eq!((px[3], px[7]), (0, 255));
    // DXT5 with equal endpoints 128 and code 0 everywhere.
    let mut b = vec![0u8; 16];
    b[0] = 128;
    b[1] = 128;
    let px = level(Format::Dxt5, 4, 4, &b).to_rgba8().unwrap();
    assert!(px.chunks(4).all(|t| t[3] == 128));
}

#[test]
fn small_formats_decode() {
    assert_eq!(level(Format::A4R4G4B4, 1, 1, &[0x23, 0xf1]).to_rgba8().unwrap(), [17, 34, 51, 255]);
    assert_eq!(level(Format::R5G6B5, 1, 1, &[0x00, 0xf8]).to_rgba8().unwrap(), [255, 0, 0, 255]);
    assert_eq!(level(Format::A1R5G5B5, 2, 1, &[0xff, 0xff, 0x1f, 0x00]).to_rgba8().unwrap(), [255, 255, 255, 255, 0, 0, 255, 0]);
    assert_eq!(level(Format::A8, 1, 1, &[7]).to_rgba8().unwrap(), [255, 255, 255, 7]);
    assert_eq!(level(Format::Y8, 1, 1, &[7]).to_rgba8().unwrap(), [7, 7, 7, 255]);
    assert_eq!(level(Format::Ay8, 1, 1, &[7]).to_rgba8().unwrap(), [7, 7, 7, 7]);
    assert_eq!(level(Format::A8Y8, 1, 1, &[9, 7]).to_rgba8().unwrap(), [9, 9, 9, 7]);
    // Half floats: 1.0 and 0.5, then values outside 0..1 clamp.
    let h = [0x00, 0x3c, 0x00, 0x38, 0x00, 0x40, 0x00, 0xbc];
    assert_eq!(level(Format::AbgrFp16, 1, 1, &h).to_rgba8().unwrap(), [255, 128, 255, 0]);
}

#[test]
fn unsupported_formats_and_bad_lengths_are_errors() {
    assert!(matches!(level(Format::V8U8, 1, 1, &[0, 0]).to_rgba8(), Err(Error::Unsupported(_))));
    assert!(matches!(level(Format::A2R10G10B10, 1, 1, &[0; 4]).to_rgba8(), Err(Error::Unsupported(_))));
    assert!(level(Format::Dxt1, 4, 4, &[0; 7]).to_rgba8().is_err());
}

/// A bitmap of two images, one with high resolution data, in one resource
/// segment; an interleaved one in another.
fn located() -> (Bitmap, Zone, Play, TagId) {
    let tag = TagId::new(7, 0xe100);
    let mut high = image(Kind::D2, Format::Dxt1, 64, 64, 3);
    high.low_offset = 0x40;
    high.high_offset = 0x20;
    high.high_size = 0x2000;
    let plain = image(Kind::D2, Format::A8, 8, 8, 0);
    let mut inter = image(Kind::D2, Format::Dxn, 8, 8, 0);
    inter.more_flags |= MORE_INTERLEAVED;
    inter.interleaved = (0, 1);
    let bm = Bitmap {
        usage: 0,
        flags: 0,
        sequences: Vec::new(),
        images: vec![high, plain, inter],
        hardware: vec![0xe1630000, 0xe1630001, 0xe1630001],
        interleaved: vec![0xe1630002],
    };
    let entry = |parent: TagId, segment: i16| ResourceEntry { parent, type_index: 0, flags: 2, words: [0; 3], bits: 0, segment, root: 0, fixups: (0, 0), definition_fixups: (0, 0) };
    let zone = Zone { types: Vec::new(), resources: vec![entry(tag, 0), entry(tag, 1), entry(tag, 1), entry(TagId::new(9, 1), 0)], definitions: None };
    let seg = |req: (i16, i32), opt: (i16, i32)| {
        let mut raw = [0u8; 16];
        raw[0..2].copy_from_slice(&req.0.to_be_bytes());
        raw[2..4].copy_from_slice(&opt.0.to_be_bytes());
        raw[4..8].copy_from_slice(&req.1.to_be_bytes());
        raw[8..12].copy_from_slice(&opt.1.to_be_bytes());
        raw[12..].copy_from_slice(&[0xff; 4]);
        Segment::parse(raw)
    };
    let play = Play { externals: Vec::new(), pages: Vec::<Page>::new(), segments: vec![seg((2, 0x1000), (5, 0x300)), seg((3, 0), (-1, -1))], sizes: Vec::new() };
    (bm, zone, play, tag)
}

#[test]
fn locate_follows_the_datum_to_the_segment() {
    let (bm, zone, play, tag) = located();
    assert_eq!(
        bm.locate(&zone, &play, tag, 0).unwrap(),
        Location { low: Some(Span { page: 2, offset: 0x1000 }), high: Some(Span { page: 5, offset: 0x300 }) }
    );
    // The image's own offsets (0x40, 0x20) are its place before the split: not added.
    // No high resolution pixels: the optional data is not looked at.
    assert_eq!(bm.locate(&zone, &play, tag, 1).unwrap(), Location { low: Some(Span { page: 3, offset: 0 }), high: None });
    // An interleaved image is refused by name.
    assert!(matches!(bm.locate(&zone, &play, tag, 2), Err(Error::Unsupported(_))));
}

#[test]
fn locate_refuses_what_does_not_add_up() {
    let (mut bm, zone, play, tag) = located();
    // Another tag's resource.
    assert!(bm.locate(&zone, &play, TagId::new(8, 1), 0).is_err());
    bm.hardware[1] = 0xe1630003;
    assert!(bm.locate(&zone, &play, tag, 1).is_err(), "resource 3 belongs to another tag");
    // A datum past the table, an image past the images.
    bm.hardware[1] = 0xe1630040;
    assert!(bm.locate(&zone, &play, tag, 1).is_err());
    assert!(bm.locate(&zone, &play, tag, 9).is_err());
    // High resolution pixels and no optional data.
    let (mut bm, zone, play, tag) = located();
    bm.images[1].high_size = 16;
    assert!(bm.locate(&zone, &play, tag, 1).is_err());
    // Neither kind of datum.
    bm.hardware.clear();
    assert!(bm.resource_datum(0).is_err());
}

// ---------------------------------------------------------------------------
// The owner's disc.

/// Every bitmap of Guardian: each image is located, untiled and decoded. The
/// census of formats, types and levels is printed.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_every_guardian_bitmap_decodes() {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut set = crate::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap();
    let play = set.main.play().unwrap();
    let zone = set.main.zone().unwrap();
    let mut pages = Pages::default();
    let group = crate::FourCc::new("bitm").unwrap();
    let ids = set.main.tags_of_group(group);
    assert!(ids.len() > 1000, "{} bitmaps", ids.len());
    let mut census: std::collections::BTreeMap<(&str, u16), usize> = Default::default();
    let (mut images, mut levels_n, mut interleaved) = (0usize, 0usize, 0usize);
    let mut no_data: Vec<String> = Vec::new();
    let mut failures: Vec<String> = Vec::new();
    for id in ids {
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        let tag = match set.main.read_typed(id) {
            Ok(t) => t,
            Err(e) => {
                failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        let bm = match Bitmap::read(&tag) {
            Ok(b) => b,
            Err(e) => {
                failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        for (i, img) in bm.images.iter().enumerate() {
            let levels = match read_levels(&mut set, &play, &zone, &mut pages, &bm, id, i) {
                Ok(levels) => levels,
                Err(Error::NoData(_)) => {
                    no_data.push(format!("{name} image {i}"));
                    continue;
                }
                Err(Error::Unsupported(what)) if what == "interleaved texture" => {
                    interleaved += 1;
                    continue;
                }
                Err(e) => {
                    failures.push(format!("{name} image {i} ({:?} {} {}x{} mips {}): {e}", img.kind, img.format.name(), img.width, img.height, img.mip_count));
                    continue;
                }
            };
            if levels.is_empty() || (levels[0].level, levels[0].width, levels[0].height) != (0, img.width, img.height) {
                failures.push(format!("{name} image {i}: base level missing or the wrong size"));
                continue;
            }
            for l in &levels {
                match l.to_rgba8() {
                    Ok(rgba) if rgba.len() == l.width as usize * l.height as usize * 4 => levels_n += 1,
                    Ok(_) => failures.push(format!("{name} image {i} level {}: wrong RGBA size", l.level)),
                    Err(e) => failures.push(format!("{name} image {i} level {}: {e}", l.level)),
                }
            }
            *census.entry((img.format.name(), img.kind.raw())).or_default() += 1;
            images += 1;
        }
    }
    for ((format, kind), n) in &census {
        eprintln!("{n:5} {format} type {kind}");
    }
    eprintln!("{images} images, {levels_n} levels, {interleaved} interleaved (unsupported), {} without pixels: {no_data:?}", no_data.len());
    for f in &failures {
        eprintln!("FAIL {f}");
    }
    assert!(failures.is_empty(), "{} of {} images failed (listed above)", failures.len(), images + failures.len());
    assert!(images > 1000);
}
