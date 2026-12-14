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

use h1_convert::health_hud::{BAND_GAP, BAND_MIN, BAND_ROWS, METER_SUFFIX, SEGMENTS};
use map::FourCC;
use tags::defs::{Val, decode, default_record};
use tags::repo::{LooseTag, RawRes, TagKey};

use crate::edit::def_of;
use crate::sandbox_health_band::{Band, Cell, path, wrap};
use crate::sandbox_health_meter::{
    Fit, Layer, Measured, Meter, Outline, Picture, Plate, Side, draw, fit, image_rgba, make, measure, meter_rgba,
    pictures, registration, sheet, shift, split, thickness, threshold,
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
    fit(fixture.plate.side, &measured).unwrap()
}

/// Halo 2's fullscreen band, 91 x 28 from (-4, -5) of the fill's texels: a
/// segment's number on each of its texels, `+` on the cross.
const H2_BAND: [&str; 28] = [
    "        11111 2222222222222 333333333333333  +  444444444444444 5555555555555 66666        ",
    "       11111 2222222222222 3333333333333333 +++ 4444444444444444 5555555555555 66666       ",
    "      11111 2222222222222 33333333333333333  +  44444444444444444 5555555555555 66666      ",
    "     1111                                                                         6666     ",
    "    1111                                                                           6666    ",
    "   1111                                                                             6666   ",
    "  1111                                                                               6666  ",
    " 1111                                                                                 6666 ",
    "1111                                                                                   6666",
    "111                                                                                     666",
    "111                                                                                     666",
    "111                                                                                     666",
    "111                                                                                     666",
    "11                                                                                       66",
    "1 0                                                                                     7 6",
    " 00                                                                                     77 ",
    "000                                                                                     777",
    "000                                                                                     777",
    "000                                                                                     777",
    "0000                                                                                   7777",
    " 0000                                                                                 7777 ",
    "  0000                                                                               7777  ",
    "   0000                                                                             7777   ",
    "    0000                                                                           7777    ",
    "     0000                                                                         7777     ",
    "      0000                                                                       7777      ",
    "       0000                                                                     7777       ",
    "        0000                                                                   7777        ",
];

/// Halo 2's split-screen band, 72 x 26 from (-4, -4).
const H2_SPLIT_BAND: [&str; 26] = [
    "      11111 222222222 33333333333  +  444444444444 555555555 66666      ",
    "     11111 222222222 333333333333 +++ 4444444444444 555555555 66666     ",
    "    11111 222222222 3333333333333  +  44444444444444 555555555 66666    ",
    "   1111                                                          6666   ",
    "  1111                                                            6666  ",
    " 1111                                                              6666 ",
    "1111                                                                6666",
    "111                                                                  666",
    "111                                                                  666",
    "111                                                                  666",
    "111                                                                  666",
    "111                                                                  666",
    "111                                                                  666",
    "11                                                                    66",
    "1 0                                                                  7 6",
    " 00                                                                  77 ",
    "000                                                                  777",
    "000                                                                  777",
    "000                                                                  777",
    "000                                                                  777",
    "000                                                                  777",
    "000                                                                  777",
    "000                                                                 7777",
    "0000                                                               7777 ",
    " 0000                                                             7777  ",
    "  0000                                                           7777   ",
];

/// The left 48 columns of Halo 3's band, 321 x 33 from (-5, 0) of the
/// ramp's texels: rows 0..7 beside the border's chamfer, 8..28 beside its
/// end, 29..32 under it.
const H3_BAND_LEFT: [&str; 33] = [
    "     000000                                     ",
    "    000000                                      ",
    "   000000                                       ",
    "  000000                                        ",
    " 000000                                         ",
    "000000                                          ",
    "00000                                           ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "0000                                            ",
    "000000000000000000000 11111111111111111111111111",
    "00000000000000000000 111111111111111111111111111",
    "0000000000000000000 1111111111111111111111111111",
    "000000000000000000 11111111111111111111111111111",
];

fn counts(band: &Band) -> Vec<usize> {
    (0..SEGMENTS as u8).map(|segment| band.count(segment)).collect()
}

