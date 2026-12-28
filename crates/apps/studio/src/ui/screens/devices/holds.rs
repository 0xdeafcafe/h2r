//! What is on a device: the maps, the packages and the saves, each beside
//! what this computer has, and the room that is left. What is ticked is sent,
//! removed or brought back.

use std::collections::BTreeSet;

use dear_imgui_rs::Ui;

use super::{Devices, PAD, said};
use crate::app::device_hub::told;
use crate::devices::{Ask, Beside, Device, Item, Sort, Store};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::selection::{self, Bounds, Drag, Follow};
use crate::ui::kit::start;
use crate::ui::kit::things::Banner;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct State {
    /// The ids of the ticked items.
    ticked: BTreeSet<String>,
    sweep: Option<Drag<BTreeSet<String>>>,
    /// Remove was pressed, and is asked about first.
    asks: bool,
    /// The next frame scrolls here.
    pub(super) show: bool,
}

/// What can be done with what is ticked, by the ids of the items.
#[derive(Debug, Default, PartialEq, Eq)]
struct Choices {
    send: Vec<String>,
    remove: Vec<String>,
    bring: Vec<String>,
    /// The saves among those to remove that this computer has no copy of as
    /// new as they are.
    lost: Vec<String>,
}

fn choices(items: &[Item], ticked: &BTreeSet<String>) -> Choices {
    let mut out = Choices::default();
    for item in items.iter().filter(|i| ticked.contains(&i.id) && !i.moves && i.off.is_none()) {
        let only_there = item.sort == Sort::Save && matches!(item.beside, Beside::There | Beside::Ahead);
        if matches!(item.beside, Beside::Here | Beside::Behind) {
            out.send.push(item.id.clone());
        }
        if item.beside != Beside::Here {
            out.remove.push(item.id.clone());
        }
        if only_there {
            out.bring.push(item.id.clone());
            out.lost.push(item.name.clone());
        }
    }
    out
}

/// `Send 2`, or `Send` with none.
fn counted(verb: &str, n: usize, tail: &str) -> String {
    if n == 0 { format!("{verb}{tail}") } else { format!("{verb} {n}{tail}") }
}

/// The room on the device, in words.
fn room(store: &Store) -> String {
    match (store.free, store.whole) {
        (Some(free), Some(whole)) => format!("{} left of {}", told::size(free), told::size(whole)),
        (Some(free), None) => format!("{} left", told::size(free)),
        _ => String::new(),
    }
}

fn icon(sort: Sort) -> Icon {
    match sort {
        Sort::Map => Icon::Level,
        Sort::Package => Icon::Package,
        Sort::Save => Icon::Save,
    }
}

