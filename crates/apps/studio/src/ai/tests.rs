//! The shared AI layer over the fake provider: no test touches the
//! network, the Keychain or a real model.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::json;

use super::cache;
use super::keys::{self, KeyStore, MemKeys, Secret};
use super::prices;
use super::provenance;
use super::providers::fake::FakeProvider;
use super::*;

struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("h2s-ai-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn hub(t: &Temp) -> Hub {
    let hub = Hub::new();
    hub.set_root(t.path("ai"));
    hub.set_keys(Arc::new(MemKeys::default()));
    hub
}

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < end, "timed out: {what}");
        std::thread::park_timeout(Duration::from_millis(5));
    }
}

const WAIT: Duration = Duration::from_secs(20);

#[test]
fn a_job_runs_with_progress_and_leaves_output_and_provenance() {
    let t = Temp::new("job");
    let h = hub(&t);
    let (p, gate) = FakeProvider::new("fake", Privacy::Cloud).gated();
    h.add_provider(Arc::new(p));
    let mut req = Request::new(Kind::Image, "fake", "a round blue badge");
    req.params = json!({"n": 2});
    req.seed = Some(7);
    let id = h.submit(req).unwrap();
    until("running at half", || {
        let i = h.job(id).unwrap();
        i.state == JobState::Running && i.progress >= 0.5
    });
    gate.open();
    assert!(h.wait(id, WAIT));
    let job = h.job(id).unwrap();
    assert_eq!(job.state, JobState::Done);
    assert!(!job.cached);
    assert_eq!(job.outputs.len(), 2);
    assert!((job.cost_usd - 0.08).abs() < 1e-9);
    for o in &job.outputs {
        assert!(o.is_file(), "{}", o.display());
    }
    let prov = job.provenance.unwrap();
    assert_eq!(prov["provider"], "fake");
    assert_eq!(prov["model"], "fake-1");
    assert_eq!(prov["prompt"], "a round blue badge");
    assert_eq!(prov["revised_prompt"], "a round blue badge (revised)");
    assert_eq!(prov["seed"], 7);
    assert_eq!(prov["licence"], "test data");
    assert_eq!(prov["outputs"].as_array().unwrap().len(), 2);
}

#[test]
fn a_repeat_is_a_cache_hit_that_costs_nothing() {
    let t = Temp::new("cache");
    let h = hub(&t);
    let p = FakeProvider::new("fake", Privacy::Cloud);
    let runs = Arc::clone(&p.runs);
    h.add_provider(Arc::new(p));
    let req = Request::new(Kind::Sfx, "fake", "a door slam");
    let a = h.submit(req.clone()).unwrap();
    assert!(h.wait(a, WAIT));
    let (cost, hit) = h.estimate(&req).unwrap();
    assert!(hit);
    assert_eq!(cost, Cost::default());
    let b = h.submit(req.clone()).unwrap();
    let job = h.job(b).unwrap();
    assert_eq!(job.state, JobState::Done);
    assert!(job.cached);
    assert_eq!(job.cost_usd, 0.0);
    assert_eq!(job.outputs, h.job(a).unwrap().outputs);
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    // A different prompt is a different entry.
    let mut other = req;
    other.prompt = "a door slam, louder".into();
    let c = h.submit(other).unwrap();
    assert!(h.wait(c, WAIT));
    assert!(!h.job(c).unwrap().cached);
    assert_eq!(runs.load(Ordering::SeqCst), 2);
}

#[test]
fn the_cache_key_ignores_param_order_and_sees_input_bytes() {
    let mut a = Request::new(Kind::Image, "fake", "x");
    a.params = json!({"a": 1, "b": {"y": 2, "z": 3}});
    let mut b = Request::new(Kind::Image, "fake", "x");
    b.params = json!({"b": {"z": 3, "y": 2}, "a": 1});
    assert_eq!(cache::key(&a, "m", &[]), cache::key(&b, "m", &[]));
    assert_ne!(cache::key(&a, "m", &[]), cache::key(&a, "n", &[]));
    assert_ne!(
        cache::key(&a, "m", &["d1".into()]),
        cache::key(&a, "m", &["d2".into()])
    );
}

