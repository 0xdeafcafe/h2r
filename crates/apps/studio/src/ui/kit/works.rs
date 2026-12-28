//! The keys that work where the keyboard is and that no part in view
//! shows: the card beside the labels of [`super::keys`] while Option is
//! held (docs/apps/studio/component-kit.md, "Hold ⌥ for shortcuts"). It
//! stands at the foot of the window, in as many columns as fit. A label it
//! would cover is not drawn, and its key is in the card instead.

use dear_imgui_rs::Ui;

use super::tokens::{self as t, size, space};
use crate::theme;

/// The keys of one place: the pane with the keyboard, or everywhere.
pub(crate) struct Works {
    pub place: &'static str,
    /// The keys as this platform writes them, and what they do.
    pub rows: Vec<(String, String)>,
}

/// One column's width, with the space after it.
const COLUMN: f32 = 300.0;
const KEYS_W: f32 = 64.0;
/// The lines a column takes before a second one starts.
const SHORT: usize = 8;
/// The last line of a card too tall for its window.
const REST: &str = "The rest are in Help, Keyboard shortcuts";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Line<'a> {
    Head(&'a str),
    Key(&'a str, &'a str),
    Rest,
}

/// A part with a label: its keys and its two corners.
pub(super) type Labelled<'a> = (&'a str, [[f32; 2]; 2]);

/// The card, laid out: its corners, its columns, and which labels it covers.
pub(super) struct Card<'a> {
    pub min: [f32; 2],
    pub max: [f32; 2],
    columns: Vec<Vec<Line<'a>>>,
    pub covered: Vec<bool>,
}

/// The lines of `places` in columns of at most `tall`, no place's name last
/// in one.
fn columns<'a>(lines: &[Line<'a>], tall: usize) -> Vec<Vec<Line<'a>>> {
    let mut out: Vec<Vec<Line<'a>>> = vec![Vec::new()];
    for line in lines {
        let last = out.len() - 1;
        let name_last = matches!(line, Line::Head(_)) && out[last].len() + 1 == tall;
        if out[last].len() == tall || (name_last && tall > 1) {
            out.push(Vec::new());
        }
        let last = out.len() - 1;
        out[last].push(*line);
    }
    out
}

