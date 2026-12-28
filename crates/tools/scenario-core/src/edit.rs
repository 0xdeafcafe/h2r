//! Edits as commands with undo and redo.
//!
//! A command is a list of operations applied together (moving a selection,
//! say): field sets, swap-removals and appends, of the placement blocks or
//! of the volume blocks ([`crate::volumes::VolumeKind`]). The history keeps, for each
//! applied command, what every operation replaced, so undo restores exactly
//! those bytes and counts. Consecutive commands with the same merge key (one
//! drag gesture) collapse into one undo step.
//!
//! Every step has a number from a counter that can be shared with the
//! map's other documents ([`History::share_steps`]), and keeps it through
//! undo and redo: whoever holds the documents steps them in one order.
use crate::{Error, Result};
use crate::layout::BlockKind;
use crate::scenario::names::ObjectNamed;
use crate::scenario::{LayoutChange, Removed, Scenario, TagRef, Value, VolumeRemoved};
use crate::volumes::VolumeKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

mod put_back;
pub use put_back::{Reach, Reversal};

/// One field change.
#[derive(Clone, Debug, PartialEq)]
pub struct SetField {
    pub block: BlockKind,
    pub index: usize,
    pub field: &'static str,
    pub value: Value,
}

/// One operation of a command.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Set(SetField),
    /// Swap-remove entry `index`: the last entry takes its slot.
    Remove {
        block: BlockKind,
        index: usize,
    },
    /// Append one entry (exactly one stride of bytes).
    Add {
        block: BlockKind,
        entry: Vec<u8>,
    },
    /// Append `tag` to a block's palette ([`crate::scenario::palette`]).
    PaletteAdd {
        block: BlockKind,
        tag: TagRef,
    },
    /// Give placement or device group `index` the script name `name`, or
    /// take its name off ([`crate::scenario::names`]).
    ObjectName {
        block: BlockKind,
        index: usize,
        name: Option<String>,
    },
    /// The same for trigger volume `index`.
    VolumeName {
        index: usize,
        name: Option<String>,
    },
    /// Replace entry `index` of a volume block with `entry`.
    VolumeSet {
        kind: VolumeKind,
        index: usize,
        entry: Vec<u8>,
    },
    /// Swap-remove entry `index` of a volume block.
    VolumeRemove {
        kind: VolumeKind,
        index: usize,
    },
    /// Append one entry to a volume block.
    VolumeAdd {
        kind: VolumeKind,
        entry: Vec<u8>,
    },
    /// Append a validated trigger-based transition between two BSPs.
    BspLink(crate::volumes::BspSwitch),
    /// Set or clear (`None`) the area of netgame flag `index`
    /// (docs/formats/game-markers/gametype-markers.md).
    Area {
        index: usize,
        area: Option<game_markers::Area>,
    },
    /// Set or clear (`None`) the ground label of netgame flag `index`.
    Label {
        index: usize,
        label: Option<crate::FlagLabel>,
    },
    /// Give the data reference whose `(size, address)` pair is at virtual
    /// address `pair` the payload `bytes` ([`Scenario::resize_data`]).
    Data {
        pair: u32,
        bytes: Vec<u8>,
    },
    /// Make the campaign encounters these ([`crate::encounters`]). In a
    /// merge run (one drag) the newest replaces the last.
    Encounters(Box<crate::encounters::Encounters>),
    /// Make the plants laid on the level these ([`Scenario::plants`]). The
    /// sets that did not change share their rows with the ones before.
    Plants(content::plants_doc::Plants),
    /// Make the level's own fog this ([`Scenario::fog`]). In a merge run the
    /// newest replaces the last.
    Fog(content::fog_doc::LevelFog),
    /// Make the level's flocks these ([`Scenario::flocks`]). In a merge run
    /// the newest replaces the last.
    Flocks(Vec<content::creatures_doc::Flock>),
    /// What an earlier step changed, as it was before it
    /// ([`History::put_back`]).
    Reverse(Box<Reversal>),
}

