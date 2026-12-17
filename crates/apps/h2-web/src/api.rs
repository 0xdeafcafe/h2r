//! The web editor's command set (docs/apps/studio-web/web-editor.md, "One command
//! set"): a method name and JSON params in, a JSON result out, over a
//! [`WebDoc`]. The names, params and value forms are Studio's agent API's
//! (docs/apps/studio/agent-api/agent-api.md; `crates/apps/studio/src/app/tag_api.rs`), so
//! a script written against one reads the same against the other. A test
//! checks every name against `studio_proto::method`.
//!
//! A path names fields from the tag's root, `.`-separated; a block field
//! takes an element index: `parts[1].speed`. A field may also be named by
//! its offset in its element, `+0x14`.

use crate::doc::{Access, WebDoc};
use map::{FourCC, TagId};
use serde_json::{Value, json};
use std::sync::Arc;
use tags::registry::{Field, Kind, Layout};

/// The methods, by Studio's names.
pub mod method {
    pub const STATUS: &str = "session.status";
    pub const METHODS: &str = "session.methods";
    pub const TAG_LIST: &str = "tag.list";
    pub const TAG_DATA: &str = "tag.data";
    pub const TAG_ELEMENTS: &str = "tag.elements";
    pub const TAG_SET: &str = "tag.set";
    pub const DOC_UNDO: &str = "doc.undo";
    pub const DOC_REDO: &str = "doc.redo";
    pub const DOC_DIFF: &str = "doc.diff";
}

/// One method as `session.methods` lists it.
pub struct MethodDef {
    pub name: &'static str,
    pub summary: &'static str,
    pub params: &'static str,
    pub result: &'static str,
}

pub const METHODS: &[MethodDef] = &[
    MethodDef {
        name: method::METHODS,
        summary: "Every method with its params and result",
        params: "{}",
        result: r#"{"methods":"[{name,summary,params,result}]"}"#,
    },
    MethodDef {
        name: method::STATUS,
        summary: "The open map, its edits and whether undo and redo have a step",
        params: "{}",
        result: r#"{"map":"string|null","scenario":"string|null","tags":"integer","edited":"integer (tags)","patches":"integer","bytes":"integer","can_undo":"boolean","can_redo":"boolean"}"#,
    },
    MethodDef {
        name: method::TAG_LIST,
        summary: "The open map's tags, by group and a name substring",
        params: r#"{"group?":"string","name?":"string","limit?":"integer (default 200)"}"#,
        result: r#"{"total":"integer","tags":"[{id,group,name,size,access,edited}]"}"#,
    },
    MethodDef {
        name: method::TAG_DATA,
        summary: "The field rows of a tag or one block element: named rows, then unnamed, padding last. Each row has the tag.set path, the value now and in the file, whether it is editable (else read_only says why), and an enum's choices, a flag field's bits, a reference's groups or a list's count",
        params: r#"{"tag":"string|integer","path?":"string (block element, e.g. parts[0])","unnamed?":"boolean (default true)"}"#,
        result: r#"{"fields":"[{name,label,offset,type,size,value,file_value,edited,named,section,description,unit,editable,read_only,path,choices?,bits?,groups?,count?}]"}"#,
    },
    MethodDef {
        name: method::TAG_ELEMENTS,
        summary: "A list's elements with their paths; offset and limit page it",
        params: r#"{"tag":"string|integer","path":"string (a list, parts or parts[0].bones)","offset?":"integer","limit?":"integer (default 200)"}"#,
        result: r#"{"count":"integer","elements":"[{index,path}]","truncated":"boolean"}"#,
    },
    MethodDef {
        name: method::TAG_SET,
        summary: "Set a field by its path to the JSON tag.data shows for it: numbers or arrays, enum names, flag-name lists, strings the map has for string IDs, \"group:name\" or null for references, hex of the same length for data. One undo step",
        params: r#"{"tag":"string|integer","path":"string","value":"any"}"#,
        result: r#"{"path":"string","value":"any"}"#,
    },
    MethodDef {
        name: method::DOC_UNDO,
        summary: "Undo the last edit",
        params: "{}",
        result: r#"{"done":"boolean","can_undo":"boolean","can_redo":"boolean","log":"[string]"}"#,
    },
    MethodDef {
        name: method::DOC_REDO,
        summary: "Redo the last undone edit",
        params: "{}",
        result: r#"{"done":"boolean","can_undo":"boolean","can_redo":"boolean","log":"[string]"}"#,
    },
    MethodDef {
        name: method::DOC_DIFF,
        summary: "The edits as the save writes them: each changed run of metadata, and the tags they touch",
        params: "{}",
        result: r#"{"patches":"[{address,bytes}]","tags":"[{id,group,name}]"}"#,
    },
];

