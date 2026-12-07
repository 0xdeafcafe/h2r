//! The Chat's socket (docs/apps/studio/studio-chat.md, "Scope"): the
//! Chat's Rush session gets the owner's whole API through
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
    // Every owner's verdict the Chat refuses is a method Studio has.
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
