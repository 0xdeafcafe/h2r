//! The Levels view: the game against the package, level by level: what a
//! level gets, and what it does not and why.

use std::sync::Arc;

use super::command::Ask;
use super::parts::{NONE, Pack, act, counted};
use super::table::{Group, Line, Look, Sort, Table, fits, turned};
use crate::app::changes_disc::{DiscView, MapDiff};
use crate::app::changes_rows::RowKey;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Column;
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

const COLUMNS: [Column<'static>; 4] = [
    Column { title: "Change", width: 0.0, right: false },
    Column { title: "Game", width: size::DIALOG_LABEL, right: false },
    Column { title: "Package", width: size::DIALOG_LABEL, right: false },
    Column { title: "Skipped because", width: size::FORM_LABEL_W, right: false },
];
const FITS: [(f32, &[usize]); 2] = [(size::DIALOG_CREATION, &[0, 1, 2, 3]), (0.0, &[0, 2, 3])];

type Of = (Arc<Result<DiscView, String>>, String, Sort);

#[derive(Default)]
pub(super) struct Levels {
    table: Table,
    groups: Vec<Group<RowKey>>,
    of: Option<Of>,
    sort: Sort,
}

/// The rows of a level: what it gets, then what it skips.
fn lines(m: &MapDiff) -> Vec<Line<RowKey>> {
    let mut out: Vec<Line<RowKey>> = Vec::new();
    let mut add = |key: RowKey, icon: Icon, words: String, game: Option<String>, own: String, why: String| {
        let id = format!("changes-level-{}-{}", m.map, out.len());
        out.push(Line { key, id, icon, cells: vec![words, game.unwrap_or_else(|| NONE.into()), own, why] });
    };
    for f in &m.fields {
        let (game, own) = f.values();
        add(RowKey::Patch(f.patch.clone()), Icon::Done, format!("{} \u{203a} {}", f.name, f.field()), game, own, String::new());
    }
    for o in &m.others {
        let key = o.patch.clone().map_or_else(|| RowKey::Item(o.name.clone()), RowKey::Patch);
        add(key, Icon::Done, o.name.clone(), None, o.what.clone(), String::new());
    }
    for s in &m.skipped {
        add(RowKey::Patch(s.patch.clone()), Icon::Warning, s.name.clone(), None, s.what.clone(), s.why.clone());
    }
    out
}

/// A band for each level of `view` with `find` in its name or its rows. The
/// one that is `loaded` is open at first, or else the first.
fn groups(view: &DiscView, find: &str, sort: Sort, loaded: Option<&str>, name: impl Fn(&str) -> String) -> Vec<Group<RowKey>> {
    let needle = find.trim().to_lowercase();
    let first = loaded.filter(|l| view.maps.iter().any(|m| m.map == *l)).or(view.maps.first().map(|m| m.map.as_str())).map(str::to_owned);
    let mut out = Vec::new();
    for m in &view.maps {
        let words = name(&m.map);
        let mut lines = lines(m);
        if ![&words, &m.map].iter().any(|w| w.to_lowercase().contains(&needle)) {
            lines.retain(|l| l.cells.iter().any(|c| c.to_lowercase().contains(&needle)));
        }
        if lines.is_empty() {
            continue;
        }
        let skipped = lines.iter().filter(|l| !l.cells[3].is_empty()).count();
        let mut note = (lines.len() - skipped).to_string();
        if skipped > 0 {
            note.push_str(&format!(", {skipped} skipped"));
        }
        if let Some((by, down)) = sort {
            lines.sort_by(|a, b| {
                let order = a.cells[by].to_lowercase().cmp(&b.cells[by].to_lowercase());
                if down { order } else { order.reverse() }
            });
        }
        let shut = needle.is_empty() && first.as_deref() != Some(m.map.as_str());
        out.push(Group { key: m.map.clone(), words, note, shut, switch: None, lines });
    }
    out
}

impl Levels {
    pub(super) fn read(&mut self, cx: &mut Cx<'_, '_>) {
        let view = cx.app.changes_disc();
        let find = &cx.app.changes_page.find;
        if self.of.as_ref().is_some_and(|of| Arc::ptr_eq(&of.0, &view) && of.1 == *find && of.2 == self.sort) {
            return;
        }
        self.groups = match &*view {
            Ok(view) => groups(view, find, self.sort, cx.app.loaded_map(), |map| cx.app.name_of_map(map)),
            Err(_) => Vec::new(),
        };
        self.of = Some((view, find.clone(), self.sort));
    }

