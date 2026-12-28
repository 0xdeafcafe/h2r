//! Every look beside every other: a row for each part and for each point
//! something is fitted to, a column for each look. A cell says which version
//! the look wears there; one that is the same as in the look compared with
//! is dim. What is done is done to every cell picked, as one step of Undo.

use crate::app::interact::{LookCell as Held, ModelClip, ModelTable, PasteTo};
use crate::app::shortcuts::Command;
use crate::ui::interact;

use std::cell::Cell as Slot;
use std::rc::Rc;

use dear_imgui_rs::Ui;

use super::parts::{THINGS, candidates, class_of, percent, short, tidy};
use super::{Desk, Facts};
use crate::app::model_damage::edit::Edit;
use crate::app::model_view::looks::Wears;
use crate::app::model_view::users::{How, LookUse};
use crate::app::model_view::{Garment, SetupEdit, Variant};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Tool, check};
use crate::ui::kit::feedback;
use crate::ui::kit::field::Combo;
use crate::ui::kit::grid::{Cell, Cells, Grid, GridHit, Heading, Place, Slide, Spot, Takes};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::row::Row;

use crate::ui::shell::Cx;
use crate::ui::tags::class;
use crate::app::{Action, App, Doc};

pub(super) const PART_W: f32 = size::LOOKS_PART;
pub(super) const HEALTH_W: f32 = size::MODEL_OPTION;
pub(super) const LOOK_W: f32 = size::FORM_INLINE_MIN;
const LOOK_ENDS: [f32; 2] = [size::DIALOG_BUTTON[0], size::LEFT.0];
const COMPARE_W: f32 = size::LABEL_W;
/// The columns before the looks.
const HELD: usize = 2;

/// A row of the table.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    /// One of the setup's regions.
    Part(usize),
    /// A point something is fitted to.
    Point(String),
}

/// What the right-click menu asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Copy,
    Cut,
    Paste,
    Everywhere,
    Always,
    Usual(usize),
    Name(usize),
    Copied(usize),
    OwnHealth(usize),
    Wear(usize),
    Delete(usize),
}

#[derive(Default)]
pub(super) struct Table {
    cells: Cells,
    /// How wide each look's column was dragged, by its name.
    wide: std::collections::BTreeMap<String, f32>,
    differs: bool,
    things: Option<(u64, Rc<Vec<String>>)>,
    going: Option<Going>,
}

/// A look about to be deleted, and what uses it.
struct Going {
    index: usize,
    name: String,
    /// What starts with it starts with this one instead.
    next: Option<String>,
    uses: Vec<LookUse>,
}

const DELETE: &str = "Delete the look###model-look-delete";

/// A share or points typed in a Health cell: `12.5%`, `31`. A number alone
/// is a share, unless the table shows `points`.
pub(super) fn typed_health(part: &str, words: &str, points: bool) -> Option<Edit> {
    let share = words.trim().strip_suffix('%');
    let value = share.unwrap_or(words).trim().parse::<f32>().ok().filter(|v| v.is_finite())?;
    Some(if points && share.is_none() { of_points(part, value) } else { of_share(part, value / 100.0) })
}

pub(super) fn of_share(part: &str, share: f32) -> Edit {
    Edit::Part { part: part.to_owned(), share: Some(share), points: None, mends_after: None, all_back_in: None, hit_by: None }
}

pub(super) fn of_points(part: &str, points: f32) -> Edit {
    Edit::Part { part: part.to_owned(), share: None, points: Some(points), mends_after: None, all_back_in: None, hit_by: None }
}

/// The Health cell of `part`, or of the whole. `first` is what stands for
/// it: its share, or with `points` what it holds. `note` goes at its right.
pub(super) fn health(f: &Facts, part: Option<&str>, points: bool, note: Option<String>) -> Cell {
    let does = "How much of the whole's health it holds: type a share, or drag it";
    let none = |words: &str| Cell { words: words.into(), dim: true, does: does.into(), takes: Takes::Words, off: f.off.clone(), ..Cell::default() };
    let Some(plan) = &f.plan else { return Cell::default() };
    let Some(section) = plan.section(part) else { return none(if plan.known { "the whole's" } else { "none yet" }) };
    let all = plan.points(section);
    let (words, other) = if points { (tidy(all), percent(section.share)) } else { (percent(section.share), tidy(all)) };
    Cell {
        words,
        note: note.unwrap_or(other),
        does: does.into(),
        takes: Takes::Words,
        slides: part.is_some().then_some(Slide { value: all, ends: [0.0, plan.health.max(1.0)], step: plan.health.max(1.0) / 200.0, words: tidy }),
        off: f.off.clone(),
        ..Cell::default()
    }
}

