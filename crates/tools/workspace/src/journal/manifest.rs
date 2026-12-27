//! The journal's rows for a package's manifest: a `header` row for a
//! `[package]` or `[credit]` field, and an `item` row for an `[[item]]`
//! that was added, changed or taken out. [`diff_manifest`] is what two
//! manifests differ by, [`undo_manifest`] puts a change's rows back.
use std::collections::BTreeMap;

use content::package::{Item, Manifest};
use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

use super::{Op, Row, outside};
use crate::patches;

/// A field of the manifest's `[package]` table (`name`) or its `[credit]`
/// table (`credit.release`). Absent: the table does not have it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HeaderRow {
    pub field: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Value>,
}

/// One `[[item]]` of the manifest, whole before and after. Its file is not
/// part of the row: a write that changed the file has a `file` row too.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ItemRow {
    pub op: Op,
    /// Its place among the items.
    pub at: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Item>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Item>,
}

/// Whether two manifest entries are the same item, whatever their fields.
pub(super) fn same_item(a: &Item, b: &Item) -> bool {
    a.kind == b.kind && a.source == b.source && (a.source.is_some() || a.tag == b.tag)
}

impl ItemRow {
    fn sides(&self) -> impl Iterator<Item = &Item> {
        self.before.iter().chain(&self.after)
    }

    /// Whether the row wrote `item`.
    pub(super) fn wrote(&self, item: &Item) -> bool {
        self.sides().any(|i| same_item(i, item))
    }

    /// Whether the two rows wrote one item.
    pub(super) fn overlaps(&self, o: &Self) -> bool {
        self.sides().any(|i| o.wrote(i))
    }

    /// The item by its file, else its tag.
    pub fn label(&self) -> &str {
        self.after
            .as_ref()
            .or(self.before.as_ref())
            .and_then(|i| i.source.as_deref().or(i.tag.as_deref()))
            .unwrap_or("item")
    }

    /// `rules/slayer.rules · item added`.
    pub(super) fn name(&self) -> String {
        let verb = match self.op {
            Op::Add => "added",
            Op::Replace => "changed",
            Op::Remove => "removed",
        };
        format!("{} · item {verb}", self.label())
    }
}

/// The `[package]` and `[credit]` fields a manifest has, by the name
/// `package.set` gives them.
pub(super) fn header(m: &Manifest) -> Result<BTreeMap<String, Value>, String> {
    let v = serde_yaml_ng::to_value(m).map_err(|e| e.to_string())?;
    let mut out = BTreeMap::new();
    for (table, prefix) in [("package", ""), ("credit", "credit.")] {
        let Some(fields) = v.get(table).and_then(Value::as_mapping) else { continue };
        for (k, v) in fields {
            if let Some(k) = k.as_str().filter(|_| !v.is_null()) {
                out.insert(format!("{prefix}{k}"), v.clone());
            }
        }
    }
    Ok(out)
}

/// `m` with header `field` set to `value`, or taken out.
pub(super) fn with_header(m: &Manifest, field: &str, value: Option<&Value>) -> Result<Manifest, String> {
    let (table, key) = field.strip_prefix("credit.").map_or(("package", field), |k| ("credit", k));
    let mut v = serde_yaml_ng::to_value(m).map_err(|e| e.to_string())?;
    let fields = v
        .get_mut(table)
        .and_then(Value::as_mapping_mut)
        .ok_or_else(|| format!("the manifest has no {table} table"))?;
    match value {
        Some(value) => {
            fields.insert(Value::from(key), value.clone());
        }
        None => {
            fields.remove(key);
        }
    }
    serde_yaml_ng::from_value(v).map_err(|e| format!("{field}: {e}"))
}

/// The rows `before` and `after` differ by: header fields by name, then
/// items in order. An item a patch lowers to under `patches/` is the
/// patch's, and the patch's own row says it.
pub fn diff_manifest(before: &Manifest, after: &Manifest) -> Result<Vec<Row>, String> {
    let (was, is) = (header(before)?, header(after)?);
    let mut fields: Vec<&String> = was.keys().chain(is.keys()).collect();
    fields.sort_unstable();
    fields.dedup();
    let mut rows: Vec<Row> = fields
        .into_iter()
        .filter(|f| was.get(*f) != is.get(*f))
        .map(|f| Row::Header(HeaderRow { field: f.clone(), before: was.get(f).cloned(), after: is.get(f).cloned() }))
        .collect();
    // The ends the lists share are not rows; between them, item by item.
    let (b, a) = (&before.items[..], &after.items[..]);
    let head = b.iter().zip(a).take_while(|(x, y)| x == y).count();
    let tail = b[head..].iter().rev().zip(a[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (b, a) = (&b[head..b.len() - tail], &a[head..a.len() - tail]);
    for i in 0..b.len().max(a.len()) {
        let (was, is) = (b.get(i).cloned(), a.get(i).cloned());
        if was == is || was.iter().chain(&is).all(patches::is_derived) {
            continue;
        }
        rows.push(Row::Item(ItemRow { op: Op::of(&was, &is), at: head + i, before: was, after: is }));
    }
    Ok(rows)
}

/// `m` with the header and item rows of change `id` put back, and the rows
/// the revert records. Refused when the manifest does not hold what the
/// change left.
pub fn undo_manifest(id: &str, rows: &[Row], m: &Manifest) -> Result<(Manifest, Vec<Row>), String> {
    let mut out = m.clone();
    for r in rows {
        match r {
            Row::Header(h) => {
                if header(&out)?.get(&h.field) != h.after.as_ref() {
                    return Err(outside(id, &r.what()));
                }
                out = with_header(&out, &h.field, h.before.as_ref())?;
            }
            Row::Item(i) => match &i.after {
                Some(left) => {
                    let at = Some(i.at)
                        .filter(|at| out.items.get(*at) == Some(left))
                        .or_else(|| out.items.iter().position(|x| x == left))
                        .ok_or_else(|| outside(id, &r.what()))?;
                    match &i.before {
                        Some(was) => out.items[at] = was.clone(),
                        None => {
                            out.items.remove(at);
                        }
                    }
                }
                None => {
                    if let Some(was) = &i.before {
                        if out.items.iter().any(|x| same_item(x, was)) {
                            return Err(outside(id, &r.what()));
                        }
                        out.items.insert(i.at.min(out.items.len()), was.clone());
                    }
                }
            },
            Row::Field(_) | Row::Patch(_) | Row::File(_) => {}
        }
    }
    let rows = diff_manifest(m, &out)?;
    Ok((out, rows))
}
