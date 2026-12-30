//! The keys that work right now, floating along the foot of a picture: what
//! is going on, then each key in its cap with what it does, in groups.
//! It takes no input.

use std::cell::Cell;

use dear_imgui_rs::Ui;

use crate::theme::{self, Paint};

use super::{tokens as t, words};

const HEIGHT: f32 = 34.0;
const UP: f32 = 10.0;
const PAD: f32 = 12.0;
const BETWEEN: f32 = 14.0;
const WORD: f32 = 6.0;
/// How tall a [`cap`] is.
pub(crate) const CAP: f32 = 20.0;
const CAP_PAD: f32 = 5.0;

/// One key of the strip.
pub(crate) struct StripKey<'a> {
    pub cap: &'a str,
    pub word: &'a str,
    /// Held down, or in force.
    pub lit: bool,
    /// The colour the cap wears: an axis's.
    pub colour: Option<[f32; 4]>,
}

/// A cap with `letter` in it, its corner at `at`, as the strip and the
/// handles of a gizmo show a key. How wide it is.
pub(crate) fn cap(ui: &Ui, dl: &Paint, at: [f32; 2], letter: &str, colour: Option<[f32; 4]>, lit: bool) -> f32 {
    let w = cap_width(ui, letter);
    let end = [at[0] + w, at[1] + CAP];
    let line = colour.unwrap_or(if lit { theme::ACCENT } else { t::BUTTON_LINE });
    let fill = if lit { line } else { t::POPUP };
    dl.add_rect(at, end, theme::ink(fill)).filled(true).rounding(3.0).build();
    dl.add_rect(at, end, theme::ink(line)).rounding(3.0).build();
    let ink = if lit { t::POPUP } else { colour.unwrap_or(theme::TEXT) };
    let wide = ui.calc_text_size(letter)[0];
    dl.add_text([at[0] + (w - wide) * 0.5, words::text_top(ui, at[1], CAP)], theme::ink(ink), letter);
    w
}

/// How wide [`cap`] draws `letter`.
pub(crate) fn cap_width(ui: &Ui, letter: &str) -> f32 {
    (ui.calc_text_size(letter)[0] + 2.0 * CAP_PAD).max(CAP)
}

thread_local! {
    /// The frame the last strip was drawn in, and where its top is.
    static LAST: Cell<(i32, f32)> = const { Cell::new((i32::MIN, 0.0)) };
}

/// The top of the strip along the picture's foot, when there is one: what
/// else stands there goes over it.
pub(crate) fn top(ui: &Ui) -> Option<f32> {
    let (frame, top) = LAST.get();
    (ui.frame_count() - 1..=ui.frame_count()).contains(&frame).then_some(top)
}

/// The strip, centred along the foot of the picture at `origin`, `size`.
pub(crate) fn draw(ui: &Ui, origin: [f32; 2], size: [f32; 2], title: Option<&str>, groups: &[Vec<StripKey<'_>>]) {
    let title_w = title.map_or(0.0, |s| {
        let _bold = words::push_bold(ui);
        ui.calc_text_size(s)[0]
    });
    let key_w = |k: &StripKey<'_>| cap_width(ui, k.cap) + WORD + ui.calc_text_size(k.word)[0];
    let keys: f32 = groups.iter().flatten().map(|k| key_w(k) + BETWEEN).sum();
    let rules = groups.len().saturating_sub(1) as f32 * (1.0 + BETWEEN);
    let lead = if title.is_some() { title_w + BETWEEN } else { 0.0 };
    let width = 2.0 * PAD + lead + keys + rules - BETWEEN;
    let a = [(origin[0] + (size[0] - width) * 0.5).round(), origin[1] + size[1] - UP - HEIGHT];
    let b = [a[0] + width, a[1] + HEIGHT];
    LAST.set((ui.frame_count(), a[1]));
    let dl = theme::paint();
    let _clip = dl.clip(origin, [origin[0] + size[0], origin[1] + size[1]]);
    dl.add_rect(a, b, theme::ink(t::POPUP)).filled(true).build();
    dl.add_rect(a, b, theme::ink(t::BUTTON_LINE)).build();
    let top = words::text_top(ui, a[1], HEIGHT);
    let mut x = a[0] + PAD;
    if let Some(s) = title {
        let _bold = words::push_bold(ui);
        dl.add_text([x, top], theme::ink(theme::TEXT), s);
        x += title_w + BETWEEN;
    }
    for (i, group) in groups.iter().enumerate() {
        if i != 0 {
            dl.add_line([x, a[1] + 9.0], [x, b[1] - 9.0], theme::ink(t::BUTTON_LINE)).build();
            x += 1.0 + BETWEEN;
        }
        for k in group {
            let w = cap(ui, &dl, [x, a[1] + (HEIGHT - CAP) * 0.5], k.cap, k.colour, k.lit);
            let ink = if k.lit { theme::TEXT } else { t::LABEL };
            dl.add_text([x + w + WORD, top], theme::ink(ink), k.word);
            x += key_w(k) + BETWEEN;
        }
    }
}
