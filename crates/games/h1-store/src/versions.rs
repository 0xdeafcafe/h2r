//! The converters an import runs, each with a version of its own.
//!
//! A store records them as one text, `26.68.53`: the assets', the objects'
//! and the level's. A text of any other shape is one version all three
//! share. What a converter made is kept with that converter's version alone
//! ([`Converter::stamp`], `objects:68`), so raising one leaves what the
//! others made.

/// A converter of the import.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Converter {
    /// Bitmaps, sounds, models, animations, text and shaders.
    Assets,
    /// Weapons, vehicles, characters and every other object.
    Objects,
    /// The level: its scenario, structure and lightmaps.
    Level,
}

impl Converter {
    /// Each, in the order a version text gives them.
    pub const ALL: [Self; 3] = [Self::Assets, Self::Objects, Self::Level];

    /// Its version in `text`.
    pub fn of(self, text: &str) -> &str {
        let mut parts = text.split('.');
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some(assets), Some(objects), Some(level), None) => match self {
                Self::Assets => assets,
                Self::Objects => objects,
                Self::Level => level,
            },
            _ => text,
        }
    }

    /// Its name in what a level is made from ([`crate::Recipe`]).
    pub fn part(self) -> &'static str {
        match self {
            Self::Assets => "the asset converter",
            Self::Objects => "the object converter",
            Self::Level => "the level converter",
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Assets => "assets",
            Self::Objects => "objects",
            Self::Level => "level",
        }
    }

    /// What it made is kept under this: its name and its version in `text`.
    pub(crate) fn stamp(self, text: &str) -> String {
        format!("{}:{}", self.word(), self.of(text))
    }

    /// Whether what it made under `stamp` still stands in an import under
    /// `text`. A stamp with no name is an older store's: the one text of
    /// every converter's version.
    pub(crate) fn stands(self, stamp: &str, text: &str) -> bool {
        match stamp.split_once(':') {
            Some((word, version)) => word == self.word() && version == self.of(text),
            None => self.of(stamp) == self.of(text),
        }
    }
}
