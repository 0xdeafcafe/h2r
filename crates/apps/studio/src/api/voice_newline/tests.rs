//! `voice.newline.*` over invented maps and the fake sidecar: no disc, no
//! whisper.cpp, no network, no audio device, nothing outside the temp dir.
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::voice_clone::test_setup;
use crate::api::{Api, Reply};
use crate::app::new_line::ChatSend;
use crate::app::{Action, EditChoice};

const CORTANA_LINE: &str = r"sound\dialog\levels\test_level\mission\l01_0010_cor";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-newline-{tag}-{}", std::process::id()));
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

/// A Chat that records what it is sent.
#[derive(Clone, Default)]
struct FakeChat {
    sent: Arc<Mutex<Vec<(String, String)>>>,
    fail: Option<String>,
}
impl ChatSend for FakeChat {
    fn send(&self, session: &str, text: &str) -> Result<(), String> {
        if let Some(e) = &self.fail {
            return Err(e.clone());
        }
        self.sent.lock().unwrap().push((session.to_owned(), text.to_owned()));
        Ok(())
    }
}

fn voice<'a>(r: &'a Value, id: &str) -> &'a Value {
    r["voices"].as_array().unwrap().iter().find(|v| v["id"] == id).unwrap()
}

#[test]
fn the_voices_say_not_trained_training_or_ready_and_a_sound_suggests_its_own() {
    let t = Temp::new("voices");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_setup(&mut app, false, false);

    let r = call(&mut api, &mut app, m::VOICE_NEWLINE_VOICES, json!({"tag": CORTANA_LINE}));
    assert_eq!(r["suggested"], "cortana", "{r}");
    assert_eq!(r["model"], "missing");
    assert_eq!(voice(&r, "cortana")["state"], "not trained", "{r}");
    assert!(voice(&r, "cortana")["detail"].as_str().unwrap().contains("no dataset"));

    // The setup is queued: the voice is training, with its first step.
    call(&mut api, &mut app, m::VOICE_NEWLINE_SETUP, json!({"character": "cortana", "min_minutes": 0}));
    let r = call(&mut api, &mut app, m::VOICE_NEWLINE_VOICES, json!({}));
    assert_eq!(voice(&r, "cortana")["state"], "training", "{r}");
    assert!(
        voice(&r, "cortana")["detail"].as_str().unwrap().starts_with("Step 1 of 4"),
        "{r}"
    );
    assert_eq!(voice(&r, "johnson")["state"], "not trained");
}

