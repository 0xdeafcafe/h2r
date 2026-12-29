//! What a capture keeps: a folder in the data root, `studio/mocap/<name>/`,
//! with `capture.json` (what was decided) and a file for each take, which has
//! where the joints were. While the person has asked for it, the pictures of
//! each take are in a file beside it, and that file goes when they no longer
//! ask. A page never has one ([`super::WORDS`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use hostfs as fs;
use mocap::Take;
use mocap_desk::History;
use serde::{Deserialize, Serialize};

use super::put::Written;
use super::{Bench, Edits, Put, Step, Taken};
use crate::app::App;

const FORMAT: u32 = 1;
const FILE: &str = "capture.json";
const TAKE: &str = "take";
const PICTURES: &str = "pictures";

/// `capture.json`.
#[derive(Debug, Serialize, Deserialize)]
struct Kept {
    format: u32,
    height: Option<f32>,
    /// The number the next take gets.
    next: u32,
    edits: Edits,
    /// The clips that were made of it, and the packages they are in.
    #[serde(default)]
    written: Vec<Written>,
}

/// A name that is a folder's: letters, digits, spaces, `-` and `_`.
pub(crate) fn named(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Name the recording first".to_owned());
    }
    if name.len() > 64 || !name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_')) {
        return Err("A name has letters, digits, spaces, - and _, 64 of them at most".to_owned());
    }
    Ok(name.to_owned())
}

/// The first of `motion_1`, `motion_2` that is not in `kept`.
fn fresh(kept: &[String]) -> String {
    (1u32..).map(|n| format!("motion_{n}")).find(|name| !kept.iter().any(|k| k.eq_ignore_ascii_case(name))).unwrap_or_default()
}

fn file_of(folder: &Path, take: u32) -> PathBuf {
    folder.join(format!("{take}.{TAKE}"))
}

fn pictures_of(folder: &Path, take: u32) -> PathBuf {
    folder.join(format!("{take}.{PICTURES}"))
}

/// The JPEG files of a take in one: how long each is, then the file.
fn together(pictures: &[Arc<[u8]>]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pictures.iter().map(|p| p.len() + 4).sum());
    for picture in pictures {
        out.extend_from_slice(&(picture.len() as u32).to_le_bytes());
        out.extend_from_slice(picture);
    }
    out
}

/// None for a file that is cut short.
fn apart(mut bytes: &[u8]) -> Option<Vec<Arc<[u8]>>> {
    let mut out = Vec::new();
    while !bytes.is_empty() {
        let (long, rest) = bytes.split_first_chunk::<4>()?;
        let (picture, rest) = rest.split_at_checked(u32::from_le_bytes(*long) as usize)?;
        out.push(picture.into());
        bytes = rest;
    }
    Some(out)
}

/// The pictures kept with `take`, one for each of its frames, or none.
fn pictures(folder: &Path, id: u32, take: &Take) -> Vec<Arc<[u8]>> {
    let kept = fs::read(pictures_of(folder, id)).ok().and_then(|bytes| apart(&bytes));
    kept.filter(|all| all.len() == take.frames.len()).unwrap_or_default()
}

/// Written beside it first, so that a file that is there is whole.
fn write(file: &Path, bytes: &[u8]) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{} could not be written: {e}", file.display());
    let part = file.with_extension("part");
    fs::write(&part, bytes).map_err(failed)?;
    fs::rename(&part, file).map_err(failed)
}

fn read(folder: &Path) -> Result<Bench, String> {
    let at = folder.join(FILE);
    let bytes = fs::read(&at).map_err(|e| format!("{} could not be read: {e}", at.display()))?;
    let kept: Kept = serde_json::from_slice(&bytes).map_err(|e| format!("{} is damaged: {e}", at.display()))?;
    if kept.format != FORMAT {
        return Err(format!("{} was written by another version of ick", at.display()));
    }
    let mut taken = Vec::new();
    for id in kept.edits.takes.keys() {
        let at = file_of(folder, *id);
        let bytes = fs::read(&at).map_err(|e| format!("Take {id} could not be read: {e}"))?;
        let take = Take::from_bytes(&bytes).map_err(|e| format!("Take {id} is damaged: {e}"))?;
        let pictures = pictures(folder, *id, &take);
        taken.push(Taken { id: *id, take: take.into(), pictures: pictures.into() });
    }
    let last = taken.last().map(|t| t.id);
    Ok(Bench {
        take: kept.edits.best.or(last),
        step: if last.is_some() { Step::CleanUp } else { Step::SetUp },
        height: kept.height,
        next: kept.next.max(last.unwrap_or(0) + 1),
        edits: History::new(kept.edits),
        put: Put::kept(kept.written),
        taken,
        ..Bench::default()
    })
}

impl App {
    fn mocap_root(&self) -> PathBuf {
        self.data_root().join("studio").join("mocap")
    }

    /// The captures that are kept, by name.
    pub(crate) fn mocap_kept(&self) -> Vec<String> {
        let Ok(folders) = fs::read_dir(self.mocap_root()) else { return Vec::new() };
        let mut names: Vec<String> = folders
            .flatten()
            .filter(|e| fs::exists(e.path().join(FILE)).unwrap_or(false))
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        names
    }

