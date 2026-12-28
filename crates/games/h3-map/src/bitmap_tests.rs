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

/// Without either layout flag the rows are tightly packed.
#[test]
fn an_image_without_the_tiled_flag_is_plain_rows() {
    for (format, w, h) in [(Format::A8R8G8B8, 256u32, 1u32), (Format::A8R8G8B8, 32, 31), (Format::Dxt1, 256, 1), (Format::Dxt5, 64, 32), (Format::Dxt5, 148, 20)] {
        let mut img = image(Kind::D2, format, w, h, 0);
        img.more_flags &= !(MORE_TILED | MORE_PITCH);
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
fn linear_bitmap_pitch_skips_padding_between_block_rows_only() {
    // Guardian's shield, energy meter and a single-channel compressed image.
    for (format, w, h, row, pitch, rows) in [
        (Format::Dxt5, 311, 28, 1248, 1536, 7),
        (Format::Dxt5, 148, 20, 592, 1024, 5),
        (Format::Dxt5A, 25, 14, 56, 256, 4),
    ] {
        let mut img = image(Kind::D2, format, w, h, 0);
        img.more_flags = MORE_PITCH;
        let mut data = vec![0xcd; pitch * (rows - 1) + row];
        let mut expected = Vec::new();
        for y in 0..rows {
            let line = blocks(row, y);
            data[y * pitch..y * pitch + row].copy_from_slice(&line);
            expected.extend(line);
        }
        native_order(format, &mut expected);
        assert_eq!(img.levels(Some(&data), None).unwrap()[0].data, expected);
        assert!(matches!(img.levels(Some(&data[..data.len() - 1]), None), Err(Error::Bounds { .. })));
    }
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
fn v8u8_is_signed_and_comes_out_biased() {
    // u, v = 0, 0; 127, -127; -128, 64 (u first, as native_order leaves it).
    let data = [0x00, 0x00, 0x7f, 0x81, 0x80, 0x40];
    assert_eq!(level(Format::V8U8, 3, 1, &data).to_rgba8().unwrap(), [128, 128, 0, 255, 255, 1, 0, 255, 0, 192, 0, 255]);
    // Stored big-endian: the 16-bit texel (v << 8 | u) reverses into u, v.
    let mut stored = [0x81, 0x7f];
    native_order(Format::V8U8, &mut stored);
    assert_eq!(stored, [0x7f, 0x81]);
}

#[test]
fn unsupported_formats_and_bad_lengths_are_errors() {
    assert!(matches!(level(Format::G8B8, 1, 1, &[0, 0]).to_rgba8(), Err(Error::Unsupported(_))));
    assert!(matches!(level(Format::A2R10G10B10, 1, 1, &[0; 4]).to_rgba8(), Err(Error::Unsupported(_))));
    assert!(level(Format::Dxt1, 4, 4, &[0; 7]).to_rgba8().is_err());
}

/// An interleaved image: texture `texture` of interleaved texture `pair`.
fn interleaved(format: Format, size: u32, mips: u32, pair: i8, texture: i8) -> Image {
    let mut i = image(Kind::D2, format, size, size, mips);
    i.more_flags |= MORE_INTERLEAVED;
    i.interleaved = (pair, texture);
    i
}

/// A bitmap of two images, one with high resolution data, in one resource
/// segment; a pair of interleaved images in another, as the battle rifle's
/// `numbers_plate` (its tag names 8 KiB of high resolution pixels the
/// segment does not have); and a pair with high resolution pixels, as the
/// HUD's 128 x 128 compass, sharing the first segment.
fn located() -> (Bitmap, Zone, Play, TagId) {
    let tag = TagId::new(7, 0xe100);
    let mut high = image(Kind::D2, Format::Dxt1, 64, 64, 3);
    high.low_offset = 0x40;
    high.high_offset = 0x20;
    high.high_size = 0x2000;
    let plain = image(Kind::D2, Format::A8, 8, 8, 0);
    let mut digit = interleaved(Format::Dxt1, 32, 5, 0, 1);
    digit.high_size = 0x2000;
    let bm = Bitmap {
        usage: 0,
        flags: 0,
        sequences: Vec::new(),
        images: vec![high, plain, digit, interleaved(Format::Dxt1, 32, 5, 0, 0), interleaved(Format::Dxt1, 128, 5, 1, 0), interleaved(Format::Dxt1, 128, 5, 1, 1)],
        hardware: vec![0xe1630000, 0xe1630001, 0xe1630001, 0xe1630001, 0xe1630001, 0xe1630001],
        interleaved: vec![0xe1630002, 0xe1630004],
    };
    let entry = |parent: TagId, segment: i16| ResourceEntry { parent, salt: 0, type_index: 0, flags: 2, words: [0; 3], bits: 0, segment, root: 0, fixups: (0, 0), definition_fixups: (0, 0) };
    let zone = Zone { types: Vec::new(), resources: vec![entry(tag, 0), entry(tag, 1), entry(tag, 1), entry(TagId::new(9, 1), 0), entry(tag, 0)], definitions: None };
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
}

#[test]
fn empty_pixel_segments_allow_index_lookup_only_for_the_complete_sentinel() {
    let (bm, zone, mut play, tag) = located();
    play.segments.fill(Segment::parse([0xff; 16]));
    // High-resolution, plain and interleaved images all lack local bytes.
    for image in 0..3 {
        assert!(matches!(bm.locate(&zone, &play, tag, image), Err(Error::NoData(_))));
    }
    assert!(matches!(bm.locate(&zone, &play, TagId::new(8, 1), 0), Err(Error::Invalid(_))));
    // A page without its offset is malformed. A real low span with its
    // high span missing is also an error for this split image.
    let mut raw = [0xff; 16];
    raw[..2].copy_from_slice(&2i16.to_be_bytes());
    play.segments[0] = Segment::parse(raw);
    assert!(matches!(bm.locate(&zone, &play, tag, 0), Err(Error::Invalid(_))));
    raw[4..8].copy_from_slice(&0i32.to_be_bytes());
    play.segments[0] = Segment::parse(raw);
    assert!(matches!(bm.locate(&zone, &play, tag, 0), Err(Error::Invalid(_))));
}

#[test]
fn locate_places_interleaved_texture_1_half_tiles_past_texture_0() {
    let (bm, zone, play, tag) = located();
    // The digits pair: texture 0 at the start, texture 1 half a 32 x 32 DXT1
    // tile (4 KiB) on. No optional data, so no high resolution pixels,
    // whatever the tag's size says.
    assert_eq!(bm.locate(&zone, &play, tag, 3).unwrap(), Location { low: Some(Span { page: 3, offset: 0 }), high: None });
    assert_eq!(bm.locate(&zone, &play, tag, 2).unwrap(), Location { low: Some(Span { page: 3, offset: 0x1000 }), high: None });
    // The compass pair: the optional data is the base levels, a whole tile
    // each, so texture 1's is a whole tile (two halves) on; its mips half one.
    assert_eq!(bm.locate(&zone, &play, tag, 4).unwrap(), Location { low: Some(Span { page: 2, offset: 0x1000 }), high: Some(Span { page: 5, offset: 0x300 }) });
    assert_eq!(bm.locate(&zone, &play, tag, 5).unwrap(), Location { low: Some(Span { page: 2, offset: 0x2000 }), high: Some(Span { page: 5, offset: 0x2300 }) });
}

#[test]
fn interleave_shift_is_the_first_half_tile_clear_of_texture_0() {
    // The shifts the disc's pairs decode at (docs/games/h3/bitmaps.md,
    // "Interleaved textures").
    let shift = |format: Format, size: u32, mips: u32, first: u32| {
        let p = xenos::plan_levels(format.shape(), size, size, mips, first);
        interleave_shift(format.shape(), &p, &p).unwrap()
    };
    assert_eq!(shift(Format::Dxt1, 32, 5, 0), 4096, "numbers_plate");
    assert_eq!(shift(Format::Dxt1, 128, 5, 1), 4096, "compass, mips");
    assert_eq!(shift(Format::Dxt1, 128, 0, 0), 8192, "compass, base");
    assert_eq!(shift(Format::Dxt5, 32, 5, 0), 8192, "glowbug");
    assert_eq!(shift(Format::DxnMonoAlpha, 64, 6, 0), 8192, "scorpion icon");
}

#[test]
fn interleaved_images_that_do_not_add_up_are_refused() {
    let (mut bm, zone, play, tag) = located();
    // Texture 1 with no texture 0.
    bm.images[3].interleaved = (0, 1);
    assert!(bm.locate(&zone, &play, tag, 2).is_err());
    // A third texture, a pair past the table, a cube map.
    let (mut bm, zone, play, tag) = located();
    bm.images[2].interleaved = (0, 2);
    assert!(bm.locate(&zone, &play, tag, 2).is_err());
    bm.images[2].interleaved = (7, 0);
    assert!(bm.locate(&zone, &play, tag, 2).is_err());
    // Texture 1 a cube map, texture 0 not; an interleaved array.
    bm.images[2].interleaved = (0, 1);
    bm.images[2].kind = Kind::Cube;
    assert!(matches!(bm.locate(&zone, &play, tag, 2), Err(Error::Unsupported(_))));
    bm.images[2].kind = Kind::Array;
    assert!(matches!(bm.locate(&zone, &play, tag, 2), Err(Error::Unsupported(_))));
}

/// An interleaved cube map: texture `texture` of pair 0.
fn interleaved_cube(size: u32, mips: u32, texture: i8) -> Image {
    let mut i = interleaved(Format::Dxt5, size, mips, 0, texture);
    i.kind = Kind::Cube;
    i
}

#[test]
fn a_cube_allocation_is_level_by_level_six_faces_each() {
    // Cyberdyne's cube maps: 128 x 128 DXT5, levels 1 and 2 in the required
    // data; each face of each level its own one-tile surface.
    let img = interleaved_cube(128, 2, 0);
    let p = allocation_plans(&img, 2, 1).unwrap();
    assert_eq!(p.len(), 12);
    let offsets: Vec<(u32, usize)> = p.iter().map(|l| (l.level, l.offset)).collect();
    assert_eq!(&offsets[..7], &[(1, 0), (1, 0x4000), (1, 0x8000), (1, 0xc000), (1, 0x10000), (1, 0x14000), (2, 0x18000)]);
    // A 2D image's plan is the chain's.
    let flat = interleaved(Format::Dxt5, 128, 2, 0, 0);
    assert_eq!(allocation_plans(&flat, 2, 1).unwrap(), xenos::plan_levels(flat.format.shape(), 128, 128, 2, 1));
    // A cube mixing separate levels and a packed tail is still unsupported.
    assert!(matches!(allocation_plans(&interleaved_cube(128, 7, 0), 7, 0), Err(Error::Unsupported(w)) if w.contains("mip tail")));
}

#[test]
fn interleaved_cube_maps_shift_by_the_same_rule() {
    // The shifts the disc's interleaved cube maps decode at
    // (docs/games/h3/bitmaps.md, "Interleaved textures").
    let shift = |size: u32, mips: u32, first: u32| {
        let img = interleaved_cube(size, mips, 0);
        let p = allocation_plans(&img, mips, first).unwrap();
        interleave_shift(img.format.shape(), &p, &p).unwrap()
    };
    // Sandtrap: 32 x 32, no mips: each face's 8 x 8 blocks leave half the
    // tile free, so texture 1 sits half a tile into each face.
    assert_eq!(shift(32, 0, 0), 0x2000);
    // Cyberdyne's levels 1 and 2: the same.
    assert_eq!(shift(128, 2, 1), 0x2000);
    // Cyberdyne's base levels fill their tiles: texture 1 after texture 0's
    // six faces.
    assert_eq!(shift(128, 0, 0), 6 * 0x4000);
}

#[test]
fn an_interleaved_cube_pair_reads_each_texture_s_faces() {
    // A Sandtrap-sized pair (32 x 32 DXT5, no mips) tiled into one
    // allocation by the rule: texture 1 half a tile on.
    let shape = Format::Dxt5.shape();
    let (t0, t1) = (interleaved_cube(32, 0, 0), interleaved_cube(32, 0, 1));
    let plans = allocation_plans(&t0, 0, 0).unwrap();
    let mut alloc = vec![0xcd; 6 * 0x4000];
    let mut want: Vec<Vec<Vec<u8>>> = vec![Vec::new(), Vec::new()];
    for (t, shift) in [(0usize, 0usize), (1, 0x2000)] {
        for (face, p) in plans.iter().enumerate() {
            let rows = blocks(8 * 8 * shape.bytes, 10 * t + face);
            let mut stored = rows.clone();
            native_order(Format::Dxt5, &mut stored);
            xenos::tile(&mut alloc, p.offset + shift, p.at, 8, p.pitch, shape.bytes, &stored);
            want[t].push(rows);
        }
    }
    let tag = TagId::new(7, 0xe100);
    let bm = Bitmap { usage: 0, flags: 0, sequences: Vec::new(), images: vec![t0, t1], hardware: vec![0xe1630000, 0xe1630000], interleaved: vec![0xe1630000] };
    let entry = ResourceEntry { parent: tag, salt: 0, type_index: 0, flags: 2, words: [0; 3], bits: 0, segment: 0, root: 0, fixups: (0, 0), definition_fixups: (0, 0) };
    let zone = Zone { types: Vec::new(), resources: vec![entry], definitions: None };
    let mut raw = [0xffu8; 16];
    raw[0..2].copy_from_slice(&3i16.to_be_bytes());
    raw[4..8].copy_from_slice(&0i32.to_be_bytes());
    let play = Play { externals: Vec::new(), pages: Vec::<Page>::new(), segments: vec![Segment::parse(raw)], sizes: Vec::new() };
    for t in 0..2 {
        let loc = bm.locate(&zone, &play, tag, t).unwrap();
        assert_eq!(loc, Location { low: Some(Span { page: 3, offset: 0x2000 * t }), high: None });
        let levels = bm.images[t].levels(Some(&alloc[0x2000 * t..]), None).unwrap();
        assert_eq!(levels.len(), 6);
        for (face, l) in levels.iter().enumerate() {
            assert_eq!((l.level, l.face, l.width, l.height), (0, face as u32, 32, 32));
            assert_eq!(l.data, want[t][face], "texture {t} face {face}");
        }
    }
}

#[test]
fn packed_cube_faces_reuse_one_tile_per_face() {
    let img = interleaved_cube(16, 4, 0);
    let mut tiles = vec![0xcd; 6 * 0x4000];
    for face in 0..6 {
        // Byte addresses of the first DXT5 block in each level,
        // independent of the image planner. Distinguish even 2x2 and 1x1.
        for (level, start) in [0x200, 0x100, 0x20, 0x400, 0x10].into_iter().enumerate() {
            let offset = face * 0x4000 + start;
            tiles[offset..offset + 16].fill((6 * level + face) as u8);
        }
    }
    let levels = img.levels(Some(&tiles), None).unwrap();
    assert_eq!(levels.len(), 30);
    for (i, level) in levels.iter().enumerate() {
        assert_eq!((level.level, level.face), ((i / 6) as u32, (i % 6) as u32));
        assert_eq!(&level.data[..16], &[i as u8; 16]);
    }
    assert!(img.levels(Some(&tiles[..5 * 0x4000]), None).is_err());
    assert!(allocation_plans(&img, 4, 1).is_err());
}

/// Tiles `img`'s cube levels `first..` into `alloc`, `shift` bytes on, as
/// [`allocation_plans`] lays them; returns all six faces of each level
/// in the usual order.
fn tile_cube(alloc: &mut [u8], img: &Image, first: u32, shift: usize, seed: usize) -> Vec<Vec<u8>> {
    let shape = img.format.shape();
    let mut faces = Vec::new();
    for (k, p) in allocation_plans(img, img.mip_count, first).unwrap().iter().enumerate() {
        let (bw, bh) = (p.blocks_wide(shape), p.blocks_high(shape));
        let rows = blocks(bw as usize * bh as usize * shape.bytes, seed + k);
        let mut stored = rows.clone();
        native_order(img.format, &mut stored);
        xenos::tile(alloc, p.offset + shift, p.at, bw, p.pitch, shape.bytes, &stored);
        faces.push(rows);
    }
    faces
}

#[test]
fn a_smaller_interleaved_cube_sits_beside_the_lead_s_level_1() {
    // Guardian's `guardian_guardian_cubemaps` pair 0: a 128 x 128 lead (2
    // mips, its base the optional data) and a 32 x 32 texture 1 (no mips),
    // wholly in the required data half a tile into the lead's level 1. The
    // Construct's: a 64 x 64 lead (1 mip) as texture 1, a 32 x 32 texture 0,
    // no optional data: half a tile into the lead's level 1, after its base's
    // six faces. The same texture 1 is not where the half-tile rule over the
    // lead's whole chain would put it (0x2000, beside the 64 x 64 base).
    // Sierra's 32 + 16 pair has no lead mip. The smaller cube starts
    // half a tile beyond the six base faces.
    for (lead_size, lead_mips, small_size, small_mips, small_first, optional, want) in [
        (128, 2, 32, 0, false, true, 0x2000usize),
        (64, 1, 32, 0, true, false, 0x1a000),
        (32, 0, 16, 4, false, false, 0x1a000),
    ] {
        let lead = interleaved_cube(lead_size, lead_mips, i8::from(small_first));
        let small = interleaved_cube(small_size, small_mips, i8::from(!small_first));
        let mut req = vec![0xcd; 12 * 0x4000];
        let mut opt = vec![0xcd; 6 * 0x4000];
        let lead_faces = if optional {
            // The optional data holds the base level alone: its six faces.
            let tail = tile_cube(&mut req, &lead, 1, 0, 0);
            let mut base = lead.clone();
            base.mip_count = 0;
            let mut all = tile_cube(&mut opt, &base, 0, 0, 20);
            all.extend(tail);
            assert!(lead.levels(None, Some(&opt)).is_err(), "missing lower levels");
            all
        } else {
            tile_cube(&mut req, &lead, 0, 0, 20)
        };
        let small_faces = tile_cube(&mut req, &small, 0, want, 40);
        let (lead_i, small_i) = if small_first { (1, 0) } else { (0, 1) };
        let images = if small_first { vec![small.clone(), lead.clone()] } else { vec![lead.clone(), small.clone()] };
        let tag = TagId::new(7, 0xe100);
        let bm = Bitmap { usage: 0, flags: 0, sequences: Vec::new(), images, hardware: vec![0xe1630000, 0xe1630000], interleaved: vec![0xe1630000] };
        let entry = ResourceEntry { parent: tag, salt: 0, type_index: 0, flags: 2, words: [0; 3], bits: 0, segment: 0, root: 0, fixups: (0, 0), definition_fixups: (0, 0) };
        let zone = Zone { types: Vec::new(), resources: vec![entry], definitions: None };
        let mut raw = [0xffu8; 16];
        raw[0..2].copy_from_slice(&3i16.to_be_bytes());
        raw[4..8].copy_from_slice(&0i32.to_be_bytes());
        if optional {
            raw[2..4].copy_from_slice(&4i16.to_be_bytes());
            raw[8..12].copy_from_slice(&0i32.to_be_bytes());
        }
        let play = Play { externals: Vec::new(), pages: Vec::<Page>::new(), segments: vec![Segment::parse(raw)], sizes: Vec::new() };
        let what = format!("{lead_size} x {lead_size} lead");
        let at_lead = bm.locate(&zone, &play, tag, lead_i).unwrap();
        assert_eq!(at_lead, Location { low: Some(Span { page: 3, offset: 0 }), high: optional.then_some(Span { page: 4, offset: 0 }) }, "{what}");
        let at_small = bm.locate(&zone, &play, tag, small_i).unwrap();
        assert_eq!(at_small, Location { low: Some(Span { page: 3, offset: want }), high: None }, "{what}");
        let lead_levels = lead.levels(Some(&req[..]), optional.then_some(&opt[..])).unwrap();
        let small_levels = small.levels(Some(&req[want..]), None).unwrap();
        for (levels, faces, size, who) in [(lead_levels, lead_faces, lead_size, "lead"), (small_levels, small_faces, small_size, "smaller")] {
            assert_eq!(levels.len(), faces.len(), "{what}: {who}");
            for (i, l) in levels.iter().enumerate() {
                let (mip, face) = ((i / 6) as u32, (i % 6) as u32);
                let side = size >> mip;
                assert_eq!((l.level, l.face, l.width, l.height), (mip, face, side, side), "{what}: {who}");
                assert_eq!(l.data, faces[i], "{what}: {who} mip {mip} face {face}");
            }
        }
    }
}

/// Tiles `img`'s 2D levels `first..` into `alloc`, `shift` bytes on, as
/// [`allocation_plans`] lays them; returns the base level's blocks in the
/// usual order.
fn tile_2d(alloc: &mut [u8], img: &Image, first: u32, shift: usize, seed: usize) -> Vec<u8> {
    let shape = img.format.shape();
    let mut base = Vec::new();
    for (k, p) in allocation_plans(img, img.mip_count, first).unwrap().iter().enumerate() {
        let (bw, bh) = (p.blocks_wide(shape), p.blocks_high(shape));
        let rows = blocks(bw as usize * bh as usize * shape.bytes, seed + k);
        let mut stored = rows.clone();
        native_order(img.format, &mut stored);
        xenos::tile(alloc, p.offset + shift, p.at, bw, p.pitch, shape.bytes, &stored);
        if p.level == 0 {
            base = rows;
        }
    }
    base
}

#[test]
fn a_smaller_interleaved_2d_texture_sits_beside_the_lead_s_level_1() {
    // `reference_grids` on Chill: 8 x 8 (3 mips) with 4 x 4 (2 mips), whose
    // levels are all in the mip tail, and 32 x 32 (5 mips) with 16 x 16 (4
    // mips), whose base is a surface of its own. The lead is texture 1, the
    // smaller texture 0, no optional data. The smaller one is half a tile
    // (8 KiB of 16-byte blocks) past the start of the lead's level 1: at 0
    // when the lead's levels are all in the tail, after the lead's base
    // surface (16 KiB) otherwise.
    for (lead_size, lead_mips, small_size, small_mips, want) in [(8, 3, 4, 2, 0x2000usize), (32, 5, 16, 4, 0x6000)] {
        let lead = interleaved(Format::DxnMonoAlpha, lead_size, lead_mips, 0, 1);
        let small = interleaved(Format::DxnMonoAlpha, small_size, small_mips, 0, 0);
        let mut alloc = vec![0xcd; 0x10000];
        let lead_base = tile_2d(&mut alloc, &lead, 0, 0, 20);
        let small_base = tile_2d(&mut alloc, &small, 0, want, 40);
        let tag = TagId::new(7, 0xe100);
        let bm = Bitmap { usage: 0, flags: 0, sequences: Vec::new(), images: vec![small.clone(), lead.clone()], hardware: vec![0xe1630000, 0xe1630000], interleaved: vec![0xe1630000] };
        let entry = ResourceEntry { parent: tag, salt: 0, type_index: 0, flags: 2, words: [0; 3], bits: 0, segment: 0, root: 0, fixups: (0, 0), definition_fixups: (0, 0) };
        let zone = Zone { types: Vec::new(), resources: vec![entry], definitions: None };
        let mut raw = [0xffu8; 16];
        raw[0..2].copy_from_slice(&3i16.to_be_bytes());
        raw[4..8].copy_from_slice(&0i32.to_be_bytes());
        let play = Play { externals: Vec::new(), pages: Vec::<Page>::new(), segments: vec![Segment::parse(raw)], sizes: Vec::new() };
        let what = format!("{lead_size} with {small_size}");
        assert_eq!(bm.locate(&zone, &play, tag, 1).unwrap(), Location { low: Some(Span { page: 3, offset: 0 }), high: None }, "{what}");
        assert_eq!(bm.locate(&zone, &play, tag, 0).unwrap(), Location { low: Some(Span { page: 3, offset: want }), high: None }, "{what}");
        let lead_levels = lead.levels(Some(&alloc[..]), None).unwrap();
        let small_levels = small.levels(Some(&alloc[want..]), None).unwrap();
        assert_eq!((lead_levels[0].width, lead_levels[0].data.as_slice()), (lead_size, lead_base.as_slice()), "{what}: lead");
        assert_eq!((small_levels[0].width, small_levels[0].data.as_slice()), (small_size, small_base.as_slice()), "{what}: smaller");
    }
}

#[test]
fn a_smaller_interleaved_2d_texture_with_high_resolution_data_has_its_base_after_the_lead_s() {
    // `truth_skin_detail_bump`: 512 (9 mips) with 128 (7 mips), CTX1, the
    // lead's base and the smaller's base in the optional data, the levels 1 on
    // overlaid in the required data (on the disc, 11 half tiles on). Invented
    // here at 128 (3 mips) with 64 (2 mips), DXT1: both bases are read back
    // from where `locate` puts them, so a place that overlaid another
    // texture's blocks would fail the decode.
    let lead = interleaved(Format::Dxt1, 128, 3, 0, 1);
    let mut small = interleaved(Format::Dxt1, 64, 2, 0, 0);
    small.high_size = 0x800;
    let tag = TagId::new(7, 0xe100);
    let bm = Bitmap { usage: 0, flags: 0, sequences: Vec::new(), images: vec![small.clone(), lead.clone()], hardware: vec![0xe1630000, 0xe1630000], interleaved: vec![0xe1630000] };
    let entry = ResourceEntry { parent: tag, salt: 0, type_index: 0, flags: 2, words: [0; 3], bits: 0, segment: 0, root: 0, fixups: (0, 0), definition_fixups: (0, 0) };
    let zone = Zone { types: Vec::new(), resources: vec![entry], definitions: None };
    let mut raw = [0xffu8; 16];
    raw[0..2].copy_from_slice(&3i16.to_be_bytes());
    raw[2..4].copy_from_slice(&4i16.to_be_bytes());
    raw[4..8].copy_from_slice(&0i32.to_be_bytes());
    raw[8..12].copy_from_slice(&0i32.to_be_bytes());
    let play = Play { externals: Vec::new(), pages: Vec::<Page>::new(), segments: vec![Segment::parse(raw)], sizes: Vec::new() };
    let at_lead = bm.locate(&zone, &play, tag, 1).unwrap();
    assert_eq!(at_lead, Location { low: Some(Span { page: 3, offset: 0 }), high: Some(Span { page: 4, offset: 0 }) });
    let at_small = bm.locate(&zone, &play, tag, 0).unwrap();
    let (low, high) = (at_small.low.unwrap(), at_small.high.unwrap());
    assert_eq!((low.page, high.page), (3, 4));
    assert!(high.offset > 0, "the smaller base is past the lead's");
    let mut req = vec![0xcd; 0x20000];
    let mut opt = vec![0xcd; 0x20000];
    let mut lead_base = lead.clone();
    lead_base.mip_count = 0;
    let lead_rows = tile_2d(&mut opt, &lead_base, 0, 0, 20);
    tile_2d(&mut req, &lead, 1, 0, 30);
    let mut small_base = small.clone();
    small_base.mip_count = 0;
    let small_rows = tile_2d(&mut opt, &small_base, 0, high.offset, 40);
    tile_2d(&mut req, &small, 1, low.offset, 50);
    let lead_levels = lead.levels(Some(&req[..]), Some(&opt[..])).unwrap();
    let small_levels = small.levels(Some(&req[low.offset..]), Some(&opt[high.offset..])).unwrap();
    assert_eq!((lead_levels[0].level, lead_levels[0].data.as_slice()), (0, lead_rows.as_slice()));
    assert_eq!((small_levels[0].level, small_levels[0].data.as_slice()), (0, small_rows.as_slice()));
    // The levels 1 on survive the other texture's: re-tile the lead's alone.
    let mut alone = vec![0xcd; 0x20000];
    tile_2d(&mut alone, &lead, 1, 0, 30);
    let want = lead.levels(Some(&alone[..]), Some(&opt[..])).unwrap();
    assert_eq!(lead_levels, want);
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
            interleaved += usize::from(img.is_interleaved());
        }
    }
    for ((format, kind), n) in &census {
        eprintln!("{n:5} {format} type {kind}");
    }
    eprintln!(
        "{images} images ({interleaved} interleaved), {levels_n} levels, {} without pixels: {no_data:?}",
        no_data.len()
    );
    assert!(interleaved > 0, "no interleaved image decoded");
    for f in &failures {
        eprintln!("FAIL {f}");
    }
    assert!(failures.is_empty(), "{} of {} images failed (listed above)", failures.len(), images + failures.len());
    assert!(images > 1000);
}

/// The ammunition counter's digits: Valhalla's `numbers_plate`, ten 32 x 32
/// DXT1 images in five interleaved pairs, each decodes to its own digit, and
/// none reads the 0xcd padding between a pair's two textures.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_numbers_plate_digits_decode_from_their_pairs() {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut set = crate::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "riverworld").unwrap();
    let (play, zone) = (set.main.play().unwrap(), set.main.zone().unwrap());
    let id = set.main.find_tag(r"objects\weapons\rifle\battle_rifle\bitmaps\numbers_plate", crate::FourCc::new("bitm").unwrap()).unwrap();
    let bm = Bitmap::read(&set.main.read_typed(id).unwrap()).unwrap();
    assert_eq!(bm.images.len(), 10);
    assert_eq!(bm.interleaved.len(), 5);
    let mut pages = Pages::default();
    let mut bases: Vec<Vec<u8>> = Vec::new();
    for (i, img) in bm.images.iter().enumerate() {
        assert!(img.is_interleaved());
        assert_eq!((img.interleaved.0 as usize, img.interleaved.1 as usize), (i / 2, i % 2), "image {i}");
        let levels = read_levels(&mut set, &play, &zone, &mut pages, &bm, id, i).unwrap();
        assert_eq!((levels[0].level, levels[0].width, levels[0].height), (0, 32, 32));
        for l in &levels {
            assert!(l.data.chunks_exact(8).all(|b| b != [0xcd; 8]), "image {i} level {} reads padding", l.level);
        }
        assert!(!bases.contains(&levels[0].data), "image {i} repeats an earlier digit");
        bases.push(levels[0].data.clone());
    }
}

