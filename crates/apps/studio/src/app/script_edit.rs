//! Scripts, write (docs/apps/studio/rich-editors.md, "Scripts", slice H3): the
//! Scripts tool's source compiled into the open map's tables.
//!
//! [`App::script_compile`] hands source to `hs::compile` with the tool's
//! catalog and builtin names, and the tables it returns to
//! `hs::table_writes::writes`, which says how a save writes each one that
//! differs from the map's: in place, one patch per changed run, or (a
//! table that outgrew the map's) a copy appended on save. The session
//! holds those writes with the scenario's own
//! ([`scenario_edit::Session::set_script_changes`]), so they save with the
//! map, count as unsaved and need **Allow growing full blocks** when a
//! table grows. The tool's tables become the compiler's, so the source,
//! the free node count and the links show the edit.
//!
//! A level that is saved into a package keeps its scripts as source in its
//! document, which the package's build compiles over the map's own
//! (`workspace::level_scripts`). The tables a compile gives there are the
//! ones that source makes, so the map open here is the one that is built.
//!
//! Nothing is applied unless every definition compiles, the new tables
//! pass `Scenario::validate`, `Scenario::validate_graph` and the codec's
//! symmetry (`Scenario::verify_written`), and the session takes the
//! writes. The undo stack is the [`Doc`]'s: the tables before each
//! compile.

use ::content::level_doc::ScriptsDoc;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use hs::casts::types::{OBJECT_NAME, SCENERY_NAME};
use hs::table_writes;
use hs::{Expression, Item, Literal, Message, Options, Scenario};
use scenario_edit::NameKind;

use super::level_file::grown;
use super::script_many::{Texts, own_step};
use super::scripts::Loaded;

/// The map's tables as opened and the header they were read from, with
/// the tables before each compile.
#[derive(Clone, Debug)]
pub struct Doc {
    /// The tables as the map holds them: what the writes are diffed from.
    pub source: Scenario,
    /// The scenario payload's guest address.
    pub base: u32,
    /// The first `0x240` bytes of the payload.
    pub header: Vec<u8>,
    /// The tables before each compile (on Redo, after each undone one),
    /// with the compile's stamp.
    undo: Vec<(u64, Scenario)>,
    redo: Vec<(u64, Scenario)>,
    /// What a step did to the texts being written, by its stamp.
    texts: BTreeMap<u64, Arc<Texts>>,
    /// The last compile's stamp.
    stamp: u64,
}

impl Doc {
    pub fn new(source: Scenario, base: u32, header: Vec<u8>) -> Self {
        Self {
            source,
            base,
            header,
            undo: Vec::new(),
            redo: Vec::new(),
            texts: BTreeMap::new(),
            stamp: 0,
        }
    }

    /// Compiles that can be undone, and undone ones that can be redone.
    pub fn depth(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }

    /// Keeps the tables as they were before a step, and what the step does
    /// to the texts. Gives the step's stamp.
    pub(super) fn keep(&mut self, was: Scenario, texts: Option<Arc<Texts>>) -> u64 {
        self.stamp += 1;
        self.undo.push((self.stamp, was));
        self.redo.clear();
        if let Some(texts) = texts {
            self.texts.insert(self.stamp, texts);
        }
        let stands: BTreeSet<u64> = self.undo.iter().map(|(stamp, _)| *stamp).collect();
        self.texts.retain(|stamp, _| stands.contains(stamp));
        self.stamp
    }

    /// What the steps are called, the next to be taken first.
    pub fn titles(&self, redo: bool) -> impl Iterator<Item = &str> {
        let stack = if redo { &self.redo } else { &self.undo };
        stack.iter().rev().map(|(stamp, _)| self.texts.get(stamp).map_or("compile the scripts", |t| t.title.as_str()))
    }

    pub(super) fn clear_redo(&mut self) {
        self.redo.clear();
    }

    /// The stamp of the compile Undo would take back (`redo`: Redo would
    /// put again). A compile keeps its stamp as it moves between the
    /// stacks, so an editor that compiled can tell whether the step on top
    /// is still its own (the Cinematics panel's shot edits).
    pub fn top(&self, redo: bool) -> Option<u64> {
        let stack = if redo { &self.redo } else { &self.undo };
        stack.last().map(|(stamp, _)| *stamp)
    }
}

