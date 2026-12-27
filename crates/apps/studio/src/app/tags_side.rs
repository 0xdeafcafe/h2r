//! Tag sidebar selection and Home’s recent levels (docs/apps/studio/editor-tags.md,
//! "The side"). The library tree in `ui/library.rs` expands or folds folders.
//! `tags.side` (`api/tags_side.rs`) reports the selection ([`TagsSide`]),
//! the folder’s tags and cached picture states ([`ThumbCache`]), and the
//! levels last opened ([`RecentLevels`]).
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use serde_json::{Value, json};

use super::level_catalog::{Catalog, Entry, OpenWith, What};
use super::map_pack::Picture;

mod folder;
pub use folder::{SideView, TagsSide};

// ---- Recent levels ---------------------------------------------------------

/// How many levels are kept.
pub const RECENT_KEEP: usize = 12;
/// How many the **Recent** row shows.
pub const RECENT_SHOWN: usize = 5;

/// How a level was opened, enough to find its card again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opened {
    /// A level of a disc-folder source: its kind's slug, the source's
    /// path and the map's file stem.
    Content { slug: String, path: String, map: String },
    /// A map of the Halo 2 source the user opened.
    Select(String),
    /// A map of the Halo 1 source the user opened.
    Halo1(String),
    /// A Campaign Evolved level in a Windows IoStore source.
    Evolved { path: String, map: String },
}

impl Opened {
    pub fn of(with: &OpenWith) -> Self {
        match with {
            OpenWith::Content { kind, path, map } => {
                Self::Content { slug: kind.slug().to_owned(), path: path.to_string_lossy().into_owned(), map: map.clone() }
            }
            OpenWith::Select(stem) => Self::Select(stem.clone()),
            OpenWith::SelectHalo1(stem) => Self::Halo1(stem.clone()),
            OpenWith::Evolved { path, map } => Self::Evolved { path: path.to_string_lossy().into_owned(), map: map.clone() },
        }
    }

    /// The same level by another spelling of its name.
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Content { slug: a, path: p, map: m }, Self::Content { slug: b, path: q, map: n }) => {
                a == b && p == q && m.eq_ignore_ascii_case(n)
            }
            (Self::Select(a), Self::Select(b)) | (Self::Halo1(a), Self::Halo1(b)) => a.eq_ignore_ascii_case(b),
            (Self::Evolved { path: a, map: m }, Self::Evolved { path: b, map: n }) => a == b && m.eq_ignore_ascii_case(n),
            _ => false,
        }
    }

    /// The game and stem this opens, whichever source it came from. A
    /// Campaign Evolved level is named by its container and its level.
    pub fn identity(&self) -> Option<(cmd_import::Game, String)> {
        Some(match self {
            Self::Content { slug, map, .. } => (cmd_import::Kind::from_slug(slug)?.game(), map.to_ascii_lowercase()),
            Self::Select(stem) => (cmd_import::Game::Halo2, stem.to_ascii_lowercase()),
            Self::Halo1(stem) => (cmd_import::Game::Halo1, stem.to_ascii_lowercase()),
            Self::Evolved { path, map } => (cmd_import::Game::CampaignEvolved, format!("{path}:{map}").to_ascii_lowercase()),
        })
    }

    /// Whether `with` is this level.
    pub fn is(&self, with: &OpenWith) -> bool {
        self.same(&Self::of(with))
            // A map opened by name is the same level its source's card opens by path.
            || match (self, with) {
                (Self::Select(stem), OpenWith::Content { kind, map, .. }) => {
                    kind.game() == cmd_import::Game::Halo2 && stem.eq_ignore_ascii_case(map)
                }
                (Self::Halo1(stem), OpenWith::Content { kind, map, .. }) => {
                    kind.game() == cmd_import::Game::Halo1 && stem.eq_ignore_ascii_case(map)
                }
                (Self::Evolved { path, map }, OpenWith::Evolved { path: other_path, map: other_map }) => {
                    path == &other_path.to_string_lossy() && map.eq_ignore_ascii_case(other_map)
                }
                _ => false,
            }
    }

    /// How the agent API words how to open this level.
    pub fn to_json_pub(&self) -> Value {
        self.to_json()
    }

    pub(super) fn from_json_pub(v: &Value) -> Option<Self> {
        Self::from_json(v)
    }

    /// What opens it by its own words, for a level no catalog has a card
    /// of. One of a source opened by hand needs that source again.
    pub(super) fn action(&self) -> Option<super::Action> {
        Some(match self {
            Self::Content { slug, path, map } => {
                OpenWith::Content { kind: cmd_import::Kind::from_slug(slug)?, path: path.into(), map: map.clone() }.action()
            }
            Self::Evolved { path, map } => OpenWith::Evolved { path: path.into(), map: map.clone() }.action(),
            Self::Select(_) | Self::Halo1(_) => return None,
        })
    }

    fn to_json(&self) -> Value {
        match self {
            Self::Content { slug, path, map } => json!({"with": "content", "slug": slug, "path": path, "map": map}),
            Self::Select(stem) => json!({"with": "select", "map": stem}),
            Self::Halo1(stem) => json!({"with": "halo1", "map": stem}),
            Self::Evolved { path, map } => json!({"with": "campaign-evolved", "path": path, "map": map}),
        }
    }

    fn from_json(v: &Value) -> Option<Self> {
        let map = v["map"].as_str()?.to_owned();
        Some(match v["with"].as_str()? {
            "content" => Self::Content { slug: v["slug"].as_str()?.to_owned(), path: v["path"].as_str()?.to_owned(), map },
            "select" => Self::Select(map),
            "halo1" => Self::Halo1(map),
            "campaign-evolved" => Self::Evolved { path: v["path"].as_str()?.to_owned(), map },
            _ => return None,
        })
    }
}

/// One level opened, and when (seconds since the Unix epoch).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recent {
    pub with: Opened,
    pub at: u64,
}

