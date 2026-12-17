//! The drawer panels' one shape (docs/apps/studio/design-standards.md,
//! "Drawer panels"): Console, Problems, Jobs, Game sync and Review
//! each draw a [`head`] bar, a body of [`Row`]s under [`section`]
//! heads, and one [`empty`] state. The footer's tab for a panel and the
//! panel's head show the same [`Mark`]: its glyph, accent when open, and
//! its count in the same pill.
//!
//! ```text
//! ⚠ Problems  (3)  3 errors · 1 warning   [All|Build|Tags|UI]       Notes ◯  [Check]
//! ────────────────────────────────────────────────────────────────────────────────
//! ▌⚠  Image missing                                          ui · screen/0
//!  ⚠  Bitmap too large                                       tags · bitmap
//! ```
use crate::ui::tags::grid;
use dear_imgui_rs::{MouseButton, StyleVar, Ui};

use super::{Kind, record};
use crate::app::App;
use crate::app::frame::Drawer;
use crate::theme::{self, ButtonKind, icon};

/// A panel's mark: the glyph its footer tab and head show, its count
/// ("" for none) and the count's tone.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub glyph: &'static str,
    pub count: String,
    pub tone: [f32; 4],
}

/// The mark of drawer panel `d`: what the footer's tab and the panel's
/// head both show, so the two never disagree.
pub fn mark(app: &mut App, d: Drawer) -> Mark {
    use crate::api::checks::Severity;
    let count = |n: usize| if n == 0 { String::new() } else { n.to_string() };
    let (glyph, count, tone) = match d {
        Drawer::Console => (icon::TERMINAL, String::new(), theme::DIM),
        Drawer::Problems => {
            let (n, worst) = app.problems.badge();
            let tone = match worst {
                Severity::Error => theme::ERROR,
                Severity::Warning => theme::WARN,
                Severity::Note => theme::DIM,
            };
            (icon::ALERT, count(n), tone)
        }
        // Everything running, not only the Jobs entries (`App::activity`).
        Drawer::Jobs => (icon::LOG, count(app.activity().len()), theme::ACCENT),
        Drawer::Patches => {
            let _t = crate::perf::span("footer.patches");
            (icon::LAYERS, count(app.patch_view().rows.len()), theme::ACCENT)
        }
        Drawer::Review => (icon::CHECK, count(app.reviews.count(crate::app::review::State::Pending)), theme::ACCENT),
    };
    Mark { glyph, count, tone }
}

/// The count pill of a mark at `at` (its left edge, the row's centre
/// line); its width, 0 with no count. The footer's tab and the head draw
/// it alike.
pub fn count_pill(ui: &Ui, at: [f32; 2], mark: &Mark) -> f32 {
    if mark.count.is_empty() {
        return 0.0;
    }
    theme::pill_at(ui, [at[0], (at[1] - theme::pill_h() * 0.5).round()], mark.tone, &mark.count)
}

/// The width [`count_pill`] takes.
pub fn count_pill_width(ui: &Ui, mark: &Mark) -> f32 {
    if mark.count.is_empty() { 0.0 } else { theme::caption_width(ui, &mark.count) + 2.0 * theme::BADGE_PAD }
}

/// The gap between the parts of a head and a row.
pub const GAP: f32 = theme::GAP;
/// The glyph column of a head and a row.
const GLYPH: f32 = 16.0;
/// One level of row indentation, also used to locate the fold target.
pub(crate) const GLYPH_STEP: f32 = GLYPH + theme::TIGHT;
/// The selected row's leading rule.
const RULE_W: f32 = 2.0;

fn text_y(ui: &Ui, top: f32, h: f32) -> f32 {
    (top + (h - ui.text_line_height()) * 0.5).round()
}

/// A panel's head bar under construction: the mark and title at the left,
/// then filters and a summary in reading order, then the
/// commands at the right edge ([`Head::actions`]); [`Head::end`] rules it
/// off from the body. Each part that does not fit beside the last starts
/// a line of its own.
pub struct Head<'ui> {
    ui: &'ui Ui,
    /// The head's left and right edges, screen x.
    left: f32,
    right: f32,
    /// Where the last part drawn ends; `None` before the first.
    end: Option<f32>,
    /// The foot of the lowest part, screen y.
    bottom: f32,
}

