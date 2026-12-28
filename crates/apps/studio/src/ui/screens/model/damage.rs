//! What damage does: a row for the whole and for each part, a column for
//! each state it goes through. A cell says the version shown, how much is
//! left when it comes, and has a spark when an effect plays. The gold cells
//! are where the thing in the picture is now.

use crate::app::interact::{DamageCell as Held, ModelClip, ModelTable, PasteTo};
use crate::app::shortcuts::Command;
use crate::ui::interact;

use std::cell::Cell as Slot;
use std::sync::Arc;

use dear_imgui_rs::Ui;

use super::looks::{health, of_points, of_share, typed_health};
use super::parts::{percent, tidy};
use super::{Desk, Facts};
use crate::app::model_damage::edit::{Edit, StepEdit};
use crate::app::model_damage::plan::{Plan, State, Step, Warning};
use crate::app::model_damage::step_words;
use crate::app::model_view::{Garment, SetupEdit};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback;
use crate::ui::kit::grid::{Cell, Cells, Grid, GridHit, Heading, Place, Slide, Spot, Takes};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;

const PART_W: f32 = size::DAMAGE_PART;
const HEALTH_W: f32 = size::COMBO_MIN;
const STATE_W: [f32; 5] = [
    size::COMBO_MIN,
    size::DAMAGE_COLUMNS[0],
    size::DAMAGE_COLUMNS[0],
    size::DAMAGE_COLUMNS[0],
    size::DAMAGE_COLUMNS[1],
];
const STATE_ENDS: [f32; 2] = [size::DIALOG_BUTTON[0], size::LEFT.0];
const WHOLE_W: f32 = size::FACT_LABEL[0];
/// The columns before the states.
const HELD: usize = 2;
/// What a thing nothing hurts yet starts with.
const START: f32 = 100.0;

const AS: [(&str, &str); 2] = [("Share", "Each part's health as a share of the whole's"), ("Health", "Each part's health in points")];

/// The row of the whole.
const WHOLE: usize = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Copy,
    Cut,
    Paste,
    Add,
    Remove,
    Every,
    Order,
}

#[derive(Default)]
pub(super) struct Table {
    cells: Cells,
    /// How wide the states' columns were dragged.
    wide: [Option<f32>; 5],
    /// Health stands in points.
    points: bool,
    looked: Option<(Arc<Plan>, Vec<Warning>)>,
}

/// The state column `col` is of.
fn state_of(col: usize) -> Option<State> {
    State::ALL.get(col.checked_sub(HELD)?).copied()
}

fn part_of(plan: &Plan, row: usize) -> Option<&str> {
    plan.parts.get(row.checked_sub(1)?).map(|p| p.name.as_str())
}

/// The step in the section it is in, so an edit finds it there.
pub(super) fn at_step(plan: &Plan, part: Option<&str>, state: State) -> StepEdit {
    let step = plan.step(part, state);
    let whole = |s: &Step| Some(s.section) == plan.whole;
    StepEdit {
        part: part.map(str::to_owned),
        state: Some(state),
        section: step.and_then(|s| if whole(s) { Some("whole".to_owned()) } else { plan.sections.get(s.section).map(|s| s.name.clone()) }),
        ..StepEdit::default()
    }
}

/// All that `step` does, for a step like it somewhere else.
fn all_of(plan: &Plan, part: Option<&str>, state: State, step: &Step) -> StepEdit {
    let version = part.and_then(|p| plan.part(p)).and_then(|p| p.version(None, state));
    StepEdit {
        part: part.map(str::to_owned),
        state: Some(state),
        section: None,
        left: Some(step.left),
        shows: version.map(|v| v.shows.clone()),
        keeps_playing: version.map(|v| v.keeps_playing.clone()),
        keeps_at: version.map(|v| v.keeps_at.clone()),
        plays: Some(step.plays.clone()),
        at: Some(step.at.clone()),
        hurts: Some(step.hurts.clone()),
        hurts_at: Some(step.hurts_at.clone()),
        waits: Some(step.waits),
        waits_plays: Some(step.waits_plays.clone()),
        waits_at: Some(step.waits_at.clone()),
        skip: Some(step.skip),
        needs: Some(step.needs),
        hit_by: (!step.hit_by.is_empty()).then(|| step.hit_by.clone()),
        throws_out: Some(step.throws_out.clone()),
        breaks: Some(step.breaks.clone()),
        breaks_group: Some(step.breaks_group.clone()),
        breaks_off: Some(step.breaks_off.clone()),
        kills: None,
        flags: Some(step.flags.clone()),
    }
}

