//! Invented images only: per-format texels, Xbox swizzle, DXT blocks, cube
//! faces and mips through the Halo 1 path, and a conversion read back with
//! Halo 2's decoders.

use std::io::Cursor;

use h1_map::bitmap::{BITM, Bitmap, IMAGE_LEN, Image, ImageKind, Sequence, Sprite};
use map::build::TagSet;
use map::{CacheType, Map, ResourceFile};

use crate::bitmaps::convert::{IMAGE_CACHED, IMAGE_NONE_WORDS, LOD_ALIGN, convert_with};
use crate::bitmaps::decode::{decode_image, layout_len, stack};

pub(in crate::bitmaps) const SWZ: u16 = 0x9;
const LIN: u16 = 0x11;
pub(in crate::bitmaps) const DXT: u16 = 0x3;
const P8: u16 = 0xd;

pub(in crate::bitmaps) fn image(format: u16, kind: u16, [w, h, d]: [u16; 3], mips: u16, flags: u16) -> Image {
    let mut e = [0u8; IMAGE_LEN];
    e[0..4].copy_from_slice(&BITM.0.to_le_bytes());
    for (at, v) in [
        (4, w),
        (6, h),
        (8, d),
        (0xa, kind),
        (0xc, format),
        (0xe, flags),
        (0x14, mips),
    ] {
        e[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }
    let mut img = Image::parse(&e).unwrap();
    img.pixel_size = layout_len(&img).unwrap().next_multiple_of(LOD_ALIGN) as u32;
    img
}

fn one(format: u16, flags: u16, texel: &[u8]) -> [u8; 4] {
    let img = image(format, 0, [1, 1, 1], 0, flags);
    let mut px = vec![0u8; img.pixel_size as usize];
    px[..texel.len()].copy_from_slice(texel);
    let l = decode_image(&img, &px).unwrap();
    l[0].rgba[..4].try_into().unwrap()
}

#[test]
fn every_uncompressed_format_decodes_a_known_texel() {
    let cases: [(u16, &[u8], [u8; 4]); 10] = [
        (0, &[0x80], [255, 255, 255, 0x80]),          // A8
        (1, &[0x80], [0x80, 0x80, 0x80, 255]),        // Y8
        (2, &[0x40], [0x40; 4]),                      // AY8
        (3, &[0x10, 0x20], [0x10, 0x10, 0x10, 0x20]), // A8Y8: Y then A
        (6, &[0x00, 0xf8], [255, 0, 0, 255]),         // R5G6B5
        (8, &[0xe0, 0x83], [0, 255, 0, 255]),         // A1R5G5B5
        (9, &[0x0f, 0xf0], [0, 0, 255, 255]),         // A4R4G4B4
        (10, &[1, 2, 3, 0], [3, 2, 1, 255]),          // X8R8G8B8: B, G, R, X
        (11, &[1, 2, 3, 4], [3, 2, 1, 4]),            // A8R8G8B8: B, G, R, A
        (17, &[0x7f], [0x7f, 0x7f, 0x7f, 255]),       // P8 bump: the index, as luminance
    ];
    for (format, texel, want) in cases {
        let flags = if format == 17 { P8 } else { SWZ };
        assert_eq!(one(format, flags, texel), want, "format {format}");
    }
    // the disc's one linear format, rows padded to 64 bytes
    let img = image(9, 0, [3, 2, 1], 0, LIN);
    let mut px = vec![0u8; img.pixel_size as usize];
    px[64..66].copy_from_slice(&[0x0f, 0xf0]);
    let l = decode_image(&img, &px).unwrap();
    assert_eq!(
        &l[0].rgba[12..16],
        &[0, 0, 255, 255],
        "row 1 starts at byte 64"
    );
}

/// Xbox swizzle: the texel at (x, y) of a power-of-two image is stored at
/// the interleaving of x and y's bits, x in the lowest bit (for a non-square
/// image the longer side's extra bits come last).
fn morton(x: u32, y: u32, w: u32, h: u32) -> u32 {
    let (mut out, mut bit, mut sx, mut sy) = (0, 0, 1, 1);
    let (mut x, mut y) = (x, y);
    while sx < w || sy < h {
        if sx < w {
            out |= (x & 1) << bit;
            x >>= 1;
            sx <<= 1;
            bit += 1;
        }
        if sy < h {
            out |= (y & 1) << bit;
            y >>= 1;
            sy <<= 1;
            bit += 1;
        }
    }
    out
}

#[test]
fn swizzled_texels_land_at_their_interleaved_addresses() {
    for (w, h) in [(4u16, 4u16), (8, 2), (2, 8), (16, 16)] {
        // A8R8G8B8 texels whose blue byte is their stored index.
        let img = image(11, 0, [w, h, 1], 0, SWZ);
        let mut px = vec![0u8; img.pixel_size as usize];
        for i in 0..u32::from(w) * u32::from(h) {
            px[4 * i as usize..4 * i as usize + 4].copy_from_slice(&[i as u8, 0, 0, 255]);
        }
        let l = decode_image(&img, &px).unwrap();
        for y in 0..u32::from(h) {
            for x in 0..u32::from(w) {
                let at = 4 * (y * u32::from(w) + x) as usize;
                let want = morton(x, y, w.into(), h.into()) as u8;
                assert_eq!(l[0].rgba[at + 2], want, "{w}x{h} ({x}, {y})");
            }
        }
    }
}

/// DXT1 colour block: red and blue endpoints, texel i using code i % 4.
fn dxt1_block() -> [u8; 8] {
    let mut b = [0u8; 8];
    b[0..2].copy_from_slice(&0xf800u16.to_le_bytes());
    b[2..4].copy_from_slice(&0x001fu16.to_le_bytes());
    b[4..8].copy_from_slice(&0xe4e4_e4e4u32.to_le_bytes()); // codes 0,1,2,3 per row
    b
}

#[test]
fn dxt_blocks_decode() {
    let close = |a: u8, b: u8| a.abs_diff(b) <= 2;
    // DXT1: c0 > c1, so codes 2 and 3 are the 2/3 and 1/3 blends.
    let img = image(14, 0, [4, 4, 1], 0, DXT);
    let l = decode_image(&img, &dxt1_block()).unwrap();
    let px = l[0].rgba.as_chunks::<4>().0;
    assert_eq!(px[0], [255, 0, 0, 255]);
    assert_eq!(px[1], [0, 0, 255, 255]);
    assert!(close(px[2][0], 170) && close(px[2][2], 85), "{:?}", px[2]);
    assert!(close(px[3][0], 85) && close(px[3][2], 170), "{:?}", px[3]);
    // DXT3: explicit 4-bit alpha, texel i has alpha nibble i.
    let mut b = vec![0u8; 16];
    for (i, a) in b.iter_mut().take(8).enumerate() {
        *a = (((2 * i + 1) << 4) | (2 * i)) as u8;
    }
    b[8..].copy_from_slice(&dxt1_block());
    let l = decode_image(&image(15, 0, [4, 4, 1], 0, DXT), &b).unwrap();
    for (i, p) in l[0].rgba.as_chunks::<4>().0.iter().enumerate() {
        assert_eq!(p[3], (i as u8) * 17, "texel {i}");
    }
    // DXT5: alpha endpoints 255 and 0, every texel code 1 (= a1 = 0) but
    // texel 0, code 0 (= a0 = 255).
    let mut b = vec![255u8, 0];
    let codes: u64 = (1..16).fold(0, |c, i| c | 1 << (3 * i));
    b.extend_from_slice(&codes.to_le_bytes()[..6]);
    b.extend_from_slice(&dxt1_block());
    let l = decode_image(&image(16, 0, [4, 4, 1], 0, DXT), &b).unwrap();
    let px = l[0].rgba.as_chunks::<4>().0;
    assert_eq!((px[0][3], px[1][3], px[15][3]), (255, 0, 0));
}

#[test]
fn dxt_chains_stop_at_one_block_and_mips_follow_the_base() {
    // 16x16 DXT1 with 4 levels below: 16, 8, 4 stored (2x2 and 1x1 are not).
    let img = image(14, 0, [16, 16, 1], 4, DXT);
    assert_eq!(layout_len(&img).unwrap(), 128 + 32 + 8);
    // R5G6B5 2x2 with one mip: the 1x1 level follows the 4 base texels.
    let img = image(6, 0, [2, 2, 1], 1, SWZ);
    let mut px = vec![0u8; img.pixel_size as usize];
    px[8..10].copy_from_slice(&0x07e0u16.to_le_bytes());
    let l = decode_image(&img, &px).unwrap();
    assert_eq!(l.len(), 2);
    assert_eq!((l[1].width, &l[1].rgba[..]), (1, &[0u8, 255, 0, 255][..]));
}

#[test]
fn cube_faces_are_128_byte_aligned_and_stack_in_order() {
    let img = image(10, 2, [2, 2, 1], 0, SWZ);
    assert_eq!(layout_len(&img).unwrap(), 5 * 128 + 16);
    let mut px = vec![0u8; img.pixel_size as usize];
    for f in 0..6 {
        for t in 0..4 {
            px[f * 128 + 4 * t..f * 128 + 4 * t + 4].copy_from_slice(&[0, 0, f as u8 * 40, 0]);
        }
    }
    let l = decode_image(&img, &px).unwrap();
    assert_eq!(l.len(), 6);
    let s = stack(&l, 0).unwrap();
    assert_eq!((s.width, s.height), (2, 12));
    for f in 0..6 {
        assert_eq!(s.rgba[f * 16], f as u8 * 40, "face {f} row");
    }
    // a volume's slices stack the same way
    let img = image(10, 1, [2, 2, 4], 0, SWZ);
    let l = decode_image(&img, &vec![0u8; img.pixel_size as usize]).unwrap();
    assert_eq!(stack(&l, 0).unwrap().height, 8);
    assert!(stack(&l, 1).is_err(), "no such level");
}

#[test]
fn bad_images_are_refused() {
    let short = image(11, 0, [4, 4, 1], 0, SWZ);
    assert!(decode_image(&short, &[0u8; 63]).is_err());
    let white = Image {
        kind: ImageKind::White,
        ..short.clone()
    };
    assert!(decode_image(&white, &[0u8; 64]).is_err());
}

/// Custom Edition's uncompressed images are neither swizzled nor linear: each
/// level is tight row-major, one after the other, each cube face after the
/// one before. A 2x1 then 1x1 A8R8G8B8 chain, not Morton ordered (the 2x2
/// base's texels would be) and not padded to 64-byte rows.
#[test]
fn a_custom_edition_image_is_tight_rows_level_after_level() {
    const PACKED: u16 = 0x1;
    let img = image(11, 0, [2, 2, 1], 1, PACKED);
    assert_eq!(layout_len(&img).unwrap(), 16 + 4);
    let mut px = vec![0u8; 20];
    // Row-major: B, G, R, A of (0,0), (1,0), (0,1), (1,1), then the 1x1.
    for (t, b) in [10u8, 20, 30, 40, 50].into_iter().enumerate() {
        px[4 * t..4 * t + 4].copy_from_slice(&[b, 0, 0, 255]);
    }
    let l = decode_image(&img, &px).unwrap();
    assert_eq!(l.len(), 2);
    let base: Vec<u8> = l[0].rgba.chunks(4).map(|p| p[2]).collect();
    assert_eq!(base, [10, 20, 30, 40]);
    assert_eq!((l[1].level, l[1].width, l[1].rgba[2]), (1, 1, 50));
    // A cube's faces follow one another with no alignment.
    let cube = image(11, 2, [1, 1, 1], 0, PACKED);
    assert_eq!(layout_len(&cube).unwrap(), 6 * 4);
    let px: Vec<u8> = (0..6u8).flat_map(|f| [f * 10, 0, 0, 255]).collect();
    let l = decode_image(&cube, &px).unwrap();
    assert_eq!(l.len(), 6);
    assert_eq!(l[5].face, 5);
    assert_eq!(l[5].rgba[2], 50);
    // Too few bytes are refused.
    assert!(decode_image(&img, &px[..19]).is_err());
    // P8 bump, packed: the index as luminance, as on Xbox.
    let bump = image(17, 0, [2, 1, 1], 0, PACKED);
    let l = decode_image(&bump, &[0x10, 0x20]).unwrap();
    assert_eq!((l[0].rgba[0], l[0].rgba[4]), (0x10, 0x20));
    // An external DXT cube keeps every level down to 1x1 (one block each),
    // tight, with no face alignment: 4x4 with two mips is 3 blocks a face.
    let dxt = image(14, 2, [4, 4, 1], 2, DXT | 0x100);
    assert_eq!(layout_len(&dxt).unwrap(), 6 * 3 * 8);
    let l = decode_image(&dxt, &[0u8; 6 * 3 * 8]).unwrap();
    assert_eq!(l.len(), 18);
    assert_eq!((l[2].level, l[2].width, l[2].face), (2, 1, 0));
}

/// An image derived from a Custom Edition one (DXT5 re-encoded by `mask`)
/// is laid out the Halo 2 way, so it is not [`packed`]: its flags no longer
/// say "external", and `lod_bytes` takes the bytes the encoder made. Kept
/// external, a 256x256 chain's 87376 bytes were refused against the 87408 of
/// a tight chain (every derived shader bitmap of a CE map).
#[test]
fn a_bitmap_derived_from_a_custom_edition_image_is_not_a_tight_chain() {
    use crate::bitmaps::convert::lod_bytes;
    use crate::bitmaps::decode::packed;
    use crate::bitmaps::mask::{brightest_into_alpha, channel_into, cutout_bump, red_into_alpha};
    let src = image(14, 0, [256, 256, 1], 8, DXT | 0x100);
    assert!(packed(&src));
    // 256x256 DXT1 down to 1x1, a block each below 4x4.
    let tight = layout_len(&src).unwrap();
    assert_eq!(tight, (4096 + 1024 + 256 + 64 + 16 + 4 + 1 + 1 + 1) * 8);
    let px = vec![0x55u8; tight];
    let derived = [
        red_into_alpha(&src, &px, &src, &px).unwrap(),
        brightest_into_alpha(&src, &px, 1.0).unwrap(),
        cutout_bump(&src, &px).unwrap(),
        channel_into(&src, &px, 0, 2).unwrap(),
    ];
    for (img, bytes) in derived {
        assert!(!packed(&img), "{:?}", img.flags);
        assert_eq!(img.flags & 0x100, 0);
        // Halo 2's DXT5 rule stops at the first one-block level: 87376 bytes.
        assert_eq!(bytes.len(), 87376);
        assert_eq!(layout_len(&img).unwrap(), bytes.len());
        let (out, _) = lod_bytes(&img, bytes).unwrap();
        assert_eq!(out.len(), 87376usize.next_multiple_of(LOD_ALIGN));
    }
}

/// A Custom Edition DXT cube kept in the map (no external flag) whose
/// stored size is a tight chain reads as one (Yoyorast Island V2 tag 2174:
/// 64x64 DXT1, 6 mips, 16464 bytes where the Xbox layout needs 16808), and
/// converts into Halo 2's layout. Stored at the Xbox size it is Xbox data;
/// a tight chain cut short is still refused by name.
#[test]
fn a_custom_edition_dxt_cube_in_the_map_is_a_tight_chain() {
    use crate::bitmaps::convert::{halo2_layout, lod_bytes};
    use crate::bitmaps::decode::{packed, stored_tight};
    let mut cube = image(14, 2, [64, 64, 1], 6, DXT | 0x80);
    let xbox = cube.pixel_size as usize;
    assert!(!packed(&cube), "stored at the Xbox size it is Xbox data");
    let face = 2048 + 512 + 128 + 32 + 8 + 8 + 8;
    cube.pixel_size = (6 * face) as u32;
    assert_eq!(cube.pixel_size, 16464);
    assert!(stored_tight(&cube) && packed(&cube));
    assert_eq!(layout_len(&cube).unwrap(), 16464);
    assert!(xbox > 16464);
    let px: Vec<u8> = (0..16464u32).map(|i| (i / face as u32) as u8).collect();
    let l = decode_image(&cube, &px).unwrap();
    assert_eq!(l.len(), 6 * 7);
    let (out, bytes) = halo2_layout(&cube, px.clone()).unwrap();
    assert!(!packed(&out));
    assert_eq!(bytes.len(), layout_len(&out).unwrap());
    lod_bytes(&out, bytes).unwrap();
    // Short: named, not padded.
    let err = decode_image(&cube, &px[..16000]).unwrap_err().to_string();
    assert!(err.contains("16000 pixel bytes, the layout needs 16464"), "{err}");
    // A size that is neither layout's is not read as tight.
    cube.pixel_size = 16000;
    assert!(!stored_tight(&cube));
}

#[test]
fn a_conversion_reads_back_through_halo_2s_decoders() {
    let cube = image(14, 2, [8, 8, 1], 1, DXT);
    let flat = image(11, 0, [4, 2, 1], 2, SWZ);
    let mut bm = Bitmap {
        kind: 3,
        encoding: 2,
        usage: 1,
        flags: 4,
        detail_fade: 0.25,
        sharpen: 0.5,
        bump_height: 2.0,
        sprite_budget: [1, 4],
        color_plate: [64, 32],
        blur: 1.5,
        alpha_bias: -0.5,
        mipmap_count: 3,
        sprite_usage: 1,
        sprite_spacing: 2,
        sequences: vec![Sequence {
            name: "smoke".into(),
            first_image: 0,
            image_count: 2,
            sprites: vec![Sprite {
                image: 1,
                bounds: [0.0, 1.0, 0.0, 0.5],
                registration: [2.0, 3.0],
            }],
        }],
        images: vec![cube, flat],
    };
    bm.images[1].registration = [-3, 7];
    let data: Vec<Vec<u8>> = bm
        .images
        .iter()
        .enumerate()
        .map(|(i, img)| {
            (0..img.pixel_size)
                .map(|b| (b as u8).wrapping_mul(31).wrapping_add(i as u8))
                .collect()
        })
        .collect();
    let (out, report) = convert_with(&bm, |i| Ok(data[i].clone())).unwrap();
    assert!(report.iter().all(|r| r.trimmed == 0));
    let mut set = TagSet::new(CacheType::Multiplayer, "h1bitmaps", "invented\\h1bitmaps");
    let id = out.install(&mut set, "invented\\smoke").unwrap();
    let (bytes, _) = set.build().unwrap();
    let mut m = Map::from_reader(Cursor::new(bytes.clone())).unwrap();
    let d = tags::DecodedTag::read(&mut m, id).unwrap();
    let tags::TagData::Bitmap(b) = d.data else {
        panic!("not a bitmap")
    };
    let h = &b.header;
    assert_eq!(
        (h.kind.0, h.encoding_preference.0, h.usage.0, h.flags.0),
        (3, 2, 1, 4)
    );
    assert_eq!(
        (h.detail_fade, h.sharpen, h.bump_scale, h.blur, h.alpha_bias),
        (0.25, 0.5, 2.0, 1.5, -0.5)
    );
    assert_eq!(
        (
            h.sprite_budget_class.0,
            h.sprite_budget,
            h.source_width,
            h.source_height
        ),
        (1, 4, 64, 32)
    );
    assert_eq!(
        (h.requested_mips, h.sprite_usage.0, h.sprite_spacing),
        (3, 1, 2)
    );
    let s = &b.sequences[0];
    assert_eq!(
        (&s.wire.label[..5], s.wire.first_image, s.wire.image_count),
        (&b"smoke"[..], 0, 2)
    );
    assert_eq!(s.sprites[0].image_index, 1);
    assert_eq!(s.sprites[0].bounds, [0.0, 1.0, 0.0, 0.5]);
    assert_eq!(s.sprites[0].registration, [2.0, 3.0]);
    for (i, img) in b.images.iter().enumerate() {
        let h1 = &bm.images[i];
        assert_eq!(img.format, tags::PixelFormat::from(h1.format.raw()));
        assert_eq!(img.dimensions, [h1.width, h1.height, h1.depth]);
        assert_eq!(
            (img.mip_count, img.wire.flags.0),
            (h1.mip_count, h1.flags | IMAGE_CACHED)
        );
        assert_eq!(
            (img.wire.registration_x, img.wire.registration_y),
            (h1.registration[0], h1.registration[1])
        );
        assert_eq!(img.wire.runtime_id, id.0);
        let lod = img.lods[0].unwrap();
        assert_eq!(
            (lod.pointer.file, lod.size),
            (ResourceFile::Local, h1.pixel_size)
        );
        let at = lod.pointer.offset as usize;
        assert_eq!(
            &bytes[at..at + lod.size as usize],
            &data[i][..],
            "bytes copied as they are"
        );
        let desc = assets::texture_desc(img, 0).unwrap();
        let len = desc.layout().unwrap().total_size;
        let h2 = assets::bitmap::decode_bytes(&desc, &bytes[at..at + len]).unwrap();
        let h1 = decode_image(h1, &data[i]).unwrap();
        assert_eq!(h2.len(), h1.len());
        assert!(h2.iter().zip(&h1).all(|(a, b)| a.rgba == b.rgba));
        assert!(img.lods[1].is_none() && img.lods[2].is_none());
    }
    // As on every retail image: LOD pointers 1 and 2 and the three texture
    // cache handles are none, so the texture cache loads the pixels
    // instead of drawing whatever its slot 0 holds.
    let tag = m.tag(id).unwrap().clone();
    let at = tag.location.unwrap().address;
    let p = m.read_tag_bytes(id).unwrap();
    let word = |o: usize| u32::from_le_bytes(p[o..o + 4].try_into().unwrap());
    let images = (word(0x48) - at) as usize;
    for i in 0..2 {
        for w in IMAGE_NONE_WORDS {
            assert_eq!(word(images + 0x74 * i + w), u32::MAX, "image {i} +{w:#x}");
        }
        // Flagged as a cache resource, as every retail image is, or the
        // texture cache never loads it.
        let flags = u16::from_le_bytes([p[images + 0x74 * i + 0xe], p[images + 0x74 * i + 0xf]]);
        assert_eq!(
            flags & IMAGE_CACHED,
            IMAGE_CACHED,
            "image {i} flags {flags:#x}"
        );
    }
}

/// Halo PC (Custom Edition) images, uncompressed and tight (neither
/// swizzled nor linear), convert to the layout Halo 2's decoder takes:
/// power-of-two ones swizzled, every level and cube face; other 2D ones
/// linear at level 0; a DXT cube's blocks at Halo 2's face offsets. Each
/// is read back through `assets::texture_desc`, which refused Gephyrophobia's
/// lightmap pages ("uncompressed image is neither swizzled nor linear"),
/// and matches the Halo PC image decoded.
#[test]
fn a_halo_pc_image_converts_to_a_layout_halo_2_decodes() {
    const PACKED: u16 = 0x1; // power-of-two dimensions, nothing else
    let cases = [
        image(6, 0, [8, 4, 1], 3, PACKED),          // R5G6B5 lightmap page, mips
        image(11, 2, [4, 4, 1], 2, PACKED),         // A8R8G8B8 cube
        image(11, 0, [2, 2, 1], 1, PACKED | 0x100), // external, from bitmaps.map
        image(8, 0, [6, 3, 1], 0, 0),               // A1R5G5B5, not a power of two
        image(14, 2, [8, 8, 1], 3, DXT | 0x100),    // DXT1 cube, every level to 1x1
    ];
    for src in cases {
        let len = layout_len(&src).unwrap();
        let px: Vec<u8> = (0..len).map(|b| (b as u8).wrapping_mul(37).wrapping_add(5)).collect();
        let want = decode_image(&src, &px).unwrap();
        let bm = Bitmap {
            kind: 0,
            encoding: 0,
            usage: 0,
            flags: 0,
            detail_fade: 0.0,
            sharpen: 0.0,
            bump_height: 0.0,
            sprite_budget: [0; 2],
            color_plate: [0; 2],
            blur: 0.0,
            alpha_bias: 0.0,
            mipmap_count: 0,
            sprite_usage: 0,
            sprite_spacing: 0,
            sequences: vec![],
            images: vec![src.clone()],
        };
        let (out, _) = convert_with(&bm, |_| Ok(px.clone())).unwrap();
        let mut set = TagSet::new(CacheType::Multiplayer, "h1bitmaps", "invented\\h1bitmaps");
        let id = out.install(&mut set, "invented\\pc").unwrap();
        let (bytes, _) = set.build().unwrap();
        let mut m = Map::from_reader(Cursor::new(bytes.clone())).unwrap();
        let tags::TagData::Bitmap(b) = tags::DecodedTag::read(&mut m, id).unwrap().data else {
            panic!("not a bitmap")
        };
        let img = &b.images[0];
        let flags = img.wire.flags.0;
        assert_eq!(flags & 0x100, 0, "{src:?}: no external flag");
        let pow2 = src.width.is_power_of_two() && src.height.is_power_of_two();
        let want_flag = match (src.format.is_dxt(), pow2) {
            (true, _) => 0x2,
            (false, true) => 0x8,
            (false, false) => 0x10,
        };
        assert_eq!(flags & 0x1a, want_flag, "{src:?}: flags {flags:#x}");
        let desc = assets::texture_desc(img, 0).unwrap();
        let n = desc.layout().unwrap().total_size;
        let at = img.lods[0].unwrap().pointer.offset as usize;
        let got = assets::bitmap::decode_bytes(&desc, &bytes[at..at + n]).unwrap();
        // Halo 2 keeps fewer levels where its rules say so (a linear image
        // has one; a DXT chain stops at its first one-block level).
        for g in &got {
            let w = want
                .iter()
                .find(|l| (l.face, l.level) == (g.face, g.level))
                .unwrap();
            assert_eq!(g.rgba, w.rgba, "{src:?}: face {} level {}", g.face, g.level);
        }
        let levels = if pow2 { 1 + u32::from(src.mip_count) } else { 1 };
        let faces = if src.kind == ImageKind::Cube { 6 } else { 1 };
        if !src.format.is_dxt() {
            assert_eq!(got.len() as u32, levels * faces, "{src:?}");
        } else {
            assert_eq!(got.len(), 6 * 2, "8x8 DXT: 8x8 and 4x4 a face");
        }
    }
    // A non-power-of-two cube has neither Halo 2 form: a named error.
    let cube = image(11, 2, [3, 3, 1], 0, 0);
    let px = vec![0u8; layout_len(&cube).unwrap()];
    let err = crate::bitmaps::convert::halo2_layout(&cube, px).unwrap_err();
    assert!(err.to_string().contains("not powers of two"), "{err}");
}

/// A Halo PC lightmap page (R5G6B5, tight rows, external) composed into a
/// cluster page comes out swizzled, without the external flag, and reads
/// back through Halo 2's decoder as the Halo 1 texels at half light, each
/// where its piece put it. Gephyrophobia's pages kept the Halo PC flags and
/// drew 0 of 17 materials ("neither swizzled nor linear").
#[test]
fn a_halo_pc_lightmap_page_composes_to_a_swizzled_halo_2_page() {
    use crate::bitmaps::atlas::{ClusterPage, Piece, compose_with, to_halo2_light};
    use h1_map::bitmap::PixelFormat;
    let src = image(6, 0, [8, 4, 1], 0, 0x1 | 0x100);
    let len = layout_len(&src).unwrap();
    assert_eq!(len, 8 * 4 * 2, "tight R5G6B5 rows");
    let px: Vec<u8> = (0..len).map(|b| (b as u8).wrapping_mul(29).wrapping_add(3)).collect();
    let bm = Bitmap {
        kind: 3,
        encoding: 0,
        usage: 0,
        flags: 0,
        detail_fade: 0.0,
        sharpen: 0.0,
        bump_height: 0.0,
        sprite_budget: [0; 2],
        color_plate: [0; 2],
        blur: 0.0,
        alpha_bias: 0.0,
        mipmap_count: 0,
        sprite_usage: 0,
        sprite_spacing: 0,
        sequences: vec![],
        images: vec![src.clone()],
    };
    // The whole page, its border around it, in a 16x8 cluster page.
    let pages = [ClusterPage {
        size: [16, 8],
        pieces: vec![Piece { page: Some(0), page_size: [8, 4], from: [0, 0, 8, 4], at: [0, 0] }],
        triangles: Vec::new(),
    }];
    let (_, out) = compose_with(bm, |_| Ok(px.clone()), &pages).unwrap();
    let mut set = TagSet::new(CacheType::Multiplayer, "h1lightmap", "invented\\h1lightmap");
    let id = out.install(&mut set, "invented\\lightmap").unwrap();
    let (bytes, _) = set.build().unwrap();
    let mut m = Map::from_reader(Cursor::new(bytes.clone())).unwrap();
    let tags::TagData::Bitmap(b) = tags::DecodedTag::read(&mut m, id).unwrap().data else {
        panic!("not a bitmap")
    };
    let img = &b.images[0];
    let flags = img.wire.flags.0;
    assert_eq!(flags & 0x100, 0, "no external flag: {flags:#x}");
    assert_eq!(flags & 0x18, 0x8, "swizzled: {flags:#x}");
    let desc = assets::texture_desc(img, 0).unwrap();
    let n = desc.layout().unwrap().total_size;
    let at = img.lods[0].unwrap().pointer.offset as usize;
    let got = assets::bitmap::decode_bytes(&desc, &bytes[at..at + n]).unwrap();
    assert_eq!((got[0].width, got[0].height), (16, 8));
    let mut half = px.clone();
    to_halo2_light(&mut half, PixelFormat::R5G6B5).unwrap();
    let want = decode_image(&src, &half).unwrap();
    let texel = |rgba: &[u8], w: u32, x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        rgba[i..i + 4].to_vec()
    };
    for y in 0..4 {
        for x in 0..8 {
            assert_eq!(
                texel(&got[0].rgba, 16, x + 1, y + 1),
                texel(&want[0].rgba, 8, x, y),
                "texel {x},{y}"
            );
        }
    }
}

