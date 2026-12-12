//! Locale indices carry packed string IDs inside their raw bytes. A store
//! build interns tag fields by name, so the indices need the same treatment.
//! The names go with the locale resources, independent of any map or sandbox.
//! See docs/formats/tags/tag-repo.md, "Extraction".

use std::collections::BTreeMap;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use map::build::{FixupKind, RawId, RawRef, TagPayload, TagSet};
use tags::bytes::u32_at;
use tags::localization::{StringId, matg_locale_raw_len};
use tags::repo::store::{esc, unesc, write_atomic};
use tags::repo::{Error, LooseTag, RawRes, Result, TagSource, Value, hex, sha256};

use crate::MapSource;

const INDEX: u32 = 0x198;
const STRIDE: u32 = 0x1c;

/// Nonempty index and text fields in language order. Hash both kinds:
/// equal indices in different resources need not name the same strings.
fn fields(globals: &LooseTag) -> Result<Vec<(u32, &RawRes)>> {
    let Some(tree) = globals.tree() else {
        return Ok(Vec::new());
    };
    let Some(root) = tree.nodes.first() else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (offset, value) in &root.fields {
        if let Value::Raw(i) = value
            && let Some(len) = matg_locale_raw_len(&root.bytes, *offset)
            && len != 0
        {
            let raw = tree
                .raws
                .get(*i as usize)
                .filter(|r| u64::from(r.len) == len)
                .ok_or_else(|| {
                    Error::Invalid(format!(
                        "{}: invalid locale raw at {offset:#x}",
                        globals.key
                    ))
                })?;
            out.push((*offset, raw));
        }
    }
    out.sort_unstable_by_key(|(offset, _)| *offset);
    Ok(out)
}

fn keys_path(store: &Path, fields: &[(u32, &RawRes)]) -> PathBuf {
    let mut bytes = Vec::new();
    for (offset, raw) in fields {
        bytes.extend(offset.to_le_bytes());
        bytes.extend(raw.hash);
    }
    store
        .join("maps")
        .join(format!("{}.locale", hex(&sha256(&bytes))))
}

/// Keep the names from the source string table without changing any tag
/// variant or the raw bytes used for exact reassembly.
pub(crate) fn store_keys<R: Read + Seek>(
    store: &Path,
    globals: &LooseTag,
    src: &mut MapSource<'_, R>,
) -> Result<()> {
    let fields = fields(globals)?;
    if fields.is_empty() {
        return Ok(());
    }
    let mut names = BTreeMap::new();
    for &(offset, raw) in &fields {
        if (offset - INDEX).is_multiple_of(STRIDE) {
            for row in src.raw(raw)?.chunks_exact(8) {
                let id = u32_at(row, 0);
                if id == 0 || id == u32::MAX {
                    continue;
                }
                let name = StringId(id).resolve(src.strings())?.ok_or_else(|| {
                    Error::Invalid(format!("{}: unknown locale key {id:#x}", globals.key))
                })?;
                names.entry(id).or_insert_with(|| esc(name));
            }
        }
    }
    let mut text = String::new();
    for (id, name) in names {
        text.push_str(&format!("{id:08x}\t{name}\n"));
    }
    write_atomic(&keys_path(store, &fields), text.as_bytes())
}

/// In a fresh build, remap the keys of all languages and give every
/// descriptor a local file offset, even when its resources came from a
/// shared cache. Return the English pair so converted lists can append to
/// it without changing any existing `unic` ranges.
pub fn place(
    store: &Path,
    set: &mut TagSet,
    tags: &[LooseTag],
    src: &mut dyn TagSource,
) -> Result<Option<(RawId, RawId)>> {
    let Some(globals) = tags.iter().find(|t| {
        t.key.group.0 == *b"matg" && set.find(t.key.group, &t.key.path) == Some(set.globals)
    }) else {
        return Ok(None);
    };
    let fields = fields(globals)?;
    if fields.is_empty() {
        return Ok(None);
    }
    let path = keys_path(store, &fields);
    let fail = |why: &str| {
        Error::Invalid(format!(
            "{}: {why}, re-extract the globals with h2 tags extract",
            path.display()
        ))
    };
    let keys = std::fs::read_to_string(&path).map_err(|e| fail(&e.to_string()))?;
    let mut ids = BTreeMap::from([(0, 0), (u32::MAX, u32::MAX)]);
    for line in keys.lines() {
        let (old, name) = line
            .split_once('\t')
            .ok_or_else(|| fail("invalid locale row"))?;
        let old = u32::from_str_radix(old, 16).map_err(|_| fail("invalid locale key"))?;
        let name = unesc(name);
        if name.len() != StringId(old).length() || ids.contains_key(&old) {
            return Err(fail("invalid or duplicate locale key"));
        }
        ids.insert(old, set.intern(&name)?);
    }
    let mut english = [None; 2];
    for (offset, raw) in fields {
        let mut bytes = src.raw(raw)?;
        if (offset - INDEX).is_multiple_of(STRIDE) {
            for row in bytes.chunks_exact_mut(8) {
                let id = ids
                    .get(&u32_at(row, 0))
                    .ok_or_else(|| fail("missing locale key"))?;
                row[..4].copy_from_slice(&id.to_le_bytes());
            }
        }
        let Some(TagPayload::Built(block)) = set.tag(set.globals).map(|t| &t.payload) else {
            return Err(Error::Invalid("locale table requires built globals".into()));
        };
        let id = match block
            .fixups
            .iter()
            .find(|f| f.offset == offset)
            .map(|f| &f.kind)
        {
            Some(FixupKind::Raw(RawRef::Local(id))) => {
                let id = *id;
                set.raw[id.0].bytes = bytes;
                id
            }
            Some(FixupKind::Raw(RawRef::External { .. })) => {
                let id = set.add_raw(bytes, crate::build::RAW_ALIGN);
                let TagPayload::Built(block) = &mut set.tag_mut(set.globals).unwrap().payload
                else {
                    unreachable!()
                };
                block.fixups.retain(|f| f.offset != offset);
                block.raw(offset, RawRef::Local(id));
                id
            }
            _ => return Err(Error::Invalid(format!("no locale resource at {offset:#x}"))),
        };
        if offset == INDEX || offset == INDEX + 4 {
            english[((offset - INDEX) / 4) as usize] = Some(id);
        }
    }
    Ok(english[0].zip(english[1]))
}
