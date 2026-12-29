//! The Plan (docs/apps/studio/blockout.md, "Sketch to terrain"): a map's
//! `sources/<map>/plan.yaml`, the proposals `plan_gen::generate` makes of it
//! (or of a staged draft, `app::plan_draft`) over the block-out document,
//! and Accept.
//!
//! Nothing is written before Accept but `plan.set`'s plan. A proposal holds
//! the candidate document, its receipt (what each mark made, what it left
//! and why), the candidate's build and, for a draft's, the draft digest it
//! was generated from. Accept is one step of the block-out's undo
//! ([`super::blockout::Blockout::commit_with`]): `blockout.yaml` and the
//! receipt, `plan.receipt.json`, and for a draft its `plan.yaml` and, with a
//! sketch, `sketch.png` and `sketch.yaml`, written together or not at all.
//! It is refused when the document has changed since the proposal was made
//! (the receipt's `source_revision`), and a draft's when the draft has
//! changed or its read is no longer approved (docs/apps/studio/concepts.md,
//! "Ownership and Accept").
//!
//! The receipt of the proposal last accepted is read from the package, so a
//! later generation tells a brush a person edited from one its mark made.

use std::collections::BTreeMap;
use std::path::PathBuf;

use agent_proto::RpcError;
use blockout_build::{Document, Starter};
use hostfs as fs;
use plan_gen::sketch::Record;
use plan_gen::{Options, Plan, Proposal, Receipt, Section, Status};
use serde_json::{Value, json};

use super::App;
use super::plan_draft::{Draft, Lineage, RECEIPT_FILE, SKETCH_FILE, SKETCH_PNG};
use super::plan_refused::{code, err};

/// The plan's file beside the package's `blockout.yaml`.
pub const PLAN_FILE: &str = "plan.yaml";

/// Where a proposal stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Made; Accept may take it.
    Ready,
    /// The plan was refused: `outcome` says why.
    Refused,
    Accepted,
    Discarded,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Ready => "ready",
            State::Refused => "refused",
            State::Accepted => "accepted",
            State::Discarded => "discarded",
        }
    }
}

/// The draft a proposal was generated from, at its digest then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub draft: u64,
    pub digest: String,
}

/// One `plan.generate`.
#[derive(Clone, Debug)]
pub struct Generated {
    pub id: u64,
    pub map: String,
    pub outcome: Result<Proposal, String>,
    /// The candidate's build, as the Draft preview reports it.
    pub check: Value,
    pub state: State,
    /// The draft it was generated from; none for the package's plan.
    pub draft: Option<Pin>,
}

/// The Plan's state.
#[derive(Debug)]
pub struct Plans {
    /// The package whose plan this is.
    pub map: Option<String>,
    pub plan: Option<Plan>,
    /// Whether the World draws the Plan layer.
    pub show: bool,
    results: Vec<Generated>,
    next: u64,
    accepted: BTreeMap<String, Receipt>,
    /// The Plan bench's drafts, one a package at most (`app::plan_draft`).
    pub drafts: Vec<Draft>,
    pub next_draft: u64,
    /// The Plan tool: hand-drawn marks on the draft (`app::plan_marks`).
    pub tool: super::plan_marks::Tool,
}

impl Default for Plans {
    fn default() -> Self {
        Self {
            map: None,
            plan: None,
            show: true,
            results: Vec::new(),
            next: 0,
            accepted: BTreeMap::new(),
            drafts: Vec::new(),
            next_draft: 0,
            tool: Default::default(),
        }
    }
}

impl Plans {
    /// Proposal `id`, or the latest.
    pub fn result(&self, id: Option<u64>) -> Option<&Generated> {
        match id {
            Some(id) => self.results.iter().find(|g| g.id == id),
            None => self.results.last(),
        }
    }

    /// The latest proposal for `map` that Accept may still take.
    pub fn ready(&self, map: &str) -> Option<&Generated> {
        self.results.iter().rev().find(|g| g.map == map && g.state == State::Ready)
    }

