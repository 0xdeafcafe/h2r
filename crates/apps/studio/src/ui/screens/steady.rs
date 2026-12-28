//! What a bar owes whoever presses its sides (docs/apps/studio/component-kit.md,
//! "Bars that stay put"): each control the sides share keeps its place, the
//! controls of one bar share a middle, and there is as much room at the
//! right of a bar as at its left.

use crate::app::App;
use crate::app::world_tool::WorldTool;
use crate::app::Action;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button, Step};
use crate::ui::kit::tokens::size;

/// The widths a bar is looked at in: a small laptop's window and a desk's.
const WINDOWS: [[f32; 2]; 2] = [[1100.0, 760.0], [1600.0, 1000.0]];

/// A bar with sides, by the ids of its parts.
pub(super) struct Sides<'a> {
    /// The window it is in: `pane-world-library`, `tools-vr`.
    pub window: &'a str,
    /// The switch. Its sides are `ID-0` and on, and where it is narrow it is
    /// a list under `ID`.
    pub switch: &'a str,
    pub count: usize,
    /// What stands on the same bar on every side.
    pub shared: &'a [&'a str],
    /// The one of those at the bar's right end, where it is a whole item: a
    /// search's item leaves out its glass.
    pub last: Option<&'a str>,
}

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.to_owned(), Button::Left)).unwrap_or_else(|why| panic!("{part}: {why}"));
    frames(h, app, 4);
}

/// Goes through the sides both ways, at each width, and holds the bar to
/// all three.
pub(super) fn hold(h: &mut Headless, app: &mut App, bar: &Sides<'_>) {
    for window in WINDOWS {
        hold_at(h, app, bar, window);
    }
}

/// [`hold`], at one width.
fn hold_at(h: &mut Headless, app: &mut App, bar: &Sides<'_>, window: [f32; 2]) {
    h.resize(window);
    frames(h, app, 4);
    let order = (0..bar.count).chain((0..bar.count).rev());
    let mut first: Vec<(String, [f32; 4])> = Vec::new();
    for side in order {
        let whole = format!("{}>###{}-{side}", bar.window, bar.switch);
        if h.scene.find(&whole).is_ok() {
            press(h, app, &whole);
        } else {
            press(h, app, &format!("{}>###{}", bar.window, bar.switch));
            press(h, app, &format!("###{}-{side}", bar.switch));
        }
        // The list a narrow bar has in place of its sides has the
        // switch's own id. Beside the sides that id is only a part of
        // theirs, and would find the first of them again.
        let side_id = |n: usize| format!("###{}-{n}", bar.switch);
        let switch: Vec<String> = if h.scene.find(&format!("{}>{}", bar.window, side_id(0))).is_ok() {
            (0..bar.count).map(side_id).collect()
        } else {
            vec![format!("###{}", bar.switch)]
        };
        let ids = switch.into_iter().chain(bar.shared.iter().map(|id| (*id).to_owned()));
        let now: Vec<_> = ids.filter_map(|id| Some((id.clone(), h.scene.find(&format!("{}>{id}", bar.window)).ok()?.0))).collect();
        for id in bar.shared {
            assert!(now.iter().any(|(n, _)| n == id), "{} side {side} at {window:?}: {id} is gone", bar.window);
        }
        even(h, bar, &now);
        if first.is_empty() {
            first = now;
        } else {
            assert_eq!(first, now, "{} side {side} at {window:?}", bar.window);
        }
    }
}

