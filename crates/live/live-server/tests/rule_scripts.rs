//! Game types (docs/live/live-server/api/live-api-rules.md "Game types"): check,
//! run and the built-ins are public and rate-limited; an account publishes
//! a game type that verifies, and only its first publisher publishes the
//! hash again; anyone reads it back, its IR, its presets' variants and an
//! author's list (unlisted ones to its author only); its author deletes
//! it; anyone makes a file of one not published; a second server on the
//! log reads the same. Run with
//! the server's own timers and with none (the Worker's Durable Object).
use crate::common::*;
use axum::{http::Method, http::StatusCode};
use live_proto::lxm;
use live_server::app::Timers;
use live_server::store::{MemoryStore, Store};
use serde_json::{Value, json};
use std::sync::Arc;

#[path = "support/variant_scripts.rs"]
pub(crate) mod scripts;

const BROKEN: &str = "rules \"Broken\" 1\ntype slayer\non kill(v, k) {\n    score(k, )\n}\n";

async fn post(h: &Harness, path: &str, body: Value, headers: &[(&str, String)]) -> Resp {
    let mut all = vec![("content-type", "application/json".to_string())];
    all.extend(headers.iter().cloned());
    h.call(Method::POST, path, &all, body.to_string()).await
}

#[tokio::test]
async fn check_reports_the_hash_the_budget_and_errors_with_places() {
    let h = harness().await;
    let r = post(&h, "/v1/game-types/check", json!({"source": rules::builtin::SLAYER}), &[]).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    let v = r.json();
    assert_eq!(v["ok"], true);
    assert_eq!(v["name"], "Slayer");
    let want = rules::compile(rules::builtin::SLAYER).unwrap().id().to_string();
    assert_eq!(v["hash"], want);
    assert_eq!(v["report"]["handlers"][0]["event"], "kill");
    assert!(v["report"]["worst_tick_ops"].as_u64().unwrap() > 0);
    assert_eq!(v["report"]["budget"], rules::vm::TICK_BUDGET);
    assert_eq!(v["report"]["ir_limit"], rules::ir::MAX_IR_BYTES);
    assert_eq!(v["report"]["slots"][0]["scope"], "global");
    assert_eq!(v["report"]["capabilities"], json!([]));
    // Slayer needs nothing of a map.
    assert_eq!(v["report"]["labels"], json!([]));
    assert_eq!(v["report"]["minimal"], json!([]));

    let r = post(&h, "/v1/game-types/check", json!({"source": BROKEN}), &[]).await;
    assert_eq!(r.status, StatusCode::OK);
    let v = r.json();
    assert_eq!(v["ok"], false);
    assert_eq!(v["errors"][0]["line"], 4);
    assert!(v["report"].is_null());

    let caps = "rules \"T\" 1\ntype slayer\nteams 2\nrequires player.team\non spawn(p) { set_team(p, team 1) }\n";
    let v = post(&h, "/v1/game-types/check", json!({"source": caps}), &[]).await.json();
    assert_eq!(v["report"]["capabilities"][0]["name"], "player.team");
    assert_eq!(v["report"]["capabilities"][0]["words"], "moves players between teams");
    assert_eq!(v["report"]["unhostable"], json!(["set_team"]));

    let big = "x".repeat(live_proto::rules::MAX_SOURCE + 1);
    let r = post(&h, "/v1/game-types/check", json!({"source": big}), &[]).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", r.error());
    let r = post(&h, "/v1/game-types/check", json!({"src": "x"}), &[]).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn run_traces_a_scenario_on_the_fake_game() {
    let h = harness().await;
    let scenario = json!({
        "players": [{"slot": 0, "team": 0}, {"slot": 1, "team": 1}],
        "seed": 7,
        "round_time": 100,
        "ticks": 30,
        "timeline": [
            {"tick": 3, "events": [{"type": "kill", "victim": 1, "killer": 0}]},
            {"tick": 9, "events": [{"type": "kill", "victim": 0, "killer": 0}, {"type": "spawn", "player": 1}]},
        ],
    });
    let body = json!({"source": rules::builtin::SLAYER, "scenario": scenario});
    let r = post(&h, "/v1/game-types/run", body.clone(), &[]).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    let v = r.json();
    assert_eq!(v["ok"], true);
    let ticks: Vec<u64> = v["ticks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["tick"].as_u64().unwrap())
        .collect();
    assert_eq!(ticks, [3, 9]);
    assert_eq!(v["ticks"][0]["ran"], json!(["kill"]));
    assert_eq!(
        v["ticks"][0]["calls"][0],
        json!({"entry": "score", "args": ["player 0", "1"]})
    );
    assert_eq!(v["ticks"][1]["calls"][0]["args"], json!(["player 0", "-1"]));
    assert_eq!(v["last_tick"], 30);
    assert_eq!(v["scores"], json!([{"slot": 0, "score": 0}, {"slot": 1, "score": 0}]));
    // The same request, the same trace.
    assert_eq!(post(&h, "/v1/game-types/run", body, &[]).await.json(), v);

    // A map the script has no requirement of runs, under either name, with
    // the things' classes; one with an unknown field or class is refused.
    for key in ["map", "labelled"] {
        let mut with = scenario.clone();
        with[key] = json!([{"label": "hill", "object": 40, "number": 0, "class": "volume"}]);
        let r = post(&h, "/v1/game-types/run", json!({"source": rules::builtin::SLAYER, "scenario": with}), &[]).await;
        assert_eq!(r.status, StatusCode::OK, "{key}: {}", r.error());
        assert_eq!(r.json()["ok"], true);
    }
    let mut bad = scenario.clone();
    bad["map"] = json!([{"label": "hill", "object": 40, "class": "wall"}]);
    let r = post(&h, "/v1/game-types/run", json!({"source": rules::builtin::SLAYER, "scenario": bad}), &[]).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.error());

    let r = post(
        &h,
        "/v1/game-types/run",
        json!({"source": BROKEN, "scenario": {}}),
        &[],
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json()["ok"], false);
    assert_eq!(r.json()["errors"][0]["line"], 4);

    for bad in [
        json!({"ticks": 36_001}),
        json!({"players": [{"slot": 16}]}),
        json!({"ticks": 5, "timeline": [{"tick": 6, "events": [{"type": "round_end"}]}]}),
        json!({"timeline": [{"tick": 1, "events": [{"type": "fly"}]}]}),
    ] {
        let r = post(
            &h,
            "/v1/game-types/run",
            json!({"source": rules::builtin::SLAYER, "scenario": bad}),
            &[],
        )
        .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}: {}", r.error());
    }
}