/// The levels last opened, newest first, kept in `<data>/studio/recent-levels.json`.
#[derive(Default)]
pub struct RecentLevels {
    list: Vec<Recent>,
    /// The file the list was read from; set by the first read.
    file: Option<PathBuf>,
    read: bool,
}

impl RecentLevels {
    fn path(root: &Path) -> PathBuf {
        root.join("studio").join("recent-levels.json")
    }

    /// Read the file once, when there is a root to read it under.
    fn load(&mut self, root: Option<&Path>) {
        if self.read {
            return;
        }
        self.read = true;
        let Some(root) = root else { return };
        let file = Self::path(root);
        if let Ok(bytes) = std::fs::read(&file)
            && let Ok(Value::Array(rows)) = serde_json::from_slice::<Value>(&bytes)
        {
            self.list = rows
                .iter()
                .filter_map(|r| Some(Recent { with: Opened::from_json(r)?, at: r["at"].as_u64()? }))
                .take(RECENT_KEEP)
                .collect();
        }
        self.file = Some(file);
    }

    /// The levels, newest first.
    pub fn list(&mut self, root: Option<&Path>) -> &[Recent] {
        self.load(root);
        &self.list
    }

    /// A level was opened at `at`: it moves to the front, once.
    pub fn record(&mut self, root: Option<&Path>, with: Opened, at: u64) {
        self.load(root);
        self.list.retain(|r| !r.with.same(&with));
        self.list.insert(0, Recent { with, at });
        self.list.truncate(RECENT_KEEP);
        self.write();
    }

    /// The levels as they were last read.
    pub(super) fn known(&self) -> &[Recent] {
        &self.list
    }

    /// Take the level `id` ([`Opened::identity`]) off the list, however it
    /// was opened. Answers the entry it had.
    pub(super) fn take(&mut self, root: Option<&Path>, id: &(cmd_import::Game, String)) -> Option<Recent> {
        self.load(root);
        let at = self.list.iter().position(|r| r.with.identity().as_ref() == Some(id))?;
        let was = self.list.remove(at);
        self.list.retain(|r| r.with.identity().as_ref() != Some(id));
        self.write();
        Some(was)
    }

    /// Put an entry back in its place by when it was opened.
    pub(super) fn put_back(&mut self, root: Option<&Path>, was: Recent) {
        self.load(root);
        self.list.retain(|r| !r.with.same(&was.with));
        self.list.push(was);
        self.list.sort_by_key(|r| std::cmp::Reverse(r.at));
        self.list.truncate(RECENT_KEEP);
        self.write();
    }

    fn write(&self) {
        if let Some(file) = &self.file {
            let rows: Vec<Value> = self
                .list
                .iter()
                .map(|r| {
                    let mut v = r.with.to_json();
                    v["at"] = json!(r.at);
                    v
                })
                .collect();
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(file, Value::Array(rows).to_string());
        }
    }
}

/// Seconds since the Unix epoch.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// "just now", "5 min ago", "3 h ago", "2 days ago" for a level opened at
/// `at` when it is `now`.
pub fn opened_ago(now: u64, at: u64) -> String {
    let s = now.saturating_sub(at);
    match s {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86_400 => format!("{} h ago", s / 3600),
        86_400..172_800 => "yesterday".to_owned(),
        _ => format!("{} days ago", s / 86_400),
    }
}

/// The same as Home says it: `Just now`, `20 minutes ago`,
/// `Yesterday`, `Monday`, `12 December`, by the calendar where the user is.
pub fn opened_on(now: u64, at: u64) -> String {
    day_words(now, at, zone_offset(now), zone_offset(at))
}

/// Seconds this machine's clock is ahead of UTC at `at`.
fn zone_offset(at: u64) -> i64 {
    #[cfg(unix)]
    {
        let t = at as libc::time_t;
        // SAFETY: `tm` is plain numbers and a pointer that may be null, and
        // localtime_r writes it from the time it is given.
        let (tm, there) = unsafe {
            let mut tm: libc::tm = std::mem::zeroed();
            let there = !libc::localtime_r(&t, &mut tm).is_null();
            (tm, there)
        };
        if there {
            return tm.tm_gmtoff as i64;
        }
    }
    let _ = at;
    0
}

fn day_words(now: u64, at: u64, zone_now: i64, zone_at: i64) -> String {
    const WEEK: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MONTHS: [&str; 12] =
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let day = |t: u64, zone: i64| (t as i64 + zone).div_euclid(86_400);
    let (today, then) = (day(now, zone_now), day(at, zone_at));
    let ago = now.saturating_sub(at);
    match (ago, today - then) {
        (0..60, _) => "Just now".to_owned(),
        (60..3600, _) => format!("{} ago", super::frame::plural((ago / 60) as usize, "minute", "minutes")),
        (_, ..=0) => format!("{} ago", super::frame::plural((ago / 3600) as usize, "hour", "hours")),
        (_, 1) => "Yesterday".to_owned(),
        // The first of January 1970 was a Thursday.
        (_, 2..=6) => WEEK[(then + 4).rem_euclid(7) as usize].to_owned(),
        _ => {
            let (year, month, date) = super::films::civil(then);
            let words = format!("{date} {}", MONTHS[month.clamp(1, 12) as usize - 1]);
            if year == super::films::civil(today).0 { words } else { format!("{words} {year}") }
        }
    }
}

/// A recent level with the catalog card that opens it.
pub struct Shown<'a, 'c> {
    pub recent: Recent,
    pub entry: &'a Entry<'c>,
    pub with: OpenWith,
}

