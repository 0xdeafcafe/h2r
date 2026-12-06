//! Tests: the format table, the Halo 2 layout of converted images, the
//! store entry on an in-memory sink, and (ignored) every Guardian bitmap.

use h3_map::bitmap::{Bitmap, Format, Image, Kind, Level};
use map::FourCC;

use crate::bitmaps::{Conversion, convert_image, convert_with, normal_texel, signed_normal_texel, target};
use crate::store::{MemorySink, Sink, key, put_converted};
use crate::Error;

fn image(kind: Kind, format: Format, w: u32, h: u32, mips: u32) -> Image {
    Image {
        width: w,
        height: h,
        depth: 1,
        kind,
        format,
        more_flags: 0,
        curve: 0,
        flags: 0,
        mip_count: mips,
        low_offset: 0,
        low_size: 0,
        high_offset: 0,
        high_size: 0,
        interleaved: (-1, 0),
    }
}

/// A level of `format` filled with a byte pattern of the right length.
fn level(format: Format, l: u32, face: u32, w: u32, h: u32, seed: u8) -> Level {
    let s = format.shape();
    let (bw, bh) = (w.div_ceil(s.block) as usize, h.div_ceil(s.block) as usize);
    let data = (0..bw * bh * s.bytes).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect();
    Level { level: l, face, width: w, height: h, format, data }
}

fn chain(format: Format, w: u32, h: u32, n: u32) -> Vec<Level> {
    (0..n).map(|l| level(format, l, 0, (w >> l).max(1), (h >> l).max(1), l as u8)).collect()
}

#[test]
fn every_format_has_a_target_or_a_name() {
    let same = [
        (Format::A8, 0),
        (Format::Y8, 1),
        (Format::Ay8, 2),
        (Format::A8Y8, 3),
        (Format::R5G6B5, 6),
        (Format::A1R5G5B5, 8),
        (Format::A4R4G4B4, 9),
        (Format::X8R8G8B8, 10),
        (Format::A8R8G8B8, 11),
        (Format::Dxt1, 14),
        (Format::Dxt3, 15),
        (Format::Dxt5, 16),
    ];
    for (f, h2) in same {
        assert_eq!(target(f).unwrap(), crate::bitmaps::Target { h2, how: Conversion::Same }, "{}", f.name());
        assert_eq!(h2, f.raw(), "{}: Halo 3 and Halo 2 share the number", f.name());
    }
    // Retyped: number 17 is P8 bump in Halo 2.
    let t = target(Format::A4R4G4B4Font).unwrap();
    assert_eq!(t.h2, 9);
    assert!(matches!(t.how, Conversion::Retyped(_)));
    // Decoded, each to the nearest.
    for (f, h2) in [
        (Format::Dxn, 11),
        (Format::Ctx1, 11),
        (Format::AbgrFp16, 11),
        (Format::DxnMonoAlpha, 3),
        (Format::Dxt5AMono, 1),
        (Format::Dxt3AMono, 1),
        (Format::Dxt5AAlpha, 0),
        (Format::Dxt5A, 0),
        (Format::Dxt3AAlpha, 0),
        (Format::V8U8, 11),
    ] {
        let t = target(f).unwrap();
        assert_eq!(t.h2, h2, "{}", f.name());
        assert!(matches!(t.how, Conversion::Decoded(w) if !w.is_empty()), "{} names its loss", f.name());
    }
    // No Halo 2 format and no conversion: refused by name.
    for f in [Format::G8B8, Format::Q8W8V8U8, Format::A2R10G10B10, Format::A16B16G16R16, Format::V16U16, Format::Dxt3A1111] {
        assert!(matches!(target(f), Err(Error::Unsupported(w)) if w.contains(f.name())), "{}", f.name());
    }
}

#[test]
fn a_dxt_chain_stops_at_one_block_and_keeps_its_blocks() {
    // 16x16 DXT1 with every level Halo 3 gave (down to 1x1): Halo 2 stores 16, 8, 4.
    let lv = chain(Format::Dxt1, 16, 16, 5);
    let (bytes, r) = convert_image(&image(Kind::D2, Format::Dxt1, 16, 16, 4), &lv).unwrap();
    assert_eq!((r.h2, r.how, r.mips), (14, Conversion::Same, 4));
    assert_eq!(r.flags, 0x200 | 0x2 | 0x1);
    // 16 + 4 + 1 blocks of 8 bytes, rounded up to 128.
    assert_eq!(bytes.len(), (21 * 8usize).next_multiple_of(128));
    assert_eq!(&bytes[..128], &lv[0].data[..]);
    assert_eq!(&bytes[128..160], &lv[1].data[..]);
    assert_eq!(&bytes[160..168], &lv[2].data[..]);
    assert!(bytes[168..].iter().all(|b| *b == 0));
}

