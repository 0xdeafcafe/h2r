//! The History pane (docs/apps/studio/design/tags.md, "Beside the form"):
//! the points a tag was kept at and the changes packages saved of it. A
//! click on a point lists the fields that differ from it, and **Put back**
//! makes the tag as it was then. A saved change opens in its package.

use dear_imgui_rs::Ui;
use map::TagId;
use ::workspace::journal::Row as Saved;

use super::changes::said;
use crate::app::changes_history::{author, when};
use crate::app::package_journal::ChangeRef;
use crate::app::tag_checkpoint::Differs;
use crate::app::tag_doc::{Access, TagEntry};
use crate::app::{Action, App, dates};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;
use crate::ui::tags::{go_to, keep};

/// A change a package saved of the tag.
struct Change {
    change: ChangeRef,
    package: String,
    at: String,
    by: String,
}

/// What the saved changes were read for.
type Of = (String, std::path::PathBuf, u64);

#[derive(Default)]
pub(super) struct History {
    of: Option<Of>,
    changes: Vec<Change>,
    errors: Vec<String>,
    /// The point compared with the tag, by name, and the tag it is of.
    point: Option<(TagId, String)>,
}

impl History {
    /// Read the saved changes of the tag named `tag` where they changed.
    fn sync(&mut self, app: &App, tag: &str) {
        let of = (tag.to_owned(), app.data_root(), app.package_sets.rev());
        if self.of.as_ref() == Some(&of) {
            return;
        }
        (self.changes, self.errors) = read(app, tag);
        self.of = Some(of);
    }
}

/// Every package's changes of `tag`, the latest first, and why a package
/// could not be read.
fn read(app: &App, tag: &str) -> (Vec<Change>, Vec<String>) {
    let (mut changes, mut errors) = (Vec::new(), Vec::new());
    let is = |name: &str| name.eq_ignore_ascii_case(tag);
    let holds = |row: &Saved| match row {
        Saved::Field(f) => is(&f.key),
        Saved::Patch(p) => is(&p.key),
        Saved::File(f) => f.item.as_ref().and_then(|i| i.tag.as_deref()).is_some_and(is),
        Saved::Item(i) => i.before.iter().chain(&i.after).filter_map(|i| i.tag.as_deref()).any(is),
        Saved::Header(_) => false,
    };
    for package in app.package_summaries().iter() {
        match app.change_list(&package.id) {
            Ok(all) => changes.extend(all.iter().filter(|c| c.rows.iter().any(holds)).map(|c| Change {
                change: ChangeRef::new(&package.id, c),
                package: package.name.clone(),
                at: c.at.clone(),
                by: c.by.clone(),
            })),
            Err(why) => errors.push(format!("{}: {why}", package.name)),
        }
    }
    changes.sort_by(|a, b| b.at.cmp(&a.at));
    (changes, errors)
}

/// A point the tag was kept at.
struct Point {
    name: String,
    at: u64,
}

