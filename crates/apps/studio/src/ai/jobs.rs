//! The job queue: one for every kind. A job is `queued`, `running`
//! (progress 0 to 1 and a note), `done`, `failed` or `cancelled`. At most
//! [`CLOUD_SLOTS`] cloud jobs and [`LOCAL_SLOTS`] local ones run at once per
//! provider. A job's files are made in a temporary directory beside its
//! cache entry and moved in whole, so a cancelled or failed job leaves
//! nothing behind.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::budget;
use super::cache;
use super::chat::{ChatProvider, OpenAiChat};
use super::keys::{self, KeyStore, Keychain};
use super::policy;
use super::provenance::{self, InputRecord, Provenance};
use super::provider::{Cost, Ctx, Input, Kind, Privacy, Provider, Request};
use super::AiError;

/// Cloud jobs at once, per provider.
pub const CLOUD_SLOTS: usize = 4;
/// Local jobs at once, per provider (one GPU).
pub const LOCAL_SLOTS: usize = 1;
/// The cache's size cap.
pub const CACHE_CAP_BYTES: u64 = 2 * 1024 * 1024 * 1024;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobState {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl JobState {
    pub fn name(self) -> &'static str {
        match self {
            JobState::Queued => "queued",
            JobState::Running => "running",
            JobState::Done => "done",
            JobState::Failed => "failed",
            JobState::Cancelled => "cancelled",
        }
    }

    pub fn finished(self) -> bool {
        matches!(self, JobState::Done | JobState::Failed | JobState::Cancelled)
    }
}

/// A job as it is now.
#[derive(Clone, Debug)]
pub struct JobInfo {
    pub id: u64,
    pub kind: Kind,
    pub provider: String,
    pub model: String,
    pub prompt: String,
    pub state: JobState,
    pub progress: f32,
    pub note: String,
    pub cached: bool,
    pub estimate: Cost,
    pub cost_usd: f64,
    pub outputs: Vec<PathBuf>,
    pub provenance: Option<Value>,
    /// (code, message) of a failure.
    pub error: Option<(String, String)>,
}

impl JobInfo {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind.name(),
            "provider": self.provider,
            "model": self.model,
            "prompt": self.prompt,
            "state": self.state.name(),
            "progress": self.progress,
            "note": self.note,
            "cached": self.cached,
            "estimate": {"usd": self.estimate.usd, "seconds": self.estimate.seconds},
            "cost_usd": self.cost_usd,
            "outputs": self.outputs.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
            "provenance": self.provenance,
            "error": self.error.as_ref().map(|(c, m)| json!({"code": c, "message": m})),
        })
    }
}

struct Job {
    cancel: Arc<AtomicBool>,
    info: Mutex<JobInfo>,
}

struct Inner {
    root: Mutex<Option<PathBuf>>,
    providers: Mutex<Vec<Arc<dyn Provider>>>,
    chats: Mutex<Vec<Arc<dyn ChatProvider>>>,
    keys: Mutex<Arc<dyn KeyStore>>,
    jobs: Mutex<Vec<Arc<Job>>>,
    next: AtomicU64,
    ledger: Mutex<()>,
    slots: Mutex<HashMap<String, usize>>,
    slot_free: Condvar,
    cache_cap: AtomicU64,
}

/// The AI layer's state: providers, keys, jobs and the budget. Cloning
/// shares it.
#[derive(Clone)]
pub struct Hub {
    inner: Arc<Inner>,
}

impl Default for Hub {
    fn default() -> Hub {
        Hub::new()
    }
}

fn digests(inputs: &[Input]) -> Result<Vec<String>, AiError> {
    inputs
        .iter()
        .map(|i| {
            fs::read(&i.path)
                .map(|b| cache::sha256_hex(&b))
                .map_err(|e| AiError::BadRequest(format!("input {}: {e}", i.path.display())))
        })
        .collect()
}

impl Hub {
    /// A hub with the OpenAI chat provider and the Keychain; no
    /// generators until a slice adds them.
    pub fn new() -> Hub {
        let hub = Hub {
            inner: Arc::new(Inner {
                root: Mutex::new(None),
                providers: Mutex::new(Vec::new()),
                chats: Mutex::new(Vec::new()),
                keys: Mutex::new(Arc::new(Keychain)),
                jobs: Mutex::new(Vec::new()),
                next: AtomicU64::new(0),
                ledger: Mutex::new(()),
                slots: Mutex::new(HashMap::new()),
                slot_free: Condvar::new(),
                cache_cap: AtomicU64::new(CACHE_CAP_BYTES),
            }),
        };
        hub.add_chat(Arc::new(OpenAiChat::default()));
        hub
    }