/// The edits that take the step out.
fn removed(plan: &Plan, part: Option<&str>, state: State) -> Option<Edit> {
    plan.step(part, state)?;
    let at = at_step(plan, part, state);
    Some(Edit::Remove { part: at.part, state, section: at.section })
}

/// The edits that bring a step when `left` of its own health is left. One
/// that comes with something else is made again where its own health is.
pub(super) fn comes_at(plan: &Plan, part: Option<&str>, state: State, left: f32) -> Vec<Edit> {
    let left = left.clamp(0.0, 1.0);
    let own = plan.section(part).map(|s| s.index);
    match plan.step(part, state) {
        Some(step) if Some(step.section) != own => {
            let made = StepEdit { left: Some(left), ..all_of(plan, part, state, step) };
            removed(plan, part, state).into_iter().chain([Edit::Step(made)]).collect()
        }
        _ => vec![Edit::Step(StepEdit { left: Some(left), ..at_step(plan, part, state) })],
    }
}

/// The edits that bring a step when all the health is gone.
pub(super) fn comes_with_all(plan: &Plan, part: &str, state: State) -> Vec<Edit> {
    let Some(step) = plan.step(Some(part), state).filter(|s| Some(s.section) != plan.whole) else { return Vec::new() };
    let made = StepEdit { section: Some("whole".into()), left: Some(0.0), ..all_of(plan, Some(part), state, step) };
    removed(plan, Some(part), state).into_iter().chain([Edit::Step(made)]).collect()
}

/// The edits that have two steps of a part come when the other does now.
/// None when either comes with something else, whose number is not its own.
fn traded(plan: &Plan, part: &str, a: State, b: State) -> Vec<Edit> {
    let own = plan.section(Some(part)).map(|s| s.index);
    let left = |state| plan.step(Some(part), state).filter(|s| Some(s.section) == own).map(|s| s.left);
    let (Some(first), Some(second)) = (left(a), left(b)) else { return Vec::new() };
    let mut out = comes_at(plan, Some(part), a, second);
    out.extend(comes_at(plan, Some(part), b, first));
    out
}

/// The edits that give health and steps to a thing that has none.
fn started(plan: &Plan) -> Vec<Edit> {
    let share = (1000.0 / plan.parts.len().max(1) as f32).floor() / 1000.0;
    let mut out = vec![Edit::Whole { health: Some(START), shield: None, mends_after: None, all_back_in: None }];
    out.extend(plan.parts.iter().map(|p| of_share(&p.name, share)));
    if plan.parts.iter().any(|p| State::ALL.into_iter().skip(1).any(|s| p.named_for(s).is_some())) {
        out.push(Edit::Fill { part: None });
    }
    out
}

fn cell(f: &Facts, plan: &Plan, points: bool, warnings: &[Warning], s: Spot) -> Cell {
    let part = part_of(plan, s.row);
    if s.row != WHOLE && part.is_none() {
        return Cell::default();
    }
    let hurt = f.hurt.as_deref();
    let fresh = hurt.is_none_or(|h| h.is_new());
    match s.col {
        0 => {
            let whole = || plan.section(None).map_or_else(|| "the whole".to_owned(), |s| s.name.clone());
            let warn = warnings.iter().find(|w| w.part.as_deref() == part && w.states.is_empty()).map(|w| w.words.clone());
            Cell {
                words: part.map_or_else(whole, str::to_owned),
                does: if part.is_some() { "A part of the model".into() } else { "All of it: what happens when no health is left".into() },
                warn,
                ..Cell::default()
            }
        }
        1 => {
            let left = hurt.filter(|_| !fresh).zip(plan.section(part)).map(|(h, s)| format!("{} left", tidy(plan.points(s) * h.left(plan, s.index))));
            if part.is_some() {
                return health(f, part, points, left);
            }
            let words = if points { tidy(plan.health) } else { "100%".to_owned() };
            let left = hurt.filter(|_| !fresh).map(|h| format!("{} left", tidy(plan.health * h.whole)));
            Cell { words, note: left.unwrap_or_else(|| if points { "100%".into() } else { tidy(plan.health) }), does: "All the health there is: it is changed over the table".into(), ..Cell::default() }
        }
        col => {
            let Some(state) = state_of(col) else { return Cell::default() };
            let now = match part {
                Some(p) => hurt.map_or(state == State::New, |h| h.state(p) == state),
                None => hurt.map_or(state == State::New, |h| if h.dead || h.destroyed { state == State::Destroyed } else { state == State::New }),
            };
            Cell { lit: now, off: f.off.clone(), ..at(f, plan, warnings, part, state) }
        }
    }
}