/// What a compile did, or would do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// Each definition of the source: its name and which table.
    pub definitions: Vec<(String, Item)>,
    /// Nodes the compiled definitions use.
    pub nodes: usize,
    /// Slots freed from the replaced definitions.
    pub freed: usize,
    /// Free slots the new nodes took.
    pub reused: usize,
    /// Slots added to the node table.
    pub grown: usize,
    /// Bytes added to the string data.
    pub new_strings: usize,
    /// Whether a table outgrows the map's, which needs **Allow growing
    /// full blocks**: more nodes than free slots, a new string or a new
    /// script or global.
    pub grows: bool,
    /// Node slots no definition uses, after the compile.
    pub free_nodes: usize,
    /// Whether the session holds the writes.
    pub applied: bool,
}

/// Why nothing was compiled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The source has problems, each with its place.
    Problems(Vec<Message>),
    /// The request is wrong: the named definition is not in the source.
    Params(String),
    /// The request is fine and the editor will not: no map, no
    /// executable, growth off, tables that do not check.
    Refused(String),
}

impl Refusal {
    fn refused(why: impl std::fmt::Display) -> Self {
        Refusal::Refused(why.to_string())
    }

    /// One line for the log.
    pub fn line(&self) -> String {
        match self {
            Refusal::Problems(m) => format!(
                "{} problem{}: {}",
                m.len(),
                if m.len() == 1 { "" } else { "s" },
                m.first().map(ToString::to_string).unwrap_or_default()
            ),
            Refusal::Params(w) | Refusal::Refused(w) => w.clone(),
        }
    }

    /// The same as someone says it: the first problem and its line, then how
    /// many more there are.
    pub fn spoken(&self) -> String {
        let Refusal::Problems(all) = self else { return self.line() };
        let Some(first) = all.first() else { return self.line() };
        let more = match all.len() - 1 {
            0 => String::new(),
            n => format!(", and {n} more after it"),
        };
        format!("on line {}, {}{more}", first.line, first.text)
    }
}

/// How the last compile of the tool ended, for the tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done(Report),
    Failed(Refusal),
}

/// A name one of the scripts' literals holds.
struct Used {
    kind: NameKind,
    index: usize,
    /// The literal's data word, type and token.
    bits: u32,
    type_name: String,
    spelling: String,
}

impl Loaded {
    /// This read with `tables` in place of the map's: decompiled again,
    /// the builtin names learned from them, the links read again.
    pub fn rebuilt(&self, tables: Scenario) -> Result<Loaded, String> {
        let mut next = self.clone();
        next.catalog
            .observe(&tables)
            .map_err(|e| format!("the compiled scripts do not check against {}: {e}", self.executable))?;
        let each = tables
            .decompile_each(&next.catalog)
            .map_err(|e| format!("the compiled scripts do not decompile: {e}"))?;
        next.entries = each
            .into_iter()
            .map(|source| super::scripts::entry(&tables, &next.catalog, source))
            .collect::<Result<_, String>>()?;
        next.name_again();
        next.tables = tables;
        Ok(next)
    }

    /// The object names, trigger volumes, squads and device groups the
    /// scripts' literals hold, by index (a starting location holds its squad's).
    fn names_used(&self) -> Vec<Used> {
        self.entries.iter().flat_map(|e| &e.source.tokens).filter_map(|t| {
            let (kind, index, bits, type_name, spelling) = self.name_literal(t.datum)?;
            Some(Used { kind, index, bits, type_name: type_name.to_owned(), spelling: spelling.to_owned() })
        }).collect()
    }

    pub(super) fn name_literal(&self, datum: hs::Datum) -> Option<(NameKind, usize, u32, &str, &str)> {
        let Expression::Atom { source_type, literal: Literal::Symbol { bits, spelling, .. }, .. } =
            self.tables.expression(datum).ok()? else { return None };
        if bits == u32::MAX {
            return None;
        }
        let type_name = self.catalog.type_name(source_type).ok()?;
        let low = (bits & 0xffff) as usize;
        let (kind, index) = match type_name {
            "trigger_volume" => (NameKind::Volume, low),
            "device_group" => (NameKind::DeviceGroup, low),
            "ai" => match bits >> 30 {
                0 => (NameKind::Squad, low),
                3 => (NameKind::Squad, ((bits >> 16) & 0x3fff) as usize),
                _ => return None,
            },
            _ if (OBJECT_NAME..=SCENERY_NAME).contains(&source_type) => (NameKind::Object, low),
            _ => return None,
        };
        Some((kind, index, bits, type_name, spelling))
    }