/// Why a structural field is shown only.
pub const STRUCTURAL: &str = "Set by the editor: a count, address or resource pointer, which by hand would corrupt the map.";
/// Bytes of a data reference a row shows at most.
pub const DATA: u32 = 256;

/// A request as the page sends it, `{"method": "...", "params": {...}}`.
pub fn call_text(doc: Option<&mut WebDoc>, text: &str) -> Result<Value, String> {
    let req: Value = serde_json::from_str(text).map_err(|e| format!("request: {e}"))?;
    let method = req.get("method").and_then(Value::as_str).ok_or("request: no method")?;
    let params = req.get("params").cloned().unwrap_or(Value::Null);
    call(doc, method, &params)
}

/// Run `method` with `params` on the open map (`None`: no map is open).
pub fn call(doc: Option<&mut WebDoc>, method: &str, params: &Value) -> Result<Value, String> {
    if method == method::METHODS {
        let list: Vec<Value> = METHODS
            .iter()
            .map(|m| json!({ "name": m.name, "summary": m.summary, "params": m.params, "result": m.result }))
            .collect();
        return Ok(json!({ "methods": list }));
    }
    let Some(doc) = doc else {
        if method == method::STATUS {
            return Ok(json!({
                "map": null, "scenario": null, "tags": 0, "edited": 0, "patches": 0, "bytes": 0,
                "can_undo": false, "can_redo": false,
            }));
        }
        return Err("no map is open".into());
    };
    let p = Params(params);
    match method {
        method::STATUS => Ok(status(doc)),
        method::TAG_LIST => tag_list(doc, &p),
        method::TAG_DATA => {
            let tag = p.tag(doc)?;
            let path = p.opt_str("path")?.unwrap_or_default();
            let unnamed = p.opt_bool("unnamed")?.unwrap_or(true);
            Ok(json!({ "fields": fields(doc, tag, path, unnamed)? }))
        }
        method::TAG_ELEMENTS => {
            let tag = p.tag(doc)?;
            let path = p.str("path")?;
            let offset = p.opt_u32("offset")?.unwrap_or(0);
            let limit = p.opt_u32("limit")?.unwrap_or(200);
            elements(doc, tag, path, offset, limit)
        }
        method::TAG_SET => {
            let tag = p.tag(doc)?;
            let path = p.str("path")?;
            let value = p.0.get("value").ok_or("value: missing")?;
            set(doc, tag, path, value)
        }
        method::DOC_UNDO => {
            let log: Vec<String> = doc.undo().into_iter().map(|l| format!("undid {l}")).collect();
            Ok(json!({ "done": !log.is_empty(), "can_undo": doc.can_undo(), "can_redo": doc.can_redo(), "log": log }))
        }
        method::DOC_REDO => {
            let log: Vec<String> = doc.redo().into_iter().map(|l| format!("redid {l}")).collect();
            Ok(json!({ "done": !log.is_empty(), "can_undo": doc.can_undo(), "can_redo": doc.can_redo(), "log": log }))
        }
        method::DOC_DIFF => Ok(diff(doc)),
        other => Err(format!("no method {other:?}; session.methods lists them")),
    }
}

