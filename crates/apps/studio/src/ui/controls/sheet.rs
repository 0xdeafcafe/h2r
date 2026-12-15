//! The Sheet row (docs/apps/studio/design-standards.md, "The Sheet row"):
//! one grid for every row of a data view that shows named values, the tag
//! form first.
//!
//! ```text
//! ▌ │ Label ............... ? │ control S 96 · M 208 · L fill │ unit 48 │ ⋯ 24
//! ```
//!
//! A row leads with a 2 pt bar in its change mark's colour ([`Mark`]), its
//! label in a fixed column (200 pt, 180 on a page under 1100 pt, 132 in a
//! side panel) with `?` at the column's right edge, the control at one of
//! three widths ([`Size`]) that always starts at the same x, the unit in a
//! column of its own so numbers align whatever the unit, and `⋯` (the
//! row's menu) at the right edge on hover or focus. [`Grid`] is the
//! geometry, pure; the draw helpers here paint its parts. A row that does
//! not fit beside its label puts its control under the label (and in a
//! side panel an L control always goes under), so nothing is cut but the
//! label, which keeps its whole text as a tooltip.
use std::cell::RefCell;

use dear_imgui_rs::Ui;

use crate::theme;

/// The lead column: the change bar and the gap after it.
pub const LEAD: f32 = 8.0;
/// The change bar's width.
pub const BAR: f32 = 2.0;
/// The label column on a page.
pub const LABEL: f32 = 200.0;
/// The label column on a page under [`SMALL_PAGE`] (a 900 window).
pub const LABEL_SMALL: f32 = 180.0;
/// The label column in a side panel ([`Form::Panel`]).
pub const LABEL_PANEL: f32 = 132.0;
/// The `?` slot at the label column's right edge.
pub const HELP: f32 = 16.0;
/// A number's control.
pub const S: f32 = 96.0;
/// A choice, short text, a colour, two or three numbers packed.
pub const M: f32 = 208.0;
/// One box of a vector or point: three of them are an M.
pub const COMPONENT: f32 = 64.0;
/// The unit column on a page, and in a side panel.
pub const UNIT: f32 = 48.0;
pub const UNIT_PANEL: f32 = 32.0;
/// The row menu's `⋯` slot.
pub const MENU: f32 = 24.0;
/// A row's height and the space between rows and between sections.
pub const PITCH: f32 = 28.0;
pub const ROW_GAP: f32 = 4.0;
pub const SECTION_GAP: f32 = 16.0;
/// Between two columns of the grid.
pub const GAP: f32 = 8.0;
/// A row this wide or narrower is a side panel's ([`Form::Panel`]).
pub const PANEL_MAX: f32 = 440.0;
/// A page under this wide takes [`LABEL_SMALL`].
pub const SMALL_PAGE: f32 = 1100.0;

