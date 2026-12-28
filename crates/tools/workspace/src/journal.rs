//! A package's journal (docs/tools/workspace/package-journal.md): every Save
//! into a package appends one change to `journal.yaml` in the package
//! folder. A change has an id (`c-0001`), a name Studio makes from its rows,
//! a time, an author and its rows: a field's disc, before and after values
//! in a patch, a whole patch added, replaced or removed, a file of the
//! package added, replaced or removed with its old and new bytes kept under
//! `journal.blobs/` by hash, or a manifest field or item (`manifest.rs`).
//! No `git`.
//!
//! ```yaml
//! format: 1
//! changes:
//! - id: c-0001
//!   name: battle_rifle · 3 fields
//!   at: 2026-12-16T14:02:00Z
//!   by: owner
//!   rows:
//!   - kind: field
//!     patch: p-0001
//!     key: 'weap:objects\weapons\rifle\battle_rifle\battle_rifle'
//!     field: barrels[0].rounds_per_second.upper
//!     maps: all
//!     disc: 8.0
//!     after: 10.0
//! ```
//!
//! This module is the pure side and the file: the rows two patch lists
//! differ by ([`diff_patches`]), the name ([`name_of`]), appending
//! ([`record`]), renaming ([`rename`]) and a revert's plan
//! ([`plan_revert`]), which Studio writes as a change of its own.
use hostfs::PathExt;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use content::package::{Item, Maps};
use content_hash::Sha256;
use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

use crate::patches::{self, Patch};

pub mod back;
mod manifest;
pub mod pages;
pub use manifest::{HeaderRow, ItemRow, diff_manifest, undo_manifest};

/// The journal's file in a package folder.
pub const FILE: &str = "journal.yaml";
/// The folder of the bytes a file row names, by SHA-256.
pub const BLOBS: &str = "journal.blobs";
/// The format this code writes and reads.
pub const FORMAT: u32 = 1;

/// The author of a change Studio's window made.
pub const OWNER: &str = "owner";

/// A package's journal: its changes, oldest first.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Journal {
    pub format: u32,
    #[serde(default)]
    pub changes: Vec<Change>,
}

/// What one Save wrote to one package.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Change {
    /// `c-0001`: stable, never given again in the package.
    pub id: String,
    pub name: String,
    /// UTC, `2026-12-16T14:02:00Z`.
    pub at: String,
    /// `owner`, or the agent that wrote it (`agent`, `agent:<session>`,
    /// `chat`, `director`).
    pub by: String,
    /// The change this one reverts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reverts: Option<String>,
    /// The rows moved to this package from another (`moved_from`), or from
    /// this package to another (`moved_to`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_to: Option<String>,
    pub rows: Vec<Row>,
}

/// One row of a change.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Row {
    Field(FieldRow),
    Patch(PatchRow),
    File(FileRow),
    Header(HeaderRow),
    Item(ItemRow),
}

/// A field's line in a plain `set` patch. `before` absent: the package did
/// not hold the line (the field was what the layers below give); `after`
/// absent: the line was taken out. One that is there and null is a line that
/// says the field is nothing.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FieldRow {
    pub patch: String,
    /// `<group>:<path>`.
    pub key: String,
    pub field: String,
    /// The patch's scope, so a revert can make the patch again.
    #[serde(default)]
    pub maps: Maps,
    /// The disc's value, when the line names it (its `from`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc: Option<Value>,
    #[serde(default, deserialize_with = "said", skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    #[serde(default, deserialize_with = "said", skip_serializing_if = "Option::is_none")]
    pub after: Option<Value>,
}

/// A value that is there, null too.
fn said<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}

/// Whether a whole patch or file came, changed or went.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Op {
    Add,
    Replace,
    Remove,
}

impl Op {
    fn of<T>(before: &Option<T>, after: &Option<T>) -> Self {
        match (before, after) {
            (None, _) => Op::Add,
            (_, None) => Op::Remove,
            _ => Op::Replace,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Op::Add => "add",
            Op::Replace => "replace",
            Op::Remove => "remove",
        }
    }
}

/// A whole patch: a `block`, `raw`, `new` or `take` patch, or a patch whose
/// `on`, `maps` or `label` changed, kept whole before and after.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchRow {
    pub patch: String,
    pub key: String,
    pub op: Op,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Patch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Patch>,
}

