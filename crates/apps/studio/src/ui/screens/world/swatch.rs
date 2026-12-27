//! What the panes of Water and Sky share: pictures made on the spot, colours
//! in linear light, and cards three across.

use std::collections::HashMap;
use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};

use super::land;
use crate::app::map_pack::Picture;
use crate::ui::kit::card::{Card, SMALL};
use crate::ui::kit::field::{self, Change};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::end_at;
use crate::ui::shell::Cx;

const ACROSS: usize = 3;
/// A made picture's size: a small card's, at one and a half times.
const SIZE: [u32; 2] = [132, 78];

/// A share of linear light as a display shows it, 0 to 1.
pub(super) fn coded(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

fn linear(v: f32) -> f32 {
    if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// How much brighter than a display's white `colour` is; 1 for one that is
/// not.
fn over_white(colour: [f32; 3]) -> f32 {
    colour.into_iter().fold(1.0, f32::max)
}

/// A colour in linear light, as a person picks one. One brighter than white
/// keeps how bright it is. Whether it changed.
pub(super) fn colour(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut [f32; 3]) -> bool {
    let mut moved = false;
    land::property(ui, id, tip, None, |w| moved = colour_in(ui, id, tip, value, w, None));
    moved
}

/// The field of [`colour`], `width` wide.
pub(super) fn colour_in(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut [f32; 3], width: f32, off: Option<&str>) -> bool {
    let bright = over_white(*value);
    let mut shown = value.map(|v| coded(v / bright));
    let moved = field::colour(ui, id, tip, &mut shown, width, Change::None, off);
    if moved {
        *value = shown.map(|v| linear(v) * bright);
    }
    moved
}

/// `cards` in rows of three. The one that was pressed.
pub(super) fn cards(ui: &Ui, cards: &[Card<'_>]) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let gap = space::ICON;
    let w = ((ui.content_region_avail()[0] - 2.0 * space::EDGE - (ACROSS - 1) as f32 * gap) / ACROSS as f32).floor().max(1.0);
    let mut hit = None;
    for (n, card) in cards.iter().enumerate() {
        ui.set_cursor_screen_pos([x + space::EDGE + (n % ACROSS) as f32 * (w + gap), y + gap + (n / ACROSS) as f32 * (SMALL[1] + gap)]);
        if card.small(ui, w, "").clicked {
            hit = Some(n);
        }
    }
    end_at(ui, [x, y + 2.0 * gap + cards.len().div_ceil(ACROSS) as f32 * (SMALL[1] + gap)]);
    hit
}

/// The picture of `light`, which answers the linear light at a place, 0 to 1
/// from the left and from the top.
pub(super) fn paint(light: impl Fn(f32, f32) -> [f32; 3]) -> Picture {
    let [w, h] = SIZE;
    let place = |n: u32, of: u32| (n as f32 + 0.5) / of as f32;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            rgba.extend(light(place(x, w), place(y, h)).map(|v| (coded(v) * 255.0).round() as u8));
            rgba.push(255);
        }
    }
    Picture { width: w, height: h, rgba }
}

/// Pictures by name, each of a `T` and made again when that changes.
pub(super) struct Made<T> {
    /// Before each name, where the window keeps its pictures.
    prefix: &'static str,
    all: HashMap<String, (T, Arc<Picture>)>,
}

impl<T: Clone + PartialEq> Made<T> {
    pub(super) fn new(prefix: &'static str) -> Self {
        Self { prefix, all: HashMap::new() }
    }

    /// Whether `name`'s picture is the one of `of`.
    pub(super) fn has(&self, name: &str, of: &T) -> bool {
        self.all.get(name).is_some_and(|(was, _)| was == of)
    }

    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>, name: &str, of: &T, draw: impl FnOnce(&T) -> Picture) -> Option<TextureId> {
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
    fn a_colour_is_the_same_after_a_person_saw_it() {
        for v in [0.0, 0.002, 0.012, 0.18, 1.0] {
            assert!((linear(coded(v)) - v).abs() < 1e-5, "{v}");
        }
        assert_eq!((over_white([0.2, 0.4, 0.1]), over_white([0.2, 3.0, 0.1])), (1.0, 3.0));
    }

    #[test]
    fn a_made_picture_is_whole_and_opaque() {
        let picture = paint(|x, _| [x, 0.0, 2.0]);
        assert_eq!(picture.rgba.len(), (picture.width * picture.height * 4) as usize);
        assert!(picture.rgba.chunks(4).all(|p| p[2] == 255 && p[3] == 255));
        assert!(picture.rgba[0] < picture.rgba[(picture.width as usize - 1) * 4], "from the left to the right");
    }
}
