//! His clips, in the Clips pane: the new ones, then the graph's own under
//! who plays them and with what. A press shows one. While a clip is asked
//! what it starts from, a press starts a new one from the clip pressed.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use dear_imgui_rs::{ListClipper, StyleVar, Ui};

use super::super::model::parts::{thousands, tools};
use super::{act, bring};
use crate::app::{Action, App, shell::Dest};
use crate::app::anim::AnimSummary;
use crate::app::anim::bench::{Act, Showing};
use crate::app::anim::view::Clip;
use crate::app::frame::plural;
use crate::app::shortcuts::Command;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::rename::Draft;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::kit::{bar, feedback, tabs};
use crate::ui::shell::Cx;

/// Why there is no file to pick.
pub(super) const NO_DIALOG: &str = "There is no file dialog here: clip.do's bring takes the path";

#[derive(Default)]
pub(super) struct Clips {
    typed: String,
    by_name: bool,
    folded: BTreeSet<String>,
    expanded: BTreeSet<String>,
    /// A press starts a new clip from the one pressed.
    from: bool,
    naming: Option<Draft<u64>>,
    /// What each vehicle seat of the level is for, by its label, and the
    /// tags it was read from.
    seats: Option<(u64, Rc<BTreeMap<String, String>>)>,
}

/// A row of the list.
#[derive(Debug)]
enum Line<'a> {
    Group(String),
    Branch { key: String, name: String, count: usize, note: String, depth: usize, open: bool },
    More { key: String, count: usize, depth: usize },
    Parent { id: map::TagId, name: String, available: bool },
    New { doc: u64, name: String, frames: usize },
    /// A new clip of another body.
    Other { doc: u64, name: String, map: String },
    Own { clip: &'a AnimSummary, depth: usize, full_name: bool },
}

const ORDER: [(&str, &str); 2] = [
    ("By use", "Group clips under their mode and weapon class"),
    ("By name", "List clips by their full name"),
];
const FIRST_CLIPS: usize = 4;

/// The clip the New clip button makes.
pub(super) fn new() -> Act {
    Act::New { name: "new_clip".to_owned(), frames: 60 }
}

/// Who plays it, with what, and what it is.
fn parts(name: &str) -> [&str; 3] {
    let mut parts = name.splitn(3, ':');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(who), Some(with), Some(what)) => [who, with, what],
        (Some(who), Some(what), None) => [who, "", what],
        _ => ["", "", name],
    }
}

/// How a clip plays.
pub(super) fn plays(kind: &str) -> &'static str {
    match kind {
        "overlay" => "On top of the rest",
        "replacement" => "In place of part",
        _ => "Whole body",
    }
}

/// `Whole body  combat, rifle`.
pub(super) fn whose(clip: &AnimSummary) -> String {
    let [who, with, _] = parts(&clip.name);
    let of: Vec<&str> = [who, with].into_iter().filter(|w| !w.is_empty()).collect();
    if of.is_empty() { plays(clip.kind).to_owned() } else { format!("{}  {}", plays(clip.kind), of.join(", ")) }
}

/// The mode a clip of the graph is under.
fn mode_of(clip: &AnimSummary) -> &str {
    parts(&clip.name)[0]
}

/// The modes of standing at a corner and at a low wall, as the disc's
/// characters have them.
fn behind_cover(mode: &str) -> bool {
    ["corner_", "bunker_"].iter().any(|start| mode.starts_with(start))
}

/// The groups the graph's clips are listed in.
struct Tree<'l, 'a> {
    list: &'l Clips,
    searching: bool,
    out: Vec<Line<'a>>,
}