impl Op {
    /// Whether the op can need tag memory a save appends: an add (of a
    /// placement, a palette entry or a volume), a name, a
    /// resize or an encounters rewrite. Sets, removals, areas and labels
    /// never do.
    pub fn can_grow(&self) -> bool {
        matches!(
            self,
            Op::Add { .. }
                | Op::PaletteAdd { .. }
                | Op::VolumeName { .. }
                | Op::VolumeAdd { .. }
                | Op::BspLink(_)
                | Op::Data { .. }
                | Op::Encounters(_)
                | Op::Reverse(_)
        ) || matches!(self, Op::ObjectName { block, .. } if *block != BlockKind::DeviceGroups)
    }
}

/// A user action: one or more operations, undone as one step.
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub label: String,
    pub ops: Vec<Op>,
    /// Commands with equal merge keys in a row become one undo step (for
    /// example every frame of one drag). `None` never merges. Only commands
    /// made of field sets merge.
    pub merge: Option<u64>,
}
impl Command {
    pub fn set(block: BlockKind, index: usize, field: &'static str, value: Value) -> Self {
        Self {
            label: format!("set {field}"),
            ops: vec![Op::Set(SetField {
                block,
                index,
                field,
                value,
            })],
            merge: None,
        }
    }
    /// Remove entry `index` of a block (the last entry moves into its slot).
    pub fn remove(block: BlockKind, index: usize) -> Self {
        Self {
            label: format!("remove {block:?} {index}"),
            ops: vec![Op::Remove { block, index }],
            merge: None,
        }
    }
    /// Append an entry to a block; it becomes the block's last entry.
    pub fn add(block: BlockKind, entry: Vec<u8>) -> Self {
        Self {
            label: format!("add {block:?}"),
            ops: vec![Op::Add { block, entry }],
            merge: None,
        }
    }
    /// Set or clear the ground label of netgame flag `index`.
    pub fn label(index: usize, label: Option<crate::FlagLabel>) -> Self {
        Self {
            label: if label.is_some() { "set label" } else { "clear label" }.into(),
            ops: vec![Op::Label { index, label }],
            merge: None,
        }
    }
    /// Set or clear the area of netgame flag `index`.
    pub fn area(index: usize, area: Option<game_markers::Area>) -> Self {
        Self {
            label: if area.is_some() { "set area" } else { "clear area" }.into(),
            ops: vec![Op::Area { index, area }],
            merge: None,
        }
    }
    /// Give the data reference at `pair` the payload `bytes`, of any
    /// length.
    pub fn resize_data(pair: u32, bytes: Vec<u8>, label: &str) -> Self {
        Self {
            label: if label.is_empty() {
                format!("resize data at {pair:#010x}")
            } else {
                format!("resize {label}")
            },
            ops: vec![Op::Data { pair, bytes }],
            merge: None,
        }
    }
    pub fn merging(mut self, key: u64) -> Self {
        self.merge = Some(key);
        self
    }
    fn only_sets(&self) -> bool {
        self.ops
            .iter()
            .all(|o| matches!(o, Op::Set(_) | Op::VolumeSet { .. } | Op::Area { .. } | Op::Encounters(_) | Op::Fog(_) | Op::Flocks(_)))
    }
}

/// What an applied operation replaced.
#[derive(Clone, Debug, PartialEq)]
enum Undo {
    Set(SetField),
    Removed(Removed),
    Added {
        block: BlockKind,
        entry: Vec<u8>,
        layout: LayoutChange,
    },
    PaletteAdded {
        block: BlockKind,
        tag: TagRef,
    },
    ObjectNamed(ObjectNamed),
    /// The volume entry's old bytes.
    VolumeSet {
        kind: VolumeKind,
        index: usize,
        entry: Vec<u8>,
    },
    VolumeRemoved(VolumeRemoved),
    VolumeAdded {
        kind: VolumeKind,
        entry: Vec<u8>,
    },
    /// The flag's old area.
    Area {
        index: usize,
        area: Option<game_markers::Area>,
    },
    /// The flag's old label.
    Label {
        index: usize,
        label: Option<crate::FlagLabel>,
    },
    /// The data reference's old edit (`None`: the source's bytes).
    Data {
        pair: u32,
        bytes: Option<Vec<u8>>,
    },
    /// The encounters before.
    Encounters(Box<crate::encounters::Encounters>),
    /// The plants before.
    Plants(content::plants_doc::Plants),
    /// The level's own fog before.
    Fog(content::fog_doc::LevelFog),
    /// The flocks before.
    Flocks(Vec<content::creatures_doc::Flock>),
    /// The step that was put back stands again.
    Reversed(Box<Reversal>),
}

