//! The Sheet row (docs/apps/studio/design-standards.md, "The Sheet row"):
//! one grid for every row of a data view that shows named values, the tag
//! form first.
//!
//! A form has one label width. Nested rows spend their indent from
//! that width, keeping controls aligned across sections. The two
//! trailing slots always stay free for reset and the row menu.
use std::cell::RefCell;

use dear_imgui_rs::{StyleVar, TableFlags, Ui};

use crate::theme;

/// A section's title row and the horizontal and vertical insets below it.
pub const TITLE_H: f32 = 26.0;
pub const SECTION_PAD: [f32; 2] = [8.0, 6.0];
/// The lead column: the change bar and the gap after it.
pub const LEAD: f32 = 8.0;
/// The change bar's width.
pub const BAR: f32 = 2.0;
pub const LABEL: f32 = 220.0;
pub const LABEL_SMALL: f32 = 180.0;
pub const SMALL_FORM: f32 = 720.0;
pub const LABEL_GAP: f32 = 12.0;
/// The `?` slot at the label column's right edge.
pub const HELP: f32 = 16.0;
/// One number's control: always this wide, beside its label or under it.
pub const S: f32 = 96.0;
/// Every other value's control (a choice, switches, a name, a colour, a
/// vector's boxes together): the room up to this, so no control runs the
/// page's width.
pub const VALUE: f32 = 280.0;
pub const M: f32 = VALUE;
pub const WIDE: f32 = 560.0;
pub const MENU: f32 = 24.0;
pub const RESET: f32 = 24.0;
pub const GAP: f32 = 8.0;

/// A control's width class: S is [`S`] (96), M the room up to [`VALUE`]
/// (280), L the room up to [`WIDE`] (560).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// One number.
    S,
    /// A choice, switches, short text, a colour, a vector's boxes, a range.
    M,
    /// A tag reference, a curve, data.
    L,
}

/// Where a row's parts go, from the row's start (x 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub stacked: bool,
    pub avail: f32,
    /// The label column: from `label_x`, `label_w` wide, `?` in its last
    /// [`HELP`] points.
    pub label_x: f32,
    pub label_w: f32,
    /// Where every control beside its label starts.
    pub control_x: f32,
    /// Right edge of the note, then the two action slots.
    pub reset_x: f32,
    pub menu_x: f32,
}

/// Where one control goes: `x` from the row's start, `w` wide, beside
/// its label or `under` it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub x: f32,
    pub w: f32,
    pub under: bool,
}

impl Grid {
    pub fn of(avail: f32, form_width: f32) -> Self {
        Self::inset(avail, form_width, 0.0, S)
    }

    /// The form width includes the section padding. The row width excludes
    /// it, and any extra inset of a nested element.
    /// Keep the common control edge if this row's minimum fits between
    /// it and the action slots. Only this row gives its label a full line.
    pub fn inset(avail: f32, form_width: f32, indent: f32, minimum: f32) -> Self {
        let avail = avail.max(1.0);
        let menu_x = (avail - MENU).max(0.0);
        let reset_x = (menu_x - RESET).max(0.0);
        let label = if form_width < SMALL_FORM { LABEL_SMALL } else { LABEL };
        let label_w = (label - indent).clamp(HELP, (reset_x - LEAD).max(HELP));
        let control_x = LEAD + label_w + LABEL_GAP;
        let stacked = reset_x - GAP - control_x < minimum || label - indent < HELP;
        Self { avail, stacked, label_x: LEAD, label_w, control_x, reset_x, menu_x }
    }

    pub fn room_under(&self) -> f32 {
        (self.reset_x - GAP - self.label_x).max(1.0)
    }

    pub fn label_room(&self) -> f32 {
        (self.help_x() - self.label_x - 4.0).max(1.0)
    }

    pub fn help_x(&self) -> f32 {
        if self.stacked { self.reset_x - HELP } else { self.label_x + self.label_w - HELP }
    }