#[tokio::test]
async fn builtins_are_listed_with_their_source() {
    let h = harness().await;
    let r = h.get("/v1/game-types/builtin").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    let v = r.json();
    let items = v["items"].as_array().expect("items");
    let examples = rules::builtin::examples();
    assert_eq!(items.len(), rules::builtin::ALL.len() + examples.len());
    let slayer = items.iter().find(|i| i["name"] == "Slayer").expect("Slayer is listed");
    assert_eq!(slayer["engine"], 2);
    assert_eq!(slayer["source"], rules::builtin::SLAYER);
    assert_eq!(slayer["example"], false);
    // The ports first, then each example by key, with its carrier.
    let first_example = items.iter().position(|i| i["example"] == true).unwrap();
    assert_eq!(first_example, rules::builtin::ALL.len());
    for (key, source) in examples {
        let item = items.iter().find(|i| i["key"] == *key).expect("each example is listed");
        assert_eq!(item["source"], *source);
        let ir = rules::compile(source).unwrap();
        assert_eq!(item["engine"], ir.header.engine());
        assert_eq!(item["name"], ir.header.name.as_str());
        assert_eq!(item["hash"], ir.id().to_string());
    }
}

const IDE_SRC: &str = "rules \"T\" 1\ntype slayer\noption points: int 1..5 = 1\non kill(victim, killer) {\n    score(killer, points)\n    \n}\n";

async fn ide(h: &Harness, body: Value) -> Value {
    let r = post(h, "/v1/game-types/ide", body, &[]).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    r.json()
}

