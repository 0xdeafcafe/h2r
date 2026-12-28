//! The tag editor's fields as plain functions over a [`TagDoc`], for
//! scripts, Studio's agent API and what searches a level: a tag's fields as
//! JSON with their names, and the place a field path names. Nothing here
//! draws, and nothing writes: the commands built from a path and a value
//! are Studio's (`app/tag_api.rs`).
//!
//! A path names fields from the tag's root, `.`-separated; a block field
//! takes an element index: `parts[1].speed`. A field may also be named by
//! its offset in its element, `+0x14` (unnamed fields are labelled so).
use serde_json::{Value, json};
use std::sync::Arc;

use map::{FourCC, TagId};
use tags::registry::{Field, Kind, Layout};

use super::tag_doc::{Access, TagDoc};

mod names;
pub use names::{
    authored_name, block_name, display_name, element_name, path_leaf, path_name, placement_label, placement_name, reference_target,
};

mod chain;
pub use chain::{Chain, DEFAULT_DEPTH, Link, MAX_DEPTH, Node, References, chain, placement_root};
mod uses;
pub use uses::{Index as UsesIndex, Used, UsedPlacement, Uses, build as build_uses_index, uses};

/// Elements of a block [`read_tag`] lists at most.
pub const ELEMENTS: u32 = 64;
/// Bytes of a data reference [`read_tag`] shows at most.
pub const DATA: u32 = 4096;

/// Little-endian bytes as a number.
pub fn le(b: &[u8]) -> u64 {
    b.iter().rev().fold(0, |v, x| v << 8 | u64::from(*x))
}

fn sign(v: u64, bytes: usize) -> i64 {
    let shift = 64 - 8 * bytes as u32;
    ((v << shift) as i64) >> shift
}

/// A tag reference's JSON: `"group:name"`, or null.
fn tag_json(doc: &TagDoc, id: u32) -> Value {
    match doc.tag(TagId(id)) {
        Some(t) => json!(format!("{}:{}", tags::defs::fourcc_text(t.group), t.name)),
        None if id == u32::MAX => Value::Null,
        None => json!(format!("{id:#010x}")),
    }
}

/// The tag's fields as JSON: `{id, group, name, access, fields}`, every
/// field by its label (blocks as arrays of elements, at most [`ELEMENTS`];
/// fixed text as one string, data as hex, at most [`DATA`] bytes).
pub fn read_tag(doc: &TagDoc, tag: TagId) -> Result<Value, String> {
    let t = doc.tag(tag).ok_or("no such tag")?;
    let access = match &t.access {
        Access::Edit => json!("edit"),
        Access::Read(why) => json!({ "read_only": why }),
        Access::None(why) => json!({ "none": why }),
    };
    let fields = match (&t.access, doc.layout(tag)) {
        (Access::None(_), _) | (_, None) => Value::Null,
        (_, Some(l)) => element(doc, tag, t.address, l),
    };
    Ok(json!({
        "id": format!("{:#010x}", tag.0),
        "group": tags::defs::fourcc_text(t.group),
        "name": t.name,
        "display_name": display_name(doc, tag),
        "access": access,
        "edited": doc.is_changed(tag),
        "fields": fields,
    }))
}

fn element(doc: &TagDoc, tag: TagId, at: u32, l: &Layout) -> Value {
    let mut out = serde_json::Map::new();
    for f in &l.fields {
        if matches!(f.kind, Kind::Pad { .. }) {
            continue;
        }
        // Keyed by the path step that names the field: two fields sharing a
        // name are their offsets, so neither hides the other.
        out.insert(step_name(l, f), value(doc, tag, at, f));
    }
    Value::Object(out)
}

/// One field's value as JSON.
pub fn value(doc: &TagDoc, tag: TagId, at: u32, f: &Field) -> Value {
    match doc.read(tag, at + f.offset, f.kind.width()) {
        Some(b) => value_of(doc, tag, at, f, &b),
        None => Value::Null,
    }
}