/// A Halo 1 page (R5G6B5, swizzled) with two charts and Halo 1's padding
/// checker (`0xffe0`, `0xf800`) around them, composed into a cluster page:
/// every texel the charts' triangles cover comes out as Halo 1's at half
/// light, a padding-yellow texel inside a chart included (padding colours
/// can be real light); every other texel, the piece's border and the black
/// around it too, takes its nearest covered texel's light, so no halved
/// padding (`0x8400`, `0x8000`) is left outside the charts.
#[test]
fn texels_no_chart_covers_take_their_nearest_chart_texel() {
    use crate::bitmaps::atlas::{ClusterPage, Piece, compose_with, covered, to_halo2_light};
    use h1_map::bitmap::PixelFormat;
    let (w, h) = (16u32, 8u32);
    // Chart A: a quad over texels x 1..=4, y 1..=3. Chart B: a triangle
    // (9, 2), (13, 2), (9, 6), covering texels x >= 9, y >= 2, x + y <= 14.
    let in_a = |x: u32, y: u32| (1..=4).contains(&x) && (1..=3).contains(&y);
    let in_b = |x: u32, y: u32| x >= 9 && y >= 2 && x + y <= 14;
    let mut linear = vec![0u16; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            linear[(y * w + x) as usize] = if in_a(x, y) {
                0x2000 | (x << 6 | y) as u16
            } else if in_b(x, y) {
                0x0800 | (x << 6 | y) as u16
            } else if (x + y) % 2 == 0 {
                0xffe0
            } else {
                0xf800
            };
        }
    }
    linear[(2 * w + 2) as usize] = 0xffe0;
    let bytes: Vec<u8> = linear.iter().flat_map(|v| v.to_le_bytes()).collect();
    let src = image(6, 0, [w as u16, h as u16, 1], 0, 0x9);
    let px = gfx::swizzle::swizzle(&bytes, w, h, 1, 2).unwrap();
    let bm = Bitmap {
        kind: 3,
        encoding: 0,
        usage: 0,
        flags: 0,
        detail_fade: 0.0,
        sharpen: 0.0,
        bump_height: 0.0,
        sprite_budget: [0; 2],
        color_plate: [0; 2],
        blur: 0.0,
        alpha_bias: 0.0,
        mipmap_count: 0,
        sprite_usage: 0,
        sprite_spacing: 0,
        sequences: vec![],
        images: vec![src],
    };
    let piece = Piece { page: Some(0), page_size: [w, h], from: [0, 0, w, h], at: [0, 0] };
    let size = [32u32, 16];
    let uv = |x: f32, y: f32| piece.map([x / w as f32, y / h as f32], size);
    let triangles = vec![
        [uv(1.0, 1.0), uv(5.0, 1.0), uv(5.0, 4.0)],
        [uv(1.0, 1.0), uv(5.0, 4.0), uv(1.0, 4.0)],
        [uv(9.0, 2.0), uv(13.0, 2.0), uv(9.0, 6.0)],
    ];
    let pages = [ClusterPage { size, pieces: vec![piece], triangles }];
    let (_, out) = compose_with(bm, |_| Ok(px.clone()), &pages).unwrap();
    let n = (size[0] * size[1]) as usize;
    let got = gfx::swizzle::unswizzle(&out.raw[0].0[..2 * n], size[0], size[1], 1, 2).unwrap();
    let got: Vec<u16> = got.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
    let mut half = bytes.clone();
    to_halo2_light(&mut half, PixelFormat::R5G6B5).unwrap();
    let half: Vec<u16> = half.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
    // The coverage is the charts' texels, one texel in (the border).
    let cover = covered(size, &pages[0].triangles, &pages[0].pieces);
    let mut kept = Vec::new();
    for y in 0..size[1] {
        for x in 0..size[0] {
            let i = (y * size[0] + x) as usize;
            let chart = x >= 1 && y >= 1 && x <= w && y <= h && (in_a(x - 1, y - 1) || in_b(x - 1, y - 1));
            assert_eq!(cover[i], chart, "coverage of {x},{y}");
            if chart {
                assert_eq!(got[i], half[((y - 1) * w + x - 1) as usize], "chart texel {x},{y}");
                kept.push((x, y, got[i]));
            }
        }
    }
    assert_eq!(got[(3 * size[0] + 3) as usize], 0x8400, "real yellow light kept");
    for y in 0..size[1] {
        for x in 0..size[0] {
            let i = (y * size[0] + x) as usize;
            if cover[i] {
                continue;
            }
            let d = |&(cx, cy, _): &(u32, u32, u16)| (cx as i64 - x as i64).pow(2) + (cy as i64 - y as i64).pow(2);
            let best = kept.iter().map(d).min().unwrap();
            assert!(
                kept.iter().any(|k| d(k) == best && k.2 == got[i]),
                "{x},{y} took {:#06x}, not a nearest chart texel's",
                got[i]
            );
            assert!(got[i] != 0x8400 && got[i] != 0x8000, "padding left at {x},{y}");
        }
    }
}

