//! What the panes of Water and Sky share: pictures made on the spot, colours
//! in linear light, and rows of cards.

use std::collections::HashMap;
use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};

use super::land;
use crate::app::map_pack::Picture;
use crate::ui::kit::button::Tool;
use crate::ui::kit::card::{Card, SMALL, picture::preview};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Len, Pad};
use crate::ui::kit::{form, tile};
use crate::ui::kit::colour::{ColourField, Kept, value::display};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;

/// A made picture's size: a small card's, at one and a half times.
const SIZE: [u32; 2] = [132, 78];

/// A colour in linear light, as a person picks one, that can be `most` times
/// as strong as white. Whether it changed.
pub(in crate::ui::screens) fn colour(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut [f32; 3], most: f32) -> bool {
    let mut moved = false;
    land::property(ui, id, tip, None, |w| moved = colour_in(ui, id, tip, value, w, most, None));
    moved
}

/// The field of [`colour`], `width` wide.
pub(in crate::ui::screens) fn colour_in(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut [f32; 3], width: f32, most: f32, off: Option<&str>) -> bool {
    ColourField::new(id, tip, width, Kept::Light).strong(most).off(off).show(ui, value).changed
}

/// `cards` in rows of up to three, leaving room for their names. The one
/// that was pressed.
pub(in crate::ui::screens) fn cards(ui: &Ui, cards: &[Card<'_>]) -> Option<usize> {
    cards_over(ui, cards)[0]
}

/// The same: the one that was pressed, and the one under the pointer.
pub(super) fn cards_over(ui: &Ui, cards: &[Card<'_>]) -> [Option<usize>; 2] {
    card_grid(ui, cards, SMALL, space::ICON, |card, wide| card.small(ui, wide, ""))
}

pub(super) fn picture_cards(ui: &Ui, cards: &[Card<'_>], [width, height]: [f32; 2]) -> [Option<usize>; 2] {
    card_grid(ui, cards, [width, Card::swatch_height(height)], space::WORD, |card, wide| card.swatch(ui, [wide, height]))
}

fn card_grid(
    ui: &Ui, cards: &[Card<'_>], tile: [f32; 2], gap: f32, draw: impl Fn(&Card<'_>, f32) -> crate::ui::kit::touch::Touch,
) -> [Option<usize>; 2] {
    let [mut hit, mut over] = [None; 2];
    layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |body| {
        body.put(|width| layout::tiles(ui, width, tile, gap, cards.len(), |n, slot| {
            let on = draw(&cards[n], slot.width());
            if on.clicked { hit = Some(n); }
            if on.hovered { over = Some(n); }
        }));
    }));
    [hit, over]
}

/// The preset list and the extra inspector settings share the heading.
pub(super) fn preset_band(
    ui: &Ui, id: &str, name: &str, note: &str, open: &mut bool,
    more: (Option<Tool<'_>>, &mut bool), settings: (Tool<'_>, &mut bool),
) {
    let count = if more.0.is_some() { 2 } else { 1 };
    let width = size::TOOL * count as f32;
    let mut expand = false;
    form::band_with(ui, id, name, note, open, width, || {
        layout::across(ui, [width, size::TOOL], &[Len::REST; 2][..count], 0.0, |n, _| {
            if n == 0 && let Some(tool) = more.0 {
                expand = tool.switch(*more.1).show(ui);
            } else if settings.0.switch(*settings.1).show(ui) {
                *settings.1 = !*settings.1;
            }
        });
    });
    if expand {
        *more.1 = !*open || !*more.1;
        *open = true;
    }
}

/// One caption under each preset. Keep the whole picture's aspect ratio.
pub(super) fn presets(
    ui: &Ui, tiles: &[tile::Thumb], selected: Option<usize>, [wide, height]: [f32; 2], icon: Icon,
    picture: impl Fn(usize) -> Option<TextureId>,
) -> Option<usize> {
    layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |body| {
        body.put(|width| {
            let size = [wide.min(width), height];
            tile::thumbnail_grid(ui, tiles, selected, size, |dl, i, a, b| {
                preview(ui, dl, a, b, picture(i).map(|id| (id, SIZE)), icon);
            })
        })
    }))
}

/// The picture of `light`, which answers the linear light at a place, 0 to 1
/// from the left and from the top.
pub(in crate::ui::screens) fn paint(light: impl Fn(f32, f32) -> [f32; 3]) -> Picture {
    let [w, h] = SIZE;
    let place = |n: u32, of: u32| (n as f32 + 0.5) / of as f32;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            rgba.extend(light(place(x, w), place(y, h)).map(|v| (display(v) * 255.0).round() as u8));
            rgba.push(255);
        }
    }
    Picture { width: w, height: h, rgba }
}

/// Pictures by name, each of a `T` and made again when that changes.
pub(in crate::ui::screens) struct Made<T> {
    /// Before each name, where the window keeps its pictures.
    prefix: &'static str,
    all: HashMap<String, (T, Arc<Picture>)>,
}

impl<T: Clone + PartialEq> Made<T> {
    pub(in crate::ui::screens) fn new(prefix: &'static str) -> Self {
        Self { prefix, all: HashMap::new() }
    }

    /// Whether `name`'s picture is the one of `of`.
    pub(in crate::ui::screens) fn has(&self, name: &str, of: &T) -> bool {
        self.all.get(name).is_some_and(|(was, _)| was == of)
    }

    pub(in crate::ui::screens) fn show(&mut self, cx: &mut Cx<'_, '_>, name: &str, of: &T, draw: impl FnOnce(&T) -> Picture) -> Option<TextureId> {
        // The mark after it: no name begins with another's key.
        let key = format!("{}{name}#", self.prefix);
        if !self.has(name, of) {
            cx.studio.map_list.forget(cx.gpu, &key);
            self.all.insert(name.to_owned(), (of.clone(), Arc::new(draw(of))));
        }
        let (_, picture) = self.all.get(name)?;
        cx.studio.map_list.picture(cx.gpu, &key, picture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_made_picture_is_whole_and_opaque() {
        let picture = paint(|x, _| [x, 0.0, 2.0]);
        assert_eq!(picture.rgba.len(), (picture.width * picture.height * 4) as usize);
        assert!(picture.rgba.chunks(4).all(|p| p[2] == 255 && p[3] == 255));
        assert!(picture.rgba[0] < picture.rgba[(picture.width as usize - 1) * 4], "from the left to the right");
    }
}