    pub fn place(&self, size: Size) -> Place {
        let x = if self.stacked { self.label_x } else { self.control_x };
        let room = (self.reset_x - GAP - x).max(1.0);
        Place { x, w: width(size, room), under: self.stacked }
    }
}

/// A control's width in `room`: [`S`] for a number (never wider, narrower
/// only where the row itself is), the room up to [`VALUE`], or up to
/// [`WIDE`] for an L. Every control is one of the three widths wherever
/// the row has the room.
pub fn width(size: Size, room: f32) -> f32 {
    match size {
        Size::S => S.min(room),
        Size::M => VALUE.min(room),
        Size::L => WIDE.min(room),
    }
}

/// A row's change mark (docs/apps/studio/tag-editing.md, "One row
/// model"): the colour of its 2 pt bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    None,
    /// Saved differs from Disc: an enabled package changes it.
    Edited,
    /// Draft differs from Saved.
    Unsaved,
    /// A value the format does not name (an enum's `Unknown (7)`).
    Unknown,
}

impl Mark {
    pub fn colour(self) -> Option<[f32; 4]> {
        match self {
            Mark::None => None,
            Mark::Edited => Some(theme::ACCENT),
            Mark::Unsaved | Mark::Unknown => Some(theme::WARN),
        }
    }

    /// Its id in `tag.data`.
    pub fn id(self) -> Option<&'static str> {
        match self {
            Mark::None => None,
            Mark::Edited => Some("edited"),
            Mark::Unsaved => Some("unsaved"),
            Mark::Unknown => Some("unknown"),
        }
    }
}

/// The 2 pt bar of `mark` at screen `top`, `height` tall, at the lead
/// column's left.
pub fn bar(ui: &Ui, mark: Mark, top: [f32; 2], height: f32) {
    if let Some(colour) = mark.colour() {
        ui.get_window_draw_list()
            .add_rect(top, [top[0] + BAR, top[1] + height], colour)
            .filled(true)
            .build();
    }
}

/// The `?` glyph at screen `at`, a [`HELP`] square as tall as a control,
/// drawn when `shown` (the row hovered or focused) or `pinned`; its slot is
/// kept either way. Whether it is hovered, and whether it was clicked.
pub fn help(ui: &Ui, id: &str, at: [f32; 2], shown: bool) -> (bool, bool) {
    let h = theme::control_h();
    let back = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos(at);
    let clicked = ui.invisible_button(id, [HELP, h]);
    let hovered = ui.is_item_hovered();
    if shown || hovered {
        let centre = [at[0] + HELP * 0.5, at[1] + h * 0.5];
        let ink = if hovered { theme::TEXT } else { theme::FAINT };
        let dl = ui.get_window_draw_list();
        dl.add_circle(centre, 6.5, ink).thickness(1.0).build();
        let q = ui.calc_text_size("?");
        dl.add_text([centre[0] - q[0] * 0.5, centre[1] - q[1] * 0.5], ink, "?");
    }
    ui.set_cursor_screen_pos(back);
    (hovered, clicked)
}

/// The menu stays clickable at rest, with the same hit area on every row.
pub fn menu(ui: &Ui, id: &str, at: [f32; 2], hot: bool) -> bool {
    let back = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos(at);
    let clicked = theme::row_dots(ui, id, "Field actions", theme::control_h().min(MENU), hot);
    ui.set_cursor_screen_pos(back);
    clicked
}

/// A list filter in the same lined well as its cells.
pub fn search(ui: &Ui, id: &str, hint: &str, text: &mut String, width: f32) {
    ui.set_next_item_width(width.max(1.0));
    theme::field_input(ui, id, || theme::search(ui, id, hint, text, width));
}