/// A field's value as JSON from its bytes `b` (the edited bytes, or the
/// file's for `file_value`). Blocks and data follow their pair in the
/// edited tag.
pub fn value_of(doc: &TagDoc, tag: TagId, at: u32, f: &Field, b: &[u8]) -> Value {
    let a = at + f.offset;
    let many = |v: Vec<Value>| {
        if v.len() == 1 {
            v.into_iter().next().unwrap()
        } else {
            Value::Array(v)
        }
    };
    match &f.kind {
        Kind::Text { .. } => Value::String(tags::registry::text(b)),
        Kind::Int { bytes, signed, .. } => {
            let n = *bytes as usize;
            many(
                b.chunks(n)
                    .map(|c| {
                        if *signed {
                            json!(sign(le(c), n))
                        } else {
                            json!(le(c))
                        }
                    })
                    .collect(),
            )
        }
        Kind::Float { .. } => many(
            b.chunks(4)
                .map(|c| json!(f32::from_bits(le(c) as u32)))
                .collect(),
        ),
        Kind::Enum { values, .. } => {
            let v = le(b);
            values
                .get(v as usize)
                .map_or_else(|| json!(v), |s| json!(s))
        }
        Kind::Flags { bits, .. } => {
            let v = le(b);
            Value::Array(
                (0..8 * b.len())
                    .filter(|i| v >> i & 1 == 1)
                    .map(|i| match bits.get(i).filter(|s| s.as_str() != "_") {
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
        Kind::TagRef { .. } => tag_json(doc, le(&b[4..]) as u32),
        Kind::Datum { .. } => tag_json(doc, le(b) as u32),
        Kind::Block(child) => match doc.block(tag, a, child) {
            Some((n, start)) => Value::Array(
                (0..n.min(ELEMENTS))
                    .map(|i| element(doc, tag, start + i * child.size, child))
                    .collect(),
            ),
            None => Value::Null,
        },
        Kind::Data => {
            let (n, start) = (le(&b[..4]) as u32, le(&b[4..]) as u32);
            match doc.read(tag, start, n.min(DATA)) {
                Some(d) if n > 0 => json!(crate::fields::hex(&d)),
                _ => json!(""),
            }
        }
        Kind::Raw | Kind::RawSize { .. } | Kind::Word | Kind::Unknown { .. } => json!(le(b)),
        Kind::Bsp => json!(crate::fields::hex(b)),
        Kind::Pad { .. } => Value::Null,
    }
}

/// One step of a path: a field name (or `+0x<offset>`) and an element
/// index for a block.
fn step(s: &str) -> Result<(&str, Option<u32>), String> {
    match s.strip_suffix(']').and_then(|s| s.split_once('[')) {
        Some((name, i)) => Ok((
            name,
            Some(i.parse().map_err(|_| format!("bad index in {s:?}"))?),
        )),
        None => Ok((s, None)),
    }
}

/// The field a path step names: `+0x<offset>`, or a name that only one
/// field of the element has. A name two fields share (Object's and Item's
/// `flags` in a weapon) is refused with the offsets that tell them apart,
/// never resolved to the first: that one is another field.
fn find<'a>(l: &'a Layout, name: &str) -> Result<&'a Field, String> {
    if let Some(hex) = name.strip_prefix("+0x")
        && let Ok(o) = u32::from_str_radix(hex, 16)
    {
        return l
            .field_at(o)
            .ok_or_else(|| format!("no field at +{o:#x} in {}", l.name));
    }
    let mut named = l.fields.iter().filter(|f| f.name == name);
    match (named.next(), named.next()) {
        (Some(f), None) => Ok(f),
        (None, _) => Err(format!("no field {name:?} in {}", l.name)),
        (Some(a), Some(b)) => {
            let all: Vec<String> = [a, b]
                .into_iter()
                .chain(named)
                .map(|f| {
                    let section = if f.section.is_empty() { String::new() } else { format!(" ({})", f.section) };
                    format!("+{:#x}{section}", f.offset)
                })
                .collect();
            Err(format!(
                "{} fields of {} are named {name:?}: name one by its offset, {}",
                all.len(),
                l.name,
                all.join(" or ")
            ))
        }
    }
}

/// Whether path step `name` (after the qualifiers `qual`) names an
/// inherited section rather than a field: no field of `l` is called that,
/// and a field sits in a section of that name (`object` of
/// `item.object.flags`). The address of a field is its sections and name
/// (`crates/tools/tag-document/src/field_addr.rs`), so two **Flags** rows never share a path.
fn is_qualifier(l: &Layout, qual: &[&str], name: &str) -> bool {
    if name.starts_with("+0x") || l.fields.iter().any(|f| f.name == name) {
        return false;
    }
    let mut q = qual.join(".");
    if !q.is_empty() {
        q.push('.');
    }
    q.push_str(name);
    l.fields.iter().any(|f| {
        let s = f.section.as_str();
        s == q || s.starts_with(&format!("{q}.")) || s.ends_with(&format!(".{q}")) || s.contains(&format!(".{q}."))
    })
}

/// [`find`] within the sections `qual` names: the field called `name`
/// whose section is `qual` (or ends with it).
fn find_in<'a>(l: &'a Layout, qual: &[&str], name: &str) -> Result<&'a Field, String> {
    if qual.is_empty() {
        return find(l, name);
    }
    let q = qual.join(".");
    let tail = format!(".{q}");
    let mut hits = l
        .fields
        .iter()
        .filter(|f| f.name == name && (f.section == q || f.section.ends_with(&tail)));
    match (hits.next(), hits.next()) {
        (Some(f), None) => Ok(f),
        (None, _) => Err(format!("no field {q}.{name} in {}", l.name)),
        (Some(a), Some(b)) => Err(format!(
            "fields of {} at +{:#x} and +{:#x} are both {q}.{name}: name one by its offset",
            l.name, a.offset, b.offset
        )),
    }
}

