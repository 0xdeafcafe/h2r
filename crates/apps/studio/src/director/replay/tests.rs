//! The replay page against a small trace with one row of each kind.

use serde_json::{Value, json};

use super::{PAGE, Video, page, render};

/// A trace with a row of each kind: eight rows make a card (plan, push,
/// words, decision, gate, turn, outcome, score); run, session, obs and
/// apply rows have none of their own.
pub(crate) fn sample() -> String {
    [
        r#"{"kind":"run","run":"20260101-000000-abcd","source":"rush","agent":"codex","model":"gpt-6-luna","effort":"low","session":"0123456789abcdef"}"#,
        r#"{"kind":"session","id":"0123456789abcdef"}"#,
        r#"{"kind":"plan","tick":0,"reason":"start","plan":{"id":"open-field-1","note":"calm","pace_target":0.5,"threat_points":10,"verbs":["spawn"]}}"#,
        r#"{"kind":"obs","t":0,"tick":100,"phase":"wave","wave":1,"round":1,"pace":{"now":0.4,"avg_30s":0.4,"target":0.5},"threat":{"live":3,"mine":1,"engaging":1},"team":{"lives":5,"score":0},"players":[{"id":0,"alive":true,"hp":1.0,"shield":1.0,"zone":"a","vehicle":null}]}"#,
        r#"{"kind":"obs","t":10,"tick":400,"pace":{"now":0.6,"target":0.5}}"#,
        r#"{"kind":"push","tick":100,"id":1,"trigger":"cadence","mid_turn":false,"bytes":900}"#,
        r#"{"kind":"words","push":1,"items":[{"at_ms":2000,"text":"looking"},{"at_ms":3000,"tool":"director.act","text":"director.act","args":{"x":1},"result":{"ok":true}}]}"#,
        r#"{"kind":"decision","id":1,"source":"rush","push":1,"trigger":"cadence","latency_ms":2000,"replied_ms":5000,"reply":{"actions":[{"verb":"spawn","count":2}],"why":"too quiet"}}"#,
        r#"{"kind":"gate","decision":1,"verdicts":[{"index":0,"kind":"ok","check":"shape"}]}"#,
        r#"{"kind":"apply","decision":1,"index":0,"applied":{"seq":1,"tick":250}}"#,
        r#"{"kind":"turn","push":1,"ended_ms":6000,"length_ms":4000,"acts":1,"reply":"done","interrupted":false}"#,
        r#"{"kind":"outcome","decision":1,"index":0,"after_s":5,"pace":0.5,"pace_delta":0.1,"vitals_lost":0,"deaths":0,"kills":1,"live_delta":-1}"#,
        r#"{"kind":"score","seconds":10,"turns":1,"total":0.5,"flow":0.5,"deaths":0,"close_calls":0,"refused":0,"stale":0,"fallbacks":0,"idle_s":0,"skipped":0}"#,
    ]
    .join("\n")
}

/// The JSON a page embeds.
fn data(html: &str) -> Value {
    let open = r#"<script id="data" type="application/json">"#;
    let from = html.find(open).expect("the data script") + open.len();
    let to = from + html[from..].find("</script>").expect("its end");
    serde_json::from_str(&html[from..to].replace("<\\/", "</")).expect("JSON")
}

#[test]
fn a_trace_of_every_kind_makes_a_card_each() {
    let r = render(&sample(), None).unwrap();
    assert_eq!(r.cards, 8);
    assert_eq!(r.decisions, 1);
    assert!(!r.html.contains("__DATA__") && !r.html.contains("__TITLE__"));
    assert!(r.html.contains("<title>Director replay 20260101-000000-abcd</title>"));
    let d = data(&r.html);
    let cards = d["cards"].as_array().unwrap();
    let order: Vec<(&str, i64)> = cards
        .iter()
        .map(|c| (c["kind"].as_str().unwrap(), c["tick"].as_i64().unwrap()))
        .collect();
    assert_eq!(
        order,
        [
            ("plan", 0),
            ("push", 100),
            ("words", 160),
            ("decision", 250),
            ("gate", 250),
            ("turn", 280),
            ("outcome", 400),
            ("score", 401),
        ]
    );
    assert_eq!(d["ticks"], json!([100, 400]));
    assert_eq!(d["video"], Value::Null);
    assert_eq!(d["frames"], Value::Null);
    assert_eq!(d["pace"].as_array().unwrap().len(), 2);
    // The push names what the game showed at its tick.
    assert_eq!(cards[1]["obs"]["live"], 3);
    // The gate takes its apply row's answer.
    assert_eq!(cards[4]["verdicts"][0]["applied"], json!({"seq": 1, "tick": 250}));
    assert_eq!(cards[3]["push_tick"], 100);
    assert_eq!(cards[3]["why"], "too quiet");
    assert_eq!(
        d["marks"],
        json!([{"tick": 250, "id": 1, "source": "rush", "state": "ok"}])
    );
    let h = &d["header"];
    assert_eq!(h["run"], "20260101-000000-abcd");
    assert_eq!(h["seconds"], 10);
    assert_eq!(h["turns"], 1);
    assert_eq!(h["applied"], 1);
    assert_eq!(h["refused"], 0);
    assert_eq!(h["median_latency_ms"], 2000);
    assert_eq!(d["run"]["kind"], "run");
}

