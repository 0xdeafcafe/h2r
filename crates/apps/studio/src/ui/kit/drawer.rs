//! A drawer's pane head and rows. The caller supplies the text, badges,
//! and selection. A row can leave part of its width for tools
//! and stay clipped beneath a pinned head.

use dear_imgui_rs::{MouseButton, Ui};

use super::audit::{self, Kind};
use super::button::Button;
use super::icon::{self as kit_icon, Icon};
use super::row;
use super::tips::{self, Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, mid, tight, touch};
use crate::{theme, ui::kit::button::ButtonKind};
use crate::ui::tags::grid;

const GAP: f32 = space::EDGE;
const GLYPH: f32 = size::ICON;
pub(crate) const GLYPH_STEP: f32 = size::INDENT;

fn text_y(ui: &Ui, top: f32, h: f32) -> f32 {
    (top + (h - ui.text_line_height()) * 0.5).round()
}

/// A drawer's title and the rule beneath it.
pub(crate) fn head(ui: &Ui, title: &str) {
    grid::head_row(ui);
    let at = ui.cursor_screen_pos();
    let h = crate::ui::kit::tokens::density::control_h();
    {
        let _medium = crate::ui::kit::words::push_medium(ui);
        ui.dummy([ui.calc_text_size(title)[0], h]);
        theme::paint().add_text([at[0], text_y(ui, at[1], h)], crate::theme::ink(t::TEXT), title);
    }
    audit::record(Kind::Readout, title);
    let gap = grid::GAP - ui.clone_style().item_spacing()[1];
    let y = (at[1] + h + grid::head_inset(h)).round() + 0.5;
    let left = ui.window_pos()[0];
    theme::paint().add_line([left, y], [left + ui.window_size()[0], y], crate::theme::ink(theme::LINE_STRONG)).build();
    ui.set_cursor_screen_pos([at[0], y + gap + 0.5]);
    ui.dummy([0.0, 0.0]);
}

/// A command in a card's header.
pub(crate) struct Act<'a> {
    text: &'a str,
    id: &'a str,
    kind: ButtonKind,
    off: Option<&'a str>,
    tip: &'a str,
}

impl<'a> Act<'a> {
    pub(crate) fn button(text: &'a str, id: &'a str, kind: ButtonKind) -> Self {
        Self { text, id, kind, off: None, tip: "" }
    }

    pub(crate) fn tip(mut self, does: &'a str) -> Self {
        self.tip = does;
        self
    }

    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    fn label(&self) -> String {
        super::touch::label(self.text, self.id)
    }

    pub(super) fn draw(&self, ui: &Ui) -> bool {
        let label = self.label();
        let hit = Button::from_label(&label, self.kind).does(self.tip).off(self.off).show(ui);
        let kind = if self.text.ends_with(theme::ELLIPSIS) { Kind::Picker } else { Kind::Action };
        audit::record(kind, &label);
        hit
    }

    pub(super) fn width(&self, ui: &Ui) -> f32 {
        Button::from_label(&self.label(), self.kind).natural(ui)
    }
}

/// One row of a panel's body: a glyph in its tone, the title, a faint
/// detail at the right, and room for the caller's controls after it.
/// Every row uses the current row density with the control inset, the hover
/// fill under the pointer, and the list's selected fill. `id` is the row's
/// whole Dear ImGui label, ids included.
pub(crate) struct Row<'a> {
    id: &'a str,
    title: &'a str,
    title_ink: [f32; 4],
    glyph: Option<(&'a str, [f32; 4])>,
    meta: &'a str,
    meta_ink: [f32; 4],
    selected: bool,
    trailing: f32,
    tip: Option<&'a str>,
    fold: Option<bool>,
    indent: u8,
    meta_fit: fn(&Ui, &str, f32) -> String,
    marks: &'a [(usize, usize)],
}

/// What a [`Row`] did this frame, and where it is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RowHit {
    pub clicked: bool,
    pub double: bool,
    pub hovered: bool,
    pub min: [f32; 2],
    pub max: [f32; 2],
    trailing: f32,
}

impl<'a> Row<'a> {
    pub(crate) fn new(id: &'a str, title: &'a str) -> Self {
        Self {
            id,
            title,
            title_ink: theme::TEXT,
            glyph: None,
            meta: "",
            meta_ink: theme::FAINT,
            selected: false,
            trailing: 0.0,
            tip: None,
            fold: None,
            indent: 0,
            meta_fit: crate::ui::kit::words::fit,
            marks: &[],
        }
    }