#[test]
fn short_pixels_are_refused_and_long_ones_cut() {
    let img = image(11, 0, [4, 4, 1], 0, SWZ);
    let bm = |img: Image| Bitmap {
        kind: 0,
        encoding: 0,
        usage: 0,
        flags: 0,
        detail_fade: 0.0,
        sharpen: 0.0,
        bump_height: 0.0,
        sprite_budget: [0; 2],
        color_plate: [0; 2],
        blur: 0.0,
        alpha_bias: 0.0,
        mipmap_count: 0,
        sprite_usage: 0,
        sprite_spacing: 0,
        sequences: vec![],
        images: vec![img],
    };
    assert!(convert_with(&bm(img.clone()), |_| Ok(vec![0; 63])).is_err());
    let (_, r) = convert_with(&bm(img.clone()), |_| Ok(vec![0; 200])).unwrap();
    assert_eq!((r[0].lod_size, r[0].trimmed), (128, 72));
    let (_, r) = convert_with(&bm(img), |_| Ok(vec![0; 64])).unwrap();
    assert_eq!((r[0].lod_size, r[0].trimmed), (128, -64));
}

/// An alpha block keeps its extremes exactly and every texel within half
/// a step of the 8-value mode, read back with Halo 2's decoder.
#[test]
fn an_alpha_block_reads_back_within_half_a_step() {
    use crate::bitmaps::mask::alpha_block;
    use gfx::dxt::{BcKind, decode_block};
    let a: [u8; 16] = std::array::from_fn(|k| ((k * 37) % 200 + 20) as u8);
    let mut block = [0u8; 16];
    block[..8].copy_from_slice(&alpha_block(&a));
    let back = decode_block(BcKind::Bc3, &block);
    let (hi, lo) = (*a.iter().max().unwrap(), *a.iter().min().unwrap());
    let step = u32::from(hi - lo) / 7 + 1;
    for (k, px) in back.iter().enumerate() {
        assert!(u32::from(px[3].abs_diff(a[k])) <= step / 2 + 1, "texel {k}: {} for {}", px[3], a[k]);
    }
    assert!(back.iter().any(|p| p[3] == hi) && back.iter().any(|p| p[3] == lo));
    // One value: both endpoints it, every index 0.
    assert_eq!(alpha_block(&[9; 16]), [9, 9, 0, 0, 0, 0, 0, 0]);
}

