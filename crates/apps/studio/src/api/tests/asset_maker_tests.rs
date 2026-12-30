//! `make.*` over the invented textured map (its floor is 4 by 4, one
//! colour) with the fake image source, and a fake generator script. No test
//! runs a real generator or reaches the network.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;
use crate::imagegen::fake::FakeSource;
use crate::imagegen::{GenRequest, ImageSource};

/// A generator script: `size` and `fill` params, a square PNG out.
pub(super) const SCRIPT: &str = r##"package main

import (
	"bytes"
	"encoding/json"
	"flag"
	"fmt"
	"image"
	"image/color"
	"image/png"
	"os"
	"strconv"
)

func main() {
	describe := flag.Bool("describe", false, "print the params")
	out := flag.String("out", "", "output directory")
	params := flag.String("params", "", "params JSON")
	flag.Parse()
	if *describe {
		fmt.Println(`{"output": "png", "params": [
			{"name": "size", "type": "int", "min": 2, "max": 16, "default": 4, "label": "Size"},
			{"name": "fill", "type": "color", "default": "#c81818"}]}`)
		return
	}
	raw, err := os.ReadFile(*params)
	if err != nil {
		panic(err)
	}
	var p struct {
		Size int    `json:"size"`
		Fill string `json:"fill"`
	}
	if err := json.Unmarshal(raw, &p); err != nil {
		panic(err)
	}
	rgb, err := strconv.ParseUint(p.Fill[1:], 16, 32)
	if err != nil {
		panic(err)
	}
	img := image.NewNRGBA(image.Rect(0, 0, p.Size, p.Size))
	for y := 0; y < p.Size; y++ {
		for x := 0; x < p.Size; x++ {
			img.Set(x, y, color.NRGBA{uint8(rgb >> 16), uint8(rgb >> 8), uint8(rgb), 255})
		}
	}
	var buf bytes.Buffer
	if err := png.Encode(&buf, img); err != nil {
		panic(err)
	}
	if err := os.WriteFile(*out+"/out.png", buf.Bytes(), 0o644); err != nil {
		panic(err)
	}
	fmt.Println("made", p.Size)
}
"##;

fn fake(app: &mut App, t: &Temp) -> Arc<Mutex<Vec<GenRequest>>> {
    let source = FakeSource::new();
    let requests = Arc::clone(&source.requests);
    app.imagegen.set_source(Arc::new(source) as Arc<dyn ImageSource>);
    app.imagegen.set_root(t.path("imagegen"));
    requests
}

fn open(t: &Temp) -> (Api, App, Arc<Mutex<Vec<GenRequest>>>) {
    let mut app = app(t);
    let mut api = Api::new();
    let map = t.path("textured.map");
    std::fs::write(&map, fixture::fixture_with_textured_bsp()).unwrap();
    call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    let requests = fake(&mut app, t);
    import_tests::package(&t.path("data/packages/mine"), "mine");
    (api, app, requests)
}

