//! The texture editor's maths: brush falloff, the new adjustments, the
//! selection's move and paste, the live preview, the channel view, the
//! mips and the tiled preview's wrap.

use bitmap_edit::{
    Adjust, Bitmap, BitmapOp, Brush, Canvas, Channels, LayerId, Rect, Seams, View, apply_adjust,
    mip, mip_levels, paste, place, seams, tiled_pixel, wrap,
};

const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 0];
const L0: LayerId = LayerId::new(0, 0, 0);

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

fn one(canvas: Canvas) -> Bitmap {
    let mut b = Bitmap::new();
    b.add_layer(L0, canvas, None);
    b
}

fn adjust(c: &mut Canvas, a: Adjust) {
    let r = c.bounds();
    apply_adjust(c, &a, r, Channels::ALL).unwrap();
}

// Brush falloff.

#[test]
fn coverage_is_whole_inside_the_hard_core_and_falls_to_nothing_at_the_rim() {
    let b = Brush {
        size: 20.0,
        hardness: 0.5,
        ..Brush::default()
    };
    // Inside half the radius (the hard core) the cover is whole.
    assert_eq!(b.coverage(0.0), 1.0);
    assert_eq!(b.coverage(4.9), 1.0);
    // Beyond it, it falls without rising, and past the rim it is none.
    let mut last = 1.0;
    for d in 50..=105 {
        let c = b.coverage(d as f32 / 10.0);
        assert!(c <= last, "{d}: {c} > {last}");
        last = c;
    }
    assert_eq!(b.coverage(10.6), 0.0);
    // The smoothstep is half way at the middle of the soft ring.
    assert!((b.coverage(7.5) - 0.5).abs() < 0.01, "{}", b.coverage(7.5));
    // A hard brush is whole to the rim, with one pixel of anti-aliasing.
    let hard = Brush {
        hardness: 1.0,
        ..b.clone()
    };
    assert_eq!(hard.coverage(9.4), 1.0);
    assert!((hard.coverage(10.0) - 0.5).abs() < 1e-6);
    assert_eq!(hard.coverage(10.5), 0.0);
}

#[test]
fn a_clone_stroke_keeps_its_offset_from_the_first_stamp() {
    // Source (1, 0), first stamp (4, 0): every later stamp copies from
    // three to its left, so (8, 0) gets the pixel of (5, 0).
    let mut b = one(numbered(12, 1));
    b.apply(&BitmapOp::Clone {
        layer: L0,
        from: None,
        source: [1.5, 0.5],
        points: vec![[4.5, 0.5], [8.5, 0.5]],
        brush: Brush {
            size: 1.0,
            hardness: 1.0,
            ..Brush::default()
        },
    })
    .unwrap();
    let c = &b.layer(L0).unwrap().canvas;
    assert_eq!(c.pixel(4, 0), [1, 0, 7, 255]);
    assert_eq!(c.pixel(8, 0), [5, 0, 7, 255]);
    assert_eq!(c.pixel(9, 0), [9, 0, 7, 255]);
}

// Adjustments.

#[test]
fn brightness_and_contrast_of_nothing_keep_every_pixel() {
    let mut c = numbered(16, 16);
    let was = c.to_rgba();
    adjust(
        &mut c,
        Adjust::BrightnessContrast {
            brightness: 0.0,
            contrast: 0.0,
        },
    );
    assert_eq!(c.to_rgba(), was);
}

#[test]
fn brightness_adds_and_contrast_spreads_from_middle_grey() {
    let mut c = Canvas::new(2, 1, [100, 128, 200, 255]).unwrap();
    c.set_pixel(1, 0, [0, 255, 50, 255]);
    let mut lit = c.clone();
    let mut channels_rgb = Channels::ALL;
    channels_rgb.a = false;
    let all = lit.bounds();
    apply_adjust(
        &mut lit,
        &Adjust::BrightnessContrast {
            brightness: 0.2,
            contrast: 0.0,
        },
        all,
        channels_rgb,
    )
    .unwrap();
    // 0.2 of the range is 51; the top clips; alpha (not ticked) stays.
    assert_eq!(lit.pixel(0, 0), [151, 179, 251, 255]);
    assert_eq!(lit.pixel(1, 0), [51, 255, 101, 255]);
    let mut flat = c.clone();
    adjust(
        &mut flat,
        Adjust::BrightnessContrast {
            brightness: 0.0,
            contrast: -1.0,
        },
    );
    // No contrast at all is middle grey.
    assert_eq!(flat.pixel(1, 0)[..3], [128, 128, 128]);
    let mut more = c.clone();
    adjust(
        &mut more,
        Adjust::BrightnessContrast {
            brightness: 0.0,
            contrast: 0.5,
        },
    );
    // Away from the middle, further away; the middle stays.
    assert!(more.pixel(0, 0)[0] < 100);
    assert!(more.pixel(0, 0)[2] > 200);
    assert!((i32::from(more.pixel(0, 0)[1]) - 128).abs() <= 1);
    assert!(
        Adjust::BrightnessContrast {
            brightness: 0.0,
            contrast: 1.0
        }
        .validate()
        .is_err()
    );
}

