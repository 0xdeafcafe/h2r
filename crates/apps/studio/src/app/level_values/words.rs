//! The words and the shapes of a tag's values for one level
//! (`app/level_values.rs`), for the form that shows them. A level in the
//! browser has none of its own: there are no packages there to keep them in.
use map::TagId;
use serde_json::Value;

#[cfg(feature = "native")]
pub use ::workspace::patch_layers::Layer as Reach;

/// Which maps a value is for.
#[cfg(not(feature = "native"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reach {
    Everywhere,
    Level,
}

/// The word the API and the packages' notes use.
pub fn word(r: Reach) -> &'static str {
    match r {
        Reach::Everywhere => "everywhere",
        Reach::Level => "level",
    }
}

pub fn from_word(s: &str) -> Option<Reach> {
    [Reach::Everywhere, Reach::Level].into_iter().find(|r| word(*r) == s)
}

/// The header's words: `Everywhere`, `Only zanzibar`.
pub fn label(r: Reach, map: &str) -> String {
    match r {
        Reach::Everywhere => "Everywhere".to_owned(),
        Reach::Level => format!("Only {map}"),
    }
}

/// A field's value on the open level and on every other map.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldValues {
    pub tag: TagId,
    pub tag_ref: String,
    /// The field as an edit line names it.
    pub path: String,
    /// What the tab shows.
    pub here: Value,
    /// None where it cannot be told: `why` says so.
    pub everywhere: Option<Value>,
    pub why: Option<String>,
    pub disc: Value,
    /// Which layer the value here is of; none when it is the disc's.
    pub reach: Option<Reach>,
    /// The value here is not saved yet.
    pub unsaved: bool,
    /// The package and patch that hold it, when they do.
    pub package: Option<String>,
    pub patch: Option<String>,
}

/// What a list holds of the open level's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListLevel {
    /// The values in it, its nested lists' included.
    pub values: usize,
    /// Its entries were added, removed or reordered for the level alone.
    pub entries: bool,
}

impl ListLevel {
    /// The bar's words: `its entries and 2 values only in this map`.
    pub fn words(&self) -> String {
        let values = match self.values {
            1 => "1 value".to_owned(),
            n => format!("{n} values"),
        };
        match (self.entries, self.values) {
            (true, 0) => "its entries only in this map".to_owned(),
            (true, _) => format!("its entries and {values} only in this map"),
            _ => format!("{values} only in this map"),
        }
    }
}

impl FieldValues {
    pub fn is_level(&self) -> bool {
        self.reach == Some(Reach::Level)
    }

    /// The row's grey words: `7.0 everywhere else`.
    pub fn words(&self) -> Option<String> {
        let v = self.everywhere.as_ref().filter(|_| self.is_level())?;
        let v = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
        Some(format!("{v} everywhere else"))
    }
}

/// What a list of the level's values was read for (`App::level_stamp`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stamp {
    pub(super) map: Option<String>,
    pub(super) load: Option<u64>,
    pub(super) reach: Option<Reach>,
    /// The document's edits, the packages' and the values moved.
    pub(super) revs: [u64; 3],
}

#[cfg(not(feature = "native"))]
impl Stamp {
    /// The stamp of map `map`'s level, the `load`th opened.
    pub(in crate::app) fn of_map(map: Option<String>, load: u64) -> Self {
        Self { map, load: Some(load), ..Self::default() }
    }
}