/// `held` laid on the box of `spots`: one alone goes on every cell, more go
/// on from the top left one.
pub(super) fn laid<T: Clone>(held: &[Vec<T>], spots: &[Spot]) -> Vec<(Spot, T)> {
    let Some(first) = spots.first() else { return Vec::new() };
    if let [row] = held
        && let [one] = row.as_slice()
    {
        return spots.iter().map(|s| (*s, one.clone())).collect();
    }
    let at = |(r, row): (usize, &Vec<T>)| row.iter().enumerate().map(move |(c, v)| (Spot { row: first.row + r, col: first.col + c }, v.clone())).collect::<Vec<_>>();
    held.iter().enumerate().flat_map(at).collect()
}

impl Table {
    pub(super) fn has_keys(&self) -> bool {
        self.cells.has_keys()
    }

    /// A look's name is being typed.
    pub(super) fn naming(&self) -> bool {
        self.cells.heading().is_some_and(|c| c >= HELD) && self.cells.has_keys()
    }

    /// The things a look can carry, by name.
    fn things(&mut self, cx: &Cx<'_, '_>) -> Rc<Vec<String>> {
        let rev = cx.app.shown_tags().rev();
        match &self.things {
            Some((at, list)) if *at == rev => list.clone(),
            _ => {
                let list = Rc::new(candidates(cx.app.shown_tags(), &THINGS));
                self.things = Some((rev, list.clone()));
                list
            }
        }
    }

