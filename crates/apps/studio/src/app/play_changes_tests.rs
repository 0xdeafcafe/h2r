//! On the invented map and tag layout of `app/tag_tests.rs`.
use super::super::tag_api::{read_tag, set_field};
use super::super::tag_tests::{app as tag_app, weap_id};
use super::super::{Action, ToolKind};
use super::*;
use scenario_edit::{BlockKind, Command, Value as Placed};

struct Temp(std::path::PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2studio-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn set_speed(app: &mut App, speed: f32) {
    let edit = set_field(&app.tags, weap_id(), "speed", &json!(speed)).unwrap();
    app.dispatch(Action::Tag(edit));
}

fn speed(app: &App) -> Value {
    read_tag(&app.tags, weap_id()).unwrap()["fields"]["speed"].clone()
}

fn move_flag(app: &mut App, x: f32) {
    app.session.apply(Command::set(BlockKind::NetgameFlags, 0, "position", Placed::Vec3([x, 3.0, 3.0]))).unwrap();
}

fn flag_x(app: &App) -> f32 {
    app.session.scenario().unwrap().get(BlockKind::NetgameFlags, 0, "position").unwrap().as_vec3().unwrap()[0]
}

fn play(app: &mut App, on: bool) {
    app.pairing.play_state = if on { PlayState::Playing } else { PlayState::Idle };
    app.follow_play();
}

fn undo(app: &mut App) {
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
}

fn names(app: &mut App) -> Vec<String> {
    app.during_play().rows.iter().map(|row| row.name.clone()).collect()
}

#[test]
fn only_what_was_changed_while_the_game_ran_is_listed() {
    let t = Temp::new("play-changes-list");
    let (mut app, ..) = tag_app(&t.0);
    move_flag(&mut app, 5.0);
    app.follow_play();
    assert!(names(&mut app).is_empty(), "nothing with no round");
    play(&mut app, true);
    assert!(names(&mut app).is_empty(), "nothing changed yet");
    move_flag(&mut app, 10.0);
    set_speed(&mut app, 4.0);
    play(&mut app, false);
    move_flag(&mut app, 20.0);

    let listed = app.during_play();
    assert_eq!(listed.rows.len(), 2, "{:?}", names(&mut app));
    assert!(listed.others, "what was moved before and after is not play's");
    assert!(listed.rows[0].reached.tags.len() == 1 && listed.rows[1].reached.level.len() == 1, "the newest first");
}

#[test]
fn a_change_is_put_back_alone_and_undo_brings_it_again() {
    let t = Temp::new("play-changes-back");
    let (mut app, ..) = tag_app(&t.0);
    let was = flag_x(&app);
    play(&mut app, true);
    move_flag(&mut app, 10.0);
    set_speed(&mut app, 4.0);
    play(&mut app, false);

    let moved = app.during_play().rows[1].id;
    app.put_back_played(moved).unwrap();
    assert_eq!((flag_x(&app), speed(&app)), (was, json!(4.0)), "the later change stays");
    assert_eq!(app.during_play().rows.len(), 1);
    undo(&mut app);
    assert_eq!((flag_x(&app), app.during_play().rows.len()), (10.0, 2));

    let sped = app.during_play().rows[0].id;
    app.put_back_played(sped).unwrap();
    assert_eq!((flag_x(&app), speed(&app)), (10.0, json!(2.5)));
    undo(&mut app);
    assert_eq!(speed(&app), json!(4.0));
    assert!(app.put_back_played(9999).is_err());
}

#[test]
fn one_with_a_later_change_on_top_says_so() {
    let t = Temp::new("play-changes-under");
    let (mut app, ..) = tag_app(&t.0);
    play(&mut app, true);
    move_flag(&mut app, 10.0);
    play(&mut app, false);
    // Not of play, and over the same field.
    move_flag(&mut app, 20.0);
    let row = app.during_play().rows[0].clone();
    let why = row.off.clone().expect("it is off");
    assert!(why.contains("later change"), "{why}");
    assert_eq!(app.put_back_played(row.id), Err(why));
    assert_eq!(flag_x(&app), 20.0);
    undo(&mut app);
    assert_eq!(app.during_play().rows[0].off, None);
}

#[test]
fn all_go_back_as_one_step() {
    let t = Temp::new("play-changes-all");
    let (mut app, ..) = tag_app(&t.0);
    let was = flag_x(&app);
    play(&mut app, true);
    move_flag(&mut app, 10.0);
    app.session.seal();
    set_speed(&mut app, 4.0);
    move_flag(&mut app, 20.0);
    play(&mut app, false);
    assert_eq!(app.during_play().rows.len(), 3);
    let (back, failed) = app.put_back_all_played();
    assert_eq!((back, failed), (3, Vec::new()));
    assert_eq!((flag_x(&app), speed(&app), app.during_play().rows.len()), (was, json!(2.5), 0));
    undo(&mut app);
    assert_eq!((flag_x(&app), speed(&app), app.during_play().rows.len()), (20.0, json!(4.0), 3));
}

#[test]
fn a_change_of_several_steps_is_one_row_and_goes_back_whole() {
    let t = Temp::new("play-changes-group");
    let (mut app, ..) = tag_app(&t.0);
    let was = flag_x(&app);
    play(&mut app, true);
    let since = app.step_clock_now();
    move_flag(&mut app, 10.0);
    set_speed(&mut app, 4.0);
    app.keep_together(since, "faster and further".into());
    play(&mut app, false);
    assert_eq!(names(&mut app), ["Faster and further"]);
    let id = app.during_play().rows[0].id;
    app.put_back_played(id).unwrap();
    assert_eq!((flag_x(&app), speed(&app)), (was, json!(2.5)));
    undo(&mut app);
    assert_eq!((flag_x(&app), speed(&app), names(&mut app).len()), (10.0, json!(4.0), 1));
}

#[test]
fn what_is_kept_or_saved_leaves_the_list_and_stays_changed() {
    let t = Temp::new("play-changes-keep");
    let (mut app, ..) = tag_app(&t.0);
    play(&mut app, true);
    move_flag(&mut app, 10.0);
    set_speed(&mut app, 4.0);
    let id = app.during_play().rows[0].id;
    assert_eq!((app.keep_played(Some(id)), app.during_play().rows.len()), (1, 1), "while the round runs too");
    assert_eq!((app.keep_played(None), app.keep_played(None)), (1, 0));
    assert_eq!((flag_x(&app), speed(&app)), (10.0, json!(4.0)));
    move_flag(&mut app, 30.0);
    assert_eq!(app.during_play().rows.len(), 1, "the round goes on");
    app.play_changes_saved();
    assert!(app.during_play().rows.is_empty());
}

#[test]
fn a_drag_over_the_start_of_a_round_is_two_changes() {
    let t = Temp::new("play-changes-drag");
    let (mut app, ..) = tag_app(&t.0);
    set_speed(&mut app, 3.0);
    play(&mut app, true);
    set_speed(&mut app, 4.0);
    let id = app.during_play().rows.first().expect("the part done in play").id;
    app.put_back_played(id).unwrap();
    assert_eq!(speed(&app), json!(3.0), "what was done before the round stays");
}

#[test]
fn what_the_game_says_is_matched_to_the_change_it_is_of() {
    let t = Temp::new("play-changes-facts");
    let (mut app, ..) = tag_app(&t.0);
    play(&mut app, true);
    move_flag(&mut app, 10.0);
    set_speed(&mut app, 4.0);
    let rows = app.during_play().rows;
    let (sped, moved) = (&rows[0].reached, &rows[1].reached);
    let place = json!({"doc": "scenario", "target": {"block": tag_api::block_name(BlockKind::NetgameFlags), "index": 0}, "field": "position"});
    assert!(moved.holds(&app, &place) && !sped.holds(&app, &place));
    let other = json!({"doc": "scenario", "target": {"block": tag_api::block_name(BlockKind::NetgameFlags), "index": 1}, "field": "position"});
    assert!(!moved.holds(&app, &other));
    let field = layout::block(BlockKind::NetgameFlags).field("position").unwrap();
    assert!(moved.holds(&app, &json!({"doc": "journal", "path": sync::path(BlockKind::NetgameFlags, 0, field)})));
    let at = app.tags.tag(weap_id()).unwrap().address;
    assert!(sped.holds(&app, &json!({"doc": "tags", "tag": weap_id().0, "at": at})) && !moved.holds(&app, &json!({"doc": "tags", "tag": weap_id().0, "at": at})));
    assert!(!sped.holds(&app, &json!({"doc": "tags", "tag": weap_id().0, "at": at + 0x20})));
}
