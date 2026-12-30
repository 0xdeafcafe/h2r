//! `pixels.*` over an invented 4 x 4 ramp and an empty local package (no
//! game data): a stroke changes the texels the arithmetic says, undo puts
//! them back, the mips are the means of four, and a save writes a `raw`
//! patch whose source PNG comes back bit for bit.

use bitmap_edit::{Change, LayerId, Rect};

use super::*;

const TAG: &str = "bitm:ui\\test\\pixels";

/// An opaque 4 x 4 ramp: texel (x, y) is (x * 60, y * 60, 7).
fn ramp() -> Vec<u8> {
    let mut v = Vec::new();
    for y in 0..4u32 {
        for x in 0..4u32 {
            v.extend([(x * 60) as u8, (y * 60) as u8, 7, 255]);
        }
    }
    v
}

fn hex(c: [u8; 4]) -> String {
    format!("#{:02x}{:02x}{:02x}{:02x}", c[0], c[1], c[2], c[3])
}

/// The package `mine` and the ramp as `out/pixels.png`.
pub(super) fn files(t: &Temp) {
    import_tests::package(&t.path("data/packages/mine"), "mine");
    std::fs::create_dir_all(t.path("out")).unwrap();
    let png = ::workspace::pixels::Doc::new(4, 4, ramp()).unwrap().png().unwrap();
    std::fs::write(t.path("out/pixels.png"), png).unwrap();
}

/// What a method's example needs: the package, the PNG, and for all but
/// the import the document opened from it.
pub(super) fn setup(api: &mut Api, app: &mut App, t: &Temp, name: &str) {
    files(t);
    if name == m::PIXELS_RENAME || name == m::PIXELS_KEEP {
        // A picture that the package adds itself.
        let doc = app.own_picture_new("mine", r"textures\moss", (4, 4), &[9; 64]).unwrap();
        app.own_picture_show(doc).unwrap();
    } else if name != m::PIXELS_IMPORT {
        call(api, app, m::PIXELS_IMPORT, json!({"tag": TAG, "file": t.path("out/pixels.png").display().to_string()}));
    }
}

fn opened(name: &str) -> (Temp, App, Api) {
    let t = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    setup(&mut api, &mut app, &t, "start");
    (t, app, api)
}

fn brush(api: &mut Api, app: &mut App, p: Value) -> Value {
    let mut p = p;
    p["op"] = json!("brush");
    p["size"] = json!(1);
    p["hardness"] = json!(1);
    call(api, app, m::PIXELS_STROKE, p)
}

#[test]
fn import_opens_the_png_as_the_image() {
    let t = Temp::new("pixels-import");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    files(&t);
    let v = call(
        &mut api,
        &mut app,
        m::PIXELS_IMPORT,
        json!({"tag": TAG, "file": t.path("out/pixels.png").display().to_string()}),
    );
    assert_eq!((v["width"].as_u64(), v["height"].as_u64()), (Some(4), Some(4)));
    assert_eq!(v["layers"].as_array().unwrap().len(), 1);
    assert_eq!(v["live"], false, "no map is open: the edits reload");
    // A second PNG as a layer.
    let l = call(
        &mut api,
        &mut app,
        m::PIXELS_IMPORT,
        json!({"tag": TAG, "file": t.path("out/pixels.png").display().to_string(), "layer": "art"}),
    );
    assert_eq!(l["layers"].as_array().unwrap().len(), 2);
    assert_eq!(l["layer"], 1);
    assert_eq!(
        code_of(api.call(&mut app, m::PIXELS_IMPORT, json!({"tag": TAG, "file": t.path("nope.png").display().to_string()}))),
        code::INVALID_PARAMS
    );
}

#[test]
fn a_stroke_changes_the_expected_texels_and_undo_puts_them_back() {
    let (_t, mut app, mut api) = opened("pixels-stroke");
    let v = brush(
        &mut api,
        &mut app,
        json!({"points": [[1.5, 1.5], [2.5, 1.5]], "color": "#ff0000", "read": [[0, 0], [1, 1], [2, 1], [3, 1], [1, 2]]}),
    );
    assert_eq!(v["changed"], 2);
    let at = |i: usize| v["texels"][i]["rgba"].as_str().unwrap().to_owned();
    let base = ramp();
    let was = |x: usize, y: usize| {
        let i = (y * 4 + x) * 4;
        hex([base[i], base[i + 1], base[i + 2], base[i + 3]])
    };
    assert_eq!(at(0), was(0, 0));
    assert_eq!(at(1), "#ff0000ff");
    assert_eq!(at(2), "#ff0000ff");
    assert_eq!(at(3), was(3, 1));
    assert_eq!(at(4), was(1, 2));
    assert_eq!(v["history"]["undo"], 1);

    let u = call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "undo", "read": [[1, 1], [2, 1]]}));
    assert_eq!(u["texels"][0]["rgba"], json!(was(1, 1)));
    assert_eq!(u["texels"][1]["rgba"], json!(was(2, 1)));
    let r = call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "redo", "read": [[1, 1]]}));
    assert_eq!(r["texels"][0]["rgba"], "#ff0000ff");

    // A layer takes paint without touching the image; hiding it shows the image.
    call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "layer.add", "name": "paint"}));
    let p = brush(&mut api, &mut app, json!({"points": [[0.5, 0.5]], "color": [0, 255, 0], "read": [[0, 0]]}));
    assert_eq!(p["layer"], 1);
    assert_eq!(p["texels"][0]["rgba"], "#00ff00ff");
    let h = call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "layer.hide", "layer": 1, "read": [[0, 0]]}));
    assert_eq!(h["texels"][0]["rgba"], json!(was(0, 0)));

    // A fill and the picker.
    let f = call(
        &mut api,
        &mut app,
        m::PIXELS_STROKE,
        json!({"op": "fill", "layer": 1, "at": [3, 3], "color": "#0000ff", "read": [[3, 3]]}),
    );
    // The 15 clear texels of the layer: its one painted texel stops the flood.
    assert_eq!(f["changed"], 15);
    let k = call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "pick", "layer": 0, "at": [1, 1]}));
    assert_eq!(k["color"], json!([255, 0, 0, 255]));
}

