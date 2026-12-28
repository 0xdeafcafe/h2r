//! The Changes pane (docs/apps/studio/design/tags.md, "Beside the form"):
//! each field that differs from the game's under the tag it is of, with the
//! old and the new value. A click goes to the field and the arrow puts it
//! back: an unsaved value to the saved one, a saved one to the disc's, a
//! value of the open level alone to what it is everywhere. The rows are the
//! Changes account's (`tags::changes::records`), which the bar and Save
//! count too.

use std::collections::{BTreeMap, BTreeSet};

use dear_imgui_rs::Ui;
use map::TagId;
use serde_json::Value;
use ::tags::registry::{Field, Kind};

use super::levels::{self, Levels};
use crate::app::level_values::{FieldValues, Reach};
use crate::app::tag_api;
use crate::app::tag_changes::{Counts, Record, SaveReceipt, State};
use crate::app::tag_doc::TagDoc;
use crate::app::model_view::shape::ShapeChange;
use crate::app::{Action, App, TagAction, ToolKind, edit_lines, field_says};
use crate::fields::row as field_row;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Change;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{Row, legend};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::Touch;
use crate::ui::shell::Cx;
use crate::ui::tags::{changes as account, class, go_to, go_to_tag};

const COPY: &str = "##tag-changes-copy-to";
const FILTER: &str = "##tag-changes-show";

/// The changes the pane keeps to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum Only {
    Unsaved,
    Saved,
    Skipped,
    NeedsExport,
}

impl Only {
    const ALL: [Only; 4] = [Only::Unsaved, Only::Saved, Only::Skipped, Only::NeedsExport];

    fn words(self) -> (&'static str, &'static str) {
        match self {
            Only::Unsaved => ("Not saved", "What no package holds yet"),
            Only::Saved => ("Saved", "What a package holds"),
            Only::Skipped => ("Left out here", "What a package holds and this level does not take"),
            Only::NeedsExport => ("Only in an exported level", "What no package can hold"),
        }
    }

    fn count(self, c: &Counts) -> usize {
        match self {
            Only::Unsaved => c.unsaved + c.failed,
            Only::Saved => c.saved + c.off,
            Only::Skipped => c.skipped,
            Only::NeedsExport => c.needs_export,
        }
    }

    fn keeps(self, s: &State) -> bool {
        matches!(
            (self, s),
            (Only::Unsaved, State::Unsaved | State::Failed(_))
                | (Only::Saved, State::Saved | State::Off)
                | (Only::Skipped, State::Skipped(_))
                | (Only::NeedsExport, State::NeedsExport(_))
        )
    }
}

/// What a change goes back to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Back {
    Saved,
    Disc,
    /// The open level's own value goes: it is what it is everywhere.
    Everywhere,
}

impl Back {
    fn does(self) -> &'static str {
        match self {
            Back::Saved => "To the value that is saved",
            Back::Disc => "To the value the game shipped with",
            Back::Everywhere => "To the value it has in every other level",
        }
    }
}

/// One change as its row says it.
#[derive(Clone, Debug, PartialEq)]
struct Line {
    tag: TagId,
    path: String,
    words: String,
    /// The old and the new value.
    values: String,
    /// Where it stands and what a click does.
    does: String,
    unsaved: bool,
    change: Change,
    back: Option<Back>,
    /// The package that holds it, its patch there, and whether that is on.
    patch: Option<(String, String, bool)>,
    /// It is a mesh that was edited, not a field: a click goes to Shape.
    shape: bool,
}

/// The pane's own choices, and the rows it last made.
#[derive(Default)]
pub(in crate::ui) struct View {
    /// Every tag's changes, not the shown one's.
    pub all: bool,
    pub only: Option<Only>,
    /// The row last picked.
    picked: Option<(TagId, String)>,
    shut: BTreeSet<TagId>,
    /// What **Copy to** last wrote, the package it copied from and the tag
    /// (`<group>:<path>`), so that one can give them up.
    copied: Option<(SaveReceipt, String, String)>,
    /// The records the lines were made from, and what else they read.
    made: Option<(Made, Vec<Line>)>,
    /// The change whose levels are asked about.
    levels: Option<Levels>,
}

