//! A change to several of the level's scripts that is one step to undo
//! (docs/apps/studio/design/scripts.md, "Finding" and "Renaming"): Replace
//! all over the texts being written, and a script or a global given another
//! name with everything that names it.
//!
//! The step stands in the stack of compiles ([`super::script_edit::Doc`]).
//! A rename changes the level's tables there; what it does to the texts is
//! kept beside it under the step's stamp. Each text holds its part as an edit
//! of the step's own, so that Undo in a text never takes half of it back.

use std::ops::Range;
use std::sync::Arc;

use hs::Item;
use scenario_edit::encounters::ScriptUses;

use super::script_map_names::rename::{Buffer, rename_code};
use super::scripts::Loaded;
use super::scripts::nav::{Draft, Key, code};
use super::App;

/// The level's own steps number the edits they own from below.
const OWNED: u64 = 1 << 63;

/// The number the texts know the scripts' step `stamp` by.
pub(super) fn own_step(stamp: u64) -> u64 {
    stamp | OWNED
}

/// What a step did to one text.
#[derive(Debug)]
struct Moved {
    /// Whose text it is before and after: a rename changes that.
    keys: [Key; 2],
    /// What the level has of it, before and after.
    bases: [String; 2],
    buffer: Buffer,
}

/// What a step did to the texts, and what it is called.
#[derive(Debug)]
pub(super) struct Texts {
    pub title: String,
    moved: Vec<Moved>,
}

/// How far a change goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reach {
    pub places: usize,
    pub scripts: usize,
    /// What of the level names the script: its squads, orders and triggers.
    pub level: ScriptUses,
}

impl Reach {
    /// `5 uses in 3 scripts`.
    pub(crate) fn words(self) -> String {
        let of = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
        format!("{} in {}", of(self.places, "use"), of(self.scripts, "script"))
    }
}

/// The places of a text, each with what goes there.
pub(crate) type Edits = Vec<(Range<usize>, String)>;

