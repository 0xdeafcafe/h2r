//! The package's About pane while a change is picked.

use std::collections::BTreeSet;

use dear_imgui_rs::{StyleVar, Ui};

use super::command::{Ask, MOVE, OUT, Picked, TAKE_OUT, TURN};
use super::parts::{NONE, band, counted, fact};
use crate::app::changes_rows::RowKey;
use crate::app::changes_view::{Part, Saved};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::model::parts::words_in;
use crate::ui::screens::package::kinds;
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Side {
    shut: BTreeSet<&'static str>,
}

impl Side {
    /// What is picked in the package.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        let (ui, room) = (cx.ui, cx.room);
        let mut ask = None;
        scroll(ui, "##changes-side", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let picked = Picked::of(cx);
            ask = match picked.keys.as_slice() {
                [] => None,
                [one] => self.one(cx, one, &picked),
                _ => self.many(cx, &picked),
            };
        });
        ask
    }

    fn one(&mut self, cx: &mut Cx<'_, '_>, key: &RowKey, picked: &Picked) -> Option<Ask> {
        let ui = cx.ui;
        let held = cx.app.changes_held();
        if let Some((part, saved)) = held.saved(key) {
            self.saved(cx, part, saved);
        } else if let Some(item) = held.item(key)
            && band(ui, &mut self.shut, "changes-file-band", &item.name, "")
        {
            fact(ui, "changes-file-kind", "What it is", "What the game makes of it", kinds::words_of(&item.kind).0);
            fact(ui, "changes-file-levels", "Levels", "Where it is used", &item.maps);
        }
        self.acts(ui, key, picked)
    }

    fn saved(&mut self, cx: &mut Cx<'_, '_>, part: &Part, saved: &Saved) {
        let ui = cx.ui;
        let row = &saved.row;
        if band(ui, &mut self.shut, "changes-tag-band", &part.name, "") {
            fact(ui, "changes-tag", "Tag", "The tag it changes", &part.tag);
            if let Some(label) = &row.label {
                fact(ui, "changes-label", "Label", "What it was called when it was saved", label);
            }
            fact(ui, "changes-on", "In the game", "Whether the game gets it", if row.on { "Yes" } else { "No, it is off" });
            fact(ui, "changes-levels", "Levels", "The levels it is for", &saved.levels);
            let pkg = cx.app.changes_package();
            if cx.app.changes_waits(&pkg, &saved.key()) {
                said(ui, Level::Info, "The game that runs gets it when its level is loaded again.");
            }
        }
        if band(ui, &mut self.shut, "changes-sets", "What it sets", &saved.lines.len().to_string()) {
            for (n, l) in saved.lines.iter().enumerate() {
                let own = l.package.as_deref().unwrap_or(NONE);
                let words = l.game.as_ref().map_or_else(|| own.to_owned(), |game| format!("{game} \u{2192} {own}"));
                fact(ui, &format!("changes-set-{n}"), &l.words, l.path.as_deref().unwrap_or("The game's value, then the package's"), &words);
            }
        }
        if !saved.over.is_empty() && band(ui, &mut self.shut, "changes-over", "Set by others too", &saved.over.len().to_string()) {
            for (n, o) in saved.over.iter().enumerate() {
                let words = if o.wins { format!("this one, not {}", o.package) } else { o.package.clone() };
                fact(ui, &format!("changes-over-{n}"), &o.field, "The package whose value the game gets: the last to load", &words);
            }
        }
        if !saved.skipped.is_empty() && band(ui, &mut self.shut, "changes-skips", "Levels that skip it", &saved.skipped.len().to_string()) {
            for (map, why) in &saved.skipped {
                words_in(ui, &format!("{}: {why}", cx.app.name_of_map(map)));
            }
        }
    }

    fn many(&mut self, cx: &mut Cx<'_, '_>, picked: &Picked) -> Option<Ask> {
        let ui = cx.ui;
        let held = cx.app.changes_held();
        if band(ui, &mut self.shut, "changes-many", &format!("{} picked", counted(picked.keys.len(), "change")), "") {
            let on = picked.switched.iter().filter(|k| held.saved(k).is_some_and(|(_, s)| s.row.on)).count();
            let tags: BTreeSet<&str> = picked.switched.iter().filter_map(|k| held.saved(k)).map(|(p, _)| p.tag.as_str()).collect();
            fact(ui, "changes-many-tags", "Tags", "How many tags they are of", &tags.len().to_string());
            fact(ui, "changes-many-on", "In the game", "How many of them the game gets", &format!("{on} of {}", picked.switched.len()));
        }
        let lead = cx.app.changes_page.lead().cloned()?;
        self.acts(ui, &lead, picked)
    }

    /// What can be done with what is picked.
    fn acts(&mut self, ui: &Ui, lead: &RowKey, picked: &Picked) -> Option<Ask> {
        if !band(ui, &mut self.shut, "changes-acts", "Actions", "") {
            return None;
        }
        let mut ask = None;
        if does(ui, "changes-go", Icon::Open, "Open where it is edited", "Goes to the field, or to the file, on a level that has it", None) {
            ask = Some(Ask::Open(lead.clone()));
        }
        if does(ui, "changes-move-row", Icon::Package, "Move to\u{2026}", MOVE, None) {
            ask = Some(Ask::Move(picked.keys.clone()));
        }
        let (words, _) = picked.switch();
        if does(ui, "changes-turn-row", Icon::Show, words, TURN, picked.switch_off()) {
            ask = Some(Ask::Turn(picked.switched.clone(), !picked.on));
        }
        if does(ui, "changes-out-row", Icon::Delete, "Take out", if picked.keys.len() > 1 { OUT } else { TAKE_OUT }, None) {
            ask = Some(Ask::TakeOut(picked.keys.clone()));
        }
        ask
    }

}

/// Something to do, as a row of the pane.
fn does(ui: &Ui, id: &str, icon: Icon, words: &str, does: &str, off: Option<&str>) -> bool {
    Row::new(id, words).icon(icon).does(does).off(off).show(ui).clicked
}

/// Words that stand out, in the pane's edges.
fn said(ui: &Ui, level: Level, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::edge(), y + space::icon()]);
    feedback::explain(ui, level, words, ui.content_region_avail()[0] - space::edge());
    end_at(ui, [x, ui.cursor_screen_pos()[1] + space::icon()]);
}
