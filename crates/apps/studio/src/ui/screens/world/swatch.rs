//! What the panes of Water and Sky share: pictures made on the spot, colours
//! in linear light, and rows of cards.

use std::collections::HashMap;
use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};

use super::land;
use crate::app::map_pack::Picture;
use crate::ui::kit::card::{Card, SMALL};
use crate::ui::kit::colour::{ColourField, Kept, value::display};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::end_at;
use crate::ui::shell::Cx;

const ACROSS: usize = 3;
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
    let [x, y] = ui.cursor_screen_pos();
    let gap = space::ICON;
    let room = ui.content_region_avail()[0] - 2.0 * space::EDGE;
    let widest = cards.iter().map(|card| ui.calc_text_size(card.tip.name)[0].ceil()).fold(1.0, f32::max);
    let across = (((room + gap) / (widest + 3.0 * gap)).floor() as usize).clamp(1, ACROSS);
    let w = ((room - (across - 1) as f32 * gap) / across as f32).floor().max(1.0);
    let [mut hit, mut over] = [None; 2];
    for (n, card) in cards.iter().enumerate() {
        ui.set_cursor_screen_pos([x + space::EDGE + (n % across) as f32 * (w + gap), y + gap + (n / across) as f32 * (SMALL[1] + gap)]);
        let on = card.small(ui, w, "");
        if on.clicked {
            hit = Some(n);
        }
        if on.hovered {
            over = Some(n);
        }
    }
    end_at(ui, [x, y + 2.0 * gap + cards.len().div_ceil(across) as f32 * (SMALL[1] + gap)]);
    [hit, over]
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