#[test]
fn the_halo2_plate_measures_as_the_retail_images_do() {
    let fixture = h2();
    let drawn = fixture.drawn();
    // Fullscreen: the fill is 0xb0; the frame is a row above it, so the
    // plate runs from row -1 to 22. The frame's stray texel on its last
    // row is no part of the body, and the tracker is no part of the plate.
    let full = measure(&fixture.plate, 0, &drawn).unwrap();
    assert_eq!((full.size, full.lit), ((128, 32), 0xb0));
    assert_eq!(full.plate.bounds(), Some((0, -1, 82, 22)));
    let rows = full.plate.rows();
    assert_eq!((rows[&-1], rows[&5], rows[&12], rows[&22]), ((6, 76), (0, 82), (0, 82), (10, 72)));
    assert_eq!(full.others.iter().map(Outline::bounds).collect::<Vec<_>>(), [Some((0, 14, 82, 96))]);
    // Split screen: the frame starts on the image's top row.
    for mode in [1, 2] {
        let split = measure(&fixture.plate, mode, &drawn).unwrap();
        assert_eq!((split.size, split.lit), ((64, 32), 0x6b));
        assert_eq!(split.plate.bounds(), Some((0, 0, 63, 21)));
        assert_eq!(split.others.iter().map(Outline::bounds).collect::<Vec<_>>(), [Some((0, 13, 63, 76))]);
    }
}

#[test]
fn the_halo3_plate_measures_as_the_converted_images_do() {
    let fixture = h3();
    let drawn = fixture.drawn();
    for mode in 0..3 {
        // The ramp shows through the legacy shader as its alpha plus its
        // green, 0xb7. The border encloses it: the plate is the border's.
        let m = measure(&fixture.plate, mode, &drawn).unwrap();
        assert_eq!((m.size, m.lit), ((311, 28), 0xb7));
        assert_eq!(m.plate.bounds(), Some((0, 0, 310, 27)));
        assert_eq!((m.plate.rows()[&0], m.plate.rows()[&8], m.plate.rows()[&27]), ((8, 302), (0, 310), (0, 310)));
        assert!(m.others.is_empty());
    }
}

#[test]
fn the_band_is_an_eighth_of_the_plates_rows_thick_and_one_texel_off_it() {
    assert_eq!((BAND_GAP, BAND_ROWS, BAND_MIN), (1, 8, 3));
    // Halo 2 fullscreen and split screen, Halo 3.
    assert_eq!((thickness(24), thickness(22), thickness(28)), (3, 3, 4));
    assert_eq!((thickness(0), thickness(8), thickness(36), thickness(40)), (3, 3, 5, 5));
}

#[test]
fn the_halo2_band_wraps_the_frame_from_foot_to_foot() {
    assert_eq!(SEGMENTS, 8);
    let halo2 = h2();
    let full = fit_of(&halo2, 0);
    assert_eq!((full.band.origin, full.band.width, full.band.height, full.lit), ((-4, -5), 91, 28, 0xb0));
    assert_eq!(full.band.rows(), H2_BAND);
    assert_eq!(counts(&full.band), [48, 54, 39, 48, 48, 39, 54, 48]);
    let split = fit_of(&halo2, 1);
    assert_eq!((split.band.origin, split.band.width, split.band.height, split.lit), ((-4, -4), 72, 26, 0x6b));
    assert_eq!(split.band.rows(), H2_SPLIT_BAND);
    assert_eq!(fit_of(&halo2, 2), split);
}

#[test]
fn the_halo3_band_cradles_the_border_from_chamfer_to_chamfer() {
    let under = fit_of(&h3(), 0);
    assert_eq!((under.band.origin, under.band.width, under.band.height, under.lit), ((-5, 0), 321, 33, 0xb7));
    let rows = under.band.rows();
    assert_eq!(rows.iter().map(|row| &row[..48]).collect::<Vec<_>>(), H3_BAND_LEFT);
    // The right end mirrors the left; the cross is under the middle.
    for (row, left) in rows.iter().zip(H3_BAND_LEFT) {
        let right: String = row[321 - 6..].chars().rev().collect();
        assert_eq!(right.replace('7', "0"), &left[..6]);
    }
    assert_eq!(&rows[29][155..165], "333  ++  4");
    assert_eq!(&rows[30][155..165], "333 ++++ 4");
    assert_eq!(counts(&under.band), [207, 180, 180, 182, 178, 180, 180, 207]);
    assert_eq!(under.band.cells.iter().filter(|&&c| c == Cell::Cross).count(), 12);
}

#[test]
fn the_segments_light_from_the_left_end_around_to_the_right() {
    for fixture in [h2(), h3()] {
        let band = fit_of(&fixture, 0).band;
        // Each segment's leftmost column is right of the one before's.
        let left = |segment: u8| {
            (0..band.width).find(|&x| (0..band.height).any(|y| band.cells[y * band.width + x] == Cell::Segment(segment)))
        };
        let starts: Vec<_> = (0..SEGMENTS as u8).map(left).collect();
        assert!(starts.iter().all(Option::is_some), "{starts:?}");
        assert!(starts.windows(2).all(|pair| pair[0] <= pair[1]), "{starts:?}");
        // The cross is between the fourth and fifth, on the wrapped edge.
        let cross: Vec<usize> = (0..band.width)
            .filter(|&x| (0..band.height).any(|y| band.cells[y * band.width + x] == Cell::Cross))
            .collect();
        assert_eq!(cross.len(), thickness(fit_rows(&fixture)));
        assert!(starts[3].unwrap() < cross[0] && cross[cross.len() - 1] < starts[4].unwrap());
    }
}

