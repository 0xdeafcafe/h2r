//! The placement edits a package keeps as patches of a level's scenario,
//! read into the level (docs/tools/scenario-edit/level-document.md, "In
//! Studio"). A level's placements have one home, its level document. These
//! patches are the other way of saying the same thing: rows of
//! `light_fixtures` and its palette added, removed and set, and a
//! placement's fields set.
//!
//! A patch names a row by its place in the list, as the patches before it
//! left the list. So a list is read whole or not at all: one patch that
//! cannot be read leaves every patch of that list in the package, with the
//! reason.
use ::content::package::Maps;
use ::tags::defs::{Defs, Kind, StructDef, fourcc_text};
use ::workspace::patches::Patch;
use ::workspace::{BlockLine, Op as RowOp, SetLine};
use map::FourCC;
use scenario_edit::edit::{Op, SetField};
use scenario_edit::{BlockKind, Scenario, TagRef};
use serde_json::Value;

const LIGHTS: BlockKind = BlockKind::LightFixtures;
const LIGHT_PALETTE: &str = "light_fixture_palette";

/// The patches read, as one command of the level.
#[derive(Debug, Default)]
pub(super) struct Read {
    pub ops: Vec<Op>,
    /// The patches in it: each package and its patches' ids.
    pub taken: Vec<(String, Vec<String>)>,
    /// The lists it changes.
    pub kinds: Vec<BlockKind>,
    /// The lists whose patches stay in their packages, each with why.
    pub left: Vec<String>,
}

impl Read {
    pub fn count(&self) -> usize {
        self.taken.iter().map(|(_, ids)| ids.len()).sum()
    }
}

/// Whether `p` is a patch of the scenario that places things.
#[cfg(not(feature = "native"))]
pub(super) fn places(p: &Patch) -> bool {
    p.tag.starts_with("scnr:") && !kinds_of(p).is_empty()
}

/// Read the placement patches among `lists` (each package's, in load
/// order) that are on for `map`, whose scenario is `s`.
pub(super) fn read(s: &Scenario, map: &str, lists: &[(String, Vec<Patch>)]) -> Read {
    let Some(key) = s.tags.get(&s.tag).and_then(|t| t.name.as_ref()).map(|n| format!("scnr:{n}")) else {
        return Read::default();
    };
    let mut found: Vec<(&str, &Patch, Vec<BlockKind>)> = Vec::new();
    for (pkg, list) in lists {
        for p in list {
            if p.on && p.tag.eq_ignore_ascii_case(&key) && p.maps.takes(map) {
                let kinds = kinds_of(p);
                if !kinds.is_empty() {
                    found.push((pkg, p, kinds));
                }
            }
        }
    }
    // A list with a patch that cannot be read is given up, and the rest
    // read again without it.
    let mut left: Vec<(BlockKind, String)> = Vec::new();
    loop {
        let mine: Vec<_> = found
            .iter()
            .filter(|(_, _, kinds)| !kinds.iter().any(|k| left.iter().any(|(l, _)| l == k)))
            .collect();
        match read_all(s, &mine) {
            Ok((ops, kinds)) => {
                let mut taken: Vec<(String, Vec<String>)> = Vec::new();
                for (pkg, p, _) in mine {
                    match taken.iter_mut().find(|(t, _)| t == pkg) {
                        Some((_, ids)) => ids.push(p.id.clone()),
                        None => taken.push(((*pkg).to_owned(), vec![p.id.clone()])),
                    }
                }
                let left = left.into_iter().map(|(k, why)| format!("{} ({why})", k.name())).collect();
                return Read { ops, taken, kinds, left };
            }
            Err((kinds, why)) => left.extend(kinds.into_iter().map(|k| (k, why.clone()))),
        }
    }
}

/// The list the first step of `path` names.
fn list_of(path: &str) -> Option<BlockKind> {
    let name = path.split(['[', '.']).next().unwrap_or(path);
    if name == LIGHT_PALETTE { Some(LIGHTS) } else { BlockKind::from_name(name) }
}

fn paths(p: &Patch) -> impl Iterator<Item = &str> {
    p.block.iter().map(|b| b.path.as_str()).chain(p.set.iter().map(|s| s.path.as_str()))
}

/// Whether `p` changes what is placed on a level.
#[cfg(not(feature = "native"))]
pub(super) fn places(p: &Patch) -> bool {
    p.tag.starts_with("scnr:") && !kinds_of(p).is_empty()
}

