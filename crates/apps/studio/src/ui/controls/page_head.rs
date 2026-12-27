//! The standard page head for the strip's work pages (docs/apps/studio/
//! design-standards.md, "Page head"): a band of fixed height, the glyph,
//! the title and the subtitle at its left, the page's controls and
//! commands at its right, and the rule under it. Every part is centred on
//! the band's one centre line; the title and the subtitle share a
//! baseline. The head holds only what does not change while the page is
//! open: live counts and facts go in the body's [`stat_line`], so nothing
//! in the head moves when a number changes.
//!
//! ```text
//! ┌ band: 56 pt                    ─────────────────────────────────────────┐
//! │ ◆ Title  subtitle                        [Filter|ing]  [Search]  [Act] │ ← centre line
//! └─────────────────────────────────────────────────────────────────────────┘
//! ─────────────────────────────────────────────────────────────────────────── rule
//!   12 converted · 2 failed                                       ← stat line
//! ```

use std::cell::RefCell;

use dear_imgui_rs::Ui;

use crate::ui::kit::tips;
use crate::ui::tags::grid;
use super::drawer::{Act, Segment, segments, segments_width};
use super::{Kind, record};
use crate::theme::{self, type_glyph::Glyph};

/// The gap between the parts of the band.
pub const GAP: f32 = theme::GAP;
/// The gap between the title and the subtitle.
const SUB_GAP: f32 = GAP;
/// The gap between the glyph and the title.
const GLYPH_GAP: f32 = theme::TIGHT;
/// The gap under the rule before the body.
const BODY_GAP: f32 = grid::GAP;

/// The same height as the side panels and drawer.
pub fn band_h() -> f32 {
    grid::HEAD_H
}

/// What one head drew, for the alignment check: the band's top and centre
/// line, each part's vertical centre, and the title's and subtitle's
/// baselines.
// Read by the alignment check (`tests`) alone.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Debug)]
pub struct Drawn {
    pub title: String,
    pub top: f32,
    pub centre: f32,
    pub parts: Vec<(String, f32)>,
    pub baselines: Vec<(String, f32)>,
}

thread_local! {
    /// The frame the record is of, and the heads drawn in it.
    static DRAWN: RefCell<(usize, Vec<Drawn>)> = const { RefCell::new((0, Vec::new())) };
}

/// The heads drawn in the last frame that drew any.
#[cfg(test)]
pub fn drawn() -> Vec<Drawn> {
    DRAWN.with(|d| d.borrow().1.clone())
}

fn keep(ui: &Ui, head: Drawn) {
    let frame = ui.frame_count() as usize;
    DRAWN.with(|d| {
        let mut d = d.borrow_mut();
        if d.0 != frame {
            *d = (frame, Vec::new());
        }
        d.1.push(head);
    });
}

/// The width [`Band::acts`] takes for `acts`.
pub fn acts_width(ui: &Ui, acts: &[Act<'_>]) -> f32 {
    if acts.is_empty() {
        return 0.0;
    }
    acts.iter().map(|a| a.width(ui)).sum::<f32>() + GAP * (acts.len() - 1) as f32
}

/// The width a [`Band::filter`] of `options` takes.
pub fn filter_width(ui: &Ui, options: &[Segment<'_>]) -> f32 {
    segments_width(ui, options)
}

/// A page head under construction: [`page_head`] drew the left part; the
/// right part is placed left to right from where `right_w` before the
/// right edge begins, each part centred on the line; [`Band::end`] draws
/// the rule and moves the cursor under it.
pub struct Band<'ui> {
    ui: &'ui Ui,
    left: f32,
    right: f32,
    body_padding: [f32; 2],
    top: f32,
    centre: f32,
    /// Where the next right-hand part goes, screen x.
    x: f32,
    drawn: Drawn,
}

/// Start a page's head at the cursor, across the room left: `glyph` and
/// `title` in the title face, `subtitle` dim on the title's baseline ("" for
/// none), cut to leave `right_w` for the controls and commands the caller
/// places next. Static words only: a count or a state that changes goes in
/// the body's [`stat_line`].
pub fn page_head<'ui>(ui: &'ui Ui, glyph: Glyph, title: &str, subtitle: &str, right_w: f32) -> Band<'ui> {
    page_head_with_body_padding(ui, glyph, title, subtitle, right_w, [0.0; 2])
}

