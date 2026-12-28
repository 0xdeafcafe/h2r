//! What is wrong, as a list: a row for each finding with where it is and,
//! as a link, what puts it right; over it, how many there are of each
//! level, pressed to list them or leave them out.

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::feedback::Level;
use super::icon::{self, Icon};
use super::row::{Column, RowGrid, cell, row_fill, table_head, table_rule};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, cut_to, end_at, fill, label, line, mid, text, tight, touch};
use crate::theme;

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
        // Its name is in the tooltip. What it shows is how many.
        cut_to(name, &count.to_string());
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

const SEVERITY_WIDTH: f32 = 32.0;

/// Use the same layout for the heading and every row in the pane.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Layout {
    Problems,
    /// With how often a finding was seen and when first ([`Finding::seen`]).
    Seen,
    Menus,
    Material,
}

const FOLD_ICON: f32 = 12.0;
const FOLD_EDGE: f32 = 2.0;

const TIMES_WIDTH: f32 = 56.0;
const FIRST_WIDTH: f32 = 76.0;

/// The level, what is wrong, how often, since when, where, and the link.
fn widths(room: f32, layout: Layout) -> [f32; 6] {
    let severity = room.min(SEVERITY_WIDTH);
    let (message, location) = match layout {
        Layout::Problems => (room * 0.45, room * 0.28),
        Layout::Seen => (room * 0.45, room * 0.18),
        Layout::Menus => (room * 0.44, room * 0.25),
        Layout::Material => {
            // Keep the two fixed columns until the pane shrinks below the drawing.
            let scale = (room / 880.0).min(1.0);
            (330.0 * scale, 190.0 * scale)
        }
    };
    let message = message.floor().min(room - severity);
    // The counts are left out whole before the words get no room.
    let counts = match layout {
        Layout::Seen if room >= 4.0 * (TIMES_WIDTH + FIRST_WIDTH) => [TIMES_WIDTH, FIRST_WIDTH],
        _ => [0.0; 2],
    };
    let left = room - severity - message - counts[0] - counts[1];
    let location = location.floor().min(left);
    [severity, message, counts[0], counts[1], location, left - location]
}

fn columns(room: f32, layout: Layout) -> [Column<'static>; 6] {
    let [severity, message, times, first, location, fix] = widths(room, layout);
    [
        Column { title: "", width: severity, right: false },
        Column { title: "What is wrong", width: message, right: false },
        Column { title: "Times", width: times, right: true },
        Column { title: "First seen", width: first, right: true },
        Column { title: "Where", width: location, right: false },
        Column { title: "Put it right", width: fix, right: false },
    ]
}

/// The list's head. Sort indices address the text columns: what is wrong,
/// how often, since when, where, and the link.
pub(crate) fn head(ui: &Ui, id: &str, sorted: Option<(usize, bool)>) -> Option<usize> {
    head_for(ui, id, sorted, Layout::Problems)
}

pub(crate) fn head_for(ui: &Ui, id: &str, sorted: Option<(usize, bool)>, layout: Layout) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let columns = columns(w, layout);
    let severity = columns[0].width;
    let h = size::BAND;
    let dl = theme::paint();
    fill(&dl, [x, y], [x + w, y + h], t::WINDOW);
    fill(&dl, [x, y + h - 1.0], [x + w, y + h], t::LINE);
    let hit = if severity < w {
        table_rule(&dl, [x, y], severity, h, t::LINE);
        ui.set_cursor_screen_pos([x + severity, y]);
        // A column that is not there would take the room left over.
        let there: Vec<usize> = (1..columns.len()).filter(|n| columns[*n].width > 0.0).collect();
        let shown: Vec<Column<'_>> = there.iter().map(|n| Column { ..columns[*n] }).collect();
        let sorted = sorted.and_then(|(by, down)| Some((there.iter().position(|n| *n == by + 1)?, down)));
        table_head(ui, id, &shown, sorted).map(|n| there[n] - 1)
    } else {
        None
    };
    end_at(ui, [x, y + h]);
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
    seen: (&'a str, &'a str),
    fix: (&'a str, &'a str),
    open: Option<bool>,
    inside: bool,
    selected: bool,
    focused: bool,
}

impl<'a> Finding<'a> {
    pub(crate) fn new(id: &'a str, level: Level, what: &'a str, place: &'a str) -> Self {
        Self { id, level, what, place, does: "", seen: ("", ""), fix: ("", ""), open: None, inside: false, selected: false, focused: false }
    }

    /// More of it, for its tooltip.
    pub(crate) fn does(mut self, does: &'a str) -> Self {
        self.does = does;
        self
    }

    /// How often it was seen, and when first. [`Layout::Seen`] has the
    /// columns.
    pub(crate) fn seen(mut self, times: &'a str, first: &'a str) -> Self {
        self.seen = (times, first);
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
        self.show_in(ui, Layout::Problems)
    }

