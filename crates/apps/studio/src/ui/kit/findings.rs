//! What is wrong, as a list: a row for each finding with where it is and,
//! as a link, what puts it right; over it, how many there are of each
//! level, pressed to list them or leave them out.

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::feedback::Level;
use super::icon::{self, Icon};
use super::row::{Column, cell, row_fill, table_head};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, label, line, mid, text, tight, touch};
use crate::theme;

/// The room before the first column: the level's icon.
const LEAD: f32 = size::ICON + 2.0 * space::FIELD;

/// What a level's findings are called.
fn many(level: Level) -> &'static str {
    match level {
        Level::Error => "Errors",
        Level::Warning => "Warnings",
        Level::Info => "Notes",
        Level::Done => "Passed",
    }
}

fn count_width(ui: &Ui, count: usize) -> f32 {
    (2.0 * space::WORD + size::ICON + space::ICON + ui.calc_text_size(count.to_string())[0]).ceil()
}

/// How wide [`levels`] is.
pub(crate) fn levels_width(ui: &Ui, all: &[(Level, usize, bool)]) -> f32 {
    all.iter().map(|(_, count, _)| count_width(ui, *count)).sum()
}

/// Each level, how many findings it has and whether they are listed. The
/// one pressed.
pub(crate) fn levels(ui: &Ui, id: &str, all: &[(Level, usize, bool)]) -> Option<usize> {
    let mut hit = None;
    for (n, (level, count, listed)) in all.iter().enumerate() {
        if n > 0 {
            ui.same_line_with_spacing(0.0, 0.0);
        }
        let name = many(*level);
        let does = if *listed { "Listed. Press to leave them out" } else { "Left out. Press to list them" };
        let on = touch(ui, &label(name, &format!("{id}-{n}")), [count_width(ui, *count), size::FIELD], &Tip::new(name, does));
        let dl = theme::paint();
        fill(&dl, on.min, on.max, if *listed { t::PANE } else { on.ease(t::FIELD, t::FIELD_HOVER, t::BUTTON_PRESS) });
        line(&dl, on.min, on.max, if *listed { t::LINK } else { t::FIELD_LINE });
        icon::draw(ui, level.icon(), [on.min[0] + space::WORD, mid(on.min[1], size::FIELD, size::ICON)]);
        let at = on.min[0] + space::WORD + size::ICON + space::ICON;
        text(ui, &dl, at, on.min[1], size::FIELD, on.max[0] - at, if *listed { t::TEXT } else { t::LABEL }, &count.to_string());
        on.ring(ui, &dl, false);
        if on.clicked {
            hit = Some(n);
        }
    }
    hit
}

/// The columns' widths across `room`: what is wrong takes what is left.
fn widths(room: f32) -> [f32; 3] {
    let place = (room * 0.24).clamp(90.0, 220.0).floor();
    let fix = (room * 0.22).clamp(90.0, 220.0).floor();
    [(room - place - fix).max(24.0), place, fix]
}

fn columns(room: f32) -> [Column<'static>; 3] {
    let [what, place, fix] = widths(room);
    [("What is wrong", what), ("Where", place), ("Put it right", fix)].map(|(title, width)| Column { title, width, right: false })
}

/// The list's head. The column pressed, to sort by; `sorted` as for
/// [`table_head`].
pub(crate) fn head(ui: &Ui, id: &str, sorted: Option<(usize, bool)>) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let room = ui.content_region_avail()[0] - LEAD;
    let dl = theme::paint();
    fill(&dl, [x, y], [x + LEAD, y + size::BAND], t::WINDOW);
    fill(&dl, [x, y + size::BAND - 1.0], [x + LEAD, y + size::BAND], t::LINE);
    ui.set_cursor_screen_pos([x + LEAD, y]);
    let hit = table_head(ui, id, &columns(room), sorted);
    end_at(ui, [x, y + size::BAND]);
    hit
}

/// What was done to a [`Finding`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FindingHit {
    Pick,
    /// A double click, or Return: go to it.
    Open,
    /// Its link was pressed.
    Fix,
    /// Fold or open what is under it to this.
    Fold(bool),
}

/// A row of the list.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Finding<'a> {
    id: &'a str,
    level: Level,
    what: &'a str,
    place: &'a str,
    does: &'a str,
    fix: (&'a str, &'a str),
    open: Option<bool>,
    inside: bool,
    selected: bool,
    focused: bool,
}

