//! What the last conversion said, level by level. A red line is one that
//! went wrong, and a press on it picks its level.

use h1_store::key::Game as StoreGame;

use super::{Ask, Games};
use crate::app::games::Row;
use crate::app::imports::{LogLine, stamp};
use crate::app::store_levels::label;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, check};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::lines::{self, Pick};
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::shell::Cx;

const ONLY: &str = "Only errors";

#[derive(Default)]
pub(super) struct Log {
    /// Only what went wrong.
    pub(super) only: bool,
    /// The API asked for it, and it was shown.
    pub(super) asked: bool,
    pick: Pick,
    /// The log read last: whose, when it was written, and its lines.
    read: Option<(StoreGame, Option<u64>, Vec<LogLine>)>,
    /// The level that is in sight.
    at: Option<String>,
}

impl Log {
    /// The lines that show, by their place in the log.
    fn shown(&self) -> Vec<usize> {
        let lines = self.read.as_ref().map_or(&[][..], |r| r.2.as_slice());
        (0..lines.len()).filter(|n| !self.only || lines[*n].bad).collect()
    }
}

/// Why there is no log to show.
fn none(row: Option<&Row>) -> (&'static str, &'static str) {
    match row {
        None => ("No game is picked", "Pick one in the list"),
        Some(row) if row.store.is_none() => ("Nothing is converted from it", "Halo 2 opens as it is, straight from the disc"),
        Some(_) => ("Nothing was converted yet", "What a conversion says comes here"),
    }
}

impl Games {
    pub(super) fn log_pane(&mut self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        let ui = cx.ui;
        let row = self.picked().cloned();
        let game = row.as_ref().and_then(|r| r.store);
        let log = &mut self.log;
        if let Some(game) = game {
            let when = cx.app.imports_header(game).1;
            if log.read.as_ref().is_none_or(|r| (r.0, r.1) != (game, when)) {
                log.read = Some((game, when, cx.app.imports_log_all(game)));
                (log.pick, log.at) = (Pick::default(), None);
            }
        } else {
            log.read = None;
        }
        let now = cx.app.content_progress().filter(|p| p.finished.is_none() && row.as_ref().is_some_and(|r| r.id == p.source)).map(|p| p.line);
        let shown = log.shown();
        let Some((game, when, all)) = log.read.as_ref().filter(|r| !r.2.is_empty() || now.is_some()) else {
            let (words, hint) = none(row.as_ref());
            feedback::empty(ui, "games-no-log", Icon::Console, words, hint, None, cx.room);
            return None;
        };

        let text: Vec<&str> = shown.iter().map(|n| all[*n].words.as_str()).collect();
        let copy = log.pick.copy_words(text.len(), "Copy it all");
        let copy_button = Button::new("games-copy-log", "Copy", &copy).item_label("##games-copy-log").key(Bound::Own("Cmd+C"));
        let mut take = log.pick.keys(ui, cx.focused);
        let of = when.map_or_else(|| label(*game).to_owned(), |ms| format!("{}, {}", label(*game), stamp(ms)));
        let mut only = log.only;
        let only_w = ui.calc_text_size(ONLY)[0].ceil() + size::CHECK + size::ICON;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        dock.top(size::PANE_TOOLS, |bar| bar::pane_tools(ui, bar.width(), only_w + bar::NEXT + copy_button.natural(ui), |end| match end {
            End::Left => bar::said(ui, now.as_deref().unwrap_or(&of)),
            End::Right => {
                bar::centred(ui, size::FIELD, || {
                    check(ui, "games-only-errors", &Tip::new(ONLY, "Hides the lines of what went well").key(Bound::Own("E")), &mut only, false, None)
                });
                bar::next(ui);
                take |= copy_button.show(ui);
            }
        }));
        log.only = only;
        if take {
            crate::ui::console::copy_text(ui, &log.pick.of(&text).unwrap_or(&text).join("\n"));
            crate::ui::toast::push("Copied");
        }

        // The level that is picked is brought into sight once.
        let picked = cx.app.imports.picked.clone();
        let is = |n: &usize, stem: &str| all[*n].level.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(stem));
        let to = picked
            .as_deref()
            .filter(|_| picked != log.at)
            .and_then(|stem| shown.iter().position(|n| is(n, stem) && all[*n].bad).or_else(|| shown.iter().position(|n| is(n, stem))));
        log.at = picked.clone();
        let before = log.pick.range();
        let pick = &mut log.pick;
        let reveal = pick.navigate(ui, cx.focused, shown.len()).or(to);
        dock.fill(|area| lines::list(ui, "##games-log", area.size(), shown.len(), now.is_some(), reveal, |n| {
            let line = &all[shown[n]];
            let ink = if line.bad {
                t::ERROR
            } else if line.head {
                t::TEXT
            } else {
                t::LABEL
            };
            let lit = picked.as_deref().is_some_and(|p| is(&shown[n], p)) && line.head;
            // An older log has no times, and its headings say how long.
            let time = if line.at.is_empty() { &line.time } else { &line.at };
            let hit = lines::line(ui, "games-log", n, pick, time, &line.words, ink, lit);
            if hit.hovered && line.head && !line.time.is_empty() {
                tips::last(ui, &Tip::new(&format!("Took {}", line.time), "How long that level took, minutes and seconds"));
            }
        }));
        // A press on a line that went wrong picks its level.
        let line = log.pick.range().filter(|r| log.pick.range() != before && r.0 == r.1).and_then(|r| all.get(*shown.get(r.0)?))?;
        let level = line.level.as_deref().filter(|_| line.bad).and_then(|stem| row.as_ref()?.level(stem))?;
        log.at = Some(level.stem.clone());
        Some(Ask::Level(Some(level.stem.clone())))
    }
}
