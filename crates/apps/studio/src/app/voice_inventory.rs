//! `voice.inventory` and the voice document's Inventory: what the sources
//! hold for voice datasets, read only, off the UI thread
//! ([`crate::voice::inventory`]). docs/apps/studio/voice-cloning.md,
//! "Inventory".
//!
//! The maps read are the open disc's (Halo 2, and any map named as a
//! store game's, `halo1_<stem>`) and the level store's Halo 1 and Halo 3
//! levels (`<tags root>/<game>/`: its index's `snd!` rows, each stored
//! sound's payload decoded here). The datasets' manifests are read for
//! the clips already transcribed. Nothing is written: no dataset, manifest
//! or transcript, no cache file, no sidecar. The report is kept in memory
//! until it is asked to read again.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use h1_store::key::{Game as StoreGame, split_map_name};
use serde_json::{Value, json};
use tags::repo::{TagKey, TagRepo, TagSource};
use tags::sound::{Compression, Encoding, SoundHeader};
use tag_writers::sounds::ConvertedSound;

use super::App;
use super::voices::MapLines;
use crate::voice::VoiceError;
use crate::voice::dataset::{self, Decoded, DialogueSound, Filter, LineSource};
use crate::voice::inventory::{self, GameOf, Inventory, Known, Query};

/// The longest a `wait` blocks the call.
pub const WAIT: Duration = Duration::from_secs(600);

/// The inventory's read and its last report (`Voices::inventory`).
#[derive(Default)]
pub struct Inventories {
    run: Option<Run>,
    last: Option<Arc<Done>>,
    failed: Option<String>,
}

/// A finished read.
pub struct Done {
    pub inventory: Inventory,
    /// When it ended (ms since the epoch) and how long it took.
    pub at_ms: u64,
    pub took_ms: u64,
}

struct Run {
    shared: Arc<Mutex<Shared>>,
    cancel: Arc<AtomicBool>,
    started: Instant,
}

#[derive(Default)]
struct Shared {
    done: usize,
    total: usize,
    map: String,
    result: Option<Result<Inventory, String>>,
}

/// Where the inventory is.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Never read.
    None,
    /// Reading: maps read of all, the one read now, ms since it started.
    Reading { done: usize, total: usize, map: String, ms: u64 },
    Ready,
    Failed(String),
}

impl State {
    pub fn json(&self) -> Value {
        match self {
            State::None => json!({"state": "none"}),
            State::Reading { done, total, map, ms } => {
                json!({"state": "reading", "progress": {"done": done, "total": total, "map": map, "elapsed_ms": ms}})
            }
            State::Ready => json!({"state": "ready"}),
            State::Failed(why) => json!({"state": "failed", "why": why}),
        }
    }
}

/// The games the inventory splits by: the host (its maps' tags carry no
/// prefix) first, then each game of the level store, named by the game
/// registry where it is registered.
pub fn games() -> Vec<GameOf> {
    let host = game_registry::host();
    let mut out = vec![GameOf {
        key: host.map_or("halo2", |g| g.key()).to_owned(),
        name: host.map_or("Halo 2", |g| g.name()).to_owned(),
        prefix: String::new(),
    }];
    for g in StoreGame::all() {
        let reg = game_registry::of_store_dir(g.dir());
        out.push(GameOf {
            key: reg.map_or(g.dir(), |r| r.key()).to_owned(),
            name: reg.map_or(g.label(), |r| r.name()).to_owned(),
            prefix: g.prefix().to_owned(),
        });
    }
    out
}

/// A map's game, an index of [`games`]: a store game's by its map name's
/// prefix (`halo3_zanzibar`), else the host's.
pub fn game_of(map: &str) -> usize {
    split_map_name(map)
        .and_then(|(g, _)| StoreGame::all().iter().position(|x| *x == g))
        .map_or(0, |i| i + 1)
}

/// Every dataset's manifest under `voices`, by clip id: the text's source
/// and its transcript. Read only; a manifest that does not read is passed.
pub fn known(voices: &Path) -> Known {
    let mut out = Known::new();
    let Ok(rd) = std::fs::read_dir(voices) else {
        return out;
    };
    let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for d in dirs {
        let Ok(lines) = dataset::read_manifest(&d.join(dataset::MANIFEST)) else {
            continue;
        };
        for l in lines {
            out.entry(l.id).or_insert((l.text_from, l.text));
        }
    }
    out
}