/// In a flush host the panes below supply their own inset. Align the
/// head with their content and count their top padding towards the gap.
pub fn page_head_with_body_padding<'ui>(
    ui: &'ui Ui, glyph: Glyph, title: &str, subtitle: &str, right_w: f32, body_padding: [f32; 2],
) -> Band<'ui> {
    let left = ui.cursor_screen_pos()[0] + body_padding[0];
    let top = grid::head_top(ui);
    let avail = (ui.content_region_avail()[0] - 2.0 * body_padding[0]).max(1.0);
    let right = left + avail;
    let h = band_h();
    let centre = top + h * 0.5;
    ui.dummy([avail, h + top - ui.cursor_screen_pos()[1]]);
    let dl = theme::paint();
    let room = (avail - if right_w > 0.0 { right_w + GAP } else { 0.0 }).max(1.0);
    let mut drawn = Drawn { title: title.to_owned(), top, centre, parts: Vec::new(), baselines: Vec::new() };
    // The title face: the glyph and the title, their line box centred.
    let (baseline, mut x) = {
        let _title = theme::push_title(ui);
        let line = ui.text_line_height();
        let ascent = ui.current_baked_font().ascent();
        let y = (centre - line * 0.5).round();
        let glyph_w = ui.calc_text_size(glyph.0)[0];
        dl.add_text([left, y], glyph.1, glyph.0);
        drawn.parts.push(("glyph".into(), y + line * 0.5));
        let x = left + glyph_w + GLYPH_GAP;
        let shown = super::fit_text(ui, title, (room - glyph_w - GLYPH_GAP).max(1.0));
        dl.add_text([x, y], theme::TEXT, &shown);
        record(Kind::Readout, title);
        drawn.parts.push(("title".into(), y + line * 0.5));
        drawn.baselines.push(("title".into(), y + ascent));
        (y + ascent, x + ui.calc_text_size(&shown)[0])
    };
    if !subtitle.is_empty() {
        x += SUB_GAP;
        let ascent = ui.current_baked_font().ascent();
        let y = (baseline - ascent).round();
        let shown = super::fit_text(ui, subtitle, (left + room - x).max(1.0));
        if shown != super::ELLIPSIS {
            dl.add_text([x, y], theme::DIM, &shown);
            record(Kind::Readout, subtitle);
            drawn.baselines.push(("subtitle".into(), y + ascent));
        }
    }
    let x = (right - right_w).max(left).round();
    Band { ui, left, right, body_padding, top, centre, x, drawn }
}