/// A DXT1 four-colour block decoded and encoded again is the same block
/// when its endpoints are both among its texels.
#[test]
fn a_colour_block_survives_a_round_trip() {
    use crate::bitmaps::mask::colour_block;
    use gfx::dxt::{BcKind, decode_block};
    let mut block = [0u8; 8];
    block[0..2].copy_from_slice(&0xf81fu16.to_le_bytes());
    block[2..4].copy_from_slice(&0x07e0u16.to_le_bytes());
    block[4..8].copy_from_slice(&0x1b4e_e4e4u32.to_le_bytes());
    let px = decode_block(BcKind::Bc1, &block);
    let rgb: [[u8; 3]; 16] = std::array::from_fn(|k| [px[k][0], px[k][1], px[k][2]]);
    assert_eq!(colour_block(&rgb), block);
    // As DXT5's colour half it reads back the same.
    let mut full = [0u8; 16];
    full[8..].copy_from_slice(&colour_block(&rgb));
    let again = decode_block(BcKind::Bc3, &full);
    for k in 0..16 {
        assert_eq!(again[k][..3], px[k][..3], "texel {k}");
    }
}

/// Halo 1's reflection mask goes into the alpha at half (Halo 2's
/// lighting pass doubles the alpha): 0 stays 0, a full mask doubles back
/// to full, and no non-zero mask is lost.
#[test]
fn the_reflection_mask_is_halved_for_halo2s_doubling() {
    use crate::bitmaps::mask::halo2_reflection_mask;
    assert_eq!(halo2_reflection_mask(0), 0);
    assert_eq!(halo2_reflection_mask(1), 1);
    assert_eq!(halo2_reflection_mask(2), 1);
    assert_eq!(halo2_reflection_mask(128), 64);
    assert_eq!(halo2_reflection_mask(255), 128);
    for red in 0..=255u8 {
        // Doubled as Halo 2 draws it, within one step of Halo 1's mask.
        let drawn = (u16::from(halo2_reflection_mask(red)) * 2).min(255);
        assert!(drawn.abs_diff(u16::from(red)) <= 1, "red {red}: drawn {drawn}");
    }
}