#[tokio::test]
async fn ide_answers_each_op_in_lsp_shapes() {
    let h = harness().await;
    let src = IDE_SRC;

    let v = ide(&h, json!({"source": src, "op": "complete", "line": 5, "character": 4})).await;
    let items = v.as_array().expect("an array of items");
    let score = items.iter().find(|i| i["label"] == "score").expect("score");
    assert_eq!(score["kind"], 3);
    assert_eq!(score["insertTextFormat"], 2);
    assert_eq!(score["insertText"], "score(${1:player}, ${2:int})");
    assert_eq!(score["documentation"]["kind"], "markdown");
    assert!(score["detail"].as_str().unwrap().starts_with("score("));
    assert!(items.iter().any(|i| i["label"] == "victim"));

    let v = ide(&h, json!({"source": src, "op": "hover", "line": 4, "character": 6})).await;
    assert_eq!(v["contents"]["kind"], "markdown");
    assert!(v["contents"]["value"].as_str().unwrap().contains("score(player, int)"));
    assert_eq!(v["range"]["start"], json!({"line": 4, "character": 4}));
    assert_eq!(v["range"]["end"], json!({"line": 4, "character": 9}));
    let v = ide(&h, json!({"source": src, "op": "hover", "line": 5, "character": 0})).await;
    assert!(v.is_null());

    let v = ide(&h, json!({"source": src, "op": "signature", "line": 4, "character": 18})).await;
    assert_eq!(v["signatures"][0]["label"], "score(player, int)");
    assert_eq!(v["signatures"][0]["parameters"], json!([{"label": "player"}, {"label": "int"}]));
    assert_eq!(v["activeSignature"], 0);
    assert_eq!(v["activeParameter"], 1);

    let v = ide(&h, json!({"source": src, "op": "definition", "line": 4, "character": 20})).await;
    assert_eq!(
        v,
        json!([{"range": {"start": {"line": 2, "character": 7}, "end": {"line": 2, "character": 13}}}])
    );
    let v = ide(&h, json!({"source": src, "op": "references", "line": 4, "character": 11})).await;
    let lines: Vec<u64> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["range"]["start"]["line"].as_u64().unwrap())
        .collect();
    assert_eq!(lines, [3, 4]);

    let v = ide(&h, json!({"source": src, "op": "tokens"})).await;
    assert_eq!(v["legend"], json!(rules::ide::LEGEND));
    assert_eq!(
        v["data"][0],
        json!({"line": 0, "start": 0, "length": 5, "type": 0, "typeName": "keyword"})
    );

    let v = ide(&h, json!({"source": src, "op": "symbols"})).await;
    let names: Vec<&str> = v.as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["T", "points", "on kill"]);
    assert!(v[2].get("selectionRange").is_some());

    let messy = "rules \"T\" 1\ntype slayer\non kill(v,k){score(k,1)}\n";
    let v = ide(&h, json!({"source": messy, "op": "format"})).await;
    assert_eq!(
        v,
        json!({"text": "rules \"T\" 1\ntype slayer\non kill(v, k) {\n    score(k, 1)\n}\n"})
    );
    // Source that does not parse is not formatted.
    let v = ide(&h, json!({"source": "rules \"T\" 1\non tick {\n", "op": "format"})).await;
    assert!(v["error"].as_str().unwrap().starts_with("3:1:"), "{v}");
    assert_eq!(v["line"], 3);
    assert!(v.get("text").is_none());

    let v = ide(&h, json!({"source": BROKEN, "op": "diagnostics"})).await;
    assert_eq!(v[0]["severity"], 1);
    assert_eq!(v[0]["range"]["start"]["line"], 3);

    // `killer` may be none: a quick fix at the use, as a code action.
    let v = ide(&h, json!({"source": src, "op": "actions", "line": 4, "character": 12})).await;
    let actions = v.as_array().expect("an array of actions");
    assert!(!actions.is_empty(), "{v}");
    assert!(actions.iter().all(|a| a["kind"] == "quickfix" && a["diagnostic"]["code"] == "null.arg"), "{v}");
    assert!(actions[0]["edits"][0].get("newText").is_some(), "{v}");
    let v = ide(
        &h,
        json!({"source": src, "op": "actions", "line": 0, "character": 0, "end_line": 0, "end_character": 3}),
    )
    .await;
    assert_eq!(v, json!([]));

    // Renaming the option edits its declaration and its use.
    let v = ide(&h, json!({"source": src, "op": "rename", "line": 2, "character": 8, "new_name": "pts"})).await;
    let lines: Vec<u64> = v["edits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            assert_eq!(e["newText"], "pts");
            e["range"]["start"]["line"].as_u64().unwrap()
        })
        .collect();
    assert_eq!(lines, [2, 4]);

    // The place is required where an op reads one; an unknown op and an
    // unknown field are refused. A fresh server: the calls above spent
    // most of the route's rate.
    let h = harness().await;
    for bad in [
        json!({"source": src, "op": "hover"}),
        json!({"source": src, "op": "rename", "line": 2, "character": 8}),
        json!({"source": src, "op": "rename", "line": 2, "character": 8, "new_name": "on"}),
        json!({"source": src, "op": "actions", "line": 0, "character": 0, "end_line": 1}),
        json!({"source": src, "op": "inlay", "line": 0, "character": 0}),
        json!({"source": src, "op": "tokens", "extra": 1}),
        json!({"op": "tokens"}),
    ] {
        let r = post(&h, "/v1/game-types/ide", bad.clone(), &[]).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}: {}", r.error());
    }
    let big = "x".repeat(live_proto::rules::MAX_SOURCE + 1);
    let r = post(&h, "/v1/game-types/ide", json!({"source": big, "op": "tokens"}), &[]).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);

    let r = h.call(Method::GET, "/v1/game-types/ide/legend", &[], "").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json(), json!({"legend": rules::ide::LEGEND}));
}

