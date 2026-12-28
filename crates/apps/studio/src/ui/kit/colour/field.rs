//! A colour's field: a swatch that opens the picker beside its window, its hex to
//! type, and for one that can be stronger than white or seen through, how
//! strong and how much. A swatch let go on it gives it its colour.

use std::cell::Cell;

use dear_imgui_rs::{MouseButton, Ui};
use key_curves::Value;

use super::Hit;
use super::gradient::squares;
use super::stops::{raw, with};
use super::picker::{self, Of};
use super::swatches;
use super::value::{Colour, Kept, parse};
use crate::theme;
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::field::{Change, Number, TextField};
use crate::ui::kit::layout::Area;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill_value, line, touch};

/// The swatch, and the numbers after the hex.
pub(crate) const SWATCH: f32 = 32.0;
const NUMBER: f32 = 52.0;
const NARROW_NUMBER: f32 = size::SIZE_CELL[0];
/// The hex is left out sooner than cut.
const HEX: f32 = 60.0;

/// Visible focus targets in the colour row, including optional numeric fields.
#[derive(Clone, Copy, Default)]
pub(crate) struct ColourBounds {
    pub swatch: Option<Area>,
    pub hex: Option<Area>,
    pub strength: Option<Area>,
    pub alpha: Option<Area>,
}

fn last_box(ui: &Ui) -> Area {
    let a = ui.item_rect_min();
    let b = ui.item_rect_max();
    Area::new(a, [b[0] - a[0], b[1] - a[1]])
}

/// One colour, as a field of a form.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ColourField<'a> {
    id: &'a str,
    tip: Tip<'a>,
    width: f32,
    kept: Kept,
    most: f32,
    change: Change,
    off: Option<&'a str>,
    opens: bool,
    picker_name: Option<&'a str>,
}

thread_local! {
    /// The part whose change is not over yet.
    static MOVING: Cell<Option<u32>> = const { Cell::new(None) };
}

/// Part `id` did or did not change this frame; it is done when the button
/// is up and nothing is typed in.
pub(super) fn settled(ui: &Ui, id: u32, changed: bool) -> Hit {
    if changed {
        MOVING.set(Some(id));
    }
    let done = MOVING.get() == Some(id) && !ui.is_mouse_down(MouseButton::Left) && !ui.is_any_item_active();
    if done {
        MOVING.set(None);
    }
    Hit { changed, done }
}

impl<'a> ColourField<'a> {
    /// How wide each number after its hex is, with a gap of `space::ICON`
    /// before it: how strong it is, then how much there is of it.
    pub(crate) const NUMBER: f32 = NUMBER;

    /// A colour whose numbers are `kept` so.
    pub(crate) fn new(id: &'a str, tip: Tip<'a>, width: f32, kept: Kept) -> Self {
        Self { id, tip, width, kept, most: 1.0, change: Change::None, off: None, opens: false, picker_name: None }
    }

    /// It can be this many times stronger than white.
    pub(crate) fn strong(mut self, most: f32) -> Self {
        self.most = most.max(1.0);
        self
    }

    pub(crate) fn change(mut self, change: Change) -> Self {
        self.change = change;
        self
    }

    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    /// Something else than a press opens its picker this frame: Return on
    /// its row.
    pub(crate) fn opens(mut self, opens: bool) -> Self {
        self.opens = opens;
        self
    }

    pub(crate) fn picker_name(mut self, title: &'a str) -> Self {
        self.picker_name = Some(title);
        self
    }

    /// Three numbers are a colour, four one with how much there is of it.
    pub(crate) fn show<V: Value>(&self, ui: &Ui, value: &mut V) -> Hit {
        self.show_measured(ui, value, &mut ColourBounds::default())
    }

    pub(crate) fn show_measured<V: Value>(&self, ui: &Ui, value: &mut V, bounds: &mut ColourBounds) -> Hit {
        *bounds = ColourBounds::default();
        let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let was = raw(value);
        let now = self.kept.read(was);
        let mut next = now;
        let hit = self.draw(ui, V::PARTS > 3, &mut next, bounds);
        if !hit.changed || next == now {
            return Hit { changed: false, ..hit };
        }
        *value = with(value, self.kept.put(was, next));
        hit
    }

