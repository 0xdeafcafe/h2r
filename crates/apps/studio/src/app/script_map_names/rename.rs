//! A level rename and its script edits share the placement's undo step, and
//! so does another name for a script the level's own things name.

use std::{collections::BTreeMap, ops::Range, path::PathBuf, sync::Arc};

use hs::Scenario;
use scenario_edit::{
    NameKind,
    encounters::{Target, Val},
};
use serde::Serialize;

use crate::app::{
    Action, App,
    encounters::EncounterAction,
    rules_edit::{CodeOffsets, Edit, apply_text_edits},
    script_many::Texts,
    scripts::{Loaded, nav::Key},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct References {
    pub compiled: usize,
    pub drafts: usize,
    pub game_type: usize,
}

impl References {
    pub(crate) fn total(self) -> usize {
        self.compiled + self.drafts + self.game_type
    }
}

#[derive(Debug)]
pub(in crate::app) struct Buffer {
    before: String,
    after: String,
    edits: Vec<(Range<usize>, String)>,
}

impl Buffer {
    fn new(text: &str, edits: Vec<rules::ide::TextEdit>) -> Self {
        let offsets = CodeOffsets::new(text);
        Self {
            before: text.to_owned(),
            after: apply_text_edits(text, 0, &edits).text,
            edits: edits.into_iter().map(|edit| (offsets.range(edit.range), edit.new_text)).collect(),
        }
    }

    /// Another text's part of a change: `edits` in the order they stand.
    pub(in crate::app) fn ranges(text: &str, edits: Vec<(Range<usize>, String)>) -> Result<Self, String> {
        let (mut after, mut from) = (String::with_capacity(text.len()), 0);
        for (range, new) in &edits {
            after.push_str(text.get(from..range.start).ok_or("The text changed while it was looked through")?);
            after.push_str(new);
            from = range.end;
        }
        after.push_str(text.get(from..).ok_or("The text changed while it was looked through")?);
        Ok(Self { before: text.to_owned(), after, edits })
    }

    pub(in crate::app) fn expected(&self, undo: bool) -> &str {
        if undo { &self.after } else { &self.before }
    }

    fn result(&self, undo: bool) -> &str {
        self.expected(!undo)
    }
}

struct GameType {
    path: Option<PathBuf>,
    title: String,
    buffer: Buffer,
}

struct Draft {
    key: Key,
    base: String,
    renamed_base: Option<String>,
    buffer: Buffer,
}

#[derive(Default)]
struct Step {
    tables: Option<(Scenario, Scenario)>,
    game_type: Option<GameType>,
    drafts: Vec<Draft>,
    /// Of a script's own new name: the texts it is in, and its text's key.
    texts: Option<Arc<Texts>>,
    references: References,
}

#[derive(Default)]
pub(crate) struct History {
    world: u64,
    steps: BTreeMap<u64, Arc<Step>>,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Count the typed references that will change with this level name.
    pub(crate) fn preview_script_rename(
        &mut self,
        kind: NameKind,
        index: usize,
        name: &str,
    ) -> Result<References, String> {
        self.sync_scripts();
        self.plan_script_rename(kind, index, name, false)
            .map(|step| step.references)
    }

    /// Apply the level edit and the chosen script edits together. A refusal
    /// leaves the level and its history as they were.
    pub(crate) fn rename_with_scripts(
        &mut self,
        kind: NameKind,
        index: usize,
        name: &str,
    ) -> Result<References, String> {
        self.sync_scripts();
        let mut step = self.plan_script_rename(kind, index, name, true)?;
        let checked = step
            .tables
            .as_ref()
            .map(|(_, after)| self.scripts_loaded()?.rebuilt(after.clone()))
            .transpose()?;
        let serial = self.level_step_with(&mut step, checked, |app| match kind {
            NameKind::Volume => app
                .perform(
                    Action::NameVolume {
                        index,
                        name: Some(name.to_owned()),
                    },
                    false,
                )
                .map(drop)
                .map_err(|why| why.to_string()),
            NameKind::Squad => app
                .encounter_apply(EncounterAction::Set {
                    target: Target::Squad(index),
                    fields: vec![("name".into(), Val::Text(name.to_owned()))],
                })
                .map(drop)
                .map_err(|why| why.message().to_owned()),
            _ => Err(
                "Only squads and trigger volumes can take their script references with them".into(),
            ),
        })?;
        let Some(serial) = serial else { return Ok(References::default()) };
        if step.references.total() > 0 {
            self.apply_rename_buffers(&step, serial, false);
        }
        let references = step.references;
        if references.total() > 0 {
            self.keep_rename(serial, step);
        }
        Ok(references)
    }

    /// Gives the script `old` the name `new` where the level's own things
    /// name it, with its tables as `after` and what that does to `texts`, as
    /// one step of the level.
    pub(in crate::app) fn rename_script_in_level(
        &mut self,
        [old, new]: [&str; 2],
        title: &str,
        after: Loaded,
        texts: Arc<Texts>,
    ) -> Result<(), String> {
        let tables = (self.scripts_loaded()?.tables.clone(), after.tables.clone());
        let mut step = Step { tables: Some(tables), texts: Some(Arc::clone(&texts)), ..Step::default() };
        let serial = self.level_step_with(&mut step, Some(after), |app| {
            app.session
                .edit_encounters(title, None, |e, _| e.rename_script(old, new))
                .map(drop)
                .map_err(|why| why.to_string())
        })?;
        let serial = serial.ok_or("Nothing in the level names that script")?;
        self.move_texts(&texts, serial, false);
        self.keep_rename(serial, step);
        Ok(())
    }

    /// Makes `placement` in the level with the scripts' tables as `checked`
    /// beside it, or neither. Gives the level's step, none when it had
    /// nothing to change.
    fn level_step_with(
        &mut self,
        step: &mut Step,
        checked: Option<Loaded>,
        placement: impl FnOnce(&mut App) -> Result<(), String>,
    ) -> Result<Option<u64>, String> {
        let before = self.session.step_serial();
        let tried = self
            .session
            .try_out()
            .ok_or("Open a level to rename a thing in it")?;
        let applied = placement(self).and_then(|()| {
            let Some(serial) = self
                .session
                .step_serial()
                .filter(|serial| Some(*serial) != before)
            else {
                return Ok(None);
            };
            if let Some(after) = checked {
                self.level_rename_tables(after)?;
                if let Some(doc) = &mut self.scripts.edit {
                    doc.clear_redo();
                }
                if let (Some((_, expected)), Ok(loaded)) = (&mut step.tables, self.scripts_loaded())
                {
                    *expected = loaded.tables.clone();
                }
            }
            Ok(Some(serial))
        });
        if !matches!(applied, Ok(Some(_))) {
            self.session
                .take_back(tried)
                .map_err(|why| why.to_string())?;
        }
        applied
    }

    /// Keeps what goes with the level's step `serial` when it is taken.
    fn keep_rename(&mut self, serial: u64, step: Step) {
        let world = self.session.world_rev();
        let active: std::collections::BTreeSet<_> = self
            .session
            .steps(true, 0)
            .map(|(serial, _)| serial)
            .collect();
        let history = &mut self.scripts.level_names.renames;
        if history.world != world {
            history.steps.clear();
            history.world = world;
        }
        history.steps.retain(|older, _| active.contains(older));
        history.steps.insert(serial, Arc::new(step));
    }

    fn plan_script_rename(
        &self,
        kind: NameKind,
        index: usize,
        new: &str,
        build_tables: bool,
    ) -> Result<Step, String> {
        let level = self
            .session
            .scenario()
            .ok_or("Open a level to rename a thing in it")?;
        let loaded = self.scripts_loaded()?;
        let squad = kind == NameKind::Squad;
        let (old, ty) =
            match kind {
                NameKind::Squad => (
                    Some(
                        level
                            .encounters()
                            .now
                            .squad(index)
                            .map_err(|why| why.to_string())?
                            .name(),
                    ),
                    "ai",
                ),
                NameKind::Volume => (
                    level
                        .volumes
                        .triggers
                        .get(index)
                        .ok_or("No such trigger volume")?
                        .name
                        .clone(),
                    "trigger_volume",
                ),
                _ => return Err(
                    "Only squads and trigger volumes can take their script references with them"
                        .into(),
                ),
            };
        let Some(old) = old.filter(|old| !old.is_empty() && old != new) else {
            return Ok(Step::default());
        };
        let mut step = Step::default();
        let mut spellings = BTreeMap::new();
        for token in loaded.entries.iter().flat_map(|entry| &entry.source.tokens) {
            let Some((found, at, bits, _, spelling)) = loaded.name_literal(token.datum) else {
                continue;
            };
            if (found, at) != (kind, index) {
                continue;
            }
            let spelling = if squad && bits >> 30 == 3 {
                let (_, start) = spelling
                    .split_once('/')
                    .ok_or("A compiled squad start has no qualified name")?;
                format!("{new}/{start}")
            } else {
                new.to_owned()
            };
            if loaded.tables.word_of(token.datum).ok().flatten() != Some(spelling.as_str()) {
                spellings.insert(token.datum, spelling);
            }
        }
        step.references.compiled = spellings.len();
        if build_tables && !spellings.is_empty() {
            let after = loaded
                .tables
                .with_symbol_spellings(&spellings)
                .map_err(|why| why.to_string())?;
            step.tables = Some((loaded.tables.clone(), after));
        }

        let drafts = self.scripts.drafts.borrow();
        let mut ctx = None;
        for (key, draft) in drafts.iter().filter(|(key, _)| key.map == loaded.map) {
            let ctx = ctx.get_or_insert_with(|| crate::app::external::context(loaded, Some(level)));
            let edits = hs::ide::rename_level_name(&draft.text, ctx, ty, &old, new);
            if edits.is_empty() {
                continue;
            }
            let edits: Vec<_> = edits
                .into_iter()
                .map(|edit| rules::ide::TextEdit {
                    range: rules::ide::Range {
                        start: rules::ide::Position {
                            line: edit.range.start.line,
                            character: edit.range.start.character,
                        },
                        end: rules::ide::Position {
                            line: edit.range.end.line,
                            character: edit.range.end.character,
                        },
                    },
                    new_text: edit.new_text,
                })
                .collect();
            step.references.drafts += edits.len();
            step.drafts.push(Draft {
                key: key.clone(),
                base: draft.base.clone(),
                renamed_base: None,
                buffer: Buffer::new(&draft.text, edits),
            });
        }
        if self.rules.opened {
            let edits = if squad {
                rules::ide::rename_level_squad(&self.rules.text, &old, new)
            } else {
                rules::ide::rename_level_label(
                    &self.rules.text,
                    &old,
                    new,
                    rules::labels::Class::Volume,
                )
            };
            step.references.game_type = edits.len();
            if !edits.is_empty() {
                step.game_type = Some(GameType {
                    path: self.rules.path.clone(),
                    title: self.rules.title.clone(),
                    buffer: Buffer::new(&self.rules.text, edits),
                });
            }
        }

        if let Some((_, after)) = &step.tables {
            let made = loaded.rebuilt(after.clone())?;
            for draft in &mut step.drafts {
                let entry = |l: &crate::app::scripts::Loaded| {
                    l.entries
                        .iter()
                        .position(|entry| Key::of(&l.map, entry) == draft.key)
                };
                if let (Some(before), Some(after)) = (entry(loaded), entry(&made))
                    && loaded.entries[before].source.source == draft.base
                {
                    draft.renamed_base = Some(made.entries[after].source.source.clone());
                }
            }
        }
        Ok(step)
    }

    fn apply_rename_buffers(&mut self, step: &Step, serial: u64, undo: bool) {
        let mut drafts = self.scripts.drafts.borrow_mut();
        for change in &step.drafts {
            if let Some(draft) = drafts.get_mut(&change.key) {
                if let Some(base) = &change.renamed_base {
                    draft.base = if undo {
                        change.base.clone()
                    } else {
                        base.clone()
                    };
                }
                draft.caret.at = rename_code(
                    &mut draft.code_editor, &mut draft.text, draft.caret.at, &change.buffer, serial, undo,
                );
                draft.caret.edit = None;
                draft.revision += 1;
            }
        }
        drop(drafts);
        if let Some(change) = &step.game_type {
            self.rules.cursor = rename_code(
                &mut self.rules.code_editor, &mut self.rules.text, self.rules.cursor, &change.buffer, serial, undo,
            );
            self.rules.edit = None;
            self.rules.menu = None;
        }
    }

    /// At the placement step, move its companion edits too. A changed
    /// script is refused before a placement or any other script is moved.
    pub(in crate::app) fn step_script_rename(
        &mut self,
        serial: u64,
        undo: bool,
    ) -> Option<Result<(), String>> {
        let history = &self.scripts.level_names.renames;
        if history.world != self.session.world_rev() {
            return None;
        }
        let step = Arc::clone(history.steps.get(&serial)?);
        Some(self.take_script_rename(&step, serial, undo))
    }

    /// Once the script history reaches a combined rename, World steps
    /// the change as a whole.
    pub(in crate::app) fn level_rename_holds_script_undo(&self) -> bool {
        let history = &self.scripts.level_names.renames;
        if history.world != self.session.world_rev() {
            return false;
        }
        let Ok(current) = self.scripts_loaded() else {
            return false;
        };
        self.session
            .steps(true, 0)
            .filter_map(|(serial, _)| history.steps.get(&serial))
            .find_map(|step| step.tables.as_ref())
            .is_some_and(|(_, after)| same_tables(&current.tables, after))
    }

    /// Whether step `serial` of the placements renamed in scripts too.
    pub(in crate::app) fn is_script_rename(&self, serial: u64) -> bool {
        let history = &self.scripts.level_names.renames;
        history.world == self.session.world_rev() && history.steps.contains_key(&serial)
    }

    /// Whether such a rename is what Undo of the level takes next.
    pub(in crate::app) fn level_rename_is_next(&self) -> bool {
        self.level_rename_holds_script_undo()
            && self.map_next_serial(true).is_some_and(|serial| self.scripts.level_names.renames.steps.contains_key(&serial))
    }

    /// Whether such a rename, taken back, is what Redo of the level puts
    /// again, and the scripts are as it found them.
    pub(in crate::app) fn level_rename_is_next_again(&self) -> bool {
        let history = &self.scripts.level_names.renames;
        if history.world != self.session.world_rev() {
            return false;
        }
        let step = self.map_next_serial(false).and_then(|serial| history.steps.get(&serial));
        let (Some((before, _)), Ok(current)) = (step.and_then(|s| s.tables.as_ref()), self.scripts_loaded()) else {
            return false;
        };
        same_tables(&current.tables, before)
    }

    fn take_script_rename(&mut self, step: &Step, serial: u64, undo: bool) -> Result<(), String> {
        if let Some(change) = &step.game_type
            && (self.rules.path != change.path
                || self.rules.title != change.title
                || self.rules.text != change.buffer.expected(undo))
        {
            return Err("The game type script changed after the rename. Restore its text before stepping the rename".into());
        }
        if let Some(why) = step.texts.as_ref().and_then(|texts| self.texts_refusal(texts, undo)) {
            return Err(why);
        }
        for change in &step.drafts {
            if self
                .scripts
                .drafts
                .borrow()
                .get(&change.key)
                .is_some_and(|draft| draft.text != change.buffer.expected(undo))
            {
                return Err(format!(
                    "The draft for {} changed after the rename. Restore its text before stepping the rename",
                    change.key.name
                ));
            }
        }
        let tables = if let Some((before, after)) = &step.tables {
            let loaded = self.scripts_loaded()?;
            let (expected, target) = if undo {
                (after, before)
            } else {
                (before, after)
            };
            if !same_tables(&loaded.tables, expected) {
                return Err("The level's compiled scripts changed after the rename. Restore the scripts before stepping the rename".into());
            }
            Some(loaded.rebuilt(target.clone())?)
        } else {
            None
        };
        let moved = if undo {
            self.session.undo()
        } else {
            self.session.redo()
        };
        if !moved {
            return Err(self.session.status().to_owned());
        }
        if let Some(tables) = tables
            && let Err(why) = self.level_rename_tables(tables)
        {
            let reversed = if undo {
                self.session.redo()
            } else {
                self.session.undo()
            };
            return Err(if reversed {
                why
            } else {
                format!("{why}. {}", self.session.status())
            });
        }
        self.apply_rename_buffers(step, serial, undo);
        if let Some(texts) = &step.texts {
            self.move_texts(texts, serial, undo);
        }
        Ok(())
    }
}

pub(in crate::app) fn rename_code(
    editor: &mut crate::ui::kit::code::Editor,
    text: &mut String,
    cursor: usize,
    change: &Buffer,
    serial: u64,
    undo: bool,
) -> usize {
    let result = change.result(undo);
    if editor.buffer.sync(text) {
        editor.buffer.jump(cursor);
    }
    if !editor.buffer.step_owned_edit(serial, undo) {
        if undo {
            // Text can also match after independent edits. Their history
            // describes the renamed text and cannot be stepped across it.
            editor.buffer.sync(result);
        } else if text != result {
            if !editor.buffer.edit_many(change.edits.clone()) {
                editor.apply(Edit::to(result.to_owned(), cursor.min(result.len())));
            }
            editor.buffer.own_last_edit(serial);
        }
    }
    result.clone_into(text);
    editor.buffer.primary().head
}

fn same_tables(a: &Scenario, b: &Scenario) -> bool {
    a.nodes() == b.nodes()
        && a.strings() == b.strings()
        && a.scripts() == b.scripts()
        && a.globals() == b.globals()
        && a.references() == b.references()
}