#[derive(Clone, Debug, PartialEq)]
struct Made {
    rev: u64,
    load: Option<u64>,
    records: Vec<Record>,
    shapes: Vec<ShapeChange>,
    /// The level holds what no Save has taken.
    dirty: bool,
}

/// A number as short as it reads whole: `1.0`, `0.21`.
fn number(f: f64) -> String {
    format!("{:?}", f as f32 + 0.0)
}

/// A value as a row says it. A tag is its name alone.
fn words(v: &Value) -> String {
    match v {
        Value::Null => "none".to_owned(),
        Value::String(s) => s.rsplit('\\').next().unwrap_or(s).to_owned(),
        Value::Number(n) if n.is_f64() => n.as_f64().map_or_else(String::new, number),
        Value::Array(items) if items.is_empty() => "none".to_owned(),
        Value::Array(items) => items.iter().map(words).collect::<Vec<_>>().join(", "),
        other => account::value_words(other),
    }
}

/// `v` of the field `f`, as its form writes it: an angle in degrees, a
/// choice and a switch by the names their lists have.
fn of_field(f: &Field, v: &Value) -> String {
    if field_row::is_angle(f) {
        return words(&field_row::degrees_json(v));
    }
    field_says::named(f, v).unwrap_or_else(|| words(v))
}

/// The value `v` of the field at `path`, in the units its form shows.
pub(super) fn said(doc: &TagDoc, tag: TagId, path: &str, v: &Value) -> String {
    match tag_api::resolve(doc, tag, path) {
        Ok((_, _, f)) => of_field(&f, v),
        Err(_) => words(v),
    }
}

/// The path of a change in words: the entries it is in, and what the form
/// calls the field. The parts a kind is built on are not said.
fn place(doc: &TagDoc, tag: TagId, r: &Record) -> String {
    let path = r.addr.path.field();
    let mut parts: Vec<String> = path
        .split('.')
        .filter_map(|step| step.strip_suffix(']')?.split_once('['))
        .map(|(list, i)| format!("{} {i}", field_row::words(list)))
        .collect();
    if !path.ends_with(']') {
        let last = || field_row::words(path.rsplit('.').next().unwrap_or(path));
        parts.push(tag_api::resolve(doc, tag, path).map_or_else(|_| last(), |(_, _, f)| field_row::label(&f)));
    }
    parts.join(", ")
}

/// The value the bytes `b` of a field are.
fn read(doc: &TagDoc, tag: TagId, at: u32, f: &Field, b: &[u8]) -> String {
    if let Some(to) = tag_api::reference_target(&f.kind, b) {
        return tag_api::display_name(doc, to);
    }
    of_field(f, &tag_api::value_of(doc, tag, at, f, b))
}

/// The one field at `path`, when it has a value of its own: a list, its
/// entries and data have none.
fn plain(doc: &TagDoc, tag: TagId, path: &str) -> Option<(u32, Field)> {
    let (at, _, f) = tag_api::resolve(doc, tag, path).ok()?;
    (!matches!(f.kind, Kind::Block(_) | Kind::Data | Kind::Pad { .. })).then_some((at, f))
}

/// Where a change stands, in the tooltip's words.
fn stands(r: &Record) -> String {
    let of = r.package.as_deref().unwrap_or("a package");
    match &r.state {
        State::Unsaved => "Not saved yet".to_owned(),
        State::Saved => format!("Saved in {of}"),
        State::Off => format!("Turned off in {of}"),
        State::Skipped(why) => format!("In {of}, and left out here: {why}"),
        State::NeedsExport(why) => format!("Only an exported level can hold it: {why}"),
        State::Failed(why) => format!("Not saved: {why}"),
    }
}

