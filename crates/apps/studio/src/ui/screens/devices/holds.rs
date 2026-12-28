//! What is on a device: the maps, the packages and the saves, each beside
//! what this computer has, and the room that is left. What is ticked is sent,
//! removed or brought back.

use std::collections::BTreeSet;

use dear_imgui_rs::Ui;

use super::{Devices, PAD, list::fold_band, said};
use crate::app::device_hub::told;
use crate::devices::{Ask, Beside, Device, Item, Sort, Store};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tool, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::selection::{self, Bounds, Drag, Follow};
use crate::ui::kit::things::Banner;
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct State {
    /// Discovery can change the visible device without a click.
    device: Option<String>,
    /// The ids of the ticked items.
    ticked: BTreeSet<String>,
    folded: [bool; Sort::ALL.len()],
    sweep: Option<Drag<BTreeSet<String>>>,
    /// Only the selection that raised this warning may be removed by it.
    asks: Option<Choices>,
    /// The next frame scrolls here.
    pub(super) show: bool,
}

/// What can be done with what is ticked, by the ids of the items.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
        (Some(free), Some(whole)) if whole >= free && whole > 0 => format!("{} free of {}", told::size(free), told::size(whole)),
        (Some(free), _) => format!("{} free", told::size(free)),
        _ if store.reads => "Reading contents".into(),
        _ => "Free space unknown".into(),
    }
}

fn icon(sort: Sort) -> Icon {
    match sort {
        Sort::Map => Icon::Level,
        Sort::Package => Icon::Package,
        Sort::Save => Icon::Save,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transfer {
    Send,
    Remove,
    Bring,
}

/// One definition for both the buttons under the list and the row menu.
struct Command<'a> {
    transfer: Transfer,
    id: &'static str,
    label: String,
    icon: Icon,
    does: &'static str,
    off: Option<&'a str>,
}

fn commands<'a>(can: &Choices, off: Option<&'a str>) -> [Command<'a>; 3] {
    [
        Command {
            transfer: Transfer::Send,
            id: "device-send",
            label: counted("Send", can.send.len(), ""),
            icon: Icon::Upload,
            does: "Sends missing and newer copies to the device",
            off: off.or(can.send.is_empty().then_some("Tick something that is not sent, or that is older there")),
        },
        Command {
            transfer: Transfer::Remove,
            id: "device-remove",
            label: counted("Remove", can.remove.len(), if can.lost.is_empty() { "" } else { "…" }),
            icon: Icon::Remove,
            does: "Takes these off the device. What is here stays",
            off: off.or(can.remove.is_empty().then_some("Tick something that is on it")),
        },
        Command {
            transfer: Transfer::Bring,
            id: "device-bring",
            label: counted("Bring back", can.bring.len(), ""),
            icon: Icon::Download,
            does: "Copies saves that are newer or only on the device to this computer",
            off: off.or(can.bring.is_empty().then_some("Tick a save that is only there, or newer there")),
        },
    ]
}

/// There is something to say of what is on `device`: a list, one being read
/// again, or a tool that failed. That nothing was played there yet is not.
pub(super) fn to_show(app: &crate::app::App, device: &Device) -> bool {
    app.devices.board.live(&device.id).is_some()
        || app.devices.board.store(&device.id).is_some_and(|store| {
            !store.items.is_empty() || store.trouble.as_ref().is_some_and(|t| !t.said.is_empty())
        })
}

