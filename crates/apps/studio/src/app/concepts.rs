//! Block-out to concepts, the App's side of the "One painting" slice
//! (docs/apps/studio/concepts.md, "Flow 2", "Ownership and Accept"): the
//! estimates and sets the socket's `concept.*` start and read
//! (`api::concepts`), and the owner's Choose and Accept, which only the
//! window runs ([`ConceptAction`], the Review panel's Accept on a
//! `concept_set` item).
//!
//! | Step | What it does | Writes |
//! |---|---|---|
//! | Estimate | Follows the package's block-out, builds it, draws the clay and ID passes of one pinned eye view (`concepts::passes`), checks the brief or `unbriefed`, the steering and the count, and freezes the request under a digest | the staged passes in the cache |
//! | Generate | Checks the estimate is still the block-out's and its staged clay still its digest, then paints each cell on a thread of its own: a cached sample is reused, the rest go to the source in order. A quota, sign-in or missing-generator error stops the cells after it, keeping those done | each sample in the cache |
//! | Cancel | Stops the cells not yet sent; one already sent finishes and is kept | nothing |
//! | Choose, Keep | The owner's picks: one key, and which paintings to keep | nothing |
//! | Accept | Rechecks every cached input's digest and the destination, then writes the set's files into the package as one step of the block-out's undo (`Blockout::commit_files`) | `sources/<map>/concepts/...`, `.gitattributes` |
//!
//! The source is Codex (the user's ChatGPT allowance) whatever the
//! Keychain holds: an OpenAI key changes nothing here, and no USD is
//! estimated or entered in the ledger. `H2_IMAGEGEN=fake` swaps in the fake
//! source to try the flow.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use agent_proto::RpcError;
use blockout_build::Starter;
use serde_json::{Value, json};
use studio_proto::code;

use super::App;
use super::blockout::{FileChange, put_file};
use crate::api::err;
use crate::concepts::adherence::{self, Score};
use crate::concepts::passes::{self, Eye};
use crate::concepts::{self as c, Briefing, CountError, Steering};
use crate::imagegen::{EditFiles, GenError, GenRequest, ImageSource};

/// Estimates and sets kept in memory.
pub const KEEP: usize = 16;

/// A staged file and its digest.
#[derive(Clone, Debug, PartialEq)]
pub struct Staged {
    pub path: PathBuf,
    pub sha256: String,
}

impl Staged {
    fn write(path: PathBuf, bytes: &[u8]) -> Result<Staged, String> {
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Staged { path, sha256: c::sha256_hex(bytes) })
    }

    /// The staged bytes, when the file still holds them.
    fn read(&self) -> Result<Vec<u8>, String> {
        let bytes = std::fs::read(&self.path).map_err(|_| {
            format!("missing cache: {} is gone; run concept.estimate again to recapture it", self.path.display())
        })?;
        if c::sha256_hex(&bytes) != self.sha256 {
            return Err(format!(
                "{} changed since it was staged; run concept.estimate again to recapture it",
                self.path.display()
            ));
        }
        Ok(bytes)
    }

    fn json(&self) -> Value {
        json!({"path": self.path.display().to_string(), "sha256": self.sha256})
    }
}

/// What `concept.estimate` is asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub map: Option<String>,
    /// The pinned view; `None` takes the World's camera.
    pub eye: Option<Eye>,
    pub candidates: usize,
    /// `codex` (the default) or `openai`.
    pub source: String,
    pub briefing: Briefing,
    pub steering: Steering,
    pub confirm: bool,
}

/// A frozen request: what `concept.generate` sends, by its digest.
#[derive(Clone, Debug, PartialEq)]
pub struct Estimate {
    pub digest: String,
    pub map: String,
    /// The block-out's revision the passes were drawn from.
    pub revision: String,
    pub eye: Eye,
    pub clay: Staged,
    pub ids: Staged,
    pub legend: Staged,
    pub mask: Staged,
    pub candidates: usize,
    pub confirm: bool,
    pub briefing: Briefing,
    pub steering: Steering,
    pub prompt: String,
    /// The size asked of the generator.
    pub size: (u32, u32),
    /// The source selected (`codex`) and the generator that runs it.
    pub source: &'static str,
    pub generator: &'static str,
    /// Each sample's cache identity, in sample order.
    pub keys: Vec<String>,
}

impl Estimate {
    pub fn samples(&self) -> Vec<String> {
        c::samples(self.candidates)
    }

    pub fn json(&self, hits: usize) -> Value {
        json!({
            "estimate": self.digest,
            "map": self.map,
            "revision": self.revision,
            "view": {
                "name": c::VIEW,
                "camera": self.eye.json(),
                "renderer": passes::RECIPE,
            },
            "passes": {
                "clay": self.clay.json(),
                "id": self.ids.json(),
                "legend": self.legend.json(),
                "mask": self.mask.json(),
            },
            "source": self.source,
            "generator": self.generator,
            "accounting": c::CODEX_ACCOUNTING,
            "usd": Value::Null,
            "images": self.candidates,
            "hits": hits,
            "calls": self.candidates - hits,
            "brief": self.briefing.json(),
            "unbriefed": self.briefing.unbriefed(),
            "steering": self.steering.json(),
            "prompt": self.prompt,
            "size": [self.size.0, self.size.1],
            "samples": self.samples(),
        })
    }
}

