use serde_json::json;

use crate::{method as m, parse_call, split};

fn c(line: &str) -> (String, serde_json::Value) {
    parse_call(&split(line).unwrap()).unwrap()
}

#[test]
fn short_forms_name_their_methods_and_params() {
    assert_eq!(c("status"), (m::STATUS.into(), json!(null)));
    assert_eq!(c("methods"), (m::METHODS.into(), json!(null)));
    assert_eq!(
        c("set vehicles:2 position [1, 2, 3.5]"),
        (
            m::SCENARIO_SET.into(),
            json!({"block":"vehicles","index":2,"field":"position","value":[1,2,3.5]})
        )
    );
    assert_eq!(
        c("set netgameflags:0 team 3"),
        (
            m::SCENARIO_SET.into(),
            json!({"block":"netgameflags","index":0,"field":"team","value":3})
        )
    );
    assert_eq!(
        c("move scenery:1 1,2,3"),
        (
            m::SCENARIO_MOVE.into(),
            json!({"block":"scenery","index":1,"position":[1.0,2.0,3.0]})
        )
    );
    assert_eq!(
        c("add weapons 0"),
        (m::SCENARIO_ADD.into(), json!({"block":"weapons","like":0}))
    );
    assert_eq!(
        c("save-as /tmp/x.map map"),
        (
            m::DOC_SAVE_AS.into(),
            json!({"path":"/tmp/x.map","doc":"map"})
        )
    );
    assert_eq!(
        c("undo variant"),
        (m::DOC_UNDO.into(), json!({"doc":"variant"}))
    );
    assert_eq!(c("undo"), (m::DOC_UNDO.into(), json!(null)));
    assert_eq!(c("volumes"), (m::VOLUME_LIST.into(), json!(null)));
    assert_eq!(
        c("volumes kill"),
        (m::VOLUME_LIST.into(), json!({"kind":"kill"}))
    );
    assert!(parse_call(&split("volumes kill extra").unwrap()).is_err());
    assert_eq!(c("huds ascension"), (m::HUD_LIST.into(), json!({"map":"ascension"})));
    assert_eq!(c("hud"), (m::HUD_READ.into(), json!(null)));
    assert_eq!(c("render-hud /tmp/h.png"), (m::HUD_RENDER.into(), json!({"out":"/tmp/h.png"})));
    assert_eq!(c("workspace"), (m::WORKSPACE_STATUS.into(), json!(null)));
    assert_eq!(
        c("tags vehi warthog"),
        (m::TAG_LIST.into(), json!({"group":"vehi","name":"warthog"}))
    );
    assert_eq!(
        c("screen settings/main"),
        (
            m::UI_PICK.into(),
            json!({"screen":"settings","state":"main"})
        )
    );
    assert_eq!(
        c("playlist 4"),
        (m::PLAYLIST_GET.into(), json!({"playlist":4}))
    );
}

