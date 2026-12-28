use super::*;
use crate::SlotKind;

const TEXT: &str = "(script dormant e1_cov_inf0_main
  (begin
    (object_type_predict \"grunt\")
    (camera_predict_resources_at_point e1_prediction)
    (sleep_until
      (or
        (volume_test_objects tv_exit (players))
        (volume_test_objects tv_entrance (players)))
      5)
    (ai_place inf0_0)
    (ai_place inf0_3)
    (sleep_until
      (or
        (<= (ai_living_count inf0) 3)
        (volume_test_objects tv_begin (players)))
      15)
    (sleep 60)
    (ai_magically_see inf0_2 e1_mars)
    (wake inf1_main)
    (wake inf2_main)))
";

fn script(text: &str) -> Script {
    read(text, &["e1_main".to_owned()]).unwrap()
}

/// A step as one line: a place is in square brackets, a new line is `/`.
fn line(step: &Step) -> String {
    let pieces: Vec<_> = step
        .pieces
        .iter()
        .map(|p| match p {
            Piece::Words(w) => w.clone(),
            Piece::Slot(s) => format!("[{}]", s.text),
            Piece::Break => "/".into(),
        })
        .collect();
    format!("{}: {}", step.verb.title(), pieces.join(" "))
}

fn lines(s: &Script) -> Vec<String> {
    s.rows
        .iter()
        .map(|r| match r {
            Row::Step(s) => line(s),
            Row::Early(all) => format!("{} early", all.len()),
        })
        .collect()
}

#[test]
fn a_script_reads_as_when_wait_do_and_then() {
    assert_eq!(lines(&script(TEXT)), [
        "When: e1_main starts this, once",
        "2 early",
        "Wait: until a player enters [tv_exit] or [tv_entrance]",
        "Do: place [inf0_0] and [inf0_3]",
        "Wait: until [3] or fewer are alive in [inf0] / or a player enters [tv_begin]",
        "Wait: for [60] ticks, 2 s",
        "Do: ai magically see [inf0_2] [e1_mars]",
        "Then: start [inf1_main] and [inf2_main]",
    ]);
}

#[test]
fn a_place_is_changed_in_the_text_and_nothing_else_is() {
    let s = script(TEXT);
    for step in s.steps() {
        for slot in step.slots() {
            assert_eq!(crate::phrase::one_line(&TEXT[slot.range.clone()]), slot.text);
        }
    }
    let wait = s.steps().filter(|s| s.verb == Verb::Wait).nth(1).unwrap();
    let to = put(wait.takes(SlotKind::Volume).unwrap(), "tv_other").apply(TEXT);
    assert_eq!(to, TEXT.replace("tv_begin", "tv_other"));
    let to = put(wait.takes(SlotKind::Volume).unwrap(), "two words").apply(TEXT);
    assert!(to.contains("\"two words\""));
}

#[test]
fn an_added_step_has_a_gap_that_a_drop_fills() {
    let s = script(TEXT);
    let with = s.add(Some(3), &New::Enter(None)).apply(TEXT);
    assert_eq!(gaps(&with).len(), 1);
    let s = script(&with);
    assert_eq!(lines(&s)[4], "Wait: until a player enters [<volume>]");
    let Row::Step(step) = &s.rows[4] else { panic!() };
    let slot = step.takes(SlotKind::Volume).unwrap();
    assert!(slot.empty() && step.takes(SlotKind::Squad).is_none());
    let filled = put(slot, "tv_begin").apply(&with);
    assert!(gaps(&filled).is_empty());
    assert_eq!(lines(&script(&filled))[4], "Wait: until a player enters [tv_begin]");
    // The step stands on its own line, indented as the ones beside it.
    assert!(filled.contains("(ai_place inf0_3)\n    (sleep_until (volume_test_objects tv_begin (players)))\n"));
}

#[test]
fn a_step_goes_in_first_last_and_into_an_empty_script() {
    let s = script(TEXT);
    let first = s.add(Some(0), &New::Sleep(30)).apply(TEXT);
    assert_eq!(lines(&script(&first))[1], "Wait: for [30] ticks, 1 s");
    let last = s.add(None, &New::Place(Some("more".into()))).apply(TEXT);
    let all = lines(&script(&last));
    assert_eq!(all.last().unwrap(), "Do: place [more]");
    assert_eq!(all[all.len() - 2], "Do: start [inf1_main] and [inf2_main]", "it no longer ends the script");
    let empty = "(script startup go)";
    let to = script(empty).add(None, &New::Start(None)).apply(empty);
    assert_eq!(lines(&script(&to)), ["When: the level starts", "Then: start [<script>]"]);
}

#[test]
fn a_step_taken_out_takes_its_line() {
    let s = script(TEXT);
    let place = s.steps().find(|s| s.verb == Verb::Do && s.statements.len() == 2 && line(s).contains("place")).unwrap();
    let to = s.remove(TEXT, place).apply(TEXT);
    assert_eq!(to, TEXT.replace("\n    (ai_place inf0_0)\n    (ai_place inf0_3)", ""));
}

#[test]
fn what_starts_a_script_is_said_for_each_kind() {
    let first = |text: &str, by: &[&str]| line(read(text, &by.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>()).unwrap().steps().next().unwrap());
    assert_eq!(first("(script dormant a)", &[]), "When: nothing starts this yet");
    assert_eq!(first("(script dormant a)", &["x", "y"]), "When: x or y starts this, once");
    assert_eq!(first("(script static void a none)", &["x", "y", "z"]), "When: x or 2 others calls this");
    assert_eq!(first("(script continuous a)", &[]), "When: the level starts, over and over");
    assert!(read("(global short x 1)", &[]).is_err());
    assert!(read("(script dormant a (sleep 1)", &[]).is_err());
    assert!(read("", &[]).is_err());
}

#[test]
fn an_if_and_a_call_of_a_call_are_left_to_the_text() {
    let s = script("(script dormant a (if (= (count) 2) (begin (sleep 1)) (wake b)) (set started true) (print \"hello\"))");
    assert_eq!(lines(&s), [
        "When: e1_main starts this, once",
        "Do: if [(count)] is [2] / then [(begin (sleep 1))] / else [(wake b)]",
        "Do: set [started] to [true]",
        "Do: print [\"hello\"]",
    ]);
}