/// The row of `r`; `own` is the level's own value there, if it has one.
fn line(doc: &TagDoc, r: &Record, own: Option<&FieldValues>, locked: bool) -> Line {
    let path = r.addr.path.as_str().to_owned();
    let tag = r.addr.tag;
    let unsaved = r.state.is_unsaved();
    let change = if r.reach == Some(Reach::Level) { Change::Level } else { Change::Everywhere };
    let own = own.filter(|_| change == Change::Level);
    let field = plain(doc, tag, &path);
    let was = |bytes: Option<Vec<u8>>, at: u32, f: &Field| bytes.map_or_else(|| "none".to_owned(), |b| read(doc, tag, at, f, &b));
    let (old, new) = match &field {
        Some((at, f)) => {
            let old = match own.and_then(|v| v.everywhere.as_ref()) {
                Some(v) => said(doc, tag, &path, v),
                None if unsaved => was(field_row::saved_bytes(doc, tag, *at, f), *at, f),
                None => was(field_row::disc_bytes(doc, tag, *at, f), *at, f),
            };
            (old, was(doc.read(tag, at + f.offset, f.kind.width()), *at, f))
        }
        None => (words(if unsaved { &r.saved } else { &r.disc }), words(&r.draft)),
    };
    // An entry is there or not: it has no value before.
    let entry = ["element", "list"].iter().any(|k| r.draft.get(k).is_some());
    let values = if r.saved.get("index").is_some() {
        words(&r.saved)
    } else if entry || old == new {
        new
    } else {
        format!("{old} \u{2192} {new}")
    };
    let back = match (&field, &r.state) {
        (None, _) | (_, State::Off) => None,
        _ if locked => None,
        _ if own.is_some_and(|v| v.why.is_none()) => Some(Back::Everywhere),
        _ if unsaved => Some(Back::Saved),
        _ => Some(Back::Disc),
    };
    let name = place(doc, tag, r);
    Line {
        tag,
        words: if name.is_empty() { "The tag".to_owned() } else { name },
        values,
        does: format!("{}. A click goes to the field", stands(r)),
        unsaved,
        change,
        back,
        patch: r.package.clone().zip(r.patch.clone()).map(|(package, id)| (package, id, r.state != State::Off)),
        path,
        shape: false,
    }
}

/// The row of an edited mesh.
fn shape_line(c: &ShapeChange, unsaved: bool) -> Line {
    let stands = if unsaved { "Not saved yet" } else { "Saved with the level" };
    Line {
        tag: c.mode,
        path: format!("shape-{}", c.section),
        words: format!("Shape of {}", c.part),
        values: c.did.join(", "),
        does: format!("{stands}. A click goes to Shape"),
        unsaved,
        change: Change::Everywhere,
        back: None,
        patch: None,
        shape: true,
    }
}

fn lines(app: &mut App, records: &[Record], only: Option<TagId>) -> Vec<Line> {
    let own: BTreeMap<(TagId, String), FieldValues> = if records.iter().any(|r| r.reach == Some(Reach::Level)) {
        app.level_values(only).unwrap_or_default().into_iter().map(|v| ((v.tag, v.path.clone()), v)).collect()
    } else {
        BTreeMap::new()
    };
    let browsing = app.browsing().is_some();
    let doc = app.shown_tags();
    let mut shader = app.shader_words();
    records
        .iter()
        .map(|r| {
            let key = (r.addr.tag, r.addr.path.as_str().to_owned());
            let mut line = line(doc, r, own.get(&key), browsing || doc.refusal(r.addr.tag).is_some());
            // A shader's compiled values have no name of their own in the
            // tag: the material's form has worked out what each is for.
            if let Some(name) = shader(line.tag, &line.path) {
                line.words = name;
            }
            line
        })
        .collect()
}

/// Put `line` back.
fn put_back(app: &mut App, line: &Line, actions: &mut Vec<Action>) {
    let done = match line.back {
        None => return,
        Some(Back::Everywhere) => app.level_clear(line.tag, &line.path).map(drop),
        Some(back) => tag_api::reset_to(app.shown_tags(), line.tag, &line.path, back == Back::Disc).map(|action| {
            if let Some(action) = action {
                actions.push(Action::Tag(action));
                actions.push(Action::Tag(TagAction::Seal));
            }
        }),
    };
    if let Err(why) = done {
        app.error(why);
    }
}

/// Take the patch that holds a change in its package, or leave it out.
fn turn(app: &mut App, (package, id, on): &(String, String, bool)) {
    if let Err(why) = app.patches_edit(package, |list| ::workspace::patches::toggle(list, id, !on)) {
        app.error(why);
    }
}