/// The cell of `part` in `state`, but for where the picture is.
fn at(f: &Facts, plan: &Plan, warnings: &[Warning], part: Option<&str>, state: State) -> Cell {
    if state == State::New {
        let Some(name) = part else { return Cell { words: "the whole".into(), does: "It is as new".into(), ..Cell::default() } };
        let row = f.setup.regions.iter().find(|r| r.name == name);
        let words = row.zip(f.look()).map(|(r, v)| v.wears(name, &r.permutations).words());
        return Cell { words: words.unwrap_or_default(), does: "What the look wears when it is new".into(), takes: Takes::Choice, ..Cell::default() };
    }
    let takes = if part.is_some() { Takes::Choice } else { Takes::Nothing };
    let Some(step) = plan.step(part, state) else {
        return Cell { words: "no change".into(), dim: true, does: "Nothing happens here: pick what it shows, or type how much is left when it comes".into(), takes, numbers: part.is_some() || state == State::Destroyed, ..Cell::default() };
    };
    let warn = warnings.iter().find(|w| w.part.as_deref() == part && w.states.contains(&state)).map(|w| w.words.clone());
    let version = part.and_then(|p| plan.part(p)).and_then(|p| p.version(None, state));
    let words = match (part, version) {
        (Some(_), Some(v)) => v.shows.clone().unwrap_or_else(|| "None".into()),
        (Some(_), None) => "no version".into(),
        (None, _) if step.waits > 0.0 => format!("{} s later", tidy(step.waits)),
        (None, _) => "at once".into(),
    };
    let own = Some(step.section) == plan.section(part).map(|s| s.index);
    // A step is dragged to its place in a part that looks worse too soon.
    let carries = own && part.is_some_and(|p| !plan.out_of_order(p).is_empty());
    Cell {
        words,
        carries,
        note: plan.when(part, step),
        mark: (step.plays.is_some() || version.is_some_and(|v| v.keeps_playing.is_some())).then_some(Icon::Effect),
        warn,
        does: format!("When so much is left: {}", step_words(step)),
        takes,
        slides: own.then_some(Slide { value: step.left * 100.0, ends: [0.0, 100.0], step: 1.0, words: |v| format!("{}%", tidy(v)) }),
        ..Cell::default()
    }
}

impl Table {
    pub(super) fn has_keys(&self) -> bool {
        self.cells.has_keys()
    }

    /// Finds what is wrong with the damage, once for each change of it.
    pub(super) fn look_over(&mut self, f: &Facts) {
        match &f.plan {
            Some(plan) if self.looked.as_ref().is_some_and(|(at, _)| Arc::ptr_eq(at, plan)) => {}
            Some(plan) => self.looked = Some((plan.clone(), if plan.known { plan.warnings() } else { Vec::new() })),
            None => self.looked = None,
        }
    }

    pub(super) fn warnings(&self) -> &[Warning] {
        self.looked.as_ref().map_or(&[][..], |(_, w)| w.as_slice())
    }