    /// Another level is shown: the plan that is followed and the mark in hand
    /// are of the last. Drafts and proposals know their map and wait for it.
    pub(super) fn left(&mut self) {
        (self.map, self.plan) = (None, None);
        let tool = &mut self.tool;
        (tool.kind, tool.picked, tool.drag, tool.scale) = (None, None, None, None);
        tool.path.clear();
    }

    /// Another map is called `map` now, which has no plan of this one's.
    pub(super) fn forget(&mut self, map: &str) {
        if self.map.as_deref() == Some(map) {
            (self.map, self.plan) = (None, None);
        }
        self.results.retain(|g| g.map != map);
        self.drafts.retain(|d| d.map != map);
        self.accepted.remove(map);
    }

    /// The receipt last accepted into `map`.
    pub fn accepted(&self, map: &str) -> Option<&Receipt> {
        self.accepted.get(map)
    }
}

/// The candidate's build, as `blockout.mode`'s `preview` answers it.
fn check_of(doc: &Document) -> Value {
    match Starter::builtin().map_err(blockout_build::Error::from).and_then(|s| blockout_build::build(doc, &s)) {
        Ok(b) => json!({
            "ok": b.report.problems.is_empty(),
            "faces": b.brushed.mesh.faces.len(),
            "triangles": b.report.triangles,
            "buried": b.report.buried,
            "problems": b.report.problems,
        }),
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    }
}

/// A value's JSON text read back, with each `f32` as its shortest decimal (`0.6`, as
/// `blockout.yaml` writes it), not widened to `f64` (`0.6000000238418579`),
/// which `serde_json::to_value` does.
fn exact(text: serde_json::Result<String>) -> Value {
    text.ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null)
}

/// What a proposal says, as `plan.result` answers it: `will_write` are the
/// files its Accept writes ([`App::plan_will_write`]).
pub fn result_json(g: &Generated, will_write: &[PathBuf]) -> Value {
    let base = json!({
        "id": g.id,
        "map": g.map,
        "state": g.state.name(),
        "draft": g.draft.as_ref().map(|p| p.draft),
        "draft_digest": g.draft.as_ref().map(|p| p.digest.clone()),
    });
    let Value::Object(mut out) = base else { unreachable!() };
    match &g.outcome {
        Err(why) => {
            out.insert("refused".into(), json!(why));
        }
        Ok(p) => {
            let r = &p.receipt;
            let names = |s: Status| r.of(s).map(|m| m.id.clone()).collect::<Vec<_>>();
            let mut counts = serde_json::Map::new();
            for s in [Status::Proposed, Status::Unchanged, Status::Kept, Status::Conflict, Status::Unsupported, Status::Unread] {
                counts.insert(s.name().into(), json!(r.of(s).count()));
            }
            counts.insert("brushes".into(), json!(p.document.brushes.len()));
            counts.insert("changed".into(), json!(r.changed.len()));
            let conflicts: Vec<_> = r.of(Status::Conflict).map(|m| json!({"mark": m.id, "why": m.why})).collect();
            out.insert("counts".into(), Value::Object(counts));
            out.insert("changed".into(), json!(r.changed));
            out.insert("brushes".into(), exact(serde_json::to_string(&r.changed.iter().filter_map(|id| p.document.brush(id)).collect::<Vec<_>>())));
            out.insert("unsupported".into(), json!(names(Status::Unsupported)));
            out.insert("unread".into(), json!(names(Status::Unread)));
            out.insert("conflicts".into(), json!(conflicts));
            out.insert("receipt".into(), exact(serde_json::to_string(r)));
            out.insert("check".into(), g.check.clone());
            // No render is made yet: the Plan layer shows the candidate in the World.
            out.insert("renders".into(), json!([]));
            out.insert("will_write".into(), json!(will_write.iter().map(|p| p.display().to_string()).collect::<Vec<_>>()));
        }
    }
    Value::Object(out)
}

/// One mark as the Plan layer draws it: its outline or line on the ground,
/// whether it closes, its label and how it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub id: String,
    pub points: Vec<[f32; 2]>,
    pub closed: bool,
    pub label: String,
    pub status: Option<Status>,
}