/// Opens map `stem` of the owner's disc, or `None` (the test skips).
fn disc_set(stem: &str) -> Option<crate::resource::MapSet<xiso::FileSlice<std::io::BufReader<std::fs::File>>>> {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return None;
    };
    Some(crate::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), stem).unwrap())
}

/// The bitmaps of Cyberdyne (The Pit) and Shrine (Sandtrap) whose zone
/// row is blank: render method option defaults, unplaced decals and
/// decorators, the Flood's effects, `rasterizer\invalid`, and Sandtrap's
/// `z_null_stone_broken` maps (docs/games/h3/bitmaps.md, "Empty resource
/// rows"). Each is `NoData`, every image of it, and no other bitmap is.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_cyberdyne_and_shrine_empty_rows_are_the_unloaded_bitmaps() {
    let defaults = [
        r"shaders\default_bitmaps\bitmaps\reference_grids",
        r"shaders\default_bitmaps\bitmaps\color_red",
        r"shaders\default_bitmaps\bitmaps\monochrome_alpha_grid",
        r"shaders\default_bitmaps\bitmaps\gray_50_percent_linear",
        r"shaders\default_bitmaps\bitmaps\alpha_grey50",
        r"rasterizer\invalid",
        r"fx\particles\models\debris\flood_chips\_bitmaps\fx_flood_chips",
        r"fx\particles\_gradients\clumps_flood",
    ];
    let cyberdyne = [
        r"levels\shared\decals\human\military\unscdf_flag_white",
        r"levels\solo\020_base\decals\decal_base_arrow_c",
        r"levels\shared\decals\human\industrial\decal_painted_variety_0_diffuse",
        r"levels\shared\decals\human\industrial\decal_painted_variety_corner_diffuse",
        r"levels\shared\decals\stains\bitmaps\ustdamage_old_oil",
        r"levels\shared\decals\stains\bitmaps\ustdamage_paint_stain",
        r"levels\shared\decorators\bitmaps\mooring",
    ];
    let shrine = [
        r"levels\multi\shrine\bitmaps\sand_mound_decal_dif",
        r"levels\multi\shrine\bitmaps\sand_mound_decal_bump",
        r"levels\shared\bitmaps\multi\sand_color_overlay",
        r"levels\shared\bitmaps\nature\ground\sand_detail",
        r"levels\shared\bitmaps\multi\sand_ripple_bump",
        r"levels\shared\bitmaps\multi\sand_detail_bump",
    ];
    for (stem, own) in [("cyberdyne", &cyberdyne[..]), ("shrine", &shrine[..])] {
        let Some(mut set) = disc_set(stem) else { return };
        let (play, zone) = (set.main.play().unwrap(), set.main.zone().unwrap());
        let mut empty = std::collections::BTreeSet::new();
        for id in set.main.tags_of_group(crate::FourCc::new("bitm").unwrap()) {
            let name = set.main.tag_name(id).unwrap_or("?").to_owned();
            let bm = Bitmap::read(&set.main.read_typed(id).unwrap()).unwrap();
            let none: Vec<bool> = (0..bm.images.len()).map(|i| matches!(bm.locate(&zone, &play, id, i), Err(Error::NoData(_)))).collect();
            if none.iter().any(|n| *n) {
                assert!(none.iter().all(|n| *n), "{stem}: {name} has pixels for some images only");
                empty.insert(name);
            }
        }
        let want: std::collections::BTreeSet<String> = defaults.iter().chain(own).map(|s| s.to_string()).collect();
        assert_eq!(empty, want, "{stem}");
    }
}

