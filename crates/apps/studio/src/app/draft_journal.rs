//! Unsaved text that outlives a run that does not end
//! (docs/apps/studio/home.md, "Recover unsaved text"). A window run journals
//! every change of the string drafts to `<data>/studio/drafts.json`
//! (`StringDrafts::persist`), each with its map, package, language, key and
//! when it changed. The next run sets a journal it finds aside as a
//! timestamped file under `<data>/studio/recovered/` and Get Started lists
//! what those files hold, apart from the workspace restore: **Restore**
//! puts a draft back, **Discard** drops it, and either takes it out of its
//! file.
//!
//! Strings first: they are the drafts that live only in the app. Other
//! editors keep their own files or ask at exit.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::App;
use super::string_drafts::{DraftKey, StringDrafts};

/// The journal a window run writes, under `<data>/studio/`.
pub const JOURNAL: &str = "drafts.json";
/// Where the journals of runs that did not end are set aside.
pub const RECOVERED: &str = "recovered";

/// One draft a run that did not end left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recovered {
    pub key: DraftKey,
    pub text: String,
    /// When it last changed, in Unix seconds.
    pub at: u64,
    /// The set-aside journal it is in.
    pub file: PathBuf,
}

/// The journal's JSON: every draft with its key and when it changed.
pub fn json(drafts: &StringDrafts) -> Value {
    let all = super::string_drafts::DraftFilter::default();
    let strings: Vec<Value> = drafts
        .matching(&all)
        .into_iter()
        .map(|(key, text)| {
            json!({
                "map": key.map,
                "package": key.package,
                "language": key.language,
                "id": key.id,
                "text": text,
                "at": drafts.changed_at(&key).unwrap_or_default(),
            })
        })
        .collect();
    json!({ "strings": strings })
}

/// Write the journal atomically.
pub fn write(path: &Path, drafts: &StringDrafts) -> std::io::Result<()> {
    content::store::write_atomic(path, json(drafts).to_string().as_bytes())
}

/// The drafts a journal holds; none when it does not read.
pub fn read(path: &Path) -> Vec<(DraftKey, String, u64)> {
    let Some(v) = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else {
        return Vec::new();
    };
    v["strings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            let field = |k: &str| s[k].as_str().map(str::to_owned);
            let key = DraftKey { map: field("map")?, language: field("language")?, id: field("id")?, package: field("package")? };
            Some((key, field("text")?, s["at"].as_u64().unwrap_or_default()))
        })
        .collect()
}

/// Set the journal in `studio` aside: one with drafts moves to
/// `recovered/drafts-<newest change>.json`, an empty one goes.
pub fn set_aside(studio: &Path) -> std::io::Result<Option<PathBuf>> {
    let journal = studio.join(JOURNAL);
    if !journal.is_file() {
        return Ok(None);
    }
    let held = read(&journal);
    if held.is_empty() {
        std::fs::remove_file(&journal)?;
        return Ok(None);
    }
    let newest = held.iter().map(|(_, _, at)| *at).max().unwrap_or_default();
    let dir = studio.join(RECOVERED);
    std::fs::create_dir_all(&dir)?;
    let mut to = dir.join(format!("drafts-{newest}.json"));
    let mut n = 1;
    while to.exists() {
        to = dir.join(format!("drafts-{newest}-{n}.json"));
        n += 1;
    }
    std::fs::rename(&journal, &to)?;
    Ok(Some(to))
}

/// Every draft the set-aside journals hold, newest first.
pub fn list(studio: &Path) -> Vec<Recovered> {
    let mut out = Vec::new();
    let Ok(dir) = std::fs::read_dir(studio.join(RECOVERED)) else {
        return out;
    };
    for entry in dir.flatten() {
        let file = entry.path();
        if file.extension().is_none_or(|e| e != "json") {
            continue;
        }
        out.extend(read(&file).into_iter().map(|(key, text, at)| Recovered { key, text, at, file: file.clone() }));
    }
    out.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.key.cmp(&b.key)));
    out
}

/// Take `item` out of its file; the file goes with its last draft.
pub fn take(item: &Recovered) -> std::io::Result<()> {
    let mut left = StringDrafts::default();
    for (key, text, at) in read(&item.file) {
        if key != item.key {
            left.set_at(key, text, at);
        }
    }
    if left.is_empty() {
        return std::fs::remove_file(&item.file);
    }
    write(&item.file, &left)
}

impl App {
    /// A window run's start: a journal a run left is set aside for Get
    /// Started's recovery list, and this run's drafts are journaled from
    /// now on.
    pub fn start_draft_journal(&mut self) {
        let studio = self.data_root().join("studio");
        if let Err(why) = set_aside(&studio) {
            self.error(format!("Unsaved text from the last run was not set aside: {why}"));
        }
        self.string_drafts.recovered = list(&studio);
        self.string_drafts.journal = Some(studio.join(JOURNAL));
    }

