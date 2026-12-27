//! Painting on the document: what a stroke covers, the clone stamp and the
//! healing brush, the gradient, the bucket, text and the transforms.

use std::sync::Arc;

use bitmap_edit::{
    Across, Align, BlendMode, BrushStroke, Bucket, Canvas, Change, Channels, Combine, CopyFrom,
    Document, Error, Glyph, GlyphSource, Gradient, GradientKind, Ink, Mask, MaskStart, NodeId,
    Paint, PaintBrush, Place, Pressure, Rect, Sample, Select, Stop, Target, Text, Tip, Turn, Warp,
    turn,
};

const RED: [u8; 4] = [255, 0, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

fn open(c: Canvas) -> (Document, NodeId) {
    let d = Document::open("image", c);
    let id = d.nodes()[0].id;
    (d, id)
}

fn doc(w: u32, h: u32, c: [u8; 4]) -> (Document, NodeId) {
    open(Canvas::from_rgba(w, h, &c.repeat((w * h) as usize)).unwrap())
}

/// A canvas whose pixel at (`x`, `y`) is `[x, y, 7, 255]`.
fn numbered(w: u32, h: u32) -> Canvas {
    let mut c = Canvas::new(w, h, BLACK).unwrap();
    for y in 0..h {
        for x in 0..w {
            c.set_pixel(x, y, [x as u8, y as u8, 7, 255]);
        }
    }
    c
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

fn path(points: &[[f32; 2]]) -> Vec<Sample> {
    points.iter().map(|p| Sample::from(*p)).collect()
}

fn select(d: &mut Document, x: u32, y: u32, w: u32, h: u32) {
    let rect = Rect::new(x, y, w, h);
    d.select(&Select::Rectangle { rect }, Combine::Replace, 0.0)
        .unwrap();
}

// Strokes.

#[test]
fn opacity_caps_a_stroke_that_crosses_itself() {
    let (mut d, id) = doc(16, 16, WHITE);
    let brush = PaintBrush {
        opacity: 0.5,
        ..hard(4.0, BLACK)
    };
    let there_and_back = path(&[[2.0, 8.0], [14.0, 8.0], [2.0, 8.0]]);
    let n = d.stroke(&paint(id, brush), &there_and_back).unwrap();
    assert!(n > 0);
    assert_eq!(px(&d, id, 8, 8), [128, 128, 128, 255]);
    assert_eq!(px(&d, id, 8, 1), WHITE);
    assert_eq!(d.undo_len(), 1);
}

#[test]
fn flow_builds_up_to_the_opacity_and_no_further() {
    let (mut d, id) = doc(32, 16, WHITE);
    let one = PaintBrush {
        flow: 0.5,
        ..hard(8.0, BLACK)
    };
    d.stroke(&paint(id, one), &path(&[[8.0, 8.0]])).unwrap();
    assert_eq!(px(&d, id, 8, 8), [128, 128, 128, 255]);
    d.undo();
    let many = PaintBrush {
        flow: 0.5,
        opacity: 0.6,
        spacing: 0.1,
        ..hard(8.0, BLACK)
    };
    let to_and_fro = path(&[[4.0, 8.0], [28.0, 8.0], [4.0, 8.0], [28.0, 8.0]]);
    d.stroke(&paint(id, many), &to_and_fro).unwrap();
    let v = px(&d, id, 16, 8)[0];
    assert!((102..=104).contains(&v), "{v}");
}

#[test]
fn a_stroke_stores_only_the_tiles_it_touched() {
    let (mut d, id) = doc(1024, 1024, WHITE);
    let line = path(&[[300.0, 300.0], [340.0, 320.0]]);
    d.stroke(&paint(id, hard(10.0, RED)), &line).unwrap();
    assert_eq!(d.history_bytes(), 256 * 256 * 4);
    let r = d.take_dirty();
    assert!(Rect::new(256, 256, 256, 256).encloses(r), "{r:?}");
    assert!(r.contains(320, 310));
    let long = path(&[[10.0, 10.0], [600.0, 10.0]]);
    d.stroke(&paint(id, hard(10.0, RED)), &long).unwrap();
    assert_eq!(
        d.history_bytes(),
        4 * 256 * 256 * 4,
        "three more along the top"
    );
    let before = d.composite();
    d.undo();
    d.undo();
    assert_eq!(d.composite(), WHITE.repeat(1024 * 1024));
    d.redo();
    d.redo();
    assert_eq!(d.composite(), before);
}

#[test]
fn what_a_stroke_covered_goes_on_another_picture() {
    let (mut d, id) = doc(16, 16, WHITE);
    let stroke = paint(id, hard(8.0, BLACK));
    d.stroke(&stroke, &path(&[[8.0, 8.0]])).unwrap();
    assert!(d.take_cover().is_none(), "nobody asked for it");
    d.undo();
    d.keep_cover();
    d.stroke(&stroke, &path(&[[8.0, 8.0]])).unwrap();
    let cover = d.take_cover().unwrap();
    assert_eq!((cover.value(8, 8), cover.value(2, 2)), (255, 0));
    assert!(d.take_cover().is_none());

    // Half as large, it lies in the same place.
    let mut other = Document::new(8, 8).unwrap();
    let layer = other.add_layer("pressed", Place::Top).unwrap();
    assert!(other.put_through(layer, [0, 0, 0, 255], &cover).unwrap() > 0);
    assert_eq!(px(&other, layer, 4, 4), BLACK);
    assert_eq!(px(&other, layer, 1, 1), [0; 4]);
    assert_eq!(other.undo_len(), 2);
    d.keep_cover();
    d.begin_stroke(&stroke).unwrap();
    d.cancel_stroke();
    d.stroke(&paint(id, hard(4.0, WHITE)), &path(&[[8.0, 8.0]]))
        .unwrap();
    assert!(
        d.take_cover().is_none(),
        "it was asked for the one that was dropped"
    );
}

#[test]
fn a_stroke_goes_through_the_selection() {
    let (mut d, id) = doc(16, 16, WHITE);
    select(&mut d, 0, 0, 4, 16);
    let line = path(&[[1.0, 8.0], [15.0, 8.0]]);
    d.stroke(&paint(id, hard(4.0, BLACK)), &line).unwrap();
    assert_eq!(px(&d, id, 2, 8), BLACK);
    assert_eq!(px(&d, id, 3, 8), BLACK);
    assert_eq!(px(&d, id, 4, 8), WHITE);
}

#[test]
fn one_stroke_is_held_in_a_mask_beside_the_selection() {
    let (mut d, id) = doc(16, 16, WHITE);
    let half: Vec<u8> = (0..256).map(|n| if n % 16 < 8 { 255 } else { 0 }).collect();
    let half = Mask::from_bytes(16, 16, &half).unwrap();
    let line = path(&[[1.0, 8.0], [15.0, 8.0]]);
    let brush = paint(id, hard(4.0, BLACK));
    let black = |d: &Document| {
        (0..16)
            .filter(|x| px(d, id, *x, 8) == BLACK)
            .collect::<Vec<_>>()
    };

    d.hold_stroke(Some(half.clone()));
    d.stroke(&brush, &line).unwrap();
    assert_eq!(black(&d), (0..8).collect::<Vec<_>>());
    d.undo();
    d.stroke(&brush, &line).unwrap();
    assert_eq!(black(&d).len(), 16, "it held for the one stroke");
    d.undo();

    select(&mut d, 4, 0, 12, 16);
    d.hold_stroke(Some(half));
    d.stroke(&brush, &line).unwrap();
    assert_eq!(black(&d), [4, 5, 6, 7]);
    d.undo();
    for selected in [true, false] {
        d.hold_stroke(Some(Mask::new(4, 4, 255).unwrap()));
        assert!(d.stroke(&brush, &line).is_err(), "another size");
        assert!(!d.stroke_active());
        if selected {
            d.deselect().unwrap();
        }
    }
}

#[test]
fn the_eraser_the_alpha_lock_and_the_channels() {
    let (mut d, id) = doc(8, 8, RED);
    let dot = path(&[[2.5, 2.5]]);
    let rub = Paint {
        ink: Ink::Erase,
        ..paint(id, hard(1.0, BLACK))
    };
    assert_eq!(d.stroke(&rub, &dot).unwrap(), 1);
    assert_eq!(px(&d, id, 2, 2), [255, 0, 0, 0]);

    let alpha = PaintBrush {
        channels: Channels::parse("a").unwrap(),
        ..hard(1.0, [9, 9, 9, 40])
    };
    d.stroke(&paint(id, alpha), &path(&[[4.5, 2.5]])).unwrap();
    assert_eq!(px(&d, id, 4, 2), [255, 0, 0, 40]);

    d.set(id, Change::LockAlpha(true)).unwrap();
    let steps = d.undo_len();
    assert_eq!(d.stroke(&rub, &path(&[[6.5, 2.5]])).unwrap(), 0);
    assert_eq!(d.undo_len(), steps, "nothing changed, no step");
    let line = path(&[[2.5, 2.5], [4.5, 2.5]]);
    d.stroke(&paint(id, hard(1.0, WHITE)), &line).unwrap();
    assert_eq!(px(&d, id, 2, 2), [255, 0, 0, 0], "clear stays clear");
    assert_eq!(px(&d, id, 4, 2), [255, 255, 255, 40]);
}

#[test]
fn a_brush_blends_by_its_mode() {
    let (mut d, id) = doc(4, 4, [100, 200, 50, 255]);
    let brush = PaintBrush {
        blend: BlendMode::Multiply,
        ..hard(1.0, [255, 0, 255, 255])
    };
    d.stroke(&paint(id, brush), &path(&[[1.5, 1.5]])).unwrap();
    assert_eq!(px(&d, id, 1, 1), [100, 0, 50, 255]);
}

#[test]
fn painting_a_mask_hides_and_shows() {
    let (mut d, _) = doc(4, 4, WHITE);
    let top = d
        .add_pixels("top", 4, 4, &RED.repeat(16), Place::Top)
        .unwrap();
    let on_mask = |colour| Paint {
        target: Target::Mask,
        ..paint(top, hard(1.0, colour))
    };
    let dot = path(&[[1.5, 1.5]]);
    assert!(d.stroke(&on_mask(BLACK), &dot).is_err(), "it has no mask");
    d.add_mask(top, MaskStart::RevealAll).unwrap();
    assert_eq!(d.stroke(&on_mask(BLACK), &dot).unwrap(), 1);
    assert_eq!(d.pick(1, 1), Some(WHITE));
    assert_eq!(d.pick(2, 1), Some(RED));
    assert_eq!(px(&d, top, 1, 1), RED, "the pixels are all there");
    d.stroke(&on_mask(WHITE), &dot).unwrap();
    assert_eq!(d.pick(1, 1), Some(RED));
    d.undo();
    assert_eq!(d.pick(1, 1), Some(WHITE));
}

#[test]
fn a_stroke_in_progress_holds_off_other_edits_and_can_be_dropped() {
    let (mut d, id) = doc(16, 16, WHITE);
    d.begin_stroke(&paint(id, hard(3.0, BLACK))).unwrap();
    d.stroke_to(Sample::new(4.5, 4.5, 1.0)).unwrap();
    assert_eq!(px(&d, id, 4, 4), BLACK);
    assert_eq!(d.set(id, Change::Opacity(0.5)), Err(Error::Busy));
    assert_eq!(d.deselect(), Ok(()), "nothing to drop is no edit");
    assert_eq!(d.undo(), None);
    assert!(d.begin_stroke(&paint(id, hard(3.0, BLACK))).is_err());
    d.cancel_stroke();
    assert_eq!(px(&d, id, 4, 4), WHITE);
    assert_eq!((d.undo_len(), d.stroke_active()), (0, false));
    assert_eq!(d.end_stroke(), Err(Error::NoStroke));
    // All or nothing: a bad point part way through leaves no paint.
    let off = path(&[[4.5, 4.5], [1e9, 0.0]]);
    assert!(d.stroke(&paint(id, hard(3.0, BLACK)), &off).is_err());
    assert_eq!(px(&d, id, 4, 4), WHITE);
}

// The tip.

/// The coverage of one stamp in the middle of 64 by 64, `dx` and `dy` pixels
/// from its middle.
fn stamped(brush: &PaintBrush, pressure: f32, dx: i32, dy: i32) -> f32 {
    let mut s = BrushStroke::new(brush, 64, 64).unwrap();
    s.to(Sample::new(32.5, 32.5, pressure)).unwrap();
    s.cover(Rect::new((32 + dx) as u32, (32 + dy) as u32, 1, 1))[0]
}

#[test]
fn pressure_sizes_and_thins_a_stamp() {
    let brush = PaintBrush {
        pressure: Pressure {
            size: true,
            opacity: true,
            least_size: 0.25,
            ..Pressure::default()
        },
        ..hard(16.0, BLACK)
    };
    assert_eq!(stamped(&brush, 1.0, 5, 0), 1.0);
    assert_eq!(stamped(&brush, 0.5, 0, 0), 0.5);
    assert_eq!(
        stamped(&brush, 0.5, 6, 0),
        0.0,
        "10 across at half pressure"
    );
    assert_eq!(stamped(&hard(16.0, BLACK), 0.5, 5, 0), 1.0);
}

#[test]
fn a_flat_tip_turns() {
    let flat = PaintBrush {
        roundness: 0.25,
        ..hard(16.0, BLACK)
    };
    assert_eq!(
        (stamped(&flat, 1.0, 5, 0), stamped(&flat, 1.0, 0, 5)),
        (1.0, 0.0)
    );
    let turned = PaintBrush {
        angle: 90.0,
        ..flat
    };
    assert_eq!(
        (stamped(&turned, 1.0, 5, 0), stamped(&turned, 1.0, 0, 5)),
        (0.0, 1.0)
    );
}

#[test]
fn a_tip_picture_shapes_the_stamp_at_any_size() {
    // Black on the left half, white on the right.
    let mut art = Vec::new();
    for _ in 0..64 {
        art.extend(BLACK.repeat(32));
        art.extend(WHITE.repeat(32));
    }
    let tip = Arc::new(Tip::from_rgba(64, 64, &art).unwrap());
    let brush = PaintBrush {
        tip: Some(Arc::clone(&tip)),
        ..hard(16.0, RED)
    };
    assert!(stamped(&brush, 1.0, -4, 0) > 0.99);
    assert_eq!(stamped(&brush, 1.0, 4, 0), 0.0);
    let turned = PaintBrush {
        angle: 180.0,
        ..brush.clone()
    };
    assert_eq!(stamped(&turned, 1.0, -4, 0), 0.0);
    assert!(stamped(&turned, 1.0, 4, 0) > 0.99);
    let large = PaintBrush {
        size: 60.0,
        ..brush
    };
    assert!(stamped(&large, 1.0, -20, 0) > 0.99);
    assert!(Tip::new(2, 2, vec![0; 3]).is_err());
}

#[test]
fn a_stroke_is_a_json_value() {
    let p: Paint = serde_json::from_str(
        r#"{"layer": 3, "ink": {"clone": {"from": "picture", "at": [1.0, 2.0]}},
            "brush": {"size": 9.0, "blend": "screen"}}"#,
    )
    .unwrap();
    assert_eq!(p.layer, NodeId(3));
    assert_eq!(
        p.ink,
        Ink::Clone {
            from: CopyFrom::Picture,
            at: [1.0, 2.0]
        }
    );
    assert_eq!((p.brush.size, p.brush.blend), (9.0, BlendMode::Screen));
    let text = serde_json::to_string(&p).unwrap();
    assert_eq!(serde_json::from_str::<Paint>(&text).unwrap(), p);
}

// Clone and heal.

#[test]
fn a_clone_copies_at_its_offset_and_never_what_it_painted() {
    let (mut d, id) = open(numbered(32, 32));
    let copy = |at| Paint {
        ink: Ink::Clone {
            from: CopyFrom::Own,
            at,
        },
        ..paint(id, hard(1.0, BLACK))
    };
    let line = path(&[[10.5, 10.5], [12.5, 10.5]]);
    d.stroke(&copy([2.5, 2.5]), &line).unwrap();
    assert_eq!(px(&d, id, 10, 10), [2, 2, 7, 255]);
    assert_eq!(px(&d, id, 12, 10), [4, 2, 7, 255]);
    d.undo();
    let along = path(&[[5.5, 4.5], [12.5, 4.5]]);
    d.stroke(&copy([4.5, 4.5]), &along).unwrap();
    assert_eq!(px(&d, id, 12, 4), [11, 4, 7, 255], "one along, not a smear");
}

#[test]
fn a_clone_reads_another_layer_or_the_picture() {
    let (mut d, base) = open(numbered(8, 8));
    let top = d.add_layer("paint", Place::Top).unwrap();
    let from = |from| Paint {
        ink: Ink::Clone {
            from,
            at: [1.5, 1.5],
        },
        ..paint(top, hard(1.0, BLACK))
    };
    let dot = path(&[[5.5, 5.5]]);
    assert_eq!(d.stroke(&from(CopyFrom::Own), &dot).unwrap(), 0);
    d.stroke(&from(CopyFrom::Layer(base)), &dot).unwrap();
    assert_eq!(px(&d, top, 5, 5), [1, 1, 7, 255]);
    d.undo();
    d.stroke(&from(CopyFrom::Picture), &dot).unwrap();
    assert_eq!(px(&d, top, 5, 5), [1, 1, 7, 255]);
}

#[test]
fn healing_keeps_the_texture_and_takes_the_tone_around_it() {
    // A dark chequered half to copy from; a light flat half with a blot.
    let mut c = Canvas::new(64, 32, BLACK).unwrap();
    for y in 0..32u32 {
        for x in 0..64u32 {
            let v = if x < 32 {
                if (x + y) % 2 == 0 { 40 } else { 60 }
            } else if x.abs_diff(48) <= 2 && y.abs_diff(16) <= 2 {
                0
            } else {
                150
            };
            c.set_pixel(x, y, [v, v, v, 255]);
        }
    }
    let (mut d, id) = open(c);
    let with = |ink| Paint {
        ink,
        ..paint(id, hard(14.0, BLACK))
    };
    let (from, at) = (CopyFrom::Own, [16.5, 16.5]);
    let dot = path(&[[48.5, 16.5]]);
    d.stroke(&with(Ink::Clone { from, at }), &dot).unwrap();
    assert!(px(&d, id, 48, 16)[0] <= 60, "a clone keeps the dark tone");
    d.undo();
    d.stroke(&with(Ink::Heal { from, at }), &dot).unwrap();
    assert_eq!(d.undo_len(), 1);
    let mut sum = 0i32;
    for y in 14..18 {
        for x in 46..50 {
            let v = i32::from(px(&d, id, x, y)[0]);
            assert!((125..=175).contains(&v), "({x}, {y}) is {v}");
            sum += v;
        }
    }
    assert!((sum / 16 - 150).abs() <= 5, "mean {}", sum / 16);
    let step = i32::from(px(&d, id, 48, 16)[0]) - i32::from(px(&d, id, 49, 16)[0]);
    assert!(step.abs() >= 10, "the chequers are there: {step}");
    assert_eq!(px(&d, id, 48, 2), [150, 150, 150, 255]);
}

// Gradient and bucket.

fn gradient(kind: GradientKind, from: [f32; 2], to: [f32; 2]) -> Gradient {
    Gradient {
        kind,
        from,
        to,
        stops: vec![
            Stop {
                at: 0.0,
                colour: BLACK,
            },
            Stop {
                at: 1.0,
                colour: WHITE,
            },
        ],
        reverse: false,
        dither: false,
        blend: BlendMode::Normal,
        opacity: 1.0,
    }
}

#[test]
fn a_gradient_runs_from_point_to_point_inside_the_selection() {
    let (mut d, id) = doc(10, 2, RED);
    select(&mut d, 0, 0, 10, 1);
    let g = gradient(GradientKind::Linear, [0.0, 0.0], [10.0, 0.0]);
    d.gradient(id, &g).unwrap();
    assert_eq!(px(&d, id, 0, 0), [13, 13, 13, 255]);
    assert_eq!(px(&d, id, 9, 0), [242, 242, 242, 255]);
    assert_eq!(px(&d, id, 5, 1), RED);
    let back = Gradient { reverse: true, ..g };
    d.gradient(id, &back).unwrap();
    assert_eq!(px(&d, id, 0, 0), [242, 242, 242, 255]);
}

#[test]
fn each_gradient_shape_measures_its_own_way() {
    let along = |kind, x, y| gradient(kind, [0.0, 0.0], [2.0, 0.0]).along(x, y);
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-5, "{a} is not {b}");
    near(along(GradientKind::Linear, 1.0, 9.0), 0.5);
    near(along(GradientKind::Linear, -1.0, 0.0), 0.0);
    near(along(GradientKind::Reflected, -1.0, 0.0), 0.5);
    near(along(GradientKind::Radial, 0.0, 1.0), 0.5);
    near(along(GradientKind::Diamond, 0.5, -0.5), 0.5);
    near(along(GradientKind::Angle, 0.0, -1.0), 0.25);
    near(along(GradientKind::Angle, 0.0, 1.0), 0.75);
}