    pub(super) fn keys(&self) -> Vec<RowKey> {
        self.table.keys(&self.groups)
    }

    pub(super) fn count(&self) -> usize {
        self.groups.len()
    }

    pub(super) fn go(&mut self) {
        self.table.go = true;
    }

    /// What is said over the list.
    pub(super) fn says(&self) -> Vec<(Level, String)> {
        let mut out = Vec::new();
        let Some((view, ..)) = &self.of else { return out };
        match &**view {
            Err(why) => out.push((Level::Error, why.clone())),
            Ok(view) => {
                out.extend(view.errors.iter().map(|why| (Level::Error, why.clone())));
                if !view.tree {
                    let known = if cfg!(feature = "native") { "The game's tags are not read yet" } else { "A page does not read what every level holds" };
                    out.push((Level::Info, format!("{known}, so only the levels that are known are listed")));
                }
                if view.off > 0 {
                    let are = if view.off == 1 { "is off and does" } else { "are off and do" };
                    out.push((Level::Info, format!("{} {are} nothing on any level", counted(view.off, "change"))));
                }
            }
        }
        out
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, pack: &Pack, room: [f32; 2]) -> Option<Ask> {
        if self.groups.is_empty() {
            return nothing(cx, pack, room);
        }
        let cells = fits(&FITS, room[0]);
        let columns: Vec<Column<'_>> = cells.iter().map(|c| COLUMNS[*c]).collect();
        let sorted = self.sort.and_then(|(by, down)| cells.iter().position(|c| *c == by).map(|n| (n, down)));
        let look = Look { actions: false, id: "changes-levels", size: room, columns: &columns, cells, sorted };
        let all = self.keys();
        let lead = cx.app.changes_page.reached().cloned();
        let hit = self.table.draw(
            cx,
            &look,
            &self.groups,
            lead.as_ref(),
            |_| None,
            |app, key| app.changes_page.is_picked(key),
            |cx, on, line, ring| act(cx, on, &line.id, &line.key, &all, ring),
        );
        if let Some(n) = hit.sort {
            self.sort = turned(self.sort, cells[n]);
            self.go();
        }
        hit.ask
    }
}

fn nothing(cx: &mut Cx<'_, '_>, pack: &Pack, room: [f32; 2]) -> Option<Ask> {
    if cx.app.changes_reading() {
        feedback::quiet(cx.ui, super::rows::READING, room);
        return None;
    }
    if cx.app.changes_page.find.trim().is_empty() {
        let hint = if pack.changes == 0 { "Nothing is saved in it yet" } else { "Everything in it is off, or for a level that is not here" };
        feedback::empty(cx.ui, "changes-no-level", Icon::Level, "It changes no level", hint, None, room);
        return None;
    }
    let act = Some(("Show everything", "Empties the search"));
    if feedback::empty(cx.ui, "changes-everything", Icon::Search, "No level here fits", "Try a level, a tag, a field or a value", act, room) {
        cx.app.changes_page.find.clear();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::changes_disc::{OtherDiff, SkippedDiff};

    fn view() -> DiscView {
        let other = |name: &str| OtherDiff { name: name.into(), what: "sound".into(), patch: None };
        let skipped = SkippedDiff { name: "sky".into(), what: "Fog".into(), patch: "p-1".into(), why: "it has another value".into() };
        let maps = vec![
            MapDiff { map: "ascension".into(), others: vec![other("wind")], ..MapDiff::default() },
            MapDiff { map: "lockout".into(), others: vec![other("wind"), other("ice")], skipped: vec![skipped], ..MapDiff::default() },
        ];
        DiscView { maps, tree: true, ..DiscView::default() }
    }

    #[test]
    fn the_level_that_is_open_is_unfolded_and_says_what_it_skips() {
        let made = |find: &str, loaded: Option<&str>| groups(&view(), find, None, loaded, str::to_uppercase);
        let open = |all: &[Group<RowKey>]| all.iter().filter(|g| !g.shut).map(|g| g.words.clone()).collect::<Vec<_>>();
        assert_eq!(open(&made("", Some("lockout"))), ["LOCKOUT"]);
        assert_eq!(open(&made("", Some("temple"))), ["ASCENSION"], "one it does not reach opens the first");
        assert_eq!(made("", None)[1].note, "2, 1 skipped");
        let found = made("another value", None);
        assert_eq!(found.iter().map(|g| (g.words.as_str(), g.shut, g.lines.len())).collect::<Vec<_>>(), [("LOCKOUT", false, 1)]);
        assert_eq!(made("lock", None)[0].lines.len(), 3, "a level's own name keeps all of it");
    }
}