    pub fn add_provider(&self, p: Arc<dyn Provider>) {
        let mut all = lock(&self.inner.providers);
        all.retain(|x| x.id() != p.id());
        all.push(p);
    }

    pub fn add_chat(&self, p: Arc<dyn ChatProvider>) {
        let mut all = lock(&self.inner.chats);
        all.retain(|x| x.id() != p.id());
        all.push(p);
    }

    pub fn set_keys(&self, keys: Arc<dyn KeyStore>) {
        *lock(&self.inner.keys) = keys;
    }

    pub fn keys(&self) -> Arc<dyn KeyStore> {
        Arc::clone(&lock(&self.inner.keys))
    }

    /// Where the cache, ledger and caps live.
    pub fn set_root(&self, root: PathBuf) {
        *lock(&self.inner.root) = Some(root);
    }

    /// Sets the root unless one was set: the API passes the data root's
    /// `ai` folder.
    pub fn default_root(&self, root: PathBuf) {
        let mut r = lock(&self.inner.root);
        if r.is_none() {
            *r = Some(root);
        }
    }

    pub fn root(&self) -> PathBuf {
        lock(&self.inner.root)
            .clone()
            .unwrap_or_else(|| content::store::default_data_root().join("ai"))
    }

    pub fn set_cache_cap(&self, bytes: u64) {
        self.inner.cache_cap.store(bytes, Ordering::Relaxed);
    }

    pub fn providers(&self) -> Vec<Arc<dyn Provider>> {
        lock(&self.inner.providers).clone()
    }

    pub fn provider(&self, id: &str) -> Result<Arc<dyn Provider>, AiError> {
        lock(&self.inner.providers)
            .iter()
            .find(|p| p.id() == id)
            .cloned()
            .ok_or_else(|| AiError::NoProvider(format!("no provider {id} (ai.providers lists them)")))
    }

    pub fn chats(&self) -> Vec<Arc<dyn ChatProvider>> {
        lock(&self.inner.chats).clone()
    }

    pub fn chat_provider(&self, id: &str) -> Result<Arc<dyn ChatProvider>, AiError> {
        lock(&self.inner.chats)
            .iter()
            .find(|p| p.id() == id)
            .cloned()
            .ok_or_else(|| AiError::NoProvider(format!("no chat provider {id}")))
    }

    /// The checks a request passes before it runs: provider, kind, policy,
    /// key. Returns the provider and the model.
    fn vet(&self, req: &Request) -> Result<(Arc<dyn Provider>, String), AiError> {
        let provider = self.provider(&req.provider)?;
        if !provider.kinds().contains(&req.kind) {
            return Err(AiError::Unsupported(format!(
                "{} does not make {}",
                req.provider,
                req.kind.name()
            )));
        }
        policy::check(req, provider.privacy())?;
        if let Some(service) = provider.key_service() {
            if !self.keys().present(service) {
                return Err(keys::missing(service));
            }
        }
        let model = req
            .model
            .clone()
            .unwrap_or_else(|| provider.default_model().to_owned());
        Ok((provider, model))
    }

    /// What a request would cost, and whether the cache already has it.
    pub fn estimate(&self, req: &Request) -> Result<(Cost, bool), AiError> {
        let (provider, model) = self.vet(req)?;
        let key = cache::key(req, &model, &digests(&req.inputs)?);
        let hit = cache::lookup(&self.root(), req.kind, &key).is_some();
        let cost = if hit { Cost::default() } else { provider.estimate(req) };
        Ok((cost, hit))
    }

    /// Queues a request and answers with the job's id. A cache hit is done
    /// at once and costs nothing. Over the month's cap it is refused unless
    /// `confirm`.
    pub fn submit(&self, req: Request, confirm: bool) -> Result<u64, AiError> {
        let (provider, model) = self.vet(&req)?;
        let digests = digests(&req.inputs)?;
        let key = cache::key(&req, &model, &digests);
        let root = self.root();
        let estimate = provider.estimate(&req);
        let hit = cache::lookup(&root, req.kind, &key);
        if hit.is_none() {
            budget::gate(&root, &req.provider, estimate.usd, confirm, &budget::today())?;
        }
        let id = self.inner.next.fetch_add(1, Ordering::SeqCst) + 1;
        let mut info = JobInfo {
            id,
            kind: req.kind,
            provider: req.provider.clone(),
            model: model.clone(),
            prompt: req.prompt.clone(),
            state: JobState::Queued,
            progress: 0.0,
            note: String::new(),
            cached: false,
            estimate,
            cost_usd: 0.0,
            outputs: Vec::new(),
            provenance: None,
            error: None,
        };
        if let Some(prov) = hit {
            let dir = cache::entry_dir(&root, req.kind, &key);
            info.state = JobState::Done;
            info.progress = 1.0;
            info.cached = true;
            info.note = "cache hit".to_owned();
            info.outputs = prov.outputs.iter().map(|o| dir.join(o)).collect();
            info.provenance = Some(prov.to_json());
            lock(&self.inner.jobs).push(Arc::new(Job {
                cancel: Arc::new(AtomicBool::new(false)),
                info: Mutex::new(info),
            }));
            return Ok(id);
        }
        let job = Arc::new(Job {
            cancel: Arc::new(AtomicBool::new(false)),
            info: Mutex::new(info),
        });
        lock(&self.inner.jobs).push(Arc::clone(&job));
        let hub = self.clone();
        std::thread::spawn(move || {
            hub.run_job(&job, provider, req, model, key, digests, root);
        });
        Ok(id)
    }