    /// The line at the window's foot: what is wrong, with the part picked
    /// first.
    pub(super) fn hint(&self, part: Option<&str>) -> String {
        let all = self.warnings();
        let first = all.iter().find(|w| part.is_some() && w.part.as_deref() == part).or(all.first());
        first.map_or_else(|| "Click a part in the picture to hit it with what is picked over it. Shift and click mends it.".to_owned(), |w| format!("{}.", w.words))
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk) {
        let ui = cx.ui;
        let area = Area::here(ui, cx.room);
        let Some(plan) = f.plan.clone() else {
            area.draw(ui, |body| feedback::empty(ui, "model-no-damage", Icon::Warning, "Its damage could not be read", "The Form shows the fields of its model", None, body.size()));
            return;
        };
        if !plan.known {
            let hint = "Gives it 100 health shared by its parts, with a step for every version named for damage";
            let act = f.off.is_none().then_some(("Give it health", hint));
            let give_health = area.draw(ui, |body| {
                feedback::empty(ui, "model-unhurt", Icon::Effect, "Nothing hurts it yet", f.off().unwrap_or(hint), act, body.size())
            });
            if give_health == Some(true) {
                desk.damage(cx.app, f, true, &started(&plan));
            }
            return;
        }
        if std::mem::take(&mut desk.go) {
            let row = desk.part.as_deref().map_or(Some(WHOLE), |p| plan.parts.iter().position(|q| q.name == p).map(|n| n + 1));
            if let Some(row) = row {
                self.cells.go_to(Spot { row, col: HELD + desk.state as usize });
            }
        }
        let mut pane = Dock::new(ui, area);
        let mut asked = pane.top(size::PANE_TOOLS, |bar| self.tools(cx, f, desk, &plan, bar.width())).flatten();
        let edit = interact::model_command(ui, cx.focused, ModelTable::Damage);
        asked = asked.or(match edit {
            Some(Command::Copy) => Some(Ask::Copy),
            Some(Command::Cut) => Some(Ask::Cut),
            Some(Command::Paste) => Some(Ask::Paste),
            _ => None,
        });
        let from_menu = Slot::new(None);
        let warnings = self.looked.as_ref().map_or(&[][..], |(_, w)| w.as_slice());
        let points = self.points;
        let cell = |s: Spot| cell(f, &plan, points, warnings, s);
        let choices = |s: Spot| {
            let versions = part_of(&plan, s.row).and_then(|p| plan.part(p)).map_or(&[][..], |p| &p.versions[..]);
            std::iter::once("None".to_owned()).chain(versions.iter().cloned()).collect()
        };
        let menu = |place: Place| rows(ui, f, &plan, place, &from_menu);
        let heads = self.heads();
        let grid = Grid { id: "model-damage", rows: plan.parts.len() + 1, heads: &heads, cell: &cell, choices: &choices, held: HELD, menu: Some(&menu), add: None };
        let hit = pane.fill(|body| grid.show(ui, &mut self.cells, body.size())).flatten();
        asked = asked.or(from_menu.get());

        let at = self.cells.at();
        // A version under the pointer is tried on over the damage as well.
        if let (Some(n), Some(part)) = (self.cells.over(), part_of(&plan, at.row))
            && at.col >= HELD
        {
            let version = n.checked_sub(1).and_then(|n| plan.part(part)?.versions.get(n)).cloned();
            desk.trying = Some((part.to_owned(), version));
        }
        match hit {
            Some(GridHit::Moved) => {
                desk.part = part_of(&plan, at.row).map(str::to_owned);
                desk.point = None;
                desk.state = state_of(at.col).unwrap_or(desk.state);
            }
            Some(GridHit::Head(col)) => self.show(cx, f, desk, &plan, col),
            Some(GridHit::Width(col, wide)) => {
                if let Some(w) = col.checked_sub(HELD).and_then(|n| self.wide.get_mut(n)) {
                    *w = Some(wide);
                }
            }
            Some(GridHit::Chose(n)) => self.chose(cx, f, desk, &plan, n),
            Some(GridHit::Typed(words)) => self.typed(cx, f, desk, &plan, &words),
            Some(GridHit::Slid(v)) if at.col == 1 => {
                let edits: Vec<Edit> = part_of(&plan, at.row).map(|p| of_points(p, v)).into_iter().collect();
                desk.damage(cx.app, f, false, &edits);
            }
            Some(GridHit::Slid(v)) => self.left(cx, f, desk, &plan, v / 100.0),
            Some(GridHit::Carried(to)) => {
                let edits = match (part_of(&plan, at.row), state_of(at.col), state_of(to.col)) {
                    (Some(part), Some(a), Some(b)) => traded(&plan, part, a, b),
                    _ => Vec::new(),
                };
                if edits.is_empty() {
                    desk.said(cx.app, "Drag it to another step of the same part");
                } else {
                    desk.damage(cx.app, f, false, &edits);
                }
            }
            Some(GridHit::Copy) => asked = Some(Ask::Copy),
            Some(GridHit::Paste) => asked = Some(Ask::Paste),
            Some(GridHit::Clear) => asked = Some(Ask::Remove),
            _ => {}
        }
        if let Some(ask) = asked {
            self.answer(cx, f, desk, &plan, ask);
        }
    }

    /// What is wrong with the damage, each with what puts it right.
    pub(super) fn problems(&self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk) {
        let ui = cx.ui;
        let warnings = self.warnings();
        if warnings.is_empty() {
            return super::parts::words_in(ui, "Nothing is wrong with its damage.");
        }
        let (mut go, mut mend) = (None, None);
        layout::column(ui, |column| {
            for (n, warning) in warnings.iter().enumerate() {
                let id = format!("damage-problem-{n}");
                let fix_id = format!("{id}-fix");
                let row = Row::new(&id, &warning.words).icon(Icon::Warning).list().does("Shows it in the table");
                let fix = warning.offer.as_ref().map(|(words, _)| Button::new(&fix_id, words, "Puts it right, as one step of Undo").off(f.off()));
                column.band(size::MESSAGE_ROW, |area| {
                    let Some(fix) = fix else {
                        if row.show_width(ui, area.width()).clicked {
                            go = Some(n);
                        }
                        return;
                    };
                    let wide = fix.natural(ui);
                    let cells = area.pad(Pad { right: space::edge(), ..Pad::default() }).columns(&[Len::REST, Len::Is(wide)], space::word());
                    if cells[0].draw(ui, |cell| row.show_width(ui, cell.width()).clicked) == Some(true) {
                        go = Some(n);
                    }
                    if cells[1].stick(Stick::Right, [wide, size::button()]).draw(ui, |cell| fix.width(cell.width()).show(ui)) == Some(true) {
                        mend = Some(n);
                    }
                });
            }
        });
        let picked = go.or(mend).and_then(|n| warnings.get(n));
        if let Some(warning) = picked {
            desk.part.clone_from(&warning.part);
            desk.point = None;
            desk.state = warning.states.last().copied().unwrap_or(desk.state);
            desk.go = true;
        }
        if let Some((_, edits)) = mend.and_then(|n| warnings.get(n)).and_then(|w| w.offer.clone()) {
            desk.damage(cx.app, f, true, &edits);
        }
        if go.is_some() {
            cx.show_pane("damage");
        }
    }