/// The interleaved cube maps of Cyberdyne (128 x 128 DXT5, levels 1 and 2
/// in the required data, the base in the optional) and Shrine (32 x 32, no
/// mips): every mip gives six faces, none reads the 0xcd padding between
/// a pair's textures, and no two images are the same.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_interleaved_cube_maps_read_their_faces() {
    // Guardian's pair 0 is two sizes: a 128 x 128 lead (its base the
    // optional data) and a 32 x 32 texture 1 half a tile into the required
    // data; its other pairs are 32 x 32 both.
    for (stem, path) in [
        ("cyberdyne", r"levels\multi\cyberdyne\cyberdyne_cyberdyne_cubemaps"),
        ("shrine", r"levels\multi\shrine\shrine_shrine_cubemaps"),
        ("guardian", r"levels\multi\guardian\guardian_guardian_cubemaps"),
    ] {
        let Some(mut set) = disc_set(stem) else { return };
        let (play, zone) = (set.main.play().unwrap(), set.main.zone().unwrap());
        let id = set.main.find_tag(path, crate::FourCc::new("bitm").unwrap()).unwrap();
        let bm = Bitmap::read(&set.main.read_typed(id).unwrap()).unwrap();
        assert!(bm.images.len() > 2, "{stem}: {} images", bm.images.len());
        if stem == "guardian" {
            let sizes: Vec<(u32, u32, (i8, i8))> = bm.images[..2].iter().map(|i| (i.width, i.mip_count, i.interleaved)).collect();
            assert_eq!(sizes, [(128, 2, (0, 0)), (32, 0, (0, 1))]);
            let (lead, small) = (bm.locate(&zone, &play, id, 0).unwrap(), bm.locate(&zone, &play, id, 1).unwrap());
            let req = lead.low.unwrap();
            assert!(lead.high.is_some(), "the lead's base is the optional data");
            assert_eq!(small, Location { low: Some(Span { page: req.page, offset: req.offset + 0x2000 }), high: None });
        }
        let mut pages = Pages::default();
        let mut seen: Vec<Vec<u8>> = Vec::new();
        for (i, img) in bm.images.iter().enumerate() {
            assert!(img.kind == Kind::Cube && img.is_interleaved(), "{stem} image {i}");
            let levels = read_levels(&mut set, &play, &zone, &mut pages, &bm, id, i).unwrap();
            assert_eq!(levels.len(), 6 * (1 + img.mip_count as usize), "{stem} image {i}");
            for (j, l) in levels.iter().enumerate() {
                let (mip, face) = ((j / 6) as u32, (j % 6) as u32);
                assert_eq!((l.level, l.face), (mip, face));
                assert_eq!((l.width, l.height), (img.width >> mip, img.height >> mip));
                assert!(l.data.chunks_exact(16).all(|b| b != [0xcd; 16]), "{stem} image {i} face {} reads padding", l.face);
            }
            let all: Vec<u8> = levels.iter().flat_map(|l| l.data.iter().copied()).collect();
            assert!(!seen.contains(&all), "{stem} image {i} repeats an earlier image");
            seen.push(all);
        }
    }
}