/// The level store's levels as a line source: its index's dialogue
/// `snd!` rows by the level that first gave them, each decoded from its
/// stored payload. The store keeps no subtitles for these games.
pub struct StoreLines {
    repo: Option<TagRepo>,
    /// Each level's map name (`halo1_a30`) and its dialogue keys.
    levels: Vec<(String, Vec<String>)>,
    /// The sound read last.
    open: Option<(String, ConvertedSound)>,
}

impl StoreLines {
    /// The store under the tags root `root`. Reads the index files only.
    pub fn read(root: &Path) -> StoreLines {
        let mut levels: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for g in StoreGame::all() {
            for e in h1_store::LevelEntry::list_in(g, root) {
                levels.entry(g.map_name(&e.stem)).or_default();
            }
            let Ok(text) = std::fs::read_to_string(root.join(g.dir()).join("index")) else {
                continue;
            };
            for line in text.lines() {
                let f: Vec<&str> = line.split('\t').collect();
                let [group, path, _, _, level, _, variant] = f[..] else {
                    continue;
                };
                let rel = path.get(g.prefix().len()..).unwrap_or_default();
                if group != "snd!" || variant != "-" || !path.starts_with(g.prefix()) || !dataset::is_dialogue(rel) {
                    continue;
                }
                levels.entry(g.map_name(level)).or_default().push(path.to_owned());
            }
        }
        StoreLines {
            repo: if levels.is_empty() { None } else { TagRepo::open(root).ok() },
            levels: levels.into_iter().collect(),
            open: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.levels.is_empty()
    }

    fn sound(&mut self, path: &str) -> Result<&ConvertedSound, String> {
        if self.open.as_ref().is_none_or(|(p, _)| p != path) {
            let repo = self.repo.as_mut().ok_or("the tags root is not a tag repository")?;
            let key = TagKey::new(map::FourCC(*b"snd!"), path);
            let tag = repo
                .read(&key)
                .map_err(|e| format!("{path}: {e}"))?
                .ok_or_else(|| format!("{path} is not in the store"))?;
            let raw = h1_store::payload_of(&tag).ok_or_else(|| format!("{path} has no stored payload"))?.clone();
            let bytes = repo.raw(&raw).map_err(|e| format!("{path}: {e}"))?;
            let s = ConvertedSound::from_payload(&bytes).map_err(|e| format!("{path}: {e}"))?;
            self.open = Some((path.to_owned(), s));
        }
        Ok(&self.open.as_ref().expect("read").1)
    }

    fn keys(&self, map: &str) -> Result<&[String], String> {
        self.levels
            .iter()
            .find(|(m, _)| m.eq_ignore_ascii_case(map))
            .map(|(_, k)| k.as_slice())
            .ok_or_else(|| format!("{map} is not a level of the store"))
    }
}

impl LineSource for StoreLines {
    fn maps(&mut self) -> Vec<String> {
        self.levels.iter().map(|(m, _)| m.clone()).collect()
    }

    fn dialogue(&mut self, map: &str) -> Result<Vec<DialogueSound>, String> {
        Ok(self
            .keys(map)?
            .iter()
            .enumerate()
            .map(|(i, path)| DialogueSound { id: i as u32, name: path.clone(), class: 0 })
            .collect())
    }

    fn subtitles(&mut self, _: &str) -> Result<Vec<(String, String)>, String> {
        Ok(Vec::new())
    }

    fn permutations(&mut self, _: &str, s: &DialogueSound) -> Result<usize, String> {
        Ok(self.sound(&s.name)?.ranges.first().map_or(0, |r| r.permutations.len()))
    }

