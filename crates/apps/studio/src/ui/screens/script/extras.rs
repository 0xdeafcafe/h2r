//! What the page has at the desk over what it has in the browser
//! (`browser.rs`, which has the same names): the script as steps, the running
//! game, the assistant and an outside editor.

use std::ops::Range;

use dear_imgui_rs::Ui;
use hs::Item;
use script_names::Name;

use super::{asks, ask, events, foot, marks, run, running, shown};
use crate::app::script_live::At;
use crate::app::scripts::nav::Draft;
use crate::app::scripts::{Entry, Loaded};
use crate::app::{Action, App, ScriptAction};
use crate::ui::kit::code::LineMark;
use crate::ui::kit::drag::Carried;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Dock, Edge, Len};
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::Touch;
use crate::ui::kit::{bar, drag, tabs};
use crate::ui::shell::{Cell, Cx, Pane, Place};

/// The editors Open in names: its row, what it says, and the program.
const EDITORS: [(&str, &str, &str); 2] = [("script-in-code", "Open in VS Code", "code"), ("script-in-zed", "Open in Zed", "zed")];
const OPENS_IN: &str = "Writes every script to a file and opens it there. What is saved there comes back here";
const VIEWS_DO: [&str; 2] = [
    "The script as it is written",
    "When it starts, what it waits for and what it does, to change without writing",
];
/// What saving the script does.
pub(super) const SAVES: &str = "Compiles it into the level as one step to undo. Saving the level writes it to its file";
/// What the line over **Compile into level** is of.
pub(super) const STANDS: &str = "How the script stands with the level and the running game";
/// Whether a stop can be set in a script.
pub(super) const STOPS: Option<Result<(), &str>> = Some(Ok(()));
/// Why the assistant can not be asked.
pub(super) const NO_ASSISTANT: Option<&str> = None;
/// What a thing of the Level pane is for.
pub(super) const PUTS: &str = "Drag it into a step, or press Return to put it in";

#[derive(Default)]
pub(super) struct Extras {
    /// The script as steps rather than text.
    steps: bool,
    events: events::Events,
    marks: marks::Marks,
    running: running::Running,
    game: foot::Game,
    ask: ask::Ask,
    /// The stop last gone to.
    held: Option<At>,
}

/// What the running game last said of its scripts.
pub(super) fn hear(app: &mut App) {
    let mut live = std::mem::take(&mut app.scripts.live);
    live.update(app);
    app.scripts.live = live;
}

impl Extras {
    /// Another definition is in front.
    pub(super) fn turn(&mut self) {
        self.ask.clear();
    }

    /// The keys of the running game, and the line a script is newly held on.
    pub(super) fn keys(&mut self, cx: &mut Cx<'_, '_>) -> Option<(Item, usize)> {
        run::keys(cx.ui, cx.app);
        let at = cx.app.scripts.live.threads.iter().find(|t| t.held).and_then(|t| t.at.clone());
        if self.held == at {
            return None;
        }
        self.held.clone_from(&at);
        let at = at?;
        cx.show_pane("running");
        let at = marks::place(cx.app, &at)?;
        Some((at.item, at.byte?))
    }

    /// What the running game says of the lines of the script in front.
    pub(super) fn lines(&mut self, app: &mut App) -> Vec<LineMark> {
        self.marks.of(app)
    }

    /// The steps of the script in front, over its text.
    pub(super) fn over(&mut self, ui: &Ui, app: &App, (l, e): (&Loaded, &Entry), d: &mut Draft, focused: bool, dock: &mut Dock<'_>) {
        if !self.steps || matches!(e.source.item, Item::Global(_)) {
            return;
        }
        let above = dock.cut(Edge::Top, Len::Part { share: 0.64, least: size::SCREEN_STRIP[0], most: f32::MAX });
        let said = above.draw(ui, |area| self.events.draw(ui, app, (l, e), d, focused, area)).unwrap_or_default();
        if let Some(range) = said.show {
            d.look(range.start);
        }
        dock.top(size::PANE_TOOLS, |area| bar::pane_header(ui, area.width(), || bar::word(ui, "The same step as text")));
    }

    /// How many places of the steps have nothing in them.
    pub(super) fn gaps(&self, app: &App) -> usize {
        if self.steps { shown(app, |_, _, d| script_steps::gaps(&d.text).len()).unwrap_or(0) } else { 0 }
    }

    /// **Text** or **Events**, at the left of the bar before the name of
    /// `item`.
    pub(super) fn views(&mut self, ui: &Ui, item: Option<Item>) {
        let off = match item {
            Some(Item::Script(_)) => None,
            Some(_) => Some("A global has no steps"),
            None => Some("Pick a script first"),
        };
        let on = usize::from(self.steps && off.is_none());
        if let Some(n) = tabs::segmented_all(ui, &["Text", "Events"], &VIEWS_DO, &[None, off], "script-view", on) {
            self.steps = n == 1;
        }
        if item.is_some() {
            bar::gap(ui);
        }
    }

    /// Puts a thing of the level in the step in hand. Whether it did.
    pub(super) fn take(&self, d: &mut Draft, name: &Name) -> bool {
        self.steps && self.events.take(d, events::slot_of(&name.kind), &name.name)
    }

