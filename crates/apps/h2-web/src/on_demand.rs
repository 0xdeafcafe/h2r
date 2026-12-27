//! The bytes of the visitor's disc that a page reads when a screen needs
//! them (docs/apps/studio-web/web-editor.md, "Bytes read on demand").
//!
//! A document opens from the parts of its files that the disc worker sent
//! with it. A picture, a model or a sound is not among them. Studio reads
//! one with the native reader, over the same files, inside
//! [`DiscBytes::read`]: a read of bytes that are not here is noted and
//! gives zeroes, so one run finds nearly all that the reader needs. What
//! that run made is dropped. The page asks its worker for the noted parts
//! ([`DiscBytes::take_asks`], [`read_parts`]), and once they are here
//! ([`DiscBytes::landed`]) the reader runs again on the real bytes.
//!
//! Outside [`DiscBytes::read`] such a read is an error that names its
//! offset, so nothing takes the zeroes for the disc's.
//!
//! The parts are kept up to a limit. The ones used longest ago go first,
//! and none that a read still waits for.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

use hostfs::ReadOnly;

use crate::ranges::{Ranges, SentMap};
use crate::scenario;

/// What is asked for at once: a whole part round each read, so the small
/// blocks of a model that follow one another come together.
pub const PART: u64 = 64 << 10;

/// The most one ask names. The answer is in the module's memory twice
/// while it lands.
const MAX_ASK: u64 = 8 << 20;

/// The most a worker reads for one ask.
const MAX_ANSWER: u64 = 2 * MAX_ASK;

/// How many times one read may ask for more. Each run finds what the one
/// before could not reach, and a reader is through in two or three.
const ROUNDS: u32 = 32;

/// Reads run between two calls of [`DiscBytes::take_asks`]: a page has one
/// thread, and a list of thumbnails would stop it.
const RUNS: u32 = 2;

/// Turns ([`DiscBytes::take_asks`]) after which a read that nobody asked
/// for again gives its parts up: the screen it was for is gone. It asks for
/// them anew when somebody does.
const LEFT: u64 = 30;

/// A part of a file: the file's number, and the part's.
type Part = (u32, u64);

/// Parts of files for the page to ask its worker for. The page hands the
/// answer to [`DiscBytes::landed`] with this `id`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Ask {
    pub id: u32,
    pub files: Vec<AskFile>,
}

/// The runs of one file, each an offset and a length.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct AskFile {
    pub name: String,
    pub runs: Vec<(u64, u64)>,
}

impl Ask {
    /// As the page's host takes it (`web/src/halo2/studio/host.ts`).
    pub fn json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// What one read needs.
struct Need {
    /// Every part it touched or missed.
    parts: BTreeSet<Part>,
    /// Whether they were asked for. They are not while other reads' take
    /// the room.
    asked: bool,
    /// The turn it was last asked for in.
    turn: u64,
    rounds: u32,
    /// Why they are not coming.
    failed: Option<String>,
}

/// What a read in progress has touched, and what it missed.
#[derive(Default)]
struct Run {
    touched: BTreeSet<Part>,
    missed: BTreeSet<Part>,
}

struct Kept {
    bytes: Vec<u8>,
    used: u64,
}

struct State {
    /// The files' names and sizes, by number.
    files: Vec<(String, u64)>,
    kept: BTreeMap<Part, Kept>,
    held: u64,
    most: u64,
    clock: u64,
    run: Option<Run>,
    needs: BTreeMap<u64, Need>,
    /// Parts to ask for, and those asked for, by ask.
    queue: BTreeSet<Part>,
    flying: BTreeMap<u32, BTreeSet<Part>>,
    runs: u32,
    turn: u64,
    /// The last number given to a read that waits, and to an ask.
    waits: u64,
}

/// A read's place while its bytes are on their way. One is kept for each
/// thing that is read; dropping it gives its parts up.
#[derive(Default)]
pub struct Wait(Option<Pin>);

struct Pin {
    state: Arc<Mutex<State>>,
    id: u64,
}

impl Drop for Pin {
    fn drop(&mut self) {
        lock(&self.state).needs.remove(&self.id);
    }
}

impl std::fmt::Debug for Wait {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Wait").field(&self.0.as_ref().map(|p| p.id)).finish()
    }
}

/// One of the files, to open.
pub struct DiscFile {
    number: u32,
    size: u64,
    sent: Option<SentMap>,
    state: Arc<Mutex<State>>,
}

/// The files of the open map: its own, and the other maps beside it on the
/// disc.
#[derive(Clone)]
pub struct DiscBytes {
    state: Arc<Mutex<State>>,
    files: Vec<(String, Arc<DiscFile>)>,
}

