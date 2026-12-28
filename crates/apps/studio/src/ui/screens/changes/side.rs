//! The package's About pane while a change is picked.

mod selected;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use dear_imgui_rs::{StyleVar, Ui};

use super::command::{Ask, MOVE, OUT, Picked, TAKE_OUT, TURN};
use super::parts::{Pack, band, counted, fact};
use crate::app::changes_rows::RowKey;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Side {
    shut: BTreeSet<&'static str>,
    picture: selected::Picture,
}

impl Side {
    /// What is picked in the package.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, pack: &Pack) -> Option<Ask> {
        let (ui, room) = (cx.ui, cx.room);
        let mut ask = None;
        scroll(ui, "##changes-side", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let picked = Picked::of(cx);
            ask = match picked.keys.as_slice() {
                [] => None,
                [one] => self.one(cx, pack, one, &picked),
                _ => self.many(cx, &picked),
            };
        });
        ask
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
        if does(ui, "changes-go", Icon::Open, "Open in the editor", "Goes to the field, or to the file, on a level that has it", "Return", None) {
            ask = Some(Ask::Open(lead.clone()));
        }
        if does(ui, "changes-move-row", Icon::Package, "Move to\u{2026}", MOVE, "M", None) {
            ask = Some(Ask::Move(picked.keys.clone()));
        }
        let (words, _) = picked.switch();
        if does(ui, "changes-turn-row", Icon::Show, words, TURN, "O", picked.switch_off()) {
            ask = Some(Ask::Turn(picked.switched.clone(), !picked.on));
        }
        if does(ui, "changes-out-row", Icon::Delete, "Take out", if picked.keys.len() > 1 { OUT } else { TAKE_OUT }, "Delete", None) {
            ask = Some(Ask::TakeOut(picked.keys.clone()));
        }
        ask
    }

}

/// Something to do, as a row of the pane.
fn does(ui: &Ui, id: &str, icon: Icon, words: &str, does: &str, key: &str, off: Option<&str>) -> bool {
    Row::new(id, words).icon(icon).does(does).note(key).off(off).show(ui).clicked
}

/// Words that stand out, in the pane's edges.
fn said(ui: &Ui, level: Level, words: &str) {
    said_with_detail(ui, level, words, None);
}

fn said_with_detail(ui: &Ui, level: Level, words: &str, detail: Option<&str>) {
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::edge(), y + space::icon()]);
    feedback::explain(ui, level, words, ui.content_region_avail()[0] - space::edge());
    if let Some(detail) = detail {
        crate::ui::kit::tips::last(ui, &Tip::new("Level coverage", words).note(detail));
    }
    end_at(ui, [x, ui.cursor_screen_pos()[1] + space::icon()]);
}
