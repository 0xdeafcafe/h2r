use super::*;
use crate::app::map_cards_tests::Temp;

/// Palettes half read, and pictures that need them.
fn held() -> App {
    let mut app = App::new();
    app.ready_work.hold(&[(Kind::Palettes, 20, 40, "Zanzibar"), (Kind::Pictures, 0, 0, ""), (Kind::Plans, 3, 27, "Lockout"), (Kind::Disc, 9, 9, "")]);
    app
}

fn keys(app: &App) -> Vec<String> {
    app.ready_work.rows().into_iter().map(|row| row.key).collect()
}

#[test]
fn the_kinds_go_in_their_order_and_what_is_done_stands_last() {
    let app = held();
    assert_eq!(keys(&app), ["palettes", "pictures", "plans", "disc"]);
    let rows = app.ready_work.rows();
    assert_eq!(rows[0].state, State::Running);
    assert_eq!(rows[1].state, State::After("Palettes".into()));
    assert_eq!(rows[3].state, State::Done);
}

#[test]
fn the_status_bar_and_an_agent_are_told_of_the_same_work() {
    let app = held();
    let task = app.activity().into_iter().find(|task| task.key == "ready").expect("in the status bar");
    assert_eq!((task.name.as_str(), task.step.as_str()), ("Getting ready", "Plans of the levels: Lockout"));
    assert_eq!(task.json()["done"], 3);
    let said = app.ready_json();
    assert_eq!(said["work"][0]["key"], "palettes");
    assert_eq!(said["work"][1]["why"], "Palettes first");
    assert_eq!(said["line"].as_str(), Some(&*host_shell::words::say(&app.ready_work.line())));
}

#[test]
fn paused_work_is_not_in_the_status_bar_and_says_so() {
    let app = held();
    app.ready_work.pause(true);
    assert_eq!(app.ready_work.line(), "Paused");
    assert!(app.activity().iter().all(|task| task.key != "ready"));
    app.ready_work.pause(false);
    assert!(app.activity().iter().any(|task| task.key == "ready"));
}

#[test]
fn a_kind_put_first_takes_what_it_needs_and_one_that_is_done_is_refused() {
    let app = held();
    app.ready_work.put_first(Some("plans")).unwrap();
    assert_eq!(keys(&app)[0], "plans");
    app.ready_work.put_first(Some("pictures")).unwrap();
    assert_eq!(keys(&app)[..2], ["palettes", "pictures"]);
    assert_eq!(app.ready_work.put_first(Some("disc")).unwrap_err(), "Your disc is done");
    app.ready_work.put_first(None).unwrap();
    assert_eq!(keys(&app)[2], "plans");
}

#[test]
fn a_person_who_needs_structures_is_told_how_far_they_are() {
    let mut app = App::new();
    assert_eq!(app.ready_work.structures_to_come(), None, "none are being made");
    app.ready_work.hold(&[(Kind::Structures, 3, 14, "Lockout")]);
    assert_eq!(
        app.ready_work.structures_to_come().unwrap(),
        "The structures of your disc are still being made, 3 of 14 levels done: ask again in a little"
    );
    app.ready_work.pause(true);
    assert!(app.ready_work.structures_to_come().unwrap().contains("press Go on"));
    app.ready_work.pause(false);
    app.ready_work.hold(&[(Kind::Structures, 14, 14, "")]);
    assert_eq!(app.ready_work.structures_to_come(), None);
}

/// The choice is the person's: it is there in the next ick.
#[test]
fn when_things_are_got_ready_is_kept() {
    let t = Temp::new("ready-when");
    let root = t.0.join("data");
    let mut one = ReadyWork::at(&root);
    assert_eq!(one.mode(), Mode::Automatic);
    one.set_mode(Mode::WhenQuiet).unwrap();
    assert_eq!(ReadyWork::at(&root).mode(), Mode::WhenQuiet);
}

/// A read whose place was given to another is told to stop, and what it
/// says is not heard.
#[test]
fn a_read_that_was_replaced_says_nothing_more() {
    let app = App::new();
    let old = app.ready_work.begin(Kind::Tags);
    drop(old.take(&|| false).expect("nothing holds it back"));
    let new = app.ready_work.begin(Kind::Tags);
    assert!(old.take(&|| false).is_none());
    old.told(5, 9, "old");
    old.gone();
    new.told(1, 9, "Midship");
    assert_eq!((app.ready_work.rows()[0].done, app.ready_work.rows()[0].now.as_str()), (1, "Midship"));
    new.over(Ok(()));
    assert!(!app.ready_work.is_left());
}