/// Disc hashes over the untiled DXT5 blocks in level, face, row order.
/// Sierra has both a 32 + 16 pair and a 16 + 16 pair. Valhalla's dam
/// probes have separate optional bases and two unpacked required levels.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_packed_cubes_and_dam_probes() {
    for (stem, path, expected) in [
        ("010_jungle", r"levels\solo\010_jungle\010_jungle_010_bsp_050_cubemaps", &[
            (4, 6, 0xb22c_3d53_169e_8ad5u64),
            (5, 30, 0x6c77_8f00_c76e_8af1),
            (8, 30, 0xc7bf_2f27_f11e_0ae9),
            (9, 30, 0xb9ab_fc12_f947_9dbd),
        ][..]),
        ("riverworld", r"levels\multi\riverworld\riverworld_riverworld_cubemaps", &[
            (28, 18, 0xfb87_cf44_1a3f_0d37),
            (29, 18, 0x661e_5d96_62c4_cdd3),
        ][..]),
    ] {
        let Some(mut set) = disc_set(stem) else { return };
        let (play, zone) = (set.main.play().unwrap(), set.main.zone().unwrap());
        let id = set.main.find_tag(path, crate::FourCc::new("bitm").unwrap()).unwrap();
        let bm = Bitmap::read(&set.main.read_typed(id).unwrap()).unwrap();
        let mut pages = Pages::default();
        for &(i, count, hash) in expected {
            let levels = read_levels(&mut set, &play, &zone, &mut pages, &bm, id, i).unwrap();
            assert_eq!(levels.len(), count, "{stem} cube {i}");
            let got = levels.iter().flat_map(|l| &l.data).fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
                (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
            });
            assert_eq!(got, hash, "{stem} cube {i}");
        }
    }
}