    fn heads(&self) -> Vec<Heading> {
        let still = |words: &str, does: &str, width: f32| Heading { words: words.into(), does: does.into(), width, ends: [width; 2], ..Heading::default() };
        let mut out = vec![still("Part", "The whole, then each part", PART_W), still("Health", "How much of the health each part holds", HEALTH_W)];
        out.extend(State::ALL.into_iter().zip(self.wide).zip(STATE_W).map(|((s, wide), start)| Heading {
            words: s.label().into(),
            does: format!("What each part shows when it is {}. A press shows them all so", s.words()),
            width: wide.unwrap_or(start),
            ends: STATE_ENDS,
            marks: s != State::New,
            ..Heading::default()
        }));
        out
    }

    /// The cells of the states picked, each with its part and its state.
    fn picked<'a>(&self, plan: &'a Plan) -> Vec<(Option<&'a str>, State)> {
        let cells = self.cells.picked().filter_map(|s| Some((s.row, state_of(s.col)?)));
        cells.map(|(row, state)| (part_of(plan, row), state)).collect()
    }

    fn chose(&self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, plan: &Plan, n: usize) {
        // The choice is the cursor's: a part that has not got it keeps its
        // own.
        let of = part_of(plan, self.cells.at().row).and_then(|p| plan.part(p));
        let shows = n.checked_sub(1).and_then(|n| of?.versions.get(n)).cloned();
        self.show_in(cx, f, desk, plan, &shows);
    }

    /// `shows` in every cell picked: new ones in the look, the others in
    /// their steps, which are made where there are none.
    fn show_in(&self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, plan: &Plan, shows: &Option<String>) {
        let has = |part: &str| shows.as_ref().is_none_or(|s| plan.part(part).is_some_and(|p| p.versions.contains(s)));
        let (mut garments, mut edits, mut new) = (Vec::new(), Vec::new(), false);
        for (part, state) in self.picked(plan) {
            let Some(part) = part.filter(|p| has(p)) else { continue };
            if state != State::New {
                new |= plan.step(Some(part), state).is_none();
                edits.push(Edit::Step(StepEdit { shows: Some(shows.clone()), ..at_step(plan, Some(part), state) }));
            } else if let Some(index) = f.setup.variant {
                garments.push(Garment { index, region: part.to_owned(), permutation: shows.clone() });
            }
        }
        if garments.is_empty() && edits.is_empty() {
            return desk.said(cx.app, "No part picked has that version");
        }
        if !garments.is_empty() {
            desk.dress(cx.app, f, garments);
        }
        if !edits.is_empty() {
            desk.damage(cx.app, f, new, &edits);
        }
    }

    fn typed(&self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, plan: &Plan, words: &str) {
        if self.cells.at().col == 1 {
            let parts = self.cells.rows().filter_map(|row| part_of(plan, row));
            let edits: Vec<Edit> = parts.filter_map(|p| typed_health(p, words, self.points)).collect();
            return if edits.is_empty() { desk.said(cx.app, "Type a share, as 12.5%, or points") } else { desk.damage(cx.app, f, false, &edits) };
        }
        match words.trim().trim_end_matches('%').trim().parse::<f32>() {
            Ok(v) if v.is_finite() => self.left(cx, f, desk, plan, v / 100.0),
            _ => desk.said(cx.app, "Type how much is left when it comes, as 25%"),
        }
    }

    /// Every step picked comes when `left` is left. One that is not there is
    /// made.
    fn left(&self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, plan: &Plan, left: f32) {
        let picked = self.picked(plan);
        let steps = picked.iter().filter(|(part, state)| *state != State::New && (part.is_some() || *state == State::Destroyed));
        let mut new = false;
        let edits: Vec<Edit> = steps
            .flat_map(|(part, state)| {
                new |= plan.step(*part, *state).is_none();
                made(plan, *part, *state, left)
            })
            .collect();
        if edits.is_empty() {
            return desk.said(cx.app, "What is new comes first: pick a cell after it");
        }
        desk.damage(cx.app, f, new, &edits);
    }

    /// Wears the whole thing down until the state of column `col` shows.
    fn show(&self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, plan: &Plan, col: usize) {
        let Some(state) = state_of(col) else { return };
        if state == State::New {
            return cx.app.model_mend(f.tag);
        }
        let own = |p: &str| plan.step(Some(p), state).filter(|s| plan.section(Some(p)).is_some_and(|o| o.index == s.section)).map(|s| s.left);
        let least = plan.parts.iter().filter_map(|p| own(&p.name)).fold(1.0f32, f32::min);
        let left = if state == State::Destroyed { 0.0 } else { least };
        if let Err(why) = cx.app.model_blow(f.tag, crate::app::model_damage::hit::Blow::Left(left), 1) {
            desk.said(cx.app, &why);
        }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, plan: &Plan, width: f32) -> Option<Ask> {
        let ui = cx.ui;
        let mut ask = None;
        let word_width = |words| ui.calc_text_size(words)[0].ceil() + 2.0 * space::icon();
        let right = word_width("Whole") + word_width("Shield") + 2.0 * WHOLE_W
            + word_width("Show as") + tabs::switch_width(ui, &AS);
        let fits = width >= right + size::TOOL;
        bar::pane_bar(ui, "damage-tools-more", width, if fits { right } else { 0.0 }, |end, _| {
            if end == bar::End::Right && !fits {
                return;
            }
            if end == bar::End::Left {
                let picked = self.picked(plan);
                let is = |(part, state): &(Option<&str>, State)| plan.step(*part, *state).is_some();
                let all = picked.iter().all(is).then_some("Pick a cell with no change in it");
                let none = (!picked.iter().any(is)).then_some("Pick a step first");
                if Tool::new("damage-add", Icon::Add, "Add a step", "Something happens here: the part shows the version named for it").off(f.off().or(all)).show(ui) {
                    ask = Some(Ask::Add);
                }
                bar::next(ui);
                if Tool::new("damage-remove", Icon::Delete, "Take the step out", "Nothing changes here any more").key(Bound::Own("Delete")).off(f.off().or(none)).show(ui) {
                    ask = Some(Ask::Remove);
                }
                bar::gap(ui);
                if Tool::new("damage-copy", Icon::Copy, "Copy", "Copies what the picked cells do").key(Bound::Own("Cmd+C")).show(ui) {
                    ask = Some(Ask::Copy);
                }
                bar::next(ui);
                let to = PasteTo::Model(ModelTable::Damage);
                let system = interact::system_text(ui);
                let why = cx.app.editor_paste_refusal(&to, system.as_deref());
                let empty = f.off().or(why.as_deref());
                if Tool::new("damage-paste", Icon::Paste, "Paste", "Has the picked cells do what was copied").key(Bound::Own("Cmd+V")).off(empty).show(ui) {
                    ask = Some(Ask::Paste);
                }
                bar::gap(ui);
                let one = (f.setup.variants.len() < 2).then_some("It has one look");
                if Tool::new("damage-every-look", Icon::Layers, "Every look", "What a part shows is changed in every look, not only in the one shown").on(desk.every).off(f.off().or(one)).show(ui) {
                    desk.every = !desk.every;
                }
                bar::gap(ui);
                let new = f.hurt.as_ref().is_none_or(|h| h.is_new()).then_some("Hit it first: it is as new");
                let keep = Button::new("damage-keep", "Keep what you see as a look", "Makes a look of the wreck in the picture, as another version of the thing").icon(Icon::Star).off(f.off().or(new));
                if bar::centred(ui, size::BUTTON, || keep.show(ui)) {
                    desk.keep(cx.app, f);
                }
                if fits {
                    return;
                }
                bar::gap(ui);
            }
            // What the whole has, then how the table shows it.
            for (id, words, does, now, shield) in [
                ("damage-whole", "Whole", "All the health there is. Its parts keep their shares", plan.health, false),
                ("damage-shield", "Shield", "What a hit takes before the health", plan.shield, true),
            ] {
                bar::word(ui, words);
                let tip = Tip::new(words, does);
                let unit = if shield { "" } else { "health" };
                let to = bar::centred(ui, size::FIELD, || desk.draft.number(ui, id, tip, now, WHOLE_W, |n| n.step(1.0, 0).unit(unit).ends([0.0, 100_000.0]).off(f.off())));
                if let Some(v) = to {
                    let (health, shield) = if shield { (None, Some(v)) } else { (Some(v), None) };
                    desk.damage(cx.app, f, false, &[Edit::Whole { health, shield, mends_after: None, all_back_in: None }]);
                }
                bar::next(ui);
            }
            bar::word(ui, "Show as");
            if let Some(n) = bar::centred(ui, size::field(), || tabs::switch(ui, "damage-as", &AS, usize::from(self.points))) {
                self.points = n == 1;
            }
        });
        ask
    }

    fn answer(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, plan: &Plan, ask: Ask) {
        match ask {
            Ask::Copy | Ask::Cut => {
                let read = |spot| holds(f, plan, spot);
                cx.actions.push(interact::copy_model(&self.cells, read, ModelClip::Damage, ask == Ask::Cut));
            }
            Ask::Paste => {
                if let Some(ModelClip::Damage(held)) = interact::paste_model(cx.ui, cx.app, ModelTable::Damage, f.off()) {
                    let spots: Vec<_> = self.cells.picked().collect();
                    let cells = super::looks::laid(&held, &spots).into_iter().filter_map(|(spot, data)| data.map(|data| (spot, data))).collect();
                    self.paste(cx, f, desk, plan, cells);
                }
            }
            Ask::Add => {
                let picked = self.picked(plan);
                let empty = picked.iter().filter(|(part, state)| *state != State::New && (part.is_some() || *state == State::Destroyed) && plan.step(*part, *state).is_none());
                let edits: Vec<Edit> = empty.flat_map(|(part, state)| made(plan, *part, *state, state.usual())).collect();
                if edits.is_empty() {
                    return desk.said(cx.app, "Pick a cell after New to add a step to");
                }
                desk.damage(cx.app, f, true, &edits);
            }
            Ask::Remove => {
                let edits: Vec<Edit> = self.picked(plan).into_iter().filter_map(|(part, state)| removed(plan, part, state)).collect();
                if edits.is_empty() {
                    return desk.said(cx.app, "There is no step in the cells picked");
                }
                desk.damage(cx.app, f, false, &edits);
            }
            Ask::Every => {
                // What each picked cell shows, in every look.
                let picked = self.picked(plan);
                let shows = |(part, state): (Option<&str>, State)| {
                    let v = plan.part(part?)?.version(None, state)?;
                    let name = |n: &Option<String>| Some(n.clone());
                    let edit = StepEdit { shows: name(&v.shows), keeps_playing: name(&v.keeps_playing), keeps_at: name(&v.keeps_at), ..at_step(plan, part, state) };
                    plan.step(part, state).map(|_| Edit::Step(edit))
                };
                let edits: Vec<Edit> = picked.into_iter().filter_map(shows).collect();
                if edits.is_empty() {
                    return desk.said(cx.app, "Pick a step first");
                }
                desk.damage(cx.app, f, true, &edits);
            }
            Ask::Order => {
                let edits: Vec<Edit> = desk.part.iter().map(|p| Edit::Order { part: p.clone() }).collect();
                desk.damage(cx.app, f, false, &edits);
            }
        }
    }

    fn paste(&self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, plan: &Plan, spots: Vec<(Spot, Held)>) {
        let (mut garments, mut edits, mut new) = (Vec::new(), Vec::new(), false);
        for (s, held) in spots {
            let part = part_of(plan, s.row);
            let has = |v: &Option<String>| part.and_then(|p| plan.part(p)).is_some_and(|p| v.as_ref().is_none_or(|v| p.versions.contains(v)));
            match (held, state_of(s.col), part) {
                (Held::Share(share), None, Some(p)) if s.col == 1 => edits.push(of_share(p, share)),
                (Held::New(v), Some(State::New), Some(p)) if has(&v) => {
                    garments.extend(f.setup.variant.map(|index| Garment { index, region: p.to_owned(), permutation: v }));
                }
                (Held::Step(e), Some(state), _) if state != State::New && (part.is_some() || state == State::Destroyed) => {
                    let mut e = StepEdit { section: at_step(plan, part, state).section, part: part.map(str::to_owned), state: Some(state), ..*e };
                    // Another part's version by the same name, or its own
                    // for the state.
                    if part.is_none() {
                        (e.shows, e.keeps_playing, e.keeps_at) = (None, None, None);
                    } else if !e.shows.as_ref().is_some_and(|v| has(v)) {
                        e.shows = part.and_then(|p| plan.part(p)?.named_for(state)).map(|v| Some(v.to_owned()));
                    }
                    new |= plan.step(part, state).is_none();
                    edits.push(Edit::Step(e));
                }
                _ => {}
            }
        }
        if garments.is_empty() && edits.is_empty() {
            return desk.said(cx.app, "Nothing of that kind goes there");
        }
        if !garments.is_empty() {
            desk.dress(cx.app, f, garments);
        }
        if !edits.is_empty() {
            desk.damage(cx.app, f, new, &edits);
        }
    }
}

