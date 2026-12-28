//! `lips.*` over the invented voiced sound (a 52-tick curve on its first
//! take, none on its second). No game data.
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::Api;
use crate::api::sound::tests::{line_map, mouth_and_speaker_map, mouth_map, two_spoken_map};
use crate::app::shell_tests::Temp;
use crate::app::tag_tests;

const SND: &str = r"snd!:objects\test\blaster";

fn open(t: &Temp) -> (App, Api) {
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, mouth_map(), tag_tests::registry());
    app.audition.headless = true;
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

fn code_of(api: &mut Api, app: &mut App, method: &str, params: Value) -> i64 {
    match api.call(app, method, params.clone()) {
        Ok(v) => panic!("{method} {params} went through: {v}"),
        Err(e) => e.code,
    }
}

#[test]
fn opening_the_lips_view_keeps_it_in_front_when_the_line_is_edited() {
    let t = Temp::new("lips-api-front");
    let (mut app, mut api) = open(&t);
    let opened = call(&mut api, &mut app, m::TAG_OPEN, json!({"tag": SND, "tab": "wave", "view": "lips"}));
    assert_eq!(opened["view"], "lips");
    call(&mut api, &mut app, m::LIPS_VIEW, json!({"tag": SND, "at": 0.5}));
    call(&mut api, &mut app, m::LIPS_DO, json!({"tag": SND, "do": "open", "at": 15, "open": 0.55}));
    app.sync_bench();
    assert_eq!(app.front_doc().map(|doc| app.doc_id(doc)).as_deref(), Some(SND));
    assert!(app.lips_in_front());
}

#[test]
fn a_line_is_worked_on_by_calls_alone() {
    let t = Temp::new("lips-api");
    let (mut app, mut api) = open(&t);
    let v = call(&mut api, &mut app, m::LIPS_VIEW, json!({"tag": SND, "at": 0.5}));
    assert_eq!((v["takes"].clone(), v["ticks"].clone(), v["by"].clone()), (json!([[0, 0]]), json!(52), json!("sound")));
    assert_eq!((v["at"].clone(), v["why"].clone(), v["edited"].clone()), (json!(0.5), Value::Null, json!(false)));
    let did = call(&mut api, &mut app, m::LIPS_DO, json!({"do": "words", "text": "Open up"}));
    assert_eq!((did["words"].clone(), did["by"].clone()), (json!(2), json!("sound")));
    let did = call(&mut api, &mut app, m::LIPS_DO, json!({"do": "from_words"}));
    assert_eq!((did["by"].clone(), did["edited"].clone()), (json!("words"), json!(true)));
    let v = call(&mut api, &mut app, m::LIPS_VIEW, json!({"word": 0, "piece": 1}));
    assert_eq!((v["words"][0]["text"].clone(), v["word"].clone(), v["piece"].clone()), (json!("Open"), json!(0), json!(1)));
    assert_eq!(v["words"][0]["pieces"][1]["shape"], "closed", "the p of Open");
    // A key it makes is one it can pick and take away.
    call(&mut api, &mut app, m::LIPS_DO, json!({"do": "keys", "keys": [{"tick": 0, "value": 0.0}, {"tick": 20, "value": 1.0}, {"tick": 40, "value": 0.0}]}));
    let v = call(&mut api, &mut app, m::LIPS_VIEW, json!({"keys": [20]}));
    assert_eq!((v["picked"].clone(), v["by"].clone()), (json!([20]), json!("hand")));
    let did = call(&mut api, &mut app, m::LIPS_DO, json!({"do": "unkey"}));
    assert_eq!(did["keys"], 2);
}

/// What is asked for that is not there is refused, and nothing is changed.
#[test]
fn a_call_that_cannot_be_done_says_why() {
    let t = Temp::new("lips-api-no");
    let (mut app, mut api) = open(&t);
    let invalid = code::INVALID_PARAMS;
    let refused = code::REFUSED;
    assert_eq!(code_of(&mut api, &mut app, m::LIPS_DO, json!({"do": "from_sound"})), invalid, "no line is shown yet");
    assert_eq!(code_of(&mut api, &mut app, m::LIPS_VIEW, json!({"tag": SND, "permutation": 1})), refused, "it has no mouth");
    call(&mut api, &mut app, m::LIPS_VIEW, json!({"tag": SND, "permutation": 0}));
    for params in [
        json!({"word": 0}),
        json!({"keys": [3]}),
        json!({"repeat": [1.0, 0.5]}),
        json!({"seen": {"roll": 4}}),
        json!({"seen": {"zoom": 0}}),
    ] {
        assert_eq!(code_of(&mut api, &mut app, m::LIPS_VIEW, params.clone()), invalid, "{params}");
    }
    assert_eq!(code_of(&mut api, &mut app, m::LIPS_DO, json!({"do": "sing"})), invalid);
    assert_eq!(code_of(&mut api, &mut app, m::LIPS_DO, json!({"do": "from_words"})), refused, "it has no words");
    assert_eq!(code_of(&mut api, &mut app, m::LIPS_DO, json!({"do": "finish", "gain": 9.0})), refused);
    let v = call(&mut api, &mut app, m::LIPS_VIEW, json!({}));
    assert_eq!((v["edited"].clone(), v["by"].clone()), (json!(false), json!("sound")));
}

