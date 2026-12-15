use super::*;
use agent_proto::{RpcError, code};
use serde_json::json;
use std::sync::Mutex;

/// A game whose `render.view.live` takes `slow` to answer, recording the
/// poses it was sent.
fn slow_game(slow: Duration, refuse: bool) -> (agent::Server, Arc<Mutex<Vec<Value>>>) {
    let agent = agent::Agent::new();
    let got = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&got);
    agent.add_connection_read(method::RENDER_VIEW_LIVE, move |params| {
        std::thread::sleep(slow);
        seen.lock().unwrap().push(params);
        if refuse {
            return Err(RpcError::new(code::UNAVAILABLE, "no eye view is placed"));
        }
        Ok(json!({}))
    });
    let server = agent::Server::listen_on(&Endpoint::Tcp("127.0.0.1:0".into()), agent).unwrap();
    (server, got)
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_slow_game_gets_the_newest_pose_and_no_backlog() {
    let (server, got) = slow_game(Duration::from_millis(25), false);
    let link = CameraLink::open(server.endpoint());
    for n in 0..120 {
        link.send(json!({"n": n}));
        std::thread::sleep(Duration::from_millis(1));
    }
    until("the newest pose", || got.lock().unwrap().last().is_some_and(|p| p["n"] == 119));
    let got = got.lock().unwrap().clone();
    assert!(got.len() < 60, "the game was sent {} of 120 poses", got.len());
    let ns: Vec<u64> = got.iter().filter_map(|p| p["n"].as_u64()).collect();
    assert!(ns.windows(2).all(|w| w[0] < w[1]), "an older pose after a newer one: {ns:?}");
    until("every pose answered or replaced", || {
        let s = link.stats();
        s.sent + s.superseded == 120
    });
    let stats = link.stats();
    assert!(stats.superseded > 0);
    assert!(stats.rtt_ms.is_some_and(|ms| ms >= 20.0));
}

#[test]
fn a_refused_move_is_reported_once() {
    let (server, _) = slow_game(Duration::ZERO, true);
    let link = CameraLink::open(server.endpoint());
    link.send(json!({"n": 0}));
    until("the refusal", || link.stats().refused == 1);
    assert!(link.take_refusal().is_some_and(|why| why.contains("placed")));
    assert_eq!(link.take_refusal(), None);
    assert!(!link.dead(), "a refusal keeps the connection");
}

#[test]
fn moves_wait_for_the_placement_and_a_gone_game_reopens() {
    let (server, got) = slow_game(Duration::ZERO, false);
    let now = Instant::now();
    let mut live = LiveCamera::default();
    live.keep(Some(&server.endpoint()), now);
    assert!(!live.send(&json!({"n": 0})), "not placed yet: the move goes on the pairing's link");
    live.placed.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(live.send(&json!({"n": 1})));
    until("the move", || got.lock().unwrap().len() == 1);
    assert_eq!(live.json()["connection"], "own");
    live.keep(None, now);
    assert!(!live.send(&json!({"n": 2})), "no game: nothing to send on");
    assert_eq!(live.json()["connection"], "link");
    // A game that is not there: the connection fails and is tried again
    // after RETRY, not every frame.
    let gone = Endpoint::Tcp("127.0.0.1:1".into());
    live.keep(Some(&gone), now);
    until("the failed connect", || live.link.as_ref().is_some_and(CameraLink::dead));
    live.keep(Some(&gone), now);
    assert!(live.link.is_none() && live.retry_at.is_some());
    live.keep(Some(&gone), now + RETRY);
    assert!(live.link.is_some());
}
