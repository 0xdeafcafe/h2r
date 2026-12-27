//! Save points: moments with a name, on this machine
//! (`<data>/studio/history/points.json`). A point holds the last change each
//! package had then, so that going back to it is exact.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hostfs as fs;
use serde::{Deserialize, Serialize};

const FILE: &str = "points.json";
/// The most points that ick made by itself and keeps.
const BY_ITSELF: usize = 100;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SavePoint {
    pub id: u64,
    pub words: String,
    /// Unix milliseconds.
    pub at: u64,
    /// ick made it, before something big.
    #[serde(default)]
    pub by_itself: bool,
    /// The id of the last change of each package there was. A package that
    /// is not here had none.
    #[serde(default)]
    pub marks: BTreeMap<String, String>,
    /// Taken off the list. It is not in the file any more, and can be put
    /// back until ick closes.
    #[serde(skip)]
    pub forgotten: bool,
}

/// Every point, the oldest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Points {
    #[serde(default)]
    next: u64,
    #[serde(default)]
    pub all: Vec<SavePoint>,
    /// The point that something is tried from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trying: Option<u64>,
}

/// Where History keeps what is of this machine and of no package.
pub fn folder(data: &Path) -> PathBuf {
    data.join("studio").join("history")
}

impl Points {
    /// Those of the data root `data`: none where there is no file. One that
    /// does not read is kept aside, and why it does not is the error.
    pub fn read(data: &Path) -> Result<Self, String> {
        let file = folder(data).join(FILE);
        let bytes = match fs::read(&file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(format!("{}: {e}", file.display())),
        };
        serde_json::from_slice(&bytes).map_err(|e| {
            let aside = file.with_extension("json.unread");
            let _ = fs::rename(&file, &aside);
            format!("Your save points do not read ({e}). They are kept as {}", aside.display())
        })
    }

    pub fn write(&self, data: &Path) -> Result<(), String> {
        let dir = folder(data);
        let file = dir.join(FILE);
        let mut kept = self.clone();
        kept.all.retain(|p| !p.forgotten);
        let text = serde_json::to_vec_pretty(&kept).map_err(|e| e.to_string())?;
        fs::create_dir_all(&dir).and_then(|()| content::store::write_atomic(&file, &text)).map_err(|e| format!("{}: {e}", file.display()))
    }

    pub fn get(&self, id: u64) -> Option<&SavePoint> {
        self.all.iter().find(|p| p.id == id)
    }

    /// A new one. Its id.
    pub fn add(&mut self, words: &str, at: u64, by_itself: bool, marks: BTreeMap<String, String>) -> u64 {
        self.next += 1;
        self.all.push(SavePoint { id: self.next, words: words.to_owned(), at, by_itself, marks, forgotten: false });
        let mut over = self.all.iter().filter(|p| p.by_itself).count().saturating_sub(BY_ITSELF);
        self.all.retain(|p| {
            let goes = p.by_itself && over > 0;
            over -= usize::from(goes);
            !goes
        });
        self.next
    }

    /// Other words for point `id`. One that ick made is a person's by that.
    pub fn rename(&mut self, id: u64, words: &str) -> bool {
        let Some(point) = self.all.iter_mut().find(|p| p.id == id) else { return false };
        point.words = words.to_owned();
        point.by_itself = false;
        true
    }

    /// Other words of ick's own for point `id`, which it made.
    #[cfg(feature = "native")]
    pub fn says(&mut self, id: u64, words: &str) {
        if let Some(point) = self.all.iter_mut().find(|p| p.id == id) {
            point.words = words.to_owned();
        }
    }

    /// The point that something is tried from, while it is.
    pub fn trying(&self) -> Option<&SavePoint> {
        self.get(self.trying?)
    }

    pub fn try_from(&mut self, id: u64) {
        self.trying = Some(id);
    }

    /// What was tried from point `id` is kept or dropped by now.
    pub fn tried(&mut self, id: u64) {
        if self.trying == Some(id) {
            self.trying = None;
        }
    }

    /// Takes point `id` off the list, or puts it back.
    pub fn forget(&mut self, id: u64, off: bool) {
        if let Some(point) = self.all.iter_mut().find(|p| p.id == id) {
            point.forgotten = off;
        }
    }

    /// The last one on the list.
    pub fn last(&self) -> Option<&SavePoint> {
        self.all.iter().rev().find(|p| !p.forgotten)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_are_kept_and_the_oldest_of_its_own_go_first() {
        let dir = std::env::temp_dir().join(format!("h2s-points-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(Points::read(&dir).unwrap(), Points::default());
        let mut points = Points::default();
        let mine = points.add("Before the new base", 1, false, BTreeMap::from([("a".into(), "c-0004".into())]));
        for n in 0..BY_ITSELF as u64 + 5 {
            points.add("Before a build", 10 + n, true, BTreeMap::new());
        }
        assert_eq!(points.all.len(), BY_ITSELF + 1);
        assert_eq!((points.get(mine).unwrap().at, points.all[1].at), (1, 15));
        let last = points.all.last().unwrap().id;
        assert!(points.rename(last, "The good one") && !points.get(last).unwrap().by_itself);
        points.try_from(mine);
        points.write(&dir).unwrap();
        assert_eq!(Points::read(&dir).unwrap(), points);
        assert_eq!(points.trying().unwrap().id, mine);
        points.tried(mine);
        assert!(points.trying().is_none());

        // One that is forgotten is in no file, and here until it closes.
        points.forget(mine, true);
        points.write(&dir).unwrap();
        assert!(Points::read(&dir).unwrap().get(mine).is_none() && points.get(mine).is_some());
        points.forget(mine, false);
        points.write(&dir).unwrap();
        assert_eq!(Points::read(&dir).unwrap(), points);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