#[test]
fn mouths_are_matched_to_their_sounds_by_a_call() {
    let t = Temp::new("lips-api-match");
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, two_spoken_map(), tag_tests::registry());
    app.audition.headless = true;
    let mut api = Api::new();
    let one = json!({"tag": SND, "do": "match_sound"});
    let did = call(&mut api, &mut app, m::LIPS_DO, one.clone());
    assert_eq!((did["did"].clone(), did["by"].clone()), (json!("Moved the mouth 0.37 s earlier"), json!("hand")));
    assert_eq!(code_of(&mut api, &mut app, m::LIPS_DO, one), code::REFUSED, "it already matches");
    let both = json!([SND, r"snd!:objects\test\second"]);
    let did = call(&mut api, &mut app, m::LIPS_DO, json!({"do": "match_sound", "lines": both}));
    assert_eq!((did["did"].clone(), did["lines"].clone()), (json!("Moved 1 mouth, 0.37 s earlier. 1 line already matched"), json!(2)));
    let wrong = json!({"do": "revert", "lines": both});
    assert_eq!(code_of(&mut api, &mut app, m::LIPS_DO, wrong), code::INVALID_PARAMS);
}

#[test]
fn a_line_that_came_without_a_mouth_is_given_one_by_calls() {
    let t = Temp::new("lips-api-give");
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, line_map(), tag_tests::registry());
    app.audition.headless = true;
    let mut api = Api::new();
    assert_eq!(code_of(&mut api, &mut app, m::LIPSYNC_READ, json!({"tag": SND})), code::REFUSED, "there is none yet");
    let v = call(&mut api, &mut app, m::LIPS_VIEW, json!({"tag": SND}));
    assert_eq!((v["by"].clone(), v["given"].clone(), v["edited"].clone()), (json!("missing"), json!(true), json!(false)));
    let did = call(&mut api, &mut app, m::LIPS_DO, json!({"do": "open", "at": 10, "open": 1.0}));
    assert_eq!((did["by"].clone(), did["edited"].clone()), (json!("hand"), json!(true)));
    let read = call(&mut api, &mut app, m::LIPSYNC_READ, json!({"tag": SND}));
    assert_eq!(read["ticks"], v["ticks"]);
}

#[test]
fn what_is_looked_at_is_set_and_read_back() {
    let t = Temp::new("lips-api-view");
    let (mut app, mut api) = open(&t);
    let v = call(
        &mut api,
        &mut app,
        m::LIPS_VIEW,
        json!({"tag": SND, "repeat": [0.25, 1.0], "loop": true, "seen": {"yaw": 90, "zoom": 2}, "show": {"words": false}}),
    );
    assert_eq!((v["repeat"].clone(), v["loop"].clone()), (json!([0.25, 1.0]), json!(true)));
    assert!((v["seen"]["yaw"].as_f64().unwrap() - 90.0).abs() < 1e-3, "{}", v["seen"]);
    assert_eq!((v["seen"]["zoom"].clone(), v["show"].clone()), (json!(2.0), json!({"words": false, "open": true})));
    let v = call(&mut api, &mut app, m::LIPS_VIEW, json!({"repeat": null, "loop": false}));
    assert_eq!((v["repeat"].clone(), v["show"]["words"].clone()), (Value::Null, json!(false)), "what is not given stays");
    // The invented sound is no line of anybody's.
    assert_eq!(call(&mut api, &mut app, m::LIPS_LINES, json!({}))["found"], 0);
}

#[test]
fn brows_and_blinks_are_keyed_by_a_call() {
    let t = Temp::new("lips-api-face");
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, mouth_and_speaker_map(), tag_tests::registry());
    app.audition.headless = true;
    let mut api = Api::new();
    call(&mut api, &mut app, m::TAG_OPEN, json!({"tag": SND, "tab": "wave", "view": "lips"}));
    call(&mut api, &mut app, m::LIPS_VIEW, json!({"tag": SND}));
    let brows = json!({"do": "face_key", "track": "brows", "at": 5, "value": 1.0});
    assert_eq!(code_of(&mut api, &mut app, m::LIPS_DO, brows.clone()), code::REFUSED, "nobody says the line");
    let named = |group: &[u8; 4]| app.shown_tags().tags().iter().find(|t| t.group.0 == *group).unwrap().id;
    let (sound, speaker) = (named(b"snd!"), named(b"bipd"));
    app.lips_speaker_stand_in(sound, speaker);
    call(&mut api, &mut app, m::LIPS_DO, brows);
    call(&mut api, &mut app, m::LIPS_DO, json!({"do": "face_key", "track": "blinks", "at": 9, "value": 1.0}));
    let v = call(&mut api, &mut app, m::LIPS_VIEW, json!({}));
    let tick = |v: &Value, track: &str| v["face"][track]["keys"][0]["tick"].clone();
    assert_eq!((tick(&v, "brows"), tick(&v, "blinks")), (json!(5), json!(9)));
    assert_eq!(v["face"]["picked"], json!([["blinks", 9]]));
    // An undone key is not left picked.
    let doc = app.doc_id(app.front_doc().unwrap());
    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": doc}));
    let v = call(&mut api, &mut app, m::LIPS_VIEW, json!({}));
    assert_eq!((tick(&v, "blinks"), v["face"]["picked"].clone()), (Value::Null, json!([])));
}
