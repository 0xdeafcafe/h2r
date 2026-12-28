//! The page as a person works it, over an invented track in a package of
//! its own (no game data).

use std::path::Path;

use super::*;
use crate::app::Action;
use crate::app::assets::camera_track::{Track, source_text};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button as Mouse, Step};
use crate::ui::kit::sweep;

const ITEM: &str = "item:track-page:0";
const SIDE: &str = "screen-camera-track>##track-side";
const TOOLS: &str = "tools-camera-track>";
const POINT_PANE: &str = "pane-camera-track-point>";
const POINTS_PANE: &str = "pane-camera-track-points>";

/// Nine points round a marker one up, from over it to under it.
fn invented() -> Vec<Point> {
    let at = |i: i32| (-90.0 + 22.5 * i as f32).to_radians();
    (0..9).map(at).map(|r| Point::at_pitch([-3.0 * r.cos(), 0.25, 1.0 - 3.0 * r.sin()], r)).collect()
}

fn package(data: &Path, points: Vec<Point>) {
    let dir = data.join("packages/track-page");
    std::fs::create_dir_all(dir.join("tags")).unwrap();
    let toml = "[package]\nformat = 1\nid = \"track-page\"\nname = \"Track page\"\n\n[[item]]\nkind = \"tag\"\nsource = \"tags/test.trak.yaml\"\ntag = \"camera\\\\test\"\n";
    std::fs::write(dir.join("package.toml"), toml).unwrap();
    std::fs::write(dir.join("tags/test.trak.yaml"), source_text(&Track { flags: 0, points })).unwrap();
}

fn written(data: &Path) -> String {
    std::fs::read_to_string(data.join("packages/track-page/tags/test.trak.yaml")).unwrap()
}

fn step(h: &mut Headless, app: &mut App, step: Step) {
    let said = format!("{step:?}");
    h.step(app, &step).unwrap_or_else(|e| panic!("{said}: {e}"));
    h.frames(app, 3).unwrap();
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    step(h, app, Step::Click(part.to_owned(), Mouse::Left));
}

/// `test` on the page of a track of `points`, with the data's root.
fn page(name: &str, points: Vec<Point>, test: impl FnOnce(&mut Headless, &mut App, &Path)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new(name);
    let data = dir.0.join("data");
    package(&data, points);
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let mut app = App::new();
    app.set_data_root(data.clone());
    assert!(app.open_source_asset(ITEM, true));
    h.frames(&mut app, 4).unwrap();
    test(&mut h, &mut app, &data);
    track::with(|e| *e = track::Edit::default());
}

fn points() -> Vec<Point> {
    track::with(|e| e.track.points.clone())
}

fn on() -> Option<usize> {
    track::with(|e| e.selected)
}

/// Point `i` on the picture, as a target for the pointer.
fn spot(h: &Headless, i: usize) -> String {
    let ([a, b, c, d], _) = h.scene.find(SIDE).unwrap();
    let spots: Vec<Spot> = points().iter().map(|p| Spot { at: [p.position[0], p.position[2]], ..Spot::default() }).collect();
    let [x, y] = sweep::spot(&spots, [c - a, d - b], i);
    format!("{SIDE}@{x:.0},{y:.0}")
}

#[test]
fn a_point_is_picked_in_the_picture_and_a_click_writes_nothing() {
    page("track-pick", invented(), |h, app, data| {
        let was = written(data);
        let at = spot(h, 5);
        press(h, app, &at);
        assert_eq!(on(), Some(5));
        assert_eq!((points(), written(data)), (invented(), was));
        assert_eq!(app.camera_track_can(ITEM), (false, false), "a click is no step");
    });
}

#[test]
fn a_drag_in_the_picture_is_one_step_and_moves_that_point_alone() {
    page("track-drag", invented(), |h, app, data| {
        let (from, to) = (spot(h, 4), spot(h, 6));
        for s in [Step::Hover(from), Step::Down, Step::Move(to), Step::Up] {
            step(h, app, s);
        }
        let now = points();
        assert_ne!(now[4].position, invented()[4].position);
        assert_eq!(now[4].position[1], 0.25, "how far left it is stays");
        for i in (0..9).filter(|i| *i != 4) {
            assert_eq!(now[i], invented()[i], "point {i}");
        }
        assert_eq!(app.camera_track_can(ITEM), (true, false));
        app.dispatch(Action::Undo);
        assert_eq!(points()[4].position, invented()[4].position, "the one step takes all of it back");
        assert!(written(data).contains("control_points[4]"));
    });
}

#[test]
fn a_value_that_is_typed_is_one_step_when_it_is_left() {
    page("track-type", invented(), |h, app, _| {
        press(h, app, &format!("{POINTS_PANE}###track-point-3"));
        assert_eq!(on(), Some(3));
        press(h, app, &format!("{POINT_PANE}##track-up-3"));
        step(h, app, Step::Type("2.5".into()));
        assert_eq!(crate::ui::kit::number::number_typing().as_deref(), Some("2.5"));
        step(h, app, Step::Key(Key::Enter, 1));
        assert_eq!(points()[3].position[2], 2.5);
        assert!(!app.camera_track_in_gesture(), "it is over");
        app.dispatch(Action::Undo);
        assert_eq!(points(), invented(), "one step, not one a letter");
        assert_eq!(app.camera_track_can(ITEM), (false, true));
    });
}

#[test]
fn a_point_is_added_after_the_one_picked_and_removed_again() {
    page("track-add", invented(), |h, app, _| {
        let add = format!("{TOOLS}##track-after");
        press(h, app, &add);
        assert_eq!(points().len(), 9, "none is picked");
        press(h, app, &format!("{POINTS_PANE}###track-point-2"));
        press(h, app, &add);
        assert_eq!((points().len(), on()), (10, Some(3)), "the new one is picked");
        press(h, app, &format!("{TOOLS}##track-remove"));
        assert_eq!(points(), invented());
        press(h, app, &format!("{TOOLS}##track-remove"));
        assert_eq!(points().len(), 9, "a track has 9 at least");
    });
}

#[test]
fn a_track_that_falls_is_put_right_from_the_checks() {
    let mut falls = invented();
    for p in &mut falls {
        p.orientation = jma::conj(p.orientation);
    }
    page("track-check", falls, |h, app, _| {
        assert!(!ct::check(&points()).is_empty());
        press(h, app, &format!("{TOOLS}##track-flip"));
        assert_eq!(ct::check(&points()), Vec::new());
    });
}

#[test]
fn what_a_point_can_not_do_says_why() {
    let nine = invented();
    assert_eq!(Does::After.off(&nine, None), Some("Pick a point first"));
    assert!(Does::Remove.off(&nine, Some(2)).is_some(), "9 at least");
    assert!(Does::Before.off(&nine, Some(0)).is_some() && Does::After.off(&nine, Some(8)).is_some(), "past straight down and up");
    assert!(Does::TradeBefore.off(&nine, Some(0)).is_some() && Does::TradeAfter.off(&nine, Some(8)).is_some());
    assert_eq!(Does::TradeAfter.edit(&nine, Some(3)), Some((PointEdit::Swap(3), Some(4))), "the place goes with it");
    assert_eq!(Does::Before.edit(&nine, Some(3)), Some((PointEdit::Insert { after: Some(2) }, Some(3))));
}