/// Start a panel's head: `mark`'s glyph in the accent, `title` in the
/// Medium face and the mark's count pill, as its footer tab shows them.
/// An empty `title` (a pane beside another's head) starts the bar bare.
pub fn head<'ui>(ui: &'ui Ui, title: &str, mark: Option<&Mark>) -> Head<'ui> {
    grid::head_row(ui);
    let [x, y] = ui.cursor_screen_pos();
    let right = x + ui.content_region_avail()[0];
    let h = theme::control_h();
    if title.is_empty() {
        return Head { ui, left: x, right, end: None, bottom: y + h };
    }
    let title_w = {
        let _medium = theme::push_medium(ui);
        ui.calc_text_size(title)[0]
    };
    let glyph_w = if mark.is_some() { GLYPH + theme::TIGHT } else { 0.0 };
    let pill_w = mark.map_or(0.0, |m| count_pill_width(ui, m));
    let w = glyph_w + title_w + if pill_w > 0.0 { GAP + pill_w } else { 0.0 };
    ui.dummy([w, h]);
    record(Kind::Readout, title);
    let ty = text_y(ui, y, h);
    let dl = theme::paint();
    if let Some(m) = mark {
        let gw = ui.calc_text_size(m.glyph)[0];
        dl.add_text([(x + (GLYPH - gw) * 0.5).round(), ty], theme::ACCENT, m.glyph);
    }
    {
        let _medium = theme::push_medium(ui);
        dl.add_text([x + glyph_w, ty], theme::TEXT, title);
    }
    if let Some(m) = mark {
        count_pill(ui, [x + glyph_w + title_w + GAP, y + h * 0.5], m);
    }
    Head { ui, left: x, right, end: Some(x + w), bottom: y + h }
}

/// A tab's inset either side of its word in [`head_tabs`].
const TAB_PAD: f32 = theme::GAP;

/// Start the head of a pane that shows one of several views (Console's
/// Terminal, Agent and Director): `glyph` in the accent where a head's mark
/// goes, then the views' names as its title, the current one in the Medium
/// face with the 2 pt accent underline, the others dim, each a tab. The
/// first name sits where a [`head`]'s title does, so two heads side by
/// side line up. Each tab keeps the id `{id}-{i}`. The index picked, never
/// the current one's.
pub fn head_tabs<'ui>(ui: &'ui Ui, glyph: &str, id: &str, names: &[&str], selected: usize) -> (Head<'ui>, Option<usize>) {
    grid::head_row(ui);
    let [x, y] = ui.cursor_screen_pos();
    let right = x + ui.content_region_avail()[0];
    let h = theme::control_h();
    ui.dummy([GLYPH, h]);
    let ty = text_y(ui, y, h);
    let gw = ui.calc_text_size(glyph)[0];
    theme::paint().add_text([(x + (GLYPH - gw) * 0.5).round(), ty], theme::ACCENT, glyph);
    let mut end = x + GLYPH;
    let mut picked = None;
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, theme::space().item_spacing[1]]));
    for (i, name) in names.iter().enumerate() {
        let on = i == selected;
        // Measured in the Medium face whether picked or not, so a tab keeps
        // its place when it is picked.
        let tw = {
            let _medium = theme::push_medium(ui);
            ui.calc_text_size(name)[0]
        };
        let w = tw + 2.0 * TAB_PAD;
        let at = if i == 0 { x + GLYPH + theme::TIGHT - TAB_PAD } else { end };
        ui.same_line_with_spacing(0.0, 0.0);
        ui.set_cursor_screen_pos([at, y]);
        let label = format!("{name}###{id}-{i}");
        let (clicked, hovered, held) = theme::press_box(ui, &label, [w, h]);
        record(Kind::Tab, &label);
        let dl = theme::paint();
        if let Some(fill) = theme::eased_fill(None, (!on).then_some(theme::HOVER), (!on).then_some(theme::PRESS), hovered, held) {
            dl.add_rect([at, y + 2.0], [at + w, y + h - 2.0], fill).rounding(theme::control_r(theme::CONTROL_R)).filled(true).build();
        }
        let medium = on.then(|| theme::push_medium(ui)).flatten();
        let shown_w = ui.calc_text_size(name)[0];
        let ink = if on { theme::TEXT } else { theme::eased_ink(theme::DIM, theme::TEXT, hovered, held) };
        dl.add_text([(at + (w - shown_w) * 0.5).round(), ty], ink, name);
        drop(medium);
        if on {
            let key = ui.get_id(&format!("##{id}-underline")).raw();
            let (l, r) = theme::slid_span(ui, key, at + TAB_PAD, at + w - TAB_PAD);
            dl.add_rect([l, y + h - 2.0], [r, y + h], theme::ACCENT).filled(true).build();
        }
        theme::nav_ring(ui);
        if clicked && !on {
            picked = Some(i);
        }
        end = at + w;
    }
    (Head { ui, left: x, right, end: Some(end), bottom: y + h }, picked)
}

