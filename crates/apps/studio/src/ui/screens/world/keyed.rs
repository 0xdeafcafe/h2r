//! A number or a colour that may have keys over the day, as a row: the key at
//! its right puts one at the hour, and a change then is for that hour
//! (docs/apps/studio/design/fog.md, "By the hour").

use dear_imgui_rs::Ui;
use key_curves::Keyed;
use sky_edit::day;

use super::land;
use crate::theme;
use crate::ui::kit::layout::{Area, Stick};
use crate::ui::kit::colour::{Along, ColourField, Gradient, Kept};
use crate::ui::kit::field::Number;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, line, touch};

/// Why what has keys does not change while the day goes by.
pub(super) const RUNS: &str = "The day runs: let it stand still to change what has keys";
pub(super) const HAS_KEYS: &str = "It has keys: a change is for this hour";

/// The key at the right of a row. `here` is whether there is one at this hour.
/// Whether it was pressed.
pub(super) fn key(ui: &Ui, id: &str, here: bool, keyed: bool, off: Option<&str>) -> bool {
    let (name, does) = match (here, keyed) {
        (true, _) => ("Take the key away", "It has a key at this hour. Without its last one it is the same all day"),
        (false, true) => ("Key it here", "Keeps what it is now at this hour, among its other keys"),
        (false, false) => ("Change it over the day", "Puts a key at this hour. Go to another hour and change it there, and it goes from one to the other"),
    };
    let area = Area::here(ui, [size::field(); 2]);
    let _off = crate::ui::kit::touch::disabled::off(ui, off);
    let hit = touch(ui, &format!("##{id}-key"), area.size(), &Tip::new(name, does));
    let (a, b) = area.stick(Stick::Centre, [size::MARKER; 2]).corners();
    let dl = theme::paint();
    let ink = if off.is_some() { t::DISABLED } else { hit.ease(t::TEXT, t::LINK, t::ACCENT) };
    if here {
        fill(&dl, a, b, ink);
    }
    line(&dl, a, b, if here || hit.hovered { ink } else { t::FIELD_LINE });
    hit.ring(ui, &dl, false);
    hit.clicked
}

/// Whether the pointer is on what `rows` draws, one under the other.
pub(super) fn pointed(ui: &Ui, rows: impl FnOnce()) -> bool {
    let from = ui.cursor_screen_pos();
    let wide = ui.content_region_avail()[0];
    rows();
    let to = [from[0] + wide, ui.cursor_screen_pos()[1]];
    ui.is_window_hovered() && ui.is_mouse_hovering_rect(from, to)
}

/// The hour rows are at.
#[derive(Clone, Copy, Debug)]
pub(super) struct Hour {
    pub at: f32,
    /// It is on its way: a key would be put at another each frame.
    pub runs: bool,
    /// What reads the values goes by the hour, so keys are offered.
    pub keys: bool,
}

impl Hour {
    /// A row whose field is `field` wide and shows the value of this hour.
    fn row<V: key_curves::Value>(self, ui: &Ui, id: &str, tip: Tip<'_>, value: &mut Keyed<V>, field: impl FnOnce(Tip<'_>, f32, Option<&str>, &mut V) -> bool) -> bool {
        let (at, keyed) = (self.at, value.is_keyed());
        let off = (self.keys && self.runs).then_some(RUNS);
        let tip = match keyed {
            true if self.keys => tip.note(HAS_KEYS),
            true => tip.note("It changes over the day, and the game's own fog has it as it is at one hour"),
            false => tip,
        };
        let mut now = day::at(value, at);
        let (mut changed, mut flipped) = (false, false);
        land::property(ui, id, tip, None, |w| {
            crate::ui::kit::bar::action_group_spaced(ui, space::icon(), |row| {
                let field_w = if self.keys { w - size::field() - space::icon() } else { w };
                changed = row.item(field_w, |_| field(tip, field_w, off.filter(|_| keyed), &mut now));
                if self.keys {
                    flipped = row.item(size::field(), |ui| key(ui, id, day::key_at(value, at).is_some(), keyed, off));
                }
            });
        });
        let next = match (flipped, changed) {
            (true, _) => day::flipped(value, at),
            (_, true) => day::turned(value, at, now),
            _ => None,
        };
        next.map(|next| *value = next).is_some()
    }

    pub(super) fn number(self, ui: &Ui, id: &str, tip: Tip<'_>, value: &mut Keyed<f32>, look: impl FnOnce(Number<'_>) -> Number<'_>) -> bool {
        self.row(ui, id, tip, value, |tip, w, off, now| look(Number::new(id, tip, w)).off(off).show(ui, now))
    }

    /// A colour as the screen shows it, and once it has keys all of its day.
    pub(super) fn colour(self, ui: &Ui, id: &str, tip: Tip<'_>, value: &mut Keyed<[f32; 3]>) -> bool {
        let mut changed = self.row(ui, id, tip, value, |tip, w, off, now| ColourField::new(id, tip, w, Kept::Screen).off(off).show(ui, now).changed);
        if self.keys && value.is_keyed() {
            let id = format!("{id}-day");
            let tip = Tip::new("Over the day", "Its colour from one midnight to the next. Double click the bar for another stop, and pull one off it to take it out");
            land::property(ui, &id, tip, None, |w| {
                let bar = Gradient { along: Along::HOURS, kept: Kept::Screen, ..Gradient::new(&id, tip, w) };
                changed |= bar.show_as(ui, value, |keyed, hour| day::at(keyed, hour as f32)).changed;
            });
        }
        changed
    }
}