#[test]
fn a_voices_one_time_setup_builds_installs_trains_and_ends_ready() {
    let t = Temp::new("setup");
    let mut app = test_app(&t);
    let mut api = Api::new();
    let fake = test_setup(&mut app, false, false);

    // Nothing is installed and nothing built: the chain does all of it.
    let r = call(
        &mut api,
        &mut app,
        m::VOICE_NEWLINE_SETUP,
        json!({"character": "cortana", "min_minutes": 0, "wait": true}),
    );
    assert_eq!(r["setup"]["step"], "ready", "{r}");
    assert_eq!(r["voice"]["state"], "ready", "{r}");
    assert_eq!(r["voice"]["tuned"], true);
    assert_eq!(fake.installs.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(fake.calls_of("train").len(), 1);
    // The text of clips with none was written by the (fake) Whisper.
    assert!(!fake.calls_of("transcribe").is_empty() || r["voice"]["minutes"].as_f64().unwrap() > 0.0);
    assert!(app.voices_dir().join("cortana/dataset.json").exists());

    // Asked again, a ready voice is ready: nothing runs twice.
    let r = call(&mut api, &mut app, m::VOICE_NEWLINE_SETUP, json!({"character": "cortana", "wait": true}));
    assert_eq!(r["setup"]["step"], "ready");
    assert_eq!(fake.calls_of("train").len(), 1);
}

#[test]
fn a_setup_that_cannot_train_says_why_and_a_second_run_starts_again() {
    let t = Temp::new("setup-fails");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_setup(&mut app, true, false);

    // The invented dataset is far under the 10 minutes a fine-tune needs.
    let r = call(&mut api, &mut app, m::VOICE_NEWLINE_SETUP, json!({"character": "cortana", "wait": true}));
    assert_eq!(r["setup"]["step"], "failed", "{r}");
    assert!(r["setup"]["why"].as_str().unwrap().contains("minutes"), "{r}");
    assert_eq!(r["voice"]["state"], "not trained");
    // A dataset with no fine-tune can still say a line.
    assert_eq!(r["voice"]["dataset"], true);

    let r = call(
        &mut api,
        &mut app,
        m::VOICE_NEWLINE_SETUP,
        json!({"character": "cortana", "min_minutes": 0, "wait": true}),
    );
    assert_eq!(r["setup"]["step"], "ready", "{r}");

    // A character that is not one is refused.
    let e = fails(api.call(&mut app, m::VOICE_NEWLINE_SETUP, json!({"character": "nobody"})));
    assert_eq!(e.code, code::INVALID_PARAMS);
}

#[test]
fn a_line_is_written_by_the_chat_picked_said_three_ways_and_kept_with_its_subtitle() {
    use content::package::Kind;

    let t = Temp::new("flow");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_setup(&mut app, true, true);
    let chat = FakeChat::default();
    app.voices.new_lines.set_sender(Arc::new(chat.clone()));

    // Started from a sound: the character is the one its path maps to.
    let d = call(&mut api, &mut app, m::VOICE_NEWLINE_START, json!({"tag": CORTANA_LINE}));
    let id = d["draft"].as_u64().unwrap();
    assert_eq!(d["character"], "cortana");
    assert_eq!(d["voice"]["state"], "not trained", "tuned only after a fine-tune: {d}");

    // Write with Chat needs the Chat's session and a scene.
    let e = fails(api.call(&mut app, m::VOICE_NEWLINE_WRITE, json!({"draft": id, "context": "x"})));
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("Chat"), "{}", e.message);
    app.set_chat_session(Some("0123abcd-0123-4abc-8abc-0123456789ab".into()));
    let e = fails(api.call(&mut app, m::VOICE_NEWLINE_WRITE, json!({"draft": id})));
    assert_eq!(e.code, code::INVALID_PARAMS);
    let w = call(
        &mut api,
        &mut app,
        m::VOICE_NEWLINE_WRITE,
        json!({"draft": id, "context": "The player enters the hangar; the Covenant are close.", "count": 4}),
    );
    assert_eq!(w["asked"], true);
    let until = Instant::now() + Duration::from_secs(5);
    while chat.sent.lock().unwrap().is_empty() {
        assert!(Instant::now() < until, "the Chat was never sent anything");
        std::thread::sleep(Duration::from_millis(2));
    }
    let (session, prompt) = chat.sent.lock().unwrap()[0].clone();
    assert_eq!(session, "0123abcd-0123-4abc-8abc-0123456789ab");
    assert!(prompt.contains("hangar") && prompt.contains("Cortana") && prompt.contains("voice.newline.offer"));
    assert!(prompt.contains(CORTANA_LINE));
    // No dataset line goes to the Chat: the disc's text stays here.
    let manifest = std::fs::read_to_string(app.voices_dir().join("cortana/manifest.jsonl")).unwrap();
    for l in manifest.lines() {
        let text = serde_json::from_str::<Value>(l).unwrap()["text"].as_str().unwrap_or("").to_owned();
        assert!(text.len() < 8 || !prompt.contains(&text), "the prompt carries {text:?}");
    }
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let s = call(&mut api, &mut app, m::VOICE_NEWLINE_STATUS, json!({"draft": id}));
        if s["drafts"][0]["ask"]["state"] == "sent" {
            break;
        }
        assert!(Instant::now() < until, "{s}");
        std::thread::sleep(Duration::from_millis(2));
    }

    // The Chat answers; pick the second variant.
    let e = fails(api.call(&mut app, m::VOICE_NEWLINE_OFFER, json!({"draft": id, "lines": ["", "x"]})));
    assert_eq!(e.code, code::INVALID_PARAMS);
    let d = call(
        &mut api,
        &mut app,
        m::VOICE_NEWLINE_OFFER,
        json!({"draft": id, "lines": ["Hangar's hot, Chief.", "Contacts inbound.", "Contacts inbound."]}),
    );
    assert_eq!(d["variants"].as_array().unwrap().len(), 2, "duplicates fold: {d}");
    assert_eq!(d["text"], "Hangar's hot, Chief.", "the first is the text until one is picked");
    let d = call(&mut api, &mut app, m::VOICE_NEWLINE_PICK, json!({"draft": id, "variant": 2}));
    assert_eq!(d["text"], "Contacts inbound.");

    // Generate: three takes, each its own file.
    let d = call(&mut api, &mut app, m::VOICE_NEWLINE_GENERATE, json!({"draft": id}));
    assert_eq!(d["takes"].as_array().unwrap().len(), 3);
    assert_eq!(d["takes"][0]["state"], "queued", "said by the frames, not by the call: {d}");
    let d = call(&mut api, &mut app, m::VOICE_NEWLINE_STATUS, json!({"draft": id, "wait": true}));
    let d = d["drafts"][0].clone();
    assert_eq!(d["busy"], false, "{d}");
    let takes = d["takes"].as_array().unwrap();
    assert!(takes.iter().all(|t| t["state"] == "done"), "{d}");
    let files: std::collections::BTreeSet<_> = takes.iter().map(|t| t["file"].as_str().unwrap()).collect();
    assert_eq!(files.len(), 3, "three different takes: {d}");
    assert!(takes.iter().all(|t| t["text"] == "Contacts inbound."));

    // Audition: the waveform and a play.
    let s = call(&mut api, &mut app, m::VOICE_NEWLINE_STATUS, json!({"draft": id, "waveform": 16}));
    assert_eq!(s["drafts"][0]["takes"][1]["waveform"].as_array().unwrap().len(), 16, "{s}");
    let p = call(&mut api, &mut app, m::VOICE_NEWLINE_PLAY, json!({"draft": id, "take": 2}));
    assert_eq!(p["playing"], true);
    assert_eq!(fails(api.call(&mut app, m::VOICE_NEWLINE_PLAY, json!({"draft": id, "take": 9}))).code, code::REFUSED);

    // With no package Keep goes to Unsorted (`scratch`); then a target, then
    // the line there.
    let loose = call(&mut api, &mut app, m::VOICE_NEWLINE_KEEP, json!({"draft": id, "take": 1}));
    assert_eq!(loose["package"], "scratch", "{loose}");
    assert!(app.data_root().join("packages/scratch/package.toml").is_file());
    app.dispatch(Action::ChooseEditTarget(EditChoice::New("New Lines".into())));
    let k = call(
        &mut api,
        &mut app,
        m::VOICE_NEWLINE_KEEP,
        json!({"draft": id, "take": 2, "subtitle": "Cortana: Contacts inbound."}),
    );
    let tag = k["tag"].as_str().unwrap().to_owned();
    assert!(tag.starts_with(r"sound\dialog\levels\test_level\mission\cortana_new_contacts_inbound_"), "{tag}");
    assert_eq!(k["package"], "new-lines");

    let loaded = ::workspace::Loaded::from_dir(&app.data_root().join("packages/new-lines")).unwrap();
    let items = &loaded.package.manifest.items;
    let sound = items.iter().find(|i| i.kind == Kind::Sound).expect("a sound item");
    assert_eq!(sound.tag.as_deref(), Some(tag.as_str()));
    let wav = std::fs::read(takes[1]["file"].as_str().unwrap()).unwrap();
    assert_eq!(loaded.files[sound.source.as_ref().unwrap()], wav, "the take's own WAV");
    let rec = items.iter().find(|i| i.kind == Kind::Data).expect("the subtitle record");
    let rec: Value = serde_json::from_slice(&loaded.files[rec.source.as_ref().unwrap()]).unwrap();
    assert_eq!(rec["lines"][0]["tag"], tag);
    assert_eq!(rec["lines"][0]["subtitle"], "Cortana: Contacts inbound.");
    assert_eq!(rec["lines"][0]["character"], "cortana");

    // Keeping again updates the same sound and the same entry.
    call(&mut api, &mut app, m::VOICE_NEWLINE_KEEP, json!({"draft": id, "take": 3}));
    let loaded = ::workspace::Loaded::from_dir(&app.data_root().join("packages/new-lines")).unwrap();
    assert_eq!(loaded.package.manifest.items.iter().filter(|i| i.kind == Kind::Sound).count(), 1);
    let rec = loaded.package.manifest.items.iter().find(|i| i.kind == Kind::Data).unwrap();
    let rec: Value = serde_json::from_slice(&loaded.files[rec.source.as_ref().unwrap()]).unwrap();
    assert_eq!(rec["lines"].as_array().unwrap().len(), 1);
    assert_eq!(rec["lines"][0]["subtitle"], "Contacts inbound.");
}