#[test]
fn a_method_by_name_takes_json_params() {
    assert_eq!(
        c(r#"scenario.get {"block": "vehicles", "index": 0}"#),
        (
            m::SCENARIO_GET.into(),
            json!({"block":"vehicles","index":0})
        )
    );
    assert_eq!(c("doc.list"), (m::DOC_LIST.into(), json!(null)));
}

#[test]
fn the_tab_short_forms_name_a_tab() {
    assert_eq!(c("tabs"), (m::SHELL_TABS.into(), json!(null)));
    assert_eq!(c("focus map"), (m::SHELL_FOCUS.into(), json!({"doc": "map"})));
    assert_eq!(
        c("close itmc:kit"),
        (m::SHELL_CLOSE.into(), json!({"doc": "itmc:kit"}))
    );
}

#[test]
fn bad_short_forms_say_why() {
    for bad in [
        "nope",
        "object vehicles",
        "object vehicles:x",
        "move a:0 1,2",
        "status extra",
        "set a:0 position",
        "scenario.get {not json}",
        "tag",
    ] {
        let words = match split(bad) {
            Ok(w) => w,
            Err(_) => continue,
        };
        assert!(parse_call(&words).is_err(), "{bad}");
    }
}

#[test]
fn requests_and_responses_round_trip_on_the_wire() {
    use agent_proto::{Request, Response, RpcError, ServerLine};
    let r = Request::new(7, m::SCENARIO_SET, json!({"block":"vehicles","index":0}));
    let line = serde_json::to_string(&r).unwrap();
    assert!(!line.contains('\n'));
    let back: Request = serde_json::from_str(&line).unwrap();
    assert_eq!(back, r);
    let ok = Response::ok(json!(7), json!({"changed": true}));
    let back: ServerLine = serde_json::from_str(&serde_json::to_string(&ok).unwrap()).unwrap();
    assert!(matches!(back, ServerLine::Response(r) if r == ok));
    let mut e = RpcError::new(crate::code::REFUSED, "the block is full");
    e.data = Some(json!({"reason": "growth"}));
    let err = Response::err(json!(7), e);
    let back: ServerLine = serde_json::from_str(&serde_json::to_string(&err).unwrap()).unwrap();
    assert!(matches!(back, ServerLine::Response(r) if r == err));
}

#[test]
fn the_socket_lives_in_the_cache_directory() {
    let p = crate::default_socket();
    if std::env::var_os(crate::ENV).is_none() {
        assert_eq!(p, agent_proto::cache_dir().join("studio.sock"));
    }
    assert_eq!(crate::output_dir(), agent_proto::cache_dir().join("studio"));
}

#[test]
fn the_new_map_short_form_takes_a_name_and_a_kind() {
    assert_eq!(c("new-map courtyard"), (m::MAP_NEW.into(), json!({"name": "courtyard"})));
    assert_eq!(
        c("new-map yard campaign"),
        (m::MAP_NEW.into(), json!({"name": "yard", "kind": "campaign"}))
    );
    assert!(parse_call(&split("new-map").unwrap()).is_err());
    assert!(parse_call(&split("new-map a campaign extra").unwrap()).is_err());
}

/// With a grant and no agent socket named, both spellings stop before
/// they connect: neither falls back to the ordinary socket in the cache
/// directory, and the error does not carry the token.
#[test]
fn a_grant_without_an_agent_socket_never_tries_the_ordinary_socket() {
    let env = crate::cli::Env {
        socket: None,
        grant: Some("h2sa.0000.secret-token".into()),
    };
    for prog in ["h2 studio", "h2studio call"] {
        let mut out = Vec::new();
        let e = crate::cli::exec(
            prog,
            vec![m::METHODS.into()],
            &env,
            &mut out,
            &mut std::io::empty(),
        )
        .unwrap_err();
        let text = format!("{e:#}");
        assert!(text.contains("H2_STUDIO must name the agent socket"), "{text}");
        assert!(!text.contains("secret-token"), "{text}");
        assert!(out.is_empty());
    }
}

/// A call that gets no answer in its time says so and what to do, not the
/// system's error number.
#[cfg(unix)]
#[test]
fn a_call_with_no_answer_in_time_says_how_to_wait_longer() {
    let dir = std::env::temp_dir().join(format!("h2s-late-{}", std::process::id()));
    let _ = std::fs::remove_file(&dir);
    let listener = std::os::unix::net::UnixListener::bind(&dir).unwrap();
    let env = crate::cli::Env { socket: Some(dir.clone()), grant: None };
    let args = ["--timeout", "0.1", m::STATUS].map(String::from).to_vec();
    let e = crate::cli::exec("h2 studio", args, &env, &mut Vec::new(), &mut std::io::empty()).unwrap_err();
    let text = format!("{e:#}");
    assert!(text.contains("--timeout SECONDS waits longer") && !text.contains("os error"), "{text}");
    drop(listener);
    let _ = std::fs::remove_file(&dir);
}
