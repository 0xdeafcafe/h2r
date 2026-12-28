//! `chrome` in the browser build (docs/apps/studio-web/viewport-desk.md,
//! "The shell"): what the frame keeps for the status bar, and the bar. The
//! rows over a screen are the page's own menu bar there (`web/shell.rs`),
//! since the native ones are made of documents the browser does not have.

use dear_imgui_rs::Ui;

use super::window_panes::{Panes, WindowPane};
use super::{Status, row};
use crate::app::App;
use crate::app::shell::{LinkPage, Page};
use crate::plain;
use crate::ui::Studio;
use crate::ui::kit::bar::{self, Mode};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::lines;
use crate::ui::kit::tokens::size;

/// What the frame keeps between frames.
#[derive(Default)]
pub(crate) struct Chrome {
    /// The status line of the screen in front, and the cell of it pressed.
    pub(super) said: Status,
    pub(super) pressed: Option<&'static str>,
    pub(super) panes: Panes,
    pub(super) changes: super::changes::Folds,
}

/// A cell of the status bar and what pressing it does.
#[derive(Clone, Copy)]
enum Does {
    Error,
    Dismiss,
    Cancel,
    /// The screen's cell `n`.
    Screen(usize),
    Nothing,
}

impl Studio {
    /// Draw the status bar in the shell's pinned window.
    pub(super) fn status_row(&mut self, ui: &Ui, app: &mut App, area: Area) {
        row(ui, "##status-row", area, || {
            area.draw(ui, |area| self.status_bar(ui, app, area.width()));
        });
    }

    fn status_bar(&mut self, ui: &Ui, app: &mut App, width: f32) {
        for raw in plain::taken() {
            app.log_only(raw);
        }
        let said = std::mem::take(&mut self.chrome.said);
        let one_line = |text: &str| lines::short_paths(text).replace(['\n', '\r', '\t'], " ");
        let reading = app.start.reading.as_ref().map(|name| format!("Reading {name}"));
        let game = app.pairing.game.step().map(|(words, share)| (words.to_owned(), share));
        let error = app.unseen_error().map(plain::said);
        let short = error.as_deref().map(|e| crate::ui::kit::words::fit(ui, &one_line(e), size::BROWSER_ERROR));
        let mut cells: Vec<(Does, bar::Status<'_>)> = Vec::new();
        if let Some(words) = &reading {
            let cell = bar::Status { id: "status-work", words, does: "Its bytes come from your disc, on this computer", acts: false, icon: None, work: Some(None) };
            cells.push((Does::Nothing, cell));
            if app.start.can_cancel_read {
                cells.push((Does::Cancel, bar::Status { id: "status-work-cancel", words: "Cancel", does: "Stops the current read and puts its result away", acts: true, icon: Some(Icon::Close), work: None }));
            }
        }
        if let Some((words, share)) = &game {
            cells.push((Does::Nothing, bar::Status { id: "status-game", words, does: "The game is made from your disc, in this browser, and kept here", acts: false, icon: None, work: Some(*share) }));
        }
        if let (Some(words), Some(error)) = (&short, &error) {
            cells.push((Does::Error, bar::Status { id: "status-error", words, does: error, acts: true, icon: Some(Icon::Error), work: None }));
            cells.push((Does::Dismiss, bar::Status { id: "status-dismiss", words: "Dismiss", does: "Puts the error away. The Log keeps it", acts: true, icon: Some(Icon::Close), work: None }));
        }
        for (n, c) in said.cells.iter().enumerate() {
            cells.push((Does::Screen(n), bar::Status { id: c.id, words: &c.words, does: c.does, acts: c.acts, icon: None, work: None }));
        }
        let home = app.front_page() == Page::Link(LinkPage::Home);
        let nothing = app.start.file.is_none() && (!home || app.start.disc.is_none());
        if home && let Some(disc) = &app.start.disc {
            cells.push((Does::Nothing, bar::Status { id: "home-source", words: &disc.name, does: "The disc or folder the levels come from", acts: false, icon: None, work: None }));
        } else if home && nothing {
            cells.push((Does::Nothing, bar::Status { id: "home-no-disc", words: "No disc", does: "Choose a disc or folder to open", acts: false, icon: None, work: None }));
        } else if nothing {
            cells.push((Does::Nothing, bar::Status { id: "status-nothing", words: "Nothing open", does: "Open a disc image or a game folder, then one of its maps", acts: false, icon: None, work: None }));
        }
        let info = app.said().map(plain::said).filter(|words| Some(words) != error.as_ref()).map(|words| one_line(&words));
        let hint = crate::ui::kit::tips::row_said(ui).or(info).unwrap_or_else(|| if said.hint.is_empty() { "Ready".to_owned() } else { host_shell::words::say(&said.hint).into_owned() });
        let mode = if nothing { Mode::Nothing } else { Mode::Ready };
        let shown: Vec<bar::Status<'_>> = cells.iter().map(|(_, cell)| *cell).collect();
        let hit = bar::status(ui, mode, width, &hint, &shown).map(|n| cells[n].0);
        match hit {
            Some(Does::Error) => {
                app.error_seen();
                self.show_window_pane(app, Some(WindowPane::Log));
            }
            Some(Does::Dismiss) => app.error_seen(),
            Some(Does::Cancel) => app.start.cancel_read(),
            Some(Does::Screen(n)) => self.chrome.pressed = Some(said.cells[n].id),
            Some(Does::Nothing) | None => {}
        }
    }
}
