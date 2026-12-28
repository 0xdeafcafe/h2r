//! What a line's takes keep: a folder in the data root,
//! `studio/faces/<sound>-<range>-<take of the sound>/`, with `capture.json`
//! (what was decided) and a file for each take, which has where the points of
//! the face were and the voice. No picture is in it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hostfs as fs;
use mocap::face::{Calibration, FaceTake};
use mocap_desk::History;
use serde::{Deserialize, Serialize};

use super::super::App;
use super::super::lips::{Showing, file_stem};
use super::{Doc, Edits, Step, Taken};

const FORMAT: u32 = 1;
const FILE: &str = "capture.json";
const TAKE: &str = "take";

/// `capture.json`.
#[derive(Serialize, Deserialize)]
struct Kept {
    format: u32,
    /// The number the next take gets.
    next: u32,
    takes: BTreeMap<u32, Of>,
    edits: Edits,
}

/// Where the line is in a take, and the face it was measured by.
#[derive(Serialize, Deserialize)]
struct Of {
    span: [f64; 2],
    calibration: Calibration,
}

fn key(line: &Showing) -> String {
    format!("{}-{}-{}", file_stem(&line.path), line.take.0, line.take.1)
}

fn file_of(folder: &Path, take: u32) -> PathBuf {
    folder.join(format!("{take}.{TAKE}"))
}

/// Written beside it first, so that a file that is there is whole.
fn write(file: &Path, bytes: &[u8]) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{} could not be written: {e}", file.display());
    let part = file.with_extension("part");
    fs::write(&part, bytes).map_err(failed)?;
    fs::rename(&part, file).map_err(failed)
}

fn read(folder: &Path) -> Result<Doc, String> {
    let at = folder.join(FILE);
    if !at.is_file() {
        return Ok(Doc::default());
    }
    let bytes = fs::read(&at).map_err(|e| format!("{} could not be read: {e}", at.display()))?;
    let mut kept: Kept = serde_json::from_slice(&bytes).map_err(|e| format!("{} is damaged: {e}", at.display()))?;
    if kept.format != FORMAT {
        return Err(format!("{} was written by another version of ick", at.display()));
    }
    let mut taken = Vec::new();
    for id in kept.edits.takes.keys() {
        let bytes = fs::read(file_of(folder, *id)).map_err(|e| format!("Take {id} could not be read: {e}"))?;
        let take = FaceTake::from_bytes(&bytes).map_err(|e| format!("Take {id} is damaged: {e}"))?;
        let Of { span, calibration } = kept.takes.remove(id).ok_or_else(|| format!("{} does not say where the line is in take {id}", at.display()))?;
        taken.push(Taken { id: *id, take: take.into(), span, calibration, pictures: Vec::new().into(), heard: None, guesses: Vec::new().into() });
    }
    let last = taken.last().map(|t| t.id);
    Ok(Doc { take: kept.edits.best.or(last), next: kept.next.max(last.unwrap_or(0) + 1), edits: History::new(kept.edits), taken, head: 0.0, range: None })
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    fn faces_folder(&self, key: &str) -> PathBuf {
        self.data_root().join("studio").join("faces").join(key)
    }

    /// Put the takes of `line` in front, read the first time.
    pub(super) fn faces_of(&mut self, line: &Showing) -> Result<(), String> {
        let key = key(line);
        if self.faces.of.as_ref() == Some(&key) {
            return Ok(());
        }
        if let Some((_, why)) = self.faces.unread.as_ref().filter(|(of, _)| *of == key) {
            return Err(why.clone());
        }
        if !self.faces.docs.contains_key(&key) {
            match read(&self.faces_folder(&key)) {
                Ok(doc) => {
                    self.faces.docs.insert(key.clone(), doc);
                }
                Err(why) => {
                    self.faces.unread = Some((key, why.clone()));
                    return Err(why);
                }
            }
        }
        let bench = &mut self.faces;
        // What was being recorded was another line's.
        bench.still();
        (bench.of, bench.made, bench.said, bench.unread) = (Some(key), None, None, None);
        if std::mem::take(&mut bench.playing) {
            self.sound_stop();
        }
        let bench = &mut self.faces;
        if bench.step != Step::Record {
            bench.step = if bench.taken().is_some() && !bench.looking() { Step::CleanUp } else { Step::SetUp };
        }
        Ok(())
    }

    /// Write what was decided. Nothing is written before there is a take.
    pub(super) fn faces_keep(&mut self) -> Result<(), String> {
        let bench = &self.faces;
        let Some((key, doc)) = bench.of.as_ref().zip(bench.doc()).filter(|(_, d)| !d.taken.is_empty()) else { return Ok(()) };
        let takes = doc.taken.iter().map(|t| (t.id, Of { span: t.span, calibration: t.calibration.clone() })).collect();
        let kept = Kept { format: FORMAT, next: doc.next, takes, edits: doc.edits.now().clone() };
        let bytes = serde_json::to_vec_pretty(&kept).map_err(|e| e.to_string())?;
        write(&self.faces_made_folder(key)?.join(FILE), &bytes)
    }

    pub(super) fn faces_keep_take(&mut self, id: u32) -> Result<(), String> {
        let key = self.faces.of.as_ref().ok_or("Open a line first")?;
        let taken = self.faces.doc().and_then(|d| d.taken.iter().find(|t| t.id == id)).ok_or("The take is gone")?;
        write(&file_of(&self.faces_made_folder(key)?, id), &taken.take.to_bytes()?)
    }

    fn faces_made_folder(&self, key: &str) -> Result<PathBuf, String> {
        let folder = self.faces_folder(key);
        fs::create_dir_all(&folder).map_err(|e| format!("{} could not be made: {e}", folder.display()))?;
        Ok(folder)
    }
}
