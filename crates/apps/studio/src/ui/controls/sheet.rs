//! The Sheet row (docs/apps/studio/design-standards.md, "The Sheet row"):
//! one grid for every row of a data view that shows named values, the tag
//! form first.
//!
//! ```text
//! ▌ │ Label ......... ? │ number 96 · value: room up to 280 · wide: room up to 560 │ unit 48 │ ⋯ 24
//! ```
//!
//! A row leads with a 2 pt bar in its change mark's colour ([`Mark`]) in
//! the gutter left of the grid's edge, its label in the section's column
//! (as wide as its widest label needs, from 96 pt up to 200, 180 on a page
//! under 1100 pt, 132 in a side panel) with `?` at the column's right
//! edge, the control at one x and one width rule ([`Size`]: a number [`S`]
//! wide, every other value the room up to [`VALUE`], a reference, curve or
//! data the room up to [`WIDE`]), the unit 6 after the control, and `⋯` (the row's menu) at the right edge on hover or focus. [`Grid`] is the
//! geometry, pure; the draw helpers here paint its parts. A row that does
//! not fit beside its label puts its control under the label (and in a
//! side panel an L control always goes under), so nothing is cut but the
//! label, which keeps its whole text as a tooltip.
use std::cell::RefCell;

use dear_imgui_rs::Ui;

use crate::theme;

/// Section body insets, horizontal and vertical.
pub const CARD_PAD: [f32; 2] = [16.0, 12.0];
/// The lead column: the change bar and the gap after it.
pub const LEAD: f32 = 8.0;
/// The change bar's width.
pub const BAR: f32 = 2.0;
/// The label column's least: a section of short labels.
pub const LABEL_MIN: f32 = 96.0;
/// The label column's most on a page.
pub const LABEL: f32 = 200.0;
/// The label column on a page under [`SMALL_PAGE`] (a 900 window).
pub const LABEL_SMALL: f32 = 180.0;
/// The label column in a side panel ([`Form::Panel`]).
pub const LABEL_PANEL: f32 = 132.0;
/// The `?` slot at the label column's right edge.
pub const HELP: f32 = 16.0;
/// One number's control: always this wide, beside its label or under it.
pub const S: f32 = 96.0;
/// Every other value's control (a choice, switches, a name, a colour, a
/// vector's boxes together): the room up to this, so no control runs the
/// page's width.
pub const VALUE: f32 = 280.0;
/// The least room a [`VALUE`] control keeps beside its label before it
/// goes under.
pub const VALUE_MIN: f32 = 160.0;
/// The width of a short text control (a name and its suggestions).
pub const M: f32 = VALUE;
/// A reference, a curve or data: the room up to this.
pub const WIDE: f32 = 560.0;
/// The least room a [`WIDE`] control keeps beside its label.
pub const WIDE_MIN: f32 = 200.0;
/// Between a control and its unit.
pub const UNIT_GAP: f32 = 6.0;
/// The unit column on a page, and in a side panel.
pub const UNIT: f32 = 48.0;
pub const UNIT_PANEL: f32 = 32.0;
/// The row menu's `⋯` slot.
pub const MENU: f32 = 24.0;
/// Between two columns of the grid.
pub const GAP: f32 = 8.0;
/// A row this wide or narrower is a side panel's ([`Form::Panel`]).
pub const PANEL_MAX: f32 = 440.0;
/// A page under this wide takes [`LABEL_SMALL`].
pub const SMALL_PAGE: f32 = 1100.0;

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

/// The two forms of the one grammar: a page (a tab's form), or a side
/// panel 300 to 440 pt wide (World's panels, an aside).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Page,
    Panel,
}

impl Form {
    /// The form a row `avail` points wide is drawn in.
    pub fn of(avail: f32) -> Self {
        if avail <= PANEL_MAX { Form::Panel } else { Form::Page }
    }
}

