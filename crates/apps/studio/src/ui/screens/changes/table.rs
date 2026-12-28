//! The table of each of the page's views: a head that sorts it, a band over
//! each group, and the rows in sight.

use std::collections::BTreeSet;

use dear_imgui_rs::StyleVar;

use super::command::Ask;
use super::parts::{Ring, Sight};
use crate::app::App;
use crate::app::changes_rows::RowKey;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::row::{self, Column};
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::Touch;
use crate::ui::shell::Cx;

/// The column a table is sorted by, and whether from the top down.
pub(super) type Sort = Option<(usize, bool)>;

/// The next order when the head of column `n` is pressed: down, up, then
/// none.
pub(super) fn turned(sort: Sort, n: usize) -> Sort {
    match sort {
        Some((by, true)) if by == n => Some((n, false)),
        Some((by, false)) if by == n => None,
        _ => Some((n, true)),
    }
}

/// The columns there is room for: the first of `sets` that takes no more.
pub(super) fn fits(sets: &[(f32, &'static [usize])], room: f32) -> &'static [usize] {
    sets.iter().find(|(from, _)| room >= *from).map_or(&[0], |f| f.1)
}

/// A row. A change has one for each field it sets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Line<K> {
    pub key: K,
    pub id: String,
    pub icon: Icon,
    pub cells: Vec<String>,
}

/// Rows under a band. One with no words has no band.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Group<K> {
    /// What it stays folded by.
    pub key: String,
    pub words: String,
    pub note: String,
    /// It is folded until it is opened.
    pub shut: bool,
    /// The changes its switch turns, and whether any of them is on.
    pub switch: Option<(bool, Vec<RowKey>)>,
    pub lines: Vec<Line<K>>,
}

impl<K> Group<K> {
    pub(super) fn plain(lines: Vec<Line<K>>) -> Self {
        Self { key: String::new(), words: String::new(), note: String::new(), shut: false, switch: None, lines }
    }
}

/// What a table is drawn with.
pub(super) struct Look<'a> {
    /// Its window's id, and what its parts' ids start with.
    pub id: &'static str,
    pub size: [f32; 2],
    pub actions: bool,
    pub columns: &'a [Column<'a>],
    /// The cells of a line its columns show.
    pub cells: &'a [usize],
    pub sorted: Sort,
}

/// What was pressed.
#[derive(Debug, Default)]
pub(super) struct Hit {
    /// The column whose head was.
    pub sort: Option<usize>,
    pub ask: Option<Ask>,
}

/// What a table keeps between frames.
#[derive(Default)]
pub(super) struct Table {
    ring: Ring,
    /// The groups that are not as they start.
    turned: BTreeSet<String>,
    /// The lead is to be brought in sight, once it is known where it is.
    pub(super) go: bool,
}

impl Table {
    pub(super) fn open<K>(&self, group: &Group<K>) -> bool {
        group.words.is_empty() || group.shut == self.turned.contains(&group.key)
    }

    fn turn(&mut self, key: &str) {
        if !self.turned.remove(key) {
            self.turned.insert(key.to_owned());
        }
    }

    /// The rows that show, one for each change.
    pub(super) fn keys<K: Clone + Ord>(&self, groups: &[Group<K>]) -> Vec<K> {
        let mut seen = BTreeSet::new();
        let lines = groups.iter().filter(|g| self.open(g)).flat_map(|g| &g.lines);
        lines.filter(|l| seen.insert(&l.key)).map(|l| l.key.clone()).collect()
    }