impl Devices {
    pub(super) fn store(&mut self, cx: &mut Cx<'_, '_>, device: &Device) {
        let ui = cx.ui;
        let width = ui.content_region_avail()[0];
        let store = cx.app.devices.board.store(&device.id).cloned();
        let left = store.as_ref().map(room).unwrap_or_default();
        if std::mem::take(&mut self.holds.show) {
            ui.set_scroll_here_y(0.1);
        }
        start::section_note(ui, "What is on it", &left, width);
        let Some(store) = store else {
            let words = if device.reach.here() { "Reading what is on it" } else { "It is read when the device is here" };
            said(ui, None, words);
            return;
        };
        if let (Some(free), Some(whole)) = (store.free, store.whole.filter(|w| *w > 0)) {
            feedback::progress(ui, width, Some(1.0 - free as f32 / whole as f32));
        }
        self.store_bar(cx, device, &store);
        if let Some(trouble) = &store.trouble {
            said(ui, Some(Level::Error), &format!("{}. {}", trouble.what.trim_end_matches('.'), trouble.todo));
        }
        if self.holds.asks {
            self.sure(cx, device, &store);
        }
        let origin = ui.cursor_screen_pos();
        let view = selection::window(ui);
        let sweep = self.holds.sweep.take().map(|mut sweep| {
            let follow = sweep.follow(ui);
            (sweep, follow)
        });
        let swept = matches!(&sweep, Some((_, Follow::Box { .. } | Follow::Cancelled)));
        let paint = match &sweep {
            Some((sweep, Follow::Box { point, done })) => {
                if !done {
                    selection::scroll(ui, *point, view);
                }
                let start = [origin[0] + sweep.from[0], origin[1] + sweep.from[1]];
                Some(selection::bounds(start, selection::clamp(*point, view)))
            }
            _ => None,
        };
        let mut found = Vec::new();
        for sort in Sort::ALL {
            self.items(ui, &store, sort, swept, paint.zip(Some(&mut found)));
        }
        if selection::pressed(ui, [origin, [origin[0] + width, ui.cursor_screen_pos()[1]]]) {
            let point = ui.io().mouse_pos();
            self.holds.sweep = Some(Drag::new(ui, [point[0] - origin[0], point[1] - origin[1]], self.holds.ticked.clone()));
        }
        if let Some((sweep, follow)) = sweep {
            match follow {
                Follow::Click => {}
                Follow::Waiting => self.holds.sweep = Some(sweep),
                Follow::Cancelled => {
                    self.holds.ticked = sweep.before;
                    crate::perf::keep_drawing("device selection");
                }
                Follow::Box { done, .. } => {
                    self.holds.ticked = sweep.mode.apply(&sweep.before, found);
                    crate::perf::keep_drawing("device selection");
                    if !done {
                        self.holds.sweep = Some(sweep);
                        if let Some(rect) = paint {
                            selection::paint(view, rect);
                        }
                    }
                }
            }
        }
        if store.items.is_empty() && !store.reads {
            said(ui, None, "Nothing yet. What you play on it is sent by itself.");
        }
        let [x, y] = ui.cursor_screen_pos();
        end_at(ui, [x, y + space::EDGE]);
    }

