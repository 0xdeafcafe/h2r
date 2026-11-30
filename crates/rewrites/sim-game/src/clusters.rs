//! Tick phase 9 (`0x138c10`, `cluster_visibility`): the tick's cluster
//! sets (docs/rewrites/sim-world/sim-world.md, "The phase stores"). Each is a bit per
//! cluster of the structure BSP: the players' set, a second set gathered
//! the same way, and the active set (the players' set, the AI's clusters
//! and the cluster a camera override names). When the players' set or the
//! active set changes, the engine tells each listener with the old set.
//!
//! The BSP's visibility rows are tag data: [`Rows`] is the seam that reads
//! them. The players' cluster walk, the AI's clusters, the override's
//! cluster and the listeners are guest calls the engine makes around the
//! steps below.

use sim_world::{Reader, Record, RestoreError, Writer};

/// Words in a set (`0x40` bytes: 512 clusters).
pub const WORDS: usize = 16;

/// A set of clusters.
pub type Set = [u32; WORDS];

/// The three sets, in order of the engine's fields (`E+0x1138`, `0x1178`,
/// `0x11b8`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub players: Set,
    pub second: Set,
    pub active: Set,
}

impl Record for State {
    fn write(&self, w: &mut Writer) {
        for set in [&self.players, &self.second, &self.active] {
            for &v in set {
                w.u32(v);
            }
        }
    }

    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let mut s = Self::default();
        for set in [&mut s.players, &mut s.second, &mut s.active] {
            for v in set.iter_mut() {
                *v = r.u32()?;
            }
        }
        Ok(s)
    }
}

/// The words a set of `count` clusters takes (`(count + 31) >> 5`).
pub fn words(count: i32) -> i32 {
    count.wrapping_add(31) >> 5
}

/// Which of the sets a gather fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Players,
    Second,
}

/// The BSP's potentially visible rows: `count` clusters, a row of
/// [`words`]`(count)` words per cluster.
pub trait Rows {
    /// The cluster count (`BSP + 0x9c`).
    fn count(&self) -> i32;
    /// Cluster `cluster`'s row (as a signed 16-bit index), or `None` when
    /// the row is not readable.
    fn row(&self, cluster: u16) -> Option<Vec<u32>>;
}

/// What a tick's changes tell the listeners.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changed {
    /// The players' set differs from the one the tick began with.
    pub players: bool,
    /// The active set does.
    pub active: bool,
}

impl State {
    fn set_mut(&mut self, which: Which) -> &mut Set {
        match which {
            Which::Players => &mut self.players,
            Which::Second => &mut self.second,
        }
    }

    /// `0x138b30`, its first step: the set is cleared.
    pub fn clear(&mut self, which: Which) {
        *self.set_mut(which) = [0; WORDS];
    }

    /// `set |= row(cluster)`: the words of the cluster's row, from the last
    /// down. A count that makes more words than a set holds would write past
    /// it in the guest: a named panic.
    pub fn add_row(&mut self, which: Which, rows: &dyn Rows, cluster: u16) {
        let n = union_words(rows.count());
        if n == 0 {
            return;
        }
        let row = rows
            .row(cluster)
            .unwrap_or_else(|| panic!("clusters: cluster {cluster} has no readable row"));
        let set = self.set_mut(which);
        for i in (0..n).rev() {
            set[i] |= row[i];
        }
    }

    /// Step 3: the active set is the players' set joined with the AI's
    /// clusters, or just the players' set when the AI has none. Only the
    /// words of `count` clusters are written.
    pub fn gather_active(&mut self, count: i32, ai: Option<&Set>) {
        let n = match ai {
            Some(_) => union_words(count),
            None => copy_words(count),
        };
        for i in (0..n).rev() {
            self.active[i] = match ai {
                Some(ai) => self.players[i] | ai[i],
                None => self.players[i],
            };
        }
    }

    /// Step 4: the override's cluster joins the active set.
    pub fn add_active_row(&mut self, rows: &dyn Rows, cluster: u16) {
        let n = union_words(rows.count());
        if n == 0 {
            return;
        }
        let row = rows
            .row(cluster)
            .unwrap_or_else(|| panic!("clusters: cluster {cluster} has no readable row"));
        for i in (0..n).rev() {
            self.active[i] |= row[i];
        }
    }

    /// Step 5: which sets changed since `before`, a copy taken at the
    /// tick's start.
    pub fn changed_since(&self, before: &State) -> Changed {
        Changed {
            players: self.players != before.players,
            active: self.active != before.active,
        }
    }
}

/// The words a union of `count` clusters writes: none for a negative
/// count (its loop does not run); more than a set holds would write past it
/// in the guest, a named panic.
fn union_words(count: i32) -> usize {
    let n = words(count);
    if n > WORDS as i32 {
        panic!("clusters: {count} clusters make {n} words, a set holds {WORDS}");
    }
    n.max(0) as usize
}

/// The words the players' copy moves (`rep movs`): a negative count would
/// run off memory in the guest, a named panic.
fn copy_words(count: i32) -> usize {
    let n = words(count);
    if n < 0 {
        panic!("clusters: {count} clusters make rep movs copy {n} words");
    }
    union_words(count)
}

#[cfg(test)]
mod tests;
