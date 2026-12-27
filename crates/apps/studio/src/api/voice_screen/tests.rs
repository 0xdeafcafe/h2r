//! The Voice screen's calls over invented maps and the fake sidecar: no
//! disc, no whisper.cpp, no network, no audio device, nothing outside the
//! temp directory.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::voice_clone::test_setup;
use crate::api::voice_newline::test_draft;
use crate::api::{Api, Reply};
use crate::app::voice_lines::Pick;
use crate::app::voices::Pane;
use crate::app::{Action, EditChoice};
use crate::voice::fake::FakeLauncher;

const FIRST: &str = r"sound\dialog\levels\test_level\mission\l01_0010_cor";
const SECOND: &str = r"sound\dialog\levels\test_level\mission\l01_0020_cor";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-voice-screen-{tag}-{}", std::process::id()));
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

fn test_app(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

fn fails(r: Reply) -> agent_proto::RpcError {
    match r {
        Ok(v) => panic!("expected an error, got {v}"),
        Err(e) => e,
    }
}

fn wait(api: &mut Api, app: &mut App, id: u64) {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let s = call(api, app, m::VOICE_DATASET_STATUS, json!({"job": id}));
        if s["job"]["state"] != "running" {
            assert_eq!(s["job"]["state"], "done", "{s}");
            return;
        }
        assert!(Instant::now() < until, "job {id} still running: {s}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The steps of `voice`, and the one named `id` of them.
fn step(api: &mut Api, app: &mut App, voice: &str, id: &str) -> Value {
    let s = call(api, app, m::VOICE_STATE, json!({"voice": voice}));
    s["setup"]["steps"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap_or_else(|| panic!("no step {id}: {s}")).clone()
}

fn action<'a>(step: &'a Value, id: &str) -> &'a Value {
    step["actions"].as_array().unwrap().iter().find(|a| a["id"] == id).unwrap_or_else(|| panic!("no {id} in {step}"))
}

fn lines(api: &mut Api, app: &mut App, params: Value) -> Vec<Value> {
    call(api, app, m::VOICE_LINES, params)["lines"].as_array().unwrap().clone()
}

#[test]
fn every_voice_says_how_many_lines_it_has_on_the_level() {
    let t = Temp::new("voices");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_setup(&mut app, true, false);
    let r = call(&mut api, &mut app, m::VOICE_STATE, json!({}));
    assert_eq!(r["level"], "test_a");
    let of = |id: &str| r["voices"].as_array().unwrap().iter().find(|v| v["id"] == id).unwrap_or_else(|| panic!("no {id}: {r}"));
    assert_eq!(of("cortana")["lines"], 7);
    assert_eq!(of("cortana")["made"], 0);
    assert_eq!(of("johnson")["lines"], 1);
    assert_eq!(of("johnson")["own"], false);
    let e = fails(api.call(&mut app, m::VOICE_STATE, json!({"voice": "nobody"})));
    assert_eq!(e.code, code::INVALID_PARAMS);
}

#[test]
fn the_steps_go_from_finding_the_lines_to_saying_one() {
    let t = Temp::new("steps");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_setup(&mut app, true, false);

    let find = step(&mut api, &mut app, "cortana", "find");
    assert_eq!(find["state"], "waiting", "{find}");
    assert_eq!(find["words"], "7 lines on this level.");
    let e = fails(api.call(&mut app, m::VOICE_LISTEN, json!({"voice": "cortana"})));
    assert_eq!(e.code, code::REFUSED, "there is nothing to listen to yet: {}", e.message);

    let r = call(&mut api, &mut app, m::VOICE_READ, json!({"voice": "cortana"}));
    wait(&mut api, &mut app, r["job"].as_u64().expect("a job"));
    let find = step(&mut api, &mut app, "cortana", "find");
    assert_eq!(find["state"], "done", "{find}");
    assert!(find["words"].as_str().unwrap().starts_with("5 lines from 1 level"), "{find}");

    let listen = step(&mut api, &mut app, "cortana", "listen");
    assert_eq!(listen["state"], "waiting");
    assert!(listen["words"].as_str().unwrap().starts_with("3 lines have no words yet. The other 2 have subtitles."), "{listen}");
    let call_name = action(&listen, "listen")["call"].as_str().unwrap().to_owned();
    assert_eq!(call_name, m::VOICE_LISTEN, "the step names its call");
    let job = call(&mut api, &mut app, m::VOICE_LISTEN, json!({"voice": "cortana"}))["job"].as_u64().expect("a job");
    wait(&mut api, &mut app, job);
    let listen = step(&mut api, &mut app, "cortana", "listen");
    assert_eq!(listen["state"], "done", "{listen}");
    assert_eq!(listen["words"], "5 lines: 2 from subtitles, 2 written down here, 1 with nothing to hear.");
    assert_eq!(call(&mut api, &mut app, m::VOICE_LISTEN, json!({"voice": "cortana"}))["job"], Value::Null, "every line has words");

    // Seconds of speech are far from enough to learn from, and it says so.
    let teach = step(&mut api, &mut app, "cortana", "teach");
    assert_eq!(teach["state"], "waiting");
    let words = teach["words"].as_str().unwrap();
    assert!(words.starts_with("Needs ") && words.contains("read every level first"), "{words}");
    assert_eq!(action(&teach, "teach")["off"], words, "the button gives the same reason");

    let say = step(&mut api, &mut app, "cortana", "say");
    assert_eq!(say["state"], "done", "{say}");
    let s = call(&mut api, &mut app, m::VOICE_STATE, json!({"voice": "cortana"}));
    assert_eq!(s["setup"]["ready"], true);
    assert_eq!(s["setup"]["why"], Value::Null);
    assert_eq!(s["setup"]["made_by"], host_shell::words::fixed("This Mac"));
    assert_eq!(s["setup"]["kept"]["lines"], 5);
}

#[test]
fn a_mac_with_no_model_says_so_and_nothing_stands_in_for_it() {
    let t = Temp::new("mute");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_setup(&mut app, true, true);
    let mut mute = FakeLauncher::ready();
    mute.mute = true;
    app.voices.set_launcher(Arc::new(mute.clone()));

    let s = call(&mut api, &mut app, m::VOICE_STATE, json!({"voice": "cortana"}));
    assert_eq!(s["setup"]["ready"], false);
    let why = s["setup"]["why"].as_str().expect("the reason").to_owned();
    let say = step(&mut api, &mut app, "cortana", "say");
    assert_eq!(say["state"], "warning");
    assert!(say["words"].as_str().unwrap().contains("The announcer can, through Fish Audio"), "{say}");
    assert_eq!(action(&say, "announcer")["off"], Value::Null);

    let d = call(&mut api, &mut app, m::VOICE_NEWLINE_START, json!({"character": "cortana", "text": "Hold on."}));
    let e = fails(api.call(&mut app, m::VOICE_NEWLINE_GENERATE, json!({"draft": d["draft"]})));
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains(why.trim_end_matches('.')), "{} is not {why}", e.message);
    assert!(mute.calls_of("say").is_empty(), "nothing was asked to say it");
    assert!(lines(&mut api, &mut app, json!({"voice": "cortana", "shown": "made"})).is_empty());
}

#[test]
fn the_lines_are_what_waits_what_was_made_and_what_the_game_has() {
    let t = Temp::new("lines");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_draft(&mut app, true);
    // One that waits: it is listed once another is the open one.
    app.new_line_start(None, Some("cortana"), "", "Stay close.").unwrap();
    app.new_line_start(None, Some("cortana"), "", "").unwrap();

    let all = lines(&mut api, &mut app, json!({"voice": "cortana"}));
    let kinds: Vec<_> = all.iter().map(|l| l["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["draft", "made", "real", "real", "real", "real", "real", "real", "real"], "{all:?}");
    assert_eq!(all[0]["words"], "Stay close.");
    assert_eq!(all[1]["words"], "Hold on, Chief.");
    assert_eq!(all[1]["from"], "Made", "a made line says that it was made");
    let first = all.iter().find(|l| l["id"] == FIRST).unwrap();
    assert_eq!(first["from"], "Subtitle");
    assert!(first["words"].as_str().unwrap().contains("Wake up"), "{first}");
    assert_eq!(first["duration_ms"], Value::Null, "it is read only when it is asked for");

    assert_eq!(lines(&mut api, &mut app, json!({"voice": "cortana", "shown": "made"})).len(), 1);
    assert_eq!(lines(&mut api, &mut app, json!({"voice": "cortana", "shown": "to say"})).len(), 1);
    assert_eq!(lines(&mut api, &mut app, json!({"voice": "cortana", "find": "right here"})).len(), 1);
    let wordless = lines(&mut api, &mut app, json!({"voice": "cortana", "shown": "no words"}));
    assert!(!wordless.is_empty() && wordless.iter().all(|l| l["words"].is_null()), "{wordless:?}");
    let e = fails(api.call(&mut app, m::VOICE_LINES, json!({"voice": "cortana", "shown": "loud"})));
    assert_eq!(e.code, code::INVALID_PARAMS);

    let read = lines(&mut api, &mut app, json!({"voice": "cortana", "shown": "real", "measure": 1}));
    assert_eq!(read.iter().filter(|l| l["duration_ms"].is_u64()).count(), 1);

    for p in [json!({"kind": "real", "id": FIRST}), json!({"kind": "made", "id": 1})] {
        let mut p = p;
        p["voice"] = json!("cortana");
        assert_eq!(call(&mut api, &mut app, m::VOICE_LINE_PLAY, p)["playing"], true);
    }
    let e = fails(api.call(&mut app, m::VOICE_LINE_PLAY, json!({"voice": "johnson", "kind": "real", "id": FIRST})));
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("no line of johnson"), "{}", e.message);
}

#[test]
fn a_take_that_was_not_kept_is_there_another_day() {
    let t = Temp::new("made");
    {
        let mut app = test_app(&t);
        test_draft(&mut app, true);
    }
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_setup(&mut app, true, false);
    let made = lines(&mut api, &mut app, json!({"voice": "cortana", "shown": "made"}));
    assert_eq!(made.len(), 1, "{made:?}");
    assert_eq!(made[0]["from"], "Made");

    let d = call(&mut api, &mut app, m::VOICE_MADE_OPEN, json!({"voice": "cortana", "id": made[0]["id"]}));
    assert_eq!(d["text"], "Hold on, Chief.");
    assert_eq!(d["takes"][0]["state"], "done", "its take comes with it: {d}");
    app.dispatch(Action::ChooseEditTarget(EditChoice::New("Another day".into())));
    call(&mut api, &mut app, m::VOICE_NEWLINE_KEEP, json!({"draft": d["draft"], "take": 1}));
    let made = lines(&mut api, &mut app, json!({"voice": "cortana", "shown": "made"}));
    assert_eq!(made.len(), 1, "it is the same line");
    assert_eq!(made[0]["from"], "Made, kept in another-day");

    let file = app.made_of("cortana", 1).unwrap().file;
    assert!(file.is_file());
    call(&mut api, &mut app, m::VOICE_MADE_REMOVE, json!({"voice": "cortana", "id": 1}));
    assert!(!file.exists());
    assert!(lines(&mut api, &mut app, json!({"voice": "cortana", "shown": "made"})).is_empty());
    let e = fails(api.call(&mut app, m::VOICE_MADE_REMOVE, json!({"voice": "cortana", "id": 1})));
    assert_eq!(e.code, code::REFUSED);
}

#[test]
fn another_take_of_the_same_words_is_a_new_one() {
    let t = Temp::new("again");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_draft(&mut app, true);
    for _ in 0..2 {
        call(&mut api, &mut app, m::VOICE_NEWLINE_GENERATE, json!({"draft": 1, "takes": 1, "wait": true}));
    }
    app.new_line_retake(1, 1).unwrap();
    app.new_line_run(Duration::from_secs(10));
    let made = app.voice_made("cortana").unwrap().to_vec();
    assert_eq!(made.len(), 4, "none took another's place");
    let mut seeds: Vec<u64> = made.iter().map(|m| m.seed).collect();
    seeds.sort_unstable();
    seeds.dedup();
    assert_eq!(seeds.len(), 4);
}

#[test]
fn a_take_is_heard_beside_the_line_it_copies() {
    let t = Temp::new("compare");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_draft(&mut app, true);
    let r = call(&mut api, &mut app, m::VOICE_COMPARE, json!({"draft": 1, "take": 1}));
    assert_eq!(r["line"], FIRST, "the voice's first line, when none was copied");
    call(&mut api, &mut app, m::VOICE_NEWLINE_SET, json!({"draft": 1, "like": SECOND}));
    assert_eq!(call(&mut api, &mut app, m::VOICE_COMPARE, json!({"draft": 1, "take": 1}))["line"], SECOND);
    assert_eq!(call(&mut api, &mut app, m::VOICE_COMPARE, json!({"draft": 1, "take": 1, "line": FIRST}))["line"], FIRST);
    let e = fails(api.call(&mut app, m::VOICE_COMPARE, json!({"draft": 1, "take": 4})));
    assert_eq!(e.code, code::REFUSED);
}

#[test]
fn takes_that_wait_are_stopped_and_say_so() {
    let t = Temp::new("stop");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_draft(&mut app, false);
    let held = FakeLauncher::ready();
    held.hold_say.store(true, Ordering::SeqCst);
    app.voices.set_launcher(Arc::new(held));
    call(&mut api, &mut app, m::VOICE_NEWLINE_GENERATE, json!({"draft": 1, "takes": 3}));
    // The first one is being said, the others wait.
    assert!(app.poll_new_lines());
    assert_eq!(app.takes_left(), 3);
    let e = fails(api.call(&mut app, m::VOICE_NEWLINE_GENERATE, json!({"draft": 1})));
    assert!(e.message.contains("being said"), "{}", e.message);
    let r = call(&mut api, &mut app, m::VOICE_STOP, json!({"what": "takes"}));
    assert_eq!(r["takes"], 3);
    assert_eq!(app.takes_left(), 0);
    app.new_line_run(Duration::from_secs(10));
    let s = call(&mut api, &mut app, m::VOICE_NEWLINE_STATUS, json!({"draft": 1}));
    for take in s["drafts"][0]["takes"].as_array().unwrap() {
        assert_eq!(take["state"], "failed", "{s}");
        assert_eq!(take["why"], "stopped");
    }
    let e = fails(api.call(&mut app, m::VOICE_STOP, json!({"what": "everything"})));
    assert_eq!(e.code, code::INVALID_PARAMS);
}

#[test]
fn say_them_all_says_only_what_waits() {
    let t = Temp::new("say-all");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_draft(&mut app, true);
    let ids = app.new_lines_from("cortana", "Stay close.\nHeads down.\n").unwrap();
    assert_eq!(ids.len(), 2);
    let r = call(&mut api, &mut app, m::VOICE_NEWLINE_SAY_ALL, json!({"character": "cortana", "wait": true}));
    assert_eq!(r["lines"], 2, "the one that was said is left alone");
    for id in ids {
        let d = app.new_line_json(id, 0).unwrap();
        assert!(d["takes"].as_array().unwrap().iter().all(|t| t["state"] == "done"), "{d}");
    }
    assert_eq!(call(&mut api, &mut app, m::VOICE_NEWLINE_SAY_ALL, json!({"character": "cortana"}))["lines"], 0);
}

/// What a kept sound is set to, beside its WAV.
fn settings(app: &App, package: &str, file: &str) -> sound_edit::SoundDoc {
    let dir = app.data_root().join("packages").join(package);
    let source = Path::new(file).strip_prefix(&dir).unwrap().to_string_lossy().into_owned();
    crate::app::sound_edit::open(&app.data_root(), package, &source).ok().expect("its settings").doc
}

#[test]
fn a_kept_line_has_its_kind_its_lips_its_subtitle_and_the_mark_of_who_made_it() {
    let t = Temp::new("keep");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_draft(&mut app, true);
    let r = call(&mut api, &mut app, m::VOICE_NEWLINE_KEEP, json!({"draft": 1, "take": 1}));
    let plain = settings(&app, "example", r["file"].as_str().unwrap());
    assert_eq!(plain.class.as_deref(), Some("mission_dialog"));
    let shut = |doc: &sound_edit::SoundDoc| doc.mouth == sound_edit::Mouth::Keys(Default::default());
    assert!(!plain.mouth.is_none() && !shut(&plain), "its words shape its mouth: {:?}", plain.mouth);

    let set = json!({"draft": 1, "name": "l01_0070_cor", "class": "cinematic_dialog", "subtitle": "Hold it.", "lips": "shut"});
    let d = call(&mut api, &mut app, m::VOICE_NEWLINE_SET, set);
    assert_eq!(d["becomes"]["lips"], "shut");
    let r = call(&mut api, &mut app, m::VOICE_NEWLINE_KEEP, json!({"draft": 1, "take": 1}));
    let tag = r["tag"].as_str().unwrap().to_owned();
    assert!(tag.ends_with(r"\l01_0070_cor"), "{tag}");
    let doc = settings(&app, "example", r["file"].as_str().unwrap());
    assert_eq!(doc.class.as_deref(), Some("cinematic_dialog"));
    assert!(!doc.replace);
    assert_eq!((plain.subtitle.as_deref(), doc.subtitle.as_deref()), (Some("Hold on, Chief."), Some("Hold it.")));
    assert_ne!(doc.mouth, plain.mouth, "one mouth moves, the other stays shut");

    let loaded = ::workspace::Loaded::from_dir(&app.data_root().join("packages/example")).unwrap();
    let rec = loaded.package.manifest.items.iter().find(|i| i.kind == content::package::Kind::Data).expect("the record");
    let rec: Value = serde_json::from_slice(&loaded.files[rec.source.as_ref().unwrap()]).unwrap();
    let line = rec["lines"].as_array().unwrap().iter().find(|l| l["tag"] == tag.as_str()).unwrap();
    assert_eq!(line["subtitle"], "Hold it.");
    assert_eq!(line["text"], "Hold on, Chief.");
    assert_eq!(line["made"], json!({"by": "This Mac", "voice": "cortana"}), "a package has one word for it on every system");

    // In place of a line of the game: its tag, and its own kind.
    // Its words are not shown, so the build is given none.
    call(&mut api, &mut app, m::VOICE_NEWLINE_SET, json!({"draft": 1, "replaces": FIRST, "words": false}));
    let r = call(&mut api, &mut app, m::VOICE_NEWLINE_KEEP, json!({"draft": 1, "take": 1}));
    assert_eq!(r["tag"], FIRST);
    let instead = settings(&app, "example", r["file"].as_str().unwrap());
    assert_eq!((instead.replace, instead.subtitle), (true, None));
    // On the levels that have it: a build stops at one with none to replace.
    let now = ::workspace::Loaded::from_dir(&app.data_root().join("packages/example")).unwrap();
    let maps = |tag: &str| now.package.manifest.items.iter().find(|i| i.tag.as_deref() == Some(tag)).expect("the item").maps.clone();
    assert_eq!(maps(FIRST), content::package::Maps::Names(vec!["test_a".into()]));
    assert_eq!(maps(&tag), content::package::Maps::default(), "a new line is on every level");

    // What was read of the game stays out of the package.
    for file in loaded.files.keys() {
        assert!(!file.contains("voices/") && !file.ends_with(".jsonl") && !file.ends_with(".safetensors"), "{file}");
    }
}

#[test]
fn a_setting_that_is_wrong_changes_nothing() {
    let t = Temp::new("set");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_draft(&mut app, true);
    let was = app.new_line_json(1, 0).unwrap();
    for (wrong, says) in [
        (json!({"speed": 9.0}), "speed"),
        (json!({"lips": "wide"}), "lips"),
        (json!({"class": "singing"}), "class"),
        (json!({"picked": 5}), "picked"),
    ] {
        let mut p = wrong;
        p["draft"] = json!(1);
        p["text"] = json!("Changed.");
        let e = fails(api.call(&mut app, m::VOICE_NEWLINE_SET, p));
        assert_eq!(e.code, code::INVALID_PARAMS);
        assert!(e.message.contains(says), "{}", e.message);
        assert_eq!(app.new_line_json(1, 0).unwrap(), was);
    }
    let d = call(&mut api, &mut app, m::VOICE_NEWLINE_SET, json!({"draft": 1, "name": "a", "speed": 1.2, "takes": 2}));
    assert_eq!(d["how"]["takes"], 2);
    let d = call(&mut api, &mut app, m::VOICE_NEWLINE_SET, json!({"draft": 1, "name": ""}));
    assert_eq!(d["becomes"]["name"], Value::Null, "an empty one is the line's own again");
}

#[test]
fn a_voice_of_your_own_finds_its_lines_by_what_you_say_of_it() {
    let t = Temp::new("cast");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_setup(&mut app, true, false);
    let e = fails(api.call(&mut app, m::VOICE_CAST_ADD, json!({"name": "Lake guide", "ends": ["x"]})));
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert!(app.own_voices().is_empty(), "nothing half made is left");

    let v = call(&mut api, &mut app, m::VOICE_CAST_ADD, json!({"name": "Lake guide", "ends": ["_jon"]}));
    assert_eq!(v["voice"], "lake_guide");
    assert_eq!(v["own"], true);
    assert_eq!(v["ends"], json!(["jon"]));
    assert_eq!(lines(&mut api, &mut app, json!({"voice": "lake_guide"})).len(), 1);
    // A folder besides, and another name.
    let v = call(&mut api, &mut app, m::VOICE_CAST_SET, json!({"voice": "lake_guide", "name": "The guide", "folders": ["dialog/combat"]}));
    assert_eq!(v["name"], "The guide");
    assert_eq!(lines(&mut api, &mut app, json!({"voice": "lake_guide"})).len(), 2);
    let e = fails(api.call(&mut app, m::VOICE_CAST_SET, json!({"voice": "lake_guide", "language": "xx"})));
    assert_eq!(e.code, code::INVALID_PARAMS);

    let r = call(&mut api, &mut app, m::VOICE_READ, json!({"voice": "lake_guide"}));
    wait(&mut api, &mut app, r["job"].as_u64().expect("a job"));
    let gone = call(&mut api, &mut app, m::VOICE_CAST_REMOVE, json!({"voice": "lake_guide"}));
    assert!(Path::new(gone["dir"].as_str().unwrap()).is_dir(), "its files stay");
    assert!(app.voice_name("lake_guide").is_none());
    let e = fails(api.call(&mut app, m::VOICE_CAST_REMOVE, json!({"voice": "cortana"})));
    assert!(e.message.len() > 10, "{}", e.message);
}

#[test]
fn the_window_shows_what_it_is_told_and_forgets_it_with_the_voice() {
    let t = Temp::new("view");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_draft(&mut app, true);
    let p = json!({"voice": "cortana", "pane": "setup", "shown": "real", "find": "wake", "kind": "real", "id": FIRST, "draft": 1});
    let v = call(&mut api, &mut app, m::VOICE_VIEW, p);
    assert_eq!(v["pane"], "setup");
    assert_eq!(v["shown"], "real");
    assert_eq!(v["picked"], json!({"kind": "real", "id": FIRST}));
    assert_eq!(app.voices.pane, Pane::Setup);
    assert_eq!(app.voices.view.picked, Some(Pick::Real(FIRST.into())));

    let e = fails(api.call(&mut app, m::VOICE_VIEW, json!({"voice": "johnson", "pane": "history"})));
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert_eq!(app.voices.doc.as_deref(), Some("cortana"), "a wrong call moves nothing");

    let v = call(&mut api, &mut app, m::VOICE_VIEW, json!({"voice": "johnson"}));
    assert_eq!((&v["find"], &v["picked"], &v["draft"]), (&json!(""), &Value::Null, &Value::Null));
    let v = call(&mut api, &mut app, m::VOICE_VIEW, json!({"voice": "cortana"}));
    assert_eq!(v["draft"], 1, "her own line is there again");
}

#[test]
fn a_line_started_beside_a_sound_is_started_once() {
    let t = Temp::new("beside");
    let mut app = test_app(&t);
    test_setup(&mut app, true, true);
    let id = app.new_line_beside(FIRST).unwrap();
    assert_eq!(app.voices.doc.as_deref(), Some("cortana"));
    assert_eq!(app.voices.pane, Pane::Lines);
    assert_eq!(app.voices.new_lines.draft(id).unwrap().from_tag.as_deref(), Some(FIRST));
    assert_eq!(app.new_line_beside(FIRST).unwrap(), id, "the one that waits is shown again");
    assert!(app.new_line_beside(r"sound\weapons\rifle\fire").is_err());
}
