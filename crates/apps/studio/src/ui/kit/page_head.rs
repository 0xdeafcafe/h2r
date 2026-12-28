//! The standard page head for the strip's work pages (docs/apps/studio/
//! design-standards.md, "Page head"): a band of fixed height for the
//! type glyph, title and subtitle above a tool page.

use std::cell::RefCell;

use dear_imgui_rs::Ui;

use super::audit::{self, Kind};
use super::drawer::Act;
use super::tokens::{self as t, space};
use crate::theme::{self, type_glyph::Glyph};
use crate::ui::tags::grid;

/// The gap between the parts of the band.
/// The gap between the title and the subtitle.
/// The gap between the glyph and the title.
/// The gap under the rule before the body.
const BODY_GAP: f32 = grid::GAP;

/// The same height as the side panels and drawer.
pub(crate) fn band_h() -> f32 {
    grid::HEAD_H
}

/// What one head drew, for the alignment check: the band's top and centre
/// line, each part's vertical centre, and the title's and subtitle's
/// baselines.
// Read by the alignment check (`tests`) alone.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Debug)]
pub(crate) struct Drawn {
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
pub(crate) fn drawn() -> Vec<Drawn> {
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

/// The width of a row of card commands, with a gap between them.
pub(crate) fn acts_width(ui: &Ui, acts: &[Act<'_>]) -> f32 {
    if acts.is_empty() {
        return 0.0;
    }
    acts.iter().map(|a| a.width(ui)).sum::<f32>() + space::edge() * (acts.len() - 1) as f32
}

/// The page's title band. `end` leaves the cursor below its rule.
pub(crate) struct Band<'ui> {
    ui: &'ui Ui,
    left: f32,
    right: f32,
    body_padding: [f32; 2],
    top: f32,
    drawn: Drawn,
}

/// Start a page's head at the cursor, across the room left: `glyph` and
/// `title` in the title face, `subtitle` dim on the title's baseline ("" for
/// none), cut to leave `right_w` for the controls and commands the caller
/// places next. Static words only: a count or a state that changes goes in
/// the body.
pub(crate) fn page_head<'ui>(ui: &'ui Ui, glyph: Glyph, title: &str, subtitle: &str, right_w: f32) -> Band<'ui> {
    page_head_with_body_padding(ui, glyph, title, subtitle, right_w, [0.0; 2])
}

/// In a flush host the panes below supply their own inset. Align the
/// head with their content and count their top padding towards the gap.
fn page_head_with_body_padding<'ui>(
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
    let room = (avail - if right_w > 0.0 { right_w + space::edge() } else { 0.0 }).max(1.0);
    let mut drawn = Drawn { title: title.to_owned(), top, centre, parts: Vec::new(), baselines: Vec::new() };
    // The title face: the glyph and the title, their line box centred.
    let (baseline, mut x) = {
        let _title = crate::ui::kit::words::push_title(ui);
        let line = ui.text_line_height();
        let ascent = ui.current_baked_font().ascent();
        let y = (centre - line * 0.5).round();
        let glyph_w = ui.calc_text_size(glyph.0)[0];
        dl.add_text([left, y], theme::ink(glyph.1), glyph.0);
        drawn.parts.push(("glyph".into(), y + line * 0.5));
        let x = left + glyph_w + space::icon();
        let shown = super::overlay::fit_text(ui, title, (room - glyph_w - space::icon()).max(1.0));
        dl.add_text([x, y], crate::theme::ink(t::TEXT), &shown);
        audit::record(Kind::Readout, title);
        drawn.parts.push(("title".into(), y + line * 0.5));
        drawn.baselines.push(("title".into(), y + ascent));
        (y + ascent, x + ui.calc_text_size(&shown)[0])
    };
    if !subtitle.is_empty() {
        x += space::edge();
        let ascent = ui.current_baked_font().ascent();
        let y = (baseline - ascent).round();
        let shown = super::overlay::fit_text(ui, subtitle, (left + room - x).max(1.0));
        if shown != theme::ELLIPSIS {
            dl.add_text([x, y], crate::theme::ink(t::DIM), &shown);
            audit::record(Kind::Readout, subtitle);
            drawn.baselines.push(("subtitle".into(), y + ascent));
        }
    }
    Band { ui, left, right, body_padding, top, drawn }
}

impl Band<'_> {
    /// Close the head: the rule across the page under the band, then the
    /// body's gap, the cursor at the body's left.
    pub(crate) fn end(self) {
        let ui = self.ui;
        let y = (self.top + band_h()).round() + 0.5;
        theme::paint().add_line([self.left, y], [self.right, y], crate::theme::ink(theme::LINE_STRONG)).build();
        let gap = BODY_GAP - self.body_padding[1] - ui.clone_style().item_spacing()[1];
        ui.set_cursor_screen_pos([self.left - self.body_padding[0], y + 0.5 + gap]);
        ui.dummy([0.0, 0.0]);
        keep(ui, self.drawn);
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
