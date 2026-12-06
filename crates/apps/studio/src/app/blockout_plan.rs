//! The Plan (docs/apps/studio/blockout.md, "Sketch to terrain"): a map's
//! `sources/<map>/plan.yaml`, the proposals `plan_gen::generate` makes of it
//! over the block-out document, and Accept.
//!
//! Nothing is written before Accept but the plan itself. A proposal holds
//! the candidate document, its receipt (what each mark made, what it left
//! and why) and the candidate's build. Accept goes through
//! [`App::blockout_edit`], so it is one step of the block-out's undo, and is
//! refused when the document has changed since the proposal was made (the
//! receipt's `source_revision`): a late proposal never overwrites an edit
//! made after it.
//!
//! The receipt of the proposal last accepted is kept here, by package, so a
//! later generation tells a brush a person edited from one its mark made;
//! it is not written to the package until the sources and the receipt can
//! share one undo step.

use std::collections::BTreeMap;
use std::path::PathBuf;

use agent_proto::RpcError;
use blockout_build::{Document, Starter};
use plan_gen::{Options, Plan, Proposal, Receipt, Section, Status};
use serde_json::{Value, json};
use studio_proto::code;

use super::App;
use crate::api::err;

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

/// One `plan.generate`.
#[derive(Clone, Debug)]
pub struct Generated {
    pub id: u64,
    pub map: String,
    pub outcome: Result<Proposal, String>,
    /// The candidate's build, as the Draft preview reports it.
    pub check: Value,
    pub state: State,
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
}

impl Default for Plans {
    fn default() -> Self {
        Self { map: None, plan: None, show: true, results: Vec::new(), next: 0, accepted: BTreeMap::new() }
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

    /// The receipt last accepted into `map`.
    pub fn accepted(&self, map: &str) -> Option<&Receipt> {
        self.accepted.get(map)
    }
}

/// The candidate's build, as `blockout.mode`'s `preview` answers it.
fn check_of(doc: &Document) -> Value {
    match Starter::builtin().and_then(|s| blockout_build::build(doc, &s)) {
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

/// What a proposal says, as `plan.result` answers it.
pub fn result_json(g: &Generated, path: Option<&std::path::Path>) -> Value {
    let base = json!({ "id": g.id, "map": g.map, "state": g.state.name() });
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
            out.insert("will_write".into(), json!(path.map(|p| vec![p.display().to_string()]).unwrap_or_default()));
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
            if let Some(path) = self.plan_path().filter(|p| p.is_file()) {
                let text = std::fs::read_to_string(&path).map_err(|e| err(code::FAILED, format!("{}: {e}", path.display())))?;
                let plan = Plan::parse(&text).map_err(|e| err(code::FAILED, format!("{}: {e}", path.display())))?;
                self.plan.plan = Some(plan);
            }
        }
        Ok(())
    }

    /// Makes `plan` the package's plan and writes it.
    pub fn plan_set(&mut self, plan: Plan) -> Result<PathBuf, RpcError> {
        let path = self.plan_path().ok_or_else(|| err(code::NO_DOCUMENT, "no block-out document is open"))?;
        std::fs::write(&path, plan.to_yaml()).map_err(|e| err(code::FAILED, format!("{}: {e}", path.display())))?;
        self.plan.plan = Some(plan);
        self.plan.show = true;
        Ok(path)
    }

    /// Generates a proposal from the plan over the document as it is now.
    /// A refused plan is a proposal too: `plan.result` says why.
    pub fn plan_generate(&mut self, seed: u64, only: Option<Vec<String>>) -> Result<u64, RpcError> {
        let plan = self.plan.plan.as_ref().ok_or_else(|| err(code::NO_DOCUMENT, "no plan; plan.set gives one"))?;
        let doc = self.blockout.doc().ok_or_else(|| err(code::NO_DOCUMENT, "no block-out document is open"))?;
        let map = self.blockout.map().unwrap_or_default().to_owned();
        let options = Options { only: only.as_deref(), last: self.plan.accepted.get(&map), seed };
        let outcome = plan_gen::generate(plan, doc, options).map_err(|e| e.to_string());
        let check = outcome.as_ref().map_or(Value::Null, |p| check_of(&p.document));
        let state = if outcome.is_ok() { State::Ready } else { State::Refused };
        self.plan.next += 1;
        let id = self.plan.next;
        self.plan.results.push(Generated { id, map, outcome, check, state });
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
        let since = proposal.receipt.source_revision.clone();
        let Proposal { document, receipt } = proposal;
        self.blockout_edit(|d| {
            if plan_gen::revision(d) != since {
                return Err(format!(
                    "the block-out changed after proposal {id} was generated; generate again"
                ));
            }
            Ok((document, format!("accept plan proposal {id}"), ()))
        })
        .map_err(|e| err(code::REFUSED, e))?;
        self.plan.accepted.insert(map, receipt);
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