#[test]
fn a_layer_is_set_moved_joined_and_masked_one_step_each() {
    let (_t, mut app, mut api) = opened("pixels-layer");
    call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "layer.add", "name": "ink"}));
    call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "layer.add", "name": "dirt"}));
    let v = call(&mut api, &mut app, m::PIXELS_LAYER, json!({"op": "set", "layer": 1, "opacity": 0.5, "mix": "Multiply"}));
    assert_eq!((&v["layers"][1]["opacity"], &v["layers"][1]["mix"]), (&json!(0.5), &json!("multiply")));
    assert_eq!(v["history"]["undo"], 4, "two layers and two settings");
    let v = call(&mut api, &mut app, m::PIXELS_LAYER, json!({"op": "move", "layer": 1, "to": 2}));
    assert_eq!((&v["layers"][2]["name"], &v["layer"]), (&json!("ink"), &json!(2)));
    let v = call(&mut api, &mut app, m::PIXELS_LAYER, json!({"op": "mask", "hide": true}));
    assert_eq!(v["layers"][2]["mask"], true);
    call(&mut api, &mut app, m::PIXELS_LAYER, json!({"op": "unmask"}));
    let v = call(&mut api, &mut app, m::PIXELS_LAYER, json!({"op": "join"}));
    assert_eq!((v["layers"].as_array().unwrap().len(), &v["layer"]), (2, &json!(1)));
    let v = call(&mut api, &mut app, m::PIXELS_LAYER, json!({"apart": true}));
    assert_eq!(v["apart"], true);
    let undone = call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "undo"}));
    assert_eq!(undone["changed"], 1);
    assert_eq!(call(&mut api, &mut app, m::PIXELS_LAYER, json!({}))["apart"], false);
    for p in [json!({"op": "join", "layer": 0}), json!({"op": "set"}), json!({"op": "set", "mix": "nope"}), json!({"layer": 9})] {
        assert_eq!(code_of(api.call(&mut app, m::PIXELS_LAYER, p.clone())), code::INVALID_PARAMS, "{p}");
    }
}

/// A drag's edits are one step, and one that puts back what was there is none.
#[test]
fn the_edits_of_one_drag_are_one_step() {
    let (_t, mut app, _api) = opened("pixels-run");
    let id = app.pixels_doc().unwrap().layers()[0].id;
    let steps = |app: &mut App| app.pixels_doc().unwrap().undo_len();
    let opacity = |app: &mut App| app.pixels_doc().unwrap().layers()[0].opacity;
    for v in [0.9, 0.6, 0.3] {
        app.picture_edit(Some(7), |d| d.set(id, Change::Opacity(v))).unwrap();
    }
    assert_eq!((steps(&mut app), opacity(&mut app)), (1, 0.3));
    app.picture_edit(Some(7), |d| d.set(id, Change::Opacity(1.0))).unwrap();
    assert_eq!((steps(&mut app), opacity(&mut app)), (0, 1.0));
    app.picture_edit(Some(7), |d| d.set(id, Change::Opacity(0.5))).unwrap();
    app.picture_edit(Some(8), |d| d.set(id, Change::Opacity(0.4))).unwrap();
    assert_eq!(steps(&mut app), 2);
    assert!(app.pixels_undo(false).unwrap());
    assert_eq!(opacity(&mut app), 0.5);
}

#[test]
fn refusals_name_what_is_wrong() {
    let t = Temp::new("pixels-refuse");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    assert_eq!(code_of(api.call(&mut app, m::PIXELS_STROKE, json!({"op": "undo"}))), code::NO_DOCUMENT);
    assert_eq!(code_of(api.call(&mut app, m::PIXELS_MIPS, json!({}))), code::NO_DOCUMENT);
    let (_t, mut app, mut api) = opened("pixels-refuse-open");
    for p in [
        json!({"op": "brush", "points": [[1, 1]], "color": "red"}),
        json!({"op": "brush", "points": []}),
        json!({"op": "fill", "at": [9, 9], "color": "#ffffff"}),
        json!({"op": "spin"}),
        json!({"op": "layer.remove", "layer": 0}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::PIXELS_STROKE, p.clone())), code::INVALID_PARAMS, "{p}");
    }
}

/// A compressed picture's copies under one block of 4 by 4 are refused with
/// the words its list has, and those of one that is kept whole are painted.
#[test]
fn a_stroke_under_one_block_of_a_compressed_picture_is_refused() {
    let t = Temp::new("pixels-blocks");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    setup(&mut api, &mut app, &t, m::PIXELS_KEEP);
    let moss = r"bitm:halo2\user\mine-00000001\textures\moss";
    let v = call(&mut api, &mut app, m::PIXELS_IMPORT, json!({"tag": moss}));
    assert_eq!((&v["copies"], &v["copies_kept"], &v["note"]), (&json!(3), &json!(1), &Value::Null));
    let stroke = json!({"tag": moss, "copy": 1, "op": "brush", "points": [[0.5, 0.5]], "size": 1, "color": "#ff0000"});
    let e = api.call(&mut app, m::PIXELS_STROKE, stroke.clone()).unwrap_err();
    assert_eq!((e.code, e.message.as_str()), (code::INVALID_PARAMS, crate::app::picture_copies::UNDER_A_BLOCK));

    call(&mut api, &mut app, m::PIXELS_KEEP, json!({"format": "argb8888", "copies": true}));
    let v = call(&mut api, &mut app, m::PIXELS_STROKE, stroke);
    assert_eq!((&v["copy"], &v["copies_kept"]), (&json!(1), &json!(3)));
}

