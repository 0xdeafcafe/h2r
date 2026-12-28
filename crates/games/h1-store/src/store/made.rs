//! What each level was made from (docs/games/h1/asset-store.md, "What makes
//! a level unchanged").
//!
//! An import hashes everything a level's conversion reads into a [`Recipe`],
//! part by part, and records it once the level is in the store with no
//! error ([`Store::level_made`]). The next import works the recipe out again
//! and leaves the level alone only when every part is the same and the store
//! still holds the level whole ([`Store::level_held`]).
//!
//! ```text
//! <store>/halo1/recipes   one line per level: stem  (=part  sha256)...  (+file)...
//! ```
//!
//! A line that does not read is left out, so its level is converted. An
//! older one has one part for every converter ([`SHARED`]); it is read as
//! that version of each.

use std::collections::BTreeMap;

use hostfs::PathExt as _;
use tags::repo::sha256;

use super::Store;
use crate::versions::Converter;
use crate::{Fingerprint, Result};

pub(super) const FILE: &str = "recipes";

/// The part an older recipe has for every converter: the whole version text.
const SHARED: &str = "the converters";

/// Everything a level is made from: a hash for each part, by the part's
/// name in plain words ("its map").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recipe(BTreeMap<String, String>);

impl Recipe {
    /// A recipe of no parts, which never counts as unchanged.
    pub fn new() -> Self {
        Self::default()
    }

    /// The recipe with `part` made from `bytes`.
    pub fn with(mut self, part: &str, bytes: &[u8]) -> Self {
        self.0.insert(part.replace(['\t', '\n'], " "), tags::repo::hex(&sha256(bytes)));
        self
    }

    /// The recipe with a part for each converter, its version in `text`.
    pub fn with_converters(self, text: &str) -> Self {
        Converter::ALL.into_iter().fold(self, |r, c| r.with(c.part(), c.of(text).as_bytes()))
    }

    /// What names the parts of it but those in `without`, for a step of the
    /// level's import that does not read them. `None` for no parts.
    pub fn step(&self, name: &str, without: &[&str]) -> Option<Fingerprint> {
        let mut text = format!("{name}\n");
        let mut parts = self.0.iter().filter(|(p, _)| !without.contains(&p.as_str())).peekable();
        parts.peek()?;
        for (part, hash) in parts {
            text.push_str(&format!("{part}\t{hash}\n"));
        }
        Some(Fingerprint(sha256(text.as_bytes())))
    }

    /// An older recipe's one part for every converter as a part for each,
    /// when `text`, the store's version, is what it was made of.
    fn split(&mut self, text: &str) {
        if self.0.get(SHARED) == Some(&tags::repo::hex(&sha256(text.as_bytes()))) {
            self.0.remove(SHARED);
            *self = std::mem::take(self).with_converters(text);
        }
    }

    /// The parts that differ from `before`, one that only either has among
    /// them.
    pub fn changed(&self, before: &Recipe) -> Vec<String> {
        let mut names: Vec<&String> = self.0.keys().chain(before.0.keys()).collect();
        names.sort();
        names.dedup();
        names.into_iter().filter(|n| self.0.get(*n) != before.0.get(*n)).cloned().collect()
    }
}

/// A recorded level: its recipe, and the files its conversion wrote in the
/// level's own folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Made {
    recipe: Recipe,
    files: Vec<String>,
}

/// Whether the store holds a level as its recipe makes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Held {
    /// Whole, without errors, and made from the same things.
    Unchanged,
    /// Made from other things: the parts that changed.
    Changed(Vec<String>),
    /// Not recorded as converted: never imported, deleted, or stopped part
    /// way.
    New,
    /// Its last conversion had errors.
    Errors,
    /// A file of it is gone: which.
    Missing(String),
}

impl Held {
    /// Why the level is converted, in plain words; none for one that is not.
    pub fn why(&self) -> Option<String> {
        match self {
            Held::Unchanged => None,
            Held::Changed(parts) => Some(format!("changed since it was last converted: {}", parts.join(", "))),
            Held::New => Some("not recorded as converted before".into()),
            Held::Errors => Some("it had errors the last time".into()),
            Held::Missing(what) => Some(format!("a file of it is gone: {what}")),
        }
    }
}

/// `version` is the converters' the store was last imported under.
pub(super) fn parse(text: &str, version: Option<&str>) -> BTreeMap<String, Made> {
    let mut all: BTreeMap<String, Made> = text.lines().filter_map(line).collect();
    if let Some(version) = version {
        all.values_mut().for_each(|made| made.recipe.split(version));
    }
    all
}

fn line(l: &str) -> Option<(String, Made)> {
    let mut fields = l.split('\t');
    let stem = fields.next().filter(|s| !s.is_empty())?;
    let mut made = Made::default();
    while let Some(f) = fields.next() {
        if let Some(part) = f.strip_prefix('=') {
            let hash = fields.next().filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
            made.recipe.0.insert(part.to_owned(), hash.to_owned());
        } else {
            made.files.push(f.strip_prefix('+')?.to_owned());
        }
    }
    (!made.recipe.0.is_empty()).then(|| (stem.to_owned(), made))
}

