//! A level's picture and words over invented maps: a package of the
//! fixture's map, and a disc whose main menu lists it
//! (`map_cards_tests::menu`). No game data.
use std::path::PathBuf;

use scenario_edit::fixture;
use ::workspace::patches::Patch;

use super::super::map_cards_tests::{Temp, maps_folder, yard_picture};
use super::super::{Action, App, ToolKind};
use super::*;

/// A picture `w` by `h` of one colour, as a PNG in a file of its own.
fn picture_file(t: &Temp, name: &str, w: u32, h: u32, colour: [u8; 3]) -> PathBuf {
    let rgba = [colour[0], colour[1], colour[2], 255].repeat((w * h) as usize);
    let path = t.0.join(name);
    std::fs::write(&path, bitmap_edit::encode_png(w, h, &rgba).unwrap()).unwrap();
    path
}

/// The fixture's map, open from a package of its own.
fn packaged(t: &Temp) -> App {
    let map = t.0.join("example.map");
    std::fs::write(&map, fixture::fixture()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(map));
    let form = app.session.form_defaults();
    app.save_map_package(&form);
    assert!(app.session.package_dir().is_some());
    app
}

/// `yard` open from a disc whose lists have it.
fn listed(t: &Temp) -> App {
    let maps = maps_folder(&t.0);
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(maps));
    app.wait_cards();
    app.dispatch(Action::SelectMap("yard".into()));
    assert_eq!(app.loaded_map(), Some("yard"));
    app
}

fn manifest(app: &App) -> content::Manifest {
    app.picture_manifest(app.session.package_dir().unwrap()).unwrap()
}

/// The colour in the middle of the level's picture, and its size.
fn middle(app: &mut App) -> Option<([u8; 3], [u32; 2])> {
    let p = app.picture_now()?;
    let at = ((p.height / 2 * p.width + p.width / 2) * 4) as usize;
    Some(([p.rgba[at], p.rgba[at + 1], p.rgba[at + 2]], [p.width, p.height]))
}

fn undo(app: &mut App) {
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
}

fn redo(app: &mut App) {
    app.dispatch(Action::RedoIn(ToolKind::Scenario));
}

#[test]
fn a_packages_picture_is_set_from_a_file_undone_and_put_back() {
    let t = Temp::new("picture-package");
    let mut app = packaged(&t);
    assert_eq!(middle(&mut app), None);
    assert!(!app.picture_facts().unwrap().older);

    let (red, blue) = (picture_file(&t, "red.png", 1760, 1656, [200, 0, 0]), picture_file(&t, "blue.png", 440, 414, [0, 0, 200]));
    app.picture_from_file(&red).unwrap();
    // What the menus draw it at on a large window, and no more.
    assert_eq!(middle(&mut app), Some(([200, 0, 0], [880, 828])));
    assert_eq!(manifest(&app).package.image.as_deref(), Some("picture.png"));
    app.picture_from_file(&blue).unwrap();
    assert_eq!(middle(&mut app), Some(([0, 0, 200], [440, 414])));
    assert!(app.picture_facts().unwrap().older);

    // Each was one step of the map's Undo.
    undo(&mut app);
    assert_eq!(middle(&mut app).unwrap().0, [200, 0, 0]);
    undo(&mut app);
    assert_eq!((middle(&mut app), manifest(&app).package.image), (None, None));
    let dir = app.picture_dir(app.session.package_dir().unwrap());
    assert!(!dir.join("picture.png").exists(), "no file is left that nothing names");
    redo(&mut app);
    redo(&mut app);
    assert_eq!(middle(&mut app).unwrap().0, [0, 0, 200]);

    app.picture_put_back().unwrap();
    assert_eq!(middle(&mut app), None);
    undo(&mut app);
    assert_eq!(middle(&mut app).unwrap().0, [0, 0, 200]);
    app.picture_clear().unwrap();
    assert_eq!(middle(&mut app), None);
}