/// The recent levels the catalog still has a card for, in recent order. A
/// level whose source is gone is not listed, and a level is listed once.
pub fn resolve<'a, 'c>(recent: &[Recent], catalog: &'a Catalog<'c>) -> Vec<Shown<'a, 'c>> {
    let entries: Vec<&Entry<'c>> = catalog.tabs.iter().flat_map(|t| &t.groups).flat_map(|g| &g.entries).collect();
    let mut seen: Vec<&str> = Vec::new();
    recent
        .iter()
        .filter_map(|r| {
            // The card by its exact source first, else by the map's name.
            let found = entries.iter().find_map(|e| match &e.what {
                What::Open(with) if r.with.same(&Opened::of(with)) => Some((*e, with.clone())),
                _ => None,
            });
            let found = found.or_else(|| {
                entries.iter().find_map(|e| match &e.what {
                    What::Open(with) if r.with.is(with) => Some((*e, with.clone())),
                    _ => None,
                })
            });
            // A level opened from a source the catalog folded into a better
            // one is that one's row.
            let found = found.or_else(|| {
                let id = r.with.identity()?;
                entries.iter().find_map(|e| match &e.what {
                    What::Open(with) if with.identity() == id => Some((*e, with.clone())),
                    _ => None,
                })
            });
            // A level opened by its name and by its source's card is one level.
            let (entry, with) = found.filter(|(e, _)| !seen.contains(&e.id.as_str()))?;
            seen.push(entry.id.as_str());
            Some(Shown { recent: r.clone(), entry, with })
        })
        .collect()
}

impl super::App {
    /// Where the recent levels are kept: the data root, and in tests (with
    /// none set) nowhere.
    fn recent_root(&self) -> Option<PathBuf> {
        (!cfg!(test) || self.data_root.is_some()).then(|| self.data_root())
    }

    /// A level was opened: it is the last one now.
    pub(crate) fn remember_level(&mut self, with: Opened) {
        if self.recent_nested {
            return;
        }
        let root = self.recent_root();
        self.recent_levels.record(root.as_deref(), with, now());
    }

    /// Take a level off the levels last opened. Its files stay.
    pub(super) fn recent_take(&mut self, id: &(cmd_import::Game, String)) -> Option<Recent> {
        let root = self.recent_root();
        self.recent_levels.take(root.as_deref(), id)
    }

    pub(super) fn recent_put_back(&mut self, was: Recent) {
        let root = self.recent_root();
        self.recent_levels.put_back(root.as_deref(), was);
    }

    /// The levels opened, newest first.
    pub fn recent_levels(&mut self) -> Vec<Recent> {
        let root = self.recent_root();
        self.recent_levels.list(root.as_deref()).to_vec()
    }
}

/// What a gallery card of a tag shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardKind {
    /// The bitmap's first image.
    Bitmap,
    /// The model drawn (a render model, or an object's model).
    Model,
    /// The sound's waveform.
    Sound,
    /// The group's glyph and name: nothing to draw.
    Glyph,
}

impl CardKind {
    pub fn of(group: map::FourCC) -> Self {
        use super::kinds::{Preview, kind};
        match &group.0 {
            b"bitm" => Self::Bitmap,
            b"mode" => Self::Model,
            b"snd!" => Self::Sound,
            _ if kind(group).preview == Preview::ModelRender => Self::Model,
            _ => Self::Glyph,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Bitmap => "bitmap",
            Self::Model => "model",
            Self::Sound => "waveform",
            Self::Glyph => "glyph",
        }
    }
}

// ---- Thumbnails ------------------------------------------------------------

/// A thumbnail's identity: the checksum of the map that holds the tag and the
/// tag's id in it. The same bytes in another file share it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ThumbKey {
    pub checksum: u32,
    pub tag: u32,
}

impl ThumbKey {
    /// The picture's file under the cache dir.
    pub fn file_name(&self) -> String {
        format!("{:08x}-{:08x}.png", self.checksum, self.tag)
    }

    pub fn text(&self) -> String {
        format!("{:08x}-{:08x}", self.checksum, self.tag)
    }
}

/// A card's picture as the gallery has it.
#[derive(Clone, Copy, Debug)]
pub enum Thumb<'a> {
    /// Not asked for.
    Unasked,
    /// A worker is on it.
    Pending,
    Ready(&'a Arc<Picture>),
    /// It has none (and why): the card keeps its glyph.
    Failed(&'a str),
}

impl Thumb<'_> {
    pub fn word(&self) -> &'static str {
        match self {
            Self::Unasked => "unasked",
            Self::Pending => "pending",
            Self::Ready(_) => "ready",
            Self::Failed(_) => "failed",
        }
    }
}

/// What a job found: the thumbnail's identity, and how to draw it when no
/// picture of it is on disk.
pub struct Located {
    pub key: ThumbKey,
    pub render: Box<dyn FnOnce() -> Result<Picture, String>>,
}

/// A job: find the tag (open its map), then [`Located`]. It runs on the
/// worker, which never moves a [`Located`] off its thread.
pub type Job = Box<dyn FnOnce() -> Result<Located, String> + Send>;

enum Slot {
    Pending(u64),
    Ready(ThumbKey, Arc<Picture>),
    Failed(String),
}

struct Task {
    address: String,
    generation: u64,
    dir: Option<PathBuf>,
    job: Job,
}

struct Done {
    address: String,
    generation: u64,
    result: Result<(ThumbKey, Arc<Picture>), String>,
    /// The job was dropped without running (its view had gone).
    skipped: bool,
}

