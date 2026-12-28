//! Open groups and search state of the reference level's placement list.
//! A search expands its hits without changing the saved folds.
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub(in crate::ui) struct TreeState {
    open: BTreeSet<String>,
    closed_in_filter: BTreeSet<String>,
    filter: String,
    seeded: bool,
}

impl TreeState {
    fn filtering(&self) -> bool {
        !self.filter.is_empty()
    }

    pub fn is_open(&self, key: &str) -> bool {
        if self.filtering() { !self.closed_in_filter.contains(key) } else { self.open.contains(key) }
    }

    pub fn set_open(&mut self, key: &str, open: bool) {
        let filtering = self.filtering();
        let set = if filtering { &mut self.closed_in_filter } else { &mut self.open };
        // The filter's set holds the closed ones.
        if open != filtering {
            set.insert(key.to_owned());
        } else {
            set.remove(key);
        }
    }

    /// Open `key` for good (a selection made elsewhere coming into view).
    pub fn reveal(&mut self, key: &str) {
        self.open.insert(key.to_owned());
        self.closed_in_filter.remove(key);
    }

    /// Take the filter's words; a new filter reopens every hit.
    pub fn set_filter(&mut self, filter: &str) {
        if filter != self.filter {
            self.filter = filter.to_owned();
            self.closed_in_filter.clear();
        }
    }

    /// Open `key` the first time the tree is drawn, and never again.
    pub fn seed(&mut self, key: &str) {
        if !self.seeded {
            self.seeded = true;
            self.open.insert(key.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filter_opens_every_hit_until_closed_and_a_new_one_reopens_them() {
        let mut s = TreeState::default();
        s.seed("block-Scenery");
        s.seed("block-Weapons");
        assert!(s.is_open("block-Scenery"));
        assert!(!s.is_open("block-Weapons"), "only the first draw seeds");
        s.set_filter("rifle");
        assert!(s.is_open("block-Weapons"));
        s.set_open("block-Weapons", false);
        assert!(!s.is_open("block-Weapons"));
        s.set_filter("rifle");
        assert!(!s.is_open("block-Weapons"), "the same words keep it closed");
        s.set_filter("rifl");
        assert!(s.is_open("block-Weapons"));
        // Clearing the filter brings back the folds as they were.
        s.set_filter("");
        assert!(s.is_open("block-Scenery"));
        assert!(!s.is_open("block-Weapons"));
        s.reveal("block-Weapons");
        assert!(s.is_open("block-Weapons"));
    }
}
