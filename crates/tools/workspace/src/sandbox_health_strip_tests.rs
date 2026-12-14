//! The health meter's bitmaps, written from an invented shield meter image
//! (`sandbox_health_strip`). No game data.

use h1_convert::health_hud::{BACKING_ALPHA, METER_HEIGHT, RAMP_MAX};
use map::FourCC;
use tags::defs::{Val, decode};
use tags::repo::{LooseTag, RawRes, TagKey};

use crate::edit::def_of;
use crate::sandbox_health_strip::{Band, band, backing_rgba, fill_rgba, image_rgba, make, place, ramp, silhouette};

/// The invented shield image of the fullscreen sequence: 16 x 16, a band
/// x 2..14, y 2..14 (12 x 12) whose top-left and bottom-right texels are
/// cut away.
pub(crate) const FULL: (usize, usize) = (16, 16);
/// The split-screen sequence: 8 x 16, a band x 1..7, y 2..14 (6 x 12).
pub(crate) const SPLIT: (usize, usize) = (8, 16);

fn texels(size: (usize, usize), x: (usize, usize), y: (usize, usize), cut: &[(usize, usize)]) -> Vec<u8> {
    let mut rgba = vec![0u8; size.0 * size.1 * 4];
    for row in y.0..y.1 {
        for col in x.0..x.1 {
            let at = (row * size.0 + col) * 4;
            let alpha = if cut.contains(&(col, row)) { 0 } else { 255 };
            rgba[at..at + 4].copy_from_slice(&[10, 200, 30, alpha]);
        }
    }
    rgba
}

pub(crate) fn full_rgba() -> Vec<u8> {
    texels(FULL, (2, 14), (2, 14), &[(2, 2), (13, 13)])
}

pub(crate) fn split_rgba() -> Vec<u8> {
    texels(SPLIT, (1, 7), (2, 14), &[])
}

/// An invented shield meter bitmap: sequence 0 the fullscreen image, 1 the
/// split one, and the bytes behind its pixels.
pub(crate) fn invented_shield(key: &TagKey) -> (LooseTag, Vec<(RawRes, Vec<u8>)>) {
    let mut raws = Vec::new();
    let images = [(FULL.0, FULL.1, full_rgba()), (SPLIT.0, SPLIT.1, split_rgba())];
    let tag = crate::sandbox_health_strip::picture(key, &images, &mut raws).unwrap();
    (tag, raws)
}

fn fetch(raws: Vec<(RawRes, Vec<u8>)>) -> impl FnMut(&RawRes) -> Result<Vec<u8>, String> {
    move |res| raws.iter().find(|(r, _)| r.hash == res.hash).map(|(_, b)| b.clone()).ok_or_else(|| "no such raw".into())
}

fn key() -> TagKey {
    TagKey::new(FourCC(*b"bitm"), r"ui\hud\bitmaps\new_hud\meters\shield_meter")
}

fn alpha(rgba: &[u8], width: usize, x: usize, y: usize) -> u8 {
    rgba[(y * width + x) * 4 + 3]
}

#[test]
fn the_band_is_the_box_of_the_visible_texels() {
    assert_eq!(band(&full_rgba(), 16, 16), Some(Band { x0: 2, y0: 2, width: 12, height: 12 }));
    assert_eq!(band(&split_rgba(), 8, 16), Some(Band { x0: 1, y0: 2, width: 6, height: 12 }));
    assert_eq!(band(&[0; 16 * 4], 4, 4), None);
}

#[test]
fn the_strip_is_as_wide_as_the_shield_band_in_both_sequences() {
    let (tag, raws) = invented_shield(&key());
    let strips = make(&key(), &tag, [0, 1, 1], &mut fetch(raws)).unwrap();
    // Two sequences, the fullscreen one first.
    assert_eq!(strips.modes.iter().map(|m| m.0).collect::<Vec<_>>(), [0, 1]);
    assert_eq!(strips.modes[0].2.width, 12);
    assert_eq!(strips.modes[1].2.width, 6);
    // The written bitmaps hold those widths, METER_HEIGHT rows high.
    for tag in [&strips.fill, &strips.backing] {
        let rec = decode(def_of(FourCC(*b"bitm")).unwrap(), tag).unwrap();
        let Some(Val::Block(images)) = rec.get("images") else { panic!("images") };
        let Some(Val::Block(sequences)) = rec.get("sequences") else { panic!("sequences") };
        assert_eq!((images.len(), sequences.len()), (2, 2));
        let size: Vec<_> = images.iter().map(|i| (i.get("width").cloned(), i.get("height").cloned())).collect();
        assert_eq!(size[0], (Some(Val::Int(12)), Some(Val::Int(i64::from(METER_HEIGHT)))));
        assert_eq!(size[1], (Some(Val::Int(6)), Some(Val::Int(i64::from(METER_HEIGHT)))));
    }
    // A split sequence the shield shares between half and quarter is one image.
    let one = {
        let (tag, raws) = invented_shield(&key());
        make(&key(), &tag, [0, 0, 0], &mut fetch(raws)).unwrap()
    };
    assert_eq!(one.modes.len(), 1);
}

