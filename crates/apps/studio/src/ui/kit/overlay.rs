//! Text drawn over a picture: cut to fit, and recorded for the interface
//! gate ([`check_overlay`]). It names nothing of the program round it, so
//! the viewport of either build draws with it.
use std::cell::RefCell;

use dear_imgui_rs::Ui;

use crate::theme;

thread_local! {
    static OVERLAY: RefCell<Option<Vec<OverlayText>>> = const { RefCell::new(None) };
    /// The labels [`fit_text`] cut this frame, while recording.
    static CUTS: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// A dashed displacement guide with a glass callout halfway along it.
pub(crate) fn offset_connector(ui: &Ui, from: [f32; 2], to: [f32; 2], origin: [f32; 2], size: [f32; 2], words: &str) {
    use super::tokens as t;

    const DASH: f32 = 6.0;
    const GAP: f32 = 4.0;
    let delta = [to[0] - from[0], to[1] - from[1]];
    let length = delta[0].hypot(delta[1]);
    if !length.is_finite() || length < 1.0 {
        return;
    }
    let right = [0, 1].map(|i| origin[i] + size[i]);
    let dl = theme::paint();
    let _clip = dl.clip(origin, right);
    let along = |d: f32| [0, 1].map(|i| from[i] + delta[i] * (d / length).min(1.0));
    // Clip the span before stepping through its dashes, including when a
    // perspective projection takes one end well outside the picture.
    let mut visible = [0.0, length];
    for i in 0..2 {
        if delta[i] == 0.0 {
            if !(origin[i]..=right[i]).contains(&from[i]) {
                return;
            }
        } else {
            let a = (origin[i] - from[i]) / delta[i] * length;
            let b = (right[i] - from[i]) / delta[i] * length;
            visible[0] = visible[0].max(a.min(b));
            visible[1] = visible[1].min(a.max(b));
        }
    }
    if visible[0] >= visible[1] {
        return;
    }
    let pitch = DASH + GAP;
    let mut at = (visible[0] / pitch).floor() * pitch;
    // Bound the loop in screen points, including very distant projections.
    let dashes = (((visible[1] - at) / pitch).ceil() as usize).min(1000);
    for _ in 0..dashes {
        dl.add_line(along(at), along(at + DASH), theme::ink(t::POSE_JOINT)).thickness(1.5).build();
        at += pitch;
    }
    glass_callout(ui, along(length * 0.5), origin, right, words);
}

/// A glass caption centred on a point inside the picture.
pub(super) fn glass_callout(ui: &Ui, at: [f32; 2], origin: [f32; 2], right: [f32; 2], words: &str) {
    use super::{bar, tokens as t, touch};

    let [w, h] = ui.calc_text_size(words);
    let pad = t::space::WORD;
    let height = t::size::TOOL;
    let width = w.ceil() + 2.0 * pad;
    let [x, y] = [(at[0] - width * 0.5).round(), (at[1] - height * 0.5).round()];
    if x < origin[0] || y < origin[1] || x + width > right[0] || y + height > right[1] { return; }
    if overlay_texts().iter().any(|note| {
        let [l, t, r, b] = note.rect;
        x < r && x + width > l && y < b && y + height > t
    }) { return; }
    let dl = theme::paint();
    let _clip = dl.clip(origin, right);
    bar::glass_face(&dl, [x, y], [x + width, y + height]);
    touch::text(ui, &dl, x + pad, y, height, width - 2.0 * pad + 1.0, t::TEXT, words);
    record_overlay(words, [x + pad, touch::mid(y, height, h)], [w, h]);
}

/// Starts recording this frame's text.
pub(super) fn begin() {
    OVERLAY.with(|d| *d.borrow_mut() = Some(Vec::new()));
    CUTS.with(|d| *d.borrow_mut() = Some(Vec::new()));
}

/// Whether `shown` is a label [`fit_text`] cut this frame.
pub(super) fn was_cut(shown: &str) -> bool {
    CUTS.with(|c| c.borrow().as_ref().is_some_and(|c| c.iter().any(|t| t == shown)))
}

/// A line of text drawn over the World's picture, with the rectangle it
/// takes (x0, y0, x1, y1).
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayText {
    pub text: String,
    pub rect: [f32; 4],
}

/// Record a thing drawn over the World's picture that text must keep off (a
/// face handle) for the gate ([`check_overlay`]): it takes part in the
/// overlap check, not the off-picture or glyph checks.
pub fn record_overlay_block(what: &str, at: [f32; 2], size: [f32; 2]) {
    OVERLAY.with(|d| {
        if let Some(v) = d.borrow_mut().as_mut() {
            v.push(OverlayText { text: format!("{BLOCK}{what}"), rect: [at[0], at[1], at[0] + size[0], at[1] + size[1]] });
        }
    });
}

/// Marks an [`OverlayText`] that is a drawn thing, not text.
pub(crate) const BLOCK: &str = "\u{1}";

/// Record a line of World overlay text for the gate ([`check_overlay`]).
pub fn record_overlay(text: &str, at: [f32; 2], size: [f32; 2]) {
    OVERLAY.with(|d| {
        if let Some(v) = d.borrow_mut().as_mut() {
            v.push(OverlayText { text: text.to_owned(), rect: [at[0], at[1], at[0] + size[0], at[1] + size[1]] });
        }
    });
}

/// The World overlay text drawn since [`begin`].
pub fn overlay_texts() -> Vec<OverlayText> {
    OVERLAY.with(|d| d.borrow().clone().unwrap_or_default())
}

/// Overlay text that overlaps other overlay text, or runs past the World's
/// picture (`bounds`: x0, y0, x1, y1), one finding each.
#[cfg_attr(not(test), allow(dead_code))]
pub fn check_overlay(texts: &[OverlayText], bounds: Option<[f32; 4]>) -> Vec<String> {
    let mut out = Vec::new();
    for (i, a) in texts.iter().enumerate() {
        let a_block = a.text.starts_with(BLOCK);
        #[cfg(feature = "native")]
        if !a_block {
            let missing = crate::theme::missing_glyphs(&a.text);
            if !missing.is_empty() {
                out.push(format!("World text {:?} has glyphs the font lacks: {missing:?}", a.text));
            }
        }
        for b in &texts[i + 1..] {
            if a_block && b.text.starts_with(BLOCK) {
                continue;
            }
            let (x, y) = (a.rect[0].max(b.rect[0]) < a.rect[2].min(b.rect[2]), a.rect[1].max(b.rect[1]) < a.rect[3].min(b.rect[3]));
            if x && y {
                out.push(format!("World text {:?} overlaps {:?}", a.text.trim_start_matches(BLOCK), b.text.trim_start_matches(BLOCK)));
            }
        }
        if let Some(w) = bounds
            && !a_block
            && (a.rect[0] < w[0] - 0.5 || a.rect[2] > w[2] + 0.5 || a.rect[1] < w[1] - 0.5 || a.rect[3] > w[3] + 0.5)
        {
            out.push(format!("World text {:?} runs off the picture", a.text));
        }
    }
    out
}

/// `text` cut to fit `max` points, ending in [`theme::ELLIPSIS`] (…) when it had to be
/// cut; whole when it already fits. Show the whole text as the tooltip of
/// what draws it.
pub fn fit_text(ui: &Ui, text: &str, max: f32) -> String {
    let out = crate::ui::kit::words::fit(ui, text, max);
    if out != text {
        CUTS.with(|c| {
            if let Some(v) = c.borrow_mut().as_mut() {
                v.push(out.clone());
            }
        });
    }
    out
}

thread_local! {
    /// The last [`empty_card`](super::empty_card) drawn, by frame: what marks drawn under it
    /// keep their labels clear of ([`card_keep_out`]).
    static CARD: std::cell::Cell<Option<(usize, [f32; 4])>> = const { std::cell::Cell::new(None) };
}

/// Where an [`empty_card`](super::empty_card) stood this frame or the last (`[x0, y0, x1,
/// y1]`): labels drawn under it are left out there, not half hidden.
pub(crate) fn card_keep_out(ui: &Ui) -> Option<[f32; 4]> {
    CARD.with(|c| c.get()).filter(|(f, _)| ui.frame_count().saturating_sub(*f) <= 1).map(|(_, r)| r)
}

/// A card stands there this frame.
pub(super) fn keep_out(ui: &Ui, rect: [f32; 4]) {
    CARD.with(|c| c.set(Some((ui.frame_count(), rect))));
}

/// A clipped projected region. Hatching follows the actual convex outline
/// and is bounded by the stage even when a vertex is near the eye.
pub(crate) fn region(ui: &Ui, at: &super::touch::Touch, hull: &[[f32; 2]],
    ink: [f32; 4], selected: bool, waiting: bool, name: Option<(&str, [f32; 2])>) {
    if hull.len() < 3 { return; }
    let dl = theme::paint();
    let _clip = dl.clip(at.min, at.max);
    let edges = || hull.iter().zip(hull.iter().cycle().skip(1));
    for (&a, &b) in edges() {
        dl.add_line(a, b, theme::ink(ink)).thickness(if selected { 2.5 } else { 1.0 }).build();
    }
    if waiting {
        let mut d = at.min[0] + at.min[1];
        while d < at.max[0] + at.max[1] {
            let mut first = None;
            for (&a, &b) in edges() {
                let (l,r) = (a[0]+a[1], b[0]+b[1]);
                if (l < d) == (r < d) { continue; }
                let x = a[0] + (b[0]-a[0]) * ((d-l)/(r-l));
                if let Some(p) = first {
                    super::touch::line(&dl, p, [x,d-x], [ink[0],ink[1],ink[2],0.24]);
                    break;
                }
                first = Some([x,d-x]);
            }
            d += 14.0;
        }
    }
    if let Some((words,[x,y])) = name {
        let width = ui.calc_text_size(words)[0] + 10.0;
        let h = ui.text_line_height() + 6.0;
        let x = x - width * 0.5;
        if x >= at.min[0] && y >= at.min[1] && x+width < at.max[0] && y+h < at.max[1] {
            super::touch::fill(&dl, [x,y], [x+width,y+h], super::tokens::PANE);
            super::touch::text(ui, &dl, x+5.0, y, h, width-10.0, ink, words);
        }
    }
}
