use serde_json::json;

use super::*;

#[test]
fn a_sources_words_are_what_a_builtin_could_be_called() {
    let said = words("(script startup a ; wait\n  (sleep_until (= (f \"x y\") 1)))");
    for name in ["sleep_until", "f", "=", "startup"] {
        assert!(said.contains(name), "{name}");
    }
    assert!(!said.contains("(sleep_until"));
}

#[test]
fn the_answer_is_a_line_and_a_refusal_keeps_its_reason() {
    let mut swap = Swap::default();
    assert_eq!((swap.when, swap.line()), (When::OnSave, None));
    swap.went = Went::Sending;
    swap.level_loads();
    assert_eq!(swap.went, Went::Sending, "its answer is still to come");
    swap.answered(Ok(json!({
        "applied": true, "tick": 90, "nodes": 4, "free_nodes": 9,
        "scripts": [{"name": "intro", "added": false, "stands": "starts_again"}],
    })));
    assert_eq!(swap.line().as_deref(), Some("Swapped in place at tick 90: intro started again"));
    swap.answered(Err(RpcError::new(agent_proto::code::UNAVAILABLE, "the type of wave changed")));
    assert_eq!(swap.line().as_deref(), Some("Not put in: the type of wave changed"));
    swap.level_loads();
    assert_eq!(swap.went, Went::Idle);
}
