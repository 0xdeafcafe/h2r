//! The `strings` builder: localized text a package overrides
//! (docs/apps/studio/studio-redesign.md, "Contents"; docs/apps/studio/frame.md,
//! "Content" > "Text").
//!
//! A `strings` item adds no tag. Its source is a YAML file of lines, one
//! per string key and language, with the text the game shows instead:
//!
//! ```yaml
//! strings:
//!   - {id: "0x08000001", language: en, text: "Hello "}
//! ```
//!
//! The id is the string's full packed key as the map's locale table holds
//! it (`tags::localization::StringId`; ids belong to one map's string
//! list, so Studio writes one file and one item per map,
//! `strings/<map>.yaml`). The text is plain text; the game's button and
//! font icons are private-use characters (U+E000 to U+F8FF) in it.
//!
//! The build reads the map's nine locale tables, gives every row of the key
//! in that language the new text (a key repeated across `unic` spans
//! changes in each), and writes the tables back: a table that changed is two
//! new raw resources of the set, and the `matg` descriptor of its language
//! counts and points at them. Rows keep their places, so no `unic` span
//! moves. A key the map does not have in that language is skipped with a
//! note, never an error: the package is for other content.
use std::io::Cursor;

use map::build::{Block, FixupKind, RawRef};
use map::{FourCC, Map, TagId};
use serde::{Deserialize, Serialize};
use tags::localization::{Language, Localization, StringId, Unic};
use tags::repo::TagKey;

use crate::build::{Cx, Failure};
use crate::builders::Job;

/// The folder of a package that holds the strings files.
pub const DIR: &str = "strings";

/// Where `matg` keeps its nine locale descriptors, and their size
/// (docs/formats/tags/localization.md, "`matg` descriptor").
const DESCRIPTORS: usize = 0x188;
const DESCRIPTOR_SIZE: usize = 0x1c;
const UNIC: FourCC = FourCC(*b"unic");
/// Where a `unic` keeps the rows it has in each language: the first, and how
/// many (docs/formats/tags/localization.md).
const UNIC_RANGES: usize = 0x10;

/// The strings file of `map`: its path in the package.
pub fn file_for(map: &str) -> String {
    format!("{DIR}/{map}.yaml")
}

/// One string a package overrides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Override {
    pub id: StringId,
    pub language: Language,
    pub text: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    id: String,
    language: String,
    text: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Doc {
    #[serde(default)]
    strings: Vec<Line>,
}

/// A string key as the files and the API write it: `0x08000001`.
pub fn id_text(id: StringId) -> String {
    format!("{:#010x}", id.0)
}

/// A string key from `0x` and hex digits, or decimal digits.
pub fn parse_id(text: &str) -> Result<StringId, String> {
    let t = text.trim();
    let n = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => t.parse::<u32>(),
    };
    n.map(StringId)
        .map_err(|_| format!("string id {text:?} is not 0x and hex digits, or a number"))
}

/// The overrides a strings file holds. A key and language named twice is
/// refused.
pub fn parse(text: &str) -> Result<Vec<Override>, String> {
    let doc: Doc = serde_yaml_ng::from_str(text).map_err(|e| format!("strings file: {e}"))?;
    let mut out: Vec<Override> = Vec::new();
    for (n, line) in doc.strings.into_iter().enumerate() {
        let id = parse_id(&line.id).map_err(|e| format!("strings[{n}]: {e}"))?;
        let language: Language = line
            .language
            .parse()
            .map_err(|e| format!("strings[{n}]: language: {e}"))?;
        if out.iter().any(|o| o.id == id && o.language == language) {
            return Err(format!(
                "strings[{n}]: {} is named twice in {}",
                id_text(id),
                language.code()
            ));
        }
        out.push(Override {
            id,
            language,
            text: line.text,
        });
    }
    Ok(out)
}

/// The file for `list`, in language then key order, so the same overrides
/// are the same bytes. Empty for no overrides.
pub fn write(list: &[Override]) -> Result<String, String> {
    if list.is_empty() {
        return Ok(String::new());
    }
    let mut sorted: Vec<&Override> = list.iter().collect();
    sorted.sort_by_key(|o| (o.language as u8, o.id.0));
    let doc = Doc {
        strings: sorted
            .into_iter()
            .map(|o| Line {
                id: id_text(o.id),
                language: o.language.code().to_owned(),
                text: o.text.clone(),
            })
            .collect(),
    };
    serde_yaml_ng::to_string(&doc).map_err(|e| format!("strings file: {e}"))
}

