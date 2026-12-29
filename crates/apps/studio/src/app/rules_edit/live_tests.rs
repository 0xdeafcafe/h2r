use agent_proto::rules::{Budget, Ran, ReloadResult, State};

use super::*;

const SCRIPT: &str = "rules \"Live\" 1\ntype slayer\noption points: int 1..5 = 1 \"Points\"\nglobal var n: int = 0\non tick {\n    n = n + 1\n}\non kill(victim, killer) {\n    if killer != none {\n        score(killer, points)\n    }\n}\n";

fn sent(ed: &mut RulesEditor) -> Option<(String, ReloadMode)> {
    let params: agent_proto::rules::ReloadParams = serde_json::from_value(ed.outbox.take()?).unwrap();
    Some((params.ir_b64.unwrap(), params.mode))
}

fn answer(ed: &mut RulesEditor, mode: Reloaded, reasons: &[&str]) {
    let ReloadState::Sending(hash) = &ed.reload else { panic!("nothing was sent: {:?}", ed.reload) };
    let reasons = reasons.iter().map(|r| (*r).to_owned()).collect();
    ed.reload = ReloadState::Done(ReloadResult { mode, hash: hash.clone(), reasons, tick: 9 });
}

/// The script open here, running in a game.
fn running() -> RulesEditor {
    let mut ed = RulesEditor::default();
    ed.set_text(SCRIPT.to_owned());
    ed.saved = SCRIPT.to_owned();
    ed.queue_reload().unwrap();
    ed.outbox = None;
    answer(&mut ed, Reloaded::Restarted, &["no script runs in this game"]);
    ed.go_live(Instant::now());
    assert!(ed.live.runs());
    ed
}

#[test]
fn what_is_typed_goes_in_after_a_pause_when_it_builds() {
    let mut ed = running();
    let t = Instant::now();
    ed.set_text(SCRIPT.replace("n + 1", "n + 2"));
    ed.go_live(t);
    ed.go_live(t + 2 * TYPE_AFTER);
    assert_eq!(sent(&mut ed), None, "On save: nothing goes in by itself");

    ed.live.as_typed = true;
    ed.set_text(SCRIPT.replace("n + 1", "n +"));
    ed.refresh();
    ed.go_live(t);
    ed.go_live(t + 2 * TYPE_AFTER);
    assert_eq!(sent(&mut ed), None, "it does not build");
    assert!(matches!(ed.reload, ReloadState::Done(_)), "the last answer stands");
    assert_eq!(ed.waits(), Some("What you are typing goes in when it builds"));

    ed.set_text(SCRIPT.replace("n + 1", "n + 3"));
    ed.go_live(t);
    ed.go_live(t + TYPE_AFTER / 2);
    assert_eq!(sent(&mut ed), None, "the pause is not over");
    ed.go_live(t + TYPE_AFTER);
    assert_eq!(sent(&mut ed).unwrap().1, ReloadMode::Auto);
    assert!(ed.dirty(), "nothing was saved");
    answer(&mut ed, Reloaded::InPlace, &[]);
    ed.go_live(t + 2 * TYPE_AFTER);
    let (did, why) = ed.went_words().unwrap();
    assert_eq!(did, "Updated in place");
    assert!(why.starts_with("Only ") && why.contains("tick"), "{why}");
    ed.go_live(t + 4 * TYPE_AFTER);
    assert_eq!(sent(&mut ed), None, "it is in");
    assert!(!ed.save_sends(), "a save has nothing new for the game");
}

#[test]
fn a_text_the_game_refused_is_not_sent_again() {
    let mut ed = running();
    ed.live.as_typed = true;
    let t = Instant::now();
    ed.set_text(SCRIPT.replace("n + 1", "n + 2"));
    ed.go_live(t);
    ed.go_live(t + TYPE_AFTER);
    assert!(sent(&mut ed).is_some());
    ed.reload = ReloadState::Refused("this machine is a guest".into());
    for k in 2..6 {
        ed.go_live(t + k * TYPE_AFTER);
    }
    assert_eq!(sent(&mut ed), None);
    assert!(ed.live.runs(), "the game goes on with what it had");
}