impl PartialEq for PatchRow {
    fn eq(&self, o: &Self) -> bool {
        self.patch == o.patch && self.key == o.key && self.op == o.op && same(&self.before, &o.before)
            && same(&self.after, &o.after)
    }
}

/// A file of the package, its bytes before and after under [`BLOBS`] by
/// SHA-256. `item` is the manifest entry that names it, when the change
/// added or removed that entry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FileRow {
    pub file: String,
    pub op: Op,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<Item>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_before: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_after: Option<u64>,
}

fn same<T: Serialize>(a: &T, b: &T) -> bool {
    serde_json::to_string(a).ok() == serde_json::to_string(b).ok()
}

/// The place a row writes: a revert is refused when a later change wrote
/// the same place.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Spot<'a> {
    Field(&'a str, &'a str, &'a str),
    Patch(&'a str),
    File(&'a str),
    Header(&'a str),
}

impl Row {
    /// The place an item row writes is the item ([`ItemRow::wrote`]).
    fn spot(&self) -> Option<Spot<'_>> {
        Some(match self {
            Row::Field(f) => Spot::Field(&f.patch, &f.key, &f.field),
            Row::Patch(p) => Spot::Patch(&p.patch),
            Row::File(f) => Spot::File(&f.file),
            Row::Header(h) => Spot::Header(&h.field),
            Row::Item(_) => return None,
        })
    }

    pub fn overlaps(&self, o: &Row) -> bool {
        match (self, o) {
            (Row::Item(a), Row::Item(b)) => return a.overlaps(b),
            (Row::Item(i), Row::File(f)) | (Row::File(f), Row::Item(i)) => {
                return f.item.as_ref().is_some_and(|it| i.wrote(it));
            }
            _ => {}
        }
        match (self.spot(), o.spot()) {
            (Some(Spot::Field(p, ..)), Some(Spot::Patch(q))) | (Some(Spot::Patch(p)), Some(Spot::Field(q, ..))) => p == q,
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
    }

    /// The row's place in words: `battle_rifle rounds_per_second`.
    pub fn what(&self) -> String {
        match self {
            Row::Field(f) => format!("{} {}", short(&f.key), f.field),
            Row::Patch(p) => format!("{} (patch {})", short(&p.key), p.patch),
            Row::File(f) => f.file.clone(),
            Row::Header(h) => format!("package {}", h.field),
            Row::Item(i) => format!("item {}", i.label()),
        }
    }
}

/// The last part of a tag key's path: `battle_rifle`.
pub fn short(key: &str) -> &str {
    let path = key.split_once(':').map_or(key, |(_, p)| p);
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn plain(p: &Patch) -> bool {
    p.block.is_empty() && p.raw.is_none() && p.new.is_none() && p.take.is_none()
}

/// The patch without its `set` lines: two patches with the same header
/// differ in their lines alone.
fn header(p: &Patch) -> String {
    let mut h = p.clone();
    h.set.clear();
    serde_json::to_string(&h).unwrap_or_default()
}

fn field_rows(p: &Patch, before: bool) -> Vec<Row> {
    p.set
        .iter()
        .map(|l| {
            let v = Some(l.value.clone());
            Row::Field(FieldRow {
                patch: p.id.clone(),
                key: p.tag.clone(),
                field: l.path.clone(),
                maps: p.maps.clone(),
                disc: l.from.clone(),
                before: if before { v.clone() } else { None },
                after: if before { None } else { v },
            })
        })
        .collect()
}

/// A patch that field rows can make again: plain `set` lines, on, no label.
fn by_fields(p: &Patch) -> bool {
    plain(p) && !p.set.is_empty() && p.on && p.label.is_none()
}

/// The rows `before` and `after` (a package's patch list before and after a
/// write) differ by, in `after`'s order, then the patches that went.
pub fn diff_patches(before: &[Patch], after: &[Patch]) -> Vec<Row> {
    let old: BTreeMap<&str, &Patch> = before.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut rows = Vec::new();
    for p in after {
        let Some(b) = old.get(p.id.as_str()) else {
            if by_fields(p) {
                rows.extend(field_rows(p, false));
            } else {
                rows.push(Row::Patch(PatchRow {
                    patch: p.id.clone(),
                    key: p.tag.clone(),
                    op: Op::Add,
                    before: None,
                    after: Some(p.clone()),
                }));
            }
            continue;
        };
        if same(*b, p) {
            continue;
        }
        if header(b) != header(p) || !plain(p) {
            rows.push(Row::Patch(PatchRow {
                patch: p.id.clone(),
                key: p.tag.clone(),
                op: Op::Replace,
                before: Some((*b).clone()),
                after: Some(p.clone()),
            }));
            continue;
        }
        for l in &p.set {
            let was = b.set.iter().find(|x| x.path == l.path);
            if was.is_some_and(|w| w.value == l.value) {
                continue;
            }
            rows.push(Row::Field(FieldRow {
                patch: p.id.clone(),
                key: p.tag.clone(),
                field: l.path.clone(),
                maps: p.maps.clone(),
                disc: l.from.clone().or_else(|| was.and_then(|w| w.from.clone())),
                before: was.map(|w| w.value.clone()),
                after: Some(l.value.clone()),
            }));
        }
        for w in &b.set {
            if !p.set.iter().any(|l| l.path == w.path) {
                rows.push(Row::Field(FieldRow {
                    patch: p.id.clone(),
                    key: p.tag.clone(),
                    field: w.path.clone(),
                    maps: p.maps.clone(),
                    disc: w.from.clone(),
                    before: Some(w.value.clone()),
                    after: None,
                }));
            }
        }
    }
    for b in before {
        if after.iter().any(|p| p.id == b.id) {
            continue;
        }
        if by_fields(b) {
            rows.extend(field_rows(b, true));
        } else {
            rows.push(Row::Patch(PatchRow {
                patch: b.id.clone(),
                key: b.tag.clone(),
                op: Op::Remove,
                before: Some(b.clone()),
                after: None,
            }));
        }
    }
    rows
}

/// A value in a name: a scalar as it reads, else `…`.
fn word(v: &Option<Value>) -> String {
    match v {
        None => "—".into(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::String(s)) if s.chars().count() <= 24 => s.clone(),
        Some(Value::Null) => "null".into(),
        Some(_) => "…".into(),
    }
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// The name Studio gives a change from its rows: one field
/// `battle_rifle · rounds 8 → 10`; one tag `battle_rifle · 3 fields`;
/// several `3 tags · 7 fields`; a file `Added sounds/br.wav`; a manifest
/// field `package · credit.release 1 → 2`; an item
/// `rules/slayer.rules · item added`.
pub fn name_of(rows: &[Row]) -> String {
    let keys: std::collections::BTreeSet<&str> = rows
        .iter()
        .filter_map(|r| match r {
            Row::Field(f) => Some(f.key.as_str()),
            Row::Patch(p) => Some(p.key.as_str()),
            Row::File(_) | Row::Header(_) | Row::Item(_) => None,
        })
        .collect();
    let fields = rows.iter().filter(|r| matches!(r, Row::Field(_))).count();
    let whole = rows.iter().filter(|r| matches!(r, Row::Patch(_))).count();
    let files: Vec<&FileRow> = rows
        .iter()
        .filter_map(|r| match r {
            Row::File(f) => Some(f),
            _ => None,
        })
        .collect();
    if rows.is_empty() {
        return "No change".into();
    }
    let headers = rows.iter().filter(|r| matches!(r, Row::Header(_))).count();
    let items = rows.iter().filter(|r| matches!(r, Row::Item(_))).count();
    if rows.len() == 1 && files.len() == 1 {
        let f = files[0];
        let verb = match f.op {
            Op::Add => "Added",
            Op::Replace => "Saved",
            Op::Remove => "Removed",
        };
        return format!("{verb} {}", f.file);
    }
    if files.is_empty() && rows.len() == 1 {
        match &rows[0] {
            Row::Field(f) => {
                let from = if f.before.is_some() { &f.before } else { &f.disc };
                return match &f.after {
                    Some(_) => format!("{} · {} {} → {}", short(&f.key), f.field, word(from), word(&f.after)),
                    None => format!("{} · {} back to {}", short(&f.key), f.field, word(&f.disc)),
                };
            }
            Row::Patch(p) => {
                let what = match (p.op, &p.before, &p.after) {
                    (Op::Replace, Some(b), Some(a)) if b.on != a.on => {
                        if a.on { "turned on" } else { "turned off" }.to_owned()
                    }
                    (Op::Replace, Some(b), Some(a)) if b.maps != a.maps => {
                        format!("maps → {}", patches::maps_word(&a.maps))
                    }
                    (op, b, a) => {
                        let kind = a.as_ref().or(b.as_ref()).and_then(|p| p.op().ok()).map_or("patch", |k| k.word());
                        let verb = match op {
                            Op::Add => "added",
                            Op::Replace => "changed",
                            Op::Remove => "removed",
                        };
                        format!("{kind} {verb}")
                    }
                };
                return format!("{} · {what}", short(&p.key));
            }
            Row::Header(h) => {
                return match &h.after {
                    Some(_) => format!("package · {} {} → {}", h.field, word(&h.before), word(&h.after)),
                    None => format!("package · {} taken out", h.field),
                };
            }
            Row::Item(i) => return i.name(),
            Row::File(_) => {}
        }
    }
    let mut parts = Vec::new();
    match keys.len() {
        0 => {}
        1 => parts.push(short(keys.iter().next().expect("one key")).to_owned()),
        n => parts.push(plural(n, "tag")),
    }
    if fields + whole > 0 {
        parts.push(if whole == 0 { plural(fields, "field") } else { plural(fields + whole, "change") });
    }
    for (n, one) in [(files.len(), "file"), (items, "item"), (headers, "package field")] {
        if n > 0 {
            parts.push(plural(n, one));
        }
    }
    parts.join(" · ")
}

/// What a write adds to a change besides its rows.
#[derive(Debug, Clone, Default)]
pub struct Note {
    /// The name; Studio's own ([`name_of`]) when none.
    pub name: Option<String>,
    pub reverts: Option<String>,
    pub moved_from: Option<String>,
    pub moved_to: Option<String>,
}

/// The journal's path in package folder `dir`.
pub fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// Package folder `dir`'s journal. A package with none has no history: the
/// empty journal. A journal of a later format is refused by what it says.
pub fn read(dir: &Path) -> Result<Journal, String> {
    let file = path(dir);
    let text = match hostfs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Journal { format: FORMAT, changes: Vec::new() }),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    parse(&text)
}

/// A journal's text, checked: its format, ids unique.
pub fn parse(text: &str) -> Result<Journal, String> {
    if text.trim().is_empty() {
        return Ok(Journal { format: FORMAT, changes: Vec::new() });
    }
    let j: Journal = serde_yaml_ng::from_str(text).map_err(|e| format!("{FILE}: {e}"))?;
    if j.format != FORMAT {
        return Err(format!("{FILE}: format {} (this Studio reads format {FORMAT})", j.format));
    }
    let mut seen = std::collections::BTreeSet::new();
    for c in &j.changes {
        if !seen.insert(c.id.as_str()) {
            return Err(format!("{FILE}: the id {} is used twice", c.id));
        }
    }
    Ok(j)
}

/// Write `j` as package folder `dir`'s journal.
pub fn write(dir: &Path, j: &Journal) -> Result<(), String> {
    write_text(dir, &serde_yaml_ng::to_string(j).map_err(|e| e.to_string())?)
}

fn write_text(dir: &Path, text: &str) -> Result<(), String> {
    let file = path(dir);
    content::store::write_atomic(&file, text.as_bytes()).map_err(|e| format!("{}: {e}", file.display()))
}

/// The next change id: one past the largest, `c-0001` first.
pub fn next_id(j: &Journal) -> String {
    let top = j
        .changes
        .iter()
        .filter_map(|c| c.id.strip_prefix("c-")?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    format!("c-{:04}", top + 1)
}

/// Keep `bytes` under the package's [`BLOBS`] and answer their SHA-256.
pub fn keep(dir: &Path, bytes: &[u8]) -> Result<String, String> {
    let sha = Sha256::of(bytes).to_string();
    let folder = dir.join(BLOBS);
    let file = folder.join(&sha);
    if file.fs_is_file() {
        return Ok(sha);
    }
    hostfs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    content::store::write_atomic(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(sha)
}

/// The bytes kept as `sha`, checked against it.
pub fn blob(dir: &Path, sha: &str) -> Result<Vec<u8>, String> {
    if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("{sha:?} is not a SHA-256"));
    }
    let file = dir.join(BLOBS).join(sha);
    let bytes = hostfs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    if Sha256::of(&bytes).to_string() != sha {
        return Err(format!("{}: the bytes do not match their hash", file.display()));
    }
    Ok(bytes)
}

/// A file row for `file` going from `before` to `after` (absent: no file),
/// both kept. `None` when the bytes are the same.
pub fn file_row(
    dir: &Path,
    file: &str,
    item: Option<Item>,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Result<Option<Row>, String> {
    if before == after {
        return Ok(None);
    }
    let b = before.map(|b| keep(dir, b)).transpose()?;
    let a = after.map(|a| keep(dir, a)).transpose()?;
    Ok(Some(Row::File(FileRow {
        file: file.to_owned(),
        op: Op::of(&b, &a),
        item,
        before: b,
        after: a,
        size_before: before.map(|b| b.len() as u64),
        size_after: after.map(|a| a.len() as u64),
    })))
}

/// Append a change of `rows` by `by` at `at` to package folder `dir`'s
/// journal, and answer it. No rows writes nothing and answers `None`.
pub fn record(dir: &Path, by: &str, at: &str, note: Note, rows: Vec<Row>) -> Result<Option<Change>, String> {
    if rows.is_empty() {
        return Ok(None);
    }
    // The others are not read to put one after them, however many there are.
    let pages = pages::Pages::open(dir);
    let mut j = if pages.is_ok() { Journal::default() } else { read(dir)? };
    let change = Change {
        id: pages.as_ref().map_or_else(|_| next_id(&j), pages::Pages::next_id),
        name: note.name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| name_of(&rows)),
        at: at.to_owned(),
        by: by.to_owned(),
        reverts: note.reverts,
        moved_from: note.moved_from,
        moved_to: note.moved_to,
        rows,
    };
    match pages {
        Ok(pages) => write_text(dir, &pages.with(&change)?)?,
        Err(_) => {
            j.format = FORMAT;
            j.changes.push(change.clone());
            write(dir, &j)?;
        }
    }
    Ok(Some(change))
}

/// Rename change `id` of package folder `dir`.
pub fn rename(dir: &Path, id: &str, name: &str) -> Result<Change, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a change's name is not empty".into());
    }
    if name.chars().count() > 200 || name.contains('\n') {
        return Err("a change's name is one line of at most 200 characters".into());
    }
    if let Ok(pages) = pages::Pages::open(dir) {
        let (text, change) = pages.edited(id, |c| c.name = name.to_owned())?.ok_or_else(|| format!("no change {id:?}"))?;
        write_text(dir, &text)?;
        return Ok(change);
    }
    let mut j = read(dir)?;
    let c = j
        .changes
        .iter_mut()
        .find(|c| c.id == id)
        .ok_or_else(|| format!("no change {id:?}"))?;
    c.name = name.to_owned();
    let out = c.clone();
    write(dir, &j)?;
    Ok(out)
}

/// A file a revert puts back: `sha` the bytes to write (absent: take the
/// file out), `item` the manifest entry to add back or take out with it.
#[derive(Debug, Clone, PartialEq)]
pub struct FileUndo {
    pub file: String,
    pub sha: Option<String>,
    pub item: Option<Item>,
    /// The row the revert's change records for it.
    pub row: Row,
}

/// What reverting a change writes: the patch list as it is after, the
/// files to put back, and the revert's name.
#[derive(Debug, Clone)]
pub struct Plan {
    pub id: String,
    pub name: String,
    /// `Some` when a row is a patch's: the list to write.
    pub patches: Option<Vec<Patch>>,
    pub files: Vec<FileUndo>,
    /// The change's manifest rows, which [`undo_manifest`] puts back.
    pub manifest: Vec<Row>,
}

/// Why change `id` is not reverted: `what` holds something else.
fn outside(id: &str, what: &str) -> String {
    format!("{what} is not what {id} left: a write outside the journal changed it, so {id} is not reverted")
}

/// `j` without the changes that were reverted and the reverts of them, which
/// left every place as it was: what an undo of `id`, which stays, goes by. A
/// revert that was reverted itself leaves the change it reverted.
pub fn standing(j: &Journal, id: &str) -> Journal {
    let mut reverted = Vec::new();
    let mut changes = Vec::new();
    for change in j.changes.iter().rev() {
        if change.id != id {
            if reverted.contains(&change.id.as_str()) {
                continue;
            }
            if let Some(of) = &change.reverts {
                reverted.push(of.as_str());
                continue;
            }
        }
        changes.push(change.clone());
    }
    changes.reverse();
    Journal { changes, ..j.clone() }
}

/// Where `list` puts patch `p` back: before the first patch with a larger
/// id, so it applies where it did.
fn insert(list: &mut Vec<Patch>, p: Patch) {
    let at = list.iter().position(|x| x.id > p.id).unwrap_or(list.len());
    list.insert(at, p);
}

/// The plan to revert change `id` of `j` over the package's patch list
/// `list`; `file_sha` reads a file of the package's SHA-256 (`None`: no
/// file). Refused, with why, when a later change wrote a place the change
/// wrote, or the place no longer holds what the change left.
pub fn plan_revert(
    j: &Journal,
    id: &str,
    list: &[Patch],
    file_sha: &dyn Fn(&str) -> Option<String>,
) -> Result<Plan, String> {
    let at = j
        .changes
        .iter()
        .position(|c| c.id == id)
        .ok_or_else(|| format!("no change {id:?}"))?;
    let change = &j.changes[at];
    for later in &j.changes[at + 1..] {
        for r in &change.rows {
            if let Some(o) = later.rows.iter().find(|o| r.overlaps(o)) {
                return Err(format!(
                    "{} (\"{}\") changed {} after {id}: revert {} first",
                    later.id,
                    later.name,
                    o.what(),
                    later.id
                ));
            }
        }
    }
    let outside = |what: String| Err(outside(id, &what));
    let mut out = list.to_vec();
    let mut touched = false;
    let mut files = Vec::new();
    let mut manifest = Vec::new();
    for r in &change.rows {
        match r {
            Row::Header(_) | Row::Item(_) => manifest.push(r.clone()),
            Row::Field(f) => {
                touched = true;
                let held = out
                    .iter()
                    .find(|p| p.id == f.patch && p.tag == f.key)
                    .and_then(|p| p.set.iter().find(|l| l.path == f.field))
                    .map(|l| l.value.clone());
                if held != f.after {
                    return outside(r.what());
                }
                match &f.before {
                    None => {
                        if let Some(p) = out.iter_mut().find(|p| p.id == f.patch) {
                            p.set.retain(|l| l.path != f.field);
                        }
                        out.retain(|p| !(p.id == f.patch && plain(p) && p.set.is_empty()));
                    }
                    Some(v) => {
                        let line = crate::edit::SetLine { path: f.field.clone(), from: f.disc.clone(), value: v.clone() };
                        match out.iter_mut().find(|p| p.id == f.patch) {
                            Some(p) => match p.set.iter_mut().find(|l| l.path == f.field) {
                                Some(l) => l.value = v.clone(),
                                None => p.set.push(line),
                            },
                            None => insert(&mut out, Patch::set(&f.patch, &f.key, f.maps.clone(), line)),
                        }
                    }
                }
            }
            Row::Patch(p) => {
                touched = true;
                let held = out.iter().find(|x| x.id == p.patch);
                if !same(&held, &p.after.as_ref()) {
                    return outside(r.what());
                }
                out.retain(|x| x.id != p.patch);
                if let Some(b) = &p.before {
                    insert(&mut out, b.clone());
                }
            }
            Row::File(f) => {
                if file_sha(&f.file) != f.after {
                    return outside(r.what());
                }
                files.push(FileUndo {
                    file: f.file.clone(),
                    sha: f.before.clone(),
                    item: f.item.clone(),
                    row: Row::File(FileRow {
                        file: f.file.clone(),
                        op: Op::of(&f.after, &f.before),
                        item: f.item.clone(),
                        before: f.after.clone(),
                        after: f.before.clone(),
                        size_before: f.size_after,
                        size_after: f.size_before,
                    }),
                });
            }
        }
    }
    Ok(Plan {
        id: id.to_owned(),
        name: format!("Reverted \"{}\"", change.name),
        patches: touched.then_some(out),
        files,
        manifest,
    })
}

/// Now in UTC: `2026-12-16T14:02:00Z`.
pub fn now() -> String {
    utc(timeline::host_clock::since_unix_epoch().as_secs())
}

/// Unix seconds `secs` as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Days to the civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}
