//! Block-out to concepts, the App's side of the board
//! (docs/apps/studio/concepts.md, "Flow 2", "The board", "Ownership and
//! Accept"): the estimates and sets the socket's `concept.*` start and read
//! (`api::concepts`), and the owner's Key, Pick, Keep, Accept and Settle,
//! which only the window runs ([`ConceptAction`], History's board
//! and its Accept on a `concept_set` item).
//!
//! | Step | What it does | Writes |
//! |---|---|---|
//! | Estimate | Follows the package's block-out, builds it, draws the clay and ID passes of each pinned view (`concepts::passes`: the top view fitted to the bounds, eye views), checks the brief or `unbriefed`, the steering and the count (views × candidates), and freezes the request under a digest | the staged passes in the cache |
//! | Generate | Checks the estimate is still the block-out's and every view's staged clay still its digest, then paints each cell (view-major) on a thread of its own: a cached sample is reused, the rest go to the source in order. A quota, sign-in or missing-generator error stops the cells after it, keeping those done | each sample in the cache |
//! | Cancel | Stops the cells not yet sent; one already sent finishes and is kept | nothing |
//! | Key, Pick, Keep | The owner's choice: one key for the set (mood and default materials), at most one pick for each other view (its overrides, only with a key), and which paintings to keep | nothing |
//! | Accept | Rechecks every cached input's digest and the destination, then writes the kept paintings, the passes of each view they are of, the set's record with the key and picks, and `chosen.yaml` into the package as one step of the block-out's undo (`Blockout::commit_files`) | `sources/<map>/concepts/...`, `.gitattributes` |
//! | Settle | The owner ends a paid hold whose outcome nobody saw as charged or released (`budget::resolve`) | the AI ledger and reservations |
//!
//! The default source is Codex (the user's ChatGPT allowance) whatever the
//! Keychain holds: an OpenAI key changes nothing here, and no USD is
//! estimated or entered in the ledger. `H2_IMAGEGEN=fake` swaps in the fake
//! source to try the flow.
//!
//! `source: "openai"` is the one paid source, only when asked for by name
//! (nothing falls back to it). Its estimate prices the calls it would make
//! (`ai::budget::PRICES` for the pinned model and quality, plus the clay
//! input) and refuses an unpriced model. Generate refuses an estimate whose
//! quote moved, holds each call's quote against the month's cap
//! (`budget::reserve_many`), charges the ledger once per finished image, and
//! releases a hold when nothing was billed (a cancel, a quota, a cache hit).
//! A call that may have been billed but gave no picture keeps its hold
//! (unknown) until the owner settles it, and its dispatch ID is refused.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use agent_proto::RpcError;
use blockout_build::Starter;
use serde_json::{Value, json};
use studio_proto::code;

use super::App;
use super::blockout::{FileChange, put_file};
use crate::ai::budget;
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

/// Where a view's camera comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Camera {
    /// Straight down, orthographic, fitted to the block-out's bounds.
    Top,
    /// A three-quarter eye view fitted to the bounds.
    Overview,
    /// The World's (perspective) camera.
    World,
    /// An eye view given in full.
    Pinned(Eye),
}

/// One view a request asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewAsk {
    /// The view's name: its directory in the package and the first half of
    /// its cells' addresses.
    pub name: String,
    pub camera: Camera,
    /// The raster of a top, overview or World view; `None` is 768×512. A
    /// pinned eye carries its own.
    pub size: Option<(u32, u32)>,
}

impl ViewAsk {
    /// The default board: the top view, the overview and the World's
    /// camera. The block-out has no starts or saved cameras yet to take
    /// eye views from.
    pub fn board() -> Vec<ViewAsk> {
        [(c::TOP, Camera::Top), (c::OVERVIEW, Camera::Overview), (c::WORLD, Camera::World)]
            .into_iter()
            .map(|(name, camera)| ViewAsk { name: name.to_owned(), camera, size: None })
            .collect()
    }
}

/// What `concept.estimate` is asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub map: Option<String>,
    /// The views, in board order; empty is [`ViewAsk::board`].
    pub views: Vec<ViewAsk>,
    /// Paintings of each view.
    pub candidates: usize,
    /// `codex` (the default) or `openai`.
    pub source: String,
    pub briefing: Briefing,
    pub steering: Steering,
    pub confirm: bool,
    /// `low`, `medium` or `high`: required for `openai`, refused for `codex`.
    pub quality: Option<String>,
}

/// What a paid (`openai`) estimate pinned: the effective configuration and
/// its quote.
#[derive(Clone, Debug, PartialEq)]
pub struct Paid {
    pub model: String,
    pub quality: String,
    /// USD per image from the price table, and per call for the clay input.
    pub per_image: f64,
    pub input: f64,
}

impl Paid {
    pub fn per_call(&self) -> f64 {
        self.per_image + self.input
    }

    /// The quote for `calls` calls.
    pub fn quote(&self, calls: usize) -> f64 {
        self.per_call() * calls as f64
    }

    /// The prices now, for the same configuration; `None` when it has
    /// become unpriced.
    fn priced(model: &str, quality: &str) -> Option<Paid> {
        Some(Paid {
            model: model.to_owned(),
            quality: quality.to_owned(),
            per_image: budget::price(c::OPENAI, model, quality)?,
            input: budget::input_price(c::OPENAI, model)?,
        })
    }
}

/// One view of a frozen request: its camera, its staged passes and what
/// its paintings are asked with.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewPlan {
    pub name: String,
    pub eye: Eye,
    pub clay: Staged,
    pub ids: Staged,
    pub legend: Staged,
    pub mask: Staged,
    /// The set's prompt, with the top view's line for an orthographic one.
    pub prompt: String,
    /// The size asked of the generator.
    pub size: (u32, u32),
    /// Each sample's cache identity, in sample order.
    pub keys: Vec<String>,
}