/// Text committed with Enter in a sheet well, including compact cells
/// and the index boxes next to a list. A blank well shows its hint.
pub fn entry(ui: &Ui, id: &str, text: &mut String, hint: &str, width: f32) -> bool {
    ui.set_next_item_width(width.max(1.0));
    let _hint = ui.push_style_color(dear_imgui_rs::StyleColor::TextDisabled, theme::DIM);
    theme::field_input(ui, id, || ui.input_text(id, text).hint(hint).enter_returns_true(true).build())
}

/// A whole number typed or dragged into an integer box, checked: a
/// fraction is refused with the reason (`2.75` is never stored as `2`),
/// and so is a value outside `lo` to `hi`.
pub fn whole(v: f64, lo: i64, hi: i64) -> Result<i64, String> {
    if !v.is_finite() {
        return Err("Type a whole number.".to_owned());
    }
    if v.fract() != 0.0 {
        return Err(format!("{} is not a whole number: this field stores whole numbers only.", trim(v)));
    }
    if v < lo as f64 || v > hi as f64 {
        return Err(format!("{} is out of range: must be {} to {}.", trim(v), grouped(lo), grouped(hi)));
    }
    Ok(v as i64)
}

/// A whole number with its thousands grouped: `65,535`, `-32,768`.
pub fn grouped(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// A number as typed: no trailing zeros.
fn trim(v: f64) -> String {
    let s = format!("{v}");
    s.strip_suffix(".0").map_or(s.clone(), str::to_owned)
}

thread_local! {
    /// The last refused input: the box's item id and why.
    static REFUSED: RefCell<Option<(u32, String)>> = const { RefCell::new(None) };
}

/// What an integer box took: the new value, and why its last input was
/// refused while that still stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IntBox {
    pub taken: Option<i64>,
    pub refused: Option<String>,
}

/// An integer box `width` wide between `lo` and `hi`, its component
/// `letter` inside: drag to scrub, or type. What is typed is checked by
/// [`whole`]; a refused input leaves the value as it was, outlines the box
/// in the error tone and says why ([`IntBox::refused`], for the row's note)
/// until the box is next used.
#[allow(clippy::too_many_arguments)]
pub fn integer(ui: &Ui, id: &str, v: i64, width: f32, speed: f32, lo: i64, hi: i64, letter: Option<&str>) -> IntBox {
    let mut x = v as f64;
    let changed = theme::number_whole(ui, id, &mut x, width, speed, lo as f64, hi as f64, letter);
    let mut taken = None;
    let verdict = changed.then(|| {
        whole(x, lo, hi).map(|n| {
            taken = (n != v).then_some(n);
        })
    });
    let refused = checked(ui, verdict);
    IntBox { taken, refused }
}

/// After a number box (the last item): `verdict` is what became of its
/// input this frame (none when nothing was typed, `Err` with why it was
/// refused). A refusal stands until the box is next used: the box is
/// outlined in the error tone with why on hover, and the reason returned
/// for the row's note.
pub fn checked(ui: &Ui, verdict: Option<Result<(), String>>) -> Option<String> {
    let item = ui.item_id().raw();
    match verdict {
        Some(Ok(())) => clear_refusal(item),
        Some(Err(why)) => REFUSED.with(|r| *r.borrow_mut() = Some((item, why))),
        None if ui.is_item_activated() => clear_refusal(item),
        None => {}
    }
    let refused = refusal(item);
    if let Some(why) = &refused {
        let [x0, y0] = ui.item_rect_min();
        let [x1, y1] = ui.item_rect_max();
        ui.get_window_draw_list()
            .add_rect([x0, y0], [x1, y1], theme::ERROR)
            .rounding(3.0)
            .build();
        if ui.is_item_hovered() {
            ui.set_item_tooltip(why);
        }
    }
    refused
}

fn clear_refusal(item: u32) {
    REFUSED.with(|r| {
        let mut r = r.borrow_mut();
        if r.as_ref().is_some_and(|(at, _)| *at == item) {
            *r = None;
        }
    });
}

/// Why the box with item id `item` refused its last input, if it did.
pub fn refusal(item: u32) -> Option<String> {
    REFUSED.with(|r| r.borrow().as_ref().filter(|(at, _)| *at == item).map(|(_, why)| why.clone()))
}