/// A segment of a [`Head::filter`]: its word and, when known, how many
/// rows it holds.
pub type Segment<'a> = (&'a str, Option<usize>);

/// A command at the head's right edge ([`Head::actions`]).
pub enum Act<'a> {
    /// A button: its words, its stable id, its look, why it is off and its
    /// tooltip ("" for none).
    Button { text: &'a str, id: &'a str, kind: ButtonKind, off: Option<&'a str>, tip: &'a str },
    /// A switch: its words, id, state and tooltip.
    Switch { text: &'a str, id: &'a str, on: bool, tip: &'a str },
    /// A passive word in `ink` with a tooltip: a count that is not a filter.
    Note { text: &'a str, ink: [f32; 4], tip: &'a str },
}

impl<'a> Act<'a> {
    pub fn button(text: &'a str, id: &'a str, kind: ButtonKind) -> Self {
        Act::Button { text, id, kind, off: None, tip: "" }
    }

    pub fn tip(self, tip: &'a str) -> Self {
        match self {
            Act::Button { text, id, kind, off, .. } => Act::Button { text, id, kind, off, tip },
            Act::Switch { text, id, on, .. } => Act::Switch { text, id, on, tip },
            Act::Note { text, ink, .. } => Act::Note { text, ink, tip },
        }
    }

    pub fn off(self, why: Option<&'a str>) -> Self {
        match self {
            Act::Button { text, id, kind, tip, .. } => Act::Button { text, id, kind, off: why, tip },
            other => other,
        }
    }

    /// Draw it at the cursor, its tooltip on hover; whether it was pressed
    /// or switched.
    pub(super) fn draw(&self, ui: &Ui) -> bool {
        match self {
            Act::Button { text, id, kind, off, tip } => {
                let hit = super::command(ui, &format!("{text}###{id}"), *kind, *off);
                if off.is_none() && !tip.is_empty() {
                    ui.set_item_tooltip(tip);
                }
                hit
            }
            Act::Switch { text, id, on, tip } => {
                let hit = super::switch(ui, text, id, *on);
                if !tip.is_empty() {
                    ui.set_item_tooltip(tip);
                }
                hit
            }
            Act::Note { text, ink, tip } => {
                let h = theme::control_h();
                let [nx, ny] = ui.cursor_screen_pos();
                ui.dummy([self.width(ui), h]);
                theme::paint().add_text([nx, text_y(ui, ny, h)], *ink, text);
                record(Kind::Readout, text);
                if !tip.is_empty() && ui.is_item_hovered() {
                    ui.set_item_tooltip(tip);
                }
                false
            }
        }
    }

    pub(super) fn width(&self, ui: &Ui) -> f32 {
        match self {
            Act::Button { text, id, kind, .. } => theme::action_width(ui, &format!("{text}###{id}"), *kind),
            Act::Switch { text, .. } => super::switch_width(ui, text),
            Act::Note { text, .. } => ui.calc_text_size(text)[0],
        }
    }
}

impl<'ui> Head<'ui> {
    /// Put the next part, `width` wide, beside the last one when it fits,
    /// else at the start of a new line.
    fn place(&mut self, width: f32) {
        if self.fits(width, GAP) {
            self.ui.same_line_with_spacing(0.0, GAP);
        }
    }

    /// Whether a part `width` wide fits after the last, `gap` between.
    fn fits(&self, width: f32, gap: f32) -> bool {
        self.end.is_some_and(|end| end + gap + width <= self.right)
    }

    /// [`Head::place`] a part `width` wide and note where it ends, from
    /// its width rather than the last item (a menu's popup has items of
    /// its own).
    fn at(&mut self, width: f32) {
        self.place(width);
        let [x, y] = self.ui.cursor_screen_pos();
        self.end = Some(x + width);
        self.bottom = self.bottom.max(y + theme::control_h());
    }

    /// A summary beside the title: `parts` in their tones, dot separated,
    /// passive. Nothing when `parts` is empty.
    pub fn summary(&mut self, parts: &[(String, [f32; 4])]) {
        if parts.is_empty() {
            return;
        }
        let ui = self.ui;
        let sep = " \u{b7} ";
        let sep_w = ui.calc_text_size(sep)[0];
        let w = parts.iter().map(|(t, _)| ui.calc_text_size(t)[0]).sum::<f32>() + sep_w * (parts.len() - 1) as f32;
        self.at(w);
        let h = theme::control_h();
        let [x, y] = ui.cursor_screen_pos();
        ui.dummy([w, h]);
        let whole = parts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(sep);
        record(Kind::Readout, &whole);
        let ty = text_y(ui, y, h);
        let dl = theme::paint();
        let mut at = x;
        for (i, (text, tone)) in parts.iter().enumerate() {
            if i > 0 {
                dl.add_text([at, ty], theme::FAINT, sep);
                at += sep_w;
            }
            dl.add_text([at, ty], *tone, text);
            at += ui.calc_text_size(text)[0];
        }
    }

