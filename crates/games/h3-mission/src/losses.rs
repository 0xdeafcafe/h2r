//! What a mission's translation left out, counted and said in plain words.

use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Losses(BTreeMap<String, usize>);

impl Losses {
    pub fn add(&mut self, why: impl Into<String>) {
        self.add_many(why, 1);
    }

    pub fn add_many(&mut self, why: impl Into<String>, count: usize) {
        if count > 0 {
            *self.0.entry(why.into()).or_default() += count;
        }
    }

    /// Takes over the lines of another.
    pub fn append(&mut self, other: Self) {
        for (why, count) in other.0 {
            self.add_many(why, count);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// A line for each, with how often.
    pub fn lines(&self) -> Vec<String> {
        self.0
            .iter()
            .map(|(why, &n)| if n == 1 { why.clone() } else { format!("{why} ({n} times)") })
            .collect()
    }
}
