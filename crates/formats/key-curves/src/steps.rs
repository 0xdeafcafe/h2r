//! Values with nothing in between: a flag, a name, a choice.

use serde::{Deserialize, Serialize};

use crate::Problem;

/// A value from a time on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Held<T> {
    pub at: f64,
    pub value: T,
}

/// Values that hold from one key to the next, in time order, no two at one
/// time. There may be none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Vec<Held<T>>", bound(deserialize = "T: Deserialize<'de>"))]
pub struct Steps<T>(Vec<Held<T>>);

impl<T> Default for Steps<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> TryFrom<Vec<Held<T>>> for Steps<T> {
    type Error = Problem;

    fn try_from(keys: Vec<Held<T>>) -> Result<Self, Problem> {
        if let Some(bad) = keys.iter().find(|k| !k.at.is_finite()) {
            return Err(Problem::NotFinite { at: bad.at });
        }
        for pair in keys.windows(2) {
            if pair[1].at == pair[0].at {
                return Err(Problem::Twice { at: pair[1].at });
            }
            if pair[1].at < pair[0].at {
                return Err(Problem::Order { at: pair[1].at });
            }
        }
        Ok(Self(keys))
    }
}

impl<T> Steps<T> {
    pub fn keys(&self) -> &[Held<T>] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The value at a time. Nothing before the first key.
    pub fn at(&self, t: f64) -> Option<&T> {
        let past = self.0.partition_point(|k| k.at <= t);
        past.checked_sub(1).map(|i| &self.0[i].value)
    }

    /// The keys after `from`, up to and including `to`: what playing from
    /// one time to the other passes.
    pub fn between(&self, from: f64, to: f64) -> &[Held<T>] {
        let start = self.0.partition_point(|k| k.at <= from);
        let end = self.0.partition_point(|k| k.at <= to);
        self.0.get(start..end).unwrap_or(&[])
    }

    /// Sets the value from `at` on, up to the next key. Returns the key.
    pub fn set(&mut self, at: f64, value: T) -> Result<usize, Problem> {
        if !at.is_finite() {
            return Err(Problem::NotFinite { at });
        }
        let i = self.0.partition_point(|k| k.at < at);
        match self.0.get_mut(i) {
            Some(key) if key.at == at => key.value = value,
            _ => self.0.insert(i, Held { at, value }),
        }
        Ok(i)
    }

    /// Takes a key out. The one before it then holds for longer.
    pub fn remove(&mut self, i: usize) -> Option<Held<T>> {
        (i < self.0.len()).then(|| self.0.remove(i))
    }
}