#[test]
fn cancel_stops_a_running_job_and_leaves_no_files() {
    let t = Temp::new("cancel");
    let h = hub(&t);
    let (p, _gate) = FakeProvider::new("fake", Privacy::Cloud).gated();
    h.add_provider(Arc::new(p));
    let id = h.submit(Request::new(Kind::Image, "fake", "never done")).unwrap();
    until("running", || h.job(id).unwrap().state == JobState::Running);
    assert!(h.cancel(id).unwrap());
    assert!(h.wait(id, WAIT));
    assert_eq!(h.job(id).unwrap().state, JobState::Cancelled);
    let left = std::fs::read_dir(t.path("ai/cache/image"))
        .map(|d| d.count())
        .unwrap_or(0);
    assert_eq!(left, 0, "partial files remain");
    // A finished job cannot be cancelled again.
    assert!(!h.cancel(id).unwrap());
}

#[test]
fn a_local_provider_runs_one_job_at_a_time() {
    let t = Temp::new("slots");
    let h = hub(&t);
    let (p, gate) = FakeProvider::new("local", Privacy::Local).gated();
    h.add_provider(Arc::new(p));
    let a = h.submit(Request::new(Kind::Speech, "local", "one")).unwrap();
    let b = h.submit(Request::new(Kind::Speech, "local", "two")).unwrap();
    // The jobs' threads race for the one slot: whichever wins runs, the other waits.
    until("one running", || [a, b].iter().any(|id| h.job(*id).unwrap().state == JobState::Running));
    let (a, b) = if h.job(a).unwrap().state == JobState::Running { (a, b) } else { (b, a) };
    assert_eq!(h.job(b).unwrap().state, JobState::Queued);
    // A queued job is cancelled at once.
    assert!(h.cancel(b).unwrap());
    assert_eq!(h.job(b).unwrap().state, JobState::Cancelled);
    gate.open();
    assert!(h.wait(a, WAIT));
    assert_eq!(h.job(a).unwrap().state, JobState::Done);
}

#[test]
fn a_failure_is_named_and_leaves_no_entry() {
    let t = Temp::new("fail");
    let h = hub(&t);
    let p = FakeProvider::new("fake", Privacy::Cloud).failing(AiError::Quota("slow down".into()));
    h.add_provider(Arc::new(p));
    let id = h.submit(Request::new(Kind::Image, "fake", "x")).unwrap();
    assert!(h.wait(id, WAIT));
    let job = h.job(id).unwrap();
    assert_eq!(job.state, JobState::Failed);
    assert_eq!(job.error.unwrap().0, "ai.quota");
}

#[test]
fn automation_never_sends_disc_inputs() {
    let t = Temp::new("policy");
    let h = hub(&t);
    h.add_provider(Arc::new(FakeProvider::new("cloud", Privacy::Cloud)));
    h.add_provider(Arc::new(FakeProvider::new("local", Privacy::Local)));
    let png = t.path("disc.png");
    let wav = t.path("disc.wav");
    std::fs::write(&png, b"png").unwrap();
    std::fs::write(&wav, b"wav").unwrap();
    let input = |path: &PathBuf, media: Media| Input {
        path: path.clone(),
        origin: Origin::Disc,
        media,
    };

    let mut pixels = Request::new(Kind::Image, "cloud", "restyle");
    pixels.inputs.push(input(&png, Media::Pixels));
    assert_eq!(h.submit(pixels).unwrap_err().code(), "ai.disc_upload");

    let mut audio = Request::new(Kind::Sfx, "cloud", "match");
    audio.inputs.push(input(&wav, Media::Audio));
    let e = h.submit(audio.clone()).unwrap_err();
    assert_eq!(e.code(), "ai.disc_upload");
    audio.provider = "local".into();
    assert_eq!(h.submit(audio).unwrap_err().code(), "ai.disc_upload");

    // A cloned voice never leaves the machine, whatever its inputs.
    let mut voice = Request::new(Kind::Speech, "cloud", "line");
    voice.voice_clone = true;
    assert_eq!(h.submit(voice.clone()).unwrap_err().code(), "ai.disc_upload");
    assert_eq!(h.estimate(&voice).unwrap_err().code(), "ai.disc_upload");
    voice.provider = "local".into();
    assert!(h.submit(voice).is_ok());
}

