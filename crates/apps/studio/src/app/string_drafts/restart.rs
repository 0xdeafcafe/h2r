//! The Strings draft record shared by native and browser restart.

use content_hash::Sha256;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{DraftKey, STEPS, Step, StringDrafts};

const VERSION: u64 = 1;

#[derive(Deserialize, Serialize)]
struct Entry {
    key: DraftKey,
    text: String,
    at: u64,
}

#[derive(Deserialize, Serialize)]
pub(in crate::app) struct KeptDrafts {
    entries: Vec<Entry>,
    undo: Vec<Step>,
    redo: Vec<Step>,
}

impl KeptDrafts {
    pub(in crate::app) fn read(record: &Value) -> Result<Self, String> {
        if record["version"].as_u64() != Some(VERSION) {
            return Err("unsupported Strings draft record version".into());
        }
        let payload = &record["payload"];
        let checksum = Sha256::of(payload.to_string().as_bytes()).to_string();
        if record["checksum"].as_str() != Some(checksum.as_str()) {
            return Err("Strings draft record checksum does not match".into());
        }
        let kept: Self = serde_json::from_value(payload.clone()).map_err(|why| why.to_string())?;
        if kept
            .entries
            .windows(2)
            .any(|pair| pair[0].key >= pair[1].key)
        {
            return Err("Strings draft record has duplicate or unordered keys".into());
        }
        if kept.undo.len() + kept.redo.len() > STEPS
            || kept
                .undo
                .iter()
                .chain(&kept.redo)
                .any(|step| step.changes.is_empty())
        {
            return Err("Strings draft record has invalid undo steps".into());
        }
        Ok(kept)
    }

    pub(in crate::app) fn entries(&self) -> impl Iterator<Item = (&DraftKey, &str, u64)> {
        self.entries
            .iter()
            .map(|entry| (&entry.key, entry.text.as_str(), entry.at))
    }

    /// Apply after validation. The first edit after restart begins a new
    /// typing step, just as when the text field loses focus.
    pub(in crate::app) fn install(self, drafts: &mut StringDrafts) -> Result<usize, String> {
        if drafts.has_restart_data() {
            return Err("Strings were edited while the record was opening".into());
        }
        for Entry { key, text, at } in self.entries {
            drafts.stamps.insert(key.clone(), at);
            drafts.drafts.insert(key, text);
        }
        drafts.undo = self.undo;
        drafts.redo = self.redo;
        drafts.typing = None;
        drafts.wrote();
        Ok(drafts.len())
    }
}

impl StringDrafts {
    fn has_restart_data(&self) -> bool {
        !self.is_empty() || self.can_step() != (false, false)
    }

    pub(crate) fn restart_record(&self) -> Option<Value> {
        if !self.has_restart_data() {
            return None;
        }
        let payload = serde_json::to_value(KeptDrafts {
            entries: self
                .drafts
                .iter()
                .map(|(key, text)| Entry {
                    key: key.clone(),
                    text: text.clone(),
                    at: self.changed_at(key).unwrap_or_default(),
                })
                .collect(),
            undo: self.undo.clone(),
            redo: self.redo.clone(),
        })
        .expect("Strings draft records contain only JSON data");
        let checksum = Sha256::of(payload.to_string().as_bytes()).to_string();
        Some(json!({ "version": VERSION, "checksum": checksum, "payload": payload }))
    }

    pub(crate) fn restore_record(&mut self, record: &Value) -> Result<usize, String> {
        KeptDrafts::read(record)?.install(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_strings_and_both_stacks_through_ten_restarts() {
        let key = DraftKey {
            map: "lockout".into(),
            language: "en".into(),
            id: "0x08000001".into(),
            package: "scratch".into(),
        };
        let mut original = StringDrafts::default();
        original.typed(&key, Some("One".into()), "Base", "Title");
        original.seal();
        original.typed(&key, Some("Two".into()), "Base", "Title");
        original.step(true).unwrap();
        let record = original.restart_record().unwrap();
        for _ in 0..10 {
            let saved = serde_json::to_vec(&original.restart_record().unwrap()).unwrap();
            let mut restored = StringDrafts::default();
            assert_eq!(
                restored.restore_record(&serde_json::from_slice(&saved).unwrap()),
                Ok(1)
            );
            assert_eq!(restored.restart_record(), Some(record.clone()));
            original = restored;
        }
        assert_eq!(original.get(&key), Some("One"));
        assert_eq!(original.step(false).as_deref(), Some("Edit Title"));
        assert_eq!(original.get(&key), Some("Two"));
        assert_eq!(original.step(true).as_deref(), Some("Edit Title"));
        assert_eq!(original.get(&key), Some("One"));
        assert_eq!(original.step(true).as_deref(), Some("Edit Title"));
        assert_eq!(original.get(&key), None);
    }

    #[test]
    fn rejects_damaged_and_unknown_draft_records_without_mutating_the_editor() {
        let key = DraftKey {
            map: "lockout".into(),
            language: "en".into(),
            id: "0x08000001".into(),
            package: "scratch".into(),
        };
        let mut drafts = StringDrafts::default();
        drafts.set(key.clone(), "Draft".into());
        let record = drafts.restart_record().unwrap();
        let mut target = StringDrafts::default();
        let mut unknown = record.clone();
        unknown["version"] = json!(2);
        assert!(target.restore_record(&unknown).is_err());
        let mut damaged = record;
        damaged["payload"]["entries"][0]["text"] = json!("Damaged");
        assert!(target.restore_record(&damaged).is_err());
        assert!(target.is_empty());
        assert_eq!(target.can_step(), (false, false));
    }
}