impl std::fmt::Debug for DiscBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.files.iter().map(|(name, _)| name)).finish()
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

fn part_len(part: u64, size: u64) -> u64 {
    size.saturating_sub(part * PART).min(PART)
}

/// Asks are numbered across every map, so an answer for the map before is
/// not taken for this one's.
fn next_ask() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static LAST: AtomicU32 = AtomicU32::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

impl DiscBytes {
    /// The files by name, each with its size and what was sent of it.
    /// Beside those, `most` bytes are kept.
    pub fn new(files: Vec<(String, u64, Option<SentMap>)>, most: u64) -> Self {
        let state = Arc::new(Mutex::new(State {
            files: files.iter().map(|(name, size, _)| (name.clone(), *size)).collect(),
            kept: BTreeMap::new(),
            held: 0,
            most,
            clock: 0,
            run: None,
            needs: BTreeMap::new(),
            queue: BTreeSet::new(),
            flying: BTreeMap::new(),
            runs: 0,
            turn: 0,
            waits: 0,
        }));
        let files = (0u32..)
            .zip(files)
            .map(|(number, (name, size, sent))| {
                (name, Arc::new(DiscFile { number, size, sent, state: Arc::clone(&state) }))
            })
            .collect();
        Self { state, files }
    }

    /// The files, to lay over a file system.
    pub fn files(&self) -> impl Iterator<Item = (&str, Arc<dyn ReadOnly>)> {
        self.files.iter().map(|(name, file)| (name.as_str(), Arc::clone(file) as Arc<dyn ReadOnly>))
    }

    /// Whether the file `name` is one of them.
    pub fn has(&self, name: &str) -> bool {
        self.named(name).is_some()
    }

    /// The file `name` as it is called here, whose letters may be larger or
    /// smaller.
    pub fn named(&self, name: &str) -> Option<&str> {
        self.files.iter().map(|(n, _)| &**n).find(|n| n.eq_ignore_ascii_case(name))
    }

    /// Whether these are the same files, with the same parts kept.
    pub fn is(&self, other: &DiscBytes) -> bool {
        Arc::ptr_eq(&self.state, &other.state)
    }

    /// What `read` makes, once every byte it reads is here: `None` until
    /// then, and it is asked again each frame with the same `wait`. An error
    /// is why the bytes are not coming, which `wait` forgets, so the next
    /// call tries again.
    ///
    /// `read` runs more than once, and what it makes of bytes that are not
    /// here is dropped, so it keeps nothing of its own. A call inside
    /// another's `read` is part of that one.
    pub fn read<R>(&self, wait: &mut Wait, read: impl FnOnce() -> R) -> Option<Result<R, String>> {
        let rounds = {
            let mut state = lock(&self.state);
            if state.run.is_some() {
                drop(state);
                return Some(Ok(read()));
            }
            let mut rounds = 0;
            if let Some(pin) = &wait.0 {
                match state.standing(pin.id) {
                    Standing::Waiting => return None,
                    Standing::Failed(why) => {
                        drop(state);
                        wait.0 = None;
                        return Some(Err(why));
                    }
                    Standing::Here(n) => rounds = n,
                }
            }
            if state.runs >= RUNS {
                return None;
            }
            state.runs += 1;
            state.clock += 1;
            state.run = Some(Run::default());
            rounds
        };
        let made = read();
        let mut state = lock(&self.state);
        let run = state.run.take().unwrap_or_default();
        if run.missed.is_empty() {
            drop(state);
            wait.0 = None;
            return Some(Ok(made));
        }
        drop(made);
        let mut parts = run.touched;
        parts.extend(run.missed);
        let size = state.bytes(&parts);
        let refused = if size > state.most {
            Some(format!(
                "it reads {} MiB of the disc, and the page keeps {} MiB. h2studio opens it",
                size.div_ceil(1 << 20),
                state.most >> 20
            ))
        } else if rounds >= ROUNDS {
            Some("its read asked for more of the disc each time".to_owned())
        } else {
            None
        };
        if let Some(why) = refused {
            drop(state);
            wait.0 = None;
            return Some(Err(why));
        }
        let need = Need { parts, asked: false, turn: state.turn, rounds: rounds + 1, failed: None };
        let id = match &wait.0 {
            Some(pin) => pin.id,
            None => {
                state.waits += 1;
                state.waits
            }
        };
        state.needs.insert(id, need);
        state.ask(id);
        drop(state);
        if wait.0.is_none() {
            wait.0 = Some(Pin { state: Arc::clone(&self.state), id });
        }
        None
    }

