//! The lines of the level, in the Lines pane: under their scene or under who
//! says them. A press shows one's mouth.

use std::collections::BTreeSet;
use std::sync::Arc;

use dear_imgui_rs::StyleVar;
use map::TagId;

use super::super::model::parts::tools;
use super::{tag, toggle};
#[cfg(feature = "native")]
use crate::app::links::voice_of;
use crate::app::lips::{Line, Showing};
use crate::app::App;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::kit::{bar, feedback, menu, tabs};
use crate::ui::kit::layout::{Len, Stick, pane_search};
use crate::ui::kit::menu::MenuRow;
use crate::ui::shell::Cx;
use crate::ui::tags::go_to_tag;

const BY: [(&str, &str); 2] = [("By scene", "The lines of one scene together"), ("By speaker", "The lines one person says together")];
const FIRST_LINES: usize = 6;

/// A row of the list, by where it is in the level's lines.
#[derive(Clone, Debug, PartialEq, Eq)]
enum At {
    Group { name: String, lines: usize },
    Line(usize),
    More { name: String, lines: usize, open: bool },
}

/// What the rows were made from.
struct Made {
    lines: Arc<[Line]>,
    typed: String,
    by_speaker: bool,
    folded: BTreeSet<String>,
    expanded: BTreeSet<String>,
    speaker: Option<String>,
}

#[derive(Default)]
pub(in crate::ui::screens) struct Lines {
    typed: String,
    /// The groups a press folded.
    folded: BTreeSet<String>,
    expanded: BTreeSet<String>,
    speaker: Option<String>,
    rows: Option<(Made, Vec<At>)>,
    /// The line shown last: another is brought into sight.
    was: Option<TagId>,
}

fn group(line: &Line, by_speaker: bool) -> &str {
    if by_speaker { &line.who } else { &line.scene }
}

/// The lines `fits` takes under their groups, those of one that is folded
/// left out. What was searched for is never folded away.
fn laid(lines: &[Line], by_speaker: bool, folded: &BTreeSet<String>, expanded: &BTreeSet<String>, searched: bool, fits: impl Fn(usize) -> bool) -> Vec<At> {
    let mut found: Vec<usize> = (0..lines.len()).filter(|n| fits(*n)).collect();
    // In a group they stay by their paths.
    found.sort_by_key(|n| group(&lines[*n], by_speaker));
    let mut out = Vec::new();
    for some in found.chunk_by(|a, b| group(&lines[*a], by_speaker) == group(&lines[*b], by_speaker)) {
        let name = group(&lines[some[0]], by_speaker).to_owned();
        let open = searched || !folded.contains(&name);
        out.push(At::Group { name: name.clone(), lines: some.len() });
        if open {
            let long = !searched && some.len() > FIRST_LINES;
            let all = expanded.contains(&name);
            let limit = if long && !all { FIRST_LINES } else { some.len() };
            out.extend(some.iter().take(limit).map(|n| At::Line(*n)));
            if long {
                out.push(At::More { name, lines: some.len(), open: all });
            }
        }
    }
    out
}

/// The lines shown from the one in front to line `n`, for a press with Shift.
fn between(rows: &[At], lines: &[Line], front: Option<TagId>, n: usize) -> BTreeSet<TagId> {
    let at = |id: TagId| rows.iter().position(|r| matches!(r, At::Line(n) if lines[*n].id == id));
    let Some(to) = at(lines[n].id) else { return BTreeSet::new() };
    let from = front.and_then(at).unwrap_or(to);
    let shown = rows[from.min(to)..=from.max(to)].iter();
    shown.filter_map(|r| if let At::Line(n) = r { Some(lines[*n].id) } else { None }).collect()
}

/// The picked lines after a press on `id` with Command. The one in front is
/// always one of them.
fn toggled(picked: &BTreeSet<TagId>, front: Option<TagId>, id: TagId) -> BTreeSet<TagId> {
    let mut out = picked.clone();
    out.extend(front);
    if front != Some(id) && !out.remove(&id) {
        out.insert(id);
    }
    out
}

/// Open the sound `id` in its tab, on this page.
pub(super) fn show(app: &mut App, id: TagId) {
    app.lips_stop(true);
    let mut actions = Vec::new();
    go_to_tag(app, id, &mut actions);
    for action in actions {
        app.dispatch(action);
    }
    tag::show(app, "mouth");
}

