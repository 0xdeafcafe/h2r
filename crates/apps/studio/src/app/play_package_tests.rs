//! What Play takes along of a package, on the invented map. No game data.
use ::content::package::Kind;
use scenario_edit::save::PreviewSnapshot;

use super::super::level_file::tests::Temp;
use super::super::package_doc;
use super::*;

/// A damage effect of our own.
pub(crate) const STORM: &str = "fields:\n  damage_lower_bound: 5.0\n";

/// A damage effect of ours, called `name`, in package `id`.
pub(crate) fn put_tag(app: &App, id: &str, name: &str, source: &str) {
    let data = app.data_root();
    let dir = data.join(::workspace::PACKAGES_DIR).join(id);
    let file = format!("{name}.jpt!.yaml");
    std::fs::write(dir.join(&file), source).unwrap();
    package_doc::relock(&dir).unwrap();
    package_doc::ensure_items(&data, id, &[(Kind::Tag, file, Some(format!("objects\\test\\{name}")))]).unwrap();
    package_doc::relock(&dir).unwrap();
    app.packages_changed();
}

/// Whether the map `file` has the damage effect `name`.
pub(crate) fn has_tag(file: &Path, name: &str) -> bool {
    let path = format!("objects\\test\\{name}");
    let map = Map::open(file).unwrap();
    map.tags().iter().any(|t| t.group == FourCC(*b"jpt!") && t.name.as_deref() == Some(path.as_str()))
}

fn front(app: &mut App) -> Option<Arc<With>> {
    app.read_play_package();
    app.play_with().cloned()
}

fn copy(t: &Temp, app: &App) -> std::path::PathBuf {
    let copy = t.data().join("copy.map");
    let scenario = app.session.scenario().unwrap();
    PreviewSnapshot::new(scenario).write_like(app.session.source().unwrap(), &copy, None).unwrap();
    copy
}

#[test]
fn the_package_in_front_goes_over_the_play_copy() {
    let t = Temp::with("play-with", &scenario_edit::fixture::fixture_retail());
    let mut app = t.open();
    assert!(front(&mut app).is_none(), "it changes nothing here");
    assert_eq!(app.set_play_with(true).unwrap_err(), "no package that is on changes the open level");
    put_tag(&app, "mine", "storm", STORM);
    let with = front(&mut app).expect("it adds a tag");
    assert_eq!((with.id.as_str(), with.name.as_str()), ("mine", "mine"));

    let copy = copy(&t, &app);
    assert!(!has_tag(&copy, "storm"));
    build_over_copy(&copy, &with, &app.tags_root()).unwrap();
    assert!(has_tag(&copy, "storm"));
    // A tag the copy has already is not added again.
    let built = std::fs::read(&copy).unwrap();
    build_over_copy(&copy, &with, &app.tags_root()).unwrap();
    assert!(std::fs::read(&copy).unwrap() == built);

    app.set_play_with(false).unwrap();
    assert!(app.play_with().is_none());
    assert!(app.play_package_front().is_some(), "Play's menu still offers it");
    app.set_play_with(true).unwrap();
    assert_eq!(app.play_with().unwrap().key, with.key);
}

#[test]
fn the_key_is_what_goes_in() {
    let t = Temp::with("play-with-key", &scenario_edit::fixture::fixture());
    let mut app = t.open();
    t.package("other");
    put_tag(&app, "mine", "storm", STORM);
    let first = front(&mut app).unwrap().key.clone();
    put_tag(&app, "other", "rain", STORM);
    assert_eq!(front(&mut app).unwrap().key, first, "another package is not in front");
    put_tag(&app, "mine", "storm", "fields:\n  damage_lower_bound: 7.0\n");
    assert_ne!(front(&mut app).unwrap().key, first);
}

