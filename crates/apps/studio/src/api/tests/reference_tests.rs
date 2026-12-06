//! `reference.*`, the orthographic `view.snapshot` and `shader.preview`'s
//! neutral rig (docs/apps/studio/visual-bible.md, slices 1 and 2), over
//! invented cards and the invented map. Pictures skip cleanly without a
//! GPU adapter.

use reference_kit::index::{Index, load};
use scenario_edit::geometry::Tri;

use super::*;

/// An invented card named for its role. `rules` is how many of three it keeps.
fn card(id: &str, faction: &str, rules: usize) -> Value {
    let all = [
        json!({"text": "The opening is {opening_share} of the wall, {opening_width} wide", "uses": ["opening_share", "opening_width"]}),
        json!({"text": "Accent strips stay under {accent_share} of any view", "uses": ["accent_share"]}),
        json!({"text": "Supports stand outside the clear passage, 30 degrees or more off vertical", "uses": []}),
    ];
    json!({
        "id": id,
        "kind": "assembly",
        "faction": faction,
        "title": "Steel gate",
        "applies_to": {"game": "Halo 2", "edition": "Xbox", "use": ["base"]},
        "state": "proposed",
        "evidence": [
            {"type": "published", "title": "A Talk", "author": "A. Person", "url": "https://example.com/talk",
             "section": "Gates", "observation": "plain plates around a narrow opening"},
            {"type": "local", "map": "example", "bsp": 0, "tags": ["starter/human_floor"]}
        ],
        "captures": [
            {"id": "elevation", "method": "view.snapshot",
             "params": {"size": [64, 64], "projection": "ortho", "axis": "top", "span": 20, "scale_bar": true}, "lighting": "flat"}
        ],
        "values": {
            "opening_width": {"value": 1.6, "unit": "wu", "source": "authored"},
            "opening_share": {"key": "elevation.opening_share", "unit": "share", "source": "measured"},
            "accent_share": {"key": "elevation.accent_share", "unit": "share", "source": "estimated"}
        },
        "feels": "heavy plate and a narrow opening",
        "rules": all[..rules],
        "bindings": {"floor": "starter/human_floor"}
    })
}

fn write_card(dir: &Path, v: &Value) {
    let file = dir.join(v["faction"].as_str().unwrap()).join(format!("{}.card.json", v["id"].as_str().unwrap()));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, v.to_string()).unwrap();
}

/// The `reference.*` examples' cards, in `$OUT/cards`.
pub(super) fn setup(t: &Temp) {
    write_card(&t.path("out/cards"), &card("steel-gate", "shared", 3));
}

fn cards_dir(t: &Temp) -> String {
    t.path("cards").display().to_string()
}

