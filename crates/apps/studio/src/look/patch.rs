//! The look's typed patch over `blockout.yaml` (docs/apps/studio/concepts.md,
//! "Flow 3", "Proposal" and "Hand edits").
//!
//! The first slice writes level `materials` only: the key concept sets the
//! level's default per role (Decision 2). An address is `materials.<role>`
//! or `brushes.<id>.faces.<role>`.
//!
//! | Address state | Without a receipt (first look) | With the last accepted receipt |
//! |---|---|---|
//! | absent | writable | writable |
//! | set, the receipt has it at this value | n/a | writable (the look's own) |
//! | set, the receipt has another value or none | **authored**: kept | **hand edit**: kept |
//! | absent, the receipt had a value | n/a | **hand edit** (deleted): kept |
//!
//! A brush's own face is always kept. A writable default change is
//! **suppressed** when a face it would repaint takes its material now from
//! a kept address (a ceiling following its brush's own wall, or a kept
//! level wall). A kept or suppressed change is a conflict: it stays in the
//! receipt and out of the patch.

use std::collections::{BTreeMap, BTreeSet};

use blockout_build::{Built, Document, Starter, material_name};
use serde_json::{Value, json};

/// The address a face of `brush` taking its material by `role` reads now:
/// [`material_name`]'s order, as an address (`None`: the dev fallback).
pub fn source_of(doc: &Document, brush: usize, role: &str) -> Option<String> {
    let b = &doc.brushes[brush];
    if b.faces.contains_key(role) {
        return Some(format!("brushes.{}.faces.{role}", b.id));
    }
    if doc.materials.contains_key(role) {
        return Some(format!("materials.{role}"));
    }
    if role == "ceiling" {
        if b.faces.contains_key("wall") {
            return Some(format!("brushes.{}.faces.wall", b.id));
        }
        if doc.materials.contains_key("wall") {
            return Some("materials.wall".into());
        }
    }
    None
}

/// What the last accepted look wrote, per address (`None`: it removed it).
pub type Receipt = BTreeMap<String, Option<String>>;

/// One address the patch writes.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub address: String,
    pub before: Option<String>,
    pub after: String,
}

/// One address the look wanted and keeps out of the patch.
#[derive(Clone, Debug, PartialEq)]
pub struct Conflict {
    pub address: String,
    pub current: Option<String>,
    pub wanted: String,
    /// `authored`, `hand_edit` or `suppressed`.
    pub kind: &'static str,
    pub why: String,
}

impl Conflict {
    pub fn json(&self) -> Value {
        json!({"address": self.address, "current": self.current, "wanted": self.wanted, "kind": self.kind, "why": self.why})
    }
}

/// The faces of one `(brush, role)` whose effective material the patch
/// changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Impact {
    pub brush: String,
    pub role: &'static str,
    pub before: String,
    pub after: String,
    /// Face ordinals in the pinned build.
    pub faces: Vec<usize>,
    /// Those the key view shows.
    pub visible: Vec<usize>,
    /// The address the faces read after the patch.
    pub via: Option<String>,
}

impl Impact {
    pub fn json(&self) -> Value {
        json!({
            "brush": self.brush,
            "role": self.role,
            "before": self.before,
            "after": self.after,
            "faces": self.faces,
            "visible": self.visible,
            "hidden": self.faces.len() - self.visible.len(),
            "via": self.via,
        })
    }
}

/// The patch, its conflicts, the candidate document and what it repaints.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub changes: Vec<Change>,
    pub conflicts: Vec<Conflict>,
    pub candidate: Document,
    pub impacts: Vec<Impact>,
}

impl Plan {
    pub fn patch_json(&self) -> Value {
        Value::Array(
            self.changes
                .iter()
                .map(|c| json!({"op": "set", "address": c.address, "before": c.before, "after": c.after}))
                .collect(),
        )
    }
}

/// Whether the level address `materials.<role>` of `doc` is kept: set, and
/// not at the value the last look wrote there.
fn level_kept(doc: &Document, role: &str, receipt: Option<&Receipt>) -> Option<(&'static str, String)> {
    let address = format!("materials.{role}");
    let current = doc.materials.get(role).cloned();
    match receipt.and_then(|r| r.get(&address)) {
        Some(recorded) if *recorded == current => None,
        Some(recorded) => Some((
            "hand_edit",
            format!(
                "changed by hand since the last look: it wrote {}, it is {}",
                recorded.as_deref().unwrap_or("nothing"),
                current.as_deref().unwrap_or("nothing")
            ),
        )),
        None => current.map(|c| ("authored", format!("set by hand ({c}) before any look wrote it: kept"))),
    }
}

