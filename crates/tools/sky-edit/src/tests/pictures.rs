//! Panoramas.

use super::{bright, near, plain, same_way};
use crate::{Backdrop, Panorama, Picture, Stroke, angles, apart, smooth, way};

fn of(height: usize, colour: impl Fn(usize, usize) -> [f32; 3]) -> Panorama {
    let pixels = (0..height * height * 2).map(|i| colour(i % (height * 2), i / (height * 2))).collect();
    Panorama::new(height * 2, height, pixels).expect("a panorama")
}

#[test]
fn a_picture_looks_the_way_the_stage_reads_it() {
    let p = of(64, |c, r| [c as f32 / 128.0, r as f32 / 64.0, 0.0]);
    // The middle is north; west, at azimuth 90, is left of it.
    assert!(near(p.sample(way(0.0, 0.0)), [0.5, 0.5, 0.0], 0.01), "{:?}", p.sample(way(0.0, 0.0)));
    assert!(p.sample(way(90.0, 0.0))[0] < 0.3 && p.sample(way(0.0, 80.0))[1] < 0.1);
    for (c, r) in [(3, 9), (127, 40), (64, 63)] {
        assert!(near(p.sample(p.way(c, r)), p.pixels()[r * 128 + c], 0.02), "{c} {r}");
    }
    assert!(Panorama::new(64, 64, vec![[0.0; 3]; 4096]).is_err());
}

#[test]
fn bytes_come_back_as_they_were() {
    let bytes: Vec<u8> = (0..16 * 32 * 4).map(|i| if i % 4 == 3 { 255 } else { (i * 7 % 256) as u8 }).collect();
    assert_eq!(Panorama::from_rgba8(32, 16, &bytes).expect("a panorama").to_rgba8(), bytes);
}

#[test]
fn a_mended_seam_meets_and_the_rest_stays() {
    // Brighter to the right, so the two sides differ by 0.4.
    let mut p = of(64, |c, r| [0.2 + 0.4 * c as f32 / 127.0 + 0.02 * (r % 2) as f32, 0.3, 0.3]);
    let was = p.clone();
    let undo = p.mend_seam(30.0).expect("mended");
    for r in 0..64 {
        let line = &p.pixels()[r * 128..][..128];
        assert!((line[0][0] - line[127][0]).abs() < 1e-3, "row {r}");
        // No step in the way there either.
        assert!((0..127).all(|c| (line[c][0] - line[c + 1][0]).abs() < 0.06), "row {r}");
        assert_eq!(line[64], was.pixels()[r * 128 + 64]);
    }
    let redo = p.put(&undo).expect("undo");
    assert_eq!(p, was);
    p.put(&redo).expect("redo");
    assert_ne!(p, was);
}

#[test]
fn a_mended_pole_is_one_colour() {
    let mut p = of(64, |c, _| [(c % 5) as f32 / 5.0, 0.5, 0.5]);
    let was = p.clone();
    p.mend_poles(20.0).expect("mended");
    for row in [0, 63] {
        let line = &p.pixels()[row * 128..][..128];
        assert!(line.iter().all(|c| near(*c, line[0], 1e-4)), "row {row}");
    }
    assert_eq!(p.pixels()[32 * 128..][..128], was.pixels()[32 * 128..][..128]);
}

#[test]
fn a_brush_is_as_wide_at_a_pole_and_over_the_seam() {
    for at in [way(0.0, 0.0), way(179.5, 10.0), way(40.0, 88.0), way(-120.0, -75.0)] {
        let mut p = of(180, |_, _| [0.0; 3]);
        let stroke = Stroke { path: vec![at], size: 20.0, soft: 0.0, colour: [1.0; 3], strength: 1.0 };
        let undo = p.paint(&stroke).expect("painted");
        for row in 0..180 {
            for column in 0..360 {
                let off = apart(p.way(column, row), at);
                let c = p.pixels()[row * 360 + column][0];
                assert!((off > 8.9 || c > 0.99) && (off < 11.1 || c == 0.0), "{off} degrees off {:?}: {c}", angles(at));
            }
        }
        p.put(&undo).expect("undo");
        assert_eq!(p, of(180, |_, _| [0.0; 3]));
    }
}

#[test]
fn a_stroke_is_even_where_it_crosses_itself() {
    let mut p = of(90, |_, _| [0.0; 3]);
    let path = vec![way(170.0, 0.0), way(-170.0, 20.0), way(-170.0, 0.0), way(170.0, 20.0)];
    p.paint(&Stroke { path, size: 8.0, soft: 0.2, colour: [1.0; 3], strength: 0.5 }).expect("painted");
    let most = p.pixels().iter().map(|c| c[0]).fold(0.0, f32::max);
    assert!((most - 0.5).abs() < 1e-4, "{most}");
    assert!((p.sample(way(180.0, 10.0))[0] - 0.5).abs() < 0.01);
}

#[test]
fn the_sun_of_a_picture_is_found_and_a_dull_sky_has_none() {
    let at = way(130.0, 35.0);
    let dull = of(180, |_, r| [0.2, 0.25, 0.3 + 0.1 * r as f32 / 180.0]);
    assert_eq!(dull.sun(), None);
    let mut p = dull;
    p.paint(&Stroke { path: vec![at], size: 6.0, soft: 0.0, colour: [4.0, 3.6, 3.0], strength: 1.0 }).expect("painted");
    let sun = p.sun().expect("a sun");
    same_way(sun.way, at, 0.5);
    assert!((sun.size - 6.0).abs() < 1.3, "{}", sun.size);
    assert!(near(sun.colour, [1.0, 0.9, 0.75], 0.02), "{:?}", sun.colour);
}

#[test]
fn a_picture_is_the_sky_turned_and_lit() {
    let mut sky = plain([0.0; 3]);
    sky.backdrop = Backdrop::Picture(Picture { turn: 90.0.into(), strength: 2.0.into(), ..Picture::new("mine") });
    sky.sun.size = 0.0.into();
    assert!(sky.at(12.0, 0.0, None).is_err(), "its picture is not there");
    // A bright patch to the north, turned to the west.
    let p = of(90, |c, r| [0.1 + 0.3 * smooth(1.0 - (c as f32 - 89.5).hypot(r as f32 - 44.5) / 12.0), 0.1, 0.1]);
    let now = sky.at(12.0, 0.0, Some(&p)).expect("a sky");
    assert!(now.colour(way(90.0, 2.0))[0] > 0.6 && now.colour(way(0.0, 2.0))[0] < 0.25);
}

#[test]
fn layers_drawn_to_a_picture_look_the_same() {
    let sky = crate::presets::named("golden evening").expect("a preset");
    let now = sky.at(17.55, 0.0, None).expect("a sky");
    let p = now.panorama(128, false).expect("drawn");
    assert_eq!((p.width(), p.height()), (256, 128));
    for (c, r) in [(10, 20), (200, 50), (130, 90)] {
        assert_eq!(p.pixels()[r * 256 + c], now.colour_without_sun(p.way(c, r)));
    }
    let sky = crate::presets::named("space").expect("a preset");
    let now = sky.at(12.0, 0.0, None).expect("a sky");
    assert!(bright(now.colour(now.sun)) > 10.0 && bright(now.colour_without_sun(now.sun)) < 1.0);
}
