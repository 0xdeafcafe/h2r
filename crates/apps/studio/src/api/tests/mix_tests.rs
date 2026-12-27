//! `mix.*` over an invented tone: a sound opened, cut, mixed, measured and
//! saved, and what is refused.

use super::*;

fn open(t: &Temp) -> (Api, App) {
    let mut app = app(t);
    let mut api = Api::new();
    import_tests::package(&t.path("data/packages/mine"), "mine");
    std::fs::write(t.path("tone.wav"), import_tests::tone(1, 22_050, 2205)).unwrap();
    app.audition.headless = true;
    let v = call(&mut api, &mut app, m::MIX_OPEN, json!({"file": t.path("tone.wav").display().to_string(), "wait": true}));
    assert_eq!((&v["rate"], &v["frames"], &v["reading"]), (&json!(22_050), &json!(2205), &json!(0)));
    (api, app)
}

/// Each clip of the first track, as its start and its length.
fn clips(api: &mut Api, app: &mut App) -> Vec<(u64, u64)> {
    let v = call(api, app, m::MIX_READ, json!({}));
    let clips = v["project"]["tracks"][0]["clips"].as_array().cloned().unwrap_or_default();
    clips.iter().map(|c| (c["at"].as_u64().unwrap(), c["len"].as_u64().unwrap())).collect()
}

#[test]
fn a_sound_is_cut_pasted_and_undone_by_calls() {
    let t = Temp::new("mix-api");
    let (mut api, mut app) = open(&t);
    let (api, app) = (&mut api, &mut app);
    let v = call(api, app, m::MIX_RANGE, json!({"op": "cut", "from": 500, "to": 1000}));
    assert_eq!(v["changed"], true);
    assert_eq!(clips(api, app), [(0, 500), (500, 1205)]);
    let v = call(api, app, m::MIX_RANGE, json!({"op": "paste", "at": 1705}));
    assert_eq!(v["clips"].as_array().unwrap().len(), 1);
    assert_eq!(clips(api, app), [(0, 500), (500, 1205), (1705, 500)]);
    let v = call(api, app, m::MIX_READ, json!({}));
    assert_eq!((&v["frames"], &v["undo"], &v["unsaved"]), (&json!(2205), &json!(["Cut", "Paste"]), &json!(true)));
    let v = call(api, app, m::MIX_UNDO, json!({"steps": 5}));
    assert_eq!(v["undone"], json!(["Paste", "Cut"]));
    assert_eq!(clips(api, app), [(0, 2205)]);
    call(api, app, m::MIX_UNDO, json!({"op": "redo"}));
    assert_eq!(clips(api, app).len(), 2);
    assert_eq!(code_of(api.call(app, m::MIX_UNDO, json!({"steps": 0}))), code::INVALID_PARAMS);
}

#[test]
fn what_is_picked_is_what_a_change_is_on() {
    let t = Temp::new("mix-api-pick");
    let (mut api, mut app) = open(&t);
    let (api, app) = (&mut api, &mut app);
    let v = call(api, app, m::MIX_PICK, json!({"from": 500, "to": 1000, "head": 700}));
    assert_eq!((&v["stretch"]["from"], &v["head"]), (&json!(500), &json!(700)));
    let v = call(api, app, m::MIX_CHANGE, json!({"op": "volume", "amount": -6}));
    let quiet = v["clips"][0].as_u64().unwrap();
    let v = call(api, app, m::MIX_PICK, json!({"clips": [quiet]}));
    assert_eq!((&v["stretch"], &v["clips"]), (&Value::Null, &json!([quiet])));
    call(api, app, m::MIX_CLIP, json!({"op": "set", "clips": [quiet], "pan": 0.5, "fade_in": {"len": 100, "shape": "smooth"}}));
    let v = call(api, app, m::MIX_READ, json!({}));
    let clip = &v["project"]["tracks"][0]["clips"][1];
    assert_eq!((&clip["gain_db"], &clip["pan"], &clip["fade_in"]["len"]), (&json!(-6.0), &json!(0.5), &json!(100)));
    let v = call(api, app, m::MIX_PICK, json!({}));
    assert_eq!((&v["clips"], &v["head"]), (&json!([]), &json!(700)));
}