/// A range's note: `min > max` is saved all the same, and said.
pub fn bounds_note(lo: f32, hi: f32) -> Option<String> {
    (lo > hi).then(|| format!("Min {lo} is above max {hi}. Saved as it is; check the order."))
}

/// Facts on a Tag data title row.
#[derive(Clone, Copy)]
pub struct Section {
    pub fields: usize,
    pub changed: usize,
    pub menu_requested: bool,
}

impl Section {
    fn top(y: f32, band: f32, height: f32) -> f32 {
        y + ((band - height) * 0.5).round()
    }

    /// Draw in the form's own scroll, including off-screen rows used by
    /// outline jumps and path tracking. The caller supplies the section commands.
    pub fn draw(self, ui: &Ui, id: &str, title: &str, open: &mut bool, menu: impl FnOnce(), body: impl FnOnce()) -> bool {
        theme::section_gap(ui);
        let _id = ui.push_id(id);
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0];
        let [side, vertical] = SECTION_PAD;
        let dots = x + w - side - MENU;
        // Distinguish the fold from the type filter in the library.
        let name = format!("{title} section");
        let label = format!("{name}###card-fold");
        let toggled = theme::press_box(ui, &label, [(dots - GAP - x).max(1.0), TITLE_H]).0;
        super::record_shown(super::Kind::Toggle, &label, title);
        super::name_last_control(&name);
        let dir = if *open { theme::Chevron::Down } else { theme::Chevron::Right };
        let ink = if ui.is_item_hovered() { theme::TEXT } else { theme::DIM };
        theme::chevron_on(&theme::paint(), [x + 6.0, y + TITLE_H * 0.5], dir, 6.0, ink);
        let context = ui.is_window_hovered() && ui.is_mouse_clicked(dear_imgui_rs::MouseButton::Right)
            && ui.is_mouse_hovering_rect([x, y], [x + w, y + TITLE_H]);
        self.title(ui, title, x + 16.0, dots, y);
        if theme::row_dots(ui, "##section-more", "Section actions", MENU, ui.is_popup_open("##section-menu"))
            || context || self.menu_requested
        {
            super::open_popup_below(ui, "##section-menu");
        }
        if let Some(_menu) = super::begin_popup_below(ui, "##section-menu") {
            menu();
        }
        let line = y + TITLE_H - 0.5;
        theme::paint().add_line([x, line], [x + w, line], theme::RULE).build();
        ui.set_cursor_screen_pos([x, y + TITLE_H]);
        if *open {
            // A single, non-scrolling cell bounds both edges without a
            // child window. Keep the usual padding for nested list tables.
            ui.indent_by(side);
            let pad = ui.push_style_var(StyleVar::CellPadding([0.0, vertical]));
            let size = [(w - 2.0 * side).max(1.0), 0.0];
            if let Some(_cell) = ui.begin_table_with_sizing("##section", 1, TableFlags::NO_SAVED_SETTINGS, size, 0.0) {
                ui.table_next_column();
                drop(pad);
                body();
            }
            ui.unindent_by(side);
        } else {
            ui.dummy([w, 0.0]);
        }
        if toggled {
            *open = !*open;
        }
        toggled
    }

    fn title(self, ui: &Ui, title: &str, left: f32, dots: f32, y: f32) {
        let band = TITLE_H;
        let mut end = dots - GAP;
        {
            let _caption = theme::push_caption(ui);
            let top = Self::top(y, band, ui.text_line_height());
            let fields = format!("{} field{}", self.fields, if self.fields == 1 { "" } else { "s" });
            let changed = format!("{} changed", self.changed);
            for (text, ink) in [(&changed, theme::ACCENT_BRIGHT), (&fields, theme::FAINT)] {
                if text == &changed && self.changed == 0 {
                    continue;
                }
                let width = ui.calc_text_size(text)[0];
                if end - width - GAP >= left + 48.0 {
                    end -= width;
                    theme::paint().add_text([end, top], ink, text);
                    end -= GAP;
                }
            }
        }
        {
            let _title = theme::push_title_at(ui, theme::FONT_SIZE);
            let top = Self::top(y, band, ui.text_line_height());
            let shown = super::fit_text(ui, title, (end - left).max(1.0));
            // Measure the painted title, keeping the fold's full name for navigation.
            #[cfg(feature = "native")]
            crate::probe::shown_last_item(&shown);
            theme::paint().add_text([left, top], theme::TEXT, &shown);
        }
        ui.set_cursor_screen_pos([dots, Self::top(y, band, MENU)]);
    }
}