#[test]
fn the_package_saved_to_is_in_front_until_saves_go_elsewhere() {
    let t = Temp::with("play-with-saved", &scenario_edit::fixture::fixture());
    let mut app = t.open();
    t.package("other");
    put_tag(&app, "mine", "storm", STORM);
    put_tag(&app, "other", "rain", STORM);
    assert_eq!(front(&mut app).unwrap().id, "mine");
    app.play_sound_saved("other");
    assert_eq!(front(&mut app).unwrap().id, "other");

    let target = |app: &App, id: &str| {
        package_doc::edit_target(&app.data_root(), Some(id), false).unwrap();
        app.packages_changed();
    };
    target(&app, "other");
    app.play_sound_saved("mine");
    assert_eq!(front(&mut app).unwrap().id, "mine");
    t.package("third");
    target(&app, "third");
    assert!(front(&mut app).is_none(), "saves go to one that has nothing for the level");
}

#[test]
fn a_level_plays_with_the_package_it_is_saved_in() {
    let t = Temp::with("play-with-home", &scenario_edit::fixture::fixture());
    let mut app = t.open();
    put_tag(&app, "mine", "storm", STORM);
    t.package("lists");
    package_doc::edit_target(&app.data_root(), Some("lists"), false).unwrap();
    app.packages_changed();
    assert!(front(&mut app).is_none(), "the level is saved in no package");
    app.level_file.package = Some("mine".into());
    assert_eq!(front(&mut app).unwrap().id, "mine");
    put_tag(&app, "lists", "rain", STORM);
    assert_eq!(front(&mut app).unwrap().id, "lists", "the one saves go to comes first");
}

#[test]
fn a_saved_sound_is_silent_until_the_game_audio_is_on() {
    let t = Temp::with("play-with-silent", &scenario_edit::fixture::fixture());
    let mut app = t.open();
    assert!(!app.saved_sound_is_silent());
    app.play_sound_saved("mine");
    assert!(app.saved_sound_is_silent());
    app.pairing.game_audio = true;
    assert!(!app.saved_sound_is_silent());
}

/// The document's values are the play copy's: a line goes in only while the
/// document says something else.
#[test]
fn only_the_lines_the_document_lacks_go_in() {
    use super::super::tag_tests;
    use crate::app::Action;
    const WEAPON: &str = r"weap:objects\test\blaster";
    let t = Temp::with("play-with-lines", &scenario_edit::fixture::fixture());
    let (mut app, ..) = tag_tests::app_with_registry(t.data().parent().unwrap(), tag_tests::map(), tag_tests::registry());
    app.edits_to_target();
    let data = app.data_root();
    package_doc::new(&data, "mine", "Mine").unwrap();
    package_doc::edit_target(&data, Some("mine"), false).unwrap();
    let dir = data.join(::workspace::PACKAGES_DIR).join("mine");
    std::fs::write(dir.join("fast.yaml"), format!("- tag: '{WEAPON}'\n  set:\n  - {{path: speed, value: 9.5}}\n")).unwrap();
    package_doc::ensure_items(&data, "mine", &[(Kind::Edits, "fast.yaml".into(), None)]).unwrap();
    package_doc::relock(&dir).unwrap();
    app.packages_changed();

    let with = front(&mut app).expect("the document has another speed");
    let text = with.goes[0].text.as_deref().map(|t| String::from_utf8(t.to_vec()).unwrap()).unwrap();
    assert_eq!(with.goes.len(), 1);
    assert!(text.contains("speed") && text.contains("9.5"), "{text}");

    let id = app.tags.tags().iter().find(|t| t.group == FourCC(*b"weap")).unwrap().id;
    let same = tag_api::set_field(&app.tags, id, "speed", &serde_json::json!(9.5)).unwrap();
    app.dispatch(Action::Tag(same));
    assert!(front(&mut app).is_none(), "the document says it");
    // A change of it that is not saved is the document's.
    let other = tag_api::set_field(&app.tags, id, "speed", &serde_json::json!(2.0)).unwrap();
    app.dispatch(Action::Tag(other));
    assert!(front(&mut app).is_none());
}