/// The edits of a step that comes at `left`; a new one shows the version
/// named for its state, or the one it has.
pub(super) fn made(plan: &Plan, part: Option<&str>, state: State, left: f32) -> Vec<Edit> {
    if plan.step(part, state).is_some() {
        return comes_at(plan, part, state, left);
    }
    let named = part.and_then(|p| plan.part(p)).and_then(|p| {
        let has = p.version(None, state).map(|v| v.shows.clone());
        let named = p.named_for(state).map(|v| Some(v.to_owned()));
        has.or(named).or_else(|| p.choice(None).map(|c| c.shows.clone()))
    });
    vec![Edit::Step(StepEdit { left: Some(left), shows: named, part: part.map(str::to_owned), state: Some(state), ..StepEdit::default() })]
}

/// What a copy of the cell at `s` takes along.
fn holds(f: &Facts, plan: &Plan, s: Spot) -> Held {
    let part = part_of(plan, s.row);
    match (state_of(s.col), part) {
        (None, Some(p)) if s.col == 1 => plan.section(Some(p)).map_or(Held::Nothing, |s| Held::Share(s.share)),
        (Some(State::New), Some(p)) => {
            let row = f.setup.regions.iter().find(|r| r.name == p);
            Held::New(row.and_then(|r| r.variant.clone()))
        }
        (Some(state), _) => plan.step(part, state).map_or(Held::Nothing, |step| Held::Step(Box::new(all_of(plan, part, state, step)))),
        _ => Held::Nothing,
    }
}