/// The params object, read by name.
struct Params<'a>(&'a Value);

impl Params<'_> {
    fn str(&self, k: &str) -> Result<&str, String> {
        self.opt_str(k)?.ok_or_else(|| format!("{k}: missing"))
    }
    fn opt_str(&self, k: &str) -> Result<Option<&str>, String> {
        match self.0.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s)),
            Some(_) => Err(format!("{k}: a string")),
        }
    }
    fn opt_bool(&self, k: &str) -> Result<Option<bool>, String> {
        match self.0.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v.as_bool().map(Some).ok_or_else(|| format!("{k}: a boolean")),
        }
    }
    fn opt_u32(&self, k: &str) -> Result<Option<u32>, String> {
        match self.0.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .map(Some)
                .ok_or_else(|| format!("{k}: a whole number")),
        }
    }
    /// `tag`: a datum as a number or `0x...`, `group:name`, or a name.
    fn tag(&self, doc: &WebDoc) -> Result<TagId, String> {
        match self.0.get("tag") {
            Some(Value::Number(n)) => {
                let id = n.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or("tag: a datum")?;
                doc.tag(TagId(id)).map(|t| t.id).ok_or_else(|| format!("no tag {id:#010x}"))
            }
            Some(Value::String(s)) => doc.find(s).ok_or_else(|| format!("no tag {s:?} in this map")),
            _ => Err("tag: a datum, \"group:name\" or a name".into()),
        }
    }
}

fn group_text(g: FourCC) -> String {
    tags::defs::fourcc_text(g)
}

fn access_json(a: &Access) -> Value {
    match a {
        Access::Edit => json!("edit"),
        Access::Read(why) => json!({ "read_only": why }),
        Access::None(why) => json!({ "none": why }),
    }
}

fn status(doc: &WebDoc) -> Value {
    let patches = doc.patches();
    json!({
        "map": doc.name,
        "scenario": doc.scenario_path,
        "tags": doc.tags().len(),
        "edited": doc.tags().iter().filter(|t| doc.is_changed(t.id)).count(),
        "patches": patches.len(),
        "bytes": patches.iter().map(|(_, b)| b.len()).sum::<usize>(),
        "can_undo": doc.can_undo(),
        "can_redo": doc.can_redo(),
    })
}

fn tag_list(doc: &WebDoc, p: &Params) -> Result<Value, String> {
    let group = p.opt_str("group")?;
    let name = p.opt_str("name")?.map(str::to_ascii_lowercase);
    let limit = p.opt_u32("limit")?.unwrap_or(200) as usize;
    let hits: Vec<_> = doc
        .tags()
        .iter()
        .filter(|t| group.is_none_or(|g| group_text(t.group) == g))
        .filter(|t| name.as_deref().is_none_or(|n| t.name.to_ascii_lowercase().contains(n)))
        .collect();
    let tags: Vec<Value> = hits
        .iter()
        .take(limit)
        .map(|t| {
            json!({
                "id": format!("{:#010x}", t.id.0),
                "group": group_text(t.group),
                "name": t.name,
                "size": t.size,
                "access": access_json(&t.access),
                "edited": doc.is_changed(t.id),
            })
        })
        .collect();
    Ok(json!({ "total": hits.len(), "tags": tags }))
}

fn le(b: &[u8]) -> u64 {
    b.iter().rev().fold(0, |v, x| v << 8 | u64::from(*x))
}

