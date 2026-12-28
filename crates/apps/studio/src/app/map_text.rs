//! Position-anchored editor text, stored per source map or authored package.

use std::{
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
};

use serde_json::{Value, json};

use super::{Action, App};

#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub id: u64,
    pub at: [f32; 3],
    pub text: String,
}

/// How many steps Undo keeps.
const STEPS: usize = 100;

#[derive(Default)]
pub struct MapText {
    file: Option<PathBuf>,
    world_rev: Option<u64>,
    labels: Vec<Label>,
    /// One placed on the map that has no words yet.
    pub draft: Option<Label>,
    /// The page is to show the labels, and the one that is waiting.
    pub reveal: bool,
    /// The labels are in front on the Strings page, and Undo is theirs.
    pub front: bool,
    pub error: Option<String>,
    pub rev: u64,
    /// The labels before each step, with its name.
    undo: Vec<(String, Vec<Label>)>,
    redo: Vec<(String, Vec<Label>)>,
}

impl MapText {
    pub fn labels(&self) -> &[Label] {
        &self.labels
    }

    pub fn is_open(&self) -> bool {
        self.file.is_some()
    }

    fn sync(&mut self, file: Option<PathBuf>) {
        if self.file == file {
            return;
        }
        *self = Self {
            file,
            front: self.front,
            rev: self.rev.wrapping_add(1),
            ..Self::default()
        };
        match self.file.as_deref().map(load) {
            Some(Ok(labels)) => self.labels = labels,
            Some(Err(error)) => self.error = Some(error),
            None => {}
        }
    }

    /// Adds the label that waits for its words, or changes the one it was
    /// copied from.
    pub fn save(&mut self) -> Result<(), String> {
        let Some(mut label) = self.draft.clone() else {
            return Ok(());
        };
        label.text = label.text.trim().to_owned();
        if label.text.is_empty() || !label.at.into_iter().all(f32::is_finite) {
            return Err("Enter text for a point on the map".into());
        }
        let mut labels = self.labels.clone();
        let name = if label.id == 0 {
            let last = labels.iter().map(|old| old.id).max().unwrap_or(0);
            label.id = last.checked_add(1).ok_or("No more map text identifiers")?;
            labels.push(label);
            "Add a label"
        } else {
            let old = labels.iter_mut().find(|old| old.id == label.id).ok_or("That label no longer exists")?;
            *old = label;
            "Edit a label"
        };
        self.change(name, labels)?;
        self.draft = None;
        Ok(())
    }

    /// The words of label `id`.
    pub fn set_text(&mut self, id: u64, text: &str) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("A label has words. Delete it to take it off the map".into());
        }
        let mut labels = self.labels.clone();
        let old = labels.iter_mut().find(|old| old.id == id).ok_or("That label no longer exists")?;
        if old.text == text {
            return Ok(());
        }
        old.text = text.to_owned();
        self.change("Edit a label", labels)
    }

    pub fn remove(&mut self, id: u64) -> Result<(), String> {
        let labels = self.labels.iter().filter(|old| old.id != id).cloned().collect();
        self.change("Delete a label", labels)
    }

    /// One undo step.
    fn change(&mut self, name: &str, labels: Vec<Label>) -> Result<(), String> {
        let before = self.labels.clone();
        self.store(labels)?;
        self.redo.clear();
        if self.undo.len() == STEPS {
            self.undo.remove(0);
        }
        self.undo.push((name.to_owned(), before));
        Ok(())
    }

    pub fn can_step(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }

    /// The names of the steps, the next one to take first.
    pub fn steps(&self, undo: bool) -> impl Iterator<Item = &str> {
        let steps = if undo { &self.undo } else { &self.redo };
        steps.iter().rev().map(|(name, _)| name.as_str())
    }

    /// Take one step back, or forward again. Its name.
    pub fn step(&mut self, undo: bool) -> Result<Option<String>, String> {
        let steps = if undo { &self.undo } else { &self.redo };
        let Some((name, labels)) = steps.last().cloned() else { return Ok(None) };
        let now = self.labels.clone();
        self.store(labels)?;
        let (from, to) = if undo { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        from.pop();
        to.push((name.clone(), now));
        Ok(Some(name))
    }

    /// Write `next` in the place of the labels.
    fn store(&mut self, next: Vec<Label>) -> Result<(), String> {
        let file = self
            .file
            .as_deref()
            .ok_or("Open the map before saving text")?;
        // Keep the read, conflict check, and replacement in one write across Studio windows.
        let directory = file.parent().ok_or("Map text has no storage directory")?;
        fs::create_dir_all(directory).map_err(|why| format!("{}: {why}", directory.display()))?;
        let lock_path = file.with_extension("lock");
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|why| format!("{}: {why}", lock_path.display()))?;
        lock.try_lock()
            .map_err(|why| format!("Could not lock map text: {why}"))?;
        let labels = load(file)?;
        if labels != self.labels {
            self.labels = labels;
            self.rev = self.rev.wrapping_add(1);
            // What Undo would put back is not what it was taken from.
            self.undo.clear();
            self.redo.clear();
            return Err("Another window changed the labels. They are read again: look at them, then make the change once more".into());
        }
        let rows: Vec<_> = next
            .iter()
            .map(|l| json!({"id": l.id, "at": l.at, "text": l.text}))
            .collect();
        let bytes = serde_json::to_vec_pretty(&rows).map_err(|why| why.to_string())?;
        content::store::write_atomic(file, &bytes)
            .map_err(|why| format!("{}: {why}", file.display()))?;
        self.labels = next;
        self.error = None;
        self.rev = self.rev.wrapping_add(1);
        Ok(())
    }
}

