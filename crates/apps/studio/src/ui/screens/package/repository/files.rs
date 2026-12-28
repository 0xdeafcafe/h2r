//! The files that changed since the last commit: those in the next one, and
//! those that are not. One changed again after it was put in is in both.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::json;
use studio_proto::method as m;
use workspace::history::{Change, Entry, Status};

use super::{call, counted, edit};
use crate::app::App;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Pad};
use crate::ui::kit::lines::{self, Pick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::selection::{self, Drag, Sweep};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;

pub(super) const STAGE: (Icon, &str, &str) = (Icon::Add, "Put in", "Puts the file in the next commit, as it is now");
pub(super) const UNSTAGE: (Icon, &str, &str) = (Icon::Remove, "Take out", "Takes the file out of the next commit. The change stays");

/// Which of the two a change is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Side {
    Staged,
    Working,
}

impl Side {
    const ALL: [Side; 2] = [Side::Staged, Side::Working];

    fn of(self, e: &Entry) -> Option<Change> {
        match self {
            Side::Staged => e.staged,
            Side::Working => e.unstaged,
        }
    }

    /// Its id, its words and what it is.
    fn says(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Side::Staged => ("staged", "In the next commit", "As they were when they were put in, against the last commit"),
            Side::Working => ("working", "Not in it", "The files as they are, against what is in the next commit"),
        }
    }
}

/// A row: a side with how many it has, or one of its files.
enum At {
    Side(Side, usize, bool),
    File(Side, usize),
}

type File = (String, Side);

#[derive(Default)]
pub(super) struct Files {
    /// The sides folded away.
    shut: [bool; 2],
    go: bool,
    pick: Pick,
    /// The file the picked lines are of.
    of: Option<(String, bool)>,
    /// The project the box and its picks belong to.
    root: Option<PathBuf>,
    many: BTreeSet<File>,
    sweep: Option<Drag<BTreeSet<File>>>,
}

fn word(c: Change) -> (&'static str, Icon) {
    match c {
        Change::Added | Change::Untracked => ("new", Icon::New),
        Change::Modified => ("changed", Icon::Text),
        Change::Deleted => ("deleted", Icon::Delete),
        Change::Renamed => ("renamed", Icon::Label),
        Change::Conflicted => ("in conflict", Icon::Warning),
        Change::Other => ("another kind", Icon::Text),
    }
}

/// The file whose change is shown, while it still is one.
pub(super) fn picked(app: &App) -> Option<(String, Side)> {
    let d = app.history.diff.as_ref()?;
    let side = if d.staged { Side::Staged } else { Side::Working };
    let status = app.history.status.as_ref()?;
    let here = status.entries.iter().any(|e| e.path == d.path && side.of(e).is_some());
    here.then(|| (d.path.clone(), side))
}

/// Puts a file in the next commit, or takes it out.
pub(super) fn turn(cx: &mut Cx<'_, '_>, path: &str, side: Side) {
    turn_set(cx, vec![path.to_owned()], path, side);
}

fn turn_set(cx: &mut Cx<'_, '_>, paths: Vec<String>, lead: &str, side: Side) {
    let method = if side == Side::Staged { m::HISTORY_UNSTAGE } else { m::HISTORY_STAGE };
    edit(cx, method, json!({"paths": paths}));
    show(cx, lead, if side == Side::Staged { Side::Working } else { Side::Staged });
}

fn show(cx: &mut Cx<'_, '_>, path: &str, side: Side) {
    call(cx, m::HISTORY_DIFF, json!({"path": path, "staged": side == Side::Staged}));
}

/// Why `path` can't be put back: the last commit has nothing of it.
pub(super) fn why_kept(status: &Status, path: &str) -> Option<&'static str> {
    let e = status.entries.iter().find(|e| e.path == path)?;
    (e.unstaged == Some(Change::Untracked) && e.staged.is_none()).then_some("The file is new: there is nothing to put back")
}

impl Files {
    pub(super) fn follow_project(&mut self, app: &App) {
        if self.root != app.history.root {
            self.root.clone_from(&app.history.root);
            self.many.clear();
            self.sweep = None;
        }
        self.many.retain(|(path, side)| has(app, path, *side));
    }

