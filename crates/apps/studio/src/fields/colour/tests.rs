//! The colour forms on invented bytes: decode, encode, quantisation,
//! hex, `tag.set` values, the recent colours, and that nothing changes a
//! byte nobody changed.
use serde_json::json;
use tags::registry::{FieldView, Layout};

use super::*;
use crate::fields::Settings;

fn floats(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

#[test]
fn each_form_decodes_and_encodes_its_bytes() {
    let cases: [(FieldView, Vec<u8>, [f32; 4]); 5] = [
        (
            FieldView::Rgb,
            floats(&[0.25, 0.5, 1.0]),
            [0.25, 0.5, 1.0, 1.0],
        ),
        (
            FieldView::Argb,
            floats(&[0.5, 1.0, 0.0, 0.25]),
            [1.0, 0.0, 0.25, 0.5],
        ),
        (
            FieldView::Argb8,
            0x80ff_0000u32.to_le_bytes().to_vec(),
            [1.0, 0.0, 0.0, 128.0 / 255.0],
        ),
        (
            FieldView::Rgb8,
            0x7f00_ff00u32.to_le_bytes().to_vec(),
            [0.0, 1.0, 0.0, 1.0],
        ),
        (
            FieldView::Xrgb8,
            0x0100_00ffu32.to_le_bytes().to_vec(),
            [0.0, 0.0, 1.0, 1.0],
        ),
    ];
    for (form, bytes, rgba) in cases {
        let c = decode(form, &bytes);
        assert_eq!(c.rgba, rgba, "{form:?}");
        assert_eq!(c.intensity, None);
        assert_eq!(encode(form, c, &bytes), bytes, "{form:?} round trip");
        assert_eq!(width(form), bytes.len());
    }
}

#[test]
fn a_packed_form_without_alpha_keeps_its_top_byte() {
    let old = 0x7f10_2030u32.to_le_bytes();
    let white = Colour::new([1.0, 1.0, 1.0, 0.0], None);
    for form in [FieldView::Rgb8, FieldView::Xrgb8] {
        assert_eq!(encode(form, white, &old), 0x7fff_ffffu32.to_le_bytes());
    }
    assert_eq!(
        encode(FieldView::Argb8, white, &old),
        0x00ff_ffffu32.to_le_bytes()
    );
}

#[test]
fn an_hdr_colour_splits_into_colour_and_intensity() {
    let bytes = floats(&[2.5, 1.25, 0.0]);
    let c = decode(FieldView::HdrRgb, &bytes);
    assert_eq!(c.rgba, [1.0, 0.5, 0.0, 1.0]);
    assert_eq!(c.intensity, Some(2.5));
    assert_eq!(encode(FieldView::HdrRgb, c, &bytes), bytes);
    // At or below 1 the intensity is 1.
    let dim = decode(FieldView::HdrRgb, &floats(&[0.5, 0.25, 1.0]));
    assert_eq!(dim.intensity, Some(1.0));
    assert_eq!(dim.rgba, [0.5, 0.25, 1.0, 1.0]);
    // The hex is the colour at intensity 1.
    assert_eq!(hex(c), "#ffff8000");
}

#[test]
fn a_byte_form_holds_the_quantised_value() {
    let half = Colour::new([0.5, 0.5, 0.5, 0.5], None);
    let q = 128.0 / 255.0;
    assert_eq!(held(FieldView::Argb8, half).rgba, [q, q, q, q]);
    assert_eq!(held(FieldView::Rgb8, half).rgba, [q, q, q, 1.0]);
    assert_eq!(held(FieldView::Rgb, half).rgba, [0.5, 0.5, 0.5, 1.0]);
    assert_eq!(held(FieldView::Argb, half).rgba, [0.5; 4]);
    assert_eq!(held(FieldView::HdrRgb, half).intensity, Some(1.0));
    assert_eq!(
        held(FieldView::Rgb, Colour::new([0.5; 4], Some(2.0))).intensity,
        None
    );
}

#[test]
fn hex_reads_and_writes_eight_and_six_digits() {
    assert_eq!(parse_hex("#80ff0000"), Some([1.0, 0.0, 0.0, 128.0 / 255.0]));
    assert_eq!(parse_hex("00ff00"), Some([0.0, 1.0, 0.0, 1.0]));
    assert_eq!(parse_hex(" #FF0000FF "), Some([0.0, 0.0, 1.0, 1.0]));
    for bad in [
        "",
        "#",
        "#12345",
        "#1234567",
        "#123456789",
        "red",
        "#ggffff",
        "#+1ffff",
    ] {
        assert_eq!(parse_hex(bad), None, "{bad:?}");
    }
    let c = Colour::new([1.0, 0.25, 0.0, 0.5], None);
    assert_eq!(hex(c), "#80ff4000");
    assert_eq!(
        parse_hex(&hex(c)).map(|x| hex(Colour::new(x, None))),
        Some(hex(c))
    );
}

#[test]
fn a_paste_converts_form() {
    let now = Colour::new([0.0, 0.0, 0.0, 1.0], Some(3.0));
    // Alpha is dropped by a form without it.
    assert_eq!(
        paste(FieldView::Rgb, "#00ffffff", now).unwrap().rgba,
        [1.0; 4]
    );
    // An hdr field keeps its intensity.
    assert_eq!(
        paste(FieldView::HdrRgb, "#ffffffff", now)
            .unwrap()
            .intensity,
        Some(3.0)
    );
    assert!(paste(FieldView::Argb8, "nope", now).is_none());
}

#[test]
fn set_values_convert_or_are_refused_by_name() {
    let old = 0x7f10_2030u32.to_le_bytes();
    assert_eq!(
        from_json(FieldView::Rgb8, &json!("#00ffffff"), &old).unwrap(),
        Some(0x7fff_ffffu32.to_le_bytes().to_vec())
    );
    assert_eq!(
        from_json(
            FieldView::Argb8,
            &json!({"rgba": [1.0, 0.0, 0.0, 0.0]}),
            &old
        )
        .unwrap(),
        Some(0x00ff_0000u32.to_le_bytes().to_vec())
    );
    // Numbers are not a colour value: the plain way takes them.
    assert_eq!(from_json(FieldView::Rgb8, &json!(7), &old).unwrap(), None);
    assert_eq!(
        from_json(FieldView::Rgb, &json!([0.1, 0.2, 0.3]), &floats(&[0.0; 3])).unwrap(),
        None
    );
    let hdr = floats(&[2.0, 2.0, 2.0]);
    assert_eq!(
        from_json(
            FieldView::HdrRgb,
            &json!({"rgba": [1.0, 0.5, 0.0, 1.0], "intensity": 4.0}),
            &hdr
        )
        .unwrap(),
        Some(floats(&[4.0, 2.0, 0.0]))
    );
    // Without an intensity, an hdr colour keeps its own.
    assert_eq!(
        from_json(
            FieldView::HdrRgb,
            &json!({"rgba": [0.5, 0.5, 0.5, 1.0]}),
            &hdr
        )
        .unwrap(),
        Some(floats(&[1.0, 1.0, 1.0]))
    );
    for (form, v, why) in [
        (FieldView::Rgb8, json!("#abc"), "not a hex colour"),
        (
            FieldView::Rgb8,
            json!({"rgba": [2.0, 0.0, 0.0, 1.0]}),
            "outside 0 to 1",
        ),
        (
            FieldView::Rgb8,
            json!({"rgba": [1.0, 0.0, 0.0]}),
            "four numbers",
        ),
        (
            FieldView::Rgb8,
            json!({"rgba": [1.0, 0.0, 0.0, 1.0], "intensity": 2.0}),
            "only an hdr_rgb",
        ),
        (
            FieldView::HdrRgb,
            json!({"rgba": [1.0, 0.0, 0.0, 1.0], "intensity": "x"}),
            "intensity",
        ),
    ] {
        let old: &[u8] = if form == FieldView::HdrRgb {
            &hdr
        } else {
            &old
        };
        let e = from_json(form, &v, old).expect_err(&v.to_string());
        assert!(e.contains(why), "{v}: {e}");
    }
}

#[test]
fn recent_colours_are_newest_first_once_and_capped() {
    let mut recent = Vec::new();
    for i in 0..RECENT + 3 {
        remember(&mut recent, &format!("#ff0000{i:02x}"));
    }
    assert_eq!(recent.len(), RECENT);
    assert_eq!(recent[0], format!("#ff0000{:02x}", RECENT + 2));
    remember(&mut recent, "#ff000005");
    assert_eq!(recent[0], "#ff000005");
    assert_eq!(recent.iter().filter(|h| *h == "#ff000005").count(), 1);
}

#[test]
fn recent_colours_are_kept_with_the_layout() {
    let settings = Settings {
        recent_colours: vec!["#ff102030".into(), "#80ffffff x2.5".into()],
        colour_clip: "#ff123456".into(),
        ..Settings::default()
    };
    let back = Settings::from_ini(&settings.ini());
    assert_eq!(back.recent_colours, settings.recent_colours);
    assert_eq!(back.colour_clip, "", "the clip is not saved");
    // A line that is not a colour is skipped.
    let bad = Settings::from_ini("[Studio][Tags]\nRecentColour=purple\nRecentColour=#ff000000 xx\nRecentColour=#ff000000 x0.5\n");
    assert!(bad.recent_colours.is_empty());
}

#[test]
fn a_recent_colour_has_its_strength_and_how_much_there_is() {
    let c = Picked { shown: [1.0, 0.5019608, 0.0], strength: 6.25, alpha: 0.2 };
    let text = to_remember(c);
    assert_eq!(text, "#33ff8000 x6.25");
    let back = remembered(&text).unwrap();
    assert_eq!((back.bytes(), back.strength, back.alpha), ([255, 128, 0], 6.25, 0.2));
    assert_eq!(to_remember(Picked::plain([0.0; 3])), "#ff000000");
}

/// What every colour field of a tag rests on: a colour nobody changed is
/// written as the bytes it had, whatever they are.
#[test]
fn a_colour_nobody_changed_is_its_bytes() {
    let awkward = [0.1f32, 0.333_333_34, 1.0e-7, 0.999_999_9, 3.3, 17.25, -0.5];
    for form in [FieldView::Rgb, FieldView::HdrRgb, FieldView::Argb] {
        for k in 0..awkward.len() {
            let v: Vec<f32> = (0..width(form) / 4).map(|i| awkward[(k + i) % awkward.len()]).collect();
            let old = floats(&v);
            for kept in [Kept::Screen, Kept::Light] {
                assert_eq!(stored(form, kept, seen(form, kept, &old), &old), old, "{form:?} {kept:?} {v:?}");
            }
        }
    }
    for form in [FieldView::Rgb8, FieldView::Argb8, FieldView::Xrgb8] {
        for word in [0u32, 0x7f10_2030, 0xffff_ffff, 0x0101_fe80] {
            let old = word.to_le_bytes();
            assert_eq!(stored(form, Kept::Screen, seen(form, Kept::Screen, &old), &old), old, "{form:?} {word:08x}");
        }
    }
}

/// A packed colour goes there and back through every byte.
#[test]
fn every_byte_of_a_packed_colour_comes_back() {
    for b in 0..=255u32 {
        let word = b << 24 | b << 16 | (255 - b) << 8 | (b ^ 0x55);
        let c = seen(FieldView::Argb8, Kept::Screen, &word.to_le_bytes());
        assert_eq!(stored(FieldView::Argb8, Kept::Screen, c, &[0; 4]), word.to_le_bytes(), "{word:08x}");
    }
}

#[test]
fn a_picked_colour_is_written_in_each_form() {
    let c = Picked { shown: [0.2, 0.4, 0.6], strength: 1.0, alpha: 0.8 };
    let put = |form, old: &[u8]| stored(form, Kept::Screen, c, old);
    assert_eq!(put(FieldView::Rgb, &[0; 12]), floats(&[0.2, 0.4, 0.6]));
    assert_eq!(put(FieldView::Argb, &[0; 16]), floats(&[0.8, 0.2, 0.4, 0.6]));
    assert_eq!(put(FieldView::Argb8, &[0; 4]), 0xcc33_6699u32.to_le_bytes());
    let top = 0x7f00_0000u32.to_le_bytes();
    assert_eq!(put(FieldView::Rgb8, &top), 0x7f33_6699u32.to_le_bytes(), "the top byte is kept");
    let strong = Picked { strength: 3.0, ..c };
    assert_eq!(stored(FieldView::HdrRgb, Kept::Screen, strong, &[0; 12]), floats(&[0.2 * 3.0, 0.4 * 3.0, 0.6 * 3.0]));
}

/// Which of the definitions' colours are light. The one place that says so
/// is a field's own words.
#[test]
fn only_the_clouds_light_is_kept_as_light() {
    fn walk(layout: &Layout, of: &str, out: &mut Vec<String>) {
        for f in &layout.fields {
            if form(f).is_some() && kept(f) == Kept::Light {
                out.push(format!("{of}.{}", f.name));
            }
            if let Kind::Block(child) = &f.kind {
                walk(child, of, out);
            }
        }
    }
    let registry = tags::registry::Registry::builtin();
    let mut found = Vec::new();
    for group in [b"clds", b"sky ", b"fog ", b"ligh", b"lens", b"prt3", b"cont", b"deca", b"scnr", b"sbsp", b"hudg", b"matg", b"shad", b"weat"] {
        if let Some(layout) = registry.group(map::FourCC(*group)) {
            walk(layout, std::str::from_utf8(group).unwrap(), &mut found);
        }
    }
    assert_eq!(found, ["clds.sun_tint", "clds.ambient"]);
}

#[test]
fn retail_views_match_their_storage_and_preserve_unowned_bytes() {
    let registry = tags::registry::Registry::builtin();
    let hud = registry.group(map::FourCC(*b"hudg")).unwrap();
    let arrows = match &hud.field_at(0x124).unwrap().kind {
        Kind::Block(child) => child,
        _ => panic!("expected arrow styles"),
    };
    for (layout, offset, expected) in [
        (hud, 0x60, FieldView::Argb),
        (hud, 0xa4, FieldView::Argb8),
        (arrows, 0x28, FieldView::Xrgb8),
    ] {
        let field = layout.field_at(offset).unwrap();
        assert!(field.named);
        assert_eq!(form(field), Some(expected));
        let old = vec![0x42; field.kind.width() as usize];
        let bytes = from_json(expected, &json!("#80ff0000"), &old).unwrap().unwrap();
        assert_eq!(bytes.len(), old.len());
        assert_eq!(hex(decode(expected, &bytes)), if has_alpha(expected) { "#80ff0000" } else { "#ffff0000" });
        if expected == FieldView::Xrgb8 {
            assert_eq!(bytes[3], 0x42);
        }
    }
    let light = registry.group(map::FourCC(*b"ligh")).unwrap();
    assert_eq!(form(light.field_at(0x58).unwrap()), Some(FieldView::Rgb));
    let Kind::Block(child) = &light.field_at(0xcc).unwrap().kind else { panic!("colour animation") };
    assert_eq!(child.field_at(0).unwrap().view, Some(FieldView::Function));
}
