//! A sound's read off the UI thread (docs/apps/studio/rich-editors.md,
//! "Sounds and facial animation"). The sound document and the tag page's
//! player ask [`App::sound_read`]: the first ask starts a worker that
//! opens the map, reads the header and the map's `ugh!` gestalt, decodes
//! every permutation (Xbox ADPCM, or WMA with the executable's codec
//! tables), measures each one's levels and reads its mouth curve, and the
//! answer is [`SoundRead::Reading`] until it is done. Its result is the
//! audition's loaded sound, so Play, the waveform, the rows and the mouth
//! curves that follow read the cache, not the map. A sound no shown map
//! holds (no map is open) is read the same way from the source map that
//! holds it ([`App::sound_held`]), read only.
//!
//! The synchronous calls (`sound.read`, `sound.play` and the rest of the
//! agent API) wait for a read of the same sound in flight rather than
//! read it twice.
use std::collections::HashMap;
use std::io::{Read, Seek};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, TryRecvError};
use std::time::Instant;

use map::{Map, TagId};
use tags::repo::TagKey;
use tags::sound::Gestalt;

use super::super::App;
use ::assets::ResourceFiles;
use super::{
    HeldSound, HeldTake, Loaded, NEEDS_EXECUTABLE, Raw, SoundError, SoundRow, decode_permutation, info_of,
    load_tables, needs_executable,
};

/// A map reader a worker can own.
pub(crate) trait SendReader: Read + Seek + Send {}
impl<T: Read + Seek + Send> SendReader for T {}

/// Where a read finds its map: the reader, its region, a name for its
/// errors, and the files its raw pointers select.
pub(crate) struct MapAt {
    pub reader: Box<dyn SendReader>,
    pub region: Option<(u64, u64)>,
    pub name: String,
    pub files: ResourceFiles,
}

/// Where a read of the shown map's sound is, for the window that draws it.
#[derive(Clone, Debug, PartialEq)]
pub enum SoundRead {
    /// The worker is reading `map`; started `ms` ago.
    Reading { map: String, ms: u64 },
    /// Read: the sync calls answer from the cache. `ms` is how long the
    /// read took.
    Ready { ms: u64 },
    Failed(SoundError),
}

/// Where a read of a sound no shown map holds is ([`App::sound_held`]).
#[derive(Clone)]
pub enum HeldRead {
    /// Looking for the map that holds it, then reading it; `ms` so far.
    Reading { ms: u64 },
    /// Read in `ms`.
    Ready { sound: HeldSound, ms: u64 },
    Failed(SoundError),
}

/// What a worker hands back.
pub(super) struct Done {
    loaded: Loaded,
    rows: Vec<SoundRow>,
    map: String,
    tables: Option<Arc<wma::Tables>>,
    ms: u64,
}

/// A worker's answer, and whether it has sent it (so the window stops
/// redrawing for it even when no one asks).
pub(super) struct Answer {
    rx: mpsc::Receiver<Result<Done, SoundError>>,
    sent: Arc<AtomicBool>,
}

/// Run `work` on a worker named `name`.
fn spawn(name: &str, work: impl FnOnce() -> Result<Done, SoundError> + Send + 'static) -> Result<Answer, SoundError> {
    let (tx, rx) = mpsc::channel();
    let sent = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&sent);
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _ = tx.send(work());
            flag.store(true, Ordering::Release);
        })
        .map_err(|e| SoundError::Failed(format!("could not start the read: {e}")))?;
    Ok(Answer { rx, sent })
}

/// A read in flight.
pub(super) struct Pending {
    key: (String, TagId),
    map: String,
    started: Instant,
    rx: Answer,
}

/// The reads: the one in flight for the shown map, the last result's
/// rows and time, the last failure, and the held (no shown map) sound.
#[derive(Default)]
pub struct Reads {
    pending: Option<Pending>,
    rows: Option<((String, TagId), Vec<SoundRow>)>,
    took: Option<((String, TagId), u64)>,
    failed: Option<((String, TagId), SoundError)>,
    held_pending: Option<(String, Instant, Answer)>,
    held: Option<(String, Result<(HeldSound, u64), SoundError>)>,
}

impl Reads {
    /// Whether a worker is reading.
    pub fn busy(&self) -> bool {
        let running = |a: &Answer| !a.sent.load(Ordering::Acquire);
        self.pending.as_ref().is_some_and(|p| running(&p.rx)) || self.held_pending.as_ref().is_some_and(|(_, _, a)| running(a))
    }
}