fn read(job: &Job<'_>) -> Result<Vec<Override>, Failure> {
    if job.item.tag.is_some() {
        return Err("a strings item adds no tag: drop `tag`".into());
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    parse(text).map_err(Failure::from)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// What a build keeps between `strings` items: the map's tables as the
/// items so far leave them, and the raw resources each changed language
/// owns (a later item replaces their bytes instead of adding more).
pub(crate) struct Held {
    loc: Localization,
    raws: [Option<(map::build::RawId, map::build::RawId)>; 9],
}

/// The map's tables as the build holds it now: read from the base, or, with
/// no base file, from the set laid out.
fn load(cx: &Cx<'_>) -> Result<Localization, String> {
    let why = |e: &dyn std::fmt::Display| format!("reading the map's strings: {e}");
    match cx.base {
        Some(base) => {
            let mut map = Map::from_reader(base.reader()).map_err(|e| why(&e))?;
            Localization::read(&mut map).map_err(|e| why(&e))
        }
        None => {
            let (bytes, _) = cx.set.build().map_err(|e| why(&e))?;
            let mut map = Map::from_reader(Cursor::new(bytes)).map_err(|e| why(&e))?;
            Localization::read(&mut map).map_err(|e| why(&e))
        }
    }
}

pub fn apply(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    let list = read(job)?;
    if list.is_empty() {
        return Ok(());
    }
    let mut held = match cx.state.strings.take() {
        Some(h) => h,
        None => Held {
            loc: load(cx)?,
            raws: [None; 9],
        },
    };
    let mut changed = [false; 9];
    for o in &list {
        let units: Vec<u16> = o.text.encode_utf16().collect();
        if held.loc.replace_text(o.language, o.id, &units) == 0 {
            let who = format!("package {:?} item {}", cx.package, cx.item);
            cx.note_skipped(format!(
                "{who}: the map has no string {} in {}",
                id_text(o.id),
                o.language.code()
            ));
        } else {
            changed[o.language as usize] = true;
        }
    }
    let wrote = write_back(cx, &mut held, &changed);
    cx.state.strings = Some(held);
    wrote.map_err(Failure::from)
}

/// Adds `rows`, each a string's name and its text, to the string list `list`,
/// or to a new `unic` at `path` when there is none. A string the list has
/// already is given the new text. The text is the same in every language the
/// map has any text in, and in English. Answers the list.
pub(crate) fn extend_list(
    cx: &mut Cx<'_>,
    list: Option<TagId>,
    path: &str,
    rows: &[(String, String)],
) -> Result<TagId, String> {
    let mut held = match cx.state.strings.take() {
        Some(h) => h,
        None => Held {
            loc: load(cx)?,
            raws: [None; 9],
        },
    };
    let done = extend(cx, &mut held, list, path, rows);
    cx.state.strings = Some(held);
    done
}

fn extend(
    cx: &mut Cx<'_>,
    held: &mut Held,
    list: Option<TagId>,
    path: &str,
    rows: &[(String, String)],
) -> Result<TagId, String> {
    let mut texts = Vec::with_capacity(rows.len());
    for (name, text) in rows {
        let id = cx.set.intern(name).map_err(|e| format!("{name}: {e}"))?;
        texts.push((StringId(id), text.encode_utf16().collect::<Vec<u16>>()));
    }
    let mut block = match list {
        Some(id) => {
            cx.touch(id)?;
            cx.read_owned_block(id)?
        }
        None => Block::zeroed(Unic::SIZE),
    };
    let mut ranges = Unic::decode(&block.bytes)
        .map_err(|e| format!("the string list: {e}"))?
        .ranges;
    let mut changed = [false; 9];
    // Worked out on a copy, so a refusal leaves the tables as they were.
    let mut loc = held.loc.clone();
    for language in Language::ALL {
        let slot = language as usize;
        if language != Language::English && loc.table(language).entries().is_empty() {
            continue;
        }
        ranges[slot] = loc
            .extend_range(language, ranges[slot], &texts)
            .map_err(|e| format!("{}: {e}", language.code()))?;
        changed[slot] = true;
        let at = UNIC_RANGES + 4 * slot;
        block
            .put_u16(at, ranges[slot].start as u16)
            .put_u16(at + 2, ranges[slot].count as u16);
    }
    held.loc = loc;
    write_back(cx, held, &changed)?;
    match list {
        Some(id) => {
            let name = cx.set.slots.get(id.index()).and_then(|s| s.name.clone());
            let key = TagKey::new(UNIC, name.ok_or("the string list has no name")?);
            cx.write_block(id, &key, block)?;
            Ok(id)
        }
        None => cx.add_tag(&Cx::key(UNIC, path), block),
    }
}

/// Put the changed tables in the set and in `matg`'s descriptors.
fn write_back(cx: &mut Cx<'_>, held: &mut Held, changed: &[bool; 9]) -> Result<(), String> {
    if !changed.iter().any(|c| *c) {
        return Ok(());
    }
    let globals = cx.set.globals;
    let group = cx
        .set
        .tag(globals)
        .map(|t| t.group)
        .ok_or("the map has no globals")?;
    let name = cx
        .set
        .slots
        .get(globals.index())
        .and_then(|s| s.name.clone())
        .unwrap_or_default();
    let key = TagKey::new(group, name);
    cx.touch(globals)?;
    let mut block = cx
        .read_owned_block(globals)
        .map_err(|e| format!("the globals cannot be changed: {e}"))?;
    for language in Language::ALL {
        let slot = language as usize;
        if !changed[slot] {
            continue;
        }
        let table = held.loc.table(language);
        let (index, blob) = table.encode();
        let (count, size) = (table.entries().len() as u32, blob.len() as u32);
        let (index_raw, blob_raw) = match held.raws[slot] {
            Some((i, b)) => {
                cx.set.raw[i.0].bytes = index;
                cx.set.raw[b.0].bytes = blob;
                (i, b)
            }
            None => (cx.set.add_raw(index, 4), cx.set.add_raw(blob, 4)),
        };
        held.raws[slot] = Some((index_raw, blob_raw));
        let at = DESCRIPTORS + slot * DESCRIPTOR_SIZE;
        block.put_u32(at + 0x08, count).put_u32(at + 0x0c, size);
        for (field, raw) in [(0x10, index_raw), (0x14, blob_raw)] {
            let offset = (at + field) as u32;
            block.fixups.retain(|f| f.offset != offset);
            block.put_u32(at + field, 0);
            block.fixup(offset, FixupKind::Raw(RawRef::Local(raw)));
        }
    }
    cx.write_block(globals, &key, block)
}

#[cfg(test)]
#[path = "strings_tests.rs"]
mod tests;