#[test]
fn mips_are_the_means_of_four_and_a_resize_reloads() {
    let (_t, mut app, mut api) = opened("pixels-mips");
    let v = call(&mut api, &mut app, m::PIXELS_MIPS, json!({"level": 1}));
    assert_eq!(v["levels"].as_array().unwrap().len(), 3);
    assert_eq!(v["effect"], "live");
    let base = ramp();
    let mean = |x0: usize, y0: usize, k: usize| {
        let s: u32 = [(0, 0), (1, 0), (0, 1), (1, 1)]
            .iter()
            .map(|(dx, dy)| u32::from(base[((y0 + dy) * 4 + x0 + dx) * 4 + k]))
            .sum();
        ((s + 2) / 4) as u8
    };
    let want = hex([mean(0, 0, 0), mean(0, 0, 1), mean(0, 0, 2), 255]);
    assert_eq!(v["levels"][1]["first"], json!(want));
    assert!(v["rgba"].as_str().unwrap().starts_with(&want));
    assert_eq!(v["rgba"].as_str().unwrap().len(), 4 * 9);

    let r = call(&mut api, &mut app, m::PIXELS_MIPS, json!({"size": [8, 8], "format": "dxt1"}));
    assert_eq!((r["width"].as_u64(), r["format"].as_str()), (Some(8), Some("dxt1")));
    assert_eq!(r["effect"], "reload");
    assert_eq!(r["levels"].as_array().unwrap().len(), 4);
    assert_eq!(code_of(api.call(&mut app, m::PIXELS_MIPS, json!({"format": "p8"}))), code::INVALID_PARAMS);
}

#[test]
fn a_saved_raw_patch_and_its_png_round_trip_bit_for_bit() {
    let (t, mut app, mut api) = opened("pixels-save");
    call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "layer.add", "name": "paint"}));
    brush(
        &mut api,
        &mut app,
        json!({"points": [[0.5, 0.5], [3.5, 3.5]], "color": [10, 200, 90, 180], "size": 2, "hardness": 0.5}),
    );
    let composite = {
        let d = app.pixels_doc().unwrap();
        d.composite()
    };
    let s = call(&mut api, &mut app, m::PIXELS_SAVE, json!({"package": "mine"}));
    assert_eq!(s["package"], "mine");
    assert_eq!(s["patch"], "p-0001");
    assert_eq!(s["source"], "sources/pixels.png");

    // The source is the composite, texel for texel, and its hash is the one answered.
    let png = std::fs::read(t.path("data/packages/mine/sources/pixels.png")).unwrap();
    let doc = ::workspace::pixels::Doc::from_png(&png).unwrap();
    assert_eq!(doc.layers()[0].rgba(), composite);
    assert_eq!(png, app.pixels_doc().unwrap().png().unwrap());

    // The patch is in the package's list with the source the PNG is at.
    let list = ::workspace::patches::parse(
        &std::fs::read_to_string(t.path("data/packages/mine/patches.yaml")).unwrap(),
    )
    .unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].tag, TAG);
    assert_eq!(list[0].op().unwrap(), ::workspace::patches::OpKind::Raw);
    assert_eq!(list[0].raw.as_ref().unwrap().source, "sources/pixels.png");

    // Saving again updates the patch rather than adding another.
    let again = call(&mut api, &mut app, m::PIXELS_SAVE, json!({"package": "mine"}));
    assert_eq!(again["patch"], "p-0001");
    assert_eq!(again["sha"], s["sha"]);

    // A fresh Studio opens the saved layers: the same composite, two layers.
    let mut app2 = App::new();
    app2.set_data_root(t.path("data"));
    let mut api2 = Api::new();
    let v = call(&mut api2, &mut app2, m::PIXELS_IMPORT, json!({"tag": TAG, "package": "mine"}));
    assert_eq!(v["layers"].as_array().unwrap().len(), 2);
    assert_eq!(app2.pixels_doc().unwrap().composite(), composite);
    assert_eq!(app2.pixels_doc().unwrap().png().unwrap(), png);
}

