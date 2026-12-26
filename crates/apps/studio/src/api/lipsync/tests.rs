//! `lipsync.*` over the invented voiced sound (`api/sound/tests.rs`'s
//! mouth map: permutation 0 has a 52-tick curve rising 0 to 255,
//! permutation 1 is unvoiced). No game data.
use std::path::PathBuf;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::api::Api;
use crate::app::tag_tests;

const SND: &str = r"snd!:objects\test\blaster";
const TICKS: usize = 52;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-lipsync-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(t: &Temp) -> (crate::App, Api) {
    let (mut app, ..) =
        tag_tests::app_with_registry(&t.0, crate::api::sound::tests::mouth_map(), tag_tests::registry());
    app.audition.headless = true;
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut crate::App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

#[test]
fn a_rising_curve_reads_as_two_keys_from_closed_to_open() {
    let t = Temp::new("read");
    let (mut app, mut api) = open(&t);
    let r = call(&mut api, &mut app, m::LIPSYNC_READ, json!({"tag": SND}));
    assert_eq!(r["ticks"], TICKS);
    assert_eq!(r["hz"], 30);
    assert_eq!(r["keys"], json!([{"tick": 0, "value": 0.0}, {"tick": TICKS - 1, "value": 1.0}]));
    assert_eq!(r["shapes"][0], "closed");
    assert_eq!(r["shapes"][TICKS - 1], "open");
    assert_eq!(r["edited"], false);
    // At tolerance 0 the integer rounding of the ramp keeps more keys.
    let r = call(&mut api, &mut app, m::LIPSYNC_READ, json!({"tag": SND, "tolerance": 0.0}));
    assert!(r["keys"].as_array().unwrap().len() >= 2);
}

#[test]
fn keys_redraw_the_curve_at_its_length_as_one_mouth_write() {
    let t = Temp::new("set");
    let (mut app, mut api) = open(&t);
    let r = call(&mut api, &mut app, m::LIPSYNC_SET, json!({"tag": SND, "add": {"tick": 10, "value": 1.0}}));
    assert_eq!(r["written"]["ticks"], TICKS);
    assert_eq!(r["edited"], true);
    assert!(r["keys"].as_array().unwrap().iter().any(|k| k["tick"] == 10 && k["value"] == 1.0));
    // sound.mouth shows the same curve.
    let mouth = call(&mut api, &mut app, m::SOUND_MOUTH, json!({"tag": SND}));
    assert_eq!(mouth["curve"][10], 1.0);
    // The whole list: closed throughout.
    let r = call(
        &mut api,
        &mut app,
        m::LIPSYNC_SET,
        json!({"tag": SND, "keys": [{"tick": 0, "value": 0.0}, {"tick": TICKS - 1, "value": 0.0}]}),
    );
    assert!(r["shapes"].as_array().unwrap().iter().all(|s| s == "closed"));
    // It undoes as a mouth redraw.
    call(&mut api, &mut app, m::SOUND_MOUTH, json!({"undo": true}));
    let mouth = call(&mut api, &mut app, m::SOUND_MOUTH, json!({"tag": SND}));
    assert_eq!(mouth["curve"][10], 1.0);
}

#[test]
fn auto_draws_from_the_permutations_audio_and_names_its_method() {
    let t = Temp::new("auto");
    let (mut app, mut api) = open(&t);
    let r = call(&mut api, &mut app, m::LIPSYNC_AUTO, json!({"tag": SND, "gain": 1.5}));
    assert_eq!(r["written"]["ticks"], TICKS);
    assert_eq!(r["method"], "phonemes");
    let c = &r["classes"];
    let total: u64 = ["silence", "vowel", "fricative", "closure"].iter().map(|k| c[*k].as_u64().unwrap()).sum();
    assert_eq!(total, TICKS as u64);
    let r = call(&mut api, &mut app, m::LIPSYNC_AUTO, json!({"tag": SND, "phonemes": false}));
    assert_eq!(r["method"], "energy");
}

#[test]
fn unvoiced_bad_params_and_unsaid_lines_are_refused() {
    let t = Temp::new("refuse");
    let (mut app, mut api) = open(&t);
    let code_of = |api: &mut Api, app: &mut crate::App, method: &str, p: Value| api.call(app, method, p).unwrap_err().code;
    assert_eq!(code_of(&mut api, &mut app, m::LIPSYNC_READ, json!({"tag": SND, "permutation": 1})), code::REFUSED);
    assert_eq!(
        code_of(&mut api, &mut app, m::LIPSYNC_SET, json!({"tag": SND, "remove": 0, "add": {"tick": 1, "value": 0.5}})),
        code::INVALID_PARAMS
    );
    assert_eq!(
        code_of(&mut api, &mut app, m::LIPSYNC_SET, json!({"tag": SND, "add": {"tick": 1, "value": 2.0}})),
        code::INVALID_PARAMS
    );
    assert_eq!(code_of(&mut api, &mut app, m::LIPSYNC_AUTO, json!({"tag": SND, "line": 99})), code::REFUSED);
    assert_eq!(code_of(&mut api, &mut app, m::LIPSYNC_READ, json!({"tag": SND, "tolerance": 2})), code::INVALID_PARAMS);
}

const BIPED: &str = r"bipd:invented\stickman";

fn open_stickman(t: &Temp) -> (crate::App, Api) {
    let (mut app, ..) =
        tag_tests::app_with_registry(&t.0, crate::api::anim::tests::anim_map(true), tag_tests::registry());
    app.audition.headless = true;
    (app, Api::new())
}

/// The invented sound's map has no bipeds: no actor, none to pick, and a
/// face with none is refused by name.
#[test]
fn a_map_without_bipeds_has_no_actor() {
    let t = Temp::new("no-actor");
    let (mut app, mut api) = open(&t);
    let r = call(&mut api, &mut app, m::LIPSYNC_READ, json!({"tag": SND}));
    assert_eq!(r["actor"], Value::Null);
    assert_eq!(r["actors"], json!([]));
    let e = api
        .call(&mut app, m::LIPSYNC_FACE, json!({"tag": SND, "tick": 10, "cpu": true}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("no actor"), "{}", e.message);
    let e = api
        .call(&mut app, m::LIPSYNC_FACE, json!({"tag": SND, "permutation": 1, "cpu": true}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("no mouth track"), "{}", e.message);
    // Tag and weight are one or the other.
    let e = api
        .call(&mut app, m::LIPSYNC_FACE, json!({"tag": SND, "weight": 0.5}))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}

/// The stickman is listed and can be chosen for a sound; a tag that is not
/// a biped is refused.
#[test]
fn a_biped_is_an_actor_and_can_be_chosen() {
    let t = Temp::new("choose");
    let (mut app, _api) = open_stickman(&t);
    let actors = app.lipsync_actors();
    assert_eq!(actors.len(), 1, "{actors:?}");
    let biped = actors[0].tag;
    let sound = map::TagId(0x1234_5678);
    assert_eq!(app.lipsync_actor(sound), None);
    app.lipsync_choose_actor(sound, Some(biped)).unwrap();
    assert_eq!(
        app.lipsync_actor(sound),
        Some((biped, crate::app::lipsync_face::ActorSource::Chosen))
    );
    let graph = app.face_graph(biped).unwrap();
    assert!(app.lipsync_choose_actor(sound, Some(graph)).unwrap_err().contains("not a biped"));
    app.lipsync_choose_actor(sound, None).unwrap();
    assert_eq!(app.lipsync_actor(sound), None);
}

/// `lipsync.face` draws the actor to a PNG at the asked size from twice
/// as many pixels. The stickman has no `talk` and no jaw: the face is
/// drawn unmoved and says so; an overlay named in its place drives it.
#[test]
fn the_face_is_drawn_to_a_png() {
    let t = Temp::new("face");
    let (mut app, mut api) = open_stickman(&t);
    let out = t.0.join("still.png");
    let r = call(
        &mut api,
        &mut app,
        m::LIPSYNC_FACE,
        json!({"weight": 0.5, "actor": BIPED, "cpu": true, "size": [48, 40], "out": out}),
    );
    assert_eq!((r["width"].clone(), r["height"].clone()), (json!(48), json!(40)));
    assert_eq!(r["drawn"], json!([96, 80]));
    assert_eq!(r["renderer"], "cpu");
    assert_eq!(r["base"], Value::Null);
    assert_eq!(r["drive"]["kind"], "none");
    assert_eq!(r["drive"]["schematic"], false);
    assert_eq!(r["actor"]["source"], "given");
    assert!(r["covered"].as_u64().unwrap() > 0, "{r}");
    assert!(out.exists());
    let r = call(
        &mut api,
        &mut app,
        m::LIPSYNC_FACE,
        json!({"weight": 1, "actor": BIPED, "overlay": "combat:arm_over", "cpu": true, "size": [48, 40], "out": t.0.join("arm.png")}),
    );
    assert_eq!(r["drive"]["kind"], "overlay");
    assert_eq!(r["drive"]["what"], "combat:arm_over");
    assert_eq!(r["weight"], 1.0);
    // A weight out of range and a bad zoom are refused.
    for params in [
        json!({"weight": 2, "actor": BIPED}),
        json!({"weight": 0.5, "actor": BIPED, "zoom": 0}),
    ] {
        let e = api.call(&mut app, m::LIPSYNC_FACE, params.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{params}");
    }
}

/// Exercise the persistent GPU surface used during playback, including
/// invalidation when the same graph switches back to the full model.
#[test]
fn portrait_reuses_the_gpu_surface_across_ticks_only_for_its_actor() {
    use crate::app::lipsync_face::{BACKGROUND, FaceRenderer, FaceView};
    let t = Temp::new("portrait-gpu");
    let (mut app, _) = open_stickman(&t);
    let actor = app.lipsync_actors()[0].tag;
    let first = app.face_pose_with(actor, 0.0, None, true).unwrap();
    let model = first.pose.model.unwrap();
    let second = app.face_pose_with(actor, 1.0, None, true).unwrap().pose.model.unwrap();
    assert!(std::sync::Arc::ptr_eq(&model.piece, &second.piece));
    let graph = app.face_graph(actor).unwrap();
    app.anim_info(graph).unwrap();
    let fresh = app.face_pose_with(actor, 0.0, None, true).unwrap().pose.model.unwrap();
    assert!(!std::sync::Arc::ptr_eq(&model.piece, &fresh.piece));

    let Ok(gpu) = super::Gpu::new() else { return };
    let size = [128, 128];
    let mut r = FaceRenderer::new(&gpu.device, &gpu.queue, &model, size);
    assert!(r.matches(&second, size));
    assert!(!r.matches(&second, [256; 2]));
    assert!(!r.matches(&fresh, size));
    let mut last = Vec::new();
    for m in [&model, &second] {
        r.render(&gpu.device, &gpu.queue, m, &FaceView::default());
        last = crate::headless::read_texture(&gpu.device, &gpu.queue, r.texture()).unwrap();
        assert!(scenario_edit::native_view::preview::covered(&last, BACKGROUND) > 0);
    }
    // Not lit is the same face without its shading.
    r.set_lit(false);
    r.render(&gpu.device, &gpu.queue, &second, &FaceView::default());
    let plain = crate::headless::read_texture(&gpu.device, &gpu.queue, r.texture()).unwrap();
    assert!(plain != last && scenario_edit::native_view::preview::covered(&plain, BACKGROUND) > 0);
}

/// `anim.mouth.*` on a sound of the map: it keeps the jaw alone.
#[test]
fn mouth_shapes_are_written_as_the_jaw() {
    let t = Temp::new("shapes");
    let (mut app, mut api) = open(&t);
    let r = call(&mut api, &mut app, m::ANIM_MOUTH_KEYS, json!({"tag": SND}));
    assert_eq!((&r["ticks"], &r["keeps"]), (&json!(TICKS), &json!("jaw")));
    assert_eq!(r["mouth"]["open"]["keys"].as_array().unwrap().len(), 2);
    // Round opens the jaw by 0.4: 102 of 255 all the way.
    let r = call(&mut api, &mut app, m::ANIM_MOUTH_KEYS, json!({"tag": SND, "mouth": {"round": 1}}));
    assert_eq!(r["changed"], true);
    for key in r["mouth"]["open"]["keys"].as_array().unwrap() {
        assert!((key["value"].as_f64().unwrap() - 0.4).abs() < 1e-9, "{key}");
    }
    // One step of the sound.
    assert!(app.sound_mouth_undo().is_some());
    let r = call(&mut api, &mut app, m::LIPSYNC_READ, json!({"tag": SND}));
    assert_eq!(r["keys"].as_array().unwrap().len(), 2);

    let r = call(&mut api, &mut app, m::ANIM_MOUTH_AUTO, json!({"tag": SND}));
    assert_eq!(r["ticks"], TICKS);
    let classes = r["classes"].as_object().unwrap().values();
    assert_eq!(classes.map(|n| n.as_u64().unwrap()).sum::<u64>(), TICKS as u64);

    let refused = [
        (json!({"tag": SND, "permutation": 1, "mouth": {}}), code::REFUSED),
        (json!({"tag": SND, "mouth": null}), code::REFUSED),
        (json!({"tag": SND, "mouth": {"opne": 1}}), code::INVALID_PARAMS),
        (json!({"tag": SND, "file": "a.wav"}), code::INVALID_PARAMS),
        (json!({}), code::INVALID_PARAMS),
    ];
    for (params, want) in refused {
        let e = api.call(&mut app, m::ANIM_MOUTH_KEYS, params).unwrap_err();
        assert_eq!(e.code, want, "{}", e.message);
    }
}