#[tokio::test]
async fn ide_requests_are_rate_limited_apart_from_checks() {
    let h = harness().await;
    let mut limited = false;
    for _ in 0..(live_server::rule_scripts::RATE.1 + 5) {
        let r = post(&h, "/v1/game-types/ide", json!({"source": "x", "op": "tokens"}), &[]).await;
        if r.status == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
        assert_eq!(r.status, StatusCode::OK);
    }
    assert!(limited, "the burst runs out");
    // A check still has its own bucket.
    let r = post(&h, "/v1/game-types/check", json!({"source": "x"}), &[]).await;
    assert_eq!(r.status, StatusCode::OK);
}

#[tokio::test]
async fn checks_are_rate_limited_per_client() {
    let h = harness().await;
    let mut limited = false;
    for _ in 0..(live_server::rule_scripts::RATE.1 + 5) {
        let r = post(&h, "/v1/game-types/check", json!({"source": "x"}), &[]).await;
        if r.status == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
        assert_eq!(r.status, StatusCode::OK);
    }
    assert!(limited, "the burst runs out");
}

async fn save(h: &Harness, who: Option<&User>, source: &str) -> Resp {
    let headers: Vec<_> = who
        .map(|u| h.bearer(u, lxm::CONTENT_WRITE))
        .into_iter()
        .collect();
    post(h, "/v1/game-types", json!({"source": source}), &headers).await
}