/// Shrine's HEV bump maps are `v8u8`: signed, so most texels of a bump map
/// sit near (0, 0), not near 128; every level reads and decodes biased.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_shrine_hev_bumps_are_signed_v8u8() {
    let Some(mut set) = disc_set("shrine") else { return };
    let (play, zone) = (set.main.play().unwrap(), set.main.zone().unwrap());
    let mut pages = Pages::default();
    for (path, size) in [(r"levels\multi\shrine\bitmaps\human\hev1_bump", 1024), (r"levels\multi\shrine\bitmaps\human\hev2_bump", 512)] {
        let id = set.main.find_tag(path, crate::FourCc::new("bitm").unwrap()).unwrap();
        let bm = Bitmap::read(&set.main.read_typed(id).unwrap()).unwrap();
        assert_eq!(bm.images[0].format, Format::V8U8, "{path}");
        let levels = read_levels(&mut set, &play, &zone, &mut pages, &bm, id, 0).unwrap();
        assert_eq!((levels[0].level, levels[0].width), (0, size), "{path}");
        let base = &levels[0].data;
        let small = base.iter().filter(|b| (**b as i8).unsigned_abs() < 32).count();
        assert!(small * 2 > base.len(), "{path}: {small} of {} bytes near 0", base.len());
        for l in &levels {
            assert_eq!(l.to_rgba8().unwrap().len(), l.width as usize * l.height as usize * 4);
        }
    }
}

/// The arrays: Cyberdyne's lightmap arrays (8 and 2 DXT5 slices, 1024
/// square) and the shared `water_ripples` (3 A8R8G8B8 slices of 256, its
/// slices in the optional data) read slice by slice.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_cyberdyne_arrays_read_slice_by_slice() {
    let Some(mut set) = disc_set("cyberdyne") else { return };
    let (play, zone) = (set.main.play().unwrap(), set.main.zone().unwrap());
    let mut pages = Pages::default();
    for (path, size, slices) in [
        (r"levels\multi\cyberdyne\cyberdyne_lightmap_cyberdyne_16f_lp_array_dxt5", 1024, 8),
        (r"levels\multi\cyberdyne\cyberdyne_lightmap_cyberdyne_16f_lp_array_intensity_dxt5", 1024, 2),
        (r"levels\shared\bitmaps\nature\water\water_ripples", 256, 3),
    ] {
        let id = set.main.find_tag(path, crate::FourCc::new("bitm").unwrap()).unwrap();
        let bm = Bitmap::read(&set.main.read_typed(id).unwrap()).unwrap();
        assert_eq!((bm.images[0].kind, bm.images[0].depth), (Kind::Array, slices), "{path}");
        let levels = read_levels(&mut set, &play, &zone, &mut pages, &bm, id, 0).unwrap();
        assert_eq!(levels.len(), slices as usize, "{path}");
        assert!(levels.iter().all(|l| (l.level, l.width, l.height) == (0, size, size)), "{path}");
        assert!(levels.windows(2).all(|w| w[0].data != w[1].data), "{path}: two slices the same");
    }
}

#[test]
fn a_bitmap_of_the_same_name_stands_in_only_as_the_same_picture() {
    let a = image(Kind::D2, Format::Dxt1, 128, 64, 5);
    assert!(same_picture(&a, &a.clone()));
    // Not the offsets or sizes: they differ between the maps' own copies.
    let mut b = a.clone();
    b.low_offset = 0x40;
    b.low_size = 123;
    assert!(same_picture(&a, &b));
    for other in [
        image(Kind::D2, Format::Dxt1, 64, 64, 5),
        image(Kind::D2, Format::Dxt1, 128, 64, 4),
        image(Kind::D2, Format::Dxt5, 128, 64, 5),
        image(Kind::Cube, Format::Dxt1, 128, 64, 5),
    ] {
        assert!(!same_picture(&a, &other));
    }
    let mut high = a.clone();
    high.high_size = 0x2000;
    assert!(!same_picture(&a, &high));
    let mut pair = a.clone();
    pair.interleaved = (0, 1);
    assert!(!same_picture(&a, &pair));
}