    fn draw(&self, ui: &Ui, sheer: bool, c: &mut Colour, bounds: &mut ColourBounds) -> Hit {
        let words = c.words();
        let note = format!("{words}, {}. {}", c.name(), self.kept.says());
        let tip = if self.tip.note.is_empty() { self.tip.note(&note) } else { self.tip };
        let on = touch(ui, &format!("##{}-swatch", self.id), [SWATCH, size::field()], &tip);
        bounds.swatch = Some(last_box(ui));
        let dl = theme::paint();
        let middle = (on.min[0] + on.max[0]) * 0.5;
        fill_value(&dl, on.min, on.max, c.ink());
        if sheer && c.alpha < 1.0 {
            let [r, g, b, _] = c.ink();
            squares(&dl, [middle, on.min[1]], on.max);
            fill_value(&dl, [middle, on.min[1]], on.max, [r, g, b, c.alpha]);
        }
        let edge = if picker::is_on(on.id) { t::ACCENT_HOVER } else { self.change.colour().unwrap_or(on.ease(t::FIELD_LINE, t::TEXT, t::ACCENT)) };
        line(&dl, on.min, on.max, edge);
        on.ring(ui, &dl, false);
        swatches::carry(ui, &on, *c);
        let of = Of { id: on.id, name: self.picker_name.unwrap_or(self.tip.name), kept: self.kept, most: self.most, sheer, off: self.off };
        let mut changed = picker::follow(ui, &of, c);
        let list = format!("##{}-picker", self.id);
        let next = picker::passes(ui, on.id);
        if let Some((pinned, None, at)) = crate::paint_probe::pose::colour(self.id, self.tip.name)
            && self.off.is_none() && !picker::is_on(of.id)
        {
            picker::place_capture(pinned, at);
            picker::open(ui, &list, &of, &on, *c);
        }
        if (on.clicked || self.opens || next) && self.off.is_none() {
            picker::open(ui, &list, &of, &on, *c);
        }
        changed |= picker::popup(ui, &list, &of, &on, c);
        if self.off.is_none()
            && let Some(Carried { what: Cargo::Colour(to), .. }) =
                drag::land(ui, on.min, on.max, |c| matches!(c.what, Cargo::Colour(_)).then(|| Ok("Copy the colour here".into())))
        {
            // How much there is of a colour is this field's own.
            *c = Colour { alpha: c.alpha, strength: to.strength.min(self.most), ..to };
            changed = true;
        }
        let numbers = usize::from(self.most > 1.0) + usize::from(sheer);
        let gap = space::icon();
        let after_hex = self.width - SWATCH - gap - HEX;
        let number = if numbers == 0 { NUMBER } else {
            (after_hex / numbers as f32 - gap).clamp(NARROW_NUMBER, NUMBER)
        };
        let hex_w = self.width - SWATCH - gap - numbers as f32 * (number + gap);
        if hex_w >= HEX {
            changed |= self.hex(ui, hex_w, c);
            bounds.hex = Some(last_box(ui));
        }
        if self.most > 1.0 {
            let tip = Tip::new("Strength", "How many times as strong as white it is");
            changed |= self.number(ui, "strength", tip, number, [1.0, self.most], "\u{d7}", &mut c.strength);
            bounds.strength = Some(last_box(ui));
        }
        if sheer {
            let tip = Tip::new("How much", "How much there is of the colour");
            changed |= self.number(ui, "alpha", tip, number, [0.0, 1.0], "", &mut c.alpha);
            bounds.alpha = Some(last_box(ui));
        }
        let hit = settled(ui, on.id, changed);
        if hit.done {
            swatches::used(*c);
        }
        hit
    }

    fn hex(&self, ui: &Ui, width: f32, c: &mut Colour) -> bool {
        ui.same_line_with_spacing(0.0, space::icon());
        let id = format!("{}-hex", self.id);
        let name = format!("{} in numbers", self.tip.name);
        let tip = Tip::new(&name, "Type #RRGGBB, or three numbers to 255 or to 1");
        let look = TextField::new(&id, tip, "#RRGGBB", width).change(self.change);
        let mut words = c.hex();
        let typed = look.show(ui, &mut words).then(|| parse(&words)).flatten().filter(|to| Colour::plain(*to).bytes() != c.bytes());
        if let Some(to) = typed {
            c.shown = to;
        }
        typed.is_some()
    }

    fn number(&self, ui: &Ui, part: &str, tip: Tip<'_>, width: f32, ends: [f32; 2], unit: &str, value: &mut f32) -> bool {
        ui.same_line_with_spacing(0.0, space::icon());
        let id = format!("{}-{part}", self.id);
        Number::new(&id, tip, width).ends(ends).step(0.01, 2).unit(unit).change(self.change).show(ui, value)
    }
}

/// A colour the screen shows, as the kit's swatch: a press opens the kit's
/// picker, and another colour can be let go on it. Whether it changed.
pub(crate) fn swatch(ui: &Ui, id: &str, colour: &mut [f32; 3], tip: &str) -> bool {
    let (name, does) = tip.split_once(": ").unwrap_or((tip, ""));
    ColourField::new(id, Tip::new(name, does), 0.0, Kept::Screen).show(ui, colour).changed
}
