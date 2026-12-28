//! The rows of the Game menu that are not commands of the catalogue: where
//! Play plays, how many bots there are and how well they play
//! (docs/apps/studio/native-menu.md, "Play on and Bots"). They are plain
//! data, so ick's own menu, the toolbar's boxes and the system's bar have the
//! same ones.

use boot::editor_bots::Difficulty;
use dear_imgui_rs::Ui;

use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::MenuRow;

/// What a row does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui) enum Does {
    PlayHere,
    /// The device by this id.
    PlayOn(String),
    Join,
    Link,
    Bots(u8),
    Skill(Difficulty),
}

/// A row: its words, and how it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui) struct Choice {
    pub id: String,
    pub words: String,
    pub does: Does,
    pub says: String,
    pub note: String,
    pub icon: Option<Icon>,
    /// Whether it is the one of its list, for a list that has one.
    pub on: Option<bool>,
    pub off: Option<String>,
}

impl Choice {
    pub fn new(id: impl Into<String>, words: impl Into<String>, does: Does) -> Self {
        let (says, note) = Default::default();
        Self { id: id.into(), words: words.into(), does, says, note, icon: None, on: None, off: None }
    }

    pub fn says(self, says: impl Into<String>) -> Self {
        Self { says: says.into(), ..self }
    }

    pub fn note(self, note: impl Into<String>) -> Self {
        Self { note: note.into(), ..self }
    }

    pub fn icon(self, icon: Icon) -> Self {
        Self { icon: Some(icon), ..self }
    }

    pub fn radio(self, on: bool) -> Self {
        Self { on: Some(on), ..self }
    }

    pub fn off(self, why: Option<&str>) -> Self {
        Self { off: why.map(str::to_owned), ..self }
    }

    /// Its words where a row has no place for a note at its end.
    pub fn title(&self) -> String {
        match self.note.as_str() {
            "" => self.words.clone(),
            note => format!("{} ({})", self.words, note.to_lowercase()),
        }
    }
}

/// Draws `choices` as rows of a menu that is open. The one that was picked.
pub(in crate::ui) fn rows(ui: &Ui, choices: &[Choice]) -> Option<Does> {
    let mut picked = None;
    for c in choices {
        let mut row = MenuRow::new(&c.id, &c.words).does(&c.says).note(&c.note).off(c.off.as_deref());
        if let Some(icon) = c.icon {
            row = row.icon(icon);
        }
        if let Some(on) = c.on {
            row = row.radio(on);
        }
        if row.show(ui) {
            picked = Some(c.does.clone());
        }
    }
    picked
}

/// Every row of the two submenus as they are now, for the system's bar.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::ui) struct Live {
    /// The places, and the ways to more.
    pub play_on: [Vec<Choice>; 2],
    /// How many bots, and how well they play.
    pub bots: [Vec<Choice>; 2],
}

impl Live {
    /// Every row, in the order of the menu: a row's place here is its
    /// `Entry::Live`.
    pub fn all(&self) -> impl Iterator<Item = &Choice> {
        self.play_on.iter().chain(&self.bots).flatten()
    }

    /// Whether `other` has the same rows, so that the menu need not be made
    /// again to show it.
    pub fn same_rows(&self, other: &Self) -> bool {
        self.all().map(|c| &c.id).eq(other.all().map(|c| &c.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(id: &str) -> Choice {
        Choice::new(id, "Living room", Does::PlayOn(id.into()))
    }

    #[test]
    fn a_row_says_its_note_where_there_is_only_a_title() {
        assert_eq!(place("tv").title(), "Living room");
        assert_eq!(place("tv").note("Ready").title(), "Living room (ready)");
    }

    #[test]
    fn a_menu_is_made_again_for_other_rows_and_not_for_other_states() {
        let of = |rows: Vec<Choice>| Live { play_on: [rows, Vec::new()], ..Live::default() };
        let was = of(vec![place("tv").radio(false)]);
        assert!(was.same_rows(&of(vec![place("tv").radio(true).note("Asleep")])));
        assert!(!was.same_rows(&of(vec![place("tv"), place("quest")])));
        assert!(!was.same_rows(&Live::default()));
    }
}
