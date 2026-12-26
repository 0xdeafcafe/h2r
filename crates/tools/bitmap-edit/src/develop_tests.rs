use super::*;

const CLEAR: [u8; 4] = [0, 0, 0, 0];

/// A picture of `w` by `h` whose pixels are `f` of their place.
fn photo(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Photo {
    let rgba: Vec<u8> = (0..w * h).flat_map(|i| f(i % w, i / w)).collect();
    Photo::from_rgba(w, h, &rgba).unwrap()
}

fn grey(v: u8) -> [u8; 4] {
    [v, v, v, 255]
}

/// One pixel of a colour, developed.
fn one(c: [u8; 4], d: &Develop) -> [u8; 4] {
    photo(1, 1, |_, _| c).develop(d).unwrap().pixel(0, 0)
}

fn byte(linear: f32) -> u8 {
    (encode(linear) * 255.0 + 0.5) as u8
}

#[test]
fn new_settings_leave_every_byte_as_it_was() {
    let p = photo(256, 4, |x, y| [x as u8, 255 - x as u8, 90, (y * 80) as u8]);
    let out = p.develop(&Develop::default()).unwrap();
    let want: Vec<u8> = (0..1024u32)
        .flat_map(|i| {
            [
                (i % 256) as u8,
                255 - (i % 256) as u8,
                90,
                (i / 256 * 80) as u8,
            ]
        })
        .collect();
    assert_eq!(out.to_rgba(), want);
}

#[test]
fn the_source_is_the_same_whatever_is_done() {
    let p = photo(16, 16, |x, y| [x as u8 * 16, y as u8 * 16, 40, 255]);
    let source = p.clone();
    let d = Develop {
        exposure: 2.0,
        contrast: 1.0,
        straighten: 5.0,
        ..Develop::default()
    };
    let first = p.develop(&d).unwrap();
    assert_eq!(p, source);
    assert_eq!(p.develop(&d).unwrap(), first, "the same each time");
}

#[test]
fn a_stop_is_twice_the_light() {
    let p = Photo::from_linear(1, 1, vec![[0.1, 0.2, 0.05, 1.0]]).unwrap();
    let d = Develop {
        exposure: 1.0,
        ..Develop::default()
    };
    let got = p.develop(&d).unwrap().pixel(0, 0);
    assert_eq!(got, [byte(0.2), byte(0.4), byte(0.1), 255]);
}

#[test]
fn highlights_bring_back_what_is_over_white() {
    let p = Photo::from_linear(2, 1, vec![[1.2, 1.2, 1.2, 1.0], [3.0, 3.0, 3.0, 1.0]]).unwrap();
    let plain = p.develop(&Develop::default()).unwrap();
    assert_eq!(
        (plain.pixel(0, 0), plain.pixel(1, 0)),
        (grey(255), grey(255))
    );
    let d = Develop {
        highlights: -1.0,
        ..Develop::default()
    };
    let out = p.develop(&d).unwrap();
    let (low, high) = (out.pixel(0, 0)[0], out.pixel(1, 0)[0]);
    assert!(low < high && high < 255, "{low}, {high}");
}

#[test]
fn no_tone_setting_turns_two_brightnesses_round() {
    let ends = [-1.0, 0.0, 1.0];
    for n in 0..3usize.pow(5) {
        let at = |k: u32| ends[n / 3usize.pow(k) % 3];
        let d = Develop {
            contrast: at(0),
            highlights: at(1),
            shadows: at(2),
            whites: at(3),
            blacks: at(4),
            ..Develop::default()
        };
        let look = Look::new(&d);
        let mut last = 0.0;
        for i in 0..=400 {
            let v = look.level(i as f32 / 200.0);
            assert!(v >= last - 1e-5, "{d:?} at {i}: {v} after {last}");
            last = v;
        }
    }
}

#[test]
fn each_tone_setting_moves_its_own_end() {
    let moved = |d: Develop, e: f32| Look::new(&d).level(e) - e;
    let base = Develop::default;
    let shadows = || Develop {
        shadows: 1.0,
        ..base()
    };
    assert!(moved(shadows(), 0.2) > 0.15 && moved(shadows(), 0.8) < 0.02);
    let highlights = || Develop {
        highlights: -1.0,
        ..base()
    };
    assert!(moved(highlights(), 0.9) < -0.1 && moved(highlights(), 0.2) == 0.0);
    let whites = || Develop {
        whites: 1.0,
        ..base()
    };
    assert!(moved(whites(), 1.0) > 0.2 && moved(whites(), 0.1) < 0.001);
    let blacks = || Develop {
        blacks: -1.0,
        ..base()
    };
    assert_eq!(moved(blacks(), 0.05), -0.05, "down to black");
    assert!(moved(blacks(), 0.9).abs() < 0.001);
    let contrast = || Develop {
        contrast: 1.0,
        ..base()
    };
    assert!(moved(contrast(), 0.25) < -0.05 && moved(contrast(), 0.75) > 0.05);
}

#[test]
fn temperature_and_tint_change_the_colour_and_not_the_brightness() {
    let warm = Develop {
        temperature: 1.0,
        ..Develop::default()
    };
    let [r, g, b, _] = one(grey(120), &warm);
    assert!(r > g && g > b, "{r} {g} {b}");
    let magenta = Develop {
        tint: 1.0,
        ..Develop::default()
    };
    let [r, g, b, _] = one(grey(120), &magenta);
    assert!(r > g && b > g, "{r} {g} {b}");
    for d in [warm, magenta] {
        assert!((light(Look::new(&d).gain) - 1.0).abs() < 1e-5);
    }
}

#[test]
fn curves_go_through_their_points() {
    let d = Develop {
        curves: Curves {
            master: Curve(vec![[0.0, 1.0], [1.0, 0.0]]),
            red: Curve(vec![[0.0, 0.0], [1.0, 0.0]]),
            ..Curves::default()
        },
        ..Develop::default()
    };
    assert_eq!(one([200, 0, 255, 255], &d), [255, 255, 0, 255]);
}

#[test]
fn the_mixer_moves_one_hue_and_leaves_the_rest() {
    let mut d = Develop::default();
    d.mixer[0].saturation = -1.0;
    let [r, g, b, _] = one([255, 0, 0, 255], &d);
    assert!(r == g && g == b, "{r} {g} {b}");
    assert_eq!(one([0, 0, 255, 255], &d), [0, 0, 255, 255]);
    assert_eq!(one(grey(77), &d), grey(77));
    let mut d = Develop::default();
    d.mixer[0].hue = 1.0;
    let [r, g, b, _] = one([255, 0, 0, 255], &d);
    assert!(r == 255 && g.abs_diff(128) <= 1 && b == 0, "{r} {g} {b}");
}

#[test]
fn vibrance_is_for_the_dull_colours() {
    let d = Develop {
        vibrance: 0.5,
        ..Develop::default()
    };
    let spread = |c| {
        let [r, g, _, _] = one(c, &d);
        i32::from(r) - i32::from(g)
    };
    assert!(spread([140, 120, 120, 255]) >= 26);
    assert!(spread([240, 40, 40, 255]) <= 210);
    let none = Develop {
        saturation: -1.0,
        ..Develop::default()
    };
    let [r, g, b, _] = one([240, 40, 90, 255], &none);
    assert!(r == g && g == b);
}

#[test]
fn a_split_tone_colours_the_two_ends_apart() {
    let d = Develop {
        split_tone: SplitTone {
            shadow_hue: 240.0,
            shadow_amount: 1.0,
            highlight_hue: 30.0,
            highlight_amount: 1.0,
            balance: 0.0,
        },
        ..Develop::default()
    };
    let [r, _, b, _] = one(grey(50), &d);
    assert!(b > r, "the shadows are blue: {r} {b}");
    let [r, _, b, _] = one(grey(210), &d);
    assert!(r > b, "the highlights are orange: {r} {b}");
    assert_eq!((one(grey(0), &d), one(grey(255), &d)), (grey(0), grey(255)));
}

#[test]
fn sharpening_finds_edges_and_masking_leaves_the_rest() {
    let edge = photo(16, 4, |x, _| grey(if x < 8 { 100 } else { 150 }));
    let sharp = |amount, masking| Develop {
        sharpen: Sharpen {
            amount,
            radius: 1.0,
            masking,
        },
        ..Develop::default()
    };
    let out = edge.develop(&sharp(1.0, 0.0)).unwrap();
    assert!(out.pixel(7, 2)[0] < 95 && out.pixel(8, 2)[0] > 155);
    assert_eq!((out.pixel(1, 2), out.pixel(14, 2)), (grey(100), grey(150)));
    let noise = photo(16, 4, |x, y| grey(100 + ((x + y) % 2) as u8 * 2));
    let source = noise.before(&Develop::default()).unwrap();
    assert_ne!(noise.develop(&sharp(3.0, 0.0)).unwrap(), source);
    assert_eq!(noise.develop(&sharp(3.0, 1.0)).unwrap(), source);
}

#[test]
fn a_vignette_is_in_the_corners() {
    let white = photo(101, 101, |_, _| grey(255));
    let with = |amount| Develop {
        vignette: Vignette {
            amount,
            ..Vignette::default()
        },
        ..Develop::default()
    };
    let out = white.develop(&with(-1.0)).unwrap();
    assert_eq!(out.pixel(50, 50), grey(255));
    assert!(out.pixel(0, 0)[0].abs_diff(byte(0.25)) <= 1, "two stops");
    let dim = photo(101, 101, |_, _| grey(100));
    let out = dim.develop(&with(0.5)).unwrap();
    assert!(out.pixel(0, 0)[0] > 110 && out.pixel(50, 50)[0] == 100);
}

#[test]
fn grain_is_the_same_each_time_and_not_in_black_or_white() {
    let with = |seed| Develop {
        grain: Grain {
            amount: 0.5,
            size: 1.5,
            seed,
        },
        ..Develop::default()
    };
    let mid = photo(64, 64, |_, _| grey(128));
    let a = mid.develop(&with(1)).unwrap();
    assert_eq!(a, mid.develop(&with(1)).unwrap());
    assert_ne!(a, mid.develop(&with(2)).unwrap());
    let sum: u32 = a.to_rgba().chunks(4).map(|p| u32::from(p[0])).sum();
    let mean = sum / (64 * 64);
    assert!(mean.abs_diff(128) <= 3, "{mean}");
    for v in [0, 255] {
        let flat = photo(8, 8, |_, _| grey(v));
        let out = flat.develop(&with(1)).unwrap();
        assert_eq!(out.to_rgba(), grey(v).repeat(64));
    }
}

#[test]
fn a_crop_keeps_whole_pixels() {
    let p = photo(10, 10, |x, y| [x as u8, y as u8, 7, 255]);
    let d = Develop {
        crop: Some(Crop([0.2, 0.3, 0.5, 0.4])),
        ..Develop::default()
    };
    let out = p.develop(&d).unwrap();
    assert_eq!((out.width(), out.height()), (5, 4));
    assert_eq!(p.size_with(&d).unwrap(), (5, 4));
    assert_eq!(out.pixel(0, 0), [2, 3, 7, 255]);
    assert_eq!(out.pixel(4, 3), [6, 6, 7, 255]);
}

#[test]
fn straightening_turns_clockwise_and_leaves_no_empty_corner() {
    let p = photo(40, 30, |_, _| [90, 120, 60, 255]);
    for straighten in [-45.0, -10.0, 0.5, 10.0, 33.0] {
        let d = Develop {
            straighten,
            ..Develop::default()
        };
        let out = p.develop(&d).unwrap();
        assert!(out.width() < 40 && out.height() < 30);
        for px in out.to_rgba().chunks(4) {
            assert_eq!(px, [90, 120, 60, 255], "at {straighten}");
        }
    }
    let line = photo(41, 41, |x, _| grey(if x == 20 { 255 } else { 0 }));
    let d = Develop {
        straighten: 20.0,
        crop: Some(Crop([0.0, 0.0, 1.0, 1.0])),
        ..Develop::default()
    };
    let out = line.develop(&d).unwrap();
    assert!(out.pixel(25, 5)[0] > 100, "its top goes to the right");
    assert!(out.pixel(20, 5)[0] < 30);
    assert_eq!(out.pixel(0, 0), CLEAR, "a crop that asks for the corner");
}

#[test]
fn a_paste_takes_the_parts_it_is_told() {
    let mut from = Develop {
        exposure: 1.0,
        temperature: 0.5,
        crop: Some(Crop([0.0, 0.0, 0.5, 0.5])),
        straighten: 3.0,
        vibrance: 0.2,
        ..Develop::default()
    };
    from.mixer[3].hue = 0.4;
    from.grain.amount = 0.1;
    let mut to = Develop {
        contrast: 0.7,
        ..Develop::default()
    };
    to.paste(&from, &[Part::Colour]);
    assert_eq!((to.vibrance, to.mixer[3].hue, to.exposure), (0.2, 0.4, 0.0));
    to.paste(&from, &Part::LOOK);
    assert_eq!(
        (to.exposure, to.contrast),
        (1.0, 0.0),
        "the whole of the light"
    );
    assert_eq!((to.crop, to.straighten), (None, 0.0));
    to.paste(&from, &Part::ALL);
    assert_eq!(to, from);

    let preset = Preset {
        name: "warm".to_owned(),
        parts: vec![Part::WhiteBalance],
        settings: from,
    };
    let mine = Develop {
        exposure: -1.0,
        ..Develop::default()
    };
    let on = preset.on(&mine);
    assert_eq!((on.temperature, on.exposure), (0.5, -1.0));
}

#[test]
fn before_and_after_lie_on_each_other() {
    let p = photo(10, 10, |x, y| [x as u8 * 20, y as u8 * 20, 30, 255]);
    let d = Develop {
        exposure: 1.0,
        crop: Some(Crop([0.1, 0.1, 0.8, 0.8])),
        ..Develop::default()
    };
    let (before, after) = (p.before(&d).unwrap(), p.develop(&d).unwrap());
    assert_eq!(before.pixel(0, 0), [20, 20, 30, 255]);
    let across = p.compare(&d, 0.5, false).unwrap();
    assert_eq!(across.pixel(3, 5), before.pixel(3, 5));
    assert_eq!(across.pixel(4, 5), after.pixel(4, 5));
    let down = p.compare(&d, 0.25, true).unwrap();
    assert_eq!(down.pixel(5, 1), before.pixel(5, 1));
    assert_eq!(down.pixel(5, 2), after.pixel(5, 2));
    assert_eq!(p.compare(&d, 0.0, false).unwrap(), after);
    assert_eq!(p.compare(&d, 1.0, false).unwrap(), before);
    assert!(p.compare(&d, 1.5, false).is_err());
}

#[test]
fn a_picture_being_developed_steps_back_and_takes_anothers_look() {
    let p = photo(4, 4, |x, _| grey(x as u8 * 60));
    let mut a = Developing::new(p.clone(), Develop::default()).unwrap();
    let mut b = Developing::new(p, Develop::default()).unwrap();
    let source = a.before().unwrap();
    let bright = Develop {
        exposure: 1.0,
        ..Develop::default()
    };
    assert!(a.set(bright.clone()).unwrap());
    assert!(!a.set(bright.clone()).unwrap(), "no change is no step");
    assert_ne!(a.after().unwrap(), source);
    assert_eq!(a.before().unwrap(), source);
    assert!(b.paste(a.settings(), &Part::LOOK).unwrap());
    assert_eq!(b.after().unwrap(), a.after().unwrap());
    assert!(a.undo() && !a.undo());
    assert_eq!(a.after().unwrap(), source);
    assert!(a.redo() && !a.redo());
    assert!(a.reset().unwrap());
    assert_eq!(a.after().unwrap(), source);
    assert!(a.undo());
    assert_eq!(a.settings(), &bright);
    let bad = Develop {
        exposure: 99.0,
        ..Develop::default()
    };
    assert!(a.set(bad).is_err());
    assert_eq!(a.settings(), &bright);
}

#[test]
fn a_batch_is_each_picture_in_order() {
    let photos = [photo(2, 2, |_, _| grey(10)), photo(3, 1, |_, _| grey(20))];
    let d = Develop::default();
    let out: Vec<Canvas> = develop_all(&photos, &d).map(Result::unwrap).collect();
    assert_eq!((out[0].width(), out[1].width()), (2, 3));
    assert_eq!(
        (out[0].pixel(0, 0), out[1].pixel(0, 0)),
        (grey(10), grey(20))
    );
}

#[test]
fn settings_are_json_values_and_refuse_what_is_out_of_range() {
    let d: Develop = serde_json::from_str(
        r#"{"exposure": 0.5, "crop": [0, 0, 0.5, 1], "vignette": {"amount": -0.3},
            "curves": {"master": [[0, 0], [0.5, 0.6], [1, 1]]}}"#,
    )
    .unwrap();
    d.validate().unwrap();
    assert_eq!((d.exposure, d.vignette.midpoint), (0.5, 0.5));
    let text = serde_json::to_string(&d).unwrap();
    assert_eq!(serde_json::from_str::<Develop>(&text).unwrap(), d);
    let base = Develop::default;
    for bad in [
        Develop {
            contrast: 1.5,
            ..base()
        },
        Develop {
            exposure: f32::NAN,
            ..base()
        },
        Develop {
            straighten: 90.0,
            ..base()
        },
        Develop {
            crop: Some(Crop([0.5, 0.0, 0.6, 1.0])),
            ..base()
        },
        Develop {
            crop: Some(Crop([0.0, 0.0, 0.0, 1.0])),
            ..base()
        },
    ] {
        assert!(bad.validate().is_err(), "{bad:?}");
    }
    assert!(Photo::from_linear(1, 1, vec![[f32::NAN; 4]]).is_err());
    assert!(Photo::from_linear(2, 1, vec![[0.0; 4]]).is_err());
}
