//! The commands of the tag editor as plain functions over a [`TagDoc`], for
//! scripts and the studio's agent API: built from a field path and a JSON
//! value. What reads the fields, and what a path is, is
//! `crates/tools/tag-document`'s `tag_api`, all of it named here too.
//! Nothing here draws.
//!
//! The commands are [`TagAction`]s: run them with
//! `app.dispatch(Action::Tag(..))`, which applies them as undo steps and
//! hands the patches to the session that saves them.
use serde_json::{Value, json};

use map::{FourCC, TagId};
use tags::registry::{Field, Kind, Layout};

pub use ::tag_document::tag_api::*;

use super::tag_doc::{Access, BlockOp, TagAction, TagDoc, TagWrite};

/// The placement `target` names by its `block` and `index`, if the open level
/// has it.
pub fn placement_at(app: &crate::App, target: &Value) -> Option<(scenario_edit::BlockKind, usize)> {
    let block = target["block"].as_str()?;
    let index = usize::try_from(target["index"].as_u64()?).ok()?;
    let kind = scenario_edit::layout::BLOCKS.iter().map(|def| def.kind).find(|kind| block_name(*kind) == block)?;
    (index < app.session.scenario()?.block(kind).len()).then_some((kind, index))
}

/// The command that sets the field at `path` to `v` (the JSON
/// [`read_tag`] gives for it): numbers or arrays of them, enum names or
/// values, flag-name lists, printable ASCII for fixed text, strings the map has for string IDs,
/// `"group:name"` or null for tag references, hex for data of the same
/// length; for a colour field also `"#aarrggbb"` or `{rgba, intensity?}`.
pub fn set_field(doc: &TagDoc, tag: TagId, path: &str, v: &Value) -> Result<TagAction, String> {
    if !path.ends_with(super::field_addr::FieldPath::DATA)
        && let Some(why) = resolve(doc, tag, path)?.2.storage_refusal()
    {
        return Err(why.to_owned());
    }
    set_kept(doc, tag, path, v)
}