/// The marks of `plan` to draw, each labelled with its tip and, when the
/// receipt says it makes nothing, why in a word (`unsupported`, `unread`,
/// `conflict`).
pub fn drawn(plan: &Plan, receipt: Option<&Receipt>) -> Vec<Drawn> {
    plan.marks()
        .map(|(section, m)| {
            let points: Vec<[f32; 2]> = match section {
                Section::Regions => m.outline.clone().unwrap_or_default(),
                Section::Paths => m.points.clone().unwrap_or_default(),
                Section::Points => m.at.into_iter().collect(),
            }
            .into_iter()
            .map(|p| [p[0] as f32, p[1] as f32])
            .collect();
            let status = receipt.and_then(|r| r.mark(&m.id)).map(|r| r.status);
            let label = match status {
                Some(s @ (Status::Unsupported | Status::Unread | Status::Conflict)) => format!("{} ({}, {})", m.id, m.tip, s.name()),
                _ => format!("{} ({})", m.id, m.tip),
            };
            Drawn { id: m.id.clone(), points, closed: section == Section::Regions, label, status }
        })
        .collect()
}

// The App's side.

impl App {
    /// `sources/<map>/plan.yaml` of the block-out document being followed.
    pub fn plan_path(&self) -> Option<PathBuf> {
        self.blockout.path().map(|p| p.with_file_name(PLAN_FILE))
    }

    /// Follows `map`'s block-out document (`blockout_follow`) and its plan,
    /// read from the package when the Plan holds none for it.
    pub fn plan_follow(&mut self, map: Option<&str>) -> Result<(), RpcError> {
        self.blockout_follow(map)?;
        let name = self.blockout.map().map(str::to_owned);
        if self.plan.map != name {
            self.plan.map = name;
            self.plan.plan = None;
            self.plan_read_files().map_err(|e| err(code::FAILED, e))?;
        }
        Ok(())
    }