impl<'a> Finding<'a> {
    pub(crate) fn new(id: &'a str, level: Level, what: &'a str, place: &'a str) -> Self {
        Self { id, level, what, place, does: "", fix: ("", ""), open: None, inside: false, selected: false, focused: false }
    }

    /// More of it, for its tooltip.
    pub(crate) fn does(mut self, does: &'a str) -> Self {
        self.does = does;
        self
    }

    /// The link that puts it right, and what it does. "" for none.
    pub(crate) fn fix(mut self, words: &'a str, does: &'a str) -> Self {
        self.fix = (words, does);
        self
    }

    /// It stands for several, and whether they show under it.
    pub(crate) fn fold(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }

    /// It is one of those.
    pub(crate) fn inside(mut self, inside: bool) -> Self {
        self.inside = inside;
        self
    }

    /// Selected, and whether its pane has the keyboard.
    pub(crate) fn selected(mut self, selected: bool, focused: bool) -> Self {
        (self.selected, self.focused) = (selected, focused);
        self
    }

    /// Draw it across `ui`'s width. The touch is the row's, for its menu.
    pub(crate) fn show(&self, ui: &Ui) -> (Option<FindingHit>, Touch) {
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0];
        let [what_w, place_w, fix_w] = widths(w - LEAD);
        let lit = self.selected && self.focused;
        let dl = theme::paint();
        let tip = Tip::new(self.what, self.does).note(self.place).key(Bound::Own("Return"));
        let on = tight(ui, || touch(ui, &label(self.what, self.id), [LEAD + what_w + place_w, size::ROW], &tip));
        fill(&dl, on.min, on.max, row_fill(&on, self.selected, self.focused));
        icon::draw(ui, self.level.icon(), [x + space::FIELD, mid(y, size::ROW, size::ICON)]);
        let mut hit = None;
        let mut lead = if self.inside { size::INDENT } else { 0.0 };
        if let Some(open) = self.open {
            let at = x + LEAD + space::ICON;
            icon::draw(ui, if open { Icon::Opened } else { Icon::Closed }, [at, mid(y, size::ROW, size::ICON)]);
            lead += size::ICON;
            if on.clicked && !on.focused {
                hit = Some(FindingHit::Fold(!open));
            } else if on.key(ui, Key::RightArrow) && !open {
                hit = Some(FindingHit::Fold(true));
            } else if on.key(ui, Key::LeftArrow) && open {
                hit = Some(FindingHit::Fold(false));
            }
        }
        let ink = |ink| if lit { t::ON_SELECTED } else { ink };
        let columns = columns(w - LEAD);
        cell(ui, &columns[0], [x + LEAD + lead, y], what_w - lead, size::ROW, ink(t::TEXT), self.what);
        cell(ui, &columns[1], [x + LEAD + what_w, y], place_w, size::ROW, ink(t::LABEL), self.place);
        on.ring(ui, &dl, lit);

        let from = x + LEAD + what_w + place_w;
        let end = [x + w, y + size::ROW];
        if self.fix.0.is_empty() {
            fill(&dl, [from, y], end, if self.selected { row_fill(&on, true, self.focused) } else { theme::FLAT_BUTTON });
        } else {
            ui.set_cursor_screen_pos([from, y]);
            let link = tight(ui, || touch(ui, &label(self.fix.0, &format!("{}-fix", self.id)), [fix_w, size::ROW], &Tip::new(self.fix.0, self.fix.1)));
            fill(&dl, link.min, link.max, row_fill(&link, self.selected, self.focused));
            cell(ui, &columns[2], [from, y], fix_w, size::ROW, ink(t::LINK), self.fix.0);
            link.ring(ui, &dl, lit);
            if link.clicked {
                hit = Some(FindingHit::Fix);
            }
        }
        if !lit {
            line(&dl, [x, end[1] - 1.0], end, theme::faded(t::LINE, 0.35));
        }
        let opened = (on.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || on.key(ui, Key::Enter);
        if self.open.is_none() && opened {
            hit = Some(FindingHit::Open);
        } else if self.open.is_none() && on.clicked {
            hit = Some(FindingHit::Pick);
        } else if let Some(open) = self.open
            && on.key(ui, Key::Enter)
        {
            hit = Some(FindingHit::Fold(!open));
        }
        end_at(ui, [x, end[1]]);
        (hit, on)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_wrong_takes_what_the_other_columns_leave() {
        for room in [300.0, 800.0, 1600.0] {
            let [what, place, fix] = widths(room);
            assert_eq!(what + place + fix, room);
            assert!(what >= place && what >= fix, "{room}: {what} {place} {fix}");
        }
    }
}
