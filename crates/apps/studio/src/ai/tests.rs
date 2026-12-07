//! The shared AI layer over the fake provider: no test touches the
//! network, the Keychain or a real model.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::json;

use super::budget;
use super::cache;
use super::keys::{self, KeyStore, MemKeys, Secret};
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
    let id = h.submit(req, false).unwrap();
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
    let a = h.submit(req.clone(), false).unwrap();
    assert!(h.wait(a, WAIT));
    let (cost, hit) = h.estimate(&req).unwrap();
    assert!(hit);
    assert_eq!(cost, Cost::default());
    let b = h.submit(req.clone(), false).unwrap();
    let job = h.job(b).unwrap();
    assert_eq!(job.state, JobState::Done);
    assert!(job.cached);
    assert_eq!(job.cost_usd, 0.0);
    assert_eq!(job.outputs, h.job(a).unwrap().outputs);
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    // A different prompt is a different entry.
    let mut other = req;
    other.prompt = "a door slam, louder".into();
    let c = h.submit(other, false).unwrap();
    assert!(h.wait(c, WAIT));
    assert!(!h.job(c).unwrap().cached);
    assert_eq!(runs.load(Ordering::SeqCst), 2);
    // Only the real runs were spent.
    let spent = budget::spent(&h.root(), Some("fake"), &budget::today());
    assert!((spent - 0.08).abs() < 1e-9, "{spent}");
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
    let id = h.submit(Request::new(Kind::Image, "fake", "never done"), false).unwrap();
    until("running", || h.job(id).unwrap().state == JobState::Running);
    assert!(h.cancel(id).unwrap());
    assert!(h.wait(id, WAIT));
    assert_eq!(h.job(id).unwrap().state, JobState::Cancelled);
    let left = std::fs::read_dir(t.path("ai/cache/image"))
        .map(|d| d.count())
        .unwrap_or(0);
    assert_eq!(left, 0, "partial files remain");
    // Nothing was spent, and a finished job cannot be cancelled again.
    assert_eq!(budget::spent(&h.root(), None, "20"), 0.0);
    assert!(!h.cancel(id).unwrap());
}

#[test]
fn a_local_provider_runs_one_job_at_a_time() {
    let t = Temp::new("slots");
    let h = hub(&t);
    let (p, gate) = FakeProvider::new("local", Privacy::Local).gated();
    h.add_provider(Arc::new(p));
    let a = h.submit(Request::new(Kind::Speech, "local", "one"), false).unwrap();
    let b = h.submit(Request::new(Kind::Speech, "local", "two"), false).unwrap();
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
    let id = h.submit(Request::new(Kind::Image, "fake", "x"), false).unwrap();
    assert!(h.wait(id, WAIT));
    let job = h.job(id).unwrap();
    assert_eq!(job.state, JobState::Failed);
    assert_eq!(job.error.unwrap().0, "ai.quota");
    assert_eq!(budget::spent(&h.root(), None, "20"), 0.0);
}

#[test]
fn disc_pixels_may_go_to_the_cloud_and_nothing_else_of_the_disc() {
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
    let id = h.submit(pixels, false).unwrap();
    assert!(h.wait(id, WAIT));
    let rec = &h.job(id).unwrap().provenance.unwrap()["inputs"][0];
    assert_eq!(rec["origin"], "disc");
    assert_eq!(rec["sha256"], cache::sha256_hex(b"png"));

    let mut audio = Request::new(Kind::Sfx, "cloud", "match");
    audio.inputs.push(input(&wav, Media::Audio));
    let e = h.submit(audio.clone(), false).unwrap_err();
    assert_eq!(e.code(), "ai.disc_upload");
    // The same request on a local provider is allowed.
    audio.provider = "local".into();
    let id = h.submit(audio, false).unwrap();
    assert!(h.wait(id, WAIT));

    // A cloned voice never leaves the machine, whatever its inputs.
    let mut voice = Request::new(Kind::Speech, "cloud", "line");
    voice.voice_clone = true;
    assert_eq!(h.submit(voice.clone(), true).unwrap_err().code(), "ai.disc_upload");
    assert_eq!(h.estimate(&voice).unwrap_err().code(), "ai.disc_upload");
    voice.provider = "local".into();
    assert!(h.submit(voice, false).is_ok());
}

