//! The paint document over invented pixels (no game data): a stroke changes
//! the texels the arithmetic says, undo restores them, and a `raw` patch
//! with its source PNG comes back bit for bit.
use content::package::Maps;

use super::*;
use crate::patches::{self, Patch, RawOp};

/// An opaque ramp: texel (x, y) of a `w` x `h` image.
fn ramp(w: u32, h: u32) -> Vec<u8> {
    let mut v = Vec::new();
    for y in 0..h {
        for x in 0..w {
            v.extend([(x * 16) as u8, (y * 16) as u8, (x + y) as u8, 255]);
        }
    }
    v
}

fn at(rgba: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

fn doc() -> Doc {
    Doc::new(8, 8, ramp(8, 8)).unwrap()
}

#[test]
fn a_stroke_changes_the_texels_its_cover_says_and_no_others() {
    let mut d = doc();
    let layer = d.add_layer("paint");
    let brush = Brush {
        size: 1.0,
        hardness: 1.0,
        color: [10, 20, 30, 255],
    };
    // A one-pixel brush at the centre of texel (3, 4) paints that texel.
    let n = d.stroke(layer, Tool::Brush, &brush, &[[3.5, 4.5]]).unwrap();
    assert_eq!(n, 1);
    let c = d.composite();
    assert_eq!(at(&c, 8, 3, 4), [10, 20, 30, 255]);
    let base = ramp(8, 8);
    for y in 0..8 {
        for x in 0..8 {
            if (x, y) != (3, 4) {
                assert_eq!(at(&c, 8, x, y), at(&base, 8, x, y), "({x}, {y})");
            }
        }
    }
    // The image under the paint layer is untouched.
    assert_eq!(d.layers()[0].rgba(), base);
}

#[test]
fn a_half_transparent_stroke_blends_over_what_is_under_it() {
    let mut d = doc();
    let brush = Brush {
        size: 1.0,
        hardness: 1.0,
        color: [200, 0, 0, 128],
    };
    d.stroke(0, Tool::Brush, &brush, &[[0.5, 0.5]]).unwrap();
    let want = over([0, 0, 0, 255], [200, 0, 0, 128], 1.0);
    assert_eq!(at(&d.layers()[0].rgba(), 8, 0, 0), want);
    assert_eq!(want[3], 255);
    assert_eq!(want[0], 100);
}

#[test]
fn erase_clears_alpha_and_undo_and_redo_swap_the_texels() {
    let mut d = doc();
    let layer = d.add_layer("paint");
    let brush = Brush {
        size: 3.0,
        hardness: 1.0,
        color: [255, 0, 0, 255],
    };
    d.stroke(layer, Tool::Brush, &brush, &[[2.5, 2.5], [5.5, 2.5]]).unwrap();
    let painted = d.composite();
    let erased = d.stroke(layer, Tool::Erase, &brush, &[[2.5, 2.5]]).unwrap();
    assert!(erased > 0);
    assert_ne!(d.composite(), painted);
    assert_eq!(d.undo(), Some("pixels"));
    assert_eq!(d.composite(), painted);
    assert_eq!(d.redo(), Some("pixels"));
    assert_ne!(d.composite(), painted);
    // Undo past the layer's creation takes the layer away.
    d.undo();
    d.undo();
    d.undo();
    assert_eq!(d.layers().len(), 1);
    assert_eq!(d.composite(), ramp(8, 8));
}

#[test]
fn fill_floods_the_connected_texels_within_the_tolerance() {
    let mut d = Doc::new(4, 4, [0, 0, 0, 255].repeat(16)).unwrap();
    let wall = Brush {
        size: 1.0,
        hardness: 1.0,
        color: [255, 255, 255, 255],
    };
    // A white wall down column 2 splits the image in two.
    d.stroke(0, Tool::Brush, &wall, &[[2.5, 0.5], [2.5, 3.5]]).unwrap();
    let n = d.fill(0, [0, 0], [9, 9, 9, 255], 0).unwrap();
    assert_eq!(n, 8, "the two columns left of the wall");
    assert_eq!(d.pick([1, 3]).unwrap(), [9, 9, 9, 255]);
    assert_eq!(d.pick([3, 0]).unwrap(), [0, 0, 0, 255]);
    assert_eq!(d.pick([2, 2]).unwrap(), [255, 255, 255, 255]);
    assert!(d.fill(0, [4, 0], [0; 4], 0).is_err());
}

#[test]
fn mips_halve_down_to_one_texel_and_average_the_four_above() {
    let d = Doc::new(4, 2, ramp(4, 2)).unwrap();
    let m = d.mips();
    assert_eq!(m.iter().map(|m| (m.width, m.height)).collect::<Vec<_>>(), [(4, 2), (2, 1), (1, 1)]);
    let a = at(&ramp(4, 2), 4, 0, 0);
    let b = at(&ramp(4, 2), 4, 1, 0);
    let c = at(&ramp(4, 2), 4, 0, 1);
    let e = at(&ramp(4, 2), 4, 1, 1);
    for k in 0..4 {
        let s = u32::from(a[k]) + u32::from(b[k]) + u32::from(c[k]) + u32::from(e[k]);
        assert_eq!(u32::from(m[1].rgba[k]), (s + 2) / 4);
    }
}

#[test]
fn resize_and_format_are_steps_and_a_bad_format_is_refused() {
    let mut d = doc();
    d.resize(16, 4).unwrap();
    assert_eq!((d.width(), d.height()), (16, 4));
    assert_eq!(d.layers()[0].rgba().len(), 16 * 4 * 4);
    d.set_format("DXT5").unwrap();
    assert_eq!(d.format(), "dxt5");
    assert!(d.set_format("p8").is_err());
    d.undo();
    d.undo();
    assert_eq!((d.width(), d.height(), d.format()), (8, 8, "argb8888"));
    assert!(d.resize(0, 4).is_err());
}

#[test]
fn an_imported_png_is_the_image_or_a_layer() {
    let png = encode_png(2, 2, &[1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255]).unwrap();
    let mut d = doc();
    d.import_base(&png).unwrap();
    assert_eq!((d.width(), d.height()), (2, 2));
    assert_eq!(at(&d.layers()[0].rgba(), 2, 1, 1), [10, 11, 12, 255]);
    let l = d.import_layer("art", &png).unwrap();
    assert_eq!(l, 1);
    assert_eq!(d.composite(), d.layers()[1].rgba());
    d.set_visible(1, false).unwrap();
    assert_eq!(d.composite(), d.layers()[0].rgba());
}

#[test]
fn a_raw_patch_and_its_source_round_trip_bit_for_bit() {
    let mut d = doc();
    let layer = d.add_layer("paint");
    let brush = Brush {
        size: 4.0,
        hardness: 0.5,
        color: [12, 200, 99, 180],
    };
    d.stroke(layer, Tool::Brush, &brush, &[[1.5, 1.5], [6.0, 5.0]]).unwrap();
    let flat = d.composite();

    // The source PNG decodes to the composite exactly.
    let png = d.png().unwrap();
    let back = crate::bitmap::decode(&png).unwrap();
    assert_eq!((u32::from(back.width), u32::from(back.height)), (8, 8));
    assert_eq!(back.rgba, flat);

    // The saved files open again as the same layers, and the same composite.
    let files: std::collections::BTreeMap<String, Vec<u8>> = d.files("crate_diffuse").unwrap().into_iter().collect();
    assert_eq!(files["sources/crate_diffuse.png"], png);
    let read = |p: &str| files.get(p).cloned();
    let again = Doc::load("crate_diffuse", &read).unwrap().unwrap();
    assert_eq!(again.layers(), d.layers());
    assert_eq!(again.composite(), flat);
    assert_eq!(again.format(), d.format());

    // The patch that names the source goes through patches.yaml unchanged.
    let tag = "bitm:objects\\gear\\crate_diffuse";
    let p = Patch {
        id: "p-0001".into(),
        label: None,
        tag: tag.into(),
        maps: Maps::default(),
        on: true,
        block: Vec::new(),
        set: Vec::new(),
        raw: Some(RawOp {
            image: Some(0),
            source: source_path(&name_of(tag)),
            inputs: vec!["sources/crate_diffuse.copy1.png".into()],
            was: Some("9b1e".into()),
        }),
        new: None,
        take: None,
    };
    assert_eq!(p.op().unwrap(), patches::OpKind::Raw);
    let text = patches::text(std::slice::from_ref(&p)).unwrap();
    let parsed = patches::parse(&text).unwrap();
    assert_eq!(parsed[0].raw, p.raw);
    assert_eq!(parsed[0].raw.as_ref().unwrap().source, "sources/crate_diffuse.png");
}

#[test]
fn a_tag_names_its_document_by_the_last_part_of_its_path() {
    assert_eq!(name_of("bitm:objects\\gear\\crate diffuse"), "crate_diffuse");
    assert_eq!(name_of("bitm:a/b/c"), "c");
}

#[test]
fn pixels_save_keeps_history_and_tracks_the_saved_branch() {
    let mut d = doc();
    assert!(!d.is_edited());
    d.add_layer("ink");
    d.resize(4, 4).unwrap();
    d.undo();
    d.mark_saved();
    assert_eq!((d.undo_len(), d.redo_len()), (1, 1));
    assert!(!d.is_edited());
    d.redo();
    assert!(d.is_edited());
    d.undo();
    assert!(!d.is_edited());
    d.undo();
    assert!(d.is_edited());
    d.add_layer("another layer");
    assert!(d.is_edited(), "this branch never contained the saved layer");
    assert_eq!(d.redo_len(), 0);

    let png = encode_png(8, 8, &ramp(8, 8)).unwrap();
    let mut imported = Doc::from_png(&png).unwrap();
    assert!(imported.is_edited());
    imported.mark_saved();
    assert!(!imported.is_edited());
}

#[test]
fn a_layers_settings_and_its_mask_come_back_from_the_files() {
    let mut d = doc();
    let plain: std::collections::BTreeMap<String, Vec<u8>> = d.files("sign").unwrap().into_iter().collect();
    let side = String::from_utf8(plain["sources/sign.pixels.json"].clone()).unwrap();
    assert!(!side.contains("opacity") && !side.contains("mask"), "what is as it starts is not written: {side}");
    let layer = d.add_layer("dirt");
    let id = d.layers()[layer].id;
    let p = d.picture_mut();
    for change in [Change::Opacity(0.5), Change::Blend(BlendMode::Multiply), Change::LockAlpha(true)] {
        p.set(id, change).unwrap();
    }
    p.add_mask(id, bitmap_edit::MaskStart::HideAll).unwrap();
    p.enable_mask(id, false).unwrap();
    let files: std::collections::BTreeMap<String, Vec<u8>> = d.files("sign").unwrap().into_iter().collect();
    let back = Doc::load("sign", &|p: &str| files.get(p).cloned()).unwrap().unwrap();
    let l = &back.layers()[layer];
    assert_eq!((l.opacity, l.blend, l.lock_alpha), (0.5, BlendMode::Multiply, true));
    let mask = l.mask.as_ref().unwrap();
    assert!(!mask.enabled && mask.cover.is_empty());
    assert!(!back.is_edited());
}

/// Paint pressed into bumps comes back pressed in, and paint does not.
#[test]
fn relief_stays_relief_in_the_package() {
    let mut d = doc();
    d.picture_mut().set_reliefs(true);
    d.add_layer("dent");
    let paint = d.picture_mut().add_layer("paint", Place::Top).unwrap();
    d.picture_mut().set(paint, Change::Relief(false)).unwrap();
    let files = d.files("p").unwrap();
    let read = |p: &str| files.iter().find(|(f, _)| f == p).map(|(_, b)| b.clone());
    let back = Doc::load("p", &read).unwrap().unwrap();
    assert_eq!(back.layers().iter().map(|l| l.relief).collect::<Vec<_>>(), [false, true, false]);
}

/// A stripe laid on a model comes back as one that can be laid again.
#[test]
fn a_stripe_stays_a_stripe_in_the_package() {
    use bitmap_edit::{Around, MeshFace, MeshMap};
    let face = MeshFace {
        corners: [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        uv: [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
    };
    let map = MeshMap::new(&[face], 8, 8, 0).unwrap();
    let stripe = Stripe {
        around: Around::Round,
        along: [1.0, 0.0, 0.0],
        facing: [0.0, 0.0, 1.0],
        bands: vec![0.25],
        wide: 0.25,
        edge: 0.0,
        colour: [9, 8, 7, 255],
        wear: 0.5,
        skips: vec!["grip".into()],
    };
    let mut d = doc();
    d.picture_mut().add_stripe("Stripe", &stripe, &map, &[], Place::Top).unwrap();
    let files = d.files("skin").unwrap();
    let read = |name: &str| files.iter().find(|(f, _)| f == name).map(|(_, b)| b.clone());
    let back = Doc::load("skin", &read).unwrap().unwrap();
    assert_eq!(back.layers()[1].stripe, Some(stripe));
    assert_eq!(back.composite(), d.composite());
}