impl Undo {
    /// The revision a structural operation made.
    fn layout(&self) -> Option<LayoutChange> {
        match self {
            Undo::Removed(r) => Some(r.layout),
            Undo::Added { layout, .. } => Some(*layout),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
struct Applied {
    command: Command,
    /// What each operation replaced, in application order.
    before: Vec<Undo>,
    /// The step's number on [`History`]'s counter.
    serial: u64,
}

/// A command that was undone.
#[derive(Clone, Debug)]
struct Undone {
    command: Command,
    /// The revision of each structural operation, in replay order.
    revisions: Vec<LayoutChange>,
    serial: u64,
    /// The counter's value when it was undone: a step with a later number was
    /// made since.
    at: u64,
}

/// What [`History::try_out`] set aside, for [`History::take_back`].
#[derive(Debug)]
pub struct Tried {
    done: usize,
    undone: Vec<Undone>,
}

/// Undo and redo stacks over a [`Scenario`].
#[derive(Clone, Debug, Default)]
pub struct History {
    done: Vec<Applied>,
    undone: Vec<Undone>,
    /// The steps that were put back, each with the step that did it.
    pairs: Vec<(u64, u64)>,
    /// What numbers the steps, shared with the map's other documents so
    /// that theirs and these have one order.
    steps: Arc<AtomicU64>,
}

impl History {
    /// Number the steps from here on `steps`.
    pub fn share_steps(&mut self, steps: &Arc<AtomicU64>) {
        if !Arc::ptr_eq(&self.steps, steps) {
            self.steps = steps.clone();
        }
    }

    /// The number of the step [`Self::undo`] takes.
    pub fn step_serial(&self) -> Option<u64> {
        self.done.last().map(|step| step.serial)
    }

    /// The number of the step [`Self::redo`] takes.
    pub fn redo_serial(&self) -> Option<u64> {
        self.undone.last().map(|step| step.serial)
    }

    /// The number and the label of each step [`Self::undo`] (`undo`), or
    /// [`Self::redo`], takes, the next one first. `made` is the number of the
    /// newest step of the documents that share the counter, for one to undo
    /// them all in one order: [`Self::redo`] has none that was undone before
    /// that one was made. 0 leaves none out.
    pub fn steps(&self, undo: bool, made: u64) -> impl Iterator<Item = (u64, &str)> {
        let done = self.done.iter().rev().filter(move |_| undo).map(|step| (step.serial, step.command.label.as_str()));
        let undone = self.undone.iter().rev().take_while(move |step| !undo && step.at >= made);
        done.chain(undone.map(|step| (step.serial, step.command.label.as_str())))
    }

    /// Apply a command. If any operation fails, the ones before it are
    /// rolled back and the scenario is unchanged.
    pub fn apply(&mut self, scenario: &mut Scenario, command: Command) -> Result<()> {
        let before = apply_all(scenario, &command.ops, &[])?;
        self.undone.clear();
        // A step another document made since ends the run.
        if let (Some(key), Some(last)) = (command.merge, self.done.last_mut())
            && last.command.merge == Some(key)
            && last.serial == self.steps.load(Ordering::Relaxed)
            && command.only_sets()
            && last.command.only_sets()
        {
            // Keep the oldest "before" for each field; take the new targets.
            for b in before {
                if !last.before.iter().any(|x| same_undo(x, &b)) {
                    last.before.push(b);
                }
            }
            for op in command.ops {
                match last.command.ops.iter_mut().find(|x| same_op(x, &op)) {
                    Some(x) => *x = op,
                    None => last.command.ops.push(op),
                }
            }
            return Ok(());
        }
        let serial = self.steps.fetch_add(1, Ordering::Relaxed) + 1;
        self.done.push(Applied { command, before, serial });
        Ok(())
    }

    /// Why the next undo (else redo) is not taken: it would take a volume,
    /// a squad or an object's name that a compiled script holds by its
    /// index, or move one to another. The scripts keep their own steps, so
    /// the order the two are undone in is the user's to choose.
    pub fn step_refusal(&self, scenario: &Scenario, undo: bool) -> Option<String> {
        let held = if undo {
            held_by_script(scenario, &self.done.last()?.before)
        } else {
            self.undone.last()?.command.ops.iter().find_map(|op| match op {
                Op::Encounters(e) if scenario.encounters().moves_script_squad(e) => Some("a squad"),
                _ => None,
            })
        };
        held.map(script_holds)
    }

    /// Undo the last command. Returns its label. Refused as
    /// [`Self::step_refusal`] says.
    pub fn undo(&mut self, scenario: &mut Scenario) -> Result<Option<String>> {
        if let Some(why) = self.step_refusal(scenario, true) {
            return Err(Error::Declined(why));
        }
        let Some(applied) = self.done.pop() else {
            return Ok(None);
        };
        if let Err(e) = revert(scenario, &applied.before) {
            self.done.push(applied);
            return Err(e);
        }
        let revisions = applied.before.iter().filter_map(Undo::layout).collect();
        let label = applied.command.label.clone();
        let mut command = applied.command;
        command.merge = None;
        let at = self.steps.load(Ordering::Relaxed);
        self.undone.push(Undone { command, revisions, serial: applied.serial, at });
        Ok(Some(label))
    }

    /// Redo the last undone command. Returns its label. Refused as
    /// [`Self::step_refusal`] says.
    pub fn redo(&mut self, scenario: &mut Scenario) -> Result<Option<String>> {
        if let Some(why) = self.step_refusal(scenario, false) {
            return Err(Error::Declined(why));
        }
        let Some(step) = self.undone.pop() else {
            return Ok(None);
        };
        match apply_all(scenario, &step.command.ops, &step.revisions) {
            Ok(before) => {
                let label = step.command.label.clone();
                self.done.push(Applied { command: step.command, before, serial: step.serial });
                Ok(Some(label))
            }
            Err(e) => {
                self.undone.push(step);
                Err(e)
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }
    /// Commands from here on may be taken back whole ([`Self::take_back`]).
    /// What Redo had is set aside, for a new command drops it.
    pub fn try_out(&mut self) -> Tried {
        self.seal();
        Tried { done: self.done.len(), undone: std::mem::take(&mut self.undone) }
    }

    /// Take back every command since `tried`, as if none had been made: they
    /// are no steps to redo, and Redo has what it had.
    pub fn take_back(&mut self, scenario: &mut Scenario, tried: Tried) -> Result<()> {
        while self.done.len() > tried.done {
            let Some(applied) = self.done.pop() else { break };
            if let Err(e) = revert(scenario, &applied.before) {
                self.done.push(applied);
                return Err(e);
            }
        }
        self.undone = tried.undone;
        Ok(())
    }

    /// Stop the last command from merging with the next one (end of a drag).
    pub fn seal(&mut self) {
        if let Some(last) = self.done.last_mut() {
            last.command.merge = None;
        }
    }
}

/// What of a compiled script's the undoing of `before` would take or move.
fn held_by_script(scenario: &Scenario, before: &[Undo]) -> Option<&'static str> {
    let is_volume = |u: &&Undo| {
        matches!(u, Undo::VolumeAdded { kind: VolumeKind::Trigger, .. })
    };
    let is_group = |u: &&Undo| {
        matches!(u, Undo::Added { block: BlockKind::DeviceGroups, .. })
    };
    let added = before.iter().filter(is_volume).count();
    let groups = before.iter().filter(is_group).count();
    if added > 0 && scenario.script_holds_last_volumes(added) {
        Some("a trigger volume")
    } else if groups > 0 && scenario.script_holds_last_groups(groups) {
        Some("a device group")
    } else {
        before.iter().find_map(|u| match u {
            Undo::VolumeRemoved(r)
                if r.kind == VolumeKind::Trigger && scenario.script_holds_volume(r.index) =>
            {
                Some("a trigger volume")
            }
            Undo::Removed(r)
                if r.kind == BlockKind::DeviceGroups && scenario.script_holds_group(r.index) =>
            {
                Some("a device group")
            }
            Undo::ObjectNamed(n) if scenario.script_holds_naming(n) => Some("an object"),
            Undo::Encounters(e) if scenario.encounters().moves_script_squad(e) => Some("a squad"),
            _ => None,
        })
    }
}

fn script_holds(what: &str) -> String {
    format!("a compiled script names {what} this would take or move: undo or change the script first")
}

fn same_field(a: &SetField, b: &SetField) -> bool {
    a.block == b.block && a.index == b.index && a.field == b.field
}

/// Whether two set operations write the same field or volume entry.
fn same_op(a: &Op, b: &Op) -> bool {
    match (a, b) {
        (Op::Set(a), Op::Set(b)) => same_field(a, b),
        (
            Op::VolumeSet { kind, index, .. },
            Op::VolumeSet {
                kind: k, index: i, ..
            },
        ) => kind == k && index == i,
        (Op::Area { index, .. }, Op::Area { index: i, .. }) => index == i,
        (Op::Encounters(_), Op::Encounters(_)) | (Op::Fog(_), Op::Fog(_)) | (Op::Flocks(_), Op::Flocks(_)) => true,
        _ => false,
    }
}

fn same_undo(a: &Undo, b: &Undo) -> bool {
    match (a, b) {
        (Undo::Set(a), Undo::Set(b)) => same_field(a, b),
        (
            Undo::VolumeSet { kind, index, .. },
            Undo::VolumeSet {
                kind: k, index: i, ..
            },
        ) => kind == k && index == i,
        (Undo::Area { index, .. }, Undo::Area { index: i, .. }) => index == i,
        (Undo::Encounters(_), Undo::Encounters(_)) | (Undo::Fog(_), Undo::Fog(_)) | (Undo::Flocks(_), Undo::Flocks(_)) => true,
        _ => false,
    }
}

fn apply_all(
    scenario: &mut Scenario,
    ops: &[Op],
    revisions: &[LayoutChange],
) -> Result<Vec<Undo>> {
    let mut replay = revisions.iter().copied();
    let mut before = Vec::with_capacity(ops.len());
    for op in ops {
        let r = match op {
            Op::Set(s) => scenario.set(s.block, s.index, s.field, s.value).map(|old| {
                Undo::Set(SetField {
                    value: old,
                    ..s.clone()
                })
            }),
            Op::Remove { block, index } => scenario
                .remove_with_rev(*block, *index, replay.next())
                .map(Undo::Removed),
            Op::Add { block, entry } => scenario
                .add_with_rev(*block, entry.clone(), replay.next())
                .map(|(_, layout)| Undo::Added {
                    block: *block,
                    entry: entry.clone(),
                    layout,
                }),
            Op::PaletteAdd { block, tag } => scenario
                .add_palette(*block, *tag)
                .map(|_| Undo::PaletteAdded { block: *block, tag: *tag }),
            Op::ObjectName { block, index, name } => scenario
                .name_object(*block, *index, name.as_deref())
                .map(Undo::ObjectNamed),
            Op::VolumeName { index, name } => scenario
                .name_volume(*index, name.as_deref())
                .map(|entry| Undo::VolumeSet {
                    kind: VolumeKind::Trigger,
                    index: *index,
                    entry,
                }),
            Op::VolumeSet { kind, index, entry } => scenario
                .set_volume(*kind, *index, entry.clone())
                .map(|old| Undo::VolumeSet {
                    kind: *kind,
                    index: *index,
                    entry: old,
                }),
            Op::VolumeRemove { kind, index } => scenario
                .remove_volume(*kind, *index)
                .map(Undo::VolumeRemoved),
            Op::Area { index, area } => scenario
                .set_area(*index, area.clone())
                .map(|old| Undo::Area {
                    index: *index,
                    area: old,
                }),
            Op::Label { index, label } => scenario
                .set_label(*index, *label)
                .map(|old| Undo::Label {
                    index: *index,
                    label: old,
                }),
            Op::Data { pair, bytes } => scenario
                .resize_data(*pair, bytes.clone())
                .map(|old| Undo::Data {
                    pair: *pair,
                    bytes: old,
                }),
            Op::Encounters(next) => scenario
                .set_encounters((**next).clone())
                .map(|old| Undo::Encounters(Box::new(old))),
            Op::Plants(next) => scenario.set_plants(next.clone()).map(Undo::Plants),
            Op::Fog(next) => scenario.set_fog(next.clone()).map(Undo::Fog),
            Op::Flocks(next) => scenario.set_flocks(next.clone()).map(Undo::Flocks),
            Op::Reverse(step) => revert(scenario, &step.before).map(|()| Undo::Reversed(step.clone())),
            Op::BspLink(link) => scenario.add_bsp_link(*link).map(|entry| Undo::VolumeAdded {
                kind: VolumeKind::BspSwitch,
                entry,
            }),
            Op::VolumeAdd { kind, entry } => {
                scenario
                    .add_volume(*kind, entry.clone())
                    .map(|_| Undo::VolumeAdded {
                        kind: *kind,
                        entry: entry.clone(),
                    })
            }
        };
        match r {
            Ok(u) => before.push(u),
            Err(e) => {
                // Restores what was just replaced, so it cannot fail.
                let _ = revert(scenario, &before);
                return Err(e);
            }
        }
    }
    Ok(before)
}

/// Undo operations newest first. Field values are written without
/// validation, so a damaged source value comes back exactly.
fn revert(scenario: &mut Scenario, before: &[Undo]) -> Result<()> {
    for u in before.iter().rev() {
        match u {
            Undo::Set(s) => {
                scenario.write(s.block, s.index, s.field, s.value)?;
            }
            Undo::Removed(r) => scenario.unremove(r)?,
            Undo::Added { block, entry, .. } => scenario.unadd(*block, entry)?,
            Undo::PaletteAdded { block, tag } => scenario.unadd_palette(*block, *tag)?,
            Undo::ObjectNamed(named) => scenario.unname_object(named)?,
            Undo::VolumeSet { kind, index, entry } => {
                scenario.write_volume(*kind, *index, entry.clone())?;
            }
            Undo::VolumeRemoved(r) => scenario.unremove_volume(r)?,
            Undo::VolumeAdded { kind, entry } => scenario.unadd_volume(*kind, entry)?,
            Undo::Area { index, area } => {
                scenario.write_area(*index, area.clone())?;
            }
            Undo::Label { index, label } => {
                scenario.write_label(*index, *label)?;
            }
            Undo::Data { pair, bytes } => scenario.write_data(*pair, bytes.clone()),
            Undo::Encounters(old) => {
                scenario.set_encounters((**old).clone())?;
            }
            Undo::Plants(old) => {
                scenario.set_plants(old.clone())?;
            }
            Undo::Fog(old) => {
                scenario.set_fog(old.clone())?;
            }
            Undo::Flocks(old) => {
                scenario.set_flocks(old.clone())?;
            }
            Undo::Reversed(step) => {
                apply_all(scenario, &step.ops, &step.revisions)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod layout_revision_tests {
    use super::*;
    use crate::fixture::fixture;
    use map::Map;
    use std::io::Cursor;

    fn scenario() -> Scenario {
        let mut map = Map::from_reader(Cursor::new(fixture())).unwrap();
        Scenario::read(&mut map).unwrap()
    }

    #[test]
    fn direct_structural_inverses_restore_only_their_own_layout() {
        let mut s = scenario();
        let block = BlockKind::Weapons;
        let entry = s.block(block).entry(0).unwrap().to_vec();
        s.add(block, entry.clone()).unwrap();
        let appended = s.block(block).layout_rev();
        let removed = s.remove(block, 0).unwrap();
        assert_ne!(s.block(block).layout_rev(), appended);
        s.unremove(&removed).unwrap();
        assert_eq!(s.block(block).layout_rev(), appended);
        s.set(block, 0, "scale", Value::Float(2.0)).unwrap();
        assert_eq!(s.block(block).layout_rev(), appended);
        s.unadd(block, &entry).unwrap();
        assert_eq!(s.block(block).layout_rev(), 0);

        let removed = s.remove(block, 0).unwrap();
        s.add(block, entry).unwrap();
        let intervening = s.block(block).layout_rev();
        s.unremove(&removed).unwrap();
        let inserted = s.block(block).layout_rev();
        assert_ne!(inserted, 0);
        assert_ne!(inserted, intervening);
        let entries = s.block(block);
        let last = entries.entry(entries.len() - 1).unwrap().to_vec();
        s.unadd(block, &last).unwrap();
        assert!(![0, intervening, inserted].contains(&s.block(block).layout_rev()));

        let mut source = scenario();
        let last = source.block(block).entry(1).unwrap().to_vec();
        source.unadd(block, &last).unwrap();
        assert_ne!(source.block(block).layout_rev(), 0);
    }

    #[test]
    fn structural_redo_reuses_a_revision_only_on_its_parent_layout() {
        let mut s = scenario();
        let mut h = History::default();
        let block = BlockKind::Weapons;
        let entry = s.block(block).entry(1).unwrap().to_vec();
        h.apply(&mut s, Command::remove(block, 0)).unwrap();
        let recorded = s.block(block).layout_rev();
        assert_ne!(recorded, 0);
        assert_eq!(s.block(BlockKind::Scenery).layout_rev(), 0);
        h.undo(&mut s).unwrap();
        assert_eq!(s.block(block).layout_rev(), 0);
        h.redo(&mut s).unwrap();
        assert_eq!(s.block(block).layout_rev(), recorded);

        h.undo(&mut s).unwrap();
        s.remove(block, 1).unwrap();
        s.add(block, entry).unwrap();
        let parent = s.block(block).layout_rev();
        assert_eq!(s.block(block).len(), 2);
        h.redo(&mut s).unwrap();
        let diverged = s.block(block).layout_rev();
        assert_ne!(diverged, recorded);
        assert_ne!(diverged, parent);
        h.undo(&mut s).unwrap();
        assert_eq!(s.block(block).layout_rev(), parent);
        h.apply(&mut s, Command::remove(block, 0)).unwrap();
        assert_ne!(s.block(block).layout_rev(), diverged);
        assert!(!h.can_redo());
    }

    #[test]
    fn failed_structural_commands_restore_slots_and_the_redo_branch() {
        let mut s = scenario();
        let mut h = History::default();
        let block = BlockKind::Weapons;
        let flag = BlockKind::NetgameFlags;
        let entry = s.block(block).entry(1).unwrap().to_vec();
        let before = s.changes();
        let replace = Command {
            label: "replace weapon and remove flag".into(),
            ops: vec![
                Op::Remove { block, index: 0 },
                Op::Add { block, entry },
                Op::Remove {
                    block: flag,
                    index: 0,
                },
            ],
            merge: None,
        };
        h.apply(&mut s, replace.clone()).unwrap();
        let recorded = [block, flag].map(|kind| s.block(kind).layout_rev());
        h.undo(&mut s).unwrap();

        let mut failed = replace;
        failed.ops.push(Op::Remove { block, index: 99 });
        assert!(h.apply(&mut s, failed).is_err());
        assert_eq!(s.changes(), before);
        assert_eq!(s.block(block).layout_rev(), 0);
        assert_eq!(s.block(flag).layout_rev(), 0);
        h.redo(&mut s).unwrap();
        assert_eq!(
            [block, flag].map(|kind| s.block(kind).layout_rev()),
            recorded
        );
    }

    #[test]
    fn reopening_a_saved_layout_makes_its_slot_order_the_source() {
        let mut source = Map::from_reader(Cursor::new(fixture())).unwrap();
        let mut s = Scenario::read(&mut source).unwrap();
        let block = BlockKind::Weapons;
        let replacement = s.new_entry(block, None, None).unwrap();
        let moved = s.block(block).entry(1).unwrap().to_vec();
        s.remove(block, 0).unwrap();
        s.add(block, replacement.clone()).unwrap();
        assert_ne!(s.block(block).layout_rev(), 0);

        let mut bytes = Cursor::new(Vec::new());
        crate::save::write_patched(&mut source, &s, &mut bytes).unwrap();
        bytes.set_position(0);
        let mut map = Map::from_reader(bytes).unwrap();
        let reopened = Scenario::read(&mut map).unwrap();
        assert_eq!(reopened.block(block).layout_rev(), 0);
        assert_eq!(
            reopened.block(block).source_entries(),
            &[moved, replacement]
        );
    }
}