#[test]
fn tint_mixes_the_grey_times_the_colour() {
    let mut c = Canvas::new(1, 1, [200, 100, 50, 80]).unwrap();
    adjust(
        &mut c,
        Adjust::Tint {
            color: [255, 255, 255],
            amount: 1.0,
        },
    );
    // White at full is the Rec. 601 grey; alpha stays.
    let luma = (0.299f32 * 200.0 + 0.587 * 100.0 + 0.114 * 50.0).round() as u8;
    assert_eq!(c.pixel(0, 0), [luma, luma, luma, 80]);
    let mut c = Canvas::new(1, 1, [200, 100, 50, 255]).unwrap();
    adjust(
        &mut c,
        Adjust::Tint {
            color: [255, 0, 0],
            amount: 0.5,
        },
    );
    // Half way to (grey, 0, 0).
    let p = c.pixel(0, 0);
    assert_eq!(p[1], 50);
    assert_eq!(p[2], 25);
    assert!((i32::from(p[0]) - (200 + i32::from(luma)) / 2).abs() <= 1);
}

#[test]
fn a_blur_keeps_a_flat_colour_and_averages_its_square() {
    let mut flat = Canvas::new(8, 8, [10, 20, 30, 255]).unwrap();
    let was = flat.to_rgba();
    adjust(&mut flat, Adjust::Blur { radius: 2, wrap: false });
    assert_eq!(flat.to_rgba(), was);

    // One white pixel in black: radius 1 spreads it over its 3 x 3, a
    // ninth each.
    let mut dot = Canvas::new(5, 5, BLACK).unwrap();
    dot.set_pixel(2, 2, WHITE);
    adjust(&mut dot, Adjust::Blur { radius: 1, wrap: false });
    for (x, y) in [(1, 1), (2, 2), (3, 3), (1, 3)] {
        assert_eq!(dot.pixel(x, y), [28, 28, 28, 255], "{x},{y}");
    }
    assert_eq!(dot.pixel(0, 0), BLACK);
    assert_eq!(dot.pixel(4, 2), BLACK);
}

#[test]
fn a_blur_does_not_bleed_transparent_colour() {
    // Red, opaque, beside green, transparent: the blur stays red, its
    // alpha the mean (pixel 1's square reads pixel 0 once and itself
    // twice, the edge repeated: a third of 255).
    let mut c = Canvas::new(2, 1, [255, 0, 0, 255]).unwrap();
    c.set_pixel(1, 0, [0, 255, 0, 0]);
    adjust(&mut c, Adjust::Blur { radius: 1, wrap: false });
    assert_eq!(c.pixel(1, 0), [255, 0, 0, 85]);
}

#[test]
fn a_wrapped_blur_reads_the_opposite_edge() {
    let mut c = Canvas::new(4, 1, BLACK).unwrap();
    c.set_pixel(3, 0, WHITE);
    let mut clamped = c.clone();
    adjust(&mut c, Adjust::Blur { radius: 1, wrap: true });
    adjust(&mut clamped, Adjust::Blur { radius: 1, wrap: false });
    // Pixel 0's left neighbour is pixel 3 when it wraps, itself when not.
    assert!(c.pixel(0, 0)[0] > 0);
    assert_eq!(clamped.pixel(0, 0), BLACK);
}

#[test]
fn a_blur_of_a_selection_reads_outside_it_and_writes_only_inside() {
    let mut c = Canvas::new(6, 1, BLACK).unwrap();
    c.set_pixel(2, 0, WHITE);
    let r = Rect::new(3, 0, 3, 1);
    let dirty = apply_adjust(&mut c, &Adjust::Blur { radius: 1, wrap: false }, r, Channels::ALL)
        .unwrap();
    assert_eq!(dirty, r);
    assert_eq!(c.pixel(2, 0), WHITE);
    assert!(c.pixel(3, 0)[0] > 0);
    assert_eq!(c.pixel(5, 0), BLACK);
}

