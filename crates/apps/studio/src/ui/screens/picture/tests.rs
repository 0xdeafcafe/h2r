//! The screen over the invented textured map (no game data): its floor is
//! a picture 4 by 4 pixels of one colour.

use std::path::PathBuf;

use scenario_edit::fixture;

use super::hand::Hold;
use super::*;
use crate::app::{tag_api, tag_tests};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button as Mouse, Step};
use crate::ui::screens::parts::open_tag;

const FLOOR: &str = r"levels\test\bitmaps\floor";
const WAS: [u8; 4] = [200, 60, 20, 255];
const PAINT: [u8; 4] = [0x56, 0x63, 0x4a, 255];
const SHEET: &str = "screen-picture>###picture-sheet";

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-picture-screen-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn frames(h: &mut Headless, app: &mut App, n: usize) {
    for _ in 0..n {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn step(h: &mut Headless, app: &mut App, step: &Step) {
    h.step(app, step).unwrap_or_else(|e| panic!("{step:?}: {e}"));
}

fn click(h: &mut Headless, app: &mut App, on: &str) {
    step(h, app, &Step::Click(on.into(), Mouse::Left));
    frames(h, app, 2);
}

/// The map open with its floor in front, once it has read.
fn opened(dir: &Temp) -> (App, Headless) {
    let (mut app, ..) = tag_tests::app_with_registry(&dir.0, fixture::fixture_with_textured_bsp(), tags::registry::Registry::builtin());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let mut actions = Vec::new();
    open_tag(&mut app, BITM, FLOOR, &mut actions);
    for action in actions {
        app.dispatch(action);
    }
    let tag = tag_api::find_tag(app.shown_tags(), &format!("bitm:{FLOOR}")).unwrap();
    assert_eq!(front(&app, app.front_page()), Some(Front::Picture(tag)));
    for _ in 0..200 {
        frames(&mut h, &mut app, 1);
        if h.scene.find(SHEET).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    frames(&mut h, &mut app, 3);
    (app, h)
}

fn shown(app: &App, at: [u32; 2]) -> [u8; 4] {
    app.pixels.canvas().unwrap().pixel(at[0], at[1])
}

/// The open map's own copy of the picture.
fn in_map(app: &App, at: [u32; 2]) -> [u8; 4] {
    let (id, _) = app.pixels.live.unwrap();
    app.textures.open[&id].bitmap.layer(app.pixels.at).unwrap().canvas.pixel(at[0], at[1])
}

fn names(app: &App) -> Vec<String> {
    app.pixels.doc.as_ref().unwrap().layers().iter().map(|n| n.name.clone()).collect()
}

/// Presses at `from`, goes to `to` and lets go.
fn drag(h: &mut Headless, app: &mut App, from: &str, to: &str) {
    for one in [Step::Move(from.into()), Step::Down, Step::Move(to.into()), Step::Up] {
        step(h, app, &one);
    }
    frames(h, app, 2);
}

/// Pixel (`x`, `y`) of the four by four picture, which is fitted 64 points
/// to a pixel in the middle of the sheet.
fn pixel(h: &Headless, x: f32, y: f32) -> String {
    let ([a, b, c, d], _) = h.scene.find(SHEET).unwrap();
    let mid = [(a + c) * 0.5, (b + d) * 0.5];
    format!("{},{}", mid[0] + (x + 0.5 - 2.0) * 64.0, mid[1] + (y + 0.5 - 2.0) * 64.0)
}

#[test]
fn a_picture_opens_with_its_tools_and_its_layers() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("opens");
    let (mut app, mut h) = opened(&dir);
    for part in [SHEET, "strip-picture>##picture-brush", "strip-picture>##picture-line", "strip-picture>##picture-colour-front", "tools-picture>##picture-grid", "pane-picture-layers>##layers-add"] {
        assert!(h.scene.find(part).is_ok(), "{part}");
    }
    assert_eq!((shown(&app, [0, 0]), names(&app).len()), (WAS, 1));

    click(&mut h, &mut app, "tools-picture>###picture-view-1");
    assert_eq!(front(&app, app.front_page()), None, "the tag's own fields are in front");
}

#[test]
fn a_stroke_goes_on_a_layer_of_its_own_and_into_the_level() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("stroke");
    let (mut app, mut h) = opened(&dir);
    let (a, b) = (pixel(&h, 1.0, 1.0), pixel(&h, 2.0, 1.0));
    drag(&mut h, &mut app, &a, &b);
    assert_eq!(names(&app)[1..], ["Paint"]);
    assert_eq!((shown(&app, [1, 1]), in_map(&app, [1, 1])), (PAINT, PAINT));
    let disc = &app.pixels.doc.as_ref().unwrap().layers()[0];
    assert_eq!(disc.canvas().unwrap().pixel(1, 1), WAS, "the disc's is as it was");

    // The next one goes on the same layer.
    drag(&mut h, &mut app, &b, &a);
    assert_eq!(names(&app).len(), 2);

    // Its eye hides it, in the level too.
    let id = app.pixels.doc.as_ref().unwrap().layers()[1].id;
    click(&mut h, &mut app, &format!("pane-picture-layers>##layer-{}-eye", id.0));
    assert_eq!((shown(&app, [1, 1]), in_map(&app, [1, 1])), (WAS, WAS));
    assert!(app.pixels_undo(false).unwrap());
    assert_eq!(in_map(&app, [1, 1]), PAINT);
}

#[test]
fn a_fill_stays_in_the_box_that_is_selected() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("box");
    let (mut app, mut h) = opened(&dir);
    click(&mut h, &mut app, "strip-picture>##picture-box");
    let (a, b) = (pixel(&h, 0.0, 0.0), pixel(&h, 1.0, 1.0));
    drag(&mut h, &mut app, &a, &b);
    let covered = app.pixels.doc.as_ref().unwrap().picture().selection().unwrap().covered();
    assert_eq!((covered.x, covered.y, covered.w, covered.h), (0, 0, 2, 2));

    click(&mut h, &mut app, "strip-picture>##picture-fill");
    click(&mut h, &mut app, &a);
    assert_eq!((shown(&app, [1, 1]), shown(&app, [2, 1])), (PAINT, WAS));

    // A press with the box alone selects nothing again.
    click(&mut h, &mut app, "strip-picture>##picture-box");
    click(&mut h, &mut app, &pixel(&h, 3.0, 3.0));
    assert!(app.pixels.doc.as_ref().unwrap().picture().selection().is_none());
}