    fn decode(&mut self, _: &str, s: &DialogueSound, p: usize) -> Result<Decoded, String> {
        let sound = self.sound(&s.name)?;
        let h = SoundHeader::decode(&sound.header).map_err(|e| e.to_string())?;
        let rate = h.sample_rate.hz().ok_or("an unknown sample rate")?;
        let channels: u16 = match h.encoding {
            Encoding::Mono => 1,
            Encoding::Stereo => 2,
            _ => return Err("only mono and stereo sounds are read here".to_owned()),
        };
        let perm = sound
            .ranges
            .first()
            .and_then(|r| r.permutations.get(p))
            .ok_or_else(|| format!("no permutation {p}"))?;
        let data: Vec<u8> = perm.chunks.concat();
        let pcm = match h.compression {
            Compression::XboxAdpcm => ::audio::adpcm::decode(&data, usize::from(channels)).map_err(|e| e.to_string())?,
            Compression::NoneLittleEndian => data.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect(),
            Compression::NoneBigEndian => data.chunks_exact(2).map(|b| i16::from_be_bytes([b[0], b[1]])).collect(),
            _ => return Err("a sound compressed this way is not decoded here".to_owned()),
        };
        Ok(Decoded { rate, channels, pcm })
    }
}

/// Where the disc's maps are read from: the tests' invented maps, or the
/// open source's, opened in the worker (a map reader stays on its thread).
enum Disc {
    Fake(Arc<Mutex<dyn LineSource + Send>>),
    Maps(super::tag_browse::Locator, PathBuf),
}

impl Disc {
    fn open(self) -> Box<dyn LineSource> {
        match self {
            Disc::Fake(l) => Box::new(Shared2(l)),
            Disc::Maps(locator, path) => Box::new(MapLines::new(locator, Some(path))),
        }
    }
}

/// The disc's maps and the store's levels as one source: a map name the
/// disc has is the disc's.
struct Both {
    disc: Option<Box<dyn LineSource>>,
    store: StoreLines,
    disc_maps: Vec<String>,
    cancel: Arc<AtomicBool>,
}

impl Both {
    fn of(&mut self, map: &str) -> &mut dyn LineSource {
        match &mut self.disc {
            Some(d) if self.disc_maps.iter().any(|m| m.eq_ignore_ascii_case(map)) => d.as_mut(),
            _ => &mut self.store,
        }
    }
}

impl LineSource for Both {
    fn maps(&mut self) -> Vec<String> {
        self.disc_maps = self.disc.as_mut().map(|d| d.maps()).unwrap_or_default();
        let mut all = self.disc_maps.clone();
        for m in self.store.maps() {
            if !all.iter().any(|d| d.eq_ignore_ascii_case(&m)) {
                all.push(m);
            }
        }
        all
    }
    fn dialogue(&mut self, map: &str) -> Result<Vec<DialogueSound>, String> {
        self.of(map).dialogue(map)
    }
    fn subtitles(&mut self, map: &str) -> Result<Vec<(String, String)>, String> {
        self.of(map).subtitles(map)
    }
    fn permutations(&mut self, map: &str, s: &DialogueSound) -> Result<usize, String> {
        self.of(map).permutations(map, s)
    }
    fn decode(&mut self, map: &str, s: &DialogueSound, p: usize) -> Result<Decoded, String> {
        self.of(map).decode(map, s, p)
    }
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// The tests' invented maps, behind the lock they share with the builder.
struct Shared2(Arc<Mutex<dyn LineSource + Send>>);

impl Shared2 {
    fn with<T>(&self, f: impl FnOnce(&mut dyn LineSource) -> T) -> Result<T, String> {
        let mut l = self.0.lock().map_err(|_| "the line source".to_owned())?;
        Ok(f(&mut *l))
    }
}

impl LineSource for Shared2 {
    fn maps(&mut self) -> Vec<String> {
        self.with(|l| l.maps()).unwrap_or_default()
    }
    fn dialogue(&mut self, map: &str) -> Result<Vec<DialogueSound>, String> {
        self.with(|l| l.dialogue(map))?
    }
    fn subtitles(&mut self, map: &str) -> Result<Vec<(String, String)>, String> {
        self.with(|l| l.subtitles(map))?
    }
    fn permutations(&mut self, map: &str, s: &DialogueSound) -> Result<usize, String> {
        self.with(|l| l.permutations(map, s))?
    }
    fn decode(&mut self, map: &str, s: &DialogueSound, p: usize) -> Result<Decoded, String> {
        self.with(|l| l.decode(map, s, p))?
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl Inventories {
    /// Moves a finished read into the report.
    fn poll(&mut self) {
        let Some(run) = &self.run else { return };
        let result = run.shared.lock().ok().and_then(|mut s| s.result.take());
        if let Some(r) = result {
            let took = run.started.elapsed().as_millis() as u64;
            self.run = None;
            match r {
                Ok(inventory) => {
                    self.last = Some(Arc::new(Done { inventory, at_ms: now_ms(), took_ms: took }));
                    self.failed = None;
                }
                Err(why) => self.failed = Some(why),
            }
        }
    }

    pub fn state(&mut self) -> State {
        self.poll();
        if let Some(run) = &self.run {
            let s = run.shared.lock();
            let (done, total, map) = s.map(|s| (s.done, s.total, s.map.clone())).unwrap_or_default();
            return State::Reading { done, total, map, ms: run.started.elapsed().as_millis() as u64 };
        }
        match (&self.failed, &self.last) {
            (Some(why), _) => State::Failed(why.clone()),
            (None, Some(_)) => State::Ready,
            (None, None) => State::None,
        }
    }

    pub fn last(&mut self) -> Option<Arc<Done>> {
        self.poll();
        self.last.clone()
    }

    pub fn reading(&self) -> bool {
        self.run.is_some()
    }

    /// Stops a read before its next map. True when one was reading.
    pub fn cancel(&mut self) -> bool {
        match &self.run {
            Some(r) => {
                r.cancel.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Starts reading the inventory, unless a read is running. Refused
    /// when there is nothing to read: no disc open and no Halo 1 or Halo 3
    /// level in the store.
    pub fn voice_inventory_start(&mut self) -> Result<(), VoiceError> {
        if self.voices.inventory.reading() {
            return Ok(());
        }
        let store = StoreLines::read(&self.tags_root());
        let disc: Option<Disc> = match (&self.voices.lines, self.source.as_ref()) {
            (Some(l), _) => Some(Disc::Fake(l.clone())),
            (None, Some(source)) => {
                let names = self.maps().to_vec();
                let locator = super::tag_browse::Locator::new(source, &names);
                Some(Disc::Maps(locator, source.path().to_path_buf()))
            }
            (None, None) => None,
        };
        if disc.is_none() && store.is_empty() {
            return Err(VoiceError::Setup(
                "nothing to read: open a disc (source.open) or import a Halo 1 or Halo 3 level".into(),
            ));
        }
        let known = known(&self.voices_dir());
        let shared = Arc::new(Mutex::new(Shared::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let (s, c) = (shared.clone(), cancel.clone());
        std::thread::Builder::new()
            .name("voice-inventory".into())
            .spawn(move || {
                let disc = disc.map(Disc::open);
                let mut src = Both { disc, store, disc_maps: Vec::new(), cancel: c };
                let r = inventory::survey(&mut src, &games(), &game_of, &known, &Filter::default(), &mut |done, total, map| {
                    if let Ok(mut st) = s.lock() {
                        st.done = done;
                        st.total = total;
                        st.map = map.to_owned();
                    }
                });
                if let Ok(mut st) = s.lock() {
                    st.result = Some(r.map_err(|e| e.readable()));
                }
            })
            .map_err(|e| VoiceError::Io(format!("the inventory's thread: {e}")))?;
        self.voices.inventory.run = Some(Run { shared, cancel, started: Instant::now() });
        Ok(())
    }

    /// Blocks until the read in flight ends, at most `limit`.
    pub fn voice_inventory_wait(&mut self, limit: Duration) {
        let until = Instant::now() + limit;
        while matches!(self.voices.inventory.state(), State::Reading { .. }) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The inventory as `voice.inventory` answers: its state, and the
    /// report `q` asks for once one is read. Starts a read when there is
    /// none (or `refresh`); with `wait`, returns when it ends.
    pub fn voice_inventory(&mut self, q: &Query, refresh: bool, wait: bool) -> Result<Value, VoiceError> {
        let state = self.voices.inventory.state();
        if refresh || state == State::None || (matches!(state, State::Failed(_)) && wait) {
            self.voice_inventory_start()?;
        }
        if wait {
            self.voice_inventory_wait(WAIT);
        }
        let mut v = self.voices.inventory.state().json();
        if let Some(done) = self.voices.inventory.last() {
            v["read_at_ms"] = json!(done.at_ms);
            v["took_ms"] = json!(done.took_ms);
            if let Value::Object(report) = done.inventory.json(q) {
                for (k, x) in report {
                    v[k] = x;
                }
            }
        }
        Ok(v)
    }

    /// One clip of the last report, with its own text.
    pub fn voice_inventory_detail(&mut self, tag: &str, perm: usize) -> Result<Value, VoiceError> {
        let done = self
            .voices
            .inventory
            .last()
            .ok_or_else(|| VoiceError::Setup("no inventory yet: voice.inventory reads one".into()))?;
        done.inventory
            .detail(tag, perm)
            .ok_or_else(|| VoiceError::Invalid(format!("detail: no clip {tag}#{perm} in the inventory")))
    }
}