#[test]
fn an_opaque_card_and_its_normal_share_the_normal_alpha_cutout_at_each_mip() {
    use crate::bitmaps::mask::cutout_into_alpha;
    let base = image(14, 0, [8, 8, 1], 1, DXT | 0x100);
    let red = [0, 0xf8, 0, 0, 0, 0, 0, 0].repeat(5);
    let normal = image(11, 0, [8, 8, 1], 1, 0x100);
    // CE BGRA, both mips tightly packed. Alternate the coverage at the
    // second mip so the test catches sampling level zero for every mip.
    let pixels: Vec<u8> = (0..80)
        .flat_map(|i| [255, 128, 128, if (i % 2 == 0) == (i < 64) { 127 } else { 128 }])
        .collect();
    let bake = |source: &Image, px: &[u8]| {
        let (image, data) = cutout_into_alpha(source, px, &normal, &pixels).unwrap();
        decode_image(&image, &data).unwrap()
    };
    let colour = bake(&base, &red);
    let depth = bake(&normal, &pixels);
    assert_eq!((colour.len(), depth.len()), (2, 2));
    for (level, (c, d)) in colour.iter().zip(&depth).enumerate() {
        for (i, (a, b)) in c.rgba.chunks_exact(4).zip(d.rgba.chunks_exact(4)).enumerate() {
            assert_eq!(&a[..3], &[255, 0, 0]);
            assert!(b[2] > 240 && b[0].abs_diff(128) < 8 && b[1].abs_diff(128) < 8);
            assert_eq!(a[3], if i % 2 == level { 0 } else { 255 });
            assert_eq!(a[3], b[3]);
        }
    }
}

