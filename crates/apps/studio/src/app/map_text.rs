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

#[derive(Default)]
pub struct MapText {
    file: Option<PathBuf>,
    world_rev: Option<u64>,
    labels: Vec<Label>,
    pub draft: Option<Label>,
    pub reveal: bool,
    pub error: Option<String>,
    pub rev: u64,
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
            rev: self.rev.wrapping_add(1),
            ..Self::default()
        };
        match self.file.as_deref().map(load) {
            Some(Ok(labels)) => self.labels = labels,
            Some(Err(error)) => self.error = Some(error),
            None => {}
        }
    }

    pub fn save(&mut self) -> Result<(), String> {
        let Some(mut label) = self.draft.clone() else {
            return Ok(());
        };
        label.text = label.text.trim().to_owned();
        if label.text.is_empty() || !label.at.into_iter().all(f32::is_finite) {
            return Err("Enter text for a point on the map".into());
        }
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
        let mut labels = load(file)?;
        if labels != self.labels {
            self.labels = labels;
            self.rev = self.rev.wrapping_add(1);
            return Err(
                "Map text changed on disk. Review the current labels before saving.".into(),
            );
        }
        if label.id == 0 {
            label.id = labels
                .iter()
                .map(|old| old.id)
                .max()
                .unwrap_or(0)
                .checked_add(1)
                .ok_or("No more map text identifiers")?;
            labels.push(label);
        } else {
            let old = labels
                .iter_mut()
                .find(|old| old.id == label.id)
                .ok_or("That label no longer exists")?;
            *old = label;
        }
        let rows: Vec<_> = labels
            .iter()
            .map(|l| json!({"id": l.id, "at": l.at, "text": l.text}))
            .collect();
        let bytes = serde_json::to_vec_pretty(&rows).map_err(|why| why.to_string())?;
        content::store::write_atomic(file, &bytes)
            .map_err(|why| format!("{}: {why}", file.display()))?;
        self.labels = labels;
        self.draft = None;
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

impl App {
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
            let hash = content_hash::Sha256::of(key.to_string().as_bytes());
            Some(
                self.data_root()
                    .join("studio/map-text")
                    .join(format!("{hash}.json")),
            )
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
}
