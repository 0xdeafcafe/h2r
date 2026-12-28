//! What clashes: places that going back would change, and that changed again
//! since. Each stands as it is now beside how it was, and a person picks
//! one. Nothing is refused, and nothing is brought back until every place
//! has its answer.

use std::sync::Arc;

use super::shown::about;
use super::{History, icon, upload};
use crate::app::frame::plural;
use crate::app::past::{Ask, Choice, Detail, Entry, Stands};
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::either::{Either, Face};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, fill, mid, scroll, text};
use crate::ui::shell::Cx;

const HEAD: f32 = 32.0;
const GAP: f32 = 12.0;

impl History {
    pub(super) fn settle(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, detail: &Arc<Detail>, room: [f32; 2]) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let key = || entry.key.clone();
        let left = detail.clashes.iter().filter(|c| c.takes_back.is_none()).count();
        let many = plural(detail.clashes.len(), "place changed again", "places changed again");
        // What an assistant made stands against the owner's own.
        let waits = entry.stands == Stands::Waiting;
        let words = if waits { format!("You changed {} too. Choose whose stays", plural(detail.clashes.len(), "place", "places")) } else { format!("{many} since. Choose what stays") };
        let [mine, theirs] = if waits { ["All yours", "All the assistant's"] } else { ["All as they are", "All as they were"] };
        let puts = if waits { "Takes the assistant's for every one of these" } else { "Puts every one of these back as it was" };
        let used = {
            let _bold = crate::ui::kit::words::push_bold(ui);
            text(ui, &theme::paint(), x, y, HEAD, room[0], t::TEXT, &words)
        };
        ui.set_cursor_screen_pos([x + used + 2.0 * space::EDGE, mid(y, HEAD, size::BUTTON)]);
        bar::action_group_spaced(ui, 2.0 * space::edge(), |row| {
            if row.show(Button::new("history-all-now", mine, "Leaves every one of these as it is now").tone(Tone::Link)) {
                self.asks.push(Ask::Choose { key: key(), clash: None, takes_back: false });
            }
            if row.show(Button::new("history-all-then", theirs, puts).tone(Tone::Link)) {
                self.asks.push(Ask::Choose { key: key(), clash: None, takes_back: true });
            }
        });

        let foot_height = size::dialog_button_height() + 2.0 * space::word();
        ui.set_cursor_screen_pos([x, y + HEAD]);
        scroll(ui, "history-clashes", [room[0], (room[1] - HEAD - foot_height).max(1.0)], || {
            let [x, mut at] = ui.cursor_screen_pos();
            let wide = ui.content_region_avail()[0];
            for (n, clash) in detail.clashes.iter().enumerate() {
                let mut face = |side: &str, choice: &Choice| {
                    let art = choice.picture.as_ref();
                    art.and_then(|art| upload(&mut self.pictures, cx.gpu, &format!("{}/clash/{n}/{side}", entry.key), art))
                };
                let pictures = [face("now", &clash.now), face("back", &clash.back)];
                let faces = [
                    Face { words: &clash.now.words, note: &clash.now.note, picture: pictures[0] },
                    Face { words: &clash.back.words, note: &clash.back.note, picture: pictures[1] },
                ];
                let id = format!("history-clash-{n}");
                let chosen = clash.takes_back.map(usize::from);
                let either = Either { id: &id, name: &clash.name, about: about(clash.kind), icon: icon(clash.kind), faces, chosen };
                ui.set_cursor_screen_pos([x, at]);
                if let Some(side) = either.show(ui, wide) {
                    self.asks.push(Ask::Choose { key: key(), clash: Some(n), takes_back: side == 1 });
                }
                at += either.height() + GAP;
            }
            end_at(ui, [x, at]);
        });

        let foot = y + room[1] - foot_height;
        fill(&theme::paint(), [x, foot], [x + room[0], foot + 1.0], t::LINE);
        let wait = format!("Choose for {} more", plural(left, "place", "places"));
        let [go, does] = if waits { ["Keep it", "Takes it in as you chose"] } else { ["Undo it", "Puts back what you chose, as a new entry"] };
        let go = Button::new("history-settle", go, does).tone(Tone::Primary);
        ui.set_cursor_screen_pos([x, mid(foot, foot_height, size::dialog_button_height())]);
        bar::action_group_spaced(ui, space::word(), |row| {
            if row.show(go.off((left > 0).then_some(wait.as_str())).dialog(ui)) {
                self.asks.push(Ask::Settle(key()));
            }
            if row.show(Button::new("history-unsettle", "Cancel", "Leaves everything as it is").key(Bound::Own("Esc")).dialog(ui)) {
                cx.app.past.page.choosing = false;
            }
        });
        if left > 0 {
            let wait_x = ui.item_rect_max()[0] + 2.0 * space::edge();
            let width = (x + room[0] - wait_x).clamp(0.0, 240.0);
            text(ui, &theme::paint(), wait_x, foot, foot_height, width, t::DIM, &wait);
        }
        end_at(ui, [x, y + room[1]]);
    }
}