/// A set whose main map has one page, `wrong`, and two shared maps: a
/// `mainmenu.map` with a tag index, a page of its own (`own`) and a page it
/// puts in `shared.map` (`beyond`).
fn set_with_a_tagged_shared_map(wrong: &[u8], own: &[u8], beyond: &[u8]) -> MapSet<std::io::Cursor<Vec<u8>>> {
    use crate::testing::{PageSpec, pages_blob, shared_map, tag_map};
    let spec = |d: &[u8]| PageSpec { data: d.to_vec(), deflate: false };
    let (blob, recs) = pages_blob(&[spec(wrong)], -1);
    let main = tag_map(&blob, &recs, &[]);
    let (blob, mut recs) = pages_blob(&[spec(own)], -1);
    let (far, far_recs) = pages_blob(&[spec(beyond)], 1);
    recs.extend(far_recs);
    let menu = tag_map(&blob, &recs, &["maps\\mainmenu.map", "maps\\shared.map"]);
    let open = |b: Vec<u8>| crate::H3Map::open(std::io::Cursor::new(b)).unwrap();
    MapSet::new(open(main)).with("mainmenu.map", open(menu)).with("shared.map", open(shared_map(&far)))
}

#[test]
fn a_shared_maps_own_pages_are_read_from_it_not_from_the_main_map() {
    let img = image(Kind::D2, Format::A8, 8, 8, 0);
    let (bytes, native) = chain(&img, 0);
    let wrong = vec![0x55; bytes.len()];
    let beyond: Vec<u8> = bytes.iter().map(|b| !b).collect();
    let mut set = set_with_a_tagged_shared_map(&wrong, &bytes, &beyond);
    let play = set.shared[0].1.play().unwrap();
    assert_eq!(play.pages.len(), 2);

    // Page 0 is mainmenu's own (`shared` negative): not the main map's page 0.
    let own = Location { low: Some(Span { page: 0, offset: 0 }), high: None };
    let levels = read_levels_of(&mut set, 0, &play, own, &img).unwrap();
    assert_eq!(levels[0].data, native[0]);
    assert_ne!(levels[0].data, img.levels(Some(&wrong), None).unwrap()[0].data, "the main map's page would give other pixels");

    // Page 1 names an external map by the play tag's list: shared.map.
    let far = Location { low: Some(Span { page: 1, offset: 0 }), high: None };
    let levels = read_levels_of(&mut set, 0, &play, far, &img).unwrap();
    assert_eq!(levels[0].data, img.levels(Some(&beyond), None).unwrap()[0].data);

    // A page that is not in the table is an error, not a panic.
    let past = Location { low: Some(Span { page: 9, offset: 0 }), high: None };
    assert!(matches!(read_levels_of(&mut set, 0, &play, past, &img), Err(Error::Page(_))));
}

#[test]
fn read_page_of_routes_a_local_page_to_its_own_map() {
    let mut set = set_with_a_tagged_shared_map(b"main", b"menu", b"far");
    let play = set.shared[0].1.play().unwrap();
    assert_eq!(set.read_page_of(0, &play, &play.pages[0]).unwrap(), b"menu");
    assert_eq!(set.read_page_of(0, &play, &play.pages[1]).unwrap(), b"far");
    assert!(matches!(set.read_page_of(7, &play, &play.pages[0]), Err(Error::Page(_))));
    // `read_page` reads a local page from the main map: why `read_page_of` exists.
    assert_eq!(set.read_page(&play, &play.pages[0]).unwrap(), b"main");
}

/// Riverworld's `mortar_blast_large` (and its bump) have a blank zone row in
/// the level and pixels in `mainmenu.map`, which keeps them resident; they
/// read as the pixels mainmenu's own tag gives. A standalone set (the
/// shared maps `play` names) leaves Cyberdyne's `ustdamage_old_oil`, which
/// only the campaign maps hold, `NoData` (docs/games/h3/bitmaps.md, "Empty
/// resource rows").
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_a_bitmap_the_level_blanks_reads_from_the_main_menu_map() {
    let group = crate::FourCc::new("bitm").unwrap();
    let Some(mut set) = disc_set("riverworld") else { return };
    let (play, zone) = (set.main.play().unwrap(), set.main.zone().unwrap());
    let mut pages = Pages::default();
    for name in [r"levels\shared\decals\human\damage\mortar_blast_large", r"levels\shared\decals\human\damage\mortar_blast_large_bump"] {
        let id = set.main.find_tag(name, group).unwrap();
        let bm = Bitmap::read(&set.main.read_typed(id).unwrap()).unwrap();
        assert!(matches!(bm.locate(&zone, &play, id, 0), Err(Error::NoData(_))), "{name}: the level's own row is blank");
        let levels = read_levels(&mut set, &play, &zone, &mut pages, &bm, id, 0).unwrap();
        assert_eq!((levels[0].level, levels[0].width, levels[0].height), (0, bm.images[0].width, bm.images[0].height), "{name}");
        // The pixels mainmenu's own tag gives.
        let k = set.shared.iter().position(|(n, _)| n == "mainmenu.map").unwrap();
        let menu = &mut set.shared[k].1;
        let (mzone, mplay) = (menu.zone().unwrap(), menu.play().unwrap());
        let mid = menu.find_tag(name, group).unwrap();
        let mbm = Bitmap::read(&menu.read_typed(mid).unwrap()).unwrap();
        let loc = mbm.locate(&mzone, &mplay, mid, 0).unwrap();
        let again = read_levels_of(&mut set, k, &mplay, loc, &mbm.images[0]).unwrap();
        assert_eq!(levels.iter().map(|l| &l.data).collect::<Vec<_>>(), again.iter().map(|l| &l.data).collect::<Vec<_>>(), "{name}");
    }

    let Some(mut set) = disc_set("cyberdyne") else { return };
    let (play, zone) = (set.main.play().unwrap(), set.main.zone().unwrap());
    let id = set.main.find_tag(r"levels\shared\decals\stains\bitmaps\ustdamage_old_oil", group).unwrap();
    let bm = Bitmap::read(&set.main.read_typed(id).unwrap()).unwrap();
    assert!(matches!(read_levels(&mut set, &play, &zone, &mut Pages::default(), &bm, id, 0), Err(Error::NoData(_))));
}

/// Each map opens with only its declared shared files. The export index
/// outlives them and is shared by all requests in the disc tests.
fn disc_indexed_set(stem: &str) -> Option<crate::resource::MapSet<xiso::FileSlice<std::io::BufReader<std::fs::File>>>> {
    type Reader = xiso::FileSlice<std::io::BufReader<std::fs::File>>;
    static INDEX: std::sync::OnceLock<Arc<crate::resource_index::ResourceIndex<Reader>>> = std::sync::OnceLock::new();
    let path = iso_path()?;
    let mut set = disc_set(stem)?;
    let index = INDEX.get_or_init(|| Arc::new(crate::disc::resource_index(
        || std::fs::File::open(&path).map(std::io::BufReader::new),
        |warning| eprintln!("{warning}"),
    ).unwrap()));
    set.resources = Some(index.clone());
    Some(set)
}