#[test]
fn a_swizzled_chain_is_swizzled_level_by_level() {
    let lv = chain(Format::A8, 8, 8, 4);
    let (bytes, r) = convert_image(&image(Kind::D2, Format::A8, 8, 8, 3), &lv).unwrap();
    assert_eq!((r.h2, r.mips, r.dropped_mips), (0, 3, 0));
    assert_eq!(r.flags, 0x200 | 0x8 | 0x1);
    let mut at = 0;
    for l in &lv {
        let n = (l.width * l.height) as usize;
        assert_eq!(gfx::swizzle::unswizzle(&bytes[at..at + n], l.width, l.height, 1, 1).unwrap(), l.data, "level {}", l.level);
        at += n;
    }
    assert_eq!(bytes.len(), (64 + 16 + 4 + 1usize).next_multiple_of(128));
}

#[test]
fn a_size_that_is_not_a_power_of_two_is_linear_and_loses_its_chain_by_name() {
    let lv = chain(Format::A8, 12, 8, 2);
    let (bytes, r) = convert_image(&image(Kind::D2, Format::A8, 12, 8, 1), &lv).unwrap();
    assert_eq!((r.mips, r.dropped_mips), (0, 1));
    assert_eq!(r.flags, 0x200 | 0x10);
    // Rows pad to 64 bytes.
    assert_eq!(bytes.len(), 512);
    for y in 0..8 {
        assert_eq!(&bytes[y * 64..y * 64 + 12], &lv[0].data[y * 12..y * 12 + 12]);
        assert!(bytes[y * 64 + 12..y * 64 + 64].iter().all(|b| *b == 0));
    }
}

#[test]
fn a_cube_is_six_base_faces_on_the_face_stride() {
    let faces: Vec<Level> = (0..6).map(|f| level(Format::Dxt5, 0, f, 8, 8, f as u8 * 7)).collect();
    let (bytes, r) = convert_image(&image(Kind::Cube, Format::Dxt5, 8, 8, 0), &faces).unwrap();
    assert_eq!((r.h2, r.mips), (16, 0));
    // One 8x8 DXT5 face is 4 blocks of 16 bytes: faces align to 128.
    for (f, l) in faces.iter().enumerate() {
        assert_eq!(&bytes[f * 128..f * 128 + 64], &l.data[..], "face {f}");
    }
    assert_eq!(bytes.len(), 5 * 128 + 128);
    // A missing face is refused.
    assert!(matches!(convert_image(&image(Kind::Cube, Format::Dxt5, 8, 8, 0), &faces[..5]), Err(Error::Invalid(_))));
}

#[test]
fn arrays_and_volumes_are_refused_by_name() {
    let one = [level(Format::Dxt5, 0, 0, 8, 8, 0)];
    let e = convert_image(&image(Kind::Array, Format::Dxt5, 8, 8, 0), &one).unwrap_err();
    assert!(matches!(&e, Error::Array(_)), "{e}");
    assert!(e.to_string().contains("array bitmap"), "{e}");
    let e = convert_image(&image(Kind::D3, Format::Dxt5, 8, 8, 0), &one).unwrap_err();
    assert!(matches!(&e, Error::Unsupported(w) if w.contains("volume bitmap")), "{e}");
}

#[test]
fn a_chain_with_a_gap_or_a_wrong_size_is_refused() {
    let mut lv = chain(Format::Dxt1, 16, 16, 3);
    lv.remove(1);
    // Levels 0 and 2: the chain is the base alone, and the image says 2 mips.
    let (_, r) = convert_image(&image(Kind::D2, Format::Dxt1, 16, 16, 2), &lv).unwrap();
    assert_eq!(r.mips, 0);
    let mut lv = chain(Format::Dxt1, 16, 16, 2);
    lv[1].width = 4;
    lv[1].data.truncate(8);
    assert!(matches!(convert_image(&image(Kind::D2, Format::Dxt1, 16, 16, 1), &lv), Err(Error::Invalid(_))));
    assert!(matches!(convert_image(&image(Kind::D2, Format::Dxt1, 16, 16, 1), &[]), Err(Error::Invalid(_))));
}