fn sign(v: u64, bytes: usize) -> i64 {
    let shift = 64 - 8 * bytes as u32;
    ((v << shift) as i64) >> shift
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn parse_hex(s: &str) -> Option<Vec<u8>> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/// A tag reference's JSON: `"group:name"`, or null.
fn tag_json(doc: &WebDoc, id: u32) -> Value {
    match doc.tag(TagId(id)) {
        Some(t) => json!(format!("{}:{}", group_text(t.group), t.name)),
        None if id == u32::MAX => Value::Null,
        None => json!(format!("{id:#010x}")),
    }
}

/// One step of a path: a field name (or `+0x<offset>`) and an element
/// index for a block.
fn step(s: &str) -> Result<(&str, Option<u32>), String> {
    match s.strip_suffix(']').and_then(|s| s.split_once('[')) {
        Some((name, i)) => Ok((name, Some(i.parse().map_err(|_| format!("bad index in {s:?}"))?))),
        None => Ok((s, None)),
    }
}

fn find_field<'a>(l: &'a Layout, name: &str) -> Option<&'a Field> {
    if let Some(hex) = name.strip_prefix("+0x")
        && let Ok(o) = u32::from_str_radix(hex, 16)
    {
        return l.field_at(o);
    }
    l.fields.iter().find(|f| f.name == name)
}

/// The tag's root: its address and layout.
fn root(doc: &WebDoc, tag: TagId) -> Result<(u32, Arc<Layout>), String> {
    let t = doc.tag(tag).ok_or("no such tag")?;
    if let Access::None(why) = &t.access {
        return Err((*why).into());
    }
    let layout = doc
        .layout(tag)
        .cloned()
        .ok_or_else(|| doc.refusal(tag).unwrap_or(crate::doc::NO_LAYOUT).to_owned())?;
    Ok((t.address, layout))
}

/// One list step from the element at `at`: the element's address, its
/// layout and the step by name (`parts[1]`).
fn descend(doc: &WebDoc, at: u32, layout: &Layout, part: &str) -> Result<(u32, Arc<Layout>, String), String> {
    let (name, index) = step(part)?;
    let f = find_field(layout, name).ok_or_else(|| format!("no field {name:?} in {}", layout.name))?;
    let (Some(i), Kind::Block(child)) = (index, &f.kind) else {
        return Err(format!("{part}: an element path steps through lists by index"));
    };
    let (n, first) = doc.block(at + f.offset, child).ok_or("the list is outside the map's metadata")?;
    if i >= n {
        return Err(format!("{} has {n} elements, not {}", f.name, i + 1));
    }
    Ok((first + i * child.size, child.clone(), format!("{}[{i}]", f.name)))
}

/// The element at `path` (empty: the root): its address, its layout and
/// its path by field names.
pub fn element_at(doc: &WebDoc, tag: TagId, path: &str) -> Result<(u32, Arc<Layout>, String), String> {
    let (mut at, mut layout) = root(doc, tag)?;
    let mut named = Vec::new();
    if !path.is_empty() {
        for part in path.split('.') {
            let (a, l, n) = descend(doc, at, &layout, part)?;
            at = a;
            layout = l;
            named.push(n);
        }
    }
    Ok((at, layout, named.join(".")))
}

/// The field at `path`: its element's address, the field, and the path by
/// field names.
pub fn resolve(doc: &WebDoc, tag: TagId, path: &str) -> Result<(u32, Field, String), String> {
    let (parent, last) = path.rsplit_once('.').unwrap_or(("", path));
    if last.is_empty() {
        return Err("empty path".into());
    }
    let (at, layout, named) = element_at(doc, tag, parent)?;
    let (name, index) = step(last)?;
    if index.is_some() {
        return Err(format!("{path} is an element, not a field"));
    }
    let f = find_field(&layout, name).ok_or_else(|| format!("no field {name:?} in {}", layout.name))?.clone();
    let full = if named.is_empty() { f.name.clone() } else { format!("{named}.{}", f.name) };
    Ok((at, f, full))
}