/// The address of the field at `path` of `tag`
/// ([`FieldAddr`](super::field_addr::FieldAddr)): its bytes, or with a
/// `#data` path the payload's.
pub fn addr(doc: &TagDoc, tag: TagId, path: &str) -> Result<super::field_addr::FieldAddr, String> {
    use super::field_addr::{FieldAddr, FieldPath};
    let fp = FieldPath::new(path);
    let (at, _, f) = resolve(doc, tag, fp.descriptor().as_str())?;
    let region = doc.region_of(tag).ok_or("no such tag")?;
    let (at, len) = if fp.is_data() {
        if !matches!(f.kind, Kind::Data) {
            return Err(format!("{path}: only a data reference has a #data payload"));
        }
        let (n, a) = doc.pair(tag, at + f.offset).ok_or("the data is unreadable")?;
        (a, n)
    } else {
        (at + f.offset, f.kind.width())
    };
    Ok(FieldAddr { tag, path: fp, region, at, len })
}

/// The path step that names `f` in its element `l`: its name, or
/// `+0x<offset>` when another field of the element has the same name, so
/// every row's path addresses its own field ([`find`]).
pub fn step_name(l: &Layout, f: &Field) -> String {
    if l.fields.iter().filter(|g| g.name == f.name).nth(1).is_some() {
        format!("+{:#x}", f.offset)
    } else {
        f.name.clone()
    }
}

/// A path with every step by its field's name, as the panel writes it
/// (`+0x0[1]` becomes `parts[1]`).
pub fn named_path(doc: &TagDoc, tag: TagId, path: &str) -> Result<String, String> {
    if path.is_empty() {
        return Ok(String::new());
    }
    let mut layout = doc.layout(tag).ok_or("no layout for this group")?.clone();
    let mut out = Vec::new();
    let mut qual: Vec<&str> = Vec::new();
    for part in path.split('.') {
        let (name, index) = step(part)?;
        if index.is_none() && is_qualifier(&layout, &qual, name) {
            qual.push(name);
            continue;
        }
        let f = find_in(&layout, &qual, name)?;
        qual.clear();
        let child = match (index, &f.kind) {
            (Some(i), Kind::Block(child)) => {
                out.push(format!("{}[{i}]", step_name(&layout, f)));
                Some(child.clone())
            }
            (Some(_), _) => return Err(format!("{name} is not a block")),
            (None, _) => {
                out.push(step_name(&layout, f));
                None
            }
        };
        if let Some(child) = child {
            layout = child;
        }
    }
    Ok(out.join("."))
}

/// One list step of an element path ([`element_steps`]).
#[derive(Clone, Debug)]
pub struct ElementStep {
    /// The list field.
    pub field: Field,
    pub index: u32,
    /// The element's address and layout.
    pub at: u32,
    pub layout: Arc<Layout>,
    /// The element's path from the root by field names (`parts[1]`).
    pub path: String,
}

/// The list steps of an element path (`parts[1].bones[0]`, or by offset
/// `+0x8[1]`), each element checked to be in the tag. The empty path is
/// the root: no steps.
pub fn element_steps(doc: &TagDoc, tag: TagId, path: &str) -> Result<Vec<ElementStep>, String> {
    let t = doc.tag(tag).ok_or("no such tag")?;
    let mut layout = doc.layout(tag).ok_or("no layout for this group")?.clone();
    let mut at = t.address;
    let mut out: Vec<ElementStep> = Vec::new();
    if path.is_empty() {
        return Ok(out);
    }
    let mut qual: Vec<&str> = Vec::new();
    for part in path.split('.') {
        let (name, index) = step(part)?;
        if index.is_none() && is_qualifier(&layout, &qual, name) {
            qual.push(name);
            continue;
        }
        let f = find_in(&layout, &qual, name)?.clone();
        qual.clear();
        let (Some(i), Kind::Block(child)) = (index, &f.kind) else {
            return Err(format!("{part}: an element path steps through lists by index"));
        };
        let child = child.clone();
        let (n, first) = doc
            .block(tag, at + f.offset, &child)
            .ok_or("the list is outside the tag's address space")?;
        if i >= n {
            return Err(format!("{} has {n} elements, not {}", f.name, i + 1));
        }
        at = first + i * child.size;
        let own = step_name(&layout, &f);
        let here = match out.last() {
            Some(up) => format!("{}.{own}[{i}]", up.path),
            None => format!("{own}[{i}]"),
        };
        out.push(ElementStep {
            field: f,
            index: i,
            at,
            layout: child.clone(),
            path: here,
        });
        layout = child;
    }
    Ok(out)
}

