//! The health meter fitted to the shield plates of the two HUDs it is added
//! to (`sandbox_health_meter`).
//!
//! The plates here are painted from the row spans measured in the two
//! stores (docs/games/h1-runtime/health.md, "The health meter in the HUD"):
//! each row's first and last texel that draws with an alpha of 16 or more,
//! at one opacity for a whole image (the measured median, or the outline's
//! and the interior's). The motion tracker's image is its measured size
//! with an invented disc. No game data.

use std::collections::BTreeMap;

use h1_convert::health_hud::{METER_SUFFIX, MIN_HEIGHT, MIN_SEGMENT, SEAT, SEGMENTS};
use map::FourCC;
use tags::defs::{Val, decode, default_record};
use tags::repo::{LooseTag, RawRes, TagKey};

use crate::edit::def_of;
use crate::sandbox_health_meter::{
    Fit, Layer, Layout, Meter, Outline, Picture, Plate, Run, Side, arm, draw, fit, gap, height, image_rgba, layout,
    make, measure, meter_rgba, pictures, registration, sheet, shift, split, threshold,
};

/// Rows of one image: the first row, then each row's first and last shown
/// column.
type Spans = (usize, &'static [(usize, usize)]);
type Image = (usize, usize, Vec<u8>);

/// Halo 2's `shield_meter`, sequence 0 (the fullscreen fill, 128 x 32):
/// rows 0..21, median alpha 0xb0.
const H2_FILL: Spans = (0, &[
    (6, 76), (5, 77), (4, 78), (3, 79), (2, 80), (1, 81), (1, 81), (1, 81), (1, 81), (1, 81), (1, 81),
    (1, 81), (1, 81), (2, 80), (3, 79), (4, 78), (5, 77), (6, 76), (7, 75), (8, 74), (9, 73), (10, 72),
]);
/// Sequence 1, the Master Chief's image (the fullscreen frame with the
/// shield glyph): rows 0..24, the outline at alpha 0xaa, the interior 0x27.
const H2_FRAME: Spans = (0, &[
    (6, 76), (5, 77), (4, 78), (3, 79), (2, 80), (1, 81), (0, 82), (0, 82), (0, 82), (0, 82), (0, 82), (0, 82),
    (0, 82), (0, 82), (1, 81), (2, 80), (3, 79), (4, 78), (5, 77), (6, 76), (7, 75), (8, 74), (9, 73), (10, 72),
    (10, 10),
]);
/// Sequence 1, the Elite's image: its top row is 4 texels shorter.
const H2_FRAME_ELITE: Spans = (0, &[
    (8, 74), (6, 76), (4, 78), (3, 79), (2, 80), (2, 80), (1, 81), (1, 81), (0, 82), (0, 82), (0, 82), (0, 82),
    (0, 82), (0, 82), (1, 81), (2, 80), (3, 79), (4, 78), (5, 77), (6, 76), (7, 75), (8, 74), (9, 73), (10, 72),
    (10, 10),
]);
/// Sequence 2 (the split-screen fill, 64 x 32): rows 1..20, median alpha
/// 0x6b.
const H2_SPLIT_FILL: Spans = (1, &[
    (4, 59), (3, 60), (2, 61), (1, 62), (1, 62), (1, 62), (1, 62), (1, 62), (1, 62), (1, 62), (1, 62), (1, 62),
    (1, 62), (1, 62), (1, 62), (1, 61), (2, 60), (3, 59), (4, 58), (5, 5),
]);
/// Sequence 3 (the split-screen frame): rows 0..21, the outline at alpha
/// 0xd1.
const H2_SPLIT_FRAME: Spans = (0, &[
    (4, 59), (3, 60), (2, 61), (1, 62), (0, 63), (0, 63), (0, 63), (0, 63), (0, 63), (0, 63), (0, 63), (0, 63),
    (0, 63), (0, 63), (0, 63), (0, 63), (0, 63), (0, 62), (1, 61), (2, 60), (3, 59), (4, 58),
]);
/// The converted Halo 3 shield ramp (`shield_meter_ramp0`, 311 x 28): rows
/// 4..23, alpha 0x2d and green 0x8a (0xb7 lit).
const H3_RAMP: Spans = (4, &[
    (10, 300), (9, 301), (8, 302), (7, 303), (6, 304), (5, 305), (4, 306), (4, 306), (4, 306), (4, 306),
    (4, 306), (4, 306), (4, 306), (4, 306), (4, 306), (4, 306), (4, 306), (4, 306), (4, 306), (4, 306),
]);
/// The converted Halo 3 shield border (`shield_border`, 311 x 28): rows
/// 0..27, its bottom two rows the image's whole width.
const H3_BORDER: Spans = (0, &[
    (8, 302), (7, 303), (6, 304), (5, 305), (4, 306), (3, 307), (2, 308), (1, 309), (0, 310), (0, 310),
    (0, 310), (0, 310), (0, 310), (0, 310), (0, 310), (0, 310), (0, 310), (0, 310), (0, 310), (0, 310),
    (0, 310), (0, 310), (0, 310), (0, 310), (0, 310), (0, 310), (0, 310), (0, 310),
]);

/// An image of `size` with `spans` painted: `rim` on a row's first and
/// last texel and on the first and last row, `inside` between.
fn paint(size: (usize, usize), spans: Spans, rim: [u8; 4], inside: [u8; 4]) -> Image {
    let (first, rows) = spans;
    let mut rgba = vec![0u8; size.0 * size.1 * 4];
    for (i, &(lo, hi)) in rows.iter().enumerate() {
        for x in lo..=hi {
            let edge = x == lo || x == hi || i == 0 || i + 1 == rows.len();
            let at = ((first + i) * size.0 + x) * 4;
            rgba[at..at + 4].copy_from_slice(if edge { &rim } else { &inside });
        }
    }
    (size.0, size.1, rgba)
}

/// A disc of alpha 0x80 filling a square image of `size` texels.
fn disc(size: usize) -> Image {
    let mut rgba = vec![0u8; size * size * 4];
    let (centre, radius) = ((size as f32 - 1.0) / 2.0, size as f32 / 2.0);
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x as f32 - centre, y as f32 - centre);
            if dx * dx + dy * dy <= radius * radius {
                rgba[(y * size + x) * 4 + 3] = 0x80;
            }
        }
    }
    (size, size, rgba)
}