/// A field's value as JSON from its bytes `b`, in the forms `tag.set`
/// takes back. A list shows its count; data shows its first [`DATA`]
/// bytes as hex.
pub fn value_of(doc: &WebDoc, f: &Field, b: &[u8]) -> Value {
    let many = |v: Vec<Value>| if v.len() == 1 { v.into_iter().next().unwrap() } else { Value::Array(v) };
    match &f.kind {
        Kind::Text { .. } => Value::String(tags::registry::text(b)),
        Kind::Int { bytes, signed, .. } => {
            let n = *bytes as usize;
            many(b.chunks(n).map(|c| if *signed { json!(sign(le(c), n)) } else { json!(le(c)) }).collect())
        }
        Kind::Float { .. } => many(b.chunks(4).map(|c| json!(f32::from_bits(le(c) as u32))).collect()),
        Kind::Enum { values, .. } => {
            let v = le(b);
            values.get(v as usize).map_or_else(|| json!(v), |s| json!(s))
        }
        Kind::Flags { bits, .. } => {
            let v = le(b);
            Value::Array(
                (0..8 * b.len())
                    .filter(|i| v >> i & 1 == 1)
                    .map(|i| match bits.get(i).filter(|s| !s.is_empty() && s.as_str() != "_") {
                        Some(s) => json!(s),
                        None => json!(format!("bit{i}")),
                    })
                    .collect(),
            )
        }
        Kind::StringId => {
            let v = le(b) as u32;
            match doc.string(v) {
                Some(s) => json!(s),
                None if v == u32::MAX => Value::Null,
                None => json!(format!("{v:#010x}")),
            }
        }
        Kind::TagRef { .. } => tag_json(doc, le(&b[4..8]) as u32),
        Kind::Datum { .. } => tag_json(doc, le(b) as u32),
        Kind::Block(_) => json!(le(&b[..4])),
        Kind::Data => {
            let (n, start) = (le(&b[..4]) as u32, le(&b[4..8]) as u32);
            match doc.read(start, n.min(DATA)) {
                Some(d) if n > 0 => json!(hex(&d)),
                _ => json!(""),
            }
        }
        Kind::Raw | Kind::RawSize { .. } | Kind::Word | Kind::Unknown { .. } => json!(le(b)),
        Kind::Bsp => json!(hex(b)),
        Kind::Pad { .. } => Value::Null,
    }
}

/// Why a field is shown and not set, if it is.
fn field_refusal(doc: &WebDoc, tag: TagId, f: &Field) -> Option<&'static str> {
    if f.reserved {
        return f.storage_refusal();
    }
    if let Some(why) = doc.refusal(tag) {
        return Some(why);
    }
    match f.kind {
        Kind::Pad { .. } => Some("padding: zero, and read by nothing found"),
        // A data field's bytes are set in place, at their length; the
        // length and address stay the editor's (`encode`'s `Kind::Data`).
        Kind::Data => None,
        ref k if k.is_structural() => Some(STRUCTURAL),
        _ => None,
    }
}

/// One row of [`fields`].
fn row(doc: &WebDoc, tag: TagId, at: u32, f: &Field, prefix: &str) -> Value {
    let address = at + f.offset;
    let width = f.kind.width();
    let now = doc.read(address, width);
    let file = doc.read_source(address, width);
    let value = now.as_deref().map_or(Value::Null, |b| value_of(doc, f, b));
    let file_value = file.as_deref().map_or(Value::Null, |b| value_of(doc, f, b));
    let read_only = field_refusal(doc, tag, f);
    let mut r = json!({
        "name": f.name,
        "label": f.label.clone().unwrap_or_else(|| f.name.replace('_', " ")),
        "offset": f.offset,
        "type": f.kind.label(),
        "size": width,
        "value": value,
        "file_value": file_value,
        "edited": now != file,
        "named": f.named,
        "section": f.section,
        "description": f.doc,
        "unit": f.unit.map(|u| u.word()),
        "editable": read_only.is_none(),
        "read_only": read_only,
        "path": format!("{prefix}{}", f.name),
    });
    match &f.kind {
        Kind::Enum { values, .. } => {
            r["choices"] = json!(values.iter().enumerate().map(|(i, v)| json!({ "value": i, "name": v })).collect::<Vec<_>>());
        }
        Kind::Flags { bytes, bits } => {
            let named: Vec<Value> = bits
                .iter()
                .enumerate()
                .take(8 * *bytes as usize)
                .filter(|(_, b)| !b.is_empty() && b.as_str() != "_")
                .map(|(i, b)| json!({ "bit": i, "name": b }))
                .collect();
            r["bits"] = json!(named);
        }
        Kind::TagRef { groups } | Kind::Datum { groups } => {
            r["groups"] = json!(groups.iter().map(|g| group_text(*g)).collect::<Vec<_>>());
        }
        Kind::Block(child) => {
            r["count"] = json!(doc.block(address, child).map_or(0, |(n, _)| n));
        }
        Kind::Data => {
            r["count"] = json!(doc.pair(address).map_or(0, |(n, _)| n));
        }
        _ => {}
    }
    r
}

