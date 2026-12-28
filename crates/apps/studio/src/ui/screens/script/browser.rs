//! What the page has in the browser where the desk has more (`extras.rs`,
//! which has the same names). A page can not reach a running game, start a
//! program or follow a file on the computer, so the steps, the running game
//! and what goes with them are not on it.

use std::ops::Range;

use dear_imgui_rs::Ui;
use hs::Item;
use script_names::Name;

use crate::app::scripts::nav::Draft;
use crate::app::scripts::{Entry, Loaded};
use crate::app::{Action, App, ScriptAction};
use crate::ui::kit::code::LineMark;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Dock;
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::touch::Touch;
use crate::ui::shell::{Cell, Cx, Pane};

/// What the browser has for an editor on the computer: a file each way.
const BY_FILE: [(&str, &str, &str, ScriptAction); 2] = [
    ("script-download", "Download them", "Every script and global as one file, for an editor of your own", ScriptAction::Download),
    ("script-bring", "Bring a file back", "Compiles what the file changes, or adds, into the level as one step to undo", ScriptAction::BringBack),
];
pub(super) const SAVES: &str = "Compiles it into the level as one step to undo. File > Save into the package keeps the level with it";
pub(super) const STANDS: &str = "How the script stands with the level";
/// No stops: the lines have nothing at their left to press.
pub(super) const STOPS: Option<Result<(), &str>> = None;
pub(super) const NO_ASSISTANT: Option<&str> = Some("Not in the browser: the assistant is a program on the computer");
pub(super) const PUTS: &str = "Press Return to put it in at the cursor";

#[derive(Default)]
pub(super) struct Extras;

pub(super) fn hear(_: &mut App) {}

impl Extras {
    pub(super) fn turn(&mut self) {}

    pub(super) fn keys(&mut self, _: &mut Cx<'_, '_>) -> Option<(Item, usize)> {
        None
    }

    pub(super) fn lines(&mut self, _: &mut App) -> Vec<LineMark> {
        Vec::new()
    }

    pub(super) fn over(&mut self, _: &Ui, _: &App, _: (&Loaded, &Entry), _: &mut Draft, _: bool, _: &mut Dock<'_>) {}

    pub(super) fn gaps(&self, _: &App) -> usize {
        0
    }

    pub(super) fn views(&mut self, _: &Ui, _: Option<Item>) {}

    pub(super) fn take(&self, _: &mut Draft, _: &Name) -> bool {
        false
    }

    pub(super) fn assistant(&mut self, _: &Ui, _: &App, _: &mut Vec<Action>, _: bool) {}

    pub(super) fn step(&self) -> Option<Cell> {
        None
    }

    pub(super) fn pane(&mut self, _: &str, _: &mut Cx<'_, '_>) -> Option<(Item, Range<usize>)> {
        None
    }
}

pub(super) fn steps(_: &Ui, _: &mut App) {}

pub(super) fn run_width(_: &Ui, _: &App) -> f32 {
    0.0
}

pub(super) fn run(_: &Ui, _: &mut Cx<'_, '_>) {}

pub(super) fn line(_: &App) -> Option<(Level, String)> {
    None
}

pub(super) fn updates_width(_: &Ui, _: &App, _: bool) -> f32 {
    0.0
}

pub(super) fn updates(_: &Ui, _: &mut App, _: &mut Vec<Action>, _: bool) {}

pub(super) fn stop(_: &mut App, _: usize) {}

pub(super) fn game_rows(_: &Ui, _: &mut Cx<'_, '_>, _: Option<&'static str>) {}

/// The rows of the page's menu that take the scripts out and back in.
pub(super) fn file_rows(ui: &Ui, actions: &mut Vec<Action>, off: Option<&'static str>) {
    for (id, words, does, act) in BY_FILE {
        if MenuRow::new(id, words).icon(Icon::Open).does(does).off(off).show(ui) {
            actions.push(Action::Script(act));
        }
    }
}

pub(super) fn running_pane() -> Option<Pane> {
    None
}

pub(super) fn expression_pane() -> Option<Pane> {
    None
}

pub(super) fn copy_pane(_: &App) -> Option<Pane> {
    None
}

pub(super) fn note(_: &App, _: &str) -> Option<String> {
    None
}

pub(super) fn game(_: &App) -> Option<Cell> {
    None
}

pub(super) fn carry(_: &Ui, _: &Touch, _: &Name, _: Icon) {}