/// Where a row's parts go, from the row's start (x 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub form: Form,
    pub avail: f32,
    /// The label column: from `label_x`, `label_w` wide, `?` in its last
    /// [`HELP`] points.
    pub label_x: f32,
    pub label_w: f32,
    /// Where every control beside its label starts.
    pub control_x: f32,
    /// The unit column and the menu's slot, at the row's right edge.
    pub unit_x: f32,
    pub unit_w: f32,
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
    /// The grid of a row `avail` points wide on a page `page` points wide
    /// (the window's width; a page under [`SMALL_PAGE`] takes the smaller
    /// label column).
    pub fn of(avail: f32, page: f32) -> Self {
        let form = Form::of(avail);
        let label = match form {
            Form::Panel => LABEL_PANEL,
            Form::Page if page < SMALL_PAGE => LABEL_SMALL,
            Form::Page => LABEL,
        };
        Self::with_label(avail, form, label)
    }

    /// [`Grid::of`] with the label column only as wide as `need` (the
    /// section's widest label, its `?` slot included), from [`LABEL_MIN`]
    /// up to the form's most.
    pub fn fitted(avail: f32, page: f32, need: f32) -> Self {
        let most = Self::of(avail, page);
        let label = need.clamp(LABEL_MIN.min(most.label_w), most.label_w);
        Self::with_label(avail, most.form, label)
    }

    /// The grid with a label column `label` wide, narrowed where the row
    /// has less than the column and its menu.
    pub fn with_label(avail: f32, form: Form, label: f32) -> Self {
        let avail = avail.max(1.0);
        let unit_w = match form {
            Form::Page => UNIT,
            Form::Panel => UNIT_PANEL,
        };
        let menu_x = (avail - MENU).max(0.0);
        let label_w = label.min((menu_x - LEAD).max(HELP));
        let control_x = LEAD + label_w + GAP;
        // The unit right after the value column, so a value and its unit
        // read together; at the row's right where the row is narrower.
        let unit_x = (control_x + VALUE + GAP).min((menu_x - unit_w).max(0.0));
        Self {
            form,
            avail,
            label_x: LEAD,
            label_w,
            control_x,
            unit_x,
            unit_w,
            menu_x,
        }
    }

    /// The value's room beside the label, up to the unit column.
    pub fn room(&self) -> f32 {
        (self.unit_x - GAP - self.control_x).max(0.0)
    }

    /// A wide control's room beside the label, up to the row's menu.
    pub fn room_wide(&self) -> f32 {
        (self.menu_x - GAP - self.control_x).max(0.0)
    }

    /// The value's room under the label, from the label's x up to the unit
    /// column.
    pub fn room_under(&self) -> f32 {
        (self.unit_x - GAP - self.label_x).max(1.0)
    }

    /// A wide control's room under the label, up to the row's menu.
    pub fn room_under_wide(&self) -> f32 {
        (self.menu_x - GAP - self.label_x).max(1.0)
    }

    /// The label's text room: the column less the `?` slot.
    pub fn label_room(&self) -> f32 {
        (self.label_w - HELP - 4.0).max(1.0)
    }

    /// The `?` slot's x.
    pub fn help_x(&self) -> f32 {
        self.label_x + self.label_w - HELP
    }

    /// Where a control of `size` goes: beside its label at
    /// [`Grid::control_x`] while the room there holds its class's least
    /// ([`min_room`]: S 96, M 160, L 200), [`S`] wide or the room up to
    /// [`VALUE`] (M) or [`WIDE`] (L); else under the label at the label's
    /// x. In a side panel an L control always goes under.
    pub fn place(&self, size: Size) -> Place {
        let room = if size == Size::L { self.room_wide() } else { self.room() };
        let beside = room >= min_room(size) && !(self.form == Form::Panel && size == Size::L);
        if beside {
            return Place { x: self.control_x, w: width(size, room), under: false };
        }
        let under = if size == Size::L { self.room_under_wide() } else { self.room_under() };
        Place { x: self.label_x, w: width(size, under), under: true }
    }

    /// Where the unit of a control at `place` goes: [`UNIT_GAP`] after it,
    /// so a value and its unit read together, kept before the row's menu.
    pub fn unit_at(&self, place: Place) -> f32 {
        (place.x + place.w + UNIT_GAP).min((self.menu_x - self.unit_w).max(0.0))
    }
}