#[test]
fn sharpen_keeps_a_flat_colour_and_steepens_an_edge() {
    let mut flat = Canvas::new(4, 4, [90, 90, 90, 255]).unwrap();
    let was = flat.to_rgba();
    adjust(
        &mut flat,
        Adjust::Sharpen {
            amount: 2.0,
            radius: 1,
            wrap: false,
        },
    );
    assert_eq!(flat.to_rgba(), was);
    let mut edge = Canvas::new(4, 1, [64, 64, 64, 255]).unwrap();
    edge.set_pixel(2, 0, [192, 192, 192, 255]);
    edge.set_pixel(3, 0, [192, 192, 192, 255]);
    adjust(
        &mut edge,
        Adjust::Sharpen {
            amount: 1.0,
            radius: 1,
            wrap: false,
        },
    );
    // The dark side darkens and the light side lightens at the edge.
    assert!(edge.pixel(1, 0)[0] < 64);
    assert!(edge.pixel(2, 0)[0] > 192);
    assert!(
        Adjust::Sharpen {
            amount: 1.0,
            radius: 0,
            wrap: false
        }
        .validate()
        .is_err()
    );
}

// The selection.

#[test]
fn a_move_leaves_the_fill_and_a_copy_leaves_the_pixels() {
    let mut b = one(numbered(8, 8));
    let r = Rect::new(1, 1, 2, 2);
    let a = b
        .apply(&BitmapOp::Move {
            layer: L0,
            rect: r,
            by: [4, 3],
            copy: false,
            fill: CLEAR,
        })
        .unwrap();
    let c = &b.layer(L0).unwrap().canvas;
    assert_eq!(c.pixel(5, 4), [1, 1, 7, 255]);
    assert_eq!(c.pixel(6, 5), [2, 2, 7, 255]);
    assert_eq!(c.pixel(1, 1), CLEAR);
    assert_eq!(c.pixel(3, 3), [3, 3, 7, 255]);
    assert_eq!(a.dirty, Rect::new(1, 1, 6, 5));
    // Undo puts it back.
    b.undo().unwrap();
    assert_eq!(b.layer(L0).unwrap().canvas.to_rgba(), numbered(8, 8).to_rgba());
    // A copy keeps the source.
    b.apply(&BitmapOp::Move {
        layer: L0,
        rect: r,
        by: [4, 0],
        copy: true,
        fill: CLEAR,
    })
    .unwrap();
    let c = &b.layer(L0).unwrap().canvas;
    assert_eq!(c.pixel(1, 1), [1, 1, 7, 255]);
    assert_eq!(c.pixel(5, 1), [1, 1, 7, 255]);
}

#[test]
fn a_move_off_the_edge_drops_what_falls_off_and_by_nothing_is_no_step() {
    let mut b = one(numbered(4, 4));
    b.apply(&BitmapOp::Move {
        layer: L0,
        rect: Rect::new(2, 0, 2, 1),
        by: [1, 0],
        copy: false,
        fill: CLEAR,
    })
    .unwrap();
    let c = &b.layer(L0).unwrap().canvas;
    assert_eq!(c.pixel(3, 0), [2, 0, 7, 255]);
    assert_eq!(c.pixel(2, 0), CLEAR);
    let steps = b.undo_len();
    let a = b
        .apply(&BitmapOp::Move {
            layer: L0,
            rect: Rect::new(0, 0, 1, 1),
            by: [0, 0],
            copy: false,
            fill: CLEAR,
        })
        .unwrap();
    assert!(a.dirty.is_empty());
    assert_eq!(b.undo_len(), steps);
    // A rectangle off the layer is refused.
    assert!(
        b.apply(&BitmapOp::Move {
            layer: L0,
            rect: Rect::new(3, 3, 2, 2),
            by: [1, 1],
            copy: false,
            fill: CLEAR,
        })
        .is_err()
    );
}

#[test]
fn a_paste_off_the_edge_lands_what_fits_unresampled() {
    let bounds = Rect::new(0, 0, 4, 4);
    let block: Vec<u8> = (0..9u8).flat_map(|i| [i, 0, 0, 255]).collect();
    // A 3 x 3 block at (-1, 2) lands its right 2 columns, top 2 rows.
    let (dest, rgba) = paste(bounds, -1, 2, 3, 3, &block).unwrap();
    assert_eq!(dest, Rect::new(0, 2, 2, 2));
    let firsts: Vec<u8> = rgba.chunks_exact(4).map(|p| p[0]).collect();
    assert_eq!(firsts, vec![1, 2, 4, 5]);
    assert!(place(bounds, 4, 0, 3, 3).is_none());
    assert!(place(bounds, -3, 0, 3, 3).is_none());
    // As an import, the bytes go in as they are.
    let mut b = one(Canvas::new(4, 4, BLACK).unwrap());
    b.apply(&BitmapOp::Import {
        layer: L0,
        rect: Some(dest),
        width: dest.w,
        height: dest.h,
        rgba,
    })
    .unwrap();
    assert_eq!(b.layer(L0).unwrap().canvas.pixel(1, 3), [5, 0, 0, 255]);
}