#[test]
fn a_chat_that_cannot_be_reached_says_so_on_the_draft() {
    let t = Temp::new("chat-fails");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_setup(&mut app, true, true);
    app.voices.new_lines.set_sender(Arc::new(FakeChat { fail: Some("no rush".into()), ..Default::default() }));
    app.set_chat_session(Some("0123abcd-0123-4abc-8abc-0123456789ab".into()));
    let d = call(&mut api, &mut app, m::VOICE_NEWLINE_START, json!({"character": "johnson", "context": "A firefight."}));
    let id = d["draft"].as_u64().unwrap();
    call(&mut api, &mut app, m::VOICE_NEWLINE_WRITE, json!({"draft": id}));
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let s = call(&mut api, &mut app, m::VOICE_NEWLINE_STATUS, json!({}));
        let ask = &s["drafts"][0]["ask"];
        if ask["state"] == "failed" {
            assert!(ask["why"].as_str().unwrap().contains("no rush"));
            break;
        }
        assert!(Instant::now() < until, "{s}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_voice_with_no_dataset_makes_no_takes_and_a_failing_take_fails_alone() {
    let t = Temp::new("takes-fail");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_setup(&mut app, true, true);

    let d = call(&mut api, &mut app, m::VOICE_NEWLINE_START, json!({"character": "johnson", "text": "Move it."}));
    let e = fails(api.call(&mut app, m::VOICE_NEWLINE_GENERATE, json!({"draft": d["draft"]})));
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("not set up"), "{}", e.message);
    let e = fails(api.call(&mut app, m::VOICE_NEWLINE_GENERATE, json!({"draft": 99})));
    assert_eq!(e.code, code::INVALID_PARAMS);

    let mut fake = crate::voice::fake::FakeLauncher::ready();
    fake.fail_say = Some("out of memory".into());
    app.voices.set_launcher(Arc::new(fake));
    let d = call(&mut api, &mut app, m::VOICE_NEWLINE_START, json!({"character": "cortana", "text": "Hm."}));
    let d = call(&mut api, &mut app, m::VOICE_NEWLINE_GENERATE, json!({"draft": d["draft"], "wait": true}));
    assert!(d["takes"].as_array().unwrap().iter().all(|t| t["state"] == "failed"), "{d}");
    assert!(d["takes"][0]["why"].as_str().unwrap().contains("out of memory"));
    // And keeping a failed take is refused.
    app.dispatch(Action::ChooseEditTarget(EditChoice::New("Kept".into())));
    let e = fails(api.call(&mut app, m::VOICE_NEWLINE_KEEP, json!({"draft": d["draft"], "take": 1})));
    assert!(e.message.contains("not been said"), "{}", e.message);
}