/// The least room a control of `size` keeps beside its label.
pub fn min_room(size: Size) -> f32 {
    match size {
        Size::S => S,
        Size::M => VALUE_MIN,
        Size::L => WIDE_MIN,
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

/// The row menu's `⋯` at screen `at`: drawn when `shown`, its slot kept
/// either way. Whether it was clicked.
pub fn menu(ui: &Ui, id: &str, at: [f32; 2], shown: bool) -> bool {
    let back = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos(at);
    let clicked = if shown {
        theme::inset_dots(ui, id, "Copy, reset, view as, show in Bytes", theme::control_h().min(MENU))
    } else {
        ui.dummy([MENU, theme::control_h()]);
        false
    };
    ui.set_cursor_screen_pos(back);
    clicked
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
    let clicked = theme::inset_dots(ui, id, "Copy section", h);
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

    /// Every control beside its label starts at one x for its width
    /// class, whatever its size; an L in a side panel goes under.
    #[test]
    fn one_control_x_per_width_class() {
        for (avail, page) in [(700.0, 1280.0), (900.0, 1920.0), (620.0, 900.0), (440.0, 1280.0), (320.0, 1280.0)] {
            let g = Grid::of(avail, page);
            let xs: Vec<f32> = [Size::S, Size::M, Size::L]
                .into_iter()
                .map(|s| g.place(s))
                .filter(|p| !p.under)
                .map(|p| p.x)
                .collect();
            assert!(!xs.is_empty(), "{avail}");
            assert!(xs.iter().all(|x| *x == g.control_x), "{avail}: {xs:?}");
        }
        assert_eq!(Grid::of(700.0, 1280.0).label_w, LABEL);
        assert_eq!(Grid::of(700.0, 900.0).label_w, LABEL_SMALL);
        assert_eq!(Grid::of(320.0, 1280.0).label_w, LABEL_PANEL);
        let panel = Grid::of(320.0, 1280.0);
        assert!(panel.place(Size::L).under, "an L wraps in a side panel");
        assert!(!panel.place(Size::S).under);
        assert_eq!(panel.place(Size::S).w, S);
    }

    /// The parts never overlap: label, control, unit and menu, at every
    /// width from a narrow panel to a wide page.
    #[test]
    fn the_rows_parts_never_overlap() {
        for avail in [170.0, 260.0, 320.0, 440.0, 560.0, 700.0, 760.0, 900.0] {
            let g = Grid::of(avail, 1280.0);
            assert!(g.label_x + g.label_w <= g.control_x, "{avail}");
            assert!(g.unit_x + g.unit_w <= g.menu_x + 0.01, "{avail}");
            assert!(g.menu_x + MENU <= avail + 0.01, "{avail}");
            for size in [Size::S, Size::M, Size::L] {
                let p = g.place(size);
                let end = if size == Size::L { g.menu_x } else { g.unit_x };
                assert!(p.x + p.w <= end, "{avail} {size:?}: {p:?} {g:?}");
                if !p.under {
                    assert!(p.x >= g.label_x + g.label_w, "{avail} {size:?}");
                }
            }
        }
        // Too narrow for a number beside the label: under it.
        assert!(Grid::of(170.0, 1280.0).place(Size::S).under);
        // A number is 96, a choice 280; a reference takes the room up to
        // its most, on a page.
        let g = Grid::of(760.0, 1280.0);
        assert_eq!((g.place(Size::S).w, g.place(Size::M).w), (S, VALUE));
        assert_eq!(g.unit_at(g.place(Size::S)), g.control_x + S + UNIT_GAP, "the unit follows the number");
        assert_eq!(g.place(Size::L).w, WIDE.min(g.room_wide()));
        assert_eq!(g.unit_x, g.control_x + VALUE + GAP, "the unit follows the value");
        let wide = Grid::of(1600.0, 1920.0);
        assert_eq!(wide.place(Size::M).w, VALUE, "no value runs the page's width");
        assert_eq!(wide.place(Size::L).w, WIDE);
    }

    /// The label column is as wide as its widest label needs, from its
    /// least up to the form's most, and every control starts after it.
    #[test]
    fn the_label_column_is_only_as_wide_as_it_needs() {
        let short = Grid::fitted(760.0, 1280.0, 60.0);
        assert_eq!(short.label_w, LABEL_MIN);
        let some = Grid::fitted(760.0, 1280.0, 150.0);
        assert_eq!(some.label_w, 150.0);
        assert_eq!(some.control_x, LEAD + 150.0 + GAP);
        let long = Grid::fitted(760.0, 1280.0, 400.0);
        assert_eq!(long.label_w, LABEL);
        assert_eq!(Grid::fitted(760.0, 900.0, 400.0).label_w, LABEL_SMALL);
        assert_eq!(Grid::fitted(320.0, 1280.0, 400.0).label_w, LABEL_PANEL);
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

    /// The head's title, count and `⋯` share one centre line (finding 35:
    /// Copy section sat 5 pt off the title's baseline).
    #[test]
    fn a_section_heads_parts_share_one_centre_line() {
        let h = 24.0;
        let line = 16.0;
        let p = HeadPlace::measured([10.0, 100.0], 600.0, h, 80.0, 12.0, line);
        let dots_centre = p.dots[1] + h * 0.5;
        assert_eq!(p.title[1] + line * 0.5, dots_centre);
        assert_eq!(p.count[1], p.title[1]);
        assert!(p.rule[0] > p.title[0] + 80.0 && p.rule[1] < p.count[0]);
        assert_eq!(p.dots[0] + h, 610.0, "at the right edge");
    }

    #[test]
    fn marks_have_one_colour_each() {
        assert_eq!(Mark::None.colour(), None);
        assert_eq!(Mark::Edited.colour(), Some(theme::ACCENT));
        assert_eq!(Mark::Unsaved.colour(), Some(theme::WARN));
    }
}
