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
