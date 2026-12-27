//! The map's own recordings a level's author changed, in the level document.
//!
//! ```toml
//! [recordings]
//! rows = 12                     # the map's own recordings, counted
//! hash = "0f1e2d3c4b5a6978"     # and hashed
//! order = "0-4 6-11"            # those the level has, when one is gone
//!
//! [[recordings.recording]]
//! at = 3
//! name = "arrive"
//! ticks = 42
//! stream = ["72 4 0000803f", "96 2"]
//! ```
//!
//! A change of `stream` is where it is in the map's own stream, how many
//! bytes of it go, and what is put there instead. So the document has what
//! the author changed and not the stream they changed. A map's recordings
//! are not added to: a take is recorded over one of them.
use std::ops::Range;

use super::*;

/// The block of the scenario that has the recordings, and the bytes of an
/// element. An element starts with its name.
pub const BLOCK: (u32, u32) = (0x110, 0x34);
/// The bytes a name has in the map, one of them its end.
const NAME: usize = 32;
/// How many bytes in a row are the same where two streams meet again.
const SAME: usize = 8;
/// How far past a difference they are looked for.
const REACH: usize = 48;

/// One recording, as the map has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recording {
    pub name: String,
    pub version: u8,
    pub control_version: u8,
    pub ticks: i16,
    pub stream: Vec<u8>,
}

/// What of the map's recordings changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordingsDoc {
    /// The map's own recordings, counted and hashed.
    pub rows: u32,
    pub hash: String,
    /// The ones the level has, by their place in the map. Left out when it
    /// has them all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<String>,
    #[serde(default, rename = "recording", skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<RecordingDoc>,
}

/// One recording: what of it is not the map's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordingDoc {
    pub at: u32,
    /// The map's name for it.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renamed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control_version: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticks: Option<i16>,
    /// `<at> <bytes that go> <the ones put there, as hex>`, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stream: Vec<String>,
}

fn hash_of(rows: &[Recording]) -> String {
    let mut bytes = Vec::new();
    for r in rows {
        bytes.extend_from_slice(r.name.as_bytes());
        bytes.extend_from_slice(&[0, r.version, r.control_version]);
        bytes.extend_from_slice(&r.ticks.to_le_bytes());
        bytes.extend_from_slice(&(r.stream.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&r.stream);
    }
    short_hash(&bytes)
}

/// Where `was` and `now` have the same bytes again, past a difference at
/// their start: the nearest place, as how much of each is skipped. As much
/// of both is best: a value set over another moves nothing after it.
fn meet(was: &[u8], now: &[u8]) -> Option<(usize, usize)> {
    let same = |a: usize, b: usize| {
        let (a, b) = (was.get(a..a + SAME), now.get(b..b + SAME));
        a.is_some() && a == b
    };
    (1..=REACH).find_map(|far| {
        let one = (0..far).flat_map(|near| [(near, far), (far, near)]);
        std::iter::once((far, far)).chain(one).find(|(a, b)| same(*a, *b))
    })
}

/// The parts of `was` that go, and what `now` has in their place.
fn splices<'n>(was: &[u8], now: &'n [u8]) -> Vec<(Range<usize>, &'n [u8])> {
    let ends = was.iter().rev().zip(now.iter().rev()).take_while(|(a, b)| a == b).count();
    let mut out = Vec::new();
    let (mut a, mut b) = (0, 0);
    loop {
        // The common end is given up as far as the common start has it.
        let end = ends.min(was.len() - a).min(now.len() - b);
        let (left, right) = (&was[a..was.len() - end], &now[b..now.len() - end]);
        let same = left.iter().zip(right).take_while(|(a, b)| a == b).count();
        if same == left.len() && same == right.len() {
            return out;
        }
        (a, b) = (a + same, b + same);
        let (left, right) = (&left[same..], &right[same..]);
        let (gone, put) = meet(left, right).unwrap_or((left.len(), right.len()));
        out.push((a..a + gone, &now[b..b + put]));
        (a, b) = (a + gone, b + put);
    }
}

fn splice_text((gone, put): &(Range<usize>, &[u8])) -> String {
    let at = format!("{} {}", gone.start, gone.len());
    if put.is_empty() { at } else { format!("{at} {}", hex(put)) }
}

fn splice_of(text: &str) -> Result<(Range<usize>, Vec<u8>), String> {
    let bad = || format!("{text:?} is no change of a stream");
    let mut words = text.split(' ');
    let mut number = || words.next().and_then(|w| w.parse::<u32>().ok()).ok_or_else(bad);
    let (at, gone) = (number()? as usize, number()? as usize);
    let put = words.next().map(unhex).transpose()?.unwrap_or_default();
    if words.next().is_some() || (gone == 0 && put.is_empty()) {
        return Err(bad());
    }
    Ok((at..at.checked_add(gone).ok_or_else(bad)?, put))
}

impl RecordingDoc {
    fn of(at: u32, was: &Recording, now: &Recording) -> Self {
        Self {
            at,
            name: was.name.clone(),
            renamed: (now.name != was.name).then(|| now.name.clone()),
            version: (now.version != was.version).then_some(now.version),
            control_version: (now.control_version != was.control_version).then_some(now.control_version),
            ticks: (now.ticks != was.ticks).then_some(now.ticks),
            stream: splices(&was.stream, &now.stream).iter().map(splice_text).collect(),
        }
    }