fn solid(alpha: u8) -> [u8; 4] {
    [255, 255, 255, alpha]
}

fn k(path: &str) -> TagKey {
    TagKey::new(FourCC(*b"bitm"), path)
}

pub(crate) fn h2_shield_key() -> TagKey {
    k(r"ui\hud\bitmaps\new_hud\meters\shield_meter")
}

pub(crate) fn h2_tracker_key() -> TagKey {
    k(r"ui\hud\bitmaps\new_hud\motion_sensor\motion_sensor")
}

pub(crate) fn h3_ramp_key() -> TagKey {
    k(r"halo3\ui\chud\bitmaps\shield_meter_ramp0")
}

pub(crate) fn h3_border_key() -> TagKey {
    k(r"halo3\ui\chud\bitmaps\shield_border")
}

/// A plate, the bitmaps it draws and the bytes behind their pixels.
pub(crate) struct Fixture {
    pub plate: Plate,
    pub art: BTreeMap<TagKey, LooseTag>,
    pub raws: Vec<(RawRes, Vec<u8>)>,
}

impl Fixture {
    fn new(plate: Plate, bitmaps: Vec<(TagKey, Vec<Vec<Image>>)>) -> Self {
        let mut raws = Vec::new();
        let mut art = BTreeMap::new();
        for (key, sequences) in bitmaps {
            art.insert(key.clone(), sheet(&key, &sequences, &mut raws).unwrap());
        }
        Self { plate, art, raws }
    }