/// A control's width class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// One number.
    S,
    /// A choice, short text, a colour, a vector's three boxes, a range.
    M,
    /// Fills the column: a tag reference, a switches well, a curve, data.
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

    /// The grid with a label column `label` wide, narrowed where the row
    /// has less than the column and its menu.
    pub fn with_label(avail: f32, form: Form, label: f32) -> Self {
        let avail = avail.max(1.0);
        let unit_w = match form {
            Form::Page => UNIT,
            Form::Panel => UNIT_PANEL,
        };
        let menu_x = (avail - MENU).max(0.0);
        let unit_x = (menu_x - unit_w).max(0.0);
        let label_w = label.min((menu_x - LEAD).max(HELP));
        Self {
            form,
            avail,
            label_x: LEAD,
            label_w,
            control_x: LEAD + label_w + GAP,
            unit_x,
            unit_w,
            menu_x,
        }
    }

    /// The room beside the label, up to the unit column.
    pub fn room(&self) -> f32 {
        (self.unit_x - GAP - self.control_x).max(0.0)
    }

    /// The room under the label, from the label's x up to the unit column.
    pub fn room_under(&self) -> f32 {
        (self.unit_x - GAP - self.label_x).max(1.0)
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
    /// [`Grid::control_x`] while the room there holds a number (an M
    /// narrows to the room, an L fills it); else under the label. In a
    /// side panel an L control always goes under.
    pub fn place(&self, size: Size) -> Place {
        let room = self.room();
        let beside = room >= S && !(self.form == Form::Panel && size == Size::L);
        if beside {
            let w = match size {
                Size::S => S,
                Size::M => M.min(room),
                Size::L => room,
            };
            return Place { x: self.control_x, w, under: false };
        }
        let under = self.room_under();
        let w = match size {
            Size::S => S.min(under),
            Size::M => M.min(under),
            Size::L => under,
        };
        Place { x: self.label_x, w, under: true }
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

    /// Its id in `tag.fields`.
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

/// A component letter (`X`, `Y`, `Z`; `I J K`; `Y P R`) inside the left
/// of the box just drawn, dim; the number's text starts after it.
pub fn letter(ui: &Ui, letter: &str) {
    let [x0, y0] = ui.item_rect_min();
    let y1 = ui.item_rect_max()[1];
    let h = ui.calc_text_size(letter);
    ui.get_window_draw_list().add_text(
        [x0 + 4.0, y0 + ((y1 - y0 - h[1]) * 0.5).round()],
        theme::FAINT,
        letter,
    );
}

/// The left inset a box keeps for its component letter.
pub const LETTER_INSET: f32 = 14.0;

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
        return Err(format!("{} is outside {lo} to {hi}.", trim(v)));
    }
    Ok(v as i64)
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

/// An integer box `width` wide between `lo` and `hi`: drag to scrub, or
/// type. What is typed is checked by [`whole`]; a refused input leaves
/// the value as it was and says why under the box (an error outline on
/// it) until the next edit. The new value when one is taken.
#[allow(clippy::too_many_arguments)]
pub fn integer(ui: &Ui, id: &str, v: i64, width: f32, speed: f32, lo: i64, hi: i64) -> Option<i64> {
    let mut x = v as f64;
    let changed = theme::number_whole(ui, id, &mut x, width, speed, lo as f64, hi as f64);
    let item = ui.item_id().raw();
    let mut taken = None;
    if changed {
        match whole(x, lo, hi) {
            Ok(n) => {
                REFUSED.with(|r| r.borrow_mut().take_if(|(at, _)| *at == item));
                taken = (n != v).then_some(n);
            }
            Err(why) => REFUSED.with(|r| *r.borrow_mut() = Some((item, why))),
        }
    } else if ui.is_item_activated() {
        REFUSED.with(|r| r.borrow_mut().take_if(|(at, _)| *at == item));
    }
    if let Some(why) = refusal(item) {
        let [x0, y0] = ui.item_rect_min();
        let [x1, y1] = ui.item_rect_max();
        ui.get_window_draw_list()
            .add_rect([x0, y0], [x1, y1], theme::ERROR)
            .rounding(3.0)
            .build();
        if ui.is_item_hovered() {
            ui.set_item_tooltip(&why);
        }
    }
    taken
}

/// Why the box with item id `item` refused its last input, if it did.
pub fn refusal(item: u32) -> Option<String> {
    REFUSED.with(|r| r.borrow().as_ref().filter(|(at, _)| *at == item).map(|(_, why)| why.clone()))
}

/// The last refusal of any box: the row draws it as a note under itself.
pub fn last_refusal() -> Option<(u32, String)> {
    REFUSED.with(|r| r.borrow().clone())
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
    ui.set_cursor_screen_pos([at[0], at[1] + h]);
    ui.dummy([1.0, 0.0]);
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
                assert!(p.x + p.w <= g.unit_x, "{avail} {size:?}: {p:?} {g:?}");
                if !p.under {
                    assert!(p.x >= g.label_x + g.label_w, "{avail} {size:?}");
                }
            }
        }
        // Too narrow for a number beside the label: under it.
        assert!(Grid::of(170.0, 1280.0).place(Size::S).under);
        // S is 96, M 208 and L fills, on a page.
        let g = Grid::of(760.0, 1280.0);
        assert_eq!((g.place(Size::S).w, g.place(Size::M).w), (S, M));
        assert_eq!(g.place(Size::L).w, g.room());
    }

    #[test]
    fn a_fraction_is_refused_on_a_whole_number() {
        let why = whole(2.75, 0, 255).unwrap_err();
        assert!(why.contains("2.75") && why.contains("whole number"), "{why}");
        assert_eq!(whole(3.0, 0, 255), Ok(3));
        assert_eq!(whole(-2.0, -128, 127), Ok(-2));
        assert!(whole(256.0, 0, 255).unwrap_err().contains("0 to 255"));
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