/// One middle, the heights the kit has on a bar, no control over another, and the
/// same room at both ends.
fn even(h: &Headless, bar: &Sides<'_>, parts: &[(String, [f32; 4])]) {
    let mut parts = parts.to_vec();
    parts.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
    let middle = |r: [f32; 4]| (r[1] + r[3]) * 0.5;
    let (_, start) = &parts[0];
    for (id, at) in &parts {
        assert!((middle(*at) - middle(*start)).abs() <= 0.5, "{}: {id} is off the bar's middle", bar.window);
        let tall = at[3] - at[1];
        assert!([size::field(), size::PANE_FIELD, size::TOOL].contains(&tall), "{}: {id} is {tall} tall", bar.window);
    }
    for pair in parts.windows(2) {
        assert!(pair[1].1[0] >= pair[0].1[2] - 1.0, "{}: {} lies over {}", bar.window, pair[1].0, pair[0].0);
    }
    if let Some(last) = bar.last {
        let on = h.scene.find(&format!("win:{}", bar.window)).unwrap().0;
        let end = parts.iter().find(|(id, _)| id == last).unwrap().1;
        assert!(((start[0] - on[0]) - (on[2] - end[2])).abs() <= 0.5, "{}: {} at the left, {} at the right", bar.window, start[0] - on[0], on[2] - end[2]);
    }
}

/// The panes and pages an invented level and an empty data folder open.
/// Those that need a game's answers or a script hold themselves to it in
/// their own tests, with [`hold`]. One test for each at each width: a machine
/// that draws without a graphics card takes minutes over one of them.
mod going_between_the_sides_of_a_pane_moves_nothing_they_share {
    use super::*;

    const LIBRARY: Sides<'static> = Sides {
        window: "pane-world-library", switch: "library-side", count: 3,
        shared: &["##library-filter"], last: Some("##library-filter"),
    };
    const SQUADS: Sides<'static> = Sides {
        window: "pane-world-squads", switch: "squads-view", count: 6,
        shared: &["##squads-delete", "##squads-go", "##squads-find"], last: None,
    };
    const EVENTS: Sides<'static> = Sides {
        window: "pane-world-events", switch: "events-view", count: 2,
        shared: &["##events-add", "##events-copy", "##events-delete", "##events-try", "##events-page", "##events-find"],
        last: None,
    };
    const GAME_CONTENT: Sides<'static> =
        Sides { window: "tools-game-content", switch: "content-collection", count: 2, shared: &[], last: None };

    fn held(bar: &Sides<'_>, window: [f32; 2], open: impl FnOnce(&mut App)) {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let dir = Temp::new(&format!("steady-{}-{}", bar.switch, window[0]));
        let mut h = Headless::new(window, 1.0).unwrap();
        let mut app = App::new();
        app.set_data_root(dir.0.join("data"));
        app.dispatch(Action::OpenSource(dir.map("example")));
        app.dispatch(Action::Select(None));
        frames(&mut h, &mut app, 4);
        open(&mut app);
        frames(&mut h, &mut app, 4);
        hold_at(&mut h, &mut app, bar, window);
    }

    fn world(tool: WorldTool, bar: &Sides<'_>, window: [f32; 2]) {
        held(bar, window, |app| app.take_world_tool(tool).unwrap());
    }

    #[test]
    fn library_in_a_small_window() {
        world(WorldTool::Place, &LIBRARY, WINDOWS[0]);
    }

    #[test]
    fn library_in_a_wide_window() {
        world(WorldTool::Place, &LIBRARY, WINDOWS[1]);
    }

    #[test]
    fn squads_in_a_small_window() {
        world(WorldTool::Squad, &SQUADS, WINDOWS[0]);
    }

    #[test]
    fn squads_in_a_wide_window() {
        world(WorldTool::Squad, &SQUADS, WINDOWS[1]);
    }

    #[test]
    fn events_in_a_small_window() {
        world(WorldTool::Event, &EVENTS, WINDOWS[0]);
    }

    #[test]
    fn events_in_a_wide_window() {
        world(WorldTool::Event, &EVENTS, WINDOWS[1]);
    }

    #[test]
    fn game_content_in_both_windows() {
        for window in WINDOWS {
            held(&GAME_CONTENT, window, |app| app.open_page("game-content").unwrap());
        }
    }
}
