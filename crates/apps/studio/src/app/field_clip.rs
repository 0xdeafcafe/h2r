//! Copying a group of field values and pasting them elsewhere
//! (docs/apps/studio/editor-tags.md, row "Copy several fields").
//!
//! [`FieldsClip`] holds each copied field's name (its path relative to its
//! element), label, kind and value. [`plan`] matches it against an element
//! of any tag: a field of the same name and kind first, else one of the
//! same label and kind. What cannot be applied is reported with its
//! reason (no match, kind mismatch, read-only, value refused). The
//! window shows the plan as a review before it applies it; the apply is
//! one undo step through the tag edit path (`App::clip_paste_fields`).
use std::collections::HashSet;

use map::TagId;
use serde_json::{Value, json};
use tags::registry::{Field, Kind};

use super::tag_api;
use super::tag_doc::TagDoc;
use crate::fields::row;

/// One copied field.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldClip {
    /// The path from the copied element (its field name).
    pub path: String,
    pub label: String,
    /// The kind in words and its width, as [`kind_key`] makes it.
    pub kind: String,
    /// The value as `tag.set` takes it.
    pub value: Value,
}

/// A group of copied fields of one element.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldsClip {
    /// The copied tag's group (`weap`).
    pub group: String,
    /// The layout of the element they were copied from.
    pub layout: String,
    pub fields: Vec<FieldClip>,
}

/// A field's kind as matching compares it: the words, and the width.
pub fn kind_key(f: &Field) -> String {
    format!("{}/{}", row::type_words(&f.kind), f.kind.width())
}

/// The path of the field `name` in the element at `element`.
pub fn join(element: &str, name: &str) -> String {
    if element.is_empty() {
        name.to_owned()
    } else {
        format!("{element}.{name}")
    }
}

// Keep the source alongside the layout in memory so older construction sites
// remain valid. The clipboard JSON exposes these as separate readable fields.
const SOURCE_SEPARATOR: char = '\u{1f}';

impl FieldsClip {
    fn parts(&self) -> (&str, Option<&str>) {
        match self.layout.split_once(SOURCE_SEPARATOR) {
            Some((layout, source)) => (layout, Some(source)),
            None => (&self.layout, None),
        }
    }

    pub fn source(&self) -> Option<&str> {
        self.parts().1
    }

    pub fn summary(&self) -> String {
        let n = self.fields.len();
        format!("{n} field{} of {}", if n == 1 { "" } else { "s" }, self.parts().0)
    }

    pub fn to_json(&self) -> Value {
        json!({
            "group": self.group,
            "layout": self.parts().0,
            "source": self.source(),
            "fields": self.fields.iter().map(|f| json!({
                "path": f.path, "label": f.label, "kind": f.kind, "value": f.value,
            })).collect::<Vec<_>>(),
        })
    }

    pub fn from_json(v: &Value) -> Result<FieldsClip, String> {
        let text = |v: &Value, key: &str| {
            v[key]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{key}: a string wanted"))
        };
        let list = v["fields"].as_array().ok_or("fields: a list wanted")?;
        Ok(FieldsClip {
            group: text(v, "group")?,
            layout: match v["source"].as_str() {
                Some(source) => format!("{}{SOURCE_SEPARATOR}{source}", text(v, "layout")?),
                None => text(v, "layout")?,
            },
            fields: list
                .iter()
                .map(|f| {
                    Ok(FieldClip {
                        path: text(f, "path")?,
                        label: text(f, "label")?,
                        kind: text(f, "kind")?,
                        value: f["value"].clone(),
                    })
                })
                .collect::<Result<_, String>>()?,
        })
    }
}

/// The fields `names` of the element at `element` of `tag`, copied.
pub fn copy(doc: &TagDoc, tag: TagId, element: &str, names: &[String]) -> Result<FieldsClip, String> {
    let (at, layout) = tag_api::field_element(doc, tag, element)?;
    let group = doc
        .tag(tag)
        .map(|t| tags::defs::fourcc_text(t.group))
        .unwrap_or_default();
    let mut fields = Vec::new();
    for name in names {
        let f = layout
            .fields
            .iter()
            .find(|f| &f.name == name)
            .ok_or_else(|| format!("no field {name:?} in {}", layout.name))?;
        if matches!(f.kind, Kind::Block(_)) {
            return Err(format!(
                "{} is a list: copy its element or the list from its bar",
                row::label(f)
            ));
        }
        fields.push(FieldClip {
            path: f.name.clone(),
            label: row::label(f),
            kind: kind_key(f),
            value: tag_api::value(doc, tag, at, f),
        });
    }
    if fields.is_empty() {
        return Err("select fields to copy".into());
    }
    let source = tag_path(doc, tag, element);
    Ok(FieldsClip { group, layout: format!("{}{SOURCE_SEPARATOR}{source}", layout.name), fields })
}

/// Full tag identity and element path for the review and clipboard.
pub fn tag_path(doc: &TagDoc, tag: TagId, element: &str) -> String {
    let root = doc.tag(tag).map(|t| format!("{}:{}", tags::defs::fourcc_text(t.group), t.name))
        .unwrap_or_else(|| format!("tag {tag:?}"));
    if element.is_empty() { root } else { format!("{root} / {element}") }
}

/// A field path within a displayed tag identity.
pub fn display_field(root: &str, path: &str) -> String {
    format!("{root} / {path}")
}