struct Worker {
    /// None once it is told to end.
    tx: Option<mpsc::Sender<Task>>,
    rx: mpsc::Receiver<Done>,
    generation: Arc<AtomicU64>,
    /// None when nothing waits for its end.
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Worker {
    /// What has not started is dropped, and the job in hand is waited for:
    /// what it draws with goes with Studio.
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.tx = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The maps and the devices the jobs keep on their thread go before the
/// thread's own store does: a device that is let go of needs that.
struct Kept;

impl Drop for Kept {
    fn drop(&mut self) {
        super::pose_thumbs::let_go();
        super::thing_pictures::let_go();
        super::store_models::let_go();
    }
}

/// The gallery's thumbnails: by tag address while a view holds them, and by
/// [`ThumbKey`] in memory and in the cache dir. A job runs on one worker
/// thread, in the order asked, and a view change drops the ones not started.
#[derive(Default)]
pub struct ThumbCache {
    /// Where pictures are kept between runs; `None` keeps them in memory only.
    dir: Option<PathBuf>,
    slots: HashMap<String, Slot>,
    /// Every picture read or drawn this run, by identity.
    ready: HashMap<ThumbKey, Arc<Picture>>,
    worker: Option<Worker>,
    generation: Arc<AtomicU64>,
}

/// The longer side a picture on disk is kept at.
pub const THUMB_EDGE: u32 = 336;

impl ThumbCache {
    /// A cache that keeps its pictures in `dir`.
    pub fn at(dir: PathBuf) -> Self {
        Self { dir: Some(dir), ..Self::default() }
    }

    /// Studio's own: `<cache dir>/studio/tag-thumbs`. Tests keep it in memory.
    pub fn studio_dir() -> Option<PathBuf> {
        (!cfg!(test)).then(|| agent_proto::cache_dir().join("studio").join("tag-thumbs"))
    }

    /// Set where pictures are kept, once (the first request's default).
    pub fn use_default_dir(&mut self) {
        if self.dir.is_none() {
            self.dir = Self::studio_dir();
        }
    }

    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// The picture of the tag at `address`.
    pub fn get(&self, address: &str) -> Thumb<'_> {
        match self.slots.get(address) {
            None => Thumb::Unasked,
            Some(Slot::Pending(_)) => Thumb::Pending,
            Some(Slot::Ready(_, pic)) => Thumb::Ready(pic),
            Some(Slot::Failed(why)) => Thumb::Failed(why),
        }
    }

    /// The identity a ready picture was kept under.
    pub fn key_of(&self, address: &str) -> Option<ThumbKey> {
        match self.slots.get(address) {
            Some(Slot::Ready(key, _)) => Some(*key),
            _ => None,
        }
    }

    /// How many are being drawn.
    pub fn pending(&self) -> usize {
        self.slots.values().filter(|s| matches!(s, Slot::Pending(_))).count()
    }

    /// Ask for the picture at `address`, once: nothing happens when it has a
    /// slot (pending, ready or failed). The job runs on the worker.
    pub fn request(&mut self, address: &str, job: Job) {
        if self.slots.contains_key(address) {
            return;
        }
        let generation = self.generation.load(Ordering::SeqCst);
        let worker = self.worker.get_or_insert_with(|| spawn(Arc::clone(&self.generation)));
        let task = Task { address: address.to_owned(), generation, dir: self.dir.clone(), job };
        if worker.tx.as_ref().is_some_and(|tx| tx.send(task).is_ok()) {
            self.slots.insert(address.to_owned(), Slot::Pending(generation));
        }
    }

    /// A picture made here (a sound's waveform), kept like the worker's.
    pub fn put(&mut self, address: &str, key: ThumbKey, pic: Picture) {
        let pic = Arc::new(pic);
        write_disk(self.dir.as_deref(), &key, &pic);
        self.ready.insert(key, Arc::clone(&pic));
        self.slots.insert(address.to_owned(), Slot::Ready(key, pic));
    }

    /// Mark `address` as one with no picture.
    pub fn fail(&mut self, address: &str, why: &str) {
        self.slots.insert(address.to_owned(), Slot::Failed(why.to_owned()));
    }

    /// The picture kept under `key` this run or on disk.
    pub fn find(&mut self, key: &ThumbKey) -> Option<Arc<Picture>> {
        if let Some(p) = self.ready.get(key) {
            return Some(Arc::clone(p));
        }
        let pic = Arc::new(read_disk(self.dir.as_deref(), key)?);
        self.ready.insert(*key, Arc::clone(&pic));
        Some(pic)
    }

    /// Lets go of it without waiting for the job in hand, for another that
    /// takes its place while Studio goes on.
    pub(crate) fn leave(mut self) {
        if let Some(worker) = &mut self.worker {
            worker.thread = None;
        }
    }

    /// A new view (another folder): jobs not yet started are dropped and
    /// their slots freed, so asking again draws them. Ready pictures stay.
    pub fn new_view(&mut self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.slots.retain(|_, s| !matches!(s, Slot::Pending(_)));
    }

    /// Take what the worker has finished. Whether anything came in.
    pub fn poll(&mut self) -> bool {
        let Some(worker) = &self.worker else { return false };
        let mut got = false;
        while let Ok(done) = worker.rx.try_recv() {
            got = true;
            let current = matches!(self.slots.get(&done.address), Some(Slot::Pending(g)) if *g == done.generation);
            if done.skipped || !current {
                if current {
                    self.slots.remove(&done.address);
                }
                continue;
            }
            match done.result {
                Ok((key, pic)) => {
                    self.ready.insert(key, Arc::clone(&pic));
                    self.slots.insert(done.address, Slot::Ready(key, pic));
                }
                Err(why) => {
                    self.slots.insert(done.address, Slot::Failed(why));
                }
            }
        }
        got
    }

    /// Wait for every pending picture, up to `timeout` (tests, the agent API).
    pub fn wait(&mut self, timeout: Duration) -> bool {
        let end = std::time::Instant::now() + timeout;
        loop {
            self.poll();
            if self.pending() == 0 {
                return true;
            }
            if std::time::Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn spawn(generation: Arc<AtomicU64>) -> Worker {
    let (tx, jobs) = mpsc::channel::<Task>();
    let (done, rx) = mpsc::channel::<Done>();
    let asked_for = Arc::clone(&generation);
    let thread = std::thread::Builder::new().name("studio-tag-thumbs".into()).spawn(move || {
        let _kept = Kept;
        while let Ok(task) = jobs.recv() {
            let Task { address, generation: asked, dir, job } = task;
            if generation.load(Ordering::SeqCst) != asked {
                let _ = done.send(Done { address, generation: asked, result: Err(String::new()), skipped: true });
                continue;
            }
            let result = run(job, dir.as_deref());
            if done.send(Done { address, generation: asked, result, skipped: false }).is_err() {
                return;
            }
        }
    });
    Worker { tx: Some(tx), rx, generation: asked_for, thread: thread.ok() }
}

/// Find the tag; use its picture from disk, else draw it and keep it.
fn run(job: Job, dir: Option<&Path>) -> Result<(ThumbKey, Arc<Picture>), String> {
    let Located { key, render } = job()?;
    if let Some(pic) = read_disk(dir, &key) {
        return Ok((key, Arc::new(pic)));
    }
    let pic = render()?;
    let pic = super::assets::shrink(&pic, THUMB_EDGE);
    write_disk(dir, &key, &pic);
    Ok((key, Arc::new(pic)))
}

fn read_disk(dir: Option<&Path>, key: &ThumbKey) -> Option<Picture> {
    let bytes = std::fs::read(dir?.join(key.file_name())).ok()?;
    let png = ::workspace::decode_png(&bytes).ok()?;
    Some(Picture { width: png.width.into(), height: png.height.into(), rgba: png.rgba })
}

fn write_disk(dir: Option<&Path>, key: &ThumbKey, pic: &Picture) {
    let Some(dir) = dir else { return };
    if let Ok(png) = ::workspace::pixels::encode_png(pic.width, pic.height, &pic.rgba) {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(dir.join(key.file_name()), png);
    }
}

/// A waveform as a picture, `width` by `height`: the peaks as bars over the
/// centre line, in the card's well colours. `peaks` are `[low, high]` samples.
pub fn waveform_picture(peaks: &[[i16; 2]], width: u32, height: u32) -> Picture {
    let (w, h) = (width.max(1) as usize, height.max(2) as usize);
    let back = [0x1D, 0x1D, 0x1D, 0xFF];
    let ink = [0xCC, 0x79, 0xA7, 0xFF];
    let mut rgba = Vec::with_capacity(w * h * 4);
    for _ in 0..w * h {
        rgba.extend_from_slice(&back);
    }
    let mid = h as f32 * 0.5;
    for x in 0..w {
        let [lo, hi] = if peaks.is_empty() { [0, 0] } else { peaks[x * peaks.len() / w] };
        let top = (mid - f32::from(hi) / 32768.0 * mid).clamp(0.0, h as f32 - 1.0) as usize;
        let bottom = (mid - f32::from(lo) / 32768.0 * mid).clamp(0.0, h as f32 - 1.0) as usize;
        let centre = mid as usize;
        for y in top.min(centre)..=bottom.max(centre).min(h - 1) {
            let at = (y * w + x) * 4;
            rgba[at..at + 4].copy_from_slice(&ink);
        }
    }
    Picture { width: w as u32, height: h as u32, rgba }
}

// ---- The Tags tab with no tag open (docs/apps/studio/editor-tags.md, "Empty and first-run states") ----

/// The tag library as the Tags tab finds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Library<'a> {
    /// Listed: the tree has the tags.
    Ready,
    /// Not set up: no tags tree to index.
    Missing,
    /// Being built: how far (`3 of 31 maps read`).
    Building(&'a str),
    /// The index failed: why.
    Failed(&'a str),
}

impl<'a> Library<'a> {
    /// The library from the list's read error, if the list has one.
    pub fn of(error: Option<&'a str>) -> Self {
        match error {
            None => Library::Ready,
            Some(e) if e.contains("is building") => Library::Building(building_progress(e)),
            Some(e) if e.starts_with("the Index failed") => Library::Failed(e),
            Some(_) => Library::Missing,
        }
    }
}

/// How far a building index is, from its error: `3 of 31 maps read`, or
/// `Reading the disc…` before anything is counted.
pub fn building_progress(error: &str) -> &str {
    let rest = error.split_once(": ").map_or(error, |(_, rest)| rest.split(" (").next().unwrap_or(rest));
    if rest.starts_with("0 of 0") { "Reading the disc\u{2026}" } else { rest }
}

/// The library's empty states and the actions available in each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TagsEmpty {
    /// No level, no library.
    NoTags,
    /// A level is open, no library: its tags need none.
    LevelReady { level: String, tags: usize },
    /// The library is building; an open level's tags are browsable meanwhile.
    Building { progress: String, level: Option<String> },
    /// The library's index failed.
    Failed { reason: String },
    /// The tags are listed: pick one.
    PickTag,
}

/// What a [`TagsEmpty`] action does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyAction {
    SetUpLibrary,
    BrowseLevel,
}

/// The setup task's one name.
pub const SET_UP_LIBRARY: &str = "Set up tag library";

impl TagsEmpty {
    /// The state for an open level (its name and tag count) and the library.
    pub fn of(level: Option<(&str, usize)>, library: Library) -> Self {
        match (library, level) {
            (Library::Ready, _) => TagsEmpty::PickTag,
            (Library::Building(p), l) => TagsEmpty::Building { progress: p.to_owned(), level: l.map(|(n, _)| n.to_owned()) },
            (Library::Failed(r), _) => TagsEmpty::Failed { reason: r.to_owned() },
            (Library::Missing, Some((level, tags))) => TagsEmpty::LevelReady { level: level.to_owned(), tags },
            (Library::Missing, None) => TagsEmpty::NoTags,
        }
    }

    pub fn title(&self) -> String {
        match self {
            TagsEmpty::NoTags => "No tag library yet".to_owned(),
            TagsEmpty::LevelReady { level, .. } => format!("{level}'s tags are ready"),
            TagsEmpty::Building { .. } => "Building the tag library".to_owned(),
            TagsEmpty::Failed { .. } => "Tags are unavailable".to_owned(),
            TagsEmpty::PickTag => "Pick a tag".to_owned(),
        }
    }

    /// The hint under the title. `recent` is whether recent tags follow.
    pub fn hint(&self, recent: bool) -> String {
        match self {
            TagsEmpty::NoTags => "Set up the library to browse tags across maps.".to_owned(),
            TagsEmpty::LevelReady { tags, .. } => {
                let n = grouped(*tags);
                let what = if *tags == 1 { "tag" } else { "tags" };
                format!("{n} {what} in this level. The library adds every other map.")
            }
            TagsEmpty::Building { progress, level: Some(level) } => {
                format!("{progress}. {level}'s tags are browsable meanwhile.")
            }
            TagsEmpty::Building { progress, level: None } => progress.clone(),
            TagsEmpty::Failed { reason } => reason.clone(),
            TagsEmpty::PickTag if recent => "Pick one in the list, or a recent one:".to_owned(),
            TagsEmpty::PickTag => "Pick a folder or a tag in the list.".to_owned(),
        }
    }

    /// Its actions, the primary first: each a label with a stable id
    /// (`text###id`) and what it does.
    pub fn actions(&self) -> Vec<(String, EmptyAction)> {
        let set_up = (format!("{SET_UP_LIBRARY}###tags-setup"), EmptyAction::SetUpLibrary);
        let browse = |level: &str| (format!("Browse {level}'s tags###tags-browse-level"), EmptyAction::BrowseLevel);
        match self {
            TagsEmpty::LevelReady { level, .. } => vec![browse(level), set_up],
            TagsEmpty::Building { level: Some(level), .. } => vec![browse(level)],
            TagsEmpty::Building { level: None, .. } | TagsEmpty::PickTag => Vec::new(),
            TagsEmpty::NoTags | TagsEmpty::Failed { .. } => vec![set_up],
        }
    }

    /// Whether the list beside stays quiet while the centre draws this
    /// state: always, but for a listed library, whose list is the pick.
    pub fn list_quiet(&self) -> bool {
        !matches!(self, TagsEmpty::PickTag)
    }
}

/// A tab whose tag the open map does not hold: its title and hint
/// (docs/apps/studio/editor-tags.md, "Empty and first-run states").
pub fn lost_tag(map: &str) -> (String, String) {
    (format!("This tag is not in {map}"), "Its map was closed, or it was never in this one.".to_owned())
}

/// The name **Find by name** searches for: the path's last part.
pub fn lost_query(path: &str) -> &str {
    path.rsplit(|c| c == '\\' || c == '/').next().unwrap_or(path)
}

/// `n` with a comma between thousands (`4,505`).
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pic(shade: u8) -> Picture {
        Picture { width: 2, height: 2, rgba: vec![shade; 16] }
    }

    fn job(key: ThumbKey, shade: u8, drawn: Arc<AtomicU64>) -> Job {
        Box::new(move || {
            Ok(Located {
                key,
                render: Box::new(move || {
                    drawn.fetch_add(1, Ordering::SeqCst);
                    Ok(pic(shade))
                }),
            })
        })
    }

    #[test]
    fn the_empty_inspector_gives_way_to_a_folder_or_a_tag() {
        let mut side = TagsSide::default();
        assert_eq!(side.view(None), SideView::Empty);
        assert_eq!(side.view(Some("tag:weap:a")), SideView::Tag("tag:weap:a".into()));
        // A folder picked with nothing in front.
        side.pick_folder("objects\\weapons", None);
        assert_eq!(side.view(None), SideView::Folder("objects\\weapons".into()));
        // A tag opened from the tree or the gallery ends the gallery.
        assert_eq!(side.settle(Some("tag:weap:a")), None);
        assert_eq!(side.view(Some("tag:weap:a")), SideView::Tag("tag:weap:a".into()));
        // A folder picked while a tag is in front wins until another tag is.
        side.pick_folder("scenarios", Some("tag:weap:a"));
        assert_eq!(side.view(Some("tag:weap:a")), SideView::Folder("scenarios".into()));
        assert_eq!(side.settle(Some("tag:weap:a")), Some("scenarios"));
        assert_eq!(side.settle(Some("tag:bitm:b")), None);
        assert_eq!(side.view(Some("tag:bitm:b")), SideView::Tag("tag:bitm:b".into()));
        side.pick_folder("globals", None);
        side.clear_folder();
        assert_eq!(side.view(None), SideView::Empty);
        assert_eq!(side.view(None).word(), "empty");
    }

    #[test]
    fn recent_levels_come_newest_first_once_each_and_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let root = Some(dir.path());
        let mut r = RecentLevels::default();
        let content = |map: &str| Opened::Content { slug: "halo2".into(), path: "/disc".into(), map: map.into() };
        r.record(root, content("lockout"), 100);
        r.record(root, Opened::Select("zanzibar".into()), 200);
        r.record(root, content("Lockout"), 300);
        let names: Vec<_> = r.list(root).iter().map(|x| (x.with.clone(), x.at)).collect();
        assert_eq!(names, [(content("Lockout"), 300), (Opened::Select("zanzibar".into()), 200)]);
        // A new run reads the same order.
        let mut again = RecentLevels::default();
        assert_eq!(again.list(root), r.list(root));
        for i in 0..20 {
            again.record(root, Opened::Select(format!("m{i}")), 1000 + i);
        }
        assert_eq!(again.list(root).len(), RECENT_KEEP);
        assert_eq!(again.list(root)[0].with, Opened::Select("m19".into()));
        // Without a root the list lives only in memory.
        let mut mem = RecentLevels::default();
        mem.record(None, Opened::Halo1("a10".into()), 5);
        assert_eq!(mem.list(None).len(), 1);
    }

    /// A level is off the list however it was opened, and after a restart,
    /// until it is put back in its place.
    #[test]
    fn a_level_taken_off_the_list_stays_off() {
        let dir = tempfile::tempdir().unwrap();
        let root = Some(dir.path());
        let mut r = RecentLevels::default();
        r.record(root, Opened::Select("lockout".into()), 100);
        r.record(root, Opened::Halo1("lockout".into()), 200);
        let whole = r.list(root).to_vec();
        let id = Opened::Content { slug: "halo2".into(), path: "/disc".into(), map: "Lockout".into() }.identity().unwrap();
        let was = r.take(root, &id).unwrap();
        let left = [Recent { with: Opened::Halo1("lockout".into()), at: 200 }];
        assert_eq!(r.list(root), left);
        assert_eq!(RecentLevels::default().list(root), left);
        assert_eq!(r.take(root, &id), None);
        r.put_back(root, was);
        assert_eq!(RecentLevels::default().list(root), whole);
    }

    #[test]
    fn the_start_page_dates_a_level_by_the_calendar() {
        // Sunday 27 December 2026, 12:00 UTC.
        let now = 1_798_372_800;
        let said = |ago: u64| day_words(now, now - ago, 0, 0);
        const HOUR: u64 = 3600;
        assert_eq!(said(20), "Just now");
        assert_eq!(said(60), "1 minute ago");
        assert_eq!(said(20 * 60), "20 minutes ago");
        assert_eq!(said(11 * HOUR), "11 hours ago");
        assert_eq!(said(13 * HOUR), "Yesterday");
        assert_eq!(said(2 * 24 * HOUR), "Friday");
        assert_eq!(said(6 * 24 * HOUR), "Monday");
        assert_eq!(said(15 * 24 * HOUR), "12 December");
        assert_eq!(said(361 * 24 * HOUR), "31 December 2025");
        // Eleven hours ahead, the day has already changed.
        assert_eq!(day_words(now, now - 13 * HOUR, 11 * 3600, 11 * 3600), "13 hours ago");
        // A clock that moved back is not the future.
        assert_eq!(day_words(now, now + 500, 0, 0), "Just now");
    }

    #[test]
    fn a_level_opened_by_name_is_the_card_that_opens_it_by_path() {
        let card = OpenWith::Content { kind: cmd_import::Kind::Halo2Xbox, path: "/disc".into(), map: "lockout".into() };
        assert!(Opened::Select("Lockout".into()).is(&card));
        assert!(!Opened::Halo1("lockout".into()).is(&card));
        assert!(Opened::of(&card).is(&card));
    }

    #[test]
    fn a_card_shows_what_its_group_can_draw() {
        let of = |g: &[u8; 4]| CardKind::of(map::FourCC(*g));
        assert_eq!(of(b"bitm"), CardKind::Bitmap);
        assert_eq!(of(b"mode"), CardKind::Model);
        assert_eq!(of(b"weap"), CardKind::Model);
        assert_eq!(of(b"hlmt"), CardKind::Model);
        assert_eq!(of(b"snd!"), CardKind::Sound);
        assert_eq!(of(b"unic"), CardKind::Glyph);
        assert_eq!(of(b"scnr"), CardKind::Glyph);
    }

    #[test]
    fn opened_ago_reads_in_the_biggest_unit() {
        assert_eq!(opened_ago(1000, 1000), "just now");
        assert_eq!(opened_ago(1000, 1000 - 59), "just now");
        assert_eq!(opened_ago(1000, 1000 - 300), "5 min ago");
        assert_eq!(opened_ago(100_000, 100_000 - 7200), "2 h ago");
        assert_eq!(opened_ago(200_000, 200_000 - 90_000), "yesterday");
        assert_eq!(opened_ago(1_000_000, 1_000_000 - 3 * 86_400), "3 days ago");
        // A clock that moved back is not the future.
        assert_eq!(opened_ago(10, 500), "just now");
    }

    #[test]
    fn a_thumbnail_is_keyed_by_map_checksum_and_tag_id_and_drawn_once() {
        let dir = tempfile::tempdir().unwrap();
        let key = ThumbKey { checksum: 0xdead_beef, tag: 0xe123_0004 };
        assert_eq!(key.file_name(), "deadbeef-e1230004.png");
        let drawn = Arc::new(AtomicU64::new(0));
        let mut cache = ThumbCache::at(dir.path().to_owned());
        assert!(matches!(cache.get("tag:weap:a"), Thumb::Unasked));
        cache.request("tag:weap:a", job(key, 7, drawn.clone()));
        assert!(matches!(cache.get("tag:weap:a"), Thumb::Pending));
        // Asking again while it is pending, or after, does not draw again.
        cache.request("tag:weap:a", job(key, 9, drawn.clone()));
        assert!(cache.wait(Duration::from_secs(10)));
        assert!(matches!(cache.get("tag:weap:a"), Thumb::Ready(p) if p.rgba[0] == 7));
        assert_eq!(cache.key_of("tag:weap:a"), Some(key));
        cache.request("tag:weap:a", job(key, 9, drawn.clone()));
        cache.wait(Duration::from_secs(10));
        assert_eq!(drawn.load(Ordering::SeqCst), 1);
        assert!(dir.path().join("deadbeef-e1230004.png").is_file());
        // Another address for the same map and tag reads the picture on disk.
        let mut later = ThumbCache::at(dir.path().to_owned());
        later.request("tag:weap:b", job(key, 9, drawn.clone()));
        assert!(later.wait(Duration::from_secs(10)));
        assert!(matches!(later.get("tag:weap:b"), Thumb::Ready(p) if p.rgba[0] == 7));
        assert_eq!(drawn.load(Ordering::SeqCst), 1);
        // The same tag id in a map with another checksum is another picture.
        let other = ThumbKey { checksum: 1, ..key };
        later.request("tag:weap:c", job(other, 3, drawn.clone()));
        later.wait(Duration::from_secs(10));
        assert!(matches!(later.get("tag:weap:c"), Thumb::Ready(p) if p.rgba[0] == 3));
        assert_eq!(drawn.load(Ordering::SeqCst), 2);
        assert_ne!(later.key_of("tag:weap:b"), later.key_of("tag:weap:c"));
        assert!(later.find(&key).is_some());
    }

    #[test]
    fn a_failed_thumbnail_keeps_its_reason_and_a_new_view_asks_again() {
        let mut cache = ThumbCache::default();
        cache.request("tag:mode:a", Box::new(|| Err("no render model".into())));
        assert!(cache.wait(Duration::from_secs(10)));
        assert!(matches!(cache.get("tag:mode:a"), Thumb::Failed("no render model")));
        // A put (a sound's waveform) is ready at once, in memory.
        let key = ThumbKey { checksum: 2, tag: 3 };
        cache.put("tag:snd!:s", key, pic(1));
        assert!(matches!(cache.get("tag:snd!:s"), Thumb::Ready(_)));
        // Failed and ready slots stay across views; pending ones go.
        cache.new_view();
        assert!(matches!(cache.get("tag:mode:a"), Thumb::Failed(_)));
        assert!(matches!(cache.get("tag:snd!:s"), Thumb::Ready(_)));
    }

    /// Studio closed while a picture is drawn: it is drawn to its end, and
    /// what was still to come is not begun.
    #[test]
    fn a_cache_that_goes_waits_for_the_picture_in_hand() {
        let drawn = Arc::new(AtomicU64::new(0));
        let mut cache = ThumbCache::default();
        let (begun, begins) = mpsc::channel();
        let (go, gate) = mpsc::channel::<()>();
        let ends = drawn.clone();
        cache.request("tag:weap:a", Box::new(move || {
            begun.send(()).unwrap();
            gate.recv().unwrap();
            ends.fetch_add(1, Ordering::SeqCst);
            Err("closed".into())
        }));
        cache.request("tag:weap:b", job(ThumbKey { checksum: 1, tag: 2 }, 3, drawn.clone()));
        begins.recv().unwrap();
        // The cache goes on a thread of its own: it waits, so the gate is
        // opened from here once the jobs to come are off.
        let generation = Arc::clone(&cache.generation);
        let was = generation.load(Ordering::SeqCst);
        let gone = std::thread::spawn(move || drop(cache));
        while generation.load(Ordering::SeqCst) == was {
            std::thread::yield_now();
        }
        assert_eq!(drawn.load(Ordering::SeqCst), 0);
        go.send(()).unwrap();
        gone.join().unwrap();
        assert_eq!(drawn.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_waveform_is_a_picture_with_a_bar_per_column() {
        let peaks = [[-16384, 16384], [0, 0]];
        let p = waveform_picture(&peaks, 2, 8);
        assert_eq!((p.width, p.height, p.rgba.len()), (2, 8, 2 * 8 * 4));
        let at = |x: usize, y: usize| p.rgba[(y * 2 + x) * 4..(y * 2 + x) * 4 + 3].to_vec();
        // The loud column is inked above and below the centre; the quiet one only on it.
        assert_eq!(at(0, 2), [0xCC, 0x79, 0xA7]);
        assert_eq!(at(0, 6), [0xCC, 0x79, 0xA7]);
        assert_eq!(at(0, 1), [0x1D, 0x1D, 0x1D]);
        assert_eq!(at(1, 3), [0x1D, 0x1D, 0x1D]);
        assert_eq!(at(1, 4), [0xCC, 0x79, 0xA7]);
        assert_eq!(waveform_picture(&[], 4, 4).rgba.len(), 64);
    }

    /// Every state of the Tags tab with no tag open: one title, one hint,
    /// the primary action first, and the setup task named one way.
    #[test]
    fn the_tags_tab_says_one_state_with_one_primary_action() {
        let building = "the Index is building: 3 of 31 maps read (workspace.status has it under `index`)";
        assert_eq!(Library::of(Some(building)), Library::Building("3 of 31 maps read"));
        assert_eq!(building_progress("the Index is building: 0 of 0 maps read (x)"), "Reading the disc\u{2026}");
        assert_eq!(Library::of(Some("the Index failed: disc gone")), Library::Failed("the Index failed: disc gone"));
        assert_eq!(Library::of(Some("no tags tree")), Library::Missing);
        assert_eq!(Library::of(None), Library::Ready);

        let none = TagsEmpty::of(None, Library::Missing);
        assert_eq!(none.title(), "No tag library yet");
        let acts = none.actions();
        assert_eq!(acts.iter().map(|a| a.1).collect::<Vec<_>>(), [EmptyAction::SetUpLibrary]);
        assert!(acts[0].0.starts_with("Set up tag library###"));

        let level = TagsEmpty::of(Some(("ascension", 4505)), Library::Missing);
        assert_eq!(level.title(), "ascension's tags are ready");
        assert_eq!(level.hint(false), "4,505 tags in this level. The library adds every other map.");
        assert_eq!(level.actions()[0].1, EmptyAction::BrowseLevel);
        assert!(level.list_quiet(), "the list and the centre are one state");

        let b = TagsEmpty::of(Some(("ascension", 4505)), Library::Building("3 of 31 maps read"));
        assert_eq!(b.title(), "Building the tag library");
        assert!(b.hint(false).starts_with("3 of 31 maps read."));
        assert_eq!(b.actions().len(), 1);

        let pick = TagsEmpty::of(Some(("ascension", 4505)), Library::Ready);
        assert_eq!(pick.title(), "Pick a tag");
        assert!(pick.actions().is_empty() && !pick.list_quiet());
        assert_ne!(pick.hint(true), pick.hint(false));

        // No state names the setup any other way.
        for s in [none, level, b, pick, TagsEmpty::Failed { reason: "x".into() }] {
            let words = format!("{} {} {:?}", s.title(), s.hint(true), s.actions());
            assert!(!words.contains("Set up Tags") && !words.contains("repository"), "{words}");
        }
    }

    /// A lost tab names the map, offers Close tab first and finds the tag
    /// by its last name.
    #[test]
    fn a_lost_tab_names_the_map_and_finds_by_name() {
        let (title, hint) = lost_tag("ascension");
        assert_eq!(title, "This tag is not in ascension");
        assert!(!hint.is_empty());
        assert_eq!(lost_query(r"objects\weapons\rifle\battle_rifle"), "battle_rifle");
        assert_eq!(lost_query("rifle"), "rifle");
    }
}