    fn lines(&self, f: &Facts) -> Vec<Line> {
        let looks = &f.setup.variants;
        let parts = f.setup.regions.iter().enumerate().filter(|(_, r)| {
            let mut worn = looks.iter().map(|v| v.wears(&r.name, &r.permutations));
            let first = worn.next();
            !self.differs || worn.any(|w| Some(&w) != first.as_ref())
        });
        let points = f.setup.fitting_points().into_iter().filter(|p| {
            let mut worn = looks.iter().map(|v| v.fitted(p).and_then(|o| o.object.as_ref()));
            let first = worn.next();
            !self.differs || worn.any(|w| Some(w) != first)
        });
        let parts = parts.map(|(n, _)| Line::Part(n));
        parts.chain(points.map(|p| Line::Point(p.to_owned()))).collect()
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk) {
        let ui = cx.ui;
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        let lines = self.lines(f);
        self.follow(f, desk, &lines);
        let mut asked = pane.top(size::PANE_TOOLS, |bar| self.tools(cx, f, desk, bar.width())).flatten();
        let edit = interact::model_command(ui, cx.focused, ModelTable::Looks);
        asked = asked.or(match edit {
            Some(Command::Copy) => Some(Ask::Copy),
            Some(Command::Cut) => Some(Ask::Cut),
            Some(Command::Paste) => Some(Ask::Paste),
            _ => None,
        });
        if lines.is_empty() {
            let (words, hint) = if self.differs { ("Every look is the same", "Turn off Only what differs to see its parts") } else { ("It has no parts", "The render model has no regions") };
            pane.fill(|body| feedback::empty(ui, "model-no-parts", Icon::Star, words, hint, None, body.size()));
            if let Some(ask) = asked {
                self.answer(cx, f, desk, &lines, ask);
            }
            self.deleting(cx, f, desk);
            return;
        }
        let things = self.things(cx);
        let heads = self.heads(f);
        let compare = compared(f, desk);
        let from_menu = Slot::new(None);
        let cell = |s: Spot| cell(f, &lines, compare, s);
        let choices = |s: Spot| choices(f, &lines, &things, s);
        let app = &*cx.app;
        let menu = |place: Place| rows(ui, app, f, &lines, place, &from_menu);
        let grid = Grid {
            id: "model-looks",
            rows: lines.len(),
            heads: &heads,
            cell: &cell,
            choices: &choices,
            held: HELD,
            menu: Some(&menu),
            add: Some(("New look", "Makes a look of what the picture shows, and waits for its name", f.full())),
        };
        let hit = pane.fill(|body| grid.show(ui, &mut self.cells, body.size())).flatten();
        asked = asked.or(from_menu.get());

        // The picture tries on the version the pointer is over.
        let at = self.cells.at();
        if let (Some(n), Some(Line::Part(r))) = (self.cells.over(), lines.get(at.row))
            && at.col >= HELD
        {
            let row = &f.setup.regions[*r];
            desk.trying = Some((row.name.clone(), n.checked_sub(1).and_then(|n| row.permutations.get(n)).cloned()));
        }
        match hit {
            Some(GridHit::Moved) => self.moved(cx, f, desk, &lines),
            Some(GridHit::Head(col)) if col >= HELD => desk.edit(cx.app, f, SetupEdit::Select(Some(col - HELD))),
            Some(GridHit::Renamed(col, name)) if col >= HELD => {
                let index = col - HELD;
                if let Some(look) = f.setup.variants.get(index)
                    && let Err(why) = desk.rename_look(cx.app, f, index, &name)
                {
                    self.cells.reject_name(col, &look.name, &name, why);
                }
            }
            Some(GridHit::Width(col, wide)) => {
                if let Some(v) = col.checked_sub(HELD).and_then(|n| f.setup.variants.get(n)) {
                    self.wide.insert(v.name.clone(), wide);
                }
            }
            Some(GridHit::Add) => desk.keep(cx.app, f),
            Some(GridHit::Chose(n)) => {
                let to = |line: &Line| match line {
                    Line::Part(r) => Held::Version(n.checked_sub(1).and_then(|n| f.setup.regions[*r].permutations.get(n)).cloned()),
                    Line::Point(_) => Held::Thing(n.checked_sub(1).and_then(|n| things.get(n)).cloned()),
                };
                // The choice is the cursor's: a part that has not got it
                // keeps its own.
                let chosen = lines.get(at.row).map_or(Held::Nothing, to);
                let spots: Vec<(Spot, Held)> = self.cells.picked().map(|s| (s, chosen.clone())).collect();
                put(cx, f, desk, &lines, spots);
            }
            Some(GridHit::Typed(words)) => {
                let named = self.cells.picked().filter(|s| s.col == 1).filter_map(|s| name(f, &lines, s.row));
                let edits: Vec<Edit> = named.filter_map(|p| typed_health(p, &words, false)).collect();
                damage(cx, f, desk, &edits, "Type a share, as 12.5%");
            }
            Some(GridHit::Slid(points)) => {
                let edits: Vec<Edit> = name(f, &lines, at.row).map(|p| of_points(p, points)).into_iter().collect();
                damage(cx, f, desk, &edits, "");
            }
            Some(GridHit::Copy) => asked = Some(Ask::Copy),
            Some(GridHit::Paste) => asked = Some(Ask::Paste),
            Some(GridHit::Clear) => {
                let none = |s: Spot| match lines.get(s.row) {
                    Some(Line::Part(_)) => Held::Version(None),
                    _ => Held::Thing(None),
                };
                let spots = self.cells.picked().filter(|s| s.col >= HELD).map(|s| (s, none(s))).collect();
                put(cx, f, desk, &lines, spots);
            }
            _ => {}
        }
        if let Some(ask) = asked {
            self.answer(cx, f, desk, &lines, ask);
        }
        self.deleting(cx, f, desk);
    }

    /// The question before a look that something uses is deleted.
    fn deleting(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk) {
        let ui = cx.ui;
        let Some(going) = &mut self.going else { return };
        let mut answer = None;
        crate::ui::kit::dialog::Dialog::new(DELETE).show(ui, &mut true, |d| {
            d.body(|| {
                d.ask(&going.asks(), "");
                d.well("##model-look-uses", going.uses.len() as f32 * size::row(), || {
                    for (n, of) in going.uses.iter().enumerate() {
                        let note = if of.times > 1 { format!("{}, {} times", of.how.words(), of.times) } else { of.how.words().to_owned() };
                        let id = format!("model-look-use-{n}");
                        if Row::new(&id, short(&of.name)).list().note(&note).does("Leaves the look and opens this").show(ui).clicked {
                            cx.actions.push(Action::OpenDoc(Doc::Tag(of.tag)));
                            answer = Some(false);
                        }
                    }
                });
            });
            answer = d.action("model-look-delete", "Delete", true, None).or(answer);
            answer.is_some()
        });
        if let Some(yes) = answer
            && let Some(going) = self.going.take()
        {
            // The looks can have changed while it was asked.
            let still = f.setup.variants.get(going.index).is_some_and(|v| v.name == going.name);
            if yes && still {
                desk.edit(cx.app, f, SetupEdit::Delete { index: going.index });
            }
        }
    }