#[test]
fn the_ramp_rises_from_the_left_edge_to_just_under_full() {
    for width in [1, 2, 6, 12, 82] {
        let r = ramp(width);
        assert_eq!(r.len(), width);
        assert_eq!(r[0], 0);
        assert!(r.windows(2).all(|p| p[0] <= p[1]), "monotonic at {width}");
        if width > 1 {
            assert_eq!(r[width - 1], RAMP_MAX);
            assert!(RAMP_MAX < 255, "the right column fills at full health");
        }
        if width > 2 {
            assert!(r.windows(2).all(|p| p[0] < p[1] || width > 255), "strictly rising at {width}");
        }
    }
    // The fill carries it in blue, with no red or green to add to the alpha.
    let sil = vec![255; 12 * METER_HEIGHT as usize];
    let rgba = fill_rgba(&sil, 12);
    let r = ramp(12);
    for row in 0..METER_HEIGHT as usize {
        for (x, blue) in r.iter().enumerate() {
            assert_eq!(rgba[(row * 12 + x) * 4..][..4], [0, 0, *blue, 255]);
        }
    }
}

#[test]
fn the_alpha_follows_the_shield_s_cut_corners() {
    let (w, h, rgba) = (FULL.0, FULL.1, full_rgba());
    let b = band(&rgba, w, h).unwrap();
    let sil = silhouette(&rgba, w, &b);
    assert_eq!(sil.len(), 12 * METER_HEIGHT as usize);
    // Source rows 2 and 3 make strip row 0: the cut texel (2, 2) is half of
    // its column's alpha; the rest of the band is opaque.
    assert_eq!(sil[0], 128);
    assert_eq!(sil[12], 255);
    assert_eq!(sil[1], 255);
    // And the bottom-right texel (13, 13), at the strip's last column and row.
    let last = (METER_HEIGHT as usize - 1) * 12 + 11;
    assert_eq!(sil[last], 128);
    assert_eq!(sil[last - 1], 255);
    // The fill's alpha is the silhouette, the backing's the same at a fraction.
    let fill = fill_rgba(&sil, 12);
    let back = backing_rgba(&sil);
    for (i, a) in sil.iter().enumerate() {
        assert_eq!(fill[i * 4 + 3], *a);
        assert_eq!(u16::from(back[i * 4 + 3]), (u16::from(*a) * u16::from(BACKING_ALPHA) + 127) / 255);
    }
    assert_eq!(alpha(&back, 12, 5, 2), BACKING_ALPHA);
}

#[test]
fn the_written_image_reads_back_as_its_pixels() {
    let (tag, raws) = invented_shield(&key());
    let strips = make(&key(), &tag, [0, 1, 1], &mut fetch(raws.clone())).unwrap();
    let rec = decode(def_of(FourCC(*b"bitm")).unwrap(), &strips.fill).unwrap();
    let mut get = fetch(strips.raws.clone());
    let (w, h, rgba) = image_rgba(&rec, 0, &mut get).unwrap();
    assert_eq!((w, h), (12, METER_HEIGHT as usize));
    let sil = silhouette(&full_rgba(), 16, &band(&full_rgba(), 16, 16).unwrap());
    assert_eq!(rgba, fill_rgba(&sil, 12));
    // The shield's own image decodes through the same reader.
    let shield = decode(def_of(FourCC(*b"bitm")).unwrap(), &tag).unwrap();
    let (sw, sh, srgba) = image_rgba(&shield, 1, &mut fetch(raws)).unwrap();
    assert_eq!((sw, sh), SPLIT);
    assert_eq!(srgba, split_rgba());
}

#[test]
fn the_strip_sits_on_the_band_two_pixels_above_its_top() {
    let b = Band { x0: 2, y0: 2, width: 12, height: 12 };
    // Registered at the top left: the band's left edge, 2 + 6 above its top.
    assert_eq!(place((-1, -98), (0.0, 0.0), FULL, &b, 12), (1, -104));
    // Registered at the top centre: both centred on the same x.
    let centred = place((272, 14), (0.5, 0.0), FULL, &b, 12);
    assert_eq!(centred, (272 - 2 + 2, 14 + 2 - 2 - 6));
    // The strip's span equals the band's, whatever the registration.
    for reg in [0.0f32, 0.5, 1.0] {
        let (x, _) = place((50, 0), (reg, 0.0), FULL, &b, 12);
        let strip_left = f64::from(x) - f64::from(reg) * 12.0;
        let band_left = 50.0 - f64::from(reg) * FULL.0 as f64 + 2.0;
        assert_eq!(strip_left, band_left);
    }
}