    pub fn fetch(&self) -> impl FnMut(&RawRes) -> Result<Vec<u8>, String> + '_ {
        |res| self.raws.iter().find(|(r, _)| r.hash == res.hash).map(|(_, b)| b.clone()).ok_or_else(|| "no such raw".into())
    }

    fn drawn(&self) -> BTreeMap<(TagKey, i64), Vec<Picture>> {
        draw(&self.plate, &self.art, &mut self.fetch()).unwrap()
    }

    pub fn meter(&self, hud: &TagKey) -> Meter {
        match make(hud, &self.plate, &self.art, &mut self.fetch()) {
            Ok(meter) => meter,
            Err(why) => panic!("{why}"),
        }
    }
}

/// Halo 2's plate as `ui\hud\masterchief` draws it: the shield meter
/// (sequences 0, 2, 2 at (-1, -98), (-1, -76), (-1, -76) from the bottom
/// left), its frame (sequences 1, 3, 3 of the same bitmap, a row higher in
/// fullscreen) and the motion tracker's background (83 x 83 and 64 x 64 at
/// (-1, -84) and (-1, -63)), all registered at their top left.
pub(crate) fn h2() -> Fixture {
    let layer = |bitmap: TagKey, sequences: [i64; 3], offsets: [(i16, i16); 3]| Layer {
        bitmap,
        sequences,
        offsets,
        legacy: false,
    };
    let plate = Plate {
        shield: layer(h2_shield_key(), [0, 2, 2], [(-1, -98), (-1, -76), (-1, -76)]),
        others: vec![
            layer(h2_shield_key(), [1, 3, 3], [(-1, -99), (-1, -76), (-1, -76)]),
            layer(h2_tracker_key(), [0, 1, 1], [(-1, -84), (-1, -63), (-1, -63)]),
        ],
        registration: [(0.0, 0.0); 3],
        side: Side::Above,
    };
    let shield = vec![
        vec![paint((128, 32), H2_FILL, solid(0xb0), solid(0xb0))],
        vec![
            paint((128, 32), H2_FRAME, solid(0xaa), solid(0x27)),
            paint((128, 32), H2_FRAME_ELITE, solid(0xaa), solid(0x27)),
        ],
        vec![paint((64, 32), H2_SPLIT_FILL, solid(0x6b), solid(0x6b))],
        vec![paint((64, 32), H2_SPLIT_FRAME, solid(0xd1), solid(0x27))],
    ];
    let tracker = vec![vec![disc(83)], vec![disc(64)]];
    Fixture::new(plate, vec![(h2_shield_key(), shield), (h2_tracker_key(), tracker)])
}

/// The converted Halo 3 plate as `spartan_h3_hud` draws it: the shield
/// ramp through the legacy meter shader and its border, both registered at
/// their top centre, (272, -2) from the top left, under one scale effect.
pub(crate) fn h3() -> Fixture {
    let layer = |bitmap: TagKey, legacy: bool| Layer { bitmap, sequences: [0; 3], offsets: [(272, -2); 3], legacy };
    let plate = Plate {
        shield: layer(h3_ramp_key(), true),
        others: vec![layer(h3_border_key(), false)],
        registration: [(0.5, 0.0); 3],
        side: Side::Below,
    };
    let ramp = [0, 0x8a, 0x40, 0x2d];
    Fixture::new(
        plate,
        vec![
            (h3_ramp_key(), vec![vec![paint((311, 28), H3_RAMP, ramp, ramp)]]),
            (h3_border_key(), vec![vec![paint((311, 28), H3_BORDER, solid(0xff), solid(0))]]),
        ],
    )
}

fn hud(path: &str) -> TagKey {
    TagKey::new(FourCC(*b"nhdt"), path)
}