    /// Compiled definitions that name the squad, and any trigger volumes
    /// each of those same definitions references.
    pub(crate) fn squad_uses(&self, squad: usize) -> Vec<(Item, &str, Vec<usize>)> {
        self.entries.iter().filter_map(|entry| {
            let named = || entry.source.tokens.iter().filter_map(|t| self.name_literal(t.datum));
            if !named().any(|(kind, index, ..)| kind == NameKind::Squad && index == squad) {
                return None;
            }
            let volumes: std::collections::BTreeSet<_> = named()
                .filter_map(|(kind, index, ..)| (kind == NameKind::Volume).then_some(index)).collect();
            Some((entry.source.item, entry.source.name.as_str(), volumes.into_iter().collect()))
        }).collect()
    }

    /// The recordings the scripts name: the place each literal holds, the
    /// name it says and the definition it is in.
    fn recordings_used(&self) -> Vec<(usize, &str, &str)> {
        let mut used = Vec::new();
        for e in &self.entries {
            for t in &e.source.tokens {
                if let Ok(Expression::Atom {
                    source_type,
                    literal: Literal::Symbol { bits, spelling, .. },
                    ..
                }) = self.tables.expression(t.datum)
                    && bits != u32::MAX
                    && self.catalog.type_name(source_type).is_ok_and(|t| t == "cutscene_recording")
                {
                    used.push(((bits & 0xffff) as usize, spelling, e.source.name.as_str()));
                }
            }
        }
        used
    }

    /// Why the level's recordings cannot go from `was` to `now`, names by
    /// place: a script names one that is no longer where the script looks
    /// for it.
    pub(super) fn recordings_refusal(&self, was: &[String], now: &[String]) -> Option<String> {
        let has = |names: &[String], at: usize, name: &str| names.get(at).is_some_and(|n| n.eq_ignore_ascii_case(name));
        let mut used = self.recordings_used().into_iter();
        let (_, name, script) = used.find(|(at, name, _)| has(was, *at, name) && !has(now, *at, name))?;
        Some(format!(
            "{script} plays recording {name}, which would not be where the script looks for it: change the script first"
        ))
    }

    /// Why these tables cannot take the place of `now`'s in `level`: they
    /// name a thing `now`'s do not, and it is gone or its name is another's.
    fn step_refusal(&self, now: &Loaded, level: &scenario_edit::Scenario) -> Option<String> {
        let held = now.names_used();
        let recordings = level.names_for_scripts().recordings;
        let played = now.recordings_used();
        let gone = |(at, name, _): &(usize, &str, &str)| {
            !played.iter().any(|(p, n, _)| (p, n) == (at, name))
                && recordings.get(*at).is_none_or(|n| !n.eq_ignore_ascii_case(name))
        };
        let recording = self.recordings_used().into_iter().find(gone);
        self.names_used()
            .into_iter()
            .filter(|u| !held.iter().any(|h| (h.kind, h.index) == (u.kind, u.index)))
            .find(|u| {
                let count = match u.kind {
                    NameKind::Object => level.names.len(),
                    NameKind::Volume => level.volumes.triggers.len(),
                    NameKind::Squad => level.encounters().now.squads.len(),
                    NameKind::SquadGroup => level.encounters().now.groups.len(),
                    NameKind::DeviceGroup => level.block(scenario_edit::BlockKind::DeviceGroups).len(),
                };
                u.index >= count
                    || level
                        .script_value(&u.type_name, &u.spelling)
                        .is_some_and(|bits| bits != u.bits)
            })
            .map(|u| u.spelling)
            .or_else(|| recording.map(|(_, name, _)| name.to_owned()))
            .map(|name| {
                format!(
                    "refused: the script names {name}, which the level no longer has where the script looks for it. \
                     Compile the script again, or undo the level's change first"
                )
            })
    }
}

/// What a level document says of the scripts, or why it can't.
type Said = Result<Option<ScriptsDoc>, String>;