    /// Put recovered draft `i` back among the drafts (keeping when it
    /// changed), or drop it with `restore` false. Either way it leaves its
    /// file. A draft held now for the same key is replaced.
    pub fn settle_recovered(&mut self, i: usize, restore: bool) -> Result<(), String> {
        let item = self.string_drafts.recovered.get(i).cloned().ok_or("no such recovered draft")?;
        take(&item).map_err(|e| format!("{}: {e}", item.file.display()))?;
        self.string_drafts.recovered.remove(i);
        if restore {
            self.string_drafts.set_at(item.key, item.text, item.at);
        }
        Ok(())
    }

    /// [`Self::settle_recovered`] for every recovered draft.
    pub fn settle_all_recovered(&mut self, restore: bool) -> Result<(), String> {
        while !self.string_drafts.recovered.is_empty() {
            self.settle_recovered(0, restore)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(map: &str, id: &str) -> DraftKey {
        DraftKey { map: map.into(), language: "en".into(), id: id.into(), package: "scratch".into() }
    }

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("h2s-journal-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn every_change_is_journaled_with_its_key_and_time() {
        let studio = temp("write");
        let path = studio.join(JOURNAL);
        let mut drafts = StringDrafts::default();
        drafts.journal = Some(path.clone());
        drafts.set_at(key("lockout", "0x08000001"), "LockoutTest".into(), 100);
        drafts.set_at(key("lockout", "0x08000002"), "Other".into(), 200);
        assert_eq!(
            read(&path),
            [
                (key("lockout", "0x08000001"), "LockoutTest".to_owned(), 100),
                (key("lockout", "0x08000002"), "Other".to_owned(), 200),
            ]
        );
        // A remove and a discard are journaled too.
        drafts.remove(&key("lockout", "0x08000002"));
        assert_eq!(read(&path).len(), 1);
        drafts.discard(&Default::default());
        assert!(read(&path).is_empty());
        let _ = std::fs::remove_dir_all(&studio);
    }

    #[test]
    fn a_run_that_did_not_end_leaves_its_drafts_to_restore_or_discard() {
        let data = temp("recover");
        let studio = data.join("studio");
        // The run that crashed: two drafts journaled, never saved.
        let mut crashed = App::new();
        crashed.set_data_root(data.clone());
        crashed.start_draft_journal();
        crashed.string_drafts.set_at(key("lockout", "0x08000001"), "LockoutTest".into(), 100);
        crashed.string_drafts.set_at(key("ascension", "0x08000001"), "Up".into(), 200);
        drop(crashed);
        // The next run sets the journal aside and lists the drafts, newest
        // first, apart from its own (none yet).
        let mut next = App::new();
        next.set_data_root(data.clone());
        next.start_draft_journal();
        assert!(next.string_drafts.is_empty());
        let listed: Vec<(&str, u64)> = next.string_drafts.recovered.iter().map(|r| (r.key.map.as_str(), r.at)).collect();
        assert_eq!(listed, [("ascension", 200), ("lockout", 100)]);
        assert!(studio.join(RECOVERED).join("drafts-200.json").is_file());
        assert!(!studio.join(JOURNAL).exists(), "this run journals afresh");
        // Restore puts the newest back with its time; Discard drops the other.
        next.settle_recovered(0, true).unwrap();
        assert_eq!(next.string_drafts.get(&key("ascension", "0x08000001")), Some("Up"));
        assert_eq!(next.string_drafts.changed_at(&key("ascension", "0x08000001")), Some(200));
        assert_eq!(read(&studio.join(JOURNAL)).len(), 1, "the restored draft is journaled again");
        next.settle_recovered(0, false).unwrap();
        assert!(next.string_drafts.recovered.is_empty());
        assert!(next.string_drafts.get(&key("lockout", "0x08000001")).is_none());
        assert!(!studio.join(RECOVERED).join("drafts-200.json").exists(), "the file goes with its last draft");
        // A third run finds the restored draft, still unsaved, to recover.
        let mut third = App::new();
        third.set_data_root(data.clone());
        third.start_draft_journal();
        assert_eq!(third.string_drafts.recovered.len(), 1);
        third.settle_all_recovered(false).unwrap();
        assert!(list(&studio).is_empty());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn an_empty_journal_is_removed_not_set_aside() {
        let studio = temp("empty");
        write(&studio.join(JOURNAL), &StringDrafts::default()).unwrap();
        assert_eq!(set_aside(&studio).unwrap(), None);
        assert!(!studio.join(JOURNAL).exists());
        assert!(list(&studio).is_empty());
        let _ = std::fs::remove_dir_all(&studio);
    }
}