fn fit_of(fixture: &Fixture, mode: usize) -> Fit {
    let measured = measure(&fixture.plate, mode, &fixture.drawn()).unwrap();
    fit(fixture.plate.side, &measured.plate, measured.band, measured.lit).unwrap()
}

fn widths(layout: &Layout) -> Vec<usize> {
    layout.segments.iter().map(|s| s.1).collect()
}

#[test]
fn the_halo2_plate_measures_as_the_retail_images_do() {
    let fixture = h2();
    let drawn = fixture.drawn();
    // Fullscreen: the fill is 22 rows of 0xb0; the frame is a row above
    // it, so its flat top (columns 6..76) is the plate's top edge.
    let full = measure(&fixture.plate, 0, &drawn).unwrap();
    assert_eq!((full.size, full.band, full.lit), ((128, 32), 22, 0xb0));
    assert_eq!(full.plate.rows(), Some((-1, 14 + 82)));
    assert_eq!(full.plate.run(Side::Above), Some(Run { edge: -1, start: 6, len: 71 }));
    // Split screen: the frame starts on the image's top row, a row above
    // the fill's 20.
    for mode in [1, 2] {
        let split = measure(&fixture.plate, mode, &drawn).unwrap();
        assert_eq!((split.size, split.band, split.lit), ((64, 32), 20, 0x6b));
        assert_eq!(split.plate.rows(), Some((0, 13 + 63)));
        assert_eq!(split.plate.run(Side::Above), Some(Run { edge: 0, start: 4, len: 56 }));
    }
}

#[test]
fn the_halo3_plate_measures_as_the_converted_images_do() {
    let fixture = h3();
    let drawn = fixture.drawn();
    for mode in 0..3 {
        // The ramp shows through the legacy shader as its alpha plus its
        // green: 20 rows of 0xb7. The border's flat bottom is the edge.
        let m = measure(&fixture.plate, mode, &drawn).unwrap();
        assert_eq!((m.size, m.band, m.lit), ((311, 28), 20, 0xb7));
        assert_eq!(m.plate.rows(), Some((0, 27)));
        assert_eq!(m.plate.run(Side::Below), Some(Run { edge: 27, start: 0, len: 311 }));
        // Its top is chamfered: the flat run there is shorter.
        assert_eq!(m.plate.run(Side::Above), Some(Run { edge: 0, start: 8, len: 295 }));
    }
}

#[test]
fn the_meter_is_a_third_of_the_shield_band_high() {
    assert_eq!((height(22), height(20)), (7, 7));
    assert_eq!(height(9), MIN_HEIGHT);
    assert_eq!(height(0), MIN_HEIGHT);
    assert_eq!((gap(7), gap(4), gap(12)), (2, 1, 3));
    // The cross's arms are centred in its square at every height.
    for h in MIN_HEIGHT..40 {
        let a = arm(h);
        assert!(a >= 1 && a < h, "arm {a} of {h}");
        assert_eq!((h - a) % 2, 0, "centred at {h}");
    }
    assert_eq!((arm(7), arm(4), arm(9)), (3, 2, 3));
}

#[test]
fn the_meter_is_a_cross_and_eight_segments_that_end_where_the_run_does() {
    assert_eq!(SEGMENTS, 8);
    // Halo 2 fullscreen, Halo 2 split screen, Halo 3.
    let cases: [(usize, usize, &[usize]); 3] =
        [(71, 22, &[6, 6, 6, 6, 6, 6, 6, 5]), (56, 20, &[4; 8]), (311, 20, &[36, 36, 36, 36, 36, 36, 36, 35])];
    for (run, band, expected) in cases {
        let l = layout(run, band).unwrap();
        assert_eq!((l.width, l.height, l.arm, l.gap), (run, 7, 3, 2));
        assert_eq!(widths(&l), expected);
        // The cross, one gap and a texel, then the segments a gap apart.
        assert_eq!(l.segments[0].0, 7 + 2 + 1);
        for pair in l.segments.windows(2) {
            assert_eq!(pair[1].0, pair[0].0 + pair[0].1 + l.gap);
        }
        let last = l.segments[SEGMENTS - 1];
        assert_eq!(last.0 + last.1, run);
    }
}

