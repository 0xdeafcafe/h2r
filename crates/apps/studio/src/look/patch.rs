//! The look's typed patch over `blockout.yaml` (docs/apps/studio/concepts.md,
//! "Flow 3", "Proposal" and "Hand edits").
//!
//! A look writes the level's `materials` and its mood's `sun` and `fill`:
//! the key concept sets the level's default per role and its light
//! (Decision 2). An address is `materials.<role>`, `mood.sun`, `mood.fill`
//! or `brushes.<id>.faces.<role>`. A mood address holds its whole value,
//! carried in the receipt as its JSON text (`Sun::text`); [`with_mood`]
//! plans it by the same table.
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

use blockout_build::mood::{Fill, Sun};
use blockout_build::{Built, Document, Mood, Starter, material_name};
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
        json!({
            "address": self.address,
            "current": self.current.as_deref().map(|v| shown(&self.address, v)),
            "wanted": shown(&self.address, &self.wanted),
            "kind": self.kind,
            "why": self.why,
        })
    }
}

/// An address's value as a report shows it: a mood value as its object.
pub fn shown(address: &str, value: &str) -> Value {
    if address.starts_with("mood.") {
        serde_json::from_str(value).unwrap_or_else(|_| json!(value))
    } else {
        json!(value)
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
                .map(|c| {
                    json!({
                        "op": "set",
                        "address": c.address,
                        "before": c.before.as_deref().map(|v| shown(&c.address, v)),
                        "after": shown(&c.address, &c.after),
                    })
                })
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

/// Whether address `address` of `doc`, now at `current`, is kept against
/// `receipt` (module docs' table).
fn kept_at(address: &str, current: Option<&String>, receipt: Option<&Receipt>) -> Option<(&'static str, String)> {
    match receipt.and_then(|r| r.get(address)) {
        Some(recorded) if recorded.as_ref() == current => None,
        Some(recorded) => Some((
            "hand_edit",
            format!(
                "changed by hand since the last look: it wrote {}, it is {}",
                recorded.as_deref().unwrap_or("nothing"),
                current.map_or("nothing", String::as_str)
            ),
        )),
        None => current.map(|c| ("authored", format!("set by hand ({c}) before any look wrote it: kept"))),
    }
}

/// `plan` with the mood's `sun` and `fill` set to `sun` and `fill` where
/// they are not kept: an authored or hand-edited mood value is a conflict
/// and stays. The candidate is checked again (the mood's ranges).
pub fn with_mood(mut plan: Plan, doc: &Document, sun: Option<&Sun>, fill: Option<&Fill>, receipt: Option<&Receipt>) -> Result<Plan, String> {
    let now = doc.mood.clone().unwrap_or_default();
    let wanted: [(&str, Option<String>, Option<String>); 2] = [
        ("mood.sun", sun.map(Sun::text), now.sun.as_ref().map(Sun::text)),
        ("mood.fill", fill.map(Fill::text), now.fill.as_ref().map(Fill::text)),
    ];
    let mut mood: Mood = plan.candidate.mood.clone().unwrap_or_default();
    for (address, want, current) in wanted {
        let Some(want) = want else { continue };
        if current.as_deref() == Some(want.as_str()) {
            continue;
        }
        if let Some((kind, why)) = kept_at(address, current.as_ref(), receipt) {
            plan.conflicts.push(Conflict { address: address.to_owned(), current, wanted: want, kind, why });
            continue;
        }
        match address {
            "mood.sun" => mood.sun = sun.copied(),
            _ => mood.fill = fill.copied(),
        }
        plan.changes.push(Change { address: address.to_owned(), before: current, after: want });
    }
    plan.candidate.mood = (!mood.is_empty()).then_some(mood);
    plan.candidate.check().map_err(|e| format!("the candidate's mood: {e}"))?;
    plan.conflicts.sort_by(|a, b| a.address.cmp(&b.address));
    Ok(plan)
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
