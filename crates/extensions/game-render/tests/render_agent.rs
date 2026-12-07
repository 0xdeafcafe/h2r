//! The frame recorder and `render.stats` through the socket, with the frame
//! graph's walk played by the test.
#![cfg(unix)]

// The tag definitions for these tests (`tags::defs::install`).
tag_defs_data::install_for_tests!();

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use game_render::render_agent::private_graph::{DisplayEpoch, GraphRecording};
use game_render::render_agent::{DrawInfo, FrameProbe, RenderSources};
use agent::{Agent, GameStatus, Reader, Server};
use agent_proto_render::frame_graph::FrameGraphStats;
use agent_proto::{Client, Object, code};
use agent_proto_render::{CaptureLighting, method};
use serde_json::{Value, json};

struct Menu;

impl Reader for Menu {
    fn status(&mut self) -> GameStatus {
        GameStatus::default()
    }
    fn objects(&mut self) -> Result<Vec<Object>, String> {
        Ok(vec![])
    }
}

static PROBE: FrameProbe = FrameProbe::new();

/// One walk of present `present`'s frame, with one pass of one draw.
fn walk(present: u64) {
    let stats = || FrameGraphStats {
        map_epoch: 1,
        frame: 1,
        tick: 1,
        present,
        lighting: CaptureLighting::Retail,
        options: Default::default(),
        scene_hash: String::new(),
        passes: 0,
        draws: 0,
        clears: 0,
        copies: 0,
        render_passes: 0,
        backend_draws: 0,
        submits: 0,
        vibey: None,
        gpu: None,
    };
    let mut graph = GraphRecording::begin_display_on(&PROBE, DisplayEpoch::current(), stats).expect("armed");
    graph.pass(|| "SceneColour".into(), || Some("SceneDepth".into()));
    graph.slot(0, "opaque");
    graph.stage("world");
    graph.draw(|| DrawInfo {
        color: "SceneColour".into(),
        target: "640x480 Rgba8Unorm".into(),
        entry: "world".into(),
        outcome: "drawn".into(),
        vertices: 4,
        constants: Some(vec![[0.0; 4], [1.0, 2.0, 3.0, 4.0]].into()),
        ..Default::default()
    });
    graph.complete(5, 1, 1, 1, None);
}