#[test]
fn the_cross_is_a_plus_as_high_as_the_meter() {
    let l = layout(71, 22).unwrap();
    let rows: Vec<String> =
        (0..l.height).map(|y| (0..9).map(|x| if l.cross(x, y) { '#' } else { '.' }).collect()).collect();
    assert_eq!(rows, ["..###....", "..###....", "#######..", "#######..", "#######..", "..###....", "..###...."]);
    // No segment starts inside it or against it.
    assert!((0..l.segments[0].0).all(|x| l.segment(x).is_none()));
}

#[test]
fn a_plate_too_short_for_the_meter_is_refused_by_name() {
    // The cross (7), its gap (3), seven gaps (14) and eight segments of 2.
    let least = 7 + 3 + 14 + SEGMENTS * MIN_SEGMENT;
    let l = layout(least, 22).unwrap();
    assert_eq!(widths(&l), [MIN_SEGMENT; 8]);
    let err = layout(least - 1, 22).unwrap_err();
    assert!(err.contains("39 texels long") && err.contains("needs 40"), "{err}");
    assert_eq!(fit(Side::Above, &Outline::default(), 22, 0xb0), Err("the shield plate shows no texel".into()));
}

#[test]
fn the_meter_sits_one_clear_row_off_the_plates_edge() {
    assert_eq!(SEAT, 1);
    let halo2 = h2();
    // Over the frame's top row (-1 in the fill's texels): rows -9..-3.
    let full = fit_of(&halo2, 0);
    assert_eq!((full.origin, full.layout.width, full.layout.height, full.lit), ((6, -9), 71, 7, 0xb0));
    let split = fit_of(&halo2, 1);
    assert_eq!((split.origin, split.layout.width, split.layout.height, split.lit), ((4, -8), 56, 7, 0x6b));
    assert_eq!(fit_of(&halo2, 2), split);
    // Under the border's bottom row (27): rows 29..35.
    let halo3 = h3();
    let under = fit_of(&halo3, 0);
    assert_eq!((under.origin, under.layout.width, under.layout.height, under.lit), ((0, 29), 311, 7, 0xb7));
}

/// Whether the layer's pictures show a texel at (`x`, `y`) of the shield
/// image's texel space in screen mode `mode`.
fn shows(fixture: &Fixture, drawn: &BTreeMap<(TagKey, i64), Vec<Picture>>, layer: &Layer, mode: usize, x: i32, y: i32) -> bool {
    let shield = &fixture.plate.shield;
    let own = &drawn[&(shield.bitmap.clone(), shield.sequences[mode])][0];
    let moved = (
        i32::from(layer.offsets[mode].0) - i32::from(shield.offsets[mode].0),
        i32::from(layer.offsets[mode].1) - i32::from(shield.offsets[mode].1),
    );
    drawn[&(layer.bitmap.clone(), layer.sequences[mode])].iter().any(|p| {
        let at = shift(fixture.plate.registration[mode], (own.width, own.height), (p.width, p.height), moved);
        let (px, py) = (x - at.0, y - at.1);
        px >= 0
            && py >= 0
            && (px as usize) < p.width
            && (py as usize) < p.height
            && p.shown(px as usize, py as usize, layer.legacy) >= 0x10
    })
}

