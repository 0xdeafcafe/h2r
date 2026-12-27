use bitmap_edit::Tint;
use scenario_edit::fixture;

use super::*;
use crate::app::level_file::tests::Temp;

const FLOOR: &str = r"levels\test\bitmaps\floor";

fn open(name: &str) -> (Temp, App, TagId) {
    let t = Temp::with(name, &fixture::fixture_with_textured_bsp());
    let mut app = t.open();
    app.sync_tags();
    let id = floor(&app);
    (t, app, id)
}

fn floor(app: &App) -> TagId {
    app.tags.tags().iter().find(|t| t.name == FLOOR).unwrap().id
}

fn night() -> Recolour {
    Recolour {
        light: -0.4,
        tint: Some(Tint { colour: [0.1, 0.5, 0.6], how_far: 0.5, keep_brightness: true }),
        ..Recolour::default()
    }
}

#[test]
fn a_recipe_is_kept_in_the_package_and_read_when_the_level_opens() {
    let (t, mut app, id) = open("recolour-round");
    assert_eq!(app.recolour_off(id), None);
    assert_eq!((app.recolour_kept(id), app.recolours_kept()), (None, Vec::new()));
    let said = app.recolour_keep(&[(id, night())]).unwrap();
    assert_eq!(said, ["1 picture of example recoloured in mine"]);
    assert_eq!(app.recolour_kept(id), Some(night()));
    let file = t.package("mine").join(colours::file("example"));
    assert!(std::fs::read_to_string(&file).unwrap().contains("floor"));
    assert_eq!(app.recolour_keep(&[(id, night())]), Ok(Vec::new()), "nothing to write");
    assert!(!app.is_dirty(), "it is written at once");

    let mut again = t.open();
    again.sync_tags();
    let id = floor(&again);
    assert_eq!(again.recolours_kept(), [(id, night())]);
    let said = again.recolour_keep(&[(id, Recolour::default())]).unwrap();
    assert_eq!(said, ["1 picture of example as the disc has them again"]);
    assert!(!file.exists() && again.recolour_kept(id).is_none());
}

#[test]
fn one_picture_that_cannot_be_recoloured_keeps_none() {
    let (_t, mut app, id) = open("recolour-off");
    let other = app.tags.tags().iter().find(|t| t.group.0 != *b"bitm").unwrap().id;
    let off = app.recolours_off(&[id, other]);
    assert_eq!(off[0], None);
    assert!(off[1].as_ref().unwrap().contains("not a picture"));
    assert!(app.recolour_keep(&[(id, night()), (other, night())]).is_err());
    assert!(app.recolour_keep(&[(id, Recolour { light: 7.0, ..Recolour::default() })]).unwrap_err().contains("the light is 7"));
    assert!(app.recolours_kept().is_empty());
}

#[test]
fn a_document_that_does_not_open_is_not_replaced() {
    let (t, mut app, id) = open("recolour-unread");
    app.recolour_keep(&[(id, night())]).unwrap();
    let file = t.package("mine").join(colours::file("example"));
    std::fs::write(&file, "version = 99\nmap = \"example\"\n").unwrap();
    app.packages_changed();
    let why = app.recolour_keep(&[(id, night())]).unwrap_err();
    assert!(why.contains("mine") && why.contains("version 99"), "{why}");
    assert!(std::fs::read_to_string(&file).unwrap().contains("99"));
}

#[test]
fn what_a_picture_is_for_says_whether_it_has_colours() {
    let why = |usage, path| role_refusal(&role_of(usage, path), usage, path);
    assert_eq!(why(Some(1), r"a\wall"), None);
    assert_eq!(why(None, r"a\sky_cube"), None);
    for (usage, path) in [(Some(2), r"a\wall"), (Some(10), r"a\wall"), (Some(8), r"a\wall"), (None, r"a\wall_bump")] {
        assert!(why(usage, path).unwrap().contains("faces"), "{usage:?} {path}");
    }
    assert!(why(Some(3), r"a\grain").unwrap().contains("laid over"));
    assert!(why(Some(4), r"a\lit").unwrap().contains("the level's light"));
    assert!(why(Some(1), r"a\wall_multipurpose").unwrap().contains("channels"));
}
