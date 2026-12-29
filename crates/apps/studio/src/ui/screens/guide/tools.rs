//! Commands that belong to the guide's document. Back and Forward walk
//! the window's chain, so a link followed here stays in the same history.

use super::Guide;
use crate::app::Action;
use crate::app::guide::{self, KEYS, START, Shelf, TOPICS};
use crate::app::interact::{ClipAction, Source};
use crate::app::shortcuts::{self, Command};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;

impl Guide {
    pub(super) fn copy(&self, cx: &mut Cx<'_, '_>) {
        use std::fmt::Write;

        let id = self.page;
        let mut words = format!("# {}\n", guide::title(id));
        if id == START {
            let pictures = super::first::Pictures::read(cx.app);
            let (steps, _) = super::first::steps(cx.app, &pictures);
            for (n, step) in steps.iter().enumerate() {
                let _ = writeln!(words, "{}. {}. {}", n + 1, step.name, step.said);
            }
            for topic in &TOPICS {
                let _ = writeln!(words, "\n## {}\n{}", topic.name, topic.line);
            }
        } else if id == KEYS {
            for (place, rows) in shortcuts::cheat_sheet() {
                let _ = writeln!(words, "\n## {}", place.title());
                for (key, does) in rows {
                    let _ = writeln!(words, "{}\t{does}", host_shell::words::keys(&key));
                }
            }
        } else if let Some(text) = guide::whole(id) {
            words = text.into_owned();
        }
        cx.actions.push(Action::Clipboard(ClipAction::Copy(Source::Text(words))));
    }

    pub(super) fn toolbar(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        self.settle(cx.app);
        let shelf = guide::shelf(self.page);
        let title = guide::title(self.page);
        let path = if shelf == Shelf::Alone { format!("Guide / {title}") } else { format!("Guide / {} / {title}", shelf.title()) };
        bar::ends(ui, cx.room[0], size::TOOL * 2.0 + space::WORD, |end| match end {
            End::Left => {
                let chain = &mut cx.app.frame.chain;
                let off = (!chain.cursor.is_some_and(|at| at > 0)).then_some("This is the first page in the history");
                if Tool::new("guide-back", Icon::Back, "Back", "Return to the previous page").key(Bound::Shell(Command::ChainBack)).off(off).show(ui) {
                    let _ = chain.back(None);
                }
                bar::next(ui);
                let off = (!chain.can_forward()).then_some("This is the last page in the history");
                if Tool::new("guide-forward", Icon::Forward, "Forward", "Go forward through the history").key(Bound::Shell(Command::ChainForward)).off(off).show(ui) {
                    let _ = chain.forward();
                }
                bar::gap(ui);
                bar::word(ui, &path);
            }
            End::Right => {
                if Tool::new("guide-copy", Icon::Copy, "Copy page", "Copy the words on this page").key(Bound::Own("C")).show(ui) {
                    self.copy(cx);
                }
                bar::next(ui);
                if Tool::new("guide-fit", Icon::Fit, "Fit page", "Hide or show the Guide panes").key(Bound::Own("F")).switch(self.fit).show(ui) {
                    crate::ui::kit::touch::acted("fit");
                    self.fit = !self.fit;
                }
            }
        });
    }
}