    /// Open the capture `name`, or start another.
    pub(super) fn mocap_open(&mut self, name: Option<&str>) -> Result<String, String> {
        if self.mocap.busy() {
            return Err("Stop the recording first".to_owned());
        }
        let kept = self.mocap_kept();
        let (mut bench, said) = match name {
            Some(name) => {
                let name = kept.iter().find(|k| k.eq_ignore_ascii_case(name.trim())).cloned().ok_or_else(|| format!("No recording is called {name}"))?;
                let mut bench = read(&self.mocap_root().join(&name))?;
                let said = if bench.taken.iter().all(|t| t.pictures.is_empty()) {
                    format!("{name} is open. Its takes have no pictures of you: they were not kept")
                } else {
                    format!("{name} is open")
                };
                bench.name = name;
                (bench, said)
            }
            None => (Bench { name: fresh(&kept), ..Bench::default() }, String::new()),
        };
        let was: &mut Bench = &mut self.mocap;
        was.close();
        // How the page looks and which camera is chosen stay as they were.
        bench.two = was.two.clone();
        (bench.bones, bench.mirror, bench.snap, bench.show) = (was.bones, was.mirror, was.snap, was.show);
        (bench.cameras, bench.from) = (was.cameras.take(), was.from.take());
        bench.kept = Some(kept);
        *was = bench;
        Ok(said)
    }

    /// Another name for the capture, and its folder.
    pub(super) fn mocap_rename(&mut self, name: &str) -> Result<String, String> {
        let name = named(name)?;
        if name == self.mocap.name {
            return Ok(String::new());
        }
        let root = self.mocap_root();
        let (from, to) = (root.join(&self.mocap.name), root.join(&name));
        let same = self.mocap.name.eq_ignore_ascii_case(&name);
        if !same && fs::exists(&to).unwrap_or(false) {
            return Err(format!("Another recording is called {name}"));
        }
        if !self.mocap.name.is_empty() && fs::exists(&from).unwrap_or(false) {
            fs::rename(&from, &to).map_err(|e| format!("It could not be renamed: {e}"))?;
        }
        self.mocap.name = name;
        self.mocap.kept = Some(self.mocap_kept());
        Ok(String::new())
    }

    /// Write what was decided. Nothing is written before there is a take.
    pub(super) fn mocap_keep(&mut self) -> Result<(), String> {
        let bench = &self.mocap;
        if bench.taken.is_empty() {
            return Ok(());
        }
        let folder = self.mocap_folder()?;
        let kept = Kept { format: FORMAT, height: bench.height, next: bench.next, edits: bench.edits.now().clone(), written: bench.put.written.clone() };
        let bytes = serde_json::to_vec_pretty(&kept).map_err(|e| e.to_string())?;
        write(&folder.join(FILE), &bytes)?;
        self.mocap_keep_pictures(&folder)?;
        self.mocap.kept = Some(self.mocap_kept());
        Ok(())
    }

    pub(super) fn mocap_keep_take(&mut self, id: u32) -> Result<(), String> {
        let folder = self.mocap_folder()?;
        let taken = self.mocap.taken.iter().find(|t| t.id == id).ok_or("The take is gone")?;
        write(&file_of(&folder, id), &taken.take.to_bytes()?)
    }

    /// Files of the pictures as the person decided: one for each take on the
    /// list, or none.
    fn mocap_keep_pictures(&self, folder: &Path) -> Result<(), String> {
        let edits = self.mocap.edits.now();
        for taken in &self.mocap.taken {
            let file = pictures_of(folder, taken.id);
            let there = fs::exists(&file).unwrap_or(false);
            let wanted = edits.pictures && edits.takes.contains_key(&taken.id) && !taken.pictures.is_empty();
            if wanted && !there {
                write(&file, &together(&taken.pictures))?;
            } else if !edits.pictures && there {
                fs::remove_file(&file).map_err(|e| format!("{} could not be taken away: {e}", file.display()))?;
            }
        }
        Ok(())
    }

    fn mocap_folder(&self) -> Result<PathBuf, String> {
        let folder = self.mocap_root().join(named(&self.mocap.name)?);
        fs::create_dir_all(&folder).map_err(|e| format!("{} could not be made: {e}", folder.display()))?;
        Ok(folder)
    }

    /// A drag was let go of: keep what it decided.
    pub(crate) fn mocap_settled(&mut self) {
        self.mocap.settle();
        if let Err(why) = self.mocap_keep() {
            self.mocap.said = Some(Err(why));
        }
    }

    /// The page is in front: a capture is there, and the cameras are known.
    pub(crate) fn mocap_ready(&mut self) {
        if self.mocap.name.is_empty() {
            let _said = self.mocap_open(None);
        }
        if self.mocap.cameras.is_none() {
            let _said = self.mocap_act(&super::Act::Cameras {});
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_one_has_a_name_nothing_else_has() {
        assert_eq!(fresh(&[]), "motion_1");
        assert_eq!(fresh(&["Motion_1".to_owned(), "wave_them_on".to_owned()]), "motion_2");
    }

    #[test]
    fn pictures_come_apart_as_they_went_together() {
        let all: Vec<Arc<[u8]>> = vec![vec![1, 2, 3].into(), Vec::new().into(), vec![9; 300].into()];
        let bytes = together(&all);
        assert_eq!(apart(&bytes), Some(all));
        assert_eq!(apart(&bytes[..bytes.len() - 1]), None, "one that is cut short is no file of ours");
        assert_eq!(apart(&[]), Some(Vec::new()));
    }

    #[test]
    fn a_name_never_leaves_its_folder() {
        assert_eq!(named(" wave_them_on "), Ok("wave_them_on".to_owned()));
        for bad in ["", "..", "a/b", "a\\b", "a.b"] {
            assert!(named(bad).is_err(), "{bad:?}");
        }
    }
}