    /// Goes where something else picked, and to a look just made.
    fn follow(&mut self, f: &Facts, desk: &mut Desk, lines: &[Line]) {
        // The table still has what was before it in the frame that made it.
        let made = desk.fresh.as_ref().and_then(|name| f.setup.variants.iter().position(|v| v.name == *name));
        if let Some(n) = made
            && let Some(name) = desk.fresh.take()
        {
            self.cells.name(HELD + n, &name);
            desk.go = false;
            return;
        }
        if !desk.go {
            return;
        }
        desk.go = false;
        let row = lines.iter().position(|l| match l {
            Line::Part(r) => desk.part.as_deref() == Some(&f.setup.regions[*r].name),
            Line::Point(p) => desk.point.as_ref() == Some(p),
        });
        if let Some(row) = row {
            let col = HELD + f.setup.variant.unwrap_or(0);
            let col = if f.setup.variants.is_empty() { 0 } else { col };
            self.cells.go_to(Spot { row, col });
        }
    }

    /// The cursor went to another cell: it is the part picked, and a look's
    /// cell brings the look.
    fn moved(&self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, lines: &[Line]) {
        let at = self.cells.at();
        match lines.get(at.row) {
            Some(Line::Part(r)) => (desk.part, desk.point) = (Some(f.setup.regions[*r].name.clone()), None),
            Some(Line::Point(p)) => (desk.part, desk.point) = (None, Some(p.clone())),
            None => {}
        }
        let look = at.col.checked_sub(HELD).filter(|n| *n < f.setup.variants.len() && f.setup.variant != Some(*n));
        // A box dragged over several looks leaves the picture as it is.
        if let Some(n) = look.filter(|_| self.cells.picked().count() == 1) {
            desk.edit(cx.app, f, SetupEdit::Select(Some(n)));
        }
    }

    fn heads(&self, f: &Facts) -> Vec<Heading> {
        let still = |words: &str, does: &str, width: f32| Heading { words: words.into(), does: does.into(), width, ends: [width; 2], ..Heading::default() };
        let mut out = vec![still("Part", "The parts of the model, then what is fitted to it", PART_W), still("Health", "How much of the health each part holds. Every look has the same", HEALTH_W)];
        out.extend(f.setup.variants.iter().enumerate().map(|(n, v)| {
            let usual = f.setup.target.default_variant.unwrap_or(0) == n;
            Heading {
                words: if v.name.is_empty() { "(no name)".into() } else { v.name.clone() },
                does: if usual { "The star: the usual look, the one it starts with. A press wears it, F2 names it".into() } else { "A press wears it, F2 names it".into() },
                icon: usual.then_some(Icon::Star),
                width: self.wide.get(&v.name).copied().unwrap_or(LOOK_W),
                ends: LOOK_ENDS,
                on: f.setup.variant == Some(n),
                renames: f.off.is_none(),
                marks: false,
            }
        }));
        out
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, width: f32) -> Option<Ask> {
        let ui = cx.ui;
        let mut ask = None;
        let words = "Compare with";
        let compare = f.setup.variants.len() > 1;
        let compare_width = COMPARE_W + ui.calc_text_size(words)[0].ceil() + 2.0 * space::icon();
        let fits = compare && width >= compare_width + size::TOOL;
        bar::pane_bar(ui, "looks-tools-more", width, if fits { compare_width } else { 0.0 }, |end, _| {
            if end == bar::End::Right && !fits {
                return;
            }
            if end == bar::End::Left {
                let look = f.setup.variant.filter(|_| !f.setup.variants.is_empty());
                let none = f.off().or(look.is_none().then_some("It has no look yet"));
                if Tool::new("looks-add", Icon::Add, "New look", "Makes a look of what the picture shows, and waits for its name").key(Bound::Own("Cmd+D")).off(f.full()).show(ui) {
                    desk.keep(cx.app, f);
                }
                bar::next(ui);
                if Tool::new("looks-duplicate", Icon::Duplicate, "Duplicate", "A copy of the look the picture wears, with every chance it has").off(f.full().or(none)).show(ui) {
                    ask = look.map(Ask::Copied);
                }
                bar::next(ui);
                if Tool::new("looks-delete", Icon::Delete, "Delete the look", "Takes the look the picture wears out of the model").off(none).show(ui) {
                    ask = look.map(Ask::Delete);
                }
                bar::gap(ui);
                let usual = none.or(why_not_usual(f));
                if Tool::new("looks-usual", Icon::Star, "The usual one", "It starts with this look where nothing says another").off(usual).show(ui) {
                    ask = look.map(Ask::Usual);
                }
                bar::next(ui);
                if Tool::new("looks-copy", Icon::Copy, "Copy", "Copies what the picked cells wear").key(Bound::Own("Cmd+C")).show(ui) {
                    ask = Some(Ask::Copy);
                }
                bar::next(ui);
                let to = PasteTo::Model(ModelTable::Looks);
                let system = interact::system_text(ui);
                let why = cx.app.editor_paste_refusal(&to, system.as_deref());
                let empty = f.off().or(why.as_deref());
                if Tool::new("looks-paste", Icon::Paste, "Paste", "Puts what was copied on the picked cells").key(Bound::Own("Cmd+V")).off(empty).show(ui) {
                    ask = Some(Ask::Paste);
                }
                bar::gap(ui);
                let tip = Tip::new("Only what differs", "Hides the rows every look has the same");
                bar::centred(ui, size::BUTTON, || check(ui, "looks-differs", &tip, &mut self.differs, false, None));
                if fits || !compare {
                    return;
                }
                bar::gap(ui);
            }
            bar::word(ui, words);
            let names: Vec<&str> = f.setup.variants.iter().map(|v| v.name.as_str()).collect();
            let on = compared(f, desk).unwrap_or(0);
            let tip = Tip::new(words, "What is the same as in this look is dim in the others");
            if let Some(n) = Combo::new("looks-compare", tip, names[on], COMPARE_W).bar().choose(ui, &names, on) {
                desk.compare = Some(names[n].to_owned());
            }
        });
        ask
    }