#[test]
fn a_gradient_goes_through_its_stops_and_refuses_bad_ones() {
    let mut g = gradient(GradientKind::Linear, [0.0, 0.0], [1.0, 0.0]);
    g.stops.insert(
        1,
        Stop {
            at: 0.25,
            colour: RED,
        },
    );
    g.validate().unwrap();
    assert_eq!(g.colour(0.25), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(g.colour(0.625), [1.0, 0.5, 0.5, 1.0]);
    g.stops.swap(0, 2);
    assert!(g.validate().is_err());
    let point = gradient(GradientKind::Linear, [1.0, 1.0], [1.0, 1.0]);
    assert!(point.validate().is_err());
}

#[test]
fn dither_moves_a_pixel_by_a_step_at_most_and_the_same_each_time() {
    let run = |dither| {
        let (mut d, id) = doc(64, 64, WHITE);
        let g = Gradient {
            dither,
            ..gradient(GradientKind::Linear, [0.0, 0.0], [400.0, 0.0])
        };
        d.gradient(id, &g).unwrap();
        d.composite()
    };
    let (plain, scattered) = (run(false), run(true));
    assert_eq!(scattered, run(true));
    assert_ne!(scattered, plain);
    assert!(
        plain
            .iter()
            .zip(&scattered)
            .all(|(a, b)| a.abs_diff(*b) <= 1)
    );
}

#[test]
fn a_bucket_fills_what_is_joined_in_the_layer_or_the_picture() {
    let (mut d, _) = doc(5, 1, WHITE);
    let top = d.add_layer("wall", Place::Top).unwrap();
    d.write_pixels(top, Rect::new(2, 0, 1, 1), &BLACK).unwrap();
    let paint = d.add_layer("paint", Place::Top).unwrap();
    let bucket = Bucket {
        at: [0, 0],
        colour: [255, 0, 0, 128],
        tolerance: 0,
        contiguous: true,
        all_layers: true,
        replace: false,
        blend: BlendMode::Normal,
        opacity: 1.0,
    };
    assert_eq!(d.bucket(paint, &bucket).unwrap(), 2, "up to the wall");
    assert_eq!(px(&d, paint, 1, 0), [255, 0, 0, 128]);
    assert_eq!(px(&d, paint, 3, 0), CLEAR);
    let alone = Bucket {
        all_layers: false,
        at: [4, 0],
        ..bucket
    };
    assert_eq!(d.bucket(paint, &alone).unwrap(), 3, "its own clear pixels");
    let again = Bucket {
        colour: [0, 0, 255, 10],
        replace: true,
        ..alone
    };
    select(&mut d, 0, 0, 1, 1);
    assert_eq!(d.bucket(paint, &again).unwrap(), 1);
    assert_eq!(px(&d, paint, 0, 0), [0, 0, 255, 10]);
}

// Text.

/// A font whose every letter is a stroke one pixel wide and three high, and
/// that has no `?`.
struct Sticks;

impl GlyphSource for Sticks {
    fn glyph(&self, c: char, _size: f32) -> Option<Glyph> {
        match c {
            '?' => None,
            ' ' => Some(Glyph {
                advance: 2.0,
                ..Glyph::default()
            }),
            _ => Some(Glyph {
                left: 0,
                top: -3,
                width: 1,
                height: 3,
                cover: vec![255; 3],
                advance: 2.0,
            }),
        }
    }

    fn line_height(&self, _size: f32) -> f32 {
        4.0
    }

    fn kern(&self, before: char, after: char, _size: f32) -> f32 {
        if (before, after) == ('A', 'V') {
            -1.0
        } else {
            0.0
        }
    }
}

fn text(s: &str, at: [f32; 2], align: Align) -> Text {
    Text {
        text: s.to_owned(),
        at,
        size: 3.0,
        colour: RED,
        align,
        tracking: 0.0,
        leading: None,
    }
}

/// The columns with ink on a row.
fn inked(d: &Document, id: NodeId, y: u32) -> Vec<u32> {
    (0..d.width()).filter(|x| px(d, id, *x, y)[3] > 0).collect()
}

#[test]
fn text_is_set_from_the_glyphs_it_is_given() {
    let (mut d, _) = doc(16, 16, WHITE);
    let id = d
        .add_text(&text("II\nI", [2.0, 5.0], Align::Left), &Sticks, Place::Top)
        .unwrap();
    assert_eq!(d.node(id).unwrap().name, "II");
    assert_eq!(inked(&d, id, 1), [] as [u32; 0]);
    assert_eq!(inked(&d, id, 2), [2, 4]);
    assert_eq!(inked(&d, id, 4), [2, 4]);
    assert_eq!(inked(&d, id, 8), [2]);
    assert_eq!(px(&d, id, 2, 2), RED);
    d.set_text(id, &text("A V", [10.0, 5.0], Align::Right), &Sticks)
        .unwrap();
    assert_eq!(inked(&d, id, 4), [4, 8]);
    d.set_text(id, &text("AV", [10.0, 5.0], Align::Left), &Sticks)
        .unwrap();
    assert_eq!(inked(&d, id, 4), [10, 11], "kerned");
    let e = d.set_text(id, &text("A?", [2.0, 5.0], Align::Left), &Sticks);
    assert!(e.unwrap_err().to_string().contains('?'));
}

#[test]
fn a_text_layer_is_text_until_it_is_painted() {
    let (mut d, base) = doc(16, 16, WHITE);
    let t = text("I", [2.0, 5.0], Align::Left);
    let id = d.add_text(&t, &Sticks, Place::Top).unwrap();
    d.set(id, Change::Opacity(0.5)).unwrap();
    assert_eq!(d.node(id).unwrap().text.as_ref(), Some(&t));
    d.stroke(&paint(id, hard(2.0, RED)), &path(&[[9.0, 9.0]]))
        .unwrap();
    assert!(d.node(id).unwrap().text.is_none());
    assert!(d.set_text(id, &t, &Sticks).is_err());
    d.undo();
    assert_eq!(d.node(id).unwrap().text.as_ref(), Some(&t));
    assert!(d.set_text(base, &t, &Sticks).is_err());
}

// Transforms.

fn free(pivot: [f32; 2]) -> (Warp, impl Fn([f32; 2], f32, [f32; 2]) -> Warp) {
    let make = move |scale, rotate, by| Warp::Free {
        pivot,
        scale,
        rotate,
        skew: [0.0; 2],
        by,
    };
    (make([1.0; 2], 0.0, [0.0; 2]), make)
}

#[test]
fn a_whole_pixel_move_takes_the_selection_and_leaves_it_clear() {
    let (mut d, id) = open(numbered(8, 8));
    select(&mut d, 1, 1, 2, 2);
    let (still, make) = free([0.0, 0.0]);
    assert_eq!(d.transform(id, &still).unwrap(), 0);
    d.transform(id, &make([1.0; 2], 0.0, [4.0, 3.0])).unwrap();
    assert_eq!(px(&d, id, 5, 4), [1, 1, 7, 255]);
    assert_eq!(px(&d, id, 6, 5), [2, 2, 7, 255]);
    assert_eq!(px(&d, id, 1, 1)[3], 0);
    assert_eq!(px(&d, id, 7, 7), [7, 7, 7, 255]);
    assert_eq!(d.selection().unwrap().covered(), Rect::new(5, 4, 2, 2));
    d.undo();
    assert_eq!(px(&d, id, 1, 1), [1, 1, 7, 255]);
    assert_eq!(d.selection().unwrap().covered(), Rect::new(1, 1, 2, 2));
}

#[test]
fn a_quarter_turn_is_the_turn_that_does_not_resample() {
    let (mut d, id) = open(numbered(8, 8));
    let (_, make) = free([4.0, 4.0]);
    d.transform(id, &make([1.0; 2], 90.0, [0.0; 2])).unwrap();
    let mut want = numbered(8, 8);
    let r = want.bounds();
    turn(&mut want, Turn::Quarter, r).unwrap();
    assert_eq!(d.composite(), want.to_rgba());
}

#[test]
fn a_shrink_averages_and_a_flip_mirrors() {
    let mut c = Canvas::new(8, 8, BLACK).unwrap();
    for y in 0..8 {
        for x in 0..8 {
            let v = if (x + y) % 2 == 0 { 0 } else { 200 };
            c.set_pixel(x, y, [v, v, v, 255]);
        }
    }
    let (mut d, id) = open(c);
    let (_, make) = free([0.0, 0.0]);
    d.transform(id, &make([0.5; 2], 0.0, [0.0; 2])).unwrap();
    assert_eq!(px(&d, id, 1, 1), [100, 100, 100, 255]);
    assert_eq!(px(&d, id, 5, 5), CLEAR);

    let (mut d, id) = open(numbered(8, 8));
    let (_, make) = free([4.0, 4.0]);
    d.transform(id, &make([-1.0, 1.0], 0.0, [0.0; 2])).unwrap();
    assert_eq!(px(&d, id, 0, 3), [7, 3, 7, 255]);
    assert!(d.transform(id, &make([0.0, 1.0], 0.0, [0.0; 2])).is_err());
}

#[test]
fn four_corners_move_as_they_are_dragged() {
    let (mut d, id) = open(numbered(16, 16));
    let from = Rect::new(0, 0, 16, 16);
    let shifted = Warp::Quad {
        from,
        to: [[3.0, 2.0], [19.0, 2.0], [19.0, 18.0], [3.0, 18.0]],
    };
    d.transform(id, &shifted).unwrap();
    assert_eq!(px(&d, id, 10, 10), [7, 8, 7, 255]);
    d.undo();
    // The far edge half as long: its corners are where they were put and
    // the middle of the picture is nearer to it.
    let leaning = Warp::Quad {
        from,
        to: [[4.0, 0.0], [12.0, 0.0], [16.0, 16.0], [0.0, 16.0]],
    };
    d.transform(id, &leaning).unwrap();
    assert_eq!(px(&d, id, 1, 1)[3], 0);
    assert_eq!(px(&d, id, 8, 1)[3], 255);
    assert!(px(&d, id, 8, 8)[1] > 8, "{:?}", px(&d, id, 8, 8));
    let dented = Warp::Quad {
        from,
        to: [[0.0, 0.0], [16.0, 0.0], [2.0, 2.0], [0.0, 16.0]],
    };
    assert!(d.transform(id, &dented).is_err());
}

#[test]
fn a_layers_mask_goes_with_it() {
    let (mut d, id) = doc(8, 8, RED);
    select(&mut d, 0, 0, 4, 8);
    d.add_mask(id, MaskStart::RevealSelection).unwrap();
    d.deselect().unwrap();
    let (_, make) = free([0.0, 0.0]);
    d.transform(id, &make([1.0; 2], 0.0, [2.0, 0.0])).unwrap();
    let mask = &d.node(id).unwrap().mask.as_ref().unwrap().cover;
    assert_eq!((mask.value(5, 4), mask.value(6, 4)), (255, 0));
    assert_eq!(d.pick(1, 4).unwrap()[3], 0);
    assert_eq!(d.pick(3, 4), Some(RED));
}

#[test]
fn a_stroke_goes_across_the_picture() {
    let (mut d, id) = doc(16, 16, CLEAR);
    let across = |mirror, repeat| PaintBrush {
        across: Across { mirror, repeat },
        ..hard(3.0, RED)
    };
    d.stroke(&paint(id, across(true, false)), &path(&[[2.5, 8.5]]))
        .unwrap();
    assert_eq!((px(&d, id, 2, 8), px(&d, id, 13, 8)), (RED, RED));
    assert_eq!(px(&d, id, 8, 8), CLEAR);
    d.undo();
    // A stamp on the corner is on all four.
    d.stroke(&paint(id, across(false, true)), &path(&[[0.0, 0.0]]))
        .unwrap();
    for (x, y) in [(0, 0), (15, 0), (0, 15), (15, 15)] {
        assert_eq!(px(&d, id, x, y), RED, "{x}, {y}");
    }
    d.undo();
    // One that has gone round is where it came in.
    d.stroke(&paint(id, across(false, true)), &path(&[[18.5, 8.5]]))
        .unwrap();
    assert_eq!(px(&d, id, 2, 8), RED);
}

#[test]
fn softening_brings_a_pixel_to_those_beside_it() {
    let mut c = Canvas::new(9, 9, BLACK).unwrap();
    c.set_pixel(4, 4, WHITE);
    let (mut d, id) = open(c);
    let soften = |radius| Paint {
        ink: Ink::Soften {
            from: CopyFrom::Own,
            radius,
        },
        ..paint(id, hard(5.0, RED))
    };
    d.stroke(&soften(1), &path(&[[4.5, 4.5]])).unwrap();
    let ninth = [28, 28, 28, 255];
    assert_eq!((px(&d, id, 4, 4), px(&d, id, 3, 3)), (ninth, ninth));
    assert_eq!(px(&d, id, 0, 0), BLACK);
    assert!(d.begin_stroke(&soften(0)).is_err());
}

#[test]
fn softening_what_shows_paints_on_a_layer_over_it() {
    let mut c = Canvas::new(9, 9, BLACK).unwrap();
    c.set_pixel(4, 4, WHITE);
    let (mut d, id) = open(c);
    let over = d.add_layer("over", Place::Top).unwrap();
    let soften = Paint {
        ink: Ink::Soften {
            from: CopyFrom::Picture,
            radius: 1,
        },
        ..paint(over, hard(5.0, RED))
    };
    d.stroke(&soften, &path(&[[4.5, 4.5]])).unwrap();
    assert_eq!(px(&d, over, 4, 4), [28, 28, 28, 255]);
    assert_eq!(px(&d, over, 0, 0), CLEAR);
    assert_eq!(px(&d, id, 4, 4), WHITE, "the one under it is as it was");
}

#[test]
fn steps_are_counted_past_the_most_that_are_kept() {
    let (mut d, id) = doc(4, 4, BLACK);
    let n = bitmap_edit::HISTORY_LIMIT + 3;
    for i in 0..n {
        d.set(id, Change::Name(format!("{i}"))).unwrap();
    }
    assert_eq!(d.undo_len(), bitmap_edit::HISTORY_LIMIT);
    assert_eq!(d.steps_made(), n as u64);
    d.undo();
    assert_eq!(d.steps_made(), n as u64);
}