/// [`set_field`] for a line a package keeps, which may say the reserved
/// storage of an element it adds: a copy's is its source's.
pub(super) fn set_kept(doc: &TagDoc, tag: TagId, path: &str, v: &Value) -> Result<TagAction, String> {
    // `<field>#data`: the payload of a data reference, hex, at any length
    // (a curve): one resize step, as the curve editor writes it.
    if let Some(field) = path.strip_suffix(super::field_addr::FieldPath::DATA) {
        let (at, layout, f) = resolve(doc, tag, field)?;
        if !matches!(f.kind, Kind::Data) {
            return Err(format!("{field}: only a data reference has a #data payload"));
        }
        let bytes = v
            .as_str()
            .and_then(crate::fields::parse_hex)
            .ok_or_else(|| format!("{}: hex bytes", f.name))?;
        return Ok(TagAction::ResizeData {
            tag,
            element: at,
            layout,
            field: f.offset,
            bytes,
            label: f.name.clone(),
        });
    }
    let (at, _, f) = resolve(doc, tag, path)?;
    let a = at + f.offset;
    let w = f.kind.width();
    // A colour field also takes "#aarrggbb" or {rgba, intensity?}
    // (fields::colour), converted to its stored form.
    if let Some(form) = crate::fields::colour::form(&f) {
        let old = doc.read(tag, a, w).ok_or("unreadable")?;
        if let Some(bytes) = crate::fields::colour::from_json(form, v, &old)
            .map_err(|e| format!("{}: {e}", f.name))?
        {
            return Ok(TagAction::Write(TagWrite {
                tag,
                address: a,
                bytes,
                label: f.name.clone(),
                merge: None,
            }));
        }
    }
    let nums = |n: usize| -> Result<Vec<f64>, String> {
        let list: Vec<&Value> = match v {
            Value::Array(a) => a.iter().collect(),
            x => vec![x],
        };
        if list.len() != n {
            return Err(format!("{}: {n} numbers wanted", f.name));
        }
        list.iter()
            .map(|x| {
                x.as_f64()
                    .ok_or_else(|| format!("{}: {x} is not a number", f.name))
            })
            .collect()
    };
    let lookup = |text: &str| -> Result<(FourCC, u32), String> {
        find_tag(doc, text)
            .and_then(|id| doc.tag(id))
            .map(|t| (t.group, t.id.0))
            .ok_or_else(|| format!("no tag {text:?} in this scenario"))
    };
    let bytes: Vec<u8> = match &f.kind {
        Kind::Text { len } => {
            let text = v.as_str().ok_or_else(|| format!("{}: text wanted", f.name))?;
            tags::registry::text_bytes(text, *len).map_err(|why| format!("{}: {why}", f.name))?
        }
        Kind::Int {
            bytes,
            signed,
            count,
        } => {
            let n = *bytes as usize;
            let mut out = Vec::new();
            for x in nums(*count as usize)? {
                // A whole number field refuses a fraction rather than
                // dropping it (the row's integer box does the same).
                if x.fract() != 0.0 {
                    return Err(format!("{}: {x} is not a whole number", f.name));
                }
                let x = x as i64;
                let (lo, hi) = if *signed {
                    (-(1i64 << (8 * n - 1)), (1i64 << (8 * n - 1)) - 1)
                } else {
                    (0, (1i64 << (8 * n)) - 1)
                };
                if !(lo..=hi).contains(&x) {
                    return Err(format!("{}: {x} is out of range", f.name));
                }
                out.extend_from_slice(&x.to_le_bytes()[..n]);
            }
            out
        }
        Kind::Float { count, .. } => nums(*count as usize)?
            .into_iter()
            .flat_map(|x| (x as f32).to_le_bytes())
            .collect(),
        Kind::Enum { bytes, values } => {
            let i = match v {
                Value::String(s) => values
                    .iter()
                    .position(|x| x == s)
                    .ok_or_else(|| format!("{}: no value {s:?}", f.name))?
                    as u64,
                x => x
                    .as_u64()
                    .ok_or_else(|| format!("{}: a name or a number", f.name))?,
            };
            if i >> (u32::from(*bytes) * 8) != 0 {
                return Err(format!("{}: {i} does not fit {bytes} bytes", f.name));
            }
            i.to_le_bytes()[..*bytes as usize].to_vec()
        }
        Kind::Flags { bytes, bits } => {
            let list = v
                .as_array()
                .ok_or_else(|| format!("{}: a list of flag names", f.name))?;
            let mut m = 0u64;
            for x in list {
                let s = x.as_str().unwrap_or_default();
                let bit = bits
                    .iter()
                    .position(|b| b == s)
                    .or_else(|| s.strip_prefix("bit").and_then(|n| n.parse().ok()))
                    .filter(|b| *b < 8 * *bytes as usize)
                    .ok_or_else(|| format!("{}: no flag {x}", f.name))?;
                m |= 1 << bit;
            }
            m.to_le_bytes()[..*bytes as usize].to_vec()
        }
        Kind::StringId => match v {
            Value::Null => u32::MAX.to_le_bytes().to_vec(),
            Value::String(s) => match doc.string_id(s) {
                Some(id) => id.to_le_bytes().to_vec(),
                // A string the map lacks: added with the write.
                None => {
                    return Ok(TagAction::SetString {
                        tag,
                        address: a,
                        text: s.clone(),
                        label: f.name.clone(),
                    });
                }
            },
            _ => return Err(format!("{}: a string or null", f.name)),
        },
        Kind::TagRef { groups } | Kind::Datum { groups } => {
            let (g, id) = match v {
                Value::Null => (None, u32::MAX),
                Value::String(s) => {
                    let (g, id) = lookup(s)?;
                    if !doc.fits(g, groups) {
                        return Err(format!("{}: {s} is not of an allowed group", f.name));
                    }
                    if let Some(why) = doc.naming_refusal(tag, TagId(id)) {
                        return Err(format!("{}: {why}", f.name));
                    }
                    (Some(g), id)
                }
                _ => return Err(format!("{}: \"group:name\" or null", f.name)),
            };
            if matches!(f.kind, Kind::TagRef { .. }) {
                let old = doc.read(tag, a, 4).ok_or("unreadable")?;
                let mut out = g.map_or(old.clone(), |g| g.as_u32().to_le_bytes().to_vec());
                out.extend_from_slice(&id.to_le_bytes());
                out
            } else {
                id.to_le_bytes().to_vec()
            }
        }
        Kind::Data => {
            let (n, start) = doc.pair(tag, a).ok_or("unreadable")?;
            let new = v
                .as_str()
                .and_then(crate::fields::parse_hex)
                .ok_or_else(|| format!("{}: hex bytes", f.name))?;
            if new.len() != n as usize {
                return Err(format!(
                    "{}: {n} bytes wanted (data keeps its length)",
                    f.name
                ));
            }
            return Ok(TagAction::Write(TagWrite {
                tag,
                address: start,
                bytes: new,
                label: f.name.clone(),
                merge: None,
            }));
        }
        Kind::Word | Kind::Unknown { .. } => {
            let x = v
                .as_u64()
                .ok_or_else(|| format!("{}: an unsigned integer", f.name))?;
            if w < 8 && x >> (8 * w) != 0 {
                return Err(format!("{}: {x} does not fit {w} bytes", f.name));
            }
            x.to_le_bytes()[..w as usize].to_vec()
        }
        k => {
            return Err(format!(
                "{} ({}) is structural. {}",
                f.name,
                k.label(),
                super::tag_doc::STRUCTURAL
            ));
        }
    };
    Ok(TagAction::Write(TagWrite {
        tag,
        address: a,
        bytes,
        label: f.name.clone(),
        merge: None,
    }))
}