/// `next`, compiled over the map's own `source`, as the level's document
/// makes it, and that document. `next` as it is when none makes it.
fn as_saved(source: &Scenario, next: Loaded, level: Option<&scenario_edit::Scenario>) -> (Loaded, Said) {
    let find = |ty: &str, name: &str| level?.script_value(ty, name);
    let made = ::workspace::level_scripts::said(source, &next.tables, &next.catalog, &find)
        .and_then(|(doc, tables)| Ok((next.rebuilt(tables)?, doc)));
    match made {
        Ok((made, doc)) => (made, Ok(doc)),
        Err(why) => (next, Err(why)),
    }
}

impl super::App {
    /// [`as_saved`] for a level that goes to a package.
    fn scripts_as_saved(&self, source: &Scenario, next: Loaded) -> (Loaded, Option<Said>) {
        if !self.level_goes_to_package() {
            return (next, None);
        }
        let (next, said) = as_saved(source, next, self.session.scenario());
        (next, Some(said))
    }

    /// Give the level's document the scripts just written, or say that it
    /// can't have them.
    fn scripts_said(&mut self, said: Option<Said>) {
        match said {
            None => {}
            Some(Ok(doc)) => self.session.keep_scripts(Ok(doc)),
            Some(Err(why)) => {
                self.session.keep_scripts(Err(()));
                self.notice(format!(
                    "Save does not keep the scripts as they are now ({why}). Export map... writes them with the whole map"
                ));
            }
        }
    }

    /// The scripts the open level has from its package, in place of the
    /// map's own just read.
    pub(super) fn show_level_scripts(&mut self) {
        let (Some(Ok(l)), Some(doc), Some(level)) = (&self.scripts.state, &self.scripts.edit, self.session.scenario()) else {
            return;
        };
        let Some(said) = level.scripts_doc() else { return };
        let find = |ty: &str, name: &str| level.script_value(ty, name);
        let made = ::workspace::level_scripts::compile(&doc.source, said, &find).and_then(|tables| l.rebuilt(tables));
        match made {
            Ok(next) => self.scripts.state = Some(Ok(next)),
            Err(why) => self.error(format!("the level's scripts are not shown, but the map's own ({why})")),
        }
    }

    /// Compile `source` into the map's script tables. Without `apply`
    /// nothing changes: the report says what would. With it, the compile
    /// is one undo step and the tables, the tool and the unsaved count
    /// follow. `only` names a definition the source must hold.
    pub fn script_compile(
        &mut self,
        source: &str,
        only: Option<&str>,
        apply: bool,
    ) -> Result<Report, Refusal> {
        self.sync_scripts();
        self.sync_tags();
        let names = (!self.level_goes_to_package()).then(|| self.level_name_index());
        let (compiled, writes, next, said) = {
            let l = self.scripts_loaded().map_err(Refusal::Refused)?;
            let doc = self
                .scripts
                .edit
                .as_ref()
                .ok_or_else(|| Refusal::refused("open a scenario to compile into it"))?;
            let level = self.session.scenario();
            let resolve = |_: u16, ty: &str, token: &[u8]| {
                let name = std::str::from_utf8(token).ok()?;
                names.as_ref().and_then(|names| hs::ide::literal_value(names, ty, name))
                    .or_else(|| level?.script_value(ty, name))
            };
            let tag_group = |id| self.tags.tag(id).map(|tag| tag.group);
            let options = Options {
                naming: Some(&l.naming),
                resolve: Some(&resolve),
                tag_group: names.as_ref().map(|_| &tag_group as &dyn Fn(map::TagId) -> Option<map::FourCC>),
                ..Options::default()
            };
            let compiled =
                hs::compile(&l.tables, &l.catalog, source, &options).map_err(Refusal::Problems)?;
            if let Some(name) = only
                && !compiled
                    .items
                    .iter()
                    .any(|&i| item_name(&compiled.scenario, i).as_deref() == Some(name))
            {
                return Err(Refusal::Params(format!(
                    "name: the source defines no script or global named {name:?}"
                )));
            }
            let (next, said) = if apply {
                let next = l.rebuilt(compiled.scenario.clone()).map_err(Refusal::Refused)?;
                let (next, said) = self.scripts_as_saved(&doc.source, next);
                (Some(next), said)
            } else {
                (None, None)
            };
            let tables = next.as_ref().map_or(&compiled.scenario, |n| &n.tables);
            let writes = table_writes::writes(&doc.header, doc.base, &doc.source, tables)
                .map_err(Refusal::refused)?;
            (compiled, writes, next, said)
        };
        let report = Report {
            definitions: compiled
                .items
                .iter()
                .filter_map(|&i| item_name(&compiled.scenario, i).map(|n| (n, i)))
                .collect(),
            nodes: compiled.nodes,
            freed: compiled.freed,
            reused: compiled.reused,
            grown: compiled.grown,
            new_strings: compiled.new_strings,
            grows: !writes.grown.is_empty(),
            free_nodes: compiled.scenario.nodes().iter().filter(|n| !n.live()).count(),
            applied: apply,
        };
        let Some(next) = next else {
            return Ok(report);
        };
        let copies = grown(&writes);
        self.session
            .set_script_changes(writes.patches, copies)
            .map_err(Refusal::refused)?;
        let doc = self.scripts.edit.as_mut().expect("read above");
        let Some(Ok(l)) = &mut self.scripts.state else {
            unreachable!("read above");
        };
        doc.keep(std::mem::replace(l, next).tables, None);
        self.scripts_hold_names();
        self.scripts_compiled();
        self.scripts_said(said);
        Ok(report)
    }