impl<'a> Tree<'_, 'a> {
    /// A group's row, and whether what is in it is listed.
    fn branch(&mut self, key: &str, name: &str, count: usize, note: &str, depth: usize) -> bool {
        let open = self.searching || !self.list.folded.contains(key);
        self.out.push(Line::Branch { key: key.to_owned(), name: name.to_owned(), count, note: note.to_owned(), depth, open });
        open
    }

    /// How many of `count` rows are listed under `key`, and whether a row
    /// that shows the rest follows them.
    fn first(&self, key: &str, count: usize) -> (usize, bool) {
        let long = !self.searching && count > FIRST_CLIPS;
        (if long && !self.list.expanded.contains(key) { FIRST_CLIPS } else { count }, long)
    }

    /// The clips of one mode, under the weapon classes in it.
    fn mode(&mut self, clips: &[&'a AnimSummary], note: &str, depth: usize) {
        let name = mode_of(clips[0]);
        let key = format!("mode-{name}");
        if !self.branch(&key, if name.is_empty() { "Other clips" } else { name }, clips.len(), note, depth) {
            return;
        }
        for class in clips.chunk_by(|a, b| parts(&a.name)[1] == parts(&b.name)[1]) {
            let with = parts(&class[0].name)[1];
            let (key, depth) = if with.is_empty() {
                (key.clone(), depth + 1)
            } else {
                let key = format!("class-{name}:{with}");
                if !self.branch(&key, with, class.len(), "", depth + 1) {
                    continue;
                }
                (key, depth + 2)
            };
            let (limit, long) = self.first(&key, class.len());
            self.out.extend(class.iter().take(limit).map(|&clip| Line::Own { clip, depth, full_name: false }));
            if long {
                self.out.push(Line::More { key, count: class.len(), depth });
            }
        }
    }

    /// The modes that go together under one name, each with its note.
    fn together(&mut self, key: &str, name: &str, modes: &[(&[&'a AnimSummary], &str)]) {
        if modes.is_empty() || !self.branch(key, name, modes.len(), "", 0) {
            return;
        }
        let (limit, long) = self.first(key, modes.len());
        for (clips, note) in &modes[..limit] {
            self.mode(clips, note, 1);
        }
        if long {
            self.out.push(Line::More { key: key.to_owned(), count: modes.len(), depth: 1 });
        }
    }
}

/// The graph's clips with `typed` in their names, under who plays them.
/// `seats` is what each vehicle seat is for, by the mode its rider is in.
fn own<'a>(list: &Clips, clips: &'a [AnimSummary], typed: &str, seats: &BTreeMap<String, String>) -> Vec<Line<'a>> {
    let mut found: Vec<&AnimSummary> = clips.iter().filter(|c| c.name.to_lowercase().contains(typed)).collect();
    if list.by_name {
        found.sort_by_cached_key(|clip| clip.name.to_lowercase());
        return found.into_iter().map(|clip| Line::Own { clip, depth: 0, full_name: true }).collect();
    }
    found.sort_by(|a, b| parts(&a.name)[..2].cmp(&parts(&b.name)[..2]).then(a.index.cmp(&b.index)));
    let mut tree = Tree { list, searching: !typed.is_empty(), out: Vec::new() };
    let (mut seated, mut covered) = (Vec::new(), Vec::new());
    for mode in found.chunk_by(|a, b| mode_of(a) == mode_of(b)) {
        let name = mode_of(mode[0]);
        if let Some(role) = seats.get(name) {
            seated.push((mode, role.as_str()));
        } else if behind_cover(name) {
            covered.push((mode, ""));
        } else {
            tree.mode(mode, "", 0);
        }
    }
    tree.together("in-a-seat", "In a seat", &seated);
    tree.together("behind-cover", "Behind cover", &covered);
    tree.out
}

impl Clips {
    /// Ask which clip a new one starts from.
    pub(super) fn ask(&mut self) {
        self.from = true;
    }

    fn seats(&mut self, app: &App) -> Rc<BTreeMap<String, String>> {
        let doc = app.shown_tags();
        if let Some((rev, seats)) = &self.seats
            && *rev == doc.rev()
        {
            return seats.clone();
        }
        let vehicles = doc.tags().iter().filter(|tag| tag.group.0 == *b"vehi").map(|tag| tag.id);
        let seats = Rc::new(crate::app::props::seat_roles(doc, vehicles, "label"));
        self.seats = Some((doc.rev(), seats.clone()));
        seats
    }

    fn lines<'a>(&self, app: &App, s: Option<&Showing>, clips: &'a [AnimSummary], seats: &BTreeMap<String, String>) -> Vec<Line<'a>> {
        let typed = self.typed.trim().to_lowercase();
        let mine: Vec<u64> = app.clip_graph().map(|tag| app.anim_docs(tag)).unwrap_or_default();
        let fits = |name: &str| name.to_lowercase().contains(&typed);
        let mut out = Vec::new();
        let new = mine.iter().filter_map(|doc| app.anim_doc_info(*doc).ok().map(|i| (*doc, i))).filter(|(_, i)| fits(&i.name));
        // What starts from another is not a start for itself.
        let new = new.filter(|(doc, _)| !self.from || s.is_none_or(|s| s.doc != Some(*doc)));
        out.extend(new.map(|(doc, i)| Line::New { doc, name: i.name.clone(), frames: i.frames }));
        if !out.is_empty() {
            out.insert(0, Line::Group("New".to_owned()));
        }
        if self.from || clips.is_empty() {
            let others = app.anim_all_docs().into_iter().filter(|(doc, name, ..)| !mine.contains(doc) && fits(name));
            let others: Vec<Line<'_>> = others.map(|(doc, name, _, map)| Line::Other { doc, name, map: map.unwrap_or_default() }).collect();
            if !others.is_empty() {
                out.push(Line::Group("Of another body".to_owned()));
                out.extend(others);
            }
        }
        out.extend(own(self, clips, &typed, seats));
        if !self.by_name && !self.from && typed.is_empty()
            && let Some(graph) = app.clip_graph_read()
        {
            let key = "from-another-graph";
            let open = !self.folded.contains(key);
            out.push(Line::Branch { key: key.to_owned(), name: "From another graph".into(), count: graph.parents.len(), note: String::new(), depth: 0, open });
            if open {
                out.extend(graph.parents.iter().map(|&id| {
                    let id = map::TagId(id);
                    let name = app.shown_tags().tag(id).map(|tag| tag.name.clone());
                    Line::Parent { id, available: name.is_some(), name: name.unwrap_or_else(|| format!("Graph {id}")) }
                }));
            }
        }
        out
    }

    /// `s` is none while the graph plays nothing.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, s: Option<&Showing>) {
        let (ui, room) = (cx.ui, cx.room);
        let info = cx.app.clip_info();
        tools(ui, || self.tools(cx, s));
        let key = Bound::Shell(Command::SearchLeft);
        let count = info.as_ref().map_or(0, |info| info.animations.len());
        let hint = format!("Search {} ({})", plural(count, "clip", "clips"), key.chord());
        crate::ui::kit::layout::pane_search(ui, room[0], |area| {
            search(ui, "clips-find", Tip::new("Search the clips", "Shows only the clips with these words").key(key), &hint, &mut self.typed, area.width())
        });
        let Some(info) = info else { return };
        let h = (room[1] - size::PANE_TOOLS - size::PANE_SEARCH - space::ICON).max(size::ROW);
        let seats = self.seats(cx.app);
        let lines = self.lines(cx.app, s, &info.animations, &seats);
        scroll(ui, "##clip-clips", [room[0], h], || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            if lines.is_empty() {
                let (words, hint) = if self.typed.trim().is_empty() {
                    ("No clips", "A new one starts here, or from a clip made for another body")
                } else {
                    ("No clip by that name", "Search for part of its name")
                };
                feedback::empty(ui, "clip-unfound", Icon::Search, words, hint, None, [room[0], h]);
                return;
            }
            let rows = ListClipper::new(lines.len()).items_height(size::ROW).begin(ui);
            for line in rows.iter().filter_map(|n| lines.get(n)) {
                self.line(cx, s, line);
            }
        });
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>, s: Option<&Showing>) {
        let ui = cx.ui;
        let picking = self.from.then_some("Press the clip to start from, or Not now");
        if Tool::new("clips-new", Icon::New, "New clip", "A clip of 60 frames with nothing in it").off(picking).show(ui) {
            act(cx.app, &new());
        }
        bar::next(ui);
        let none = picking.or(s.is_none().then_some("There is no clip to copy"));
        if Tool::new("clips-copy", Icon::Duplicate, "Copy it", "A new clip with the keys of the one shown").off(none).show(ui) {
            act(cx.app, &Act::Duplicate { clip: None, name: None });
        }
        bar::next(ui);
        let off = picking.or((!cx.studio.dialogs).then_some(NO_DIALOG));
        if Tool::new("clips-bring", Icon::Download, "Bring one in", "A clip out of a GLB or glTF file, on his bones").off(off).show(ui) {
            bring(cx.app);
        }
        bar::gap(ui);
        if let Some(order) = tabs::switch(ui, "clip-order", &ORDER, usize::from(self.by_name)) {
            self.by_name = order == 1;
        }
        if self.from {
            bar::gap(ui);
            if Tool::new("clips-not-now", Icon::Close, "Not now", "Goes back to showing the clips you press").show(ui) {
                self.from = false;
            }
            bar::next(ui);
            bar::word(ui, "Press the one to start from");
        }
    }

    fn line(&mut self, cx: &mut Cx<'_, '_>, s: Option<&Showing>, line: &Line<'_>) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let shown = s.map(|s| s.clip);
        match line {
            Line::Group(words) => row::group(ui, words),
            Line::Branch { key, name, count, note, depth, open } => {
                let count = if key == "from-another-graph" && *count == 0 { "none".into() } else { thousands(*count) };
                let hit = Row::new(&format!("clips-{key}"), name).tree(*depth, Some(*open))
                    .note(if note.is_empty() { &count } else { note }).does("Open or fold this group").show(ui);
                if let Some(open) = hit.fold.or_else(|| hit.clicked.then_some(!*open)) {
                    if open { self.folded.remove(key); } else { self.folded.insert(key.clone()); }
                }
            }
            Line::More { key, count, depth } => {
                let expanded = self.expanded.contains(key);
                let label = if expanded { "Show fewer".to_owned() } else { format!("Show all {}", thousands(*count)) };
                if Row::new(&format!("clips-more-{key}"), &label).tree(*depth, None)
                    .does("Change how much of this group is listed").show(ui).clicked
                {
                    if expanded { self.expanded.remove(key); } else { self.expanded.insert(key.clone()); }
                }
            }
            Line::Parent { id, name, available } => {
                let name = name.rsplit('\\').next().unwrap_or(name);
                if Row::new(&format!("clips-parent-{id}"), name).tree(1, None).icon(Icon::Film)
                    .does("Open this inherited animation graph").off((!*available).then_some("This level has no tag for the inherited graph"))
                    .show(ui).clicked
                {
                    cx.actions.push(Action::Go(Dest::Key(format!("tag:{id}"))));
                }
            }
            Line::New { doc, name, frames } => {
                if let Some(draft) = self.naming.as_mut().filter(|draft| draft.of == *doc) {
                    if let Some(name) = draft.row_checked(ui, "clip-rename", size::ROW, |name| rename_clip(app, *doc, name)) {
                        self.naming = None;
                        if let Some(name) = name {
                            app.info(format!("Named {name}"));
                        }
                    }
                    return;
                }
                let on = shown == Some(Clip::Draft(*doc));
                let kept = app.anim_doc_status(*doc).is_ok_and(|d| d.in_package());
                let (id, note) = (format!("clip-new-{doc}"), plural(*frames, "frame", "frames"));
                let hit = Row::new(&id, name).icon(Icon::Film).note(&note).list().selected(on, cx.focused).changed(!kept).does("A press shows it").show(ui);
                if hit.clicked {
                    self.press(app, Clip::Draft(*doc));
                }
                let mut rename = hit.rename;
                if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                    copy_row(ui, app, Clip::Draft(*doc));
                    rename |= MenuRow::new("clip-row-rename", "Rename").does("Changes the clip name").key(Bound::Own("F2")).show(ui);
                }
                if rename {
                    self.naming = Some(Draft::new(*doc, name));
                    crate::perf::keep_drawing("clip rename");
                }
            }
            Line::Other { doc, name, map } => {
                let id = format!("clip-other-{doc}");
                if Row::new(&id, name).icon(Icon::Players).note(map).list().does("A press puts it on his bones, as a new clip").show(ui).clicked {
                    self.from = false;
                    act(app, &Act::From { doc: *doc });
                }
            }
            Line::Own { clip, depth, full_name } => self.own(cx, s, clip, *depth, *full_name),
        }
    }

    fn own(&mut self, cx: &mut Cx<'_, '_>, s: Option<&Showing>, clip: &AnimSummary, depth: usize, full_name: bool) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let at = Clip::Retail(clip.index);
        let on = s.is_some_and(|s| s.clip == at);
        let edited = s.and_then(|s| app.anim_opened(s.tag, clip.index)).is_some_and(|doc| app.anim_doc_status(doc).is_ok_and(|d| d.edited));
        let id = format!("clip-own-{}", clip.index);
        let note = match clip.kind {
            _ if clip.aim_grid => "aims".to_owned(),
            _ if clip.error.is_some() => "does not read".to_owned(),
            "overlay" => format!("{}, on top", thousands(clip.frames)),
            _ => thousands(clip.frames),
        };
        let does = if self.from { "A press starts a new clip from it" } else { "A press shows it" };
        let name = if full_name { &clip.name } else { parts(&clip.name)[2] };
        let row = Row::new(&id, name).icon(Icon::Film).note(&note).tree(depth, None).selected(on, cx.focused).changed(edited).dim(clip.aim_grid || clip.error.is_some()).does(does);
        // Under the overlay that is shown.
        let under = s.is_some_and(|s| s.overlay()) && clip.kind == "base" && !clip.aim_grid && clip.error.is_none();
        let is = under && s.is_some_and(|s| s.base == Some(clip.index));
        let row = match (under, is) {
            (true, true) => row.trail(Icon::Close, "Take it from under", "The clip shown is seen by itself"),
            (true, false) => row.trail_on_hover(Icon::Add, "See it over this", "The clip shown is added to this one"),
            _ => row,
        };
        let hit = row.show(ui);
        if hit.trail {
            app.anim.bench.base = (!is).then_some(clip.index);
        } else if hit.clicked {
            self.press(app, at);
        }
        if let Some(_menu) = menu::context(ui, &id, &hit.at) {
            copy_row(ui, app, at);
            if under && MenuRow::new("clip-row-under", "See it over this").does("The clip shown is added to this one").check(is).show(ui) {
                app.anim.bench.base = (!is).then_some(clip.index);
            }
        }
    }

    fn press(&mut self, app: &mut App, clip: Clip) {
        if std::mem::take(&mut self.from) {
            copy(app, clip);
        } else {
            app.clip_pick(clip);
        }
    }
}