    /// Whether the read that runs has come to bytes that are not here, so
    /// that what it read may be zeroes. A reader that follows links through
    /// its bytes asks before it does: a chain of zeroes may have no end.
    pub fn lacks(&self) -> bool {
        lock(&self.state).run.as_ref().is_some_and(|run| !run.missed.is_empty())
    }

    /// The parts to ask the worker for. Called once a frame.
    pub fn take_asks(&self) -> Vec<Ask> {
        let mut state = lock(&self.state);
        state.runs = 0;
        state.turn += 1;
        let turn = state.turn;
        for need in state.needs.values_mut() {
            need.asked &= need.turn + LEFT >= turn;
        }
        let mut out = Vec::new();
        while !state.queue.is_empty() {
            let mut parts = BTreeSet::new();
            let mut size = 0;
            while size < MAX_ASK
                && let Some(part) = state.queue.pop_first()
            {
                size += state.len_of(part);
                parts.insert(part);
            }
            let ask = Ask { id: next_ask(), files: state.runs_of(&parts) };
            state.flying.insert(ask.id, parts);
            out.push(ask);
        }
        out
    }

    /// The worker's answer to ask `id` ([`read_parts`]'s buffer), or why
    /// there is none. An ask of another map's is left alone.
    pub fn landed(&self, id: u32, answer: Result<&[u8], String>) {
        let mut state = lock(&self.state);
        let Some(parts) = state.flying.remove(&id) else { return };
        let files = answer.and_then(scenario::decode);
        let mut refused = files.as_ref().err().cloned();
        if let Ok(files) = &files {
            for &part in &parts {
                let (name, size) = &state.files[part.0 as usize];
                let len = part_len(part.1, *size) as usize;
                let bytes = files
                    .iter()
                    .find(|(n, _)| n == name)
                    .and_then(|(_, ranges)| ranges.at(part.1 * PART, len))
                    .filter(|b| b.len() == len);
                match bytes {
                    Some(bytes) => {
                        let bytes = bytes.to_vec();
                        state.keep(part, bytes);
                    }
                    None => refused = Some(format!("{name}: the disc worker sent less than it was asked for")),
                }
            }
        }
        if let Some(why) = refused {
            let State { needs, kept, .. } = &mut *state;
            for need in needs.values_mut() {
                if need.parts.iter().any(|p| parts.contains(p) && !kept.contains_key(p)) {
                    need.failed = Some(why.clone());
                }
            }
        }
        state.make_room();
    }

    /// How many bytes are kept beside those sent with the documents.
    pub fn held(&self) -> u64 {
        lock(&self.state).held
    }
}

/// Where a read that waits is.
enum Standing {
    Waiting,
    /// All it needs is here, after so many asks.
    Here(u32),
    Failed(String),
}

impl State {
    fn len_of(&self, (file, part): Part) -> u64 {
        part_len(part, self.files[file as usize].1)
    }

    fn bytes(&self, parts: &BTreeSet<Part>) -> u64 {
        parts.iter().map(|&p| self.len_of(p)).sum()
    }

    fn standing(&mut self, id: u64) -> Standing {
        let turn = self.turn;
        let Some(need) = self.needs.get_mut(&id) else { return Standing::Here(0) };
        need.turn = turn;
        if let Some(why) = &need.failed {
            return Standing::Failed(why.clone());
        }
        if !need.asked {
            self.ask(id);
            return Standing::Waiting;
        }
        if need.parts.iter().all(|p| self.kept.contains_key(p)) { Standing::Here(need.rounds) } else { Standing::Waiting }
    }

    /// Asks for what read `id` needs, when it fits beside what the others
    /// that were asked for need.
    fn ask(&mut self, id: u64) {
        let Some(need) = self.needs.get(&id) else { return };
        let mut all = self.pinned();
        all.extend(need.parts.iter().copied());
        if self.bytes(&all) > self.most {
            return;
        }
        let flying = |p: &Part| self.flying.values().any(|parts| parts.contains(p));
        let missing: Vec<Part> = need.parts.iter().copied().filter(|p| !self.kept.contains_key(p) && !flying(p)).collect();
        self.queue.extend(missing);
        if let Some(need) = self.needs.get_mut(&id) {
            need.asked = true;
        }
    }

    /// The parts that reads which were asked for wait for.
    fn pinned(&self) -> BTreeSet<Part> {
        self.needs.values().filter(|n| n.asked).flat_map(|n| n.parts.iter().copied()).collect()
    }