    fn answer(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, lines: &[Line], ask: Ask) {
        let looks = &f.setup.variants;
        match ask {
            Ask::Copy | Ask::Cut => {
                let read = |spot| holds(f, lines, spot);
                cx.actions.push(interact::copy_model(&self.cells, read, ModelClip::Looks, ask == Ask::Cut));
            }
            Ask::Paste => {
                if let Some(ModelClip::Looks(held)) = interact::paste_model(cx.ui, cx.app, ModelTable::Looks, f.off()) {
                    let spots: Vec<_> = self.cells.picked().collect();
                    let cells = laid(&held, &spots).into_iter().filter_map(|(spot, data)| data.map(|data| (spot, data))).collect();
                    put(cx, f, desk, lines, cells);
                }
            }
            Ask::Everywhere => {
                // Every picked cell gives its row's version to every look.
                let spots = self.cells.rows().flat_map(|row| {
                    let from = holds(f, lines, Spot { row, col: self.cells.at().col });
                    (0..looks.len()).map(move |n| (Spot { row, col: HELD + n }, from.clone()))
                });
                let spots = spots.collect();
                put(cx, f, desk, lines, spots);
            }
            Ask::Always => {
                let spots = self.cells.picked().map(|s| (s, holds(f, lines, s))).collect();
                put(cx, f, desk, lines, spots);
            }
            Ask::Usual(index) => desk.edit(cx.app, f, SetupEdit::Usual { index }),
            Ask::Name(n) => {
                if let Some(v) = looks.get(n) {
                    self.cells.name(HELD + n, &v.name);
                }
            }
            Ask::Copied(index) => {
                let name = f.setup.new_look_name();
                desk.edit(cx.app, f, SetupEdit::Copy { index, name: name.clone() });
                if desk.refused.is_none() {
                    desk.fresh = Some(name);
                }
            }
            Ask::OwnHealth(index) => desk.own_health(cx.app, f, index, cx.actions),
            Ask::Wear(index) => desk.wear_own_health(cx.app, f, index),
            Ask::Delete(index) => {
                let Some(look) = looks.get(index) else { return };
                let uses = cx.app.look_uses(&f.setup, index);
                if uses.is_empty() {
                    return desk.edit(cx.app, f, SetupEdit::Delete { index });
                }
                let next = looks.iter().find(|v| v.index != index).map(|v| v.name.clone());
                self.going = Some(Going { index, name: look.name.clone(), next, uses });
            }
        }
    }
}

impl Going {
    /// What is asked, and what becomes of the things that use it.
    fn asks(&self) -> String {
        let starts = self.uses.iter().any(|u| u.how == How::Starts);
        let named = self.uses.iter().any(|u| u.how != How::Starts);
        let mut out = format!("Delete {}? {} it.", self.name, if self.uses.len() == 1 { "One thing uses".to_owned() } else { format!("{} things use", self.uses.len()) });
        if let Some(next) = self.next.as_ref().filter(|_| starts) {
            out.push_str(&format!(" What starts with it starts with {next} instead."));
        }
        if named {
            out.push_str(" What asks for it by name goes on asking, so give that another look first.");
        }
        out
    }
}

