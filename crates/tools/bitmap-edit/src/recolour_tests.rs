use super::*;

const SOME: [[f32; 3]; 5] = [
    [0.0; 3],
    [1.0; 3],
    [0.8, 0.3, 0.1],
    [0.1, 0.45, 0.4],
    [0.5, 0.5, 0.5],
];

fn near(a: [f32; 3], b: [f32; 3], within: f32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= within)
}

fn night() -> Ramp {
    Ramp {
        stops: vec![
            (0.0, [0.0, 0.02, 0.05]),
            (0.5, [0.1, 0.3, 0.4]),
            (1.0, [0.8, 0.95, 1.0]),
        ],
        how_far: 1.0,
    }
}

#[test]
fn a_recipe_of_nothing_leaves_every_byte() {
    let all: Vec<u8> = (0..=255u8).flat_map(|v| [v, 255 - v, v / 2, v]).collect();
    let mut to = all.clone();
    let nothing = Recolour {
        tint: Some(Tint {
            colour: [1.0, 0.0, 0.0],
            how_far: 0.0,
            keep_brightness: true,
        }),
        ..Recolour::default()
    };
    for how in [
        Recolour::default(),
        nothing,
        Recolour {
            hue: 360.0,
            ..Recolour::default()
        },
    ] {
        assert!(how.is_nothing());
        how.picture(&mut to);
        assert_eq!(to, all);
    }
}

