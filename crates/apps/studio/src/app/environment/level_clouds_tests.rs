use timeline::host_clock::Instant;

use super::super::super::environment_undo::last_level_clouds;
use super::super::level_docs;
use super::*;
use crate::app::Action;
use crate::app::map_cards_tests::Temp;

fn opened(t: &Temp) -> App {
    let map = t.0.join("example.map");
    std::fs::write(&map, scenario_edit::fixture::fixture()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(map));
    level_docs::tick(&mut app, Instant::now());
    app
}

#[test]
fn a_levels_clouds_are_a_tag_of_the_package_that_a_build_puts_in_its_map() {
    let t = Temp::new("level-clouds-file");
    let mut app = opened(&t);
    let data = t.0.join("data");
    assert_eq!(read(&data, "scratch", "example"), Ok(None), "there is no package yet");

    let layer = SkyClouds { coverage: 0.7, wind: [3.0, -1.5], keep_painted: true, ..SkyClouds::default() };
    swap(&mut app, Some(layer));
    level_docs::flush(&mut app);
    assert_eq!(app.pairing.environment.own.problem(), None);
    assert_eq!(read(&data, "scratch", "example"), Ok(Some(layer)));
    assert_eq!(read(&data, "scratch", "another"), Ok(None), "each level has its own");
    let items = || package_doc::manifest_of(&data, "scratch").unwrap().items;
    let [item] = &items()[..] else { panic!("one item") };
    assert_eq!((item.kind, item.source.as_deref(), item.tag.as_deref()), (Kind::Tag, Some("tags/example.clds.yaml"), Some(r"sky\clouds")));
    assert_eq!(item.maps, Maps::Names(vec!["example".into()]));

    swap(&mut app, None);
    level_docs::flush(&mut app);
    assert!(items().is_empty() && read(&data, "scratch", "example") == Ok(None), "none is no document");
}

#[test]
fn clouds_are_added_changed_and_taken_out_a_step_at_a_time() {
    let t = Temp::new("level-clouds-undo");
    let mut app = opened(&t);
    let first = add(&mut app).unwrap();
    assert_eq!((now(&app), were(&app)), (Some(first), Some(first)));
    assert!(add(&mut app).unwrap_err().contains("already"));
    let more = SkyClouds { coverage: 0.9, ..first };
    let was = swap(&mut app, Some(more));
    super::super::super::environment_undo::note_level_clouds(&mut app, was);
    assert_eq!((last_level_clouds(&app), were(&app)), (Some(Some(first)), Some(first)), "Put back goes to the ones it was given");
    remove(&mut app).unwrap();
    assert_eq!(now(&app), None);

    for there in [Some(more), Some(first), None] {
        assert!(app.environment_undo_redo(true));
        assert_eq!(now(&app), there);
    }
    assert!(!app.environment_undo_redo(true), "that was all of it");
    for there in [Some(first), Some(more), None] {
        assert!(app.environment_undo_redo(false));
        assert_eq!(now(&app), there);
    }
    assert_eq!(add(&mut app).unwrap(), more, "adding them brings the same ones back");
}

#[test]
fn a_map_made_here_has_its_clouds_in_its_sky() {
    let t = Temp::new("level-clouds-made");
    let mut app = opened(&t);
    let layer = SkyClouds { coverage: 0.6, ..SkyClouds::default() };
    let own = &mut app.pairing.environment.own;
    own.made = Some(super::super::level_sky::Made { eye: [0.0; 3], worn: None });
    assert!(add(&mut app).unwrap_err().contains("a sky first"));
    let depth = crate::app::clouds::fields_text(&layer);
    app.pairing.environment.own.sky = level_docs::Kept::read(Ok(Some(sky_edit::Sky { depth, ..sky_edit::Sky::default() })));
    assert_eq!(now(&app), Some(layer));
    // An edit is held until it is written, and so is taking them out.
    let more = SkyClouds { coverage: 0.9, ..layer };
    assert_eq!((swap(&mut app, Some(more)), now(&app)), (Some(layer), Some(more)));
    assert_eq!((swap(&mut app, None), now(&app)), (Some(more), None));
}

#[test]
fn clouds_of_the_games_own_are_shown_and_stay_and_a_file_that_does_not_read_is_left() {
    let t = Temp::new("level-clouds-given");
    let mut app = opened(&t);
    let own = &mut app.pairing.environment.own;
    own.clouds_given = Some(SkyClouds { coverage: 0.3, ..SkyClouds::default() });
    assert_eq!(now(&app).map(|c| c.coverage), Some(0.3));
    assert_eq!((add(&mut app), remove(&mut app)), (Err(GIVEN.to_owned()), Err(GIVEN.to_owned())));

    let own = &mut app.pairing.environment.own;
    own.clouds_given = None;
    own.clouds = level_docs::Kept::read(Err("line 3".to_owned()));
    assert_eq!((now(&app), unread(&app)), (None, Some("line 3")));
    assert!(add(&mut app).unwrap_err().contains("line 3"));
    assert!(!app.pairing.environment.own.clouds.waits(), "nothing is written over it");
}