/// Why the look the picture wears can't be made the usual one.
fn why_not_usual(f: &Facts) -> Option<&'static str> {
    let model = matches!(&f.setup.target.group.0, b"hlmt" | b"mode");
    let is = f.setup.target.default_variant.unwrap_or(0) == f.setup.variant.unwrap_or(0);
    if model { Some("What uses the model says which look it starts with: open that") } else { is.then_some("It is the usual one") }
}

/// The look the others are compared with.
fn compared(f: &Facts, desk: &Desk) -> Option<usize> {
    let looks = &f.setup.variants;
    let named = desk.compare.as_ref().and_then(|n| looks.iter().position(|v| v.name == *n));
    named.or(f.setup.target.default_variant).filter(|n| *n < looks.len()).or((!looks.is_empty()).then_some(0))
}

fn name<'a>(f: &'a Facts, lines: &[Line], row: usize) -> Option<&'a str> {
    match lines.get(row)? {
        Line::Part(r) => f.setup.regions.get(*r).map(|r| r.name.as_str()),
        Line::Point(_) => None,
    }
}

/// What the cell at `s` says, dim when the look `compare` has the same.
fn cell(f: &Facts, lines: &[Line], compare: Option<usize>, s: Spot) -> Cell {
    let Some(line) = lines.get(s.row) else { return Cell::default() };
    let look = s.col.checked_sub(HELD).and_then(|n| f.setup.variants.get(n));
    let beside = compare.filter(|n| Some(*n) != s.col.checked_sub(HELD)).and_then(|n| f.setup.variants.get(n));
    match (line, s.col) {
        (Line::Part(r), 0) => {
            let row = &f.setup.regions[*r];
            Cell { words: row.name.clone(), icon: Some(Icon::Crate), does: "A part of the model".into(), dim: row.picked.is_none(), ..Cell::default() }
        }
        (Line::Part(r), 1) => health(f, Some(&f.setup.regions[*r].name), false, None),
        (Line::Part(r), _) => {
            let row = &f.setup.regions[*r];
            let wears = |v: &Variant| v.wears(&row.name, &row.permutations);
            let Some(now) = look.map(wears) else { return Cell::default() };
            Cell {
                dim: beside.is_some_and(|v| wears(v) == now),
                words: now.words(),
                does: "What the look wears there".into(),
                takes: Takes::Choice,
                off: f.off.clone(),
                ..Cell::default()
            }
        }
        (Line::Point(p), 0) => {
            let mut things = f.setup.variants.iter().filter_map(|v| v.fitted(p)?.object.as_deref());
            let icon = things.next().and_then(|t| t.split_once(':')).map_or(Icon::Label, |(g, _)| class::icon(class_of(g)));
            Cell { words: p.clone(), icon: Some(icon), does: "A point things are fitted to".into(), ..Cell::default() }
        }
        (Line::Point(_), 1) => Cell { words: "its own".into(), dim: true, does: "What is fitted has health of its own".into(), ..Cell::default() },
        (Line::Point(p), _) => {
            let carries = |v: &Variant| v.fitted(p).and_then(|o| o.object.clone());
            let Some(now) = look.map(carries) else { return Cell::default() };
            Cell {
                dim: beside.is_some_and(|v| carries(v) == now),
                words: now.as_deref().map_or("None", short).to_owned(),
                does: "What the look carries there".into(),
                takes: Takes::Choice,
                off: f.off.clone(),
                ..Cell::default()
            }
        }
    }
}

/// What the cell at `s` can be: nothing first.
fn choices(f: &Facts, lines: &[Line], things: &[String], s: Spot) -> Vec<String> {
    let none = std::iter::once("None".to_owned());
    match lines.get(s.row) {
        Some(Line::Part(r)) => none.chain(f.setup.regions[*r].permutations.iter().cloned()).collect(),
        Some(Line::Point(_)) => none.chain(things.iter().map(|t| short(t).to_owned())).collect(),
        None => Vec::new(),
    }
}