#[test]
fn a_normal_gets_its_z_rebuilt() {
    // x = y = 128 is (0.004, 0.004): z is 1, stored as 255.
    assert_eq!(normal_texel(128, 128), [255, 128, 128, 255]);
    // x = 255, y = 128 is a unit vector along x: z is 0, stored as 128.
    assert_eq!(normal_texel(255, 128)[0], 128);
    // x = y = 255 is outside the unit disc: z clamps to 0.
    assert_eq!(normal_texel(255, 255)[0], 128);
    // A DXN level, both BC4 blocks constant at 128, stored as swizzled A8R8G8B8.
    let flat = [128u8, 128, 0, 0, 0, 0, 0, 0];
    let lv = Level { level: 0, face: 0, width: 4, height: 4, format: Format::Dxn, data: [flat, flat].concat() };
    let (bytes, r) = convert_image(&image(Kind::D2, Format::Dxn, 4, 4, 0), &[lv]).unwrap();
    assert_eq!(r.h2, 11);
    let px = gfx::swizzle::unswizzle(&bytes[..64], 4, 4, 1, 4).unwrap();
    assert!(px.chunks_exact(4).all(|p| p == [255, 128, 128, 255]));
}

#[test]
fn a_signed_v8u8_bump_becomes_a_halo_2_normal() {
    // u = v = 0 is straight up: x and y at the middle, z 1.
    assert_eq!(signed_normal_texel(0, 0), [255, 128, 128, 255]);
    // u = 127 is a unit vector along x; -128 reads as -1, as -127 does.
    assert_eq!(signed_normal_texel(127, 0), [128, 128, 255, 255]);
    assert_eq!(signed_normal_texel(-128, 0), signed_normal_texel(-127, 0));
    assert_eq!(signed_normal_texel(-127, 0)[2], 0);
    // Outside the unit disc: z clamps to 0.
    assert_eq!(signed_normal_texel(127, 127)[0], 128);
    // A 4x4 v8u8 level of (u, v) = (0, 0) stored as swizzled A8R8G8B8 (Sandtrap's
    // hev bump maps: 1024 and 512 square, every level).
    let lv = Level { level: 0, face: 0, width: 4, height: 4, format: Format::V8U8, data: vec![0; 32] };
    let (bytes, r) = convert_image(&image(Kind::D2, Format::V8U8, 4, 4, 0), &[lv]).unwrap();
    assert_eq!(r.h2, 11);
    assert!(matches!(r.how, Conversion::Decoded(_)));
    let px = gfx::swizzle::unswizzle(&bytes[..64], 4, 4, 1, 4).unwrap();
    assert!(px.chunks_exact(4).all(|p| p == [255, 128, 128, 255]));
    // u = 127, v = -127 (bytes u, v): x at 255, y at 0.
    let lv = Level { level: 0, face: 0, width: 1, height: 1, format: Format::V8U8, data: vec![0x7f, 0x81] };
    let (bytes, _) = convert_image(&image(Kind::D2, Format::V8U8, 1, 1, 0), &[lv]).unwrap();
    assert_eq!(&bytes[..4], &[128, 0, 255, 255]);
}

#[test]
fn the_one_and_two_channel_formats_land_in_a8_y8_and_a8y8() {
    // BC4 blocks of one constant value: v, v, codes 0.
    let block = |v: u8| [v, v, 0, 0, 0, 0, 0, 0];
    let mono = Level { level: 0, face: 0, width: 4, height: 4, format: Format::Dxt5AMono, data: block(90).to_vec() };
    let (bytes, r) = convert_image(&image(Kind::D2, Format::Dxt5AMono, 4, 4, 0), &[mono]).unwrap();
    assert_eq!(r.h2, 1);
    assert!(gfx::swizzle::unswizzle(&bytes[..16], 4, 4, 1, 1).unwrap().iter().all(|b| *b == 90));
    let alpha = Level { level: 0, face: 0, width: 4, height: 4, format: Format::Dxt5AAlpha, data: block(40).to_vec() };
    let (bytes, r) = convert_image(&image(Kind::D2, Format::Dxt5AAlpha, 4, 4, 0), &[alpha]).unwrap();
    assert_eq!(r.h2, 0);
    assert!(gfx::swizzle::unswizzle(&bytes[..16], 4, 4, 1, 1).unwrap().iter().all(|b| *b == 40));
    let both = Level { level: 0, face: 0, width: 4, height: 4, format: Format::DxnMonoAlpha, data: [block(10), block(200)].concat() };
    let (bytes, r) = convert_image(&image(Kind::D2, Format::DxnMonoAlpha, 4, 4, 0), &[both]).unwrap();
    assert_eq!(r.h2, 3);
    let px = gfx::swizzle::unswizzle(&bytes[..32], 4, 4, 1, 2).unwrap();
    assert!(px.chunks_exact(2).all(|p| p == [10, 200]));
}

