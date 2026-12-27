//! Rows: a tree's and a list's, and a table's head and rows.

use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};

use super::button::Tool;
use super::field::Change;
use super::icon::{self, Icon};
use super::tokens::{self as t, size, space};
use super::tips::{Bound, Tip};
use super::touch::{Touch, aside, cut_to, end_at, fill, label, line, mid, text, tight, touch};
use crate::theme;

/// What a row's fill says: selected, in a pane that has the keyboard or
/// one that has not.
pub(super) fn row_fill(on: &Touch, selected: bool, focused: bool) -> [f32; 4] {
    match (selected, focused) {
        (true, true) => on.ease(t::SELECTED, theme::SELECT_HOVER, theme::SELECT_PRESS),
        (true, false) => t::SELECTED_IDLE,
        _ => on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::BUTTON_PRESS),
    }
}

/// The picture a row may have.
const PICTURE: [f32; 2] = [26.0, 16.0];

/// The colours of a row's words and of its note.
fn inks(lit: bool, dim: bool, change: Change) -> [[f32; 4]; 2] {
    match (lit, dim, change) {
        (true, ..) => [t::ON_SELECTED, t::ON_SELECTED_NOTE],
        (_, true, _) => [t::DIM; 2],
        (_, _, Change::Level) => [t::GOLD; 2],
        _ => [t::TEXT, t::DIM],
    }
}

/// What was done to a [`Row`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct RowHit {
    pub clicked: bool,
    /// Double-clicked, or Enter: open it.
    pub opened: bool,
    /// Its arrow, or Left and Right: fold or open its rows to this.
    pub fold: Option<bool>,
    /// The square at its right was pressed (hide, lock).
    pub trail: bool,
    /// F2, or a click on the name of one already selected: rename it.
    pub rename: bool,
    pub at: Touch,
}

/// How wide a row's box of a colour is.
const SWATCH_W: f32 = 18.0;

/// A row of a tree or a list.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Row<'a> {
    id: &'a str,
    words: &'a str,
    icon: Option<Icon>,
    picture: Option<TextureId>,
    tick: Option<bool>,
    swatch: Option<[f32; 4]>,
    of: &'a str,
    note: &'a str,
    note_yields: bool,
    depth: usize,
    open: Option<bool>,
    list: bool,
    selected: bool,
    focused: bool,
    changed: bool,
    change: Change,
    dim: bool,
    trail: Option<(Icon, &'a str, &'a str)>,
    trail_waits: bool,
    does: &'a str,
    off: Option<&'a str>,
}

impl<'a> Row<'a> {
    pub(crate) fn new(id: &'a str, words: &'a str) -> Self {
        Self { id, words, focused: true, ..Self::default() }
    }

    pub(crate) fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A small picture of it in the place of its icon, when there is one.
    pub(crate) fn picture(mut self, picture: Option<TextureId>) -> Self {
        self.picture = picture;
        self
    }

    /// A tick before all else: a press anywhere on the row, or Space, is a
    /// click, which is the caller's to flip it with.
    pub(crate) fn tick(mut self, on: bool) -> Self {
        self.tick = Some(on);
        self
    }

    /// A box of a colour, as the screen shows it, before its name.
    pub(crate) fn swatch(mut self, ink: [f32; 3]) -> Self {
        self.swatch = Some([ink[0], ink[1], ink[2], 1.0]);
        self
    }

    /// Dim words after its name: whose it is, of several with that name.
    pub(crate) fn of(mut self, of: &'a str) -> Self {
        self.of = of;
        self
    }

    /// Words at its right: a count, a class.
    pub(crate) fn note(mut self, note: &'a str) -> Self {
        self.note = note;
        self
    }

    /// The note has only the room the whole name leaves, for rows that are
    /// told apart by their names.
    pub(crate) fn name_first(mut self) -> Self {
        self.note_yields = true;
        self
    }

    /// How deep it is in its tree, and whether its own rows are open
    /// (`None`: it has none).
    pub(crate) fn tree(mut self, depth: usize, open: Option<bool>) -> Self {
        (self.depth, self.open) = (depth, open);
        self
    }

    /// A list's row: no room is kept for an arrow.
    pub(crate) fn list(mut self) -> Self {
        self.list = true;
        self
    }

    /// Selected, and whether its pane has the keyboard.
    pub(crate) fn selected(mut self, selected: bool, focused: bool) -> Self {
        (self.selected, self.focused) = (selected, focused);
        self
    }