/// The rows of the element at `path`: named fields in order, then the
/// unnamed ones (left out when `unnamed` is false), padding last.
pub fn fields(doc: &WebDoc, tag: TagId, path: &str, unnamed: bool) -> Result<Vec<Value>, String> {
    let (at, layout, named) = element_at(doc, tag, path)?;
    let prefix = if named.is_empty() { String::new() } else { format!("{named}.") };
    let is_pad = |f: &&Field| matches!(f.kind, Kind::Pad { .. });
    let mut out: Vec<Value> = layout.fields.iter().filter(|f| f.named).map(|f| row(doc, tag, at, f, &prefix)).collect();
    if unnamed {
        let rest = layout.fields.iter().filter(|f| !f.named);
        out.extend(rest.clone().filter(|f| !is_pad(f)).map(|f| row(doc, tag, at, f, &prefix)));
        out.extend(rest.filter(is_pad).map(|f| row(doc, tag, at, f, &prefix)));
    }
    Ok(out)
}

/// The elements of the list at `path`.
pub fn elements(doc: &WebDoc, tag: TagId, path: &str, offset: u32, limit: u32) -> Result<Value, String> {
    let (at, f, named) = resolve(doc, tag, path)?;
    let Kind::Block(child) = &f.kind else {
        return Err(format!("{} is not a list", f.name));
    };
    let (n, _) = doc.block(at + f.offset, child).ok_or("the list is outside the map's metadata")?;
    let end = n.min(offset.saturating_add(limit));
    let list: Vec<Value> =
        (offset.min(end)..end).map(|i| json!({ "index": i, "path": format!("{named}[{i}]") })).collect();
    Ok(json!({ "count": n, "elements": list, "truncated": end < n }))
}

