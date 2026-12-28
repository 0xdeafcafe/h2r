//! Picture AI at both review sizes. The normal test uses invented pixels,
//! including the marked floor. The optional disc test only reads the
//! launcher's original here. The fake receives no pixels from a real disc.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dear_imgui_rs::Key;
use serde_json::Value;

use super::{Headless, ONE_CONTEXT};
use crate::app::graph::tests::Temp;
use crate::app::{App, tag_tests};
use crate::asset_maker::references::{Role, Target};
use crate::imagegen::{GenError, fake::FakeSource};
use crate::script::{Button, Step};

const SIZES: [[f32; 2]; 2] = [[1440.0, 900.0], [1000.0, 700.0]];
const MAKE: &str = "##maker-picture-go";
const NOTES: &str = "##maker-picture-notes";
const STOP: &str = "##maker-picture-stop";
const KEEP: &str = "##maker-picture-keep";
const BEFORE: &str = "##maker-picture-before";
const MORE: &str = "##maker-picture-more";
const FIRST: &str = "##maker-reference-thumb-0";

fn click(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.into(), Button::Left))
        .unwrap_or_else(|e| panic!("{part}: {e}"));
    h.frames(app, 3).unwrap();
}

fn shoot(h: &mut Headless, app: &mut App, state: &str, controls: &[&str]) {
    let dir = std::env::var_os("RUSH_KEEP").map(PathBuf::from)
        .unwrap_or_else(super::frame_shots::out_dir).join("picture-ai");
    std::fs::create_dir_all(&dir).unwrap();
    // Resize the same live document, keeping the in-flight job and selection.
    h.mouse([-100.0, -100.0], false);
    for [w, height] in SIZES {
        h.resize([w, height]);
        let path = dir.join(format!("picture-ai-{state}-{w}x{height}.png"));
        h.screenshot(app, 6, &path).unwrap();
        eprintln!("{}", path.display());
        for &id in controls {
            let (r, _) = h.scene.find(id).unwrap_or_else(|e| panic!("{state} {w} {id}: {e}"));
            assert!(r[0] >= 0.0 && r[1] >= 0.0 && r[2] <= w && r[3] <= height
                && r[2] > r[0] && r[3] > r[1], "{state} {w} {id}: {r:?}");
        }
        if controls.contains(&MORE) {
            let (before, _) = h.scene.find(BEFORE).unwrap();
            let mut last = before;
            for n in 0..4 {
                let (right, _) = h.scene.find(&format!("##maker-picture-output-{n}")).unwrap();
                assert!(right[0] >= last[2] && right[1] == before[1] && right[3] == before[3], "{state} {w}: result {n} falls out of the strip");
                last = right;
            }
            let (more, _) = h.scene.find(MORE).unwrap();
            assert!(more[0] >= last[2], "{state} {w}: More like this covers the result strip");
        }
    }
}

fn bitmap(name: &str) -> Target {
    Target::Bitmap { bitmap: name.into(), image: 0, package: None }
}

fn type_notes(h: &mut Headless, app: &mut App, text: &str) {
    click(h, app, NOTES);
    h.step(app, &Step::Type(text.into())).unwrap();
    h.frames(app, 2).unwrap();
    assert_eq!(app.maker.ui.picture.as_ref().unwrap().notes, text);
}

fn start(h: &mut Headless, app: &mut App) -> u64 {
    assert_eq!(app.make_picture_source(), "fake");
    let old = app.maker.ui.picture.as_ref().unwrap().run;
    click(h, app, MAKE);
    let id = app.maker.ui.picture.as_ref().unwrap().run;
    assert_ne!(id, old, "Make did not start a new job: {:?}", app.maker.ui.said);
    id.unwrap()
}

fn finish(h: &mut Headless, app: &mut App, id: u64, expected: &str) -> Value {
    // The image worker finishes before the alternatives have been fitted.
    assert!(app.imagegen.wait(id, Duration::from_secs(5)));
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        h.frames(app, 2).unwrap();
        let result = app.make_picture_result(id).unwrap();
        if result["state"] != "running" {
            assert_eq!(result["state"], expected, "{result}");
            h.frames(app, 3).unwrap();
            return result;
        }
        assert!(Instant::now() < until, "unfinished picture {id}: {result}");
    }
}

