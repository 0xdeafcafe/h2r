//! `studio.perf` (docs/apps/studio/agent-api/agent-api.md, "studio.perf"): the frames
//! this thread recorded, summed, and a reset for before and after.

use std::time::Duration;

use super::*;
use crate::perf;
use timeline::host_clock::Instant;

fn frames(n: u64, stage: &'static str, ms: u64) {
    let t0 = Instant::now();
    perf::with(|r| {
        for i in 0..n {
            let start = t0 + Duration::from_millis(i * 16);
            r.begin_frame_at(start);
            r.record(stage, Duration::from_millis(ms));
            r.end_frame_at(start + Duration::from_millis(ms + 1));
        }
    });
}

#[test]
fn studio_perf_sums_the_frames_and_names_the_costliest_stages() {
    let t = Temp::new("perf");
    let mut app = app(&t);
    let mut api = Api::new();
    perf::with(perf::Recorder::reset);
    frames(30, "ui.browser", 4);
    frames(10, "ui.log", 1);
    let v = api.call(&mut app, m::STUDIO_PERF, json!({"top": 1})).unwrap();
    assert_eq!(v["frames"], 40, "{v}");
    assert_eq!(v["top"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(v["top"][0]["stage"], "ui.browser", "{v}");
    assert_eq!(v["top"][0]["frames"], 30, "{v}");
    assert_eq!(v["top"][0]["max_ms"], 4.0, "{v}");
    assert_eq!(v["frame_ms"]["max"], 5.0, "{v}");
    assert!(v["frame_ms"]["p95"].as_f64().unwrap() >= v["frame_ms"]["p50"].as_f64().unwrap());
    assert!(v["fps"].as_f64().unwrap() > 0.0, "{v}");
    // A test binary has no counting allocator.
    assert!(v["allocations"].is_null(), "{v}");
    assert!(v["redraw"]["mode"].is_string(), "{v}");
    // The last ten frames only: all ui.log.
    let v = api.call(&mut app, m::STUDIO_PERF, json!({"frames": 10})).unwrap();
    assert_eq!(v["frames"], 10);
    assert_eq!(v["top"][0]["stage"], "ui.log", "{v}");
}

#[test]
fn studio_perf_reset_answers_then_starts_a_fresh_window() {
    let t = Temp::new("perf-reset");
    let mut app = app(&t);
    let mut api = Api::new();
    perf::with(perf::Recorder::reset);
    frames(5, "ui.inspector", 2);
    let before = api.call(&mut app, m::STUDIO_PERF, json!({"reset": true})).unwrap();
    assert_eq!(before["frames"], 5);
    let after = api.call(&mut app, m::STUDIO_PERF, json!({})).unwrap();
    assert_eq!(after["frames"], 0, "{after}");
    assert_eq!(after["top"], json!([]));
    // Frames drawn since start are not reset.
    assert!(after["redraw"]["drawn"].as_u64().unwrap() >= 5);
}

#[test]
fn studio_perf_refuses_a_window_it_does_not_keep() {
    let t = Temp::new("perf-params");
    let mut app = app(&t);
    let mut api = Api::new();
    for params in [json!({"frames": 0}), json!({"frames": 241}), json!({"top": 0}), json!({"top": 65})] {
        assert_eq!(code_of(api.call(&mut app, m::STUDIO_PERF, params.clone())), code::INVALID_PARAMS, "{params}");
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn studio_threads_answers_the_change_since_the_last_call() {
    let t = Temp::new("threads");
    let mut app = app(&t);
    let mut api = Api::new();
    // The first call only starts the window.
    assert_eq!(
        code_of(api.call(&mut app, m::STUDIO_THREADS, json!({}))),
        agent_proto::code::UNAVAILABLE
    );
    // A named thread burns CPU for a while between the calls.
    let burner = std::thread::Builder::new()
        .name("h2-thr-burn".into())
        .spawn(|| {
            let end = Instant::now() + Duration::from_millis(150);
            let mut x = 0u64;
            while Instant::now() < end {
                x = std::hint::black_box(x.wrapping_add(1));
            }
        })
        .unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let v = api.call(&mut app, m::STUDIO_THREADS, json!({})).unwrap();
    burner.join().unwrap();
    assert!(v["window_ms"].as_u64().unwrap() >= 50, "{v}");
    assert!(v["threads"].is_array(), "{v}");
    assert!(v.get("process_cpu_percent").is_some(), "{v}");
}
