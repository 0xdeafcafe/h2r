//! What clashes: places that going back would change, and that changed again
//! since. Each stands as it is now beside how it was, and a person picks
//! one. Nothing is refused, and nothing is brought back until every place
//! has its answer.

use std::sync::Arc;

use super::shown::about;
use super::{History, icon, upload};
use crate::app::frame::plural;
use crate::app::past::{Ask, Choice, Detail, Entry, Stands};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::either::{Either, Face};
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad, Stick};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words;
use crate::ui::shell::Cx;

impl History {
    pub(super) fn settle(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, detail: &Arc<Detail>, area: Area) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, area);
        let waits = entry.stands == Stands::Waiting;
        let left = detail.clashes.iter().filter(|c| c.takes_back.is_none()).count();
        let many = plural(detail.clashes.len(), "place changed again", "places changed again");
        let caption = if waits { format!("You changed {} too. Choose whose stays", plural(detail.clashes.len(), "place", "places")) } else { format!("{many} since. Choose what stays") };
        let [mine, theirs] = if waits { ["All yours", "All the assistant's"] } else { ["All as they are", "All as they were"] };
        let puts = if waits { "Takes the assistant's for every one of these" } else { "Puts every one of these back as it was" };
        let all = [
            Button::new("history-all-now", mine, "Leaves every one of these as it is now").tone(Tone::Link),
            Button::new("history-all-then", theirs, puts).tone(Tone::Link),
        ];
        let sizes = all.map(|button| [button.natural(ui), size::button()]);
        let next_to_title = ui.calc_text_size(&caption)[0] + sizes[0][0] + sizes[1][0] + 2.0 * space::edge() <= area.width();
        let header = if next_to_title { size::BIG_BUTTON } else { size::DIALOG_FOOT };
        dock.top(header, |area| {
            let choose = |history: &mut Self, n: usize, area: Area| {
                if all[n].width(area.width()).show(ui) {
                    history.asks.push(Ask::Choose { key: entry.key.clone(), clash: None, takes_back: n == 1 });
                }
            };
            if next_to_title {
                let cells = [Len::REST, Len::Is(sizes[0][0]), Len::Is(sizes[1][0])];
                layout::across(ui, area.size(), &cells, space::edge(), |n, cell| {
                    cell.stick(Stick::Left, [cell.width(), size::button()]).draw(ui, |cell| {
                        if n == 0 {
                            let _bold = words::push_bold(ui);
                            words::body(ui, words::fit(ui, &caption, cell.width()));
                        } else {
                            choose(self, n - 1, cell);
                        }
                    });
                });
            } else {
                layout::column_wide(ui, area.width(), |column| {
                    column.band(size::row(), |cell| {
                        let _bold = words::push_bold(ui);
                        words::body(ui, words::fit(ui, &caption, cell.width()));
                    });
                    column.put(|width| layout::flow(ui, width, [space::edge(), 0.0], &sizes, |n, cell| choose(self, n, cell)));
                });
            }
        });
        let foot = dock.cut(layout::Edge::Bottom, Len::Is(size::dialog_button_height() + 2.0 * space::word()));
        dock.rest().scroll(ui, "history-clashes", |column| {
            column.gap(space::edge());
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
                if let Some(side) = column.band(either.height(), |area| either.show(ui, area.width())).flatten() {
                    self.asks.push(Ask::Choose { key: entry.key.clone(), clash: Some(n), takes_back: side == 1 });
                }
            }
        });
        foot.draw(ui, |area| self.settle_foot(cx, entry, area, left, waits));
    }

    fn settle_foot(&mut self, cx: &mut Cx<'_, '_>, entry: &Entry, area: Area, left: usize, waits: bool) {
        let ui = cx.ui;
        area.stick(Stick::Top, [area.width(), size::DIALOG_BORDER]).paint(t::LINE);
        let wait = format!("Choose for {} more", plural(left, "place", "places"));
        let [go, does] = if waits { ["Keep it", "Takes it in as you chose"] } else { ["Undo it", "Puts back what you chose, as a new entry"] };
        let save = Button::new("history-settle", go, does).tone(Tone::Primary).off((left > 0).then_some(wait.as_str())).wide(ui);
        let cancel = Button::new("history-unsettle", "Cancel", "Leaves everything as it is").key(Bound::Own("Esc")).wide(ui);
        area.pad(Pad::sides(0.0, space::word())).draw(ui, |area| {
            let cells = [Len::Is(save.natural(ui)), Len::Is(cancel.natural(ui)), Len::REST];
            layout::across(ui, area.size(), &cells, space::word(), |n, cell| match n {
                0 if save.width(cell.width()).show(ui) => self.asks.push(Ask::Settle(entry.key.clone())),
                1 if cancel.width(cell.width()).show(ui) => cx.app.past.page.choosing = false,
                2 if left > 0 => words::muted(ui, words::fit(ui, &wait, cell.width())),
                _ => {}
            });
        });
    }
}
