//! The measurements kept, in `<data root>/studio/vr-frames`: a file each, its
//! first line what it is and its second the frames, so the list reads one
//! line of each.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use agent_proto_vr::{VrFrameRow, VrStreamMeasureParams};
use serde::{Deserialize, Serialize};
use workspace::vr_tuning::Pacing;

/// The ending of a measurement's file.
pub const ENDING: &str = "vrframes";

/// What a measurement is, without its frames.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Head {
    pub name: String,
    /// When it ended, milliseconds since 1970.
    pub ended: u64,
    /// The game's stand-in took the frames, and no headset.
    pub stand_in: bool,
    pub refresh_hz: Option<f32>,
    /// The headset's stamps are out by half of this at most.
    pub clock_rtt_ms: Option<f32>,
    /// Frames the game had dropped before they were read.
    pub missed: u64,
    /// What the stand-in was told to be.
    pub of: Option<VrStreamMeasureParams>,
    /// The pacing in force, when the game had said it.
    pub pacing: Option<Pacing>,
}

/// Some frames, live or kept.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub head: Head,
    /// Oldest first.
    pub rows: Vec<VrFrameRow>,
}

impl Run {
    pub fn row(&self, n: u64) -> Option<&VrFrameRow> {
        self.rows.binary_search_by_key(&n, |r| r.n).ok().map(|i| &self.rows[i])
    }

    /// From its first frame's pose to its last's.
    pub fn length_ms(&self) -> f64 {
        self.rows.last().zip(self.rows.first()).map_or(0.0, |(b, a)| b.at_ms - a.at_ms)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub path: PathBuf,
    pub head: Head,
}

#[derive(Debug, Default)]
pub struct Runs {
    dir: Option<PathBuf>,
    /// The newest first.
    entries: Vec<Entry>,
    /// Those looked at last: the shown one and the one it is held against.
    loaded: Vec<(String, Rc<Run>)>,
}

fn write(path: &Path, run: &Run) -> Result<(), String> {
    let line = |v: Result<String, serde_json::Error>| v.map_err(|e| e.to_string());
    let text = format!("{}\n{}\n", line(serde_json::to_string(&run.head))?, line(serde_json::to_string(&run.rows))?);
    let why = |e: std::io::Error| format!("{}: {e}", path.display());
    path.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(why)?;
    content::store::write_atomic(path, text.as_bytes()).map_err(why)
}

fn head(path: &Path) -> Option<Head> {
    let mut line = String::new();
    BufReader::new(std::fs::File::open(path).ok()?).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

fn read(path: &Path) -> Result<Run, String> {
    let why = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let text = std::fs::read_to_string(path).map_err(|e| why(&e))?;
    let (head, rows) = text.split_once('\n').ok_or_else(|| why(&"not a measurement"))?;
    Ok(Run { head: serde_json::from_str(head).map_err(|e| why(&e))?, rows: serde_json::from_str(rows).map_err(|e| why(&e))? })
}

impl Runs {
    /// Keep them in `dir`; what is there is listed the first time.
    pub fn open(&mut self, dir: &Path) {
        if self.dir.as_deref() == Some(dir) {
            return;
        }
        self.loaded.clear();
        self.entries = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == ENDING))
            .filter_map(|path| Some(Entry { id: path.file_stem()?.to_str()?.to_owned(), head: head(&path)?, path }))
            .collect();
        self.entries.sort_by_key(|e| std::cmp::Reverse(e.head.ended));
        self.dir = Some(dir.to_owned());
    }

    pub fn list(&self) -> &[Entry] {
        &self.entries
    }

    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    fn known(&self, id: &str) -> Result<&Entry, String> {
        self.entry(id).ok_or_else(|| format!("no measurement {id}"))
    }