    pub(crate) fn glyph(mut self, glyph: &'a str, tone: [f32; 4]) -> Self {
        self.glyph = Some((glyph, tone));
        self
    }

    pub(crate) fn ink(mut self, ink: [f32; 4]) -> Self {
        self.title_ink = ink;
        self
    }

    pub(crate) fn meta(mut self, meta: &'a str, ink: [f32; 4]) -> Self {
        self.meta = meta;
        self.meta_ink = ink;
        self
    }

    pub(crate) fn selected(mut self, on: bool) -> Self {
        self.selected = on;
        self
    }

    /// Leave `width` points at the row's right for controls the caller
    /// draws after [`RowHit::trailing`].
    pub(crate) fn trailing(mut self, width: f32) -> Self {
        self.trailing = width;
        self
    }

    /// The row's tooltip; by default the whole title when it was cut.
    pub(crate) fn tip(mut self, tip: &'a str) -> Self {
        self.tip = Some(tip);
        self
    }

    /// A row that folds the rows under it: a chevron in a glyph column of
    /// its own before its glyph, down while `open`, so the glyphs of the
    /// rows it folds ([`Row::indent`] 1) stand under its glyph and their
    /// titles under its title.
    pub(crate) fn fold(mut self, open: bool) -> Self {
        self.fold = Some(open);
        self
    }

    /// A row under a folding row: in by one glyph column a level.
    pub(crate) fn indent(mut self, level: u8) -> Self {
        self.indent = level;
        self
    }

    /// How the meta is cut where it does not fit: [`crate::ui::kit::words::fit`] (its end
    /// goes) by default; [`crate::ui::kit::words::fit_key`] keeps a name's distinctive end.
    pub(crate) fn meta_fit(mut self, fit: fn(&Ui, &str, f32) -> String) -> Self {
        self.meta_fit = fit;
        self
    }

    /// Byte ranges of the title a filter matched, marked behind the words
    /// where the shown title still holds them.
    pub(crate) fn marks(mut self, ranges: &'a [(usize, usize)]) -> Self {
        self.marks = ranges;
        self
    }

    pub(crate) fn draw(self, ui: &Ui) -> RowHit {
        self.draw_below(ui, f32::NEG_INFINITY)
    }

    /// A group held at the top of a scrolling tree, with a rule under it.
    pub(crate) fn pinned(self, ui: &Ui) -> RowHit {
        let row = self.draw(ui);
        let y = row.max[1] - 0.5;
        theme::paint().add_line([row.min[0], y], [row.max[0], y], crate::theme::ink(t::LINE)).build();
        row
    }

    /// Keep a partially visible row on its pitch, with both its ink and
    /// its button starting below the pinned head at `top` in screen space.
    pub(crate) fn draw_below(self, ui: &Ui, top: f32) -> RowHit {
        let h = crate::ui::kit::tokens::density::row_h();
        let [x, y] = ui.cursor_screen_pos();
        let visible_y = y.max(top);
        if visible_y > y {
            ui.set_cursor_screen_pos([x, visible_y]);
        }
        let w = ui.content_region_avail()[0].max(1.0);
        let hit_w = (w - self.trailing).max(1.0);
        let name = if self.title.is_empty() { "Row" } else { self.title };
        let tip = Tip::new(name, self.tip.unwrap_or("")).key(Bound::Focused("Return"));
        let hit = tight(ui, || touch(ui, self.id, [hit_w, h - (visible_y - y)], &tip));
        let double = hit.hovered && ui.is_mouse_double_clicked(MouseButton::Left);
        let over = hit.hovered || (ui.is_window_hovered() && ui.is_mouse_hovering_rect([x, visible_y], [x + w, y + h]));
        let (min, max) = ([x, y], [x + w, y + h]);
        let result = RowHit { clicked: hit.clicked, double, hovered: over, min, max, trailing: self.trailing };
        if !ui.is_item_visible() {
            return result;
        }
        let dl = theme::paint();
        let _clip = (visible_y > y).then(|| dl.clip([x, visible_y], max));
        let focused = ui.is_window_focused();
        let selected = row::row_lit(&hit, self.selected, focused);
        let hit = Touch { hovered: over, ..hit };
        fill(&dl, min, max, row::row_fill(&hit, self.selected, focused));
        let ink = |colour| theme::ink(theme::on_select(selected, colour));
        let inset = row::row_inset();
        let ty = text_y(ui, y, h);
        let mut left = x + inset + f32::from(self.indent) * GLYPH_STEP;
        if let Some(open) = self.fold {
            let arrow = if open { Icon::Opened } else { Icon::Closed };
            kit_icon::draw(ui, arrow, [left, mid(y, h, size::ICON)]);
            left += size::ICON + space::ICON;
        }
        if let Some((glyph, tone)) = self.glyph {
            let gw = ui.calc_text_size(glyph)[0];
            dl.add_text([(left + (GLYPH - gw) * 0.5).round(), ty], ink(tone), glyph);
            left += size::ICON + space::ICON;
        }
        let right = x + hit_w - space::WORD;
        let meta_w = if self.meta.is_empty() { 0.0 } else { ui.calc_text_size(self.meta)[0].min((right - left) * 0.45) };
        let meta = if meta_w > 0.0 { (self.meta_fit)(ui, self.meta, meta_w) } else { String::new() };
        let title_room = (right - left - if meta_w > 0.0 { meta_w + theme::EDGE } else { 0.0 }).max(0.0);
        let title = crate::ui::kit::words::fit_key(ui, self.title, title_room);
        mark_matches(ui, &dl, self.title, &title, self.marks, [left, y], h);
        dl.add_text([left, ty], ink(self.title_ink), &title);
        if !meta.is_empty() {
            let mw = ui.calc_text_size(&meta)[0];
            dl.add_text([right - mw, ty], ink(self.meta_ink), &meta);
        }
        hit.ring(ui, &dl, selected);
        if hit.hovered && self.tip.is_none() && (title != self.title || meta != self.meta) {
            tips::last(ui, &tip.note(self.meta));
        }
        result
    }
}

