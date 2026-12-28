//! A HUD of a map that is looked in, over `hud_edit`'s invented one.

use std::path::PathBuf;

use hud_edit::{Mode, Value, WidgetKey, WidgetKind};

use super::{differing, held_to};
use crate::app::{Action, App, ToolKind};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const FIRST: WidgetKey = WidgetKey { kind: WidgetKind::Bitmap, index: 0 };

fn open(tag: &str) -> (Temp, App) {
    let dir = std::env::temp_dir().join(format!("h2studio-huddoc-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("hudtest.map");
    std::fs::write(&path, hud_edit::fixture::build().0).unwrap();
    let mut app = App::new();
    app.set_data_root(dir.join("data"));
    app.dispatch(Action::OpenSource(path));
    app.inline(|app| app.dispatch(Action::BrowseTags(Some("hudtest".into()))));
    assert_eq!(app.browsing(), Some("hudtest"));
    assert!(app.hud_show_tag("invented\\hud\\player"), "the map has it");
    assert_eq!(app.hud.why, None);
    assert!(app.hud.follows.is_some());
    (Temp(dir), app)
}

fn at(app: &App) -> (i16, i16) {
    app.hud.offset(FIRST).unwrap()
}

#[test]
fn an_edit_is_the_documents_and_so_is_its_undo() {
    let (_t, mut app) = open("undo");
    let (x, y) = at(&app);
    for by in 1..4 {
        app.dispatch(Action::HudPut(FIRST, vec![("x0", Value::Int(i64::from(x) + by)), ("y0", Value::Int(i64::from(y) - by))], "place".into(), Some(7)));
    }
    assert_eq!(at(&app), (x + 3, y - 3));
    assert!(!app.tool_dirty(ToolKind::Hud), "the tool has nothing to save");
    assert!(app.shown_tags_mut().undo().is_some());
    app.hud_follow();
    assert_eq!(at(&app), (x, y), "a drag is one step");
    assert!(!app.shown_tags().can_undo());
}

#[test]
fn the_calls_of_a_drag_join() {
    let (_t, mut app) = open("calls");
    let was = at(&app);
    for (i, x) in [41, 45, 60].into_iter().enumerate() {
        app.dispatch(Action::HudMove(FIRST, (x, 9), i > 0));
    }
    app.dispatch(Action::HudSet(FIRST, "anchor".into(), Value::Int(3), false));
    assert_eq!(at(&app), (60, 9));
    app.shown_tags_mut().undo();
    app.hud_follow();
    assert_eq!(at(&app), (60, 9), "the corner was a step of its own");
    app.shown_tags_mut().undo();
    app.hud_follow();
    assert_eq!(at(&app), was);
}

#[test]
fn before_stays_as_the_map_has_it() {
    let (_t, mut app) = open("before");
    let was = app.hud.before().unwrap().picture.canvas.rgba.clone();
    assert_eq!(app.hud.shot().unwrap().picture.canvas.rgba, was);
    let (x, y) = at(&app);
    app.dispatch(Action::HudPut(FIRST, vec![("x0", Value::Int(i64::from(x) + 40))], "place".into(), None));
    assert_ne!(app.hud.shot().unwrap().picture.canvas.rgba, was);
    assert_eq!(app.hud.before().unwrap().picture.canvas.rgba, was);
    app.dispatch(Action::HudPutBack(FIRST));
    assert_eq!(at(&app), (x, y));
    assert_eq!(app.hud.shot().unwrap().picture.canvas.rgba, was);
}

#[test]
fn a_map_opened_in_the_tool_is_the_tools_own_again() {
    let (_t, mut app) = open("own");
    app.dispatch(Action::HudOpenMap("hudtest".into()));
    assert!(app.hud.follows.is_none());
    app.dispatch(Action::HudMove(FIRST, (1, 2), false));
    assert!(app.tool_dirty(ToolKind::Hud));
}

#[test]
fn another_corner_leaves_the_piece_where_it_is() {
    let (_t, mut app) = open("corner");
    let place = |app: &mut App| app.hud.shot().unwrap().picture.placed.iter().find(|p| p.hud == 0 && p.key == FIRST).unwrap().rect;
    let corner = |app: &App| app.hud.session.as_ref().unwrap().hud().unwrap().widget(FIRST).unwrap().clone();
    for mode in Mode::ALL {
        app.hud.state.mode = mode;
        app.hud.redraw();
        let was = place(&mut app);
        for to in [0, 1, 3, 4, 2] {
            let fields = held_to(&corner(&app), to).unwrap();
            app.dispatch(Action::HudPut(FIRST, fields, "corner".into(), None));
            assert_eq!(corner(&app).anchor(), to);
            let (Some(now), Some(was)) = (place(&mut app), was) else { panic!("it is drawn") };
            assert!((now.x0 - was.x0).abs() <= 0.5 && (now.y0 - was.y0).abs() <= 0.5, "{mode:?} {to}: {now:?}, not {was:?}");
        }
    }
    assert!(held_to(&corner(&app), 9).is_none());
}

#[test]
fn fields_beside_each_other_are_one_write() {
    let was = vec![0; WidgetKind::Bitmap.size()];
    let mut now = was.clone();
    // Both numbers of one place, and an input far from them.
    (now[0x34], now[0x36], now[0x05]) = (1, 1, 1);
    assert_eq!(differing(WidgetKind::Bitmap, &was, &now), [0x05..0x06, 0x34..0x38]);
    assert!(differing(WidgetKind::Bitmap, &was, &was).is_empty());
}

#[test]
fn the_first_drawn_piece_is_picked_once_per_hud() {
    let (_t, mut app) = open("first-drawn");
    let first = app.hud.shot().unwrap().picture.placed.iter().find(|p| p.hud == 0 && p.drawn).unwrap().key;
    assert_eq!(app.hud.selected, Some(first));
    app.dispatch(Action::HudSelect(None));
    app.hud.redraw();
    assert!(app.hud_show_tag(r"invented\hud\player"));
    app.hud.shot().unwrap();
    assert_eq!(app.hud.selected, None);
    app.dispatch(Action::HudSelect(Some(first)));
    assert!(app.hud_show_tag(r"invented\hud\player"));
    assert_eq!(app.hud.selected, Some(first));
}

#[test]
fn another_hud_of_the_same_map_is_followed_too() {
    let (_t, mut app) = open("pick");
    let s = app.hud.session.as_ref().unwrap();
    let other = s.huds.iter().find(|h| Some(h.id) != s.current).map(|h| (h.id, h.name.clone())).unwrap();
    app.dispatch(Action::HudPick(other.0));
    assert_eq!(app.hud.follows.as_ref().map(|f| f.name.as_str()), Some(other.1.as_str()));
    assert_eq!(app.hud.session.as_ref().unwrap().current, Some(other.0));
}

#[test]
fn a_map_no_longer_looked_in_is_let_go_of() {
    let (_t, mut app) = open("leave");
    let mut state = app.hud.state.clone();
    state.mode = Mode::Half;
    app.dispatch(Action::HudState(Box::new(state)));
    app.inline(|app| app.dispatch(Action::BrowseTags(None)));
    app.hud_follow();
    assert!(app.hud.session.is_none() && app.hud.follows.is_none(), "it would be taken for the tool's own");
    assert_eq!(app.hud.state.mode, Mode::Half, "how it is looked at stays");
}

#[test]
fn a_hud_does_not_open_over_changes_that_are_only_in_the_tool() {
    let (_t, mut app) = open("unsaved");
    app.dispatch(Action::HudOpenMap("hudtest".into()));
    app.dispatch(Action::HudMove(FIRST, (1, 2), false));
    app.hud_show_tag("invented\\hud\\player");
    assert_eq!(app.hud.why.as_deref(), Some(super::UNSAVED));
    assert!(app.hud.follows.is_none());
    assert_eq!(at(&app), (1, 2), "the change is still there");
}

#[test]
fn the_page_has_the_hud_of_its_own_map_in_front() {
    let (_t, mut app) = open("front");
    app.inline(|app| app.dispatch(Action::BrowseTags(None)));
    app.dispatch(Action::HudOpenMap("hudtest".into()));
    assert_eq!(app.hud_level(), None, "no level is open");
    app.open_page("hud").unwrap();
    assert!(app.hud_page());
    let front = app.flat_front().unwrap();
    assert_eq!(front, crate::app::pieces::Front::Hud("invented\\hud\\player".into()));
    assert_eq!(app.pieces(&front).map(|all| all.is_empty()), Some(false));
    app.hud.let_go();
    assert_eq!(app.flat_front(), None, "and none with no map");
}