#[test]
fn a_stored_bitmap_is_a_halo3_key_built_from_the_converted_tree() {
    let bm = Bitmap {
        usage: 0,
        flags: 0,
        sequences: Vec::new(),
        images: vec![image(Kind::D2, Format::Dxt1, 16, 16, 4), image(Kind::D2, Format::A8, 8, 8, 3)],
        hardware: Vec::new(),
        interleaved: Vec::new(),
    };
    let (c, report) = convert_with(&bm, |i| Ok(if i == 0 { chain(Format::Dxt1, 16, 16, 5) } else { chain(Format::A8, 8, 8, 4) })).unwrap();
    assert_eq!(report.len(), 2);
    assert_eq!(c.raw.len(), 2);
    let k = key(FourCC(*b"bitm"), "Levels\\Invented\\Bitmaps\\Smoke").unwrap();
    assert_eq!(k.path, "halo3\\levels\\invented\\bitmaps\\smoke");
    let mut sink = MemorySink::default();
    put_converted(&mut sink, k.clone(), &c).unwrap();
    let built = sink.tags[0].clone();
    // Its own datum is itself; nothing else is named.
    assert_eq!(built.tag.references(), std::slice::from_ref(&k));
    // The bridge takes the `halo3\` prefix: the own key is no Halo 2 template.
    assert!(built.templates.is_empty());
    // The pixels are kept: each image's bytes are among the raw resources.
    let pixels: Vec<&[u8]> = c.raw.iter().map(|(b, _)| &b[..]).collect();
    for p in pixels {
        assert!(built.raws.iter().any(|r| r == p));
    }
    // The sink says what it did.
    assert!(matches!(sink.put(&built), Ok(h1_store::Outcome::New)));
}

#[test]
fn keys_are_lower_case_and_refuse_a_foreign_prefix() {
    let g = FourCC(*b"bitm");
    assert!(key(g, "").is_err());
    assert!(key(g, "halo3\\a").is_err());
    assert!(key(g, "a/b").is_err());
    assert_eq!(key(g, "A\\B").unwrap().path, "halo3\\a\\b");
}

// ---------------------------------------------------------------------------
// The owner's disc.

pub(crate) fn iso_path() -> Option<std::path::PathBuf> {
    if let Ok(p) = std::env::var("H3_ISO") {
        return Some(p.into());
    }
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    // The checkout's own disc/, or the main checkout's when this is a worktree
    // under .claude/worktrees/.
    [here.join("../../../disc/halo3.iso"), here.join("../../../../../../disc/halo3.iso")].into_iter().find(|p| p.exists())
}