    /// One index edit can move any number of files in the same direction.
    pub(super) fn batch(&self, app: &App) -> Result<(Side, Vec<String>, String), &'static str> {
        let picked = picked(app);
        let files = if self.many.is_empty() || self.root != app.history.root {
            picked.iter().cloned().collect::<Vec<_>>()
        } else {
            self.many.iter().filter(|(path, side)| has(app, path, *side)).cloned().collect()
        };
        let (lead, side) = files.first().ok_or("Pick a file first")?;
        if files.iter().any(|(_, file_side)| file_side != side) {
            return Err("Pick changes on one side at a time");
        }
        let lead = picked.as_ref().filter(|p| files.contains(p)).map_or(lead, |(path, _)| path);
        Ok((*side, files.iter().map(|(path, _)| path.clone()).collect(), lead.clone()))
    }

    pub(super) fn turn_batch(&self, cx: &mut Cx<'_, '_>) {
        match self.batch(cx.app) {
            Ok((side, paths, lead)) => turn_set(cx, paths, &lead, side),
            Err(why) => cx.app.info(why),
        }
    }

    pub(super) fn several(&self) -> bool {
        self.many.len() > 1
    }

    pub(super) fn escape(&mut self) -> bool {
        if self.many.is_empty() || self.sweep.is_some() {
            return false;
        }
        self.many.clear();
        true
    }

    fn rows(&self, status: &Status) -> Vec<At> {
        let mut rows = Vec::new();
        for (n, side) in Side::ALL.into_iter().enumerate() {
            let of: Vec<usize> = status.entries.iter().enumerate().filter(|(_, e)| side.of(e).is_some()).map(|(n, _)| n).collect();
            if !of.is_empty() {
                rows.push(At::Side(side, of.len(), !self.shut[n]));
                if !self.shut[n] {
                    rows.extend(of.into_iter().map(|at| At::File(side, at)));
                }
            }
        }
        rows
    }

    /// The file `by` rows on is shown; the first when none is.
    pub(super) fn step(&mut self, cx: &mut Cx<'_, '_>, by: isize) {
        let Some(status) = &cx.app.history.status else { return };
        let files = self.rows(status).into_iter().filter_map(|row| match row {
            At::File(side, at) => Some((status.entries[at].path.clone(), side)),
            At::Side(..) => None,
        });
        let files: Vec<(String, Side)> = files.collect();
        let now = picked(cx.app).and_then(|p| files.iter().position(|f| *f == p));
        let to = now.map_or(0, |at| at.saturating_add_signed(by).min(files.len().saturating_sub(1)));
        if let Some((path, side)) = files.get(to).filter(|_| now != Some(to)) {
            self.many.clear();
            self.go = true;
            show(cx, path, *side);
        }
    }

    /// The list. The file that is to be put back, if one was asked for.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2]) -> Option<String> {
        let ui = cx.ui;
        let status = cx.app.history.status.clone()?;
        let rows = self.rows(&status);
        if rows.is_empty() {
            let hint = if status.has_commits { "What you save into the folder shows here" } else { "Put files in the folder, then make the first commit" };
            feedback::empty(ui, "versions-clean", Icon::Done, "No file changed since the last commit", hint, None, room);
            return None;
        }
        let on = picked(cx.app);
        let mut back = None;
        scroll(ui, "##versions-files", room, || {
            let (origin, _) = Area::here(ui, room).corners();
            let view = selection::window(ui);
            let sweep = selection::sweep(ui, &mut self.sweep, origin, view);
            let square = match &sweep {
                Some(Sweep::Box(square)) => Some(square),
                _ => None,
            };
            if sweep.is_none() && self.sweep.is_none()
                && selection::pressed(ui, [origin, [view[1][0], origin[1] + rows.len() as f32 * size::TREE_ROW]])
            {
                let [x, y] = ui.io().mouse_pos();
                let before = if self.many.is_empty() { on.iter().cloned().collect() } else { self.many.clone() };
                self.sweep = Some(Drag::new(ui, [x - origin[0], y - origin[1]], before));
            }
            let file_at = |row: &At| match *row {
                At::File(side, at) => Some((status.entries[at].path.clone(), side)),
                At::Side(..) => None,
            };
            let hit_box = |n: usize| {
                let y = origin[1] + n as f32 * size::TREE_ROW;
                let rect = [[origin[0], y], [view[1][0], y + size::TREE_ROW]];
                square.is_some_and(|square| selection::overlaps(square.rect, rect))
            };
            if std::mem::take(&mut self.go)
                && let Some(at) = rows.iter().position(|r| matches!(r, At::File(side, n) if on.as_ref().is_some_and(|(p, s)| p == &status.entries[*n].path && s == side)))
            {
                let (row, top) = (at as f32 * size::TREE_ROW, ui.scroll_y());
                if row < top || row + size::TREE_ROW > top + room[1] {
                    ui.set_scroll_y((row - room[1] * 0.5).max(0.0));
                }
            }
            let many = self.many.clone();
            crate::ui::kit::row::tree::clipped(ui, 0..rows.len(), None, |n| match &rows[n] {
                At::Side(_, _, open) => (0, Some(*open), false),
                At::File(side, at) => {
                    let key = (status.entries[*at].path.clone(), *side);
                    let picked = match square {
                        Some(square) => square.holds(&key, hit_box(n)),
                        None if many.is_empty() => on.as_ref() == Some(&key),
                        None => many.contains(&key),
                    };
                    (1, None, picked)
                }
            }, |n| {
                match &rows[n] {
                    At::Side(side, many, open) => {
                        let (id, words, does) = side.says();
                        let id = format!("versions-{id}");
                        let hit = Row::new(&id, words).tree(0, Some(*open)).note(&many.to_string()).does(does).show(ui);
                        if sweep.is_none() && (hit.clicked || hit.fold.is_some()) {
                            self.shut[*side as usize] = !hit.fold.unwrap_or(!open);
                        }
                    }
                    At::File(side, at) => {
                        let entry = &status.entries[*at];
                        let key = (entry.path.clone(), *side);
                        let picked = match square {
                            Some(square) => square.holds(&key, hit_box(n)),
                            None if self.many.is_empty() => on.as_ref() == Some(&key),
                            None => self.many.contains(&key),
                        };
                        let (click, put_back) = file(cx, entry, *side, picked, sweep.is_some());
                        back = put_back.or(back.take());
                        if click {
                            self.many.clear();
                            show(cx, &entry.path, *side);
                        }
                    }
                }
            });
            if let Some(square) = square {
                if square.done {
                    self.many = square.picks(rows.iter().enumerate().filter(|(n, _)| hit_box(*n)).filter_map(|(_, row)| file_at(row)));
                    if !on.as_ref().is_some_and(|p| self.many.contains(p)) {
                        if let Some((path, side)) = rows.iter().filter_map(file_at).find(|p| self.many.contains(p)) {
                            show(cx, &path, side);
                        } else {
                            cx.app.history.diff = None;
                        }
                    }
                } else {
                    selection::paint(view, square.rect);
                }
            }
        });
        back
    }

    /// What changed in the file that is picked.
    pub(super) fn diff(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let Some(d) = cx.app.history.diff.as_ref().filter(|_| picked(cx.app).is_some()) else {
            feedback::empty(ui, "versions-no-diff", Icon::Text, "Pick a file to see what changed in it", "", None, room);
            return;
        };
        let of = Some((d.path.clone(), d.staged));
        if self.of != of {
            self.of = of;
            self.pick.clear();
        }
        let mut dock = Dock::new(ui, Area::here(ui, room));
        let words = format!("{}: {} in, {} out", d.path, counted(d.added as usize, "line"), d.removed);
        dock.top(size::MESSAGE_ROW, |area| {
            area.pad(Pad::sides(space::edge(), 0.0)).draw(ui, |area| feedback::message(ui, Level::Info, &words, area.width()));
        });
        dock.fill(|area| {
            if d.binary || d.text.is_empty() {
                let words = if d.binary { "It is not text, so its lines can't be shown" } else { "The two are the same" };
                feedback::empty(ui, "versions-diff-none", Icon::Text, words, "", None, area.size());
            } else {
                let all: Vec<&str> = d.text.lines().collect();
                lines::diff(ui, "##versions-diff", "versions-diff-line", area.size(), &all, &mut self.pick, ink);
            }
        });
    }
}

