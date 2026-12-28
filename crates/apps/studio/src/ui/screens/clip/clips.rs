//! His clips, in the Clips pane: the new ones, then the graph's own under
//! who plays them and with what. A press shows one. While a clip is asked
//! what it starts from, a press starts a new one from the clip pressed.

use dear_imgui_rs::{ListClipper, StyleVar, Ui};

use super::super::model::parts::{thousands, tools};
use super::{act, bring};
use crate::app::App;
use crate::app::anim::AnimSummary;
use crate::app::anim::bench::{Act, Showing};
use crate::app::anim::view::Clip;
use crate::app::frame::plural;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::rename::Draft;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::kit::{bar, feedback};
use crate::ui::shell::Cx;

/// Why there is no file to pick.
pub(super) const NO_DIALOG: &str = "There is no file dialog here: clip.do's bring takes the path";

#[derive(Default)]
pub(super) struct Clips {
    typed: String,
    /// A press starts a new clip from the one pressed.
    from: bool,
    naming: Option<Draft<u64>>,
}

/// A row of the list.
#[derive(Debug)]
enum Line<'a> {
    Group(String),
    New { doc: u64, name: String, frames: usize },
    /// A new clip of another body.
    Other { doc: u64, name: String, map: String },
    Own(&'a AnimSummary),
}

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
fn own<'a>(clips: &'a [AnimSummary], typed: &str) -> Vec<Line<'a>> {
    let mut found: Vec<&AnimSummary> = clips.iter().filter(|c| c.name.to_lowercase().contains(typed)).collect();
    found.sort_by(|a, b| parts(&a.name)[..2].cmp(&parts(&b.name)[..2]).then(a.index.cmp(&b.index)));
    let mut out = Vec::new();
    let mut last = None;
    for clip in found {
        let [who, with, _] = parts(&clip.name);
        if last != Some([who, with]) {
            last = Some([who, with]);
            let words: Vec<&str> = [who, with].into_iter().filter(|w| !w.is_empty()).collect();
            out.push(Line::Group(if words.is_empty() { "By name".to_owned() } else { words.join(", ") }));
        }
        out.push(Line::Own(clip));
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
        out.extend(own(clips, &typed));
        out
    }

    /// `s` is none while the graph plays nothing.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, s: Option<&Showing>) {
        let (ui, room) = (cx.ui, cx.room);
        let Some(info) = cx.app.clip_info() else { return };
        tools(ui, || self.tools(cx, s));
        let hint = format!("Search {}", plural(info.animations.len(), "clip", "clips"));
        crate::ui::kit::layout::pane_search(ui, room[0], |area| {
            search(ui, "clips-find", Tip::new("Search the clips", "Shows only the clips with these words"), &hint, &mut self.typed, area.width())
        });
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
        if self.from {
            if Tool::new("clips-not-now", Icon::Close, "Not now", "Goes back to showing the clips you press").show(ui) {
                self.from = false;
            }
            bar::next(ui);
            bar::word(ui, "Press the one to start from");
            return;
        }
        if Tool::new("clips-new", Icon::New, "New clip", "A clip of 60 frames with nothing in it").show(ui) {
            act(cx.app, &new());
        }
        bar::next(ui);
        let none = s.is_none().then_some("There is no clip to copy");
        if Tool::new("clips-copy", Icon::Duplicate, "Copy it", "A new clip with the keys of the one shown").off(none).show(ui) {
            act(cx.app, &Act::Duplicate { clip: None, name: None });
        }
        bar::next(ui);
        let off = (!cx.studio.dialogs).then_some(NO_DIALOG);
        if Tool::new("clips-bring", Icon::Download, "Bring one in", "A clip out of a GLB or glTF file, on his bones").off(off).show(ui) {
            bring(cx.app);
        }
    }

    fn line(&mut self, cx: &mut Cx<'_, '_>, s: Option<&Showing>, line: &Line<'_>) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let shown = s.map(|s| s.clip);
        match line {
            Line::Group(words) => row::group(ui, words),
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
            Line::Own(clip) => self.own(cx, s, clip),
        }
    }

    fn own(&mut self, cx: &mut Cx<'_, '_>, s: Option<&Showing>, clip: &AnimSummary) {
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
        let row = Row::new(&id, parts(&clip.name)[2]).icon(Icon::Film).note(&note).list().selected(on, cx.focused).changed(edited).dim(clip.aim_grid || clip.error.is_some()).does(does);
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
            let said = own(&clips, typed).into_iter().map(|l| match l {
                Line::Group(words) => format!("[{words}]"),
                Line::Own(c) => parts(&c.name)[2].to_owned(),
                other => panic!("{other:?} is not the graph's"),
            });
            said.collect()
        };
        assert_eq!(words(""), ["[By name]", "bow", "[combat, rifle]", "idle", "fire", "[crouch, rifle]", "idle"]);
        assert_eq!(words("fire"), ["[combat, rifle]", "fire"]);
    }

    #[test]
    fn a_clip_says_how_it_plays_and_for_whom() {
        assert_eq!(whose(&clip(0, "combat:rifle:idle", "base")), "Whole body  combat, rifle");
        assert_eq!(whose(&clip(0, "combat:wave", "overlay")), "On top of the rest  combat");
        assert_eq!(whose(&clip(0, "new_clip", "replacement")), "In place of part");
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