/// A bitmap a level's zone blanks reads from another map of the disc that
/// holds the same tag: Zanzibar's `decal_damage_cracker_2` and the Master
/// Chief's `masterchief_new_bump` from the campaign maps, Cyberdyne's
/// `ustdamage_old_oil` from `010_jungle`. The ones blank on every map stay
/// `NoData`: Sandtrap's `sand_mound_decal_dif`, `rasterizer\invalid`.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_bitmap_index_resolves_blank_rows() {
    let group = crate::FourCc::new("bitm").unwrap();
    for (stem, name, found) in [
        ("zanzibar", r"levels\shared\decals\human\damage\decal_damage_cracker_2", true),
        ("zanzibar", r"objects\characters\masterchief\bitmaps\masterchief_new_bump", true),
        ("cyberdyne", r"levels\shared\decals\stains\bitmaps\ustdamage_old_oil", true),
        ("shrine", r"levels\multi\shrine\bitmaps\sand_mound_decal_dif", false),
        ("shrine", r"rasterizer\invalid", false),
        // Owned campaign rows with empty segments, with and without pixels elsewhere.
        ("020_base", r"objects\vehicles\lod\bitmaps\lod_pelican_hull", true),
        ("020_base", r"fx\particles\steam\_bitmaps\spout", false),
        ("020_base", r"levels\solo\020_base\fx\wind_tunnel\particles\_bitmaps\dust", false),
        ("110_hc", r"fx\particles\dripping\_bitmaps\bubble_drip", false),
    ] {
        let Some(mut set) = disc_indexed_set(stem) else { return };
        let (play, zone) = (set.main.play().unwrap(), set.main.zone().unwrap());
        let id = set.main.find_tag(name, group).unwrap();
        let bm = Bitmap::read(&set.main.read_typed(id).unwrap()).unwrap();
        assert!(matches!(bm.locate(&zone, &play, id, 0), Err(Error::NoData(_))), "{stem} {name}: the level's own row is blank");
        let read = read_levels(&mut set, &play, &zone, &mut Pages::default(), &bm, id, 0);
        if found {
            let levels = read.unwrap_or_else(|e| panic!("{stem} {name}: {e}"));
            assert_eq!((levels[0].level, levels[0].width, levels[0].height), (0, bm.images[0].width, bm.images[0].height), "{stem} {name}");
            assert!(levels[0].data.windows(2).any(|w| w[0] != w[1]), "{stem} {name}: a flat picture");
        } else {
            assert!(matches!(read, Err(Error::NoData(_))), "{stem} {name}: {read:?}");
        }
    }
}

/// A populated zone row with an empty segment must recover the complete
/// image, including all mip levels or all six cube faces. Compare against a
/// direct read of the same tag from a map with pages of its own.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_campaign_empty_segments_match_the_source_pixels() {
    let group = crate::FourCc::new("bitm").unwrap();
    let cases: &[(&str, &str, &[&str])] = &[
        ("020_base", "010_jungle", &[
            r"fx\particles\weather\_bitmaps\rain_alpha",
            r"objects\levels\solo\010_jungle\dam_plasma_jail\bitmaps\jail_shield_mask",
            r"objects\levels\solo\010_jungle\dam_plasma_jail\bitmaps\plasma_jail",
            r"objects\levels\solo\010_jungle\dam_plasma_jail\bitmaps\plasma_jail_bump",
            r"objects\levels\solo\010_jungle\dam_plasma_jail\bitmaps\plasma_jail_illum",
        ]),
        ("020_base", "100_citadel", &[
            r"objects\vehicles\lod\bitmaps\lod_pelican",
            r"objects\vehicles\lod\bitmaps\lod_pelican_hull",
            r"objects\vehicles\lod\bitmaps\lod_phantom",
            r"objects\vehicles\lod\bitmaps\lod_phantom_diffuse",
        ]),
        ("010_jungle", "005_intro", &[
            r"levels\solo\010_jungle\bitmaps\water\cubemap_junglewalk_river_night",
            r"levels\solo\010_jungle\bitmaps\water\cubemap_junglewalk_stream_night",
        ]),
    ];
    for &(stem, source, names) in cases {
        let Some(mut indexed) = disc_indexed_set(stem) else { return };
        let mut direct = disc_set(source).unwrap();
        let (play, zone) = (indexed.main.play().unwrap(), indexed.main.zone().unwrap());
        let (src_play, src_zone) = (direct.main.play().unwrap(), direct.main.zone().unwrap());
        let mut pages = Pages::default();
        for &name in names {
            let id = indexed.main.find_tag(name, group).unwrap();
            let bm = Bitmap::read(&indexed.main.read_typed(id).unwrap()).unwrap();
            assert!(matches!(bm.locate(&zone, &play, id, 0), Err(Error::NoData(_))), "{stem} {name}");
            let src_id = direct.main.find_tag(name, group).unwrap();
            let src = Bitmap::read(&direct.main.read_typed(src_id).unwrap()).unwrap();
            src.locate(&src_zone, &src_play, src_id, 0).unwrap();
            let expected = read_levels(&mut direct, &src_play, &src_zone, &mut pages, &src, src_id, 0).unwrap();
            let got = read_levels(&mut indexed, &play, &zone, &mut Pages::default(), &bm, id, 0).unwrap();
            if bm.images[0].kind == Kind::Cube {
                assert_eq!(got.len(), 6, "{name}");
            } else {
                assert!(got.len() > 1, "{name}");
            }
            assert!(got == expected, "{stem} {name} differs from {source}");
        }
    }
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_packed_axis_reads_campaign_ctx1_tails() {
    let group = crate::FourCc::new("bitm").unwrap();
    for (stem, name, first_packed) in [
        ("020_base", r"objects\gear\human\residential\bitmaps\officemetal_bump", 5),
        ("040_voi", r"levels\solo\040_voi\bitmaps\concrete\lb_concrete_subwall_big_tile_bump", 5),
        ("050_floodvoi", r"objects\gear\human\industrial\bitmaps\box_wooden_small_metal_bits_bump", 3),
    ] {
        let Some(mut set) = disc_set(stem) else { return };
        let (play, zone) = (set.main.play().unwrap(), set.main.zone().unwrap());
        let id = set.main.find_tag(name, group).unwrap();
        let bm = Bitmap::read(&set.main.read_typed(id).unwrap()).unwrap();
        let levels = read_levels(&mut set, &play, &zone, &mut Pages::default(), &bm, id, 0).unwrap();
        assert_eq!(levels.last().unwrap().level, first_packed + 2, "{stem} {name}");
        let tail = &levels[first_packed as usize];
        assert_eq!((tail.format, tail.width), (Format::Ctx1, 16));
        assert!(tail.data.windows(2).any(|w| w[0] != w[1]), "{stem} {name}");
    }
}

/// `reference_grids` (two interleaved 2D pairs of two sizes, 4 with 8 and 16
/// with 32, `dxn_mono_alpha`) reads on Chill, where its rows are filled, and
/// on Zanzibar from Chill. `truth_skin_detail_bump` (128 with 512, a base in
/// the optional data each) reads on `020_base`.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_2d_pairs_of_two_sizes_read() {
    let group = crate::FourCc::new("bitm").unwrap();
    for (stem, name, widths) in [
        ("chill", r"shaders\default_bitmaps\bitmaps\reference_grids", [4u32, 8, 16, 32].as_slice()),
        ("zanzibar", r"shaders\default_bitmaps\bitmaps\reference_grids", [4, 8, 16, 32].as_slice()),
        ("020_base", r"objects\characters\truth\bitmaps\truth_skin_detail_bump", [128, 512].as_slice()),
    ] {
        let Some(mut set) = disc_indexed_set(stem) else { return };
        let (play, zone) = (set.main.play().unwrap(), set.main.zone().unwrap());
        let id = set.main.find_tag(name, group).unwrap();
        let bm = Bitmap::read(&set.main.read_typed(id).unwrap()).unwrap();
        let mut pages = Pages::default();
        assert_eq!(bm.images.len(), widths.len(), "{stem} {name}");
        for (i, &w) in widths.iter().enumerate() {
            let levels = read_levels(&mut set, &play, &zone, &mut pages, &bm, id, i).unwrap_or_else(|e| panic!("{stem} {name} image {i}: {e}"));
            assert_eq!((levels[0].level, levels[0].width), (0, w), "{stem} {name} image {i}");
            assert!(levels[0].data.windows(2).any(|p| p[0] != p[1]), "{stem} {name} image {i}: a flat picture");
        }
    }
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_sound_index_resolves_blank_rows_only_with_matching_layout() {
    use crate::sound::{Gestalt, samples};
    let mut set = disc_indexed_set("guardian").expect("set H3_ISO");
    let zone = set.main.zone().unwrap();
    let play = set.main.play().unwrap();
    let gestalt = Gestalt::read(&mut set.main).unwrap();
    let mut recovered = Vec::new();
    for id in set.main.tags_of_group(crate::FourCc::new("snd!").unwrap()) {
        let name = set.main.tag_name(id).unwrap().to_owned();
        let tag = set.main.read_typed(id).unwrap();
        let mut sound = gestalt.sound(&set.main, &tag, &name).unwrap();
        if !zone.resources[(sound.resource & 0xffff) as usize].is_empty() {
            continue;
        }
        let bytes = match samples(&mut set, &zone, &play, id, &sound) {
            Ok(b) => b,
            Err(Error::NoSamples(_)) => continue,
            Err(e) => panic!("{name}: {e}"),
        };
        assert!(!bytes.is_empty(), "{name}");
        for p in sound.ranges.iter().flat_map(|r| &r.permutations) {
            assert!(!sound.permutation_bytes(&bytes, p).unwrap().is_empty(), "{name}");
        }
        sound.codec.compression = 255;
        assert!(matches!(samples(&mut set, &zone, &play, id, &sound), Err(Error::NoSamples(why)) if why.contains("different codec")));
        recovered.push(name);
    }
    assert!(!recovered.is_empty(), "Guardian has blank sound rows with populated exports elsewhere");
}

