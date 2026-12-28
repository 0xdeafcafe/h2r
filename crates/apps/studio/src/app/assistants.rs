//! What the owner has said of how assistants work here
//! (docs/apps/studio/agent-api/studio-tools.md): whether they edit the open
//! level or a copy of it. It is the person's own, in `<data>/studio`, and in
//! no package.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::assistant_notes::{self, Notes};
use super::kept::Kept;

const CHOICES: &str = "assistants.json";

/// Where an assistant's `change` goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WorksIn {
    /// The level that is open, where the owner sees it happen.
    #[default]
    Live,
    /// A copy of its own: what it made comes back as one change set.
    Copy,
}

impl WorksIn {
    pub(crate) fn word(self) -> &'static str {
        match self {
            WorksIn::Live => "live",
            WorksIn::Copy => "copy",
        }
    }

    pub(crate) fn parse(word: &str) -> Option<Self> {
        [WorksIn::Live, WorksIn::Copy].into_iter().find(|to| to.word() == word)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Choices {
    works_in: WorksIn,
}

pub(crate) struct Assistants {
    choices: Kept<Choices>,
    pub(super) notes: Kept<Notes>,
}

impl Default for Assistants {
    fn default() -> Self {
        Self { choices: Kept::named(CHOICES), notes: Kept::named(assistant_notes::FILE) }
    }
}

impl Assistants {
    pub(super) fn at(root: &Path) -> Self {
        Self { choices: Kept::at(root, CHOICES), notes: Kept::at(root, assistant_notes::FILE) }
    }

    pub(crate) fn works_in(&self) -> WorksIn {
        self.choices.now().works_in
    }

    pub(crate) fn set_works_in(&mut self, to: WorksIn) -> io::Result<()> {
        self.choices.change(|choices| choices.works_in = to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_is_there_for_the_next_studio() {
        let dir = tempfile::tempdir().unwrap();
        let mut one = Assistants::at(dir.path());
        assert_eq!(one.works_in(), WorksIn::Live, "edits are seen as they are made until the owner says otherwise");
        one.set_works_in(WorksIn::Copy).unwrap();
        assert_eq!(Assistants::at(dir.path()).works_in(), WorksIn::Copy);
        for to in [WorksIn::Live, WorksIn::Copy] {
            assert_eq!(WorksIn::parse(to.word()), Some(to));
        }
        assert_eq!(WorksIn::parse("both"), None);
    }
}
