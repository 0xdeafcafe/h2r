//! Change sets: what an assistant made in a copy of its own, for the owner
//! to take (docs/apps/studio/agent-api/studio-tools.md, "A copy of its own").
//! A set holds the edits as `change` takes them, each with what it was made
//! over, so that what the owner has changed since is found field by field
//! (`api::tools::bring`). The Review panel shows one, and only its Accept
//! makes the edits.
//!
//! A set is a file of this machine, `<data>/studio/change-sets/<id>.json`:
//! nothing of it goes into a package.

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::App;

/// A list an edit depends on, as it was when the edit was made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Stood {
    /// `vehicles`, `squads`, or a list of the tag by its path.
    pub list: String,
    pub count: usize,
    /// What the one that is edited is called: another by that number is
    /// another thing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// One edit of a set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Entry {
    /// As `change` takes it, with the value itself where it reckoned one.
    pub edit: Value,
    pub was: Value,
    pub now: Value,
    #[serde(default)]
    pub stood: Vec<Stood>,
    /// A mark of all that a removal takes away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<String>,
    /// The id of what it added, in the copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<String>,
    /// The owner takes it over their own newer edit.
    #[serde(default)]
    pub take: bool,
    /// The owner leaves it out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub out: bool,
}

/// The edits of one copy, offered as one piece of work.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct ChangeSet {
    /// The copy's id, and the set's.
    pub id: String,
    pub title: String,
    /// The level it was made in.
    pub level: String,
    /// The package saves went to then.
    pub package: String,
    pub entries: Vec<Entry>,
    /// Steps made in the copy past `change`, which a set does not hold.
    #[serde(default)]
    pub left_out: usize,
}

/// How an edit of a set stands against the owner's level.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Stands {
    /// Nobody has touched it since.
    Fits,
    /// The owner's says that already.
    Same,
    /// The owner changed the same field, to `Fit::yours`.
    Clash,
    /// The list it is in has changed, so what it names may be another thing.
    Moved(String),
    /// Studio refuses it now.
    Refused(String),
    /// The owner left it out.
    Out,
}

impl Stands {
    pub(crate) fn word(&self) -> &'static str {
        match self {
            Stands::Fits => "fits",
            Stands::Same => "same",
            Stands::Clash => "clash",
            Stands::Moved(_) => "moved",
            Stands::Refused(_) => "refused",
            Stands::Out => "left_out",
        }
    }
}

/// One edit of a set beside the owner's level.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fit {
    pub id: String,
    pub path: String,
    /// The verb, where it is not setting a value.
    pub verb: Option<String>,
    pub was: Value,
    pub now: Value,
    /// What the owner's says, where that is not `was`.
    pub yours: Option<Value>,
    pub stands: Stands,
    pub take: bool,
}

impl Fit {
    /// Whether Accept makes it.
    pub(crate) fn goes(&self) -> bool {
        match self.stands {
            Stands::Fits => true,
            Stands::Clash => self.take,
            Stands::Same | Stands::Moved(_) | Stands::Refused(_) | Stands::Out => false,
        }
    }
}

/// How a set stands, in one line.
pub(crate) fn summary(fits: &[Fit]) -> String {
    let count = |word: &str| fits.iter().filter(|fit| fit.stands.word() == word).count();
    let mut parts = vec![format!("{} of {} edits fit", count("fits"), fits.len())];
    for (word, says) in [
        ("clash", "changed by you since"),
        ("moved", "in a list that has changed"),
        ("refused", "that cannot be made now"),
        ("same", "you have already"),
        ("left_out", "you left out"),
    ] {
        match count(word) {
            0 => {}
            n => parts.push(format!("{n} {says}")),
        }
    }
    parts.join(", ")
}

/// A value on one line, for a person.
pub(crate) fn in_words(value: &Value) -> String {
    let text = match value {
        Value::Null => "nothing".to_owned(),
        Value::String(text) => text.clone(),
        Value::Array(all) => all.iter().map(in_words).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    };
    match text.char_indices().nth(120) {
        Some((at, _)) => format!("{}...", &text[..at]),
        None => text,
    }
}

/// The comparison the panel drew last, kept until something is edited.
#[derive(Default)]
pub(crate) struct Compared {
    key: String,
    told: Option<Result<Arc<Vec<Fit>>, String>>,
}