/// What a copy of the cell at `s` takes along: of several by chance, the
/// likeliest.
fn holds(f: &Facts, lines: &[Line], s: Spot) -> Held {
    let look = s.col.checked_sub(HELD).and_then(|n| f.setup.variants.get(n));
    match (lines.get(s.row), look, s.col) {
        (Some(Line::Part(r)), None, 1) => {
            let plan = f.plan.as_ref();
            plan.and_then(|p| p.section(Some(&f.setup.regions[*r].name))).map_or(Held::Nothing, |s| Held::Share(s.share))
        }
        (Some(Line::Part(r)), Some(v), _) => {
            let row = &f.setup.regions[*r];
            Held::Version(match v.wears(&row.name, &row.permutations) {
                Wears::One(name) => Some(name),
                Wears::Nothing => None,
                Wears::Chance(_) => v.likeliest(&row.name, &row.permutations).map(str::to_owned),
            })
        }
        (Some(Line::Point(p)), Some(v), _) => Held::Thing(v.fitted(p).and_then(|o| o.object.clone())),
        _ => Held::Nothing,
    }
}

/// Puts each of `spots` on its cell: all of it in one step, or none of it.
/// A part that has not got the version keeps its own.
fn put(cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, lines: &[Line], spots: Vec<(Spot, Held)>) {
    let mut garments = Vec::new();
    let mut fits = Vec::new();
    let mut shares = Vec::new();
    let mut lacks = Vec::new();
    for (s, held) in spots {
        let look = s.col.checked_sub(HELD).filter(|n| *n < f.setup.variants.len());
        match (lines.get(s.row), held, look) {
            (Some(Line::Part(r)), Held::Version(permutation), Some(index)) => {
                let row = &f.setup.regions[*r];
                match permutation {
                    Some(p) if !row.permutations.contains(&p) => lacks.push(format!("{} has no {p}", row.name)),
                    permutation => garments.push(Garment { index, region: row.name.clone(), permutation }),
                }
            }
            (Some(Line::Point(p)), Held::Thing(object), Some(index)) => fits.push(SetupEdit::Fit { index, marker: p.clone(), object }),
            (Some(Line::Part(r)), Held::Share(share), None) if s.col == 1 => shares.push(of_share(&f.setup.regions[*r].name, share)),
            _ => {}
        }
    }
    let count = garments.len() + fits.len() + shares.len();
    let nothing = count == 0;
    if !nothing {
        let done = cx.app.tag_step(format!("change {}", crate::app::frame::plural(count, "cell", "cells")), |app| {
            if !garments.is_empty() {
                app.model_setup_edit(f.tag, SetupEdit::Dress(garments))?;
            }
            for fit in fits {
                app.model_setup_edit(f.tag, fit)?;
            }
            if !shares.is_empty() {
                app.model_damage_edit(f.tag, None, false, &shares)?;
            }
            Ok(())
        });
        desk.fresh = None;
        if let Err(why) = done {
            desk.said(cx.app, &why);
            return;
        }
        desk.refused = None;
    }
    lacks.dedup();
    if let Some(first) = lacks.first() {
        desk.said(cx.app, first);
    } else if nothing {
        desk.said(cx.app, "Nothing of that kind goes there");
    }
}

/// `edits` of the health, or why there are none.
fn damage(cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, edits: &[Edit], why: &str) {
    if edits.is_empty() {
        desk.said(cx.app, why);
    } else {
        desk.damage(cx.app, f, false, edits);
    }
}

/// What the row that gives look `n` a health of its own says, and what it
/// does.
pub(super) fn own_health_words(app: &App, f: &Facts, n: usize) -> (&'static str, &'static str) {
    if app.own_health_of(&f.setup, n).is_some() {
        ("Open the one with its own health", "The copy whose health and damage are this look's alone")
    } else {
        ("Give this look its own health", "Copies the thing and its model for it, so its health and damage can differ from the other looks'")
    }
}