    fn check(&self) -> Result<(), String> {
        let name = self.renamed.as_ref().unwrap_or(&self.name);
        if name.is_empty() || name.len() >= NAME || name.contains('\0') {
            return Err(format!("{name:?} is not a recording's name: it has 1 to {} bytes", NAME - 1));
        }
        let mut from = 0;
        for text in &self.stream {
            let (gone, _) = splice_of(text)?;
            if gone.start < from {
                return Err(format!("recording {}: the change {text:?} is not after the one before it", self.name));
            }
            from = gone.end;
        }
        Ok(())
    }

    fn apply(&self, was: &Recording) -> Result<Recording, String> {
        let mut stream = Vec::with_capacity(was.stream.len());
        let mut from = 0;
        for text in &self.stream {
            let (gone, put) = splice_of(text)?;
            let kept = was.stream.get(from..gone.start).filter(|_| gone.end <= was.stream.len());
            let kept = kept.ok_or_else(|| format!("recording {}: the change {text:?} is not in its stream", self.name))?;
            stream.extend_from_slice(kept);
            stream.extend_from_slice(&put);
            from = gone.end;
        }
        stream.extend_from_slice(&was.stream[from..]);
        Ok(Recording {
            name: self.renamed.as_ref().unwrap_or(&was.name).clone(),
            version: self.version.unwrap_or(was.version),
            control_version: self.control_version.unwrap_or(was.control_version),
            ticks: self.ticks.unwrap_or(was.ticks),
            stream,
        })
    }
}

impl RecordingsDoc {
    /// What took the map's recordings `was` to `now`, each with its place in
    /// `was`; none when nothing did.
    pub fn of(was: &[Recording], now: &[(u32, Recording)]) -> Result<Option<Self>, String> {
        let mut changed = Vec::new();
        for (at, now) in now {
            let own = was.get(*at as usize).ok_or_else(|| format!("the map has no recording {at}"))?;
            if own != now {
                changed.push(RecordingDoc::of(*at, own, now));
            }
        }
        changed.sort_by_key(|r| r.at);
        let all = now.iter().map(|(at, _)| *at).eq(0..was.len() as u32);
        if all && changed.is_empty() {
            return Ok(None);
        }
        let ids: Vec<RowId> = now.iter().map(|(at, _)| RowId::Source(*at)).collect();
        let doc = Self {
            rows: was.len() as u32,
            hash: hash_of(was),
            order: (!all).then(|| order_text(&ids)),
            changed,
        };
        doc.check()?;
        Ok(Some(doc))
    }

    /// Whether `was` has the recordings the document was made over.
    pub fn check_source(&self, was: &[Recording]) -> Result<(), String> {
        if was.len() != self.rows as usize || hash_of(was) != self.hash {
            return Err("the recordings are not those of the map the level was saved for".into());
        }
        Ok(())
    }

    /// The recordings of the level, over the map's own `was`: each with its
    /// place there.
    pub fn apply(&self, was: &[Recording]) -> Result<Vec<(u32, Recording)>, String> {
        let mut now = was.to_vec();
        for r in &self.changed {
            let row = now
                .get_mut(r.at as usize)
                .filter(|row| row.name == r.name)
                .ok_or_else(|| format!("the map has no recording {} at {}", r.name, r.at))?;
            *row = r.apply(row)?;
        }
        let places = self.places(now.len() as u32)?;
        Ok(places.into_iter().map(|at| (at, now[at as usize].clone())).collect())
    }

    /// What the level calls its recordings, over the names `was` of the
    /// map's own.
    pub fn names<'n>(&'n self, was: Vec<&'n str>) -> Result<Vec<&'n str>, String> {
        let mut now = was;
        for r in &self.changed {
            let name = now.get_mut(r.at as usize).ok_or_else(|| format!("the map has no recording {}", r.at))?;
            *name = r.renamed.as_deref().unwrap_or(*name);
        }
        let places = self.places(now.len() as u32)?;
        Ok(places.into_iter().map(|at| now[at as usize]).collect())
    }

    /// Where the map has each of the level's recordings, of its `rows`.
    fn places(&self, rows: u32) -> Result<Vec<u32>, String> {
        let Some(order) = &self.order else {
            return Ok((0..rows).collect());
        };
        let place = |id| match id {
            RowId::Source(at) => Ok(at),
            RowId::Added(_) => Err("a level adds no recording: a take is recorded over one of the map's".to_owned()),
        };
        order_ids(order, rows)?.into_iter().map(place).collect()
    }

    pub(super) fn check(&self) -> Result<(), String> {
        if self.order.is_none() && self.changed.is_empty() {
            return Err("the level's recordings are all the map's".into());
        }
        if let Some(order) = &self.order {
            order_ids(order, self.rows)?;
        }
        let mut seen = BTreeSet::new();
        for r in &self.changed {
            r.check()?;
            if r.at >= self.rows || !seen.insert(r.at) {
                return Err(format!("recording {} is not one of the map's {}, or is there twice", r.at, self.rows));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "recordings_tests.rs"]
mod tests;
