//! The `ai.*` methods over the fake provider: no test touches the network,
//! the Keychain or a real model.

use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::ai::keys::{self, MemKeys};
use crate::ai::provider::{Kind, Privacy, Request};
use crate::ai::providers::fake::FakeProvider;
use crate::assistant::connect::{self, Links, Standing};
use crate::assistant::conversation::Choice;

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
        .submit(Request::new(Kind::Image, "fake", "a round blue badge"))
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
fn automation_refuses_disc_files_and_cloud_voice_clones() {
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
    for (provider, path, media) in [("cloud", &png, "pixels"), ("local", &wav, "audio")] {
        let r = api.call(&mut app, "ai.generate", with(provider, path, media));
        assert_eq!(error_name(r), (code::REFUSED, "ai.disc_upload".to_owned()));
    }
    let voice = json!({"kind": "speech", "provider": "cloud", "prompt": "x", "voice_clone": true});
    assert_eq!(error_name(api.call(&mut app, "ai.generate", voice.clone())).1, "ai.disc_upload");
    assert_eq!(error_name(api.call(&mut app, "ai.estimate", voice)).1, "ai.disc_upload");
    assert!(app.ai.wait_idle(WAIT));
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
    assert!(before.get("chat").is_none(), "no text provider");
    // Generating without the key says which service to add it to.
    let r = api.call(&mut app, "ai.generate", json!({"kind": "speech", "provider": "fish", "prompt": "x"}));
    assert_eq!(error_name(r).1, "ai.no_key");

    app.ai.set_keys(Arc::new(MemKeys::with(keys::FISH, "sk-never-shown")));
    let after = call(&mut api, &mut app, "ai.providers", Value::Null);
    assert_eq!(after["providers"][0]["key_present"], true);
    assert!(!after.to_string().contains("sk-never-shown"));
}

#[test]
fn usage_has_the_plan_of_each_connected_agent() {
    let t = Temp::new("ai-usage");
    let (mut api, mut app) = (Api::new(), App::default());
    prepare(&mut app, &t);
    app.assistant.links = Links::posed(&[
        (Choice::ALL[0], Standing::Ready(connect::SIGNED_IN)),
        (Choice::ALL[1], Standing::Ready(connect::KEYED)),
        (Choice::OLLAMA, Standing::SignedOut),
    ]);
    let said = call(&mut api, &mut app, "ai.usage", Value::Null);
    let agents = said["agents"].as_array().unwrap();
    assert_eq!(agents.iter().map(|a| a["id"].as_str().unwrap()).collect::<Vec<_>>(), ["claude", "codex"]);
    let (claude, openai) = (&agents[0], &agents[1]);
    assert_eq!((claude["account"].as_str(), claude["standing"].as_str(), claude["state"].as_str()), (Some("Claude"), Some("Signed in"), Some("read")));
    assert!(claude["why"].is_null() && claude["read"].is_u64());
    let week = &claude["meters"][1];
    assert_eq!((week["name"].as_str(), week["percent"].as_f64(), week["level"].as_str()), (Some("This week"), Some(62.0), Some("fine")));
    assert!(week["resets"].is_u64());
    assert_eq!((openai["account"].as_str(), openai["state"].as_str()), (Some("OpenAI"), Some("none")));
    assert!(openai["meters"].as_array().unwrap().is_empty());
    assert!(openai["why"].as_str().unwrap().starts_with("A key has no plan"));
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