#[test]
fn a_packages_words_are_the_games_and_fit_its_lists() {
    let t = Temp::new("picture-words");
    let mut app = packaged(&t);
    let was = app.picture_facts().unwrap();
    assert!(app.picture_words(Some(&"n".repeat(32)), None).unwrap_err().contains("holds 31"));
    assert!(app.picture_words(None, Some(&"d".repeat(128))).unwrap_err().contains("holds 127"));
    assert!(app.picture_words(Some("  "), None).is_err());
    assert_eq!(app.picture_facts().unwrap(), was);

    app.picture_words(Some("Quiet Harbour"), Some("Fog, and a long pier.")).unwrap();
    let m = manifest(&app);
    assert_eq!((m.package.name.as_str(), m.package.description.as_deref()), ("Quiet Harbour", Some("Fog, and a long pier.")));
    // An empty one is none.
    app.picture_words(None, Some("")).unwrap();
    assert_eq!(manifest(&app).package.description, None);
    undo(&mut app);
    undo(&mut app);
    assert_eq!(app.picture_facts().unwrap(), was);
}

#[test]
fn a_picture_that_does_not_read_changes_nothing() {
    let t = Temp::new("picture-bad");
    let mut app = packaged(&t);
    let path = t.0.join("words.png");
    std::fs::write(&path, b"not a picture").unwrap();
    assert!(app.picture_from_file(&path).unwrap_err().contains("not a PNG or JPEG"));
    assert_eq!((middle(&mut app), app.picture_newest()), (None, None));
}

#[test]
fn a_disc_levels_picture_and_words_are_edits_of_the_main_menu() {
    let t = Temp::new("picture-disc");
    let mut app = listed(&t);
    let was = app.picture_facts().unwrap();
    assert_eq!((was.name.as_str(), was.own, was.disc), ("Yard", false, true));
    assert_eq!(app.picture_now().unwrap().rgba, yard_picture());

    let green = picture_file(&t, "green.png", 880, 828, [0, 180, 0]);
    app.picture_from_file(&green).unwrap();
    app.picture_words(Some("The Yard"), None).unwrap();
    let list: Vec<Patch> = app.patches_read(&was.package).unwrap();
    let [picture, words] = list.as_slice() else { panic!("{list:?}") };
    assert_eq!((picture.tag.as_str(), &picture.maps), ("bitm:invented\\yard", &menu()));
    let source = &picture.raw.as_ref().unwrap().source;
    assert_eq!(source, "sources/level-pictures/yard.png");
    // The game's slot, with no mips: its size is the bitmap's.
    let (shown, size) = middle(&mut app).unwrap();
    assert_eq!((shown, size), ([0, 180, 0], [220, 207]));
    assert_eq!((words.tag.as_str(), words.set.len()), ("matg:globals", 1));
    assert_eq!(words.set[0].path, "level_select[0].multiplayer_levels[0].+0xc");
    assert_eq!(text_of(&words.set[0].value).as_deref(), Some("The Yard"));
    // Studio's own card says so too.
    let card = app.halo2_card("yard").unwrap();
    assert_eq!((card.name.as_str(), card.picture.as_ref().unwrap().width), ("The Yard", 220));

    // The disc's own words are no edit.
    app.picture_words(Some("Yard"), None).unwrap();
    assert_eq!(app.patches_read(&was.package).unwrap().len(), 1);
    app.picture_clear().unwrap();
    assert!(app.patches_read(&was.package).unwrap().is_empty());
    assert_eq!(app.picture_now().unwrap().rgba, yard_picture());
    assert_eq!(app.halo2_card("yard").unwrap().name, "Yard");
    undo(&mut app);
    assert_eq!(middle(&mut app).unwrap().0, [0, 180, 0]);
}

#[test]
fn a_step_is_of_the_level_it_was_made_on() {
    let t = Temp::new("picture-steps");
    let mut app = listed(&t);
    app.picture_words(Some("The Yard"), None).unwrap();
    assert!(app.picture_newest().is_some());
    app.dispatch(Action::SelectMap("02_pier".into()));
    assert_eq!(app.picture_newest(), None);
    let facts = app.picture_facts().unwrap();
    assert_eq!(facts.name, "The Pier");
}