/// What a row's menu was asked for.
enum Did {
    Go,
    Back,
    Turn,
    Levels,
}

fn row_menu(ui: &Ui, id: &str, at: &Touch, line: &Line) -> Option<Did> {
    let _menu = menu::context(ui, id, at)?;
    let mut asked = None;
    if MenuRow::new("tag-change-go", "Go to the field").does("Shows it in the form").icon(Icon::Open).show(ui) {
        asked = Some(Did::Go);
    }
    let off = line.back.is_none().then_some("Undo takes this one back, or its package does");
    let does = line.back.map_or("Takes the change back", Back::does);
    if MenuRow::new("tag-change-back", "Put it back").does(does).icon(Icon::Undo).off(off).show(ui) {
        asked = Some(Did::Back);
    }
    if let Some((package, _, on)) = &line.patch {
        menu::rule(ui);
        let words = format!("On in {package}");
        if MenuRow::new("tag-change-on", &words).does("Off, the package keeps it and no level takes it").check(*on).show(ui) {
            asked = Some(Did::Turn);
        }
        if MenuRow::new("tag-change-levels", "Levels it is for\u{2026}").does("Chooses which levels take this change").icon(Icon::Level).show(ui) {
            asked = Some(Did::Levels);
        }
    }
    asked
}

/// A row of the tree.
enum Item<'a> {
    Tag(TagId, usize),
    Change(&'a Line),
}

fn tree<'a>(lines: &[&'a Line], shut: &BTreeSet<TagId>) -> Vec<Item<'a>> {
    let mut by_tag: BTreeMap<TagId, Vec<&'a Line>> = BTreeMap::new();
    for l in lines {
        by_tag.entry(l.tag).or_default().push(l);
    }
    let mut out = Vec::new();
    for (tag, own) in by_tag {
        out.push(Item::Tag(tag, own.len()));
        if !shut.contains(&tag) {
            out.extend(own.into_iter().map(Item::Change));
        }
    }
    out
}

/// How many changes the pane lists of the tag `id`.
pub(super) fn count(cx: &mut Cx<'_, '_>, id: TagId) -> usize {
    cx.app.shape_changes(Some(id)).len() + account::records(cx.app, &mut cx.studio.tags.changes, Some(id), true).len()
}

