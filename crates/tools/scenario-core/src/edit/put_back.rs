//! A step taken back on its own while later ones stand
//! (docs/apps/studio/studio-flow.md, "What was changed during play").
//!
//! [`History::undo`] takes the newest step. [`History::put_back`] makes a
//! command that reverses any step, as the level is now, and applying it is a
//! step of its own: Undo brings the change back. With nothing later in its
//! lists the reversal is the step's own undo record ([`Op::Reverse`]), byte
//! for byte and slot for slot. With entries added to or taken from those
//! lists since, each part of the step is followed to where it is now. A step
//! whose values a later one changed again is refused, and names that one.

use super::{Applied, History, Op, SetField, Undo};
use crate::layout::BlockKind;
use crate::scenario::{LayoutChange, Scenario};
use crate::volumes::VolumeKind;

/// A step's operations and what they replaced, applied the other way round.
#[derive(Clone, Debug, PartialEq)]
pub struct Reversal {
    pub(super) ops: Vec<Op>,
    pub(super) before: Vec<Undo>,
    pub(super) revisions: Vec<LayoutChange>,
}

/// What a step changed of the level, by where it is now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reach {
    /// Each placement it changed and still stands, with the field, `None`
    /// for all of it.
    pub rows: Vec<(BlockKind, usize, Option<&'static str>)>,
    /// The blocks it added entries to or took them from.
    pub blocks: Vec<BlockKind>,
    pub volumes: bool,
    pub encounters: bool,
    pub plants: bool,
    pub fog: bool,
    pub flocks: bool,
}

/// A list whose entries steps add and take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum List {
    Placed(BlockKind),
    Volumes(VolumeKind),
}

/// Which part of an entry an operation writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Field(&'static str),
    Area,
    Label,
    Name,
    All,
}

/// What an operation replaces whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Whole {
    Encounters,
    Plants,
    Fog,
    Flocks,
    Names,
    Data(u32),
    Palette(BlockKind),
}

impl Undo {
    fn entry(&self) -> Option<(List, usize, Part)> {
        Some(match self {
            Undo::Set(s) => (List::Placed(s.block), s.index, Part::Field(s.field)),
            Undo::ObjectNamed(named) => {
                let (block, index) = named.entry();
                (List::Placed(block), index, Part::Name)
            }
            Undo::VolumeSet { kind, index, .. } => (List::Volumes(*kind), *index, Part::All),
            Undo::Area { index, .. } => (List::Placed(BlockKind::NetgameFlags), *index, Part::Area),
            Undo::Label { index, .. } => (List::Placed(BlockKind::NetgameFlags), *index, Part::Label),
            _ => return None,
        })
    }

    fn whole(&self) -> Option<Whole> {
        Some(match self {
            Undo::Encounters(_) => Whole::Encounters,
            Undo::Plants(_) => Whole::Plants,
            Undo::Fog(_) => Whole::Fog,
            Undo::Flocks(_) => Whole::Flocks,
            Undo::VolumeRemoved(r) if r.flocks.is_some() => Whole::Flocks,
            Undo::ObjectNamed(_) => Whole::Names,
            Undo::Data { pair, .. } => Whole::Data(*pair),
            Undo::PaletteAdded { block, .. } => Whole::Palette(*block),
            _ => return None,
        })
    }

    /// The list whose length it changed.
    fn list(&self) -> Option<List> {
        Some(match self {
            Undo::Added { block, .. } => List::Placed(*block),
            Undo::Removed(r) => List::Placed(r.kind),
            Undo::VolumeAdded { kind, .. } => List::Volumes(*kind),
            Undo::VolumeRemoved(r) => List::Volumes(r.kind),
            _ => return None,
        })
    }

    /// The same of entry `index`.
    fn at(&self, index: usize) -> Undo {
        let mut out = self.clone();
        match &mut out {
            Undo::Set(SetField { index: i, .. }) | Undo::VolumeSet { index: i, .. } | Undo::Area { index: i, .. } | Undo::Label { index: i, .. } => *i = index,
            _ => {}
        }
        out
    }
}