/// A DXT1 base with one mip level and an invented A8R8G8B8 mask: the
/// result is DXT5 of the same size and chain, its colours the base's, its
/// alpha half the mask's red (level 0 within a DXT5 alpha step; level 1
/// the mask sampled at every other texel, within a step).
#[test]
fn a_base_takes_its_masks_red_as_alpha() {
    use crate::bitmaps::decode::texture_desc;
    use crate::bitmaps::mask::red_into_alpha;
    let base = image(14, 0, [8, 8, 1], 1, DXT);
    let mut block = [0u8; 8];
    block[0..2].copy_from_slice(&0xf800u16.to_le_bytes());
    block[2..4].copy_from_slice(&0x001fu16.to_le_bytes());
    block[4..8].copy_from_slice(&0xe4e4_e4e4u32.to_le_bytes());
    let base_px: Vec<u8> = block.iter().copied().cycle().take(base.pixel_size as usize).collect();
    let mask = image(11, 0, [8, 8, 1], 0, LIN);
    let pitch = texture_desc(&mask).unwrap().pitch as usize;
    let mut mask_px = vec![0u8; mask.pixel_size as usize];
    for y in 0..8 {
        for x in 0..8 {
            // B, G, R, A: red ramps along x, green and blue are noise.
            mask_px[y * pitch + x * 4..][..4].copy_from_slice(&[0x55, 0xaa, (x * 32) as u8, 0x10]);
        }
    }
    let (img, px) = red_into_alpha(&base, &base_px, &mask, &mask_px).unwrap();
    assert_eq!(img.format, h1_map::bitmap::PixelFormat::Dxt5);
    assert_eq!((img.width, img.height, img.mip_count), (8, 8, 1));
    assert_eq!(img.flags & h1_map::bitmap::FLAG_COMPRESSED, h1_map::bitmap::FLAG_COMPRESSED);
    assert_eq!(img.pixel_size as usize, px.len());
    let want = decode_image(&base, &base_px).unwrap();
    let got = decode_image(&img, &px).unwrap();
    assert_eq!(got.len(), 2);
    for (g, w) in got.iter().zip(&want) {
        assert_eq!((g.width, g.height), (w.width, w.height));
        for t in 0..(g.width * g.height) as usize {
            assert_eq!(g.rgba[t * 4..t * 4 + 3], w.rgba[t * 4..t * 4 + 3], "level {} texel {t}", g.level);
            let x = t as u32 % g.width;
            let red = crate::bitmaps::mask::halo2_reflection_mask((x * (8 / g.width) * 32) as u8);
            let a = g.rgba[t * 4 + 3];
            // Within half a step of the block's 8-value mode (its range
            // over 14): 96 over level 0's blocks, 192 over level 1's.
            let tolerance = if g.width == 8 { 8 } else { 15 };
            assert!(a.abs_diff(red) <= tolerance, "level {} texel {t}: alpha {a}, red {red}", g.level);
        }
    }
    // The same inputs give the same bytes.
    assert_eq!(red_into_alpha(&base, &base_px, &mask, &mask_px).unwrap().1, px);
}

/// A multi-image base takes the mask image of its own index when the
/// counts agree (b30's two-image `light fixtures` over its two-image
/// `multi`), a single-image mask's only image otherwise; any other
/// pairing, or an empty bitmap, is refused.
#[test]
fn a_multi_image_base_pairs_its_mask_images_by_index() {
    use crate::bitmaps::mask::paired_image;
    let same = paired_image(2, 2).unwrap();
    assert_eq!((same(0), same(1)), (0, 1));
    let one = paired_image(3, 1).unwrap();
    assert_eq!((one(0), one(1), one(2)), (0, 0, 0));
    assert!(paired_image(2, 3).is_err());
    assert!(paired_image(3, 2).is_err());
    assert!(paired_image(0, 1).is_err());
    assert!(paired_image(1, 0).is_err());
}