/// The pane, of the tag `id`.
pub(super) fn draw(cx: &mut Cx<'_, '_>, id: TagId) {
    crate::ui::tags::receipt::in_changes(cx);
    let ui = cx.ui;
    let mut dock = Dock::new(ui, Area::here(ui, cx.room));
    let st = &mut cx.studio.tags;
    let mine = account::records(cx.app, &mut st.changes, Some(id), true).to_vec();
    let view = &mut st.changes_view;
    let records = if view.all { account::records(cx.app, &mut st.changes, None, true).to_vec() } else { mine.clone() };
    let mut counts = Counts::of(&records);
    let dirty = cx.app.tool_dirty(ToolKind::Scenario);
    let shapes = cx.app.shape_changes((!view.all).then_some(id));
    let made = Made { rev: cx.app.shown_tags().rev(), load: cx.app.shown_tags().for_rev, records, shapes, dirty };
    *(if dirty { &mut counts.unsaved } else { &mut counts.saved }) += made.shapes.len();
    if view.made.as_ref().is_none_or(|(of, _)| *of != made) {
        let only = (!view.all).then_some(id);
        let mut lines = lines(cx.app, &made.records, only);
        lines.extend(made.shapes.iter().map(|c| shape_line(c, dirty)));
        view.made = Some((made, lines));
    }
    let (made, all) = view.made.take().unwrap_or_else(|| (Made { rev: 0, load: None, records: Vec::new(), shapes: Vec::new(), dirty }, Vec::new()));
    let only = view.only;
    let shape = if dirty { State::Unsaved } else { State::Saved };
    let states = made.records.iter().map(|r| &r.state).chain(made.shapes.iter().map(|_| &shape));
    let shown: Vec<&Line> = all.iter().zip(states).filter(|(_, s)| only.is_none_or(|o| o.keeps(s))).map(|(l, _)| l).collect();

    dock.top(size::PANE_TOOLS, |bar| tools(ui, bar.width(), cx.app, view, id, &mine, &shown, &counts, cx.actions));
    if view.copied.is_some() {
        dock.top(size::MESSAGE_ROW + size::button() + space::GROUP, |receipt| copied(ui, cx.app, view, receipt));
    }
    dock.fill(|body| {
        let level = cx.app.shown_map_name().map(str::to_owned);
        let legend_height = if level.is_some() { size::row() * 2.0 } else { size::row() };
        let mut list = Dock::new(ui, body);
        let show_key = body.height() >= legend_height + size::row() * 2.0;
        if show_key {
            list.cut(Edge::Bottom, Len::Is(legend_height));
        }
        let room = list.rest();
        layout::column_wide(ui, body.width(), |column| {
            if shown.is_empty() {
                let clear = all.is_empty();
                // A line's mouth is no field of its tag.
                let mouth = clear && !view.all && cx.app.mouths_unsaved(Some(id));
                let words = match (clear, view.all) {
                    (true, false) if mouth => "Its mouth is changed. Save keeps it.",
                    (true, false) => "No changes in this tag",
                    (true, true) => "No changes in this level",
                    (false, _) => "No matches. Choose Every change in Show.",
                };
                if clear && !view.all && room.height() >= size::row() * 2.0 && let Some(tag) = cx.app.shown_tags().tag(id) {
                    let icon = class::icon(tag.group);
                    let name = tag_api::display_name(cx.app.shown_tags(), id);
                    column.band(size::row(), |_| {
                        let _bold = crate::ui::kit::words::push_bold(ui);
                        let hit = Row::new("tag-changes-none", &name).icon(icon)
                            .list().note(if mouth { "1" } else { "0" }).does("Go to the tag").show(ui);
                        if hit.clicked || hit.opened {
                            go_to_tag(cx.app, id, cx.actions);
                        }
                    });
                }
                column.band(size::row(), |_| crate::ui::kit::row::group(ui, words));
            } else if room.height() >= size::row() {
                column.put(|_| rows(ui, cx.app, view, &shown, room.size(), cx.focused, cx.actions));
            }
            if show_key {
                column.band(size::row(), |_| legend(ui, Change::Everywhere, "Changed for every level"));
                if let Some(level) = level {
                    column.band(size::row(), |_| legend(ui, Change::Level, &format!("Changed for {level} only")));
                }
            }
        });
    });
    view.made = Some((made, all));
    levels::draw(ui, cx.app, &mut view.levels);
}