pub(super) fn text(all: &BTreeMap<String, Made>) -> String {
    let mut out = String::new();
    for (stem, made) in all {
        out.push_str(stem);
        for (part, hash) in &made.recipe.0 {
            out.push_str(&format!("\t={part}\t{hash}"));
        }
        for f in &made.files {
            out.push_str(&format!("\t+{f}"));
        }
        out.push('\n');
    }
    out
}

impl Store {
    /// Records what level `stem` was made from. A level that is not listed,
    /// or has an error, is recorded as nothing, so the next import converts
    /// it. Written at the next [`Store::commit`].
    pub fn level_made(&mut self, stem: &str, recipe: Recipe) {
        if recipe.0.is_empty() || !self.levels.contains_key(stem) || self.has_errors(stem) {
            return self.level_unmade(stem);
        }
        let dir = level_store::level_dir(&self.dir(), stem);
        let files = [level_store::CLOUDS_FILE, level_store::WORLD_FILE]
            .into_iter()
            .filter(|f| dir.join(f).fs_is_file())
            .map(str::to_owned)
            .collect();
        self.made.insert(stem.to_owned(), Made { recipe, files });
        self.made_moved = true;
    }

    /// Forgets what level `stem` was made from, as its conversion starts: a
    /// run stopped part way leaves it to be converted again.
    pub fn level_unmade(&mut self, stem: &str) {
        self.made_moved |= self.made.remove(stem).is_some();
    }

    /// Records that the work of an import named `step`, which belongs to no
    /// level, is finished ([`Store::level_unmade`] takes it back). `step`
    /// is no level's stem.
    pub fn step_finished(&mut self, step: &str) {
        let recipe = Recipe::new().with("finished", b"");
        self.made.insert(step.to_owned(), Made { recipe, files: Vec::new() });
        self.made_moved = true;
    }

    /// Whether `step` was finished ([`Store::step_finished`]).
    pub fn step_done(&self, step: &str) -> bool {
        self.made.contains_key(step)
    }

    /// Whether level `stem` is in the store whole, without errors, and made
    /// from `recipe`. Whole is every file it can be seen to need by name:
    /// its scenario, each copy its entry names, each main file it gave the
    /// store and the files its conversion wrote in its own folder.
    pub fn level_held(&self, stem: &str, recipe: &Recipe) -> Held {
        if self.has_errors(stem) {
            return Held::Errors;
        }
        let (Some(made), Some(entry)) = (self.made.get(stem), self.levels.get(stem)) else {
            return Held::New;
        };
        let changed = recipe.changed(&made.recipe);
        if !changed.is_empty() || recipe.0.is_empty() {
            return Held::Changed(changed);
        }
        let own = level_store::level_dir(&self.dir(), stem);
        if let Some(f) = made.files.iter().find(|f| !own.join(f).fs_is_file()) {
            return Held::Missing(f.clone());
        }
        let scenario = (&entry.scenario, entry.variants.get(&entry.scenario).map(String::as_str));
        let copies = entry.variants.iter().map(|(k, v)| (k, Some(v.as_str())));
        let mains = self
            .index
            .iter()
            .filter(|(_, lines)| lines.iter().any(|e| e.variant.is_none() && e.map == stem))
            .map(|(k, _)| (k, None));
        match std::iter::once(scenario)
            .chain(copies)
            .chain(mains)
            .find(|(k, v)| !self.repo.path_of(k, *v).fs_is_file())
        {
            Some((k, _)) => Held::Missing(k.to_string()),
            None => Held::Unchanged,
        }
    }

    fn has_errors(&self, stem: &str) -> bool {
        self.error_lines().iter().any(|(level, ..)| *level == stem)
    }

    /// Everything the Halo 1 disc's tags in the store say, hashed: each
    /// key's disc lines, and the copy a Halo PC level of `kind` reads of it
    /// ([`Store::disc_copies`]).
    pub fn disc_state(&self, kind: crate::LevelKind) -> [u8; 32] {
        let mut text = String::new();
        for (k, lines) in &self.index {
            for e in lines.iter().filter(|e| e.source == crate::SourceKind::Disc) {
                text.push_str(&format!("{k}\t{}\t{}\n", e.inputs.hex(), e.variant.as_deref().unwrap_or("-")));
            }
        }
        for (k, v) in self.disc_copies(kind) {
            text.push_str(&format!("{k}\t{v}\n"));
        }
        sha256(text.as_bytes())
    }

    pub(super) fn made_commit(&mut self) -> Result<()> {
        if std::mem::take(&mut self.made_moved) {
            super::write_atomic(&self.dir().join(FILE), text(&self.made).as_bytes())?;
        }
        Ok(())
    }
}