fn fit_rows(fixture: &Fixture) -> usize {
    measure(&fixture.plate, 0, &fixture.drawn()).unwrap().plate.rows().len()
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
fn no_texel_of_the_band_is_on_or_against_the_shield_plate_or_on_the_tracker() {
    for fixture in [h2(), h3()] {
        let drawn = fixture.drawn();
        for mode in 0..3 {
            let measured = measure(&fixture.plate, mode, &drawn).unwrap();
            let band = fit_of(&fixture, mode).band;
            let (top, bottom) = (*measured.plate.rows().keys().next().unwrap(), *measured.plate.rows().keys().next_back().unwrap());
            for by in 0..band.height {
                for bx in 0..band.width {
                    if band.cells[by * band.width + bx] == Cell::Clear {
                        continue;
                    }
                    let (x, y) = (band.origin.0 + bx as i32, band.origin.1 + by as i32);
                    // A clear texel all around it, corners too.
                    for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (0, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                        assert!(!measured.plate.covers(x + dx, y + dy), "mode {mode}: ({x}, {y}) is against the plate");
                    }
                    for layer in fixture.plate.layers() {
                        assert!(!shows(&fixture, &drawn, layer, mode, x, y), "mode {mode}: {} shows at ({x}, {y})", layer.bitmap);
                    }
                    // It ends level with the plate's far edge.
                    match fixture.plate.side {
                        Side::Above => assert!(y <= bottom, "mode {mode}: ({x}, {y}) is under the plate"),
                        Side::Below => assert!(y >= top, "mode {mode}: ({x}, {y}) is over the plate"),
                    }
                }
            }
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
            let meter = corners(at, (fit.band.width, fit.band.height));
            // From the same point, the band starts at its origin in the
            // shield image's texels and is its own size.
            assert_eq!(meter[0], shield[0] + fit.band.origin.0 as f32, "mode {mode}");
            assert_eq!(meter[2], shield[2] + fit.band.origin.1 as f32, "mode {mode}");
            assert_eq!(meter[1] - meter[0], fit.band.width as f32);
            assert_eq!(meter[3] - meter[2], fit.band.height as f32);
        }
    }
    // Halo 2 fullscreen: 4 left of and 5 above the fill's top left.
    let full = fit_of(&h2(), 0);
    assert_eq!(registration((0.0, 0.0), (128, 32), &full), (4.5 / 91.0, 5.5 / 28.0));
    // Halo 3: 5 left of the ramp's image, whose middle is the point, and
    // on its top row.
    let under = fit_of(&h3(), 0);
    assert_eq!(registration((0.5, 0.0), (311, 28), &under), (160.5 / 321.0, 0.5 / 33.0));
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
    let band = fit_of(&h2(), 0).band;
    let rgba = meter_rgba(&band, 0xb0);
    assert_eq!(rgba.len(), 91 * 28 * 4);
    let texel = |x: usize, y: usize| <[u8; 4]>::try_from(&rgba[(y * 91 + x) * 4..][..4]).unwrap();
    for y in 0..band.height {
        for x in 0..band.width {
            let t = texel(x, y);
            match band.cells[y * band.width + x] {
                // The cross is always lit: nothing in the blue or green.
                Cell::Cross => assert_eq!(t, [0, 0, 0, 0xb0]),
                Cell::Segment(i) => assert_eq!(t, [0, 0x84, threshold(usize::from(i)), 0x2c]),
                Cell::Clear => assert_eq!((t[0], t[1], t[3]), (0, 0, 0), "({x}, {y})"),
            }
        }
    }
    // A clear texel beside a segment carries its order, and in a cut the
    // later segment's, so a filtered edge of an unlit segment never reads
    // as lit: the top row is segment 1 on columns 8..12, a cut, segment 2.
    assert_eq!((texel(7, 0)[2], texel(12, 0)[2], texel(13, 0)[2], texel(14, 0)[2]), (32, 32, 64, 64));
    // Far from any segment nothing is ordered.
    assert_eq!((texel(0, 0)[2], texel(40, 10)[2]), (0, 0));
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
    assert_eq!(meter.modes[0].registration, (4.5 / 91.0, 5.5 / 28.0));
    assert_eq!(meter.modes[1].registration, (4.5 / 72.0, 4.5 / 26.0));
    assert_eq!(meter.modes[2], meter.modes[1]);
    let rec = decode(def_of(FourCC(*b"bitm")).unwrap(), &meter.bitmap).unwrap();
    let Some(Val::Block(sequences)) = rec.get("sequences") else { panic!("sequences") };
    assert_eq!(sequences.len(), 2);
    let mut fetch = |res: &RawRes| {
        meter.raws.iter().find(|(r, _)| r.hash == res.hash).map(|(_, b)| b.clone()).ok_or_else(|| "no raw".to_owned())
    };
    for (index, fit) in meter.fits.iter().enumerate() {
        let (w, h, rgba) = image_rgba(&rec, index, &mut fetch).unwrap();
        assert_eq!((w, h), (fit.band.width, fit.band.height));
        assert_eq!(rgba, meter_rgba(&fit.band, fit.lit));
    }
    // Halo 3 draws one plate in every screen mode: one image.
    let halo3 = h3();
    let meter = halo3.meter(&hud(r"halo3\ui\chud\spartan_h3_hud"));
    assert_eq!(meter.fits, [fit_of(&halo3, 0)]);
    assert_eq!(meter.modes.map(|m| m.sequence), [0, 0, 0]);
    assert!(meter.modes.iter().all(|m| m.registration == (160.5 / 321.0, 0.5 / 33.0)));
}

#[test]
fn a_store_lacking_a_bitmap_of_the_plate_is_refused_by_name() {
    let mut fixture = h2();
    fixture.art.remove(&h2_tracker_key());
    let err = make(&hud(r"ui\hud\masterchief"), &fixture.plate, &fixture.art, &mut fixture.fetch()).err().unwrap();
    assert!(err.contains("motion_sensor") && err.contains("which the store lacks"), "{err}");
    // A shield meter that shows nothing has no plate to wrap.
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
fn a_band_that_cannot_be_made_is_refused_by_name() {
    let fixture = h2();
    let measured = measure(&fixture.plate, 0, &fixture.drawn()).unwrap();
    // Something else drawn with the shield meter where the band goes: the
    // left end, 4 texels left of the fill on its sixth row.
    let dot = Picture { width: 1, height: 1, rgba: vec![255; 4] };
    let mut other = Outline::default();
    other.add(&dot, false, (-4, 5));
    let mut blocked = measured.clone();
    blocked.others.push(other);
    let err = fit(Side::Above, &blocked).unwrap_err();
    assert!(err.contains("meets a widget drawn with the shield meter at (-4, 5)"), "{err}");
    // No plate at all.
    let none = Measured { plate: Outline::default(), ..measured.clone() };
    assert_eq!(fit(Side::Above, &none), Err("the shield plate shows no texel".into()));
    // A plate too small for eight segments: 6 texels by 3.
    let slab = Picture { width: 6, height: 3, rgba: vec![255; 6 * 3 * 4] };
    let mut small = Outline::default();
    small.add(&slab, false, (0, 0));
    let err = wrap(small.rows(), Side::Above, BAND_GAP, BAND_MIN, SEGMENTS).unwrap_err();
    assert!(err.contains("the health band"), "{err}");
    // And a diamond: its slanted sides take no cut, so the cuts fall on one
    // another.
    let mut diamond = Outline::default();
    for (row, half) in [0, 10, 20, 30, 40, 30, 20, 10, 0].into_iter().enumerate() {
        let line = Picture { width: 2 * half + 2, height: 1, rgba: vec![255; (2 * half + 2) * 4] };
        diamond.add(&line, false, (40 - half as i32, row as i32));
    }
    assert!(wrap(diamond.rows(), Side::Above, BAND_GAP, BAND_MIN, SEGMENTS).is_err());
}

#[test]
fn the_outline_runs_from_the_far_edges_left_end_around_to_its_right() {
    let measured = measure(&h2().plate, 0, &h2().drawn()).unwrap();
    // Texel corners: up the lower chamfer and the end, over the top, down.
    assert_eq!(
        path(measured.plate.rows(), Side::Above).unwrap(),
        [(10, 23), (0, 13), (0, 5), (6, -1), (77, -1), (83, 5), (83, 13), (73, 23)]
    );
    let measured = measure(&h3().plate, 0, &h3().drawn()).unwrap();
    assert_eq!(
        path(measured.plate.rows(), Side::Below).unwrap(),
        [(8, 0), (0, 8), (0, 28), (311, 28), (311, 8), (303, 0)]
    );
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
    assert_eq!(outline.bounds(), Some((0, 0, 3, 0)));
    outline.add(&found[1], false, (0, 0));
    assert_eq!(outline.bounds(), Some((0, 0, 3, 3)));
    assert_eq!(outline.rows().get(&3), Some(&(0, 3)));
    assert!(outline.covers(2, 3) && !outline.covers(2, 1));
    assert!(pictures(&rec, 1, &mut fetch).is_err());
    assert!(pictures(&rec, -1, &mut fetch).is_err());
}