async fn flow(timers: Timers) {
    let store: Arc<dyn Store> = Arc::new(MemoryStore::new());
    let h = start_with(store.clone(), live_server::Policy::default(), timers).await;
    let me = h.create("Scripter").await;
    let other = h.create("Other").await;
    let hash = rules::compile(rules::builtin::SLAYER).unwrap().id().to_string();

    assert_eq!(
        save(&h, None, rules::builtin::SLAYER).await.status,
        StatusCode::UNAUTHORIZED
    );
    let r = save(&h, Some(&me), BROKEN).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.error());

    let r = save(&h, Some(&me), rules::builtin::SLAYER).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.error());
    let v = r.json();
    assert_eq!(v["saved"], true);
    assert_eq!(v["script"]["hash"], hash);
    assert_eq!(v["script"]["gamertag"], "Scripter");
    // The same hash again, by anyone, saves nothing.
    let r = save(&h, Some(&other), rules::builtin::SLAYER).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    assert_eq!(r.json()["saved"], false);
    assert_eq!(r.json()["script"]["gamertag"], "Scripter");

    // Nobody posts the event by hand.
    let forged = h.event(
        &me,
        &live_proto::rules::stream(&"ab".repeat(32)),
        live_proto::rules::RULES_SAVED,
        json!({"hash": "ab".repeat(32), "name": "X", "version": 1, "author": me.xuid, "source": ""}),
    );
    assert_eq!(h.post_event(&me, forged).await.status, StatusCode::FORBIDDEN);

    for h in [&h, &start_with(store.clone(), live_server::Policy::default(), timers).await] {
        let r = h.get(&format!("/v1/game-types/{hash}")).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.error());
        assert_eq!(r.json()["source"], rules::builtin::SLAYER);
        assert_eq!(r.json()["name"], "Slayer");

        // Its own variant: the script's record, named by it, its author in.
        let r = h.get(&format!("/v1/game-types/{hash}/h2variant")).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.error());
        assert!(r.headers["content-disposition"].to_str().unwrap().contains("Slayer.h2variant"));
        let b = variants::portable::read(std::str::from_utf8(&r.body).unwrap()).unwrap();
        let ir = rules::compile(rules::builtin::SLAYER).unwrap();
        let mut want = variants::portable::from_script(&ir, Some(rules::builtin::SLAYER), &[]).unwrap();
        want.author = Some(variants::portable::Author { xuid: me.xuid.to_string(), gamertag: "Scripter".into() });
        assert_eq!(b, want);
        assert_eq!(h.get(&format!("/v1/game-types/{hash}/ir")).await.status, StatusCode::NOT_FOUND);

        for author in ["Scripter".to_string(), me.xuid.to_string()] {
            let r = h.get(&format!("/v1/game-types?author={author}")).await;
            assert_eq!(r.status, StatusCode::OK, "{}", r.error());
            assert_eq!(r.json()["items"][0]["hash"], hash);
        }
        let r = h.get("/v1/game-types?author=Other").await;
        assert_eq!(r.json()["items"], json!([]));
        assert_eq!(h.get("/v1/game-types?author=Nobody").await.status, StatusCode::NOT_FOUND);
        assert_eq!(h.get("/v1/game-types").await.status, StatusCode::BAD_REQUEST);
        assert_eq!(
            h.get(&format!("/v1/game-types/{}", "cd".repeat(32))).await.status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(h.get("/v1/game-types/nope").await.status, StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn saving_with_the_servers_own_timers() {
    flow(Timers::Spawned).await;
}

#[tokio::test]
async fn saving_with_no_timers() {
    flow(Timers::Driven).await;
}

#[tokio::test]
async fn simulate_plays_a_generated_match_and_sums_up_a_batch() {
    let h = harness().await;
    let body = json!({"source": rules::builtin::SLAYER, "players": 8, "teams": 2, "seed": 5, "matches": 6});
    let r = post(&h, "/v1/game-types/simulate", body.clone(), &[]).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    let v = r.json();
    assert_eq!(v["ok"], true);
    assert_eq!(v["teams"], 2);
    assert_eq!(v["summary"]["asked"], 6);
    assert_eq!(v["summary"]["ran"], 6);
    assert_eq!(v["summary"]["budget"], rules::vm::TICK_BUDGET);
    assert!(v["summary"]["worst_tick_ops"].as_u64().unwrap() > 0);
    let wins: u64 = v["summary"]["wins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["matches"].as_u64().unwrap())
        .sum();
    assert_eq!(wins, 6);
    assert_eq!(v["summary"]["wins"][0]["winner"]["kind"], "team");
    let seeds: Vec<u64> = v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["seed"].as_u64().unwrap())
        .collect();
    assert_eq!(seeds, [5, 6, 7, 8, 9, 10]);
    // The shown match is the first seed's, as a scenario and its trace.
    let m = &v["match"];
    assert_eq!(m["seed"], 5);
    assert_eq!(m["end"], v["rows"][0]["end"]);
    assert_eq!(m["winner"], v["rows"][0]["winner"]);
    assert_eq!(m["scenario"]["players"].as_array().unwrap().len(), 8);
    assert_eq!(m["scenario"]["players"][3]["unit"], 4096 + 3);
    assert_eq!(m["scenario"]["variant"]["team_play"], 1);
    assert_eq!(m["scenario"]["ticks"], m["trace"]["last_tick"]);
    let first = &m["scenario"]["timeline"][0]["events"][0];
    assert!(first["type"] == "kill" || first["type"] == "spawn", "{first}");
    assert!(m["trace"]["limit"] == "score" || m["trace"]["limit"] == "time");
    // The same request, the same answer.
    assert_eq!(post(&h, "/v1/game-types/simulate", body, &[]).await.json(), v);

    // The match's scenario runs again through `run`, to the same scores.
    let again = post(
        &h,
        "/v1/game-types/run",
        json!({"source": rules::builtin::SLAYER, "scenario": m["scenario"]}),
        &[],
    )
    .await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.error());
    assert_eq!(again.json()["scores"], m["trace"]["scores"]);
    assert_eq!(again.json()["limit"], m["trace"]["limit"]);

    // One match: no summary, the match alone.
    let v = post(
        &h,
        "/v1/game-types/simulate",
        json!({"source": rules::builtin::SLAYER, "seed": 7}),
        &[],
    )
    .await
    .json();
    assert!(v["summary"].is_null());
    assert_eq!(v["rows"], json!([]));
    assert_eq!(v["match"]["seed"], 7);
    assert_eq!(v["teams"], 0);
}

#[tokio::test]
async fn simulate_refuses_a_bad_setup_and_reports_a_script_that_does_not_build() {
    let h = harness().await;
    let r = post(&h, "/v1/game-types/simulate", json!({"source": BROKEN}), &[]).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json()["ok"], false);
    assert_eq!(r.json()["errors"][0]["line"], 4);
    for bad in [
        json!({"players": 0}),
        json!({"players": 17}),
        json!({"teams": 9}),
        json!({"matches": 0}),
        json!({"matches": 101}),
        json!({"length": 0}),
        json!({"length": 1201}),
        json!({"score_limit": 0}),
        json!({"nope": 1}),
    ] {
        let mut body = bad.clone();
        body["source"] = json!(rules::builtin::SLAYER);
        let r = post(&h, "/v1/game-types/simulate", body, &[]).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}: {}", r.error());
    }
    let big = "x".repeat(live_proto::rules::MAX_SOURCE + 1);
    let r = post(&h, "/v1/game-types/simulate", json!({"source": big}), &[]).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", r.error());
}