impl Op {
    /// Whether it is what `undo` was recorded for.
    fn made(&self, undo: &Undo) -> bool {
        match (self, undo) {
            (Op::Set(a), Undo::Set(b)) => super::same_field(a, b),
            (Op::Area { index, .. }, Undo::Area { index: i, .. }) | (Op::Label { index, .. }, Undo::Label { index: i, .. }) => index == i,
            (Op::VolumeSet { kind, index, .. }, Undo::VolumeSet { kind: k, index: i, .. }) => kind == k && index == i,
            (Op::VolumeName { index, .. }, Undo::VolumeSet { kind: VolumeKind::Trigger, index: i, .. }) => index == i,
            (Op::ObjectName { .. }, Undo::ObjectNamed(_))
            | (Op::Data { .. }, Undo::Data { .. })
            | (Op::Encounters(_), Undo::Encounters(_))
            | (Op::Plants(_), Undo::Plants(_))
            | (Op::Fog(_), Undo::Fog(_))
            | (Op::Flocks(_), Undo::Flocks(_)) => true,
            _ => false,
        }
    }

    /// The same of entry `index`.
    fn at(&self, index: usize) -> Op {
        let mut out = self.clone();
        match &mut out {
            Op::Set(SetField { index: i, .. })
            | Op::VolumeSet { index: i, .. }
            | Op::VolumeName { index: i, .. }
            | Op::Area { index: i, .. }
            | Op::Label { index: i, .. } => *i = index,
            _ => {}
        }
        out
    }
}

/// The entries of the lists a step changed, followed back from now: in each
/// slot, where its entry is now, `None` for one that is gone.
#[derive(Clone, Debug)]
struct Slots(Vec<(List, Vec<Option<usize>>)>);

impl Slots {
    fn of(scenario: &Scenario, step: &Applied) -> Self {
        let mut lists: Vec<List> = Vec::new();
        for undo in &step.before {
            let list = undo.entry().map(|(list, ..)| list).or_else(|| undo.list());
            lists.extend(list.filter(|list| !lists.contains(list)));
        }
        Self(lists.into_iter().map(|list| (list, (0..length(scenario, list)).map(Some).collect())).collect())
    }

    fn list(&mut self, list: List) -> Option<&mut Vec<Option<usize>>> {
        self.0.iter_mut().find(|(l, _)| *l == list).map(|(_, rows)| rows)
    }

    fn now(&self, list: List, index: usize) -> Option<usize> {
        self.0.iter().find(|(l, _)| *l == list).and_then(|(_, rows)| rows.get(index).copied().flatten())
    }

    fn last(&self, list: List) -> Option<usize> {
        self.0.iter().find(|(l, _)| *l == list).and_then(|(_, rows)| rows.last().copied().flatten())
    }

    /// Back over one operation. `held` has where the entries a step took are
    /// now, when a later one put them back.
    fn back(&mut self, undo: &Undo, held: &mut Vec<Option<usize>>) {
        if let Undo::Reversed(r) = undo {
            // Before it, the entries the step added stood, and those it took
            // did not.
            for undo in &r.before {
                let removed = match undo {
                    Undo::Removed(r) => Some(r.index),
                    Undo::VolumeRemoved(r) => Some(r.index),
                    _ => None,
                };
                let Some(rows) = undo.list().and_then(|list| self.list(list)) else { continue };
                match removed {
                    Some(index) if index < rows.len() => held.push(rows.swap_remove(index)),
                    Some(_) => {}
                    None => rows.push(None),
                }
            }
            return;
        }
        let removed = match undo {
            Undo::Removed(r) => Some(r.index),
            Undo::VolumeRemoved(r) => Some(r.index),
            _ => None,
        };
        let Some(rows) = undo.list().and_then(|list| self.list(list)) else { return };
        match removed {
            Some(index) => {
                let was = held.pop().flatten();
                match rows.get_mut(index) {
                    Some(slot) => {
                        let moved = std::mem::replace(slot, was);
                        rows.push(moved);
                    }
                    None => rows.push(was),
                }
            }
            None => {
                rows.pop();
            }
        }
    }
}

