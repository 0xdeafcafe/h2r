//! A short film from its three picks to its file, without a window or a
//! disc.

use std::path::Path;

use film_desk::{Desk, Edit, LineSet, Part, See};
use short_film::{Backdrop, Person, Place, Starter};

use super::Act;
use crate::app::App;
use crate::app::shell_tests::{Temp, app};

pub(crate) fn person() -> Person {
    let cast = film_desk::Cast {
        name: "Johnson".to_owned(),
        model: "bipd:objects/characters/marine/marine".to_owned(),
        map: Some("03a_oldmombasa".to_owned()),
        variant: Some("johnson".to_owned()),
        head_height: 0.6,
        idle: None,
        walk: None,
        dance: None,
    };
    cast.person(1, Place::default())
}

/// `soda`, with two people and a line each, as Start leaves it. There is no
/// disc to pick them from, so they are put in as they are.
pub(crate) fn started(root: &Path) -> App {
    let mut app = app(root);
    app.set_data_root(root.join("data"));
    let mut other = person();
    (other.id, other.name, other.variant) = (2, "Marine".to_owned(), None);
    let film = short_film::starting_film(Starter::TwoPeopleTalking, "soda", 10.0, Backdrop::NeonGrid, vec![person(), other]).unwrap();
    app.film.desk = Some(Desk::new(film));
    app.film_act(&Act::Save {}).unwrap();
    app
}

#[test]
fn a_film_is_started_saved_and_opened_again() {
    let temp = Temp::new("film-start");
    let mut app = app(&temp.0);
    app.set_data_root(temp.0.join("data"));
    assert_eq!(app.film_start_off().as_deref(), Some("Give it a name first"));
    let draft = Act::Draft { name: Some("empty".to_owned()), seconds: Some(8.0), backdrop: None, who: None, what: Some(Starter::Nothing) };
    app.film_act(&draft).unwrap();
    app.film_act(&Act::Start {}).unwrap();
    assert_eq!((app.film_names(), app.film.unsaved()), (vec!["empty".to_owned()], false));

    app.film_edit(&Edit::AddTitle { text: "The end".to_owned(), at: 6.0 }, None).unwrap();
    assert!(app.film.unsaved());
    let why = app.film_act(&Act::New {}).unwrap_err();
    assert!(why.contains("Save"), "what is not saved is not thrown away: {why}");
    app.film_act(&Act::Save {}).unwrap();
    app.film_act(&Act::New {}).unwrap();
    assert!(app.film.desk.is_none());
    app.film_act(&Act::Open { name: "empty".to_owned() }).unwrap();
    assert_eq!(app.film.desk.as_ref().unwrap().film().titles[0].text, "The end");
}

#[test]
fn a_name_that_is_taken_is_not_written_over() {
    let temp = Temp::new("film-taken");
    let mut app = started(&temp.0);
    app.film_act(&Act::New {}).unwrap();
    app.film_act(&Act::Draft { name: Some("Soda".to_owned()), seconds: None, backdrop: None, who: None, what: Some(Starter::Nothing) }).unwrap();
    assert!(app.film_act(&Act::Start {}).unwrap_err().contains("already"));
}

#[test]
fn a_change_is_one_step_and_undone() {
    let temp = Temp::new("film-undo");
    let mut app = started(&temp.0);
    let line = app.film.desk.as_ref().unwrap().film().lines[0].id;
    let was = app.film.desk.as_ref().unwrap().film().lines[0].text.clone();
    let run = app.film.next_run();
    for words in ["That", "That thing", "That thing just ate my dollar."] {
        let set = LineSet { text: Some(words.to_owned()), ..LineSet::default() };
        app.film_edit(&Edit::Line { id: line, set }, Some(run)).unwrap();
    }
    assert_eq!(app.film.steps(true).count(), 1);
    app.film_history(true);
    assert_eq!(app.film.desk.as_ref().unwrap().film().lines[0].text, was);
}

#[test]
fn a_part_shows_what_it_is_about() {
    let temp = Temp::new("film-parts");
    let mut app = started(&temp.0);
    app.film_act(&Act::Part { part: Part::Cameras }).unwrap();
    assert_eq!(app.film.desk.as_ref().unwrap().see, See::Shot);
    app.film_act(&Act::Go { at: 99.0 }).unwrap();
    assert_eq!(app.film.desk.as_ref().unwrap().head, 10.0);
}

#[test]
fn two_looks_of_one_body_are_kept_apart_in_the_file() {
    let temp = Temp::new("film-looks");
    let mut app = started(&temp.0);
    app.film_act(&Act::New {}).unwrap();
    app.film_act(&Act::Open { name: "soda".to_owned() }).unwrap();
    let film = app.film.desk.as_ref().unwrap().film();
    let who: Vec<String> = film.people.iter().map(film_desk::who::of).collect();
    assert_eq!(who, ["bipd:objects/characters/marine/marine#johnson", "bipd:objects/characters/marine/marine"]);
    let two = film.people.clone();
    // A voice picked for the one is not the other's.
    app.film.voices.insert(who[1].clone(), "somebody".to_owned());
    assert_eq!(app.film_voice_of(&two[1]).as_deref(), Some("somebody"));
    assert_eq!(app.film_voice_of(&two[0]).as_deref(), Some("johnson"));
}

#[test]
fn nothing_but_a_press_records() {
    let temp = Temp::new("film-record");
    let mut app = started(&temp.0);
    let line = app.film.desk.as_ref().unwrap().film().lines[0].id;
    assert!(app.film_act(&Act::Record { line }).is_err());
    assert!(app.film.recorder.is_none());
}