    fn store_bar(&mut self, cx: &mut Cx<'_, '_>, device: &Device, store: &Store) {
        let ui = cx.ui;
        let can = choices(&store.items, &self.holds.ticked);
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + PAD, y + space::EDGE]);
        let away = (!device.reach.here()).then(|| format!("{} is not here", device.name));
        let away = away.as_deref();
        let none = |list: &[String], why: &'static str| if list.is_empty() { Some(why) } else { None };

        bar::action_group_spaced(ui, space::word(), |row| {
            let send = counted("Send", can.send.len(), "");
            let does = "Puts the ticked ones there as they are here";
            let off = away.or(none(&can.send, "Tick something that is not sent, or that is older there"));
            if row.show(Button::new("device-send", &send, does).off(off)) {
                self.act(cx, device, |device| Ask::Send { device, items: can.send.clone() });
            }
            let remove = counted("Remove", can.remove.len(), if can.lost.is_empty() { "" } else { "…" });
            let off = away.or(none(&can.remove, "Tick something that is on it"));
            if row.show(Button::new("device-remove", &remove, "Takes the ticked ones off the device. What is here stays").off(off)) {
                if can.lost.is_empty() {
                    self.act(cx, device, |device| Ask::Remove { device, items: can.remove.clone() });
                } else {
                    self.holds.asks = true;
                }
            }
            let bring = counted("Bring back", can.bring.len(), "");
            let off = away.or(none(&can.bring, "Tick a save that is only there, or newer there"));
            if row.show(Button::new("device-bring", &bring, "Copies the ticked saves to this computer").off(off)) {
                self.act(cx, device, |device| Ask::Bring { device, items: can.bring.clone() });
            }
            let off = away.or(store.reads.then_some("It is being read"));
            if row.item(size::button(), |ui| Tool::new("device-read", Icon::Refresh, "Read it again", "Looks at what is on the device now").side(size::button()).off(off).show(ui)) {
                self.ask(cx.app, &device.id, &Ask::Read { device: device.id.clone() });
            }
        });
        let foot = (y + space::edge() + size::button()).max(ui.item_rect_max()[1]);
        end_at(ui, [x, foot + space::edge()]);
    }

    /// Asks for `ask`, and unticks what it was about.
    fn act(&mut self, cx: &mut Cx<'_, '_>, device: &Device, ask: impl FnOnce(String) -> Ask) {
        if self.ask(cx.app, &device.id, &ask(device.id.clone())) {
            self.holds = State::default();
        }
    }

    /// Asks before a save goes that this computer has no copy of.
    fn sure(&mut self, cx: &mut Cx<'_, '_>, device: &Device, store: &Store) {
        let ui = cx.ui;
        let can = choices(&store.items, &self.holds.ticked);
        if can.lost.is_empty() {
            self.holds.asks = false;
            return;
        }
        let words = format!("{} is only on {}", can.lost.join(", "), device.name);
        let acts = [
            Button::new("device-bring-first", "Bring back first", "Copies the saves to this computer. Remove them when they are here").tone(Tone::Primary),
            Button::new("device-remove-sure", "Remove for good", "Takes them off the device. There is no other copy").tone(Tone::Danger),
            Button::new("device-keep", "Keep them", "Changes nothing"),
        ];
        let [x, y] = ui.cursor_screen_pos();
        let width = ui.content_region_avail()[0] - 2.0 * PAD;
        ui.set_cursor_screen_pos([x + PAD, y]);
        let about = "A save that is removed there is gone. Bring it back first to keep it.";
        let hit = Banner { level: Level::Warning, words: &words, amount: "", bar: None, about, note: "", acts: &acts }.show(ui, width);
        end_at(ui, [x, ui.item_rect_max()[1] + space::EDGE]);
        match hit {
            Some(0) => self.act(cx, device, |device| Ask::Bring { device, items: can.bring }),
            Some(1) => self.act(cx, device, |device| Ask::Remove { device, items: can.remove }),
            Some(_) => self.holds.asks = false,
            None => {}
        }
    }

    fn items(&mut self, ui: &Ui, store: &Store, sort: Sort, swept: bool, mut marked: Option<(Bounds, &mut Vec<String>)>) {
        let of: Vec<&Item> = store.items.iter().filter(|i| i.sort == sort).collect();
        if of.is_empty() {
            return;
        }
        let there: u64 = of.iter().filter(|i| i.beside != Beside::Here).map(|i| i.bytes).sum();
        row::group(ui, &format!("{}, {}", told::sort(sort), told::size(there)));
        for item in of {
            let on = self.holds.ticked.contains(&item.id);
            let stands = if item.moves { "On its way" } else { told::beside(item.beside) };
            let note = format!("{stands}, {}", told::size(item.bytes));
            let id = format!("device-item-{}", item.id);
            let when = item.at.map_or_else(|| "Drag a box to tick items".to_owned(), |at| format!("From {}. Drag a box to tick items", told::ago(at)));
            let row = Row::new(&id, &item.name).list().tick(on).icon(icon(sort)).note(&note).does(&when).dim(item.beside == Beside::Here);
            let off = item.off.as_deref().or(item.moves.then_some("It is on its way"));
            let hit = row.off(off).show(ui);
            if off.is_none()
                && let Some((rect, found)) = marked.as_mut()
                && selection::overlaps(*rect, [hit.at.min, hit.at.max])
            {
                found.push(item.id.clone());
            }
            if hit.clicked && !swept && !self.holds.ticked.remove(&item.id) {
                self.holds.ticked.insert(item.id.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::device_hub::stand_in;

    #[test]
    fn what_is_ticked_is_only_sent_removed_or_brought_where_that_means_something() {
        let items = stand_in::store().items;
        let all: BTreeSet<String> = items.iter().map(|i| i.id.clone()).collect();
        let can = choices(&items, &all);
        assert_eq!(can.send, ["m1", "m3"], "the older one and the one that is not there");
        assert!(!can.remove.contains(&"m3".to_owned()), "it is not on it");
        assert_eq!(can.bring, ["s1", "s2"]);
        assert_eq!(can.lost, ["Campaign, Outskirts", "Profile Sam"], "asked about before they go");
        assert_eq!(choices(&items, &BTreeSet::new()), Choices::default());
    }

    #[test]
    fn what_moves_is_left_alone() {
        let mut items = stand_in::store().items;
        items[0].moves = true;
        items[2].off = Some("The device has no room for it".into());
        let ticked = ["m1", "m3"].map(str::to_owned).into();
        assert_eq!(choices(&items, &ticked), Choices::default());
    }
}