    pub(crate) fn changed(mut self, changed: bool) -> Self {
        self.changed = changed;
        self
    }

    /// It is a value set for the open level alone: its words are gold, as
    /// the field's edge is ([`legend`]).
    pub(crate) fn change(mut self, change: Change) -> Self {
        self.change = change;
        self
    }

    /// Hidden in the picture, or not of this level: its words are dim.
    pub(crate) fn dim(mut self, dim: bool) -> Self {
        self.dim = dim;
        self
    }

    /// What it is, for its tooltip.
    pub(crate) fn does(mut self, does: &'a str) -> Self {
        self.does = does;
        self
    }

    /// An icon at its right that is pressed: its name and what it does.
    pub(crate) fn trail(mut self, icon: Icon, name: &'a str, does: &'a str) -> Self {
        self.trail = Some((icon, name, does));
        self
    }

    /// The same, seen only while the pointer or the keyboard is on the row.
    pub(crate) fn trail_on_hover(mut self, icon: Icon, name: &'a str, does: &'a str) -> Self {
        self.trail_waits = true;
        self.trail(icon, name, does)
    }

    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    /// Draw it across `ui`'s width.
    pub(crate) fn show(&self, ui: &Ui) -> RowHit {
        let _off = theme::off(ui, self.off);
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0].max(size::ROW);
        let trail = if self.trail.is_some() { size::ROW } else { 0.0 };
        let on = tight(ui, || touch(ui, &label(self.words, self.id), [w - trail, size::ROW], &Tip::new(self.words, self.does).note(self.note)));
        crate::ui::interact::copy_row(ui, &[self.words]);
        let dl = theme::paint();
        fill(&dl, [x, y], [x + w, y + size::ROW], row_fill(&on, self.selected, self.focused));
        let lit = self.selected && self.focused;
        let [ink, note_ink] = inks(lit, self.dim, self.change);
        let mut hit = RowHit { clicked: on.clicked, at: on, ..RowHit::default() };
        let mut at = x + space::ICON + self.depth as f32 * size::INDENT;
        let icon_y = mid(y, size::ROW, size::ICON);
        if !self.list {
            if let Some(open) = self.open {
                icon::draw(ui, if open { Icon::Opened } else { Icon::Closed }, [at, icon_y]);
                let mouse = ui.io().mouse_pos();
                if on.clicked && !on.focused && mouse[0] < at + size::ICON {
                    hit.fold = Some(!open);
                    hit.clicked = false;
                }
                if on.key(ui, Key::RightArrow) && !open {
                    hit.fold = Some(true);
                } else if on.key(ui, Key::LeftArrow) && open {
                    hit.fold = Some(false);
                }
            }
            at += size::ARROW;
        }
        if let Some(ticked) = self.tick {
            super::button::tick_face(&dl, [at, mid(y, size::ROW, size::CHECK)], ticked, on.ease(t::DIM, t::TEXT, t::ACCENT));
            at += size::CHECK + space::ICON;
        }
        if let Some(ink) = self.swatch {
            let faint = if self.dim && !lit { 0.5 } else { 1.0 };
            let (a, b) = ([at, y + 5.0], [at + SWATCH_W, y + size::ROW - 5.0]);
            fill(&dl, a, b, theme::faded(ink, faint));
            line(&dl, a, b, t::LINE);
            at += SWATCH_W + space::ICON;
        }
        if let Some(picture) = self.picture {
            let faint = if self.dim && !lit { 0.4 } else { 1.0 };
            let a = [at, mid(y, size::ROW, PICTURE[1])];
            let b = [a[0] + PICTURE[0], a[1] + PICTURE[1]];
            ui.get_window_draw_list().add_image(picture, a, b, [0.0; 2], [1.0; 2], theme::ink([1.0, 1.0, 1.0, faint]));
            line(&dl, a, b, t::FIELD_LINE);
            at = b[0] + space::ICON;
        } else if let Some(icon) = self.icon {
            let faint = if self.dim && !lit { 0.5 } else { 1.0 };
            icon::draw_at(ui, icon, [at, icon_y], size::ICON, faint);
            at += size::ICON + space::ICON;
        } else if self.list {
            at = x + space::EDGE;
        }
        let end = x + w - trail - space::ICON;
        let shown = if self.changed { format!("{} *", self.words) } else { self.words.to_owned() };
        // The name keeps at least half of the row, or all it needs.
        let note = if self.note_yields {
            let left = (end - at - ui.calc_text_size(&shown)[0] - space::WORD).floor();
            if left < size::ROW { String::new() } else { theme::fit(ui, self.note, left) }
        } else {
            theme::fit(ui, self.note, ((end - at) * 0.5).max(0.0))
        };
        let note_w = if note.is_empty() { 0.0 } else { ui.calc_text_size(&note)[0] + space::WORD };
        // Its whole name is in its tip.
        let room = (end - note_w - at).max(0.0);
        cut_to(&shown, &theme::fit(ui, &shown, room));
        let name_w = text(ui, &dl, at, y, size::ROW, room, ink, &shown);
        let of_at = at + name_w + space::WORD;
        if !self.of.is_empty() && of_at < end - note_w {
            text(ui, &dl, of_at, y, size::ROW, end - note_w - of_at, if lit { t::ON_SELECTED_NOTE } else { t::DIM }, self.of);
        }
        text(ui, &dl, end - note_w + space::WORD, y, size::ROW, note_w, note_ink, &note);
        on.ring(ui, &dl, lit);
        hit.opened = (on.hovered && ui.is_mouse_double_clicked(MouseButton::Left) && hit.fold.is_none()) || on.key(ui, Key::Enter);
        hit.rename = on.key(ui, Key::F2);
        if let Some((icon, name, does)) = self.trail {
            ui.same_line_with_spacing(0.0, 0.0);
            let side = tight(ui, || touch(ui, &format!("##{}-trail", self.id), [size::ROW, size::ROW], &Tip::new(name, does)));
            if !self.trail_waits || on.hovered || on.focused || side.hovered || side.focused {
                icon::draw(ui, icon, [mid(side.min[0], size::ROW, size::ICON), icon_y]);
            }
            side.ring(ui, &dl, lit);
            hit.trail = side.clicked;
        }
        hit
    }
}