fn has(app: &App, path: &str, side: Side) -> bool {
    app.history.status.as_ref().is_some_and(|status| status.entries.iter().any(|e| e.path == path && side.of(e).is_some()))
}

/// The colour of a line of a diff.
fn ink(line: &str) -> [f32; 4] {
    match line.as_bytes() {
        [b'+', b'+', b'+', ..] | [b'-', b'-', b'-', ..] => t::DIM,
        [b'+', ..] => t::OK,
        [b'-', ..] => t::ERROR,
        [b'@', b'@', ..] => t::LINK,
        _ => t::DIM,
    }
}

/// A file's row and its menu. Its path, when it is to be put back.
fn file(cx: &mut Cx<'_, '_>, e: &Entry, side: Side, picked: bool, sweeping: bool) -> (bool, Option<String>) {
    let ui = cx.ui;
    let Some(change) = side.of(e) else { return (false, None); };
    let (words, icon) = word(change);
    let id = format!("versions-{}-{}", side.says().0, e.path);
    let name = e.from.as_ref().filter(|_| side == Side::Staged).map_or_else(|| e.path.clone(), |from| format!("{from} \u{2192} {}", e.path));
    let (does_icon, does, says) = if side == Side::Staged { UNSTAGE } else { STAGE };
    let row = Row::new(&id, &name).tree(1, None).icon(icon).note(words).does("Press to see the diff. Drag a box to pick files to put in or take out together");
    let hit = row.trail_on_hover(does_icon, does, says).selected(picked, cx.focused).show(ui);
    if hit.trail && !sweeping {
        turn(cx, &e.path, side);
    }
    let mut back = None;
    if let Some(_menu) = menu::context(ui, &id, &hit.at) {
        if MenuRow::new("versions-turn", does).icon(does_icon).does(says).show(ui) {
            turn(cx, &e.path, side);
        }
        if MenuRow::new("versions-log", "The file's commits").icon(Icon::List).does("Lists every commit that changed it").show(ui) {
            call(cx, m::HISTORY_LOG, json!({"path": e.path}));
        }
        let new = e.unstaged == Some(Change::Untracked) && e.staged.is_none();
        let off = new.then_some("The file is new: there is nothing to put back");
        let row = MenuRow::new("versions-put-back", "Put it back\u{2026}").icon(Icon::Undo).does("Makes the file as the last commit has it. It asks first");
        if row.danger().off(off).show(ui) {
            back = Some(e.path.clone());
        }
    }
    (hit.clicked && !sweeping, back)
}
