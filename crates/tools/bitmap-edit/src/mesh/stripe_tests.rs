use super::*;
use crate::{Canvas, Ink, MeshFace, Paint, PaintBrush, Sample, Target};

const RED: [u8; 4] = [255, 0, 0, 255];
const GREY: [u8; 4] = [120, 120, 120, 255];
const N: u32 = 64;

fn quad(p: [[f32; 3]; 4], px: [[f32; 2]; 4]) -> [MeshFace; 2] {
    let uv = px.map(|t| t.map(|v| v / N as f32));
    [[0, 1, 2], [0, 2, 3]].map(|c| MeshFace {
        corners: c.map(|i| p[i]),
        uv: c.map(|i| uv[i]),
    })
}

/// A box one unit long and a half wide without its ends, along x: its top,
/// its side, its underside and its far side, each 16 pixels to the half
/// unit. The side lies a quarter turned on the picture.
fn barrel() -> Vec<MeshFace> {
    let (o, w) = (0.0, 0.5);
    let flat = |x: f32, y: f32| [[x, y], [x + 32.0, y], [x + 32.0, y + 16.0], [x, y + 16.0]];
    let turned = [[40.0, 32.0], [40.0, 0.0], [56.0, 0.0], [56.0, 32.0]];
    [
        quad(
            [[o, o, w], [1.0, o, w], [1.0, w, w], [o, w, w]],
            flat(0.0, 0.0),
        ),
        quad([[o, o, o], [1.0, o, o], [1.0, o, w], [o, o, w]], turned),
        quad(
            [[o, w, o], [1.0, w, o], [1.0, o, o], [o, o, o]],
            flat(0.0, 20.0),
        ),
        quad(
            [[o, w, w], [1.0, w, w], [1.0, w, o], [o, w, o]],
            flat(0.0, 40.0),
        ),
    ]
    .concat()
}

fn map() -> MeshMap {
    MeshMap::new(&barrel(), N, N, 2).unwrap()
}

/// A band a quarter of a unit wide in the middle, put on the top.
fn stripe(around: Around) -> Stripe {
    Stripe {
        around,
        along: [1.0, 0.0, 0.0],
        facing: [0.0, 0.0, 1.0],
        bands: vec![0.5],
        wide: 0.25,
        edge: 0.0,
        colour: RED,
        wear: 0.0,
        skips: Vec::new(),
    }
}

fn cover(b: &Banded, x: u32, y: u32) -> f32 {
    let found = b.pixels.iter().find(|p| (p.0, p.1) == (x, y));
    found.map_or(0.0, |p| p.2)
}

#[test]
fn a_ring_is_as_wide_on_every_piece_however_that_lies() {
    let b = map().stripe(&stripe(Around::Round), &[]).unwrap();
    assert_eq!(b.faces, (0..8).collect::<Vec<_>>());
    // 32 pixels to the unit: 8 of them, from 12 to 20.
    for y in [0, 8, 15, 20, 30, 40, 55] {
        let row: Vec<u32> = (0..32).filter(|x| cover(&b, *x, y) > 0.99).collect();
        assert_eq!(row, (12..20).collect::<Vec<_>>(), "row {y}");
    }
    // On the side the way along it goes up the picture.
    let column: Vec<u32> = (0..32).filter(|y| cover(&b, 48, *y) > 0.99).collect();
    assert_eq!(column, (12..20).collect::<Vec<_>>());
    // The game reads a little past a piece's edge.
    assert_eq!(cover(&b, 14, 17), 1.0);
    assert_eq!(cover(&b, 14, 18), 1.0, "from the piece under it");
}

#[test]
fn a_flat_one_is_on_its_side_only_and_one_straight_through_on_the_far_one_too() {
    let flat = map().stripe(&stripe(Around::Flat), &[]).unwrap();
    assert_eq!(flat.faces, [0, 1]);
    for (around, leave) in [
        (Around::Flat, vec![]),
        (Around::Through, vec![true]),
        (Around::Round, vec![false, true]),
    ] {
        let s = Stripe {
            bands: vec![0.1, 0.9],
            ..stripe(around)
        };
        let drawn = map().stripe(&s, &leave).unwrap().faces;
        assert_eq!(map().stripe_faces(&s, &leave).unwrap(), drawn);
    }
    let through = map().stripe(&stripe(Around::Through), &[]).unwrap();
    assert_eq!(through.faces, [0, 1, 4, 5]);
    assert_eq!(
        (cover(&through, 14, 30), cover(&through, 14, 50)),
        (1.0, 0.0)
    );
    let left = map().stripe(&stripe(Around::Round), &[true, true]).unwrap();
    assert_eq!(left.faces, (2..8).collect::<Vec<_>>());
    assert_eq!(cover(&left, 14, 8), 0.0);
}

