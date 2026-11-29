//! The `ai.*` methods over the fake provider: no test touches the network,
//! the Keychain or a real model.

use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::ai::keys::{self, MemKeys};
use crate::ai::provider::{Kind, Privacy, Request};
use crate::ai::providers::fake::FakeProvider;

const WAIT: Duration = Duration::from_secs(20);

fn prepare(app: &mut App, t: &Temp) {
    app.ai.set_root(t.path("data/ai"));
    app.ai.set_keys(Arc::new(MemKeys::default()));
}

/// The setup the every-method test uses: the fake cloud provider and one
/// finished job, id 1.
pub(super) fn setup(app: &mut App, t: &Temp) {
    prepare(app, t);
    app.ai
        .add_provider(Arc::new(FakeProvider::new("fake", Privacy::Cloud)));
    let id = app
        .ai
        .submit(Request::new(Kind::Image, "fake", "a round blue badge"), false)
        .unwrap();
    assert!(app.ai.wait(id, WAIT));
}

fn gen_params(prompt: &str) -> Value {
    json!({"kind": "image", "provider": "fake", "prompt": prompt})
}

fn error_name(r: Reply) -> (i64, String) {
    match r {
        Ok(v) => panic!("expected an error, got {v}"),
        Err(e) => (e.code, e.data.unwrap()["error"].as_str().unwrap().to_owned()),
    }
}

#[test]
fn a_job_is_made_read_accepted_and_traced() {
    let t = Temp::new("ai-job");
    let mut app = app(&t);
    let mut api = Api::new();
    prepare(&mut app, &t);
    app.ai
        .add_provider(Arc::new(FakeProvider::new("fake", Privacy::Cloud)));
    let est = call(&mut api, &mut app, "ai.estimate", gen_params("badge"));
    assert_eq!(est["cached"], false);
    assert!((est["usd"].as_f64().unwrap() - 0.04).abs() < 1e-9);

    let started = call(&mut api, &mut app, "ai.generate", gen_params("badge"));
    let id = started["id"].as_u64().unwrap();
    assert!(app.ai.wait(id, WAIT));
    let job = call(&mut api, &mut app, "ai.job", json!({"id": id}));
    assert_eq!(job["state"], "done");
    assert_eq!(job["provider"], "fake");
    assert_eq!(job["cached"], false);
    assert_eq!(job["provenance"]["prompt"], "badge");
    let out = job["outputs"][0].as_str().unwrap();
    assert!(std::path::Path::new(out).is_file());
    let jobs = call(&mut api, &mut app, "ai.jobs", Value::Null);
    assert_eq!(jobs["jobs"].as_array().unwrap().len(), 1);

    // The repeat is a cache hit: done at once, free.
    let est = call(&mut api, &mut app, "ai.estimate", gen_params("badge"));
    assert_eq!(est["cached"], true);
    assert_eq!(est["usd"], 0.0);
    let again = call(&mut api, &mut app, "ai.generate", gen_params("badge"));
    assert_eq!((again["state"].clone(), again["cached"].clone()), (json!("done"), json!(true)));

    // Accepting writes the asset and its provenance beside it.
    let dest = t.path("out/badge.png");
    let r = call(
        &mut api,
        &mut app,
        "ai.accept",
        json!({"id": id, "dest": dest.display().to_string()}),
    );
    assert_eq!(r["asset"], dest.display().to_string());
    assert!(dest.is_file());
    let rec = call(&mut api, &mut app, "ai.provenance", json!({"asset": dest.display().to_string()}));
    assert_eq!(rec["prompt"], "badge");
    assert_eq!(rec["accepted"]["asset"], "badge.png");
    let by_job = call(&mut api, &mut app, "ai.provenance", json!({"id": id}));
    assert_eq!(by_job["cache_key"], rec["cache_key"]);
}

#[test]
fn disc_audio_and_a_cloned_voice_never_go_to_a_cloud_provider() {
    let t = Temp::new("ai-policy");
    let mut app = app(&t);
    let mut api = Api::new();
    prepare(&mut app, &t);
    app.ai.add_provider(Arc::new(FakeProvider::new("cloud", Privacy::Cloud)));
    app.ai.add_provider(Arc::new(FakeProvider::new("local", Privacy::Local)));
    let wav = t.path("line.wav");
    let png = t.path("tex.png");
    std::fs::write(&wav, b"wav").unwrap();
    std::fs::write(&png, b"png").unwrap();
    let with = |provider: &str, path: &std::path::Path, media: &str| {
        json!({"kind": "sfx", "provider": provider, "prompt": "x",
               "inputs": [{"path": path.display().to_string(), "origin": "disc", "media": media}]})
    };
    let r = api.call(&mut app, "ai.generate", with("cloud", &wav, "audio"));
    assert_eq!(error_name(r), (code::REFUSED, "ai.disc_upload".to_owned()));
    // Disc pixels may go; the same audio stays local.
    call(&mut api, &mut app, "ai.generate", with("cloud", &png, "pixels"));
    call(&mut api, &mut app, "ai.generate", with("local", &wav, "audio"));
    let voice = json!({"kind": "speech", "provider": "cloud", "prompt": "x", "voice_clone": true});
    let mut confirmed = voice.clone();
    confirmed["confirm"] = json!(true);
    assert_eq!(error_name(api.call(&mut app, "ai.generate", confirmed)).1, "ai.disc_upload");
    assert_eq!(error_name(api.call(&mut app, "ai.estimate", voice)).1, "ai.disc_upload");
    assert!(app.ai.wait_idle(WAIT));
}