#[test]
fn no_texel_of_the_meter_is_on_the_shield_plate_or_the_tracker() {
    for fixture in [h2(), h3()] {
        let drawn = fixture.drawn();
        for mode in 0..3 {
            let measured = measure(&fixture.plate, mode, &drawn).unwrap();
            let fit = fit_of(&fixture, mode);
            let (x0, y0) = fit.origin;
            for y in y0 - SEAT as i32..y0 + (fit.layout.height + SEAT) as i32 {
                for x in x0..x0 + fit.layout.width as i32 {
                    // Nothing of the plate in the meter's rows or the
                    // clear row on either side of them.
                    assert!(!measured.plate.covers(x, y), "mode {mode}: ({x}, {y}) is within the plate");
                    for layer in fixture.plate.layers() {
                        assert!(!shows(&fixture, &drawn, layer, mode, x, y), "mode {mode}: {} shows at ({x}, {y})", layer.bitmap);
                    }
                }
            }
            // And the meter is seated: the row past the clear one is the plate's edge.
            let edge = match fixture.plate.side {
                Side::Above => y0 + (fit.layout.height + SEAT) as i32,
                Side::Below => y0 - 1 - SEAT as i32,
            };
            assert!((x0..x0 + fit.layout.width as i32).all(|x| measured.plate.covers(x, edge)), "mode {mode}");
        }
    }
}

/// The widget draw's corners (`hud_kit_core::walk::bitmap_widget`, whole
/// image): how far left of and above its point the image starts, and how
/// far right of and below it the image ends.
fn corners(registration: (f32, f32), size: (usize, usize)) -> [f32; 4] {
    let (width, height) = (size.0 as f32, size.1 as f32);
    let (left, right, top, bottom) = (0.0f32, 1.0f32, 0.0f32, 1.0f32);
    let reg_x = (right - left) * registration.0 + left;
    let reg_y = (bottom - top) * registration.1 + top;
    [
        -((reg_x - left) * width).floor(),
        ((right - reg_x) * width).ceil(),
        -((reg_y - top) * height).floor(),
        ((bottom - reg_y) * height).ceil(),
    ]
}

#[test]
fn the_registration_draws_the_image_at_the_fit_through_the_walks_corners() {
    for fixture in [h2(), h3()] {
        let drawn = fixture.drawn();
        for mode in 0..3 {
            let measured = measure(&fixture.plate, mode, &drawn).unwrap();
            let fit = fit_of(&fixture, mode);
            let shield = corners(fixture.plate.registration[mode], measured.size);
            let at = registration(fixture.plate.registration[mode], measured.size, &fit);
            let meter = corners(at, (fit.layout.width, fit.layout.height));
            // From the same point, the meter starts at its origin in the
            // shield image's texels and is its own size.
            assert_eq!(meter[0], shield[0] + fit.origin.0 as f32, "mode {mode}");
            assert_eq!(meter[2], shield[2] + fit.origin.1 as f32, "mode {mode}");
            assert_eq!(meter[1] - meter[0], fit.layout.width as f32);
            assert_eq!(meter[3] - meter[2], fit.layout.height as f32);
        }
    }
    // Halo 2 fullscreen: 6 right of and 9 above the fill's top left.
    let full = fit_of(&h2(), 0);
    assert_eq!(registration((0.0, 0.0), (128, 32), &full), (-5.5 / 71.0, 9.5 / 7.0));
    // Halo 3: centred as the ramp is, 29 rows down.
    let under = fit_of(&h3(), 0);
    assert_eq!(registration((0.5, 0.0), (311, 28), &under), (155.5 / 311.0, -28.5 / 7.0));
}

/// The segments the legacy meter shader lights at `fill`: a texel is lit
/// where its blue, as a fraction, is below the fill.
fn lit(fill: f32) -> usize {
    (0..SEGMENTS).filter(|&i| f32::from(threshold(i)) / 255.0 < fill).count()
}