impl ViewPlan {
    fn json(&self, samples: &[String]) -> Value {
        json!({
            "name": self.name,
            "camera": self.eye.json(),
            "renderer": passes::RECIPE,
            "passes": {
                "clay": self.clay.json(),
                "id": self.ids.json(),
                "legend": self.legend.json(),
                "mask": self.mask.json(),
            },
            "prompt": self.prompt,
            "size": [self.size.0, self.size.1],
            "cells": samples.iter().map(|s| c::address(&self.name, s)).collect::<Vec<_>>(),
        })
    }
}

/// A frozen request: what `concept.generate` sends, by its digest.
#[derive(Clone, Debug, PartialEq)]
pub struct Estimate {
    pub digest: String,
    pub map: String,
    /// The block-out's revision the passes were drawn from.
    pub revision: String,
    /// The board's rows.
    pub views: Vec<ViewPlan>,
    /// Paintings of each view.
    pub candidates: usize,
    pub confirm: bool,
    pub briefing: Briefing,
    pub steering: Steering,
    /// The source selected (`codex`) and the generator that runs it.
    pub source: &'static str,
    pub generator: &'static str,
    /// Set for `openai`: the pinned configuration and its prices.
    pub paid: Option<Paid>,
    /// Cache hits when the estimate was made (its quote counts the rest).
    pub hits_at: usize,
}

impl Estimate {
    /// The sample IDs of each view.
    pub fn samples(&self) -> Vec<String> {
        c::samples(self.candidates)
    }

    /// Cells on the board: views × candidates.
    pub fn images(&self) -> usize {
        self.views.len() * self.candidates
    }

    /// Every cell's cache identity, view-major.
    pub fn keys(&self) -> Vec<String> {
        self.views.iter().flat_map(|v| v.keys.iter().cloned()).collect()
    }

    pub fn view(&self, name: &str) -> Option<&ViewPlan> {
        self.views.iter().find(|v| v.name == name)
    }