/// A DXT1 image (red and blue endpoints, each row the four palette
/// entries): the result keeps its colours exactly and takes `gain` times
/// each texel's brightest channel as alpha (255, 255, 170, 170 along a
/// row; at gain 0.5 half that; at gain 2 saturated), within a DXT5 alpha
/// step.
#[test]
fn an_image_takes_its_brightest_channel_as_alpha() {
    use crate::bitmaps::mask::{brightest, brightest_into_alpha};
    assert_eq!(brightest(10, 200, 30, 1.0), 200);
    assert_eq!(brightest(10, 200, 30, 0.5), 100);
    assert_eq!(brightest(10, 200, 30, 2.0), 255);
    let base = image(14, 0, [8, 8, 1], 1, DXT);
    let mut block = [0u8; 8];
    block[0..2].copy_from_slice(&0xf800u16.to_le_bytes());
    block[2..4].copy_from_slice(&0x001fu16.to_le_bytes());
    block[4..8].copy_from_slice(&0xe4e4_e4e4u32.to_le_bytes());
    let px: Vec<u8> = block.iter().copied().cycle().take(base.pixel_size as usize).collect();
    let want = decode_image(&base, &px).unwrap();
    for gain in [1.0f32, 0.5, 2.0] {
        let (img, out) = brightest_into_alpha(&base, &px, gain).unwrap();
        assert_eq!(img.format, h1_map::bitmap::PixelFormat::Dxt5);
        assert_eq!((img.width, img.height, img.mip_count), (8, 8, 1));
        assert_eq!(img.pixel_size as usize, out.len());
        let got = decode_image(&img, &out).unwrap();
        assert_eq!(got.len(), 2);
        for (g, w) in got.iter().zip(&want) {
            for t in 0..(g.width * g.height) as usize {
                let c = &w.rgba[t * 4..t * 4 + 3];
                assert_eq!(&g.rgba[t * 4..t * 4 + 3], c, "gain {gain} level {} texel {t}", g.level);
                let a = g.rgba[t * 4 + 3];
                let expect = brightest(c[0], c[1], c[2], gain);
                // Half a step of the block's 8-value mode over its range
                // (at most 255 / 7 / 2).
                assert!(a.abs_diff(expect) <= 19, "gain {gain} level {} texel {t}: {a} vs {expect}", g.level);
            }
        }
        assert_eq!(brightest_into_alpha(&base, &px, gain).unwrap().1, out);
    }
}

/// An `senv` base (invented A8R8G8B8, alpha ramping along x as Blood
/// Gulch's DXT3 roof base varies, 153 to 221) on `tex_bump_env`: DXT5 of
/// the same size, its colours kept, its alpha half its own, rounded up,
/// so the stem's doubled colour-pass alpha weighs the reflection as Halo
/// 1's framebuffer alpha does. An opaque texel stays a full mask.
#[test]
fn an_environment_base_takes_half_its_own_alpha() {
    use crate::bitmaps::decode::texture_desc;
    use crate::bitmaps::mask::{halo2_reflection_mask, half_alpha};
    let base = image(11, 0, [8, 8, 1], 0, LIN);
    let pitch = texture_desc(&base).unwrap().pitch as usize;
    let mut px = vec![0u8; base.pixel_size as usize];
    for y in 0..8 {
        for x in 0..8 {
            // B, G, R, A: a uniform warm grey; the alpha is the same in a
            // 4x4 block, 153 on the left blocks, 255 on the right.
            let a = if x < 4 { 153 } else { 255 };
            px[y * pitch + x * 4..][..4].copy_from_slice(&[108, 115, 119, a]);
        }
    }
    let (img, out) = half_alpha(&base, &px).unwrap();
    assert_eq!(img.format, h1_map::bitmap::PixelFormat::Dxt5);
    assert_eq!((img.width, img.height), (8, 8));
    assert_eq!(img.pixel_size as usize, out.len());
    let want = decode_image(&base, &px).unwrap();
    let got = decode_image(&img, &out).unwrap();
    for t in 0..64usize {
        let (g, w) = (&got[0].rgba[t * 4..t * 4 + 4], &want[0].rgba[t * 4..t * 4 + 4]);
        // DXT1-quality colour: within a 5-6-5 step.
        for c in 0..3 {
            assert!(g[c].abs_diff(w[c]) <= 8, "texel {t}: {g:?} vs {w:?}");
        }
        assert_eq!(g[3], halo2_reflection_mask(w[3]), "texel {t}");
    }
    assert_eq!((halo2_reflection_mask(153), halo2_reflection_mask(255)), (77, 128));
    assert_eq!(half_alpha(&base, &px).unwrap().1, out);
}

/// A Halo 1 multipurpose map's blue (invented A8R8G8B8) as a Halo 2
/// change-colour map: DXT5 of the same size, the blue in the channel asked
/// for (red: change colour 0), every other channel, alpha included, 0 (a
/// non-zero alpha would tint by change colour 3 as well). Each 4x4 block
/// is uniform here, so the values come back exactly.
#[test]
fn a_multipurpose_blue_becomes_one_change_colour_channel() {
    use crate::bitmaps::decode::texture_desc;
    use crate::bitmaps::mask::channel_into;
    let mask = image(11, 0, [8, 8, 1], 0, LIN);
    let pitch = texture_desc(&mask).unwrap().pitch as usize;
    let mut px = vec![0u8; mask.pixel_size as usize];
    for y in 0..8 {
        for x in 0..8 {
            // B, G, R, A: blue is the mask (left half full, right empty),
            // red and green are the reflection and glow masks.
            let b = if x < 4 { 0xff } else { 0 };
            px[y * pitch + x * 4..][..4].copy_from_slice(&[b, 0x40, 0x80, 0xff]);
        }
    }
    for to in 0..4 {
        let (img, out) = channel_into(&mask, &px, 2, to).unwrap();
        assert_eq!(img.format, h1_map::bitmap::PixelFormat::Dxt5);
        assert_eq!((img.width, img.height), (8, 8));
        assert_eq!(img.pixel_size as usize, out.len());
        let got = decode_image(&img, &out).unwrap();
        assert_eq!(got.len(), 1);
        for t in 0..64 {
            let want = if t % 8 < 4 { 0xff } else { 0 };
            for c in 0..4 {
                let w = if c == to { want } else { 0 };
                assert_eq!(got[0].rgba[t * 4 + c], w, "to {to} texel {t} channel {c}");
            }
        }
        assert_eq!(channel_into(&mask, &px, 2, to).unwrap().1, out);
    }
    assert!(channel_into(&mask, &px, 2, 4).is_err());
}

/// A DXT3 leaf base (8x8, one mip) whose four level-0 blocks are clear,
/// alpha 119, alpha 136 and opaque: its cut-out bump is DXT5 of the same
/// size and chain, every texel the flat normal (within a step of
/// `default_vector`'s 128, 128, 255), its alpha 0 below 128 and 255 from
/// it, exactly; level 1 (the clear block again) is all 0.
#[test]
fn a_cut_out_base_gives_a_flat_bump_with_its_binary_alpha() {
    use crate::bitmaps::mask::{CUTOUT_THRESHOLD, cutout_bump};
    const DXT3: u16 = 15;
    let base = image(DXT3, 0, [8, 8, 1], 1, DXT);
    let block = |nibble: u8| {
        let mut b = [0u8; 16];
        b[..8].fill(nibble << 4 | nibble);
        // A green DXT1 colour half, as Halo 1's leaves are.
        b[8..10].copy_from_slice(&0x07e0u16.to_le_bytes());
        b[10..12].copy_from_slice(&0x0200u16.to_le_bytes());
        b
    };
    let px: Vec<u8> = [0x0, 0x7, 0x8, 0xf]
        .into_iter()
        .flat_map(block)
        .cycle()
        .take(base.pixel_size as usize)
        .collect();
    let (img, out) = cutout_bump(&base, &px).unwrap();
    assert_eq!(img.format, h1_map::bitmap::PixelFormat::Dxt5);
    assert_eq!((img.width, img.height, img.mip_count), (8, 8, 1));
    assert_eq!(img.pixel_size as usize, out.len());
    let want = decode_image(&base, &px).unwrap();
    let got = decode_image(&img, &out).unwrap();
    assert_eq!(got.len(), 2);
    for (g, w) in got.iter().zip(&want) {
        assert_eq!((g.width, g.height), (w.width, w.height));
        for t in 0..(g.width * g.height) as usize {
            let n = &g.rgba[t * 4..t * 4 + 3];
            assert!(
                n[0].abs_diff(128) <= 1 && n[1].abs_diff(128) <= 1 && n[2] == 255,
                "level {} texel {t}: normal {n:?}",
                g.level
            );
            let a = w.rgba[t * 4 + 3];
            let cut = if a >= CUTOUT_THRESHOLD { 255 } else { 0 };
            assert_eq!(
                g.rgba[t * 4 + 3],
                cut,
                "level {} texel {t}: base alpha {a}",
                g.level
            );
        }
    }
    // The threshold sits between the second and third blocks.
    let top = &got[0];
    let alpha_at = |x: u32, y: u32| top.rgba[((y * 8 + x) * 4 + 3) as usize];
    assert_eq!(
        [
            alpha_at(0, 0),
            alpha_at(4, 0),
            alpha_at(0, 4),
            alpha_at(4, 4)
        ],
        [0, 0, 255, 255]
    );
    assert!(got[1].rgba.as_chunks::<4>().0.iter().all(|t| t[3] == 0));
    assert_eq!(cutout_bump(&base, &px).unwrap().1, out);
}