#[test]
fn a_colour_goes_round_the_wheel_and_a_grey_stays_grey() {
    let turn = Recolour {
        hue: 120.0,
        ..Recolour::default()
    };
    assert!(near(turn.of([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0], 1e-5));
    let back = Recolour {
        hue: -120.0,
        ..Recolour::default()
    };
    for c in SOME {
        assert!(near(back.of(turn.of(c)), c, 1e-5), "{c:?}");
    }
    let rich = Recolour {
        hue: 90.0,
        richness: 1.0,
        ..Recolour::default()
    };
    assert!(near(rich.of([0.5; 3]), [0.5; 3], 1e-5));
}

#[test]
fn richness_goes_to_grey_and_lifts_a_weak_colour_a_little() {
    let of = |richness: f32, c| {
        Recolour {
            richness,
            ..Recolour::default()
        }
        .of(c)
    };
    let [r, g, b] = of(-1.0, [0.8, 0.3, 0.1]);
    assert!((r - g).abs() < 1e-5 && (g - b).abs() < 1e-5);
    let weak = hsv(of(1.0, [0.5, 0.49, 0.49]))[1];
    assert!(weak > 0.05 && weak < 0.1, "{weak}");
    assert!(hsv(of(0.5, [0.8, 0.3, 0.1]))[1] > hsv([0.8, 0.3, 0.1])[1]);
}

#[test]
fn light_keeps_black_black_and_white_white_as_it_lifts() {
    let of = |light: f32, c| {
        Recolour {
            light,
            ..Recolour::default()
        }
        .of(c)
    };
    assert_eq!(of(1.0, [0.0; 3]), [0.0; 3]);
    assert!(near(of(1.0, [1.0; 3]), [1.0; 3], 1e-5));
    assert!(near(of(-1.0, [0.8, 0.4, 0.4]), [0.2, 0.1, 0.1], 1e-5));
    let steps: Vec<f32> = (0..=10).map(|i| of(0.6, [i as f32 / 10.0; 3])[0]).collect();
    assert!(
        steps.windows(2).all(|w| w[1] > w[0]),
        "nothing runs together: {steps:?}"
    );
}

#[test]
fn contrast_leaves_the_middle_and_goes_to_one_grey() {
    let of = |contrast: f32, c| {
        Recolour {
            contrast,
            ..Recolour::default()
        }
        .of(c)
    };
    assert!(near(of(-1.0, [0.8, 0.3, 0.1]), [0.5; 3], 1e-5));
    assert!(near(of(0.5, [0.5; 3]), [0.5; 3], 1e-5));
    let more = of(0.2, [0.6, 0.5, 0.4]);
    assert!(near(more, [0.66, 0.5, 0.34], 1e-5), "{more:?}");
    assert_eq!(of(1.0, [0.9, 0.1, 0.5]), [1.0, 0.0, 0.5]);
    let past = Recolour {
        contrast: 2.0,
        ..Recolour::default()
    };
    assert!(past.check().unwrap_err().contains("the contrast is 2"));
}

#[test]
fn a_tint_that_keeps_the_brightness_does() {
    let how = |keep_brightness| Recolour {
        tint: Some(Tint {
            colour: [0.1, 0.4, 0.5],
            how_far: 1.0,
            keep_brightness,
        }),
        ..Recolour::default()
    };
    for c in SOME {
        let to = how(true).of(c);
        assert!((luminance(to) - luminance(c)).abs() < 2e-3, "{c:?} {to:?}");
    }
    assert!(
        near(how(false).of([1.0; 3]), [0.1, 0.4, 0.5], 1e-5),
        "white glass is the colour"
    );
}

#[test]
fn a_gradient_lays_its_colours_from_dark_to_light() {
    let how = Recolour {
        gradient: Some(night()),
        ..Recolour::default()
    };
    assert!(near(how.of([0.0; 3]), [0.0, 0.02, 0.05], 1e-5));
    assert!(near(how.of([1.0; 3]), [0.8, 0.95, 1.0], 1e-4));
    assert!(near(how.of([0.5; 3]), [0.1, 0.3, 0.4], 1e-3));
    let half = Recolour {
        gradient: Some(Ramp {
            how_far: 0.5,
            ..night()
        }),
        ..Recolour::default()
    };
    assert!(near(half.of([1.0; 3]), [0.9, 0.975, 1.0], 1e-4));
}

#[test]
fn a_picture_keeps_how_see_through_it_is() {
    let how = Recolour {
        hue: 200.0,
        light: -0.4,
        gradient: Some(Ramp {
            how_far: 0.3,
            ..night()
        }),
        ..Recolour::default()
    };
    let was: Vec<u8> = (0..4096u32)
        .flat_map(|i| (i.wrapping_mul(0x9e37_79b1)).to_le_bytes())
        .collect();
    let mut to = was.clone();
    how.picture(&mut to);
    for (a, b) in was.chunks_exact(4).zip(to.chunks_exact(4)) {
        assert_eq!(a[3], b[3]);
        assert_eq!(how.bytes([a[0], a[1], a[2]]), b[..3]);
    }
    assert_ne!(was, to);
}

#[test]
fn a_recipe_reads_back_and_says_what_is_wrong_with_it() {
    let how = Recolour {
        light: -0.25,
        gradient: Some(night()),
        ..Recolour::default()
    };
    let text = serde_json::to_string(&how).unwrap();
    assert!(!text.contains("hue") && !text.contains("tint"), "{text}");
    assert_eq!(serde_json::from_str::<Recolour>(&text).unwrap(), how);
    assert_eq!(how.check(), Ok(()));
    let mut back = night();
    back.stops.reverse();
    for (how, says) in [
        (
            Recolour {
                light: 2.0,
                ..Recolour::default()
            },
            "the light is 2",
        ),
        (
            Recolour {
                hue: f32::NAN,
                ..Recolour::default()
            },
            "the hue",
        ),
        (
            Recolour {
                gradient: Some(Ramp {
                    stops: Vec::new(),
                    how_far: 1.0,
                }),
                ..Recolour::default()
            },
            "0 colours",
        ),
        (
            Recolour {
                gradient: Some(back),
                ..Recolour::default()
            },
            "darkest",
        ),
    ] {
        assert!(how.check().unwrap_err().contains(says));
    }
}

#[test]
fn the_mean_is_of_what_is_seen() {
    assert_eq!(
        mean_colour(&[255, 0, 0, 255, 0, 255, 0, 0]),
        Some([255, 0, 0])
    );
    assert_eq!(mean_colour(&[1, 2, 3, 0]), None);
}