/// Where a cell stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellState {
    Queued,
    Running,
    Ready,
    Failed,
    Cancelled,
}

impl CellState {
    pub fn name(self) -> &'static str {
        match self {
            CellState::Queued => "queued",
            CellState::Running => "running",
            CellState::Ready => "ready",
            CellState::Failed => "failed",
            CellState::Cancelled => "cancelled",
        }
    }

    fn open(self) -> bool {
        matches!(self, CellState::Queued | CellState::Running)
    }
}

/// A painting made, in the cache.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub painting: PathBuf,
    pub sha256: String,
    pub width: u32,
    pub height: u32,
    pub generator: String,
    pub revised_prompt: Option<String>,
    pub adherence: Score,
}

/// One candidate of the view.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub sample: String,
    pub key: String,
    pub state: CellState,
    /// Why it failed or was not sent.
    pub reason: Option<String>,
    /// The generator's error kind (`quota`, `unauthenticated`, ...).
    pub error: Option<&'static str>,
    pub made: Option<Made>,
    /// Reused from the cache: no call was made for it.
    pub hit: bool,
    /// Sent to the source (accounted for even when cancelled after).
    pub sent: bool,
    pub kept: bool,
}

enum Event {
    Running(usize),
    Done(usize, Result<Made, GenError>, bool),
    NotSent(usize, String, &'static str),
    Cancelled(usize),
}

/// One `concept.generate`.
pub struct Set {
    pub id: String,
    pub request_id: String,
    pub estimate: Estimate,
    pub cells: Vec<Cell>,
    /// The key painting's sample.
    pub key: Option<String>,
    /// Accept's receipt, once accepted.
    pub receipt: Option<Value>,
    cancel: Arc<AtomicBool>,
    rx: Option<mpsc::Receiver<Event>>,
}

impl Set {
    fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        let mut closed = false;
        loop {
            match rx.try_recv() {
                Ok(ev) => apply(&mut self.cells, ev),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    closed = true;
                    break;
                }
            }
        }
        if closed {
            self.rx = None;
            for cell in &mut self.cells {
                if cell.state.open() {
                    cell.state = CellState::Failed;
                    cell.reason = Some("the set's thread stopped without an answer".into());
                }
            }
        }
    }

    pub fn running(&self) -> bool {
        self.cells.iter().any(|c| c.state.open())
    }

    /// `running`, `ready` (every cell painted), `partial`, `failed`,
    /// `cancelled`; `accepted` while its accepted files are in the package.
    pub fn state(&self, published: bool) -> &'static str {
        if self.running() {
            return "running";
        }
        if published {
            return "accepted";
        }
        let ready = self.cells.iter().filter(|c| c.state == CellState::Ready).count();
        if ready == self.cells.len() {
            "ready"
        } else if ready > 0 {
            "partial"
        } else if self.cells.iter().any(|c| c.state == CellState::Cancelled) {
            "cancelled"
        } else {
            "failed"
        }
    }

    pub fn cell(&self, sample: &str) -> Option<&Cell> {
        self.cells.iter().find(|c| c.sample == sample)
    }

    fn report(&self, published: bool) -> Value {
        let e = &self.estimate;
        json!({
            "set": self.id,
            "request_id": self.request_id,
            "map": e.map,
            "state": self.state(published),
            "from": "session",
            "estimate": e.digest,
            "source": e.source,
            "generator": e.generator,
            "accounting": c::CODEX_ACCOUNTING,
            "brief": e.briefing.json(),
            "unbriefed": e.briefing.unbriefed(),
            "view": {"name": c::VIEW, "camera": e.eye.json(), "renderer": passes::RECIPE},
            "clay": e.clay.json(),
            "id": e.ids.json(),
            "legend": e.legend.json(),
            "key": self.key,
            "cells": self.cells.iter().map(|cell| {
                let mut v = json!({
                    "sample": cell.sample,
                    "state": cell.state.name(),
                    "hit": cell.hit,
                    "sent": cell.sent,
                    "kept": cell.kept,
                    "key": self.key.as_deref() == Some(cell.sample.as_str()),
                });
                if let Some(r) = &cell.reason {
                    v["reason"] = json!(r);
                }
                if let Some(k) = cell.error {
                    v["error"] = json!(k);
                }
                if let Some(m) = &cell.made {
                    v["painting"] = json!(m.painting.display().to_string());
                    v["sha256"] = json!(m.sha256);
                    v["size"] = json!([m.width, m.height]);
                    v["generator"] = json!(m.generator);
                    v["revised_prompt"] = json!(m.revised_prompt);
                    v["adherence"] = m.adherence.json();
                }
                v
            }).collect::<Vec<_>>(),
            "receipt": self.receipt,
        })
    }
}

