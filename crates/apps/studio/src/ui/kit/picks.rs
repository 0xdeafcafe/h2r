//! One pick that sets many things: words to type, cards with a picture each,
//! and a row for each thing the pick set, which can be locked or put back by
//! itself. The Mood and the Weather tab are made of these.

use dear_imgui_rs::Ui;

use super::button::{Button, Tool};
use super::card::Card;
use super::field::{Change, Shown, TextField};
use super::form::Property;
use super::icon::Icon;
use super::layout::{self, Area, Len, Pad, column};
use super::rename;
use super::tips::{Bound, Tip};
use super::tokens::{size, space};
use super::touch::Touch;

/// Cards in rows of up to three, leaving room for their names: the one that was
/// pressed, and the one under the pointer. `draw` draws one, so wide.
pub(crate) fn grid(ui: &Ui, cards: &[Card<'_>], tile: [f32; 2], gap: f32, draw: impl Fn(&Card<'_>, f32) -> Touch) -> [Option<usize>; 2] {
    let [mut hit, mut over] = [None; 2];
    column(ui, |body| body.inset(Pad::sides(space::EDGE, space::GROUP), |body| {
        body.put(|width| layout::tiles(ui, width, tile, gap, cards.len(), |n, slot| {
            let on = draw(&cards[n], slot.width());
            if on.clicked { hit = Some(n); }
            if on.hovered { over = Some(n); }
        }));
    }));
    [hit, over]
}

/// The same with a picture on each, `width` by `height`, and its name under it.
/// They are as much wider as the longest name needs, within a quarter more:
/// past that a name is cut, as one a person typed may be.
pub(crate) fn cards(ui: &Ui, cards: &[Card<'_>], [width, height]: [f32; 2]) -> [Option<usize>; 2] {
    let named = cards.iter().map(|card| card.swatch_width(ui)).fold(width, f32::max).min(width * 1.25);
    grid(ui, cards, [named, Card::swatch_height(height)], space::WORD, |card, wide| card.swatch(ui, [wide, height]))
}

/// Two fields beside each other in the room of one: `draw` is asked for the
/// first, then for the second, each so wide.
pub(crate) fn halves(ui: &Ui, width: f32, mut draw: impl FnMut(bool, f32)) {
    layout::across(ui, [width, size::field()], &[Len::REST; 2], space::icon(), |n, cell| draw(n == 0, cell.width()));
}

/// Two buttons across the foot of a pane, each half of it: which was pressed.
pub(crate) fn foot(ui: &Ui, area: Area, buttons: [Button<'_>; 2]) -> Option<usize> {
    let mut hit = None;
    area.pad(Pad::sides(space::EDGE, space::GROUP)).draw(ui, |row| {
        layout::across(ui, [row.width(), size::button()], &[Len::REST; 2], space::GROUP, |n, cell| {
            if buttons[n].width(cell.width()).show(ui) {
                hit = Some(n);
            }
        });
    });
    hit
}

/// How tall [`foot`] is.
pub(crate) fn foot_height() -> f32 {
    size::button() + 2.0 * space::GROUP
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NameDid {
    pub typed: bool,
    /// The name is done: whether it is to be kept.
    pub done: Option<bool>,
    /// It is to be taken away.
    pub gone: bool,
}

/// Something of the person's own: its name to type over, and a way to take it
/// away, which `gone` says the end of.
pub(crate) fn name_row(ui: &Ui, id: &str, tip: Tip<'_>, gone: &str, name: &mut String) -> NameDid {
    let gone_id = format!("{id}-gone");
    let bin = Tool::new(&gone_id, Icon::Delete, "Take it away", gone);
    let mut did = NameDid::default();
    Property { id, tip, ..Property::default() }.show(ui, |width, _| {
        let cells = [Len::REST, Len::Is(size::TOOL)];
        layout::across(ui, [width, size::field()], &cells, space::icon(), |n, cell| {
            if n > 0 {
                did.gone = bin.show(ui);
                return;
            }
            did.typed = TextField::new(id, tip, "A name", cell.width()).show(ui, name);
            did.done = rename::finish(ui, true);
        });
    });
    did
}

/// Plain words that ask for something, with a button that does it.
pub(crate) struct Words<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    /// An example, while nothing is typed.
    pub hint: &'a str,
    /// What the button does.
    pub does: &'a str,
    /// Why nothing can be asked for, and what is said when nothing was typed.
    pub off: Option<&'a str>,
    pub empty: &'a str,
}

impl Words<'_> {
    /// Whether they were asked for: the button, or Return.
    pub(crate) fn show(&self, ui: &Ui, text: &mut String) -> bool {
        let set_id = format!("{}-set", self.id);
        let set = Button::new(&set_id, "Set it", self.does).key(Bound::Own("Return"));
        let set = set.off(self.off.or(text.trim().is_empty().then_some(self.empty)));
        let field = format!("{}-words", self.id);
        let mut asked = false;
        column(ui, |body| body.inset(Pad::sides(space::EDGE, space::GROUP), |line| {
            line.put(|width| {
                let cells = [Len::REST, Len::Is(set.natural(ui))];
                layout::across(ui, [width, size::field()], &cells, space::icon(), |n, cell| {
                    if n == 0 {
                        asked |= TextField::new(&field, self.tip, self.hint, cell.width()).on_return().off(self.off).show(ui, text);
                    } else {
                        asked |= set.show(ui);
                    }
                });
            });
        }));
        asked && !text.trim().is_empty()
    }
}

/// A row of what a pick set.
pub(crate) struct Row<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    /// It is not as the pick left it.
    pub changed: bool,
    pub locked: bool,
    /// Why it does nothing here.
    pub off: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RowDid {
    /// Its lock was pressed.
    pub lock: bool,
    /// Its mark was: the pick's own goes back.
    pub back: bool,
}

impl Row<'_> {
    /// The row, with `field` drawn in the width that is left beside its lock.
    pub(crate) fn show(&self, ui: &Ui, field: impl FnOnce(f32)) -> RowDid {
        let change = if self.changed { Change::Everywhere } else { Change::None };
        let row = Property { id: self.id, tip: self.tip, change, off: self.off, ..Property::default() };
        let lock_id = format!("{}-lock", self.id);
        let does = if self.locked { "It stays as it is when something else is picked. Press to let it go" } else { "Keeps it as it is when something else is picked" };
        let lock = Tool::new(&lock_id, Icon::Lock, "Lock", does).on(self.locked);
        let mut did = RowDid::default();
        let mut field = Some(field);
        did.back = row.show(ui, |width, _| {
            let cells = [Len::REST, Len::Is(size::TOOL)];
            layout::across(ui, [width, size::field()], &cells, space::icon(), |n, cell| {
                if n > 0 {
                    did.lock = lock.show(ui);
                } else if let Some(field) = field.take() {
                    field(cell.width());
                }
            });
        }).reset;
        did
    }

    /// The row with words that say what there is.
    pub(crate) fn say(&self, ui: &Ui, words: &str) -> RowDid {
        self.show(ui, |width| {
            let shown = super::words::fit(ui, words, width - space::FIELD);
            let more = self.off.map_or_else(|| words.to_owned(), |why| format!("{words}\n{why}"));
            Shown::new(self.id, self.tip.note(&more), &shown, width).show(ui);
        })
    }
}