#[test]
fn what_the_page_shows_is_picked_and_read_back() {
    let (_t, mut app, mut api) = opened("pixels-view");
    let usual = call(&mut api, &mut app, m::PIXELS_VIEW, json!({}));
    assert_eq!((&usual["tag"], &usual["view"], &usual["look"], &usual["side"]), (&json!(TAG), &json!("paint"), &json!("own"), &json!("three_quarter")));
    assert_eq!(usual["in_front"], false, "no window draws it here");

    let v = call(&mut api, &mut app, m::PIXELS_VIEW, json!({"view": "wrap", "look": "stretch", "subject": "cube", "side": "left", "zoom": 0.5}));
    assert_eq!((&v["view"], &v["look"], &v["side"], &v["zoom"]), (&json!("wrap"), &json!("stretch"), &json!("left"), &json!(0.5)));
    assert_eq!((&usual["sides"], &v["sides"]), (&json!("flat"), &json!("both")));
    assert_eq!(v["subject"], json!({"kind": "shape", "shape": "cube"}));
    assert_eq!(call(&mut api, &mut app, m::PIXELS_VIEW, json!({})), v, "and it stays so");
    let turned = call(&mut api, &mut app, m::PIXELS_VIEW, json!({"yaw": 2.0, "pitch": 9.0}));
    assert_eq!((&turned["side"], &turned["yaw"], &turned["pitch"], &turned["zoom"]), (&Value::Null, &json!(2.0), &json!(1.5), &json!(0.5)));

    // One that is not known is refused, and changes nothing beside it.
    for (bad, says) in [
        (json!({"view": "make", "look": "squares"}), "checker"),
        (json!({"view": "form"}), "paint, wrap or make"),
        (json!({"view": "make", "side": "inside"}), "three_quarter"),
        (json!({"view": "make", "sides": "both"}), "Make has the picture alone"),
        (json!({"sides": "left"}), "flat, both or model"),
        (json!({"tag": "bitm:not\\here", "view": "make"}), "not in the open map"),
        (json!({"subject": "weap:not\\here", "view": "make"}), "a user of the bitmap"),
    ] {
        let e = api.call(&mut app, m::PIXELS_VIEW, bad.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{bad}");
        assert!(e.message.contains(says), "{bad}: {}", e.message);
    }
    assert_eq!(call(&mut api, &mut app, m::PIXELS_VIEW, json!({})), turned);

    // Paint and Wrap each keep the sides they were given.
    let sides = |v: Value| v["sides"].clone();
    assert_eq!(sides(call(&mut api, &mut app, m::PIXELS_VIEW, json!({"view": "paint", "sides": "model"}))), "model");
    assert_eq!(sides(call(&mut api, &mut app, m::PIXELS_VIEW, json!({"view": "wrap"}))), "both");
    assert_eq!(sides(call(&mut api, &mut app, m::PIXELS_VIEW, json!({"view": "paint"}))), "model");
}

/// On the flat sheet, 4 metres of it to a unit, which has the 4 by 4 picture
/// twice each way.
#[test]
fn a_stripe_is_laid_moved_and_painted_over() {
    let (_t, mut app, mut api) = opened("pixels-stripe");
    let none = call(&mut api, &mut app, m::PIXELS_STRIPE, json!({"subject": "plane"}));
    assert_eq!((&none["stripe"], &none["parts"], &none["faces"]), (&Value::Null, &json!([]), &json!(0)));
    assert!((none["long"].as_f64().unwrap() - 304.8).abs() < 1e-2);

    let was = app.pixels.canvas().unwrap().to_rgba();
    let v = call(&mut api, &mut app, m::PIXELS_STRIPE, json!({"op": "put", "bands": [0.25], "wide": 76.2, "color": "#ff0000", "name": "Band"}));
    assert_eq!((&v["layer"], &v["layers"][1]["name"]), (&json!(1), &json!("Band")));
    assert_eq!((&v["faces"], &v["pieces"], &v["stripe"]["around"]), (&json!(2), &json!(1), &json!("round")));
    // A quarter of the sheet is half of the picture, from a quarter of it.
    let red = |app: &App| {
        let c = app.pixels.canvas().unwrap();
        (0..4).map(|x| c.pixel(x, 0) == [255, 0, 0, 255]).collect::<Vec<_>>()
    };
    assert_eq!(red(&app), [false, true, true, false]);

    let v = call(&mut api, &mut app, m::PIXELS_STRIPE, json!({"op": "set", "bands": [0.5]}));
    assert!((v["stripe"]["wide"].as_f64().unwrap() - 76.2).abs() < 1e-2, "the rest stays");
    assert_eq!(red(&app), [true, false, false, true]);
    let v = call(&mut api, &mut app, m::PIXELS_STRIPE, json!({"op": "set", "at": [2.0, 2.0], "around": "flat", "along": "y"}));
    assert_eq!((&v["stripe"]["along"], &v["stripe"]["around"]), (&json!([0.0, 1.0, 0.0]), &json!("flat")));
    let undone = call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "undo"}));
    assert_eq!(undone["changed"], 1);
    assert_eq!(red(&app), [true, false, false, true], "each is a step");

    for (bad, says) in [
        (json!({"op": "lay"}), "read, put or set"),
        (json!({"op": "put"}), "`bands` or `at`"),
        (json!({"op": "put", "bands": [1.5]}), "0 to 1"),
        (json!({"op": "put", "bands": [0.5], "wide": 0}), "wider than nothing"),
        (json!({"op": "put", "bands": [0.5], "skips": ["grip"]}), "piece <n>"),
        (json!({"op": "set", "layer": 0, "wide": 3}), "is no stripe"),
        (json!({"op": "set", "layer": 1, "around": "about"}), "flat, round or through"),
    ] {
        let e = api.call(&mut app, m::PIXELS_STRIPE, bad.clone()).unwrap_err();
        assert!(e.message.contains(says), "{bad}: {}", e.message);
    }

    // It is pixels once something else paints on it.
    brush(&mut api, &mut app, json!({"points": [[1.5, 1.5]], "color": "#00ff00", "layer": 1}));
    assert_eq!(call(&mut api, &mut app, m::PIXELS_STRIPE, json!({"layer": 1}))["stripe"], Value::Null);
    while call(&mut api, &mut app, m::PIXELS_STRIPE, json!({}))["history"]["undo"] != none["history"]["undo"] {
        assert_eq!(call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "undo"}))["changed"], 1);
    }
    assert_eq!(app.pixels.canvas().unwrap().to_rgba(), was);
}

#[test]
fn the_preview_wraps_the_document_on_a_shape_and_follows_a_stroke() {
    let (t, mut app, mut api) = opened("pixels-preview");
    // No map is open: no users, so the first subject is the plane.
    let v = call(&mut api, &mut app, m::BITMAP_PREVIEW, json!({"size": [96, 72]}));
    assert_eq!(v["subject"], json!({"kind": "shape", "shape": "plane"}));
    assert_eq!(v["users"], json!([]));
    assert_eq!(v["shapes"], json!(["sphere", "cube", "plane"]));
    assert_eq!((v["width"].as_u64(), v["height"].as_u64()), (Some(96), Some(72)));
    assert!(v["painted"].as_u64().unwrap() > 0);
    assert_eq!(v["painted"], v["triangles"], "every face of a shape shows the bitmap");
    assert!(v["covered"].as_u64().unwrap() > 96 * 72 / 10, "the plane fills the picture");

    // The cube, written as a PNG.
    let out = t.path("out/cube.png").display().to_string();
    let c = call(&mut api, &mut app, m::BITMAP_PREVIEW, json!({"subject": "cube", "size": [96, 72], "out": out}));
    assert_eq!(c["subject"]["shape"], "cube");
    assert_eq!(c["triangles"], 12);
    let png = std::fs::read(&out).unwrap();
    assert_eq!(&png[1..4], b"PNG");
    assert_ne!(c["sha"], v["sha"]);

    // The same call draws the same picture; a stroke changes it.
    let again = call(&mut api, &mut app, m::BITMAP_PREVIEW, json!({"size": [96, 72]}));
    assert_eq!(again["sha"], c["sha"], "the pick stays the cube and the picture is the cache's");
    call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "fill", "at": [0, 0], "color": "#ff00ff", "tolerance": 255}));
    let painted = call(&mut api, &mut app, m::BITMAP_PREVIEW, json!({"size": [96, 72]}));
    assert_ne!(painted["sha"], c["sha"], "the edit shows on the cube");

    // A turn of the camera draws it again.
    let turned = call(&mut api, &mut app, m::BITMAP_PREVIEW, json!({"yaw": 2.0, "size": [96, 72]}));
    assert_ne!(turned["sha"], painted["sha"]);

    // `first` with no users is the plane again; an unknown subject is refused by name.
    let first = call(&mut api, &mut app, m::BITMAP_PREVIEW, json!({"subject": "first", "size": [96, 72]}));
    assert_eq!(first["subject"]["shape"], "plane");
    for p in [json!({"subject": "weap:objects\\weapons\\nope"}), json!({"size": [4, 4]})] {
        assert_eq!(code_of(api.call(&mut app, m::BITMAP_PREVIEW, p.clone())), code::INVALID_PARAMS, "{p}");
    }
}