fn word(item: Item) -> &'static str {
    if matches!(item, Item::Global(_)) { "global" } else { "script" }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Every place `what` stands in the scripts as they are written, with
    /// `new` for each: what Replace all puts in.
    pub(crate) fn scripts_edits(&self, what: &str, how: script_steps::Find, new: &str) -> Result<Vec<(Key, Edits)>, String> {
        let l = self.scripts_loaded()?;
        let drafts = self.scripts.drafts.borrow();
        let keys: Vec<_> = l.entries.iter().map(|e| Key::of(&l.map, e)).collect();
        let texts = l.entries.iter().zip(&keys).map(|(e, key)| drafts.get(key).map_or(e.source.source.as_str(), |d| d.text.as_str()));
        let mut out: Vec<(Key, Edits)> = Vec::new();
        for found in script_steps::find(texts, what, how) {
            let key = &keys[found.text];
            if out.last().is_none_or(|(last, _)| last != key) {
                out.push((key.clone(), Vec::new()));
            }
            out.last_mut().expect("just put there").1.push((found.range, new.to_owned()));
        }
        Ok(out)
    }

    /// Puts `edits` in the texts being written as one step to undo. A script
    /// nobody had open gets a text.
    pub(crate) fn scripts_replace(&mut self, edits: Vec<(Key, Edits)>, title: String) -> Result<Reach, String> {
        self.sync_scripts();
        let l = self.scripts_loaded()?;
        let (mut reach, mut moved) = (Reach::default(), Vec::new());
        {
            let drafts = self.scripts.drafts.borrow();
            for (key, edits) in edits.into_iter().filter(|(_, edits)| !edits.is_empty()) {
                let e = l.entries.iter().find(|e| Key::of(&l.map, e) == key).ok_or_else(|| format!("The level has no {}", key.name))?;
                let draft = drafts.get(&key);
                let text = draft.map_or(e.source.source.as_str(), |d| d.text.as_str());
                let base = draft.map_or(&e.source.source, |d| &d.base).clone();
                reach.places += edits.len();
                reach.scripts += 1;
                moved.push(Moved { keys: [key.clone(), key], bases: [base.clone(), base], buffer: Buffer::ranges(text, edits)? });
            }
        }
        if moved.is_empty() {
            return Ok(reach);
        }
        let tables = l.tables.clone();
        let doc = self.scripts.edit.as_mut().ok_or("The level's script tables are not open")?;
        let texts = Arc::new(Texts { title, moved });
        let stamp = doc.keep(tables, Some(Arc::clone(&texts)));
        self.move_texts(&texts, own_step(stamp), false);
        Ok(reach)
    }

    /// How many places take the new name with `item`, or why it can not
    /// have it.
    pub(crate) fn preview_definition_rename(&self, item: Item, name: &str) -> Result<Reach, String> {
        self.definition_renamed(item, name).map(|(.., reach)| reach)
    }

    /// Gives the script or global `item` another name in the level and in
    /// every text being written, as one step to undo. The squads, orders and
    /// triggers that name a script take its name in the same step, which is
    /// then the level's.
    pub(crate) fn rename_definition(&mut self, item: Item, name: &str) -> Result<Reach, String> {
        self.sync_scripts();
        let (next, texts, reach) = self.definition_renamed(item, name)?;
        let texts = Arc::new(texts);
        let l = self.scripts_loaded()?;
        if reach.level.total() > 0 {
            let old = l.entry(item).ok_or("The level has no such script")?.source.name.clone();
            let title = texts.title.clone();
            self.rename_script_in_level([&old, name], &title, next, texts)?;
            return Ok(reach);
        }
        let was = l.tables.clone();
        self.level_rename_tables(next)?;
        let doc = self.scripts.edit.as_mut().ok_or("The level's script tables are not open")?;
        let stamp = doc.keep(was, Some(Arc::clone(&texts)));
        self.move_texts(&texts, own_step(stamp), false);
        Ok(reach)
    }

    fn definition_renamed(&self, item: Item, name: &str) -> Result<(Loaded, Texts, Reach), String> {
        let l = self.scripts_loaded()?;
        let old = &l.entry(item).ok_or("The level has no such script")?.source.name;
        let global = matches!(item, Item::Global(_));
        let (tables, _) = l.tables.with_definition_named(item, name).map_err(|why| match why {
            hs::Error::Invalid(why) => why,
            other => other.to_string(),
        })?;
        let next = l.rebuilt(tables)?;
        let language = code::Language::new(self.script_context(l));
        let sources: Vec<_> = l.entries.iter().map(|e| &e.source).collect();
        let mut uses = l.tables.uses_in(item, &sources).map_err(|why| why.to_string())?;
        let mut moved = Vec::new();
        for (key, draft) in self.scripts.drafts.borrow().iter().filter(|(key, _)| key.map == l.map) {
            let Some(at) = l.entries.iter().position(|e| Key::of(&l.map, e) == *key) else { continue };
            let e = &l.entries[at];
            let Some(now) = next.entry(e.source.item) else { continue };
            let base = &now.source.source;
            let edits = if draft.changed() {
                let edits = language.source(&language.declarations(l, key), &draft.text).definition_named(global, old, name);
                uses[at] = edits.len().saturating_sub(usize::from(e.source.item == item));
                edits
            } else if draft.text != *base {
                // The compiler lays the line out for the name it has.
                vec![(0..draft.text.len(), base.clone())]
            } else {
                Vec::new()
            };
            if edits.is_empty() && draft.base == *base && e.source.item != item {
                continue;
            }
            moved.push(Moved {
                keys: [key.clone(), Key::of(&l.map, now)],
                bases: [draft.base.clone(), base.clone()],
                buffer: Buffer::ranges(&draft.text, edits)?,
            });
        }
        // Nothing of the level names a global.
        let level = self.session.encounters().filter(|_| !global).map_or_else(ScriptUses::default, |e| e.now.script_uses(old));
        let reach = Reach { places: uses.iter().sum(), scripts: uses.iter().filter(|n| **n > 0).count(), level };
        Ok((next, Texts { title: format!("name {} {old} {name}", word(item)), moved }, reach))
    }

    /// Why the texts of a step can not be moved now.
    pub(super) fn texts_refusal(&self, texts: &Texts, undo: bool) -> Option<String> {
        let drafts = self.scripts.drafts.borrow();
        texts.moved.iter().find_map(|m| {
            let key = &m.keys[usize::from(undo)];
            let changed = drafts.get(key).is_some_and(|d| d.text != m.buffer.expected(undo));
            changed.then(|| format!("The text of {} changed after that. Undo in its own text first", key.name))
        })
    }

    /// Moves the texts of the step they know as `owner`: back with `undo`, else to what the
    /// step made of them.
    pub(super) fn move_texts(&mut self, texts: &Texts, owner: u64, undo: bool) {
        let (from, to) = (usize::from(undo), usize::from(!undo));
        let mut drafts = self.scripts.drafts.borrow_mut();
        let taken: Vec<Option<Draft>> = texts.moved.iter().map(|m| drafts.remove(&m.keys[from])).collect();
        for (m, draft) in texts.moved.iter().zip(taken) {
            let result = m.buffer.expected(!undo);
            let mut draft = match draft {
                Some(draft) => draft,
                // Nobody has it open, and it is as the level has it.
                None if result == m.bases[to] => continue,
                None => {
                    let mut draft = Draft::new(&m.bases[from]);
                    m.buffer.expected(undo).clone_into(&mut draft.text);
                    draft
                }
            };
            draft.base.clone_from(&m.bases[to]);
            draft.caret.at = rename_code(&mut draft.code_editor, &mut draft.text, draft.caret.at, &m.buffer, owner, undo);
            draft.caret.edit = None;
            draft.revision += 1;
            drafts.insert(m.keys[to].clone(), draft);
        }
    }
}

#[cfg(test)]
#[path = "script_many_tests.rs"]
mod tests;