    fn acquire(&self, job: &Job, provider: &dyn Provider) -> bool {
        let limit = match provider.privacy() {
            Privacy::Cloud => CLOUD_SLOTS,
            Privacy::Local => LOCAL_SLOTS,
        };
        let mut slots = lock(&self.inner.slots);
        loop {
            if job.cancel.load(Ordering::SeqCst) {
                return false;
            }
            let used = slots.entry(provider.id().to_owned()).or_insert(0);
            if *used < limit {
                *used += 1;
                return true;
            }
            slots = self
                .inner
                .slot_free
                .wait_timeout(slots, Duration::from_millis(20))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    fn release(&self, provider: &dyn Provider) {
        let mut slots = lock(&self.inner.slots);
        if let Some(n) = slots.get_mut(provider.id()) {
            *n = n.saturating_sub(1);
        }
        self.inner.slot_free.notify_all();
    }

    fn run_job(
        &self,
        job: &Arc<Job>,
        provider: Arc<dyn Provider>,
        req: Request,
        model: String,
        key: String,
        digests: Vec<String>,
        root: PathBuf,
    ) {
        let cancelled = |job: &Job| {
            let mut i = lock(&job.info);
            i.state = JobState::Cancelled;
            i.note = "cancelled".to_owned();
        };
        if !self.acquire(job, provider.as_ref()) {
            cancelled(job.as_ref());
            return;
        }
        {
            let mut i = lock(&job.info);
            i.state = JobState::Running;
            i.note = "running".to_owned();
        }
        let started = Instant::now();
        let final_dir = cache::entry_dir(&root, req.kind, &key);
        let tmp = final_dir.with_extension(format!("tmp-{}", lock(&job.info).id));
        let _ = fs::remove_dir_all(&tmp);
        let result = fs::create_dir_all(&tmp)
            .map_err(|e| AiError::Failed(format!("{}: {e}", tmp.display())))
            .and_then(|()| {
                let sink_job = Arc::clone(job);
                let ctx = Ctx {
                    dir: tmp.clone(),
                    keys: self.keys(),
                    cancel: Arc::clone(&job.cancel),
                    sink: Arc::new(move |f, note| {
                        let mut i = lock(&sink_job.info);
                        i.progress = f;
                        i.note = note.to_owned();
                    }),
                };
                provider.run(&req, &ctx)
            });
        let result = if job.cancel.load(Ordering::SeqCst) {
            Err(AiError::Cancelled)
        } else {
            result
        };
        match result {
            Ok(out) => {
                let seconds = started.elapsed().as_secs_f64();
                let usd = out.usd.unwrap_or_else(|| lock(&job.info).estimate.usd);
                let prov = Provenance {
                    kind: req.kind.name().to_owned(),
                    provider: req.provider.clone(),
                    model: if out.model.is_empty() { model.clone() } else { out.model.clone() },
                    version: out.version.clone(),
                    prompt: req.prompt.clone(),
                    revised_prompt: out.revised_prompt.clone(),
                    params: req.params.clone(),
                    seed: req.seed,
                    inputs: req
                        .inputs
                        .iter()
                        .zip(&digests)
                        .map(|(i, d)| InputRecord {
                            path: i.path.display().to_string(),
                            sha256: d.clone(),
                            origin: i.origin.name().to_owned(),
                        })
                        .collect(),
                    outputs: out.files.clone(),
                    cost_usd: usd,
                    seconds,
                    licence: out.licence.clone(),
                    parent: req.parent,
                    created: budget::now(),
                    cache_key: key.clone(),
                    brief: req.brief.clone(),
                };
                let stored = fs::write(
                    tmp.join("provenance.json"),
                    serde_json::to_string_pretty(&prov.to_json()).unwrap_or_default(),
                )
                .map_err(|e| AiError::Failed(format!("provenance.json: {e}")))
                .and_then(|()| {
                    if final_dir.exists() {
                        let _ = fs::remove_dir_all(&final_dir);
                    }
                    fs::rename(&tmp, &final_dir)
                        .map_err(|e| AiError::Failed(format!("cache entry: {e}")))
                });
                match stored {
                    Ok(()) => {
                        {
                            let _guard = lock(&self.inner.ledger);
                            let _ = budget::record(
                                &root,
                                &budget::Entry {
                                    t: budget::now(),
                                    day: budget::today(),
                                    provider: req.provider.clone(),
                                    kind: req.kind.name().to_owned(),
                                    usd,
                                    job: lock(&job.info).id,
                                },
                            );
                        }
                        let mut i = lock(&job.info);
                        i.state = JobState::Done;
                        i.progress = 1.0;
                        i.note = "done".to_owned();
                        i.cost_usd = usd;
                        i.outputs = prov.outputs.iter().map(|o| final_dir.join(o)).collect();
                        i.provenance = Some(prov.to_json());
                    }
                    Err(e) => self.fail(job, &tmp, &e),
                }
                cache::evict(&root, self.inner.cache_cap.load(Ordering::Relaxed));
            }
            Err(AiError::Cancelled) => {
                let _ = fs::remove_dir_all(&tmp);
                cancelled(job.as_ref());
            }
            Err(e) => self.fail(job, &tmp, &e),
        }
        self.release(provider.as_ref());
    }

    fn fail(&self, job: &Job, tmp: &Path, e: &AiError) {
        let _ = fs::remove_dir_all(tmp);
        let mut i = lock(&job.info);
        i.state = JobState::Failed;
        i.note = "failed".to_owned();
        i.error = Some((e.code().to_owned(), e.message()));
    }

    fn find(&self, id: u64) -> Result<Arc<Job>, AiError> {
        lock(&self.inner.jobs)
            .iter()
            .find(|j| lock(&j.info).id == id)
            .cloned()
            .ok_or_else(|| AiError::NotFound(format!("no job {id} (ai.jobs lists them)")))
    }

    pub fn job(&self, id: u64) -> Result<JobInfo, AiError> {
        Ok(lock(&self.find(id)?.info).clone())
    }

    pub fn jobs(&self) -> Vec<JobInfo> {
        lock(&self.inner.jobs)
            .iter()
            .map(|j| lock(&j.info).clone())
            .collect()
    }

    /// Asks a job to stop. A queued job is cancelled at once; a running
    /// one when its provider next checks. Returns whether the job was
    /// still unfinished.
    pub fn cancel(&self, id: u64) -> Result<bool, AiError> {
        let job = self.find(id)?;
        let mut i = lock(&job.info);
        if i.state.finished() {
            return Ok(false);
        }
        job.cancel.store(true, Ordering::SeqCst);
        if i.state == JobState::Queued {
            i.state = JobState::Cancelled;
            i.note = "cancelled".to_owned();
        }
        Ok(true)
    }

    /// Waits for a job to finish; false on timeout.
    pub fn wait(&self, id: u64, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        loop {
            match self.job(id) {
                Ok(i) if i.state.finished() => return true,
                Err(_) => return false,
                _ => {}
            }
            if Instant::now() >= end {
                return false;
            }
            std::thread::park_timeout(Duration::from_millis(5));
        }
    }

    /// Waits until no job is queued or running; false on timeout.
    pub fn wait_idle(&self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        loop {
            if self.jobs().iter().all(|j| j.state.finished()) {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            std::thread::park_timeout(Duration::from_millis(5));
        }
    }

    /// Keeps output `index` of a done job at `dest`, with its provenance
    /// beside it (`<dest>.prov.json`). Returns the two paths.
    pub fn accept(&self, id: u64, index: usize, dest: &Path) -> Result<(PathBuf, PathBuf), AiError> {
        let info = self.job(id)?;
        if info.state != JobState::Done {
            return Err(AiError::BadRequest(format!(
                "job {id} is {}: only a done job is accepted",
                info.state.name()
            )));
        }
        let from = info.outputs.get(index).ok_or_else(|| {
            AiError::BadRequest(format!("job {id} has {} outputs, not {index}", info.outputs.len()))
        })?;
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| AiError::Failed(format!("{}: {e}", parent.display())))?;
        }
        fs::copy(from, dest)
            .map_err(|e| AiError::Failed(format!("{}: {e}", dest.display())))?;
        let mut record = info.provenance.unwrap_or(Value::Null);
        if let Value::Object(o) = &mut record {
            o.insert(
                "accepted".to_owned(),
                json!({"job": id, "output": index, "asset": dest.file_name().map(|n| n.to_string_lossy().into_owned())}),
            );
        }
        let prov = provenance::write_beside(dest, &record)?;
        Ok((dest.to_path_buf(), prov))
    }
}