#[test]
fn the_preview_shades_the_draft_in_its_slot_and_says_what_it_is_not() {
    let (_t, mut app, mut api) = opened("pixels-preview-shaded");
    let size = json!([96, 72]);
    let mapping = call(&mut api, &mut app, m::BITMAP_PREVIEW, json!({"subject": "cube", "size": size}));
    assert_eq!((mapping["mode"].as_str(), mapping["renderer"].as_str()), (Some("mapping"), Some("cpu-mapping")), "Mapping stays the default");
    assert_eq!(mapping["rendered"]["available"], false);
    assert!(mapping["rendered"]["why"].as_str().is_some_and(|w| w.contains("level")), "{mapping}");
    // Asked for the game's all the same, it is the bench's, with why.
    let game = call(&mut api, &mut app, m::BITMAP_PREVIEW, json!({"mode": "game", "seconds": 2, "size": size}));
    assert_eq!((&game["mode"], &game["sha"], &game["seconds"]), (&json!("mapping"), &mapping["sha"], &Value::Null));
    assert_eq!(game["rendered"], mapping["rendered"]);
    // No map: the slot is read from the name, and this one reads as a base map.
    assert_eq!(mapping["slot"]["role"], "base");
    assert_eq!(mapping["slot"]["usage"], Value::Null);
    assert_eq!(mapping["slot"]["applied"], true);

    let shaded = call(&mut api, &mut app, m::BITMAP_PREVIEW, json!({"mode": "shaded", "size": size}));
    assert_eq!((shaded["mode"].as_str(), shaded["renderer"].as_str()), (Some("shaded"), Some("cpu-shaded")));
    assert_eq!(shaded["subject"]["shape"], "cube", "the pick stays");
    assert_ne!(shaded["sha"], mapping["sha"], "lit by the key light, not from the eye");
    assert!(shaded["limits"].as_array().is_some_and(|l| l.len() >= 3));
    let again = call(&mut api, &mut app, m::BITMAP_PREVIEW, json!({"size": size}));
    assert_eq!((again["mode"].as_str(), &again["sha"]), (Some("shaded"), &shaded["sha"]), "the mode is the bench's");
    call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "fill", "at": [0, 0], "color": "#00ff00", "tolerance": 255}));
    let painted = call(&mut api, &mut app, m::BITMAP_PREVIEW, json!({"size": size}));
    assert_ne!(painted["sha"], shaded["sha"], "a stroke shows in Shaded too");

    // `from` stands in for the frame chain; with no users it picks nothing,
    // and `auto` leaves the choice to it.
    let from = call(&mut api, &mut app, m::BITMAP_PREVIEW, json!({"subject": "auto", "from": "mode:objects/crate/crate", "size": size}));
    assert_eq!(from["from"], json!(["mode:objects\\crate\\crate"]));
    assert_eq!(from["subject"]["shape"], "plane");
    assert!(from["why"].as_str().is_some_and(|w| w.contains("nothing")));
    for p in [json!({"mode": "rendered"}), json!({"mode": "game", "look": "checker"}), json!({"from": 3})] {
        assert_eq!(code_of(api.call(&mut app, m::BITMAP_PREVIEW, p.clone())), code::INVALID_PARAMS, "{p}");
    }
}

#[test]
fn the_preview_needs_a_document() {
    let t = Temp::new("pixels-preview-none");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    assert_eq!(code_of(api.call(&mut app, m::BITMAP_PREVIEW, json!({}))), code::NO_DOCUMENT);
}