/// A field the paste changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub from: String,
    /// The `tag.set` path it is written at.
    pub to: String,
    pub label: String,
    pub old: Value,
    pub new: Value,
    /// How it was matched: `path` or `label`.
    pub by: &'static str,
}

/// A copied field the paste leaves alone.
#[derive(Clone, Debug, PartialEq)]
pub struct Skip {
    pub from: String,
    pub label: String,
    pub why: String,
}

/// What a paste would do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub changes: Vec<Change>,
    /// Matched fields that already hold the value.
    pub unchanged: usize,
    pub skipped: Vec<Skip>,
}

impl Plan {
    pub fn to_json(&self) -> Value {
        json!({
            "changes": self.changes.iter().map(|c| json!({
                "path": c.to, "source_path": c.from, "label": c.label, "old": c.old, "new": c.new, "by": c.by,
            })).collect::<Vec<_>>(),
            "unchanged": self.unchanged,
            "skipped": self.skipped.iter().map(|s| json!({"source_path": s.from, "label": s.label, "why": s.why})).collect::<Vec<_>>(),
        })
    }

    /// Why nothing is pasted, when no field changes.
    pub fn nothing(&self) -> String {
        match self.skipped.first() {
            Some(s) => format!("nothing to paste: {}: {}", s.label, s.why),
            None if self.unchanged > 0 => "every field already holds the copied value".into(),
            None => "nothing to paste".into(),
        }
    }
}

/// Match `clip` against the element at `element` of `tag`: by field name
/// and kind, else by label and kind. A tag that may not be written is
/// refused with its reason.
pub fn plan(doc: &TagDoc, tag: TagId, element: &str, clip: &FieldsClip) -> Result<Plan, String> {
    if let Some(why) = doc.refusal(tag) {
        return Err(why.to_owned());
    }
    let (at, layout) = tag_api::field_element(doc, tag, element)?;
    let mut out = Plan::default();
    let mut taken: HashSet<u32> = HashSet::new();
    for c in &clip.fields {
        let free = |f: &&Field| !taken.contains(&f.offset) && !matches!(f.kind, Kind::Block(_));
        let by_path = layout.fields.iter().find(|f| f.name == c.path);
        let hit = by_path
            .filter(|f| kind_key(f) == c.kind)
            .filter(free)
            .map(|f| (f, "path"))
            .or_else(|| {
                layout
                    .fields
                    .iter()
                    .filter(free)
                    .find(|f| row::label(f) == c.label && kind_key(f) == c.kind)
                    .map(|f| (f, "label"))
            });
        let skip = |why: String| Skip { from: c.path.clone(), label: c.label.clone(), why };
        let Some((f, by)) = hit else {
            out.skipped.push(skip(match by_path {
                Some(f) if kind_key(f) != c.kind => {
                    format!("kind mismatch: {} here, {} copied", kind_key(f), c.kind)
                }
                Some(_) => "the matching field is taken or a list".into(),
                None => "no matching field".into(),
            }));
            continue;
        };
        if let Some(why) = f.storage_refusal().or_else(|| row::reason(&f.kind, false, None)) {
            out.skipped.push(skip(format!("read-only: {why}")));
            continue;
        }
        let to = join(element, &f.name);
        let old = tag_api::value(doc, tag, at, f);
        if old == c.value {
            taken.insert(f.offset);
            out.unchanged += 1;
            continue;
        }
        if let Err(e) = tag_api::set_field(doc, tag, &to, &c.value) {
            out.skipped.push(skip(format!("value refused: {e}")));
            continue;
        }
        taken.insert(f.offset);
        out.changes.push(Change { from: c.path.clone(), to, label: row::label(f), old, new: c.value.clone(), by });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_preserves_full_source_and_legacy_clips() {
        let clip = FieldsClip { group: "weap".into(), layout: format!("weapon{SOURCE_SEPARATOR}weap:objects\\rifle / triggers[2]"), fields: vec![FieldClip { path: "rate".into(), label: "Rate".into(), kind: "real/4".into(), value: json!(2) }] };
        let json = clip.to_json();
        assert_eq!(json["layout"], "weapon");
        assert_eq!(json["source"], "weap:objects\\rifle / triggers[2]");
        assert_eq!(FieldsClip::from_json(&json).unwrap(), clip);
        let mut legacy = json;
        legacy.as_object_mut().unwrap().remove("source");
        let legacy = FieldsClip::from_json(&legacy).unwrap();
        assert_eq!(legacy.source(), None);
        assert_eq!(legacy.summary(), "1 field of weapon");
    }

    #[test]
    fn review_retains_source_for_changes_and_skips() {
        let plan = Plan {
            changes: vec![Change { from: "old_name".into(), to: "parts[1].new_name".into(), label: "Rate".into(), old: json!(1), new: json!(2), by: "label" }],
            unchanged: 1,
            skipped: vec![Skip { from: "locked".into(), label: "Locked".into(), why: "read-only".into() }],
        };
        let review = plan.to_json();
        assert_eq!(review["changes"][0]["source_path"], "old_name");
        assert_eq!(review["changes"][0]["path"], "parts[1].new_name");
        assert_eq!(review["skipped"][0]["source_path"], "locked");
        assert_eq!(review["skipped"][0]["why"], "read-only");
        assert_eq!(review["unchanged"], 1);
    }

    #[test]
    fn field_paths_include_the_tag_and_element() {
        assert_eq!(display_field("weap:objects\\rifle / triggers[2]", "rate"), "weap:objects\\rifle / triggers[2] / rate");
    }
}