/// The address and bytes that set field `f` at `a` to `v`.
fn encode(doc: &WebDoc, f: &Field, a: u32, v: &Value) -> Result<(u32, Vec<u8>), String> {
    let w = f.kind.width();
    let nums = |n: usize| -> Result<Vec<f64>, String> {
        let list: Vec<&Value> = match v {
            Value::Array(a) => a.iter().collect(),
            x => vec![x],
        };
        if list.len() != n {
            return Err(format!("{}: {n} numbers wanted", f.name));
        }
        list.iter().map(|x| x.as_f64().ok_or_else(|| format!("{}: {x} is not a number", f.name))).collect()
    };
    let bytes: Vec<u8> = match &f.kind {
        Kind::Text { len } => {
            let text = v.as_str().ok_or_else(|| format!("{}: text wanted", f.name))?;
            tags::registry::text_bytes(text, *len).map_err(|why| format!("{}: {why}", f.name))?
        }
        Kind::Int { bytes, signed, count } => {
            let n = *bytes as usize;
            let mut out = Vec::new();
            for x in nums(*count as usize)? {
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
        Kind::Float { count, .. } => nums(*count as usize)?.into_iter().flat_map(|x| (x as f32).to_le_bytes()).collect(),
        Kind::Enum { bytes, values } => {
            let i = match v {
                Value::String(s) => {
                    values.iter().position(|x| x == s).ok_or_else(|| format!("{}: no value {s:?}", f.name))? as u64
                }
                x => x.as_u64().ok_or_else(|| format!("{}: a name or a number", f.name))?,
            };
            if i >> (u32::from(*bytes) * 8) != 0 {
                return Err(format!("{}: {i} does not fit {bytes} bytes", f.name));
            }
            i.to_le_bytes()[..*bytes as usize].to_vec()
        }
        Kind::Flags { bytes, bits } => {
            let list = v.as_array().ok_or_else(|| format!("{}: a list of flag names", f.name))?;
            let mut m = 0u64;
            for x in list {
                let s = x.as_str().unwrap_or_default();
                let bit = bits
                    .iter()
                    .position(|b| !b.is_empty() && b != "_" && b == s)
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
                None => {
                    return Err(format!(
                        "{}: the map has no string {s:?}, and the web editor does not add strings",
                        f.name
                    ));
                }
            },
            _ => return Err(format!("{}: a string or null", f.name)),
        },
        Kind::TagRef { groups } | Kind::Datum { groups } => {
            let (g, id) = match v {
                Value::Null => (None, u32::MAX),
                Value::String(s) => {
                    let to = doc.find(s).and_then(|id| doc.tag(id)).ok_or_else(|| format!("no tag {s:?} in this map"))?;
                    if !doc.fits(to.group, groups) {
                        return Err(format!("{}: {s} is not of an allowed group", f.name));
                    }
                    (Some(to.group), to.id.0)
                }
                _ => return Err(format!("{}: \"group:name\" or null", f.name)),
            };
            if matches!(f.kind, Kind::TagRef { .. }) {
                let old = doc.read(a, 4).ok_or("unreadable")?;
                let mut out = g.map_or(old, |g| g.as_u32().to_le_bytes().to_vec());
                out.extend_from_slice(&id.to_le_bytes());
                out
            } else {
                id.to_le_bytes().to_vec()
            }
        }
        Kind::Data => {
            let (n, start) = doc.pair(a).ok_or("unreadable")?;
            let new = v.as_str().and_then(parse_hex).ok_or_else(|| format!("{}: hex bytes", f.name))?;
            if new.len() != n as usize {
                return Err(format!("{}: {n} bytes wanted (data keeps its length)", f.name));
            }
            return Ok((start, new));
        }
        Kind::Word | Kind::Unknown { .. } => {
            let x = v.as_u64().ok_or_else(|| format!("{}: an unsigned integer", f.name))?;
            if w < 8 && x >> (8 * w) != 0 {
                return Err(format!("{}: {x} does not fit {w} bytes", f.name));
            }
            x.to_le_bytes()[..w as usize].to_vec()
        }
        k => return Err(format!("{} ({}) is structural. {STRUCTURAL}", f.name, k.label())),
    };
    Ok((a, bytes))
}

/// `tag.set`: the field at `path` to `v`, as one undo step.
pub fn set(doc: &mut WebDoc, tag: TagId, path: &str, v: &Value) -> Result<Value, String> {
    let (at, f, full) = resolve(doc, tag, path)?;
    if let Some(why) = field_refusal(doc, tag, &f) {
        return Err(format!("{full}: {why}"));
    }
    let a = at + f.offset;
    let (address, bytes) = encode(doc, &f, a, v)?;
    doc.write(tag, address, &bytes, &full)?;
    let now = doc.read(a, f.kind.width()).ok_or("unreadable")?;
    Ok(json!({ "path": full, "value": value_of(doc, &f, &now) }))
}

fn diff(doc: &WebDoc) -> Value {
    let patches: Vec<Value> = doc
        .patches()
        .iter()
        .map(|(a, b)| json!({ "address": format!("{a:#010x}"), "bytes": hex(b) }))
        .collect();
    let tags: Vec<Value> = doc
        .tags()
        .iter()
        .filter(|t| doc.is_changed(t.id))
        .map(|t| json!({ "id": format!("{:#010x}", t.id.0), "group": group_text(t.group), "name": t.name }))
        .collect();
    json!({ "patches": patches, "tags": tags })
}

#[cfg(test)]
pub(crate) mod tests;