#[tokio::test]
async fn simulate_shares_the_workbench_bucket_and_a_batch_costs_more() {
    let h = harness().await;
    let mut batches = 0;
    let mut limited = false;
    for _ in 0..(live_server::rule_scripts::RATE.1 + 5) {
        let r = post(
            &h,
            "/v1/game-types/simulate",
            json!({"source": rules::builtin::SLAYER, "players": 2, "matches": 2, "length": 5}),
            &[],
        )
        .await;
        if r.status == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
        assert_eq!(r.status, StatusCode::OK, "{}", r.error());
        batches += 1;
    }
    assert!(limited, "the burst runs out");
    // A batch takes two of the bucket's 20.
    assert!(batches <= live_server::rule_scripts::RATE.1 / 2 + 1, "{batches}");
}

#[tokio::test]
async fn the_script_view_lists_settings_and_quick() {
    let h = harness().await;
    let r = post(&h, "/v1/game-types/check", json!({"source": scripts::DUEL}), &[]).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    let v = r.json();
    assert_eq!(v["ok"], true);
    assert_eq!(v["scoring"], "carrier");
    let ir = rules::compile(scripts::DUEL).unwrap();
    assert_eq!(v["about"], ir.header.about);
    let settings = v["settings"].as_array().unwrap();
    assert_eq!(settings.len(), ir.settings.len());
    let score = settings.iter().find(|s| s["name"] == "score_limit").unwrap();
    assert_eq!(score["value"], "15");
    assert!(!score["label"].as_str().unwrap().is_empty());
    // Value text is words: a choice is its label, not its number.
    let weapon = settings.iter().find(|s| s["name"] == "starting_weapon").unwrap();
    assert!(weapon["value"].as_str().unwrap().parse::<i32>().is_err());
    let quick = v["quick"].as_array().unwrap();
    assert_eq!(quick.len(), ir.quick.len());
    assert_eq!(quick[0], json!({"kind": "setting", "name": "score_limit", "label": score["label"]}));

    // A script that scores itself and declares no settings.
    let v = post(&h, "/v1/game-types/check", json!({"source": rules::builtin::SLAYER}), &[]).await.json();
    assert_eq!(v["scoring"], "script");
    assert!(v.get("settings").is_none());
    assert!(v.get("quick").is_none());
    // A script that does not build has none of it.
    let v = post(&h, "/v1/game-types/check", json!({"source": BROKEN}), &[]).await.json();
    for k in ["scoring", "about", "settings", "quick"] {
        assert!(v.get(k).is_none(), "{k}");
    }
}

const COUNT_UP: &str = "rules \"Count Up\" 1\ntype slayer\noption kill_points: int 1..5 = 1\non kill(victim, killer) {\n    if let k = killer {\n        score(k, kill_points)\n    }\n}\n\npreset \"Pro\" {\n    score_limit = 50\n    kill_points = 2\n}\n";

async fn publish(h: &Harness, who: &User, body: Value) -> Resp {
    post(h, "/v1/game-types", body, &[h.bearer(who, lxm::CONTENT_WRITE)]).await
}

