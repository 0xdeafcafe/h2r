//! What one person keeps to hand: their favourites, and what they placed
//! last. Both hold ids ([`crate::Entry::id`]), so they outlive the catalogue
//! being read again.

use serde::{Deserialize, Serialize};

use crate::catalogue::{Catalogue, Entry};

/// How many of the last placed are kept.
pub const RECENT: usize = 32;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shelf {
    /// The newest first.
    pub favourites: Vec<String>,
    /// The last placed first.
    pub recent: Vec<String>,
}

impl Shelf {
    /// Adds or takes away a favourite. One that is there already keeps its
    /// place.
    pub fn favour(&mut self, id: &str, on: bool) {
        let there = self.favourites.iter().position(|f| f == id);
        match (there, on) {
            (None, true) => self.favourites.insert(0, id.to_string()),
            (Some(at), false) => {
                self.favourites.remove(at);
            }
            _ => {}
        }
    }

    pub fn is_favourite(&self, id: &str) -> bool {
        self.favourites.iter().any(|f| f == id)
    }

    /// `ids` were placed, in the order a person gave them.
    pub fn placed<'a>(&mut self, ids: impl DoubleEndedIterator<Item = &'a str>) {
        for id in ids.rev() {
            self.recent.retain(|r| r != id);
            self.recent.insert(0, id.to_string());
        }
        self.recent.truncate(RECENT);
    }
}

/// The entries `ids` name, in order, and the ids `catalogue` does not have:
/// another disc's, or one a change of the sorting dropped.
pub fn look_up<'a>(catalogue: &'a Catalogue, ids: &[String]) -> (Vec<&'a Entry>, Vec<String>) {
    let mut gone = Vec::new();
    let found = ids
        .iter()
        .filter_map(|id| {
            let entry = catalogue.get(id);
            if entry.is_none() {
                gone.push(id.clone());
            }
            entry
        })
        .collect();
    (found, gone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::tests::catalogue;

    #[test]
    fn a_favourite_is_kept_once_until_it_is_taken_away() {
        let mut s = Shelf::default();
        s.favour("a", true);
        s.favour("b", true);
        s.favour("a", true);
        assert_eq!(s.favourites, ["b", "a"]);
        s.favour("b", false);
        s.favour("never", false);
        assert_eq!(s.favourites, ["a"]);
        assert!(s.is_favourite("a") && !s.is_favourite("b"));
    }

    #[test]
    fn the_last_placed_come_first_and_the_oldest_go() {
        let mut s = Shelf::default();
        s.placed(["a", "b"].into_iter());
        s.placed(["b"].into_iter());
        assert_eq!(s.recent, ["b", "a"]);
        let many: Vec<String> = (0..RECENT + 5).map(|i| format!("n{i}")).collect();
        s.placed(many.iter().map(String::as_str));
        assert_eq!((s.recent.len(), s.recent[0].as_str()), (RECENT, "n0"));
    }

    #[test]
    fn an_id_the_catalogue_lacks_is_named_not_dropped() {
        let c = catalogue();
        let ids = ["level:one:0:1".to_string(), "tag:scen:gone".to_string()];
        let (found, gone) = look_up(&c, &ids);
        assert_eq!(found.len(), 1);
        assert_eq!(gone, ["tag:scen:gone"]);
    }
}
