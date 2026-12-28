//! Notes on a package that an assistant keeps from one conversation to the
//! next (docs/apps/studio/agent-api/studio-tools.md, "Notes"): names, the
//! style, what the owner turned down. The owner reads and edits them on the
//! package's page. They are this person's own, in
//! `<data>/studio/assistant-notes.json`: a package never holds one, so none
//! is shared with it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::assistants::Assistants;

pub(super) const FILE: &str = "assistant-notes.json";
/// Notes one package can have. An assistant reads them all as it starts.
pub(crate) const MOST: usize = 40;
/// Letters of one.
pub(crate) const LETTERS: usize = 240;

/// Who wrote a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum By {
    Owner,
    Assistant,
}

impl By {
    pub(crate) fn word(self) -> &'static str {
        match self {
            By::Owner => "owner",
            By::Assistant => "assistant",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Note {
    /// Its own number: no other note gets it, not even once it is gone.
    pub id: u32,
    pub by: By,
    pub text: String,
}

/// The notes of every package.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Notes {
    given: u32,
    of: BTreeMap<String, Vec<Note>>,
}

/// A change of a package's notes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum NoteEdit {
    Add(String),
    Set(u32, String),
    Remove(u32),
}

/// What a change did to one note.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Noted {
    pub id: u32,
    pub was: Option<String>,
    pub now: Option<String>,
}

/// `text` as a note keeps it: one line.
fn kept(text: &str) -> Result<String, String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let letters = text.chars().count();
    match letters {
        0 => Err("a note has words in it: do remove takes one away".into()),
        n if n > LETTERS => Err(format!("a note is at most {LETTERS} letters, and this is {n}: say it shorter")),
        _ => Ok(text),
    }
}

impl Notes {
    /// Makes `edits` as `by`, all of them or none. The first refused, by its
    /// place in the list, and why.
    fn edit(&mut self, package: &str, by: By, edits: &[NoteEdit]) -> Result<Vec<Noted>, (usize, String)> {
        let mut new = self.clone();
        let done = edits.iter().enumerate().map(|(at, edit)| new.one(package, by, edit).map_err(|why| (at, why))).collect::<Result<Vec<_>, _>>()?;
        new.of.retain(|_, notes| !notes.is_empty());
        *self = new;
        Ok(done)
    }

    fn one(&mut self, package: &str, by: By, edit: &NoteEdit) -> Result<Noted, String> {
        let notes = self.of.entry(package.to_owned()).or_default();
        let find = |notes: &[Note], id: u32| {
            let at = notes.iter().position(|note| note.id == id).ok_or_else(|| format!("no note:{id} on this package: read notes answers them"))?;
            // What the owner said stands until they say otherwise.
            match notes[at].by == By::Owner && by == By::Assistant {
                true => Err("that note is the owner's own: only they change it, on the package's page. Add one of yours beside it".to_owned()),
                false => Ok(at),
            }
        };
        Ok(match edit {
            NoteEdit::Add(text) => {
                let text = kept(text)?;
                if let Some(there) = notes.iter().find(|note| note.text == text) {
                    return Ok(Noted { id: there.id, was: Some(text.clone()), now: Some(text) });
                }
                if notes.len() >= MOST {
                    return Err(format!("a package has at most {MOST} notes: remove one that no longer matters first"));
                }
                self.given += 1;
                let id = self.given;
                notes.push(Note { id, by, text: text.clone() });
                Noted { id, was: None, now: Some(text) }
            }
            NoteEdit::Set(id, text) => {
                let (at, text) = (find(notes, *id)?, kept(text)?);
                // One the owner has put right is theirs from then on.
                notes[at].by = by;
                let was = std::mem::replace(&mut notes[at].text, text.clone());
                Noted { id: *id, was: Some(was), now: Some(text) }
            }
            NoteEdit::Remove(id) => {
                let at = find(notes, *id)?;
                Noted { id: *id, was: Some(notes.remove(at).text), now: None }
            }
        })
    }
}

impl Assistants {
    /// The notes on `package`, the oldest first.
    pub(crate) fn notes(&self, package: &str) -> &[Note] {
        self.notes.now().of.get(package).map_or(&[], Vec::as_slice)
    }

