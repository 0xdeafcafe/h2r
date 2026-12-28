use super::*;

fn key() -> nav::Key {
    nav::Key { map: "invented".into(), global: false, name: "main".into() }
}

#[test]
fn a_stop_stays_on_its_call_while_the_text_around_it_changes() {
    let old = "(script startup main\n  (begin\n    (wake a)\n    (wake b)))";
    let mut debug = Debug::default();
    let at = script_steps::call_on_line(old, 3).unwrap().0;
    debug.stops.insert(key(), Stops { text: old.into(), at: vec![at] });
    assert_eq!(debug.lines(&key(), old), [3]);
    let new = old.replace("(wake a)", "(wake a)\n    (sleep 30)\n    (sleep 30)");
    assert_eq!(debug.lines(&key(), &new), [5]);
    let gone = new.replace("(wake b)", "none");
    assert!(debug.lines(&key(), &gone).is_empty(), "the call it was on is gone");
    assert!(!debug.any());
}

#[test]
fn a_refused_stop_keeps_its_reason_until_the_level_loads_again() {
    let mut debug = Debug::default();
    let no = serde_json::json!({"set": [], "refused": [{"script": "main", "token": 4, "why": "no call is there"}]});
    debug.stops_answered(Ok(serde_json::from_value(no).unwrap()));
    assert_eq!(debug.refusal("main"), Some("no call is there"));
    assert_eq!(debug.refusal("other"), None);
    debug.level_loads();
    assert_eq!(debug.refusal("main"), None);
}

#[test]
fn stepping_needs_a_running_level_and_a_held_script() {
    let mut app = App::new();
    assert_eq!(app.script_step_held(StepHow::Over), Err("Play the level first"));
    assert!(app.scripts.debug.outbox.is_empty());
    assert_eq!(app.script_stop(2), Err("Pick a script first"));
}