/// Lay the card out in a window `w` by `h` with `labels` on its parts.
/// `None` when every key has a label.
pub(super) fn lay<'a>(places: &'a [Works], labels: &[Labelled<'_>], [w, h]: [f32; 2]) -> Option<Card<'a>> {
    let across = (((w - 4.0 * space::EDGE) / COLUMN) as usize).max(1);
    let most = (((h - 2.0 * size::STATUS - 2.0 * space::EDGE) / size::ROW) as usize).max(1);
    let mut covered = vec![false; labels.len()];
    loop {
        let shown = |keys: &str| labels.iter().zip(&covered).any(|((k, _), covered)| *k == keys && !covered);
        let mut lines = Vec::new();
        for p in places {
            let rows: Vec<_> = p.rows.iter().filter(|(keys, _)| !shown(keys)).map(|(keys, does)| Line::Key(keys, does)).collect();
            if !rows.is_empty() {
                lines.push(Line::Head(p.place));
                lines.extend(rows);
            }
        }
        if lines.is_empty() {
            return None;
        }
        let mut tall = lines.len().div_ceil(across).max(SHORT).min(most);
        let mut cols = columns(&lines, tall);
        while cols.len() > across && tall < most {
            tall += 1;
            cols = columns(&lines, tall);
        }
        if cols.len() > across {
            cols.truncate(across);
            if let Some(last) = cols.last_mut().and_then(|c| c.last_mut()) {
                *last = Line::Rest;
            }
        }
        let size = [cols.len() as f32 * COLUMN + space::EDGE, tall as f32 * size::ROW + 2.0 * space::EDGE];
        let max = [((w + size[0]) * 0.5).round(), h - size::STATUS - space::EDGE];
        let min = [max[0] - size[0], max[1] - size[1]];
        // The card only grows as labels go under it, so this ends.
        let under: Vec<bool> = labels
            .iter()
            .zip(&covered)
            .map(|((_, [a, b]), was)| *was || (a[0] < max[0] && b[0] > min[0] && a[1] < max[1] && b[1] > min[1]))
            .collect();
        if under == covered {
            return Some(Card { min, max, columns: cols, covered });
        }
        covered = under;
    }
}

impl Card<'_> {
    /// Over every window.
    pub(super) fn draw(&self, ui: &Ui) {
        let dl = ui.get_foreground_draw_list();
        let ([x, y], b) = (self.min, self.max);
        dl.add_rect([x + 1.0, y + 1.0], [b[0] + 2.0, b[1] + 2.0], crate::theme::ink(t::LABEL_SHADE)).filled(true).build();
        dl.add_rect([x, y], b, crate::theme::ink(t::POPUP)).filled(true).build();
        dl.add_rect([x + 0.5, y + 0.5], [b[0] - 0.5, b[1] - 0.5], crate::theme::ink(t::BUTTON_LINE)).build();
        for (c, column) in self.columns.iter().enumerate() {
            let x = x + space::EDGE + c as f32 * COLUMN;
            for (n, line) in column.iter().enumerate() {
                let top = crate::ui::kit::words::text_top(ui, y + space::EDGE + n as f32 * size::ROW, size::ROW);
                let room = COLUMN - space::EDGE;
                match line {
                    Line::Head(place) => {
                        let _bold = crate::ui::kit::words::push_bold(ui);
                        dl.add_text([x, top], crate::theme::ink(t::TEXT), crate::ui::kit::words::fit(ui, place, room));
                    }
                    Line::Key(keys, does) => {
                        let w = KEYS_W.max(ui.calc_text_size(keys)[0] + space::WORD);
                        dl.add_text([x, top], crate::theme::ink(t::TEXT), keys);
                        dl.add_text([x + w, top], crate::theme::ink(t::LABEL), crate::ui::kit::words::fit(ui, does, room - w));
                    }
                    Line::Rest => {
                        dl.add_text([x, top], crate::theme::ink(t::DIM), crate::ui::kit::words::fit(ui, REST, room));
                    }
                }
            }
        }
    }

    /// The keys the card shows.
    #[cfg(test)]
    pub(super) fn keys(&self) -> impl Iterator<Item = &str> {
        self.columns.iter().flatten().filter_map(|l| if let Line::Key(keys, _) = l { Some(*keys) } else { None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(place: &'static str, n: usize) -> Works {
        Works { place, rows: (0..n).map(|i| (format!("{place}{i}"), "Does it".into())).collect() }
    }

    #[test]
    fn a_key_with_a_label_in_view_is_not_in_the_card() {
        let places = [place("a", 3), place("b", 1)];
        let top = [[10.0, 0.0], [30.0, 20.0]];
        let card = lay(&places, &[("a1", top), ("b0", top)], [1440.0, 900.0]).unwrap();
        assert_eq!(card.keys().collect::<Vec<_>>(), ["a0", "a2"]);
        assert!(!card.columns.iter().flatten().any(|l| *l == Line::Head("b")), "a place with nothing left has no name");
        assert!(lay(&places[1..], &[("b0", top)], [1440.0, 900.0]).is_none());
    }

    #[test]
    fn a_label_under_the_card_is_in_it() {
        let places = [place("a", 30)];
        let foot = [[700.0, 850.0], [720.0, 868.0]];
        let card = lay(&places, &[("a3", foot)], [1440.0, 900.0]).unwrap();
        assert_eq!(card.covered, [true]);
        assert_eq!(card.keys().count(), 30);
    }

    #[test]
    fn the_card_stays_in_its_window() {
        for screen in [[1440.0, 900.0], [900.0, 600.0], [320.0, 200.0]] {
            let places = [place("a", 60), place("b", 45)];
            let card = lay(&places, &[], screen).unwrap();
            assert!(card.min[1] >= 0.0 && card.max[1] <= screen[1] - size::STATUS, "{screen:?}");
            assert!(card.columns.iter().all(|c| !matches!(c.last(), Some(Line::Head(_)))), "{screen:?}: a name is alone at a column's foot");
        }
        let places = [place("a", 60), place("b", 45)];
        assert_eq!(lay(&places, &[], [1440.0, 900.0]).unwrap().keys().count(), 105, "every key, in a window of the usual size");
        let small = lay(&places, &[], [320.0, 200.0]).unwrap();
        assert_eq!(small.columns.last().and_then(|c| c.last()), Some(&Line::Rest), "a small one says where the rest are");
    }
}