/// Why no voice says a new line beside sound `tag`.
#[cfg(feature = "native")]
fn unsaid(tag: Option<&str>) -> Option<&'static str> {
    tag.is_none_or(|t| voice_of(t).is_none()).then_some("No voice here says this sound")
}

#[cfg(not(feature = "native"))]
fn unsaid(_: Option<&str>) -> Option<&'static str> {
    Some(NO_VOICE)
}

#[cfg(not(feature = "native"))]
const NO_VOICE: &str = "Not in the browser: the voices that say a new line are programs on the computer";

#[cfg(feature = "native")]
fn new_line(app: &mut App, tag: &str) {
    if let Err(why) = app.new_line_beside(tag) {
        app.error(why.readable());
    }
}

#[cfg(not(feature = "native"))]
fn new_line(_: &mut App, _: &str) {}

/// The newest line a voice said for the sound at `path`, or why there is none.
#[cfg(feature = "native")]
pub(super) fn said(app: &App, path: &str) -> Result<u64, &'static str> {
    let said = app.sound_lines(path).iter().find(|r| r.said.is_some()).map(|r| r.id);
    said.ok_or("No new line has been said for this sound: New line under Lines says one")
}

#[cfg(not(feature = "native"))]
pub(super) fn said(_: &App, _: &str) -> Result<u64, &'static str> {
    Err(NO_VOICE)
}

impl Lines {
    fn rows(&mut self, app: &mut App, lines: &Arc<[Line]>) -> &[At] {
        let typed = self.typed.trim().to_lowercase();
        let by_speaker = app.lips.by_speaker;
        let same = |(f, _): &(Made, Vec<At>)| Arc::ptr_eq(&f.lines, lines) && f.typed == typed
            && f.by_speaker == by_speaker && f.folded == self.folded
            && f.expanded == self.expanded && f.speaker == self.speaker;
        if !self.rows.as_ref().is_some_and(same) {
            // Its name, who says it, or what is said in any language.
            let said: Vec<bool> = if typed.is_empty() {
                Vec::new()
            } else {
                lines
                    .iter()
                    .map(|l| {
                        let named = l.name.to_lowercase().contains(&typed) || l.who.to_lowercase().contains(&typed);
                        named || app.lips_texts(&l.name).iter().any(|(_, t)| t.to_lowercase().contains(&typed))
                    })
                    .collect()
            };
            let rows = laid(lines, by_speaker, &self.folded, &self.expanded, !typed.is_empty(), |n| {
                (typed.is_empty() || said[n]) && self.speaker.as_ref().is_none_or(|speaker| lines[n].who == *speaker)
            });
            self.rows = Some((Made {
                lines: lines.clone(), typed, by_speaker, folded: self.folded.clone(),
                expanded: self.expanded.clone(), speaker: self.speaker.clone(),
            }, rows));
        }
        self.rows.as_ref().map_or(&[], |r| &r.1)
    }