/// Every Guardian bitmap converts, except by named refusals: the images with
/// no pixels in the file, the interleaved ones, and arrays. Each converted
/// image's LOD is the Halo 2 layout's size (rounded to 128), and the census
/// of conversions is printed.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_every_guardian_bitmap_converts() {
    use h3_map::bitmap::{Pages, read_levels};
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap();
    let play = set.main.play().unwrap();
    let zone = set.main.zone().unwrap();
    let mut pages = Pages::default();
    let group = h3_map::FourCc::new("bitm").unwrap();
    let ids = set.main.tags_of_group(group);
    let mut census: std::collections::BTreeMap<String, usize> = Default::default();
    let mut refused: std::collections::BTreeMap<String, usize> = Default::default();
    let mut sink = MemorySink::default();
    let mut converted = 0usize;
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
                Ok(l) => l,
                Err(h3_map::Error::NoData(_)) => {
                    *refused.entry("no pixels in the file".into()).or_default() += 1;
                    continue;
                }
                Err(h3_map::Error::Unsupported(w)) => {
                    *refused.entry(w).or_default() += 1;
                    continue;
                }
                Err(e) => {
                    failures.push(format!("{name} image {i} ({:?} {} {}x{} mips {}): {e}", img.kind, img.format.name(), img.width, img.height, img.mip_count));
                    continue;
                }
            };
            match convert_image(img, &levels) {
                Ok((bytes, r)) => {
                    if bytes.len() % 128 != 0 || r.lod_size as usize != bytes.len() {
                        failures.push(format!("{name} image {i}: LOD size {} is not the layout's", bytes.len()));
                        continue;
                    }
                    *census.entry(format!("{} -> {} {:?}", img.format.name(), r.h2, r.how)).or_default() += 1;
                    converted += 1;
                }
                Err(Error::Unsupported(w)) => *refused.entry(w).or_default() += 1,
                Err(Error::Array(_)) => *refused.entry("array bitmap".into()).or_default() += 1,
                Err(e) => failures.push(format!("{name} image {i} ({:?} {} {}x{}): {e}", img.kind, img.format.name(), img.width, img.height)),
            }
        }
        // The whole tag, through the store path, when every image reads.
        let key = key(FourCC(*b"bitm"), &name).unwrap();
        if let Ok((c, _)) = convert_with(&bm, |i| Ok(read_levels(&mut set, &play, &zone, &mut pages, &bm, id, i)?)) {
            if let Err(e) = put_converted(&mut sink, key, &c) {
                failures.push(format!("{name}: {e}"));
            }
        }
    }
    for (what, n) in &census {
        eprintln!("{n:5} {what}");
    }
    for (what, n) in &refused {
        eprintln!("{n:5} refused: {what}");
    }
    eprintln!("{converted} images converted, {} tags stored", sink.tags.len());
    for (what, n) in refused.iter().filter(|(w, _)| !(*w == "no pixels in the file" || w.contains("interleaved") || w.contains("array bitmap"))) {
        failures.push(format!("{n} images refused: {what}"));
    }
    for f in &failures {
        eprintln!("FAIL {f}");
    }
    assert!(failures.is_empty(), "{} failures (listed above)", failures.len());
    assert!(converted > 1000);
}

/// The ten largest Guardian images by declared area, and every readable 2D
/// image, are stored at the size the `bitm` declares: level 0 reads at
/// `width x height`, the bytes the converter lays out are that level's, and
/// when the image has high resolution pixels the optional page holds them.
/// Prints the table (declared, high size, mips, which file holds each page,
/// level 0 as read) so a low-resolution cause shows in the output.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_largest_guardian_bitmaps_store_at_declared_size() {
    use h3_map::bitmap::{Pages, Span, read_levels};
    use h3_map::resource::PageSource;
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap();
    let play = set.main.play().unwrap();
    let zone = set.main.zone().unwrap();
    let mut pages = Pages::default();
    let group = h3_map::FourCc::new("bitm").unwrap();
    // (area, name, tag, image index, bitmap, where its pages are)
    let mut rows = Vec::new();
    for id in set.main.tags_of_group(group) {
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        let Ok(tag) = set.main.read_typed(id) else { continue };
        let Ok(bm) = Bitmap::read(&tag) else { continue };
        for (i, img) in bm.images.iter().enumerate() {
            let place = match bm.locate(&zone, &play, id, i) {
                Ok(loc) => {
                    let src = |s: Option<Span>| match s {
                        None => "none".to_owned(),
                        Some(s) => match play.source(&play.pages[s.page]) {
                            Ok(PageSource::Local) => format!("local p{}", s.page),
                            Ok(PageSource::External(n)) => format!("{n} p{}", s.page),
                            Err(e) => format!("? {e}"),
                        },
                    };
                    format!("required {}, optional {}", src(loc.low), src(loc.high))
                }
                Err(e) => format!("not located: {e}"),
            };
            rows.push((img.width as u64 * img.height as u64, name.clone(), id, i, bm.clone(), place));
        }
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    // The lines go to stderr and, when `H3_BITMAP_SIZES_OUT` names a file,
    // there too: a passing test's stderr is not shown.
    let mut report = String::new();
    macro_rules! say { ($($t:tt)*) => {{ let line = format!($($t)*); eprintln!("{line}"); report.push_str(&line); report.push('\n'); }} }
    let mut failures = Vec::new();
    let mut checked = 0usize;
    for (n, (_, name, id, i, bm, place)) in rows.iter().enumerate() {
        let img = &bm.images[*i];
        let levels = read_levels(&mut set, &play, &zone, &mut pages, bm, *id, *i);
        let (read, stored) = match &levels {
            Ok(l) => {
                let base = l.iter().find(|x| x.level == 0 && x.face == 0);
                let read = base.map(|b| format!("{}x{} (+{} levels)", b.width, b.height, l.len() - 1)).unwrap_or_else(|| "no level 0".into());
                let stored = convert_image(img, l).map(|(b, r)| format!("{} bytes, {} mips", b.len(), r.mips)).unwrap_or_else(|e| format!("refused: {e}"));
                (read, stored)
            }
            Err(e) => (format!("unread: {e}"), String::new()),
        };
        if n < 10 || name.contains("bark") || name.contains("tree") {
            say!(
                "{name} image {i}: declared {}x{} {} {:?}, mips {}, high_size {}, low_size {}; {place}; level 0 read {read}; stored {stored}",
                img.width, img.height, img.format.name(), img.kind, img.mip_count, img.high_size, img.low_size
            );
        }
        match &levels {
            Ok(l) if img.kind == Kind::D2 => {
                checked += 1;
                match l.iter().find(|x| x.level == 0 && x.face == 0) {
                    Some(b) if (b.width, b.height) == (img.width, img.height) => {}
                    other => failures.push(format!("{name} image {i}: declared {}x{}, level 0 {:?}", img.width, img.height, other.map(|b| (b.width, b.height)))),
                }
            }
            Err(_) if n < 10 => failures.push(format!("{name} image {i} is among the ten largest and does not read")),
            _ => {}
        }
    }
    say!("{checked} readable 2D images checked");
    for f in &failures {
        say!("FAIL {f}");
    }
    if let Some(out) = std::env::var_os("H3_BITMAP_SIZES_OUT") {
        std::fs::write(out, &report).expect("write the size report");
    }
    assert!(failures.is_empty(), "{} failures (listed above)", failures.len());
    assert!(checked > 500);
}