/// What a bar of `change`'s colour means, under a list of changes.
pub(crate) fn legend(ui: &Ui, change: Change, words: &str) {
    const BAR: [f32; 2] = [3.0, 12.0];
    let Some(colour) = change.colour() else { return };
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    let bar = [x + space::EDGE, mid(y, size::ROW, BAR[1])];
    fill(&dl, bar, [bar[0] + BAR[0], bar[1] + BAR[1]], colour);
    let at = bar[0] + BAR[0] + space::WORD;
    text(ui, &dl, at, y, size::ROW, x + ui.content_region_avail()[0] - at, t::DIM, words);
    end_at(ui, [x, y + size::ROW]);
}

/// The name of a group over its rows.
pub(crate) fn group(ui: &Ui, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let room = ui.content_region_avail()[0] - space::EDGE;
    text(ui, &theme::paint(), x + space::EDGE, y, size::ROW, room, t::DIM, words);
    end_at(ui, [x, y + size::ROW]);
}

/// The head of a list that a search made: how many it found (`9 fields
/// with`), what was asked for, strong, and a cross that puts the list
/// away. Whether it was pressed.
pub(crate) fn found(ui: &Ui, id: &str, count: &str, asked: &str) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0];
    let dl = theme::paint();
    let end = x + w - size::TOOL - space::ICON;
    let at = x + space::EDGE;
    let count_w = text(ui, &dl, at, y, size::PANE_TOOLS, end - at, t::TEXT, count);
    {
        let _bold = theme::push_bold(ui);
        let at = at + count_w + space::FIELD;
        text(ui, &dl, at, y, size::PANE_TOOLS, (end - at).max(0.0), t::TEXT, asked);
    }
    ui.set_cursor_screen_pos([end, mid(y, size::PANE_TOOLS, size::TOOL)]);
    let close = Tool::new(id, Icon::Close, "Close", "Empties the search and puts its list away").key(Bound::Own("Esc")).show(ui);
    end_at(ui, [x, y + size::PANE_TOOLS]);
    close
}

/// A table's column: its title, its width (0 takes what is left) and
/// whether its cells sit at the right, as numbers do.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Column<'a> {
    pub title: &'a str,
    pub width: f32,
    pub right: bool,
}

