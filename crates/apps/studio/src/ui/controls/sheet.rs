//! The grid of a tag's form (docs/apps/studio/component-kit.md, "Tag
//! forms"): every value stands in one column [`VALUE`] wide, at the same
//! place in every section. A nested row spends its indent from its label,
//! so the column keeps its place at every depth. The parts themselves are
//! the kit's (`ui::kit`); what is here checks a number before it is stored.
use std::cell::RefCell;

use dear_imgui_rs::Ui;

use crate::theme;
use crate::ui::kit::tokens::{size, space};

/// The room left of a label: the bar that marks a changed value.
pub const LEAD: f32 = crate::ui::kit::form::LEAD;
/// The label column of a form's outermost rows, with its [`LEAD`].
pub const LABEL: f32 = size::FORM_LABEL_W;
/// The least a label keeps before its field goes under it.
const LABEL_LEAST: f32 = 72.0;
/// Space for a grip in a table's first column.
pub const HELP: f32 = 16.0;
/// The least a field keeps beside its label.
pub const S: f32 = 96.0;
/// The one value column, whatever it holds.
pub const VALUE: f32 = size::FORM_W;
pub const WIDE: f32 = 560.0;
pub const MENU: f32 = 24.0;
pub const GAP: f32 = theme::GAP;

/// The width of the outer form's label column, including its gutter.
#[inline(always)]
pub(crate) fn label_width() -> f32 {
    size::form_label_w()
}

/// Where a row's parts go, from the row's start (x 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    /// The field goes under its label: there is no room beside it.
    pub stacked: bool,
    pub avail: f32,
    /// The label's width with its [`LEAD`].
    pub label_w: f32,
    /// Where every field beside its label starts.
    pub control_x: f32,
}

/// Where one field goes: `x` from the row's start, `w` wide, beside its
/// label or `under` it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub x: f32,
    pub w: f32,
    pub under: bool,
}

impl Grid {
    pub fn of(avail: f32) -> Self {
        Self::inset(avail, 0.0)
    }

    /// A row `avail` wide that starts `indent` in from the form's edge.
    pub fn inset(avail: f32, indent: f32) -> Self {
        let avail = avail.max(1.0);
        let control_x = (label_width() - indent).max(LABEL_LEAST);
        let stacked = avail - control_x < S;
        let label_w = if stacked { avail } else { control_x - space::edge() };
        Self { avail, stacked, label_w, control_x }
    }

    pub fn place(&self) -> Place {
        let x = if self.stacked { LEAD } else { self.control_x };
        Place { x, w: VALUE.min(self.avail - x).max(1.0), under: self.stacked }
    }
}

/// How a row stands (docs/apps/studio/tag-editing.md, "One row model").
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

/// A list filter in the same lined well as its cells.
pub fn search(ui: &Ui, id: &str, hint: &str, text: &mut String, width: f32) {
    theme::search(ui, id, hint, text, width);
}

/// Text committed with Enter in a sheet well, including compact cells
/// and the index boxes next to a list. A blank well shows its hint.
pub fn entry(ui: &Ui, id: &str, text: &mut String, hint: &str, width: f32) -> bool {
    ui.set_next_item_width(width.max(1.0));
    let _hint = ui.push_style_color(dear_imgui_rs::StyleColor::TextDisabled, theme::DIM);
    theme::field_input(ui, id, || ui.input_text(id, text).hint(hint).auto_select_all(true).enter_returns_true(true).build())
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
    /// The whole number refused this frame for being outside the bounds.
    pub over: Option<i64>,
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
    let over = matches!(verdict, Some(Err(_))).then(|| whole(x, i64::MIN, i64::MAX).ok()).flatten();
    let refused = checked(ui, verdict);
    IntBox { taken, refused, over }
}

/// After a number box (the last item): `verdict` is what became of its
/// input this frame (none when nothing was typed, `Err` with why it was
/// refused). A refusal stands until the box is next used: the box is
/// outlined in the error tone, and the reason returned for the row's note.
pub fn checked(ui: &Ui, verdict: Option<Result<(), String>>) -> Option<String> {
    let item = ui.item_id().raw();
    match verdict {
        Some(Ok(())) => clear_refusal(item),
        Some(Err(why)) => REFUSED.with(|r| *r.borrow_mut() = Some((item, why))),
        None if ui.is_item_activated() => clear_refusal(item),
        None => {}
    }
    let refused = refusal(item);
    if refused.is_some() {
        refused_edge(ui);
    }
    refused
}

/// Outline the last item as a box that refused what was typed.
pub fn refused_edge(ui: &Ui) {
    let ([x0, y0], [x1, y1]) = (ui.item_rect_min(), ui.item_rect_max());
    theme::paint().add_rect([x0 + 0.5, y0 + 0.5], [x1 - 0.5, y1 - 0.5], theme::ERROR).build();
}

fn clear_refusal(item: u32) {
    REFUSED.with(|r| {
        let mut r = r.borrow_mut();
        if r.as_ref().is_some_and(|(at, _)| *at == item) {
            *r = None;
        }
    });
}

/// The input refused last was kept after all: no box says why any more.
pub fn forget_refusal() {
    REFUSED.with(|r| *r.borrow_mut() = None);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Every section and nested entry has its fields at one x and one
    /// width, whatever they hold.
    #[test]
    fn one_value_column_at_every_depth() {
        for form in [LABEL + VALUE, 720.0, 800.0] {
            for inset in [0.0, 8.0, 24.0, 48.0] {
                let p = Grid::inset(form - inset, inset).place();
                assert_eq!((p.x + inset, p.w, p.under), (LABEL, VALUE, false));
            }
        }
    }

    /// Short of room the column narrows first, then goes under the label.
    #[test]
    fn a_narrow_form_narrows_the_column_and_then_stacks() {
        let p = Grid::of(LABEL + 200.0).place();
        assert_eq!((p.x, p.w, p.under), (LABEL, 200.0, false));
        assert!(!Grid::of(LABEL + S).place().under);
        let p = Grid::of(LABEL + S - 1.0).place();
        assert_eq!((p.x, p.under), (LEAD, true));
        assert_eq!(p.x + p.w, LABEL + S - 1.0);
    }

    /// Far in, a label keeps enough to be read.
    #[test]
    fn a_label_never_overlaps_its_field() {
        for indent in [0.0, 40.0, 120.0, 400.0] {
            let g = Grid::inset(600.0, indent);
            assert!(g.label_w >= LABEL_LEAST - space::edge());
            assert!(g.stacked || g.label_w <= g.control_x);
        }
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
}
