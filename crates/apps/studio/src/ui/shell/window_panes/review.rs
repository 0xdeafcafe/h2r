//! The owner's review queue at the foot of the window. Opening an entry
//! uses the same detail, decisions and proposals as History.

use std::path::PathBuf;

use super::Cx;
use crate::app::App;
use crate::app::review::State;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::size;
use crate::ui::kit::{pane, words};

#[derive(Default)]
pub(super) struct Review {
    project: Option<PathBuf>,
    picked: Option<u64>,
    detail: crate::ui::review::ReviewUi,
}

/// Only work waiting for the owner's decision adds to the foot tab's count.
pub(super) fn pending(app: &mut App) -> usize {
    if app.reviews.file() != Some(app.review_file().as_path()) {
        app.sync_reviews();
    }
    app.reviews.items().iter().filter(|item| item.state == State::Pending).count()
}

impl Review {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let count = pending(cx.app);
        cx.app.poll_reviews();
        let file = cx.app.reviews.file();
        if self.project.as_deref() != file {
            self.project = file.map(PathBuf::from);
            self.picked = None;
            self.detail = Default::default();
        }
        let ui = cx.ui;
        let [w, h] = cx.room;
        let history = Button::new("review-drawer-history", "History", "Open the full history of work up for review").tone(Tone::Ghost);
        bar::pane_tools(ui, w, history.natural(ui), |end| match end {
            End::Left if self.picked.is_some() => {
                if Tool::new("review-drawer-back", Icon::Back, "Back to Review", "Go back to the work waiting for a verdict").show(ui) {
                    self.picked = None;
                }
            }
            End::Left => {}
            End::Right => {
                if bar::centred(ui, size::button(), || history.show(ui)) {
                    cx.app.open_review_history();
                }
            }
        });
        if let Some(item) = self.picked.and_then(|id| cx.app.reviews.get(id)).cloned() {
            crate::ui::review::draw(cx, &mut self.detail, &item, [w, (h - size::PANE_TOOLS).max(1.0)], true);
        } else if count == 0 {
            pane::inset(ui, w, |_| words::muted(ui, "Nothing waiting for review."));
        } else {
            for item in cx.app.reviews.items().iter().rev().filter(|item| item.state == State::Pending) {
                let id = format!("review-drawer-item-{}", item.id);
                let hit = Row::new(&id, &item.title).does("Open this review").icon(Icon::Clock).show_width(ui, w);
                if hit.clicked || hit.opened {
                    self.picked = Some(item.id);
                }
            }
        }
    }
}