fn rows(ui: &Ui, app: &mut App, view: &mut View, shown: &[&Line], room: [f32; 2], focused: bool, actions: &mut Vec<Action>) {
    let items = tree(shown, &view.shut);
    let room = [room[0], room[1].min(items.len() as f32 * size::TREE_ROW)];
    let mut fold = None;
    let (mut back, mut turned, mut levels) = (None, None, None);
    crate::ui::kit::row::Rows::default().actions().scroll(ui, "##tag-changes-rows", room, || {
        let picked = view.picked.clone();
        let shut = &view.shut;
        crate::ui::kit::row::tree::clipped(ui, 0..items.len(), None, |i| match &items[i] {
            Item::Tag(tag, _) => (0, Some(!shut.contains(tag)), false),
            Item::Change(l) => (1, None, picked.as_ref().is_some_and(|(tag, path)| *tag == l.tag && *path == l.path)),
        }, |i| {
            match &items[i] {
                Item::Tag(tag, n) => {
                    let doc = app.shown_tags();
                    let Some(t) = doc.tag(*tag) else { return };
                    let name = tag_api::display_name(doc, *tag);
                    let open = !view.shut.contains(tag);
                    let _bold = crate::ui::kit::words::push_bold(ui);
                    let hit = Row::new(&format!("tag-changes-{:08x}", tag.0), &name)
                        .icon(class::icon(t.group))
                        .note(&n.to_string())
                        .tree(0, Some(open))
                        .does(&t.name)
                        .show(ui);
                    if hit.opened {
                        go_to_tag(app, *tag, actions);
                    } else if hit.clicked || hit.fold.is_some() {
                        fold = Some((*tag, hit.fold.unwrap_or(!open)));
                    }
                }
                Item::Change(l) => {
                    let id = format!("tag-change-{:08x}-{}", l.tag.0, l.path);
                    let picked = view.picked.as_ref().is_some_and(|(tag, path)| *tag == l.tag && *path == l.path);
                    let mut row = Row::new(&id, &l.words).note(&l.values).tree(1, None).does(&l.does);
                    row = row.changed(l.unsaved).change(l.change).selected(picked, focused);
                    if let Some(to) = l.back {
                        row = row.trail_on_hover(Icon::Undo, "Put it back", to.does());
                    }
                    let hit = row.show(ui);
                    let asked = row_menu(ui, &id, &hit.at, l);
                    if hit.trail || matches!(asked, Some(Did::Back)) {
                        back = Some(*l);
                    } else if matches!(asked, Some(Did::Turn)) {
                        turned = l.patch.clone();
                    } else if matches!(asked, Some(Did::Levels)) {
                        levels = l.patch.as_ref().map(|(package, id, _)| (package.clone(), id.clone(), l.words.clone()));
                    } else if hit.clicked || hit.opened || matches!(asked, Some(Did::Go)) {
                        view.picked = Some((l.tag, l.path.clone()));
                        if l.shape {
                            app.model_view.state_for(l.tag).shape = true;
                            actions.push(app.brings(l.tag));
                        } else {
                            go_to(app, l.tag, &l.path, actions);
                        }
                    }
                }
            }
        });
    });
    if let Some((tag, open)) = fold {
        if open {
            view.shut.remove(&tag);
        } else {
            view.shut.insert(tag);
        }
    }
    if let Some(line) = back {
        put_back(app, line, actions);
    }
    if let Some(patch) = turned {
        turn(app, &patch);
    }
    if let Some((package, id, words)) = levels {
        match Levels::of(app, &package, &id, &words) {
            Ok(ask) => view.levels = Some(ask),
            Err(why) => app.error(why),
        }
    }
}

/// The packages that hold a saved change of the tag, by id.
fn holders(mine: &[Record]) -> Vec<String> {
    let held = mine.iter().filter(|r| matches!(r.state, State::Saved | State::Skipped(_)) && r.patch.is_some());
    held.filter_map(|r| r.package.clone()).collect::<BTreeSet<_>>().into_iter().collect()
}

#[allow(clippy::too_many_arguments)]
fn tools(ui: &Ui, width: f32, app: &mut App, view: &mut View, id: TagId, mine: &[Record], shown: &[&Line], counts: &Counts, actions: &mut Vec<Action>) {
    let picked = view.picked.as_ref().and_then(|(tag, path)| shown.iter().find(|l| l.tag == *tag && l.path == *path));
    let off = match picked {
        None => Some("Pick a change first"),
        Some(l) if l.back.is_none() => Some("Undo takes this one back, or its package does"),
        Some(_) => None,
    };
    bar::pane_tools(ui, width, size::PANE_MENU, |end| match end {
        bar::End::Left => {
            if Tool::new("tag-changes-back", Icon::Undo, "Put it back", "Takes the picked change back").off(off).show(ui)
                && let Some(line) = picked
            {
                put_back(app, line, actions);
            }
            bar::next(ui);
            let from = holders(mine);
            let off = from.is_empty().then_some("No package holds a change of this tag");
            if Tool::new("tag-changes-copy", Icon::Copy, "Copy to another package", "Writes this tag's saved changes there as well").more().off(off).show(ui) {
                menu::open_below(ui, COPY, false);
            }
            if let Some(_list) = menu::popup(ui, COPY) {
                copy_rows(ui, app, view, id, &from);
            }
        }
        bar::End::Right => {
            let on = view.all || view.only.is_some();
            if Tool::new("tag-changes-filter", Icon::Filter, "Show", "Lists this tag's changes or every tag's, and which of them").more().on(on).show(ui) {
                menu::open_below(ui, FILTER, false);
            }
            if let Some(_list) = menu::popup(ui, FILTER) {
                if MenuRow::new("tag-changes-this", "This tag").does("Lists what is changed in the tag in front").radio(!view.all).show(ui) {
                    view.all = false;
                }
                if MenuRow::new("tag-changes-every", "Every changed tag").does("Lists what is changed in any tag of the level").radio(view.all).show(ui) {
                    view.all = true;
                }
                menu::rule(ui);
                if MenuRow::new("tag-changes-any", "Every change").does("Saved or not").radio(view.only.is_none()).show(ui) {
                    view.only = None;
                }
                for (n, only) in Only::ALL.into_iter().enumerate() {
                    let (words, does) = only.words();
                    let count = only.count(counts);
                    let none = (count == 0).then_some("There are none");
                    let shown = if count == 0 { words.to_owned() } else { format!("{words}, {count}") };
                    if MenuRow::new(&format!("tag-changes-only-{n}"), &shown).does(does).radio(view.only == Some(only)).off(none).show(ui) {
                        view.only = Some(only);
                    }
                }
                menu::rule(ui);
                let words = format!("Put in {}", app.package_name(&app.write_target_name()));
                if MenuRow::from_label(&format!("{words}##tag-changes-put")).icon(Icon::Package)
                    .does("Saves this tag's changes there, and no other tag's").off(app.put_refusal(id)).show(ui) {
                    app.put_in_package(id);
                }
            }
        }
    });
}

