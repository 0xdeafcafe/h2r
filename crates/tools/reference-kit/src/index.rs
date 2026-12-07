//! The committed cards, read in path order, and the index over them
//! (docs/apps/studio/visual-bible.md, "The catalogue on disk"). The index
//! is a function of the card files' paths and bytes: two builds over the
//! same files are equal, and its revision is what a brief pins.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::card::Card;

/// One card file that read.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedCard {
    /// Relative to the cards' directory, `/` separated:
    /// `forerunner/forerunner-industrial-intake.card.json`.
    pub path: String,
    pub card: Card,
}

/// One card file that did not read as a card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LoadError {
    pub path: String,
    pub error: String,
}

/// The cards' directory, read: every `<faction>/<id>.card.json`, in path
/// order. `briefs/` holds frozen briefs and `encyclopedia/` the articles,
/// not cards, and are left out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loaded {
    pub cards: Vec<LoadedCard>,
    pub errors: Vec<LoadError>,
    /// Every card file's path and bytes, in path order: what the revision
    /// is taken over.
    files: Vec<(String, Vec<u8>)>,
}

/// Reads `dir`. A directory that is not there is no cards, not an error.
pub fn load(dir: &Path) -> std::io::Result<Loaded> {
    let mut out = Loaded::default();
    let read = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e),
    };
    let mut folders: Vec<_> = read
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n != "briefs" && n != "encyclopedia"))
        .collect();
    folders.sort();
    for folder in folders {
        let name = folder.file_name().and_then(|n| n.to_str()).unwrap_or("").to_owned();
        let mut files: Vec<_> = std::fs::read_dir(&folder)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(".card.json")))
            .collect();
        files.sort();
        for file in files {
            let leaf = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let path = format!("{name}/{leaf}");
            let bytes = std::fs::read(&file)?;
            match std::str::from_utf8(&bytes).map_err(|e| e.to_string()).and_then(Card::parse) {
                Ok(card) => out.cards.push(LoadedCard { path: path.clone(), card }),
                Err(error) => out.errors.push(LoadError { path: path.clone(), error }),
            }
            out.files.push((path, bytes));
        }
    }
    Ok(out)
}

impl Loaded {
    /// The card `id` names.
    pub fn card(&self, id: &str) -> Option<&LoadedCard> {
        self.cards.iter().find(|c| c.card.id == id)
    }

    /// SHA-256 over the card files in path order: each file's path, its
    /// length and its bytes. A file that does not read as a card is in it
    /// too, so fixing one moves the revision.
    pub fn revision(&self) -> String {
        let mut h = Sha256::new();
        for (path, bytes) in &self.files {
            h.update(path.as_bytes());
            h.update([0]);
            h.update(bytes.len().to_string().as_bytes());
            h.update([0]);
            h.update(bytes);
            h.update([0]);
        }
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }

    /// A loaded set from text, as [`load`] would read the files: for tests
    /// and callers that already hold the bytes. `files` is `(path, text)`.
    pub fn from_texts(files: &[(&str, &str)]) -> Loaded {
        let mut files: Vec<_> = files.to_vec();
        files.sort_by_key(|f| f.0);
        let mut out = Loaded::default();
        for (path, text) in files {
            match Card::parse(text) {
                Ok(card) => out.cards.push(LoadedCard { path: path.to_owned(), card }),
                Err(error) => out.errors.push(LoadError { path: path.to_owned(), error }),
            }
            out.files.push((path.to_owned(), text.as_bytes().to_vec()));
        }
        out
    }
}

/// One card in the index.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub id: String,
    pub path: String,
    pub kind: &'static str,
    pub faction: &'static str,
    pub state: &'static str,
    pub uses: Vec<String>,
}

/// Cards by faction, kind, state and binding, with the revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Index {
    pub revision: String,
    pub cards: Vec<Entry>,
    pub by_faction: BTreeMap<String, Vec<String>>,
    pub by_kind: BTreeMap<String, Vec<String>>,
    pub by_state: BTreeMap<String, Vec<String>>,
    pub by_binding: BTreeMap<String, Vec<String>>,
    pub unreadable: Vec<LoadError>,
}

impl Index {
    pub fn build(loaded: &Loaded) -> Index {
        let mut ix = Index {
            revision: loaded.revision(),
            cards: Vec::new(),
            by_faction: BTreeMap::new(),
            by_kind: BTreeMap::new(),
            by_state: BTreeMap::new(),
            by_binding: BTreeMap::new(),
            unreadable: loaded.errors.clone(),
        };
        for lc in &loaded.cards {
            let c = &lc.card;
            let id = c.id.clone();
            ix.by_faction.entry(c.faction.id().into()).or_default().push(id.clone());
            ix.by_kind.entry(c.kind.id().into()).or_default().push(id.clone());
            ix.by_state.entry(c.state.id().into()).or_default().push(id.clone());
            for material in c.bindings.values() {
                let list = ix.by_binding.entry(material.clone()).or_default();
                if !list.contains(&id) {
                    list.push(id.clone());
                }
            }
            ix.cards.push(Entry {
                id,
                path: lc.path.clone(),
                kind: c.kind.id(),
                faction: c.faction.id(),
                state: c.state.id(),
                uses: c.applies_to.uses.clone(),
            });
        }
        ix
    }

    /// The index as the text `<data>/reference/index.json` holds.
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).expect("an index is plain data");
        text.push('\n');
        text
    }
}
