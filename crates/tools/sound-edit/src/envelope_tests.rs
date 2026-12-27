use super::*;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn every_shape_climbs_from_silence_to_full() {
    for shape in Shape::ALL {
        assert!(
            close(shape.at(0.0), 0.0) && close(shape.at(1.0), 1.0),
            "{shape:?}"
        );
        let steps: Vec<f64> = (0..=100).map(|i| shape.at(f64::from(i) / 100.0)).collect();
        assert!(steps.windows(2).all(|w| w[0] < w[1]), "{shape:?}");
    }
    assert!(Shape::Slow.at(0.5) < 0.5 && Shape::Fast.at(0.5) > 0.5);
}

#[test]
fn the_two_sides_of_a_crossfade_add_up() {
    let n = 100;
    for shape in Shape::ALL {
        let (up, down) = (Fade::new(n, shape), Fade::new(n, shape.partner()));
        for i in 0..n {
            let (a, b) = (up.gain(i, n), down.gain(n - 1 - i, n));
            let sum = if shape == Shape::EqualPower {
                a * a + b * b
            } else {
                a + b
            };
            assert!(close(sum, 1.0), "{shape:?} at {i}: {sum}");
        }
    }
}

#[test]
fn a_fade_longer_than_its_clip_covers_the_clip() {
    let f = Fade::new(1000, Shape::Linear);
    assert!(close(f.gain(0, 10), 0.05) && close(f.gain(9, 10), 0.95));
    assert_eq!(f.gain(10, 10), 1.0);
}

#[test]
fn a_dragged_point_stops_short_of_its_neighbours() {
    let mut e = Envelope::default();
    for (at, db) in [(100, 0.0), (200, -6.0), (300, -12.0), (400, 0.0)] {
        e.set(at, db);
    }
    let drag = |to: &[(usize, Point)]| {
        let mut e = e.clone();
        e.drag(to, 500).unwrap();
        e.check().unwrap();
        e.points().iter().map(|p| p.at).collect::<Vec<_>>()
    };
    let to = |at| Point { at, db: -3.0 };
    assert_eq!(drag(&[(1, to(250))]), [100, 250, 300, 400]);
    assert_eq!(drag(&[(1, to(350))]), [100, 299, 300, 400]);
    assert_eq!(drag(&[(1, to(50))]), [100, 101, 300, 400]);
    // Two that go together keep their order, whatever stops them.
    assert_eq!(drag(&[(1, to(450)), (2, to(550))]), [100, 398, 399, 400]);
    assert_eq!(drag(&[(3, to(900))]), [100, 200, 300, 500]);
    let mut loud = e.clone();
    loud.drag(&[(0, Point { at: 100, db: 999.0 })], 500)
        .unwrap();
    assert_eq!(loud.points()[0].db, MAX_GAIN_DB);
    assert!(e.clone().drag(&[(4, to(0))], 500).is_err());
    let mut fewer = e.clone();
    fewer.remove_all(&[0, 2]).unwrap();
    assert_eq!(
        fewer.points().iter().map(|p| p.at).collect::<Vec<_>>(),
        [200, 400]
    );
    assert!(fewer.remove_all(&[2]).is_err());
}

#[test]
fn a_volume_line_is_straight_in_decibels_and_level_outside() {
    let mut e = Envelope::default();
    assert_eq!(e.db_at(5), 0.0);
    e.set(200, -20.0);
    e.set(100, 0.0);
    assert_eq!(
        [
            e.db_at(0),
            e.db_at(100),
            e.db_at(150),
            e.db_at(200),
            e.db_at(900)
        ],
        [0.0, 0.0, -10.0, -20.0, -20.0]
    );
    // Setting a point again moves it, not adds one.
    e.set(200, -40.0);
    assert_eq!(e.points().len(), 2);
    e.shift(200, 300, -20.0).unwrap();
    assert_eq!(e.db_at(200), -10.0);
    assert!(e.remove(7).is_err());
}

#[test]
fn applying_a_line_in_blocks_gives_each_frame_its_own_level() {
    let mut e = Envelope::default();
    for (at, db) in [
        (10, 0.0),
        (20, -12.0),
        (30, -12.0),
        (40, SILENT_DB),
        (50, 6.0),
    ] {
        e.set(at, db);
    }
    let mut whole = vec![1.0; 70];
    e.apply(0, &mut whole);
    for (i, g) in whole.iter().enumerate() {
        assert!(close(*g, gain_of(e.db_at(i as u64))), "frame {i}");
    }
    assert_eq!(whole[40], 0.0);
    let mut blocks = vec![1.0; 70];
    for (i, b) in blocks.chunks_mut(7).enumerate() {
        e.apply(i as u64 * 7, b);
    }
    assert_eq!(blocks, whole);
}

#[test]
fn a_part_of_a_line_sounds_as_it_did() {
    let mut e = Envelope::default();
    e.set(0, 0.0);
    e.set(100, -50.0);
    let p = e.part(20, 60);
    for i in 0..40 {
        assert!(close(p.db_at(i), e.db_at(i + 20)), "frame {i}");
    }
    assert!(Envelope::default().part(3, 9).is_empty());
}

#[test]
fn a_line_follows_time_taken_out_and_put_in() {
    let mut e = Envelope::default();
    for at in [10, 50, 90] {
        e.set(at, -(at as f64));
    }
    e.close(40, 60);
    assert_eq!(
        e.points().iter().map(|p| p.at).collect::<Vec<_>>(),
        [10, 70]
    );
    e.open(70, 5);
    assert_eq!(
        e.points().iter().map(|p| p.at).collect::<Vec<_>>(),
        [10, 75]
    );
}

#[test]
fn a_line_that_cannot_be_played_is_refused() {
    let mut e = Envelope::default();
    e.set(0, f64::NAN);
    assert!(e.check().is_err());
    e.set(0, 99.0);
    assert!(e.check().is_err());
    e.set(0, f64::NEG_INFINITY);
    assert!(e.check().is_err());
    e.set(0, SILENT_DB);
    assert!(e.check().is_ok());
}