    /// Reads the followed package's `plan.yaml` and `plan.receipt.json`
    /// into the Plan: none of either when the package has no such file.
    fn plan_read_files(&mut self) -> Result<(), String> {
        let (Some(path), Some(map)) = (self.plan_path(), self.blockout.map().map(str::to_owned)) else {
            return Ok(());
        };
        let text = |p: &std::path::Path| -> Result<Option<String>, String> {
            match fs::read_to_string(p) {
                Ok(t) => Ok(Some(t)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(format!("{}: {e}", p.display())),
            }
        };
        self.plan.plan = match text(&path)? {
            Some(t) => Some(Plan::parse(&t).map_err(|e| format!("{}: {e}", path.display()))?),
            None => None,
        };
        let receipt = path.with_file_name(RECEIPT_FILE);
        match text(&receipt)? {
            Some(t) => {
                let r: Receipt = serde_json::from_str(&t).map_err(|e| format!("{}: {e}", receipt.display()))?;
                self.plan.accepted.insert(map, r);
            }
            None => {
                self.plan.accepted.remove(&map);
            }
        }
        Ok(())
    }

    /// Reads the plan and its receipt again after Undo or Redo of the
    /// block-out wrote them back.
    pub(super) fn plan_reload(&mut self) {
        if self.plan.map.is_none() || self.plan.map.as_deref() != self.blockout.map() {
            return;
        }
        if let Err(e) = self.plan_read_files() {
            self.error(format!("plan: {e}"));
        }
    }

    /// The files proposal `g`'s Accept writes: the block-out, the receipt,
    /// and for a draft's its plan and, with a sketch, its picture and record.
    pub fn plan_will_write(&self, g: &Generated) -> Vec<PathBuf> {
        let Some(doc) = self.blockout.path().filter(|_| self.blockout.map() == Some(g.map.as_str())) else {
            return Vec::new();
        };
        let mut out = vec![doc.to_path_buf(), doc.with_file_name(RECEIPT_FILE)];
        if let Some(pin) = &g.draft {
            out.push(doc.with_file_name(PLAN_FILE));
            if self.plan.draft(pin.draft).is_some_and(|d| d.underlay.is_some()) {
                out.push(doc.with_file_name(SKETCH_PNG));
                out.push(doc.with_file_name(SKETCH_FILE));
            }
        }
        out
    }

    /// Makes `plan` the package's plan and writes it.
    pub fn plan_set(&mut self, plan: Plan) -> Result<PathBuf, RpcError> {
        let path = self.plan_path().ok_or_else(|| err(code::NO_DOCUMENT, "no block-out document is open"))?;
        fs::write(&path, plan.to_yaml()).map_err(|e| err(code::FAILED, format!("{}: {e}", path.display())))?;
        self.plan.plan = Some(plan);
        self.plan.show = true;
        Ok(path)
    }

    /// Generates a proposal from the plan over the document as it is now:
    /// the package's plan, or draft `draft`'s staged one. A draft that is an
    /// agent's read generates only once the owner has approved it as it is
    /// now (REFUSED before). A refused plan is a proposal too:
    /// `plan.result` says why.
    pub fn plan_generate(&mut self, seed: u64, only: Option<Vec<String>>, draft: Option<u64>) -> Result<u64, RpcError> {
        let (plan, pin) = match draft {
            None => (
                self.plan.plan.clone().ok_or_else(|| err(code::NO_DOCUMENT, "no plan; plan.set gives one"))?,
                None,
            ),
            Some(id) => {
                let i = self.plan_draft_index(Some(id))?;
                let d = &self.plan.drafts[i];
                let plan = d
                    .plan
                    .clone()
                    .ok_or_else(|| err(code::NO_DOCUMENT, format!("draft {id} has no marks; plan.draft stages them")))?;
                if !d.cleared() {
                    let why = match &d.approved {
                        Some(a) => format!("draft {id} has changed since review {} approved its read", a.review),
                        None => format!("draft {id}'s read is not approved"),
                    };
                    return Err(err(
                        code::REFUSED,
                        format!("{why}: review.add {{kind: plan_read, target: {{draft: {id}}}}} and wait for the owner's verdict"),
                    ));
                }
                (plan, Some(Pin { draft: id, digest: d.digest() }))
            }
        };
        let doc = self.blockout.doc().ok_or_else(|| err(code::NO_DOCUMENT, "no block-out document is open"))?;
        let map = self.blockout.map().unwrap_or_default().to_owned();
        let options = Options { only: only.as_deref(), last: self.plan.accepted.get(&map), seed };
        let outcome = plan_gen::generate(&plan, doc, options).map_err(|e| e.to_string());
        let check = outcome.as_ref().map_or(Value::Null, |p| check_of(&p.document));
        let state = if outcome.is_ok() { State::Ready } else { State::Refused };
        self.plan.next += 1;
        let id = self.plan.next;
        self.plan.results.push(Generated { id, map, outcome, check, state, draft: pin });
        Ok(id)
    }

    /// Writes proposal `id`'s document as one undo step of the block-out,
    /// unless the document has changed since it was generated.
    pub fn plan_accept(&mut self, id: u64) -> Result<(), RpcError> {
        let g = self
            .plan
            .result(Some(id))
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("no proposal {id}")))?;
        let proposal = match (&g.outcome, g.state) {
            (Ok(p), State::Ready) => p.clone(),
            (Err(why), _) => return Err(err(code::REFUSED, format!("proposal {id} was refused: {why}"))),
            (Ok(_), s) => return Err(err(code::REFUSED, format!("proposal {id} is {}", s.name()))),
        };
        if self.blockout.map() != Some(g.map.as_str()) {
            return Err(err(code::REFUSED, format!("proposal {id} is for {}; the block-out open is another", g.map)));
        }
        let map = g.map.clone();
        let pin = g.draft.clone();
        let since = proposal.receipt.source_revision.clone();
        let Proposal { document, receipt } = proposal;
        let doc_path = self
            .blockout
            .path()
            .map(std::path::Path::to_path_buf)
            .ok_or_else(|| err(code::NO_DOCUMENT, "no block-out document is open"))?;
        if self.blockout.doc().is_some_and(|d| plan_gen::revision(d) != since) {
            return Err(err(
                code::REFUSED,
                format!("the block-out changed after proposal {id} was generated; generate again"),
            ));
        }
        // What is written with the block-out, in one step.
        let mut files: Vec<(PathBuf, Vec<u8>)> = vec![(doc_path.with_file_name(RECEIPT_FILE), receipt.to_json().into_bytes())];
        let mut published_plan = None;
        if let Some(pin) = &pin {
            let d = self.plan.draft(pin.draft).ok_or_else(|| {
                err(code::REFUSED, format!("draft {} of proposal {id} is gone; stage it again", pin.draft))
            })?;
            if d.digest() != pin.digest {
                return Err(err(
                    code::REFUSED,
                    format!("draft {} has changed since proposal {id} was generated from it; generate again", pin.draft),
                ));
            }
            if !d.cleared() {
                return Err(err(code::REFUSED, format!("draft {}'s read is no longer approved", pin.draft)));
            }
            let plan = d.plan.clone().ok_or_else(|| err(code::REFUSED, format!("draft {} has no marks", pin.draft)))?;
            files.push((doc_path.with_file_name(PLAN_FILE), plan.to_yaml().into_bytes()));
            if let Some(u) = &d.underlay {
                let record = Record {
                    image: SKETCH_PNG.to_owned(),
                    image_digest: u.digest.clone(),
                    calibration: u.calibration,
                    transform: u.transform,
                    read_digest: pin.digest.clone(),
                    lineage: d.lineage.name().to_owned(),
                    review: match d.lineage {
                        Lineage::Agent => d.approved.as_ref().map(|a| a.review),
                        Lineage::Hand => None,
                    },
                };
                files.push((doc_path.with_file_name(SKETCH_PNG), u.png.clone()));
                files.push((doc_path.with_file_name(SKETCH_FILE), record.to_yaml().into_bytes()));
            }
            published_plan = Some(plan);
        }
        self.blockout
            .commit_with(&self.tool_store(), document, format!("accept plan proposal {id}"), files)
            .map_err(|e| err(code::FAILED, e))?;
        self.plan.accepted.insert(map, receipt);
        if let Some(plan) = published_plan {
            self.plan.plan = Some(plan);
        }
        if let Some(g) = self.plan.results.iter_mut().find(|g| g.id == id) {
            g.state = State::Accepted;
        }
        Ok(())
    }

    /// Drops proposal `id`; nothing was written for it.
    pub fn plan_discard(&mut self, id: u64) -> Result<(), RpcError> {
        let g = self
            .plan
            .results
            .iter_mut()
            .find(|g| g.id == id)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("no proposal {id}")))?;
        if g.state == State::Accepted {
            return Err(err(code::REFUSED, format!("proposal {id} was accepted; undo takes it back")));
        }
        g.state = State::Discarded;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use plan_gen::fixtures::{BOARDING_LOCK_PLAN, BOARDING_LOCK_SOURCE};

    #[test]
    fn the_layer_labels_what_the_generator_does_not_make() {
        let plan = Plan::parse(BOARDING_LOCK_PLAN).unwrap();
        let source = Document::parse(BOARDING_LOCK_SOURCE).unwrap();
        let p = plan_gen::generate(&plan, &source, Options::default()).unwrap();
        let d = drawn(&plan, Some(&p.receipt));
        assert_eq!(d.len(), 7);
        let by = |id: &str| d.iter().find(|m| m.id == id).unwrap();
        assert!(by("cargo-west").closed);
        assert_eq!(by("cargo-west").points.len(), 4);
        assert_eq!(by("cargo-west").label, "cargo-west (cover)");
        assert_eq!(by("service-way").label, "service-way (tunnel, unsupported)");
        assert!(!by("service-way").closed);
        assert_eq!(by("boarding-beat").label, "boarding-beat (story-beat, unread)");
        assert_eq!(by("boarding-beat").points, vec![[7.75, 0.1]]);
        // Before any generation the marks are drawn with their tips alone.
        assert_eq!(drawn(&plan, None)[5].label, "service-way (tunnel)");
    }
}