fn apply(cells: &mut [Cell], ev: Event) {
    match ev {
        Event::Running(i) => {
            if let Some(cell) = cells.get_mut(i) {
                cell.state = CellState::Running;
                cell.sent = true;
            }
        }
        Event::Done(i, r, hit) => {
            let Some(cell) = cells.get_mut(i) else { return };
            cell.hit = hit;
            match r {
                Ok(m) => {
                    cell.state = CellState::Ready;
                    cell.made = Some(m);
                    cell.reason = None;
                }
                Err(e) => {
                    cell.state = CellState::Failed;
                    cell.error = Some(e.kind());
                    cell.reason = Some(e.message().to_owned());
                }
            }
        }
        Event::NotSent(i, why, kind) => {
            if let Some(cell) = cells.get_mut(i) {
                cell.state = CellState::Failed;
                cell.error = Some(kind);
                cell.reason = Some(why);
            }
        }
        Event::Cancelled(i) => {
            if let Some(cell) = cells.get_mut(i).filter(|c| c.state == CellState::Queued) {
                cell.state = CellState::Cancelled;
                cell.reason = Some("cancelled before it was sent".into());
            }
        }
    }
}

/// The concept bench's state.
#[derive(Default)]
pub struct Concepts {
    /// The cache root; `None` is `<cache>/studio/concepts`.
    root: Option<PathBuf>,
    /// The Codex slot's source; `None` is the Codex CLI (`fake` with
    /// `H2_IMAGEGEN=fake`).
    source: Option<Arc<dyn ImageSource>>,
    estimates: Vec<Estimate>,
    pub sets: Vec<Set>,
}

impl Concepts {
    /// Replaces the source that runs Codex requests (tests).
    pub fn set_source(&mut self, source: Arc<dyn ImageSource>) {
        self.source = Some(source);
    }

    pub fn set_root(&mut self, root: PathBuf) {
        self.root = Some(root);
    }

    pub fn root(&self) -> PathBuf {
        self.root
            .clone()
            .unwrap_or_else(|| agent_proto::cache_dir().join("studio").join("concepts"))
    }

    fn source(&self) -> Arc<dyn ImageSource> {
        if let Some(s) = &self.source {
            return Arc::clone(s);
        }
        match std::env::var(crate::imagegen::SOURCE_ENV).as_deref() {
            Ok("fake") => Arc::new(crate::imagegen::fake::FakeSource::new()),
            _ => Arc::new(crate::imagegen::codex::CodexCli::default()),
        }
    }

    pub fn estimate(&self, digest: &str) -> Option<&Estimate> {
        self.estimates.iter().find(|e| e.digest == digest)
    }

    pub fn set(&self, id: &str) -> Option<&Set> {
        self.sets.iter().find(|s| s.id == id)
    }

    fn set_mut(&mut self, id: &str) -> Option<&mut Set> {
        self.sets.iter_mut().find(|s| s.id == id)
    }

    /// Collects what the sets' threads finished.
    pub fn poll(&mut self) {
        for s in &mut self.sets {
            s.poll();
        }
    }

    fn sample_dir(&self, key: &str) -> PathBuf {
        self.root().join("samples").join(key)
    }

    /// How many of `keys` the cache holds a painting for.
    fn hits(&self, keys: &[String]) -> usize {
        keys.iter().filter(|k| cached(&self.sample_dir(k)).is_some()).count()
    }
}

/// A sample's painting and record in its cache directory, when both are
/// there and agree.
fn cached(dir: &Path) -> Option<(Vec<u8>, Value)> {
    let bytes = std::fs::read(dir.join("painting.png")).ok()?;
    let meta: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("sample.json")).ok()?).ok()?;
    (meta["sha256"].as_str() == Some(c::sha256_hex(&bytes).as_str())).then_some((bytes, meta))
}

/// The passes a worker scores against.
struct Clay {
    rgba: Vec<u8>,
    ids: Vec<u32>,
    width: u32,
    height: u32,
}

fn made_of(dir: &Path, bytes: &[u8], meta: &Value, clay: &Clay) -> Result<Made, GenError> {
    let (w, h, rgba) = bitmap_edit::decode_png(bytes)
        .map_err(|e| GenError::NoImage(format!("the painting is not a PNG Studio reads: {e}")))?;
    Ok(Made {
        painting: dir.join("painting.png"),
        sha256: c::sha256_hex(bytes),
        width: w,
        height: h,
        generator: meta["generator"].as_str().unwrap_or_default().to_owned(),
        revised_prompt: meta["revised_prompt"].as_str().map(str::to_owned),
        adherence: adherence::score(&clay.rgba, &clay.ids, clay.width, clay.height, &rgba, w, h),
    })
}

struct Job {
    index: usize,
    dir: PathBuf,
    req: GenRequest,
}