    /// The box for the assistant, under the tool just drawn.
    pub(super) fn assistant(&mut self, ui: &Ui, app: &App, actions: &mut Vec<Action>, pressed: bool) {
        self.ask.show(ui, app, actions, pressed);
    }

    /// The step in hand, for the status bar.
    pub(super) fn step(&self) -> Option<Cell> {
        let words = self.events.status().filter(|_| self.steps)?;
        Some(Cell { id: "step", words, does: "The step in hand", acts: false })
    }

    /// Draws the pane `id` when it is one of these. The place in a text to go
    /// to, when one was asked for.
    pub(super) fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) -> Option<(Item, Range<usize>)> {
        match id {
            "running" => return self.running.draw(cx),
            "game" => self.game.draw(cx),
            "copy" => foot::working(cx),
            _ => {}
        }
        None
    }
}

/// The steps of a running game, on the bar.
pub(super) fn steps(ui: &Ui, app: &mut App) {
    if run::plays(app) {
        bar::gap(ui);
        run::steps(ui, app);
    }
}

/// How wide [`run`] is with the gap before it.
pub(super) fn run_width(ui: &Ui, app: &App) -> f32 {
    run::run_button().off(run::run_off(app)).natural(ui) + bar::gap_width()
}

/// **Run this script**, after a gap.
pub(super) fn run(ui: &Ui, cx: &mut Cx<'_, '_>) {
    bar::gap(ui);
    if run::run_button().off(run::run_off(cx.app)).show(ui) {
        run::run(cx.app);
        cx.show_pane("running");
    }
}

/// How the script stands with the running game.
pub(super) fn line(app: &App) -> Option<(Level, String)> {
    run::line(app)
}

/// How wide [`updates`] is, with the gap after it when `more` follows.
pub(super) fn updates_width(ui: &Ui, app: &App, more: bool) -> f32 {
    if !run::plays(app) {
        return 0.0;
    }
    run::updates_width(ui) + if more { bar::gap_width() } else { 0.0 }
}

/// What takes the script to the running game.
pub(super) fn updates(ui: &Ui, app: &mut App, actions: &mut Vec<Action>, more: bool) {
    if !run::plays(app) {
        return;
    }
    run::updates(ui, app, actions);
    if more {
        bar::gap(ui);
    }
}

/// Sets a stop on `line`, or takes it off.
pub(super) fn stop(app: &mut App, line: usize) {
    if let Err(why) = app.script_stop(line) {
        app.info(why.to_owned());
    }
}

/// The rows of the page's menu that are of the running game.
pub(super) fn game_rows(ui: &Ui, cx: &mut Cx<'_, '_>, none: Option<&'static str>) {
    let off = none.or(cx.app.can_apply_script_to_test().err());
    if MenuRow::from_label("Put in test##script-test").icon(Icon::Play)
        .does("Saves it to the level and loads the level again in the running test").off(off).show(ui)
        && let Some(source) = asks(cx.app, true)
    {
        cx.actions.push(Action::Script(ScriptAction::ApplyToTest { source }));
    }
    run::threads_row(ui, cx);
}

/// The rows of the page's menu that take the scripts to an outside editor.
pub(super) fn file_rows(ui: &Ui, actions: &mut Vec<Action>, off: Option<&'static str>) {
    for (id, words, program) in EDITORS {
        if MenuRow::new(id, words).icon(Icon::Open).does(OPENS_IN).off(off).show(ui) {
            actions.push(Action::Script(ScriptAction::OpenInEditor(Some(program))));
        }
    }
}

/// The running game's pane, at the right.
pub(super) fn running_pane() -> Option<Pane> {
    Some(Pane::new("running", "Running", Icon::Play, Place::Right))
}

/// The pane that asks the running game for a value.
pub(super) fn expression_pane() -> Option<Pane> {
    Some(Pane::new("game", "Expression", Icon::Console, Place::Foot))
}

/// The working copy's pane, while an editor has one.
pub(super) fn copy_pane(app: &App) -> Option<Pane> {
    foot::copy(app).map(|_| Pane::new("copy", "Working copy", Icon::Open, Place::Foot))
}

/// What the tab of the pane `id` says.
pub(super) fn note(app: &App, id: &str) -> Option<String> {
    let changes = foot::copy(app).filter(|_| id == "copy")?.changes.count();
    (changes > 0).then(|| changes.to_string())
}

/// The running game, for the status bar.
pub(super) fn game(app: &App) -> Option<Cell> {
    let live = &app.scripts.live;
    let words = match live.tick.filter(|_| !live.stale) {
        Some(_) if live.threads.iter().any(|t| t.held) => "Game held".to_owned(),
        Some(tick) => format!("Tick {}", crate::ui::kit::words::thousands(tick as usize)),
        None => "Game not running".to_owned(),
    };
    Some(Cell { id: "game", words, does: "The running level, which its scripts are read from", acts: true })
}

/// Lets the row just drawn be dragged into a step.
pub(super) fn carry(ui: &Ui, at: &Touch, name: &Name, icon: Icon) {
    drag::carry(ui, at, || Carried {
        what: events::cargo(name),
        name: name.name.clone(),
        icon,
        picture: None,
        count: 1,
    });
}