#[test]
fn a_batch_of_lines_makes_a_draft_with_takes_for_each() {
    let t = Temp::new("batch");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_setup(&mut app, true, true);

    // Nothing is made when a row is wrong.
    let e = fails(api.call(&mut app, m::VOICE_NEWLINE_BATCH, json!({"lines": "A line."})));
    assert_eq!(e.code, code::INVALID_PARAMS);
    let e = fails(api.call(&mut app, m::VOICE_NEWLINE_BATCH, json!({"csv": "cortana,\"open"})));
    assert!(e.message.contains("quote"), "{}", e.message);
    assert!(app.voices.new_lines.drafts.is_empty());

    let r = call(
        &mut api,
        &mut app,
        m::VOICE_NEWLINE_BATCH,
        json!({
            "character": "cortana",
            "csv": "text,tag\n\"Hold on, Chief.\",sound\\dialog\\levels\\test_level\\mission\\l01_0010_cor\ncortana,Wake up.\njohnson,Move it.\n",
            "takes": 2,
            "wait": true,
        }),
    );
    let drafts = r["drafts"].as_array().unwrap();
    // Johnson has no dataset: that row is reported, not made.
    assert_eq!(drafts.len(), 2, "{r}");
    assert_eq!(r["failed"][0]["line"], 3, "{r}");
    assert!(r["failed"][0]["why"].as_str().unwrap().contains("not set up"));
    for d in drafts {
        assert_eq!(d["takes"].as_array().unwrap().len(), 2);
        assert!(d["takes"].as_array().unwrap().iter().all(|t| t["state"] == "done"), "{d}");
    }
    assert_eq!(drafts[0]["tag"], CORTANA_LINE);

    // Keep each one.
    app.dispatch(Action::ChooseEditTarget(EditChoice::New("Batch".into())));
    for d in drafts {
        call(&mut api, &mut app, m::VOICE_NEWLINE_KEEP, json!({"draft": d["draft"], "take": 1}));
    }
    let loaded = ::workspace::Loaded::from_dir(&app.data_root().join("packages/batch")).unwrap();
    use content::package::Kind;
    assert_eq!(loaded.package.manifest.items.iter().filter(|i| i.kind == Kind::Sound).count(), 2);
    let d = call(&mut api, &mut app, m::VOICE_NEWLINE_DISCARD, json!({"draft": drafts[0]["draft"]}));
    assert_eq!(d["removed"], true);
}