/// The set's thread: each cell in order, from the cache or the source.
fn dispatch(source: Arc<dyn ImageSource>, jobs: Vec<Job>, clay: Clay, cancel: Arc<AtomicBool>, tx: mpsc::Sender<Event>) {
    let mut stopped: Option<(String, &'static str)> = None;
    for job in jobs {
        let i = job.index;
        if cancel.load(Ordering::SeqCst) {
            let _ = tx.send(Event::Cancelled(i));
            continue;
        }
        if let Some((why, kind)) = &stopped {
            let _ = tx.send(Event::NotSent(i, why.clone(), *kind));
            continue;
        }
        if let Some((bytes, meta)) = cached(&job.dir) {
            let _ = tx.send(Event::Done(i, made_of(&job.dir, &bytes, &meta, &clay), true));
            continue;
        }
        let _ = tx.send(Event::Running(i));
        let r = std::fs::create_dir_all(&job.req.work_dir)
            .map_err(|e| GenError::Failed(format!("{}: {e}", job.req.work_dir.display())))
            .and_then(|()| source.generate(&job.req))
            .and_then(|g| {
                let bytes = std::fs::read(&g.png).map_err(|e| GenError::NoImage(format!("{}: {e}", g.png.display())))?;
                let meta = json!({
                    "generator": g.generator,
                    "revised_prompt": g.revised_prompt,
                    "sha256": c::sha256_hex(&bytes),
                });
                let made = made_of(&job.dir, &bytes, &meta, &clay)?;
                let keep = |p: PathBuf, b: &[u8]| std::fs::write(&p, b).map_err(|e| GenError::Failed(format!("{}: {e}", p.display())));
                keep(job.dir.join("painting.png"), &bytes)?;
                keep(job.dir.join("sample.json"), c::yaml_text(&meta).as_bytes())?;
                Ok(made)
            });
        if let Err(e) = &r
            && matches!(e, GenError::Quota(_) | GenError::Unauthenticated(_) | GenError::Missing(_))
        {
            stopped = Some((format!("not sent: the source answered {} for an earlier cell", e.kind()), e.kind()));
        }
        let _ = tx.send(Event::Done(i, r, false));
    }
}

/// One owner command of the concept bench: only the window gives these.
#[derive(Clone, Debug, PartialEq)]
pub enum ConceptAction {
    /// Make `sample` the key (and keep it); `None` clears the key.
    Choose { set: String, sample: Option<String> },
    /// Keep or drop a painting.
    Keep { set: String, sample: String, keep: bool },
    /// Publish the set into the package.
    Accept { set: String },
}

fn refused(e: impl Into<String>) -> RpcError {
    err(code::REFUSED, e)
}

impl App {
    /// `<pkg>/sources/<map>` of the followed block-out.
    fn concept_sources(&self) -> Option<PathBuf> {
        self.blockout.path().and_then(Path::parent).map(Path::to_path_buf)
    }

    /// The World's camera as a pinned eye view.
    fn concept_world_eye(&self) -> Result<Eye, RpcError> {
        let cam = self.session.camera();
        if cam.ortho.is_some() {
            return Err(refused("the World's camera is orthographic: give view {eye, look} for an eye view"));
        }
        Eye::new(cam.eye(), cam.forward(), cam.fov_y.to_degrees(), passes::WIDTH, passes::HEIGHT)
            .map_err(|e| err(code::INVALID_PARAMS, e))
    }

    /// `concept.estimate`: the passes drawn and staged, the request frozen.
    pub fn concept_estimate(&mut self, ask: Ask) -> Result<Value, RpcError> {
        match ask.source.as_str() {
            "codex" => {}
            "openai" => {
                return Err(refused(
                    "source openai: an OpenAI run needs the spend estimate and the monthly ledger, which are not built; concepts run on codex",
                ));
            }
            other => return Err(err(code::INVALID_PARAMS, format!("source: codex or openai, not {other:?}"))),
        }
        ask.steering.check().map_err(|e| err(code::INVALID_PARAMS, e))?;
        match c::count_check(ask.candidates, ask.confirm) {
            Ok(()) => {}
            Err(CountError::Bound) => {
                return Err(err(code::INVALID_PARAMS, format!("candidates: 1 to {}", c::MOST)));
            }
            Err(CountError::Confirm) => {
                let mut e = refused(format!(
                    "{} images is more than {}: ask again with confirm true",
                    ask.candidates,
                    c::UNCONFIRMED
                ));
                e.data = Some(json!({"error": "concept.confirm", "images": ask.candidates}));
                return Err(e);
            }
        }
        self.blockout_follow(ask.map.as_deref())?;
        let doc = self
            .blockout
            .doc()
            .cloned()
            .ok_or_else(|| err(code::NO_DOCUMENT, "no block-out document is open"))?;
        let map = self.blockout.map().unwrap_or_default().to_owned();
        let built = Starter::builtin()
            .and_then(|s| blockout_build::build(&doc, &s))
            .map_err(|e| refused(format!("the block-out does not build: {e}")))?;
        let eye = match ask.eye {
            Some(e) => e,
            None => self.concept_world_eye()?,
        };
        let drawn = passes::render(&doc, &built, &eye);
        if drawn.legend.is_empty() {
            return Err(refused("the view sees no structure of the block-out: frame it again"));
        }
        let png = |rgba: &[u8]| {
            bitmap_edit::encode_png(drawn.width, drawn.height, rgba).map_err(|e| err(code::FAILED, e.to_string()))
        };
        let clay_png = png(&drawn.clay)?;
        let id_png = png(&drawn.id_rgba())?;
        let mask_png = png(&passes::open_mask(drawn.width, drawn.height))?;
        let legend = c::yaml_text(&drawn.legend_json());
        let stage = self.concepts.root().join("stage").join(&c::sha256_hex(&clay_png)[..16]);
        std::fs::create_dir_all(&stage).map_err(|e| err(code::FAILED, format!("{}: {e}", stage.display())))?;
        let failed = |e: String| err(code::FAILED, e);
        let clay = Staged::write(stage.join("clay.png"), &clay_png).map_err(failed)?;
        let ids = Staged::write(stage.join("id.png"), &id_png).map_err(failed)?;
        let mask = Staged::write(stage.join("mask.png"), &mask_png).map_err(failed)?;
        let legend = Staged::write(stage.join("legend.json"), legend.as_bytes()).map_err(failed)?;
        let prompt = c::prompt(&ask.briefing, &ask.steering);
        let size = c::generator_size(eye.width, eye.height);
        let source = self.concepts.source();
        let brief = ask.briefing.stamp().map(|s| s.sha256.clone());
        let keys: Vec<String> = c::samples(ask.candidates)
            .iter()
            .map(|s| c::sample_key("codex", &prompt, &clay.sha256, &mask.sha256, size, brief.as_deref(), s))
            .collect();
        let revision = plan_gen::revision(&doc);
        let frozen = json!({
            "map": map,
            "revision": revision,
            "view": eye.json(),
            "renderer": passes::RECIPE,
            "clay": clay.sha256,
            "id": ids.sha256,
            "mask": mask.sha256,
            "candidates": ask.candidates,
            "source": "codex",
            "size": [size.0, size.1],
            "brief": brief,
            "unbriefed": ask.briefing.unbriefed(),
            "steering": ask.steering.json(),
            "prompt": prompt,
        });
        let estimate = Estimate {
            digest: c::sha256_hex(frozen.to_string().as_bytes()),
            map,
            revision,
            eye,
            clay,
            ids,
            legend,
            mask,
            candidates: ask.candidates,
            confirm: ask.confirm,
            briefing: ask.briefing,
            steering: ask.steering,
            prompt,
            size,
            source: "codex",
            generator: source.name(),
            keys,
        };
        let hits = self.concepts.hits(&estimate.keys);
        let out = estimate.json(hits);
        self.concepts.estimates.retain(|e| e.digest != estimate.digest);
        self.concepts.estimates.push(estimate);
        if self.concepts.estimates.len() > KEEP {
            self.concepts.estimates.remove(0);
        }
        Ok(out)
    }

    /// `concept.generate`: starts the set for `estimate` under
    /// `request_id`; the same request ID again answers the same set.
    pub fn concept_generate(&mut self, digest: &str, request_id: &str) -> Result<Value, RpcError> {
        if !c::request_id_ok(request_id) {
            return Err(err(code::INVALID_PARAMS, "request_id: 1 to 40 of A-Z a-z 0-9 _ -"));
        }
        if let Some(s) = self.concepts.sets.iter().find(|s| s.request_id == request_id) {
            if s.estimate.digest != digest {
                return Err(refused(format!(
                    "request {request_id} already started set {} from another estimate: give a new request_id",
                    s.id
                )));
            }
            return Ok(json!({"set": s.id, "state": s.state(false), "cells": s.cells.len(), "resumed": true}));
        }
        let estimate = self
            .concepts
            .estimate(digest)
            .cloned()
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("no estimate {digest}: run concept.estimate")))?;
        // The request is still the block-out's, and its staged inputs still
        // what was estimated.
        self.blockout_follow(Some(&estimate.map))?;
        let now = self.blockout.doc().map(plan_gen::revision);
        if now.as_deref() != Some(estimate.revision.as_str()) {
            return Err(refused("the block-out changed after the estimate: run concept.estimate again"));
        }
        let clay_png = estimate.clay.read().map_err(refused)?;
        let id_png = estimate.ids.read().map_err(refused)?;
        estimate.mask.read().map_err(refused)?;
        let (width, height, rgba) = bitmap_edit::decode_png(&clay_png).map_err(|e| err(code::FAILED, e.to_string()))?;
        let (_, _, id_rgba) = bitmap_edit::decode_png(&id_png).map_err(|e| err(code::FAILED, e.to_string()))?;
        let clay = Clay { rgba, ids: passes::ids_of_rgba(&id_rgba), width, height };
        let id = format!("{}-{request_id}", &digest[..8]);
        let samples = estimate.samples();
        let jobs: Vec<Job> = samples
            .iter()
            .zip(&estimate.keys)
            .enumerate()
            .map(|(index, (_, key))| {
                let dir = self.concepts.sample_dir(key);
                let req = GenRequest {
                    edit: Some(EditFiles { image: estimate.clay.path.clone(), mask: estimate.mask.path.clone() }),
                    prompt: estimate.prompt.clone(),
                    references: Vec::new(),
                    size: Some(estimate.size),
                    work_dir: dir.join("work"),
                };
                Job { index, dir, req }
            })
            .collect();
        let cells: Vec<Cell> = samples
            .into_iter()
            .zip(&estimate.keys)
            .map(|(sample, key)| Cell {
                sample,
                key: key.clone(),
                state: CellState::Queued,
                reason: None,
                error: None,
                made: None,
                hit: false,
                sent: false,
                kept: false,
            })
            .collect();
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let source = self.concepts.source();
        let flag = Arc::clone(&cancel);
        std::thread::Builder::new()
            .name(format!("concepts-{id}"))
            .spawn(move || dispatch(source, jobs, clay, flag, tx))
            .map_err(|e| err(code::FAILED, format!("could not start the set: {e}")))?;
        let n = estimate.candidates;
        self.concepts.sets.push(Set {
            id: id.clone(),
            request_id: request_id.to_owned(),
            estimate,
            cells,
            key: None,
            receipt: None,
            cancel,
            rx: Some(rx),
        });
        if self.concepts.sets.len() > KEEP
            && let Some(old) = self.concepts.sets.iter().position(|s| !s.running())
        {
            self.concepts.sets.remove(old);
        }
        Ok(json!({"set": id, "state": "running", "cells": n, "resumed": false}))
    }

    /// Whether set `id`'s Accept is in the package now: its `set.yaml`
    /// holds what the receipt says.
    fn concept_published(&self, set: &Set) -> bool {
        let Some(r) = &set.receipt else { return false };
        let Some(sources) = self.concept_sources() else { return false };
        let file = sources.join(c::DIR).join(&set.id).join(c::SET_FILE);
        std::fs::read(&file).is_ok_and(|b| r["set_sha256"].as_str() == Some(c::sha256_hex(&b).as_str()))
    }

    /// `concept.result`: a set of this session, else an accepted set read
    /// back from the package of `map`.
    pub fn concept_result(&mut self, id: &str, map: Option<&str>) -> Result<Value, RpcError> {
        self.concepts.poll();
        let Some(of) = self.concepts.set(id).map(|s| s.estimate.map.clone()) else {
            return self.concept_read_accepted(id, map);
        };
        if self.blockout.map() != Some(of.as_str()) {
            self.blockout_follow(Some(&of))?;
        }
        let set = self.concepts.set(id).expect("found above");
        Ok(set.report(self.concept_published(set)))
    }

    /// An accepted set as its package files say, each digest checked.
    pub fn concept_read_accepted(&mut self, id: &str, map: Option<&str>) -> Result<Value, RpcError> {
        if !c::request_id_ok(id) {
            return Err(err(code::INVALID_PARAMS, format!("no set {id:?}")));
        }
        self.blockout_follow(map)?;
        let sources = self.concept_sources().ok_or_else(|| err(code::NO_DOCUMENT, "no block-out document is open"))?;
        let dir = sources.join(c::DIR).join(id);
        let file = dir.join(c::SET_FILE);
        let text = std::fs::read_to_string(&file).map_err(|_| {
            err(code::INVALID_PARAMS, format!("no set {id}: not in this session and not accepted into {}", sources.display()))
        })?;
        let rec: Value = serde_json::from_str(&text).map_err(|e| err(code::FAILED, format!("{}: {e}", file.display())))?;
        let check = |rel: &str, sha: &str| {
            let path = dir.join(rel);
            let ok = std::fs::read(&path).is_ok_and(|b| c::sha256_hex(&b) == sha);
            (path, ok)
        };
        let mut passes = serde_json::Map::new();
        for (k, p) in rec["view"]["passes"].as_object().into_iter().flatten() {
            let (path, ok) = check(p["path"].as_str().unwrap_or_default(), p["sha256"].as_str().unwrap_or_default());
            passes.insert(k.clone(), json!({"path": path.display().to_string(), "sha256": p["sha256"], "verified": ok}));
        }
        let chosen: Value = std::fs::read_to_string(sources.join(c::DIR).join(c::CHOSEN))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(Value::Null);
        let key = (chosen["set"].as_str() == Some(id))
            .then(|| chosen["key"].as_str().and_then(|k| k.rsplit('/').next()).map(str::to_owned))
            .flatten();
        let cells: Vec<Value> = rec["samples"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| {
                let (path, ok) = check(s["path"].as_str().unwrap_or_default(), s["sha256"].as_str().unwrap_or_default());
                let sample = s["sample"].as_str().unwrap_or_default();
                json!({
                    "sample": sample,
                    "state": "ready",
                    "kept": true,
                    "key": key.as_deref() == Some(sample),
                    "painting": path.display().to_string(),
                    "sha256": s["sha256"],
                    "verified": ok,
                    "adherence": s["adherence"],
                })
            })
            .collect();
        Ok(json!({
            "set": id,
            "map": rec["map"],
            "state": "accepted",
            "from": "package",
            "file": file.display().to_string(),
            "source": rec["source"],
            "generator": rec["generator"],
            "accounting": rec["accounting"],
            "brief": rec["brief"],
            "unbriefed": rec["unbriefed"],
            "view": rec["view"],
            "passes": passes,
            "key": key,
            "cells": cells,
        }))
    }

    /// `concept.cancel`: the cells not yet sent are cancelled; one already
    /// sent finishes and is kept.
    pub fn concept_cancel(&mut self, id: &str) -> Result<Value, RpcError> {
        self.concepts.poll();
        let set = self
            .concepts
            .set_mut(id)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("no set {id} in this session")))?;
        set.cancel.store(true, Ordering::SeqCst);
        let mut cancelled = Vec::new();
        for cell in &mut set.cells {
            if cell.state == CellState::Queued {
                cell.state = CellState::Cancelled;
                cell.reason = Some("cancelled before it was sent".into());
                cancelled.push(cell.sample.clone());
            }
        }
        let sent: Vec<&str> = set.cells.iter().filter(|c| c.sent).map(|c| c.sample.as_str()).collect();
        Ok(json!({"set": id, "cancelled": cancelled, "sent": sent, "state": set.state(false)}))
    }

    /// The owner's key pick: `sample` (a ready painting, which is kept
    /// too), or none.
    pub fn concept_choose(&mut self, id: &str, sample: Option<&str>) -> Result<(), String> {
        self.concepts.poll();
        let set = self.concepts.set_mut(id).ok_or_else(|| format!("no set {id} in this session"))?;
        match sample {
            None => set.key = None,
            Some(s) => {
                let cell = set
                    .cells
                    .iter_mut()
                    .find(|c| c.sample == s)
                    .ok_or_else(|| format!("set {id} has no painting {s}"))?;
                if cell.state != CellState::Ready {
                    return Err(format!("painting {s} is {}: only a painting made can be the key", cell.state.name()));
                }
                cell.kept = true;
                set.key = Some(s.to_owned());
            }
        }
        Ok(())
    }

    /// The owner keeps or drops a painting. The key is dropped only after
    /// it is cleared or replaced.
    pub fn concept_keep(&mut self, id: &str, sample: &str, keep: bool) -> Result<(), String> {
        self.concepts.poll();
        let set = self.concepts.set_mut(id).ok_or_else(|| format!("no set {id} in this session"))?;
        if !keep && set.key.as_deref() == Some(sample) {
            return Err(format!("{sample} is the key: clear or replace the key before dropping it"));
        }
        let cell = set
            .cells
            .iter_mut()
            .find(|c| c.sample == sample)
            .ok_or_else(|| format!("set {id} has no painting {sample}"))?;
        if keep && cell.state != CellState::Ready {
            return Err(format!("painting {sample} is {}: only a painting made can be kept", cell.state.name()));
        }
        cell.kept = keep;
        Ok(())
    }

    /// Accept: the kept paintings, their passes, provenance and the set's
    /// record, and the key in `chosen.yaml`, written into the package as
    /// one step of the block-out's undo. Every cached input is checked
    /// against its digest first; nothing is written when one fails. An
    /// Accept already in the package answers its receipt again.
    pub fn concept_accept(&mut self, id: &str) -> Result<Value, String> {
        self.concepts.poll();
        let set = self.concepts.set(id).ok_or_else(|| format!("no set {id} in this session: generate it again"))?;
        let map = set.estimate.map.clone();
        self.blockout_follow(Some(&map)).map_err(|e| e.message)?;
        if self.blockout.map() != Some(map.as_str()) {
            return Err(format!("set {id} is of {map}; the block-out open is another"));
        }
        let set = self.concepts.set(id).expect("found above");
        if set.running() {
            return Err(format!("set {id} is still being painted: cancel it or wait"));
        }
        if self.concept_published(set) {
            return Ok(set.receipt.clone().unwrap_or_default());
        }
        let kept: Vec<&Cell> = set.cells.iter().filter(|c| c.kept && c.state == CellState::Ready).collect();
        if kept.is_empty() {
            return Err(format!("set {id} keeps no painting: keep or choose one first"));
        }
        let sources = self.concept_sources().ok_or("no block-out document is open")?;
        let package = sources
            .parent()
            .and_then(Path::parent)
            .ok_or("the block-out is not in a package")?
            .to_path_buf();
        let set_dir = sources.join(c::DIR).join(id);
        if set_dir.join(c::SET_FILE).exists() {
            return Err(format!(
                "{} is there already and is not this Accept's: move it aside or undo the step that wrote it",
                set_dir.join(c::SET_FILE).display()
            ));
        }
        let e = &set.estimate;
        // Every source byte, checked against its digest.
        let clay = e.clay.read()?;
        let ids = e.ids.read()?;
        let legend = e.legend.read()?;
        let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        let view = set_dir.join(c::VIEW);
        files.push((view.join("clay.png"), clay));
        files.push((view.join("id.png"), ids));
        files.push((view.join("legend.json"), legend));
        let mut samples = Vec::new();
        for cell in &kept {
            let m = cell.made.as_ref().ok_or_else(|| format!("{} has no painting", cell.sample))?;
            let bytes = std::fs::read(&m.painting).map_err(|_| {
                format!("missing cache: {}'s painting {} is gone; generate it again", cell.sample, m.painting.display())
            })?;
            if c::sha256_hex(&bytes) != m.sha256 {
                return Err(format!("{}'s painting {} changed since it was made; generate it again", cell.sample, m.painting.display()));
            }
            let prov = json!({
                "kind": "h2recomp concept painting",
                "note": "Original AI-made concept art of our own block-out. The only image sent was the clay pass, as the edit input.",
                "origin": if cell.hit { "cache" } else { "generated" },
                "set": id,
                "view": c::VIEW,
                "sample": cell.sample,
                "source": e.source,
                "generator": m.generator,
                "prompt": e.prompt,
                "revised_prompt": m.revised_prompt,
                "inputs": {"clay": e.clay.sha256, "mask": e.mask.sha256},
                "output": {"sha256": m.sha256, "width": m.width, "height": m.height},
                "size_asked": [e.size.0, e.size.1],
                "brief": e.briefing.json(),
                "unbriefed": e.briefing.unbriefed(),
                "accounting": {"basis": c::CODEX_ACCOUNTING, "usd": Value::Null},
                "adherence": m.adherence.json(),
            });
            samples.push(json!({
                "view": c::VIEW,
                "sample": cell.sample,
                "path": format!("{}/{}.png", c::VIEW, cell.sample),
                "sha256": m.sha256,
                "adherence": m.adherence.json(),
            }));
            files.push((view.join(format!("{}.png", cell.sample)), bytes));
            files.push((view.join(format!("{}.prov.json", cell.sample)), c::yaml_text(&prov).into_bytes()));
        }
        let record = json!({
            "set": id,
            "request_id": set.request_id,
            "map": map,
            "revision": e.revision,
            "estimate": e.digest,
            "view": {
                "name": c::VIEW,
                "camera": e.eye.json(),
                "renderer": passes::RECIPE,
                "passes": {
                    "clay": {"path": format!("{}/clay.png", c::VIEW), "sha256": e.clay.sha256},
                    "id": {"path": format!("{}/id.png", c::VIEW), "sha256": e.ids.sha256},
                    "legend": {"path": format!("{}/legend.json", c::VIEW), "sha256": e.legend.sha256},
                },
                "mask_sha256": e.mask.sha256,
            },
            "brief": e.briefing.json(),
            "unbriefed": e.briefing.unbriefed(),
            "steering": e.steering.json(),
            "source": e.source,
            "generator": e.generator,
            "accounting": c::CODEX_ACCOUNTING,
            "prompt": e.prompt,
            "size": [e.size.0, e.size.1],
            "adherence_version": adherence::VERSION,
            "samples": samples,
        });
        let record_text = c::yaml_text(&record).into_bytes();
        let set_sha = c::sha256_hex(&record_text);
        files.push((set_dir.join(c::SET_FILE), record_text));
        if let Some(key) = &set.key {
            let chosen = json!({"set": id, "key": format!("{}/{key}", c::VIEW), "overrides": []});
            files.push((sources.join(c::DIR).join(c::CHOSEN), c::yaml_text(&chosen).into_bytes()));
        }
        let attributes = package.join(".gitattributes");
        if let Some(text) = c::with_lfs_rule(&std::fs::read_to_string(&attributes).unwrap_or_default()) {
            files.push((attributes, text.into_bytes()));
        }
        let key = set.key.clone();
        let kept_ids: Vec<String> = kept.iter().map(|c| c.sample.clone()).collect();
        // Publish: each file with what it held before; any failure puts
        // back the ones already written.
        let mut changes: Vec<FileChange> = Vec::new();
        for (path, bytes) in files {
            let before = std::fs::read(&path).ok();
            if let Err(e) = put_file(&path, Some(&bytes)) {
                rollback(&changes);
                return Err(e);
            }
            changes.push(FileChange { path, before, after: Some(bytes) });
        }
        let what = format!("accept concept set {id}");
        if let Err(e) = self.blockout.commit_files(changes.clone(), what.clone()) {
            rollback(&changes);
            return Err(e);
        }
        let rel = |p: &Path| p.strip_prefix(&package).unwrap_or(p).display().to_string();
        let receipt = json!({
            "set": id,
            "map": map,
            "key": key,
            "kept": kept_ids,
            "written": changes.iter().map(|f| rel(&f.path)).collect::<Vec<_>>(),
            "set_file": rel(&set_dir.join(c::SET_FILE)),
            "set_sha256": set_sha,
            "undo": what,
        });
        if let Some(s) = self.concepts.set_mut(id) {
            s.receipt = Some(receipt.clone());
        }
        self.info(format!("concept set {id} is in {map}: {} painting(s)", receipt["kept"].as_array().map_or(0, Vec::len)));
        Ok(receipt)
    }

    pub(super) fn run_concept(&mut self, action: ConceptAction) {
        let r = match action {
            ConceptAction::Choose { set, sample } => self.concept_choose(&set, sample.as_deref()),
            ConceptAction::Keep { set, sample, keep } => self.concept_keep(&set, &sample, keep),
            ConceptAction::Accept { set } => self.concept_accept(&set).map(drop),
        };
        if let Err(e) = r {
            self.error(format!("concepts: {e}"));
        }
    }
}

fn rollback(changes: &[FileChange]) {
    for f in changes.iter().rev() {
        let _ = f.put(true);
    }
}
