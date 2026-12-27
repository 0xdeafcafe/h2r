//! The recordings on disk, in `<data root>/studio/profiler`: a file each,
//! the level's last good ones in `good.json` and the hitches in
//! `hitches.json`. A recording is some megabytes, so each is read and
//! written off the window's thread; the list reads only their first lines.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use perf_recording::file::{self, ENDING, Head};
use perf_recording::{Hitch, Recording};

/// Recordings held in memory: the one shown, the one it is held against,
/// and those looked at just before.
const LOADED: usize = 4;
/// The hitches are written at most this often.
const WRITE_EVERY: Duration = Duration::from_secs(5);
const GOOD: &str = "good.json";
const HITCHES: &str = "hitches.json";
/// What the id of a file opened from somewhere else begins with.
const ELSEWHERE: &str = "file:";

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub path: PathBuf,
    pub head: Head,
}

impl Entry {
    /// It is a file of another folder, opened to look at.
    pub fn elsewhere(&self) -> bool {
        self.id.starts_with(ELSEWHERE)
    }
}

type Work = Box<dyn FnOnce() -> Result<(), String> + Send>;

#[derive(Debug)]
struct Load {
    id: String,
    path: PathBuf,
    done: Receiver<Result<Recording, String>>,
}

#[derive(Debug, Default)]
pub struct Files {
    dir: Option<PathBuf>,
    /// The newest first.
    entries: Vec<Entry>,
    /// The last good recording of each level.
    good: BTreeMap<String, String>,
    loaded: Vec<(String, Arc<Recording>)>,
    loads: Vec<Load>,
    /// Those that could not be read, so none is tried every frame.
    failed: BTreeSet<String>,
    /// One thread writes, so two writes of a file are in order.
    writer: Option<(Sender<Work>, Receiver<String>)>,
    wrote_hitches: Option<Instant>,
    revision: u64,
    /// Why the last read or write failed, until it is told.
    trouble: Option<String>,
}

fn read_json<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

