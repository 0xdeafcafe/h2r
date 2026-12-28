//! Every shape at once, over `hud_edit`'s invented map.

use std::path::PathBuf;

use hud_edit::shapes::WINDOWS;
use hud_edit::{Value, WidgetKey, WidgetKind};

use super::*;
use crate::app::Action;
use crate::app::menus::{MenusAction, Size};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const FIRST: WidgetKey = WidgetKey { kind: WidgetKind::Bitmap, index: 0 };
const PLAYER: &str = r"invented\hud\player";

fn open(name: &str) -> (Temp, App, Front) {
    let dir = std::env::temp_dir().join(format!("h2studio-shapes-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("hudtest.map");
    std::fs::write(&path, hud_edit::fixture::build().0).unwrap();
    let mut app = App::new();
    app.set_data_root(dir.join("data"));
    app.dispatch(Action::OpenSource(path));
    app.inline(|app| app.dispatch(Action::BrowseTags(Some("hudtest".into()))));
    let id = crate::app::tag_api::find_tag(app.shown_tags(), &format!("nhdt:{PLAYER}")).expect("the map has it");
    let address = app.tag_address(id).unwrap();
    app.hop_to(address, "primary");
    // Its page does this as it is drawn.
    assert!(app.hud_show_tag(PLAYER));
    let front = app.flat_front().expect("it is in front");
    assert!(app.pieces(&front).is_some(), "{:?}", app.hud.why);
    (Temp(dir), app, front)
}

/// Piece `id` from the left and from the right of its cell.
fn margins(sheet: &Sheet, cell: usize, id: &str) -> [f32; 2] {
    let cell = &sheet.cells[cell];
    let at = cell.spots.iter().find(|s| s.piece.id == id).expect("it is in every cell").at();
    [at[0] - cell.frame[0], cell.frame[2] - at[2]]
}

#[test]
fn a_piece_keeps_its_distance_from_its_corner_in_every_window() {
    let (_t, mut app, front) = open("corner");
    app.shapes.on = true;
    for corner in [1, 0] {
        app.dispatch(Action::HudSet(FIRST, "anchor".into(), Value::Int(corner), false));
        let sheet = app.flat_shapes(&front).unwrap();
        assert_eq!(sheet.cells.len(), 3 * app.menus.windows().len());
        let side = usize::from(corner == 0);
        for mode in Mode::ALL {
            let of = |window| margins(&sheet, sheet.cell(window, mode).unwrap(), "bitmap:0");
            let narrow = of(0);
            for window in 1..WINDOWS.len() {
                let wide = of(window);
                assert!((wide[side] - narrow[side]).abs() <= 1.0, "{mode:?} {window}: {wide:?} {narrow:?}");
                assert!(wide[1 - side] > narrow[1 - side] + 50.0, "{mode:?} {window}: {wide:?} {narrow:?}");
            }
        }
    }
}

#[test]
fn a_sheet_is_drawn_again_only_for_another_picture() {
    let (_t, mut app, front) = open("again");
    assert!(app.flat_shapes(&front).is_none(), "at 4:3 the picture is the window");
    app.shapes.on = true;
    let first = app.flat_shapes(&front).unwrap();
    assert!(Arc::ptr_eq(&first, &app.flat_shapes(&front).unwrap()));
    app.shapes.centred = true;
    let centred = app.flat_shapes(&front).unwrap();
    assert!(!Arc::ptr_eq(&first, &centred));
    assert_ne!(first.picture, centred.picture);
    let (x, y) = app.hud.offset(FIRST).unwrap();
    app.dispatch(Action::HudPut(FIRST, vec![("x0", Value::Int(i64::from(x) + 9)), ("y0", Value::Int(y.into()))], "place".into(), None));
    let moved = app.flat_shapes(&front).unwrap();
    assert_ne!(moved.picture, centred.picture);
}

#[test]
fn a_box_on_the_sheet_is_the_same_one_at_640_by_480() {
    let (_t, mut app, front) = open("back");
    app.shapes.on = true;
    let sheet = app.flat_shapes(&front).unwrap();
    let wide = &sheet.cells[sheet.cell(2, Mode::Full).unwrap()];
    for spot in &wide.spots {
        assert_eq!(spot.back(spot.at()), spot.piece.at);
        let [from, _] = spot.held().expect("a corner holds it");
        let [left, top, right, bottom] = wide.frame;
        assert!([left, right, (left + right) * 0.5].iter().any(|x| (x - from[0]).abs() <= 1.0), "{from:?}");
        assert!([top, bottom, (top + bottom) * 0.5].iter().any(|y| (y - from[1]).abs() <= 1.0), "{from:?}");
    }
}

#[test]
fn a_menu_is_in_the_middle_of_every_window() {
    let mut app = App::new();
    app.ui_screens.edit.ours.set_checkout(None);
    let front = Front::Ours("kit.example".into());
    let states = crate::app::UiScreens::tree().into_iter().find(|(n, _)| *n == "kit.example").unwrap().1;
    app.dispatch(Action::UiPick(crate::app::Pick::Native { screen: "kit.example".into(), state: states[0].clone() }));
    assert!(app.ui_screens.background().is_some(), "ours has its background");
    app.shapes.on = true;
    let sheet = app.flat_shapes(&front).unwrap();
    assert_eq!(sheet.cells.len(), app.menus.windows().len());
    let of = |n: usize| margins(&sheet, n, "title");
    assert_eq!(of(1), of(0), "the safe area goes with it");
    let left = |n: usize| sheet.cells[n].spots[0].at()[0] - sheet.cells[n].spots[0].piece.at[0];
    assert_eq!(left(1) - left(0), (640.0 + shape::GAP as f32) + 107.0);
}

#[test]
fn a_window_of_any_size_is_drawn_alone() {
    let (_t, mut app, front) = open("alone");
    for (size, wide) in [(Size::Hd, 853), (Size::Wide, 1120), (Size::Own, 700)] {
        app.run_menus(if size == Size::Own { MenusAction::Own(700) } else { MenusAction::Size(size) });
        let sheet = app.flat_shapes(&front).unwrap();
        assert_eq!(sheet.cells.len(), 1);
        assert_eq!(sheet.size(), [wide as f32, 480.0]);
    }
    app.run_menus(MenusAction::Size(Size::Tv));
    assert!(app.flat_shapes(&front).is_none());
}

#[test]
fn the_tool_shows_the_drawing_as_it_is_now() {
    let mut app = App::new();
    app.board.show = Show::Before;
    app.shapes_flip();
    assert!(app.shapes_shown() && app.board.show == Show::Now);
    app.board.show = Show::Before;
    assert!(!app.shapes_shown(), "one shape is compared");
    app.shapes_flip();
    assert!(app.shapes_shown(), "a press shows them again");
    app.shapes_flip();
    assert!(!app.shapes_shown());
}