/// A picture made opaque keeps its colour and samples alpha 255 in every
/// format with an alpha it can set, through the swizzled, linear and DXT
/// paths; the formats whose alpha it can't set are left as they are.
#[test]
fn an_opaque_copy_keeps_the_colour_and_drops_the_alpha() {
    use crate::bitmaps::convert::force_opaque;
    use h1_map::bitmap::PixelFormat;
    let decode = |format: u16, flags: u16, px: &[u8]| {
        let img = image(format, 0, [1, 1, 1], 0, flags);
        let mut b = vec![0u8; img.pixel_size as usize];
        b[..px.len()].copy_from_slice(px);
        let before: [u8; 4] = decode_image(&img, &b).unwrap()[0].rgba[..4]
            .try_into()
            .unwrap();
        let done = force_opaque(PixelFormat::from_raw(format), &mut b);
        let after: [u8; 4] = decode_image(&img, &b).unwrap()[0].rgba[..4]
            .try_into()
            .unwrap();
        (before, after, done)
    };
    for (format, texel) in [
        (0u16, &[0x10u8][..]),   // A8
        (8, &[0xe0, 0x03][..]),  // A1R5G5B5, alpha bit clear
        (9, &[0x0f, 0x30][..]),  // A4R4G4B4, alpha 3
        (10, &[1, 2, 3, 0][..]), // X8R8G8B8
        (11, &[1, 2, 3, 4][..]), // A8R8G8B8, Blood Gulch's clear blue sky
    ] {
        let (before, after, done) = decode(format, SWZ, texel);
        assert!(done, "format {format}");
        assert_eq!(after[3], 255, "format {format}");
        assert_eq!(after[..3], before[..3], "format {format}: colour kept");
    }
    // Linear rows: the padding is touched too, harmlessly.
    let img = image(11, 0, [3, 2, 1], 0, LIN);
    let mut px = vec![0u8; img.pixel_size as usize];
    px[64..68].copy_from_slice(&[9, 8, 7, 0]);
    assert!(force_opaque(PixelFormat::A8R8G8B8, &mut px));
    let l = decode_image(&img, &px).unwrap();
    assert_eq!(&l[0].rgba[12..16], &[7, 8, 9, 255]);
    // DXT3 and DXT5: every texel's alpha 255, the colour block untouched.
    for format in [15u16, 16] {
        // Alpha bytes that aren't zero: DXT5 codes 6 (0 with equal
        // endpoints) everywhere.
        let mut b = vec![0x5au8, 0x5a, 0xb6, 0x6d, 0xdb, 0xb6, 0x6d, 0xdb];
        b.extend_from_slice(&dxt1_block());
        let img = image(format, 0, [4, 4, 1], 0, DXT);
        let before = decode_image(&img, &b).unwrap()[0].rgba.clone();
        assert!(force_opaque(PixelFormat::from_raw(format), &mut b));
        let after = decode_image(&img, &b).unwrap()[0].rgba.clone();
        for (p, q) in before
            .as_chunks::<4>()
            .0
            .iter()
            .zip(after.as_chunks::<4>().0)
        {
            assert_eq!((q[3], &q[..3]), (255, &p[..3]), "format {format}");
        }
    }
    // Not settable without re-encoding: left alone.
    for format in [2u16, 3, 14] {
        let mut b = vec![0x40u8; 8];
        let keep = b.clone();
        assert!(
            !force_opaque(PixelFormat::from_raw(format), &mut b),
            "format {format}"
        );
        assert_eq!(b, keep);
    }
    // No alpha to set.
    assert!(force_opaque(PixelFormat::Y8, &mut [0x80]));
}

/// An invented bump palette: entry `i` a unit normal tilted by `i`.
fn bump_palette() -> h1_map::BumpPalette {
    h1_map::BumpPalette::new(std::array::from_fn(|i| {
        let a = i as f32 / 255.0;
        let byte = |v: f32| ((v + 1.0) * 127.5).round() as u32;
        0xff00_0000 | (byte(a.sin()) << 16) | (byte(0.0) << 8) | byte(a.cos())
    }))
    .unwrap()
}

/// A P8 bump image converts to `A8R8G8B8` through Halo 1's palette: the
/// same size, mips and swizzle, no palette flag, and each texel of each
/// level is the palette entry of the index stored there (Halo 2 samples a
/// P8 bump through its own palette, whose entries are other normals: the
/// grainy Blood Gulch roofs and cliffs).
#[test]
fn a_p8_bump_image_becomes_its_normals_through_halo1s_palette() {
    use crate::bitmaps::convert::expand_bump;
    use h1_map::bitmap::{FLAG_PALETTIZED, PixelFormat};
    let p = bump_palette();
    let bump = image(17, 0, [8, 4, 1], 2, P8);
    let need = layout_len(&bump).unwrap();
    let indices: Vec<u8> = (0..bump.pixel_size as usize).map(|i| (i * 37 % 256) as u8).collect();
    let (img, px) = expand_bump(&bump, &indices, Some(&p)).unwrap();
    assert_eq!(img.format, PixelFormat::A8R8G8B8);
    assert_eq!(img.flags & FLAG_PALETTIZED, 0);
    assert_eq!((img.width, img.height, img.mip_count), (8, 4, 2));
    assert_eq!(layout_len(&img).unwrap(), 4 * need);
    assert_eq!(px.len(), img.pixel_size as usize);
    // Decoded, each level's texel is the entry its index (decoded from
    // the P8 image as luminance) names.
    let by_index = decode_image(&bump, &indices).unwrap();
    let by_normal = decode_image(&img, &px).unwrap();
    assert_eq!(by_index.len(), 3);
    assert_eq!(by_index.len(), by_normal.len());
    for (a, b) in by_index.iter().zip(&by_normal) {
        assert_eq!((a.level, a.width, a.height), (b.level, b.width, b.height));
        for (t, n) in a.rgba.chunks_exact(4).zip(b.rgba.chunks_exact(4)) {
            let e = p.0[t[0] as usize];
            let want = [(e >> 16) as u8, (e >> 8) as u8, e as u8, (e >> 24) as u8];
            assert_eq!(n, want, "level {}", a.level);
        }
    }
}

/// Without the palette (a map not opened from its disc) a P8 bump image
/// is refused by name; another format isn't expanded.
#[test]
fn a_p8_bump_image_without_the_palette_is_refused() {
    use crate::bitmaps::convert::expand_bump;
    let bump = image(17, 0, [4, 4, 1], 0, P8);
    let e = expand_bump(&bump, &vec![0; bump.pixel_size as usize], None).unwrap_err().to_string();
    assert!(e.contains("bump palette"), "{e}");
    let flat = image(11, 0, [4, 4, 1], 0, SWZ);
    assert!(expand_bump(&flat, &vec![0; flat.pixel_size as usize], Some(&bump_palette())).is_err());
}