#[test]
fn the_make_page_shows_references_before_making_a_picture() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer(SIZES[0], 1.0) else { return };
    let temp = Temp::new("maker-reference-shots");
    let map = scenario_edit::fixture::fixture_with_textured_bsp();
    let map_dir = temp.path("map");
    std::fs::create_dir_all(&map_dir).unwrap();
    let (mut app, ..) = tag_tests::app_with_registry(&map_dir, map, tags::registry::Registry::builtin());
    let (fake, release) = FakeSource::gated();
    let fake = Arc::new(fake);
    app.imagegen.set_source(fake.clone());
    app.imagegen.set_root(temp.path("images"));
    app.make_picture_open(Some(bitmap(r"levels\test\bitmaps\floor")), false).unwrap();
    shoot(&mut h, &mut app, "flat-1", &[NOTES, FIRST, MAKE]);
    assert!(h.scene.find(KEEP).is_err() && h.scene.find(STOP).is_err());
    // A reference prepared by an agent replaces Make with a local pick.
    let mut api = crate::api::Api::new();
    api.call(&mut app, "make.picture.open", serde_json::json!({
        "target":{"kind":"bitmap","bitmap":"levels\\test\\bitmaps\\floor"}
    })).unwrap();
    const PICK: &str = "##maker-picture-pick-reference";
    shoot(&mut h, &mut app, "needs-pick", &[FIRST, PICK]);
    assert!(h.scene.find(MAKE).is_err());
    click(&mut h, &mut app, PICK);
    assert!(app.maker.ui.picture.as_ref().unwrap().references[0].picked);
    assert!(fake.requests.lock().unwrap().is_empty());
    h.scene.find(MAKE).unwrap();
    type_notes(&mut h, &mut app, "Paint the floor with alternating blue and ivory tiles.");
    let png = bitmap_edit::encode_png(64, 64, &FakeSource::picture("Colour study")).unwrap();
    let style = temp.path("Style study.png");
    std::fs::write(&style, &png).unwrap();
    app.take_file(style);
    app.make_picture_add_bytes("Colour study", &png, Role::Colours).unwrap();
    h.frames(&mut app, 4).unwrap();
    let draft = app.maker.ui.picture.as_ref().unwrap();
    assert_eq!(draft.references.len(), 3);
    assert!(draft.references[0].words_only && draft.references[0].send_pixels);
    for i in 0..3 {
        h.scene.find(&format!("##maker-reference-thumb-{i}")).unwrap();
    }
    // The non-window entry point cannot use even a picture chosen in the window.
    assert!(app.make_picture_start().unwrap_err().starts_with("ai.disc_upload"));
    // Sharing options belong to the selected picture's menu.
    assert!(h.scene.find("###menu-maker-reference-send-0").is_err());
    click(&mut h, &mut app, FIRST);
    h.scene.find("###menu-maker-reference-role-0-1").unwrap();
    click(&mut h, &mut app, "###menu-maker-reference-send-0");
    assert!(!app.maker.ui.picture.as_ref().unwrap().references[0].send_pixels);
    assert!(fake.requests.lock().unwrap().is_empty());

    let id = start(&mut h, &mut app);
    shoot(&mut h, &mut app, "flat-2", &[NOTES, STOP]);
    assert!(app.imagegen.busy());
    app.open_page("guide:sound").unwrap();
    h.frames(&mut app, 3).unwrap();
    release.send(()).unwrap();
    // No calls to make_picture_result here. The ordinary frame must finish
    // the job and mark the tab even while another document is in front.
    assert!(app.imagegen.wait(id, Duration::from_secs(5)));
    let until = Instant::now() + Duration::from_secs(10);
    while !app.maker.ui.picture.as_ref().unwrap().ready {
        assert!(Instant::now() < until, "the background tab never became ready");
        h.frames(&mut app, 2).unwrap();
    }
    let result = app.make_picture_result(id).unwrap();
    assert_eq!(result["state"], "done");
    assert_eq!(result["alternatives"].as_array().unwrap().len(), 4);
    assert_eq!(result["outputs"].as_array().unwrap().len(), 1);
    shoot(&mut h, &mut app, "ready-tab", &[]);
    app.open_page("make").unwrap();
    h.frames(&mut app, 5).unwrap();
    assert_eq!(app.maker.ui.picture.as_ref().unwrap().run, Some(id));
    assert!(!app.maker.ui.picture.as_ref().unwrap().ready);
    {
        let requests = fake.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].references.len(), 2, "the marked image contributes measurements only");
    }
    for i in 0..4 {
        h.scene.find(&format!("##maker-picture-output-{i}")).unwrap();
    }
    click(&mut h, &mut app, BEFORE);
    assert!(app.maker.ui.picture.as_ref().unwrap().before);
    shoot(&mut h, &mut app, "flat-before", &[BEFORE, KEEP]);
    click(&mut h, &mut app, "##maker-picture-output-2");
    assert!(!app.maker.ui.picture.as_ref().unwrap().before);
    let selected = app.make_picture_result(id).unwrap();
    assert_eq!(selected["picked"], 2);
    assert_eq!(selected["preview"], result["alternatives"][2]["path"]);
    shoot(&mut h, &mut app, "flat-3", &[BEFORE, "##maker-picture-output-3", KEEP, MORE, MAKE]);

    // More like this and editing a reference prepare another Make. Neither
    // sends a request or loses the variations the person is looking at.
    click(&mut h, &mut app, MORE);
    assert_eq!(app.maker.ui.picture.as_ref().unwrap().references.len(), 4, "{:?}", app.maker.ui.said);
    h.step(&mut app, &Step::Hover("##maker-reference-thumb-3".into())).unwrap();
    click(&mut h, &mut app, "##maker-reference-remove-3");
    let draft = app.maker.ui.picture.as_ref().unwrap();
    assert_eq!(draft.references.len(), 3);
    assert_eq!(draft.run, Some(id));
    click(&mut h, &mut app, FIRST);
    click(&mut h, &mut app, "###menu-maker-reference-use-0");
    assert!(app.maker.ui.picture.as_ref().unwrap().references[0].send_pixels);
    assert_eq!(fake.requests.lock().unwrap().len(), 1);

    // Only the invented floor goes through the marked-pixels path.
    let sent = start(&mut h, &mut app);
    release.send(()).unwrap();
    finish(&mut h, &mut app, sent, "done");
    {
        let requests = fake.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[1].references.len(), 3);
        let attached = std::fs::read(&requests[1].references[0]).unwrap();
        assert!(content::disc_mark::holds(&attached));
        let receipt = std::fs::read(requests[1].work_dir.join("make-picture.json")).unwrap();
        let receipt: Value = serde_json::from_slice(&receipt).unwrap();
        assert_eq!(receipt["recipient"], "fake");
        assert_eq!(receipt["disc_sent"].as_array().unwrap().len(), 1);
        assert!(receipt["sent_unix"].as_u64().unwrap() > 0);
    }
    click(&mut h, &mut app, "##maker-picture-output-1");
    click(&mut h, &mut app, KEEP);
    let kept = app.make_picture_result(sent).unwrap();
    assert_eq!(kept["picked"], 1);
    assert!(kept["kept"]["change"].is_string(), "{kept} {:?}", app.maker.ui.said);
    shoot(&mut h, &mut app, "kept", &[KEEP]);

    let stopped = start(&mut h, &mut app);
    click(&mut h, &mut app, STOP);
    drop(release);
    finish(&mut h, &mut app, stopped, "stopped");
    assert!(!app.imagegen.busy());
    shoot(&mut h, &mut app, "stopped", &[NOTES]);
}