fn length(scenario: &Scenario, list: List) -> usize {
    match list {
        List::Placed(kind) => scenario.block(kind).len(),
        List::Volumes(kind) => scenario.volume_block(kind).len(),
    }
}

/// What the steps after one did.
struct Later<'a> {
    slots: Slots,
    /// The entries changed, by where they are now.
    entries: Vec<(List, usize, Part, &'a str)>,
    wholes: Vec<(Whole, &'a str)>,
    /// The lists that entries were added to or taken from.
    moved: Vec<List>,
}

impl<'a> Later<'a> {
    fn changed(&self, list: List, now: usize, part: Option<Part>) -> Option<&'a str> {
        let same = |p: Part| part.is_none_or(|part| part == p || part == Part::All || p == Part::All);
        self.entries.iter().find(|(l, i, p, _)| *l == list && *i == now && same(*p)).map(|(.., label)| *label)
    }

    fn replaced(&self, whole: Whole) -> Option<&'a str> {
        self.wholes.iter().find(|(w, _)| *w == whole).map(|(_, label)| *label)
    }

    /// Nothing after the step stands in the way of its own undo record.
    fn leaves(&self, step: &Applied) -> bool {
        step.before.iter().all(|undo| {
            if let Undo::PaletteAdded { block, .. } = undo {
                let list = List::Placed(*block);
                return !self.moved.contains(&list) && self.replaced(Whole::Palette(*block)).is_none() && !self.entries.iter().any(|e| e.0 == list);
            }
            let list = undo.entry().map(|(list, ..)| list).or_else(|| undo.list());
            let names = matches!(undo, Undo::Removed(_) | Undo::ObjectNamed(_)) && self.replaced(Whole::Names).is_some();
            !names && list.is_none_or(|list| !self.moved.contains(&list))
        })
    }
}

const GONE: &str = "What it changed was deleted since: put that back first";

fn on_top(label: &str) -> String {
    format!("A later change is on top of it ({label}): put that back first")
}

impl History {
    /// The steps that were put back, each with the step that did it, while
    /// both stand.
    pub fn put_back_steps(&self) -> impl Iterator<Item = (u64, u64)> {
        self.pairs.iter().copied().filter(|(step, by)| self.stands(*step) && self.stands(*by))
    }

    fn stands(&self, serial: u64) -> bool {
        self.done.iter().any(|step| step.serial == serial)
    }

    /// The step `by` put `step` back.
    pub(crate) fn note_put_back(&mut self, step: u64, by: u64) {
        self.pairs.push((step, by));
    }

