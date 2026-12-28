//! A package as it was: its patches, files and manifest with rows of its
//! journal taken back, one by one. A revert ([`super::plan_revert`]) refuses
//! where a place changed again; here the caller asks what a place holds
//! ([`State::holds`]) and says which rows go back all the same.
use std::collections::BTreeMap;

use content::package::{Item, Manifest};

use super::manifest::{ItemRow, header, same_item, with_header};
use super::{Change, FieldRow, FileRow, FileUndo, Journal, Op, Row, plain, same};
use crate::patches::Patch;

/// What a place holds, by a row that wrote it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holds {
    /// What the row left.
    After,
    /// What was there before it: it is back already.
    Before,
    /// Something else: it changed again since.
    Other,
}

/// A package's contents, on their way back.
#[derive(Debug, Clone)]
pub struct State {
    pub patches: Vec<Patch>,
    pub manifest: Manifest,
    /// The files the rows name, by SHA-256; `None` where there is none. A
    /// file no row put back is not in it.
    pub files: BTreeMap<String, Option<String>>,
}

impl State {
    pub fn new(patches: Vec<Patch>, manifest: Manifest) -> Self {
        Self { patches, manifest, files: BTreeMap::new() }
    }

    /// The file's SHA-256 as it stands here; `now` reads the package's own.
    fn sha(&self, file: &str, now: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        self.files.get(file).cloned().unwrap_or_else(|| now(file))
    }

    /// What the place `row` wrote holds; `now` reads a file of the
    /// package's SHA-256.
    pub fn holds(&self, row: &Row, now: &dyn Fn(&str) -> Option<String>) -> Holds {
        let of = |after: bool, before: bool| match (after, before) {
            (true, _) => Holds::After,
            (_, true) => Holds::Before,
            _ => Holds::Other,
        };
        match row {
            Row::Field(f) => {
                let patch = self.patches.iter().find(|p| p.id == f.patch && p.tag == f.key);
                let held = patch.and_then(|p| p.set.iter().find(|l| l.path == f.field)).map(|l| &l.value);
                of(held == f.after.as_ref(), held == f.before.as_ref())
            }
            Row::Patch(p) => {
                let held = self.patches.iter().find(|x| x.id == p.patch);
                of(same(&held, &p.after.as_ref()), same(&held, &p.before.as_ref()))
            }
            Row::File(f) => {
                let held = self.sha(&f.file, now);
                of(held == f.after, held == f.before)
            }
            Row::Header(h) => {
                let all = header(&self.manifest).unwrap_or_default();
                let held = all.get(&h.field);
                of(held == h.after.as_ref(), held == h.before.as_ref())
            }
            Row::Item(i) => {
                let is = |side: &Option<Item>| match side {
                    Some(item) => self.manifest.items.contains(item),
                    None => !self.manifest.items.iter().any(|x| i.wrote(x)),
                };
                of(is(&i.after), is(&i.before))
            }
        }
    }

    /// Puts the place `row` wrote as it was before it, whatever it holds.
    pub fn put_back(&mut self, row: &Row) -> Result<(), String> {
        match row {
            Row::Field(f) => self.put_field(f),
            Row::Patch(p) => {
                self.patches.retain(|x| x.id != p.patch);
                if let Some(before) = &p.before {
                    super::insert(&mut self.patches, before.clone());
                }
                Ok(())
            }
            Row::File(f) => {
                self.put_file(f);
                Ok(())
            }
            Row::Header(h) => {
                self.manifest = with_header(&self.manifest, &h.field, h.before.as_ref())?;
                Ok(())
            }
            Row::Item(i) => {
                self.put_item(i);
                Ok(())
            }
        }
    }

    fn put_field(&mut self, f: &FieldRow) -> Result<(), String> {
        let at = self.patches.iter().position(|p| p.id == f.patch);
        if at.is_some_and(|at| self.patches[at].tag != f.key) {
            return Err(format!("{} is of another tag by now", f.patch));
        }
        match (&f.before, at) {
            (None, None) => {}
            (None, Some(at)) => {
                let patch = &mut self.patches[at];
                patch.set.retain(|l| l.path != f.field);
                if plain(patch) && patch.set.is_empty() {
                    self.patches.remove(at);
                }
            }
            (Some(value), at) => {
                let line = crate::edit::SetLine { path: f.field.clone(), from: f.disc.clone(), value: value.clone() };
                match at {
                    Some(at) => match self.patches[at].set.iter_mut().find(|l| l.path == f.field) {
                        Some(held) => held.value = value.clone(),
                        None => self.patches[at].set.push(line),
                    },
                    None => super::insert(&mut self.patches, Patch::set(&f.patch, &f.key, f.maps.clone(), line)),
                }
            }
        }
        Ok(())
    }

    fn put_file(&mut self, f: &FileRow) {
        self.files.insert(f.file.clone(), f.before.clone());
        let Some(item) = &f.item else { return };
        let items = &mut self.manifest.items;
        if f.before.is_none() {
            items.retain(|i| !same_item(i, item));
        } else if !items.iter().any(|i| same_item(i, item)) {
            items.push(item.clone());
        }
    }

    fn put_item(&mut self, row: &ItemRow) {
        let items = &mut self.manifest.items;
        let at = items.iter().position(|i| row.after.as_ref() == Some(i)).or_else(|| items.iter().position(|i| row.wrote(i)));
        match (at, &row.before) {
            (Some(at), Some(before)) => items[at] = before.clone(),
            (Some(at), None) => {
                items.remove(at);
            }
            (None, Some(before)) => items.insert(row.at.min(items.len()), before.clone()),
            (None, None) => {}
        }
    }

    /// The files that are not as the package has them, each with the row
    /// that says so; `now` reads one of the package's files.
    pub fn files_to_write(&self, now: &dyn Fn(&str) -> Option<(String, u64)>, size: &dyn Fn(&str) -> Option<u64>) -> Vec<FileUndo> {
        let mut out = Vec::new();
        for (file, to) in &self.files {
            let is = now(file);
            if is.as_ref().map(|(sha, _)| sha) == to.as_ref() {
                continue;
            }
            let (before, size_before) = is.unzip();
            let row = Row::File(FileRow {
                file: file.clone(),
                op: Op::of(&before, to),
                // The manifest is written whole beside it.
                item: None,
                before,
                after: to.clone(),
                size_before,
                size_after: to.as_deref().and_then(size),
            });
            out.push(FileUndo { file: file.clone(), sha: to.clone(), item: None, row });
        }
        out
    }
}

/// `now` with every change of `j` that `later` picks taken back, the newest
/// first. The names of the changes that could not be, with why.
pub fn unwind(j: &Journal, mut now: State, later: impl Fn(&Change) -> bool) -> (State, Vec<String>) {
    let mut left = Vec::new();
    for change in j.changes.iter().rev().filter(|c| later(c)) {
        for row in change.rows.iter().rev() {
            if let Err(why) = now.put_back(row) {
                left.push(format!("{}: {why}", change.name));
            }
        }
    }
    (now, left)
}

/// The last change after `id` that wrote the place of `row`, one of its
/// rows, and that still stands.
pub fn wrote_since<'a>(j: &'a Journal, id: &str, row: &Row) -> Option<&'a Change> {
    let at = j.changes.iter().position(|c| c.id == id)?;
    let standing = super::standing(j, id);
    let stands = |c: &Change| standing.changes.iter().any(|s| s.id == c.id);
    j.changes[at + 1..].iter().rev().find(|c| stands(c) && c.rows.iter().any(|r| row.overlaps(r)))
}