impl Devices {
    pub(super) fn store(&mut self, cx: &mut Cx<'_, '_>, device: &Device) {
        let ui = cx.ui;
        let width = ui.content_region_avail()[0];
        let store = cx.app.devices.board.store(&device.id).cloned();
        if self.holds.device.as_ref().is_some_and(|id| id != &device.id) {
            self.holds = State { show: true, ..State::default() };
        }
        if self.holds.device.is_none() {
            self.holds.device = Some(device.id.clone());
            if let Some(tour) = &mut cx.app.devices.tour {
                self.holds.ticked.extend(std::mem::take(&mut tour.ticked).iter().map(|id| (*id).to_owned()));
            }
        }
        if std::mem::take(&mut self.holds.show) {
            ui.set_scroll_y(0.0);
        }
        let away = (!device.reach.here()).then(|| format!("{} is not here", device.name));
        let off = device.never.as_deref().or(away.as_deref())
            .or(store.as_ref().is_some_and(|s| s.reads).then_some("Reading what is on it"));
        let left = store.as_ref().map(room).unwrap_or_else(|| "No list yet".into());
        bar::pane_tools(ui, width, size::TOOL, |end| match end {
            End::Left => bar::said(ui, &left),
            End::Right => {
                if Tool::new("device-read", Icon::Refresh, "Read it again", "Looks at what is on the device now").off(off).show(ui) {
                    self.ask(cx.app, &device.id, &Ask::Read { device: device.id.clone() });
                }
            }
        });
        let Some(store) = store else {
            self.holds.asks = None;
            if let Some(why) = off {
                said(ui, None, why);
            }
            return;
        };
        if let (Some(free), Some(whole)) = (store.free, store.whole)
            && whole >= free && whole > 0
        {
            let pad = Pad { left: space::EDGE, right: space::EDGE, bottom: space::EDGE, top: 0.0 };
            layout::column_wide(ui, width, |column| column.inset(pad, |column| {
                column.put(|room| feedback::progress(ui, room, Some(1.0 - free as f32 / whole as f32)));
            }));
        }
        let off = off.or(store.trouble.as_ref().map(|trouble| trouble.todo.as_str()));
        if let Some(trouble) = &store.trouble {
            said(ui, Some(Level::Error), &format!("{}. {}", trouble.what.trim_end_matches('.'), trouble.todo));
        }
        // The drag box is a picture overlay clipped to the scroll window.
        let origin = Area::here(ui, [width, 0.0]);
        let start = origin.corners().0;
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
                let corner = [start[0] + sweep.from[0], start[1] + sweep.from[1]];
                Some(selection::bounds(corner, selection::clamp(*point, view)))
            }
            _ => None,
        };
        let mut found = Vec::new();
        let mut picked = None;
        for (n, sort) in Sort::ALL.into_iter().enumerate() {
            let items: Vec<_> = store.items.iter().filter(|item| item.sort == sort).collect();
            if items.is_empty() { continue; }
            let there: u64 = items.iter().filter(|item| item.beside != Beside::Here).map(|item| item.bytes).sum();
            let id = format!("device-contents-{}", sort.key());
            if fold_band(ui, &id, told::sort(sort), &told::size(there), &mut self.holds.folded[n])
                && let Some(action) = self.items(ui, &store.items, &items, sort, off, cx.focused, swept, paint.zip(Some(&mut found)))
            {
                picked = Some(action);
            }
        }
        let end = Area::here(ui, [width, 0.0]).corners().1;
        if selection::pressed(ui, [start, end]) {
            let point = ui.io().mouse_pos();
            self.holds.sweep = Some(Drag::new(ui, [point[0] - start[0], point[1] - start[1]], self.holds.ticked.clone()));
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
        if store.items.is_empty() {
            if !store.reads && store.trouble.is_none() {
                said(ui, None, "Nothing yet. What you play on it is sent by itself.");
            }
            self.holds.asks = None;
            return;
        }

        let can = choices(&store.items, &self.holds.ticked);
        layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |column| column.put(|width| {
            let commands = commands(&can, off);
            let buttons: Vec<_> = commands.iter().map(|cmd| {
                let mut button = Button::new(cmd.id, &cmd.label, cmd.does).off(cmd.off);
                if cmd.transfer == Transfer::Send {
                    button = button.icon(cmd.icon);
                }
                (button, cmd.transfer)
            }).collect();
            let sizes: Vec<_> = buttons.iter().map(|(button, _)| [button.natural(ui), size::button()]).collect();
            layout::flow(ui, width, [space::ICON; 2], &sizes, |n, cell| {
                let (button, transfer) = buttons[n];
                if button.width(cell.width()).show(ui) {
                    picked = Some(transfer);
                }
            });
        })));

        if off.is_some() {
            self.holds.asks = None;
            return;
        }
        match picked {
            Some(Transfer::Send) => self.act(cx, device, |device| Ask::Send { device, items: can.send }),
            Some(Transfer::Bring) => self.act(cx, device, |device| Ask::Bring { device, items: can.bring }),
            Some(Transfer::Remove) if can.lost.is_empty() => self.act(cx, device, |device| Ask::Remove { device, items: can.remove }),
            Some(Transfer::Remove) => {
                self.holds.asks = Some(can.clone());
                self.sure(cx, device, can);
                ui.set_scroll_here_y(1.0);
            }
            None if self.holds.asks.as_ref() == Some(&can) => self.sure(cx, device, can),
            None => self.holds.asks = None,
        }
    }

    /// Asks for `ask`, and unticks what it was about.
    fn act(&mut self, cx: &mut Cx<'_, '_>, device: &Device, ask: impl FnOnce(String) -> Ask) {
        if self.ask(cx.app, &device.id, &ask(device.id.clone())) {
            self.holds = State::default();
        }
    }

    /// Asks before a save goes that this computer has no copy of.
    fn sure(&mut self, cx: &mut Cx<'_, '_>, device: &Device, can: Choices) {
        let ui = cx.ui;
        let words = format!("Only {} has the latest copy of {}", device.name, can.lost.join(", "));
        let acts = [
            Button::new("device-bring-first", "Bring back first", "Copies the saves to this computer. Remove them when they are here").tone(Tone::Primary),
            Button::new("device-remove-sure", "Remove for good", "Removes the selected items, including these saves").tone(Tone::Danger),
            Button::new("device-keep", "Keep them", "Changes nothing"),
        ];
        let about = "A save that is removed there is gone. Bring it back first to keep it.";
        let banner = Banner { level: Level::Warning, words: &words, amount: "", bar: None, about, note: "", acts: &acts };
        let hit = layout::column(ui, |column| column.inset(Pad::sides(PAD, space::EDGE), |column| column.put(|width| banner.show(ui, width))));
        match hit {
            Some(0) => self.act(cx, device, |device| Ask::Bring { device, items: can.bring }),
            Some(1) => self.act(cx, device, |device| Ask::Remove { device, items: can.remove }),
            Some(_) => self.holds.asks = None,
            None => {}
        }
    }

    fn items(
        &mut self,
        ui: &Ui,
        all: &[Item],
        items: &[&Item],
        sort: Sort,
        unavailable: Option<&str>,
        focused: bool,
        swept: bool,
        mut marked: Option<(Bounds, &mut Vec<String>)>,
    ) -> Option<Transfer> {
        let mut picked = None;
        for item in items {
            let on = self.holds.ticked.contains(&item.id);
            let stands = match item.beside {
                _ if item.moves => "On its way",
                Beside::There => "Only on this device",
                other => told::beside(other),
            };
            let id = format!("device-item-{}", item.id);
            let when = item.at.map(|at| format!(", from {}", told::ago(at))).unwrap_or_default();
            let does = format!("{stands}{when}. Drag a box to tick items. Right-click or press Shift F10 for actions");
            let bytes = told::size(item.bytes);
            let off = item.off.as_deref().or(item.moves.then_some("It is on its way"));
            let row = Row::new(&id, &item.name).list().tick(on).selected(on, focused).icon(icon(sort))
                .note(&bytes).does(&does).off(off).pitch(size::TABLE_ROW);
            let hit = if item.beside == Beside::Same && !item.moves { row } else { row.subtitle(stands).warns() }.show(ui);
            if off.is_none()
                && let Some((rect, found)) = marked.as_mut()
                && selection::overlaps(*rect, [hit.at.min, hit.at.max])
            {
                found.push(item.id.clone());
            }
            if (hit.clicked || hit.opened) && !swept && !self.holds.ticked.remove(&item.id) {
                self.holds.ticked.insert(item.id.clone());
            }
            if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                // A menu outside the ticks acts on its row alone. Dismissing
                // it leaves the original selection intact.
                let one = BTreeSet::from([item.id.clone()]);
                let can = choices(all, if on { &self.holds.ticked } else { &one });
                let [send, remove, bring] = commands(&can, unavailable.or(off));
                for cmd in [send, bring, remove] {
                    let mut entry = MenuRow::new(cmd.id, &cmd.label).icon(cmd.icon).does(cmd.does).off(cmd.off);
                    if cmd.transfer == Transfer::Remove {
                        entry = entry.danger();
                    }
                    if entry.show(ui) {
                        if !on {
                            self.holds.ticked = one;
                        }
                        picked = Some(cmd.transfer);
                        break;
                    }
                }
            }
        }
        picked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::state;
    use crate::app::device_hub::stand_in;
    use crate::script::{Button as Mouse, Step};

    #[test]
    fn the_row_menu_sends_only_eligible_ticks_and_clears_the_counts() {
        state("contents-menu", stand_in::board, |h, app, asked| {
            for id in ["m1", "m2", "m3"] {
                let ([_, top, _, bottom], _) = h.scene.find(&format!("###device-item-{id}")).unwrap();
                assert!(bottom - top == size::TABLE_ROW || bottom - top == size::TWO_LINE_ROW);
                h.step(app, &Step::Click(format!("###device-item-{id}"), Mouse::Left)).unwrap();
            }
            assert!(h.scene.find("Send 2###device-send").is_ok());
            h.step(app, &Step::Click("###device-item-m1".into(), Mouse::Right)).unwrap();
            h.step(app, &Step::Click("Send 2###menu-device-send".into(), Mouse::Left)).unwrap();
            assert!(asked.borrow().contains(&Ask::Send { device: "tv".into(), items: vec!["m1".into(), "m3".into()] }));
            let store = app.devices.board.store("tv").unwrap();
            assert!(store.items.iter().filter(|item| item.sort == Sort::Map).all(|item| item.beside == Beside::Same));
            assert!(h.scene.find("Send###device-send").is_ok());
            assert!(h.scene.find("Remove###device-remove").is_ok());
        });
    }

    #[test]
    fn a_menu_on_an_unticked_save_protects_it_and_leaves_other_items_alone() {
        let board = || {
            let mut board = stand_in::board();
            for (_, store) in &mut board.stores {
                store.items.retain(|item| matches!(item.id.as_str(), "m1" | "s2"));
            }
            board
        };
        state("contents-save", board, |h, app, asked| {
            h.step(app, &Step::Click("###device-item-m1".into(), Mouse::Left)).unwrap();
            h.step(app, &Step::Click("###device-item-s2".into(), Mouse::Right)).unwrap();
            h.step(app, &Step::Click("###menu-device-remove".into(), Mouse::Left)).unwrap();
            assert!(h.scene.find("Remove 1…###device-remove").is_ok());
            h.step(app, &Step::Click("###device-bring-first".into(), Mouse::Left)).unwrap();
            assert!(asked.borrow().contains(&Ask::Bring { device: "tv".into(), items: vec!["s2".into()] }));
            assert!(!asked.borrow().iter().any(|ask| matches!(ask, Ask::Remove { .. })));
            assert!(h.scene.find("###device-bring-first").is_err());
            assert!(h.scene.find("###device-item-s2").is_ok());
        });
    }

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