    /// Undo (or, with `redo`, redo) the last compile; `false` when there
    /// is none. Refused when it would bring back a script that names a
    /// thing the level has lost since.
    pub fn script_step(&mut self, redo: bool) -> Result<bool, Refusal> {
        self.sync_scripts();
        if !redo && self.level_rename_holds_script_undo() {
            // A squad or a volume renamed here is the level's step.
            if !self.level_rename_is_next() {
                return Err(Refusal::refused("The level was changed after that rename. Undo those changes on its page first"));
            }
            return Ok(self.map_step(true));
        }
        if redo && self.level_rename_is_next_again() {
            return Ok(self.map_step(false));
        }
        let texts = self.scripts.edit.as_ref().and_then(|doc| doc.texts.get(&doc.top(redo)?).cloned());
        if let Some(why) = texts.as_ref().and_then(|t| self.texts_refusal(t, !redo)) {
            return Err(Refusal::Refused(why));
        }
        let doc = self
            .scripts
            .edit
            .as_mut()
            .ok_or_else(|| Refusal::refused("open a scenario to compile into it"))?;
        let Some((stamp, target)) = (if redo { doc.redo.pop() } else { doc.undo.pop() }) else {
            return Ok(false);
        };
        let put_back = |doc: &mut Doc, target: Scenario| {
            let stack = if redo { &mut doc.redo } else { &mut doc.undo };
            stack.push((stamp, target));
        };
        let l = match &self.scripts.state {
            Some(Ok(l)) => l,
            _ => {
                put_back(doc, target);
                return Err(Refusal::refused("the scripts are not read"));
            }
        };
        let to_package = self.edits.uses_target();
        let tried = l
            .rebuilt(target.clone())
            .map_err(Refusal::Refused)
            .and_then(|next| match self.session.scenario().and_then(|level| next.step_refusal(l, level)) {
                Some(why) => Err(Refusal::Refused(why)),
                None => Ok(next),
            })
            .and_then(|next| {
                let (next, said) = if to_package {
                    let (next, said) = as_saved(&doc.source, next, self.session.scenario());
                    (next, Some(said))
                } else {
                    (next, None)
                };
                let writes = table_writes::writes(&doc.header, doc.base, &doc.source, &next.tables);
                Ok((writes.map_err(Refusal::refused)?, next, said))
            });
        let (writes, next, said) = match tried {
            Ok(x) => x,
            Err(e) => {
                put_back(doc, target);
                return Err(e);
            }
        };
        let copies = grown(&writes);
        if let Err(e) = self.session.set_script_changes(writes.patches, copies) {
            put_back(doc, target);
            return Err(Refusal::refused(e));
        }
        let Some(Ok(l)) = &mut self.scripts.state else {
            unreachable!("read above");
        };
        let now = std::mem::replace(l, next).tables;
        let stack = if redo { &mut doc.undo } else { &mut doc.redo };
        stack.push((stamp, now));
        self.scripts_hold_names();
        self.scripts_compiled();
        self.scripts_said(said);
        if let Some(texts) = texts {
            self.move_texts(&texts, own_step(stamp), !redo);
            self.scripts.compiles += 1;
        }
        Ok(true)
    }