#[test]
fn keep_from_the_pane_with_no_package_saves_to_unsorted_without_asking() {
    let t = Temp::new("held-keep");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_setup(&mut app, true, true);
    let d = call(&mut api, &mut app, m::VOICE_NEWLINE_START, json!({"character": "cortana", "text": "Hold on."}));
    let id = d["draft"].as_u64().unwrap();
    call(&mut api, &mut app, m::VOICE_NEWLINE_GENERATE, json!({"draft": id, "takes": 1, "wait": true}));

    app.dispatch(Action::KeepNewLine { draft: id, take: 1 });
    assert!(app.edits.picker.is_none(), "no package: nothing asks");
    let s = call(&mut api, &mut app, m::VOICE_NEWLINE_STATUS, json!({"draft": id}));
    assert_eq!(s["drafts"][0]["kept"][0]["package"], "scratch", "{s}");
}

#[test]
fn a_training_view_reads_the_fine_tunes_loss_and_ends_on_a_first_line() {
    use crate::app::voices::{envelope, loss_of};
    use crate::voice::sidecar::Progress;

    let t = Temp::new("train-view");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_setup(&mut app, true, true);

    let r = call(
        &mut api,
        &mut app,
        m::VOICE_NEWLINE_SETUP,
        json!({"character": "cortana", "min_minutes": 0, "wait": true}),
    );
    assert_eq!(r["setup"]["step"], "ready", "{r}");
    // The chain trained, so it ends by saying a first line in the voice.
    assert_eq!(r["setup"]["sample"]["state"], "done", "{r}");
    assert!(r["setup"]["sample"]["file"].as_str().is_some(), "{r}");
    let s = app.voices.new_lines.setup("cortana").expect("a setup");
    assert!(s.trained.is_some() && s.worked && s.ended.is_some());
    // The fine-tune's step began, and the job's feed has its loss as the
    // sidecar reported it, step by step, and the lines of an epoch.
    assert!(s.began[3].is_some());
    let status = call(&mut api, &mut app, m::VOICE_DATASET_STATUS, json!({}));
    let train = status["jobs"].as_array().unwrap().iter().find(|j| j["kind"] == "train").expect("the fine-tune");
    assert_eq!(train["state"], "done");
    assert_eq!(train["loss"]["step"], 3, "{train}");
    assert!((train["loss"]["mean"].as_f64().unwrap() - 1.0 / 3.0).abs() < 1e-3, "{train}");
    let id = train["id"].as_u64().unwrap();
    let view = app.voices.job_view(id).expect("the job");
    assert_eq!(view.feed.losses.len(), 3);
    assert!(view.feed.per_epoch > 0);
    assert!(view.feed.first.is_some());

    // The loss is read from the sidecar's text, and a clip's envelope
    // from its samples.
    let mut p = Progress::new("train", 10, 2000);
    p.text = Some("loss 0.4123".into());
    assert_eq!(loss_of(&p), Some(0.4123));
    p.text = Some("loading weights".into());
    assert_eq!(loss_of(&p), None);
    let env = envelope(&[0, 0, 16384, -32768], 2);
    assert_eq!(env, vec![0, 255]);

    // Asked again, a ready voice passes every step: no new first line.
    let r = call(&mut api, &mut app, m::VOICE_NEWLINE_SETUP, json!({"character": "cortana", "wait": true}));
    assert_eq!(r["setup"]["step"], "ready");
    assert!(r["setup"].get("sample").is_none(), "{r}");
}