    /// How this set is accounted: the ChatGPT allowance or the API's USD.
    pub fn accounting(&self) -> &'static str {
        if self.paid.is_some() { c::OPENAI_ACCOUNTING } else { c::CODEX_ACCOUNTING }
    }

    pub fn json(&self, hits: usize) -> Value {
        let calls = self.images() - hits;
        let samples = self.samples();
        json!({
            "estimate": self.digest,
            "map": self.map,
            "revision": self.revision,
            "views": self.views.iter().map(|v| v.json(&samples)).collect::<Vec<_>>(),
            "source": self.source,
            "generator": self.generator,
            "accounting": self.accounting(),
            "usd": self.paid.as_ref().map(|p| p.quote(calls)),
            "images": self.images(),
            "candidates": self.candidates,
            "hits": hits,
            "calls": calls,
            "brief": self.briefing.json(),
            "unbriefed": self.briefing.unbriefed(),
            "steering": self.steering.json(),
            "samples": samples,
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

/// One candidate of one view.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub view: String,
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
    /// A paid cell's money: `charged`, `released` or `unknown`.
    pub billing: Option<&'static str>,
    /// USD charged (the quote; the provider does not bill per call on
    /// the response).
    pub usd: Option<f64>,
}

impl Cell {
    /// `<view>/<sample>`: the cell's name on the board, in picks and in
    /// its dispatch ID.
    pub fn address(&self) -> String {
        c::address(&self.view, &self.sample)
    }
}

enum Event {
    Running(usize),
    Done(usize, Result<Made, GenError>, bool),
    NotSent(usize, String, &'static str),
    Cancelled(usize),
    Billing(usize, &'static str, Option<f64>),
}

/// One `concept.generate`.
pub struct Set {
    pub id: String,
    pub request_id: String,
    pub estimate: Estimate,
    /// View-major: each view's candidates in sample order.
    pub cells: Vec<Cell>,
    /// The key painting's address: the set's mood and default materials.
    pub key: Option<String>,
    /// Each other view's pick (its overrides), address by view.
    pub picks: BTreeMap<String, String>,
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

    /// USD charged so far (a paid set's ledger lines).
    pub fn charged(&self) -> f64 {
        self.cells.iter().filter(|c| c.billing == Some("charged")).filter_map(|c| c.usd).sum()
    }

    /// The reservation and ledger ID of one cell's call:
    /// `<set>/<view>/<sample>`.
    pub fn dispatch_id(&self, address: &str) -> String {
        format!("{}/{address}", self.id)
    }

    pub fn cell(&self, address: &str) -> Option<&Cell> {
        self.cells.iter().find(|c| c.address() == address)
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
            "accounting": e.accounting(),
            "usd_charged": self.charged(),
            "brief": e.briefing.json(),
            "unbriefed": e.briefing.unbriefed(),
            "views": e.views.iter().map(|v| json!({
                "name": v.name,
                "camera": v.eye.json(),
                "renderer": passes::RECIPE,
                "clay": v.clay.json(),
                "id": v.ids.json(),
                "legend": v.legend.json(),
            })).collect::<Vec<_>>(),
            "candidates": e.candidates,
            "key": self.key,
            "picks": self.picks,
            "cells": self.cells.iter().map(|cell| {
                let address = cell.address();
                let mut v = json!({
                    "view": cell.view,
                    "sample": cell.sample,
                    "cell": address,
                    "state": cell.state.name(),
                    "hit": cell.hit,
                    "sent": cell.sent,
                    "kept": cell.kept,
                    "key": self.key.as_deref() == Some(address.as_str()),
                    "pick": self.picks.get(&cell.view) == Some(&address),
                });
                if let Some(r) = &cell.reason {
                    v["reason"] = json!(r);
                }
                if let Some(k) = cell.error {
                    v["error"] = json!(k);
                }
                if let Some(b) = cell.billing {
                    v["billing"] = json!(b);
                    v["usd"] = json!(cell.usd);
                    v["dispatch"] = json!(self.dispatch_id(&address));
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
        Event::Billing(i, how, usd) => {
            if let Some(cell) = cells.get_mut(i) {
                cell.billing = Some(how);
                cell.usd = usd;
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
    /// The paid slot's source and model; `None` is the OpenAI API with the
    /// configured model (tests).
    paid: Option<(Arc<dyn ImageSource>, String)>,
    estimates: Vec<Estimate>,
    pub sets: Vec<Set>,
}

impl Concepts {
    /// Replaces the source that runs Codex requests (tests).
    pub fn set_source(&mut self, source: Arc<dyn ImageSource>) {
        self.source = Some(source);
    }

    /// Replaces the source that runs `openai` requests, and the model it is
    /// priced as (tests).
    pub fn set_paid_source(&mut self, source: Arc<dyn ImageSource>, model: &str) {
        self.paid = Some((source, model.to_owned()));
    }

    pub fn set_root(&mut self, root: PathBuf) {
        self.root = Some(root);
    }

    /// The model an `openai` run is priced and sent as.
    fn paid_model(&self) -> String {
        match &self.paid {
            Some((_, m)) => m.clone(),
            None => crate::imagegen::openai::default_model(),
        }
    }

    fn paid_source(&self, model: &str, quality: &str) -> Arc<dyn ImageSource> {
        match &self.paid {
            Some((s, _)) => Arc::clone(s),
            None => Arc::new(crate::imagegen::openai::OpenAi::with(model, quality)),
        }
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
        .map_err(|e| GenError::NoImage(format!("the painting is not a PNG ick reads: {e}")))?;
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
    /// The view's index in the estimate: its clay scores the painting.
    view: usize,
    dir: PathBuf,
    req: GenRequest,
    /// The call's reservation and ledger ID (paid sets).
    id: String,
}

/// What a paid set's thread settles against.
struct Spend {
    root: PathBuf,
    day: String,
    /// USD one call is quoted at.
    per_call: f64,
}

/// A paid cell's money after its call: a picture or an error. A picture is
/// charged (once, whatever happens to its file after). A quota, sign-in or
/// missing generator was never billed, so the hold ends. Anything else may
/// have been billed: the hold stays, unknown.
fn settle(spend: &Spend, id: &str, r: &Result<crate::imagegen::Generated, GenError>) -> (&'static str, Option<f64>) {
    match r {
        Ok(_) => {
            // A ledger that cannot be written still leaves the hold.
            if budget::charge(&spend.root, id, c::OPENAI, spend.per_call, &spend.day).is_ok() {
                ("charged", Some(spend.per_call))
            } else {
                ("unknown", None)
            }
        }
        Err(GenError::Quota(_) | GenError::Unauthenticated(_) | GenError::Missing(_)) => {
            let _ = budget::release(&spend.root, id);
            ("released", None)
        }
        Err(_) => {
            let _ = budget::mark_unknown(&spend.root, id);
            ("unknown", None)
        }
    }
}

/// The set's thread: each cell in order, from the cache or the source.
fn dispatch(
    source: Arc<dyn ImageSource>,
    jobs: Vec<Job>,
    clays: Vec<Clay>,
    spend: Option<Spend>,
    cancel: Arc<AtomicBool>,
    tx: mpsc::Sender<Event>,
) {
    let mut stopped: Option<(String, &'static str)> = None;
    let release = |job: &Job| {
        if let Some(sp) = &spend {
            let _ = budget::release(&sp.root, &job.id);
        }
    };
    for job in jobs {
        let i = job.index;
        let clay = &clays[job.view];
        if cancel.load(Ordering::SeqCst) {
            release(&job);
            let _ = tx.send(Event::Cancelled(i));
            continue;
        }
        if let Some((why, kind)) = &stopped {
            release(&job);
            let _ = tx.send(Event::NotSent(i, why.clone(), kind));
            continue;
        }
        if let Some((bytes, meta)) = cached(&job.dir) {
            // Another set made it since this one reserved: no call, no charge.
            release(&job);
            let _ = tx.send(Event::Done(i, made_of(&job.dir, &bytes, &meta, clay), true));
            continue;
        }
        let _ = tx.send(Event::Running(i));
        let sent = match std::fs::create_dir_all(&job.req.work_dir) {
            Ok(()) => source.generate(&job.req),
            Err(e) => {
                // Nothing was sent.
                release(&job);
                let err = GenError::Failed(format!("{}: {e}", job.req.work_dir.display()));
                let _ = tx.send(Event::Done(i, Err(err), false));
                continue;
            }
        };
        if let Some(sp) = &spend {
            let (how, usd) = settle(sp, &job.id, &sent);
            let _ = tx.send(Event::Billing(i, how, usd));
            if how == "unknown" {
                stopped = Some(("not sent: an earlier cell's billing is unknown".into(), "billing_unknown"));
            }
        }
        let r = sent.and_then(|g| {
            let bytes = std::fs::read(&g.png).map_err(|e| GenError::NoImage(format!("{}: {e}", g.png.display())))?;
            let meta = json!({
                "generator": g.generator,
                "revised_prompt": g.revised_prompt,
                "sha256": c::sha256_hex(&bytes),
            });
            let made = made_of(&job.dir, &bytes, &meta, clay)?;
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

/// How the owner settles a paid hold nobody saw the outcome of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The call was billed: one ledger line at the hold's quote.
    Charged,
    /// Nothing was billed: the hold ends.
    Released,
}

impl Outcome {
    pub fn name(self) -> &'static str {
        match self {
            Outcome::Charged => "charged",
            Outcome::Released => "released",
        }
    }

    pub fn parse(s: &str) -> Option<Outcome> {
        match s {
            "charged" => Some(Outcome::Charged),
            "released" => Some(Outcome::Released),
            _ => None,
        }
    }
}

/// One owner command of the concept bench: only the window gives these.
/// A cell is named by its address, `<view>/<sample>`.
#[derive(Clone, Debug, PartialEq)]
pub enum ConceptAction {
    /// Make `cell` the set's key (and keep it); `None` clears the key.
    Key { set: String, cell: Option<String> },
    /// Make `cell` the pick of `view`, a view other than the key's (and
    /// keep it); `None` clears the view's pick.
    Pick { set: String, view: String, cell: Option<String> },
    /// Keep or drop a painting.
    Keep { set: String, cell: String, keep: bool },
    /// Publish the set into the package.
    Accept { set: String },
    /// End a paid hold whose outcome nobody saw.
    Settle { dispatch: String, outcome: Outcome },
}

fn refused(e: impl Into<String>) -> RpcError {
    err(code::REFUSED, e)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// `<pkg>/sources/<map>` of the followed block-out.
    fn concept_sources(&self) -> Option<PathBuf> {
        self.blockout.path().and_then(Path::parent).map(Path::to_path_buf)
    }

    /// The World's camera as a pinned eye view.
    fn concept_world_eye(&self, width: u32, height: u32) -> Result<Eye, RpcError> {
        let cam = self.session.camera();
        if cam.ortho.is_some() {
            return Err(refused(
                "the World's camera is orthographic: give views with {eye, look} for an eye view",
            ));
        }
        Eye::new(cam.eye(), cam.forward(), cam.fov_y.to_degrees(), width, height)
            .map_err(|e| err(code::INVALID_PARAMS, e))
    }

    /// `concept.estimate`: each view's passes drawn and staged, the
    /// request frozen.
    pub fn concept_estimate(&mut self, ask: Ask) -> Result<Value, RpcError> {
        let paid = match ask.source.as_str() {
            "codex" => {
                if ask.quality.is_some() {
                    return Err(err(code::INVALID_PARAMS, "quality is for source openai: codex has no quality or price"));
                }
                None
            }
            "openai" => {
                let quality = ask
                    .quality
                    .as_deref()
                    .ok_or_else(|| err(code::INVALID_PARAMS, "source openai needs quality: low, medium or high"))?;
                if !c::QUALITIES.contains(&quality) {
                    return Err(err(code::INVALID_PARAMS, format!("quality: low, medium or high, not {quality:?}")));
                }
                let model = self.concepts.paid_model();
                Some(Paid::priced(&model, quality).ok_or_else(|| {
                    let mut e = refused(format!(
                        "openai {model} at {quality} has no price in the table (dated {}): it is not run unpriced",
                        budget::PRICES_DATED
                    ));
                    e.data = Some(json!({"error": "concept.unpriced", "model": model, "quality": quality}));
                    e
                })?)
            }
            other => return Err(err(code::INVALID_PARAMS, format!("source: codex or openai, not {other:?}"))),
        };
        ask.steering.check().map_err(|e| err(code::INVALID_PARAMS, e))?;
        let views = if ask.views.is_empty() { ViewAsk::board() } else { ask.views.clone() };
        if views.len() > c::MOST_VIEWS {
            return Err(err(code::INVALID_PARAMS, format!("views: at most {}", c::MOST_VIEWS)));
        }
        for (i, v) in views.iter().enumerate() {
            if !c::view_name_ok(&v.name) {
                return Err(err(code::INVALID_PARAMS, format!("view name {:?}: 1 to 40 of A-Z a-z 0-9 _ -", v.name)));
            }
            if views[..i].iter().any(|w| w.name == v.name) {
                return Err(err(code::INVALID_PARAMS, format!("view {} is named twice", v.name)));
            }
        }
        let images = views.len().saturating_mul(ask.candidates);
        match c::count_check(images, ask.confirm) {
            Ok(()) => {}
            Err(CountError::Bound) => {
                return Err(err(
                    code::INVALID_PARAMS,
                    format!("images (views x candidates): 1 to {}, not {} x {}", c::MOST, views.len(), ask.candidates),
                ));
            }
            Err(CountError::Confirm) => {
                let mut e = refused(format!(
                    "{images} images ({} views x {}) is more than {}: ask again with confirm true",
                    views.len(),
                    ask.candidates,
                    c::UNCONFIRMED
                ));
                e.data = Some(json!({
                    "error": "concept.confirm",
                    "images": images,
                    "views": views.len(),
                    "candidates": ask.candidates,
                }));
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
            .map_err(blockout_build::Error::from)
            .and_then(|s| blockout_build::build(&doc, &s))
            .map_err(|e| refused(format!("the block-out does not build: {e}")))?;
        let (lo, hi) = passes::bounds(&built).ok_or_else(|| refused("the block-out builds no face: there is nothing to paint"))?;
        let base = c::prompt(&ask.briefing, &ask.steering);
        // A paid painting is reusable only for the same model and quality.
        let cache_source = match &paid {
            Some(p) => format!("openai/{}/{}", p.model, p.quality),
            None => "codex".to_owned(),
        };
        let brief = ask.briefing.stamp().map(|s| s.sha256.clone());
        let samples = c::samples(ask.candidates);
        let failed = |e: String| err(code::FAILED, e);
        let mut plans: Vec<ViewPlan> = Vec::with_capacity(views.len());
        for v in &views {
            let bad = |e: String| err(code::INVALID_PARAMS, format!("view {}: {e}", v.name));
            let (w, h) = v.size.unwrap_or((passes::WIDTH, passes::HEIGHT));
            let eye = match &v.camera {
                Camera::Top => Eye::top(lo, hi, w, h).map_err(bad)?,
                Camera::Overview => Eye::overview(lo, hi, w, h).map_err(bad)?,
                Camera::World => self.concept_world_eye(w, h)?,
                Camera::Pinned(e) => *e,
            };
            let drawn = passes::render(&doc, &built, &eye);
            if drawn.legend.is_empty() {
                return Err(refused(format!("view {} sees no structure of the block-out: frame it again", v.name)));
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
            let clay = Staged::write(stage.join("clay.png"), &clay_png).map_err(failed)?;
            let ids = Staged::write(stage.join("id.png"), &id_png).map_err(failed)?;
            let mask = Staged::write(stage.join("mask.png"), &mask_png).map_err(failed)?;
            let legend = Staged::write(stage.join("legend.json"), legend.as_bytes()).map_err(failed)?;
            let prompt = c::view_prompt(&base, eye.ortho.is_some());
            let size = c::generator_size(eye.width, eye.height);
            let keys: Vec<String> = samples
                .iter()
                .map(|s| {
                    let at = c::address(&v.name, s);
                    c::sample_key(&cache_source, &prompt, &clay.sha256, &mask.sha256, size, brief.as_deref(), &at)
                })
                .collect();
            plans.push(ViewPlan { name: v.name.clone(), eye, clay, ids, legend, mask, prompt, size, keys });
        }
        let source_name = match &paid {
            Some(p) => self.concepts.paid_source(&p.model, &p.quality).name(),
            None => self.concepts.source().name(),
        };
        let revision = plan_gen::revision(&doc);
        let frozen = json!({
            "map": map,
            "revision": revision,
            "renderer": passes::RECIPE,
            "views": plans.iter().map(|v| json!({
                "name": v.name,
                "view": v.eye.json(),
                "clay": v.clay.sha256,
                "id": v.ids.sha256,
                "mask": v.mask.sha256,
                "size": [v.size.0, v.size.1],
                "prompt": v.prompt,
            })).collect::<Vec<_>>(),
            "candidates": ask.candidates,
            "source": cache_source,
            "brief": brief,
            "unbriefed": ask.briefing.unbriefed(),
            "steering": ask.steering.json(),
            "price": paid.as_ref().map(|p| json!([p.per_image, p.input])),
            "confirm": paid.is_some().then_some(ask.confirm),
        });
        let mut estimate = Estimate {
            digest: c::sha256_hex(frozen.to_string().as_bytes()),
            map,
            revision,
            views: plans,
            candidates: ask.candidates,
            confirm: ask.confirm,
            briefing: ask.briefing.clone(),
            steering: ask.steering.clone(),
            source: if paid.is_some() { c::OPENAI } else { "codex" },
            generator: source_name,
            paid,
            hits_at: 0,
        };
        let hits = self.concepts.hits(&estimate.keys());
        estimate.hits_at = hits;
        let mut out = estimate.json(hits);
        if let Some(p) = &estimate.paid {
            let root = self.ai.root();
            let day = budget::today();
            let quote = p.quote(estimate.images() - hits);
            let exceeded = budget::exceeded(&root, c::OPENAI, quote, &day);
            if !exceeded.is_empty() && !estimate.confirm {
                let mut e = refused(format!(
                    "this set's estimate ${quote:.2} needs confirm true: {}",
                    exceeded.join("; ")
                ));
                e.data = Some(json!({"error": "concept.spend_confirm", "usd": quote, "exceeded": exceeded}));
                return Err(e);
            }
            let month = &day[..7];
            out["spend"] = json!({
                "estimate": true,
                "note": "an estimate from the dated price table, not a bill",
                "prices_dated": budget::PRICES_DATED,
                "model": p.model,
                "quality": p.quality,
                "per_image_usd": p.per_image,
                "input_usd_per_call": p.input,
                "quote_usd": quote,
                "month": {
                    "cap_usd": budget::cap(&root, c::OPENAI),
                    "spent_usd": budget::spent(&root, Some(c::OPENAI), month),
                    "held_usd": budget::held(&root, c::OPENAI, month),
                },
                "exceeded": exceeded,
                "confirmed": estimate.confirm,
                "pending_reconciliation": budget::pending(&root).len(),
            });
        }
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
        // The request is still the block-out's, and every view's staged
        // inputs still what was estimated.
        self.blockout_follow(Some(&estimate.map))?;
        let now = self.blockout.doc().map(plan_gen::revision);
        if now.as_deref() != Some(estimate.revision.as_str()) {
            return Err(refused("the block-out changed after the estimate: run concept.estimate again"));
        }
        let mut clays: Vec<Clay> = Vec::with_capacity(estimate.views.len());
        for v in &estimate.views {
            let clay_png = v.clay.read().map_err(refused)?;
            let id_png = v.ids.read().map_err(refused)?;
            v.mask.read().map_err(refused)?;
            let (width, height, rgba) = bitmap_edit::decode_png(&clay_png).map_err(|e| err(code::FAILED, e.to_string()))?;
            let (_, _, id_rgba) = bitmap_edit::decode_png(&id_png).map_err(|e| err(code::FAILED, e.to_string()))?;
            clays.push(Clay { rgba, ids: passes::ids_of_rgba(&id_rgba), width, height });
        }
        let id = format!("{}-{request_id}", &digest[..8]);
        let samples = estimate.samples();
        // The board's cells, view-major: (view index, sample, cache key).
        let mut order: Vec<(usize, String, String)> = Vec::with_capacity(estimate.images());
        for (vi, v) in estimate.views.iter().enumerate() {
            for (s, k) in samples.iter().zip(&v.keys) {
                order.push((vi, s.clone(), k.clone()));
            }
        }
        let dispatch_of = |vi: usize, s: &str| format!("{id}/{}", c::address(&estimate.views[vi].name, s));
        // A paid set: the quote must still be the estimate's, then each call
        // is held against the month's cap before anything is sent.
        let spend = match &estimate.paid {
            None => None,
            Some(quoted) => {
                let now = Paid::priced(&quoted.model, &quoted.quality).ok_or_else(|| {
                    refused(format!("openai {} at {} is no longer priced: run concept.estimate again", quoted.model, quoted.quality))
                })?;
                let calls = estimate.images() - self.concepts.hits(&estimate.keys());
                let was = quoted.quote(estimate.images() - estimate.hits_at);
                let quote = now.quote(calls);
                if (quote - was).abs() > 1e-9 {
                    let mut e = refused(format!(
                        "the quote changed since the estimate (${was:.4} then, ${quote:.4} now): run concept.estimate again"
                    ));
                    e.data = Some(json!({"error": "concept.quote_changed", "was": was, "now": quote}));
                    return Err(e);
                }
                let root = self.ai.root();
                let day = budget::today();
                let items: Vec<(String, f64)> = order
                    .iter()
                    .filter(|(_, _, key)| self.concepts.hits(std::slice::from_ref(key)) == 0)
                    .map(|(vi, sample, _)| (dispatch_of(*vi, sample), now.per_call()))
                    .collect();
                budget::reserve_many(&root, c::OPENAI, &items, estimate.confirm, &day).map_err(|e| {
                    let mut r = refused(e.message());
                    r.data = Some(json!({"error": format!("concept.{}", e.code().trim_start_matches("ai."))}));
                    r
                })?;
                Some(Spend { root, day, per_call: now.per_call() })
            }
        };
        let jobs: Vec<Job> = order
            .iter()
            .enumerate()
            .map(|(index, (vi, sample, key))| {
                let v = &estimate.views[*vi];
                let dir = self.concepts.sample_dir(key);
                let req = GenRequest {
                    edit: Some(EditFiles { image: v.clay.path.clone(), mask: v.mask.path.clone() }),
                    prompt: v.prompt.clone(),
                    references: Vec::new(),
                    size: Some(v.size),
                    work_dir: dir.join("work"),
                };
                Job { index, view: *vi, dir, req, id: dispatch_of(*vi, sample) }
            })
            .collect();
        let cells: Vec<Cell> = order
            .into_iter()
            .map(|(vi, sample, key)| Cell {
                view: estimate.views[vi].name.clone(),
                sample,
                key,
                state: CellState::Queued,
                reason: None,
                error: None,
                made: None,
                hit: false,
                sent: false,
                kept: false,
                billing: None,
                usd: None,
            })
            .collect();
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let source = match &estimate.paid {
            Some(p) => self.concepts.paid_source(&p.model, &p.quality),
            None => self.concepts.source(),
        };
        let flag = Arc::clone(&cancel);
        let held: Vec<(PathBuf, String)> = spend
            .as_ref()
            .map(|sp| jobs.iter().map(|j| (sp.root.clone(), j.id.clone())).collect())
            .unwrap_or_default();
        std::thread::Builder::new()
            .name(format!("concepts-{id}"))
            .spawn(move || dispatch(source, jobs, clays, spend, flag, tx))
            .map_err(|e| {
                for (root, hold) in &held {
                    let _ = budget::release(root, hold);
                }
                err(code::FAILED, format!("could not start the set: {e}"))
            })?;
        let n = estimate.images();
        self.concepts.sets.push(Set {
            id: id.clone(),
            request_id: request_id.to_owned(),
            estimate,
            cells,
            key: None,
            picks: BTreeMap::new(),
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

    /// An accepted set as its package files say, each digest checked: its
    /// views and their passes, its kept paintings, its key and picks, and
    /// whether `chosen.yaml` names it now.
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
        let mut views = Vec::new();
        for v in rec["views"].as_array().into_iter().flatten() {
            let mut passes = serde_json::Map::new();
            for (k, p) in v["passes"].as_object().into_iter().flatten() {
                let (path, ok) = check(p["path"].as_str().unwrap_or_default(), p["sha256"].as_str().unwrap_or_default());
                passes.insert(k.clone(), json!({"path": path.display().to_string(), "sha256": p["sha256"], "verified": ok}));
            }
            views.push(json!({"name": v["name"], "camera": v["camera"], "renderer": v["renderer"], "passes": passes}));
        }
        let key = rec["choice"]["key"].as_str().map(str::to_owned);
        let overrides: Vec<String> = rec["choice"]["overrides"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|o| o.as_str().map(str::to_owned))
            .collect();
        let picks: BTreeMap<String, String> = overrides
            .iter()
            .filter_map(|a| a.split_once('/').map(|(v, _)| (v.to_owned(), a.clone())))
            .collect();
        let chosen: Value = std::fs::read_to_string(sources.join(c::DIR).join(c::CHOSEN))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(Value::Null);
        let cells: Vec<Value> = rec["samples"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| {
                let (path, ok) = check(s["path"].as_str().unwrap_or_default(), s["sha256"].as_str().unwrap_or_default());
                let view = s["view"].as_str().unwrap_or_default();
                let sample = s["sample"].as_str().unwrap_or_default();
                let address = c::address(view, sample);
                json!({
                    "view": view,
                    "sample": sample,
                    "cell": address,
                    "state": "ready",
                    "kept": true,
                    "key": key.as_deref() == Some(address.as_str()),
                    "pick": overrides.contains(&address),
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
            "candidates": rec["candidates"],
            "views": views,
            "key": key,
            "picks": picks,
            "chosen": chosen["set"].as_str() == Some(id),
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
        let paid = set.estimate.paid.is_some();
        let ids: Vec<String> = set.cells.iter().map(|c| set.dispatch_id(&c.address())).collect();
        let root = self.ai.root();
        for (cell, id) in set.cells.iter_mut().zip(ids) {
            if cell.state == CellState::Queued {
                cell.state = CellState::Cancelled;
                cell.reason = Some("cancelled before it was sent".into());
                cancelled.push(cell.address());
                if paid {
                    // Not sent: its hold ends now, not when the thread
                    // comes back from the call in flight.
                    let _ = budget::release(&root, &id);
                    cell.billing = Some("released");
                }
            }
        }
        let sent: Vec<String> = set.cells.iter().filter(|c| c.sent).map(Cell::address).collect();
        Ok(json!({"set": id, "cancelled": cancelled, "sent": sent, "state": set.state(false)}))
    }

    /// The owner's key: `cell` (a ready painting, which is kept too, and
    /// which takes over its view's pick), or none. The key is cleared only
    /// when no view holds a pick, since a pick overrides the key.
    pub fn concept_key(&mut self, id: &str, cell: Option<&str>) -> Result<(), String> {
        self.concepts.poll();
        let set = self.concepts.set_mut(id).ok_or_else(|| format!("no set {id} in this session"))?;
        let Some(at) = cell else {
            if !set.picks.is_empty() {
                let views: Vec<&str> = set.picks.keys().map(String::as_str).collect();
                return Err(format!(
                    "set {id} has picks for {}: clear them first, since a view's pick overrides the key",
                    views.join(", ")
                ));
            }
            set.key = None;
            return Ok(());
        };
        let cell = set
            .cells
            .iter_mut()
            .find(|c| c.address() == at)
            .ok_or_else(|| format!("set {id} has no painting {at}"))?;
        if cell.state != CellState::Ready {
            return Err(format!("painting {at} is {}: only a painting made can be the key", cell.state.name()));
        }
        cell.kept = true;
        let view = cell.view.clone();
        set.key = Some(at.to_owned());
        // The key's view takes no override: the key is its painting.
        set.picks.remove(&view);
        Ok(())
    }

    /// The owner's pick for `view`: `cell` (a ready painting of that view,
    /// kept too), or none. A pick needs a key in another view: it
    /// overrides the key only for the regions its view sees.
    pub fn concept_pick(&mut self, id: &str, view: &str, cell: Option<&str>) -> Result<(), String> {
        self.concepts.poll();
        let set = self.concepts.set_mut(id).ok_or_else(|| format!("no set {id} in this session"))?;
        if set.estimate.view(view).is_none() {
            return Err(format!("set {id} has no view {view}"));
        }
        let Some(at) = cell else {
            set.picks.remove(view);
            return Ok(());
        };
        let Some(key) = set.key.clone() else {
            return Err(format!(
                "set {id} has no key: choose the key first; a view's pick overrides the key only for the regions that view sees"
            ));
        };
        if key.split_once('/').map(|(v, _)| v) == Some(view) {
            return Err(format!("view {view} holds the key ({key}): the key is its painting, it takes no pick"));
        }
        let cell = set
            .cells
            .iter_mut()
            .find(|c| c.address() == at)
            .ok_or_else(|| format!("set {id} has no painting {at}"))?;
        if cell.view != view {
            return Err(format!("{at} is not a painting of view {view}"));
        }
        if cell.state != CellState::Ready {
            return Err(format!("painting {at} is {}: only a painting made can be picked", cell.state.name()));
        }
        cell.kept = true;
        set.picks.insert(view.to_owned(), at.to_owned());
        Ok(())
    }

    /// The owner keeps or drops a painting. The key or a pick is dropped
    /// only after it is cleared or replaced.
    pub fn concept_keep(&mut self, id: &str, cell: &str, keep: bool) -> Result<(), String> {
        self.concepts.poll();
        let set = self.concepts.set_mut(id).ok_or_else(|| format!("no set {id} in this session"))?;
        if !keep && set.key.as_deref() == Some(cell) {
            return Err(format!("{cell} is the key: clear or replace the key before dropping it"));
        }
        if !keep && set.picks.values().any(|p| p == cell) {
            return Err(format!("{cell} is its view's pick: clear or replace the pick before dropping it"));
        }
        let found = set
            .cells
            .iter_mut()
            .find(|c| c.address() == cell)
            .ok_or_else(|| format!("set {id} has no painting {cell}"))?;
        if keep && found.state != CellState::Ready {
            return Err(format!("painting {cell} is {}: only a painting made can be kept", found.state.name()));
        }
        found.kept = keep;
        Ok(())
    }

    /// Accept: the kept paintings, the passes of each view they are of,
    /// provenance, the set's record with its key and picks, and
    /// `chosen.yaml` when there is a key, written into the package as one
    /// step of the block-out's undo. Every cached input is checked against
    /// its digest first; nothing is written when one fails. An Accept
    /// already in the package answers its receipt again.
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
        // Every source byte, checked against its digest: the passes of each
        // view a kept painting is of, once a view.
        let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        let mut views = Vec::new();
        for v in &e.views {
            if !kept.iter().any(|c| c.view == v.name) {
                continue;
            }
            let dir = set_dir.join(&v.name);
            files.push((dir.join("clay.png"), v.clay.read()?));
            files.push((dir.join("id.png"), v.ids.read()?));
            files.push((dir.join("legend.json"), v.legend.read()?));
            views.push(json!({
                "name": v.name,
                "camera": v.eye.json(),
                "renderer": passes::RECIPE,
                "passes": {
                    "clay": {"path": format!("{}/clay.png", v.name), "sha256": v.clay.sha256},
                    "id": {"path": format!("{}/id.png", v.name), "sha256": v.ids.sha256},
                    "legend": {"path": format!("{}/legend.json", v.name), "sha256": v.legend.sha256},
                },
                "mask_sha256": v.mask.sha256,
                "prompt": v.prompt,
                "size": [v.size.0, v.size.1],
            }));
        }
        let mut samples = Vec::new();
        for cell in &kept {
            let at = cell.address();
            let v = e.view(&cell.view).ok_or_else(|| format!("{at}: the set has no view {}", cell.view))?;
            let m = cell.made.as_ref().ok_or_else(|| format!("{at} has no painting"))?;
            let bytes = std::fs::read(&m.painting).map_err(|_| {
                format!("missing cache: {at}'s painting {} is gone; generate it again", m.painting.display())
            })?;
            if c::sha256_hex(&bytes) != m.sha256 {
                return Err(format!("{at}'s painting {} changed since it was made; generate it again", m.painting.display()));
            }
            let role = if set.key.as_deref() == Some(at.as_str()) {
                "key"
            } else if set.picks.get(&cell.view) == Some(&at) {
                "pick"
            } else {
                "kept"
            };
            let prov = json!({
                "kind": "h2recomp concept painting",
                "note": "Original AI-made concept art of our own block-out. The only image sent was the view's clay pass, as the edit input.",
                "origin": if cell.hit { "cache" } else { "generated" },
                "set": id,
                "view": cell.view,
                "sample": cell.sample,
                "cell": at,
                "role": role,
                "camera": v.eye.json(),
                "source": e.source,
                "generator": m.generator,
                "prompt": v.prompt,
                "revised_prompt": m.revised_prompt,
                "inputs": {"clay": v.clay.sha256, "mask": v.mask.sha256},
                "output": {"sha256": m.sha256, "width": m.width, "height": m.height},
                "size_asked": [v.size.0, v.size.1],
                "brief": e.briefing.json(),
                "unbriefed": e.briefing.unbriefed(),
                "accounting": match &e.paid {
                    None => json!({"basis": c::CODEX_ACCOUNTING, "usd": Value::Null}),
                    Some(p) => json!({
                        "basis": c::OPENAI_ACCOUNTING,
                        "usd": if cell.hit { json!(0.0) } else { json!(cell.usd) },
                        "estimate": true,
                        "model": p.model,
                        "quality": p.quality,
                    }),
                },
                "adherence": m.adherence.json(),
            });
            samples.push(json!({
                "view": cell.view,
                "sample": cell.sample,
                "cell": at,
                "path": format!("{}/{}.png", cell.view, cell.sample),
                "sha256": m.sha256,
                "adherence": m.adherence.json(),
            }));
            let dir = set_dir.join(&cell.view);
            files.push((dir.join(format!("{}.png", cell.sample)), bytes));
            files.push((dir.join(format!("{}.prov.json", cell.sample)), c::yaml_text(&prov).into_bytes()));
        }
        let overrides: Vec<String> = set.picks.values().cloned().collect();
        let record = json!({
            "set": id,
            "request_id": set.request_id,
            "map": map,
            "revision": e.revision,
            "estimate": e.digest,
            "views": views,
            "candidates": e.candidates,
            "brief": e.briefing.json(),
            "unbriefed": e.briefing.unbriefed(),
            "steering": e.steering.json(),
            "source": e.source,
            "generator": e.generator,
            "accounting": e.accounting(),
            "adherence_version": adherence::VERSION,
            "choice": {"key": set.key, "overrides": overrides},
            "samples": samples,
        });
        let record_text = c::yaml_text(&record).into_bytes();
        let set_sha = c::sha256_hex(&record_text);
        files.push((set_dir.join(c::SET_FILE), record_text));
        if let Some(key) = &set.key {
            let chosen = json!({"set": id, "key": key, "overrides": overrides});
            files.push((sources.join(c::DIR).join(c::CHOSEN), c::yaml_text(&chosen).into_bytes()));
        }
        let attributes = package.join(".gitattributes");
        if let Some(text) = c::with_lfs_rule(&std::fs::read_to_string(&attributes).unwrap_or_default()) {
            files.push((attributes, text.into_bytes()));
        }
        let key = set.key.clone();
        let picks = set.picks.clone();
        let kept_ids: Vec<String> = kept.iter().map(|c| c.address()).collect();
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
        let rel = |p: &Path| hostfs::slash_path(p.strip_prefix(&package).unwrap_or(p));
        let receipt = json!({
            "set": id,
            "map": map,
            "key": key,
            "picks": picks,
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

    /// `concept.settle` and the board's Settle: ends a paid hold whose
    /// outcome nobody saw (unknown, or reserved by another run) as charged
    /// at its quote or released (`budget::resolve`). The owner's alone: an
    /// agent's call (`owner` false) is refused. A hold in flight in this
    /// run settles itself and is refused here.
    pub fn concept_settle(&mut self, dispatch: &str, outcome: Outcome, owner: bool) -> Result<Value, RpcError> {
        if !owner {
            let mut e = refused("only the owner settles a paid hold: Settle it on the set's board in History");
            e.data = Some(json!({"error": "concept.owner_only", "dispatch": dispatch}));
            return Err(e);
        }
        let root = self.ai.root();
        let hold = budget::hold(&root, dispatch)
            .filter(budget::Reservation::held)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("no held reservation {dispatch}")))?;
        if !hold.ambiguous() {
            return Err(refused(format!(
                "dispatch {dispatch} is a call in flight in this run: it settles itself when the source answers"
            )));
        }
        let usd = match outcome {
            Outcome::Charged => Some(hold.usd),
            Outcome::Released => None,
        };
        budget::resolve(&root, dispatch, &hold.provider, usd, &budget::today())
            .map_err(|e| err(code::FAILED, e.message()))?;
        // A cell of this session shows the outcome.
        self.concepts.poll();
        for set in &mut self.concepts.sets {
            let ids: Vec<String> = set.cells.iter().map(|c| set.dispatch_id(&c.address())).collect();
            for (cell, d) in set.cells.iter_mut().zip(ids) {
                if d == dispatch {
                    cell.billing = Some(outcome.name());
                    cell.usd = usd;
                }
            }
        }
        self.info(format!("paid hold {dispatch} settled: {}", outcome.name()));
        Ok(json!({"dispatch": dispatch, "outcome": outcome.name(), "provider": hold.provider, "usd": usd}))
    }

    pub(super) fn run_concept(&mut self, action: ConceptAction) {
        let r = match action {
            ConceptAction::Key { set, cell } => self.concept_key(&set, cell.as_deref()),
            ConceptAction::Pick { set, view, cell } => self.concept_pick(&set, &view, cell.as_deref()),
            ConceptAction::Keep { set, cell, keep } => self.concept_keep(&set, &cell, keep),
            ConceptAction::Accept { set } => self.concept_accept(&set).map(drop),
            ConceptAction::Settle { dispatch, outcome } => {
                self.concept_settle(&dispatch, outcome, true).map(drop).map_err(|e| e.message)
            }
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