#[test]
fn a_smaller_copy_is_looked_at_and_not_painted() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new("copy");
    let (app, _h) = opened(&dir);
    let tag = app.pixels.live.unwrap().0;
    let screen = Picture { state: State::Open, copy: 1, ..Picture::default() };
    assert_eq!(screen.why_not(&app, tag).as_deref(), Some("This is a smaller copy. Paint on the full size"));
    assert_eq!(Picture { copy: 0, ..screen }.why_not(&app, tag), None);
    assert_eq!(tools::first_see(&app), See::Colour, "none of it is clear");
}

#[test]
fn the_disc_s_picture_stays_and_what_is_lifted_from_it_moves() {
    let dir = Temp::new("move");
    let (mut app, ..) = tag_tests::app_with_registry(&dir.0, fixture::fixture_with_textured_bsp(), tags::registry::Registry::builtin());
    app.pixels_open(FLOOR, None).unwrap();
    let how = |app: &App| How { see: See::Colour, copy: 0, around: false, grid: false, mask: false, disc: is_disc(app), off: None };
    let disc = how(&app);
    assert!(disc.disc);
    assert!(sheet::shift_layer(&mut app, &disc, None, [1.0, 0.0]).is_err());
    let part = bitmap_edit::Select::Rectangle { rect: bitmap_edit::Rect::new(0, 0, 1, 1) };
    app.picture_edit(None, |d| {
        let id = d.nodes()[0].id;
        d.write_pixels(id, bitmap_edit::Rect::new(0, 0, 1, 1), &PAINT)?;
        d.select(&part, bitmap_edit::Combine::Replace, 0.0)
    })
    .unwrap();
    // A drag of three frames is one move.
    for by in [1.0, 2.0, 3.0] {
        sheet::shift_layer(&mut app, &disc, Some(1), [by, 0.0]).unwrap();
    }
    assert_eq!(names(&app)[1..], ["Moved"]);
    assert_eq!([0, 1, 2, 3].map(|x| shown(&app, [x, 0])), [PAINT, WAS, WAS, PAINT]);
}

#[test]
fn words_are_a_layer_that_says_what_the_tool_does() {
    let dir = Temp::new("words");
    let (mut app, ..) = tag_tests::app_with_registry(&dir.0, fixture::fixture_with_textured_bsp(), tags::registry::Registry::builtin());
    app.pixels_open(FLOOR, None).unwrap();
    let mut hand = Hand { hold: Hold::Text, words: "Hog".to_owned(), letters: 6.0, ..Hand::default() };
    sheet::put_words(&mut app, &hand.text([0.0, 4.0]), None, None).unwrap();
    let (mut said, mut run) = (Said::default(), Run::default());
    tools::follow_words(&mut app, &mut hand, &mut said, &mut run);
    let words = |app: &App| app.pixels.doc.as_ref().unwrap().layers()[1].text.clone().unwrap();
    hand.words = "Tank".to_owned();
    tools::follow_words(&mut app, &mut hand, &mut said, &mut run);
    assert_eq!((words(&app).text.as_str(), words(&app).at), ("Tank", [0.0, 4.0]));
    // An undo gives the tool the words the layer has.
    app.pixels_undo(false).unwrap();
    tools::follow_words(&mut app, &mut hand, &mut said, &mut run);
    assert_eq!((hand.words.as_str(), words(&app).text.as_str()), ("Hog", "Hog"));
}