#[test]
fn a_training_view_cancel_stops_the_fine_tune_where_it_is() {
    use std::sync::atomic::Ordering;

    use crate::app::new_line::Step;

    let t = Temp::new("train-cancel");
    let mut app = test_app(&t);
    let mut api = Api::new();
    let fake = test_setup(&mut app, true, true);
    fake.hold.store(true, Ordering::SeqCst);

    // Nothing running: nothing to cancel.
    let r = call(&mut api, &mut app, m::VOICE_NEWLINE_CANCEL, json!({"character": "cortana"}));
    assert_eq!(r["cancelled"], false, "{r}");

    call(&mut api, &mut app, m::VOICE_NEWLINE_SETUP, json!({"character": "cortana", "min_minutes": 0}));
    let until = Instant::now() + Duration::from_secs(10);
    let job = loop {
        app.poll_new_lines();
        if let Some(Step::Train(Some(j))) = app.voices.new_lines.setup("cortana").map(|s| s.step.clone()) {
            break j;
        }
        assert!(Instant::now() < until, "the fine-tune never started");
        std::thread::sleep(Duration::from_millis(2));
    };

    let r = call(&mut api, &mut app, m::VOICE_NEWLINE_CANCEL, json!({"character": "cortana"}));
    assert_eq!(r["cancelled"], true, "{r}");
    assert_eq!(r["setup"]["step"], "cancelled", "{r}");
    assert_eq!(r["setup"]["reached"], 4, "{r}");
    // The sidecar is told to stop, and the job ends cancelled, not failed.
    // Both are the job's thread's doing when the cancel lands before the
    // sidecar has given it its stopper (`Voices::cancel_job` finds none
    // to call): under load that is the common case, so both are waited for.
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let stopped = fake.stopped.load(Ordering::SeqCst);
        let job = app.voice_job(job).unwrap();
        if stopped && job["state"] != "running" {
            assert_eq!(job["state"], "cancelled");
            break;
        }
        assert!(Instant::now() < until, "the fine-tune never stopped: sidecar stopped {stopped}, job {job}");
        std::thread::sleep(Duration::from_millis(2));
    }
    // No first line for a cancelled chain, and no weights.
    assert!(app.voices.new_lines.setup("cortana").unwrap().sample.is_none());
    fake.hold.store(false, Ordering::SeqCst);

    // Starting again runs the chain anew.
    let r = call(&mut api, &mut app, m::VOICE_NEWLINE_SETUP, json!({"character": "cortana", "min_minutes": 0, "wait": true}));
    assert_eq!(r["setup"]["step"], "ready", "{r}");
}