/// The kit's weapon, whose own model is what whoever holds it sees too, in a
/// level with nobody in it.
#[test]
fn what_wears_the_picture_is_seen_every_way_with_the_paint_on_it() {
    const WEAPON: &str = r"objects\weapons\multiplayer\pogo\unsc\pogo_unsc";
    let t = Temp::new("pixels-seen");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    std::fs::create_dir_all(t.path("out")).unwrap();
    super::super::models::tests::open_court(&mut app, &t.path("court.map"), &super::super::models::tests::with_first_person());
    let file = t.path("out/seen.png");
    let ask = json!({"tag": format!("bitm:{WEAPON}"), "size": [96, 64], "out": file});
    let v = call(&mut api, &mut app, m::PIXELS_SEEN, ask.clone());
    assert_eq!((&v["object"], &v["way"]), (&json!(format!("weap:{WEAPON}")), &json!("ground")), "{v}");
    assert_eq!((&v["models"], &v["pictures"]), (&json!(1), &json!(1)));
    let way = |n: usize| v["ways"][n].clone();
    assert_eq!([0, 1, 2, 3].map(|n| way(n)["way"].clone()), ["hands", "held", "ground", "far"]);
    assert_eq!((&way(0)["wears"], &way(0)["at"]), (&json!("same"), &json!([0, 0])));
    assert_eq!((&way(2)["wears"], &way(2)["at"]), (&json!("same"), &json!([100, 0])));
    assert!(way(0)["lacks"].is_string(), "the level has no hands");
    assert!(way(1)["why"].is_string() && way(3)["why"].is_string(), "{v}");
    assert_eq!(v["players"][0]["on"], true);
    let was = std::fs::read(&file).unwrap();

    // Paint that is not saved is on every one of them.
    call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "brush", "points": [[2.0, 2.0]], "size": 400, "hardness": 1, "color": "#ff00ff"}));
    call(&mut api, &mut app, m::PIXELS_SEEN, ask);
    assert_ne!(std::fs::read(&file).unwrap(), was);
    // It has no small copy for the paint to go on too.
    let e = api.call(&mut app, m::PIXELS_SEEN, json!({"paint_far": true}));
    assert_eq!(code_of(e), code::INVALID_PARAMS);

    // One of them is on the page until another thing is.
    let size = json!([96, 72]);
    let ground = call(&mut api, &mut app, m::BITMAP_PREVIEW, json!({"size": size}));
    let hands = call(&mut api, &mut app, m::BITMAP_PREVIEW, json!({"way": "hands", "size": size}));
    assert_eq!((&ground["way"], &hands["way"]), (&json!("ground"), &json!("hands")));
    assert!(hands["sha"] != ground["sha"] && hands["painted"].as_u64() > Some(0));
    assert_eq!(hands["lies"]["faces"], way(0)["faces"]);
    assert_eq!(call(&mut api, &mut app, m::PIXELS_VIEW, json!({}))["way"], "hands");
    assert_eq!(call(&mut api, &mut app, m::PIXELS_VIEW, json!({"subject": "cube"}))["way"], Value::Null);
    assert_eq!(call(&mut api, &mut app, m::PIXELS_VIEW, json!({"way": "ground"}))["way"], "ground");
    for bad in [json!({"way": "held"}), json!({"way": "far"}), json!({"way": "above"}), json!({"player": 9})] {
        assert_eq!(code_of(api.call(&mut app, m::PIXELS_VIEW, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
}

/// All that wears it is named, and any of it is put on the page.
#[test]
fn another_thing_that_wears_the_picture_is_put_on() {
    const WEAPON: &str = r"objects\weapons\multiplayer\pogo\unsc\pogo_unsc";
    const WORN: &str = r"weap:objects\weapons\multiplayer\pogo\unsc\pogo_worn";
    let t = Temp::new("pixels-worn-by");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    super::super::models::tests::open_court(&mut app, &t.path("two.map"), &super::super::models::tests::with_another());
    let v = call(&mut api, &mut app, m::PIXELS_SEEN, json!({"tag": format!("bitm:{WEAPON}")}));
    let is = |v: &Value| -> Vec<(String, bool)> {
        let all = v["worn_by"].as_array().unwrap().iter();
        all.map(|w| (w["name"].as_str().unwrap().to_owned(), w["on"] == true)).collect()
    };
    assert_eq!(is(&v), [("pogo_unsc".to_owned(), true), ("pogo_worn".to_owned(), false)], "{v}");
    let v = call(&mut api, &mut app, m::PIXELS_SEEN, json!({"thing": WORN}));
    assert_eq!((&v["object"], is(&v)[1].1), (&json!(WORN), true), "{v}");
    let e = api.call(&mut app, m::PIXELS_SEEN, json!({"thing": "weap:nobody"}));
    assert_eq!(code_of(e), code::INVALID_PARAMS);

    // The level's floor is worn in one place, and has no ways.
    super::super::models::tests::open_court(&mut app, &t.path("floor.map"), &fixture::fixture_with_glow());
    let v = call(&mut api, &mut app, m::PIXELS_SEEN, json!({"tag": r"bitm:levels\test\bitmaps\floor"}));
    assert_eq!((&v["object"], &v["ways"]), (&Value::Null, &json!([])), "{v}");
    assert_eq!((&v["worn_by"][0]["surface"], &v["worn_by"][0]["on"]), (&json!(true), &json!(true)), "{v}");
    assert!(v["why"].is_string());
}

#[test]
fn a_weapon_with_no_arms_says_where_they_are_set_up_and_who_has_it() {
    let t = Temp::new("pixels-bare");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    super::super::models::tests::open_court(&mut app, &t.path("bare.map"), &super::super::models::tests::with_a_holder());
    let v = call(&mut api, &mut app, m::PIXELS_SEEN, json!({"tag": r"bitm:objects\weapons\multiplayer\pogo\unsc\pogo_unsc"}));
    let hands = &v["ways"][0];
    assert_eq!((&hands["way"], &hands["set_up"], &hands["lacks"]), (&json!("hands"), &json!("first_person"), &json!("No arms or pose")), "{v}");
    assert_eq!(v["players"], json!([{"player": 100, "name": "Tartarus", "on": true}]));
    assert_eq!(v["ways"][1]["title"], "Held by Tartarus");
}

/// The invented floor whose shader has a picture of its glow.
#[test]
fn the_material_says_which_of_its_pictures_is_painted_and_how_it_glows() {
    const FLOOR: &str = r"bitm:levels\test\bitmaps\floor";
    const GLOW: &str = r"bitm:levels\test\bitmaps\floor_lightmap";
    let t = Temp::new("pixels-material");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    super::super::models::tests::open_court(&mut app, &t.path("glow.map"), &fixture::fixture_with_glow());
    let v = call(&mut api, &mut app, m::PIXELS_MATERIAL, json!({"tag": FLOOR}));
    assert_eq!((&v["material"], &v["paint"]), (&json!(r"shad:levels\test\shaders\floor"), &json!("colour")), "{v}");
    let is = |v: &Value, n: usize| [&v["pictures"][n]["is"], &v["pictures"][n]["on"], &v["pictures"][n]["bitmap"], &v["pictures"][n]["layers"]].map(Value::clone);
    assert_eq!(is(&v, 0), [json!("Colour"), json!("colour"), json!(FLOOR), json!(0)]);
    assert_eq!(is(&v, 1), [json!("Glow"), json!("glow"), json!(GLOW), json!(0)]);
    assert_eq!((&v["glow"]["bright"], &v["glow"]["swing"], &v["glow"]["seconds"]), (&json!("#00ff00"), &json!("still"), &Value::Null));

    let steps = app.tags.undo_len();
    let v = call(&mut api, &mut app, m::PIXELS_MATERIAL, json!({"swing": "gently", "dark": "#5a1400", "bright": [255, 166, 60], "seconds": 8}));
    let glow = &v["glow"];
    assert_eq!(glow["colours"], json!(["#5a1400", "#ffa63c"]), "{v}");
    assert_eq!([&glow["swing"], &glow["seconds"], &glow["by"]], [&json!("gently"), &json!(8.0), &Value::Null]);
    assert_eq!(app.tags.undo_len(), steps + 4, "a step each");

    let v = call(&mut api, &mut app, m::PIXELS_MATERIAL, json!({"paint": "glow"}));
    assert_eq!((&v["tag"], &v["paint"]), (&json!(GLOW), &json!("glow")));
    call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "layer.add", "name": "claws"}));
    let v = call(&mut api, &mut app, m::PIXELS_MATERIAL, json!({"paint": "colour"}));
    assert_eq!((&v["tag"], &v["pictures"][1]["layers"]), (&json!(FLOOR), &json!(1)));

    for bad in [
        json!({"paint": "bumps"}),
        json!({"paint": "shine"}),
        json!({"swing": "own"}),
        json!({"seconds": 0}),
        json!({"put": {"slot": 9, "bitmap": null}}),
        json!({"put": {"slot": 0}}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::PIXELS_MATERIAL, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    call(&mut api, &mut app, m::PIXELS_MATERIAL, json!({"swing": "still"}));
    let e = api.call(&mut app, m::PIXELS_MATERIAL, json!({"dark": "#000000"}));
    assert_eq!(code_of(e), code::INVALID_PARAMS, "one colour is its bright one");
    let v = call(&mut api, &mut app, m::PIXELS_MATERIAL, json!({"put": {"slot": 1, "bitmap": FLOOR}}));
    assert_eq!(v["pictures"][1]["bitmap"], FLOOR);
}

/// A table of directions: flat, but for the one the invented bumps are and
/// one that leans down.
fn directions() -> [[u8; 4]; 256] {
    let mut all = [[128, 128, 255, 255]; 256];
    all[usize::from(fixture::BUMP_NUMBER)] = [218, 128, 218, 255];
    all[9] = [128, 218, 218, 255];
    all
}

/// Has `app` know [`directions`] as the game's.
fn with_directions(app: &mut App) {
    let words = directions().map(|[r, g, b, a]| u32::from_le_bytes([b, g, r, a]));
    app.session.scene_palette = Some(words.into());
}

/// Bumps kept as numbers are opened as the directions they stand for, and
/// written as the numbers nearest to what was painted.
#[test]
fn bumps_kept_as_numbers_are_painted_as_directions() {
    const BUMPS: &str = r"levels\test\bitmaps\floor_lightmap";
    const FLOOR: &str = r"levels\test\bitmaps\floor";
    let t = Temp::new("pixels-bumps");
    let mut api = Api::new();
    let open = |table: bool| {
        let mut app = App::new();
        app.set_data_root(t.path("data"));
        super::super::models::tests::open_court(&mut app, &t.path("bumps.map"), &fixture::fixture_with_bumps());
        app.session.scene_palette = None;
        if table {
            with_directions(&mut app);
        }
        app
    };
    let mut app = open(false);
    let read = call(&mut api, &mut app, m::BITMAP_READ, json!({"bitmap": BUMPS}));
    assert!(read["images"][0]["locked"].as_str().unwrap().contains("the game's program"), "{read}");

    let mut app = open(true);
    let read = call(&mut api, &mut app, m::BITMAP_READ, json!({"bitmap": BUMPS}));
    assert_eq!(read["images"][0]["locked"], Value::Null);
    let one = json!({"bitmap": BUMPS, "rect": [1, 1, 1, 1]});
    assert_eq!(call(&mut api, &mut app, m::BITMAP_PIXELS, one.clone())["rgba"], "da80daff");
    call(&mut api, &mut app, m::BITMAP_FILL, json!({"bitmap": BUMPS, "rect": [1, 1, 1, 1], "color": [130, 214, 220]}));
    assert_eq!(call(&mut api, &mut app, m::BITMAP_PIXELS, one)["rgba"], "82d6dcff");
    let tag = app.resolve_bitmap(BUMPS).unwrap();
    let at = LayerId::default();
    let spans = app.bitmap_tile_spans(tag, 0, &[(at, Rect::new(1, 1, 1, 1))]).unwrap();
    assert_eq!(spans[0].bytes, [9], "the number of the nearest");
    // The Picture page's own layers are pressed in, by how light they are.
    let tag_words = format!("bitm:{BUMPS}");
    let v = call(&mut api, &mut app, m::PIXELS_MATERIAL, json!({"tag": format!("bitm:{FLOOR}"), "paint": "bumps"}));
    assert_eq!(v["tag"], json!(tag_words), "{v}");
    call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "layer.add", "name": "dent"}));
    let v = call(&mut api, &mut app, m::PIXELS_LAYER, json!({}));
    assert_eq!([&v["bumps"], &v["layers"][0]["relief"], &v["layers"][1]["relief"]], [true, false, true].map(Value::from).each_ref(), "{v}");
    let v = call(&mut api, &mut app, m::PIXELS_LAYER, json!({"op": "set", "relief": false}));
    assert_eq!(v["layers"][1]["relief"], false);
    // Both ways it can be kept are seen on two balls.
    let v = call(&mut api, &mut app, m::BITMAP_PREVIEW, json!({"both": true, "size": [96, 48]}));
    assert_eq!([&v["both"], &v["width"], &v["height"]], [&json!("across"), &json!(96), &json!(48)]);
    let one = call(&mut api, &mut app, m::BITMAP_PREVIEW, json!({"size": [96, 48]}));
    assert!(one["both"].is_null() && one["sha"] != v["sha"]);
    assert!(api.call(&mut app, m::BITMAP_PREVIEW, json!({"both": true, "mode": "game"})).is_err());

    // At another size it is numbers still, and whole when that is asked for.
    use ::tags::PixelFormat;
    call(&mut api, &mut app, m::BITMAP_RESHAPE, json!({"bitmap": BUMPS, "width": 8, "height": 8}));
    assert_eq!(app.textures.wanted(tag, 0).unwrap().format, PixelFormat::P8Bump);
    call(&mut api, &mut app, m::BITMAP_RESHAPE, json!({"bitmap": BUMPS, "format": "argb8888"}));
    assert_eq!(app.textures.wanted(tag, 0).unwrap().format, PixelFormat::Argb8888);
    call(&mut api, &mut app, m::BITMAP_RESHAPE, json!({"bitmap": BUMPS, "format": "auto"}));
    assert_eq!(app.textures.wanted(tag, 0).unwrap().format, PixelFormat::P8Bump);
    // A picture of colour is not.
    assert!(api.call(&mut app, m::BITMAP_RESHAPE, json!({"bitmap": FLOOR, "format": "p8bump"})).is_err());
}

