//! The assistant's socket (docs/apps/studio/assistant.md, "Scope"): the
//! assistant gets the owner's whole API through
//! `server::Listener::chat`, but the owner's verdicts (`scope::OWNER_ONLY`)
//! are refused; Studio registers no `chat.*` method of its own.

use std::time::{Duration, Instant};

use agent_proto::CallError;

use super::*;
use crate::api::scope::OWNER_ONLY;

#[test]
fn chat_registers_no_chat_methods() {
    let api = Api::new();
    let methods = api.methods();
    assert!(!methods.is_empty());
    let chat: Vec<&str> = methods.iter().map(|d| d.name).filter(|n| n.starts_with("chat.")).collect();
    assert!(chat.is_empty(), "{chat:?}");
    // Every owner's verdict the assistant refuses is a method Studio has.
    for m in OWNER_ONLY {
        assert!(methods.iter().any(|d| d.name == *m), "{m}");
    }
}

#[test]
fn chat_socket_refuses_the_owners_verdicts_and_answers_the_rest() {
    let t = Temp::new("chat-scope");
    let mut app = App::new();
    let mut api = Api::new();
    let (ordinary, rx) = server::listen(&t.path("o.sock")).unwrap();
    let sock = t.path("o-chat.sock");
    let _chat = ordinary.chat(&sock).unwrap();
    let h = std::thread::spawn(move || {
        let mut c = studio_proto::cli::connect(&sock).unwrap();
        c.set_timeout(Some(Duration::from_secs(30))).unwrap();
        let verdicts: Vec<_> = OWNER_ONLY.iter().map(|m| (*m, c.call(m, json!({})))).collect();
        let methods = c.call(m::METHODS, json!({}));
        (verdicts, methods)
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    while !h.is_finished() {
        api.pump(&mut app, &rx);
        assert!(Instant::now() < deadline, "the calls were not answered");
        std::thread::sleep(Duration::from_millis(2));
    }
    let (verdicts, methods) = h.join().unwrap();
    for (method, r) in verdicts {
        let Err(CallError::Rpc(e)) = r else {
            panic!("{method}: expected a refusal, got {r:?}");
        };
        assert_eq!(e.code, code::REFUSED, "{method}: {e:?}");
        let data = e.data.as_ref().unwrap();
        assert_eq!(data["scope"], "chat", "{method}: {e:?}");
        assert_eq!(data["why"], "owner_only", "{method}: {e:?}");
        assert_eq!(data["method"], method);
        assert!(e.message.contains("review.add"), "{}", e.message);
    }
    // Anything else runs as the owner's call.
    let methods = methods.unwrap();
    assert!(methods.to_string().contains("plan.accept"), "the whole table, verdicts listed too");
}

#[test]
fn chat_refusal_names_only_the_owners_verdicts() {
    for m in OWNER_ONLY {
        assert!(crate::api::scope::chat_refusal(m).is_some(), "{m}");
    }
    for m in [m::METHODS, m::REVIEW_ADD, m::REVIEW_WAIT, "blockout.build", "image.generate"] {
        assert!(crate::api::scope::chat_refusal(m).is_none(), "{m}");
    }
}

/// `command.run` is no way round the assistant's scope: a row whose method is
/// an owner's verdict is refused to the assistant as the method itself is, and
/// still runs for the owner.
#[test]
fn chat_command_run_of_an_owners_verdict_is_refused() {
    let t = Temp::new("chat-scope-run");
    let mut app = App::new();
    let mut api = Api::new();
    // The verdicts the bar lists as rows (`method:<name>`).
    let mut listed = Vec::new();
    for method in OWNER_ONLY {
        let rows = api.call(&mut app, m::COMMAND_LIST, json!({"query": format!(">{method}"), "limit": 500})).unwrap();
        let id = format!("method:{method}");
        if rows["entries"].as_array().unwrap().iter().any(|e| e["id"] == id.as_str()) {
            listed.push(*method);
        }
    }
    assert!(listed.contains(&m::REVIEW_RESOLVE), "{listed:?}");
    // The owner's command.run reaches the method (its own answer, not the assistant's refusal).
    let owner = api.call(&mut app, m::COMMAND_RUN, json!({"id": format!("method:{}", m::REVIEW_RESOLVE), "query": format!(">{}", m::REVIEW_RESOLVE)}));
    if let Err(e) = &owner {
        assert_ne!(e.data.as_ref().map(|d| d["scope"].clone()), Some(json!("chat")), "{e:?}");
    }
    let (ordinary, rx) = server::listen(&t.path("o.sock")).unwrap();
    let sock = t.path("o-chat.sock");
    let _chat = ordinary.chat(&sock).unwrap();
    let calls = listed.clone();
    let h = std::thread::spawn(move || {
        let mut c = studio_proto::cli::connect(&sock).unwrap();
        c.set_timeout(Some(Duration::from_secs(30))).unwrap();
        calls
            .iter()
            .map(|method| {
                let params = json!({"id": format!("method:{method}"), "query": format!(">{method}"), "params": {}});
                (*method, c.call(m::COMMAND_RUN, params))
            })
            .collect::<Vec<_>>()
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    while !h.is_finished() {
        api.pump(&mut app, &rx);
        assert!(Instant::now() < deadline, "the calls were not answered");
        std::thread::sleep(Duration::from_millis(2));
    }
    for (method, r) in h.join().unwrap() {
        let Err(CallError::Rpc(e)) = r else {
            panic!("{method}: expected a refusal, got {r:?}");
        };
        assert_eq!(e.code, code::REFUSED, "{method}: {e:?}");
        let data = e.data.as_ref().unwrap();
        assert_eq!((data["scope"].as_str(), data["why"].as_str()), (Some("chat"), Some("owner_only")), "{method}: {e:?}");
        assert_eq!(data["method"], method);
    }
    // The flag is the call's only: the owner's next call is the owner's.
    assert!(!api.commands.chat);
}