#[test]
fn a_segment_lights_above_its_share_of_the_fill() {
    assert_eq!((0..SEGMENTS).map(threshold).collect::<Vec<_>>(), [1, 32, 64, 96, 128, 160, 192, 224]);
    assert_eq!(lit(1.0), 8);
    assert_eq!(lit(0.9), 8);
    assert_eq!(lit(0.87), 7);
    assert_eq!(lit(0.5), 4);
    assert_eq!(lit(0.25), 2);
    assert_eq!(lit(0.126), 2);
    assert_eq!(lit(0.124), 1);
    // Any health at all lights the first; none lights nothing.
    assert_eq!(lit(0.01), 1);
    assert_eq!(lit(0.0), 0);
}

#[test]
fn the_image_is_lit_as_the_plate_and_dim_where_unlit() {
    // A quarter of the opacity in the alpha, which both sides of the fill
    // show; the rest in the green, which the lit side adds.
    assert_eq!(split(0xb0), (0x84, 0x2c));
    assert_eq!(split(0xb7), (0x8a, 0x2d));
    for value in 0..=255u8 {
        let (green, alpha) = split(value);
        assert_eq!(u16::from(green) + u16::from(alpha), u16::from(value));
    }
    let l = layout(71, 22).unwrap();
    let rgba = meter_rgba(&l, 0xb0);
    assert_eq!(rgba.len(), 71 * 7 * 4);
    let texel = |x: usize, y: usize| <[u8; 4]>::try_from(&rgba[(y * 71 + x) * 4..][..4]).unwrap();
    for y in 0..l.height {
        for x in 0..l.width {
            let t = texel(x, y);
            match (l.cross(x, y), l.segment(x)) {
                // The cross is always lit: nothing in the blue or green.
                (true, _) => assert_eq!(t, [0, 0, 0, 0xb0]),
                (false, Some(i)) => assert_eq!(t, [0, 0x84, threshold(i), 0x2c]),
                (false, None) => assert_eq!((t[0], t[1], t[3]), (0, 0, 0), "({x}, {y})"),
            }
        }
    }
    // A gap's texels carry the nearer segment's order, so a filtered edge
    // never takes its neighbour's: after segment 0 (10..16) the gap is 16, 17.
    assert_eq!((texel(15, 3)[2], texel(16, 3)[2], texel(17, 3)[2], texel(18, 3)[2]), (1, 1, 32, 32));
    // Left of the segments nothing is ordered.
    assert!((0..10).all(|x| texel(x, 0)[2] == 0));
}

#[test]
fn the_build_writes_one_image_for_each_distinct_fit() {
    let halo2 = h2();
    let key = hud(r"ui\hud\masterchief");
    let meter = halo2.meter(&key);
    assert_eq!(meter.bitmap.key, k(&format!(r"ui\hud\masterchief{METER_SUFFIX}")));
    // Fullscreen, then the one split-screen fit both split modes share.
    assert_eq!(meter.fits, [fit_of(&halo2, 0), fit_of(&halo2, 1)]);
    assert_eq!(meter.modes.map(|m| m.sequence), [0, 1, 1]);
    assert_eq!(meter.modes[0].registration, (-5.5 / 71.0, 9.5 / 7.0));
    assert_eq!(meter.modes[1].registration, (-3.5 / 56.0, 8.5 / 7.0));
    assert_eq!(meter.modes[2], meter.modes[1]);
    let rec = decode(def_of(FourCC(*b"bitm")).unwrap(), &meter.bitmap).unwrap();
    let Some(Val::Block(sequences)) = rec.get("sequences") else { panic!("sequences") };
    assert_eq!(sequences.len(), 2);
    let mut fetch = |res: &RawRes| {
        meter.raws.iter().find(|(r, _)| r.hash == res.hash).map(|(_, b)| b.clone()).ok_or_else(|| "no raw".to_owned())
    };
    for (index, fit) in meter.fits.iter().enumerate() {
        let (w, h, rgba) = image_rgba(&rec, index, &mut fetch).unwrap();
        assert_eq!((w, h), (fit.layout.width, fit.layout.height));
        assert_eq!(rgba, meter_rgba(&fit.layout, fit.lit));
    }
    // Halo 3 draws one plate in every screen mode: one image.
    let halo3 = h3();
    let meter = halo3.meter(&hud(r"halo3\ui\chud\spartan_h3_hud"));
    assert_eq!(meter.fits, [fit_of(&halo3, 0)]);
    assert_eq!(meter.modes.map(|m| m.sequence), [0, 0, 0]);
    assert!(meter.modes.iter().all(|m| m.registration == (155.5 / 311.0, -28.5 / 7.0)));
}