#[test]
fn the_clock_maps_milliseconds_to_ticks_through_the_obs_rows() {
    let r = render(&sample(), None).unwrap();
    let d = data(&r.html);
    // 100 ticks at 0 s, 400 at 10 s: 30 ticks a second between them.
    let words = &d["cards"][2];
    assert_eq!(words["items"][0]["tick"], 160);
    assert_eq!(words["items"][1]["tick"], 190);

    let row = |ms: u32| {
        let decision = format!(
            r#"{{"kind":"decision","id":1,"source":"rush","push":null,"trigger":"t","latency_ms":1,"replied_ms":{ms},"reply":{{"actions":[]}}}}"#
        );
        format!(
            "{}\n{}\n{}\n{}",
            r#"{"kind":"run","run":"r","source":"rush"}"#,
            r#"{"kind":"obs","t":10,"tick":400}"#,
            r#"{"kind":"obs","t":0,"tick":100}"#,
            decision
        )
    };
    let tick = |ms: u32| data(&page(&row(ms), None).unwrap())["cards"][0]["tick"].as_i64().unwrap();
    // Beyond the obs rows, at the game's 30 ticks a second.
    assert_eq!(tick(12_000), 460);
    assert_eq!(tick(5_000), 250);
    // At the first obs row's time it is that row's tick.
    assert_eq!(tick(0), 100);

    // With no obs rows at all: ticks from the run's start.
    let bare = [
        r#"{"kind":"run","run":"r","source":"policy"}"#,
        r#"{"kind":"decision","id":1,"source":"policy","push":null,"trigger":"t","latency_ms":1,"replied_ms":1000,"reply":{"actions":[]}}"#,
    ]
    .join("\n");
    let d = data(&page(&bare, None).unwrap());
    assert_eq!(d["cards"][0]["tick"], 30);
    assert_eq!(d["ticks"], json!([0, 0]));
}

#[test]
fn a_bad_row_names_its_line() {
    let e = page("{\"kind\":\"run\",\"run\":\"r\",\"source\":\"off\"}\n\n{not json\n", None).unwrap_err();
    assert!(e.starts_with("line 3: not JSON"), "{e}");
    let e = page("{\"kind\":\"run\",\"run\":\"r\",\"source\":\"off\"}\n{\"kind\":\"turn\"}\n", None).unwrap_err();
    assert!(e.starts_with("line 2:") && e.contains("ended_ms"), "{e}");
    let e = page("[1]\n", None).unwrap_err();
    assert!(e.starts_with("line 1:"), "{e}");
    let e = page("{\"t\":1}\n", None).unwrap_err();
    assert!(e.starts_with("line 1:") && e.contains("kind"), "{e}");
    let e = page("{\"kind\":\"obs\",\"t\":1,\"tick\":2}\n", None).unwrap_err();
    assert!(e.contains("no run row"), "{e}");
}

#[test]
fn the_video_is_referenced_by_an_encoded_path_and_its_frames_sorted() {
    let video = Video {
        href: "../my runs/run 1.mp4".into(),
        frames: Some(vec![(2, 50), (1, 40)]),
        start_tick: None,
        fps: None,
    };
    let d = data(&page(&sample(), Some(&video)).unwrap());
    assert_eq!(
        d["video"],
        json!({"src": "../my%20runs/run%201.mp4", "fps": 30, "start_tick": 100})
    );
    assert_eq!(d["frames"], json!([[1, 40], [2, 50]]));

    let video = Video {
        href: "run.mp4".into(),
        frames: None,
        start_tick: Some(7),
        fps: Some(29.5),
    };
    let d = data(&page(&sample(), Some(&video)).unwrap());
    assert_eq!(d["video"], json!({"src": "run.mp4", "fps": 29.5, "start_tick": 7}));
    assert_eq!(d["frames"], Value::Null);
}

#[test]
fn text_in_the_trace_cannot_close_the_data_script() {
    let trace = sample().replace("looking", "</script><b>");
    let html = page(&trace, None).unwrap();
    assert_eq!(html.matches("</script>").count(), PAGE.matches("</script>").count());
    assert_eq!(data(&html)["cards"][2]["items"][0]["text"], "</script><b>");
}

#[test]
fn an_accepted_wait_counts_as_waited_not_applied() {
    // The gate passes a `wait` and nothing is applied: no `apply` row and
    // a null `applied` in the verdict, as a live trace writes it.
    let trace = sample()
        .lines()
        .filter(|l| !l.contains(r#""kind":"apply""#))
        .collect::<Vec<_>>()
        .join("\n")
        .replace(r#""kind":"ok","check":"shape""#, r#""kind":"ok","check":"confirm","applied":null"#);
    let d = data(&page(&trace, None).unwrap());
    assert_eq!(d["header"]["applied"], 0);
    assert_eq!(d["header"]["waited"], 1);
    assert_eq!(d["header"]["refused"], 0);
    // A verdict that carries what was applied counts without an `apply` row.
    let trace = trace.replace(r#""applied":null"#, r#""applied":{"seq":1,"tick":250}"#);
    let d = data(&page(&trace, None).unwrap());
    assert_eq!(d["header"]["applied"], 1);
    assert_eq!(d["header"]["waited"], 0);
}

#[test]
fn a_refused_decision_marks_the_bar_and_counts() {
    let trace = sample().replace(r#""kind":"ok","check":"shape""#, r#""kind":"refused","check":"reach","reason":"far""#);
    let d = data(&page(&trace, None).unwrap());
    assert_eq!(d["marks"][0]["state"], "refused");
    assert_eq!(d["header"]["applied"], 0);
    assert_eq!(d["header"]["refused"], 1);
}