    /// `s` is none while the sound in front can have no mouth.
    pub(in crate::ui::screens) fn draw(&mut self, cx: &mut Cx<'_, '_>, front: Option<TagId>, s: Option<&Showing>) {
        let (ui, room) = (cx.ui, cx.room);
        tools(ui, || self.tools(cx, front, s));
        let lines = cx.app.lips_lines();
        let speaker = front.and_then(|id| lines.as_ref().ok()?.iter().find(|line| line.id == id)).map(|line| line.who.as_str());
        pane_search(ui, room[0], |area| {
            let parts = area.columns(&[Len::REST, Len::Is(size::field())], bar::PANE_INSET);
            parts[0].draw(ui, |area| {
                search(ui, "lines-find", Tip::new("Search the lines", "Shows only the lines with this in their name, in who says them or in what is said"), "Search lines or words", &mut self.typed, area.width());
            });
            parts[1].stick(Stick::Centre, [size::field(); 2]).draw(ui, |_| {
                let open = Tool::new("lines-filter", Icon::Filter, "Filter", "Choose whose lines to show").side(size::field()).more().switch(self.speaker.is_some()).show(ui);
                crate::ui::kit::button::fly_out(ui, "lines-filter", open, || {
                    if MenuRow::new("lines-filter-everyone", "Every speaker").radio(self.speaker.is_none()).does("Show lines from every speaker").show(ui) {
                        self.speaker = None;
                    }
                    if let Some(speaker) = speaker {
                        let active = self.speaker.as_deref() == Some(speaker);
                        if MenuRow::new("lines-filter-speaker", &format!("Only {speaker}")).radio(active).does("Show lines from the current speaker").show(ui) {
                            self.speaker = Some(speaker.to_owned());
                        }
                    }
                });
            });
        });
        let h = (room[1] - size::PANE_TOOLS - size::PANE_SEARCH - space::ICON).max(size::ROW);
        let lines = match lines {
            Ok(lines) => lines,
            Err(why) => {
                feedback::empty(ui, "lines-unread", Icon::Warning, "The level's lines could not be read", &why, None, [room[0], h]);
                return;
            }
        };
        let moved = self.was != front;
        if moved && let Some(n) = front.and_then(|id| lines.iter().position(|line| line.id == id)) {
            let by = cx.app.lips.by_speaker;
            let name = group(&lines[n], by);
            if lines.iter().take(n).filter(|line| group(line, by) == name).count() >= FIRST_LINES {
                self.expanded.insert(name.to_owned());
            }
        }
        self.was = front;
        let mut folds = None;
        let mut goes = None;
        let mut picks = None;
        let picked = cx.app.lips.picked.clone();
        let mut more = None;
        let searched = !self.typed.trim().is_empty();
        let folded = self.folded.clone();
        let rows = self.rows(cx.app, &lines);
        scroll(ui, "##lips-lines", [room[0], h], || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            if rows.is_empty() {
                let (words, hint) = if searched { ("No line like that", "Search for a word that is said, or part of a name") } else { ("No lines", "Nobody says anything in this level") };
                feedback::empty(ui, "lines-none", Icon::Search, words, hint, None, [room[0], h]);
                return;
            }
            if moved && let Some(at) = rows.iter().position(|r| matches!(r, At::Line(n) if Some(lines[*n].id) == front)) {
                let y = at as f32 * size::TREE_ROW;
                let top = ui.scroll_y();
                if y < top || y + size::TREE_ROW > top + h {
                    ui.set_scroll_y((y - h * 0.5).max(0.0));
                }
            }
            crate::ui::kit::row::tree::clipped(ui, 0..rows.len(), None, |i| match &rows[i] {
                At::Group { name, .. } => (0, Some(searched || !folded.contains(name)), false),
                At::Line(n) => (1, None, front == Some(lines[*n].id) || picked.contains(&lines[*n].id)),
                At::More { .. } => (1, None, false),
            }, |i| {
                match &rows[i] {
                    At::Group { name, lines } => {
                        let open = searched || !folded.contains(name);
                        let icon = if open { Icon::FolderOpen } else { Icon::Folder };
                        let (id, note) = (format!("lines-of-{name}"), lines.to_string());
                        let hit = Row::new(&id, name).icon(icon).note(&note).tree(0, Some(open)).does("Folds its lines away, or shows them").show(ui);
                        if hit.clicked || hit.fold.is_some() {
                            folds = Some(name.clone());
                        }
                    }
                    At::Line(n) => {
                        let line = &lines[*n];
                        let (id, note) = (format!("line-{:08x}", line.id.0), format!("{:.1} s", line.ms as f32 / 1000.0));
                        let does = format!("{}. A press shows its mouth. With Command or Shift it picks more lines, for Match the sound", line.who);
                        let on = front == Some(line.id) || picked.contains(&line.id);
                        if Row::new(&id, &line.name).icon(Icon::Mic).note(&note).tree(1, None).selected(on, cx.focused).does(&does).show(ui).clicked {
                            let io = ui.io();
                            if io.key_shift() {
                                picks = Some(between(&rows, &lines, front, *n));
                            } else if io.key_super() || io.key_ctrl() {
                                picks = Some(toggled(&picked, front, line.id));
                            } else {
                                goes = Some(*n);
                            }
                        }
                    }
                    At::More { name, lines, open } => {
                        let label = if *open { "Show fewer".to_owned() } else { format!("Show all {lines}") };
                        if Row::new(&format!("lines-more-{name}"), &label).tree(1, None)
                            .does("Change how many lines are listed in this group").show(ui).clicked
                        {
                            more = Some(name.clone());
                        }
                    }
                }
            });
        });
        if let Some(name) = folds
            && !self.folded.remove(&name)
        {
            self.folded.insert(name);
        }
        if let Some(name) = more && !self.expanded.remove(&name) {
            self.expanded.insert(name);
        }
        if let Some(picks) = picks {
            cx.app.lips.picked = picks;
        }
        if let Some(n) = goes {
            cx.app.lips.picked.clear();
            show(cx.app, lines[n].id);
        }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>, front: Option<TagId>, s: Option<&Showing>) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let beside = front.and_then(|id| app.shown_tags().tag(id)).map(|t| t.name.clone());
        let none = unsaid(beside.as_deref());
        if Tool::new("lines-new", Icon::Add, "New line", "Starts a line beside this one on the Voice screen, where a voice says what you write").off(none).show(ui)
            && let Some(tag) = beside
        {
            new_line(app, &tag);
        }
        bar::next(ui);
        let off = match s {
            None => Some("Nothing here has a mouth"),
            Some(s) => s.wave.as_ref().err().map(String::as_str),
        };
        let playing = app.lips_playing();
        let (icon, name) = if playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
        if Tool::new("lines-play", icon, name, "Says the line shown, on the face").key(Bound::Panel("Play it here, or stop")).off(off).show(ui) {
            toggle(app);
        }
        bar::gap(ui);
        if let Some(n) = tabs::switch(ui, "lines-by", &BY, usize::from(app.lips.by_speaker)) {
            app.lips.by_speaker = n == 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(n: u32, scene: &str, name: &str, who: &str) -> Line {
        Line { id: TagId(n), path: format!("{scene}\\{name}"), name: name.to_owned(), scene: scene.to_owned(), who: who.to_owned(), ms: 700 }
    }

    fn of(name: &str, lines: usize) -> At {
        At::Group { name: name.to_owned(), lines }
    }

    #[test]
    fn lines_are_under_their_scene_or_who_says_them() {
        let lines = [line(1, "x05", "x05_0010_mir", "Miranda"), line(2, "c05", "c05_0010_jon", "Johnson"), line(3, "x05", "x05_0080_jon", "Johnson")];
        let none = BTreeSet::new();
        let all = |by| laid(&lines, by, &none, &none, false, |_| true);
        assert_eq!(all(false), [of("c05", 1), At::Line(1), of("x05", 2), At::Line(0), At::Line(2)]);
        assert_eq!(all(true), [of("Johnson", 2), At::Line(1), At::Line(2), of("Miranda", 1), At::Line(0)]);
    }

    #[test]
    fn lines_are_picked_with_command_and_with_shift() {
        let lines = [line(1, "x05", "a", "Miranda"), line(2, "x05", "b", "Miranda"), line(3, "x06", "c", "Miranda"), line(4, "x06", "d", "Miranda")];
        let none = BTreeSet::new();
        let rows = laid(&lines, false, &none, &none, false, |_| true);
        let ids = |all: &[u32]| all.iter().map(|n| TagId(*n)).collect::<BTreeSet<_>>();
        assert_eq!(between(&rows, &lines, Some(TagId(3)), 0), ids(&[1, 2, 3]), "over the head of a scene");
        assert_eq!(between(&rows, &lines, None, 3), ids(&[4]));
        let two = toggled(&BTreeSet::new(), Some(TagId(1)), TagId(4));
        assert_eq!(two, ids(&[1, 4]));
        assert_eq!(toggled(&two, Some(TagId(1)), TagId(4)), ids(&[1]));
        assert_eq!(toggled(&two, Some(TagId(1)), TagId(1)), two, "the one in front stays");
    }

    #[test]
    fn a_folded_scene_opens_for_what_is_searched_for() {
        let lines = [line(1, "x05", "x05_0010_mir", "Miranda"), line(2, "x05", "x05_0080_jon", "Johnson")];
        let folded = BTreeSet::from(["x05".to_owned()]);
        assert_eq!(laid(&lines, false, &folded, &BTreeSet::new(), false, |_| true), [of("x05", 2)]);
        assert_eq!(laid(&lines, false, &folded, &BTreeSet::new(), true, |n| lines[n].name.ends_with("jon")), [of("x05", 1), At::Line(1)]);
    }

    #[test]
    fn a_long_scene_can_show_all_its_lines() {
        let lines: Vec<_> = (0..8).map(|n| line(n, "x05", &format!("line_{n}"), "Miranda")).collect();
        let none = BTreeSet::new();
        let short = laid(&lines, false, &none, &none, false, |_| true);
        assert_eq!(short.len(), FIRST_LINES + 2);
        assert_eq!(short.last(), Some(&At::More { name: "x05".into(), lines: 8, open: false }));
        let open = BTreeSet::from(["x05".to_owned()]);
        let long = laid(&lines, false, &none, &open, false, |_| true);
        assert_eq!(long.len(), 10);
        assert_eq!(long[8], At::Line(7));
    }
}