/// A row of the pane.
enum Line<'a> {
    Head(&'static str),
    Point(&'a Point),
    /// A field that differs from the point over it.
    Field(&'a Differs),
    /// That none does.
    Same,
    Change(&'a Change),
}

fn lines<'a>(points: &'a [Point], open: Option<&str>, differs: &'a [Differs], changes: &'a [Change]) -> Vec<Line<'a>> {
    let mut out = Vec::new();
    if !points.is_empty() {
        out.push(Line::Head("Kept points"));
    }
    for p in points {
        out.push(Line::Point(p));
        if open == Some(p.name.as_str()) {
            if differs.is_empty() {
                out.push(Line::Same);
            }
            out.extend(differs.iter().map(Line::Field));
        }
    }
    if !changes.is_empty() {
        out.push(Line::Head("Saved changes"));
        out.extend(changes.iter().map(Line::Change));
    }
    out
}

/// What a row was asked for.
enum Did {
    Compare(String),
    PutBack(String),
    Go(String),
    Open(ChangeRef),
}

/// The pane, of the tag `t`.
pub(super) fn draw(cx: &mut Cx<'_, '_>, st: &mut History, t: &TagEntry) {
    let ui = cx.ui;
    let app = &mut *cx.app;
    let mut dock = Dock::new(ui, Area::here(ui, cx.room));
    if !t.name.starts_with('#') {
        st.sync(app, &::workspace::edits::key_text(&::tags::repo::TagKey::new(t.group, t.name.clone())));
    }
    let own = app.browsing().is_none() && t.access == Access::Edit;
    let points: Vec<Point> = if own {
        app.checkpoints().iter().rev().filter(|c| c.tag == t.id).map(|c| Point { name: c.name.clone(), at: c.at }).collect()
    } else {
        Vec::new()
    };
    let open = st.point.as_ref().filter(|(tag, _)| *tag == t.id).map(|(_, name)| name.clone());
    let open = open.filter(|name| points.iter().any(|p| p.name == *name));
    let differs = open.as_ref().map_or_else(Vec::new, |name| app.checkpoint_differs(t.id, name));

    let mut did = dock.top(size::PANE_TOOLS, |bar| {
        tools(ui, app, cx.actions, bar.width(), t.id, own, open.as_deref(), differs.is_empty())
    }).flatten();
    for why in &st.errors {
        dock.top(size::MESSAGE_ROW, |line| feedback::message(ui, feedback::Level::Error, why, line.width()));
    }
    let lines = lines(&points, open.as_deref(), &differs, &st.changes);
    dock.fill(|body| {
        if lines.is_empty() {
            let act = own.then_some(("Keep it as it is", "Names the tag as it is now, to come back to"));
            if feedback::empty(ui, "tag-history-none", Icon::Clock, "Nothing kept yet", "Keep a point before a change you may take back", act, body.size()) {
                keep::ask(t.id);
            }
        } else {
            let now = dates::now();
            row::Rows::default().actions().scroll(ui, "##tag-history-rows", body.size(), || {
                row::tree::clipped(ui, 0..lines.len(), None, |i| match &lines[i] {
                    Line::Point(p) => (0, Some(open.as_deref() == Some(p.name.as_str())), false),
                    Line::Field(_) | Line::Same => (1, None, false),
                    Line::Head(_) | Line::Change(_) => (0, None, false),
                }, |i| {
                    if let Some(asked) = line(ui, app, t.id, &lines[i], open.as_deref(), now, cx.focused) {
                        did = Some(asked);
                    }
                });
            });
        }
    });
    match did {
        Some(Did::Compare(name)) if open.as_ref() == Some(&name) => st.point = None,
        Some(Did::Compare(name)) => st.point = Some((t.id, name)),
        Some(Did::PutBack(name)) => {
            if let Err(why) = app.checkpoint_restore(t.id, &name) {
                app.error(why);
            }
        }
        Some(Did::Go(path)) => go_to(app, t.id, &path, cx.actions),
        Some(Did::Open(change)) => app.open_change(&change.package, &change.id),
        None => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn tools(ui: &Ui, _app: &mut App, _actions: &mut Vec<Action>, width: f32, tag: TagId, own: bool, open: Option<&str>, same: bool) -> Option<Did> {
    let all = Button::new("tag-history-all", "All of History", "Everything that was done, before and after, and the way back to it").tone(Tone::Link);
    let all_width = all.natural(ui);
    let show_all = 2.0 * size::TOOL + all_width + 2.0 * space::EDGE < width;
    let mut did = None;
    bar::pane_tools(ui, width, if show_all { all_width } else { 0.0 }, |end| match end {
        bar::End::Left => {
            let off = (!own).then_some("Only a tag that can be edited here is kept");
            if Tool::new("tag-history-keep", Icon::Pin, "Keep it as it is", "Names the tag as it is now, to come back to").off(off).show(ui) {
                keep::ask(tag);
            }
            bar::next(ui);
            let off = match (open, same) {
                (None, _) => Some("Pick a kept point first"),
                (_, true) => Some("The tag is as it was then"),
                _ => None,
            };
            if Tool::new("tag-history-back", Icon::Undo, "Put back", "Makes the tag as it was at the point; one Undo takes it back").off(off).show(ui) {
                did = open.map(|name| Did::PutBack(name.to_owned()));
            }
        }
        bar::End::Right if show_all => {
            if bar::centred(ui, size::button(), || all.show(ui)) {
                #[cfg(feature = "native")]
                _actions.push(Action::Go(crate::app::shell::Dest::Key(crate::app::shell::LinkPage::History.key().into())));
                #[cfg(not(feature = "native"))]
                _app.open_tool_page(crate::app::shell::LinkPage::History);
            }
        }
        bar::End::Right => {}
    });
    did
}

fn line(ui: &Ui, app: &App, tag: TagId, line: &Line<'_>, open: Option<&str>, now: u64, focused: bool) -> Option<Did> {
    match line {
        Line::Head(words) => {
            row::group_height(ui, words, size::TREE_ROW);
            None
        }
        Line::Point(p) => {
            let on = open == Some(p.name.as_str());
            let hit = Row::new(&format!("tag-point-{}", p.name), &p.name)
                .icon(Icon::Pin)
                .note(&dates::ago(now, p.at))
                .tree(0, Some(on))
                .does("A click lists what differs from it")
                .trail_on_hover(Icon::Undo, "Put back", "Makes the tag as it was then; one Undo takes it back")
                .selected(on, focused)
                .show(ui);
            if hit.trail {
                return Some(Did::PutBack(p.name.clone()));
            }
            (hit.clicked || hit.fold.is_some()).then(|| Did::Compare(p.name.clone()))
        }
        Line::Same => {
            Row::new("tag-point-same", "Nothing differs from it").tree(1, None).dim(true).does("The tag is as it was then").show(ui);
            None
        }
        Line::Field(d) => {
            let doc = app.shown_tags();
            let path = d.path.as_str();
            let words = d.path.words().replace(" \u{203a} ", ", ");
            let values = format!("{} \u{2192} {}", said(doc, tag, path, &d.then), said(doc, tag, path, &d.now));
            let does = "Then, and now. A click goes to the field";
            let hit = Row::new(&format!("tag-point-field-{path}"), &words).note(&values).tree(1, None).does(does).show(ui);
            (hit.clicked || hit.opened).then(|| Did::Go(path.to_owned()))
        }
        Line::Change(c) => {
            let does = format!("{}, {}. A click opens the change", when(&c.at), author(&c.by));
            let id = format!("tag-history-{}-{}", c.change.package, c.change.id);
            let hit = Row::new(&id, &c.change.name).icon(Icon::Package).note(&c.package).tree(0, None).does(&does).show(ui);
            hit.clicked.then(|| Did::Open(c.change.clone()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::field_addr::FieldPath;
    use serde_json::json;

    #[test]
    fn a_point_that_is_open_lists_what_differs_under_it() {
        let points = [Point { name: "late".into(), at: 2 }, Point { name: "early".into(), at: 1 }];
        let differs = [Differs { path: FieldPath::new("speed"), then: json!(1), now: json!(2) }];
        assert_eq!(lines(&points, None, &differs, &[]).len(), 3);
        let open = lines(&points, Some("late"), &differs, &[]);
        assert!(matches!(open[..], [Line::Head(_), Line::Point(_), Line::Field(_), Line::Point(_)]));
        let same = lines(&points, Some("early"), &[], &[]);
        assert!(matches!(same[3], Line::Same));
        assert!(lines(&[], None, &[], &[]).is_empty());
    }
}