/// Each column's left and width across `room`.
pub(super) fn columns_at(columns: &[Column<'_>], room: f32) -> Vec<(f32, f32)> {
    let fixed: f32 = columns.iter().map(|c| c.width).sum();
    let open = columns.iter().filter(|c| c.width == 0.0).count().max(1) as f32;
    let mut x = 0.0;
    columns
        .iter()
        .map(|c| {
            let w = if c.width == 0.0 { ((room - fixed) / open).max(24.0).floor() } else { c.width };
            let at = (x, w);
            x += w;
            at
        })
        .collect()
}

/// A table's head: a column pressed is answered, to sort by. `sorted` is
/// the column it is sorted by, and whether from the top down.
pub(crate) fn table_head(ui: &Ui, id: &str, columns: &[Column<'_>], sorted: Option<(usize, bool)>) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0];
    let dl = theme::paint();
    let mut hit = None;
    fill(&dl, [x, y], [x + w, y + size::BAND], t::WINDOW);
    for (n, (c, (cx, cw))) in columns.iter().zip(columns_at(columns, w)).enumerate() {
        ui.set_cursor_screen_pos([x + cx, y]);
        let on = tight(ui, || touch(ui, &label(c.title, &format!("{id}-{n}")), [cw, size::BAND], &Tip::new(c.title, "Sorts by this column")));
        fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::BAND, t::BUTTON_PRESS));
        cell(ui, c, [on.min[0], y], cw, size::BAND, t::LABEL, c.title);
        fill(&dl, [on.max[0] - 1.0, y + 3.0], [on.max[0], on.max[1] - 3.0], t::LINE);
        if let Some((_, down)) = sorted.filter(|(by, _)| *by == n) {
            let mark = if down { Icon::Down } else { Icon::Opened };
            icon::draw_at(ui, mark, [on.max[0] - 15.0, mid(y, size::BAND, 12.0)], 12.0, 1.0);
        }
        on.ring(ui, &dl, false);
        if on.clicked {
            hit = Some(n);
        }
    }
    fill(&dl, [x, y + size::BAND - 1.0], [x + w, y + size::BAND], t::LINE);
    end_at(ui, [x, y + size::BAND]);
    hit
}

/// Column `by` of a head was pressed: from the top down, then from the
/// foot up, then the page's own order again.
pub(crate) fn sort_by(sorted: &mut Option<(usize, bool)>, by: usize) {
    *sorted = match *sorted {
        Some((was, true)) if was == by => Some((by, false)),
        Some((was, false)) if was == by => None,
        _ => Some((by, true)),
    };
}

pub(super) fn cell(ui: &Ui, c: &Column<'_>, [x, y]: [f32; 2], w: f32, h: f32, ink: [f32; 4], words: &str) {
    let room = w - 2.0 * space::FIELD;
    let shown = theme::fit(ui, words, room);
    let at = if c.right { x + w - space::FIELD - ui.calc_text_size(&shown)[0] } else { x + space::FIELD };
    text(ui, &theme::paint(), at.round(), y, h, room + 1.0, ink, &shown);
}

/// A table's row: a cell for each of `columns`.
pub(crate) fn table_row(ui: &Ui, id: &str, columns: &[Column<'_>], cells: &[&str], selected: bool, focused: bool, off: Option<&str>) -> Touch {
    table_row_with(ui, id, None, columns, cells, selected, focused, off)
}

/// The same with an icon before its first cell's words.
#[allow(clippy::too_many_arguments)]
pub(crate) fn table_row_with(
    ui: &Ui,
    id: &str,
    icon: Option<Icon>,
    columns: &[Column<'_>],
    cells: &[&str],
    selected: bool,
    focused: bool,
    off: Option<&str>,
) -> Touch {
    let _off = theme::off(ui, off);
    let words = cells.first().copied().unwrap_or("");
    let tip = Tip::new(words, cells.get(1).copied().unwrap_or(""));
    let hit = drawn_row(ui, id, &tip, columns, selected, focused, |n, [x, y], w, ink| {
        let lead = match icon.filter(|_| n == 0) {
            Some(icon) => {
                icon::draw(ui, icon, [x + space::FIELD, mid(y, size::ROW, size::ICON)]);
                size::ICON + space::FIELD
            }
            None => 0.0,
        };
        cell(ui, &columns[n], [x + lead, y], w - lead, size::ROW, ink, cells.get(n).copied().unwrap_or(""));
    });
    crate::ui::interact::copy_row(ui, cells);
    hit
}

/// A table's row whose cells the page draws, for one that holds more than
/// words. `draw` has the column, its top left, its width and the colour of
/// its words. `tip` names the row.
pub(crate) fn drawn_row(
    ui: &Ui,
    id: &str,
    tip: &Tip<'_>,
    columns: &[Column<'_>],
    selected: bool,
    focused: bool,
    mut draw: impl FnMut(usize, [f32; 2], f32, [f32; 4]),
) -> Touch {
    let w = ui.content_region_avail()[0];
    let on = tight(ui, || touch(ui, &label(tip.name, id), [w, size::ROW], &tip.key(Bound::Focused("Return"))));
    let dl = theme::paint();
    fill(&dl, on.min, on.max, row_fill(&on, selected, focused));
    let lit = selected && focused;
    for (n, (cx, cw)) in columns_at(columns, w).into_iter().enumerate() {
        let ink = match (lit, n) {
            (true, _) => t::ON_SELECTED,
            (_, 0) => t::TEXT,
            _ => t::LABEL,
        };
        draw(n, [on.min[0] + cx, on.min[1]], cw, ink);
    }
    if !lit {
        line(&dl, [on.min[0], on.max[1] - 1.0], on.max, theme::faded(t::LINE, 0.35));
    }
    on.ring(ui, &dl, lit);
    on
}

/// A table's row with a choice in one of its cells.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChoiceRow<'a> {
    pub icon: Icon,
    pub columns: &'a [Column<'a>],
    /// Its cells' words. The choice says its own.
    pub cells: &'a [&'a str],
    /// The column of the choice, never the first.
    pub at: usize,
    /// Nothing is chosen, and something should be: gold.
    pub asks: bool,
    pub selected: bool,
    pub focused: bool,
}