fn effective(doc: &Document, built: &Built) -> Vec<String> {
    built.owners.iter().map(|o| material_name(doc, &doc.brushes[o.brush], o.role)).collect()
}

/// The patch that makes `defaults` the level's materials of `doc`, keeping
/// hand edits (module docs). `built` is the pinned build of `doc`, `visible`
/// the face ordinals the key view shows. The candidate is build-checked
/// against `starter`.
pub fn plan(
    doc: &Document,
    built: &Built,
    visible: &BTreeSet<usize>,
    defaults: &BTreeMap<String, String>,
    receipt: Option<&Receipt>,
    starter: &Starter,
) -> Result<Plan, String> {
    let mut conflicts = Vec::new();
    let mut tentative: Vec<Change> = Vec::new();
    for (role, material) in defaults {
        let address = format!("materials.{role}");
        let current = doc.materials.get(role).cloned();
        if current.as_deref() == Some(material.as_str()) {
            continue;
        }
        match level_kept(doc, role, receipt) {
            Some((kind, why)) => conflicts.push(Conflict { address, current, wanted: material.clone(), kind, why }),
            None => tentative.push(Change { address, before: current, after: material.clone() }),
        }
    }
    let kept = |address: &str| -> bool {
        if address.starts_with("brushes.") {
            return true;
        }
        let role = address.strip_prefix("materials.").unwrap_or_default();
        level_kept(doc, role, receipt).is_some()
    };
    let with = |changes: &[Change]| -> Document {
        let mut d = doc.clone();
        for c in changes {
            let role = c.address.strip_prefix("materials.").unwrap_or_default();
            d.materials.insert(role.to_owned(), c.after.clone());
        }
        d
    };
    // Suppress a change that would repaint a face reading a kept address.
    let before = effective(doc, built);
    let mut survivors = Vec::new();
    for change in tentative {
        let alone = with(std::slice::from_ref(&change));
        let after = effective(&alone, built);
        let hit = built.owners.iter().enumerate().find(|(i, o)| {
            before[*i] != after[*i] && source_of(doc, o.brush, o.role).is_some_and(|a| kept(&a))
        });
        match hit {
            Some((_, o)) => {
                let from = source_of(doc, o.brush, o.role).unwrap_or_default();
                conflicts.push(Conflict {
                    why: format!(
                        "would repaint brush {}'s {}, which follows {from} (kept)",
                        doc.brushes[o.brush].id, o.role
                    ),
                    address: change.address,
                    current: change.before,
                    wanted: change.after,
                    kind: "suppressed",
                });
            }
            None => survivors.push(change),
        }
    }
    let candidate = with(&survivors);
    // Exactly the level's materials differ.
    if candidate.brushes != doc.brushes || candidate.map != doc.map || candidate.base != doc.base || candidate.grid != doc.grid {
        return Err("the patch reached past the level's materials".into());
    }
    blockout_build::build(&candidate, starter).map_err(|e| format!("the candidate does not build: {e}"))?;
    let after = effective(&candidate, built);
    let mut by: BTreeMap<(usize, &'static str), Impact> = BTreeMap::new();
    for (i, o) in built.owners.iter().enumerate() {
        if before[i] == after[i] {
            continue;
        }
        let e = by.entry((o.brush, o.role)).or_insert_with(|| Impact {
            brush: doc.brushes[o.brush].id.clone(),
            role: o.role,
            before: before[i].clone(),
            after: after[i].clone(),
            faces: Vec::new(),
            visible: Vec::new(),
            via: source_of(&candidate, o.brush, o.role),
        });
        e.faces.push(i);
        if visible.contains(&i) {
            e.visible.push(i);
        }
    }
    conflicts.sort_by(|a, b| a.address.cmp(&b.address));
    Ok(Plan { changes: survivors, conflicts, candidate, impacts: by.into_values().collect() })
}

/// The receipt after `plan` is accepted: the last one with the patch's
/// addresses at their new values.
pub fn receipt_after(last: Option<&Receipt>, plan: &Plan) -> Receipt {
    let mut r = last.cloned().unwrap_or_default();
    for c in &plan.changes {
        r.insert(c.address.clone(), Some(c.after.clone()));
    }
    r
}

/// A receipt's addresses read from its file's `addresses` object.
pub fn receipt_of(v: &Value) -> Receipt {
    v["addresses"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| (k.clone(), v.as_str().map(str::to_owned)))
        .collect()
}