#[test]
fn a_slider_goes_in_at_once_and_takes_nothing_else_along() {
    let mut ed = running();
    let t = Instant::now();
    ed.set_text(SCRIPT.replace("n + 1", "n + 7"));
    ed.set_option("points", 3).unwrap();
    ed.go_live(t);
    let (blob, mode) = sent(&mut ed).unwrap();
    let only = rules::compile(&SCRIPT.replace("= 1 \"Points\"", "= 3 \"Points\"")).unwrap();
    assert_eq!(blob, variants::portable::base64_encode(&only.encode()));
    assert_eq!(mode, ReloadMode::InPlace, "a slider never ends the match");
    ed.set_option("points", 4).unwrap();
    ed.set_option("points", 5).unwrap();
    ed.go_live(t);
    assert_eq!(sent(&mut ed), None, "one at a time");
    answer(&mut ed, Reloaded::InPlace, &[]);
    ed.go_live(t);
    assert!(sent(&mut ed).is_some(), "the newest value follows");
}

#[test]
fn no_game_has_the_script_until_it_was_put_in() {
    let mut ed = RulesEditor::default();
    ed.set_text(SCRIPT.to_owned());
    ed.live.as_typed = true;
    ed.set_option("points", 2).unwrap();
    let t = Instant::now();
    ed.go_live(t);
    ed.go_live(t + 2 * TYPE_AFTER);
    assert_eq!(sent(&mut ed), None);
    let mut ed = running();
    ed.live.as_typed = true;
    ed.game_gone();
    assert!(!ed.live.runs() && ed.live.as_typed);
}

#[test]
fn the_lines_that_ran_are_lit_while_the_game_has_this_text() {
    let mut ed = running();
    ed.refresh();
    let hash = ed.analysis.check.as_ref().unwrap().hash.clone();
    let budget = Some(Budget { tick: 900, ops: 1, limit: 2, worst_tick: 1 });
    let ran = vec![Ran { handler: 0, op: 0, tick: 900 }, Ran { handler: 1, op: 0, tick: 810 }];
    ed.said.heard(Ok(State { running: true, hash, budget, ran, ..State::default() }));
    let lit = ed.lit();
    assert_eq!(lit, [Lit { line: 5, ago: 0 }, Lit { line: 8, ago: 3 }]);
    assert_eq!((lit[0].words(), lit[1].words()), ("Ran just now".into(), "Ran 3 s ago".into()));
    ed.set_text(SCRIPT.replace("n + 1", "n + 2"));
    ed.refresh();
    assert!(ed.lit().is_empty(), "the game runs another text");
}

#[test]
fn a_restart_says_why_in_a_few_words() {
    let reasons = |all: &[&str]| all.iter().map(|r| (*r).to_owned()).collect::<Vec<_>>();
    let more = SCRIPT.replace("global var", "option bonus: int 1..5 = 1 \"Bonus\"\nglobal var");
    assert!(rules::compile(&more).is_ok(), "an option of its own name, no setting's");
    assert_eq!(restart_words(None, SCRIPT, &reasons(&["no script runs in this game"])), "the script went in");
    assert_eq!(restart_words(Some(SCRIPT), SCRIPT, &[]), "you asked for it");
    assert_eq!(restart_words(Some(SCRIPT), &more, &reasons(&["the options differ"])), "a new option");
    assert_eq!(restart_words(Some(&more), SCRIPT, &reasons(&["the options differ"])), "an option was taken out");
    let why = reasons(&["the variable n is another kind", "and more"]);
    assert_eq!(restart_words(Some(SCRIPT), SCRIPT, &why), "the variable n is another kind");
}

#[test]
fn only_a_match_started_again_has_a_time() {
    let mut ed = running();
    let (first, why) = ed.live.restarted.clone().unwrap();
    assert_eq!(why, "the script went in");
    ed.set_text(SCRIPT.replace("n + 1", "n + 2"));
    ed.queue_reload().unwrap();
    ed.outbox = None;
    answer(&mut ed, Reloaded::InPlace, &[]);
    ed.go_live(Instant::now());
    assert_eq!(ed.live.restarted, Some((first, why)), "in place starts nothing again");
}
