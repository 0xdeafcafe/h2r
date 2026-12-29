//! The picture document: how layers blend, how groups and adjustments act,
//! and what an undo step holds.

use bitmap_edit::carry::{Holds, Moved};
use bitmap_edit::{
    Adjustment, BlendMode, Canvas, Change, Content, Curve, Document, HISTORY_LIMIT, Level, Mask,
    NodeId, Place, Rect, StepKind, composite_pixel,
};

const RED: [u8; 4] = [255, 0, 0, 255];
const GREY: [u8; 4] = [128, 128, 128, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

fn solid(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> {
    c.repeat((w * h) as usize)
}

/// A 4 by 4 picture of one colour, its one layer and the picture.
fn doc(c: [u8; 4]) -> (Document, NodeId) {
    let d = Document::open("image", Canvas::from_rgba(4, 4, &solid(4, 4, c)).unwrap());
    let id = d.nodes()[0].id;
    (d, id)
}

fn over(d: &mut Document, c: [u8; 4], place: Place) -> NodeId {
    d.add_pixels("over", 4, 4, &solid(4, 4, c), place).unwrap()
}

fn at(d: &Document, x: u32, y: u32) -> [u8; 4] {
    d.pick(x, y).unwrap()
}

fn close(a: [f32; 3], b: [f32; 3]) {
    for c in 0..3 {
        assert!((a[c] - b[c]).abs() < 1e-5, "{a:?} is not {b:?}");
    }
}

// Blend modes.

#[test]
fn every_separable_mode_is_its_formula() {
    // A quarter under three quarters: every answer is exact in binary.
    let want = [
        (BlendMode::Normal, 0.75),
        (BlendMode::Darken, 0.25),
        (BlendMode::Multiply, 0.1875),
        (BlendMode::ColourBurn, 0.0),
        (BlendMode::LinearBurn, 0.0),
        (BlendMode::Lighten, 0.75),
        (BlendMode::Screen, 0.8125),
        (BlendMode::ColourDodge, 1.0),
        (BlendMode::LinearDodge, 1.0),
        (BlendMode::Overlay, 0.375),
        (BlendMode::SoftLight, 0.375),
        (BlendMode::HardLight, 0.625),
        (BlendMode::VividLight, 0.5),
        (BlendMode::LinearLight, 0.75),
        (BlendMode::PinLight, 0.5),
        (BlendMode::HardMix, 1.0),
        (BlendMode::Difference, 0.5),
        (BlendMode::Exclusion, 0.625),
    ];
    for (mode, v) in want {
        assert_eq!(mode.mix([0.25; 3], [0.75; 3]), [v; 3], "{}", mode.name());
    }
}

#[test]
fn the_colour_modes_keep_the_luma_they_say() {
    let luma = |c: [f32; 3]| 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
    let (b, s) = ([0.5, 0.4, 0.3], [0.2, 0.6, 0.7]);
    for mode in [BlendMode::Hue, BlendMode::Saturation, BlendMode::Colour] {
        let got = luma(mode.mix(b, s));
        assert!((got - luma(b)).abs() < 1e-5, "{}", mode.name());
    }
    assert!((luma(BlendMode::Luminosity.mix(b, s)) - luma(s)).abs() < 1e-5);
    assert_eq!(BlendMode::DarkerColour.mix(b, s), b);
    assert_eq!(BlendMode::LighterColour.mix(b, s), s);
}

#[test]
fn every_mode_stays_in_range_and_keeps_its_name() {
    let steps = [0.0, 0.2, 0.5, 0.8, 1.0];
    for mode in BlendMode::ALL {
        assert_eq!(BlendMode::parse(mode.name()), Some(mode));
        assert_eq!(
            serde_json::to_string(&mode).unwrap(),
            format!("\"{}\"", mode.name())
        );
        for b in steps {
            for s in steps {
                let out = mode.mix([b, 0.5, 1.0 - b], [s, 1.0 - s, 0.5]);
                assert!(
                    out.iter().all(|v| (-1e-5..=1.00001).contains(v)),
                    "{} of {b} and {s}: {out:?}",
                    mode.name()
                );
            }
        }
    }
}

#[test]
fn a_mode_does_nothing_where_the_backdrop_is_clear() {
    let s = [0.2, 0.4, 0.6, 0.5];
    for mode in BlendMode::ALL {
        if mode == BlendMode::Dissolve {
            continue;
        }
        let out = composite_pixel(mode, [0.0; 4], s, 1.0, (0, 0));
        close([out[0], out[1], out[2]], [0.2, 0.4, 0.6]);
        assert_eq!(out[3], 0.5);
    }
}

#[test]
fn dissolve_scatters_whole_pixels_by_the_opacity() {
    let mut shown = 0;
    for y in 0..100 {
        for x in 0..100 {
            let out = composite_pixel(
                BlendMode::Dissolve,
                [0.0, 0.0, 0.0, 1.0],
                [1.0; 4],
                0.25,
                (x, y),
            );
            assert!(out[0] == 0.0 || out[0] == 1.0);
            shown += u32::from(out[0] == 1.0);
        }
    }
    assert!((2300..2700).contains(&shown), "{shown} of 10000 at 25%");
}

// Layers.

#[test]
fn opacity_and_visibility_act_on_the_picture_not_the_layer() {
    let (mut d, _) = doc(WHITE);
    let top = over(&mut d, BLACK, Place::Top);
    assert_eq!(at(&d, 0, 0), BLACK);
    d.set(top, Change::Opacity(0.5)).unwrap();
    assert_eq!(at(&d, 0, 0), GREY);
    d.set(top, Change::Visible(false)).unwrap();
    assert_eq!(at(&d, 0, 0), WHITE);
    assert_eq!(d.node(top).unwrap().canvas().unwrap().pixel(0, 0), BLACK);
    assert!(d.set(top, Change::Opacity(1.5)).is_err());
    assert!(d.set(NodeId(99), Change::Visible(true)).is_err());
}

#[test]
fn a_group_blends_alone_and_a_passing_one_with_what_is_under_it() {
    let (mut d, _) = doc(GREY);
    let layer = over(&mut d, GREY, Place::Top);
    d.set(layer, Change::Blend(BlendMode::Multiply)).unwrap();
    let group = d.group("shade", &[layer]).unwrap();
    assert_eq!(d.nodes().len(), 2);
    assert_eq!(at(&d, 1, 1), [64, 64, 64, 255], "passes through");
    d.set(group, Change::PassThrough(false)).unwrap();
    assert_eq!(at(&d, 1, 1), GREY, "nothing in the group to multiply");
    d.set(group, Change::Blend(BlendMode::Multiply)).unwrap();
    assert_eq!(at(&d, 1, 1), [64, 64, 64, 255]);
    d.ungroup(group).unwrap();
    assert!(d.node(group).is_none());
    assert_eq!(d.nodes()[1].id, layer);
    assert!(d.ungroup(layer).is_err());
}

#[test]
fn a_passing_groups_opacity_fades_what_its_layers_did() {
    let (mut d, _) = doc(WHITE);
    let layer = over(&mut d, BLACK, Place::Top);
    let group = d.group("g", &[layer]).unwrap();
    d.set(group, Change::Opacity(0.5)).unwrap();
    assert_eq!(at(&d, 0, 0), GREY);
}

#[test]
fn layers_move_in_the_stack_but_never_into_themselves() {
    let (mut d, base) = doc(WHITE);
    let a = over(&mut d, RED, Place::Top);
    let b = over(&mut d, BLACK, Place::Below(a));
    let ids = |d: &Document| d.nodes().iter().map(|n| n.id).collect::<Vec<_>>();
    assert_eq!(ids(&d), [base, b, a]);
    d.move_layer(b, Place::Top).unwrap();
    assert_eq!(ids(&d), [base, a, b]);
    d.move_layer(b, Place::Above(base)).unwrap();
    assert_eq!(ids(&d), [base, b, a]);
    let group = d.group("g", &[a, b]).unwrap();
    assert_eq!(ids(&d), [base, group]);
    let inside: Vec<NodeId> = d
        .node(group)
        .unwrap()
        .children()
        .iter()
        .map(|n| n.id)
        .collect();
    assert_eq!(inside, [b, a], "in the order of the stack");
    assert!(d.move_layer(group, Place::Into(group)).is_err());
    assert!(d.move_layer(group, Place::Above(a)).is_err());
    assert!(d.move_layer(a, Place::Into(b)).is_err(), "b is no group");
    d.move_layer(a, Place::Bottom).unwrap();
    assert_eq!(ids(&d), [a, base, group]);
}

#[test]
fn a_duplicate_has_its_own_ids_and_shares_the_pixels() {
    let (mut d, base) = doc(RED);
    let group = d.group("g", &[base]).unwrap();
    let copy = d.duplicate(group).unwrap();
    let inner = d.node(copy).unwrap().children()[0].id;
    assert_ne!(copy, group);
    assert_ne!(inner, base);
    let (a, b) = (
        d.node(base).unwrap().canvas().unwrap().clone(),
        d.node(inner).unwrap().canvas().unwrap().clone(),
    );
    assert!(a.shares_tile(&b, 0, 0));
    d.write_pixels(inner, Rect::new(0, 0, 1, 1), &BLACK)
        .unwrap();
    assert_eq!(d.node(base).unwrap().canvas().unwrap().pixel(0, 0), RED);
}

#[test]
fn merging_and_flattening_keep_the_picture() {
    let (mut d, base) = doc([40, 90, 200, 255]);
    let top = over(&mut d, [200, 30, 60, 180], Place::Top);
    d.set(top, Change::Blend(BlendMode::Screen)).unwrap();
    d.set(top, Change::Opacity(0.7)).unwrap();
    let before = d.composite();
    assert!(d.merge_down(base).is_err(), "nothing under it");
    d.merge_down(top).unwrap();
    assert_eq!(d.nodes().len(), 1);
    assert_eq!(d.composite(), before);
    d.undo();
    d.flatten("all").unwrap();
    assert_eq!((d.nodes().len(), d.composite()), (1, before));
}

// Adjustment layers.

#[test]
fn an_adjustment_changes_what_is_under_it_and_can_be_changed_again() {
    let (mut d, base) = doc([10, 20, 30, 255]);
    let a = d
        .add_adjustment("invert", Adjustment::Invert, Place::Top)
        .unwrap();
    assert_eq!(at(&d, 0, 0), [245, 235, 225, 255]);
    assert_eq!(
        d.node(base).unwrap().canvas().unwrap().pixel(0, 0),
        [10, 20, 30, 255]
    );
    d.set(
        a,
        Change::Adjustment(Adjustment::BrightnessContrast {
            brightness: 0.0,
            contrast: 0.0,
        }),
    )
    .unwrap();
    assert_eq!(at(&d, 0, 0), [10, 20, 30, 255]);
    d.move_layer(a, Place::Bottom).unwrap();
    assert_eq!(at(&d, 0, 0), [10, 20, 30, 255]);
    assert!(d.set(base, Change::Adjustment(Adjustment::Invert)).is_err());
}

#[test]
fn an_adjustment_keeps_alpha_and_stays_in_its_own_group() {
    let (mut d, _) = doc([0, 0, 0, 0]);
    let half = over(&mut d, [255, 0, 0, 128], Place::Top);
    let a = d
        .add_adjustment("invert", Adjustment::Invert, Place::Top)
        .unwrap();
    assert_eq!(at(&d, 0, 0), [0, 255, 255, 128]);
    let g = d.group("g", &[a]).unwrap();
    d.set(g, Change::PassThrough(false)).unwrap();
    assert_eq!(
        at(&d, 0, 0),
        [255, 0, 0, 128],
        "nothing in its group to invert"
    );
    d.remove(half).unwrap();
    assert_eq!(at(&d, 0, 0), [0, 0, 0, 0]);
}

#[test]
fn levels_and_curves_go_through_their_points() {
    let levels = Adjustment::Levels {
        master: Level {
            black: 0.25,
            white: 0.75,
            ..Level::default()
        },
        red: Level::default(),
        green: Level::default(),
        blue: Level {
            out_black: 0.5,
            ..Level::default()
        },
    };
    levels.validate().unwrap();
    let p = levels.prepare();
    close(p.apply([0.25, 0.5, 0.0]), [0.0, 0.5, 0.5]);

    let curves = Adjustment::Curves {
        master: Curve(vec![[0.0, 0.0], [0.5, 0.75], [1.0, 1.0]]),
        red: Curve::default(),
        green: Curve(vec![[0.0, 1.0], [1.0, 0.0]]),
        blue: Curve::default(),
    };
    curves.validate().unwrap();
    let p = curves.prepare();
    close(p.apply([0.5, 1.0, 1.0]), [0.75, 0.0, 1.0]);
    let s = Curve::default().spline();
    for i in 0..=10 {
        let v = i as f32 / 10.0;
        assert!((s.at(v) - v).abs() < 1e-6);
    }
    assert!(Curve(vec![[0.0, 0.0]]).validate().is_err());
    assert!(Curve(vec![[0.5, 0.0], [0.5, 1.0]]).validate().is_err());
}

#[test]
fn hue_saturation_turns_greys_and_colourises() {
    let hs = |hue, saturation, lightness, colourise| {
        Adjustment::HueSaturation {
            hue,
            saturation,
            lightness,
            colourise,
        }
        .prepare()
    };
    close(
        hs(120.0, 0.0, 0.0, false).apply([1.0, 0.0, 0.0]),
        [0.0, 1.0, 0.0],
    );
    close(hs(0.0, -1.0, 0.0, false).apply([1.0, 0.0, 0.0]), [0.5; 3]);
    close(hs(0.0, 0.0, 1.0, false).apply([0.2, 0.4, 0.6]), [1.0; 3]);
    close(
        hs(0.0, 0.0, -0.5, false).apply([0.2, 0.4, 0.6]),
        [0.1, 0.2, 0.3],
    );
    close(hs(240.0, 1.0, 0.0, true).apply([0.5; 3]), [0.0, 0.0, 1.0]);
    close(hs(90.0, 1.0, 0.0, false).apply([0.3; 3]), [0.3; 3]);
}

#[test]
fn colour_balance_moves_the_range_it_names() {
    let balance = |keep_luminosity| Adjustment::ColourBalance {
        shadows: [0.0; 3],
        midtones: [1.0, 0.0, 0.0],
        highlights: [0.0; 3],
        keep_luminosity,
    };
    let p = balance(false).prepare();
    let mid = p.apply([0.5; 3]);
    assert!(mid[0] > 0.9 && mid[1] == 0.5 && mid[2] == 0.5, "{mid:?}");
    close(p.apply([0.0; 3]), [0.0; 3]);
    close(p.apply([1.0; 3]), [1.0; 3]);
    let kept = balance(true).prepare().apply([0.5; 3]);
    let luma = 0.3 * kept[0] + 0.59 * kept[1] + 0.11 * kept[2];
    assert!((luma - 0.5).abs() < 1e-5 && kept[0] > kept[1], "{kept:?}");
}

#[test]
fn adjustments_are_json_values_and_refuse_what_is_out_of_range() {
    let a: Adjustment = serde_json::from_str(r#"{"kind": "hue_saturation", "hue": 30.0}"#).unwrap();
    assert_eq!(
        a,
        Adjustment::HueSaturation {
            hue: 30.0,
            saturation: 0.0,
            lightness: 0.0,
            colourise: false
        }
    );
    let c: Adjustment =
        serde_json::from_str(r#"{"kind": "curves", "red": [[0.0, 0.2], [1.0, 0.8]]}"#).unwrap();
    let text = serde_json::to_string(&c).unwrap();
    assert_eq!(serde_json::from_str::<Adjustment>(&text).unwrap(), c);
    let (mut d, _) = doc(GREY);
    let bad = Adjustment::BrightnessContrast {
        brightness: 2.0,
        contrast: 0.0,
    };
    assert!(d.add_adjustment("bad", bad, Place::Top).is_err());
    assert_eq!((d.nodes().len(), d.undo_len()), (1, 0));
}

// History.

#[test]
fn an_undo_step_holds_only_the_tiles_an_edit_wrote() {
    let c = Canvas::from_rgba(1024, 768, &solid(1024, 768, GREY)).unwrap();
    let mut d = Document::open("image", c);
    let id = d.nodes()[0].id;
    assert_eq!(d.history_bytes(), 0);
    let n = d
        .write_pixels(id, Rect::new(300, 10, 2, 2), &solid(2, 2, RED))
        .unwrap();
    assert_eq!(n, 4);
    assert_eq!(d.history_bytes(), 256 * 256 * 4, "one tile");
    assert_eq!(d.take_dirty(), Rect::new(256, 0, 256, 256));
    // Structure costs no pixels.
    d.set(id, Change::Opacity(0.5)).unwrap();
    d.group("g", &[id]).unwrap();
    assert_eq!(d.history_bytes(), 256 * 256 * 4);
}

#[test]
fn undo_and_redo_put_the_pixels_and_the_layers_back() {
    let (mut d, base) = doc(GREY);
    let start = d.composite();
    let top = d.add_layer("paint", Place::Top).unwrap();
    d.write_pixels(top, Rect::new(1, 1, 1, 1), &RED).unwrap();
    let painted = d.composite();
    d.remove(base).unwrap();
    assert_eq!(d.undo(), Some(StepKind::Structure));
    assert_eq!(d.composite(), painted);
    assert_eq!(d.undo(), Some(StepKind::Pixels));
    assert_eq!(d.composite(), start);
    d.undo();
    assert!(d.node(top).is_none());
    assert_eq!(d.undo(), None);
    assert_eq!(d.redo(), Some(StepKind::Structure));
    assert_eq!(d.redo(), Some(StepKind::Pixels));
    assert_eq!(d.composite(), painted);
    // A new layer never takes an undone layer's id.
    d.undo();
    d.undo();
    let other = d.add_layer("other", Place::Top).unwrap();
    assert_ne!(other, top);
    assert_eq!(d.redo_len(), 0);
}

#[test]
fn what_changes_nothing_is_no_step() {
    let (mut d, id) = doc(GREY);
    assert_eq!(d.write_pixels(id, Rect::new(0, 0, 1, 1), &GREY).unwrap(), 0);
    d.set(id, Change::Visible(true)).unwrap();
    d.resize(4, 4).unwrap();
    d.set_format("");
    assert_eq!((d.undo_len(), d.rev()), (0, 0));
    assert!(
        d.write_pixels(id, Rect::new(3, 3, 2, 2), &solid(2, 2, RED))
            .is_err()
    );
    assert_eq!(d.undo_len(), 0);
}

#[test]
fn the_history_is_bounded_and_knows_the_saved_state() {
    let (mut d, id) = doc(GREY);
    assert!(!d.is_edited());
    for i in 0..HISTORY_LIMIT + 3 {
        let c = [i as u8, (i >> 8) as u8, 9, 255];
        d.write_pixels(id, Rect::new(0, 0, 1, 1), &c).unwrap();
    }
    assert_eq!(d.undo_len(), HISTORY_LIMIT);
    while d.undo().is_some() {}
    assert!(d.is_edited(), "the opened state dropped off the end");
    d.mark_saved();
    d.redo();
    assert!(d.is_edited());
    d.undo();
    assert!(!d.is_edited());
}

#[test]
fn a_resize_takes_every_layer_and_undoes_whole() {
    let (mut d, _) = doc(RED);
    let top = d.add_layer("paint", Place::Top).unwrap();
    d.group("g", &[top]).unwrap();
    d.resize(8, 2).unwrap();
    assert_eq!((d.width(), d.height()), (8, 2));
    assert_eq!(d.composite(), solid(8, 2, RED));
    let Content::Pixels(c) = &d.node(top).unwrap().content else {
        panic!("a layer of pixels");
    };
    assert_eq!((c.width(), c.height()), (8, 2));
    d.undo();
    assert_eq!((d.width(), d.height()), (4, 4));
    assert!(d.resize(0, 4).is_err());
}

#[test]
fn what_another_tool_wrote_is_taken_in_and_is_no_step() {
    let mut d = Document::open("image", Canvas::new(8, 8, BLACK).unwrap());
    let r = Rect::new(2, 2, 1, 1);
    d.take_in("From elsewhere", r, &RED).unwrap();
    assert_eq!(
        (d.nodes().len(), d.undo_len(), d.pick(2, 2)),
        (1, 0, Some(RED))
    );
    assert!(d.is_edited());
    let top = d.add_layer("Paint", Place::Top).unwrap();
    d.write_pixels(top, r, &[0, 255, 0, 255]).unwrap();
    d.undo();
    let blue = [0, 0, 255, 255];
    d.take_in("From elsewhere", r, &blue).unwrap();
    assert_eq!((d.nodes().len(), d.pick(2, 2)), (3, Some(blue)));
    // The steps before and after it are as they were.
    assert_eq!((d.undo_len(), d.redo_len()), (1, 1));
    d.redo();
    assert_eq!(d.pick(2, 2), Some([0, 255, 0, 255]));
}

#[test]
fn what_is_under_the_paint_is_another_picture_in_every_step() {
    let (mut d, base) = doc(GREY);
    let top = d.add_layer("Paint", Place::Top).unwrap();
    let r = Rect::new(1, 1, 1, 1);
    d.write_pixels(top, r, &RED).unwrap();
    d.write_pixels(top, r, &BLACK).unwrap();
    d.undo();
    d.mark_saved();
    let made = d.steps_made();
    d.put_under(base, 4, 4, &solid(4, 4, WHITE)).unwrap();
    assert_eq!((at(&d, 0, 0), at(&d, 1, 1)), (WHITE, RED));
    assert_eq!((d.undo_len(), d.redo_len(), d.steps_made()), (2, 1, made));
    assert!(!d.is_edited());
    d.undo();
    assert_eq!((at(&d, 0, 0), at(&d, 1, 1)), (WHITE, WHITE));
    d.redo();
    d.redo();
    assert_eq!((at(&d, 0, 0), at(&d, 1, 1)), (WHITE, BLACK));

    // At another size the paint goes with it.
    d.put_under(base, 8, 8, &solid(8, 8, GREY)).unwrap();
    assert_eq!((d.width(), at(&d, 0, 0)), (8, GREY));
    assert!(at(&d, 2, 2)[0] < GREY[0], "black");
    d.undo();
    assert_eq!((d.width(), at(&d, 0, 0)), (8, GREY));
    assert!(at(&d, 2, 2)[0] > GREY[0], "red");
    d.undo();
    assert_eq!((d.width(), at(&d, 2, 2)), (8, GREY));
    assert!(d.put_under(base, 4, 4, &GREY).is_err());
    assert_eq!(d.width(), 8);
}

#[test]
fn an_alpha_of_its_own_stays_under_paint_and_has_layers_of_its_own() {
    let mut d = Document::open(
        "image",
        Canvas::from_rgba(4, 4, &solid(4, 4, [10, 20, 30, 0])).unwrap(),
    );
    d.open_apart(true);
    assert_eq!((at(&d, 0, 0), d.undo_len()), ([10, 20, 30, 0], 0));
    let paint = over(&mut d, RED, Place::Top);
    assert_eq!(
        at(&d, 1, 1),
        [255, 0, 0, 0],
        "the paint is whole and the alpha as it was"
    );
    d.set(paint, Change::Opacity(0.5)).unwrap();
    assert_eq!(at(&d, 1, 1), [133, 10, 15, 0]);
    let shine = over(&mut d, WHITE, Place::Top);
    d.set(shine, Change::Fourth(true)).unwrap();
    assert_eq!(at(&d, 1, 1), [133, 10, 15, 255]);
    assert!(
        d.merge_down(shine).is_err(),
        "the layer under it paints colour"
    );
    // Into the lowest layer it is as it was seen.
    d.merge_down(paint).unwrap();
    assert_eq!(at(&d, 1, 1), [133, 10, 15, 255]);
    d.merge_down(shine).unwrap();
    assert_eq!((at(&d, 1, 1), d.nodes().len()), ([133, 10, 15, 255], 1));
    d.set_apart(false);
    assert_eq!(d.nodes().len(), 1);
    assert!(!d.is_apart());
}

/// A picture of flat bumps, 8 by 8, and a layer of relief over it with `ink`
/// in its right half.
fn pressed(ink: [u8; 4]) -> (Document, NodeId) {
    const FLAT: [u8; 4] = [128, 128, 255, 200];
    let canvas = Canvas::from_rgba(8, 8, &solid(8, 8, FLAT)).unwrap();
    let mut d = Document::open("bumps", canvas);
    d.set_reliefs(true);
    let id = d.add_layer("press", Place::Top).unwrap();
    assert!(d.node(id).unwrap().relief);
    d.write_pixels(id, Rect::new(4, 0, 4, 8), &solid(4, 8, ink))
        .unwrap();
    (d, id)
}

#[test]
fn relief_leans_the_bumps_at_its_edges_alone() {
    let (mut d, id) = pressed(WHITE);
    let flat = [128, 128, 255, 200];
    // Going right it stands out, so there it looks back to the left.
    let edge = at(&d, 3, 4);
    assert!(edge[0] < 60 && edge[1] == 128 && edge[2] > 180, "{edge:?}");
    assert_eq!(
        (edge, edge[3]),
        (at(&d, 4, 4), 200),
        "its alpha is as it was"
    );
    assert_eq!([at(&d, 1, 4), at(&d, 6, 4)], [flat; 2]);
    d.set(id, Change::Opacity(0.5)).unwrap();
    assert!(at(&d, 3, 4)[0] > edge[0], "half as high leans less");
    d.set(id, Change::Opacity(1.0)).unwrap();
    d.set(id, Change::Relief(false)).unwrap();
    assert_eq!(at(&d, 6, 4), WHITE, "now it is paint");

    let (d, _) = pressed(BLACK);
    assert!(at(&d, 3, 4)[0] > 195, "what sinks in looks into it");
    let (d, _) = pressed([255, 255, 255, 0]);
    assert_eq!(at(&d, 3, 4), flat);
}

#[test]
fn heights_are_made_into_the_bumps_of_a_level_surface() {
    // Black on the left half and white on the right.
    let step: Vec<u8> = (0..64)
        .flat_map(|i| if i % 8 < 4 { [0, 0, 0, 255] } else { [255; 4] })
        .collect();
    let bumps = bitmap_edit::bumps_of(8, 8, &step).unwrap();
    let at = |x: usize| &bumps[(3 * 8 + x) * 4..][..4];
    assert_eq!((at(0), at(7)), (&[128, 128, 255, 255][..], at(0)));
    // The side that climbs to the right faces left.
    assert!(at(3)[0] < 60 && at(4)[0] < 60 && at(3)[1] == 128);
    // What is clear is level, whatever its colour.
    let clear = bitmap_edit::bumps_of(4, 4, &[255, 255, 255, 0].repeat(16)).unwrap();
    assert_eq!(clear, [128, 128, 255, 255].repeat(16));
}

#[test]
fn what_is_drawn_again_has_the_pixels_beside_relief() {
    // Two tiles wide: what changes is told by the tile.
    let flat = Canvas::from_rgba(300, 8, &solid(300, 8, [128, 128, 255, 255])).unwrap();
    let mut d = Document::open("bumps", flat);
    d.set_reliefs(true);
    let id = d.add_layer("press", Place::Top).unwrap();
    d.take_dirty();
    d.write_pixels(id, Rect::new(256, 2, 1, 1), &WHITE).unwrap();
    assert_eq!(d.take_dirty(), Rect::new(255, 0, 45, 8));
    let whole = d.composite();
    assert_ne!(at(&d, 255, 2), [128, 128, 255, 255]);
    let from = (2 * 300 + 255) * 4;
    assert_eq!(
        at(&d, 255, 2),
        whole[from..from + 4],
        "a part is drawn as the whole"
    );
    d.undo();
    assert_eq!(d.take_dirty(), Rect::new(255, 0, 45, 8));
    let copy = d.layer_via_copy(d.nodes()[0].id, "copy").unwrap();
    assert!(
        !d.node(copy).unwrap().relief,
        "a copy of directions is directions"
    );
}

#[test]
fn layers_of_relief_add_up_and_merge_as_what_they_are() {
    let (mut d, id) = pressed([255, 255, 255, 100]);
    let second = d.duplicate(id).unwrap();
    let seen = d.composite();
    d.merge_down(second).unwrap();
    let near = |a: &[u8], b: &[u8]| a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 1);
    assert!(near(&d.composite(), &seen));
    let one = d.nodes().last().unwrap();
    assert!(one.relief && one.rgba()[28..32] == [255, 255, 255, 200]);
    // Directions from elsewhere lie over it, and are not relief.
    let art = d.add_pixels("art", 8, 8, &solid(8, 8, [90, 140, 220, 255]), Place::Top);
    let art = art.unwrap();
    assert!(!d.node(art).unwrap().relief);
    assert!(d.merge_down(art).is_err());
    d.remove(art).unwrap();
    let grey = d.add_pixels("marks", 8, 8, &solid(8, 8, GREY), Place::Top);
    let grey = grey.unwrap();
    assert!(
        d.node(grey).unwrap().relief,
        "a picture of greys is heights"
    );
    d.remove(grey).unwrap();
    // Into the picture itself it is as it was seen.
    d.merge_down(d.nodes()[1].id).unwrap();
    assert!(d.nodes().len() == 1 && near(&d.composite(), &seen));
    // What another tool drew is directions too.
    d.add_layer("press", Place::Top).unwrap();
    d.take_in("elsewhere", Rect::new(0, 0, 1, 1), &[1, 2, 3, 255])
        .unwrap();
    assert_eq!(at(&d, 0, 0), [1, 2, 3, 255]);
}

/// The two triangles of the pixel at `from`, which moves to `to` in a picture
/// of 4 by 4.
fn pixel_moves(from: [u32; 2], to: [u32; 2]) -> [Moved; 2] {
    let corner = |[x, y]: [u32; 2], n: usize| {
        let [dx, dy] = [[0, 0], [1, 0], [1, 1], [0, 1]][n];
        [(x + dx) as f32 / 4.0, (y + dy) as f32 / 4.0]
    };
    [[0, 1, 2], [0, 2, 3]].map(|t| Moved {
        was: t.map(|n| corner(from, n)),
        now: t.map(|n| corner(to, n)),
    })
}

#[test]
fn what_faces_show_goes_along_in_every_layer_by_itself() {
    let (mut d, base) = doc(GREY);
    d.write_pixels(base, Rect::new(0, 0, 1, 1), &[1, 2, 3, 255])
        .unwrap();
    let mark = d.add_layer("mark", Place::Top).unwrap();
    d.group("marks", &[mark]).unwrap();
    d.write_pixels(mark, Rect::new(0, 0, 1, 1), &RED).unwrap();
    d.write_pixels(mark, Rect::new(3, 3, 1, 1), &RED).unwrap();
    d.set(mark, Change::Opacity(0.5)).unwrap();
    let still = d.add_pixels("still", 4, 4, &[0; 64], Place::Top).unwrap();
    let mut cover = vec![255u8; 16];
    cover[0] = 0;
    d.set_mask(still, Some(Mask::from_bytes(4, 4, &cover).unwrap()))
        .unwrap();
    let (was, steps) = (d.composite(), d.undo_len());

    let kept = d
        .carry(&pixel_moves([0, 0], [3, 3]), &[], 0, Holds::Colours)
        .unwrap();
    assert_eq!((kept, d.undo_len()), (0, steps + 1));
    let pixel = |d: &Document, id| d.node(id).unwrap().canvas().unwrap().pixel(3, 3);
    assert_eq!((pixel(&d, base), pixel(&d, mark)), ([1, 2, 3, 255], RED));
    assert_eq!(at(&d, 3, 3), at(&d, 0, 0), "it looks as it did");
    let mask = &d.node(still).unwrap().mask.as_ref().unwrap().cover;
    assert_eq!((mask.value(3, 3), mask.value(2, 2)), (0, 255));
    d.undo();
    assert_eq!(d.composite(), was);
    d.redo();

    // Where another face lies all of them stay.
    let theirs = pixel_moves([1, 1], [1, 1]).map(|m| m.was);
    let kept = d.carry(&pixel_moves([0, 0], [1, 1]), &theirs, 0, Holds::Colours);
    assert_eq!(
        (kept.unwrap(), d.undo_len()),
        (1, steps + 1),
        "and is no step"
    );
}

#[test]
fn a_clear_pixel_gives_no_colour_to_what_goes_along() {
    let (mut d, _) = doc(GREY);
    let id = d.add_layer("mark", Place::Top).unwrap();
    d.write_pixels(id, Rect::new(0, 0, 1, 4), &solid(1, 4, RED))
        .unwrap();
    // Half a pixel to the right, so each is between two.
    let mut moved = pixel_moves([0, 1], [2, 1]);
    for p in moved.iter_mut().flat_map(|m| &mut m.was) {
        p[0] += 0.125;
    }
    d.carry(&moved, &[], 0, Holds::Colours).unwrap();
    let px = d.node(id).unwrap().canvas().unwrap().pixel(2, 1);
    assert_eq!(px, [255, 0, 0, 128]);
}

#[test]
fn a_picture_becomes_a_changed_copy_of_itself_in_one_step() {
    let (mut d, id) = doc(GREY);
    let mut other = d.clone();
    d.become_as(other.clone()).unwrap();
    assert_eq!(d.undo_len(), 0, "the same is no step");
    other.write_pixels(id, Rect::new(0, 0, 1, 1), &RED).unwrap();
    let new = over(&mut other, [0; 4], Place::Top);
    d.become_as(other).unwrap();
    assert_eq!((at(&d, 0, 0), d.undo_len()), (RED, 1));
    assert_ne!(over(&mut d, [0; 4], Place::Top), new);
    d.undo();
    d.undo();
    assert_eq!(at(&d, 0, 0), GREY);
}

#[test]
fn several_edits_made_as_one_are_one_step() {
    let (mut d, base) = doc(GREY);
    d.set(base, Change::Name("first".into())).unwrap();
    d.undo();
    let id = d
        .as_one(|d| {
            let id = d.add_pixels("red", 4, 4, &solid(4, 4, RED), Place::Top)?;
            d.set(id, Change::Opacity(0.5))?;
            Ok(id)
        })
        .unwrap();
    assert_eq!((d.undo_len(), d.redo_len(), d.steps_made()), (1, 0, 2));
    assert_eq!(d.node(id).unwrap().opacity, 0.5);
    d.undo();
    assert_eq!((d.nodes().len(), at(&d, 0, 0)), (1, GREY));
    d.redo();
    assert_eq!(d.nodes().len(), 2);
    // One that fails half way leaves nothing behind.
    let failed = d.as_one(|d| {
        d.remove(id)?;
        d.remove(id)
    });
    assert!(failed.is_err());
    assert_eq!((d.nodes().len(), d.undo_len()), (2, 1));
    // And one that changes nothing is no step.
    d.as_one(|_| Ok(())).unwrap();
    assert_eq!((d.undo_len(), d.steps_made()), (1, 2));
}

#[test]
fn a_step_joins_the_one_it_was_begun_with() {
    let (mut d, _) = doc(GREY);
    let id = d.add_layer("Paint", Place::Top).unwrap();
    d.joins_next();
    assert!(!d.join(), "nothing came after it yet");
    d.set(id, Change::Opacity(0.5)).unwrap();
    d.mark_saved();
    assert!(d.join());
    assert!(!d.join(), "once");
    assert_eq!((d.undo_len(), d.is_edited()), (1, false));
    d.undo();
    assert_eq!(d.nodes().len(), 1, "both went");
    d.redo();
    assert_eq!((d.nodes().len(), d.node(id).unwrap().opacity), (2, 0.5));
    // Undo ends it: what comes next stands alone.
    let other = d.add_layer("Paint", Place::Top).unwrap();
    d.joins_next();
    d.undo();
    d.redo();
    d.set(other, Change::Opacity(0.5)).unwrap();
    assert!(!d.join());
}

#[test]
fn a_rectangle_keeps_the_colour_under_what_is_clear() {
    let (mut d, id) = doc([9, 8, 7, 0]);
    let r = Rect::new(1, 1, 2, 2);
    assert_eq!(d.composite_rect(r).1, solid(2, 2, [0; 4]));
    assert_eq!(d.kept_rect(r).1, solid(2, 2, [9, 8, 7, 0]));
    d.set(id, Change::Visible(false)).unwrap();
    assert_eq!(d.kept_rect(r).1, solid(2, 2, [0; 4]));
}
