//! The search of a level's values: every field of every tag, decoded as the
//! tag form does, so that choices, switches, names and references are found
//! by what they are called (docs/apps/studio/editor-tags.md). One level at a
//! time: who asks goes through the levels.
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};
use tags::registry::{Kind, Layout};

use super::query::Query;
use super::tag_api;
use super::tag_doc::{Access, TagDoc, TagEntry};

/// A reference in a matching field, in the same map as its owner.
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub tag: u32,
    pub group: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub map: String,
    pub tag: u32,
    pub group: String,
    pub name: String,
    pub path: String,
    pub field: String,
    pub value: Value,
    pub display: String,
    pub target: Option<Reference>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Results {
    pub hits: Vec<Hit>,
    pub truncated: bool,
    pub problems: Vec<String>,
}

impl Results {
    pub fn json(&self) -> Value {
        json!({
            "hits": self.hits.iter().map(|h| json!({
                "map": h.map, "tag": h.tag, "group": h.group, "name": h.name,
                "path": h.path, "field": h.field, "value": h.value, "display": h.display,
                "target": h.target.as_ref().map(|r| json!({"tag": r.tag, "group": r.group})),
            })).collect::<Vec<_>>(),
            "truncated": self.truncated,
            "problems": self.problems,
        })
    }

    /// What [`Self::json`] wrote, as the page's worker hands it over.
    pub fn from_json(v: &Value) -> Option<Self> {
        let text = |v: &Value, key: &str| Some(v[key].as_str()?.to_owned());
        let tag = |v: &Value| u32::try_from(v["tag"].as_u64()?).ok();
        let hit = |h: &Value| {
            let target = match &h["target"] {
                Value::Null => None,
                t => Some(Reference { tag: tag(t)?, group: text(t, "group")? }),
            };
            Some(Hit {
                map: text(h, "map")?,
                tag: tag(h)?,
                group: text(h, "group")?,
                name: text(h, "name")?,
                path: text(h, "path")?,
                field: text(h, "field")?,
                value: h["value"].clone(),
                display: text(h, "display")?,
                target,
            })
        };
        Some(Self {
            hits: v["hits"].as_array()?.iter().map(hit).collect::<Option<_>>()?,
            truncated: v["truncated"].as_bool()?,
            problems: v["problems"].as_array()?.iter().map(|p| p.as_str().map(str::to_owned)).collect::<Option<_>>()?,
        })
    }
}

/// What was typed, or why nothing can be searched for by it.
pub fn parse(text: &str, any: bool, limit: usize) -> Result<Query, String> {
    let query = Query::parse(text, any);
    if query.terms().is_empty() && !query.names_fields() {
        return Err("Type a field value to search for.".into());
    }
    if limit == 0 {
        return Err("The result limit must be at least one.".into());
    }
    Ok(query)
}

/// Add what matches in `doc`, the level `map`, to `results`, which stops at
/// `limit` hits and when `cancelled` is set.
pub fn scan_map(
    results: &mut Results,
    map: &str,
    doc: &TagDoc,
    query: &Query,
    any: bool,
    limit: usize,
    cancelled: &AtomicBool,
) {
    scan_tags(results, map, doc, query, any, limit, cancelled, 0..doc.tags().len());
}

/// [`scan_map`] for some of the level's tags, by their place in it: for what
/// has a few milliseconds a frame.
pub fn scan_tags(
    results: &mut Results,
    map: &str,
    doc: &TagDoc,
    query: &Query,
    any: bool,
    limit: usize,
    cancelled: &AtomicBool,
    tags: std::ops::Range<usize>,
) {
    let mut scan = Scan::new(query, any, limit, results, cancelled);
    for tag in doc.tags().iter().skip(tags.start).take(tags.len()) {
        if scan.stopped() {
            break;
        }
        let group = super::kinds::group_id(tag.group);
        if matches!(tag.access, Access::None(_)) || !query.includes(map, &group) {
            continue;
        }
        if let Some(layout) = doc.layout(tag.id) {
            let mut field_path = String::new();
            let root = Root {
                doc,
                tag,
                map,
                group: &group,
            };
            scan.element(&root, tag.address, layout, tag.size, &mut field_path);
            if scan.results.truncated {
                break;
            }
        }
    }
}

/// Whether a field holds nothing: zeroes, or a reference to no tag.
fn unset(kind: &Kind, bytes: &[u8]) -> bool {
    let all = |bytes: &[u8], with: u8| bytes.iter().all(|b| *b == with);
    match kind {
        Kind::TagRef { .. } => bytes.get(4..8).is_none_or(|id| all(id, 0xff) || all(id, 0)),
        Kind::Datum { .. } => all(bytes, 0xff) || all(bytes, 0),
        _ => all(bytes, 0),
    }
}

struct Root<'a> {
    doc: &'a TagDoc,
    tag: &'a TagEntry,
    group: &'a str,
    map: &'a str,
}

struct Scan<'a> {
    results: &'a mut Results,
    query: &'a Query,
    limit: usize,
    any: bool,
    cancelled: &'a AtomicBool,
    /// Skip decoding numeric or hex blobs when the query cannot occur
    /// in their printed representation.
    numeric: bool,
    hex: bool,
}

/// The target comes from the complete map-local datum, even when two tags
/// have the same path. The raw API value is retained separately.
pub fn reference_display(
    doc: &TagDoc,
    kind: &Kind,
    bytes: &[u8],
) -> Option<(String, Option<Reference>)> {
    let id = tag_api::reference_target(kind, bytes)?;
    let target = doc.tag(id).map(|t| Reference {
        tag: t.id.0,
        group: super::kinds::group_id(t.group),
    });
    Some((tag_api::display_name(doc, id), target))
}