#[test]
fn a_store_lacking_a_bitmap_of_the_plate_is_refused_by_name() {
    let mut fixture = h2();
    fixture.art.remove(&h2_tracker_key());
    let err = make(&hud(r"ui\hud\masterchief"), &fixture.plate, &fixture.art, &mut fixture.fetch()).err().unwrap();
    assert!(err.contains("motion_sensor") && err.contains("which the store lacks"), "{err}");
    // A shield meter that shows nothing has no band to size the meter from.
    let mut fixture = h3();
    let blank = [0, 0, 0x40, 0];
    let mut raws = Vec::new();
    let tag = sheet(&h3_ramp_key(), &[vec![paint((311, 28), H3_RAMP, blank, blank)]], &mut raws).unwrap();
    fixture.art.insert(h3_ramp_key(), tag);
    fixture.raws.extend(raws);
    let err = make(&hud("h"), &fixture.plate, &fixture.art, &mut fixture.fetch()).err().unwrap();
    assert!(err.contains("shows no texel"), "{err}");
}

#[test]
fn a_sequence_of_sprites_is_measured_by_each_sprites_part_of_its_sheet() {
    // One 8 x 4 sheet: opaque on its left half's top row and its right
    // half's bottom row.
    let mut rgba = vec![0u8; 8 * 4 * 4];
    for x in 0..4 {
        rgba[x * 4 + 3] = 255;
        rgba[(3 * 8 + 4 + x) * 4 + 3] = 255;
    }
    let key = k("sheet");
    let mut raws = Vec::new();
    let tag = sheet(&key, &[vec![(8, 4, rgba)]], &mut raws).unwrap();
    let def = def_of(FourCC(*b"bitm")).unwrap();
    let mut rec = decode(def, &tag).unwrap();
    let mut sequence = default_record(def.child("sequences").unwrap());
    let halves = [(0.0, 0.5), (0.5, 1.0)].map(|(left, right)| {
        let mut sprite = default_record(def.child("sequences.sprites").unwrap());
        sprite.set("image_index", Val::Int(0)).unwrap();
        for (field, value) in [("left_edge", left), ("right_edge", right), ("top_edge", 0.0), ("bottom_edge", 1.0)] {
            sprite.set(field, Val::Float(value)).unwrap();
        }
        sprite
    });
    sequence.set("sprites", Val::Block(halves.to_vec())).unwrap();
    rec.set("sequences", Val::Block(vec![sequence])).unwrap();
    let mut fetch = |res: &RawRes| {
        raws.iter().find(|(r, _)| r.hash == res.hash).map(|(_, b)| b.clone()).ok_or_else(|| "no raw".to_owned())
    };
    let found = pictures(&rec, 0, &mut fetch).unwrap();
    assert_eq!(found.iter().map(|p| (p.width, p.height)).collect::<Vec<_>>(), [(4, 4), (4, 4)]);
    let mut outline = Outline::default();
    outline.add(&found[0], false, (0, 0));
    assert_eq!(outline.rows(), Some((0, 0)));
    outline.add(&found[1], false, (0, 0));
    assert_eq!(outline.rows(), Some((0, 3)));
    assert_eq!(outline.run(Side::Above), Some(Run { edge: 0, start: 0, len: 4 }));
    assert!(pictures(&rec, 1, &mut fetch).is_err());
    assert!(pictures(&rec, -1, &mut fetch).is_err());
}