/// The packages this tag's saved changes can be copied to.
fn copy_rows(ui: &Ui, app: &mut App, view: &mut View, id: TagId, from: &[String]) {
    let packages = app.local_packages();
    let Some(tag) = edit_lines::tag_ref(app.shown_tags(), id) else { return };
    for f in from {
        let name = packages.iter().find(|(p, _)| p == f).map_or(f.as_str(), |(_, name)| name.as_str());
        menu::group(ui, &format!("From {name}, to"));
        let others: Vec<_> = packages.iter().filter(|(p, _)| p != f).collect();
        if others.is_empty() {
            MenuRow::new(&format!("copy-{f}-none"), "No other package").off(Some("Make another package first")).show(ui);
        }
        for (to, name) in others {
            let row = format!("copy-{f}-{to}");
            if MenuRow::new(&row, name).does("Copies the changes there").icon(Icon::Package).show(ui) {
                match app.copy_changes(&tag, f, to) {
                    Ok(receipt) => view.copied = Some((receipt, f.clone(), tag.clone())),
                    Err(why) => app.error(why),
                }
            }
        }
    }
}

/// What the last copy did, and the way to make it a move.
fn copied(ui: &Ui, app: &mut App, view: &mut View, area: Area) {
    let Some((receipt, from, tag)) = view.copied.clone() else { return };
    let clean = receipt.clean();
    let mut dock = Dock::new(ui, area);
    dock.top(size::MESSAGE_ROW, |line| {
        feedback::message(ui, if clean { Level::Done } else { Level::Warning }, &format!("Copied: {}", receipt.line_to(&app.package_name(&receipt.package))), line.width());
    });
    dock.fill(|body| {
        let dismiss = Button::new("tag-changes-copied", "Dismiss", "Puts the message away").tone(Tone::Link);
        let body = body.pad(Pad::sides(space::EDGE, 0.0));
        let dismiss_width = dismiss.natural(ui);
        let mut done = false;
        let mut dismissed = false;
        if clean {
            let words = format!("Take them out of {from}");
            let move_it = Button::new("tag-changes-moved", &words, "Leaves this tag's changes in the other package alone").tone(Tone::Link);
            body.draw(ui, |body| {
                let cells = [Len::REST, Len::Is(dismiss_width)];
                layout::across(ui, [body.width(), size::button()], &cells, space::WORD, |n, cell| {
                    if n == 0 {
                        done = move_it.width(move_it.natural(ui).min(cell.width())).show(ui);
                    } else {
                        dismissed = dismiss.width(cell.width()).show(ui);
                    }
                });
            });
        } else {
            body.draw(ui, |body| dismissed = dismiss.width(dismiss_width.min(body.width())).show(ui));
        }
        if done {
            let gone = app.patches_edit(&from, |list| {
                list.retain(|p| !(p.tag == tag && p.on));
                Ok(())
            });
            if let Err(why) = gone {
                app.error(why);
            }
        }
        if done || dismissed {
            view.copied = None;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn change(path: &str, tag: u32) -> Line {
        Line {
            tag: TagId(tag),
            path: path.to_owned(),
            words: path.to_owned(),
            values: String::new(),
            does: String::new(),
            unsaved: true,
            change: Change::Everywhere,
            back: None,
            patch: None,
            shape: false,
        }
    }

    #[test]
    fn a_value_reads_as_the_form_says_it() {
        assert_eq!(words(&json!(1.0)), "1.0");
        assert_eq!(words(&json!(f64::from(0.21f32))), "0.21");
        assert_eq!(words(&json!(-0.0)), "0.0");
        assert_eq!(words(&json!(4)), "4");
        assert_eq!(words(&json!("vehi:objects\\vehicles\\warthog\\warthog")), "warthog");
        assert_eq!(words(&json!(["loud", "quiet"])), "loud, quiet");
        assert_eq!(words(&json!([])), "none");
        assert_eq!(words(&json!({"element": "added"})), "added");
    }

    #[test]
    fn each_filter_keeps_its_states_and_counts_them() {
        let c = Counts { unsaved: 2, saved: 1, skipped: 1, needs_export: 0, off: 1, failed: 1 };
        assert_eq!(Only::Unsaved.count(&c), 3);
        assert_eq!(Only::Saved.count(&c), 2);
        assert!(Only::Skipped.keeps(&State::Skipped("map has 4".into())));
        assert!(!Only::Unsaved.keeps(&State::Saved));
        assert!(Only::NeedsExport.keeps(&State::NeedsExport("grown".into())));
    }

    #[test]
    fn an_edited_mesh_has_a_row_with_what_was_done() {
        let c = ShapeChange { mode: TagId(7), section: 3, part: "hull, base".into(), did: vec!["extrude", "inset"] };
        let l = shape_line(&c, true);
        assert_eq!((l.words.as_str(), l.values.as_str()), ("Shape of hull, base", "extrude, inset"));
        assert!(l.unsaved && l.shape && l.back.is_none());
        assert!(shape_line(&c, false).does.starts_with("Saved"));
    }

    #[test]
    fn a_shut_tag_keeps_its_row_and_hides_its_changes() {
        let all = [change("speed", 1), change("mode", 1), change("parts[0].value", 2)];
        let lines: Vec<&Line> = all.iter().collect();
        assert_eq!(tree(&lines, &BTreeSet::new()).len(), 5);
        let shut = tree(&lines, &BTreeSet::from([TagId(1)]));
        assert!(matches!(shut[..], [Item::Tag(TagId(1), 2), Item::Tag(TagId(2), 1), Item::Change(_)]));
    }

    /// What the pane says of a change, and that its arrow takes it back.
    #[test]
    fn a_change_says_both_values_and_goes_back() {
        let dir = std::env::temp_dir().join(format!("h2-changes-pane-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = crate::app::tag_tests::app(&dir);
        let weap = crate::app::tag_tests::weap_id();
        // One for every level goes back to what is saved, one for this level
        // alone to what every other level has.
        for (reach, change, back) in [(Reach::Everywhere, Change::Everywhere, Back::Saved), (Reach::Level, Change::Level, Back::Everywhere)] {
            app.set_reach(reach).unwrap();
            let set = tag_api::set_field(app.shown_tags(), weap, "parts[1].value", &json!(12)).unwrap();
            app.dispatch(Action::Tag(set));
            app.dispatch(Action::Tag(TagAction::Seal));
            let records = app.tag_records(Some(weap), true);
            let made = lines(&mut app, &records, Some(weap));
            let [line] = &made[..] else { panic!("one change: {made:?}") };
            assert!(line.values.ends_with("\u{2192} 12") && line.unsaved, "{line:?}");
            assert_eq!((line.change, line.back), (change, Some(back)));
            let mut actions = Vec::new();
            put_back(&mut app, line, &mut actions);
            for action in actions {
                app.dispatch(action);
            }
            assert!(app.tag_records(Some(weap), true).is_empty(), "{reach:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