#[test]
fn reference_list_read_and_check_answer_over_invented_cards() {
    let t = Temp::new("reference-cards");
    let mut app = app(&t);
    let mut api = Api::new();
    write_card(&t.path("cards"), &card("steel-gate", "shared", 3));
    write_card(&t.path("cards"), &card("steel-hall", "human", 3));
    write_card(&t.path("cards"), &card("steel-bad", "human", 2));
    let dir = cards_dir(&t);

    let all = call(&mut api, &mut app, m::REFERENCE_LIST, json!({"dir": dir}));
    let ids: Vec<_> = all["cards"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    // Path order: faction folder, then file.
    assert_eq!(ids, ["steel-bad", "steel-hall", "steel-gate"]);
    // Nothing is measured or captured here: each key and picture is missing.
    assert_eq!(all["cards"][1]["missing"], 3);
    assert_eq!(all["cards"][1]["stale"], false);
    let human = call(&mut api, &mut app, m::REFERENCE_LIST, json!({"dir": dir, "faction": "human", "kind": "assembly", "use": "base"}));
    assert_eq!(human["cards"].as_array().unwrap().len(), 2);
    let none = call(&mut api, &mut app, m::REFERENCE_LIST, json!({"dir": dir, "use": "bridge"}));
    assert!(none["cards"].as_array().unwrap().is_empty());
    assert_eq!(code_of(api.call(&mut app, m::REFERENCE_LIST, json!({"dir": dir, "faction": "elf"}))), code::INVALID_PARAMS);

    // Two builds are equal, and the revision is the kit's over the same files.
    let again = call(&mut api, &mut app, m::REFERENCE_LIST, json!({"dir": dir}));
    assert_eq!(all["index_revision"], again["index_revision"]);
    assert_eq!(all["cards"], again["cards"]);
    let kit = Index::build(&load(&t.path("cards")).unwrap());
    assert_eq!(all["index_revision"], kit.revision);
    let written = std::fs::read_to_string(all["index"].as_str().unwrap()).unwrap();
    assert_eq!(written, kit.to_json());

    // A card reads with no measures: its keys stand in for the numbers.
    let read = call(&mut api, &mut app, m::REFERENCE_READ, json!({"id": "steel-hall", "dir": dir}));
    assert_eq!(read["measures"], false);
    assert_eq!(read["rules"][0], "The opening is <elevation.opening_share> of the wall, 1.6 wu wide");
    assert_eq!(read["missing"]["measures"], json!(["elevation.accent_share", "elevation.opening_share"]));
    assert_eq!(read["missing"]["captures"], json!(["elevation"]));

    // With this disc's measures.json it joins numbers in.
    let disc = all["disc"].as_str().expect("the invented source has a digest");
    let measures = t.path("data").join("reference").join(disc).join("steel-hall");
    std::fs::create_dir_all(&measures).unwrap();
    let row = |key: &str, source: &str, value: f64| {
        json!({"key": key, "value": value, "unit": "share", "source": source, "method": "geometry.read"})
    };
    std::fs::write(
        measures.join("measures.json"),
        json!([row("elevation.opening_share", "measured", 0.4), row("elevation.accent_share", "estimated", 0.05)]).to_string(),
    )
    .unwrap();
    let read = call(&mut api, &mut app, m::REFERENCE_READ, json!({"id": "steel-hall", "dir": dir}));
    assert_eq!(read["measures"], true);
    assert_eq!(read["rules"][0], "The opening is 40 % of the wall, 1.6 wu wide");
    assert_eq!(read["rules"][1], "Accent strips stay under ~5 % of any view");
    assert_eq!(read["missing"]["measures"], json!([]));
    assert_eq!(code_of(api.call(&mut app, m::REFERENCE_READ, json!({"id": "nope", "dir": dir}))), code::INVALID_PARAMS);

    // The checks: the bad card fails `rules` and nothing else.
    let bad = call(&mut api, &mut app, m::REFERENCE_CHECK, json!({"id": "steel-bad", "dir": dir}));
    assert_eq!(bad["ok"], false);
    let checks: Vec<_> = bad["problems"].as_array().unwrap().iter().map(|p| p["check"].as_str().unwrap()).collect();
    assert_eq!(checks, ["rules"]);
    let good = call(&mut api, &mut app, m::REFERENCE_CHECK, json!({"id": "steel-gate", "dir": dir}));
    assert_eq!(good["ok"], true, "{good}");
    // The whole set fails on the bad card, and a PNG in the cards' directory.
    std::fs::write(t.path("cards/human/stray.png"), b"png").unwrap();
    let set = call(&mut api, &mut app, m::REFERENCE_CHECK, json!({"dir": dir}));
    let checks: Vec<_> = set["problems"].as_array().unwrap().iter().map(|p| p["check"].as_str().unwrap()).collect();
    assert_eq!(checks, ["rules", "repo"]);
}

/// A flat 10 by 10 world unit floor under an orthographic top view 20 across
/// and 200 pixels wide is 100 pixels across: `units_per_pixel` is 0.1.
#[test]
fn ortho_snapshot_units_per_pixel_matches_a_floor_of_known_size() {
    let t = Temp::new("reference-ortho");
    let mut app = app(&t);
    let mut api = Api::new();
    let n = [0.0, 0.0, 1.0];
    let at = |x: f32, y: f32| [x, y, 0.0];
    app.session.set_world_for_tests(vec![
        Tri { p: [at(-5.0, -5.0), at(5.0, -5.0), at(5.0, 5.0)], n },
        Tri { p: [at(-5.0, -5.0), at(5.0, 5.0), at(-5.0, 5.0)], n },
    ]);
    // The invented map has a textured scene, whose own world is drawn in
    // place of the grey one: drop it so the floor above is what draws.
    app.session.clear_scene_for_tests();
    // The art layers only: the invented map's markers and volumes are drawn
    // over the floor and are not what is measured.
    call(&mut api, &mut app, m::VIEW_LAYERS, json!({"preset": "art"}));
    let out = t.path("out/ortho.png");
    let params = json!({
        "out": out.display().to_string(), "size": [200, 200], "projection": "ortho", "axis": "top",
        "span": 20, "camera": {"target": [0, 0, 0]}
    });
    let r = match api.call(&mut app, m::VIEW_SNAPSHOT, params.clone()) {
        Ok(v) => v,
        Err(e) if e.code == code::NO_GPU => return,
        Err(e) => panic!("view.snapshot: {e}"),
    };
    assert_eq!(r["projection"], "ortho");
    assert!((r["units_per_pixel"].as_f64().unwrap() - 0.1).abs() < 1e-6, "{r}");
    assert_eq!(r["renderer"], crate::api::view::RENDERER);
    assert_eq!(r["sha256"].as_str().unwrap().len(), 64);
    let px = png_pixels(&out);
    let at_px = |x: usize, y: usize| px[(y * 200 + x) * 4..(y * 200 + x) * 4 + 3].to_vec();
    // The run of the floor's colour through the centre of a row near the
    // floor's top edge: 10 units over 0.1 units a pixel.
    let row = 100 - 45;
    // The grey world is a flat mid grey (about 138) over a near-black
    // backdrop whose gradient varies along the row, so count by brightness,
    // not by equality with one pixel.
    let run = (0..200).filter(|&x| at_px(x, row)[0] > 80).count();
    assert!(
        (98..=102).contains(&run),
        "the floor is {run} pixels across, not 100 (centre {:?}, edge {:?})",
        at_px(100, row),
        at_px(2, row)
    );
    // The same call twice draws the same bytes.
    let again = call(&mut api, &mut app, m::VIEW_SNAPSHOT, params);
    assert_eq!(again["sha256"], r["sha256"]);
}

#[test]
fn ortho_snapshot_refuses_what_it_cannot_draw() {
    let t = Temp::new("reference-ortho-refusals");
    let mut app = app(&t);
    let mut api = Api::new();
    for (params, why) in [
        (json!({"projection": "ortho"}), "span is required"),
        (json!({"projection": "ortho", "span": 10, "axis": "up"}), "axis"),
        (json!({"projection": "ortho", "span": 10, "scale_bar": 11}), "scale_bar"),
        (json!({"projection": "ortho", "span": 0}), "span"),
        (json!({"projection": "fisheye"}), "projection"),
        (json!({"span": 10}), "only with projection ortho"),
    ] {
        let e = api.call(&mut app, m::VIEW_SNAPSHOT, params.clone()).unwrap_err();
        assert!(e.message.contains(why), "{params}: {e}");
        assert!(matches!(e.code, code::INVALID_PARAMS | code::NO_GPU), "{params}: {e}");
    }
}

#[test]
fn reference_capture_writes_pictures_and_a_receipt_outside_the_checkout() {
    let t = Temp::new("reference-capture");
    let mut app = app(&t);
    let mut api = Api::new();
    write_card(&t.path("cards"), &card("steel-gate", "shared", 3));
    let dir = cards_dir(&t);
    assert_eq!(
        code_of(api.call(&mut app, m::REFERENCE_CAPTURE, json!({"id": "steel-gate", "dir": dir, "only": ["nope"]}))),
        code::INVALID_PARAMS
    );
    let r = match api.call(&mut app, m::REFERENCE_CAPTURE, json!({"id": "steel-gate", "dir": dir})) {
        Ok(v) => v,
        Err(e) if e.code == code::NO_GPU => return,
        Err(e) => panic!("reference.capture: {e}"),
    };
    assert_eq!(r["renderer"], crate::api::view::RENDERER);
    let c = &r["captures"][0];
    assert!(c["refusal"].is_null(), "{c}");
    let png = c["png"].as_str().unwrap();
    assert!(Path::new(png).is_file());
    assert!(png.contains("/reference/"), "{png}");
    assert_eq!(c["sha256"].as_str().unwrap().len(), 64);
    // The receipt names the disc, the renderer and the picture's digest, and
    // the card now has its capture.
    let receipt: Value = serde_json::from_str(&std::fs::read_to_string(r["receipt"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(receipt["disc"], r["disc"]);
    assert_eq!(receipt["captures"][0]["sha256"], c["sha256"]);
    assert_eq!(receipt["captures"][0]["params"]["axis"], "top");
    let read = call(&mut api, &mut app, m::REFERENCE_READ, json!({"id": "steel-gate", "dir": dir}));
    assert_eq!(read["missing"]["captures"], json!([]));
    assert_eq!(read["stale"], false);
    // The recipe's lighting was put back.
    assert_eq!(call(&mut api, &mut app, m::VIEW_LIGHTING, json!({}))["mode"], "game");
}

#[test]
fn shader_preview_neutral_rig_is_a_square_swatch_on_one_rig() {
    let t = Temp::new("reference-rig");
    let (mut api, mut app) = shader_tests::open_for(&t);
    let out = t.path("out/swatch.png");
    let mut bad = |params: Value| api.call(&mut app, m::SHADER_PREVIEW, params).unwrap_err();
    let sphere = bad(json!({"tag": shader_tests::SHADER, "rig": "neutral"}));
    assert_eq!(sphere.code, code::INVALID_PARAMS, "{sphere}");
    let wide = bad(json!({"tag": shader_tests::SHADER, "rig": "neutral", "shape": "quad", "size": [64, 32]}));
    assert_eq!(wide.code, code::INVALID_PARAMS, "{wide}");
    let tile = bad(json!({"tag": shader_tests::SHADER, "tile": 2, "shape": "quad"}));
    assert_eq!(tile.code, code::INVALID_PARAMS, "{tile}");
    let r = call(
        &mut api,
        &mut app,
        m::SHADER_PREVIEW,
        json!({"tag": shader_tests::SHADER, "rig": "neutral", "shape": "quad", "tile": 2, "size": [32, 32], "out": out.display().to_string()}),
    );
    assert_eq!(r["rig"]["id"], "neutral");
    assert_eq!(r["rig"]["lighting"], "flat");
    assert_eq!(r["rig"]["tile"], 2.0);
    // One rig, no GPU needed for the counts; the picture and its digest need one.
    if r["png"].is_null() {
        assert!(r["sha256"].is_null());
    } else {
        assert_eq!(r["sha256"].as_str().unwrap().len(), 64);
        let again = call(
            &mut api,
            &mut app,
            m::SHADER_PREVIEW,
            json!({"tag": shader_tests::SHADER, "rig": "neutral", "shape": "quad", "tile": 2, "size": [32, 32], "out": out.display().to_string()}),
        );
        assert_eq!(again["sha256"], r["sha256"]);
    }
    if let Some(texels) = r["texels_per_wu"].as_f64() {
        assert!(texels > 0.0);
    }
    // Without a rig the answer says so.
    let plain = call(&mut api, &mut app, m::SHADER_PREVIEW, json!({"tag": shader_tests::SHADER, "shape": "quad", "size": [32, 32], "out": out.display().to_string()}));
    assert!(plain["rig"].is_null());
    assert!(plain["texels_per_wu"].is_null());
}