/// A stroke on the colour that is asked to sinks into the bumps of the same
/// material, and goes back and again with that.
#[test]
fn a_stroke_sinks_into_the_bumps_when_asked_to() {
    const FLOOR: &str = r"bitm:levels\test\bitmaps\floor";
    let t = Temp::new("pixels-press");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    super::super::models::tests::open_court(&mut app, &t.path("bumps.map"), &fixture::fixture_with_bumps());
    with_directions(&mut app);
    let stroke = |app: &mut App, api: &mut Api, extra: Value| {
        let mut p = json!({"tag": FLOOR, "op": "brush", "points": [[0.5, 2.0]], "size": 2, "hardness": 1, "color": "#ff0000"});
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        api.call(app, m::PIXELS_STROKE, p)
    };
    let bumps = |app: &mut App, api: &mut Api| {
        let v = call(api, app, m::PIXELS_MATERIAL, json!({"tag": FLOOR}));
        assert_eq!(v["pictures"][1]["on"], "bumps", "{v}");
        v["pictures"][1]["layers"].as_u64().unwrap()
    };
    stroke(&mut app, &mut api, json!({})).unwrap();
    assert_eq!(bumps(&mut app, &mut api), 0, "it was not asked to");
    let v = stroke(&mut app, &mut api, json!({"press": true, "color": "#00ff00"})).unwrap();
    assert_eq!((&v["tag"], bumps(&mut app, &mut api)), (&json!(FLOOR), 1));
    assert!(!app.pixels.press, "for that stroke alone");
    call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "undo"}));
    assert_eq!(bumps(&mut app, &mut api), 0);
    call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "redo"}));
    assert_eq!(bumps(&mut app, &mut api), 1);

    call(&mut api, &mut app, m::PIXELS_MATERIAL, json!({"tag": FLOOR, "paint": "bumps"}));
    let v = call(&mut api, &mut app, m::PIXELS_LAYER, json!({}));
    let made = &v["layers"][1];
    assert_eq!((&made["name"], &made["relief"]), (&json!("Pressed in"), &json!(true)));
    let shown = app.pixels.canvas().unwrap();
    assert_ne!(shown.pixel(1, 1), [218, 128, 218, 255], "it leans at the edge of the stroke");
    assert_eq!(shown.pixel(3, 3), [218, 128, 218, 255]);
    for bad in [json!({"press": true, "op": "erase"}), json!({"press": true, "tag": v["tag"]})] {
        assert_eq!(code_of(stroke(&mut app, &mut api, bad)), code::INVALID_PARAMS);
    }
}

