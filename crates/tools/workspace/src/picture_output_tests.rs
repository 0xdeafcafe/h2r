//! The adapter on invented images: what it stores is what was painted.
use super::*;

use assets::encode::LOD_ALIGN;
use bitmap_edit::{Canvas, Ink, NodeId, Paint, PaintBrush, Sample, Target};
use map::{RawPointer, ResourceFile};
use tags::ResourceRange;
use tags::records::BitmapImage;
use tags::wire::{BinaryRecord, Flags16};

const SWZ: u16 = 0x8 | 1;
const DXT: u16 = 0x2 | 1;
const RED: [u8; 4] = [255, 0, 0, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

/// An image with a full mip chain that stores its first `lods` chains.
fn image(format: PixelFormat, kind: TextureKind, dims: [u16; 3], flags: u16, lods: usize) -> Image {
    let mut wire = BitmapImage::decode(&[0u8; BitmapImage::SIZE]).unwrap();
    wire.flags = Flags16(flags);
    let mips = dims[0].max(dims[1]).ilog2() as u16;
    let mut img = Image {
        format,
        kind,
        dimensions: dims,
        mip_count: mips,
        lods: [None; 3],
        low_detail: None,
        wire,
    };
    for lod in 0..lods {
        let desc = texture_desc(&img, lod as u32).unwrap();
        let size = desc
            .layout()
            .unwrap()
            .total_size
            .next_multiple_of(LOD_ALIGN) as u32;
        img.lods[lod] = Some(ResourceRange {
            pointer: RawPointer {
                file: ResourceFile::Local,
                offset: 0x800 + 0x8_0000 * lod as u32,
            },
            size,
        });
    }
    img
}

fn doc(n: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> (Document, NodeId) {
    let rgba: Vec<u8> = (0..n * n).flat_map(|i| f(i % n, i / n)).collect();
    let d = Document::open("image", Canvas::from_rgba(n, n, &rgba).unwrap());
    let id = d.nodes()[0].id;
    (d, id)
}

fn ramp(x: u32, y: u32) -> [u8; 4] {
    [x as u8 * 8, y as u8 * 8, 60, 255]
}

fn dab(d: &mut Document, id: NodeId, at: [f32; 2]) {
    let paint = Paint {
        layer: id,
        target: Target::Pixels,
        ink: Ink::Colour,
        brush: PaintBrush {
            size: 4.0,
            hardness: 1.0,
            colour: RED,
            ..PaintBrush::default()
        },
    };
    d.stroke(&paint, &[Sample::from(at)]).unwrap();
}

fn pixel(l: &Level, x: u32, y: u32) -> &[u8] {
    let o = ((y * l.width + x) * 4) as usize;
    &l.rgba[o..o + 4]
}

#[test]
fn a_picture_comes_back_with_its_mips() {
    let img = image(PixelFormat::Argb8888, TextureKind::D2, [32, 32, 1], SWZ, 2);
    let (d, _) = doc(32, ramp);
    let out = write(&img, &[&d], None, Clear::Keep).unwrap();
    assert!(out.record.is_empty(), "it keeps its size and format");
    let lods: Vec<u32> = out.lods.iter().map(|l| l.0).collect();
    assert_eq!(lods, [0, 1], "the chains it had");
    let levels = shown(&out).unwrap();
    assert_eq!(levels.len(), 6);
    assert_eq!(levels[0].rgba, d.composite());
    assert_eq!(pixel(&levels[1], 0, 0), [4, 4, 60, 255], "the mean of four");
    assert_eq!((levels[5].width, levels[5].height), (1, 1));
}

#[test]
fn the_format_follows_the_alpha_unless_it_is_said() {
    let img = image(PixelFormat::Dxt1, TextureKind::D2, [32, 32, 1], DXT, 1);
    let (opaque, _) = doc(32, ramp);
    let (soft, _) = doc(32, |x, y| [200, 100, 50, (x * 4 + y + 1) as u8]);
    assert_eq!(suggested(&img, &[&opaque]).unwrap(), PixelFormat::Dxt1);
    assert_eq!(suggested(&img, &[&soft]).unwrap(), PixelFormat::Dxt5);
    let out = write(&img, &[&soft], None, Clear::Keep).unwrap();
    assert_eq!(out.image.format, PixelFormat::Dxt5);
    assert!(!out.record.is_empty(), "the record says so");
    let named = format_named("argb8888");
    let out = write(&img, &[&soft], named, Clear::Keep).unwrap();
    assert_eq!(out.image.format, PixelFormat::Argb8888);
    assert_eq!(shown(&out).unwrap()[0].rgba, soft.composite());
    for name in crate::pixels::FORMATS {
        assert!(format_named(name).is_some(), "{name}");
    }
    assert_eq!(format_named("p8"), None);
}

#[test]
fn a_new_size_has_its_own_mips() {
    let img = image(PixelFormat::Argb8888, TextureKind::D2, [32, 32, 1], SWZ, 3);
    let (d, _) = doc(2, |_, _| RED);
    let out = write(&img, &[&d], None, Clear::Keep).unwrap();
    assert_eq!((out.image.dimensions[0], out.image.mip_count), (2, 1));
    let lods: Vec<u32> = out.lods.iter().map(|l| l.0).collect();
    assert_eq!(lods, [0, 1], "there is no third mip to begin at");
}

#[test]
fn a_stroke_writes_only_what_it_changed_and_that_is_the_whole() {
    for (format, flags) in [(PixelFormat::Argb8888, SWZ), (PixelFormat::Dxt5, DXT)] {
        let img = image(format, TextureKind::D2, [32, 32, 1], flags, 2);
        let (mut d, id) = doc(32, ramp);
        d.take_dirty();
        let mut stored = write(&img, &[&d], Some(format), Clear::Keep).unwrap().lods;
        dab(&mut d, id, [10.0, 12.0]);
        let r = d.take_dirty();
        let spans = changed(&img, &[&d], &[(0, r)], Clear::Keep).unwrap();
        let bytes: usize = spans.iter().map(|s| s.bytes.len()).sum();
        let whole: usize = stored.iter().map(|l| l.1.len()).sum();
        assert!(bytes > 0 && bytes < whole / 4, "{bytes} of {whole}");
        for s in spans {
            let lod = &mut stored.iter_mut().find(|l| l.0 == s.lod).unwrap().1;
            lod[s.offset..s.offset + s.bytes.len()].copy_from_slice(&s.bytes);
        }
        let again = write(&img, &[&d], Some(format), Clear::Keep).unwrap().lods;
        assert_eq!(stored, again, "{format:?}");
    }
}

#[test]
fn clear_pixels_darken_no_edge_when_their_colour_is_spread() {
    let img = image(PixelFormat::Argb8888, TextureKind::D2, [32, 32, 1], SWZ, 1);
    let (d, _) = doc(32, |x, _| if x < 15 { [200, 80, 40, 255] } else { CLEAR });
    let edge = |clear| {
        let out = write(&img, &[&d], None, clear).unwrap();
        pixel(&shown(&out).unwrap()[1], 7, 4).to_vec()
    };
    assert_eq!(edge(Clear::Keep)[..3], [100, 40, 20], "half of it is black");
    assert_eq!(edge(Clear::Spread)[..3], [200, 80, 40]);
    assert_eq!(edge(Clear::Keep)[3], edge(Clear::Spread)[3]);
}

#[test]
fn the_colour_under_a_mask_of_alpha_is_stored() {
    let img = image(PixelFormat::Argb8888, TextureKind::D2, [32, 32, 1], SWZ, 1);
    let (mut d, _) = doc(32, |x, _| [90, 60, 30, if x < 16 { 0 } else { 200 }]);
    d.add_layer("paint", bitmap_edit::Place::Top).unwrap();
    assert_eq!(d.composite()[..4], CLEAR);
    let out = write(&img, &[&d], None, Clear::Keep).unwrap();
    let levels = shown(&out).unwrap();
    assert_eq!(pixel(&levels[0], 2, 2), [90, 60, 30, 0]);
    assert_eq!(pixel(&levels[1], 1, 1), [90, 60, 30, 0]);
}

#[test]
fn a_spread_edit_writes_the_colour_it_changed_beside_it() {
    let img = image(PixelFormat::Argb8888, TextureKind::D2, [32, 32, 1], SWZ, 1);
    let (mut d, id) = doc(32, |_, _| CLEAR);
    d.take_dirty();
    let mut stored = write(&img, &[&d], None, Clear::Spread).unwrap().lods;
    dab(&mut d, id, [16.0, 16.0]);
    let r = d.take_dirty();
    for s in changed(&img, &[&d], &[(0, r)], Clear::Spread).unwrap() {
        stored[0].1[s.offset..s.offset + s.bytes.len()].copy_from_slice(&s.bytes);
    }
    assert_eq!(
        stored,
        write(&img, &[&d], None, Clear::Spread).unwrap().lods
    );
}

#[test]
fn a_cube_takes_six_pictures_of_one_size() {
    let img = image(
        PixelFormat::Argb8888,
        TextureKind::Cube,
        [16, 16, 1],
        SWZ,
        1,
    );
    let faces: Vec<Document> = (0..6u8)
        .map(|f| doc(16, |_, _| [f * 40, 0, 0, 255]).0)
        .collect();
    let all: Vec<&Document> = faces.iter().collect();
    let out = write(&img, &all, None, Clear::Keep).unwrap();
    for l in shown(&out).unwrap() {
        assert_eq!(pixel(&l, 0, 0), [l.face as u8 * 40, 0, 0, 255]);
    }
    assert!(write(&img, &all[..5], None, Clear::Keep).is_err());
    assert!(write(&img, &[], None, Clear::Keep).is_err());
    let (small, _) = doc(8, |_, _| RED);
    let mixed = [all[0], all[1], all[2], all[3], all[4], &small];
    assert!(write(&img, &mixed, None, Clear::Keep).is_err());
}