#[tokio::test]
async fn a_game_types_presets_are_variants_its_author_publishes_again() {
    let store: Arc<dyn Store> = Arc::new(MemoryStore::new());
    let h = start_with(store.clone(), live_server::Policy::default(), Timers::Spawned).await;
    let me = h.create("Scripter").await;
    let other = h.create("Other").await;
    let hash = rules::compile(COUNT_UP).unwrap().id().to_string();

    let r = publish(&h, &me, json!({"source": COUNT_UP})).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.error());
    assert_eq!(r.json()["script"]["presets"], json!(["Pro"]));

    // A preset's variant: from_preset, its source attached, its author in.
    let r = h.get(&format!("/v1/game-types/{hash}/presets/pro/h2variant")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    assert!(r.headers["content-disposition"].to_str().unwrap().contains("Pro.h2variant"));
    let b = variants::portable::read(std::str::from_utf8(&r.body).unwrap()).unwrap();
    let c = rules::lang::diagnose(COUNT_UP);
    let mut want = variants::game_type::from_preset(c.ir.as_ref().unwrap(), Some(COUNT_UP), &c.presets[0]).unwrap();
    want.author = Some(variants::portable::Author { xuid: me.xuid.to_string(), gamertag: "Scripter".into() });
    assert_eq!(b, want);
    assert_eq!(b.script.as_ref().unwrap().hash, hash);
    let r = h.get(&format!("/v1/game-types/{hash}/presets/Nope/h2variant")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Its author publishes it again with another preset: the same hash, a
    // newer file. The same file again changes nothing.
    let more = format!("{COUNT_UP}\npreset \"Quick\" {{\n    time_limit = 300s\n}}\n");
    assert_eq!(rules::compile(&more).unwrap().id().to_string(), hash);
    let r = publish(&h, &me, json!({"source": more})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    assert_eq!(r.json()["saved"], true);
    assert_eq!(r.json()["script"]["presets"], json!(["Pro", "Quick"]));
    let r = publish(&h, &me, json!({"source": more})).await;
    assert_eq!((r.status, r.json()["saved"].clone()), (StatusCode::OK, json!(false)));
    // Anyone else's publish of the hash keeps the author's.
    let r = publish(&h, &other, json!({"source": COUNT_UP})).await;
    assert_eq!((r.status, r.json()["saved"].clone()), (StatusCode::OK, json!(false)));
    assert_eq!(r.json()["script"]["gamertag"], "Scripter");
    assert_eq!(r.json()["script"]["presets"], json!(["Pro", "Quick"]));

    // A preset whose record the game would not keep is refused by name.
    let jugg = "rules \"J\" 1\ntype juggernaut\nuses juggernaut\npreset \"Teams\" {\n    team_play = true\n}\n";
    let r = publish(&h, &me, json!({"source": jugg})).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.json()["message"].as_str().unwrap().starts_with("preset \"Teams\": "), "{}", r.json());

    // A game type of several files travels with its modules.
    let main = "rules \"Split\" 1\ntype slayer\nuse \"waves.rules\"\non kill(v, k) { if k != none { score(k, bonus()) } }\n\npreset \"Two\" {\n    score_limit = 20\n}\n";
    let waves = "const base = 2\nfn bonus() -> int = base + 1\n";
    let r = publish(&h, &me, json!({"source": main})).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "a module it lacks");
    let r = publish(&h, &me, json!({"source": main, "modules": {"waves.rules": waves}})).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.error());
    let split = r.json()["script"]["hash"].as_str().unwrap().to_string();
    assert_eq!(r.json()["script"]["modules"]["waves.rules"], waves);

    // A second server on the log reads the same.
    for h in [&h, &start_with(store.clone(), live_server::Policy::default(), Timers::Spawned).await] {
        let r = h.get(&format!("/v1/game-types/{hash}")).await;
        assert_eq!(r.json()["source"], more);
        assert_eq!(r.json()["presets"], json!(["Pro", "Quick"]));
        let r = h.get(&format!("/v1/game-types/{hash}/presets/Quick/h2variant")).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.error());
        let r = h.get(&format!("/v1/game-types/{split}/h2variant")).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.error());
        let b = variants::portable::read(std::str::from_utf8(&r.body).unwrap()).unwrap();
        assert_eq!(b.name, "Split");
        assert_eq!(b.script.as_ref().unwrap().modules["waves.rules"], waves);
        let r = h.get(&format!("/v1/game-types/{split}/presets/Two/h2variant")).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.error());
        let b = variants::portable::read(std::str::from_utf8(&r.body).unwrap()).unwrap();
        assert_eq!(b.script.as_ref().unwrap().modules["waves.rules"], waves);
    }
}

async fn delete(h: &Harness, who: Option<&User>, hash: &str) -> Resp {
    let headers: Vec<_> = who.map(|u| h.bearer(u, lxm::CONTENT_WRITE)).into_iter().collect();
    h.call(Method::DELETE, &format!("/v1/game-types/{hash}"), &headers, String::new()).await
}

/// `?author=` as `who` reads it (a `read` bearer), or anonymously.
async fn listed(h: &Harness, who: Option<&User>, author: &str) -> Value {
    let headers: Vec<_> = who.map(|u| h.bearer(u, lxm::READ)).into_iter().collect();
    let r = h.call(Method::GET, &format!("/v1/game-types?author={author}"), &headers, String::new()).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    r.json()["items"].clone()
}