    fn later<'a>(&'a self, scenario: &Scenario, at: usize) -> Later<'a> {
        let step = &self.done[at];
        let pairs: Vec<(u64, u64)> = self.put_back_steps().collect();
        let mut later = Later { slots: Slots::of(scenario, step), entries: Vec::new(), wholes: Vec::new(), moved: Vec::new() };
        let mut held: Vec<(u64, Vec<Option<usize>>)> = Vec::new();
        for next in self.done[at + 1..].iter().rev() {
            // A step and what put it back came to nothing between them.
            let of = pairs.iter().find(|(step, by)| next.serial == *step || next.serial == *by).map(|(step, _)| *step);
            let puts_back = of.is_some_and(|step| step != next.serial);
            let mut none = Vec::new();
            let mut taken = of.and_then(|of| held.iter().position(|(step, _)| *step == of)).map_or_else(Vec::new, |n| held.swap_remove(n).1);
            for undo in next.before.iter().rev() {
                if of.is_none() {
                    let label = next.command.label.as_str();
                    if let Some((list, index, part)) = undo.entry()
                        && let Some(now) = later.slots.now(list, index)
                    {
                        later.entries.push((list, now, part, label));
                    }
                    later.wholes.extend(undo.whole().map(|whole| (whole, label)));
                }
                let lists: Vec<List> = match undo {
                    Undo::Reversed(r) => r.before.iter().filter_map(Undo::list).collect(),
                    _ => undo.list().into_iter().collect(),
                };
                if puts_back && let Some(list) = undo.list() && matches!(undo, Undo::Added { .. } | Undo::VolumeAdded { .. }) {
                    // It added again what the step took.
                    taken.push(later.slots.last(list));
                }
                later.moved.extend(lists);
                // A follower took out what the step added: nothing of that is held.
                let follower = puts_back && !matches!(undo, Undo::Reversed(_));
                later.slots.back(undo, if follower { &mut none } else { &mut taken });
            }
            if let Some(of) = of.filter(|_| puts_back) {
                held.push((of, taken));
            }
        }
        later
    }

    /// What step `serial` changed, by where that is now. `None` for a step
    /// that is not made.
    pub fn reach(&self, scenario: &Scenario, serial: u64) -> Option<Reach> {
        let at = self.done.iter().position(|step| step.serial == serial)?;
        let mut slots = self.later(scenario, at).slots;
        let mut out = Reach::default();
        for undo in self.done[at].before.iter().rev() {
            let row = undo.entry().and_then(|(list, index, part)| Some((list, slots.now(list, index)?, part)));
            match (row, undo.list()) {
                (Some((List::Placed(kind), now, part)), _) => {
                    let field = if let Part::Field(name) = part { Some(name) } else { None };
                    out.rows.push((kind, now, field));
                }
                (Some((List::Volumes(_), ..)), _) | (_, Some(List::Volumes(_))) => out.volumes = true,
                (_, Some(List::Placed(kind))) => {
                    if matches!(undo, Undo::Added { .. })
                        && let Some(now) = slots.last(List::Placed(kind))
                    {
                        out.rows.push((kind, now, None));
                    }
                    if !out.blocks.contains(&kind) {
                        out.blocks.push(kind);
                    }
                }
                _ => {}
            }
            match undo.whole() {
                Some(Whole::Encounters) => out.encounters = true,
                Some(Whole::Plants) => out.plants = true,
                Some(Whole::Fog) => out.fog = true,
                Some(Whole::Flocks) => out.flocks = true,
                _ => {}
            }
            slots.back(undo, &mut Vec::new());
        }
        Some(out)
    }

    /// The operations that put step `serial` back as the level is now, or
    /// why it can't be.
    pub fn put_back(&self, scenario: &Scenario, serial: u64) -> Result<Vec<Op>, String> {
        let Some(at) = self.done.iter().position(|step| step.serial == serial) else {
            return Err("It is not one of the level's changes any more".into());
        };
        let step = &self.done[at];
        if self.put_back_steps().any(|(step, _)| step == serial) {
            return Err("It is put back already".into());
        }
        if self.pairs.iter().any(|(_, by)| *by == serial) {
            return Err("It put another change back: Undo takes it back".into());
        }
        let later = self.later(scenario, at);
        let added = self.check(step, &later)?;
        if later.leaves(step) {
            if let Some(what) = super::held_by_script(scenario, &step.before) {
                return Err(super::script_holds(what));
            }
            let revisions = step.before.iter().filter_map(Undo::layout).collect();
            return Ok(vec![Op::Reverse(Box::new(Reversal { ops: step.command.ops.clone(), before: step.before.clone(), revisions }))]);
        }
        follow(scenario, step, later, &added)
    }

    /// Refuses a step whose entries are gone or were changed again since.
    /// The entries it added, by where they are now.
    fn check(&self, step: &Applied, later: &Later<'_>) -> Result<Vec<(List, usize)>, String> {
        let mut added: Vec<(List, usize)> = Vec::new();
        let mut slots = later.slots.clone();
        for undo in step.before.iter().rev() {
            if let Undo::Added { .. } | Undo::VolumeAdded { .. } = undo
                && let Some(list) = undo.list()
            {
                let now = slots.last(list).ok_or(GONE)?;
                if let Some(label) = later.changed(list, now, None) {
                    return Err(on_top(label));
                }
                added.push((list, now));
            }
            slots.back(undo, &mut Vec::new());
        }
        let mut slots = later.slots.clone();
        for undo in step.before.iter().rev() {
            if let Some((list, index, part)) = undo.entry() {
                let now = slots.now(list, index).ok_or(GONE)?;
                if !added.contains(&(list, now))
                    && let Some(label) = later.changed(list, now, Some(part))
                {
                    return Err(on_top(label));
                }
            }
            if let Some(whole) = undo.whole().filter(|whole| !matches!(whole, Whole::Palette(_) | Whole::Names))
                && let Some(label) = later.replaced(whole)
            {
                return Err(on_top(label));
            }
            slots.back(undo, &mut Vec::new());
        }
        Ok(added)
    }
}