/// The right-click menu of a cell or of a look's heading.
fn rows(ui: &Ui, app: &App, f: &Facts, lines: &[Line], place: Place, asked: &Slot<Option<Ask>>) {
    let off = f.off();
    let ask = |a: Ask| asked.set(Some(a));
    let col = match place {
        Place::Cell(s) => {
            if MenuRow::new("look-copy", "Copy").does("Copies what the picked cells wear").icon(Icon::Copy).key(Bound::Own("Cmd+C")).show(ui) {
                ask(Ask::Copy);
            }
            if MenuRow::new("look-paste", "Paste").does("Puts what was copied on the picked cells").icon(Icon::Paste).key(Bound::Own("Cmd+V")).off(off).show(ui) {
                ask(Ask::Paste);
            }
            if s.col < HELD {
                return;
            }
            menu::rule(ui);
            if MenuRow::new("look-everywhere", "Same in every look").does("Every look wears here what this one does").off(off).show(ui) {
                ask(Ask::Everywhere);
            }
            let one = match (lines.get(s.row), f.setup.variants.get(s.col - HELD)) {
                (Some(Line::Part(r)), Some(v)) => {
                    let row = &f.setup.regions[*r];
                    !matches!(v.wears(&row.name, &row.permutations), Wears::Chance(_))
                }
                _ => true,
            };
            let one = off.or(one.then_some("It has only this one already"));
            if MenuRow::new("look-always", "Only this version").does("Takes the chance out: the look always wears the likeliest").off(one).show(ui) {
                ask(Ask::Always);
            }
            menu::rule(ui);
            s.col
        }
        Place::Head(col) if col >= HELD => col,
        Place::Head(_) => return,
    };
    let n = col - HELD;
    let model = matches!(&f.setup.target.group.0, b"hlmt" | b"mode").then_some("What uses the model says which look it starts with: open that");
    let usual = f.setup.target.default_variant.unwrap_or(0) == n;
    if MenuRow::new("look-usual", "The usual one").does("It starts with this look where nothing says another").icon(Icon::Star).mark(usual).off(off.or(model)).show(ui) {
        ask(Ask::Usual(n));
    }
    if MenuRow::new("look-name", "Rename").does("Types another name for the look").key(Bound::Own("F2")).off(off).show(ui) {
        ask(Ask::Name(n));
    }
    if MenuRow::new("look-duplicate", "Duplicate").does("A copy of the look, with every chance it has").icon(Icon::Duplicate).off(f.full()).show(ui) {
        ask(Ask::Copied(n));
    }
    menu::rule(ui);
    let (words, does) = own_health_words(app, f, n);
    let refusal = app.own_health_refusal(&f.setup, n);
    if MenuRow::new("look-own-health", words).does(does).icon(Icon::Split).off(refusal.as_deref()).show(ui) {
        ask(Ask::OwnHealth(n));
    }
    if app.own_health_of(&f.setup, n).is_some() {
        let on = app.placed_in_look(&f.setup, n).len();
        let words = format!("Give it to {} on the level", if on == 1 { "the one".to_owned() } else { format!("the {on}") });
        let none = (on == 0).then_some("Nothing on the level wears the look");
        if MenuRow::new("look-wear", &words).does("What the level has in this look takes the health of its own").icon(Icon::Level).off(none).show(ui) {
            ask(Ask::Wear(n));
        }
    }
    menu::rule(ui);
    if MenuRow::new("look-delete", "Delete the look").does("Takes it out of the model").icon(Icon::Delete).danger().off(off).show(ui) {
        ask(Ask::Delete(n));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_as_health_is_a_share_unless_points_are_shown() {
        assert_eq!(typed_health("hull", "12.5%", true), Some(of_share("hull", 0.125)));
        assert_eq!(typed_health("hull", " 50 ", false), Some(of_share("hull", 0.5)));
        assert_eq!(typed_health("hull", "31", true), Some(of_points("hull", 31.0)));
        assert_eq!(typed_health("hull", "lots", false), None);
    }

    #[test]
    fn a_look_in_use_says_what_becomes_of_its_users() {
        let of = |how| LookUse { how, tag: map::TagId(1), name: "vehi:cart".into(), times: 1 };
        let going = |uses| Going { index: 1, name: "wreck".into(), next: Some("new".into()), uses };
        assert_eq!(going(vec![of(How::Starts)]).asks(), "Delete wreck? One thing uses it. What starts with it starts with new instead.");
        let both = going(vec![of(How::Starts), of(How::Squad)]).asks();
        assert!(both.starts_with("Delete wreck? 2 things use it.") && both.contains("by name"), "{both}");
        assert!(!going(vec![of(How::Placed)]).asks().contains("instead"));
    }

    #[test]
    fn one_cell_copied_fills_the_box_and_more_go_on_from_its_corner() {
        let spots: Vec<Spot> = [(1, 2), (1, 3), (2, 2), (2, 3)].map(|(row, col)| Spot { row, col }).into();
        let all = laid(&[vec!['a']], &spots);
        assert!(all.len() == 4 && all.iter().all(|(_, v)| *v == 'a'));
        let two = laid(&[vec!['a'], vec!['b'], vec!['c']], &spots);
        assert_eq!(two.iter().map(|(s, v)| (s.row, s.col, *v)).collect::<Vec<_>>(), [(1, 2, 'a'), (2, 2, 'b'), (3, 2, 'c')]);
        assert!(laid::<char>(&[], &spots).is_empty());
    }
}