/// Strings [`string_choices`] lists when no limit is asked.
pub const STRINGS: usize = 50;

/// What a string ID field can take, for `tag.choices`: the map's strings
/// (and those added) matching `query`, best first ([`TagDoc::string_matches`]),
/// and what setting the text exactly as typed would do:
/// `{strings: [{text, value, added, close}], total, truncated, exact, new}`.
/// `exact` is the value of the text as typed, or null; `new` is null when
/// the text is a string the map has (or is empty), else `{text, value}`
/// when `tag.set` would add it or `{text, refused}` with why it cannot.
/// `close` marks a near miss of the text (another case or separator, or
/// one letter off), listed first: likely what was meant.
pub fn string_choices(doc: &TagDoc, query: &str, limit: Option<usize>) -> Value {
    let found = doc.string_matches(query, limit.unwrap_or(STRINGS));
    let listed: Vec<Value> = found
        .matches
        .iter()
        .map(|m| {
            json!({
                "text": m.text,
                "value": format!("{:#010x}", m.value),
                "added": m.added,
                "close": m.close,
            })
        })
        .collect();
    let new = if found.exact.is_some() || query.is_empty() {
        Value::Null
    } else {
        match doc.check_new_string(query) {
            Ok(v) => json!({ "text": query, "value": format!("{v:#010x}") }),
            Err(why) => json!({ "text": query, "refused": why }),
        }
    };
    json!({
        "strings": listed,
        "total": found.total,
        "truncated": found.matches.len() < found.total,
        "exact": found.exact.map(|v| format!("{v:#010x}")),
        "new": new,
    })
}

/// The command that changes the block at `path` (a block field).
pub fn block(doc: &TagDoc, tag: TagId, path: &str, op: BlockOp) -> Result<TagAction, String> {
    let (at, _, f) = resolve(doc, tag, path)?;
    let Kind::Block(child) = &f.kind else {
        return Err(format!("{} is not a block", f.name));
    };
    let pair = at + f.offset;
    if let Some(why) = doc.block_refusal(tag, pair, child, &op) {
        return Err(why.into());
    }
    Ok(TagAction::Block {
        tag,
        pair,
        layout: child.clone(),
        op,
    })
}

/// The command that puts the field at `path` back to its value in the
/// loaded file; none when it has that value. The value is the one its
/// own element had there, wherever list inserts and removals since have
/// moved the element (`TagDoc::element_origin`); an element the edits
/// made has none, and is refused with that reason. A list or data is put
/// back by its elements or its bytes, not as one value.
pub fn reset(doc: &TagDoc, tag: TagId, path: &str) -> Result<Option<TagAction>, String> {
    reset_to(doc, tag, path, false)
}

/// The row button, menu and keyboard share the same structural and access checks.
pub fn reset_to(doc: &TagDoc, tag: TagId, path: &str, disc: bool) -> Result<Option<TagAction>, String> {
    if let Some(why) = doc.refusal(tag) {
        return Err(why.into());
    }
    let (at, _, f) = resolve(doc, tag, path)?;
    if let Some(why) = f.storage_refusal() {
        return Err(why.to_owned());
    }
    if matches!(f.kind, Kind::Block(_) | Kind::Data) {
        return Err(format!(
            "{}: a list or data is put back by its elements or bytes",
            f.name
        ));
    }
    let a = at + f.offset;
    let w = f.kind.width();
    let file = if disc {
        crate::fields::row::disc_bytes(doc, tag, at, &f).ok_or("No disc value for this field")?
    } else {
        doc.read_origin(tag, at, f.offset, w)?.ok_or("No saved value for this field")?.to_vec()
    };
    if doc.read(tag, a, w).as_deref() == Some(file.as_slice()) {
        return Ok(None);
    }
    Ok(Some(TagAction::Write(TagWrite {
        tag,
        address: a,
        bytes: file,
        label: format!("Reset {}", f.name),
        merge: None,
    })))
}

