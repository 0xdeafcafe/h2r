//! A few to take one of, in a box too narrow for cards: each its name, how
//! it stands and one button at its right, with a line over and under it.

use dear_imgui_rs::Ui;

use super::button::Button;
use super::feedback;
use super::layout::{self, Area, Len, Stick};
use super::prose;
use super::tokens::{self as t, size, space};

/// The room over and under what is in a row.
const PAD: f32 = 6.0;

/// Something on its way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Comes {
    /// Nobody knows when.
    Sometime,
    /// This much of it is there, of 1.
    Part(f32),
}

pub(crate) struct Offer<'a> {
    pub name: &'a str,
    /// How it stands, in `ink`. It goes on to a second line where it has to.
    pub said: &'a str,
    pub ink: [f32; 4],
    pub comes: Option<Comes>,
    pub button: Option<Button<'a>>,
}

/// Draws `all` under each other. Which one's button was pressed.
pub(crate) fn offers(ui: &Ui, all: &[Offer<'_>], width: f32) -> Option<usize> {
    let mut pressed = None;
    layout::column_wide(ui, width, |column| {
        let rule = |room: Area| {
            room.paint(t::LINE);
        };
        column.band(1.0, rule);
        for (n, offer) in all.iter().enumerate() {
            if column.put(|w| one(ui, offer, w)) {
                pressed = Some(n);
            }
            column.band(1.0, rule);
        }
    });
    pressed
}

fn one(ui: &Ui, offer: &Offer<'_>, width: f32) -> bool {
    let name = format!("*{}*", offer.name);
    let press = offer.button.as_ref().map_or(0.0, |b| b.natural(ui));
    let gap = if press > 0.0 { space::WORD } else { 0.0 };
    let words = (width - press - gap).max(1.0);
    let mark = match offer.comes {
        Some(Comes::Sometime) => ui.text_line_height() + space::ICON,
        _ => 0.0,
    };
    let bar = match offer.comes {
        Some(Comes::Part(_)) => space::ICON + feedback::PROGRESS_HEIGHT,
        _ => 0.0,
    };
    let text = prose::tall(ui, &name, words) + prose::tall(ui, offer.said, words - mark) + bar;
    let row = [width, text.max(size::button()) + 2.0 * PAD];
    let mut pressed = false;
    layout::across(ui, row, &[Len::REST, Len::Is(press)], gap, |n, cell| match (n, &offer.button) {
        (0, _) => {
            cell.stick(Stick::Left, [cell.width(), text]).draw(ui, |_| {
                layout::column_wide(ui, words, |column| {
                    column.put(|w| prose::say(ui, t::TEXT, &name, w));
                    column.beside(&[Len::Is(mark), Len::REST], 0.0, |n, side| match n {
                        0 => side.put(|_| feedback::spinner(ui)),
                        _ => side.put(|w| prose::say(ui, offer.ink, offer.said, w)),
                    });
                    if let Some(Comes::Part(done)) = offer.comes {
                        column.space(space::ICON);
                        column.put(|w| feedback::progress(ui, w, Some(done)));
                    }
                });
            });
        }
        (_, Some(button)) => {
            cell.stick(Stick::Right, [press, size::button()]).draw(ui, |_| pressed = button.show(ui));
        }
        _ => {}
    });
    pressed
}
