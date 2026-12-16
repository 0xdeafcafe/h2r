//! Get Started as a tab and the tag library as the window's left sidebar
//! (docs/apps/studio/frame.md, "Pages and focus" and "The tag library
//! sidebar"), drawn headless in each state at 1440x900 and 1100x760. One
//! PNG each in `<temp>/studio-frame-shots/frame-sidebar/<state>-<w>x<h>.png`.
//! The gate's geometry, text and control checks run on every state; they
//! are collected, so every PNG is written before a finding fails the test.
use std::path::PathBuf;

use super::*;
use crate::app::{Action, App, Doc};

/// The window sizes (points) each state is drawn at.
const SIZES: [[f32; 2]; 2] = [[1440.0, 900.0], [1100.0, 760.0]];

/// Where the states are written.
fn dir() -> PathBuf {
    let dir = super::frame_shots::out_dir().join("frame-sidebar");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// What the gate found, with the state and size it was found at.
#[derive(Default)]
struct Findings(Vec<String>);

impl Findings {
    fn done(self) {
        assert!(self.0.is_empty(), "{:#?}", self.0);
    }
}

/// Draw `app`, write its PNG and keep what the gate finds.
fn snap(h: &mut Headless, app: &mut App, found: &mut Findings, name: &str) {
    let size = h.size;
    h.screenshot(app, 6, &dir().join(format!("{name}-{}x{}.png", size[0], size[1]))).unwrap();
    let (items, windows) = (h.scene.items.clone(), h.scene.windows.clone());
    let mut mine: Vec<String> = crate::ui::controls::check(&items, &h.controls);
    mine.extend(crate::ui::controls::check_chips(&h.chips));
    mine.extend(crate::ui::controls::check_id_conflicts(&std::mem::take(&mut h.id_conflicts)));
    let widths = super::gate::text_widths(h, items.iter());
    mine.extend(
        crate::layout_check::check(&items, &windows, size)
            .into_iter()
            .chain(crate::layout_check::check_items(&items, &windows))
            .chain(crate::layout_check::check_text(&items, |t| widths.get(t).copied()))
            .map(|f| f.line()),
    );
    found.0.extend(mine.into_iter().map(|f| format!("{name} at {size:?}: {f}")));
}

/// The strip's keys, in order, and the one in front, as `shell.tabs` answers
/// them under `frame`.
fn strip(app: &App) -> (Vec<String>, String) {
    let view = app.frame_view();
    let keys = view["strip"].as_array().unwrap().iter().map(|p| p["key"].as_str().unwrap().to_owned()).collect();
    (keys, view["front"].as_str().unwrap().to_owned())
}

/// The window opens on Get Started as a tab. A level opened from it comes
/// forward and leaves Get Started in the strip behind World. Go > Get
/// Started brings it back with the level open. The last tab closed leaves
/// Get Started, and Get Started refuses to close while it is alone.
#[test]
fn get_started_is_a_tab_in_each_state() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("sidebar-get-started");
    let mut found = Findings::default();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };

        // Launch: nothing open, Get Started is the one tab and in front.
        let mut app = App::new();
        app.set_data_root(t.0.join("empty"));
        app.load_session_snapshot();
        snap(&mut h, &mut app, &mut found, "get-started-launch");
        assert_eq!(strip(&app), (vec!["home".to_owned()], "home".to_owned()));
        assert!(app.home_front());
        assert_eq!(app.frame.body_drawn, Some("page:home"));
        assert!(app.close_front_page().is_err(), "Get Started stays while it is the only page");

        // A level open: World in front, Get Started in the strip behind it.
        super::tests::browser_tree(&t.0.join("data"));
        let (mut app, _, _) = crate::app::tag_tests::opened_with_registry(
            &t.0,
            crate::app::tag_tests::map(),
            crate::app::shell_tests::registry(),
        );
        snap(&mut h, &mut app, &mut found, "level-open-tab-behind");
        let (keys, front) = strip(&app);
        assert_eq!(front, "world");
        assert!(keys.contains(&"home".to_owned()), "Get Started stays in the strip: {keys:?}");
        assert!(!app.home_front());

        // Go > Get Started: the page comes forward and the level stays open.
        app.dispatch(Action::ShowHome);
        snap(&mut h, &mut app, &mut found, "get-started-with-a-level-open");
        assert_eq!(strip(&app).1, "home");
        assert!(app.session.is_open());
        assert!(app.close_front_page().is_ok(), "Get Started closes when another page is open");
        assert_eq!(strip(&app).1, "world");

        // The last tab closed: Get Started again, and it will not close.
        app.dispatch(Action::CloseDoc(Doc::Map));
        if app.pending().is_some() {
            app.resolve(crate::app::Answer::Discard);
        }
        snap(&mut h, &mut app, &mut found, "last-tab-closed");
        assert_eq!(strip(&app).1, "home");
        assert!(app.close_front_page().is_err());
    }
    drop(turn);
    found.done();
}