    /// Keep `run`. Its id.
    pub fn add(&mut self, run: Run) -> Result<String, String> {
        let dir = self.dir.as_ref().ok_or("there is no folder to keep it in")?;
        let id = (run.head.ended..).map(|n| n.to_string()).find(|id| self.entry(id).is_none()).unwrap_or_default();
        let path = dir.join(format!("{id}.{ENDING}"));
        write(&path, &run)?;
        self.entries.insert(0, Entry { id: id.clone(), path, head: run.head.clone() });
        self.hold(&id, Rc::new(run));
        Ok(id)
    }

    fn hold(&mut self, id: &str, run: Rc<Run>) {
        self.loaded.retain(|(i, _)| i != id);
        self.loaded.push((id.to_owned(), run));
        if self.loaded.len() > 2 {
            self.loaded.remove(0);
        }
    }

    pub fn get(&mut self, id: &str) -> Result<Rc<Run>, String> {
        let run = match self.loaded.iter().find(|(i, _)| i == id) {
            Some((_, run)) => Rc::clone(run),
            None => Rc::new(read(&self.known(id)?.path)?),
        };
        // The one asked for last is the last to go.
        self.hold(id, Rc::clone(&run));
        Ok(run)
    }

    /// Only undo a file edit if the file is still the one that was edited.
    pub(super) fn unchanged(&self, entry: &Entry) -> bool {
        self.entry(&entry.id) == Some(entry) && head(&entry.path).as_ref() == Some(&entry.head)
    }

    pub(super) fn restore(&mut self, entry: &Entry, run: &Rc<Run>) -> Result<(), String> {
        if entry.path.parent() != self.dir.as_deref() || self.entry(&entry.id).is_some()
            || entry.path.try_exists().map_err(|e| e.to_string())?
        {
            return Err("The measurement folder changed or that name is in use".into());
        }
        write(&entry.path, run)?;
        let at = self.entries.partition_point(|e| e.head.ended > entry.head.ended);
        self.entries.insert(at, entry.clone());
        self.hold(&entry.id, Rc::clone(run));
        Ok(())
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a measurement needs a name".into());
        }
        let mut run = (*self.get(id)?).clone();
        run.head.name = name.to_owned();
        write(&self.known(id)?.path, &run)?;
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            e.head.name = name.to_owned();
        }
        self.hold(id, Rc::new(run));
        Ok(())
    }

    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        let path = &self.known(id)?.path;
        std::fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
        self.entries.retain(|e| e.id != id);
        self.loaded.retain(|(i, _)| i != id);
        Ok(())
    }
}

/// `count` frames of a 72 Hz client that reports its panel, from row 1: each
/// on time but the 10th, whose encoder took two refreshes longer, and the
/// 20th, which the headset had no room for.
#[cfg(test)]
pub(crate) fn sample_rows(count: u64) -> Vec<VrFrameRow> {
    let refresh = 1000.0 / 72.0;
    (1..=count)
        .map(|n| {
            let slow = if n == 10 { 2.0 * refresh as f32 } else { 0.0 };
            let lost = n == 20;
            VrFrameRow {
                n,
                frame: n + 100,
                pose: n + 100,
                at_ms: n as f64 * refresh,
                bytes: 180_000,
                drawn: Some(1.0),
                submitted: Some(4.0),
                gpu_done: Some(9.0),
                mapped: Some(9.0),
                fed: Some(9.2),
                encoder_in: Some(9.4),
                encoded: Some(15.4 + slow),
                sent: Some(16.4 + slow),
                received: Some(18.4 + slow),
                queued: (!lost).then_some(18.6 + slow),
                decoded: (!lost).then_some(24.6 + slow),
                displayed: (!lost).then_some(30.0 + slow),
                end: Some(if lost { agent_proto_vr::VrFrameEnd::Busy } else { agent_proto_vr::VrFrameEnd::Shown }),
                pose_to_photon_ms: (!lost).then_some(34.0 + slow),
                rate_mbps: Some(100),
                in_flight: Some(1),
                ..VrFrameRow::default()
            }
        })
        .collect()
}