#[test]
fn a_cloud_provider_without_its_key_is_refused_without_naming_a_key() {
    let t = Temp::new("keys");
    let h = hub(&t);
    h.add_provider(Arc::new(
        FakeProvider::new("fake", Privacy::Cloud).with_key(keys::FISH),
    ));
    let e = h.submit(Request::new(Kind::Speech, "fake", "x"), false).unwrap_err();
    assert_eq!(e.code(), "ai.no_key");
    assert!(e.message().contains(keys::FISH));
    let store = MemKeys::with(keys::FISH, "sk-secret-value");
    assert!(store.present(keys::FISH));
    h.set_keys(Arc::new(store));
    let id = h.submit(Request::new(Kind::Speech, "fake", "x"), false).unwrap();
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
        h.submit(Request::new(Kind::Image, "nope", "x"), false).unwrap_err().code(),
        "ai.no_provider"
    );
    assert_eq!(Kind::parse("sfx"), Some(Kind::Sfx));
    assert_eq!(Kind::parse("video"), None);
}

#[test]
fn the_budget_stops_a_job_over_the_cap_unless_confirmed() {
    let t = Temp::new("budget");
    let h = hub(&t);
    h.add_provider(Arc::new(FakeProvider::new("fake", Privacy::Cloud).costing(4.0)));
    budget::set_cap(&h.root(), "fake", 10.0).unwrap();
    let ask = |prompt: &str| Request::new(Kind::Image, "fake", prompt);
    for prompt in ["a", "b"] {
        let id = h.submit(ask(prompt), false).unwrap();
        assert!(h.wait(id, WAIT));
    }
    // $8 of $10 spent: a third at $4 passes the cap.
    let e = h.submit(ask("c"), false).unwrap_err();
    assert_eq!(e.code(), "ai.over_budget");
    let id = h.submit(ask("c"), true).unwrap();
    assert!(h.wait(id, WAIT));
    let month = &budget::today()[..7];
    assert!((budget::spent(&h.root(), Some("fake"), month) - 12.0).abs() < 1e-9);
    assert_eq!(budget::spent(&h.root(), Some("other"), month), 0.0);
    assert_eq!(budget::cap(&h.root(), "other"), budget::DEFAULT_CAP_USD);
}

#[test]
fn the_cap_counts_the_month_and_the_ledger_sorts_days() {
    assert_eq!(budget::day_of(0), "1970-01-01");
    assert_eq!(budget::day_of(1_700_000_000), "2023-11-14");
    assert_eq!(budget::day_of(1_709_164_800), "2024-02-29");
    let t = Temp::new("months");
    let root = t.path("ai");
    for (day, usd) in [("2026-10-31", 40.0), ("2026-11-01", 5.0), ("2026-11-29", 6.0)] {
        budget::record(
            &root,
            &budget::Entry {
                t: 0,
                day: day.into(),
                provider: "p".into(),
                kind: "image".into(),
                usd,
                job: 1,
            },
        )
        .unwrap();
    }
    assert_eq!(budget::spent(&root, Some("p"), "2026-11"), 11.0);
    assert_eq!(budget::spent(&root, Some("p"), "2026-11-29"), 6.0);
    // October's spend is not November's.
    assert!(budget::gate(&root, "p", 30.0, false, "2026-11-29").is_ok());
    assert!(budget::gate(&root, "p", 40.0, false, "2026-11-29").is_err());
    assert!(budget::gate(&root, "p", 40.0, true, "2026-11-29").is_ok());
    assert_eq!(budget::price("openai", "gpt-image-1", "medium"), Some(0.04));
}

#[test]
fn accept_copies_the_output_with_provenance_beside_it() {
    let t = Temp::new("accept");
    let h = hub(&t);
    h.add_provider(Arc::new(FakeProvider::new("fake", Privacy::Cloud)));
    let id = h.submit(Request::new(Kind::Image, "fake", "badge"), false).unwrap();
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
        let id = h.submit(req, false).unwrap();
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
