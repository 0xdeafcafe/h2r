//! The Director's socket (docs/apps/studio/director.md): its session
//! calls `director.act` and `director.obs` and nothing else; the assistant is
//! still refused `director.act`; the owner is refused nothing.

use std::time::{Duration, Instant};

use agent_proto::CallError;

use super::*;
use crate::api::scope::{DIRECTOR_ADMITTED, director_refusal};

/// Calls `calls` on the socket at `sock` from a client thread while the
/// test pumps the API, and returns each call's result.
fn call_all(
    sock: &Path,
    mut api: Api,
    app: &mut App,
    rx: &std::sync::mpsc::Receiver<server::Incoming>,
    calls: &'static [&'static str],
) -> Vec<(&'static str, Result<Value, CallError>)> {
    let sock = sock.to_path_buf();
    let h = std::thread::spawn(move || {
        let mut c = studio_proto::cli::connect(&sock).unwrap();
        c.set_timeout(Some(Duration::from_secs(30))).unwrap();
        calls
            .iter()
            .map(|m| (*m, c.call(m, json!({}))))
            .collect::<Vec<_>>()
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    while !h.is_finished() {
        api.pump(app, rx);
        assert!(Instant::now() < deadline, "the calls were not answered");
        std::thread::sleep(Duration::from_millis(2));
    }
    h.join().unwrap()
}

fn scope_of(r: Result<Value, CallError>) -> Option<String> {
    let Err(CallError::Rpc(e)) = r else {
        return None;
    };
    e.data
        .as_ref()
        .and_then(|d| d["scope"].as_str())
        .map(str::to_owned)
}

#[test]
fn the_director_is_admitted_two_methods_and_refused_the_rest() {
    let t = Temp::new("director-scope");
    let mut app = App::new();
    let (ordinary, rx) = server::listen(&t.path("o.sock")).unwrap();
    let sock = t.path("o-director.sock");
    let _director = ordinary.director(&sock).unwrap();
    let results = call_all(
        &sock,
        Api::new(),
        &mut app,
        &rx,
        &[
            m::DIRECTOR_ACT,
            m::DIRECTOR_OBS,
            m::DIRECTOR_TEMPLATES,
            m::DIRECTOR_TEMPLATE,
            m::DIRECTOR_EXPEDITION,
            m::DIRECTOR_START,
            "tag.set",
            m::METHODS,
        ],
    );
    for (method, r) in results {
        let scope = scope_of(r);
        if DIRECTOR_ADMITTED.contains(&method) {
            // Answered: no run is on, so the method itself refuses.
            assert_ne!(scope.as_deref(), Some("director"), "{method}");
        } else {
            assert_eq!(scope.as_deref(), Some("director"), "{method}");
        }
    }
}

#[test]
fn falls_road_defaults_to_status_and_requires_a_pair_only_to_start() {
    let mut app = App::new();
    let mut api = Api::new();
    let mut request = |params| api.call(&mut app, m::DIRECTOR_EXPEDITION, params);
    let status = request(json!({})).unwrap();
    assert_eq!(status["state"], "idle");
    assert_eq!(request(json!({"action":"status"})).unwrap(), status);
    for action in [json!("run"), json!(true), Value::Null] {
        let e = request(json!({"action":action})).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS);
    }
    let e = request(json!({"action":"start"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("pair"));
    assert!(request(json!({"action":"stop"})).is_ok());
}

#[test]
fn chat_may_inspect_falls_road_but_only_the_owner_controls_it() {
    let refusal = |params| {
        crate::api::scope::chat_call_refusal(&agent_proto::Request::new(
            1,
            m::DIRECTOR_EXPEDITION,
            params,
        ))
    };
    for params in [
        Value::Null,
        json!({}),
        json!({"action":"status"}),
        json!({"action":"check"}),
    ] {
        assert!(refusal(params).is_none());
    }
    for action in ["start", "stop"] {
        let e = refusal(json!({"action":action})).unwrap();
        assert_eq!(e.code, code::REFUSED);
        assert_eq!(
            e.data.unwrap(),
            json!({
                "scope":"chat", "why":"owner_only", "method":m::DIRECTOR_EXPEDITION
            })
        );
    }
}

#[test]
fn the_chat_is_refused_director_act_and_the_owner_nothing() {
    // A short name: the socket path stays under the 104 bytes a Unix
    // socket takes on macOS, under a long $TMPDIR too.
    let t = Temp::new("dchat");
    let mut app = App::new();
    let (ordinary, rx) = server::listen(&t.path("o.sock")).unwrap();
    let chat_sock = t.path("o-chat.sock");
    let _chat = ordinary.chat(&chat_sock).unwrap();
    let results = call_all(&chat_sock, Api::new(), &mut app, &rx, &[m::DIRECTOR_ACT]);
    assert_eq!(
        scope_of(results.into_iter().next().unwrap().1).as_deref(),
        Some("chat")
    );

    let owner_sock = t.path("o.sock");
    let results = call_all(
        &owner_sock,
        Api::new(),
        &mut app,
        &rx,
        &[m::DIRECTOR_ACT, m::DIRECTOR_START, m::METHODS],
    );
    for (method, r) in results {
        assert_eq!(scope_of(r), None, "{method}");
    }
}

#[test]
fn director_refusal_names_every_method_but_its_two() {
    for method in DIRECTOR_ADMITTED {
        assert!(director_refusal(method).is_none(), "{method}");
    }
    for method in [
        m::DIRECTOR_TEMPLATE,
        m::DIRECTOR_START,
        m::DIRECTOR_STOP,
        m::DIRECTOR_RATE,
        m::METHODS,
        "tag.set",
    ] {
        let e = director_refusal(method).unwrap_or_else(|| panic!("{method}"));
        let data = e.data.as_ref().unwrap();
        assert_eq!(data["scope"], "director");
        assert_eq!(data["why"], "not_admitted");
        assert_eq!(data["method"], method);
    }
}

#[test]
fn incursion_only_admits_two_tools_for_its_own_live_run() {
    use crate::api::scope::{chat_call_refusal, incursion_refusal};
    for tool in [m::INCURSION_ACT, m::INCURSION_OBS] {
        let req = agent_proto::Request::new(2, tool, json!({"run":"a"}));
        assert!(incursion_refusal(&req, "a", Some("a")).is_none());
        assert!(director_refusal(tool).is_some());
        assert!(incursion_refusal(&req, "a", Some("b")).is_some());
        assert!(incursion_refusal(&req, "b", Some("b")).is_some());
        assert!(incursion_refusal(&req, "a", None).is_some());
        assert_eq!(chat_call_refusal(&req).is_some(), tool == m::INCURSION_ACT);
    }
    for action in ["start", "stop", "status", "check"] {
        let req = agent_proto::Request::new(1, m::DIRECTOR_INCURSION, json!({"action":action}));
        assert_eq!(
            chat_call_refusal(&req).is_some(),
            matches!(action, "start" | "stop")
        );
    }
}

#[test]
fn editor_call_with_explicit_match_socket_cannot_reach_the_owner_or_firefight() {
    let t = Temp::new("inc");
    let (ordinary, rx) = server::listen(&t.path("o.sock")).unwrap();
    let path = t.path("i.sock");
    let _listener = ordinary.incursion_door().listen(&path, "a").unwrap();
    let client = std::thread::spawn(move || {
        for method in [
            m::INCURSION_OBS,
            m::INCURSION_ACT,
            m::DIRECTOR_ACT,
            m::DIRECTOR_TERRAIN,
            m::METHODS,
        ] {
            let mut sink = Vec::new();
            let e = studio_proto::cli::exec(
                "h2studio call",
                vec![
                    method.to_owned(),
                    r#"{"run":"a"}"#.into(),
                    "--socket".into(),
                    path.display().to_string(),
                ],
                &Default::default(),
                &mut sink,
                &mut std::io::empty(),
            )
            .unwrap()
            .unwrap_err();
            let data = e.data.unwrap();
            assert_eq!(data["scope"], "incursion");
            let expected = if matches!(method, m::INCURSION_OBS | m::INCURSION_ACT) {
                "wrong_run"
            } else {
                "not_admitted"
            };
            assert_eq!(data["why"], expected);
        }
    });
    let mut api = Api::new();
    let mut app = App::new();
    for _ in 0..5 {
        let inc = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        api.take(&mut app, inc);
    }
    client.join().unwrap();
}

#[test]
fn incursion_requires_explicit_source_and_a_pair_before_spawning() {
    let mut api = Api::new();
    let mut app = App::new();
    let mut call = |p| api.call(&mut app, m::DIRECTOR_INCURSION, p);
    assert_eq!(call(json!({})).unwrap()["state"], "idle");
    for params in [
        json!({"action":"start"}),
        json!({"action":"start","source":"scripted","observe_only":1}),
        json!({"action":"start","source":"policy"}),
        json!({"action":"stop","source":"rush"}),
        json!({"action":"status","all":true}),
        json!({"action":"check","all":1}),
    ] {
        assert_eq!(call(params).unwrap_err().code, code::INVALID_PARAMS);
    }
    for source in ["rush", "scripted"] {
        assert_eq!(
            call(json!({"action":"start","source":source}))
                .unwrap_err()
                .code,
            code::REFUSED
        );
    }
    assert_eq!(call(json!({"action":"stop"})).unwrap()["state"], "idle");
}

#[test]
fn paused_session_never_starts_the_director_or_publishes_the_canyon() {
    let mut api = Api::new();
    let mut app = App::new();
    app.pairing.published = Some(json!({
        "state":"connected","socket":"unused.sock","session_paused":true
    }));
    for source in ["rush", "scripted"] {
        let e = api
            .call(
                &mut app,
                m::DIRECTOR_INCURSION,
                json!({"action":"start","source":source}),
            )
            .unwrap_err();
        assert_eq!(e.code, code::REFUSED);
        assert!(e.message.contains("Resume"));
        assert!(!app.incursion.running());
    }
    assert!(app.director.account().is_none());
}