/// A new clip with the keys of `clip`, shown.
fn copy(app: &mut App, clip: Clip) {
    let of = match clip {
        Clip::Retail(index) => Some(index),
        Clip::Draft(_) => {
            // A copy without a number is of the one shown.
            app.clip_pick(clip);
            None
        }
    };
    act(app, &Act::Duplicate { clip: of, name: None });
}

fn copy_row(ui: &Ui, app: &mut App, clip: Clip) {
    if MenuRow::new("clip-row-copy", "Copy it").does("A new clip with its keys").icon(Icon::Duplicate).show(ui) {
        copy(app, clip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(index: usize, name: &str, kind: &'static str) -> AnimSummary {
        AnimSummary { index, name: name.to_owned(), kind, frames: 30, codecs: [None, None], aim_grid: false, error: None }
    }

    #[test]
    fn clips_are_under_who_plays_them() {
        let clips = [clip(0, "crouch:rifle:idle", "base"), clip(1, "combat:rifle:idle", "base"), clip(2, "combat:rifle:fire", "overlay"), clip(3, "bow", "base")];
        let words = |typed: &str| -> Vec<String> {
            let said = own(&Clips::default(), &clips, typed, &BTreeMap::new()).into_iter().map(|l| match l {
                Line::Branch { name, count, .. } => format!("[{name} {count}]"),
                Line::Own { clip, .. } => parts(&clip.name)[2].to_owned(),
                other => panic!("{other:?} is not the graph's"),
            });
            said.collect()
        };
        assert_eq!(words(""), ["[Other clips 1]", "bow", "[combat 2]", "[rifle 2]", "idle", "fire", "[crouch 1]", "[rifle 1]", "idle"]);
        assert_eq!(words("fire"), ["[combat 1]", "[rifle 1]", "fire"]);
    }

    #[test]
    fn a_clip_says_how_it_plays_and_for_whom() {
        assert_eq!(whose(&clip(0, "combat:rifle:idle", "base")), "Whole body  combat, rifle");
        assert_eq!(whose(&clip(0, "combat:wave", "overlay")), "On top of the rest  combat");
        assert_eq!(whose(&clip(0, "new_clip", "replacement")), "In place of part");
    }

    #[test]
    fn riders_and_cover_have_groups_of_their_own() {
        let clips = [
            clip(0, "combat:rifle:idle", "base"), clip(1, "warthog_g:any:idle", "base"), clip(2, "ghost_d:any:idle", "base"),
            clip(3, "bunker_open:rifle:idle", "base"), clip(4, "corner_open_left:rifle:idle", "base"),
        ];
        let seats = [("warthog_g", "Gunner"), ("ghost_d", "Driver"), ("banshee_d", "Driver")];
        let seats = seats.into_iter().map(|(seat, role)| (seat.to_owned(), role.to_owned())).collect();
        let mut list = Clips::default();
        list.folded.extend(["mode-combat", "mode-warthog_g", "mode-ghost_d", "mode-bunker_open", "mode-corner_open_left"].map(str::to_owned));
        let said: Vec<String> = own(&list, &clips, "", &seats).into_iter().map(|line| match line {
            Line::Branch { name, count, note, depth, .. } => format!("{depth} {name} {count} {note}").trim_end().to_owned(),
            other => panic!("{other:?} is not a group"),
        }).collect();
        assert_eq!(said, [
            "0 combat 1", "0 In a seat 2", "1 ghost_d 1 Driver", "1 warthog_g 1 Gunner",
            "0 Behind cover 2", "1 bunker_open 1", "1 corner_open_left 1",
        ]);
    }

    #[test]
    fn clip_groups_page_and_name_order_is_unrestricted() {
        let clips: Vec<_> = (0..6).rev().map(|n| clip(n, &format!("combat:rifle:move_{n}"), "base")).collect();
        let mut list = Clips::default();
        let indexes = |list: &Clips| -> Vec<usize> {
            own(list, &clips, "", &BTreeMap::new()).into_iter().filter_map(|line| match line {
                Line::Own { clip, .. } => Some(clip.index),
                _ => None,
            }).collect()
        };
        assert_eq!(indexes(&list), [0, 1, 2, 3]);
        list.expanded.insert("class-combat:rifle".into());
        assert_eq!(indexes(&list), [0, 1, 2, 3, 4, 5]);
        list.folded.insert("mode-combat".into());
        assert!(indexes(&list).is_empty());
        list.by_name = true;
        assert_eq!(indexes(&list), [0, 1, 2, 3, 4, 5]);
    }
}

pub(super) fn rename_clip(app: &mut App, doc: u64, name: &str) -> Result<(), String> {
    if let Ok(graph) = app.anim_doc_tag(doc) {
        crate::ui::kit::rename::unique(name, app.anim_docs(graph).into_iter()
            .filter(|&other| other != doc)
            .filter_map(|other| app.anim_doc_info(other).ok().map(|info| info.name.as_str())))?;
    }
    app.anim_rename(doc, name)
}
