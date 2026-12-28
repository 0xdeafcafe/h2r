//! The conversion memo (docs/games/h1/asset-store.md, "Conversion memo").
//!
//! A source fingerprint, computed before converting, names what a
//! conversion would put: each key with its inputs hash and the SHA-256 of
//! the tag as stored. A fingerprint the memo knows, whose keys the store
//! holds from those inputs, is put again without converting
//! ([`Store::memo_apply`]); the outcomes are the ones the store would give
//! the converted tags, since [`Store::decide`] decides both.
//!
//! ```text
//! <store>/halo1/memo   one line per result, a later line wins:
//!                      fp  converter  n/m  (group  path  inputs  content) x n  (need  hash) x m
//! ```
//!
//! `converter` is the one that made it, with its version ([`Converter`]).
//! An older store's line has every converter's version there; it is read as
//! that version of each, under the fingerprint such a line has
//! ([`Store::memo_shared`]).
//!
//! A need is a thing the conversion read that its fingerprint does not
//! cover (a part of the globals), with that thing's hash. A fingerprint has
//! a result for each set of needs it was made with; a map is given the one
//! whose needs it holds.
//!
//! A conversion that failed is not memoised. The file is appended at each
//! [`Store::commit`]; a line that does not read (a run cut off mid-write)
//! is named and left out.

use std::collections::HashMap;
use std::io::Write;

use tags::repo::TagKey;

use crate::inputs::InputsHash;
use level_store::{group_text, parse_group};
use crate::sources::Source;
use crate::store::{Action, Outcome};
use crate::versions::Converter;
use crate::{Result, Store};

/// A source fingerprint: what a conversion reads, hashed before it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Fingerprint(pub [u8; 32]);

impl Fingerprint {
    /// Lowercase hex.
    pub fn hex(&self) -> String {
        tags::repo::hex(&self.0)
    }
}

/// One key a conversion put.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoOut {
    /// The key.
    pub key: TagKey,
    /// Its inputs hash, as [`Store::decide`] was given it.
    pub inputs: InputsHash,
    /// SHA-256 of the tag as stored (its encoded bytes, raw resources by
    /// hash).
    pub content: [u8; 32],
}

/// A thing a conversion read that its fingerprint does not cover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Need {
    /// What it is, in a word of its reader's.
    pub what: String,
    /// The hash of what it was.
    pub hash: [u8; 32],
}

/// What a map holds of a need, by its word; `None` when that does not read.
pub type Holds<'h> = dyn FnMut(&str) -> Option<[u8; 32]> + 'h;

/// A remembered result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The converter that made it and its version ([`Converter::stamp`]).
    stamp: String,
    needs: Vec<Need>,
    outs: Vec<MemoOut>,
}

/// The memo's state inside a [`Store`].
#[derive(Default)]
pub(crate) struct Memo {
    /// Each fingerprint's results, one for each set of needs.
    pub(crate) map: HashMap<Fingerprint, Vec<Entry>>,
    /// The version texts of an older store's entries.
    shared: Vec<String>,
    /// Lines to append at the next commit.
    pub(crate) pending: Vec<String>,
    /// Rewrite the whole file at the next commit (entries were dropped).
    pub(crate) rewrite: bool,
    /// The outputs recorded since each [`Store::trace_begin`] in force, the
    /// innermost last.
    pub(crate) traces: Vec<Vec<MemoOut>>,
    /// Lines of the file that did not read, named once.
    pub(crate) bad_lines: Vec<String>,
}

pub(crate) const FILE: &str = "memo";

fn line(fp: &Fingerprint, e: &Entry) -> String {
    let mut s = format!("{}\t{}\t{}/{}", fp.hex(), e.stamp, e.outs.len(), e.needs.len());
    for o in &e.outs {
        s.push_str(&format!(
            "\t{}\t{}\t{}\t{}",
            group_text(o.key.group),
            o.key.path,
            o.inputs.hex(),
            tags::repo::hex(&o.content)
        ));
    }
    for n in &e.needs {
        s.push_str(&format!("\t{}\t{}", n.what, tags::repo::hex(&n.hash)));
    }
    s.push('\n');
    s
}

fn hash32(s: &str) -> Option<[u8; 32]> {
    InputsHash::parse(s).map(|h| h.0)
}