/// The root or a block element selected for the inspector's field rows.
pub fn field_element(
    doc: &TagDoc,
    tag: TagId,
    path: &str,
) -> Result<(u32, Arc<Layout>), String> {
    let t = doc.tag(tag).ok_or("no such tag")?;
    if let Access::None(reason) = &t.access {
        return Err((*reason).into());
    }
    let root = doc.layout(tag).ok_or("no layout for this group")?;
    if root.size > t.size {
        return Err(super::tag_doc::TOO_SHORT.into());
    }
    if path.is_empty() {
        return Ok((t.address, root.clone()));
    }
    let (field_path, index) = path
        .strip_suffix(']')
        .and_then(|s| s.rsplit_once('['))
        .ok_or_else(|| format!("{path}: expected a block element index"))?;
    let index: u32 = index
        .parse()
        .map_err(|_| format!("bad index in {path:?}"))?;
    let (at, _, field) = resolve(doc, tag, field_path)?;
    let Kind::Block(child) = field.kind else {
        return Err(format!("{field_path} is not a block"));
    };
    let (count, start) = doc
        .block(tag, at + field.offset, &child)
        .ok_or("unreadable block")?;
    if index >= count {
        return Err(format!(
            "{field_path}: index {index} outside {count} elements"
        ));
    }
    let at = start
        .checked_add(index * child.size)
        .ok_or("invalid element address")?;
    Ok((at, child))
}

/// The field at `path`: the address of its element, the element's layout
/// and the field.
pub fn resolve(doc: &TagDoc, tag: TagId, path: &str) -> Result<(u32, Arc<Layout>, Field), String> {
    resolve_path(doc, tag, path, |_, _, _| {})
}

/// Format and offsets identifying the same reference across list elements.
pub fn reference_path(doc: &TagDoc, tag: TagId, path: &str) -> Option<Vec<u32>> {
    let mut offsets = vec![u32::from(doc.tag(tag)?.format.code())];
    let (_, _, field) = resolve_path(doc, tag, path, |_, _, offset| offsets.push(offset)).ok()?;
    offsets.push(field.offset + match field.kind {
        Kind::TagRef { .. } => 4,
        Kind::Datum { .. } => 0,
        _ => return None,
    });
    Some(offsets)
}

pub struct FieldFocus {
    pub blocks: Vec<(u32, u32)>,
    pub address: u32,
}

pub fn field_focus(doc: &TagDoc, tag: TagId, path: &str) -> Result<FieldFocus, String> {
    let t = doc.tag(tag).ok_or("no such tag")?;
    if matches!(t.access, Access::None(_)) || !doc.layout(tag).is_some_and(|l| l.size <= t.size) {
        return Err("the tag has no fields here".into());
    }
    let mut blocks = Vec::new();
    let (at, _, f) = resolve_path(doc, tag, path, |pair, i, _| blocks.push((pair, i)))?;
    Ok(FieldFocus { blocks, address: at + f.offset })
}

fn resolve_path(
    doc: &TagDoc,
    tag: TagId,
    path: &str,
    mut block: impl FnMut(u32, u32, u32),
) -> Result<(u32, Arc<Layout>, Field), String> {
    let t = doc.tag(tag).ok_or("no such tag")?;
    let mut layout = doc.layout(tag).ok_or("no layout for this group")?.clone();
    let mut at = t.address;
    let parts: Vec<&str> = path.split('.').collect();
    let mut qual: Vec<&str> = Vec::new();
    for (k, part) in parts.iter().enumerate() {
        let (name, index) = step(part)?;
        let last = k + 1 == parts.len();
        if index.is_none() && !last && is_qualifier(&layout, &qual, name) {
            qual.push(name);
            continue;
        }
        let f = find_in(&layout, &qual, name)?.clone();
        qual.clear();
        match (index, &f.kind) {
            (None, _) if last => return Ok((at, layout, f)),
            (Some(i), Kind::Block(child)) => {
                let child = child.clone();
                let (n, a) = doc
                    .block(tag, at + f.offset, &child)
                    .ok_or("the block is outside the tag's address space")?;
                if i >= n {
                    return Err(format!("{name} has {n} elements, not {}", i + 1));
                }
                if last {
                    return Err(format!("{path} is an element, not a field"));
                }
                block(at + f.offset, i, f.offset);
                at = a + i * child.size;
                layout = child;
            }
            _ => {
                return Err(format!(
                    "{part}: only a block takes an index, and only a block goes deeper"
                ));
            }
        }
    }
    Err("empty path".into())
}