    /// Install the script half of a level rename. The placement history
    /// owns this change and its undo. It must also round-trip through the
    /// package compiler when the level belongs to a package.
    pub(super) fn level_rename_tables(&mut self, next: Loaded) -> Result<(), String> {
        let doc = self.scripts.edit.as_ref().ok_or("The level's script tables are not open")?;
        let (next, said) = self.scripts_as_saved(&doc.source, next);
        if let Some(Err(why)) = &said {
            return Err(format!("The package cannot keep the renamed script references ({why})"));
        }
        let writes = table_writes::writes(&doc.header, doc.base, &doc.source, &next.tables)
            .map_err(|why| why.to_string())?;
        let copies = grown(&writes);
        self.session.set_script_changes(writes.patches, copies).map_err(|why| why.to_string())?;
        self.scripts.state = Some(Ok(next));
        self.scripts.compiles += 1;
        self.scripts_hold_names();
        self.scripts_said(said);
        #[cfg(feature = "native")]
        if let Some(wc) = &mut self.scripts.external {
            wc.for_rev = None;
        }
        self.scripts_compiled();
        Ok(())
    }

    /// What else is read of the tables is read again.
    fn scripts_compiled(&mut self) {
        self.cinematics.for_rev = None;
        #[cfg(feature = "native")]
        self.working_copy_follows();
    }

    /// Tell the session what the compiled scripts name, so that nothing is
    /// removed or moved from under them.
    pub(super) fn scripts_hold_names(&mut self) {
        let uses = match &self.scripts.state {
            Some(Ok(l)) => l.names_used().iter().map(|u| (u.kind, u.index)).collect(),
            _ => Vec::new(),
        };
        self.session.set_script_uses(&uses);
    }

    #[cfg(feature = "native")]
    /// The working copy's differences from the map, again: the map's
    /// scripts are now the compiler's.
    fn working_copy_follows(&mut self) {
        if let (Some(Ok(l)), Some(wc)) = (&self.scripts.state, &mut self.scripts.external) {
            wc.check(l);
        }
    }

    #[cfg(feature = "native")]
    /// The working copy's definitions that differ from the map's
    /// ([`super::external::edits`]), as source for [`Self::script_compile`].
    pub fn working_edits(&self) -> Result<String, String> {
        let wc = self
            .scripts
            .external
            .as_ref()
            .ok_or("no working copy is open (script.external writes it)")?;
        let text = super::external::edits(&wc.text, &wc.context, &wc.changes);
        if text.is_empty() {
            return Err("the working copy holds no edits".to_owned());
        }
        Ok(text)
    }

    /// The tool's command: compile `source` (and, `apply`, write it).
    pub(crate) fn run_script_compile(&mut self, source: &str, apply: bool) {
        self.scripts.compiles += 1;
        let result = self.script_compile(source, None, apply);
        match &result {
            Ok(r) => {
                let names: Vec<_> = r.definitions.iter().map(|(n, _)| n.as_str()).collect();
                self.info(format!(
                    "compiled {}: {} nodes, {} new string bytes{}",
                    names.join(", "),
                    r.nodes,
                    r.new_strings,
                    if r.grows { ", a table grows" } else { "" }
                ));
            }
            Err(e) => {
                self.error(format!("script not compiled: {}", e.line()));
                #[cfg(feature = "native")]
                self.spark_fault(spark_guide::lines::FAULT_SCRIPT, &e.spoken());
            }
        }
        self.scripts.compile = Some(match result {
            Ok(r) => Outcome::Done(r),
            Err(e) => Outcome::Failed(e),
        });
    }
}

fn item_name(s: &Scenario, item: Item) -> Option<String> {
    match item {
        Item::Script(i) => s.scripts().get(i)?.name().ok().map(str::to_owned),
        Item::Global(i) => s.globals().get(i)?.name().ok().map(str::to_owned),
    }
}

#[cfg(test)]
#[path = "script_edit_tests.rs"]
pub(crate) mod tests;