/// The right-click menu of a cell.
fn rows(ui: &Ui, f: &Facts, plan: &Plan, place: Place, asked: &Slot<Option<Ask>>) {
    let Place::Cell(s) = place else { return };
    let ask = |a: Ask| asked.set(Some(a));
    let off = f.off();
    let part = part_of(plan, s.row);
    if MenuRow::new("step-copy", "Copy").does("Copies what the picked cells do").icon(Icon::Copy).key(Bound::Own("Cmd+C")).show(ui) {
        ask(Ask::Copy);
    }
    if MenuRow::new("step-paste", "Paste").does("Has the picked cells do what was copied").icon(Icon::Paste).key(Bound::Own("Cmd+V")).off(off).show(ui) {
        ask(Ask::Paste);
    }
    let Some(state) = state_of(s.col).filter(|s| *s != State::New) else { return };
    menu::rule(ui);
    let is = plan.step(part, state).is_some();
    if MenuRow::new("step-add", "Add a step").does("Something happens here").icon(Icon::Add).off(off.or(is.then_some("It has one"))).show(ui) {
        ask(Ask::Add);
    }
    let none = off.or((!is).then_some("Nothing happens here"));
    if MenuRow::new("step-every", "Same in every look").does("Every look shows here what this one does").off(none.or(part.is_none().then_some("The whole shows no version"))).show(ui) {
        ask(Ask::Every);
    }
    let order = part.is_none_or(|p| plan.out_of_order(p).is_empty()).then_some("Its steps are in order");
    if MenuRow::new("step-order", "Put its steps in order").does("The least damage comes first").icon(Icon::Sort).off(off.or(order)).show(ui) {
        ask(Ask::Order);
    }
    menu::rule(ui);
    if MenuRow::new("step-remove", "Take the step out").does("Nothing changes here any more").icon(Icon::Delete).key(Bound::Own("Delete")).danger().off(none).show(ui) {
        ask(Ask::Remove);
    }
}

/// `50% of its 31.3`, for a step's row.
pub(super) fn of_its(plan: &Plan, part: Option<&str>) -> String {
    plan.section(part).map(|s| format!("of its {}", tidy(if part.is_some() { plan.points(s) } else { plan.health }))).unwrap_or_default()
}

/// The words of a step that comes with something else.
pub(super) fn comes_with(plan: &Plan, part: Option<&str>, step: &Step) -> Option<String> {
    let own = Some(step.section) == plan.section(part).map(|s| s.index);
    (!own).then(|| format!("{}, at {}", plan.when(part, step), percent(step.left)))
}

#[cfg(test)]
#[path = "damage_tests.rs"]
mod tests;