    /// Restore a local edit only over exactly the notes it left. Keep the
    /// sequence number so an old reference cannot name a different note.
    pub(crate) fn undo_notes(&mut self, package: &str, before: &[Note], after: &[Note]) -> Result<(), &'static str> {
        self.notes.change(|notes| {
            if notes.of.get(package).map_or(&[][..], Vec::as_slice) != after {
                return Err("The notes changed in another window. Read them again before editing.");
            }
            if before.is_empty() {
                notes.of.remove(package);
            } else {
                notes.of.insert(package.to_owned(), before.to_vec());
            }
            Ok(())
        }).map_err(|_| "Studio could not save the notes. Check that the data folder is writable.")?
    }

    /// What `edits` would do. Nothing is changed.
    pub(crate) fn try_notes(&self, package: &str, by: By, edits: &[NoteEdit]) -> Result<Vec<Noted>, (usize, String)> {
        self.notes.now().clone().edit(package, by, edits)
    }

    /// Makes `edits` as `by`, all of them or none, over what another window
    /// may have written meanwhile.
    pub(crate) fn change_notes(&mut self, package: &str, by: By, edits: &[NoteEdit]) -> Result<Vec<Noted>, (usize, String)> {
        self.notes.change(|notes| notes.edit(package, by, edits)).map_err(|e| (0, format!("the notes were not kept: {e}")))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(notes: &[Note]) -> Vec<(u32, By, &str)> {
        notes.iter().map(|note| (note.id, note.by, note.text.as_str())).collect()
    }

    #[test]
    fn an_assistant_writes_its_own_notes_and_leaves_the_owners() {
        let dir = tempfile::tempdir().unwrap();
        let mut one = Assistants::at(dir.path());
        one.change_notes("mine", By::Owner, &[NoteEdit::Add("Night, never day".into())]).unwrap();
        one.change_notes("mine", By::Assistant, &[NoteEdit::Add("The  base is\ncalled Alpha".into())]).unwrap();
        assert_eq!(text(one.notes("mine")), [(1, By::Owner, "Night, never day"), (2, By::Assistant, "The base is called Alpha")]);
        for edit in [NoteEdit::Set(1, "Day".into()), NoteEdit::Remove(1)] {
            assert!(one.change_notes("mine", By::Assistant, &[NoteEdit::Remove(2), edit]).unwrap_err().1.contains("owner's own"));
        }
        assert_eq!(one.notes("mine").len(), 2, "all of a change or none of it");
        // The owner puts one right, and it is theirs.
        one.change_notes("mine", By::Owner, &[NoteEdit::Set(2, "The base is called Beta".into())]).unwrap();
        assert_eq!(one.notes("mine")[1].by, By::Owner);
        // They are there for the next Studio, and of that package alone.
        let two = Assistants::at(dir.path());
        assert_eq!(two.notes("mine"), one.notes("mine"));
        assert!(two.notes("other").is_empty());
    }

    #[test]
    fn a_note_is_short_and_there_are_not_many() {
        let mut one = Assistants::default();
        let mut add = |text: &str| one.change_notes("mine", By::Assistant, &[NoteEdit::Add(text.into())]);
        assert!(add("  ").is_err());
        assert!(add(&"x".repeat(LETTERS + 1)).unwrap_err().1.contains("at most 240"));
        for n in 0..MOST {
            add(&format!("note {n}")).unwrap();
        }
        assert_eq!(add("note 3").unwrap()[0].was.as_deref(), Some("note 3"), "said once");
        assert!(add("one more").unwrap_err().1.contains("at most 40"));
        // A number is never another note's.
        one.change_notes("mine", By::Assistant, &[NoteEdit::Remove(40)]).unwrap();
        assert_eq!(one.change_notes("mine", By::Assistant, &[NoteEdit::Add("last".into())]).unwrap()[0].id, 41);
        assert!(one.try_notes("mine", By::Assistant, &[NoteEdit::Remove(41)]).is_ok());
        assert_eq!(one.notes("mine").len(), MOST, "trying changes nothing");
    }
}