    /// The panel's one filter: `options` as segments of one well, the
    /// current one raised, each with its count; a menu naming `label` and
    /// the current option where the segments do not fit the line. Each
    /// segment keeps the id `{id}-{i}`. The index picked, never the
    /// current one's.
    pub fn filter(&mut self, label: &str, id: &str, options: &[Segment<'_>], selected: usize) -> Option<usize> {
        if options.len() < 2 {
            return None;
        }
        let ui = self.ui;
        let full = segments_width(ui, options);
        if full > self.right - self.left {
            let shown = seg_text(options[selected.min(options.len() - 1)]);
            let menu = format!("{label}: {shown}");
            self.at(super::menu_width(ui, &menu) - ui.clone_style().item_spacing()[0]);
            let mut picked = None;
            if let Some(_menu) = super::menu(ui, &menu, &format!("{id}-menu"), label) {
                for (i, o) in options.iter().enumerate() {
                    if super::option_row(ui, format!("{}###{id}-{i}", seg_text(*o)), i == selected) && i != selected {
                        picked = Some(i);
                    }
                }
            }
            return picked;
        }
        self.at(full);
        segments(ui, id, options, selected)
    }

    /// Any other part `width` wide, in reading order.
    pub fn item<R>(&mut self, width: f32, draw: impl FnOnce(&Ui) -> R) -> R {
        self.at(width);
        draw(self.ui)
    }

    /// The panel's commands, ending at the right edge: on the head's line
    /// when they fit after what it holds, else on a line of their own. The
    /// index of the one pressed or switched.
    pub fn actions(&mut self, acts: &[Act<'_>]) -> Option<usize> {
        if acts.is_empty() {
            return None;
        }
        let ui = self.ui;
        let widths: Vec<f32> = acts.iter().map(|a| a.width(ui)).collect();
        let total = widths.iter().sum::<f32>() + GAP * (acts.len() - 1) as f32;
        if self.fits(total, GAP) {
            ui.same_line();
        }
        let y = ui.cursor_screen_pos()[1];
        let mut x = (self.right - total).max(self.left).round();
        let mut pressed = None;
        for (i, (act, w)) in acts.iter().zip(&widths).enumerate() {
            if i > 0 {
                ui.same_line();
            }
            ui.set_cursor_screen_pos([x, y]);
            let hit = match act {
                Act::Button { text, id, kind, off, tip } => {
                    let hit = super::command(ui, &format!("{text}###{id}"), *kind, *off);
                    if off.is_none() && !tip.is_empty() {
                        ui.set_item_tooltip(tip);
                    }
                    hit
                }
                Act::Switch { text, id, on, tip } => {
                    let hit = super::switch(ui, text, id, *on);
                    if !tip.is_empty() {
                        ui.set_item_tooltip(tip);
                    }
                    hit
                }
                Act::Note { text, ink, tip } => {
                    let h = theme::control_h();
                    let [nx, ny] = ui.cursor_screen_pos();
                    ui.dummy([*w, h]);
                    theme::paint().add_text([nx, text_y(ui, ny, h)], *ink, text);
                    record(Kind::Readout, text);
                    if !tip.is_empty() && ui.is_item_hovered() {
                        ui.set_item_tooltip(tip);
                    }
                    false
                }
            };
            if hit {
                pressed = Some(i);
            }
            x += w + GAP;
        }
        self.end = Some(self.right);
        self.bottom = self.bottom.max(y + theme::control_h());
        pressed
    }

    /// Close the head: a hairline across the panel under it, then the
    /// body's gap.
    pub fn end(self) {
        let ui = self.ui;
        let below = grid::head_inset(theme::control_h());
        let gap = grid::GAP - ui.clone_style().item_spacing()[1];
        let y = (self.bottom + below).round() + 0.5;
        let left = ui.window_pos()[0];
        let w = ui.window_size()[0];
        theme::paint().add_line([left, y], [left + w, y], theme::LINE_STRONG).build();
        ui.set_cursor_screen_pos([self.left, y + gap + 0.5]);
        ui.dummy([0.0, 0.0]);
    }
}

fn seg_text(s: Segment<'_>) -> String {
    match s.1 {
        Some(n) => format!("{} {n}", s.0),
        None => s.0.to_owned(),
    }
}

/// A segment's inset either side of its words, and the gap before a count.
const SEG_PAD: f32 = theme::GAP;
const SEG_COUNT_GAP: f32 = theme::TIGHT;

fn segment_width(ui: &Ui, (text, count): Segment<'_>) -> f32 {
    let count_w = count.map_or(0.0, |n| SEG_COUNT_GAP + ui.calc_text_size(n.to_string())[0]);
    2.0 * SEG_PAD + ui.calc_text_size(text)[0] + count_w
}

/// The width a filter's segments take.
pub fn segments_width(ui: &Ui, options: &[Segment<'_>]) -> f32 {
    options.iter().map(|o| segment_width(ui, *o)).sum()
}

/// The segments of a filter at the cursor: one well, the current segment
/// raised, its words bright, each count faint after its word. The index
/// clicked, never the current one's.
pub fn segments(ui: &Ui, id: &str, options: &[Segment<'_>], selected: usize) -> Option<usize> {
    let h = theme::control_h();
    let [x, y] = ui.cursor_screen_pos();
    let w = segments_width(ui, options);
    {
        let dl = theme::paint();
        dl.add_rect([x, y], [x + w, y + h], theme::INPUT).rounding(theme::control_r(theme::CONTROL_R)).filled(true).build();
        dl.add_rect([x + 0.5, y + 0.5], [x + w - 0.5, y + h - 0.5], theme::CONTROL_BORDER).rounding(theme::control_r(theme::CONTROL_R)).build();
    }
    let mut picked = None;
    let pill = ui.get_id(&format!("##{id}-pill")).raw();
    let layers = theme::Layers::split();
    for (i, o) in options.iter().enumerate() {
        if i > 0 {
            ui.same_line_with_spacing(0.0, 0.0);
        }
        let sw = segment_width(ui, *o);
        let label = format!("{}###{id}-{i}", o.0);
        let (clicked, hovered, held) = theme::press_box(ui, &label, [sw, h]);
        record(Kind::Tab, &label);
        let on = i == selected;
        let [ix, iy] = ui.item_rect_min();
        let fill = theme::eased_fill(
            on.then_some(theme::ACTIVE_CONTROL),
            Some(if on { theme::BOX_HOVER } else { theme::HOVER }),
            Some(theme::PRESS),
            hovered,
            held,
        );
        let dl = theme::paint();
        if let Some(fill) = fill {
            // The current segment's pill slides from the one picked before,
            // under the labels.
            let (l, r) = if on {
                theme::slid_span(ui, pill, ix + 2.0, ix + sw - 2.0)
            } else {
                (ix + 2.0, ix + sw - 2.0)
            };
            layers.fills();
            dl.add_rect([l, iy + 2.0], [r, iy + h - 2.0], fill).rounding((theme::control_r(theme::CONTROL_R) - 1.0).max(0.0)).filled(true).build();
            layers.labels();
        }
        let ty = text_y(ui, iy, h);
        let ink = if on { theme::TEXT } else { theme::eased_ink(theme::DIM, theme::TEXT, hovered, held) };
        dl.add_text([ix + SEG_PAD, ty], ink, o.0);
        if let Some(n) = o.1 {
            let at = ix + SEG_PAD + ui.calc_text_size(o.0)[0] + SEG_COUNT_GAP;
            dl.add_text([at, ty], if on { theme::DIM } else { theme::FAINT }, n.to_string());
        }
        theme::nav_ring(ui);
        if clicked && !on {
            picked = Some(i);
        }
    }
    picked
}

/// A heading inside a panel's body: its title in the Medium face, the
/// faint count, then a hairline to the right edge, one row high.
pub fn section(ui: &Ui, title: &str, count: Option<usize>) {
    section_note(ui, title, count, "");
}

/// A [`section`] head with a faint `note` at the right end of its
/// hairline: what the section's rows reach together (`1 map`), never
/// their count again.
pub fn section_note(ui: &Ui, title: &str, count: Option<usize>, note: &str) {
    let h = theme::row_h();
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([theme::space().item_spacing[0], 0.0]));
    ui.dummy([w, h]);
    record(Kind::Readout, title);
    let ty = text_y(ui, y, h);
    let dl = theme::paint();
    let tw = {
        let _medium = theme::push_medium(ui);
        let shown = theme::fit(ui, title, (w - 60.0).max(20.0));
        dl.add_text([x, ty], theme::DIM, &shown);
        ui.calc_text_size(&shown)[0]
    };
    let mut at = x + tw + GAP;
    if let Some(n) = count {
        let n = n.to_string();
        dl.add_text([at, ty], theme::FAINT, &n);
        at += ui.calc_text_size(&n)[0] + GAP;
    }
    let mut end = x + w;
    if !note.is_empty() {
        // Its right edge is the rows' own, inside the row inset.
        let right = end - super::row_inset();
        let shown = theme::fit(ui, note, (right - at - GAP).max(0.0));
        if !shown.is_empty() {
            let nw = ui.calc_text_size(&shown)[0];
            end = right - nw;
            dl.add_text([end, ty], theme::FAINT, &shown);
            end -= GAP;
            record(Kind::Readout, note);
        }
    }
    let mid = (y + h * 0.5).round() + 0.5;
    if at < end {
        dl.add_line([at, mid], [end, mid], theme::RULE).build();
    }
}

/// One row of a panel's body: a glyph in its tone, the title, a faint
/// detail at the right, and room for the caller's controls after it.
/// Every row is [`theme::row_h`] high with the control inset, the hover
/// fill under the pointer, and the selected fill with a 2 pt accent rule
/// at its left. `id` is the row's whole Dear ImGui label, ids included.
pub struct Row<'a> {
    id: &'a str,
    title: &'a str,
    title_ink: [f32; 4],
    glyph: Option<(&'a str, [f32; 4])>,
    meta: &'a str,
    meta_ink: [f32; 4],
    note: &'a str,
    note_ink: [f32; 4],
    selected: bool,
    trailing: f32,
    tip: Option<&'a str>,
    progress: Option<Option<f32>>,
    fold: Option<bool>,
    indent: u8,
    title_fit: fn(&Ui, &str, f32) -> String,
    meta_fit: fn(&Ui, &str, f32) -> String,
    marks: &'a [(usize, usize)],
}

/// What a [`Row`] did this frame, and where it is.
#[derive(Clone, Copy, Debug)]
pub struct RowHit {
    pub clicked: bool,
    pub double: bool,
    pub hovered: bool,
    pub min: [f32; 2],
    pub max: [f32; 2],
    trailing: f32,
}

impl<'a> Row<'a> {
    pub fn new(id: &'a str, title: &'a str) -> Self {
        Self {
            id,
            title,
            title_ink: theme::TEXT,
            glyph: None,
            meta: "",
            meta_ink: theme::FAINT,
            note: "",
            note_ink: theme::FAINT,
            selected: false,
            trailing: 0.0,
            tip: None,
            progress: None,
            fold: None,
            indent: 0,
            title_fit: theme::fit_key,
            meta_fit: theme::fit,
            marks: &[],
        }
    }

    pub fn glyph(mut self, glyph: &'a str, tone: [f32; 4]) -> Self {
        self.glyph = Some((glyph, tone));
        self
    }

    pub fn ink(mut self, ink: [f32; 4]) -> Self {
        self.title_ink = ink;
        self
    }

    pub fn meta(mut self, meta: &'a str, ink: [f32; 4]) -> Self {
        self.meta = meta;
        self.meta_ink = ink;
        self
    }

    /// A short word after the title, in `ink` (a count, a mark such as
    /// **Edited**): kept while the title keeps half the room, else left out.
    pub fn note(mut self, note: &'a str, ink: [f32; 4]) -> Self {
        self.note = note;
        self.note_ink = ink;
        self
    }

    pub fn selected(mut self, on: bool) -> Self {
        self.selected = on;
        self
    }

    /// Leave `width` points at the row's right for controls the caller
    /// draws after [`RowHit::trailing`].
    pub fn trailing(mut self, width: f32) -> Self {
        self.trailing = width;
        self
    }

    /// The row's tooltip; by default the whole title when it was cut.
    pub fn tip(mut self, tip: &'a str) -> Self {
        self.tip = Some(tip);
        self
    }

    /// A 2 pt bar along the row's foot: `Some(share)` filled to the share,
    /// `None` a sweep for work of unknown length.
    pub fn progress(mut self, share: Option<f32>) -> Self {
        self.progress = Some(share);
        self
    }

    /// A row that folds the rows under it: a chevron in a glyph column of
    /// its own before its glyph, down while `open`, so the glyphs of the
    /// rows it folds ([`Row::indent`] 1) stand under its glyph and their
    /// titles under its title.
    pub fn fold(mut self, open: bool) -> Self {
        self.fold = Some(open);
        self
    }

    /// A row under a folding row: in by one glyph column a level.
    pub fn indent(mut self, level: u8) -> Self {
        self.indent = level;
        self
    }

    /// Keep a distinguishing suffix visible on long titles.
    pub fn title_fit(mut self, fit: fn(&Ui, &str, f32) -> String) -> Self {
        self.title_fit = fit;
        self
    }

    /// How the meta is cut where it does not fit: [`theme::fit`] (its end
    /// goes) by default; [`theme::fit_key`] keeps a name's distinctive end.
    pub fn meta_fit(mut self, fit: fn(&Ui, &str, f32) -> String) -> Self {
        self.meta_fit = fit;
        self
    }

    /// Byte ranges of the title a filter matched, marked behind the words
    /// where the shown title still holds them.
    pub fn marks(mut self, ranges: &'a [(usize, usize)]) -> Self {
        self.marks = ranges;
        self
    }

    pub fn draw(self, ui: &Ui) -> RowHit {
        self.draw_below(ui, f32::NEG_INFINITY)
    }

    /// Keep a partially visible row on its pitch, with both its ink and
    /// its button starting below the pinned head at `top` in screen space.
    pub(crate) fn draw_below(self, ui: &Ui, top: f32) -> RowHit {
        let h = theme::row_h();
        let [x, y] = ui.cursor_screen_pos();
        let visible_y = y.max(top);
        if visible_y > y {
            ui.set_cursor_screen_pos([x, visible_y]);
        }
        let w = ui.content_region_avail()[0].max(1.0);
        let hit_w = (w - self.trailing).max(1.0);
        let (clicked, hovered, held) = {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([theme::space().item_spacing[0], 0.0]));
            theme::press_box(ui, self.id, [hit_w, h - (visible_y - y)])
        };
        let double = hovered && ui.is_mouse_double_clicked(MouseButton::Left);
        let over = hovered || (ui.is_window_hovered() && ui.is_mouse_hovering_rect([x, visible_y], [x + w, y + h]));
        let (min, max) = ([x, y], [x + w, y + h]);
        if !ui.is_item_visible() {
            return RowHit { clicked, double, hovered: over, min, max, trailing: self.trailing };
        }
        let dl = theme::paint();
        let _clip = (visible_y > y).then(|| dl.clip([x, visible_y], max));
        let sel = self.selected;
        let fill = theme::eased_fill(
            sel.then_some(theme::SELECT),
            Some(if sel { theme::SELECT_HOVER } else { theme::HOVER }),
            Some(if sel { theme::SELECT_PRESS } else { theme::PRESS }),
            over,
            held,
        );
        if let Some(fill) = fill {
            dl.add_rect(min, max, fill).rounding(theme::row_r()).filled(true).build();
        }
        if self.selected {
            dl.add_rect(min, [x + RULE_W, y + h], theme::ACCENT).filled(true).build();
        }
        let inset = super::row_inset();
        let ty = text_y(ui, y, h);
        let mut left = x + inset + f32::from(self.indent) * GLYPH_STEP;
        if let Some(open) = self.fold {
            let dir = if open { theme::Chevron::Down } else { theme::Chevron::Right };
            theme::chevron_on(&dl, [left + GLYPH * 0.5, y + h * 0.5], dir, 6.0, theme::DIM);
            left += GLYPH_STEP;
        }
        if let Some((glyph, tone)) = self.glyph {
            let gw = ui.calc_text_size(glyph)[0];
            dl.add_text([(left + (GLYPH - gw) * 0.5).round(), ty], tone, glyph);
            left += GLYPH_STEP;
        }
        let right = x + hit_w - inset;
        let meta_w = if self.meta.is_empty() { 0.0 } else { ui.calc_text_size(self.meta)[0].min((right - left) * 0.45) };
        let meta = if meta_w > 0.0 { (self.meta_fit)(ui, self.meta, meta_w) } else { String::new() };
        let title_room = (right - left - if meta_w > 0.0 { meta_w + theme::EDGE } else { 0.0 }).max(0.0);
        let note_w = if self.note.is_empty() { 0.0 } else { ui.calc_text_size(self.note)[0] + theme::TIGHT };
        let noted = note_w > 0.0 && title_room - note_w >= title_room * 0.5;
        let title = (self.title_fit)(ui, self.title, if noted { title_room - note_w } else { title_room });
        mark_matches(ui, &dl, self.title, &title, self.marks, [left, y], h);
        dl.add_text([left, ty], self.title_ink, &title);
        if noted {
            let tw = ui.calc_text_size(&title)[0];
            dl.add_text([left + tw + theme::TIGHT, ty], self.note_ink, self.note);
        }
        if !meta.is_empty() {
            let mw = ui.calc_text_size(&meta)[0];
            dl.add_text([right - mw, ty], self.meta_ink, &meta);
        }
        if let Some(share) = self.progress {
            let foot = y + h - 2.0;
            match share {
                Some(s) => {
                    dl.add_rect([x, foot], [x + w * s.clamp(0.0, 1.0), y + h], theme::ACCENT).rounding(theme::pill_r(0.0, y + h - foot)).filled(true).build();
                }
                None => {
                    let span = w * 0.3;
                    let phase = (ui.time() * 0.6).fract() as f32;
                    let a = x + (w + span) * phase - span;
                    let (a, b) = (a.max(x), (a + span).min(x + w));
                    if b > a {
                        dl.add_rect([a, foot], [b, y + h], theme::ACCENT).rounding(theme::pill_r(0.0, y + h - foot)).filled(true).build();
                    }
                }
            }
        }
        if hovered {
            match self.tip {
                Some(tip) if !tip.is_empty() => ui.set_item_tooltip(tip),
                None if title != self.title || meta != self.meta => {
                    super::tooltip_data(ui, &[self.title, self.meta])
                }
                _ => {}
            }
        }
        RowHit { clicked, double, hovered: over, min, max, trailing: self.trailing }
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
        dl.add_rect([x0 - 1.0, top + 3.0], [x1 + 1.0, top + h - 3.0], theme::FILTER_MARK)
            .rounding(theme::control_r(2.0))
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
    pub fn trailing(&self, ui: &Ui) {
        let h = theme::control_h();
        let y = (self.min[1] + (self.max[1] - self.min[1] - h) * 0.5).round();
        ui.set_cursor_screen_pos([self.max[0] - self.trailing, y]);
    }

    /// Leave the cursor at the next row's start, whatever the controls in
    /// the row did.
    pub fn end(&self, ui: &Ui) {
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        ui.set_cursor_screen_pos([self.min[0], self.max[1]]);
        ui.dummy([0.0, 0.0]);
    }
}

/// The width a row's controls take: `widths` with the gap between them,
/// and the row inset after the last.
pub fn trailing_width(widths: &[f32]) -> f32 {
    if widths.is_empty() {
        return 0.0;
    }
    widths.iter().sum::<f32>() + GAP * (widths.len() - 1) as f32 + super::row_inset()
}

/// A panel's one empty state, centred in the body left under its head:
/// `glyph`, the bold `title`, the dim `hint` naming the next step, and
/// that step's button when there is one (`(text, id)`). Whether it was
/// pressed.
pub fn empty(ui: &Ui, glyph: &str, title: &str, hint: &str, action: Option<(&str, &str)>) -> bool {
    match action {
        Some((text, id)) => theme::empty_state_action(ui, glyph, title, hint, &format!("{text}###{id}")),
        None => {
            theme::empty_state(ui, glyph, title, hint);
            false
        }
    }
}

/// A progress bar from `min` to `max`: the rule-grey track, the accent
/// fill to `share`, or with `None` an accent segment sweeping the track
/// for work of unknown length (a [`Row`]'s foot sweeps alike). The
/// footer's activity element, its hover list and the Jobs drawer's
/// running tasks all draw it.
pub fn bar(ui: &Ui, min: [f32; 2], max: [f32; 2], share: Option<f32>) {
    let dl = theme::paint();
    let r = ((max[1] - min[1]) * 0.5).max(0.0);
    dl.add_rect(min, max, theme::RULE).rounding(r).filled(true).build();
    let w = max[0] - min[0];
    let (a, b) = match share {
        Some(s) => (min[0], min[0] + w * s.clamp(0.0, 1.0)),
        None => {
            let span = w * 0.3;
            let a = min[0] + (w + span) * (ui.time() * 0.6).fract() as f32 - span;
            (a.max(min[0]), (a + span).min(max[0]))
        }
    };
    if b > a {
        dl.add_rect([a, min[1]], [b, max[1]], theme::ACCENT).rounding(r).filled(true).build();
    }
}

/// Put the next pane beside the list pane just drawn, a hairline between
/// them from the list's top to its foot, so the list's scrollbar stands
/// against an edge rather than in the open.
pub fn beside(ui: &Ui) {
    let ([_, top], [right, foot]) = (ui.item_rect_min(), ui.item_rect_max());
    ui.same_line_with_spacing(0.0, theme::PANE_GAP);
    let x = ((right + ui.cursor_screen_pos()[0]) * 0.5).floor() + 0.5;
    theme::paint().add_line([x, top], [x, foot], theme::LINE_STRONG).build();
}

/// A panel's scrolling body under its head: [`theme::panel_body`].
pub fn body(ui: &Ui, id: &str, draw: impl FnOnce()) {
    theme::panel_body(ui, id, draw);
}