/// Held to the piece, a stroke across the whole picture paints the half its
/// first point is in, and rubs out no more than that.
#[test]
fn a_stroke_is_held_to_the_piece_it_begins_in() {
    let (_t, mut app, mut api) = opened("pixels-piece");
    let red = |app: &App| {
        let c = app.pixels.canvas().unwrap();
        (0..4).map(|x| c.pixel(x, 1) == [255, 0, 0, 255]).collect::<Vec<_>>()
    };
    let across = |op: &str, piece: bool| json!({"op": op, "layer": 1, "points": [[0.5, 1.5], [3.5, 1.5]], "size": 1, "hardness": 1, "color": "#ff0000", "piece": piece});
    call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "layer.add"}));
    call(&mut api, &mut app, m::PIXELS_STROKE, across("brush", false));
    assert_eq!(red(&app), [true; 4]);
    crate::app::bitmap_preview::wear_halves(&mut app);
    call(&mut api, &mut app, m::PIXELS_STROKE, across("erase", true));
    assert_eq!(red(&app), [false, false, true, true]);
    call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "undo"}));
    call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op": "undo"}));
    assert_eq!(red(&app), [false; 4]);
    crate::app::bitmap_preview::wear_halves(&mut app);
    call(&mut api, &mut app, m::PIXELS_STROKE, across("brush", true));
    assert_eq!(red(&app), [true, true, false, false]);
}

/// With no level open there is nothing to keep a change to.
#[test]
fn a_change_for_one_level_needs_a_level() {
    let (_t, mut app, mut api) = opened("pixels-levels");
    let v = call(&mut api, &mut app, m::PIXELS_LEVELS, json!({}));
    assert_eq!((&v["everywhere"], &v["level"]), (&json!(true), &Value::Null));
    assert_eq!(code_of(api.call(&mut app, m::PIXELS_LEVELS, json!({"everywhere": false}))), code::INVALID_PARAMS);
}

#[test]
fn switching_pixels_tags_preserves_off_map_layers_size_and_undo() {
    let (t, mut app, mut api) = opened("pixels-switch");
    call(&mut api, &mut app, m::PIXELS_STROKE, json!({"op":"layer.add","name":"ink"}));
    call(&mut api, &mut app, m::PIXELS_MIPS, json!({"size":[8,8]}));
    let active = app.pixels.active;
    let other = "bitm:other";
    call(&mut api, &mut app, m::PIXELS_IMPORT, json!({"tag":other,"file":t.path("out/pixels.png")}));
    assert_eq!(app.pixels.unsaved().collect::<Vec<_>>(), [other, TAG]);
    let back = call(&mut api, &mut app, m::PIXELS_IMPORT, json!({"tag":TAG}));
    assert_eq!(back["width"], 8);
    assert_eq!(back["layers"][1]["name"], "ink");
    assert_eq!(app.pixels.active, active);
    assert!(app.pixels_undo(false).unwrap());
    assert_eq!(app.pixels_doc().unwrap().width(), 4);
    call(&mut api, &mut app, m::PIXELS_SAVE, json!({"package":"mine"}));
    assert_eq!(app.pixels.unsaved().collect::<Vec<_>>(), [other]);
    assert!(app.pixels_undo(true).unwrap());
    assert_eq!(app.pixels_doc().unwrap().width(), 8);
}