impl<'a> Scan<'a> {
    fn new(
        query: &'a Query,
        any: bool,
        limit: usize,
        results: &'a mut Results,
        cancelled: &'a AtomicBool,
    ) -> Self {
        let plausible = |accept: fn(u8) -> bool| {
            let mut terms = query.terms().iter().map(|term| term.bytes().all(accept));
            if any {
                terms.any(|ok| ok)
            } else {
                terms.all(|ok| ok)
            }
        };
        Self {
            results,
            query,
            limit,
            any,
            cancelled,
            numeric: plausible(|b| b.is_ascii_digit() || b"-+.e[],nul".contains(&b)),
            hex: plausible(|b| b.is_ascii_hexdigit()),
        }
    }

    fn stopped(&self) -> bool {
        self.results.truncated || self.cancelled.load(Ordering::Relaxed)
    }

    fn element(
        &mut self,
        root: &Root<'_>,
        at: u32,
        layout: &Layout,
        available: u32,
        path: &mut String,
    ) {
        // Some maps use a shorter root layout. Decode only whole fields
        // inside the tag and read the overlay once for this element.
        let size = available.min(layout.size);
        let Some(bytes) = root.doc.read(root.tag.id, at, size) else {
            return;
        };
        let prefix = path.len();
        for f in &layout.fields {
            if self.stopped() {
                break;
            }
            // A field of another name can still be a list that has it.
            if !matches!(f.kind, Kind::Block(_)) && !self.query.includes_field(&f.name) {
                continue;
            }
            let width = f.kind.width();
            let Some(end) = f.offset.checked_add(width).filter(|&end| end <= size) else {
                continue;
            };
            match &f.kind {
                Kind::Pad { .. } => continue,
                Kind::Float { .. }
                | Kind::Int { .. }
                | Kind::Unknown { .. }
                | Kind::Raw
                | Kind::RawSize { .. }
                | Kind::Word
                    if !self.numeric =>
                {
                    continue;
                }
                Kind::Bsp | Kind::Data if !self.hex => continue,
                Kind::Block(child) => {
                    let Some(pair) = at.checked_add(f.offset) else {
                        continue;
                    };
                    let Some((count, start)) = root.doc.block(root.tag.id, pair, child) else {
                        continue;
                    };
                    if child.size == 0 || count == 0 {
                        continue;
                    }
                    path.push_str(&f.name);
                    let list = path.len();
                    for i in 0..count {
                        let Some(address) = i
                            .checked_mul(child.size)
                            .and_then(|offset| start.checked_add(offset))
                        else {
                            break;
                        };
                        use std::fmt::Write;
                        write!(path, "[{i}].").unwrap();
                        self.element(root, address, child, child.size, path);
                        path.truncate(list);
                        if self.stopped() {
                            break;
                        }
                    }
                    path.truncate(prefix);
                    continue;
                }
                _ => {}
            }
            let field_bytes = &bytes[f.offset as usize..end as usize];
            // With no words, every tag that sets the field.
            if self.query.terms().is_empty() && unset(&f.kind, field_bytes) {
                continue;
            }
            let value = tag_api::value_of(root.doc, root.tag.id, at, f, field_bytes);
            let reference = reference_display(root.doc, &f.kind, field_bytes);
            let raw = match &value {
                Value::Null if reference.is_none() => continue,
                Value::String(s) => s.clone(),
                _ => value.to_string(),
            };
            let text = raw.to_lowercase();
            let named = reference.as_ref().map(|(name, _)| name.to_lowercase());
            let mut matches = self.query.terms().iter().map(|word| {
                text.contains(word.as_str())
                    || named.as_ref().is_some_and(|n| n.contains(word.as_str()))
            });
            let matched = if self.any {
                matches.any(|ok| ok)
            } else {
                matches.all(|ok| ok)
            };
            if !matched {
                continue;
            }
            if self.results.hits.len() == self.limit {
                self.results.truncated = true;
                break;
            }
            let (display, target) = reference.unwrap_or_else(|| {
                if matches!(f.kind, Kind::StringId)
                    && root
                        .doc
                        .string(u32::from_le_bytes(
                            field_bytes.try_into().expect("string ID is four bytes"),
                        ))
                        .is_none()
                {
                    ("Unknown string ID".into(), None)
                } else {
                    (raw, None)
                }
            });
            self.results.hits.push(Hit {
                map: root.map.to_owned(),
                tag: root.tag.id.0,
                group: root.group.to_owned(),
                name: tag_api::display_name(root.doc, root.tag.id),
                path: root.tag.name.clone(),
                field: format!("{path}{}", f.name),
                display,
                target,
                value,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the worker sends is what Studio shows.
    #[test]
    fn results_survive_the_way_from_the_worker() {
        let hit = |target| Hit {
            map: "example".into(),
            tag: 0xe174_0001,
            group: "weap".into(),
            name: "Rifle".into(),
            path: "objects\\rifle".into(),
            field: "parts[1].item".into(),
            value: json!("itmc:kit"),
            display: "kit".into(),
            target,
        };
        let out = Results {
            hits: vec![hit(None), hit(Some(Reference { tag: 3, group: "itmc".into() }))],
            truncated: true,
            problems: vec!["other: unreadable".into()],
        };
        assert_eq!(Results::from_json(&out.json()), Some(out));
        assert_eq!(Results::from_json(&json!({"hits": [{}], "truncated": false, "problems": []})), None);
    }

    #[test]
    fn filters_alone_and_empty_limits_are_refused() {
        assert!(parse("group:weap in:example", false, 10).is_err());
        assert!(parse("auto", true, 0).is_err());
    }
}