/// The bytes of the element (the root, `parts[1]`) or the field at
/// `path`: `{address, size, hex, file_hex, spans: [{offset, size, name,
/// named}]}`, the spans being the element's fields in offset order (they
/// tile it) or the one field, at offsets from `address`. `file_hex` is
/// the loaded file's bytes, null for a tag the file does not have.
pub fn bytes_of(doc: &TagDoc, tag: TagId, path: &str) -> Result<Value, String> {
    let span = |f: &Field, offset: u32| {
        json!({
            "offset": offset,
            "size": f.kind.width(),
            "name": f.name,
            "named": f.named,
        })
    };
    let (address, size, spans) = match field_element(doc, tag, path) {
        Ok((at, l)) => {
            let spans: Vec<Value> = l.fields.iter().map(|f| span(f, f.offset)).collect();
            (at, l.size, spans)
        }
        Err(e) if path.is_empty() || path.ends_with(']') => return Err(e),
        Err(_) => {
            let (at, _, f) = resolve(doc, tag, path)?;
            (at + f.offset, f.kind.width(), vec![span(&f, 0)])
        }
    };
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let now = doc
        .read(tag, address, size)
        .ok_or("outside the tag's address space")?;
    let file = doc.read_source(tag, address, size);
    Ok(json!({
        "address": address,
        "size": size,
        "hex": hex(&now),
        "file_hex": file.map(hex),
        "spans": spans,
    }))
}

/// Data references and raw pointers [`resources`] lists at most.
pub const RESOURCES: usize = 4096;

/// A tag's data references and raw-resource pointers, each with its path
/// from the root (as [`set_field`] takes it): `{data: [{path, size,
/// address}], raw: [{path, file, offset, size}], truncated}`. A pointer's
/// size is the element's `RawSize` field for it, when it has one; `file`
/// is the map it selects (`local`, `mainmenu`, `shared`,
/// `single_player_shared`). Empty and none pointers are left out.
pub fn resources(doc: &TagDoc, tag: TagId) -> Result<Value, String> {
    let t = doc.tag(tag).ok_or("no such tag")?;
    if let Access::None(why) = &t.access {
        return Err((*why).to_owned());
    }
    let layout = doc.layout(tag).ok_or("no layout for this group")?.clone();
    let mut data = Vec::new();
    let mut raw = Vec::new();
    walk_resources(doc, tag, t.address, &layout, "", &mut data, &mut raw, 0);
    let truncated = data.len() + raw.len() >= RESOURCES;
    Ok(json!({ "data": data, "raw": raw, "truncated": truncated }))
}

fn walk_resources(
    doc: &TagDoc,
    tag: TagId,
    at: u32,
    l: &Layout,
    prefix: &str,
    data: &mut Vec<Value>,
    raw: &mut Vec<Value>,
    depth: usize,
) {
    if depth > 16 {
        return;
    }
    for f in &l.fields {
        if data.len() + raw.len() >= RESOURCES {
            return;
        }
        let path = if prefix.is_empty() {
            f.name.clone()
        } else {
            format!("{prefix}.{}", f.name)
        };
        let a = at + f.offset;
        match &f.kind {
            Kind::Data => {
                if let Some((n, start)) = doc.pair(tag, a)
                    && n > 0
                {
                    data.push(json!({
                        "path": path,
                        "size": n,
                        "address": format!("{start:#010x}"),
                    }));
                }
            }
            Kind::Raw => {
                let Some(b) = doc.read(tag, a, 4) else {
                    continue;
                };
                let v = le(&b) as u32;
                let Some(p) = map::RawPointer::decode(v).filter(|_| v != 0) else {
                    continue;
                };
                let size = l
                    .fields
                    .iter()
                    .find(|g| matches!(g.kind, Kind::RawSize { of } if of == f.offset))
                    .and_then(|g| doc.read(tag, at + g.offset, 4))
                    .map(|b| le(&b));
                raw.push(json!({
                    "path": path,
                    "file": editor_core::tag_bundle::file_name(p.file),
                    "offset": p.offset,
                    "size": size,
                }));
            }
            Kind::Block(child) => {
                let Some((n, start)) = doc.block(tag, a, child) else {
                    continue;
                };
                for i in 0..n {
                    let e = format!("{path}[{i}]");
                    walk_resources(
                        doc,
                        tag,
                        start + i * child.size,
                        child,
                        &e,
                        data,
                        raw,
                        depth + 1,
                    );
                    if data.len() + raw.len() >= RESOURCES {
                        return;
                    }
                }
            }
            _ => {}
        }
    }
}