fn parse_line(l: &str) -> Option<(Fingerprint, Entry)> {
    let f: Vec<&str> = l.split('\t').collect();
    let [fp, stamp, n, rest @ ..] = f.as_slice() else {
        return None;
    };
    // An older line has no needs and says no number of them.
    let (n, m) = n.split_once('/').unwrap_or((n, "0"));
    let (n, m): (usize, usize) = (n.parse().ok()?, m.parse().ok()?);
    let (outs, needs) = rest.split_at_checked(n.checked_mul(4)?)?;
    let (needs, []) = needs.as_chunks::<2>() else {
        return None;
    };
    if needs.len() != m {
        return None;
    }
    let needs = needs
        .iter()
        .map(|[what, hash]| Some(Need { what: (*what).to_owned(), hash: hash32(hash)? }))
        .collect::<Option<Vec<_>>>()?;
    let outs = outs
        .chunks_exact(4)
        .map(|c| {
            Some(MemoOut {
                key: TagKey::new(parse_group(c[0])?, c[1]),
                inputs: InputsHash::parse(c[2])?,
                content: hash32(c[3])?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some((Fingerprint(hash32(fp)?), Entry { stamp: (*stamp).to_owned(), needs, outs }))
}

impl Memo {
    pub(crate) fn load(text: &str, file: &str) -> Self {
        let mut m = Memo::default();
        for (n, l) in text.lines().enumerate() {
            match parse_line(l) {
                Some((fp, entry)) => m.keep(fp, entry),
                None => m
                    .bad_lines
                    .push(format!("{file}: line {} does not read; left out", n + 1)),
            }
        }
        if !m.bad_lines.is_empty() {
            m.rewrite = true;
        }
        m
    }

    /// Keeps `entry` for `fp`, over one made with the same needs.
    fn keep(&mut self, fp: Fingerprint, entry: Entry) {
        let of = self.map.entry(fp).or_default();
        of.retain(|e| e.needs != entry.needs);
        of.push(entry);
    }

    pub(crate) fn text(&self) -> String {
        let mut v: Vec<_> = self.map.iter().collect();
        v.sort_by_key(|(fp, _)| **fp);
        v.into_iter()
            .flat_map(|(fp, of)| of.iter().map(|e| line(fp, e)))
            .collect()
    }
}

impl Store {
    /// What `converter` put for `fp` before, in a map that `holds` what it
    /// needed, under the version it has in this import
    /// ([`Store::start_import`]); none outside an import.
    pub fn memo(&self, converter: Converter, fp: &Fingerprint, holds: &mut Holds<'_>) -> Option<&[MemoOut]> {
        let run = self.run_converter.as_deref()?;
        self.memo
            .map
            .get(fp)?
            .iter()
            .rev()
            .filter(|e| converter.stands(&e.stamp, run))
            .find(|e| e.needs.iter().all(|n| holds(&n.what) == Some(n.hash)))
            .map(|e| e.outs.as_slice())
    }

    /// The version texts an older store's results of `converter` were kept
    /// under that still stand: their fingerprints were made with the whole
    /// text, and a caller that finds nothing under its own asks for those.
    pub fn memo_shared(&self, converter: Converter) -> Vec<String> {
        let Some(run) = self.run_converter.as_deref() else {
            return Vec::new();
        };
        self.memo.shared.iter().filter(|s| converter.stands(s, run)).cloned().collect()
    }

    /// Lines of the memo file that did not read when the store opened, to
    /// be said once. They were left out; the file is written again whole.
    pub fn memo_bad_lines(&self) -> &[String] {
        &self.memo.bad_lines
    }

    /// Puts what the memo holds for `fp` without converting: `None` when
    /// it holds nothing, or when one of its keys the store does not hold
    /// from those inputs (the caller converts). Otherwise each key is
    /// [`Store::decide`]d, in order, and its outcome returned: the same
    /// outcome a conversion's `put` would give a tag of those inputs.
    pub fn memo_apply(
        &mut self,
        converter: Converter,
        fp: &Fingerprint,
        source: &Source,
        holds: &mut Holds<'_>,
    ) -> Result<Option<Vec<(TagKey, Outcome)>>> {
        let Some(outs) = self.memo(converter, fp, holds).map(<[MemoOut]>::to_vec) else {
            return Ok(None);
        };
        for o in &outs {
            if !self.game.owns(&o.key)
                || self.classify(&o.key, source, o.inputs)? == Action::Convert
            {
                return Ok(None);
            }
        }
        // A step traced around this one put these too.
        if let Some(around) = self.memo.traces.last_mut() {
            around.extend_from_slice(&outs);
        }
        let mut done = Vec::with_capacity(outs.len());
        for o in outs {
            let outcome = match self.decide(&o.key, source, o.inputs)? {
                Action::Reuse { variant } => Outcome::Reused { variant },
                Action::DiscWins => Outcome::DiscWins,
                Action::Convert => unreachable!("classified above"),
            };
            done.push((o.key, outcome));
        }
        Ok(Some(done))
    }

    /// Records what `converter` put for `fp`, having read `needs` besides.
    /// Outside an import nothing is recorded.
    pub fn memo_put(&mut self, converter: Converter, fp: Fingerprint, needs: Vec<Need>, outs: Vec<MemoOut>) {
        let Some(run) = self.run_converter.as_deref() else {
            return;
        };
        let entry = Entry { stamp: converter.stamp(run), needs, outs };
        if self.memo.map.get(&fp).is_some_and(|of| of.contains(&entry)) {
            return;
        }
        self.memo.pending.push(line(&fp, &entry));
        self.memo.keep(fp, entry);
    }

    /// Starts recording each tag put ([`Store::trace_built`]). One started
    /// inside another records for both.
    pub fn trace_begin(&mut self) {
        self.memo.traces.push(Vec::new());
    }

    /// Whether [`Store::trace_begin`] is in force.
    pub fn tracing(&self) -> bool {
        !self.memo.traces.is_empty()
    }

    /// The tags put since the last [`Store::trace_begin`], in order; that
    /// tracing stops.
    pub fn trace_end(&mut self) -> Vec<MemoOut> {
        let outs = self.memo.traces.pop().unwrap_or_default();
        if let Some(around) = self.memo.traces.last_mut() {
            around.extend_from_slice(&outs);
        }
        outs
    }

    /// Notes a converted tag handed to the store, before it is decided:
    /// its key, inputs hash and stored content's SHA-256. A no-op unless
    /// tracing.
    pub fn trace_built(&mut self, key: &TagKey, inputs: InputsHash, content: [u8; 32]) {
        if let Some(t) = self.memo.traces.last_mut() {
            t.push(MemoOut {
                key: key.clone(),
                inputs,
                content,
            });
        }
    }

    /// Drops every memo entry: an import with `--force` converts each
    /// fingerprint's first tag again.
    pub fn memo_clear(&mut self) {
        if !self.memo.map.is_empty() {
            self.memo.map.clear();
            self.memo.shared.clear();
            self.memo.rewrite = true;
        }
    }

    /// Drops the results of a converter whose version is another in
    /// `converters`; what the others made stays.
    pub(crate) fn memo_keep_only(&mut self, converters: &str) {
        let mut dropped = false;
        self.memo.shared.clear();
        let Memo { map, shared, .. } = &mut self.memo;
        map.retain(|_, of| {
            let before = of.len();
            of.retain(|e| Converter::ALL.iter().any(|c| c.stands(&e.stamp, converters)));
            for e in of.iter().filter(|e| !e.stamp.contains(':')) {
                if !shared.contains(&e.stamp) {
                    shared.push(e.stamp.clone());
                }
            }
            dropped |= of.len() != before;
            !of.is_empty()
        });
        self.memo.rewrite |= dropped;
    }

    /// Writes the memo's new lines, or the whole file after a drop.
    pub(crate) fn memo_commit(&mut self) -> Result<()> {
        let path = self.dir().join(FILE);
        if self.memo.rewrite {
            crate::store::write_atomic(&path, self.memo.text().as_bytes())?;
            self.memo.rewrite = false;
            self.memo.pending.clear();
            return Ok(());
        }
        if self.memo.pending.is_empty() {
            return Ok(());
        }
        let mut f = hostfs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        f.write_all(self.memo.pending.concat().as_bytes())?;
        self.memo.pending.clear();
        Ok(())
    }
}