impl App {
    fn change_set_file(&self, id: &str) -> Result<PathBuf, String> {
        // An id is a name of ours: it cannot leave the folder.
        if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err(format!("target: {id:?} is not the id of a change set"));
        }
        Ok(self.data_root().join("studio").join("change-sets").join(format!("{id}.json")))
    }

    /// The change set `id`.
    pub(crate) fn change_set(&self, id: &str) -> Result<ChangeSet, String> {
        let file = self.change_set_file(id)?;
        let data = std::fs::read(&file).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => format!("target: no change set {id:?}"),
            _ => format!("{}: {e}", file.display()),
        })?;
        serde_json::from_slice(&data).map_err(|e| format!("{}: {e}", file.display()))
    }

    pub(crate) fn keep_change_set(&self, set: &ChangeSet) -> Result<(), String> {
        let file = self.change_set_file(&set.id)?;
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(file.parent().expect("a file in the data folder"))?;
            content::store::write_atomic(&file, &serde_json::to_vec_pretty(set)?)
        };
        write().map_err(|e| format!("{}: {e}", file.display()))
    }

    /// Whether the owner takes edit `row` of set `id` over their own.
    pub(crate) fn change_set_take(&mut self, id: &str, row: usize, take: bool) -> Result<(), String> {
        let mut set = self.change_set(id)?;
        let there = set.entries.len();
        let entry = set.entries.get_mut(row).ok_or_else(|| format!("row {row}: the set has {there}, from 0"))?;
        entry.take = take;
        self.keep_change_set(&set)?;
        self.compared = Compared::default();
        Ok(())
    }

    /// Whether the owner leaves the edits `rows` of set `id` out.
    pub(crate) fn change_set_leave_out(&mut self, id: &str, rows: &[usize], out: bool) -> Result<(), String> {
        let mut set = self.change_set(id)?;
        for row in rows {
            set.entries.get_mut(*row).ok_or_else(|| format!("row {row}: the set has fewer"))?.out = out;
        }
        self.keep_change_set(&set)?;
        self.compared = Compared::default();
        Ok(())
    }

    /// What the edits a comparison was made over were, without comparing.
    fn compared_key(&self, id: &str) -> String {
        format!(
            "{id} {:?} {:?} {} {} {}",
            self.loaded_map(),
            self.session.step_serial(),
            self.tags.undo_steps().last().map_or(0, |(_, serial)| *serial),
            self.string_drafts.steps(true).count(),
            self.string_drafts.revision(),
        )
    }

    /// How set `id` stands against the open level. The panel asks every
    /// frame: it is compared again once something was edited.
    pub(crate) fn change_set_fits(&mut self, id: &str) -> Result<Arc<Vec<Fit>>, String> {
        let key = self.compared_key(id);
        if self.compared.key == key
            && let Some(told) = &self.compared.told
        {
            return told.clone();
        }
        let told = self.change_set(id).and_then(|set| crate::api::bring::compare(self, &set)).map(Arc::new);
        self.compared = Compared { key: self.compared_key(id), told: Some(told.clone()) };
        told
    }

    /// The owner's Accept of set `id`: the edits that fit, and the clashes
    /// they took, as one step of Undo. What was done, as one line.
    pub(super) fn change_set_accept(&mut self, id: &str) -> Result<String, String> {
        let set = self.change_set(id)?;
        self.past_before("Before what the assistant made");
        let fits = crate::api::bring::bring(self, &set)?;
        self.compared = Compared::default();
        let made = fits.iter().filter(|fit| fit.goes()).count();
        Ok(match fits.len() - made {
            0 => format!("{made} edits are made, not saved yet"),
            left => format!("{made} edits are made, not saved yet; {left} left as yours are"),
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::play::testing::Temp;

    fn fit(stands: Stands, take: bool) -> Fit {
        Fit { id: "vehicles[0]".into(), path: "scale".into(), verb: None, was: json!(1), now: json!(2), yours: None, stands, take }
    }

    #[test]
    fn only_what_fits_or_was_taken_goes() {
        let fits = [fit(Stands::Fits, false), fit(Stands::Clash, false), fit(Stands::Clash, true), fit(Stands::Moved(String::new()), true), fit(Stands::Same, true)];
        assert_eq!(fits.iter().map(Fit::goes).collect::<Vec<_>>(), [true, false, true, false, false]);
        assert_eq!(summary(&fits), "1 of 5 edits fit, 2 changed by you since, 1 in a list that has changed, 1 you have already");
    }

    #[test]
    fn a_set_is_kept_in_the_data_folder_and_nowhere_else() {
        let t = Temp::new("change-sets");
        let mut app = App::new();
        app.set_data_root(t.0.clone());
        let entry = Entry { edit: json!({"id": "vehicles[0]"}), was: json!(1), now: json!(2), stood: Vec::new(), held: None, added: None, take: false, out: false };
        let set = ChangeSet { id: "a1".into(), title: "Heavier".into(), level: "example".into(), package: "mine".into(), entries: vec![entry], left_out: 0 };
        app.keep_change_set(&set).unwrap();
        assert_eq!(app.change_set("a1").unwrap(), set);
        app.change_set_take("a1", 0, true).unwrap();
        assert!(app.change_set("a1").unwrap().entries[0].take);
        assert!(app.change_set_take("a1", 1, true).is_err());
        assert!(app.change_set("a2").unwrap_err().contains("no change set"));
        for bad in ["", "../a1", "a/b"] {
            assert!(app.change_set(bad).unwrap_err().contains("is not the id"), "{bad}");
        }
    }
}
