//! A document with the text it was read from.

use crate::Cinematic;

/// A `.cine.yaml` that is open. A document nobody changed is saved as the
/// text it came from, with whatever comments and layout a person gave it.
#[derive(Clone, Debug)]
pub struct File {
    text: String,
    was: Cinematic,
}

impl File {
    /// Reads a document. Its text says why when it can't.
    pub fn open(text: &str) -> Result<Self, String> {
        Ok(Self {
            text: text.to_owned(),
            was: Cinematic::parse(text)?,
        })
    }

    /// The document as the file has it.
    pub fn doc(&self) -> &Cinematic {
        &self.was
    }

    /// Whether saving `doc` would change the file.
    pub fn is_changed(&self, doc: &Cinematic) -> bool {
        *doc != self.was
    }

    /// The text to write for `doc`, which this file then holds. The same
    /// text it had, when `doc` is what it says.
    pub fn save(&mut self, doc: &Cinematic) -> Result<&str, String> {
        if self.is_changed(doc) {
            doc.check()?;
            self.text = doc.to_yaml();
            self.was = doc.clone();
        }
        Ok(&self.text)
    }
}