/// The field at `path` of a tag of `group`, by its definition alone: whether
/// a list is as long as its number says is not known here.
pub fn field_of(registry: &tags::registry::Registry, group: map::FourCC, path: &str) -> Option<Field> {
    let mut layout = registry.group(group)?;
    let mut qual: Vec<&str> = Vec::new();
    let mut parts = path.split('.').peekable();
    while let Some(part) = parts.next() {
        let (name, index) = step(part).ok()?;
        let last = parts.peek().is_none();
        if index.is_none() && !last && is_qualifier(layout, &qual, name) {
            qual.push(name);
            continue;
        }
        let f = find_in(layout, &qual, name).ok()?;
        qual.clear();
        match &f.kind {
            _ if last && index.is_none() => return Some(f.clone()),
            Kind::Block(child) if !last && index.is_some() => layout = child,
            _ => return None,
        }
    }
    None
}

/// A tag of `doc` by any of the names the agent API takes: an ID (`0x...`
/// or a number), `group:name`, a name, `name.group`, or a group the map
/// has one tag of (`scnr`, `matg`).
pub fn lookup(doc: &TagDoc, want: &Value) -> Result<TagId, String> {
    let by_id = |id: u32| {
        doc.tag(TagId(id))
            .map(|t| t.id)
            .ok_or_else(|| format!("no tag {id:#010x}"))
    };
    if let Some(n) = want.as_u64() {
        return by_id(u32::try_from(n).map_err(|_| format!("no tag {n}"))?);
    }
    let s = want
        .as_str()
        .ok_or_else(|| format!("tag: an id or a name, not {want}"))?;
    if let Some(hex) = s.strip_prefix("0x")
        && let Ok(id) = u32::from_str_radix(hex, 16)
    {
        return by_id(id);
    }
    if let Some(id) = find_tag(doc, s) {
        return Ok(id);
    }
    let text = |t: &super::tag_doc::TagEntry| tags::defs::fourcc_text(t.group);
    let mut hits: Vec<TagId> = doc
        .tags()
        .iter()
        .filter(|t| {
            t.name.eq_ignore_ascii_case(s)
                || format!("{}.{}", t.name, text(t)).eq_ignore_ascii_case(s)
        })
        .map(|t| t.id)
        .collect();
    if hits.is_empty() {
        hits = doc
            .tags()
            .iter()
            .filter(|t| text(t).eq_ignore_ascii_case(s))
            .map(|t| t.id)
            .collect();
    }
    match hits[..] {
        [one] => Ok(one),
        [] => Err(format!("no tag named {s:?} (tag.list finds them)")),
        _ => Err(format!("{s:?} names {} tags; use group:name or an id", hits.len())),
    }
}

/// How many images the bitmap at `path` has, 1 when it is not here.
pub fn bitmap_images(doc: &TagDoc, path: &str) -> u16 {
    let count = || {
        let id = find_tag(doc, &format!("bitm:{path}"))?;
        let (at, _, f) = resolve(doc, id, "bitmaps").ok()?;
        let Kind::Block(child) = &f.kind else { return None };
        doc.block(id, at + f.offset, child).map(|(n, _)| n.min(u32::from(u16::MAX)) as u16)
    };
    count().unwrap_or(1).max(1)
}

/// A tag by `group:name`.
pub fn find_tag(doc: &TagDoc, text: &str) -> Option<TagId> {
    let (group, name) = text.split_once(':')?;
    // A sky is `sky:` as people and `tag.search` write it, and by its code
    // where the space that ends it counts.
    let names = |g: FourCC| tags::defs::fourcc_text(g) == group || super::kinds::group_id(g) == group.trim_end();
    doc.tags().iter().find(|t| t.name == name && names(t.group)).map(|t| t.id)
}

/// The tag `key` names, its path in either case.
pub fn find_key(doc: &TagDoc, key: &tags::repo::TagKey) -> Option<TagId> {
    doc.tags()
        .iter()
        .find(|t| t.group == key.group && t.name.eq_ignore_ascii_case(&key.path))
        .map(|t| t.id)
}