/// Read sound `key.1` of the map at `at`: header, gestalt, every
/// permutation decoded and measured, every mouth curve. `tables` are the
/// codec tables when the App has them; else they are read from the
/// executable of the source at `source` when the sound needs them.
fn read(
    at: MapAt,
    key: (String, TagId),
    tables: Option<Arc<wma::Tables>>,
    source: Option<PathBuf>,
) -> Result<Done, SoundError> {
    let started = Instant::now();
    let MapAt { reader, region, name, files } = at;
    let mut map = match region {
        None => Map::from_reader(reader),
        Some((base, len)) => Map::from_region(reader, base, len),
    }
    .map_err(|e| SoundError::Failed(format!("{name}: {e}")))?;
    read_map(&mut map, name, files, key, tables, source, started)
}

/// [`read`] over a map already open.
fn read_map<R: Read + Seek>(
    map: &mut Map<R>,
    name: String,
    mut files: ResourceFiles,
    key: (String, TagId),
    tables: Option<Arc<wma::Tables>>,
    source: Option<PathBuf>,
    started: Instant,
) -> Result<Done, SoundError> {
    let failed = |e: tags::Error| SoundError::Failed(format!("{name}: {e}"));
    let id = key.1;
    let header = tags::sound::read_header(map, id).map_err(failed)?;
    let gestalt = Gestalt::read(map).map_err(failed)?;
    let sound = gestalt.resolve(&header).map_err(failed)?;
    let tables = match tables {
        Some(t) => Some(t),
        None if needs_executable(&header) => source.and_then(|path| {
            let source = editor_core::MapSource::open(&path).ok()?;
            let (_, xbe) = source.executable().ok()?;
            load_tables(&xbe).ok().map(Arc::new)
        }),
        None => None,
    };
    let mut clips = HashMap::new();
    let mut mouths = HashMap::new();
    let mut rows = Vec::new();
    for (range, r) in sound.ranges.iter().enumerate() {
        for (permutation, p) in r.permutations.iter().enumerate() {
            let clip = decode_permutation(&header, &gestalt, p, &mut Raw(&mut files), tables.as_deref());
            let levels = match &clip {
                Ok(c) => Ok(audio::meter::measure(&c.pcm, c.channels, c.rate)),
                Err(_) if needs_executable(&header) && tables.is_none() => Err(NEEDS_EXECUTABLE.to_owned()),
                Err(e) => Err(e.to_string()),
            };
            if let Ok(c) = clip {
                clips.insert((range, permutation), Arc::new(c));
            }
            let mut mouth_ticks = None;
            if let Ok(m) = gestalt.mouth_curve(&header, p, &mut Raw(&mut files)) {
                let m: Option<Arc<[u8]>> = m.map(Into::into);
                mouth_ticks = m.as_ref().map(|m| m.len());
                mouths.insert((range, permutation), m);
            }
            rows.push(SoundRow { range, permutation, encoded_bytes: p.encoded_size, levels, mouth_ticks });
        }
    }
    Ok(Done {
        loaded: Loaded { key, header, gestalt: Arc::new(gestalt), sound, clips, mouths },
        rows,
        map: name,
        tables,
        ms: started.elapsed().as_millis() as u64,
    })
}

/// A held sound's takes from what a read decoded.
fn held_of(done: &Done) -> HeldSound {
    let l = &done.loaded;
    let takes = done
        .rows
        .iter()
        .map(|row| HeldTake {
            range: row.range,
            permutation: row.permutation,
            clip: match (l.clips.get(&(row.range, row.permutation)), &row.levels) {
                (Some(c), _) => Ok(Arc::clone(c)),
                (None, Err(why)) => Err(why.clone()),
                (None, Ok(_)) => Err("did not decode".to_owned()),
            },
        })
        .collect();
    HeldSound { map: done.map.clone(), info: info_of(&l.header, &l.gestalt, &l.sound, |_| None), takes }
}

fn ms_since(t: Instant) -> u64 {
    t.elapsed().as_millis() as u64
}