fn finish(api: &mut Api, app: &mut App, set: u64) -> Value {
    for _ in 0..2000 {
        let r = call(api, app, m::MAKE_LIKE_RESULT, json!({"set": set}));
        if r["state"] != "running" {
            return r;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("set {set} did not finish");
}

fn finish_picture(api: &mut Api, app: &mut App, id: u64) -> Value {
    for _ in 0..2000 {
        let r = call(api, app, m::MAKE_PICTURE_RESULT, json!({"id": id}));
        if r["state"] != "running" {
            return r;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("picture run {id} did not finish");
}

/// The every-method test's setup for a `make.*` method.
pub(super) fn setup(api: &mut Api, app: &mut App, t: &Temp, name: &str) {
    let map = t.path("textured.map");
    std::fs::write(&map, fixture::fixture_with_textured_bsp()).unwrap();
    call(api, app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    fake(app, t);
    import_tests::package(&t.path("data/packages/mine"), "mine");
    if name == m::MAKE_STAGE {
        std::fs::create_dir_all(t.path("out")).unwrap();
        let png = bitmap_edit::encode_png(2, 2, &[1, 2, 3, 125].repeat(4)).unwrap();
        std::fs::write(t.path("out/badge.png"), png).unwrap();
        return;
    }
    if name.starts_with("make.picture.") {
        if name != m::MAKE_PICTURE_OPEN {
            call(api, app, m::MAKE_PICTURE_OPEN, json!({}));
            if matches!(name, m::MAKE_PICTURE_REFERENCE_SET) {
                call(api, app, m::MAKE_PICTURE_REFERENCE_ADD, json!({"target": {"kind": "bitmap", "bitmap": "floor"}}));
            }
            let needs_run = matches!(name, m::MAKE_PICTURE_RESULT | m::MAKE_PICTURE_PICK | m::MAKE_PICTURE_MORE | m::MAKE_PICTURE_STOP | m::MAKE_PICTURE_KEEP);
            if needs_run || matches!(name, m::MAKE_PICTURE_QUOTE | m::MAKE_PICTURE_START) {
                call(api, app, m::MAKE_PICTURE_DRAFT, json!({"notes": "A round badge", "size": [8, 8], "package": "mine", "tag": "ui\\badge"}));
                call(api, app, m::MAKE_PICTURE_QUOTE, json!({}));
            }
            if needs_run {
                let id = call(api, app, m::MAKE_PICTURE_START, json!({}))["id"].as_u64().unwrap();
                let result = finish_picture(api, app, id);
                assert_eq!(result["state"], "done", "{result}");
            }
        }
        return;
    }
    std::fs::create_dir_all(t.path("out")).unwrap();
    std::fs::write(t.path("out/gen.go"), SCRIPT).unwrap();
    if matches!(name, m::MAKE_LIKE_RESULT | m::MAKE_LIKE_KEEP) {
        let set = call(api, app, m::MAKE_LIKE, json!({"bitmap": "floor", "n": 1}))["set"].as_u64().unwrap();
        finish(api, app, set);
    }
    if matches!(name, m::MAKE_CODE_RESULT | m::MAKE_CODE_KEEP)
        && let Ok(r) = api.call(app, m::MAKE_CODE_RUN, json!({"script": t.path("out/gen.go").display().to_string()}))
    {
        let id = r["id"].as_u64().unwrap();
        for _ in 0..12000 {
            if app.make_code_report(Some(id)).is_ok_and(|r| r["state"] != "running") {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[test]
fn make_picture_uses_words_for_disc_art_and_pixels_for_a_picked_file() {
    let t = Temp::new("make-picture");
    let (mut api, mut app, requests) = open(&t);
    let target = json!({"kind": "bitmap", "bitmap": "floor"});
    let draft = call(&mut api, &mut app, m::MAKE_PICTURE_OPEN, json!({"target": target}));
    assert_eq!(draft["references"][0]["protected"], true);
    assert_eq!(draft["references"][0]["send_pixels"], true);
    assert_eq!(draft["references"][0]["picked"], false);
    assert!(app.make_picture_start_window().unwrap_err().starts_with("ai.disc_upload"));
    assert!(draft["run"].is_null());
    let protected = crate::api::tools::check_window(&app).unwrap_err();
    assert_eq!(protected.data.unwrap()["why"], "ai.disc_upload");
    assert!(!app.maker.from_api, "the owner gets the window back after an API call");

    let reference = t.path("own.png");
    let png = bitmap_edit::encode_png(1, 1, &[82, 102, 122, 240]).unwrap();
    std::fs::write(&reference, png).unwrap();
    let draft = call(&mut api, &mut app, m::MAKE_PICTURE_REFERENCE_ADD, json!({"file": reference}));
    assert_eq!(draft["references"][1]["protected"], false);
    let draft = call(&mut api, &mut app, m::MAKE_PICTURE_REFERENCE_SET, json!({"index": 1, "role": "colours"}));
    assert_eq!(draft["references"][1]["role"], "colours");
    call(&mut api, &mut app, m::MAKE_PICTURE_DRAFT, json!({"notes": "An angular badge", "package": "mine", "tag": "ui\\badge"}));

    let quote = call(&mut api, &mut app, m::MAKE_PICTURE_QUOTE, json!({}));
    assert_eq!(quote["source"], "fake");
    assert_eq!(quote["size"], json!([4, 4]));
    assert_eq!(quote["count"], 1);
    assert_eq!(quote["alternatives"], 4);
    assert!(requests.lock().unwrap().is_empty());

    let err = api.call(&mut app, m::MAKE_PICTURE_START, json!({})).unwrap_err();
    assert_eq!(err.code, code::REFUSED);
    assert_eq!(err.data.unwrap()["error"], "ai.disc_upload");
    assert_eq!(code_of(api.call(&mut app, m::MAKE_PICTURE_START, json!({"confirm": true}))), code::INVALID_PARAMS);
    assert!(requests.lock().unwrap().is_empty());

    let started = api.call_as_chat(&mut app, m::MAKE_PICTURE_START, json!({"words_only": true}), None).unwrap();
    let id = started["id"].as_u64().unwrap();
    let result = finish_picture(&mut api, &mut app, id);
    assert_eq!(result["state"], "done", "{result}");
    assert_eq!(result["alternatives"].as_array().unwrap().len(), 4);
    assert_eq!(result["outputs"].as_array().unwrap().len(), 1);
    let before = call(&mut api, &mut app, m::MAKE_PICTURE_DRAFT, json!({"before":true}));
    assert_eq!(before["before"], true);
    let result = call(&mut api, &mut app, m::MAKE_PICTURE_PICK, json!({"index":2}));
    assert_eq!(call(&mut api, &mut app, m::MAKE_PICTURE_DRAFT, json!({}))["before"], false);
    assert_eq!(result["picked"], 2);
    assert_eq!(result["outputs"][0]["path"], result["alternatives"][2]["path"]);
    assert!(api.call(&mut app, m::MAKE_PICTURE_PICK, json!({"index":4})).is_err());
    let still = call(&mut api, &mut app, m::MAKE_PICTURE_RESULT, json!({}));
    assert_eq!(still["picked"], 2);
    let output = result["outputs"][0]["path"].as_str().unwrap();
    let (w, h, _) = bitmap_edit::decode_png(&std::fs::read(output).unwrap()).unwrap();
    assert_eq!((w, h), (4, 4));
    {
        let sent = requests.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].references.len(), 1);
        assert!(sent[0].prompt.contains("An angular badge"));
        assert!(sent[0].prompt.contains("4 by 4"), "{}", sent[0].prompt);
    }
    call(&mut api, &mut app, m::MAKE_PICTURE_KEEP, json!({"id": id}));
    let kept = call(&mut api, &mut app, m::MAKE_PICTURE_RESULT, json!({"id": id}));
    assert!(kept["kept"].is_object(), "{kept}");
    let refusal = crate::api::scope::chat_refusal(m::MAKE_PICTURE_KEEP).unwrap();
    assert_eq!(refusal.data.unwrap()["why"], "owner_only");
}

#[test]
fn picture_draft_view_and_more_do_not_start_a_job_or_grant_a_pick() {
    let t = Temp::new("picture-more");
    let (mut api, mut app, requests) = open(&t);
    call(&mut api, &mut app, m::MAKE_PICTURE_OPEN, json!({}));
    let draft = call(&mut api, &mut app, m::MAKE_PICTURE_DRAFT, json!({"notes":"A blue badge", "size":[8,8], "view":"flat", "part":null}));
    assert_eq!(draft["view"], "flat");
    assert!(draft["part"].is_null());
    assert_eq!(code_of(api.call(&mut app, m::MAKE_PICTURE_DRAFT, json!({"before":true}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::MAKE_PICTURE_DRAFT, json!({"view":"grid"}))), code::INVALID_PARAMS);
    assert!(api.call(&mut app, m::MAKE_PICTURE_DRAFT, json!({"view":"model", "part":0})).is_err());
    assert_eq!(call(&mut api, &mut app, m::MAKE_PICTURE_DRAFT, json!({}))["view"], "flat");
    let id = call(&mut api, &mut app, m::MAKE_PICTURE_START, json!({}))["id"].as_u64().unwrap();
    assert_eq!(finish_picture(&mut api, &mut app, id)["state"], "done");
    call(&mut api, &mut app, m::MAKE_PICTURE_PICK, json!({"id":id, "index":1}));
    let draft = call(&mut api, &mut app, m::MAKE_PICTURE_MORE, json!({"id":id}));
    assert_eq!(draft["references"].as_array().unwrap().len(), 1);
    assert_eq!(draft["references"][0]["picked"], false);
    assert_eq!(draft["run"], id);
    assert_eq!(requests.lock().unwrap().len(), 1);
}

#[test]
fn stop_still_finds_the_job_after_edits_to_the_next_request() {
    let t = Temp::new("picture-stop");
    let (mut api, mut app, _) = open(&t);
    let (source, go) = FakeSource::gated();
    app.imagegen.set_source(Arc::new(source));
    call(&mut api, &mut app, m::MAKE_PICTURE_OPEN, json!({}));
    call(&mut api, &mut app, m::MAKE_PICTURE_DRAFT, json!({"notes":"A blue badge", "size":[8,8]}));
    let started = call(&mut api, &mut app, m::MAKE_PICTURE_START, json!({}));
    let draft = call(&mut api, &mut app, m::MAKE_PICTURE_DRAFT, json!({"notes":"A green badge"}));
    assert_eq!(draft["run"], started["id"]);
    assert_eq!(code_of(api.call(&mut app, m::MAKE_PICTURE_DRAFT, json!({"size":[4,4]}))), code::REFUSED);
    let reference = json!({"target":{"kind":"bitmap","bitmap":"floor"}});
    let draft = call(&mut api, &mut app, m::MAKE_PICTURE_REFERENCE_ADD, reference);
    assert_eq!(draft["run"], started["id"]);
    assert_eq!(draft["references"][0]["picked"], false);
    let stopped = call(&mut api, &mut app, m::MAKE_PICTURE_STOP, json!({}));
    drop(go);
    assert_eq!(stopped["id"], started["id"]);
    assert_eq!(stopped["state"], "stopped");
    assert!(stopped["kept"].is_null());
}

#[test]
fn make_picture_reference_edits_keep_unknown_and_marked_files_protected() {
    let t = Temp::new("make-picture-origin");
    let (mut api, mut app, requests) = open(&t);
    call(&mut api, &mut app, m::MAKE_PICTURE_OPEN, json!({}));
    let target = json!({"kind": "bitmap", "bitmap": "floor"});
    let draft = call(&mut api, &mut app, m::MAKE_PICTURE_REFERENCE_ADD, json!({"target": target, "role": "shape"}));
    assert_eq!(draft["references"][0]["protected"], true);
    assert_eq!(draft["references"][0]["role"], "shape");

    let unknown = t.path("data/studio/unmarked.png");
    std::fs::create_dir_all(unknown.parent().unwrap()).unwrap();
    let png = bitmap_edit::encode_png(1, 1, &[11, 12, 13, 255]).unwrap();
    std::fs::write(&unknown, &png).unwrap();
    assert_eq!(code_of(api.call(&mut app, m::MAKE_PICTURE_REFERENCE_SET, json!({"index": 8, "remove": true}))), code::INVALID_PARAMS);
    call(&mut api, &mut app, m::MAKE_PICTURE_REFERENCE_SET, json!({"index": 0, "remove": true}));

    let draft = call(&mut api, &mut app, m::MAKE_PICTURE_REFERENCE_ADD, json!({"file": unknown}));
    assert_eq!(draft["references"][0]["protected"], true);
    call(&mut api, &mut app, m::MAKE_PICTURE_DRAFT, json!({"notes": "A square badge", "tag": "ui\\square", "package": "mine"}));
    let err = api.call(&mut app, m::MAKE_PICTURE_START, json!({})).unwrap_err();
    assert_eq!(err.code, code::REFUSED);
    assert_eq!(err.data.unwrap()["error"], "ai.disc_upload");

    let marked = t.path("copy.png");
    std::fs::write(&marked, ::content::disc_mark::seal_png(&png).unwrap()).unwrap();
    let draft = call(&mut api, &mut app, m::MAKE_PICTURE_REFERENCE_ADD, json!({"file": marked}));
    assert_eq!(draft["references"].as_array().unwrap().len(), 2);
    assert_eq!(draft["references"][1]["protected"], true);
    let draft = call(&mut api, &mut app, m::MAKE_PICTURE_REFERENCE_SET, json!({"index": 0, "remove": true}));
    assert_eq!(draft["references"].as_array().unwrap().len(), 1);
    let draft = call(&mut api, &mut app, m::MAKE_PICTURE_REFERENCE_SET, json!({"index": 0, "send_pixels": false}));
    assert_eq!(draft["references"][0]["send_pixels"], false);
    app.maker.ui.picture.as_mut().unwrap().references[0].picked = true;
    let draft = call(&mut api, &mut app, m::MAKE_PICTURE_REFERENCE_SET, json!({"index":0, "send_pixels":true}));
    assert_eq!(draft["references"][0]["picked"], false);
    assert!(app.make_picture_start_window().unwrap_err().starts_with("ai.disc_upload"));
    assert_eq!(code_of(api.call(&mut app, m::MAKE_PICTURE_REFERENCE_SET, json!({"index":0, "picked":true}))), code::INVALID_PARAMS);
    call(&mut api, &mut app, m::MAKE_PICTURE_REFERENCE_SET, json!({"index":0, "send_pixels":false}));
    call(&mut api, &mut app, m::MAKE_PICTURE_QUOTE, json!({}));
    assert!(requests.lock().unwrap().is_empty());
    let id = call(&mut api, &mut app, m::MAKE_PICTURE_START, json!({}))["id"].as_u64().unwrap();
    let result = finish_picture(&mut api, &mut app, id);
    assert_eq!(result["state"], "done", "{result}");
    assert!(requests.lock().unwrap()[0].references.is_empty());
}

#[test]
fn make_picture_paid_sources_leave_the_start_to_the_owner() {
    let t = Temp::new("make-picture-paid");
    let (mut api, mut app, _) = open(&t);
    call(&mut api, &mut app, m::MAKE_PICTURE_OPEN, json!({"target": {"kind": "bitmap", "bitmap": "floor"}}));
    app.imagegen.set_source(Arc::new(crate::imagegen::openai::OpenAi::default()));
    use crate::api::tools::gate::owner_refusal;
    assert!(owner_refusal(&app, m::MAKE_PICTURE_START, &json!({})).is_none());
    let paid = owner_refusal(&app, m::MAKE_PICTURE_START, &json!({"words_only": true})).unwrap();
    assert_eq!(paid.code, code::REFUSED);
    assert_eq!(paid.data.unwrap()["why"], "paid");
    app.maker.ui.picture.as_mut().unwrap().provider = Some("codex");
    assert!(owner_refusal(&app, m::MAKE_PICTURE_START, &json!({"words_only": true})).is_none());
}

#[test]
fn make_like_sends_words_and_numbers_never_the_originals_pixels() {
    let t = Temp::new("make-like");
    let (mut api, mut app, requests) = open(&t);
    let r = call(&mut api, &mut app, m::MAKE_LIKE, json!({"bitmap": "floor", "n": 2, "notes": "a round blue badge"}));
    let set = r["set"].as_u64().unwrap();
    assert_eq!(r["game"], "halo2");
    assert_eq!(r["jobs"].as_array().unwrap().len(), 2);
    assert_eq!(r["traits"]["size"], json!([4, 4]));
    assert_eq!(r["traits"]["palette"][0]["hex"], "#c83818");
    let done = finish(&mut api, &mut app, set);
    assert_eq!(done["state"], "done", "{done}");
    // Every request had no reference picture and the traits in its prompt.
    let sent = requests.lock().unwrap();
    assert_eq!(sent.len(), 2);
    for req in sent.iter() {
        assert!(req.references.is_empty());
        assert_eq!(req.size, Some((4, 4)));
        assert!(req.prompt.contains("Measured on the original: 4 by 4 pixels"), "{}", req.prompt);
        assert!(req.prompt.contains("a round blue badge"));
        assert!(req.prompt.contains("You are not shown the asset"));
    }
    // The original's picture is kept where a briefed job refuses it, and
    // the sheet is the original beside both candidates at game size.
    let original = std::path::PathBuf::from(done["original"]["path"].as_str().unwrap());
    assert!(original.starts_with(t.path("data/reference/make")), "{}", original.display());
    let sheet = std::path::PathBuf::from(done["sheet"].as_str().unwrap());
    let (w, h, _) = bitmap_edit::decode_png(&std::fs::read(&sheet).unwrap()).unwrap();
    assert_eq!(w, 8 + 3 * (4 + 8));
    assert_eq!(h, 4 + 16);
    assert!(crate::api::reference::is_reference_data(&app, &sheet));
    assert_eq!(done["candidates"].as_array().unwrap().len(), 2);
}

#[test]
fn a_halo_3_asset_takes_no_halo_2_card_and_says_its_source() {
    let t = Temp::new("make-like-h3");
    let (mut api, mut app, requests) = open(&t);
    let r = call(&mut api, &mut app, m::MAKE_LIKE, json!({"bitmap": "floor", "n": 1, "game": "halo3"}));
    assert_eq!(r["source"]["kind"], "traits");
    assert_eq!(r["source"]["game"], "halo3");
    assert_eq!(r["source"]["cards"], json!([]));
    assert!(r["source"]["note"].as_str().unwrap().contains("halo3"));
    assert!(r["cite"].as_str().unwrap().starts_with("no card:"));
    finish(&mut api, &mut app, r["set"].as_u64().unwrap());
    let sent = requests.lock().unwrap();
    assert!(sent[0].prompt.contains("Style source: a halo3 asset"));
    assert!(sent[0].references.is_empty());
}

#[test]
fn keep_imports_the_candidate_with_its_provenance_and_the_chat_may_not() {
    let t = Temp::new("make-like-keep");
    let (mut api, mut app, _) = open(&t);
    let set = call(&mut api, &mut app, m::MAKE_LIKE, json!({"bitmap": "floor", "n": 1}))["set"].as_u64().unwrap();
    finish(&mut api, &mut app, set);
    let k = call(
        &mut api,
        &mut app,
        m::MAKE_LIKE_KEEP,
        json!({"set": set, "candidate": 0, "package": "mine", "tag": "ui\\made"}),
    );
    assert_eq!(k["tag"], "tag:bitm:halo2\\user\\mine-00000001\\ui\\made");
    let prov = std::fs::read_to_string(k["provenance"].as_str().unwrap()).unwrap();
    assert!(prov.contains("\"traits\"") && prov.contains("never sent"), "{prov}");
    assert!(t.path("data/packages/mine/bitmaps/made.png").is_file());
    assert!(code_of(api.call(&mut app, m::MAKE_LIKE_KEEP, json!({"set": set, "candidate": 9, "package": "mine", "tag": "ui\\x"}))) == code::INVALID_PARAMS);
    // The assistant's socket refuses both Keeps.
    for method in [m::MAKE_LIKE_KEEP, m::MAKE_CODE_KEEP] {
        assert!(crate::api::scope::chat_refusal(method).is_some(), "{method}");
    }
}

#[test]
fn make_like_refuses_a_second_set_while_one_runs_and_a_bad_n() {
    let t = Temp::new("make-like-busy");
    let (mut api, mut app, _) = open(&t);
    let (gated, go) = FakeSource::gated();
    app.imagegen.set_source(Arc::new(gated));
    let r = call(&mut api, &mut app, m::MAKE_LIKE, json!({"bitmap": "floor", "n": 1}));
    assert_eq!(code_of(api.call(&mut app, m::MAKE_LIKE, json!({"bitmap": "floor"}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::MAKE_LIKE, json!({"bitmap": "floor", "n": 9}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::MAKE_LIKE, json!({"bitmap": "floor", "game": "halo9"}))), code::INVALID_PARAMS);
    go.send(()).unwrap();
    finish(&mut api, &mut app, r["set"].as_u64().unwrap());
}

#[test]
fn make_code_ask_carries_the_contract_and_the_traits() {
    let t = Temp::new("make-code-ask");
    let (mut api, mut app, _) = open(&t);
    let r = call(
        &mut api,
        &mut app,
        m::MAKE_CODE_ASK,
        json!({"name": "badge", "pack": "mine", "like": {"bitmap": "floor"}, "notes": "a shield badge"}),
    );
    let text = r["request"].as_str().unwrap();
    assert!(text.contains("--describe") && text.contains("out.png") && text.contains("a shield badge"));
    assert!(text.contains("Measured on the original: 4 by 4 pixels"));
    assert_eq!(
        Path::new(r["script"].as_str().unwrap()),
        t.path("data/packages/mine/generators/badge.go")
    );
    assert_eq!(r["sent"], false);
    assert!(t.path("data/studio/make/request-badge/request.md").is_file());
    assert_eq!(code_of(api.call(&mut app, m::MAKE_CODE_ASK, json!({"name": "Bad Name"}))), code::INVALID_PARAMS);
}

#[cfg(target_os = "macos")]
#[test]
fn make_code_runs_the_script_with_sliders_previews_it_and_keeps_it_with_the_content() {
    let t = Temp::new("make-code");
    let (mut api, mut app, _) = open(&t);
    let script = t.path("gen.go");
    std::fs::write(&script, SCRIPT).unwrap();
    let s = script.display().to_string();
    let params = call(&mut api, &mut app, m::MAKE_CODE_PARAMS, json!({"script": s}));
    assert_eq!(params["output"], "png");
    assert_eq!(params["params"][0]["name"], "size");
    assert_eq!(params["params"][0]["max"], 16.0);
    // A value out of a slider's range is refused.
    assert_eq!(code_of(api.call(&mut app, m::MAKE_CODE_RUN, json!({"script": s, "values": {"size": 99}}))), code::INVALID_PARAMS);
    let id = call(&mut api, &mut app, m::MAKE_CODE_RUN, json!({"script": s, "name": "swatch", "values": {"size": 6}}))["id"]
        .as_u64()
        .unwrap();
    let r = loop {
        let r = call(&mut api, &mut app, m::MAKE_CODE_RESULT, json!({"id": id}));
        if r["state"] != "running" {
            break r;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(r["state"], "done", "{r}");
    assert_eq!((r["output"]["width"].clone(), r["output"]["height"].clone()), (json!(6), json!(6)));
    // An edit of the script is seen, and the tick runs the newest run again.
    assert!(app.make_code_tick().is_none());
    std::thread::sleep(Duration::from_millis(1100));
    std::fs::write(&script, SCRIPT.replace("\"made\"", "\"again\"")).unwrap();
    let again = app.make_code_tick().expect("the edited script runs again");
    assert_ne!(again, id);
    // The run before the edit no longer matches the script: Keep refuses it
    // and writes nothing.
    let stale = api.call(&mut app, m::MAKE_CODE_KEEP, json!({"id": id, "package": "mine", "tag": "ui\\swatch"}));
    assert_eq!(code_of(stale), code::REFUSED);
    assert!(!t.path("data/packages/mine/generators").exists());
    let r = loop {
        let r = call(&mut api, &mut app, m::MAKE_CODE_RESULT, json!({"id": again}));
        if r["state"] != "running" {
            break r;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(r["state"], "done", "{r}");
    assert_eq!(r["script_current"], true);
    // The page shows this script's newest run, and keeps no picture as a
    // sound.
    assert_eq!(app.make_code_latest(&script), Some(again));
    let as_sound = app.make_code_keep_as(crate::app::new_asset::Made::Sound, again, "mine", "ui\\swatch", false);
    assert!(matches!(as_sound, Err(crate::app::assets::CopyRefusal::Refused(_))), "{as_sound:?}");
    // The owner's Keep puts the output, the script and its values in the
    // package: the recipe in the asset's own folder.
    let k = call(&mut api, &mut app, m::MAKE_CODE_KEEP, json!({"id": again, "package": "mine", "tag": "ui\\swatch"}));
    assert_eq!(k["tag"], "tag:bitm:halo2\\user\\mine-00000001\\ui\\swatch");
    let recipe = t.path("data/packages/mine/generators/bitmaps/swatch");
    assert!(std::fs::read_to_string(recipe.join("swatch.go")).unwrap().contains("\"again\""));
    assert!(std::fs::read_to_string(recipe.join("swatch.params.json")).unwrap().contains("\"size\": 6"));
    let record = std::fs::read_to_string(recipe.join("swatch.generator.json")).unwrap();
    assert!(record.contains("script_sha256") && record.contains("generators/bitmaps/swatch/swatch.go"), "{record}");
    // A second asset kept from the same script under another tag gets its
    // own recipe folder; the first one's files are untouched.
    let first = std::fs::read(recipe.join("swatch.params.json")).unwrap();
    let k = call(&mut api, &mut app, m::MAKE_CODE_KEEP, json!({"id": again, "package": "mine", "tag": "ui\\patch"}));
    assert_eq!(k["tag"], "tag:bitm:halo2\\user\\mine-00000001\\ui\\patch");
    assert!(t.path("data/packages/mine/generators/bitmaps/patch/swatch.go").is_file());
    assert_eq!(std::fs::read(recipe.join("swatch.params.json")).unwrap(), first);
    // A leftover recipe where a new asset's would go is refused unless replaced.
    let leftover = t.path("data/packages/mine/generators/bitmaps/badge");
    std::fs::create_dir_all(&leftover).unwrap();
    std::fs::write(leftover.join("old.go"), "old").unwrap();
    let keep = |replace: bool| json!({"id": again, "package": "mine", "tag": "ui\\badge", "replace": replace});
    assert_eq!(code_of(api.call(&mut app, m::MAKE_CODE_KEEP, keep(false))), code::REFUSED);
    assert!(leftover.join("old.go").is_file());
    assert!(!t.path("data/packages/mine/bitmaps/badge.png").exists(), "nothing imported");
    call(&mut api, &mut app, m::MAKE_CODE_KEEP, keep(true));
    assert!(!leftover.join("old.go").exists());
    assert!(leftover.join("swatch.go").is_file());
}

#[test]
fn make_kinds_lists_each_kind_by_classic_and_ai_bitmap_first_and_makes_nothing() {
    let t = Temp::new("make-kinds");
    let (mut api, mut app, requests) = open(&t);
    let before = std::fs::read(t.path("data/packages/mine/package.toml")).unwrap();
    let r = call(&mut api, &mut app, m::MAKE_KINDS, json!({}));
    assert_eq!(r["source"], "fake");
    let kinds = r["kinds"].as_array().unwrap();
    let ids: Vec<&str> = kinds.iter().map(|k| k["kind"].as_str().unwrap()).collect();
    assert_eq!(ids, ["bitmap", "sound", "model", "shader", "material", "effect"]);
    let cell = |kind: &str, route: &str| kinds.iter().find(|k| k["kind"] == kind).unwrap()[route].clone();
    // The bitmap's two makers run here: a local package, the fake source.
    assert_eq!(cell("bitmap", "classic")["state"], "ready", "{}", cell("bitmap", "classic"));
    let ai = cell("bitmap", "ai");
    assert_eq!(ai["state"], "ready", "{ai}");
    assert_eq!(ai["source"], "fake");
    assert!(ai["methods"].as_array().unwrap().contains(&json!("make.like")));
    assert!(ai["input"].as_str().unwrap().contains("picked pictures"));
    // Kinds with no generator say so; the material needs a block-out.
    for kind in ["sound", "model", "shader", "effect"] {
        let c = cell(kind, "ai");
        assert_eq!(c["state"], "none", "{kind}");
        assert!(c["none"].as_str().is_some_and(|why| !why.is_empty()), "{kind}");
    }
    for kind in ["sound", "model", "shader", "effect"] {
        assert_eq!(cell(kind, "classic")["state"], "ready", "{kind}: {}", cell(kind, "classic"));
    }
    assert_eq!(cell("material", "classic")["state"], "needs");
    assert_eq!(cell("material", "classic")["missing"], json!(["a block-out map open"]));
    // One kind, and a kind there is none of.
    let one = call(&mut api, &mut app, m::MAKE_KINDS, json!({"kind": "sound"}));
    assert_eq!(one["kinds"].as_array().unwrap().len(), 1);
    assert_eq!(code_of(api.call(&mut app, m::MAKE_KINDS, json!({"kind": "texture"}))), code::INVALID_PARAMS);
    // Reading the table generates and writes nothing.
    assert!(requests.lock().unwrap().is_empty());
    assert_eq!(std::fs::read(t.path("data/packages/mine/package.toml")).unwrap(), before);
}

#[test]
fn new_opens_the_page_on_the_maker_that_was_asked_for_and_makes_nothing() {
    use crate::app::asset_maker::New;
    use crate::asset_maker::View;
    let t = Temp::new("make-new");
    let (_, mut app, requests) = open(&t);
    for (what, view) in [(New::Code, View::Code), (New::Like, View::Like)] {
        app.maker.ui.tag = "ui\\last".into();
        app.maker.ui.said = Some(Err("the last one's".into()));
        app.make_new(what);
        assert_eq!(app.page_key(app.front_page()), "make", "{what:?}");
        assert_eq!(app.maker.ui.view, view);
        // The other maker starts clean.
        assert!(app.maker.ui.tag.is_empty() && app.maker.ui.said.is_none(), "{what:?}");
    }
    assert!(requests.lock().unwrap().is_empty());
    assert!(app.maker.sets.is_empty() && app.maker.runs.is_empty());
    // An effect is a tag of its class.
    app.make_new(New::Tag(Some(map::FourCC(*b"effe"))));
    assert_eq!(app.edits.new_tag.as_ref().map(|d| d.group), Some(map::FourCC(*b"effe")));
}

#[test]
fn keep_waits_for_the_preview_of_the_candidates_beside_the_original() {
    let t = Temp::new("make-like-preview");
    let (mut api, mut app, _) = open(&t);
    let (gated, go) = FakeSource::gated();
    app.imagegen.set_source(Arc::new(gated));
    let set = call(&mut api, &mut app, m::MAKE_LIKE, json!({"bitmap": "floor", "n": 1}))["set"].as_u64().unwrap();
    let keep = json!({"set": set, "candidate": 0, "package": "mine", "tag": "ui\\early"});
    let early = api.call(&mut app, m::MAKE_LIKE_KEEP, keep.clone());
    assert_eq!(code_of(early), code::REFUSED);
    assert!(!t.path("data/packages/mine/bitmaps/early.png").exists());
    assert_eq!(call(&mut api, &mut app, m::MAKE_LIKE_RESULT, json!({"set": set}))["sheet_state"], "pending");
    // The sheet fails (its original is gone): it says why, Keep stays
    // refused, and it is not built again until Compare again.
    let original = std::path::PathBuf::from(
        call(&mut api, &mut app, m::MAKE_LIKE_RESULT, json!({"set": set}))["original"]["path"].as_str().unwrap(),
    );
    let bytes = std::fs::read(&original).unwrap();
    std::fs::remove_file(&original).unwrap();
    go.send(()).unwrap();
    let failed = finish(&mut api, &mut app, set);
    assert_eq!(failed["sheet_state"], "failed", "{failed}");
    assert!(failed["sheet_error"].as_str().is_some_and(|e| !e.is_empty()), "{failed}");
    std::fs::write(&original, bytes).unwrap();
    let again = call(&mut api, &mut app, m::MAKE_LIKE_RESULT, json!({"set": set}));
    assert_eq!(again["sheet_state"], "failed", "a failed sheet waits for Compare again");
    assert_eq!(code_of(api.call(&mut app, m::MAKE_LIKE_KEEP, keep.clone())), code::REFUSED);
    app.make_like_retry_sheet(set);
    let done = call(&mut api, &mut app, m::MAKE_LIKE_RESULT, json!({"set": set}));
    assert_eq!(done["sheet_state"], "ready", "{done}");
    assert!(done["sheet"].is_string(), "{done}");
    let k = call(&mut api, &mut app, m::MAKE_LIKE_KEEP, keep);
    assert_eq!(k["tag"], "tag:bitm:halo2\\user\\mine-00000001\\ui\\early");
}

#[test]
fn the_page_keeps_only_the_set_made_like_the_image_it_is_on() {
    let t = Temp::new("make-like-mine");
    let (mut api, mut app, _) = open(&t);
    assert_eq!(app.make_like_latest("floor", 0), None, "no set yet");
    let set = call(&mut api, &mut app, m::MAKE_LIKE, json!({"bitmap": "floor", "n": 1}))["set"].as_u64().unwrap();
    finish(&mut api, &mut app, set);
    assert_eq!(app.make_like_latest("floor", 0), Some(set));
    // Another image has no candidates: the page shows none, and a Keep
    // of this set for it is refused and writes nothing.
    assert_eq!(app.make_like_latest("floor", 1), None);
    assert_eq!(app.make_like_latest("other", 0), None);
    let wrong = app.make_like_keep_for(("floor", 1), set, 0, "mine", "ui\\wrong");
    assert!(matches!(wrong, Err(crate::app::assets::CopyRefusal::Refused(_))), "{wrong:?}");
    assert!(!t.path("data/packages/mine/bitmaps/wrong.png").exists());
    let k = app.make_like_keep_for(("floor", 0), set, 0, "mine", "ui\\right").unwrap();
    assert_eq!(k["tag"], "tag:bitm:halo2\\user\\mine-00000001\\ui\\right");
}

#[test]
fn a_kind_made_from_a_file_goes_in_the_package_under_its_tag() {
    use crate::app::asset_maker::MakeKind;

    let t = Temp::new("make-import");
    let (_api, mut app, _) = open(&t);
    let png = t.path("swatch.png");
    std::fs::write(&png, bitmap_edit::encode_png(2, 2, &[200u8; 16]).unwrap()).unwrap();
    let said = app.make_import(MakeKind::Bitmap, &png, "mine", "ui\\imported").unwrap();
    assert!(said.contains("tag:bitm:halo2\\user\\mine-00000001\\ui\\imported") && said.contains("mine"), "{said}");
    assert!(t.path("data/packages/mine/bitmaps/imported.png").is_file());
    // No tag given: the file's name makes one, as a dropped file's does.
    let png = t.path("second.png");
    std::fs::write(&png, bitmap_edit::encode_png(2, 2, &[90u8; 16]).unwrap()).unwrap();
    assert!(app.make_import(MakeKind::Bitmap, &png, "mine", "").unwrap().contains("bitmaps\\second"));
    // A kind that is not made from a file is refused.
    assert!(app.make_import(MakeKind::Shader, &png, "mine", "x").is_err());
}

#[test]
fn make_stage_shows_the_file_and_checks_its_destination_without_writing() {
    let t = Temp::new("make-stage");
    let (mut api, mut app, _) = open(&t);
    let path = t.path("sample.png");
    std::fs::write(&path, bitmap_edit::encode_png(4, 4, &[1, 2, 3, 125].repeat(16)).unwrap()).unwrap();
    let before = std::fs::read(t.path("data/packages/mine/package.toml")).unwrap();
    let r = call(&mut api, &mut app, m::MAKE_STAGE, json!({"file":path,"package":"mine","kind":"icon","name":"badge"}));
    assert_eq!(r["size"], json!([4,4]));
    assert_eq!(r["tag"], r"ui\icons\badge");
    assert_eq!(r["alpha"], true);
    assert_eq!(app.maker.ui.route, crate::asset_maker::Route::File);
    assert_eq!(std::fs::read(t.path("data/packages/mine/package.toml")).unwrap(), before);
}