#[test]
fn with_no_level_there_is_nothing_to_set() {
    let mut app = App::new();
    assert_eq!(app.picture_off(), Some(NO_LEVEL));
    assert_eq!(app.show_picture(true), Err(NO_LEVEL.to_owned()));
    assert!(!app.map_picture.open() && !app.map_picture.framing());
}

#[test]
fn the_view_is_taken_with_the_frame_up() {
    let t = Temp::new("picture-frame");
    let mut app = packaged(&t);
    assert!(app.picture_from_view().unwrap_err().contains("frame"));
    app.show_picture(true).unwrap();
    assert!(app.map_picture.framing() && app.map_picture.open());
    // Another level has no frame up.
    app.show_picture(false).unwrap();
    assert!(!app.map_picture.framing());
}

#[test]
fn a_text_is_written_as_the_slot_holds_it() {
    let hex = field("Aé", 4);
    assert_eq!(hex, "4100e90000000000");
    assert_eq!(text_of(&Value::from(hex)).as_deref(), Some("Aé"));
    // The last unit is always the end.
    assert_eq!(text_of(&Value::from(field("abcdef", 4))).as_deref(), Some("abc"));
    // A character outside the first plane is two of the game's.
    assert_eq!(units("a\u{1F600}"), 3);
}

#[test]
fn the_part_in_the_frame_is_of_what_is_on_show() {
    // A frame wider than the pane shows its middle.
    let shown = [200.0, 0.0, 1200.0, 900.0];
    let crop = Crop { at: [0.5, 0.5], tall: 0.5 };
    let [x, y, w, h] = part(crop, shown);
    assert!((x + w / 2.0 - 800.0).abs() < 1e-3 && (y + h / 2.0 - 450.0).abs() < 1e-3);
    assert!((h - 450.0).abs() < 1e-3 && (w / h - f64::from(SHAPE)).abs() < 1e-3);
}

#[test]
fn a_picture_is_written_within_what_live_takes() {
    // Noise does not pack as a PNG, so it is a JPEG.
    let (w, h) = (880usize, 828usize);
    let mut seed = 1u32;
    let noise: Vec<u8> = (0..w * h)
        .flat_map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let v = (seed >> 24) as u8 / 2;
            [v, v, v, 255]
        })
        .collect();
    let bytes = encoded(w, h, &noise).unwrap();
    assert!(bytes.len() <= MAX_PREVIEW);
    assert_eq!(content::store::image_kind(&bytes).unwrap(), "jpg");
    let flat = [9u8, 9, 9, 255].repeat(w * h);
    assert_eq!(content::store::image_kind(&encoded(w, h, &flat).unwrap()).unwrap(), "png");
}

#[test]
fn a_picture_set_here_is_known_by_its_file() {
    assert!(set_here("picture.png") && set_here("picture.jpg"));
    assert!(!set_here("preview.png") && !set_here("art/pictures.png"));
}

#[test]
fn the_readback_crop_matches_the_full_picture_without_gpu_row_padding() {
    let (width, height) = (137, 96);
    let rgba: Vec<u8> = (0..height)
        .flat_map(|y| (0..width).flat_map(move |x| [x as u8, y as u8, ((x + y) % 147) as u8, 255]))
        .collect();
    let crop = Crop { at: [0.61, 0.53], tall: 0.45 };
    let copy = CopyRegion::new(crop, width, height);
    assert!(copy.x > 0 && copy.y > 0 && copy.stride > copy.width * 4);
    let mut padded = vec![0xAA; (copy.stride * copy.height) as usize];
    for y in 0..copy.height {
        let start = ((copy.y + y) * width + copy.x) as usize * 4;
        let bytes = copy.width as usize * 4;
        padded[(y * copy.stride) as usize..][..bytes].copy_from_slice(&rgba[start..][..bytes]);
    }
    let full = part(crop, [0.0, 0.0, width.into(), height.into()]);
    assert_eq!(
        size::kept(width as usize, height as usize, &rgba, full),
        size::kept(copy.width as usize, copy.height as usize, &copy.unpad_rows(&padded), copy.rect),
    );
}