#[test]
fn a_setups_dataset_is_read_on_a_worker_and_a_cancel_stops_it_between_maps() {
    use crate::voice::dataset::{self, Decoded, DialogueSound, LineSource, Options, Rules};
    use crate::voice::fake::FakeLines;

    let t = Temp::new("dataset-job");
    let mut app = test_app(&t);
    let mut api = Api::new();
    // Installed, nothing built: the chain's first step builds the dataset.
    test_setup(&mut app, true, false);
    let r = call(
        &mut api,
        &mut app,
        m::VOICE_NEWLINE_SETUP,
        json!({"character": "cortana", "min_minutes": 0, "wait": true}),
    );
    assert_eq!(r["setup"]["step"], "ready", "{r}");
    // It ran as a job: its progress is the maps read of all, its feed
    // the clips it kept.
    let status = call(&mut api, &mut app, m::VOICE_DATASET_STATUS, json!({}));
    let job = status["jobs"].as_array().unwrap().iter().find(|j| j["kind"] == "dataset").expect("the dataset job");
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(job["stage"], "dataset");
    assert!(job["total"].as_u64().unwrap() > 0 && job["done"] == job["total"], "{job}");
    assert!(job["result"]["kept"].as_u64().unwrap() > 0, "{job}");
    let view = app.voices.job_view(job["id"].as_u64().unwrap()).expect("the job");
    assert_eq!(view.feed.found, job["result"]["kept"].as_u64().unwrap());
    assert!(app.voices_dir().join("cortana").join(dataset::MANIFEST).exists());

    // A cancelled source stops the build before its next map, and the old
    // manifest (its clips are cleared) goes with it.
    struct Stopped(FakeLines);
    impl LineSource for Stopped {
        fn maps(&mut self) -> Vec<String> {
            self.0.maps()
        }
        fn dialogue(&mut self, map: &str) -> Result<Vec<DialogueSound>, String> {
            self.0.dialogue(map)
        }
        fn subtitles(&mut self, map: &str) -> Result<Vec<(String, String)>, String> {
            self.0.subtitles(map)
        }
        fn permutations(&mut self, map: &str, s: &DialogueSound) -> Result<usize, String> {
            self.0.permutations(map, s)
        }
        fn decode(&mut self, map: &str, s: &DialogueSound, p: usize) -> Result<Decoded, String> {
            self.0.decode(map, s, p)
        }
        fn cancelled(&self) -> bool {
            true
        }
    }
    let dir = t.0.join("stopped");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(dataset::MANIFEST), b"").unwrap();
    let e = dataset::build(&mut Stopped(FakeLines::sample()), "cortana", &Rules::default(), &Options::default(), &dir);
    assert!(e.is_err());
    assert!(!dir.join(dataset::MANIFEST).exists());
}