fn load(file: &Path) -> Result<Vec<Label>, String> {
    let bytes = match fs::read(file) {
        Ok(bytes) => bytes,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(why) => return Err(format!("{}: {why}", file.display())),
    };
    let rows: Vec<Value> =
        serde_json::from_slice(&bytes).map_err(|why| format!("{}: {why}", file.display()))?;
    let mut labels = Vec::<Label>::new();
    for (index, row) in rows.into_iter().enumerate() {
        let parse = || -> Option<Label> {
            let id = row.get("id")?.as_u64()?;
            let at: [f32; 3] = serde_json::from_value(row.get("at")?.clone()).ok()?;
            let text = row.get("text")?.as_str()?;
            (id > 0 && at.into_iter().all(f32::is_finite) && !text.trim().is_empty()).then(|| {
                Label {
                    id,
                    at,
                    text: text.to_owned(),
                }
            })
        };
        let label = parse()
            .filter(|label| !labels.iter().any(|old| old.id == label.id))
            .ok_or_else(|| format!("{}: invalid annotation {}", file.display(), index + 1))?;
        labels.push(label);
    }
    Ok(labels)
}

/// The file, in the data directory, of the map `key` says.
fn file_of(key: &Value) -> PathBuf {
    let hash = content_hash::Sha256::of(key.to_string().as_bytes());
    Path::new("studio/map-text").join(format!("{hash}.json"))
}

/// The file, in the data directory, of the map `name` New map made, whose
/// scenario is `scenario`.
pub(super) fn file_of_made(name: &str, scenario: &str) -> PathBuf {
    file_of(&json!(["package", name, name, scenario]))
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The labels are read again, as nothing is known of their file.
    pub(super) fn forget_map_text(&mut self) {
        self.map_text.sync(None);
        self.map_text.world_rev = None;
    }

    pub(crate) fn sync_map_text(&mut self) {
        let revision = Some(self.session.world_rev());
        if self.map_text.world_rev == revision {
            return;
        }
        let file = self.session.source().and_then(|source| {
            let (name, scenario) = self.session.source_identity()?;
            let key = match self.opened_package() {
                Some(package) => json!(["package", package, name, scenario]),
                None => json!([
                    "source",
                    source.path.to_string_lossy(),
                    source.region,
                    name,
                    scenario
                ]),
            };
            Some(self.data_root().join(file_of(&key)))
        });
        self.map_text.sync(file);
        self.map_text.world_rev = revision;
    }

    pub(super) fn place_map_text(&mut self, at: [f32; 3]) {
        self.sync_map_text();
        if !self.map_text.is_open() || !at.into_iter().all(f32::is_finite) {
            return;
        }
        if self.map_text.draft.is_some() {
            self.info("Save or cancel the current map text first");
        } else {
            self.map_text.draft = Some(Label {
                id: 0,
                at,
                text: String::new(),
            });
        }
        self.map_text.reveal = true;
        self.dispatch(Action::OpenText);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::map_cards_tests::Temp;

    #[test]
    fn saved_annotations_reopen_and_edit_only_their_own_map() {
        let t = Temp::new("map-text");
        let first = t.0.join("studio/map-text/first.json");
        let second = t.0.join("studio/map-text/second.json");
        let at = [1.0, -2.0, 3.0];
        let mut text = MapText::default();
        text.sync(Some(first.clone()));
        text.draft = Some(Label {
            id: 0,
            at,
            text: "Tunnel entrance".into(),
        });
        text.save().unwrap();
        text.sync(Some(second.clone()));
        assert!(text.labels().is_empty());
        text.draft = Some(Label {
            id: 0,
            at,
            text: "Lookout".into(),
        });
        text.save().unwrap();

        let mut reopened = MapText::default();
        reopened.sync(Some(first.clone()));
        let saved = reopened.labels()[0].clone();
        assert_eq!(saved.at, at);
        assert_eq!(saved.text, "Tunnel entrance");
        reopened.draft = Some(Label {
            text: "West tunnel entrance".into(),
            ..saved
        });
        reopened.save().unwrap();
        assert_eq!(load(&first).unwrap()[0].text, "West tunnel entrance");
        assert_eq!(load(&second).unwrap()[0].text, "Lookout");
    }

    #[test]
    fn a_label_that_was_changed_or_deleted_comes_back() {
        let t = Temp::new("map-text-undo");
        let file = t.0.join("studio/map-text/undo.json");
        let mut text = MapText::default();
        text.sync(Some(file.clone()));
        text.draft = Some(Label { id: 0, at: [0.0; 3], text: "Gate".into() });
        text.save().unwrap();
        assert!(text.set_text(1, " ").is_err(), "a label has words");
        text.set_text(1, "East gate").unwrap();
        text.set_text(1, "East gate").unwrap();
        text.remove(1).unwrap();
        assert!(load(&file).unwrap().is_empty());
        assert_eq!(text.steps(true).collect::<Vec<_>>(), ["Delete a label", "Edit a label", "Add a label"]);
        text.step(true).unwrap();
        assert_eq!(load(&file).unwrap()[0].text, "East gate");
        text.step(true).unwrap();
        assert_eq!(load(&file).unwrap()[0].text, "Gate");
        assert_eq!(text.step(false).unwrap().as_deref(), Some("Edit a label"));
        assert_eq!(text.labels()[0].text, "East gate");
        // Another window's change is read, and is not undone from here.
        std::fs::write(&file, r#"[{"id":1,"at":[0.0,0.0,0.0],"text":"West gate"}]"#).unwrap();
        assert!(text.step(true).is_err());
        assert_eq!((text.labels()[0].text.as_str(), text.can_step()), ("West gate", (false, false)));
    }
}
