use super::*;
use crate::app::map_cards_tests::Temp;

/// ick over its own data, saving to a package of the user's.
fn at_home(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    let data = app.data_root();
    package_doc::new(&data, "mine", "Mine").unwrap();
    app.saves_go_to(Some("mine")).unwrap();
    app
}

fn attempt(app: &mut App, id: &str) {
    app.dispatch(Action::TryIt { id: id.to_owned(), landed: false });
    app.wait_loads();
}

#[test]
fn a_try_is_kept_in_practice_and_saves_go_back_after() {
    let t = Temp::new("practice-saves");
    let mut app = at_home(&t);
    assert_eq!(app.practice(), Practice { things: None, saves: false, before: false });
    attempt(&mut app, "game-type");
    assert_eq!(app.practice(), Practice { things: Some(0), saves: true, before: false });
    assert_eq!(app.practice_before().as_deref(), Some("mine"));
    assert!(app.rules.opened, "the script editor opened");

    // A second try does not forget where saves went.
    attempt(&mut app, "voice");
    assert_eq!(app.practice_before().as_deref(), Some("mine"));
    app.practice_do(PracticeAct::Leave).unwrap();
    assert_eq!((app.patch_package(None).as_str(), app.practice().things), ("mine", Some(0)));
}

#[test]
fn nothing_is_tried_while_a_change_of_ones_own_is_not_saved() {
    let t = Temp::new("practice-unsaved");
    let mut app = at_home(&t);
    app.dispatch(Action::NewDefaultHopper);
    app.hoppers.edit(|h| h[0].title = "Changed".into());
    assert!(app.unsaved_count() > 0);
    let voice = guide::topic("voice").unwrap();
    assert_eq!(app.try_off(voice).as_deref(), Some(UNSAVED));
    attempt(&mut app, "voice");
    assert_eq!(app.practice().things, None, "no package was made");
    assert_eq!(app.patch_package(None), "mine");
}

/// What is thrown away can be put back, and the user's own packages are
/// never touched by any of it.
#[test]
fn practice_is_begun_again_thrown_away_and_put_back() {
    let t = Temp::new("practice-again");
    let mut app = at_home(&t);
    attempt(&mut app, "voice");
    let note = app.practice_dir().join("note.txt");
    std::fs::write(&note, "mine").unwrap();

    app.practice_do(PracticeAct::Again).unwrap();
    assert_eq!(app.practice(), Practice { things: Some(0), saves: true, before: true });
    assert!(!note.exists());
    // The one there is takes the place of the one put back.
    app.practice_do(PracticeAct::Back).unwrap();
    assert!(note.exists() && app.practice().before);
    app.practice_do(PracticeAct::Throw).unwrap();
    assert_eq!(app.practice(), Practice { things: None, saves: false, before: true });
    assert_eq!(app.patch_package(None), "mine");
    assert!(app.practice_do(PracticeAct::Throw).is_err(), "there is none");
    app.practice_do(PracticeAct::Back).unwrap();
    assert!(note.exists() && !app.practice().before);
    assert!(app.data_root().join(::workspace::PACKAGES_DIR).join("mine").is_dir());
}

#[test]
fn what_is_tried_in_a_level_needs_the_disc_that_has_it() {
    let t = Temp::new("practice-disc");
    let mut app = at_home(&t);
    let offs = app.try_offs();
    for (topic, off) in guide::TOPICS.iter().zip(&offs) {
        assert_eq!(off.is_some(), !topic.level.is_empty(), "{}: {off:?}", topic.id);
    }
    attempt(&mut app, "level");
    assert_eq!(app.practice().things, None, "nothing was made for it");
}

/// A level that has just landed still had the tags of the level before, whose
/// ids are other things in it: "A sound" tried a shader pass of Zanzibar.
#[test]
fn a_try_looks_among_the_tags_of_the_level_that_landed() {
    use crate::app::{TagDoc, shell::Doc, tag_tests};
    let t = Temp::new("practice-tags");
    let (mut app, ..) = tag_tests::opened_with_registry(&t.0, tag_tests::map(), tag_tests::registry());
    // As it is until something asks for them.
    app.tags = TagDoc::new(tag_tests::registry());
    app.try_there(Tries::Tag(*b"weap", &[""])).unwrap();
    assert_eq!(app.front_doc(), Some(Doc::Tag(tag_tests::weap_id())));
}