#[test]
fn a_way_along_the_model_goes_its_own_way_on_each_piece() {
    let map = map();
    let along = [2.0, 0.0, 0.0];
    let near = |a: Option<[f32; 2]>, b: [f32; 2]| {
        let a = a.unwrap();
        assert!(
            (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5,
            "{a:?}"
        );
    };
    near(map.way_on(0, along), [1.0 / 32.0, 0.0]);
    near(map.way_on(2, along), [0.0, -1.0 / 32.0]);
    assert_eq!(map.way_on(99, along), None);
    assert_eq!(map.way_on(0, [0.0; 3]), None);
}

#[test]
fn bands_have_soft_edges_and_part_covered_pixels() {
    let mut s = stripe(Around::Flat);
    s.edge = 1.0;
    let b = map().stripe(&s, &[]).unwrap();
    let row: Vec<f32> = (12..20).map(|x| cover(&b, x, 8)).collect();
    assert!(row[..4].windows(2).all(|w| w[0] < w[1]), "{row:?}");
    assert!((row[0] - row[7]).abs() < 1e-4);

    s = Stripe {
        wide: 0.25 + 1.0 / 32.0,
        bands: vec![0.5, 0.9],
        ..stripe(Around::Flat)
    };
    let b = map().stripe(&s, &[]).unwrap();
    assert!((cover(&b, 11, 8) - 0.5).abs() < 1e-3, "half a pixel of it");
    assert_eq!(cover(&b, 28, 8), 1.0, "the second band");
    assert_eq!(cover(&b, 22, 8), 0.0);
}

/// A tenth of a pixel wide it has a tenth of a pixel, on one or on the two it
/// is between.
#[test]
fn a_band_thinner_than_a_pixel_is_faint_wherever_it_lies() {
    let on = |place: f32, edge: f32| {
        let s = Stripe {
            wide: 0.1 / 32.0,
            bands: vec![place / 32.0],
            edge,
            ..stripe(Around::Flat)
        };
        let b = map().stripe(&s, &[]).unwrap();
        [14, 15, 16, 17].map(|x| (cover(&b, x, 8) * 1000.0).round())
    };
    assert_eq!(on(16.5, 0.0), [0.0, 0.0, 100.0, 0.0], "in the middle of one");
    assert_eq!(on(16.0, 0.0), [0.0, 50.0, 50.0, 0.0], "where two meet");
    assert_eq!(on(16.5, 1.0), [0.0, 0.0, 50.0, 0.0], "half of it is its soft edges");
}

#[test]
fn its_lines_are_the_same_on_both_and_end_with_the_piece() {
    let map = map();
    let s = stripe(Around::Flat);
    let faces = map.stripe(&s, &[]).unwrap().faces;
    // The two triangles of the top meet from its first corner to its third.
    let alone = |n: u32, k: usize| if n == 0 { k != 2 } else { k != 0 };
    let lines = map.stripe_lines(&s, &faces, alone).unwrap();
    for l in &lines {
        for (p, at) in l.on_picture.iter().zip(l.on_model) {
            assert!((p[0] - at[0] * 32.0).abs() < 1e-3 && (p[1] - at[1] * 32.0).abs() < 1e-3);
            assert!((0.375 - 1e-4..=0.625 + 1e-4).contains(&at[0]), "{l:?}");
        }
    }
    let long: f32 = lines
        .iter()
        .map(|l| {
            let [a, b] = l.on_picture;
            (b[0] - a[0]).hypot(b[1] - a[1])
        })
        .sum();
    // Two cuts across 16 pixels and two ends of 8.
    assert!((long - 48.0).abs() < 1e-2, "{long}");
}

#[test]
fn a_layer_is_a_stripe_until_it_is_painted_on() {
    let map = map();
    let mut d = Document::open("skin", Canvas::new(N, N, GREY).unwrap());
    let (id, faces) = d
        .add_stripe("Stripe", &stripe(Around::Round), &map, &[], Place::Top)
        .unwrap();
    assert_eq!(faces.len(), 8);
    let at = |d: &Document, x, y| d.node(id).unwrap().canvas().unwrap().pixel(x, y);
    assert_eq!((at(&d, 14, 8), at(&d, 2, 8)), (RED, [0; 4]));

    let steps = d.undo_len();
    let moved = Stripe {
        bands: vec![0.125],
        ..stripe(Around::Round)
    };
    d.set_stripe(id, &moved, &map, &[]).unwrap();
    assert_eq!((at(&d, 14, 8), at(&d, 2, 8)), ([0; 4], RED));
    d.set_stripe(id, &moved, &map, &[]).unwrap();
    assert_eq!(d.undo_len(), steps + 1, "the same again is no step");
    d.undo().unwrap();
    assert_eq!(d.node(id).unwrap().stripe, Some(stripe(Around::Round)));
    d.redo().unwrap();

    d.resize(N * 2, N * 2).unwrap();
    assert_eq!(
        d.node(id).unwrap().stripe,
        Some(moved.clone()),
        "it is as wide on the model"
    );
    assert!(
        d.set_stripe(id, &moved, &map, &[]).is_err(),
        "that is laid on the smaller one"
    );
    d.undo().unwrap();

    let brush = PaintBrush {
        size: 4.0,
        ..PaintBrush::default()
    };
    let paint = Paint {
        layer: id,
        target: Target::default(),
        ink: Ink::default(),
        brush,
    };
    assert!(d.stroke(&paint, &[Sample::new(50.0, 50.0, 1.0)]).unwrap() > 0);
    assert_eq!(d.node(id).unwrap().stripe, None);
    assert!(d.set_stripe(id, &moved, &map, &[]).is_err());
}

#[test]
fn the_old_wear_shows_through_the_colour() {
    let map = map();
    let mut rgba: Vec<u8> = GREY.repeat((N * N) as usize);
    // A scratch and a dark spot across the band.
    for (x, v) in [(14usize, 240u8), (17, 20)] {
        let i = (8 * N as usize + x) * 4;
        rgba[i..i + 3].fill(v);
    }
    let mut d = Document::open("skin", Canvas::from_rgba(N, N, &rgba).unwrap());
    let worn = Stripe {
        colour: [100, 50, 20, 255],
        wear: 1.0,
        ..stripe(Around::Flat)
    };
    let (id, _) = d
        .add_stripe("Stripe", &worn, &map, &[], Place::Top)
        .unwrap();
    let red = |d: &Document, x| d.node(id).unwrap().canvas().unwrap().pixel(x, 8)[0];
    let far = d.node(id).unwrap().canvas().unwrap().pixel(15, 0)[0];
    assert!((98..=102).contains(&far), "{far}");
    assert!(red(&d, 14) > 140 && red(&d, 17) < 60);
    d.set_stripe(id, &Stripe { wear: 0.0, ..worn }, &map, &[])
        .unwrap();
    assert_eq!((red(&d, 14), red(&d, 17)), (100, 100));
}

#[test]
fn one_that_cannot_be_is_refused() {
    let map = map();
    let good = stripe(Around::Round);
    for bad in [
        Stripe {
            along: [0.0; 3],
            ..good.clone()
        },
        Stripe {
            facing: [f32::NAN, 0.0, 0.0],
            ..good.clone()
        },
        Stripe {
            bands: Vec::new(),
            ..good.clone()
        },
        Stripe {
            wide: 0.0,
            ..good.clone()
        },
        Stripe {
            edge: 1.5,
            ..good.clone()
        },
    ] {
        assert!(map.stripe(&bad, &[]).is_err(), "{bad:?}");
    }
    assert_eq!(good.nearest(0.6).unwrap().0, 0);
    assert!((good.place_of([0.25, 9.0, 9.0]) - 0.25).abs() < 1e-6);
}
