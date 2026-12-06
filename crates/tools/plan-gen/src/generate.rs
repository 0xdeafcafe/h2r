//! The generator (docs/apps/studio/blockout.md, "Generation"): a plan over
//! the block-out it is drawn on, to a candidate document and a receipt.
//!
//! Pure and deterministic: no clock, no noise, no file. The candidate keeps
//! every brush of the source in its place and order, replaces the brushes
//! the marks make, and appends the new ones in the plan's order.
//!
//! Which brush a mark may replace:
//!
//! | The brush | Replaced when |
//! |---|---|
//! | new | always |
//! | the mark made it last time ([`Options::last`]) and it is unchanged | always |
//! | the mark made it last time and a person changed or removed it since | never: the mark is a `conflict` and the brush stays as the person left it |
//! | any other | only when the mark names it in `brush` and it is a structure brush |
//!
//! Provenance lives in the receipt, not on the brush: `blockout.yaml`
//! refuses fields it does not know.

use std::collections::{BTreeMap, BTreeSet};

use blockout_build::{Brush, Document, Form};
use forge_shapes::Shape;
use forge_shapes::units::{MAX, MIN};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::plan::{self, Mark, Plan, SUPPORTED, Section, hundredths, word};
use crate::{Refusal, Result};

/// The receipt's layout.
pub const SCHEMA: u32 = 1;

/// What a generation is given past the plan and the source.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options<'a> {
    /// Only these marks are generated; the others keep what they made.
    pub only: Option<&'a [String]>,
    /// The receipt of the proposal last accepted into this source: which
    /// brushes the marks made, and as what.
    pub last: Option<&'a Receipt>,
    /// The seed of the noise steps; recorded, and unused by the marks the
    /// generator makes so far.
    pub seed: u64,
}

/// A generation's answer: the candidate and its receipt.
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub document: Document,
    pub receipt: Receipt,
}

/// What became of a mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Makes its brush new or changed.
    Proposed,
    /// Makes its brush as the source already has it.
    Unchanged,
    /// Outside `only`: what it made last time stays.
    Kept,
    /// Its brush was changed or removed by hand since it was generated, and
    /// is left as it is.
    Conflict,
    /// A tip of the vocabulary the generator does not make yet.
    Unsupported,
    /// A tip outside the vocabulary: a note that changes nothing.
    Unread,
}

impl Status {
    pub fn name(self) -> &'static str {
        match self {
            Status::Proposed => "proposed",
            Status::Unchanged => "unchanged",
            Status::Kept => "kept",
            Status::Conflict => "conflict",
            Status::Unsupported => "unsupported",
            Status::Unread => "unread",
        }
    }
}

/// One mark's line of the receipt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MarkReceipt {
    pub id: String,
    pub section: Section,
    pub tip: String,
    pub status: Status,
    /// The brushes the mark makes, or made.
    pub brushes: Vec<String>,
    /// Each of them as this mark generated it: a later run tells a hand
    /// edit from its own by comparing the source to these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub generated: Vec<Brush>,
    /// Why the mark makes nothing, or nothing new.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// An unsupported or unread mark's fields, as the plan has them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub carried: BTreeMap<String, Value>,
}

/// Brushes a mark of the last receipt made, where the plan no longer has
/// the mark: they stay, named.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Left {
    pub mark: String,
    pub brushes: Vec<String>,
}

/// What a proposal is made of, mark by mark, and the revisions it stands on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    pub schema: u32,
    pub seed: u64,
    /// [`revision`] of the source the proposal was made over: Accept refuses
    /// when the block-out has changed since.
    pub source_revision: String,
    pub plan_revision: String,
    pub proposal_revision: String,
    /// The marks in the plan's order.
    pub marks: Vec<MarkReceipt>,
    /// The brushes the proposal adds or changes, in the document's order.
    pub changed: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<Left>,
}

impl Receipt {
    pub fn mark(&self, id: &str) -> Option<&MarkReceipt> {
        self.marks.iter().find(|m| m.id == id)
    }