    /// Draw `groups`. `first` draws what stands over them in the list, `is`
    /// says what is picked, and `act` what a press on a row asks.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw<K: PartialEq>(
        &mut self,
        cx: &mut Cx<'_, '_>,
        look: &Look<'_>,
        groups: &[Group<K>],
        lead: Option<&K>,
        first: impl FnOnce(&mut Cx<'_, '_>) -> Option<Ask>,
        is: impl Fn(&App, &K) -> bool,
        mut act: impl FnMut(&mut Cx<'_, '_>, &Touch, &Line<K>, &mut Ring) -> Option<Ask>,
    ) -> Hit {
        let ui = cx.ui;
        let mut hit = Hit::default();
        let w = look.size[0];
        // Something asked for the lead: its group opens for it.
        if self.go
            && let Some(lead) = lead
            && let Some(group) = groups.iter().find(|g| g.lines.iter().any(|l| l.key == *lead))
            && !self.open(group)
        {
            self.turn(&group.key);
        }
        let rows = row::Rows::default().table(w);
        let rows = if look.actions { rows.actions() } else { rows };
        let rows = if groups.iter().any(|g| !g.words.is_empty()) { rows.grouped() } else { rows };
        let mut dock = Dock::new(ui, Area::here(ui, look.size));
        hit.sort = dock.top(size::BAND, |_| rows.within(ui, || row::table_head(ui, look.id, look.columns, look.sorted))).flatten();
        dock.fill(|area| rows.scroll(ui, &format!("##{}", look.id), area.size(), || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            hit.ask = first(cx);
            let sight = Sight::of(ui);
            for (n, group) in groups.iter().enumerate() {
                if !group.words.is_empty() && sight.has(ui, size::row()) {
                    hit.ask = self.band(cx, look.id, n, group).or(hit.ask.take());
                }
                if !self.open(group) {
                    continue;
                }
                for line in &group.lines {
                    if self.go && lead == Some(&line.key) {
                        self.go = false;
                        sight.bring(ui, size::row());
                    }
                    if !sight.has(ui, size::row()) {
                        continue;
                    }
                    let cells: Vec<&str> = look.cells.iter().map(|c| line.cells.get(*c).map_or("", String::as_str)).collect();
                    let picked = is(cx.app, &line.key);
                    let on = row::table_row_with(ui, &line.id, Some(line.icon), look.columns, &cells, picked, cx.focused, None);
                    hit.ask = act(cx, &on, line, &mut self.ring).or(hit.ask.take());
                }
            }
            self.go = false;
        }));
        hit
    }

    /// The band over a group, with the switch of its changes.
    fn band<K>(&mut self, cx: &mut Cx<'_, '_>, id: &str, n: usize, group: &Group<K>) -> Option<Ask> {
        let ui = cx.ui;
        let id = format!("{id}-group-{n}");
        let open = self.open(group);
        let mut row = row::Row::new(&id, &group.words).tree(0, Some(open))
            .icon(Icon::Folder).note(&group.note).does("Folds and opens the group");
        if let Some((on, _)) = &group.switch {
            row = if *on {
                row.eye(true, "Turn them off", "Keeps these changes and leaves them out of the game")
            } else {
                row.eye(false, "Turn them on", "The game uses these changes again")
            };
        }
        let hit = row.show(ui);
        if hit.clicked || hit.fold.is_some() || (!open && crate::ui::kit::drag::sprung(ui, &hit.at)) {
            self.turn(&group.key);
        }
        if hit.trail {
            return group.switch.as_ref().map(|(on, keys)| Ask::Turn(keys.clone(), !on));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(key: &str, shut: bool, lines: &[u8]) -> Group<u8> {
        let line = |k: &u8| Line { key: *k, id: String::new(), icon: Icon::Label, cells: Vec::new() };
        Group { key: key.into(), words: key.into(), shut, ..Group::plain(lines.iter().map(line).collect()) }
    }

    #[test]
    fn a_head_pressed_three_times_is_as_it_was() {
        let once = turned(None, 2);
        assert_eq!(once, Some((2, true)));
        assert_eq!(turned(once, 2), Some((2, false)));
        assert_eq!(turned(turned(once, 2), 2), None);
        assert_eq!(turned(once, 1), Some((1, true)));
    }

    #[test]
    fn a_folded_group_leaves_its_rows_out_and_a_change_counts_once() {
        let mut table = Table::default();
        let groups = [group("a", false, &[1, 1, 2]), group("b", true, &[3])];
        assert_eq!(table.keys(&groups), [1, 2]);
        table.turn("b");
        table.turn("a");
        assert_eq!(table.keys(&groups), [3]);
        assert_eq!(table.keys(&[Group::plain(groups[0].lines.clone())]), [1, 2], "with no band there is nothing to fold");
    }
}