impl Files {
    /// Keep them in `dir`. Whether it is another folder than before: what
    /// is there is listed then.
    pub fn open(&mut self, dir: PathBuf) -> bool {
        if self.dir.as_ref() == Some(&dir) {
            return false;
        }
        self.entries.clear();
        for path in std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()) {
            if path.extension().is_some_and(|e| e == ENDING)
                && let Some(id) = path.file_stem().map(|n| n.to_string_lossy().into_owned())
                && let Ok(head) = file::head(&path)
            {
                self.entries.push(Entry { id, path, head });
            }
        }
        self.entries.sort_by_key(|e| std::cmp::Reverse(e.head.ended));
        self.good = read_json(&dir.join(GOOD));
        self.dir = Some(dir);
        self.revision += 1;
        true
    }

    pub fn list(&self) -> &[Entry] {
        &self.entries
    }

    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Goes up when a recording was read, written or forgotten.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn trouble(&mut self) -> Option<String> {
        self.trouble.take()
    }

    pub fn loading(&self, id: &str) -> bool {
        self.loads.iter().any(|l| l.id == id)
    }

    /// It was asked for and could not be read.
    pub fn failed(&self, id: &str) -> bool {
        self.failed.contains(id)
    }

    /// Try to read it again when it is next asked for.
    pub fn again(&mut self, id: &str) {
        self.failed.remove(id);
    }

    pub fn busy(&self) -> bool {
        !self.loads.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&Recording> {
        self.loaded.iter().find(|(i, _)| i == id).map(|(_, r)| &**r)
    }

    fn hold(&mut self, id: String, r: Arc<Recording>) {
        self.loaded.retain(|(i, _)| *i != id);
        self.loaded.push((id, r));
        if self.loaded.len() > LOADED {
            self.loaded.remove(0);
        }
        self.revision += 1;
    }

    /// Read recording `id`, unless it is here or on its way.
    pub fn load(&mut self, id: &str) {
        if let Some(n) = self.loaded.iter().position(|(i, _)| i == id) {
            // The one asked for last is the last to go.
            let held = self.loaded.remove(n);
            self.loaded.push(held);
            return;
        }
        if self.loading(id) || self.failed(id) {
            return;
        }
        if let Some(path) = self.entry(id).map(|e| e.path.clone()) {
            self.start(id.to_owned(), path);
        }
    }

    fn start(&mut self, id: String, path: PathBuf) {
        let (tx, done) = mpsc::channel();
        let from = path.clone();
        let read = move || {
            let _ = tx.send(file::open(&from));
            crate::api::server::wake();
        };
        // A thread that cannot start drops the sender: the load says so.
        let _ = std::thread::Builder::new().name("profiler-read".into()).spawn(read);
        self.loads.push(Load { id, path, done });
    }

    /// Open a recording, a bench's folder, a table of frames or a trace
    /// from anywhere. The id it will have.
    pub fn open_elsewhere(&mut self, path: &Path) -> String {
        let id = format!("{ELSEWHERE}{}", path.display());
        self.again(&id);
        if !self.loading(&id) {
            self.loaded.retain(|(i, _)| *i != id);
            self.start(id.clone(), path.to_owned());
        }
        id
    }

    /// Take what the threads did.
    pub fn turn(&mut self) {
        let mut going = Vec::new();
        for l in std::mem::take(&mut self.loads) {
            match l.done.try_recv() {
                Ok(Ok(r)) => {
                    if self.entry(&l.id).is_none() {
                        self.entries.insert(0, Entry { id: l.id.clone(), path: l.path, head: Head::of(&r) });
                    }
                    self.hold(l.id, Arc::new(r));
                }
                Ok(Err(why)) => {
                    self.failed.insert(l.id);
                    self.lost(why);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.lost(format!("reading {} stopped", l.path.display()));
                    self.failed.insert(l.id);
                }
                Err(mpsc::TryRecvError::Empty) => going.push(l),
            }
        }
        self.loads.extend(going);
        let failed = self.writer.as_ref().and_then(|(_, said)| said.try_iter().last());
        if let Some(why) = failed {
            self.lost(why);
        }
    }

    fn lost(&mut self, why: String) {
        self.trouble = Some(why);
        self.revision += 1;
    }

    fn write(&mut self, work: Work) {
        let (queue, _) = self.writer.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel::<Work>();
            let (tell, said) = mpsc::channel();
            let serve = move || {
                for work in rx {
                    if let Err(why) = work() {
                        let _ = tell.send(why);
                        crate::api::server::wake();
                    }
                }
            };
            let _ = std::thread::Builder::new().name("profiler-write".into()).spawn(serve);
            (tx, said)
        });
        if queue.send(work).is_err() {
            self.lost("the recording could not be written: its thread is gone".into());
        }
    }

    /// `base`, or with a number after it when a recording has that name.
    pub fn free_name(&self, base: &str) -> String {
        let taken = |name: &str| self.entries.iter().any(|e| e.head.name.eq_ignore_ascii_case(name));
        let numbered = (2..).map(|n| format!("{base} {n}"));
        std::iter::once(base.to_owned()).chain(numbered).find(|n| !taken(n)).unwrap_or_default()
    }

    /// Keep `r`, written to disk. Its id.
    pub fn add(&mut self, r: Recording) -> String {
        let mut id = r.ended.to_string();
        while self.entry(&id).is_some() {
            id.push('b');
        }
        let r = Arc::new(r);
        let path = self.dir.clone().unwrap_or_default().join(format!("{id}.{ENDING}"));
        self.entries.insert(0, Entry { id: id.clone(), path: path.clone(), head: Head::of(&r) });
        if self.dir.is_some() {
            let out = r.clone();
            self.write(Box::new(move || file::save(&out, &path)));
        }
        self.hold(id.clone(), r);
        id
    }

    /// Give recording `id` another name.
    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a recording has a name".into());
        }
        let entry = self.entry(id).ok_or_else(|| format!("no recording {id}"))?;
        if entry.elsewhere() {
            return Err("it is a file of another folder, opened to look at: rename the file".into());
        }
        let path = entry.path.clone();
        let mut r = match self.get(id) {
            Some(r) => r.clone(),
            None => file::open(&path)?,
        };
        r.name = name.to_owned();
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            e.head.name = name.to_owned();
        }
        let r = Arc::new(r);
        self.hold(id.to_owned(), r.clone());
        self.write(Box::new(move || file::save(&r, &path)));
        Ok(())
    }

    /// Forget recording `id`, and take away its file if it is Studio's own.
    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        let n = self.entries.iter().position(|e| e.id == id).ok_or_else(|| format!("no recording {id}"))?;
        let entry = self.entries.remove(n);
        self.loaded.retain(|(i, _)| i != id);
        self.loads.retain(|l| l.id != id);
        self.revision += 1;
        if entry.elsewhere() {
            return Ok(());
        }
        if self.good.values().any(|g| g == id) {
            self.good.retain(|_, g| g != id);
            self.save_good();
        }
        let path = entry.path;
        self.write(Box::new(move || std::fs::remove_file(&path).map_err(|e| format!("deleting {}: {e}", path.display()))));
        Ok(())
    }

    /// The last good recording of `map`.
    pub fn good(&self, map: &str) -> Option<&str> {
        self.good.get(map).map(String::as_str).filter(|id| self.entry(id).is_some())
    }

    pub fn is_good(&self, id: &str) -> bool {
        self.good.values().any(|g| g == id)
    }

    pub fn set_good(&mut self, map: &str, id: Option<String>) {
        match id {
            Some(id) => self.good.insert(map.to_owned(), id),
            None => self.good.remove(map),
        };
        self.revision += 1;
        self.save_good();
    }

    fn save_good(&mut self) {
        // One opened from elsewhere is good only for as long as it is open.
        let kept: BTreeMap<String, String> = self.good.iter().filter(|(_, id)| !id.starts_with(ELSEWHERE)).map(|(m, id)| (m.clone(), id.clone())).collect();
        self.put(GOOD, serde_json::to_string(&kept));
    }

    fn put(&mut self, name: &'static str, text: serde_json::Result<String>) {
        let Some(dir) = self.dir.clone() else { return };
        self.write(Box::new(move || {
            let path = dir.join(name);
            let text = text.map_err(|e| e.to_string())?;
            let part = path.with_extension("part");
            let done = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&part, text)).and_then(|()| std::fs::rename(&part, &path));
            done.map_err(|e| format!("saving {}: {e}", path.display()))
        }));
    }

    pub fn read_hitches(&self) -> Vec<Hitch> {
        self.dir.as_ref().map(|d| read_json(&d.join(HITCHES))).unwrap_or_default()
    }

    /// Write the hitches, unless they were written just now. Whether they
    /// were.
    pub fn save_hitches(&mut self, hitches: &[Hitch]) -> bool {
        if self.wrote_hitches.is_some_and(|t| t.elapsed() < WRITE_EVERY) {
            return false;
        }
        self.wrote_hitches = Some(Instant::now());
        self.put(HITCHES, serde_json::to_string(hitches));
        true
    }

    /// Wait for what is being read and written.
    #[cfg(test)]
    pub fn settle(&mut self) {
        let end = Instant::now() + Duration::from_secs(10);
        while self.busy() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(2));
            self.turn();
        }
        // Dropped with its queue, the writer ends once that is empty.
        if let Some((queue, said)) = self.writer.take() {
            drop(queue);
            if let Some(why) = said.iter().last() {
                self.lost(why);
            }
        }
    }
}
