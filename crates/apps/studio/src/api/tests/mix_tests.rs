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
    assert_eq!((&v["in_level"], &v["takes"], &v["reach"]), (&json!(false), &json!(0), &json!([2.0, 30.0])));
    let v = call(api, app, m::MIX_TARGET, json!({"class": "ambient_machinery"}));
    assert_eq!((&v["target"]["class"], &v["target"]["distance"]), (&json!("ambient_machinery"), &json!([2.0, 30.0])));
    let v = call(api, app, m::MIX_PLAY, json!({"from": 0, "to": 1000, "away": 16}));
    let heard = v["heard_db"].as_f64().unwrap();
    assert!((heard - 20.0 * (2.0f64 / 16.0 * 0.5).log10()).abs() < 1e-6, "{heard}");
    call(api, app, m::MIX_STOP, json!({}));
    let v = call(api, app, m::MIX_TARGET, json!({"distance": null}));
    assert!(v["target"].get("distance").is_none(), "{v}");
    let v = call(api, app, m::MIX_SAVE, json!({"package": "mine"}));
    assert_eq!((&v["tag"], &v["clipped"]), (&json!("halo2\\user\\mine-00000001\\sounds\\hum"), &json!(0)));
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

/// The map of `lsnd.*`'s tests: one looping sound, whose start and loop are
/// the same sound of 38,400 frames and which has no end.
fn looping(t: &Temp) -> (Api, App) {
    let map = t.path("music.map");
    std::fs::write(&map, crate::api::lsnd::tests::music_map()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    app.audition.headless = true;
    import_tests::package(&t.path("data/packages/mine"), "mine");
    let mut api = Api::new();
    call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    (api, app)
}

#[test]
fn a_looping_sound_opens_as_one_with_its_loop_marked_and_its_join_measured() {
    let t = Temp::new("mix-api-loop");
    let (mut api, mut app) = looping(&t);
    let (api, app) = (&mut api, &mut app);
    let tag = crate::api::lsnd::tests::LSND;
    let v = call(api, app, m::MIX_OPEN, json!({"tag": tag, "wait": true}));
    assert_eq!((&v["rate"], &v["frames"]), (&json!(22_050), &json!(76_800)));
    let id = v["mix"].clone();
    assert_eq!(clips(api, app), [(0, 38_400), (38_400, 38_400)]);
    let project = call(api, app, m::MIX_READ, json!({}))["project"].clone();
    assert_eq!(project["loop"], json!({"from": 38_400, "to": 76_800}));
    assert_eq!(project["target"]["looping"], json!({"track": 0, "alternate": false}));
    let v = call(api, app, m::MIX_MEASURE, json!({"join": true, "wait": true}));
    let join = &v["join"];
    assert_eq!((&join["start_ms"], &join["loop_ms"], &join["end_ms"]), (&json!(1741), &json!(1741), &json!(0)), "{join}");
    // Asked for again, it is the one that is open.
    assert_eq!(call(api, app, m::MIX_OPEN, json!({"tag": tag}))["mix"], id);
    let v = call(api, app, m::MIX_PLAY, json!({"join": true}));
    assert_eq!(v["playing"], true);
    call(api, app, m::MIX_STOP, json!({}));
    let v = call(api, app, m::MIX_MARK, json!({"op": "blend", "ms": 50}));
    assert_eq!((&v["blend_ms"], &v["loop"]["to"]), (&json!(50.0), &json!(76_800)));
    for (method, params, want) in [
        (m::MIX_OPEN, json!({"tag": tag, "track": 3}), code::FAILED),
        (m::MIX_OPEN, json!({"tag": tag, "alternate": true}), code::FAILED),
        (m::MIX_PLAY, json!({"join": true, "from": 5}), code::INVALID_PARAMS),
        (m::MIX_MARK, json!({"op": "blend", "ms": -1}), code::REFUSED),
    ] {
        assert_eq!(code_of(api.call(app, method, params.clone())), want, "{method} {params}");
    }
}

#[test]
fn a_looping_sound_is_saved_a_part_over_each_of_its_sounds() {
    let t = Temp::new("mix-api-loop-save");
    let (mut api, mut app) = looping(&t);
    let (api, app) = (&mut api, &mut app);
    let tag = crate::api::lsnd::tests::LSND;
    call(api, app, m::MIX_OPEN, json!({"tag": tag, "wait": true}));
    // Its start and its loop are one sound, which can't become two.
    call(api, app, m::MIX_MARK, json!({"op": "blend", "ms": 50}));
    let e = api.call(app, m::MIX_SAVE, json!({"package": "mine"})).unwrap_err();
    assert!(e.message.contains("one would be written over the other"), "{e}");
    assert!(!t.path("data/packages/mine/sources").exists(), "nothing is written by a save that is refused");
    // With no start of its own, what is before the loop is a new sound.
    call(api, app, m::LSND_SET, json!({"tag": tag, "track": 0, "field": "in", "value": null}));
    call(api, app, m::MIX_SAVE, json!({"package": "mine"}));
    let start = r"snd!:halo2\user\mine-00000001\sounds\music\test_loop_start";
    let told = |app: &App| app.patches_read("mine").unwrap().iter().flat_map(|p| p.set.clone()).any(|l| l.path == "tracks[0].sound_in" && l.value == start);
    assert!(told(app));
    call(api, app, m::MIX_RANGE, json!({"op": "delete", "from": 0, "to": 38_400}));
    // The mark went with the sound it is on.
    assert_eq!(call(api, app, m::MIX_READ, json!({}))["project"]["loop"], json!({"from": 0, "to": 38_400}));
    let v = call(api, app, m::MIX_SAVE, json!({"package": "mine"}));
    let file = v["file"].as_str().unwrap();
    assert!(file.ends_with("sources/music/sound/music/test_loop/track0-0.mix.yaml"), "{file}");
    assert!(std::path::Path::new(file).is_file());
    assert_eq!(call(api, app, m::MIX_READ, json!({}))["unsaved"], false);
    assert!(!told(app), "the start that was only the package's goes with what was in it");

    // A sound heard now and then, saved, opened again and taken out.
    let v = call(api, app, m::MIX_TARGET, json!({"looping": {"detail": 0}, "every": [1, 3], "when": "usual"}));
    assert_eq!((&v["takes"], &v["every"], &v["when"]), (&json!(0), &json!([1.0, 3.0]), &json!("usual")), "{v}");
    let id = v["mix"].clone();
    call(api, app, m::MIX_SAVE, json!({"package": "mine"}));
    let v = call(api, app, m::MIX_OPEN, json!({"tag": tag, "detail": 0}));
    assert_eq!(v["mix"], id);
    let e = api.call(app, m::MIX_TARGET, json!({"looping": {"track": 0}})).unwrap_err();
    assert!(e.message.contains("every and when are of a looping sound's detail"), "{e}");
    let v = call(api, app, m::MIX_TARGET, json!({"remove": true}));
    assert_eq!((&v["target"], &v["changed"]), (&Value::Null, &json!(true)));
}

#[test]
fn an_added_take_is_taken_out_by_a_call() {
    let t = Temp::new("mix-api-take-out");
    let (mut api, mut app) = open(&t);
    let (api, app) = (&mut api, &mut app);
    call(api, app, m::MIX_TARGET, json!({"tag": r"sounds\knock"}));
    call(api, app, m::MIX_SAVE, json!({"package": "mine"}));
    let why = api.call(app, m::MIX_TARGET, json!({"remove_take": true})).unwrap_err();
    assert!(why.message.contains("take 1 is the sound's own"), "{why}");
    call(api, app, m::MIX_TARGET, json!({"permutation": 1}));
    call(api, app, m::MIX_SAVE, json!({"package": "mine"}));
    let both = api.call(app, m::MIX_TARGET, json!({"remove_take": true, "remove": true})).unwrap_err();
    assert_eq!(both.code, code::INVALID_PARAMS);
    let v = call(api, app, m::MIX_TARGET, json!({"remove_take": true}));
    assert_eq!((&v["target"], &v["changed"]), (&Value::Null, &json!(true)));
    let v = call(api, app, m::MIX_UNDO, json!({}));
    assert_eq!((&v["undone"], &v["stopped"]), (&json!(["Take out take 2"]), &Value::Null));
    assert_eq!(call(api, app, m::MIX_READ, json!({}))["project"]["target"]["permutation"], 1);
    let v = call(api, app, m::MIX_UNDO, json!({"op": "redo"}));
    assert_eq!(v["undone"], json!(["Take out take 2"]));
    let v = call(api, app, m::MIX_TARGET, json!({"tag": r"sounds\knock"}));
    assert_eq!((&v["takes"], &v["own"], &v["removable"]), (&json!(1), &json!(1), &json!(false)), "{v}");
}

#[test]
fn a_path_with_its_kind_says_whether_it_is_a_looping_sound() {
    let t = Temp::new("mix-api-loop-target");
    let (mut api, mut app) = open(&t);
    let (api, app) = (&mut api, &mut app);
    let v = call(api, app, m::MIX_TARGET, json!({"tag": "lsnd:sounds\\hum"}));
    assert_eq!(v["target"]["looping"], json!({"track": 0, "alternate": false}));
    let v = call(api, app, m::MIX_TARGET, json!({"looping": {"track": 1}}));
    assert_eq!((&v["target"]["tag"], &v["target"]["looping"]["track"]), (&json!("sounds\\hum"), &json!(1)));
    let v = call(api, app, m::MIX_TARGET, json!({"tag": "snd!:sounds\\hum"}));
    assert!(v["target"].get("looping").is_none(), "{v}");
}

#[test]
fn a_call_records_only_while_a_person_has_the_microphone_on() {
    let t = Temp::new("mix-api-record");
    let (mut api, mut app) = open(&t);
    let (api, app) = (&mut api, &mut app);
    for op in ["input", "start", "punch", "stop"] {
        let e = api.call(app, m::MIX_RECORD, json!({"op": op})).unwrap_err();
        assert_eq!(e.code, code::REFUSED);
        assert!(e.message.contains("Only a person can turn it on, by pressing Record"), "{e}");
    }
    let v = call(api, app, m::MIX_RECORD, json!({}));
    assert_eq!((&v["on"], &v["recording"], &v["level_db"]), (&json!(false), &json!(false), &Value::Null));
    let id = app.front_mix().unwrap();
    let heard = crate::app::mixes::record_tests::on(app, id);
    assert_eq!(call(api, app, m::MIX_READ, json!({}))["microphone"], true);
    assert_eq!(code_of(api.call(app, m::MIX_RECORD, json!({"op": "stop"}))), code::REFUSED, "no take has begun");
    assert_eq!(code_of(api.call(app, m::MIX_RECORD, json!({"op": "start", "track": 99}))), code::REFUSED);
    let v = call(api, app, m::MIX_RECORD, json!({"op": "start", "at": 5000}));
    assert_eq!((&v["on"], &v["recording"]), (&json!(true), &json!(true)));
    heard.lock().unwrap().extend([0.5; 4410]);
    let v = call(api, app, m::MIX_RECORD, json!({"op": "stop"}));
    assert!((v["peak_db"].as_f64().unwrap() + 6.02).abs() < 0.01, "{v}");
    // The sound is at half the microphone's rate.
    let clip = call(api, app, m::MIX_READ, json!({}))["project"]["tracks"][0]["clips"][1].clone();
    assert_eq!((&clip["id"], &clip["at"], &clip["len"], &clip["take"]), (&v["clip"], &json!(5000), &json!(2205), &json!(true)));
    app.mix_deafen();
    assert_eq!(code_of(api.call(app, m::MIX_RECORD, json!({"op": "start"}))), code::REFUSED);
}

#[test]
fn generation_presets_automation_and_comparison_share_the_open_mix() {
    let t = Temp::new("mix-rich-effects");
    let (mut api, mut app) = open(&t);
    let at = call(&mut api, &mut app, m::MIX_GENERATE, json!({
        "name": "Sweep", "at": 600, "frames": 800,
        "signal": {"kind":"sweep", "start_hz":200, "end_hz":2000}
    }));
    assert!(at["clip"].as_u64().is_some());
    let wet = call(&mut api, &mut app, m::MIX_EFFECT, json!({
        "on": {"finished":true}, "op":"add", "effect": {"kind":"automation", "points":[
            {"at":0, "effect":{"kind":"gain","db":-6}},
            {"at":1000, "effect":{"kind":"gain","db":-12}}
        ]}
    }));
    assert_eq!(wet["effects"][0]["effect"]["kind"], "automation");
    call(&mut api, &mut app, m::MIX_EFFECT, json!({
        "on": {"finished":true}, "op":"preset_save", "name":"Ducking"
    }));
    let presets = call(&mut api, &mut app, m::MIX_EFFECT, json!({"op":"presets"}));
    assert_eq!(presets["presets"][0]["name"], "Ducking");
    let compare = call(&mut api, &mut app, m::MIX_COMPARE, json!({
        "on": {"finished":true}, "from":600, "to":1400
    }));
    assert_eq!(compare["matched"], true);
    assert!(compare["before"]["lufs"].as_f64().unwrap() > compare["after"]["lufs"].as_f64().unwrap());
    call(&mut api, &mut app, m::MIX_UNDO, json!({"steps":3}));
    let project = call(&mut api, &mut app, m::MIX_READ, json!({}));
    assert_eq!(project["project"]["tracks"].as_array().unwrap().len(), 1);
    assert!(project["project"]["presets"].is_null());
}