// The live preview.

#[test]
fn a_preview_is_the_edit_and_changes_nothing() {
    let mut b = one(numbered(8, 8));
    let op = BitmapOp::Adjust {
        layer: L0,
        adjust: Adjust::Blur {
            radius: 1,
            wrap: false,
        },
        rect: None,
        channels: Channels::ALL,
    };
    let rev = b.rev();
    let (shown, dirty) = b.preview(&op).unwrap();
    assert_eq!(dirty, Rect::new(0, 0, 8, 8));
    assert_eq!(b.rev(), rev);
    assert!(!b.can_undo());
    assert!(!b.is_edited());
    b.apply(&op).unwrap();
    assert_eq!(shown.to_rgba(), b.layer(L0).unwrap().canvas.to_rgba());
    // A stroke has no preview.
    assert!(
        b.preview(&BitmapOp::Paint {
            layer: L0,
            points: vec![[1.0, 1.0]],
            brush: Brush::default(),
        })
        .is_err()
    );
}

// The view.

#[test]
fn the_channel_views_show_one_channel_as_grey() {
    let p = [10, 20, 30, 40];
    assert_eq!(View::Rgb.shown(p), [10, 20, 30, 255]);
    assert_eq!(View::Red.shown(p), [10, 10, 10, 255]);
    assert_eq!(View::Green.shown(p), [20, 20, 20, 255]);
    assert_eq!(View::Blue.shown(p), [30, 30, 30, 255]);
    assert_eq!(View::Alpha.shown(p), [40, 40, 40, 255]);
    assert_eq!(View::Checker.shown(p), p);
    let mut rgba = vec![10, 20, 30, 40, 1, 2, 3, 4];
    View::Alpha.apply(&mut rgba);
    assert_eq!(rgba, vec![40, 40, 40, 255, 4, 4, 4, 255]);
}

#[test]
fn the_tiled_preview_wraps_both_ways() {
    assert_eq!(wrap(-1, 8), 7);
    assert_eq!(wrap(8, 8), 0);
    assert_eq!(wrap(-17, 8), 7);
    assert_eq!(wrap(5, 8), 5);
    let c = numbered(4, 3);
    // The 3 x 3 preview's top left tile shows the image again.
    assert_eq!(tiled_pixel(&c, -4, -3), c.pixel(0, 0));
    assert_eq!(tiled_pixel(&c, -1, 3), c.pixel(3, 0));
    assert_eq!(tiled_pixel(&c, 9, -1), c.pixel(1, 2));
}

#[test]
fn seams_show_where_the_edges_do_not_meet() {
    // A ramp along x: the last column and the first are far apart, rows
    // meet (every row is the same).
    let mut ramp = Canvas::new(16, 4, BLACK).unwrap();
    for y in 0..4 {
        for x in 0..16 {
            let v = (x * 16) as u8;
            ramp.set_pixel(x, y, [v, v, v, 255]);
        }
    }
    let s = seams(&ramp);
    assert!(s.across_x > 10.0 * s.inside_x, "{s:?}");
    assert_eq!(s.across_y, 0.0);
    // A flat colour tiles perfectly.
    let flat = Canvas::new(8, 8, [5, 6, 7, 255]).unwrap();
    assert_eq!(seams(&flat), Seams::default());
}

#[test]
fn mips_halve_down_to_a_pixel() {
    assert_eq!(mip_levels(256, 64), 9);
    assert_eq!(mip_levels(1, 1), 1);
    let mut c = Canvas::new(4, 2, BLACK).unwrap();
    c.set_pixel(0, 0, WHITE);
    c.set_pixel(1, 0, WHITE);
    c.set_pixel(0, 1, WHITE);
    c.set_pixel(1, 1, WHITE);
    let (w, h, rgba) = mip(&c, 1).unwrap();
    assert_eq!((w, h), (2, 1));
    assert_eq!(&rgba[..4], &WHITE);
    assert_eq!(&rgba[4..], &BLACK);
    // Past the last level it stays at one pixel.
    let (w, h, _) = mip(&c, 10).unwrap();
    assert_eq!((w, h), (1, 1));
}