    fn keep(&mut self, part: Part, bytes: Vec<u8>) {
        self.held += bytes.len() as u64;
        let kept = Kept { bytes, used: self.clock };
        if let Some(old) = self.kept.insert(part, kept) {
            self.held -= old.bytes.len() as u64;
        }
    }

    /// Drops the parts used longest ago until the rest fit.
    fn make_room(&mut self) {
        if self.held <= self.most {
            return;
        }
        let pinned = self.pinned();
        let mut old: Vec<(u64, Part)> =
            self.kept.iter().filter(|(p, _)| !pinned.contains(p)).map(|(p, k)| (k.used, *p)).collect();
        old.sort_unstable();
        for (_, part) in old {
            if self.held <= self.most {
                break;
            }
            if let Some(gone) = self.kept.remove(&part) {
                self.held -= gone.bytes.len() as u64;
            }
        }
    }

    /// `parts` as runs of each file, those that touch as one.
    fn runs_of(&self, parts: &BTreeSet<Part>) -> Vec<AskFile> {
        let mut out: Vec<AskFile> = Vec::new();
        let mut last = None;
        for &(file, part) in parts {
            let (offset, len) = (part * PART, self.len_of((file, part)));
            if last != Some(file) {
                out.push(AskFile { name: self.files[file as usize].0.clone(), runs: Vec::new() });
                last = Some(file);
            }
            let Some(of) = out.last_mut() else { continue };
            match of.runs.last_mut() {
                Some((at, n)) if *at + *n == offset => *n += len,
                _ => of.runs.push((offset, len)),
            }
        }
        out
    }

    /// Fills `buf` from `offset` of file `number`: with what is kept, up to
    /// the end of its part, or inside a read with zeroes that are noted.
    fn fill(&mut self, number: u32, offset: u64, buf: &mut [u8]) -> Option<usize> {
        let part = (number, offset / PART);
        if let Some(kept) = self.kept.get_mut(&part) {
            let from = (offset % PART) as usize;
            let n = kept.bytes.len().saturating_sub(from).min(buf.len());
            buf[..n].copy_from_slice(&kept.bytes[from..from + n]);
            kept.used = self.clock;
            if let Some(run) = &mut self.run {
                run.touched.insert(part);
            }
            return Some(n);
        }
        let run = self.run.as_mut()?;
        let last = (offset + buf.len() as u64 - 1) / PART;
        for p in part.1..=last {
            let p = (number, p);
            if self.kept.contains_key(&p) {
                run.touched.insert(p);
            } else {
                run.missed.insert(p);
            }
        }
        buf.fill(0);
        Some(buf.len())
    }
}

impl ReadOnly for DiscFile {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let want = self.size.saturating_sub(offset).min(buf.len() as u64) as usize;
        if want == 0 {
            return Ok(0);
        }
        if let Some(sent) = &self.sent
            && let Ok(n) = sent.read_at(offset, &mut buf[..want])
        {
            return Ok(n);
        }
        lock(&self.state)
            .fill(self.number, offset, &mut buf[..want])
            .ok_or_else(|| io::Error::other(format!("{offset:#x}: not among the bytes the disc worker sent")))
    }
}

/// The worker's half: the bytes of `files`, each with the runs an [`Ask`]
/// names of it, as the buffer [`DiscBytes::landed`] takes.
pub fn read_parts(files: Vec<(String, Arc<dyn ReadOnly>, Vec<(u64, u64)>)>) -> Result<Vec<u8>, String> {
    let asked = files.iter().flat_map(|(_, _, runs)| runs).fold(0u64, |all, run| all.saturating_add(run.1));
    if asked > MAX_ANSWER {
        return Err(format!("{asked} bytes were asked for at once, and the most is {MAX_ANSWER}"));
    }
    let mut out = Vec::with_capacity(files.len());
    for (name, file, runs) in files {
        let size = file.size();
        let mut ranges = Ranges { len: size, end: size, ..Ranges::default() };
        for (offset, len) in runs {
            if offset.checked_add(len).is_none_or(|end| end > size) {
                return Err(format!("{name}: {len} bytes at {offset:#x} are past its end"));
            }
            let mut run = vec![0; len as usize];
            let mut got = 0;
            while got < run.len() {
                match file.read_at(offset + got as u64, &mut run[got..]) {
                    Ok(0) => return Err(format!("{name}: it ends before {:#x}", offset + len)),
                    Ok(n) => got += n,
                    Err(e) => return Err(format!("{name}: {e}")),
                }
            }
            ranges.keep(offset, &run);
        }
        out.push((name, ranges));
    }
    Ok(scenario::encode(&out))
}

#[cfg(test)]
mod tests;
