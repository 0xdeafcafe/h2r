//! `reference.*`, the orthographic `view.snapshot` and `shader.preview`'s
//! neutral rig (docs/apps/studio/visual-bible.md, slices 1 and 2), over
//! invented cards and the invented map. Pictures skip cleanly without a
//! GPU adapter.

use reference_kit::index::{Index, load};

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

/// An orthographic top view 20 units across and 200 pixels wide draws 0.1
/// units a pixel: `units_per_pixel` says so, and the spawn glyphs (the
/// editor's overlays, drawn in the Draft; the game's renderer is
/// perspective only, so the level is not part of an ortho picture) span the
/// pixels their world bounds do.
#[test]
fn ortho_snapshot_units_per_pixel_matches_a_floor_of_known_size() {
    let t = Temp::new("reference-ortho");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::VIEW_LAYERS, json!({"preset": "gameplay"}));
    let list = call(&mut api, &mut app, m::MARKERS_LIST, json!({"kind": "spawn"}));
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    for r in list["markers"].as_array().unwrap() {
        for k in 0..3 {
            lo[k] = lo[k].min(r["bounds"]["min"][k].as_f64().unwrap());
            hi[k] = hi[k].max(r["bounds"]["max"][k].as_f64().unwrap());
        }
    }
    let mid: Vec<f64> = (0..3).map(|k| (lo[k] + hi[k]) / 2.0).collect();
    let out = t.path("out/ortho.png");
    let params = json!({
        "out": out.display().to_string(), "size": [200, 200], "projection": "ortho", "axis": "top",
        "span": 20, "camera": {"target": mid}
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
    let shown = png_pixels(&out);
    call(&mut api, &mut app, m::VIEW_LAYERS, json!({"set": {"spawn_points": false}}));
    call(&mut api, &mut app, m::VIEW_SNAPSHOT, params.clone());
    let hidden = png_pixels(&out);
    // The box of the pixels the spawn glyphs change: no wider than the
    // spawns' world bounds over 0.1 (a little more for the outline), and
    // not a speck. The axes may come either way round.
    let (mut pmin, mut pmax) = ([usize::MAX; 2], [0usize; 2]);
    for y in 0..200usize {
        for x in 0..200usize {
            let at = (y * 200 + x) * 4;
            if shown[at..at + 3] != hidden[at..at + 3] {
                pmin = [pmin[0].min(x), pmin[1].min(y)];
                pmax = [pmax[0].max(x), pmax[1].max(y)];
            }
        }
    }
    assert!(pmax[0] >= pmin[0], "the spawn glyphs change no pixel of the ortho picture");
    let got = [(pmax[0] - pmin[0] + 1) as f64, (pmax[1] - pmin[1] + 1) as f64];
    let world = [(hi[0] - lo[0]) / 0.1, (hi[1] - lo[1]) / 0.1];
    let fits = |a: [f64; 2], b: [f64; 2]| (0..2).all(|k| a[k] <= b[k] + 4.0 && a[k] >= b[k] * 0.4);
    assert!(
        fits(got, world) || fits(got, [world[1], world[0]]),
        "the spawn glyphs span {got:?} pixels, their bounds {world:?} at 0.1 units a pixel"
    );
    // The same call twice draws the same bytes.
    call(&mut api, &mut app, m::VIEW_LAYERS, json!({"set": {"spawn_points": true}}));
    let again = call(&mut api, &mut app, m::VIEW_SNAPSHOT, params.clone());
    let once_more = call(&mut api, &mut app, m::VIEW_SNAPSHOT, params);
    assert_eq!(again["sha256"], once_more["sha256"]);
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
    let png = Path::new(c["png"].as_str().unwrap());
    let capture_dir = t.path("data/reference").join(r["disc"].as_str().unwrap()).join("steel-gate");
    assert!(png.is_file());
    assert_eq!(png, capture_dir.join("captures/elevation.png"));
    assert_eq!(c["sha256"].as_str().unwrap().len(), 64);
    // The receipt names the disc, the renderer and the picture's digest, and
    // the card now has its capture.
    let receipt_path = Path::new(r["receipt"].as_str().unwrap());
    assert_eq!(receipt_path, capture_dir.join("receipt.json"));
    let receipt: Value = serde_json::from_str(&std::fs::read_to_string(receipt_path).unwrap()).unwrap();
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

/// 8 by 8: the top six rows red, the bottom two blue.
pub(super) fn write_swatch(path: &Path) {
    let mut px = Vec::new();
    for y in 0..8 {
        for _ in 0..8 {
            px.extend_from_slice(if y < 6 { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
        }
    }
    crate::headless::write_png(path, &px, 8, 8).unwrap();
}

/// Slice 3: a synthetic PNG's shares, here, with no GPU.
#[test]
fn reference_sample_gives_a_synthetic_pngs_shares() {
    let t = Temp::new("reference-sample");
    let mut app = app(&t);
    let mut api = Api::new();
    let png = t.path("out/swatch.png");
    write_swatch(&png);
    let path = png.display().to_string();
    let r = call(
        &mut api,
        &mut app,
        m::REFERENCE_SAMPLE,
        json!({"path": path, "palette": 4, "regions": [{"id": "top", "rect": [0, 0, 8, 4]}, {"id": "seam", "rect": [0, 4, 8, 4]}], "picks": [[0, 7]]}),
    );
    assert_eq!((r["width"].as_u64(), r["height"].as_u64()), (Some(8), Some(8)));
    let palette = r["palette"].as_array().unwrap();
    assert_eq!(palette.len(), 2, "{r}");
    assert_eq!(palette[0]["srgb"], "#ff0000");
    assert_eq!(palette[0]["share"], 0.75);
    assert_eq!(palette[1]["srgb"], "#0000ff");
    assert_eq!(palette[1]["share"], 0.25);
    assert_eq!(r["regions"][0]["id"], "top");
    assert_eq!(r["regions"][0]["mean"], "#ff0000");
    assert_eq!(r["regions"][1]["palette"][0]["share"], 0.5);
    assert_eq!(r["picks"][0]["srgb"], "#0000ff");
    assert_eq!(r["picks"][0]["alpha"], 255);
    for bad in [
        json!({"path": path, "regions": [{"id": "out", "rect": [4, 4, 8, 8]}]}),
        json!({"path": path, "palette": 17}),
        json!({"path": path, "picks": [[8, 0]]}),
        json!({"path": t.path("out/none.png").display().to_string()}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::REFERENCE_SAMPLE, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
}

/// Slice 3: the invented map's surfaces summed by shader; the shares are
/// of the whole, largest first.
#[test]
fn geometry_survey_sums_the_open_maps_surfaces_by_shader() {
    let t = Temp::new("reference-survey");
    let mut app = app(&t);
    let mut api = Api::new();
    let r = call(&mut api, &mut app, m::GEOMETRY_SURVEY, json!({}));
    let mats = r["materials"].as_array().unwrap();
    if !mats.is_empty() {
        let shares: f64 = mats.iter().map(|m| m["share"].as_f64().unwrap()).sum();
        assert!((shares - 1.0).abs() < 1e-6 || r["truncated"] == true, "{r}");
        let areas: Vec<f64> = mats.iter().map(|m| m["area"].as_f64().unwrap()).collect();
        assert!(areas.iter().all(|a| *a > 0.0));
        assert!(areas.windows(2).all(|w| w[0] >= w[1]), "{areas:?}");
        assert!((areas.iter().sum::<f64>() - r["area"].as_f64().unwrap()).abs() < 1e-6);
        assert!(r["bounds"]["min"].is_array());
        // BSP 0 alone is at most the whole.
        let one = call(&mut api, &mut app, m::GEOMETRY_SURVEY, json!({"bsp": 0}));
        assert!(one["area"].as_f64().unwrap() <= r["area"].as_f64().unwrap() + 1e-6);
    }
    // A box far from everything holds nothing.
    let far = call(&mut api, &mut app, m::GEOMETRY_SURVEY, json!({"box": {"min": [1e5, 1e5, 1e5], "max": [1e5 + 1.0, 1e5 + 1.0, 1e5 + 1.0]}}));
    assert_eq!(far["materials"], json!([]));
    assert_eq!(far["area"], 0.0);
    assert!(far["bounds"].is_null());
    assert_eq!(code_of(api.call(&mut app, m::GEOMETRY_SURVEY, json!({"bsp": 99}))), code::INVALID_PARAMS);
    assert_eq!(
        code_of(api.call(&mut app, m::GEOMETRY_SURVEY, json!({"box": {"min": [1, 0, 0], "max": [0, 0, 0]}}))),
        code::INVALID_PARAMS
    );
    assert_eq!(code_of(api.call(&mut app, m::GEOMETRY_SURVEY, json!({"map": "nowhere"}))), code::NO_DOCUMENT);
}

/// The ai.* fake provider, local: a brief refuses disc input even here.
fn local_ai(app: &mut App, t: &Temp) {
    use std::sync::Arc;
    app.ai.set_root(t.path("data/ai"));
    app.ai.set_keys(Arc::new(crate::ai::keys::MemKeys::default()));
    app.ai.add_provider(Arc::new(crate::ai::providers::fake::FakeProvider::new(
        "fake",
        crate::ai::provider::Privacy::Local,
    )));
}

fn disc_upload(r: Reply) -> bool {
    match r {
        Ok(v) => panic!("expected ai.disc_upload, got {v}"),
        Err(e) => e.code == code::REFUSED && e.data.is_some_and(|d| d["error"] == "ai.disc_upload"),
    }
}

/// Slices 3 and 5: measures go in through the one door; a brief cut twice
/// is byte-equal and equal to its frozen copy; a plan's references pin the
/// index; a generation with a brief refuses any disc input.
#[test]
fn a_frozen_brief_is_byte_equal_on_a_second_cut_and_refuses_disc_input() {
    let t = Temp::new("reference-brief");
    let mut app = app(&t);
    let mut api = Api::new();
    write_card(&t.path("cards"), &card("steel-gate", "shared", 3));
    let dir = cards_dir(&t);
    let measure = |key: &str, value: f64, source: &str, method: &str, capture: Option<&str>| {
        json!({"id": "steel-gate", "key": key, "value": value, "unit": "share", "source": source,
               "method": method, "capture": capture, "dir": dir})
    };

    // The measure door: authored, an unknown key and a perspective pixel
    // sample are refused; the card's own keys go in.
    for bad in [
        measure("elevation.opening_share", 0.4, "authored", "geometry.survey", None),
        measure("elevation.nope", 0.4, "measured", "geometry.survey", None),
        measure("elevation.opening_share", 0.4, "measured", "reference.sample", None),
        measure("elevation.opening_share", 0.4, "estimated", "geometry.survey", None),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::REFERENCE_MEASURE, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    let w = call(&mut api, &mut app, m::REFERENCE_MEASURE, measure("elevation.opening_share", 0.4, "measured", "geometry.survey", None));
    assert_eq!(w["rows"], 1);
    assert!(Path::new(w["path"].as_str().unwrap()).is_file());
    let w = call(
        &mut api,
        &mut app,
        m::REFERENCE_MEASURE,
        measure("elevation.accent_share", 0.05, "estimated", "reference.sample", Some("elevation")),
    );
    assert_eq!(w["rows"], 2);
    let read = call(&mut api, &mut app, m::REFERENCE_READ, json!({"id": "steel-gate", "dir": dir}));
    assert_eq!(read["rules"][0], "The opening is 40 % of the wall, 1.6 wu wide");
    assert_eq!(read["rules"][1], "Accent strips stay under ~5 % of any view");

    // A proposed card is not briefed without allow_proposed.
    let none = call(&mut api, &mut app, m::REFERENCE_BRIEF, json!({"for": "plan", "cards": ["steel-gate"], "dir": dir}));
    assert_eq!(none["cards"], json!([]));
    assert!(none["dropped"][0]["why"].as_str().unwrap().contains("allow_proposed"));

    let ask = json!({"for": "plan", "cards": ["steel-gate"], "allow_proposed": true, "dir": dir, "freeze": "steel-gate-plan"});
    let first = call(&mut api, &mut app, m::REFERENCE_BRIEF, ask);
    assert_eq!(first["cards"], json!(["steel-gate"]));
    assert_eq!(first["proposed"], json!(["steel-gate"]));
    assert_eq!(first["bindings"]["steel-gate"]["floor"], "starter/human_floor");
    let text = first["text"].as_str().unwrap();
    assert!(text.starts_with("Steel gate (assembly, shared, proposed): heavy plate and a narrow opening"), "{text}");
    assert!(text.contains("- The opening is 40 % of the wall, 1.6 wu wide"));
    assert!(!text.contains(".png") && !text.contains("/reference/") && !text.contains(&t.path("data").display().to_string()));
    let frozen_path = Path::new(first["frozen"].as_str().unwrap());
    assert_eq!(frozen_path, t.path("cards/briefs/steel-gate-plan.brief.json"));
    let frozen = std::fs::read(frozen_path).unwrap();
    // The second cut: the same bytes as the frozen one.
    let second = call(&mut api, &mut app, m::REFERENCE_BRIEF, json!({"for": "plan", "cards": ["steel-gate"], "allow_proposed": true, "dir": dir}));
    assert_eq!(second["sha256"], first["sha256"]);
    assert_eq!(std::fs::read(second["path"].as_str().unwrap()).unwrap(), frozen);
    // The frozen briefs are not cards: the set still checks and lists one card.
    let listed = call(&mut api, &mut app, m::REFERENCE_LIST, json!({"dir": dir}));
    assert_eq!(listed["cards"].as_array().unwrap().len(), 1);
    assert_eq!(listed["index_revision"], first["index_revision"]);

    // The index is pinned: by `index`, and by a plan's references.
    let rev = first["index_revision"].as_str().unwrap().to_owned();
    let stale = "0".repeat(64);
    assert_eq!(
        code_of(api.call(&mut app, m::REFERENCE_BRIEF, json!({"for": "plan", "cards": ["steel-gate"], "index": stale, "dir": dir}))),
        code::REFUSED
    );
    let plan = |index: &str| {
        json!({"map": "yard", "size": [20, 20],
               "regions": [{"id": "gate", "tip": "base", "outline": [[1, 1], [3, 1], [3, 2], [1, 2]]}],
               "references": {"index": index, "cards": ["steel-gate"], "by_mark": {"gate": ["steel-gate"]}}})
    };
    let from_plan = call(&mut api, &mut app, m::REFERENCE_BRIEF, json!({"for": "plan", "plan": plan(&rev), "allow_proposed": true, "dir": dir}));
    assert_eq!(from_plan["sha256"], first["sha256"]);
    assert_eq!(
        code_of(api.call(&mut app, m::REFERENCE_BRIEF, json!({"for": "plan", "plan": plan(&stale), "allow_proposed": true, "dir": dir}))),
        code::REFUSED
    );
    assert_eq!(code_of(api.call(&mut app, m::REFERENCE_BRIEF, json!({"for": "poster", "dir": dir}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::REFERENCE_BRIEF, json!({"for": "plan", "budget": 1601, "dir": dir}))), code::INVALID_PARAMS);

    // A generation with the brief refuses a disc input.
    let sha = first["sha256"].as_str().unwrap().to_owned();
    let map_ref = json!({"prompt": "a plate", "references": [{"bitmap": "floor"}], "size": [8, 8], "brief": sha});
    assert!(disc_upload(api.call(&mut app, m::IMAGE_GENERATE, map_ref)));
    let capture = t.path("data/reference/somedisc/steel-gate/captures/elevation.png");
    write_swatch(&capture);
    let capture_ref = json!({"prompt": "a plate", "references": [capture.display().to_string()], "size": [8, 8], "brief": sha});
    assert!(disc_upload(api.call(&mut app, m::IMAGE_GENERATE, capture_ref)));
    local_ai(&mut app, &t);
    let ours = t.path("out/ours.png");
    write_swatch(&ours);
    let ai = |path: &Path, origin: &str| {
        json!({"kind": "image", "provider": "fake", "prompt": "a plate", "brief": sha,
               "inputs": [{"path": path.display().to_string(), "origin": origin}]})
    };
    assert!(disc_upload(api.call(&mut app, "ai.generate", ai(&ours, "disc"))));
    assert!(disc_upload(api.call(&mut app, "ai.estimate", ai(&ours, "disc"))));
    // A retail capture is refused whatever origin it is given.
    assert!(disc_upload(api.call(&mut app, "ai.generate", ai(&capture, "user"))));
    // Leaving the brief out changes nothing: only a person sends a disc picture.
    let mut plain = ai(&ours, "disc");
    plain.as_object_mut().unwrap().remove("brief");
    assert!(disc_upload(api.call(&mut app, "ai.estimate", plain)));
    // Our own picture goes with the brief, and the job's provenance records it.
    let started = call(&mut api, &mut app, "ai.generate", ai(&ours, "user"));
    let id = started["id"].as_u64().unwrap();
    assert!(app.ai.wait(id, std::time::Duration::from_secs(20)));
    let job = call(&mut api, &mut app, "ai.job", json!({"id": id}));
    assert_eq!(job["provenance"]["brief"]["sha256"], sha.as_str());
    assert_eq!(job["provenance"]["brief"]["index_revision"], rev.as_str());
    assert!(job["prompt"].as_str().unwrap().starts_with("Steel gate (assembly"));
    // An unknown brief is a bad param.
    let unknown = json!({"kind": "image", "provider": "fake", "prompt": "x", "brief": "f".repeat(64)});
    assert_eq!(code_of(api.call(&mut app, "ai.generate", unknown)), code::INVALID_PARAMS);
}

/// The citation catalogue is searched by every word of the query.
#[test]
fn reference_sources_searches_the_catalogue() {
    let t = Temp::new("reference-sources");
    let mut app = app(&t);
    let mut api = Api::new();
    let r = call(&mut api, &mut app, m::REFERENCE_SOURCES, json!({"query": "halo 3 lighting"}));
    assert!(r["total"].as_u64().unwrap() > 0, "{r}");
    let first = &r["sources"][0];
    assert!(first["fields"]["URL"].as_str().unwrap().contains("http"), "{first}");
    let retro = call(&mut api, &mut app, m::REFERENCE_SOURCES, json!({"query": "lehto"}));
    assert!(retro["sources"].as_array().unwrap().iter().any(|s| s["retro"] == true));
    let md = t.path("out/sources.md");
    std::fs::create_dir_all(md.parent().unwrap()).unwrap();
    std::fs::write(&md, "## Halo 2\n\n| # | Title |\n|---|---|\n| A-1 | Plate and trim |\n| A-2 | Glass |\n").unwrap();
    let mine = call(&mut api, &mut app, m::REFERENCE_SOURCES, json!({"query": "trim", "file": md.display().to_string()}));
    assert_eq!(mine["total"], 1);
    assert_eq!(mine["sources"][0]["id"], "A-1");
    assert_eq!(mine["sources"][0]["line"], 5);
    let missing = t.path("out/none.md").display().to_string();
    assert_eq!(code_of(api.call(&mut app, m::REFERENCE_SOURCES, json!({"file": missing}))), code::FAILED);
}