#[test]
fn render_frame_and_stats_through_the_socket() {
    let path = std::env::temp_dir().join(format!("h2a-{}-render.sock", std::process::id()));
    let a = Agent::new();
    game_render::render_agent::add_methods(
        &a,
        &PROBE,
        RenderSources {
            display_rate: Box::new(|| {
                Some(agent_proto_render::DisplayRateStats { rate_hz: 60, swaps: 7, blended: 6, ..Default::default() })
            }),
            ui: Box::new(|| {
                Some(agent_proto_render::UiStats {
                    output: [1920, 1080],
                    scale: [0.75, 1.0],
                    offset: [80.0, 0.0],
                    anchor: "pinned".into(),
                    atlas_scale: 3,
                    atlas_page: 2048,
                })
            }),
            effects: Box::new(|| {
                let mut e = agent_proto_render::EffectStats { views: 4, systems: 11, unseen: 2, system_updates: 9, sorted_draws: 7, ..Default::default() };
                e.particles.live = 2;
                e.particles.drawn = 5;
                e.particles.refused.insert("orientation_2".into(), 3);
                e.particles.skipped.insert("capacity".into(), 1);
                e.flares.lenses = 7;
                Some(e)
            }),
            counters: Box::new(|| None),
            water: Box::new(|| {
                let mut w = agent_proto_render::WaterStats::default();
                w.found.insert("oceans".into(), 1);
                w.drawn.insert("oceans".into(), 9);
                w.refused.insert("ocean_occluded".into(), 2);
                Some(w)
            }),
            vr_cull: Box::new(|| Some(agent_proto_render::VrCullStats { clusters_dropped: 3, ..Default::default() })),
            uploads: Box::new(|| Some(agent_proto_render::UploadStats { writes: 12, bytes: 4096 })),
            targets: Box::new(|| {
                Some([("game".to_string(), agent_proto_render::TargetKindStats { count: 3, bytes: 1 << 20 })].into())
            }),
            reflections: Box::new(|| {
                Some(agent_proto_render::ReflectionStats {
                    probes: vec![agent_proto_render::ReflectionProbeStats { view: 0, faces_drawn: 14, whole: true, age_frames: 3, ..Default::default() }],
                    marked_draws: agent_proto_render::MarkedDrawStats { probe: 40, mirror: 0, cube: 2 },
                })
            }),
        },
    );
    let server = Server::listen(&path, a.clone()).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let h = {
        let (s, a) = (Arc::clone(&stop), a.clone());
        thread::spawn(move || {
            while !s.load(Ordering::Relaxed) {
                a.between_slices(&mut Menu, 0);
                thread::sleep(Duration::from_millis(1));
            }
        })
    };
    let mut c = Client::connect(&path).unwrap();
    c.set_timeout(Some(Duration::from_secs(10))).unwrap();

    let s = c.call(method::RENDER_STATS, Value::Null).unwrap();
    assert_eq!(s["display_rate"]["blended"], 6);
    assert_eq!(s["display_rate"]["rate_hz"], 60);
    assert_eq!(s["ui"]["output"], serde_json::json!([1920, 1080]));
    assert_eq!(s["ui"]["scale"], serde_json::json!([0.75, 1.0]));
    assert_eq!(s["ui"]["anchor"], "pinned");
    assert_eq!(s["ui"]["atlas_scale"], 3);
    assert_eq!((&s["uploads"]["writes"], &s["uploads"]["bytes"]), (&json!(12), &json!(4096)));
    assert_eq!((&s["targets"]["game"]["count"], &s["targets"]["game"]["bytes"]), (&json!(3), &json!(1 << 20)));
    assert_eq!(s["reflections"]["probes"][0]["faces_drawn"], 14);
    assert_eq!(s["reflections"]["probes"][0]["whole"], true);
    assert_eq!(s["reflections"]["marked_draws"]["probe"], 40);
    let e = &s["effects"];
    assert_eq!((&e["views"], &e["system_updates"]), (&json!(4), &json!(9)));
    assert_eq!((&e["systems"], &e["unseen"]), (&json!(11), &json!(2)));
    assert_eq!((&e["sorted_draws"], &e["layer_items"]), (&json!(7), &json!(0)));
    assert_eq!(e["particles"]["live"], 2);
    assert_eq!(e["particles"]["drawn"], 5);
    assert_eq!(e["particles"]["refused"], json!({"orientation_2": 3}), "refusals by name");
    assert_eq!(e["particles"]["skipped"], json!({"capacity": 1}));
    assert_eq!(e["flares"]["lenses"], 7);
    assert_eq!(s["water"]["found"]["oceans"], 1);
    assert_eq!(s["water"]["drawn"]["oceans"], 9);
    assert_eq!(s["water"]["refused"]["ocean_occluded"], 2);

    let r = c.call(method::RENDER_FRAME, Value::Null).unwrap();
    assert_eq!(r["armed"], false);
    let r = c
        .call(method::RENDER_FRAME, json!({"arm": true, "draws": true}))
        .unwrap();
    assert_eq!((&r["armed"], &r["seq"]), (&json!(true), &json!(1)));
    PROBE.note_present(1);
    walk(2);
    let r = c.call(method::RENDER_FRAME, Value::Null).unwrap();
    assert_eq!(r["armed"], false);
    assert_eq!(r["frame"]["seq"], 1);
    assert_eq!(r["frame"]["passes"][0]["color"], "SceneColour");
    assert_eq!(r["frame"]["passes"][0]["stages"], json!(["world"]));
    assert_eq!(r["frame"]["draws"][0]["vertices"], 4);
    assert_eq!(r["frame"]["display_frame"]["present"], 2);
    match c.call(method::RENDER_FRAME, json!({"draws": true})) {
        Err(agent_proto::CallError::Rpc(e)) => assert_eq!(e.code, code::INVALID_PARAMS),
        other => panic!("{other:?}"),
    }
    match c.call(method::RENDER_FRAME, json!({"source": "private", "arm": true})) {
        Err(agent_proto::CallError::Rpc(e)) => assert_eq!(e.code, code::UNAVAILABLE),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        c.call(method::RENDER_FRAME, json!({"source": "display"})).unwrap(),
        r,
        "requesting an unavailable private recorder preserves the displayed frame"
    );
    let methods = c.call(agent_proto::method::METHODS, Value::Null).unwrap();
    assert!(!methods.to_string().contains("render.frame_layout"), "{methods}");

    // The constants asked for are read off the draw's stage inputs.
    let r = c
        .call(method::RENDER_FRAME, json!({"arm": true, "draws": true, "constants": [1, 5]}))
        .unwrap();
    assert_eq!(r["seq"], 2);
    walk(3);
    let r = c.call(method::RENDER_FRAME, Value::Null).unwrap();
    assert_eq!(r["frame"]["draws"][0]["constants"]["1"], json!([1.0, 2.0, 3.0, 4.0]));
    assert!(r["frame"]["draws"][0]["constants"].get("5").is_none(), "c5 is not in the block");

    drop(c);
    stop.store(true, Ordering::Relaxed);
    h.join().unwrap();
    drop(server);
}