    /// The mark that made brush `id` and the brush as it made it.
    pub fn generated(&self, id: &str) -> Option<(&str, &Brush)> {
        self.marks
            .iter()
            .find_map(|m| m.generated.iter().find(|b| b.id == id).map(|b| (m.id.as_str(), b)))
    }

    /// The marks of a status.
    pub fn of(&self, status: Status) -> impl Iterator<Item = &MarkReceipt> {
        self.marks.iter().filter(move |m| m.status == status)
    }

    /// The receipt as JSON: the same receipt gives the same text.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default() + "\n"
    }
}

/// A document's revision: the SHA-256 of its YAML, in hex.
pub fn revision(doc: &Document) -> String {
    digest(&doc.to_yaml().unwrap_or_default())
}

fn digest(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// The plan over `source`: the candidate document and its receipt, or the
/// first thing wrong with the plan.
pub fn generate(plan: &Plan, source: &Document, options: Options<'_>) -> Result<Proposal> {
    let frame = plan.frame()?;
    if plan.map != source.map {
        return Err(Refusal::new(
            "map",
            format!("the plan is for {:?} and the block-out for {:?}", plan.map, source.map),
        ));
    }
    source.check().map_err(|e| Refusal::new("source", e.to_string()))?;
    if let Some(only) = options.only {
        for id in only {
            if plan.mark(id).is_none() {
                return Err(Refusal::new("only", format!("no mark {id:?} in the plan")));
            }
        }
    }
    let wanted = |id: &str| options.only.is_none_or(|o| o.iter().any(|x| x == id));

    let mut ids = BTreeSet::new();
    let mut claimed = BTreeSet::new();
    let mut pending: Vec<Brush> = Vec::new();
    let mut marks = Vec::new();
    let mut makers = 0usize;
    for (section, mark) in plan.marks() {
        let id = word(&mark.id, &format!("{}.id", section.name()))?;
        if !ids.insert(id) {
            return Err(Refusal::new(id, "two marks have this id"));
        }
        let tip = word(&mark.tip, &format!("{id}.tip"))?;
        if plan::known(tip) && !section.vocabulary().contains(&tip) {
            let right = Section::ALL.into_iter().find(|s| s.vocabulary().contains(&tip)).map_or("", |s| s.name());
            return Err(Refusal::new(id, format!("{tip} is a mark of {right}, not {}", section.name())));
        }
        let points = mark.geometry(section, frame)?;
        let mut line = MarkReceipt {
            id: id.to_owned(),
            section,
            tip: tip.to_owned(),
            status: Status::Unread,
            brushes: Vec::new(),
            generated: Vec::new(),
            why: None,
            note: mark.note.clone(),
            carried: BTreeMap::new(),
        };
        if !(section.vocabulary().contains(&tip) && SUPPORTED.contains(&tip)) {
            if mark.brush.is_some() {
                return Err(Refusal::new(format!("{id}.brush"), "a mark that is not generated cannot replace a brush"));
            }
            line.status = if plan::known(tip) { Status::Unsupported } else { Status::Unread };
            line.why = Some(if plan::known(tip) {
                format!("{tip} is not generated yet; the block-out keeps what it has there")
            } else {
                format!("{tip} is not in the tip vocabulary; kept as a note")
            });
            line.carried = carried(mark);
            marks.push(line);
            continue;
        }
        makers += 1;
        let candidate = brush(mark, tip, &points, frame)?;
        let target = candidate.id.clone();
        if !claimed.insert(target.clone()) {
            return Err(Refusal::new(id, format!("two marks make brush {target}")));
        }
        line.brushes = vec![target.clone()];
        let ours = options
            .last
            .and_then(|r| r.generated(&target))
            .filter(|(by, _)| *by == id)
            .map(|(_, b)| b.clone());
        if !wanted(id) {
            line.status = Status::Kept;
            line.why = Some("not in `only`".into());
            if let Some(prior) = options.last.and_then(|r| r.mark(id)) {
                line.brushes = prior.brushes.clone();
                line.generated = prior.generated.clone();
            }
            marks.push(line);
            continue;
        }
        match (source.brush(&target), ours) {
            (Some(now), Some(made)) if *now != made => {
                line.status = Status::Conflict;
                line.why = Some(format!("{target} was edited by hand since it was generated; it is left as it is"));
                line.generated = vec![made];
            }
            (None, Some(made)) => {
                line.status = Status::Conflict;
                line.why = Some(format!("{target} was removed by hand since it was generated; it is not made again"));
                line.generated = vec![made];
            }
            (Some(now), Some(_)) => {
                line.status = if *now == candidate { Status::Unchanged } else { Status::Proposed };
                line.generated = vec![candidate.clone()];
                pending.push(candidate);
            }
            (Some(now), None) => {
                if mark.brush.is_none() {
                    return Err(Refusal::new(
                        id,
                        format!("the block-out has a brush {target}; name it in `brush` to replace it"),
                    ));
                }
                if now.form != Form::Structure {
                    return Err(Refusal::new(
                        format!("{id}.brush"),
                        format!("{target} is a {} brush; only structure brushes are replaced", now.form.name()),
                    ));
                }
                line.status = if *now == candidate { Status::Unchanged } else { Status::Proposed };
                line.generated = vec![candidate.clone()];
                pending.push(candidate);
            }
            (None, None) => {
                if mark.brush.is_some() {
                    return Err(Refusal::new(
                        format!("{id}.brush"),
                        format!("{target} is not in the block-out to be replaced; leave `brush` out to make it new"),
                    ));
                }
                line.status = Status::Proposed;
                line.generated = vec![candidate.clone()];
                pending.push(candidate);
            }
        }
        marks.push(line);
    }
    if makers == 0 {
        return Err(Refusal::new(
            "plan",
            format!("no mark the generator makes ({}); nothing to propose", SUPPORTED.join(", ")),
        ));
    }

    let mut document = source.clone();
    let mut fresh = Vec::new();
    for b in pending {
        match document.brushes.iter_mut().find(|x| x.id == b.id) {
            Some(slot) => *slot = b,
            None => fresh.push(b),
        }
    }
    document.brushes.extend(fresh);
    document.check().map_err(|e| Refusal::new("proposal", e.to_string()))?;

    let changed = document
        .brushes
        .iter()
        .filter(|b| source.brush(&b.id) != Some(*b))
        .map(|b| b.id.clone())
        .collect();
    let left = options
        .last
        .map(|r| {
            r.marks
                .iter()
                .filter(|m| plan.mark(&m.id).is_none())
                .map(|m| Left {
                    mark: m.id.clone(),
                    brushes: m.brushes.iter().filter(|b| source.brush(b).is_some()).cloned().collect(),
                })
                .filter(|l| !l.brushes.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let receipt = Receipt {
        schema: SCHEMA,
        seed: options.seed,
        source_revision: revision(source),
        plan_revision: digest(&plan.to_yaml()),
        proposal_revision: revision(&document),
        marks,
        changed,
        left,
    };
    Ok(Proposal { document, receipt })
}

/// An unsupported or unread mark's fields past its id and tip, kept.
fn carried(mark: &Mark) -> BTreeMap<String, Value> {
    let mut v = serde_json::to_value(mark).unwrap_or(Value::Null);
    let mut out = BTreeMap::new();
    if let Value::Object(map) = &mut v {
        for (k, x) in std::mem::take(map) {
            if !matches!(k.as_str(), "id" | "tip" | "note") {
                out.insert(k, x);
            }
        }
    }
    out
}

/// The brush a supported mark makes.
fn brush(mark: &Mark, tip: &str, points: &[[i32; 2]], frame: [i32; 4]) -> Result<Brush> {
    let id = mark.id.as_str();
    let path = tip == "footpath";
    let mut allowed = vec!["note", "brush", "bottom", "height", "group", "faces"];
    allowed.extend(if path { ["points", "width"].as_slice() } else { ["outline"].as_slice() });
    let stray: Vec<&str> = mark.fields().into_iter().filter(|f| !allowed.contains(f)).collect();
    if !stray.is_empty() {
        return Err(Refusal::new(id, format!("a {tip} mark does not take {}", stray.join(", "))));
    }
    let height = hundredths(
        mark.height.ok_or_else(|| Refusal::new(format!("{id}.height"), "required, world units"))?,
        &format!("{id}.height"),
    )?;
    let bottom = hundredths(mark.bottom.unwrap_or(0.0), &format!("{id}.bottom"))?;
    let (at, size, yaw, shape) = if path {
        let width = hundredths(
            mark.width.ok_or_else(|| Refusal::new(format!("{id}.width"), "required, world units"))?,
            &format!("{id}.width"),
        )?;
        let (at, size, yaw) = ramp(points, width, id)?;
        (at, size, yaw, Shape::Ramp)
    } else {
        let (at, size) = rectangle(points, id)?;
        (at, size, 0.0, Shape::Block)
    };
    let dims = [size[0], size[1], height];
    if dims.iter().any(|d| !(i32::from(MIN)..=i32::from(MAX)).contains(d)) {
        return Err(Refusal::new(
            id,
            format!("each side of the brush must be {} to {} world units", f32::from(MIN) / 100.0, f32::from(MAX) / 100.0),
        ));
    }
    if (0..2).any(|i| at[i] < frame[i] || at[i] + size[i] > frame[i + 2]) {
        return Err(Refusal::new(id, "the brush it makes reaches outside the plan"));
    }
    let brush_id = word(mark.brush.as_deref().unwrap_or(id), &format!("{id}.brush"))?.to_owned();
    let group = match &mark.group {
        Some(g) => Some(word(g, &format!("{id}.group"))?.to_owned()),
        None => None,
    };
    for (role, name) in &mark.faces {
        if !blockout_build::doc::ROLES.contains(&role.as_str()) || name.trim().is_empty() {
            return Err(Refusal::new(
                format!("{id}.faces"),
                format!("named materials by role ({})", blockout_build::doc::ROLES.join(", ")),
            ));
        }
    }
    // Whole hundredths over 100: one IEEE division, the bits `-4.6` reads as.
    let world = |h: i32| h as f32 / 100.0;
    Ok(Brush {
        id: brush_id,
        kind: None,
        shape,
        size: dims.map(|d| d as u16),
        param: 0,
        at: [world(at[0]), world(at[1]), world(bottom)],
        yaw,
        form: Form::Structure,
        faces: mark.faces.clone(),
        group,
    })
}

/// A region of four axis-aligned corners in perimeter order: its lowest
/// corner and its size, hundredths.
fn rectangle(points: &[[i32; 2]], id: &str) -> Result<([i32; 2], [i32; 2])> {
    let xs = points.iter().map(|p| p[0]);
    let ys = points.iter().map(|p| p[1]);
    let (lo_x, hi_x) = (xs.clone().min().unwrap_or(0), xs.max().unwrap_or(0));
    let (lo_y, hi_y) = (ys.clone().min().unwrap_or(0), ys.max().unwrap_or(0));
    let mut corners = vec![[lo_x, lo_y], [lo_x, hi_y], [hi_x, lo_y], [hi_x, hi_y]];
    let mut have = points.to_vec();
    corners.sort();
    have.sort();
    let edges = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .all(|(a, b)| (a[0] == b[0]) != (a[1] == b[1]));
    if have != corners || !edges {
        return Err(Refusal::new(
            format!("{id}.outline"),
            "four axis-aligned corners in perimeter order (other outlines are not generated yet)",
        ));
    }
    Ok(([lo_x, lo_y], [hi_x - lo_x, hi_y - lo_y]))
}

/// A straight east or west path as a ramp rising from its first point to
/// its last: its lowest corner, size and turn.
fn ramp(points: &[[i32; 2]], width: i32, id: &str) -> Result<([i32; 2], [i32; 2], f32)> {
    let at = format!("{id}.points");
    let [start, end] = points else {
        return Err(Refusal::new(at, "a ramp is two points, its low end then its high end"));
    };
    let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
    if dy != 0 || dx == 0 {
        return Err(Refusal::new(at, "an east or west run (other directions are not generated yet)"));
    }
    if width % 2 != 0 {
        return Err(Refusal::new(format!("{id}.width"), "an even number of hundredths, so the path stays its middle"));
    }
    let yaw = if dx < 0 { 180.0 } else { 0.0 };
    Ok(([start[0].min(end[0]), start[1] - width / 2], [dx.abs(), width], yaw))
}