async fn visibility_and_delete(timers: Timers) {
    let store: Arc<dyn Store> = Arc::new(MemoryStore::new());
    let h = start_with(store.clone(), live_server::Policy::default(), timers).await;
    let me = h.create("Scripter").await;
    let other = h.create("Other").await;
    let hash = rules::compile(COUNT_UP).unwrap().id().to_string();

    // An unlisted game type: its author's lists only, readable by hash.
    let r = publish(&h, &me, json!({"source": COUNT_UP, "visibility": "unlisted"})).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.error());
    assert_eq!(r.json()["script"]["visibility"], "unlisted");
    assert_eq!(listed(&h, None, "Scripter").await, json!([]));
    assert_eq!(listed(&h, Some(&other), "Scripter").await, json!([]));
    assert_eq!(listed(&h, Some(&me), "Scripter").await[0]["hash"], hash);
    let r = h.get(&format!("/v1/game-types/{hash}")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    let v = r.json();
    assert_eq!(v["eligible"], json!(["custom", "hopper", "ranked"]));
    assert_eq!(v["variants"][0]["name"], "Pro");
    assert_eq!(v["variants"][0]["bundle_url"], live_proto::rules::preset_path(&hash, "Pro"));
    assert!(v["variants"][0]["settings"].as_array().unwrap().iter().any(|s| s["value"] == "50"), "{v}");

    // Its author publishes the same file public: a newer event.
    let r = publish(&h, &me, json!({"source": COUNT_UP, "visibility": "public"})).await;
    assert_eq!((r.status, r.json()["saved"].clone()), (StatusCode::OK, json!(true)), "{}", r.error());
    assert_eq!(listed(&h, None, "Scripter").await[0]["visibility"], "public");

    // Nobody posts the tombstone by hand.
    let forged = h.event(
        &me,
        &live_proto::rules::stream(&hash),
        live_proto::rules::RULES_DELETED,
        json!({"hash": hash, "by": me.xuid}),
    );
    assert_eq!(h.post_event(&me, forged).await.status, StatusCode::FORBIDDEN);

    // Only its author deletes it, and then it is gone from every route.
    assert_eq!(delete(&h, None, &hash).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(delete(&h, Some(&other), &hash).await.status, StatusCode::FORBIDDEN);
    let r = delete(&h, Some(&me), &hash).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    assert_eq!(r.json(), json!({"ok": true, "hash": hash}));
    assert_eq!(delete(&h, Some(&me), &hash).await.status, StatusCode::NOT_FOUND);
    for h in [&h, &start_with(store.clone(), live_server::Policy::default(), timers).await] {
        for path in ["", "/h2variant", "/presets/Pro/h2variant"] {
            let r = h.get(&format!("/v1/game-types/{hash}{path}")).await;
            assert_eq!(r.status, StatusCode::NOT_FOUND, "{path}");
        }
        assert_eq!(listed(h, Some(&me), "Scripter").await, json!([]));
    }

    // The hash is anyone's to publish again.
    let r = publish(&h, &other, json!({"source": COUNT_UP})).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.error());
    assert_eq!(r.json()["script"]["gamertag"], "Other");
    assert_eq!(listed(&h, None, "Other").await[0]["hash"], hash);
}

#[tokio::test]
async fn visibility_and_delete_with_the_servers_own_timers() {
    visibility_and_delete(Timers::Spawned).await;
}

#[tokio::test]
async fn visibility_and_delete_with_no_timers() {
    visibility_and_delete(Timers::Driven).await;
}

#[tokio::test]
async fn a_file_of_a_game_type_not_published() {
    let h = harness().await;
    let c = rules::lang::diagnose(COUNT_UP);
    let ir = c.ir.as_ref().unwrap();

    // A preset's, by any case: from_preset, its source attached, no author.
    let r = post(&h, "/v1/game-types/h2variant", json!({"source": COUNT_UP, "preset": "pro"}), &[]).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    let v = r.json();
    assert_eq!(v["file_name"], "Pro.h2variant");
    let b: variants::portable::Bundle = serde_json::from_value(v["bundle"].clone()).unwrap();
    assert_eq!(b, variants::game_type::from_preset(ir, Some(COUNT_UP), &c.presets[0]).unwrap());
    assert_eq!(v["id"], b.id());

    // No preset: the script's own variant.
    let r = post(&h, "/v1/game-types/h2variant", json!({"source": COUNT_UP}), &[]).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.error());
    let b: variants::portable::Bundle = serde_json::from_value(r.json()["bundle"].clone()).unwrap();
    assert_eq!(b, variants::portable::from_script(ir, Some(COUNT_UP), &[]).unwrap());

    for bad in [
        json!({"source": COUNT_UP, "preset": "Nope"}),
        json!({"source": BROKEN}),
        json!({"source": COUNT_UP, "name": "X"}),
    ] {
        let r = post(&h, "/v1/game-types/h2variant", bad.clone(), &[]).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}");
    }
}

/// The parity suite's game type cases: the same requests the Worker's SQL
/// store runs (`live-worker`, `worker_variant_scripts`).
#[tokio::test]
async fn native_variant_scripts() {
    let h = harness().await;
    scripts::exercise(h.live.clone()).await;
}