#[test]
fn a_loud_mix_is_measured_and_brought_down_with_an_effect() {
    let t = Temp::new("mix-api-loud");
    let (mut api, mut app) = open(&t);
    let (api, app) = (&mut api, &mut app);
    let quiet = call(api, app, m::MIX_MEASURE, json!({"wait": true}));
    assert_eq!((&quiet["over"], &quiet["peaks"]), (&json!(0), &Value::Null));
    call(api, app, m::MIX_CHANGE, json!({"op": "finished_volume", "amount": 60}));
    assert_eq!(code_of(api.call(app, m::MIX_MEASURE, json!({}))), code::NOT_YET);
    let loud = call(api, app, m::MIX_MEASURE, json!({"wait": true}));
    assert!(loud["over"].as_u64().unwrap() > 0 && loud["peak_db"].as_f64().unwrap() > 0.0, "{loud}");
    call(api, app, m::MIX_CHANGE, json!({"op": "finished_volume", "amount": 0}));
    let v = call(api, app, m::MIX_EFFECT, json!({"on": {"finished": true}, "op": "add", "effect": {"kind": "normalise_peak", "dbfs": -3}}));
    assert_eq!(v["effects"][0]["on"], true);
    let v = call(api, app, m::MIX_MEASURE, json!({"wait": true}));
    assert!((v["peak_db"].as_f64().unwrap() + 3.0).abs() < 0.1, "{v}");
    let v = call(api, app, m::MIX_EFFECT, json!({"on": {"finished": true}, "op": "set", "index": 0, "enabled": false}));
    assert_eq!(v["effects"][0]["on"], false);
    let clip = call(api, app, m::MIX_READ, json!({}))["project"]["tracks"][0]["clips"][0]["id"].clone();
    let v = call(api, app, m::MIX_MEASURE, json!({"clip": clip, "bins": 8, "wait": true}));
    assert_eq!(v["peaks"].as_array().unwrap().len(), 8);
}

#[test]
fn a_volume_line_is_drawn_by_calls_and_heard() {
    let t = Temp::new("mix-api-line");
    let (mut api, mut app) = open(&t);
    let (api, app) = (&mut api, &mut app);
    let clip = call(api, app, m::MIX_READ, json!({}))["project"]["tracks"][0]["clips"][0]["id"].clone();
    let line = |api: &mut Api, app: &mut App, op: Value| {
        let mut p = json!({"on": {"clip": clip}});
        p.as_object_mut().unwrap().extend(op.as_object().unwrap().clone());
        api.call(app, m::MIX_LINE, p)
    };
    line(api, app, json!({"op": "add", "at": 1000, "db": 0})).unwrap();
    let v = line(api, app, json!({"op": "add", "at": 2000, "db": -96})).unwrap();
    assert_eq!(v["points"], json!([{"at": 1000, "db": 0.0}, {"at": 2000, "db": -96.0}]));
    let v = call(api, app, m::MIX_MEASURE, json!({"clip": clip, "from": 2010, "to": 2200, "bins": 1, "wait": true}));
    assert_eq!(v["peaks"], json!([[0.0, 0.0]]), "silent after the last point");
    // No point passes another, and one with no level goes on the line.
    let v = line(api, app, json!({"op": "move", "index": 0, "at": 2100})).unwrap();
    assert_eq!(v["points"][0], json!({"at": 1999, "db": 0.0}));
    let v = line(api, app, json!({"op": "add", "at": 500})).unwrap();
    assert_eq!(v["points"][0], json!({"at": 500, "db": 0.0}));
    let v = line(api, app, json!({"op": "remove", "index": 1})).unwrap();
    assert_eq!(v["points"].as_array().unwrap().len(), 2);
    for (op, why) in [
        (json!({"op": "add"}), code::INVALID_PARAMS),
        (json!({"op": "add", "at": 9999}), code::REFUSED),
        (json!({"op": "move", "index": 0}), code::INVALID_PARAMS),
        (json!({"op": "remove", "index": 7}), code::REFUSED),
    ] {
        assert_eq!(code_of(line(api, app, op.clone())), why, "{op}");
    }
    assert_eq!(line(api, app, json!({"op": "clear"})).unwrap()["points"], json!([]));
}