#[test]
fn picture_ai_shows_one_way_out_of_a_failed_job() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer(SIZES[0], 1.0) else { return };
    let temp = Temp::new("maker-failed-shots");
    let mut app = App::new();
    app.set_data_root(temp.path("data"));
    app.imagegen.set_root(temp.path("jobs"));
    for (state, error, action) in [
        ("refused", GenError::NoImage("No picture came back".into()), "##maker-picture-retry"),
        ("disconnected", GenError::Unauthenticated("Sign in to make pictures".into()), "##maker-picture-connect"),
    ] {
        app.imagegen.set_source(Arc::new(FakeSource::failing(error)));
        app.make_picture_open(None, false).unwrap();
        h.frames(&mut app, 4).unwrap();
        if state == "refused" {
            shoot(&mut h, &mut app, "new", &[NOTES, "##maker-reference-add"]);
        }
        type_notes(&mut h, &mut app, "A cobalt blue flag with an ivory border.");
        let id = start(&mut h, &mut app);
        finish(&mut h, &mut app, id, "failed");
        shoot(&mut h, &mut app, state, &[action, NOTES]);
        assert!(h.scene.find(MAKE).is_err() && h.scene.find(KEEP).is_err());
    }
}

/// A disc supplies the real model and its UV islands. Map revisions can use
/// different names for the colour layer. Prefer the body over detail maps.
fn open_launcher(app: &mut App) {
    let mut names: Vec<_> = app.tags.tags().iter()
        .filter(|t| t.group == map::FourCC(*b"bitm") && t.name.contains(r"\rocket_launcher\"))
        .map(|t| t.name.clone())
        .collect();
    names.sort_by_key(|name| {
        let leaf = name.rsplit('\\').next().unwrap_or(name);
        let auxiliary = ["bump", "normal", "mask", "specular", "detail", "illum", "scope"]
            .iter().any(|&part| leaf.contains(part));
        (auxiliary, !leaf.contains("metal"), !leaf.contains("launcher"), name.len())
    });
    for name in &names {
        if app.make_picture_open(Some(bitmap(name)), true).is_err() {
            continue;
        }
        let draft = app.maker.ui.picture.as_mut().unwrap();
        for r in &mut draft.references {
            r.send_pixels = false;
        }
        let t = &draft.original.as_ref().unwrap().traits;
        let size = [t.width, t.height];
        if app.inline(|app| app.maker_part_count(&format!("bitm:{name}"), size)).is_ok_and(|n| n > 0) {
            eprintln!("Picture AI model uses {name}");
            return;
        }
    }
    panic!("No worn rocket launcher bitmap with selectable parts in {names:?}");
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn picture_ai_on_the_rocket_launcher() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let disc = super::cine_shots::disc().expect("missing disc/halo2.iso or H2_DISC");
    let (temp, mut app) = super::tagdata_1::disc_map(&disc, "coagulation");
    app.wait_loads();
    app.sync_tags();
    let (fake, release) = FakeSource::gated();
    let fake = Arc::new(fake);
    app.imagegen.set_source(fake.clone());
    app.imagegen.set_root(temp.0.join("jobs"));
    open_launcher(&mut app);
    let Some(mut h) = super::gate::renderer(SIZES[0], 1.0) else { return };
    const MODEL: &str = "##maker-picture-model";
    const SCOPE: &str = "##maker-picture-scope";
    shoot(&mut h, &mut app, "1", &[MODEL, NOTES, SCOPE, MAKE]);
    // Hit the actual surface. Its projected centre can be empty, or
    // another material, so choose a visible texel in the current framing.
    let ([x, y, right, bottom], _) = h.scene.find(MODEL).unwrap();
    let size = [(right - x).round() as u32, (bottom - y).round() as u32];
    let (tag, dims) = app.make_picture_model_target().unwrap();
    let (at, part) = app.inline(|app| {
        (1..20).flat_map(|j| (1..20).map(move |i| [i, j])).find_map(|p| {
            let at = [0, 1].map(|i| (size[i] as f32 * p[i] as f32 / 20.0).floor());
            let part = app.maker_pick_part(&tag, dims, size, Default::default(), at).ok()??;
            Some((at, part))
        })
    }).expect("a visible launcher part");
    click(&mut h, &mut app, &format!("{},{}", x + at[0], y + at[1]));
    assert_eq!(app.maker.ui.picture.as_ref().unwrap().part, Some(part));
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
    click(&mut h, &mut app, SCOPE);
    click(&mut h, &mut app, "maker-picture-part-0");
    let draft = app.maker.ui.picture.as_ref().unwrap();
    assert_eq!(draft.part, Some(0));
    assert!(draft.mask.is_some());
    shoot(&mut h, &mut app, "part", &[MODEL, SCOPE]);
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
    let draft = app.maker.ui.picture.as_ref().unwrap();
    assert!(draft.part.is_none() && draft.mask.is_none());
    type_notes(&mut h, &mut app, "Paint the casing safety orange with two white bands.");
    let id = start(&mut h, &mut app);
    shoot(&mut h, &mut app, "2", &[MODEL, STOP]);
    release.send(()).unwrap();
    finish(&mut h, &mut app, id, "done");
    assert!(fake.requests.lock().unwrap().iter().all(|r| r.references.is_empty()));
    click(&mut h, &mut app, BEFORE);
    shoot(&mut h, &mut app, "before", &[MODEL, BEFORE, KEEP]);
    click(&mut h, &mut app, "##maker-picture-output-1");
    shoot(&mut h, &mut app, "3", &[MODEL, BEFORE, KEEP, MORE]);
    click(&mut h, &mut app, "##maker-view-mode-1");
    shoot(&mut h, &mut app, "texture", &[BEFORE, KEEP, MORE]);
    assert!(h.scene.find(MODEL).is_err());
}