/// Mark `ranges` (bytes of the whole title) behind `shown`, the title as
/// cut, drawn at `[left, top]` in a row `h` high: a cut title keeps the
/// marks in the part it still shows.
fn mark_matches(ui: &Ui, dl: &theme::Paint, title: &str, shown: &str, ranges: &[(usize, usize)], [left, top]: [f32; 2], h: f32) {
    if ranges.is_empty() {
        return;
    }
    let paint = |a: usize, b: usize| {
        if a >= b || !shown.is_char_boundary(a) || !shown.is_char_boundary(b) {
            return;
        }
        let x0 = left + ui.calc_text_size(&shown[..a])[0];
        let x1 = left + ui.calc_text_size(&shown[..b])[0];
        dl.add_rect([x0 - 1.0, top + 3.0], [x1 + 1.0, top + h - 3.0], crate::theme::ink(theme::FILTER_MARK))
            .rounding(theme::CONTROL_R)
            .filled(true)
            .build();
    };
    // Match offsets refer to the uncut title. Never highlight the ellipsis.
    let cut = shown.match_indices(theme::ELLIPSIS).find(|&(at, _)| {
        title != shown && title.starts_with(&shown[..at]) && title.ends_with(&shown[at + theme::ELLIPSIS.len()..])
    });
    for &(a, b) in ranges {
        if let Some((head, _)) = cut {
            let tail = head + theme::ELLIPSIS.len();
            let start = title.len() - (shown.len() - tail);
            paint(a, b.min(head));
            paint(tail + a.saturating_sub(start), tail + b.saturating_sub(start));
        } else {
            paint(a, b);
        }
    }
}

impl RowHit {
    /// Put the cursor at the row's controls: the room [`Row::trailing`]
    /// left at its right, the controls' centre line on the row's. Draw them
    /// with `same_line` between, then call [`RowHit::end`].
    pub(crate) fn trailing(&self, ui: &Ui) {
        let h = crate::ui::kit::tokens::density::control_h();
        let y = (self.min[1] + (self.max[1] - self.min[1] - h) * 0.5).round();
        ui.set_cursor_screen_pos([self.max[0] - self.trailing, y]);
    }

    /// Leave the cursor at the next row's start, whatever the controls in
    /// the row did.
    pub(crate) fn end(&self, ui: &Ui) {
        end_at(ui, [self.min[0], self.max[1]]);
    }
}

/// The width a row's controls take: `widths` with the gap between them,
/// and the row inset after the last.
pub(crate) fn trailing_width(widths: &[f32]) -> f32 {
    if widths.is_empty() {
        return 0.0;
    }
    widths.iter().sum::<f32>() + GAP * (widths.len() - 1) as f32 + space::WORD
}
