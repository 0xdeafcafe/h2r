//! The pane at the left: every device by the name its owner gave it, whether
//! it is here, and what it does.

use super::{Devices, PICKS, said};
use crate::app::device_hub::{Hub, told};
use crate::devices::{Board, Device, Reach};
use crate::ui::kit::button::Button;
use crate::ui::kit::card::Card;
use crate::ui::kit::device::Model;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::shell::Cx;

/// How wide a card's picture is.
const ART: f32 = 52.0;
/// How tall the line of a run is at a card's foot.
const BAR: f32 = 3.0;

/// A device nothing can be played on now, whatever is asked of it.
fn away(device: &Device) -> bool {
    device.never.is_some() || matches!(device.reach, Reach::Away(_))
}

/// The devices as they are listed: those that are here, then the others.
pub(super) fn ordered(board: &Board) -> impl Iterator<Item = &Device> {
    let (here, others) = (board.devices.iter().filter(|d| !away(d)), board.devices.iter().filter(|d| away(d)));
    here.chain(others)
}

/// What a card says of its device: what it does, else how it is; and how far
/// that is.
fn says(hub: &Hub, device: &Device) -> (String, Option<f32>) {
    match (hub.board.run(&device.id), hub.board.live(&device.id)) {
        (Some(run), _) if run.failed() => ("It did not get there".to_owned(), None),
        (Some(run), _) => (told::doing(run), Some(told::share(run))),
        (_, Some(live)) if live.paused => ("Paused".to_owned(), None),
        (_, Some(live)) => (format!("Running for {}", told::clock(live.for_s)), None),
        _ => (told::line(device), None),
    }
}

impl Devices {
    pub(super) fn list_pane(&mut self, cx: &mut Cx<'_, '_>) {
        let room = cx.room;
        scroll(cx.ui, "##devices-list", room, || {
            self.cards(cx);
            self.blind(cx);
            self.add(cx);
        });
    }

    fn cards(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let hub = &cx.app.devices;
        let shown = hub.shown().map(|d| d.id.as_str()).filter(|_| !self.adding);
        let width = ui.content_region_avail()[0] - 2.0 * space::ICON;
        let (mut group, mut picked) = ("", None);
        for (n, device) in ordered(&hub.board).enumerate() {
            let of = if away(device) { "Not here" } else { "Here" };
            if of != group {
                row::group(ui, of);
                group = of;
            }
            let (note, share) = says(hub, device);
            let does = format!("{}. {}. {}", told::model(device), told::reach(device.reach), told::holds(&device.holds));
            let mut tip = Tip::new(&device.name, &does);
            if let Some((_, key)) = PICKS.get(n) {
                tip = tip.key(Bound::Own(key));
            }
            let id = format!("device-{}", device.id);
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + space::ICON, y]);
            let card = Card { id: &id, tip, note: &note, picture: None, icon: Icon::Device, selected: shown == Some(device.id.as_str()), off: None };
            let bright = if away(device) { 0.55 } else { 1.0 };
            let model = Model::new(device.kind, &device.code);
            let on = card.drawn(ui, width, ART, |at, [w, h]| model.plate(ui, &cx.studio.fonts, [at[0] - w * 0.5, at[1] - h * 0.5], [w, h], bright));
            if let Some(share) = share {
                ui.set_cursor_screen_pos([on.min[0], on.max[1] - BAR]);
                feedback::progress(ui, width, Some(share));
            }
            end_at(ui, [x, on.max[1] + space::ICON]);
            if on.clicked {
                picked = Some(device.id.clone());
            }
        }
        if let Some(id) = picked {
            self.pick(cx.app, &id);
        }
    }

    /// The devices that can't be found, and what would find them.
    fn blind(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let blind = cx.app.devices.board.blind.clone();
        for (kind, trouble) in blind {
            row::group(ui, &format!("{} is not looked for", kind.words()));
            said(ui, Some(Level::Warning), &format!("{}. {}", trouble.what.trim_end_matches('.'), trouble.todo));
            if let Some(mend) = &trouble.mend {
                let (words, does) = told::mend(mend);
                let id = format!("device-blind-{}", kind.key());
                let [x, y] = ui.cursor_screen_pos();
                ui.set_cursor_screen_pos([x + space::EDGE, y]);
                if Button::new(&id, words, does).show(ui) {
                    self.mend(cx, kind, None, mend);
                }
                end_at(ui, [x, ui.item_rect_max()[1] + space::EDGE]);
            }
        }
    }

    fn add(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let half = cx.app.devices.board.set_up.as_ref().filter(|s| s.device.is_none()).map(|s| s.kind.words());
        let words = half.map_or_else(|| "Add a device".to_owned(), |kind| format!("Go on with the {kind}"));
        let does = "Shows how a phone, an Apple TV, a Quest or an Xbox is set up, step by step";
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::ICON, y + space::ICON]);
        let width = ui.content_region_avail()[0] - space::ICON;
        if Button::new("devices-add", &words, does).icon(Icon::Add).key(Bound::Own("A")).width(width).show(ui) {
            self.adding = true;
        }
        end_at(ui, [x, ui.item_rect_max()[1] + space::ICON]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::device_hub::stand_in;

    #[test]
    fn those_that_are_here_come_first() {
        let board = stand_in::board();
        let names: Vec<_> = ordered(&board).map(|d| d.id.as_str()).collect();
        assert_eq!(names.len(), board.devices.len());
        assert_eq!(names.last(), Some(&"xbox"), "the one that is away");
        assert_eq!(names.first(), Some(&"tv"));
    }
}