impl ChoiceRow<'_> {
    /// Draw it across `ui`'s width. `choice` draws the combo, so wide and in
    /// that colour ([`super::field::Combo::cell`]). What is answered is of
    /// the rest of the row.
    pub(crate) fn show(&self, ui: &Ui, id: &str, choice: impl FnOnce(f32, [f32; 4])) -> Touch {
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0];
        let places = columns_at(self.columns, w);
        let (from, wide) = places[self.at];
        let words = self.cells.first().copied().unwrap_or("");
        let part = |id: &str, a: f32, b: f32| {
            ui.set_cursor_screen_pos([x + a, y]);
            let hit = tight(ui, || touch(ui, &label(words, id), [b - a, size::ROW], &Tip::new(words, "").key(Bound::Focused("Return"))));
            crate::ui::interact::copy_row(ui, self.cells);
            hit
        };
        let mut on = part(id, 0.0, from);
        if from + wide < w {
            let end = aside(ui, || part(&format!("{id}-end"), from + wide, w));
            on.clicked |= end.clicked;
            on.pressed |= end.pressed;
            on.hovered |= end.hovered;
            on.held |= end.held;
        }
        on.max = [x + w, y + size::ROW];
        let dl = theme::paint();
        fill(&dl, on.min, on.max, row_fill(&on, self.selected, self.focused));
        let lit = self.selected && self.focused;
        let asks = if lit { t::ON_SELECTED } else { t::GOLD };
        for (n, (c, (cx, cw))) in self.columns.iter().zip(places).enumerate().filter(|(n, _)| *n != self.at) {
            let ink = match (lit, n) {
                (true, _) => t::ON_SELECTED,
                (_, 0) => t::TEXT,
                _ if self.asks => asks,
                _ => t::LABEL,
            };
            let mut lead = 0.0;
            if n == 0 {
                icon::draw(ui, self.icon, [x + space::FIELD, mid(y, size::ROW, size::ICON)]);
                lead = size::ICON + space::FIELD;
            }
            cell(ui, c, [x + cx + lead, y], cw - lead, size::ROW, ink, self.cells.get(n).copied().unwrap_or(""));
        }
        if !lit {
            line(&dl, [x, on.max[1] - 1.0], on.max, theme::faded(t::LINE, 0.35));
        }
        on.ring(ui, &dl, lit);
        ui.set_cursor_screen_pos([x + from, y]);
        let ink = if self.asks { asks } else if lit { t::ON_SELECTED } else { t::TEXT };
        tight(ui, || choice(wide, ink));
        end_at(ui, [x, y + size::ROW]);
        on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_of_one_level_is_gold_until_its_row_is_selected() {
        assert_eq!(inks(false, false, Change::Level), [t::GOLD; 2]);
        assert_eq!(inks(false, false, Change::Everywhere), [t::TEXT, t::DIM]);
        assert_eq!(inks(false, true, Change::Level), [t::DIM; 2]);
        assert_eq!(inks(true, false, Change::Level)[0], t::ON_SELECTED);
    }

    #[test]
    fn a_column_with_no_width_takes_what_is_left() {
        let c = |width| Column { title: "", width, right: false };
        assert_eq!(columns_at(&[c(50.0), c(0.0), c(30.0)], 200.0), [(0.0, 50.0), (50.0, 120.0), (170.0, 30.0)]);
    }
}
