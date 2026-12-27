use super::*;
use std::sync::Arc;

use crate::{BlendMode, Canvas, Combine, Falloff, Ink, Sample, Select, Target, Tip};

const RED: [u8; 4] = [255, 0, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// Two faces of a flat piece with four corners, the picture's in pixels of
/// one `n` across.
fn quad(p: [[f32; 3]; 4], px: [[f32; 2]; 4], n: f32) -> [MeshFace; 2] {
    let uv = px.map(|t| t.map(|v| v / n));
    [[0, 1, 2], [0, 2, 3]].map(|c| MeshFace {
        corners: c.map(|i| p[i]),
        uv: c.map(|i| uv[i]),
    })
}

/// The place `u` of the way from the first corner of piece `piece` to its
/// second, and `v` of the way from there to its third.
fn hit(piece: u32, u: f32, v: f32) -> MeshHit {
    let (face, bary) = if v <= u {
        (piece * 2, [1.0 - u, u - v, v])
    } else {
        (piece * 2 + 1, [1.0 - v, u, v - u])
    };
    MeshHit {
        face,
        bary,
        pressure: 1.0,
    }
}

/// A flat strip two units long and one wide, cut across its middle: the
/// left half 48 pixels to the unit, the right one 32 and a quarter turned,
/// far from it. For a picture 128 across, or `k` times that.
fn strip(k: f32) -> Vec<MeshFace> {
    let at = |t: [[f32; 2]; 4]| t.map(|t| t.map(|v| v * k));
    let left = quad(
        [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
        at([[8.0, 8.0], [56.0, 8.0], [56.0, 56.0], [8.0, 56.0]]),
        128.0 * k,
    );
    let right = quad(
        [
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
        ],
        at([[80.0, 104.0], [80.0, 72.0], [112.0, 72.0], [112.0, 104.0]]),
        128.0 * k,
    );
    [left, right].concat()
}

fn doc(n: u32, c: [u8; 4]) -> (Document, NodeId) {
    let d = Document::open("skin", Canvas::new(n, n, c).unwrap());
    let id = d.nodes()[0].id;
    (d, id)
}

fn px(d: &Document, id: NodeId, x: u32, y: u32) -> [u8; 4] {
    d.node(id).unwrap().canvas().unwrap().pixel(x, y)
}

fn hard(size: f32, colour: [u8; 4]) -> PaintBrush {
    PaintBrush {
        size,
        hardness: 1.0,
        colour,
        ..PaintBrush::default()
    }
}

fn paint(layer: NodeId, brush: PaintBrush) -> Paint {
    Paint {
        layer,
        target: Target::Pixels,
        ink: Ink::Colour,
        brush,
    }
}

/// The red of a layer between its pixels, as the game reads it.
fn between(d: &Document, id: NodeId, x: f32, y: f32) -> f32 {
    let (x, y) = (x - 0.5, y - 0.5);
    let (s, t) = (x - x.floor(), y - y.floor());
    let (i, j) = (x.floor() as u32, y.floor() as u32);
    let at = |i, j| f32::from(px(d, id, i, j)[0]);
    let top = at(i, j) * (1.0 - s) + at(i + 1, j) * s;
    let low = at(i, j + 1) * (1.0 - s) + at(i + 1, j + 1) * s;
    top * (1.0 - t) + low * t
}

/// The two pictures of a place on the strip's seam.
fn both_sides(d: &Document, id: NodeId, y: f32) -> (f32, f32) {
    (
        between(d, id, 56.0, 8.0 + 48.0 * y),
        between(d, id, 80.0 + 32.0 * y, 104.0),
    )
}

#[test]
fn a_stroke_across_a_seam_meets_itself() {
    let soft = PaintBrush {
        hardness: 0.0,
        build: Build::Greatest,
        falloff: Falloff::Smooth,
        ..hard(0.5, BLACK)
    };
    let across = [hit(0, 0.5, 0.5), hit(1, 0.5, 0.5)];
    let map = MeshMap::new(&strip(1.0), 128, 128, 2).unwrap();
    let (mut d, id) = doc(128, WHITE);
    assert!(
        d.stroke_model(&paint(id, soft.clone()), &map, &across)
            .unwrap()
            > 0
    );
    for i in 0..=40 {
        let y = i as f32 / 40.0;
        let (left, right) = both_sides(&d, id, y.clamp(0.02, 0.98));
        assert!((left - right).abs() <= 10.0, "at {y}: {left} and {right}");
    }
    let (left, right) = both_sides(&d, id, 0.5);
    assert!(left <= 25.0 && right <= 25.0, "painted: {left}, {right}");
    let (left, right) = both_sides(&d, id, 0.1);
    assert_eq!((left, right), (255.0, 255.0), "past the brush");

    // Without the padding the seam shows as a light line.
    let bare = MeshMap::new(&strip(1.0), 128, 128, 0).unwrap();
    let (mut d, id) = doc(128, WHITE);
    d.stroke_model(&paint(id, soft), &bare, &across).unwrap();
    let (left, right) = both_sides(&d, id, 0.5);
    assert!(left >= 100.0 && right >= 100.0, "{left}, {right}");
}

#[test]
fn a_brush_is_as_large_on_the_model_wherever_its_pixels_are() {
    let map = MeshMap::new(&strip(1.0), 128, 128, 0).unwrap();
    let count = |piece| {
        let (mut d, id) = doc(128, WHITE);
        let n = d
            .stroke_model(&paint(id, hard(0.5, BLACK)), &map, &[hit(piece, 0.5, 0.5)])
            .unwrap();
        n as f32
    };
    // A circle half a unit across, at 48 and at 32 pixels to the unit.
    let circle = std::f32::consts::PI * 0.25 * 0.25;
    assert!((count(0) / (circle * 48.0 * 48.0) - 1.0).abs() < 0.12);
    assert!((count(1) / (circle * 32.0 * 32.0) - 1.0).abs() < 0.16);
}

#[test]
fn opacity_caps_a_stroke_that_crosses_a_seam_and_comes_back() {
    let map = MeshMap::new(&strip(1.0), 128, 128, 2).unwrap();
    let (mut d, id) = doc(128, WHITE);
    let half = PaintBrush {
        opacity: 0.5,
        ..hard(0.3, BLACK)
    };
    let hits = [hit(0, 0.5, 0.5), hit(1, 0.5, 0.5), hit(0, 0.5, 0.5)];
    d.stroke_model(&paint(id, half), &map, &hits).unwrap();
    assert_eq!(px(&d, id, 54, 32), [128, 128, 128, 255]);
    assert_eq!(px(&d, id, 96, 102), [128, 128, 128, 255]);
    assert_eq!(d.undo_len(), 1);
    d.undo();
    assert_eq!(d.composite(), WHITE.repeat(128 * 128));
}

#[test]
fn a_stroke_on_a_model_stores_only_the_tiles_it_touched() {
    let map = MeshMap::new(&strip(4.0), 512, 512, 2).unwrap();
    let (mut d, id) = doc(512, WHITE);
    // Not one tile shared with another, so that each is counted.
    d.write_pixels(id, Rect::new(0, 0, 512, 512), &RED.repeat(512 * 512))
        .unwrap();
    let before = d.history_bytes();
    let hits = [hit(0, 0.5, 0.5), hit(1, 0.5, 0.5)];
    d.stroke_model(&paint(id, hard(0.2, BLACK)), &map, &hits)
        .unwrap();
    assert_eq!(d.history_bytes() - before, 2 * 256 * 256 * 4);
}

#[test]
fn a_thin_wall_is_painted_on_one_side() {
    let front = quad(
        [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
        [[8.0, 8.0], [56.0, 8.0], [56.0, 56.0], [8.0, 56.0]],
        128.0,
    );
    let z = -0.01;
    let back = quad(
        [[0.0, 0.0, z], [0.0, 1.0, z], [1.0, 1.0, z], [1.0, 0.0, z]],
        [[72.0, 8.0], [120.0, 8.0], [120.0, 56.0], [72.0, 56.0]],
        128.0,
    );
    let map = MeshMap::new(&[front, back].concat(), 128, 128, 2).unwrap();
    let (mut d, id) = doc(128, WHITE);
    d.stroke_model(&paint(id, hard(0.5, BLACK)), &map, &[hit(0, 0.5, 0.5)])
        .unwrap();
    assert_eq!(px(&d, id, 32, 32), BLACK);
    assert_eq!(px(&d, id, 96, 32), WHITE);
}

#[test]
fn a_brush_goes_round_a_corner() {
    let top = quad(
        [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
        [[8.0, 8.0], [56.0, 8.0], [56.0, 56.0], [8.0, 56.0]],
        128.0,
    );
    let side = quad(
        [
            [1.0, 0.0, 0.0],
            [1.0, 0.0, -1.0],
            [1.0, 1.0, -1.0],
            [1.0, 1.0, 0.0],
        ],
        [[72.0, 8.0], [120.0, 8.0], [120.0, 56.0], [72.0, 56.0]],
        128.0,
    );
    let map = MeshMap::new(&[top, side].concat(), 128, 128, 2).unwrap();
    let (mut d, id) = doc(128, WHITE);
    d.stroke_model(&paint(id, hard(0.5, BLACK)), &map, &[hit(0, 0.95, 0.5)])
        .unwrap();
    assert_eq!(px(&d, id, 54, 32), BLACK);
    assert_eq!(px(&d, id, 74, 32), BLACK, "just over the edge");
    assert_eq!(px(&d, id, 100, 32), WHITE, "further down the side");
}

#[test]
fn a_picture_that_tiles_is_painted_where_it_comes_round() {
    let over = quad(
        [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
        [[120.0, 8.0], [136.0, 8.0], [136.0, 24.0], [120.0, 24.0]],
        128.0,
    );
    let map = MeshMap::new(&over, 128, 128, 1).unwrap();
    assert!(map.is_inside(127, 16) && map.is_inside(0, 16));
    assert_eq!(map.home_of(8, 16), Some((7, 16)));
    let (mut d, id) = doc(128, WHITE);
    d.stroke_model(&paint(id, hard(0.8, BLACK)), &map, &[hit(0, 0.5, 0.5)])
        .unwrap();
    assert_eq!(px(&d, id, 125, 16), BLACK);
    assert_eq!(px(&d, id, 2, 16), BLACK);
    assert_eq!(px(&d, id, 60, 16), WHITE);
}

#[test]
fn a_face_with_no_pixels_is_left_out_and_a_stroke_passes_over_it() {
    let bare = quad(
        [
            [-1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0],
        ],
        [[0.0; 2]; 4],
        128.0,
    );
    let mut faces = strip(1.0);
    faces.extend(bare);
    let map = MeshMap::new(&faces, 128, 128, 2).unwrap();
    assert_eq!(map.left_out(), 2);
    let (mut d, id) = doc(128, WHITE);
    d.stroke_model(&paint(id, hard(0.5, BLACK)), &map, &[hit(2, 0.9, 0.5)])
        .unwrap();
    assert_eq!(px(&d, id, 9, 32), BLACK, "the nearest place that has some");
}

#[test]
fn a_stroke_on_a_model_goes_through_the_selection_and_can_be_dropped() {
    let map = MeshMap::new(&strip(1.0), 128, 128, 2).unwrap();
    let (mut d, id) = doc(128, WHITE);
    let rect = Rect::new(0, 0, 32, 128);
    d.select(&Select::Rectangle { rect }, Combine::Replace, 0.0)
        .unwrap();
    d.begin_stroke(&paint(id, hard(0.5, BLACK))).unwrap();
    let r = d.stroke_on(&map, &hit(0, 0.5, 0.5)).unwrap();
    assert!(r.contains(31, 32), "{r:?}");
    assert_eq!(px(&d, id, 31, 32), BLACK);
    assert_eq!(px(&d, id, 33, 32), WHITE);
    d.cancel_stroke();
    assert_eq!(px(&d, id, 31, 32), WHITE);
}

/// The strip's halves lie apart on the picture: held to the one it begins
/// in, a stroke stops at the cut, and the next one goes over it.
#[test]
fn a_stroke_on_a_model_can_be_held_to_some_of_its_faces() {
    let map = MeshMap::new(&strip(1.0), 128, 128, 2).unwrap();
    let left = map.cover_of([0, 1]).unwrap();
    assert_eq!((left.value(8, 8), left.value(55, 55)), (255, 255));
    assert_eq!(
        (left.value(6, 30), left.value(5, 30)),
        (255, 0),
        "its padding"
    );
    assert_eq!(left.value(90, 90), 0, "the other half");
    assert!(map.cover_of([]).unwrap().is_empty());
    assert!(map.cover_of([99]).unwrap().is_empty());

    let (mut d, id) = doc(128, WHITE);
    let brush = paint(id, hard(0.5, BLACK));
    let near = |d: &Document| [px(d, id, 54, 32), px(d, id, 96, 102)];
    for (within, after) in [(Some(left), [BLACK, WHITE]), (None, [BLACK, BLACK])] {
        d.hold_stroke(within);
        d.begin_stroke(&brush).unwrap();
        d.stroke_on(&map, &hit(0, 1.0, 0.5)).unwrap();
        d.end_stroke().unwrap();
        assert_eq!(near(&d), after);
        d.undo();
    }
}

#[test]
fn a_model_stroke_refuses_what_it_cannot_do() {
    let faces = strip(1.0);
    let map = MeshMap::new(&faces, 128, 128, 2).unwrap();
    let (mut d, id) = doc(128, WHITE);
    let on = hit(0, 0.5, 0.5);
    let brush = hard(0.5, BLACK);
    let tip = Arc::new(Tip::new(1, 1, vec![255]).unwrap());
    let with_tip = PaintBrush {
        tip: Some(tip),
        ..brush.clone()
    };
    let clone = Paint {
        ink: Ink::Clone {
            from: crate::CopyFrom::Own,
            at: [1.0, 1.0],
        },
        ..paint(id, brush.clone())
    };
    let plain = paint(id, brush);
    let off = MeshHit {
        bary: [0.5, 0.5, 0.5],
        ..on
    };
    assert!(d.stroke_model(&paint(id, with_tip), &map, &[on]).is_err());
    assert!(d.stroke_model(&clone, &map, &[on]).is_err());
    assert!(d.stroke_model(&plain, &map, &[off]).is_err());
    assert!(d.stroke_model(&plain, &map, &[hit(9, 0.5, 0.5)]).is_err());
    assert!(d.stroke_model(&plain, &map, &[]).is_err());
    let other = MeshMap::new(&faces, 64, 64, 2).unwrap();
    assert!(d.stroke_model(&plain, &other, &[on]).is_err());
    assert_eq!((d.undo_len(), d.stroke_active()), (0, false));

    let mut nowhere = faces.clone();
    nowhere[1].corners[2][0] = f32::NAN;
    assert!(MeshMap::new(&nowhere, 128, 128, 2).is_err());
    assert!(MeshMap::new(&faces, 128, 128, MAX_PAD + 1).is_err());
}

#[test]
fn the_padding_takes_the_colour_of_its_island() {
    let map = MeshMap::new(&strip(1.0), 128, 128, 2).unwrap();
    let (mut d, id) = doc(128, BLUE);
    d.write_pixels(id, Rect::new(8, 8, 48, 48), &RED.repeat(48 * 48))
        .unwrap();
    assert!(d.pad_islands(id, &map).unwrap() > 0);
    let row = |d: &Document| [5, 6, 7, 8, 55, 56, 57, 58].map(|x| px(d, id, x, 30));
    assert_eq!(row(&d), [BLUE, RED, RED, RED, RED, RED, RED, BLUE]);
    assert_eq!(d.pad_islands(id, &map).unwrap(), 0, "once is enough");
}

#[test]
fn a_model_stroke_blends_and_erases_as_a_flat_one_does() {
    let map = MeshMap::new(&strip(1.0), 128, 128, 2).unwrap();
    let (mut d, id) = doc(128, [100, 200, 50, 255]);
    let brush = PaintBrush {
        blend: BlendMode::Multiply,
        ..hard(0.5, [255, 0, 255, 255])
    };
    let on = [hit(0, 0.5, 0.5)];
    d.stroke_model(&paint(id, brush), &map, &on).unwrap();
    assert_eq!(px(&d, id, 32, 32), [100, 0, 50, 255]);
    let rub = Paint {
        ink: Ink::Erase,
        ..paint(id, hard(0.5, BLACK))
    };
    d.stroke_model(&rub, &map, &on).unwrap();
    assert_eq!(px(&d, id, 32, 32)[3], 0);
}

/// The hits `a` and `b` are at the same place, about a pixel apart at most.
fn same_place(a: MeshHit, b: MeshHit) -> bool {
    let near = |(a, b): (&f32, &f32)| (a - b).abs() < 0.04;
    a.face == b.face && a.bary.iter().zip(&b.bary).all(near)
}

#[test]
fn a_copy_along_a_model_goes_on_over_a_seam() {
    let map = MeshMap::new(&strip(1.0), 128, 128, 2).unwrap();
    let clone = |id, at| Paint {
        ink: Ink::CloneOn {
            from: crate::CopyFrom::Picture,
            at,
        },
        ..paint(id, hard(0.5, BLACK))
    };
    // On one island it is a copy by whole pixels: 24 of them to the right.
    let (mut d, id) = doc(128, WHITE);
    d.write_pixels(id, Rect::new(16, 28, 8, 8), &RED.repeat(64))
        .unwrap();
    d.stroke_model(&clone(id, hit(0, 0.26, 0.51)), &map, &[hit(0, 0.76, 0.51)])
        .unwrap();
    let row = [39, 40, 47, 48].map(|x| px(&d, id, x, 30));
    assert_eq!(row, [WHITE, RED, RED, WHITE]);
    assert_eq!(px(&d, id, 20, 30), RED, "what it read is left");

    // Over the seam it goes on on the other island, which is turned and of
    // another size.
    let (mut d, id) = doc(128, WHITE);
    d.write_pixels(id, Rect::new(26, 8, 30, 48), &RED.repeat(30 * 48))
        .unwrap();
    d.stroke_model(&clone(id, hit(0, 0.3, 0.51)), &map, &[hit(0, 0.96, 0.51)])
        .unwrap();
    assert_eq!(px(&d, id, 50, 32), WHITE, "from 0.22 along");
    assert_eq!(px(&d, id, 96, 100), RED, "from 0.44 along");
    assert_eq!(px(&d, id, 96, 80), WHITE, "past the brush");

    // It is for a model, and for pixels.
    let on = clone(id, hit(0, 0.3, 0.5));
    assert!(d.stroke(&on, &[Sample::new(4.0, 4.0, 1.0)]).is_err());
    let nowhere = clone(id, hit(9, 0.3, 0.5));
    assert!(d.stroke_model(&nowhere, &map, &[hit(0, 0.5, 0.5)]).is_err());
    assert!(!d.stroke_active());
}

#[test]
fn a_copy_turns_with_the_surface_it_reads() {
    // The top of a step and the side of it, which looks along x.
    let at = |x: f32| [[x, 8.0], [x + 48.0, 8.0], [x + 48.0, 56.0], [x, 56.0]];
    let top = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    let side = [
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [1.0, 1.0, 1.0],
        [1.0, 0.0, 1.0],
    ];
    let faces = [quad(top, at(8.0), 128.0), quad(side, at(64.0), 128.0)].concat();
    let map = MeshMap::new(&faces, 128, 128, 2).unwrap();
    let (was, from) = (hit(0, 0.49, 0.45), hit(1, 0.5, 0.45));
    let to = map.beside(&was, &from, &hit(0, 0.7, 0.45)).unwrap();
    assert!(same_place(to, hit(1, 0.5, 0.25)), "{to:?}");
    // The side ends 0.45 down.
    assert_eq!(map.beside(&was, &from, &hit(0, 0.99, 0.45)), None);

    let to = map.hit_at([44.5, 32.5]).unwrap();
    assert!(same_place(to, hit(0, 36.5 / 48.0, 24.5 / 48.0)), "{to:?}");
    assert_eq!(map.hit_at([60.0, 100.0]), None);
}

/// A model with a mark on each side that share one place of the picture, and
/// a top that has its own.
#[test]
fn a_pixel_is_found_everywhere_it_is_worn() {
    let side = |y: f32| [[0.0, y, 0.0], [1.0, y, 0.0], [1.0, y, 1.0], [0.0, y, 1.0]];
    let top = [
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
    ];
    let at = |x: f32| [[x, 8.0], [x + 48.0, 8.0], [x + 48.0, 56.0], [x, 56.0]];
    let faces = [
        quad(side(0.0), at(8.0), 128.0),
        quad(side(1.0), at(8.0), 128.0),
        quad(top, at(64.0), 128.0),
    ];
    let map = MeshMap::new(&faces.concat(), 128, 128, 2).unwrap();
    assert_eq!(map.worn(), Some(vec![2, 2, 2, 2, 1, 1]));
    let faces_at = |at, most| {
        let hits = map.hits_at(at, most);
        hits.iter().map(|h| h.face).collect::<Vec<_>>()
    };
    assert_eq!(faces_at([48.0, 20.0], 8), [0, 2]);
    assert_eq!(faces_at([48.0, 20.0], 1), [0]);
    // The line both faces of a side have is one place of it.
    assert_eq!(faces_at([32.0, 32.0], 8), [0, 2]);
    assert_eq!(faces_at([100.0, 20.0], 8), [4]);
    assert_eq!(faces_at([100.0, 100.0], 8), [0u32; 0]);
    // Round again is the same place of the picture.
    assert_eq!(faces_at([48.0 - 128.0, 20.0 + 128.0], 8), [0, 2]);

    // Two sheets that have the picture three times each way.
    let round = [[0.0, 0.0], [384.0, 0.0], [384.0, 384.0], [0.0, 384.0]];
    let map = MeshMap::new(&quad(top, round, 128.0), 128, 128, 2).unwrap();
    assert_eq!(map.hits_at([40.0, 20.0], 64).len(), 9);
    // The middle of each is a corner of the picture: once more at each end.
    let worn = map.worn().unwrap();
    assert!(worn.iter().all(|n| *n >= 9), "{worn:?}");
}

#[test]
fn a_stroke_that_is_lifted_paints_nothing_on_the_way() {
    let map = MeshMap::new(&strip(1.0), 128, 128, 2).unwrap();
    for lifted in [false, true] {
        let (mut d, id) = doc(128, WHITE);
        d.begin_stroke(&paint(id, hard(0.1, BLACK))).unwrap();
        d.stroke_on(&map, &hit(0, 0.2, 0.5)).unwrap();
        if lifted {
            d.stroke_lift();
        }
        d.stroke_on(&map, &hit(0, 0.8, 0.5)).unwrap();
        d.end_stroke().unwrap();
        let middle = if lifted { WHITE } else { BLACK };
        assert_eq!(px(&d, id, 32, 32), middle);
        assert_eq!(px(&d, id, 17, 32), BLACK);
    }
}

/// A square with its left half painted, and a small model of it a little off
/// with a back, whose picture lies the other way round.
#[test]
fn paint_is_taken_to_another_model_of_the_same_thing() {
    let square = |z: f32, back: bool| {
        let p = [[0.0, 0.0, z], [1.0, 0.0, z], [1.0, 1.0, z], [0.0, 1.0, z]];
        if back { [p[1], p[0], p[3], p[2]] } else { p }
    };
    let whole = [[0.0, 0.0], [16.0, 0.0], [16.0, 16.0], [0.0, 16.0]];
    let near = MeshMap::new(&quad(square(0.0, false), whole, 16.0), 16, 16, 0).unwrap();
    // Four pixels wide: the front on the left half, turned end for end, and
    // the back on the right.
    let mut faces = quad(
        square(0.1, false),
        [[2.0, 0.0], [0.0, 0.0], [0.0, 2.0], [2.0, 2.0]],
        4.0,
    )
    .to_vec();
    faces.extend(quad(
        square(-0.1, true),
        [[2.0, 0.0], [4.0, 0.0], [4.0, 2.0], [2.0, 2.0]],
        4.0,
    ));
    let far = MeshMap::new(&faces, 4, 4, 1).unwrap();

    let mut paint = Vec::new();
    for _y in 0..16 {
        for x in 0..16 {
            paint.extend(if x < 8 { RED } else { [0, 0, 255, 0] });
        }
    }
    let made = near.taken_to(&paint, &far).unwrap();
    let at = |x: usize, y: usize| <[u8; 4]>::try_from(&made[(y * 4 + x) * 4..][..4]).unwrap();
    assert_eq!(
        (at(1, 0), at(1, 1)),
        (RED, RED),
        "the painted half is on the right of it"
    );
    assert_eq!(
        (at(0, 0)[3], at(0, 1)[3]),
        (0, 0),
        "and what is not painted stays as it was"
    );
    // Nothing of this model looks the way the back does: it has what is
    // nearest, for want of its own.
    assert_eq!((at(2, 0)[3], at(3, 0)), (0, RED));
    // Under the pieces the padding goes on with them, and past it is nothing.
    assert_eq!((at(1, 2), at(1, 3)), (at(1, 1), at(1, 0)));

    // Half of a pixel is half painted, in the whole colour.
    let one = MeshMap::new(
        &quad(
            square(0.0, false),
            [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            1.0,
        ),
        1,
        1,
        0,
    )
    .unwrap();
    assert_eq!(near.taken_to(&paint, &one).unwrap(), [255, 0, 0, 128]);
    assert!(near.taken_to(&paint[4..], &one).is_err());
}