#[test]
fn how_a_sound_is_drawn_is_set_by_a_call_and_is_no_change() {
    let t = Temp::new("mix-api-look");
    let (mut api, mut app) = open(&t);
    let (api, app) = (&mut api, &mut app);
    let v = call(api, app, m::MIX_LOOK, json!({}));
    assert_eq!((&v["lines"], &v["spectrograms"], &v["scale"]), (&json!("none"), &json!([]), &json!("mel")));
    let track = call(api, app, m::MIX_READ, json!({}))["project"]["tracks"][0]["id"].clone();
    let v = call(api, app, m::MIX_LOOK, json!({"spectrograms": [track], "scale": "even"}));
    assert_eq!((&v["lines"], &v["spectrograms"], &v["scale"]), (&json!("none"), &json!([track]), &json!("even")));
    assert_eq!(code_of(api.call(app, m::MIX_LOOK, json!({"scale": "bark"}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(app, m::MIX_LOOK, json!({"spectrograms": [99]}))), code::REFUSED);
    assert_eq!(call(api, app, m::MIX_READ, json!({}))["unsaved"], false);
}

#[test]
fn a_target_is_set_a_part_at_a_time_and_the_sound_is_saved_there() {
    let t = Temp::new("mix-api-save");
    let (mut api, mut app) = open(&t);
    let (api, app) = (&mut api, &mut app);
    assert_eq!(code_of(api.call(app, m::MIX_TARGET, json!({"class": "ui"}))), code::INVALID_PARAMS, "it goes into none yet");
    let v = call(api, app, m::MIX_TARGET, json!({"tag": "snd!:sounds\\hum", "distance": [2, 30]}));
    assert_eq!((&v["in_level"], &v["reach"]), (&json!(false), &json!([2.0, 30.0])));
    let v = call(api, app, m::MIX_TARGET, json!({"class": "ambient_machinery"}));
    assert_eq!((&v["target"]["class"], &v["target"]["distance"]), (&json!("ambient_machinery"), &json!([2.0, 30.0])));
    let v = call(api, app, m::MIX_PLAY, json!({"from": 0, "to": 1000, "away": 16}));
    let heard = v["heard_db"].as_f64().unwrap();
    assert!((heard - 20.0 * (2.0f64 / 16.0 * 0.5).log10()).abs() < 1e-6, "{heard}");
    call(api, app, m::MIX_STOP, json!({}));
    let v = call(api, app, m::MIX_TARGET, json!({"distance": null}));
    assert!(v["target"].get("distance").is_none(), "{v}");
    let v = call(api, app, m::MIX_SAVE, json!({"package": "mine"}));
    assert_eq!((&v["tag"], &v["clipped"]), (&json!("sounds\\hum"), &json!(0)));
    assert!(std::path::Path::new(v["file"].as_str().unwrap()).is_file());
    assert_eq!(call(api, app, m::MIX_READ, json!({}))["unsaved"], false);
}

#[test]
fn a_wrong_call_and_one_that_is_late_change_nothing() {
    let t = Temp::new("mix-api-refused");
    let mut none = app(&t);
    assert_eq!(code_of(Api::new().call(&mut none, m::MIX_READ, json!({}))), code::NO_DOCUMENT);
    let (mut api, mut app) = open(&t);
    let (api, app) = (&mut api, &mut app);
    let was = call(api, app, m::MIX_READ, json!({}))["revision"].as_u64().unwrap();
    for (method, params, want) in [
        (m::MIX_READ, json!({"mix": 99}), code::NO_DOCUMENT),
        (m::MIX_RANGE, json!({"op": "cut", "from": 5}), code::INVALID_PARAMS),
        (m::MIX_RANGE, json!({"op": "cut", "from": 5, "to": 5}), code::INVALID_PARAMS),
        (m::MIX_RANGE, json!({"op": "paste"}), code::REFUSED),
        (m::MIX_RANGE, json!({"op": "delete", "from": 0, "to": 9, "tracks": [99]}), code::REFUSED),
        (m::MIX_CHANGE, json!({"op": "pitch"}), code::INVALID_PARAMS),
        (m::MIX_CHANGE, json!({"op": "pitch", "amount": 99}), code::REFUSED),
        (m::MIX_CLIP, json!({"op": "split", "at": 0}), code::REFUSED),
        (m::MIX_EFFECT, json!({"on": {}, "op": "remove", "index": 0}), code::INVALID_PARAMS),
        (m::MIX_EFFECT, json!({"on": {"finished": true}, "op": "add", "effect": {"kind": "echos"}}), code::INVALID_PARAMS),
        (m::MIX_MARK, json!({"op": "loop", "from": 9, "to": 3}), code::INVALID_PARAMS),
        (m::MIX_TRACK, json!({"op": "add", "revision": was + 1}), code::REFUSED),
    ] {
        assert_eq!(code_of(api.call(app, method, params.clone())), want, "{method} {params}");
    }
    assert_eq!(call(api, app, m::MIX_READ, json!({}))["revision"], was);
    call(api, app, m::MIX_TRACK, json!({"op": "add", "revision": was}));
}