/// Where a section head's parts go, from its top-left `at`, `w` wide and
/// `h` (a control) tall: the title and the count on the `⋯` square's
/// centre line, the rule between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeadPlace {
    /// The title's top-left.
    pub title: [f32; 2],
    /// The hairline: from x, to x, at y.
    pub rule: [f32; 3],
    /// The count's top-left.
    pub count: [f32; 2],
    /// The `⋯` square's top-left.
    pub dots: [f32; 2],
}

impl HeadPlace {
    /// `title_w` and `count_w` are the texts' widths, `line` their height.
    pub fn measured(at: [f32; 2], w: f32, h: f32, title_w: f32, count_w: f32, line: f32) -> Self {
        let [x, y] = at;
        let text_y = (y + (h - line) * 0.5).round();
        let dots = [x + w - h, y];
        let count_x = dots[0] - GAP - count_w;
        let rule_y = (y + h * 0.5).round() + 0.5;
        Self {
            title: [x, text_y],
            rule: [x + title_w + GAP, (count_x - GAP).max(x + title_w + GAP), rule_y],
            count: [count_x, text_y],
            dots,
        }
    }
}

/// A section head: its title in the Medium font, a hairline, its row
/// count, and `⋯` at the right edge, all on one centre line (the title is
/// never a text line over a button's frame: finding 35). Whether `⋯` was
/// clicked.
pub fn section_head(ui: &Ui, id: &str, title: &str, count: usize) -> bool {
    theme::section_gap(ui);
    let at = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let h = theme::control_h();
    let count = count.to_string();
    let title_w = {
        let _medium = theme::push_medium(ui);
        ui.calc_text_size(title)[0]
    };
    let count_w = ui.calc_text_size(&count)[0];
    let place = HeadPlace::measured(at, w, h, title_w, count_w, ui.text_line_height());
    ui.set_cursor_screen_pos(place.title);
    {
        let _medium = theme::push_medium(ui);
        ui.text(title);
    }
    let [x0, x1, y] = place.rule;
    if x1 > x0 {
        ui.get_window_draw_list().add_line([x0, y], [x1, y], theme::RULE).build();
    }
    ui.set_cursor_screen_pos(place.count);
    ui.text_colored(theme::FAINT, &count);
    ui.set_cursor_screen_pos(place.dots);
    let clicked = theme::inset_dots(ui, id, "Section actions", h);
    // The dots stay the last item: the section's menu opens under them.
    super::popup_anchor::keep_last_item(|| {
        ui.set_cursor_screen_pos([at[0], at[1] + h]);
        ui.dummy([1.0, 0.0]);
    });
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every section and nested element shares the form's control x,
    /// independent of the width class and the labels in that section.
    #[test]
    fn one_control_x_per_width_class() {
        for form in [368.0, 380.0, 480.0, 620.0, 719.0, 720.0, 800.0] {
            let body = form - 2.0 * SECTION_PAD[0];
            let expected = if form < 720.0 { 200.0 } else { 240.0 };
            for inset in [0.0, 16.0, 48.0] {
                let grid = Grid::inset(body - inset, form, inset, S);
                for size in [Size::S, Size::M, Size::L] {
                    let p = grid.place(size);
                    assert!(!p.under);
                    assert_eq!(p.x + inset, expected);
                }
            }
        }
    }

    /// The breakpoint is the outer form width, before section padding.
    #[test]
    fn the_label_column_changes_only_at_720() {
        for (form, label) in [(380.0, 180.0), (719.0, 180.0), (720.0, 220.0), (800.0, 220.0)] {
            assert_eq!(Grid::of(form - 2.0 * SECTION_PAD[0], form).label_w, label);
        }
    }

    /// Every row protects help, reset and menu, including the last point
    /// before and the first point at which a number fits beside its label.
    #[test]
    fn the_rows_parts_never_overlap() {
        for form in [170.0, 260.0, 367.0, 368.0, 380.0, 479.0, 480.0, 560.0, 720.0, 800.0] {
            for (size, minimum) in [(Size::S, 96.0), (Size::M, 108.0), (Size::M, 109.0), (Size::L, 192.0)] {
                let g = Grid::inset(form - 2.0 * SECTION_PAD[0], form, 0.0, minimum);
                assert!(g.label_x + g.label_room() <= g.help_x());
                assert!(g.help_x() + HELP <= g.reset_x);
                assert_eq!(g.reset_x + RESET, g.menu_x);
                assert_eq!(g.menu_x + MENU, g.avail);
                let p = g.place(size);
                let reserved = if form < 720.0 { 272.0 } else { 312.0 };
                assert_eq!(p.under, form < reserved + minimum);
                assert!(p.x + p.w + GAP <= g.reset_x);
                if p.under {
                    assert_eq!(p.x, g.label_x);
                } else {
                    assert!(p.x >= g.help_x() + HELP + LABEL_GAP);
                }
            }
        }
        let g = Grid::of(800.0 - 2.0 * SECTION_PAD[0], 800.0);
        assert_eq!((g.place(Size::S).w, g.place(Size::M).w), (96.0, 280.0));
        assert_eq!(g.place(Size::L).x + g.place(Size::L).w + GAP, g.reset_x);
    }

    #[test]
    fn a_fraction_is_refused_on_a_whole_number() {
        let why = whole(2.75, 0, 255).unwrap_err();
        assert!(why.contains("2.75") && why.contains("whole number"), "{why}");
        assert_eq!(whole(3.0, 0, 255), Ok(3));
        assert_eq!(whole(-2.0, -128, 127), Ok(-2));
        assert!(whole(256.0, 0, 255).unwrap_err().contains("must be 0 to 255"));
        assert!(whole(70000.0, 0, 65535).unwrap_err().contains("0 to 65,535"));
        assert_eq!((grouped(-32768), grouped(999), grouped(1000)), ("-32,768".to_owned(), "999".to_owned(), "1,000".to_owned()));
        assert!(whole(f64::NAN, 0, 255).is_err());
    }

    #[test]
    fn a_reversed_range_gets_a_note() {
        assert!(bounds_note(3.0, 1.0).is_some());
        assert_eq!(bounds_note(1.0, 3.0), None);
        assert_eq!(bounds_note(2.0, 2.0), None);
    }

    /// The 13 pt title, facts and menu share the 26 pt row's centre.
    /// Each section leaves 8 pt beside the fields and 6 pt above and below.
    #[test]
    fn a_section_heads_parts_share_one_centre_line() {
        assert_eq!((TITLE_H, SECTION_PAD), (26.0, [8.0, 6.0]));
        for height in [theme::FONT_SIZE, theme::CAPTION_SIZE, MENU] {
            let centre = Section::top(100.0, TITLE_H, height) + height * 0.5;
            assert!((centre - 113.0).abs() <= 0.5);
        }
    }

    #[test]
    fn marks_have_one_colour_each() {
        assert_eq!(Mark::None.colour(), None);
        assert_eq!(Mark::Edited.colour(), Some(theme::ACCENT));
        assert_eq!(Mark::Unsaved.colour(), Some(theme::WARN));
    }
}