/// Each part of `step` the other way round, where it is now. The palette
/// entry a placement brought stays: others may use it since.
fn follow(scenario: &Scenario, step: &Applied, later: Later<'_>, added: &[(List, usize)]) -> Result<Vec<Op>, String> {
    let names_changed = later.replaced(Whole::Names);
    let mut slots = later.slots;
    // Each entry taken so far: the last one is in its slot.
    let mut taken: Vec<(List, usize, usize)> = Vec::new();
    let mut lengths: Vec<(List, usize)> = Vec::new();
    let mut ops = Vec::new();
    let place = |taken: &[(List, usize, usize)], list: List, now: usize| {
        taken.iter().filter(|(l, ..)| *l == list).fold(now, |at, &(_, index, last)| if at == last { index } else { at })
    };
    let mut long = |list: List, by: isize| {
        let n = lengths.iter().position(|(l, _)| *l == list).unwrap_or_else(|| {
            lengths.push((list, length(scenario, list)));
            lengths.len() - 1
        });
        let was = lengths[n].1;
        lengths[n].1 = was.saturating_add_signed(by);
        was
    };
    for (n, undo) in step.before.iter().enumerate().rev() {
        match undo {
            Undo::Added { .. } | Undo::VolumeAdded { .. } => {
                let list = undo.list().ok_or(GONE)?;
                let now = slots.last(list).ok_or(GONE)?;
                let index = place(&taken, list, now);
                let last = long(list, -1).saturating_sub(1);
                taken.push((list, index, last));
                ops.push(match list {
                    List::Placed(block) => {
                        if let Some(why) = scenario.remove_refusal(block) {
                            return Err(why.to_owned());
                        }
                        Op::Remove { block, index }
                    }
                    List::Volumes(kind) => {
                        if let Some(why) = scenario.volume_remove_refusal(kind, now) {
                            return Err(why);
                        }
                        Op::VolumeRemove { kind, index }
                    }
                });
            }
            Undo::Removed(r) => {
                if scenario.removed_held_more(r) {
                    return Err("It had a script name, an area or a mark, and others were added or deleted since: put those back first".into());
                }
                long(List::Placed(r.kind), 1);
                ops.push(Op::Add { block: r.kind, entry: r.entry.clone() });
            }
            Undo::VolumeRemoved(r) => {
                long(List::Volumes(r.kind), 1);
                ops.push(Op::VolumeAdd { kind: r.kind, entry: r.entry.clone() });
            }
            Undo::PaletteAdded { .. } => {}
            Undo::Reversed(_) => return Err("It put another change back: Undo takes it back".into()),
            _ => {
                let mut index = None;
                if let Some((list, at, _)) = undo.entry() {
                    let now = slots.now(list, at).ok_or(GONE)?;
                    if added.contains(&(list, now)) {
                        slots.back(undo, &mut Vec::new());
                        continue;
                    }
                    index = Some(place(&taken, list, now));
                }
                if matches!(undo, Undo::ObjectNamed(_)) {
                    // Its record is of slots that may have moved.
                    return Err(on_top(names_changed.unwrap_or("something was added or deleted")));
                }
                let op = step.command.ops.get(n).filter(|op| op.made(undo));
                let Some(op) = op else {
                    return Err("It is part of a larger change: Undo takes it back".into());
                };
                let (op, before) = match index {
                    Some(index) => (op.at(index), undo.at(index)),
                    None => (op.clone(), undo.clone()),
                };
                ops.push(Op::Reverse(Box::new(Reversal { ops: vec![op], before: vec![before], revisions: Vec::new() })));
            }
        }
        slots.back(undo, &mut Vec::new());
    }
    if ops.is_empty() {
        return Err(GONE.into());
    }
    Ok(ops)
}

#[cfg(test)]
#[path = "put_back_tests.rs"]
mod tests;