/// Every bitmap of Cyberdyne (The Pit) and Shrine (Sandtrap) converts to a
/// Halo 2 `bitm` through the store path, or is left out by design: no
/// pixels in the map (a blank zone row) or an array. Nothing else is
/// refused. Shrine's `v8u8` HEV bumps become A8R8G8B8 normals and both
/// maps' interleaved cube maps Halo 2 cube maps.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_cyberdyne_and_shrine_bitmaps_convert_or_are_left_out_by_design() {
    use h3_map::bitmap::{Pages, read_levels};
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    for stem in ["cyberdyne", "shrine"] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), stem).unwrap();
        let (play, zone) = (set.main.play().unwrap(), set.main.zone().unwrap());
        let mut pages = Pages::default();
        let mut sink = MemorySink::default();
        let (mut no_pixels, mut arrays, mut failures) = (0usize, 0usize, Vec::new());
        for id in set.main.tags_of_group(h3_map::FourCc::new("bitm").unwrap()) {
            let name = set.main.tag_name(id).unwrap_or("?").to_owned();
            let bm = Bitmap::read(&set.main.read_typed(id).unwrap()).unwrap();
            match convert_with(&bm, |i| Ok(read_levels(&mut set, &play, &zone, &mut pages, &bm, id, i)?)) {
                Ok((c, report)) => {
                    if name.contains(r"\hev1_bump") || name.contains(r"\hev2_bump") {
                        assert!(report.iter().all(|r| r.from == Format::V8U8 && r.h2 == 11), "{name}: {report:?}");
                    }
                    if name.ends_with("_cubemaps") {
                        assert!(report.iter().all(|r| r.h2 == 16), "{name}: {report:?}");
                    }
                    if let Err(e) = put_converted(&mut sink, key(FourCC(*b"bitm"), &name).unwrap(), &c) {
                        failures.push(format!("{name}: {e}"));
                    }
                }
                Err(Error::H3(h3_map::Error::NoData(_))) => no_pixels += 1,
                Err(Error::Array(_)) => arrays += 1,
                Err(e) => failures.push(format!("{name}: {e}")),
            }
        }
        eprintln!("{stem}: {} tags stored, {no_pixels} with no pixels, {arrays} arrays", sink.tags.len());
        for f in &failures {
            eprintln!("FAIL {f}");
        }
        assert!(failures.is_empty(), "{stem}: {} bitmaps failed (listed above)", failures.len());
        assert!(no_pixels > 0 && arrays >= 3, "{stem}");
    }
}