/// The placement lists `p` touches.
fn kinds_of(p: &Patch) -> Vec<BlockKind> {
    let mut out = Vec::new();
    for k in paths(p).filter_map(list_of) {
        if !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

type Refused = (Vec<BlockKind>, String);

fn read_all(s: &Scenario, found: &[&(&str, &Patch, Vec<BlockKind>)]) -> Result<(Vec<Op>, Vec<BlockKind>), Refused> {
    let mut lists: Vec<List> = Vec::new();
    for (pkg, p, kinds) in found {
        let refuse = |why: String| (kinds.clone(), format!("{} in {pkg}: {why}", p.id));
        for k in kinds {
            if !lists.iter().any(|l| l.kind == *k) {
                lists.push(List::new(s, *k).map_err(refuse)?);
            }
        }
        apply(s, &mut lists, p).map_err(refuse)?;
    }
    let mut ops = Vec::new();
    let mut kinds = Vec::new();
    for l in &lists {
        let mine = l.ops(s).map_err(|why| (vec![l.kind], why))?;
        if !mine.is_empty() {
            kinds.push(l.kind);
        }
        ops.extend(mine);
    }
    Ok((ops, kinds))
}

/// One list as the patches leave it.
struct List {
    kind: BlockKind,
    rows: Vec<Row>,
    /// The palette entries added, and the tag each was given.
    palette: Vec<Option<TagRef>>,
}

#[derive(Clone)]
struct Row {
    /// Its place in the level's list; none for an added one.
    from: Option<usize>,
    bytes: Vec<u8>,
}

impl List {
    fn new(s: &Scenario, kind: BlockKind) -> Result<List, String> {
        let b = s.block(kind);
        let rows: Vec<Row> = (0..b.len())
            .filter_map(|i| Some(Row { from: Some(i), bytes: b.entry(i)?.to_vec() }))
            .collect();
        // The patches count the map's own rows.
        let same = rows.len() == b.source_entries().len() && rows.iter().zip(b.source_entries()).all(|(r, was)| r.bytes == *was);
        if !same || b.palette.len() != b.palette_capacity() {
            return Err("the level saved in the package changes that list too".into());
        }
        Ok(List { kind, rows, palette: Vec::new() })
    }

    fn row(&mut self, i: usize) -> Result<&mut Row, String> {
        let n = self.rows.len();
        self.rows.get_mut(i).ok_or_else(|| format!("{} has {n} rows, not {}", self.kind.name(), i + 1))
    }

    /// The edits that make the level's list this one.
    fn ops(&self, s: &Scenario) -> Result<Vec<Op>, String> {
        let block = s.block(self.kind);
        let mut ops = Vec::new();
        // Each added palette entry's index. A tag the palette lists already
        // needs no second entry.
        let mut listed = block.palette.clone();
        let mut index = Vec::new();
        for tag in &self.palette {
            index.push(tag.map(|tag| {
                listed.iter().position(|t| *t == tag).unwrap_or_else(|| {
                    ops.push(Op::PaletteAdd { block: self.kind, tag });
                    listed.push(tag);
                    listed.len() - 1
                })
            }));
        }
        let mut added = Vec::new();
        for row in &self.rows {
            let mut bytes = row.bytes.clone();
            if !self.palette.is_empty() {
                let at = i16::from_le_bytes([bytes[0], bytes[1]]);
                if let Some(new) = usize::try_from(at).ok().and_then(|at| at.checked_sub(block.palette.len())) {
                    let to = index.get(new).copied().flatten().ok_or("a light's palette entry has no tag")?;
                    let to = i16::try_from(to).map_err(|_| "the palette is full")?;
                    bytes[..2].copy_from_slice(&to.to_le_bytes());
                }
            }
            match row.from {
                Some(i) => ops.extend(self.sets(s, i, &bytes)?),
                None => added.push(Op::Add { block: self.kind, entry: bytes }),
            }
        }
        // From the last: a removed row's place is taken by the last one.
        for i in (0..block.len()).rev() {
            if !self.rows.iter().any(|r| r.from == Some(i)) {
                ops.push(Op::Remove { block: self.kind, index: i });
            }
        }
        ops.extend(added);
        Ok(ops)
    }

    /// The field edits that make row `i` `bytes`.
    fn sets(&self, s: &Scenario, i: usize, bytes: &[u8]) -> Result<Vec<Op>, String> {
        let block = s.block(self.kind);
        let mut now = block.entry(i).unwrap_or_default().to_vec();
        let mut ops = Vec::new();
        for f in block.def.fields {
            let at = f.offset as usize..(f.offset + f.ty.size()) as usize;
            if now[at.clone()] == bytes[at.clone()] {
                continue;
            }
            if !f.editable {
                return Err(format!("{} {i}: its {} is not edited here", self.kind.name(), f.name));
            }
            let value = block
                .field_value(i, f, &bytes[at.clone()])
                .ok_or_else(|| format!("{} {i}: its {} does not read", self.kind.name(), f.name))?;
            now[at.clone()].copy_from_slice(&bytes[at]);
            ops.push(Op::Set(SetField { block: self.kind, index: i, field: f.name, value }));
        }
        if now != bytes {
            return Err(format!("{} {i}: it sets a field the level has no name for", self.kind.name()));
        }
        Ok(ops)
    }
}

/// Apply one patch to the lists: its rows, then its fields.
fn apply(s: &Scenario, lists: &mut [List], p: &Patch) -> Result<(), String> {
    if let Some(path) = paths(p).find(|path| list_of(path).is_none()) {
        return Err(format!("it changes {path} too"));
    }
    if !matches!(&p.maps, Maps::Names(names) if names.len() == 1) {
        return Err("it is for more maps than this one".into());
    }
    for b in &p.block {
        let kind = list_of(&b.path).ok_or("no list")?;
        let list = lists.iter_mut().find(|l| l.kind == kind).ok_or("no list")?;
        rows(s, list, b)?;
    }
    for line in &p.set {
        let kind = list_of(&line.path).ok_or("no list")?;
        let list = lists.iter_mut().find(|l| l.kind == kind).ok_or("no list")?;
        set(s, list, line).map_err(|e| format!("{}: {e}", line.path))?;
    }
    Ok(())
}

/// A line that adds or removes a row.
fn rows(s: &Scenario, list: &mut List, b: &BlockLine) -> Result<(), String> {
    match (b.path.as_str(), b.op) {
        (LIGHT_PALETTE, RowOp::Add) if b.like.is_none() => list.palette.push(None),
        ("light_fixtures", RowOp::Add) => {
            let bytes = match b.like {
                Some(i) => list.row(i)?.bytes.clone(),
                None => s.new_entry(LIGHTS, None, None).map_err(|e| e.to_string())?,
            };
            list.rows.push(Row { from: None, bytes });
        }
        ("light_fixtures", RowOp::Remove) => {
            let i = b.index.ok_or("a remove names no row")?;
            list.row(i)?;
            list.rows.remove(i);
        }
        (path, _) => return Err(format!("it adds, removes or reorders rows of {path}")),
    }
    Ok(())
}

/// A line that sets a field.
fn set(s: &Scenario, list: &mut List, line: &SetLine) -> Result<(), String> {
    let (name, rest) = line.path.split_once('[').ok_or("not a row's field")?;
    let (i, field) = rest.split_once("].").ok_or("not a row's field")?;
    let i: usize = i.parse().map_err(|_| "not a row's field")?;
    let value = serde_json::to_value(&line.value).map_err(|e| e.to_string())?;
    if name == LIGHT_PALETTE {
        let new = i
            .checked_sub(s.block(LIGHTS).palette.len())
            .and_then(|i| list.palette.get_mut(i))
            .ok_or("it gives an entry of the map's palette another tag")?;
        if field != "light" {
            return Err("not a palette entry's tag".into());
        }
        *new = Some(tag(s, &value)?);
        return Ok(());
    }
    let def = Defs::builtin()
        .group(FourCC(*b"scnr"))
        .and_then(|d| d.child(name))
        .ok_or("the scenario has no such list")?;
    let (at, kind) = field_of(def, field).ok_or("no such field")?;
    let mut bytes = encode(kind, &value)?;
    if name == "light_fixtures" && field == "field_of_view" {
        bytes = cone(bytes);
    }
    let from = match &line.from {
        Some(v) => Some(encode(kind, &serde_json::to_value(v).map_err(|e| e.to_string())?)?),
        None => None,
    };
    let row = list.row(i)?;
    let held = row.bytes.get_mut(at..at + bytes.len()).ok_or("the field is past the row's end")?;
    if from.is_some_and(|from| *held != *from) {
        return Err("the row does not hold the value it replaces".into());
    }
    held.copy_from_slice(&bytes);
    Ok(())
}


/// A placed light's cone is radians. A patch of the Lighting tool's has the
/// degrees its dial showed; more than a full turn's half is no cone, so such
/// a value is degrees.
fn cone(bytes: Vec<u8>) -> Vec<u8> {
    match <[u8; 4]>::try_from(bytes.as_slice()).map(f32::from_le_bytes) {
        Ok(v) if v > std::f32::consts::PI => v.to_radians().to_le_bytes().to_vec(),
        _ => bytes,
    }
}

/// The map's tag `v` names (`ligh:<path>`).
fn tag(s: &Scenario, v: &Value) -> Result<TagRef, String> {
    let text = v.as_str().ok_or("not a tag")?;
    s.tags
        .iter()
        .find(|(_, t)| {
            t.name.as_ref().is_some_and(|n| text.eq_ignore_ascii_case(&format!("{}:{n}", fourcc_text(t.group))))
        })
        .map(|(id, t)| TagRef { group: t.group, id: *id })
        .ok_or_else(|| format!("the map has no {text}"))
}

/// Where the field at `path` is in an element of `def`, and what it is.
fn field_of<'d>(def: &'d StructDef, path: &str) -> Option<(usize, &'d Kind)> {
    let (first, rest) = path.split_once('.').map_or((path, None), |(a, b)| (a, Some(b)));
    let f = def.field(first)?;
    match (&f.kind, rest) {
        (Kind::Struct(sub), Some(rest)) => field_of(sub, rest).map(|(at, k)| (f.offset as usize + at, k)),
        (kind, None) => Some((f.offset as usize, kind)),
        _ => None,
    }
}

/// `v` as the bytes a field of `kind` stores, in the forms a patch has:
/// numbers, enum names, flag names (`bit<N>` for one with no name).
fn encode(kind: &Kind, v: &Value) -> Result<Vec<u8>, String> {
    let int = |v: &Value, bytes: u8| -> Result<Vec<u8>, String> {
        let n = v.as_i64().ok_or_else(|| format!("{v} is not a whole number"))?;
        let bits = u32::from(bytes) * 8;
        if n < -(1i64 << (bits - 1)) || n >= 1i64 << bits {
            return Err(format!("{n} does not fit {bits} bits"));
        }
        Ok(n.to_le_bytes()[..usize::from(bytes)].to_vec())
    };
    let each = |count: u32| -> Result<Vec<&Value>, String> {
        let list: Vec<&Value> = v.as_array().map_or_else(|| vec![v], |a| a.iter().collect());
        if list.len() == count as usize { Ok(list) } else { Err(format!("{count} numbers wanted")) }
    };
    match kind {
        Kind::Int { bytes, count, .. } => Ok(each(*count)?.into_iter().map(|v| int(v, *bytes)).collect::<Result<Vec<_>, _>>()?.concat()),
        Kind::Float { count } => each(*count)?.into_iter().try_fold(Vec::new(), |mut out, v| {
            let x = v.as_f64().ok_or_else(|| format!("{v} is not a number"))?;
            out.extend((x as f32).to_le_bytes());
            Ok(out)
        }),
        Kind::Enum { bytes, values } => match v.as_str() {
            Some(name) => {
                let n = values.iter().position(|x| x == name).ok_or_else(|| format!("no value {name:?}"))?;
                int(&Value::from(n), *bytes)
            }
            None => int(v, *bytes),
        },
        Kind::Flags { bytes, bits } => {
            let Some(names) = v.as_array() else { return int(v, *bytes) };
            let mut word = 0u32;
            for name in names {
                let bit = name
                    .as_str()
                    .and_then(|n| {
                        bits.iter().position(|b| b == n).or_else(|| n.strip_prefix("bit").and_then(|n| n.parse().ok()))
                    })
                    .filter(|b| *b < usize::from(*bytes) * 8)
                    .ok_or_else(|| format!("no flag {name}"))?;
                word |= 1 << bit;
            }
            int(&Value::from(word), *bytes)
        }
        _ => Err("a field of a kind that is not read here".into()),
    }
}

#[cfg(test)]
#[path = "level_patches_tests.rs"]
mod tests;