impl Band<'_> {
    /// The top of a control-height part centred on the line, at the next x;
    /// the cursor goes there.
    fn slot(&mut self, w: f32) -> [f32; 2] {
        let at = [self.x, (self.centre - theme::control_h() * 0.5).round()];
        self.ui.set_cursor_screen_pos(at);
        self.x += w + GAP;
        at
    }

    fn note(&mut self, what: &str, top: f32, h: f32) {
        self.drawn.parts.push((what.to_owned(), top + h * 0.5));
    }

    /// The page's one filter: `options` as segments, each its static word
    /// (its count goes in the stat line). The index picked.
    pub fn filter(&mut self, id: &str, options: &[Segment<'_>], selected: usize) -> Option<usize> {
        if options.len() < 2 {
            return None;
        }
        let w = segments_width(self.ui, options);
        let [_, y] = self.slot(w);
        let picked = segments(self.ui, id, options, selected);
        self.note(id, y, theme::control_h());
        picked
    }

    /// A search field `width` wide.
    pub fn search(&mut self, id: &str, hint: &str, text: &mut String, width: f32) -> bool {
        let [_, y] = self.slot(width);
        let changed = theme::search(self.ui, id, hint, text, width);
        self.note(id, y, theme::control_h());
        changed
    }

    /// [`Band::search`] taking the keyboard when `focus` (Cmd+F asked, or a
    /// key of the page moved to it). Escape clears the text first, then
    /// releases the field when it is already empty.
    pub fn search_focus(&mut self, id: &str, hint: &str, text: &mut String, width: f32, focus: bool) -> bool {
        let [_, y] = self.slot(width);
        let flags = dear_imgui_rs::InputTextFlags::ESCAPE_CLEARS_ALL;
        let changed = theme::search_with_flags(self.ui, id, hint, text, width, focus, flags);
        self.note(id, y, theme::control_h());
        changed
    }

    /// The page's commands, in order; the index of the one pressed or
    /// switched.
    pub fn acts(&mut self, acts: &[Act<'_>]) -> Option<usize> {
        let ui = self.ui;
        let mut pressed = None;
        for (i, act) in acts.iter().enumerate() {
            let w = act.width(ui);
            let [nx, ny] = self.slot(w);
            let (hit, what) = match act {
                Act::Button { text, id, kind, off, tip } => {
                    let hit = super::command(ui, &format!("{text}###{id}"), *kind, *off);
                    if off.is_none() && !tip.is_empty() {
                        tips::says(ui, tip);
                    }
                    (hit, *id)
                }
                Act::Switch { text, id, on, tip } => {
                    let hit = super::switch(ui, text, id, *on);
                    if !tip.is_empty() {
                        tips::says(ui, tip);
                    }
                    (hit, *id)
                }
                Act::Note { text, ink, tip } => {
                    let h = theme::control_h();
                    ui.dummy([w, h]);
                    let line = ui.text_line_height();
                    theme::paint().add_text([nx, (ny + (h - line) * 0.5).round()], *ink, text);
                    record(Kind::Readout, text);
                    if !tip.is_empty() && ui.is_item_hovered() {
                        tips::says(ui, tip);
                    }
                    (false, *text)
                }
            };
            let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
            self.note(what, min[1], max[1] - min[1]);
            if hit {
                pressed = Some(i);
            }
        }
        pressed
    }

    /// Close the head: the rule across the page under the band, then the
    /// body's gap, the cursor at the body's left.
    pub fn end(self) {
        let ui = self.ui;
        let y = (self.top + band_h()).round() + 0.5;
        theme::paint().add_line([self.left, y], [self.right, y], theme::LINE_STRONG).build();
        let gap = BODY_GAP - self.body_padding[1] - ui.clone_style().item_spacing()[1];
        ui.set_cursor_screen_pos([self.left - self.body_padding[0], y + 0.5 + gap]);
        ui.dummy([0.0, 0.0]);
        keep(ui, self.drawn);
    }
}

/// The facts of a page that change while it is open (counts, states, the
/// last message), dot separated in their tones at the top of its body: a
/// line of its own, so the head never moves when they do. Nothing when
/// `parts` is empty.
pub fn stat_line(ui: &Ui, parts: &[(String, [f32; 4])]) {
    let parts: Vec<&(String, [f32; 4])> = parts.iter().filter(|(t, _)| !t.is_empty()).collect();
    if parts.is_empty() {
        return;
    }
    let sep = " \u{b7} ";
    let whole = parts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(sep);
    let room = ui.content_region_avail()[0].max(1.0);
    let h = ui.text_line_height();
    let [x, y] = ui.cursor_screen_pos();
    ui.dummy([room, h]);
    record(Kind::Readout, &whole);
    if ui.is_item_hovered() {
        tips::says(ui, &whole);
    }
    let dl = theme::paint();
    let sep_w = ui.calc_text_size(sep)[0];
    let mut at = x;
    for (i, (text, tone)) in parts.iter().enumerate() {
        if i > 0 {
            dl.add_text([at, y], theme::FAINT, sep);
            at += sep_w;
        }
        let left = (x + room - at).max(0.0);
        let shown = super::fit_text(ui, text, left);
        dl.add_text([at, y], *tone, &shown);
        at += ui.calc_text_size(&shown)[0];
        if at >= x + room {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::App;
    use crate::app::shell::{Body, LinkPage};
    use crate::headless::{Headless, ONE_CONTEXT};

    /// Each standard head centres its parts and aligns the title and
    /// subtitle baselines within 0.5 pt. Home has a masthead of its own,
    /// checked by frame_sidebar_shots::home_is_pinned_first_in_each_state,
    /// and a page drawn from the kit (`ui::screens`) has its tab for a head.
    #[test]
    fn page_heads_centre_every_part_on_one_line() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1280.0, 800.0], 1.0).unwrap();
        let mut app = App::new();
        let mut offsets = Vec::new();
        let pages = LinkPage::ALL
            .into_iter()
            .filter(|p| *p != LinkPage::Home && matches!(p.body(), Body::Page(_)));
        for page in pages {
            app.open_page(page.key()).unwrap();
            h.frame(&mut app, 1.0 / 60.0).unwrap();
            h.frame(&mut app, 1.0 / 60.0).unwrap();
            if h.studio.shell.has(&app, app.front_page()) {
                continue;
            }
            let heads = super::drawn();
            let head = heads.iter().find(|d| d.title == page.title()).unwrap_or_else(|| panic!("{page:?} drew no page head: {heads:?}"));
            for (what, centre) in &head.parts {
                assert!((centre - head.centre).abs() <= 0.5, "{page:?}: {what} centred at {centre}, the line at {}", head.centre);
            }
            assert!(head.parts.len() >= 2, "{page:?}: the glyph and the title");
            let base = head.baselines[0].1;
            for (what, b) in &head.baselines {
                assert!((b - base).abs() <= 0.5, "{page:?}: {what}'s baseline {b}, the title's {base}");
            }
            offsets.push((page, head.centre - head.top));
        }
        let first = offsets[0].1;
        for (page, off) in &offsets {
            assert!((off - first).abs() <= 0.5, "{page:?}: its line is {off} under its top, {first} elsewhere");
        }
    }
}
