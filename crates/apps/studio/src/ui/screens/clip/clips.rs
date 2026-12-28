//! His clips, in the Clips pane: the new ones, then the graph's own under
//! who plays them and with what. A press shows one. While a clip is asked
//! what it starts from, a press starts a new one from the clip pressed.

use std::collections::BTreeSet;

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
}

/// A row of the list.
#[derive(Debug)]
enum Line<'a> {
    Group(String),
    Branch { key: String, name: String, count: usize, depth: usize, open: bool },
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

/// The graph's clips with `typed` in their names, under who plays them.
fn own<'a>(list: &Clips, clips: &'a [AnimSummary], typed: &str) -> Vec<Line<'a>> {
    let mut found: Vec<&AnimSummary> = clips.iter().filter(|c| c.name.to_lowercase().contains(typed)).collect();
    if list.by_name {
        found.sort_by_cached_key(|clip| clip.name.to_lowercase());
        return found.into_iter().map(|clip| Line::Own { clip, depth: 0, full_name: true }).collect();
    }
    found.sort_by(|a, b| parts(&a.name)[..2].cmp(&parts(&b.name)[..2]).then(a.index.cmp(&b.index)));
    let mut out = Vec::new();
    let open = |key: &str| !typed.is_empty() || !list.folded.contains(key);
    for mode in found.chunk_by(|a, b| parts(&a.name)[0] == parts(&b.name)[0]) {
        let name = parts(&mode[0].name)[0];
        let key = format!("mode-{name}");
        let shown = open(&key);
        out.push(Line::Branch {
            key: key.clone(), name: if name.is_empty() { "Other clips" } else { name }.to_owned(),
            count: mode.len(), depth: 0, open: shown,
        });
        if !shown {
            continue;
        }
        for class in mode.chunk_by(|a, b| parts(&a.name)[1] == parts(&b.name)[1]) {
            let with = parts(&class[0].name)[1];
            let (key, depth) = if with.is_empty() {
                (key.clone(), 1)
            } else {
                let key = format!("class-{name}:{with}");
                let shown = open(&key);
                out.push(Line::Branch { key: key.clone(), name: with.to_owned(), count: class.len(), depth: 1, open: shown });
                if !shown {
                    continue;
                }
                (key, 2)
            };
            let long = typed.is_empty() && class.len() > FIRST_CLIPS;
            let limit = if long && !list.expanded.contains(&key) { FIRST_CLIPS } else { class.len() };
            out.extend(class.iter().take(limit).map(|&clip| Line::Own { clip, depth, full_name: false }));
            if long {
                out.push(Line::More { key, count: class.len(), depth });
            }
        }
    }
    out
}

impl Clips {
    /// Ask which clip a new one starts from.
    pub(super) fn ask(&mut self) {
        self.from = true;
    }

    fn lines<'a>(&self, app: &App, s: Option<&Showing>, clips: &'a [AnimSummary]) -> Vec<Line<'a>> {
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
        out.extend(own(self, clips, &typed));
        if !self.by_name && !self.from && typed.is_empty()
            && let Some(graph) = app.clip_graph_read()
        {
            let key = "from-another-graph";
            let open = !self.folded.contains(key);
            out.push(Line::Branch { key: key.to_owned(), name: "From another graph".into(), count: graph.parents.len(), depth: 0, open });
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
        let lines = self.lines(cx.app, s, &info.animations);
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
            Line::Branch { key, name, count, depth, open } => {
                let count = if key == "from-another-graph" && *count == 0 { "none".into() } else { thousands(*count) };
                let hit = Row::new(&format!("clips-{key}"), name).tree(*depth, Some(*open))
                    .note(&count).does("Open or fold this group").show(ui);
                if let Some(open) = hit.fold.or_else(|| hit.clicked.then_some(!*open)) {
                    if open { self.folded.remove(key); } else { self.folded.insert(key.clone()); }
                }
            }
            Line::More { key, count, depth } => {
                let expanded = self.expanded.contains(key);
                let label = if expanded { "Show fewer".to_owned() } else { format!("Show all {}", thousands(*count)) };
                if Row::new(&format!("clips-more-{key}"), &label).tree(*depth, None)
                    .does("Change how many clips in this group are listed").show(ui).clicked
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
            let said = own(&Clips::default(), &clips, typed).into_iter().map(|l| match l {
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
    fn clip_groups_page_and_name_order_is_unrestricted() {
        let clips: Vec<_> = (0..6).rev().map(|n| clip(n, &format!("combat:rifle:move_{n}"), "base")).collect();
        let mut list = Clips::default();
        let indexes = |list: &Clips| -> Vec<usize> {
            own(list, &clips, "").into_iter().filter_map(|line| match line {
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
