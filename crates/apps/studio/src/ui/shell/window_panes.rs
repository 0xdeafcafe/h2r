//! The window's own panes, at the foot of every page
//! (docs/apps/studio/frame-content.md, "The panes at the foot"): what is
//! wrong, what ran, and
//! the Console. `Frame::drawer` says which is open. The dock
//! (`super::docks`) draws the title and the tabs, and gives each its room.

mod limits;

use super::{Cx, Pane, Place, changes, review};
use crate::app::App;
use crate::app::commands::catalogue;
use crate::app::frame::Drawer;
use crate::play::Apply;
use crate::play::pair::Request;
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::size;
use crate::ui::native_menu::bound;
use crate::ui::{Studio, problems};

pub(super) type WindowPane = Drawer;

/// Outside presses leave work in sight. The pane's own close and edge
/// tab still put it away.
pub(super) fn shows_work(cx: &Cx<'_, '_>, id: &str) -> bool {
    match Drawer::parse(id) {
        Some(Drawer::Jobs) => cx.studio.console.output_shows_work(cx.app),
        _ => false,
    }
}

impl Drawer {
    pub(super) fn pane(self) -> Pane {
        let icon = match self {
            Drawer::Problems => Icon::Warning,
            Drawer::Jobs => Icon::Clock,
            Drawer::Changes => Icon::List,
            Drawer::Limits => Icon::Measure,
            Drawer::Review => Icon::Done,
            Drawer::Console => Icon::Script,
            Drawer::Chat => Icon::Chat,
        };
        Pane::new(self.id(), self.label(), icon, Place::Foot).size(size::DRAWER_HEIGHT)
    }
}

pub(super) fn status_hint(cx: &mut Cx<'_, '_>, pane: Option<WindowPane>, focused: bool) -> Option<String> {
    if cx.app.frame.assistant.keys {
        return Some("Return sends. Shift+Return starts a new line.".to_owned());
    }
    match (pane, focused) {
        (Some(Drawer::Problems), true) => cx.studio.problems.status_hint(cx.app).map(str::to_owned),
        (Some(Drawer::Jobs), _) => cx.studio.console.output_status_hint(cx.app).map(str::to_owned),
        (Some(Drawer::Console), true) => cx.studio.console.game_status_hint().map(str::to_owned),
        (Some(Drawer::Limits), true) => limits::status_hint(cx),
        _ => None,
    }
}

impl Studio {
    /// The one docked open, if any.
    pub(super) fn window_pane(&self, app: &App) -> Option<WindowPane> {
        app.frame.drawer
    }

    /// Dock `pane` open, or with `None` put them away.
    pub(super) fn show_window_pane(&mut self, app: &mut App, pane: Option<WindowPane>) {
        app.frame.drawer = pane;
    }

    /// The count after its name.
    pub(super) fn window_pane_note(&mut self, app: &mut App, pane: WindowPane) -> Option<String> {
        let count = match pane {
            Drawer::Problems => app.problems.badge(app.problems_here()).0,
            Drawer::Changes => changes::count(self, app),
            Drawer::Review => review::pending(app),
            Drawer::Jobs | Drawer::Limits | Drawer::Console | Drawer::Chat => 0,
        };
        (count > 0).then(|| count.to_string())
    }
}

/// `pane`'s body at the cursor, in `cx.room`: its dock draws the title.
pub(super) fn draw_window_pane(cx: &mut Cx<'_, '_>, pane: WindowPane) {
    let _t = crate::perf::span("ui.drawer");
    let (ui, room, focused) = (cx.ui, cx.room, cx.focused);
    match pane {
        Drawer::Problems => {
            let mut st = std::mem::take(&mut cx.studio.problems);
            problems::draw(cx, &mut st);
            cx.studio.problems = st;
        }
        Drawer::Jobs => cx.studio.console.output(ui, cx.app, room, focused, cx.gpu, &mut cx.studio.map_list),
        Drawer::Changes => changes::draw(cx),
        Drawer::Limits => limits::draw(cx),
        Drawer::Review => {
            let mut review = std::mem::take(&mut cx.studio.chrome.review);
            review.draw(cx);
            cx.studio.chrome.review = review;
        }
        Drawer::Console => {
            let studio = &mut *cx.studio;
            studio.console.console(ui, cx.app, &studio.fonts, room, focused);
        }
        // Its tab brings the assistant to its own place (`super::docks`).
        Drawer::Chat => {}
    }
}

/// What the running game says of the changes; nothing while none runs.
pub(super) fn facts(studio: &mut Studio, app: &mut App) -> Option<changes::Facts> {
    if !crate::ui::play::changes::runs(&studio.play.play, app) {
        return None;
    }
    // A browsed map's tags are not the game's.
    let records = if app.browsing().is_some() {
        Vec::new()
    } else {
        crate::ui::tags::changes::records(app, &mut studio.tags.changes, None, false).to_vec()
    };
    let during = app.during_play();
    Some(crate::ui::play::changes::facts(app, &studio.play.play, &records, &during))
}

/// What was done to the open level since it was saved, the newest first, but
/// for what was changed during play.
pub(super) fn level_steps(app: &mut App) -> impl Iterator<Item = (u64, String)> {
    let during = app.during_play();
    app.unsaved_level_steps().filter(move |(serial, _)| !during.has(*serial))
}

/// What was changed during play, and not kept or put back since.
pub(super) fn during_play(app: &mut App) -> changes::DuringPlay {
    let during = app.during_play();
    changes::DuringPlay {
        changes: during.rows.iter().map(|row| changes::Played { id: row.id, name: row.name.clone(), off: row.off.clone(), redo: row.redo, go: row.go() }).collect(),
        others: during.others,
        sky: during.sky,
    }
}

/// Keeps change `id`, or all that was changed during play.
pub(super) fn keep_played(app: &mut App, id: Option<u64>) {
    app.keep_played(id);
}

/// Puts change `id` back, or all that was changed during play. One that
/// can't be says why.
pub(super) fn put_back_played(app: &mut App, id: Option<u64>) {
    match id {
        Some(id) => {
            if let Err(why) = app.put_back_played(id) {
                app.error(why);
            }
        }
        None => {
            app.put_back_all_played();
        }
    }
}

/// Undo, Redo and Save all, over the changes they are for.
pub(super) fn change_tools(cx: &mut Cx<'_, '_>) {
    for (n, (id, icon)) in [("undo", Icon::Undo), ("redo", Icon::Redo), ("save-all", Icon::SaveAll)].into_iter().enumerate() {
        if n > 0 {
            bar::next(cx.ui);
        }
        let d = catalogue::get(id);
        let why = catalogue::off(cx.app, d);
        if Tool::new(&format!("changes-{id}"), icon, d.label, d.explain).key(bound(d)).off(why.as_deref()).show(cx.ui) {
            cx.studio.run_command(cx.ui, cx.app, id, cx.actions);
        }
    }
}

pub(super) fn reload_level(studio: &mut Studio) {
    studio.play.play.request(Request::Apply(Apply::Reload));
}

pub(super) fn go_to_change(app: &mut App, target: &serde_json::Value) {
    crate::ui::play::changes::go_to(app, target);
}