/// Narrows has both recoverable blank rows and absent takes whose
/// metadata resembles other sounds. Keep both halves of that boundary.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_narrows_blank_sounds_require_their_own_takes() {
    use crate::sound::{Gestalt, available_samples, samples};
    let mut set = disc_indexed_set("chill").expect("set H3_ISO");
    let mut zone = Arc::unwrap_or_clone(set.main.zone().unwrap());
    let play = set.main.play().unwrap();
    let gestalt = Gestalt::read(&mut set.main).unwrap();
    let mut local = 0;
    let mut recovered = 0;
    let mut bytes = 0;
    let mut missing = std::collections::BTreeSet::new();
    let mut comparisons = std::collections::BTreeMap::new();
    for id in set.main.tags_of_group(crate::FourCc::new("snd!").unwrap()) {
        let name = set.main.tag_name(id).unwrap().to_owned();
        let tag = set.main.read_typed(id).unwrap();
        let sound = gestalt.sound(&set.main, &tag, &name).unwrap();
        let index = (sound.resource & 0xffff) as usize;
        if matches!(index, 1580 | 1581 | 2458 | 3153) {
            comparisons.insert(index, sound.clone());
        }
        let row = &zone.resources[index];
        if !row.is_empty() {
            local += 1;
            continue;
        }
        assert!(row.parent.is_none() && row.segment == -1, "{name}");
        match samples(&mut set, &zone, &play, id, &sound) {
            Ok(data) => {
                for take in sound.ranges.iter().flat_map(|r| &r.permutations) {
                    assert!(
                        !sound.permutation_bytes(&data, take).unwrap().is_empty(),
                        "{name}"
                    );
                }
                bytes += data.len();
                recovered += 1;
            }
            Err(Error::NoSamples(why)) => {
                assert_eq!(
                    why,
                    format!("{name}: empty resource {index}, no populated entry in the disc index")
                );
                assert!(missing.insert(index));
                assert_eq!(available_samples(&mut set, &zone, &play, id, &sound).unwrap(), None);
                if missing.len() == 1 {
                    let index_cache = set.resources.take();
                    assert!(matches!(
                        available_samples(&mut set, &zone, &play, id, &sound),
                        Err(Error::NoSamples(_))
                    ));
                    set.resources = index_cache;
                    zone.resources[index].flags = 1;
                    assert!(matches!(
                        available_samples(&mut set, &zone, &play, id, &sound),
                        Err(Error::Invalid(_))
                    ));
                    zone.resources[index].flags = 0;
                }
            }
            Err(e) => panic!("{name}: {e}"),
        }
    }
    assert_eq!(
        (local, recovered, bytes, missing.len()),
        (2041, 87, 11_749_376, 48)
    );
    // Flag melee variants 2 and 3 have the same codec, packet lengths
    // and sample counts, but their named takes are different.
    let (second, third) = (&comparisons[&1580], &comparisons[&1581]);
    assert_eq!(second.codec, third.codec);
    assert!(missing.contains(&1581) && !missing.contains(&1580));
    assert_eq!(second.ranges[0].permutations.len(), 3);
    assert_eq!(third.ranges[0].permutations.len(), 3);
    for (a, b) in second.ranges[0]
        .permutations
        .iter()
        .zip(&third.ranges[0].permutations)
    {
        assert_eq!((a.sample_size, &a.chunks), (b.sample_size, &b.chunks));
        assert_ne!(a.name, b.name);
    }
    // The Wraith driver entries do share take names. The Chief's data
    // is present elsewhere on the disc and has different sample counts.
    let (chief, elite) = (&comparisons[&2458], &comparisons[&3153]);
    assert!(missing.contains(&3153) && !missing.contains(&2458));
    assert_eq!(chief.ranges[0].permutations.len(), 3);
    assert_eq!(elite.ranges[0].permutations.len(), 3);
    for (a, b) in chief.ranges[0]
        .permutations
        .iter()
        .zip(&elite.ranges[0].permutations)
    {
        assert_eq!(a.name, b.name);
        assert_ne!(a.sample_size, b.sample_size);
    }
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_campaign_empty_sound_segments_require_exact_indexed_samples() {
    use crate::sound::{Gestalt, resource_bytes, samples};
    let snd = crate::FourCc::new("snd!").unwrap();
    let empty = Segment::parse([0xff; 16]);
    for (stem, expected, missing) in [
        ("020_base", 3, 6),
        ("030_outskirts", 21, 3),
        ("040_voi", 1, 3),
        ("050_floodvoi", 188, 0),
        ("070_waste", 16, 0),
        ("100_citadel", 2, 0),
        ("110_hc", 1, 2),
        ("120_halo", 37, 2),
    ] {
        let mut set = disc_indexed_set(stem).expect("set H3_ISO");
        let mut zone = Arc::unwrap_or_clone(set.main.zone().unwrap());
        let mut play = Arc::unwrap_or_clone(set.main.play().unwrap());
        let gestalt = Gestalt::read(&mut set.main).unwrap();
        let mut counts = (0, 0);
        let mut checked_door = false;
        for i in 0..zone.resources.len() {
            let e = zone.resources[i];
            let id = e.parent;
            if e.is_empty()
                || e.segment < 0
                || play.segments[e.segment as usize] != empty
                || set.main.tag_group(id).ok() != Some(snd)
            {
                continue;
            }
            let name = set.main.tag_name(id).unwrap().to_owned();
            let tag = set.main.read_typed(id).unwrap();
            let sound = gestalt.sound(&set.main, &tag, &name).unwrap();
            assert_eq!(sound.resource & 0xffff, i as u32);
            let bytes = match samples(&mut set, &zone, &play, id, &sound) {
                Ok(bytes) => bytes,
                Err(Error::NoSamples(e)) if e.contains("no populated entry") => {
                    counts.1 += 1;
                    continue;
                }
                Err(e) => panic!("{stem} {name}: {e}"),
            };
            counts.0 += 1;
            for p in sound.ranges.iter().flat_map(|r| &r.permutations) {
                assert!(
                    !sound.permutation_bytes(&bytes, p).unwrap().is_empty(),
                    "{name}"
                );
            }
            if stem == "020_base"
                && name == r"sound\device_machines\doors_lifts\dam_jail_close\dam_jail_close"
            {
                // Compare the exported bytes against a direct read without
                // an index. Production resolution never selects a level.
                let mut direct = disc_set("010_jungle").unwrap();
                let owner = direct.main.find_tag(&name, snd).unwrap();
                let z = direct.main.zone().unwrap();
                let p = direct.main.play().unwrap();
                let g = Gestalt::read(&mut direct.main).unwrap();
                let tag = direct.main.read_typed(owner).unwrap();
                let source = g.sound(&direct.main, &tag, &name).unwrap();
                checked_door = true;
                assert_eq!(bytes.len(), 36_864);
                assert_eq!(
                    bytes,
                    resource_bytes(&mut direct, &z, &p, owner, source.resource).unwrap()
                );

                // A conflicting owner, invalid type or partial segment is
                // never an invitation to bypass local resource validation.
                zone.resources[i].parent = crate::TagId(u32::MAX);
                assert!(matches!(
                    samples(&mut set, &zone, &play, id, &sound),
                    Err(Error::Invalid(_))
                ));
                zone.resources[i] = e;
                zone.resources[i].type_index = 0xfe;
                assert!(matches!(
                    samples(&mut set, &zone, &play, id, &sound),
                    Err(Error::Invalid(_))
                ));
                zone.resources[i] = e;
                let mut raw = empty.raw;
                raw[15] = 0;
                play.segments[e.segment as usize] = Segment::parse(raw);
                assert!(matches!(
                    samples(&mut set, &zone, &play, id, &sound),
                    Err(Error::Invalid(_))
                ));
                play.segments[e.segment as usize] = empty;
            }
        }
        assert_eq!(counts, (expected, missing), "{stem}");
        assert_eq!(checked_door, stem == "020_base");
    }
}