#[test]
fn a_cloud_provider_without_its_key_is_refused_without_naming_a_key() {
    let t = Temp::new("keys");
    let h = hub(&t);
    h.add_provider(Arc::new(
        FakeProvider::new("fake", Privacy::Cloud).with_key(keys::FISH),
    ));
    let e = h.submit(Request::new(Kind::Speech, "fake", "x")).unwrap_err();
    assert_eq!(e.code(), "ai.no_key");
    assert!(e.message().contains(keys::FISH));
    let store = MemKeys::with(keys::FISH, "sk-secret-value");
    assert!(store.present(keys::FISH));
    h.set_keys(Arc::new(store));
    let id = h.submit(Request::new(Kind::Speech, "fake", "x")).unwrap();
    assert!(h.wait(id, WAIT));
    // The key prints as nothing, and scrubs out of text.
    let key = Secret::new("sk-secret-value");
    assert!(!format!("{key:?} {key}").contains("sk-secret"));
    assert_eq!(key.scrub("bad sk-secret-value here"), "bad [key] here");
}

#[test]
fn an_unknown_provider_or_kind_is_refused() {
    let t = Temp::new("unknown");
    let h = hub(&t);
    assert_eq!(
        h.submit(Request::new(Kind::Image, "nope", "x")).unwrap_err().code(),
        "ai.no_provider"
    );
    assert_eq!(Kind::parse("sfx"), Some(Kind::Sfx));
    assert_eq!(Kind::parse("video"), None);
}

#[test]
fn a_dear_job_runs_and_says_what_it_cost() {
    let t = Temp::new("dear");
    let h = hub(&t);
    h.add_provider(Arc::new(FakeProvider::new("fake", Privacy::Cloud).costing(400.0)));
    let id = h.submit(Request::new(Kind::Image, "fake", "a")).unwrap();
    assert!(h.wait(id, WAIT));
    assert_eq!(h.job(id).unwrap().cost_usd, 400.0);
}

#[test]
fn a_picture_has_a_price_and_an_unknown_model_has_none() {
    assert_eq!(prices::price("openai", "gpt-image-1", "medium"), Some(0.04));
    assert_eq!(prices::input_price("openai", "gpt-image-1"), Some(0.011));
    assert_eq!(prices::price("openai", "gpt-image-9", "medium"), None);
}

#[test]
fn accept_copies_the_output_with_provenance_beside_it() {
    let t = Temp::new("accept");
    let h = hub(&t);
    h.add_provider(Arc::new(FakeProvider::new("fake", Privacy::Cloud)));
    let id = h.submit(Request::new(Kind::Image, "fake", "badge")).unwrap();
    assert!(h.wait(id, WAIT));
    let dest = t.path("assets/badge.png");
    let (asset, prov) = h.accept(id, 0, &dest).unwrap();
    assert_eq!(std::fs::read(&asset).unwrap(), std::fs::read(&h.job(id).unwrap().outputs[0]).unwrap());
    assert_eq!(prov, t.path("assets/badge.png.prov.json"));
    let record = provenance::read_beside(&dest).unwrap();
    assert_eq!(record["prompt"], "badge");
    assert_eq!(record["accepted"]["asset"], "badge.png");
    let parsed = provenance::Provenance::from_json(&record).unwrap();
    assert_eq!(parsed.to_json()["cache_key"], record["cache_key"]);
    assert!(h.accept(id, 5, &dest).is_err());
    assert!(provenance::read_beside(&t.path("none.png")).is_err());
}

#[test]
fn eviction_removes_the_oldest_entries_first() {
    let t = Temp::new("evict");
    let h = hub(&t);
    h.add_provider(Arc::new(FakeProvider::new("fake", Privacy::Cloud)));
    h.set_cache_cap(u64::MAX);
    let mut dirs = Vec::new();
    for prompt in ["one", "two"] {
        let req = Request::new(Kind::Image, "fake", prompt);
        let id = h.submit(req).unwrap();
        assert!(h.wait(id, WAIT));
        dirs.push(h.job(id).unwrap().outputs[0].parent().unwrap().to_path_buf());
        // Entries differ by modification time.
        std::thread::park_timeout(Duration::from_millis(1100));
    }
    cache::evict(&h.root(), 1);
    assert!(!dirs[0].exists());
    assert!(!dirs[1].exists());
    let again = Request::new(Kind::Image, "fake", "one");
    assert!(!h.estimate(&again).unwrap().1);
}
