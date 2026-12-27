//! A few swatches out of many colours: near ones are one, the most used are
//! kept, and they lie by hue with the greys last.

use std::collections::HashMap;

use crate::ui::kit::colour::Colour;
use crate::ui::kit::colour::swatches::Swatch;
use crate::ui::kit::colour::value::to_hsv;

/// How far apart two colours look at least, for both to be in a set.
const APART: f32 = 0.11;
/// One darker than this is nobody's colour.
const DARK: f32 = 0.06;
/// Less colour than this is a grey.
const GREY: f32 = 0.12;

/// Colours counted, each with the first name it was met by.
#[derive(Default)]
pub(super) struct Tally(HashMap<[u8; 3], (u32, usize, Swatch)>);

/// How different two colours look, 0 to about 1: the eye takes green for
/// the brightest and blue for the darkest.
fn apart(a: Colour, b: Colour) -> f32 {
    let d = [0, 1, 2].map(|i| a.shown[i] - b.shown[i]);
    (0.3 * d[0] * d[0] + 0.59 * d[1] * d[1] + 0.11 * d[2] * d[2]).sqrt()
}

/// Where a colour lies in a set: greys last, light to dark; else by hue.
fn place(c: Colour) -> (bool, u32, u32) {
    let [h, s, v] = to_hsv(c.shown);
    let grey = s * v < GREY;
    let dark = ((1.0 - v) * 1000.0) as u32;
    if grey { (true, dark, 0) } else { (false, (h * 24.0) as u32, dark) }
}

impl Tally {
    pub fn add(&mut self, colour: Colour, name: &str) {
        let most = colour.shown.into_iter().fold(0.0, f32::max);
        if most < DARK || colour.alpha == 0.0 {
            return;
        }
        let met = self.0.len();
        // As strong as white: how strong a light is, is its own affair.
        let plain = Colour::plain(colour.shown);
        self.0.entry(plain.bytes()).or_insert_with(|| (0, met, Swatch { colour: plain, name: name.to_owned() })).0 += 1;
    }

    /// The `most` that are used most, no two alike.
    pub fn best(self, most: usize) -> Vec<Swatch> {
        let mut all: Vec<(u32, usize, Swatch)> = self.0.into_values().collect();
        all.sort_by_key(|(count, met, _)| (std::cmp::Reverse(*count), *met));
        let mut out: Vec<Swatch> = Vec::new();
        for (_, _, s) in all {
            if out.len() < most && out.iter().all(|o| apart(o.colour, s.colour) >= APART) {
                out.push(s);
            }
        }
        out.sort_by_key(|s| place(s.colour));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_colours_are_one_and_the_most_used_is_kept() {
        let mut t = Tally::default();
        for _ in 0..3 {
            t.add(Colour::plain([1.0, 0.5, 0.0]), "flash");
        }
        t.add(Colour::plain([1.0, 0.52, 0.02]), "nearly");
        t.add(Colour::plain([0.0, 0.2, 1.0]), "plasma");
        t.add(Colour::plain([0.01, 0.0, 0.02]), "black");
        let names: Vec<String> = t.best(8).into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["flash", "plasma"]);
    }

    #[test]
    fn greys_lie_after_the_colours() {
        let mut t = Tally::default();
        for c in [[0.9; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.4; 3]] {
            t.add(Colour::plain(c), "");
        }
        let got: Vec<[f32; 3]> = t.best(8).into_iter().map(|s| s.colour.shown).collect();
        assert_eq!(got, [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.9; 3], [0.4; 3]]);
    }

    #[test]
    fn no_more_than_asked_for() {
        let mut t = Tally::default();
        for n in 0..10 {
            t.add(Colour::plain([n as f32 / 10.0, 0.0, 1.0 - n as f32 / 10.0]), "");
        }
        assert_eq!(t.best(3).len(), 3);
    }
}