/// The answer on `rx`: `None` while the worker runs.
fn answer(a: &Answer, wait: bool) -> Option<Result<Done, SoundError>> {
    let rx = &a.rx;
    let got = if wait { rx.recv().map_err(|_| TryRecvError::Disconnected) } else { rx.try_recv() };
    match got {
        Ok(r) => Some(r),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err(SoundError::Failed("the sound's read stopped".into()))),
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The shown map as a worker can own it (the open scenario's reader,
    /// or the browsed map's file), with the files its raw pointers select.
    fn shown_map_at(&self) -> Result<MapAt, String> {
        let files = self.shown_raw_files()?;
        if let Some(b) = &self.tag_browse {
            let src = self.source.as_ref().ok_or("open a disc, map or folder first")?;
            let (path, region) = src.location(&b.map).map_err(|e| format!("{e:#}"))?;
            let f = std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            return Ok(MapAt { reader: Box::new(std::io::BufReader::new(f)), region, name: b.map.clone(), files });
        }
        let s = self.session.source().ok_or("no scenario is open")?;
        let (reader, base, len) = s.reader_region().map_err(|e| e.to_string())?;
        let name = self.shown_map_name().unwrap_or("the open scenario").to_owned();
        Ok(MapAt { reader: Box::new(reader), region: Some((base, len)), name, files })
    }

    fn cached_tables(&self) -> Option<Arc<wma::Tables>> {
        let source = self.source.as_ref()?.path().display().to_string();
        self.audition.tables.as_ref().filter(|(k, _)| *k == source).map(|(_, t)| Arc::clone(t))
    }

    fn keep_tables(&mut self, tables: Option<&Arc<wma::Tables>>) {
        if let Some(t) = tables
            && let Some(source) = self.source.as_ref()
        {
            self.audition.tables = Some((source.path().display().to_string(), Arc::clone(t)));
        }
    }

    /// Collect the shown map's read when it has ended; `wait` blocks for it.
    fn poll_read(&mut self, wait: bool) {
        let Some(p) = self.audition.reads.pending.as_ref() else { return };
        let Some(result) = answer(&p.rx, wait) else { return };
        let p = self.audition.reads.pending.take().expect("pending");
        match result {
            Ok(done) => {
                self.keep_tables(done.tables.as_ref());
                let key = done.loaded.key.clone();
                self.info(format!("sound: read {:#x} from {} in {} ms", key.1.0, done.map, done.ms));
                self.audition.reads.rows = Some((key.clone(), done.rows));
                self.audition.reads.took = Some((key, done.ms));
                self.audition.loaded = Some(done.loaded);
            }
            Err(e) => self.audition.reads.failed = Some((p.key, e)),
        }
    }

    /// Sound `id` with every take of it and its mouths, which is what a
    /// worker reads.
    pub fn sound_read_all(&mut self, id: TagId) -> SoundRead {
        self.sound_read(id)
    }

    /// Sound `id` of the shown map: ready when it is in the cache, else
    /// reading (a worker is started on the first ask), or why it failed.
    /// The sound document and the tag page's player draw by this, so the
    /// window never waits on a decode.
    pub fn sound_read(&mut self, id: TagId) -> SoundRead {
        self.poll_read(false);
        let key = self.sound_key(id);
        if self.audition.loaded.as_ref().is_some_and(|l| l.key == key) {
            let ms = self.audition.reads.took.as_ref().filter(|(k, _)| *k == key).map_or(0, |(_, ms)| *ms);
            return SoundRead::Ready { ms };
        }
        if let Some(p) = &self.audition.reads.pending
            && p.key == key
        {
            return SoundRead::Reading { map: p.map.clone(), ms: ms_since(p.started) };
        }
        if let Some((k, e)) = &self.audition.reads.failed
            && *k == key
        {
            return SoundRead::Failed(e.clone());
        }
        match self.shown_tags().tag(id) {
            None => return SoundRead::Failed(SoundError::Failed("no such tag in the shown map".into())),
            Some(t) if t.group.0 != *b"snd!" => {
                return SoundRead::Failed(SoundError::Refused(format!(
                    "{} is not a sound (snd!)",
                    tags::defs::fourcc_text(t.group)
                )));
            }
            Some(_) => {}
        }
        let at = match self.shown_map_at() {
            Ok(at) => at,
            Err(e) => return SoundRead::Failed(SoundError::Failed(e)),
        };
        let map = at.name.clone();
        let (tables, source) = (self.cached_tables(), self.source.as_ref().map(|s| s.path().to_path_buf()));
        let k = key.clone();
        let rx = match spawn("studio-sound-read", move || read(at, k, tables, source)) {
            Ok(rx) => rx,
            Err(e) => return SoundRead::Failed(e),
        };
        // A new read drops an older one's answer (another sound).
        self.audition.reads.pending = Some(Pending { key, map: map.clone(), started: Instant::now(), rx });
        self.audition.reads.failed = None;
        SoundRead::Reading { map, ms: 0 }
    }

    /// Forget sound `id`'s read, failed or done, so the next ask reads it
    /// again (**Try again**).
    pub fn sound_read_again(&mut self, id: TagId) {
        let key = self.sound_key(id);
        if self.audition.reads.failed.as_ref().is_some_and(|(k, _)| *k == key) {
            self.audition.reads.failed = None;
        }
        if self.audition.loaded.as_ref().is_some_and(|l| l.key == key) {
            self.audition.loaded = None;
        }
    }

    /// The rows the last read measured for `id`, while it is the sound
    /// loaded.
    pub(super) fn read_rows(&self, id: TagId) -> Option<Vec<SoundRow>> {
        let key = self.sound_key(id);
        let (k, rows) = self.audition.reads.rows.as_ref()?;
        (*k == key && self.audition.loaded.as_ref().is_some_and(|l| l.key == key)).then(|| rows.clone())
    }

    /// For the sync calls: a read of `key` in flight is waited for and
    /// taken, so it is not read twice.
    pub(super) fn wait_for_read(&mut self, key: &(String, TagId)) {
        if self.audition.reads.pending.as_ref().is_some_and(|p| p.key == *key) {
            self.poll_read(true);
        }
    }

    /// Sound `key` read from the source map that holds it, for a sound no
    /// shown map has (no map is open, or the open one does not use it):
    /// through the Index's reach or, before it is built, every map of the
    /// source ([`App::tag_locator_anywhere`]), on a worker. Read only.
    pub fn sound_held(&mut self, key: &TagKey) -> HeldRead {
        let text = ::workspace::edits::key_text(key);
        if let Some((k, started, rx)) = &self.audition.reads.held_pending
            && *k == text
        {
            let started = *started;
            let Some(result) = answer(rx, false) else {
                return HeldRead::Reading { ms: ms_since(started) };
            };
            self.audition.reads.held_pending = None;
            let result = result.map(|done| {
                self.keep_tables(done.tables.as_ref());
                (held_of(&done), done.ms)
            });
            self.audition.reads.held = Some((text.clone(), result));
        }
        if let Some((k, r)) = &self.audition.reads.held
            && *k == text
        {
            return match r {
                Ok((sound, ms)) => HeldRead::Ready { sound: sound.clone(), ms: *ms },
                Err(e) => HeldRead::Failed(e.clone()),
            };
        }
        if key.group.0 != *b"snd!" {
            return HeldRead::Failed(SoundError::Refused(format!(
                "{} is not a sound (snd!)",
                tags::defs::fourcc_text(key.group)
            )));
        }
        let locator = match self.tag_locator_anywhere(key) {
            Ok(l) => l,
            Err(e) => return HeldRead::Failed(SoundError::Refused(e)),
        };
        let (tables, source) = (self.cached_tables(), self.source.as_ref().map(|s| s.path().to_path_buf()));
        let k = key.clone();
        let rx = spawn("studio-sound-held", move || {
            let started = Instant::now();
            match locator.open_named(&k) {
                Ok((name, mut map, files, id)) => {
                    read_map(&mut map, name, files, (String::new(), id), tables, source, started)
                }
                Err(_) => Err(SoundError::Failed(
                    "No map of the open source holds this sound: open the disc or maps folder it comes from".into(),
                )),
            }
        });
        let rx = match rx {
            Ok(rx) => rx,
            Err(e) => return HeldRead::Failed(e),
        };
        self.audition.reads.held_pending = Some((text, Instant::now(), rx));
        HeldRead::Reading { ms: 0 }
    }

    /// Forget the held read of `key` (**Try again**).
    pub fn sound_held_again(&mut self, key: &TagKey) {
        let text = ::workspace::edits::key_text(key);
        if self.audition.reads.held.as_ref().is_some_and(|(k, _)| *k == text) {
            self.audition.reads.held = None;
        }
    }
}