    pub(crate) fn show_in(&self, ui: &Ui, layout: Layout) -> (Option<FindingHit>, Touch) {
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0].max(1.0);
        let columns = columns(w, layout);
        let [severity, message, times, first, location, fix_w] = columns.each_ref().map(|c| c.width);
        let what = x + severity;
        let counts = what + message;
        let place = counts + times + first;
        let from = place + location;
        let edge = space::edge();
        let h = size::ROW;
        let grid = RowGrid {
            level: usize::from(self.inside),
            left: x,
            branch: false,
            arrow: x + FOLD_EDGE,
            icon: if self.open.is_some() { x + severity - size::ICON - FOLD_EDGE } else { mid(x, severity, size::ICON) },
            name: what + edge + if self.inside { size::INDENT } else { 0.0 },
            value: place + edge,
            action: from,
            end: x + w - edge,
        };
        super::audit::row(ui, self.id, grid, y, h);
        let lit = self.selected && self.focused;
        let dl = theme::paint();
        let tip = Tip::new(self.what, self.does).note(self.place).key(Bound::Focused("Return"));
        let on = tight(ui, || touch(ui, &label(self.what, self.id), [from - x, h], &tip));
        fill(&dl, on.min, on.max, row_fill(&on, self.selected, self.focused));
        if severity >= SEVERITY_WIDTH {
            icon::draw(ui, self.level.icon(), [grid.icon, mid(y, h, size::ICON)]);
        }
        let mut hit = None;
        if let Some(open) = self.open {
            if severity >= SEVERITY_WIDTH {
                let icon = if open { Icon::Opened } else { Icon::Closed };
                icon::draw_at(ui, icon, [grid.arrow, mid(y, h, FOLD_ICON)], FOLD_ICON, 1.0);
            }
            if on.clicked && !on.focused {
                hit = Some(FindingHit::Fold(!open));
            } else if on.key(ui, Key::RightArrow) && !open {
                hit = Some(FindingHit::Fold(true));
            } else if on.key(ui, Key::LeftArrow) && open {
                hit = Some(FindingHit::Fold(false));
            }
        }
        let ink = |ink| if lit { t::ON_SELECTED } else { ink };
        text(ui, &dl, grid.name, y, h, counts - edge - grid.name, ink(t::TEXT), self.what);
        if times > 0.0 {
            cell(ui, &columns[2], [counts, y], times, h, ink(t::LABEL), self.seen.0);
            cell(ui, &columns[3], [counts + times, y], first, h, ink(t::LABEL), self.seen.1);
        }
        cell(ui, &columns[4], [place, y], location, h, ink(t::LABEL), self.place);
        on.ring(ui, &dl, lit);

        let end = [x + w, y + h];
        if self.fix.0.is_empty() || fix_w <= 0.0 {
            fill(&dl, [from, y], end, if self.selected { row_fill(&on, true, self.focused) } else { theme::FLAT_BUTTON });
        } else {
            ui.set_cursor_screen_pos([from, y]);
            let link = tight(ui, || touch(ui, &label(self.fix.0, &format!("{}-fix", self.id)), [fix_w, h], &Tip::new(self.fix.0, self.fix.1)));
            fill(&dl, link.min, link.max, row_fill(&link, self.selected, self.focused));
            cell(ui, &columns[5], [from, y], fix_w, h, ink(t::LINK), self.fix.0);
            link.ring(ui, &dl, lit);
            if link.clicked {
                hit = Some(FindingHit::Fix);
            }
        }
        for (start, width) in [(x, severity), (what, message), (counts, times), (counts + times, first), (place, location)] {
            if width > 0.0 && start + width < end[0] {
                table_rule(&dl, [start, y], width, h, t::CELL_LINE);
            }
        }
        let opened = (on.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || on.key(ui, Key::Enter);
        if self.open.is_none() && opened {
            hit = Some(FindingHit::Open);
        } else if self.open.is_none() && (on.clicked || (on.focused && (ui.is_key_pressed(Key::DownArrow) || ui.is_key_pressed(Key::UpArrow)))) {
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
    fn severity_has_its_own_column_and_the_action_takes_the_remainder() {
        assert_eq!(widths(800.0, Layout::Problems), [32.0, 360.0, 0.0, 0.0, 224.0, 184.0]);
        assert_eq!(widths(800.0, Layout::Seen), [32.0, 360.0, 56.0, 76.0, 144.0, 132.0]);
        assert_eq!(widths(400.0, Layout::Seen)[2..4], [0.0, 0.0]);
        assert_eq!(widths(880.0, Layout::Material), [32.0, 330.0, 0.0, 0.0, 190.0, 328.0]);
        assert_eq!(widths(800.0, Layout::Menus), [32.0, 352.0, 0.0, 0.0, 200.0, 216.0]);
        for room in [1.0, 32.0, 100.0, 300.0, 1600.0] {
            for layout in [Layout::Problems, Layout::Seen, Layout::Material, Layout::Menus] {
                let columns = widths(room, layout);
                assert_eq!(columns.iter().sum::<f32>(), room);
                assert!(columns.iter().all(|&width| width >= 0.0));
            }
        }
    }
}
