//! `font.*` over invented fonts (no disc): a folder with a font table, a
//! font file by path, pixels, metrics, kerning, a TTF import (the bundled
//! Inter), italic, the PNGs and Save, and the refusals.
use std::path::PathBuf;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::Api;
use crate::app::font_edit::tests::invented;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-fontapi-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
    fn s(&self, name: &str) -> String {
        self.path(name).display().to_string()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn setup(t: &Temp) -> (App, Api) {
    let fonts = t.path("fonts");
    std::fs::create_dir_all(&fonts).unwrap();
    std::fs::write(fonts.join("conduit-8"), invented()).unwrap();
    std::fs::write(fonts.join("font_table.txt"), "conduit-8\r\nconduit-8").unwrap();
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    api.call(app, method, params.clone())
        .unwrap_or_else(|e| panic!("{method} {params}: {e}"))
}

#[test]
fn the_methods_are_listed() {
    let t = Temp::new("listed");
    let (mut app, mut api) = setup(&t);
    let list = call(&mut api, &mut app, m::METHODS, json!({})).to_string();
    for name in [m::FONT_LIST, m::FONT_READ, m::FONT_GLYPH_SET, m::FONT_IMPORT, m::FONT_SAVE] {
        assert!(list.contains(name), "{name}");
    }
}

#[test]
fn a_folder_lists_and_reads() {
    let t = Temp::new("read");
    let (mut app, mut api) = setup(&t);
    // Nothing open: no source, no fonts, and why.
    let none = call(&mut api, &mut app, m::FONT_LIST, json!({}));
    assert!(none["unavailable"].is_string());
    let l = call(&mut api, &mut app, m::FONT_LIST, json!({"disc": t.s("fonts")}));
    assert_eq!(l["origin"]["kind"], "folder");
    assert_eq!(l["fonts"], json!([{"name": "conduit-8", "bytes": invented().len(), "slots": [0, 1]}]));
    let r = call(&mut api, &mut app, m::FONT_READ, json!({"font": "conduit-8", "units": "A-B"}));
    assert_eq!((r["ascent"].as_i64(), r["descent"].as_i64(), r["leading"].as_i64()), (Some(8), Some(2), Some(1)));
    assert_eq!(r["kerning"], json!([[65, 66, -1]]));
    assert_eq!(r["glyphs"][0]["char"], "A");
    assert_eq!(r["glyphs"][0]["width"], 3);
    assert_eq!(r["glyphs"][1]["y_offset"], 2);
    call(&mut api, &mut app, m::FONT_READ, json!({"units":"B","show":"glyph","text":"ABBA","scale":3}));
    assert_eq!(app.font_edit.show_glyph, Some((66, Some("ABBA".into()), 3)));
    // The text as the game draws it, and one glyph.
    let png = call(&mut api, &mut app, m::FONT_READ, json!({"text": "AB", "out": t.s("out/ab.png")}));
    assert_eq!(png["png"]["height"], 11);
    assert!(t.path("out/ab.png").is_file());
    let one = call(&mut api, &mut app, m::FONT_READ, json!({"units": "A", "out": t.s("out/a.png")}));
    assert_eq!((one["png"]["width"].as_u64(), one["png"]["height"].as_u64()), (Some(3), Some(8)));
    // A font the folder lacks.
    let e = api.call(&mut app, m::FONT_READ, json!({"font": "nope-9"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
}

#[test]
fn a_glyph_takes_pixels_metrics_and_kerning() {
    let t = Temp::new("set");
    let (mut app, mut api) = setup(&t);
    let path = t.s("fonts/conduit-8");
    let g = call(
        &mut api,
        &mut app,
        m::FONT_GLYPH_SET,
        json!({"path": path, "unit": "C", "pixels": {"width": 2, "height": 3, "alpha": [255, 0, 128, 255, 0, 255]}, "y_offset": 3}),
    );
    assert_eq!((g["width"].as_u64(), g["height"].as_u64(), g["y_offset"].as_i64()), (Some(2), Some(3), Some(3)));
    assert_eq!(g["edited"], true);
    let g = call(&mut api, &mut app, m::FONT_GLYPH_SET, json!({"unit": "A", "advance": 7, "kerning": [["A", "C", 2], [66, 65, -3]]}));
    assert_eq!(g["advance"], 7);
    assert_eq!(g["kerning"], 2);
    let r = call(&mut api, &mut app, m::FONT_READ, json!({"units": "A"}));
    assert_eq!(r["kerning"], json!([[65, 67, 2], [66, 65, -3]]));
    // The alphas the stream holds: 128 snaps to 8 of 15.
    let f = app.font_edit.open.as_ref().unwrap();
    let px = f.font().glyph(u16::from(b'C')).unwrap().pixels;
    assert_eq!(px.iter().map(|p| p >> 12).collect::<Vec<_>>(), [15, 0, 8, 15, 0, 15]);
    // Refusals: a wrong count, nothing to set, a pair with unit 0.
    for bad in [
        json!({"unit": "C", "pixels": {"width": 2, "height": 2, "alpha": [1]}}),
        json!({"unit": "C"}),
        json!({"unit": "AB", "advance": 1}),
        json!({"unit": "C", "kerning": [[0, 65, 1]]}),
    ] {
        let e = api.call(&mut app, m::FONT_GLYPH_SET, bad.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{bad}");
    }
}

#[test]
fn a_ttf_imports_and_italic_slants() {
    let t = Temp::new("import");
    let (mut app, mut api) = setup(&t);
    let ttf = t.path("inter.ttf");
    std::fs::write(&ttf, crate::theme::INTER_REGULAR).unwrap();
    call(&mut api, &mut app, m::FONT_LIST, json!({"disc": t.s("fonts")}));
    let i = call(
        &mut api,
        &mut app,
        m::FONT_IMPORT,
        json!({"font": "conduit-8", "ttf": ttf.display().to_string(), "size": 10, "range": "a-c,U+E000"}),
    );
    assert_eq!(i["imported"], json!([97, 98, 99]));
    assert_eq!(i["left"][0]["unit"], 0xe000);
    let r = call(&mut api, &mut app, m::FONT_READ, json!({"units": "a"}));
    let upright = r["glyphs"][0]["width"].as_u64().unwrap();
    let s = call(&mut api, &mut app, m::FONT_IMPORT, json!({"range": "a", "italic": 0.3}));
    assert_eq!(s["imported"], json!([97]));
    let r = call(&mut api, &mut app, m::FONT_READ, json!({"units": "a"}));
    assert!(r["glyphs"][0]["width"].as_u64().unwrap() > upright);
    let e = api.call(&mut app, m::FONT_IMPORT, json!({"ttf": ttf.display().to_string()})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "size is required");
    let e = api.call(&mut app, m::FONT_IMPORT, json!({"italic": 9})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}

#[test]
fn save_writes_the_edited_font() {
    let t = Temp::new("save");
    let (mut app, mut api) = setup(&t);
    let e = api.call(&mut app, m::FONT_SAVE, json!({"out": t.s("x")})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "nothing open");
    call(&mut api, &mut app, m::FONT_GLYPH_SET, json!({"disc": t.s("fonts"), "font": "conduit-8", "unit": "A", "advance": 6}));
    let s = call(&mut api, &mut app, m::FONT_SAVE, json!({"out": t.s("saved/conduit-8")}));
    assert_eq!(s["edited"], true);
    let back = std::fs::read(t.path("saved/conduit-8")).unwrap();
    let f = font::Font::parse(&back).unwrap();
    assert_eq!(f.glyph(u16::from(b'A')).unwrap().record.advance, 6);
    let e = api.call(&mut app, m::FONT_SAVE, json!({"font": "other-8", "out": t.s("y")})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    // Another font over unsaved edits needs discard; saved edits do not.
    std::fs::write(t.path("fonts/other-8"), invented()).unwrap();
    call(&mut api, &mut app, m::FONT_LIST, json!({"disc": t.s("fonts")}));
    call(&mut api, &mut app, m::FONT_READ, json!({"font": "other-8"}));
    call(&mut api, &mut app, m::FONT_GLYPH_SET, json!({"unit": "A", "advance": 5}));
    let e = api.call(&mut app, m::FONT_READ, json!({"font": "conduit-8"})).unwrap_err();
    assert_eq!(e.code, code::UNSAVED);
    call(&mut api, &mut app, m::FONT_READ, json!({"font": "conduit-8", "discard": true}));
}