#[test]
fn the_monthly_cap_stops_a_job_unless_confirmed() {
    let t = Temp::new("ai-budget");
    let mut app = app(&t);
    let mut api = Api::new();
    prepare(&mut app, &t);
    app.ai
        .add_provider(Arc::new(FakeProvider::new("fake", Privacy::Cloud).costing(4.0)));
    call(&mut api, &mut app, "ai.budget.set", json!({"provider": "fake", "cap_usd": 5.0}));
    let first = call(&mut api, &mut app, "ai.generate", gen_params("a"));
    assert!(app.ai.wait(first["id"].as_u64().unwrap(), WAIT));
    let r = api.call(&mut app, "ai.generate", gen_params("b"));
    assert_eq!(error_name(r), (code::REFUSED, "ai.over_budget".to_owned()));
    let mut confirmed = gen_params("b");
    confirmed["confirm"] = json!(true);
    let second = call(&mut api, &mut app, "ai.generate", confirmed);
    assert!(app.ai.wait(second["id"].as_u64().unwrap(), WAIT));
    let b = call(&mut api, &mut app, "ai.budget", Value::Null);
    let row = &b["providers"][0];
    assert_eq!(row["id"], "fake");
    assert_eq!(row["cap_usd"], 5.0);
    assert!((row["spent_month_usd"].as_f64().unwrap() - 8.0).abs() < 1e-9);
    assert!((b["total_month_usd"].as_f64().unwrap() - 8.0).abs() < 1e-9);
    let e = api
        .call(&mut app, "ai.budget.set", json!({"provider": "fake", "cap_usd": -1}))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}

#[test]
fn a_running_job_is_cancelled_and_its_files_removed() {
    let t = Temp::new("ai-cancel");
    let mut app = app(&t);
    let mut api = Api::new();
    prepare(&mut app, &t);
    let (p, _gate) = FakeProvider::new("fake", Privacy::Cloud).gated();
    app.ai.add_provider(Arc::new(p));
    let id = call(&mut api, &mut app, "ai.generate", gen_params("held"))["id"]
        .as_u64()
        .unwrap();
    let r = call(&mut api, &mut app, "ai.cancel", json!({"id": id}));
    assert_eq!(r["cancelling"], true);
    assert!(app.ai.wait(id, WAIT));
    let job = call(&mut api, &mut app, "ai.job", json!({"id": id}));
    assert_eq!(job["state"], "cancelled");
    assert_eq!(job["outputs"], json!([]));
    let again = call(&mut api, &mut app, "ai.cancel", json!({"id": id}));
    assert_eq!(again["cancelling"], false);
    assert!(
        std::fs::read_dir(t.path("data/ai/cache/image"))
            .map(|d| d.count())
            .unwrap_or(0)
            == 0
    );
}

#[test]
fn providers_say_whether_a_key_is_there_and_never_what_it_is() {
    let t = Temp::new("ai-providers");
    let mut app = app(&t);
    let mut api = Api::new();
    prepare(&mut app, &t);
    app.ai.add_provider(Arc::new(
        FakeProvider::new("fish", Privacy::Cloud).with_key(keys::FISH),
    ));
    app.ai.add_provider(Arc::new(FakeProvider::new("here", Privacy::Local)));
    let before = call(&mut api, &mut app, "ai.providers", Value::Null);
    let fish = &before["providers"][0];
    assert_eq!(fish["id"], "fish");
    assert_eq!(fish["privacy"], "cloud");
    assert_eq!(fish["key_service"], "fishaudio");
    assert_eq!(fish["key_present"], false);
    assert_eq!(before["providers"][1]["privacy"], "local");
    assert_eq!(before["providers"][1]["key_present"], false);
    assert_eq!(before["chat"][0]["id"], "openai");
    assert_eq!(before["chat"][0]["key_service"], "openai");
    // Generating without the key says which service to add it to.
    let r = api.call(&mut app, "ai.generate", json!({"kind": "speech", "provider": "fish", "prompt": "x"}));
    assert_eq!(error_name(r).1, "ai.no_key");

    app.ai.set_keys(Arc::new(MemKeys::with(keys::FISH, "sk-never-shown")));
    let after = call(&mut api, &mut app, "ai.providers", Value::Null);
    assert_eq!(after["providers"][0]["key_present"], true);
    assert!(!after.to_string().contains("sk-never-shown"));
}

#[test]
fn bad_requests_are_named() {
    let t = Temp::new("ai-bad");
    let mut app = app(&t);
    let mut api = Api::new();
    prepare(&mut app, &t);
    app.ai.add_provider(Arc::new(FakeProvider::new("fake", Privacy::Cloud)));
    for (method, params) in [
        ("ai.generate", json!({"kind": "video", "provider": "fake", "prompt": "x"})),
        ("ai.generate", json!({"kind": "image", "provider": "nope", "prompt": "x"})),
        ("ai.generate", json!({"kind": "image", "provider": "fake", "prompt": "x", "inputs": [{"path": "/no/such.png"}]})),
        ("ai.generate", json!({"kind": "image", "provider": "fake", "prompt": "x", "params": 3})),
        ("ai.generate", json!({"kind": "image", "provider": "fake", "prompt": "x", "colour": "red"})),
        ("ai.job", json!({"id": 99})),
        ("ai.cancel", json!({"id": 99})),
        ("ai.accept", json!({"id": 99, "dest": "/tmp/x.png"})),
        ("ai.provenance", json!({})),
        ("ai.provenance", json!({"id": 1, "asset": "/tmp/x"})),
    ] {
        let e = api.call(&mut app, method, params.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{method} {params}: {e}");
    }
}
