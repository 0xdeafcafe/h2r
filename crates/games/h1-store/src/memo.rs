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
//! <store>/halo1/memo   one line per fingerprint, a later line wins:
//!                      fp  converters  n  (group  path  inputs  content) x n
//! ```
//!
//! A conversion that failed is not memoised. The file is appended at each
//! [`Store::commit`]; a line that does not read (a run cut off mid-write)
//! is named and left out.

use std::collections::HashMap;
use std::io::Write;

use tags::repo::TagKey;

use crate::inputs::InputsHash;
use crate::level::{group_text, parse_group};
use crate::sources::Source;
use crate::store::{Action, Outcome};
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

/// The memo's state inside a [`Store`].
#[derive(Default)]
pub(crate) struct Memo {
    /// Each fingerprint, the converters' version it was recorded under, and
    /// what it put.
    pub(crate) map: HashMap<Fingerprint, (String, Vec<MemoOut>)>,
    /// Lines to append at the next commit.
    pub(crate) pending: Vec<String>,
    /// Rewrite the whole file at the next commit (entries were dropped).
    pub(crate) rewrite: bool,
    /// The outputs recorded since [`Store::trace_begin`], if tracing.
    pub(crate) trace: Option<Vec<MemoOut>>,
    /// Lines of the file that did not read, named once.
    pub(crate) bad_lines: Vec<String>,
}

pub(crate) const FILE: &str = "memo";

fn line(fp: &Fingerprint, converters: &str, outs: &[MemoOut]) -> String {
    let mut s = format!("{}\t{converters}\t{}", fp.hex(), outs.len());
    for o in outs {
        s.push_str(&format!(
            "\t{}\t{}\t{}\t{}",
            group_text(o.key.group),
            o.key.path,
            o.inputs.hex(),
            tags::repo::hex(&o.content)
        ));
    }
    s.push('\n');
    s
}

fn hash32(s: &str) -> Option<[u8; 32]> {
    InputsHash::parse(s).map(|h| h.0)
}

fn parse_line(l: &str) -> Option<(Fingerprint, String, Vec<MemoOut>)> {
    let f: Vec<&str> = l.split('\t').collect();
    let [fp, conv, n, rest @ ..] = f.as_slice() else {
        return None;
    };
    let n: usize = n.parse().ok()?;
    if rest.len() != n * 4 {
        return None;
    }
    let outs = rest
        .chunks_exact(4)
        .map(|c| {
            Some(MemoOut {
                key: TagKey::new(parse_group(c[0])?, c[1]),
                inputs: InputsHash::parse(c[2])?,
                content: hash32(c[3])?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some((Fingerprint(hash32(fp)?), conv.to_string(), outs))
}

impl Memo {
    pub(crate) fn load(text: &str, file: &str) -> Self {
        let mut m = Memo::default();
        for (n, l) in text.lines().enumerate() {
            match parse_line(l) {
                Some((fp, conv, outs)) => {
                    m.map.insert(fp, (conv, outs));
                }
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

    pub(crate) fn text(&self) -> String {
        let mut v: Vec<_> = self.map.iter().collect();
        v.sort_by_key(|(fp, _)| **fp);
        v.into_iter()
            .map(|(fp, (conv, outs))| line(fp, conv, outs))
            .collect()
    }
}

impl Store {
    /// What the memo holds for `fp`, under the import's converters
    /// ([`Store::start_import`]); none outside an import.
    pub fn memo(&self, fp: &Fingerprint) -> Option<&[MemoOut]> {
        let run = self.run_converter.as_deref()?;
        self.memo
            .map
            .get(fp)
            .filter(|(conv, _)| conv == run)
            .map(|(_, outs)| outs.as_slice())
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
        fp: &Fingerprint,
        source: &Source,
    ) -> Result<Option<Vec<(TagKey, Outcome)>>> {
        let Some(outs) = self.memo(fp).map(<[MemoOut]>::to_vec) else {
            return Ok(None);
        };
        for o in &outs {
            if !self.game.owns(&o.key)
                || self.classify(&o.key, source, o.inputs)? == Action::Convert
            {
                return Ok(None);
            }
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

    /// Records what `fp`'s conversion put, under the import's converters.
    /// Outside an import nothing is recorded.
    pub fn memo_put(&mut self, fp: Fingerprint, outs: Vec<MemoOut>) {
        let Some(run) = self.run_converter.clone() else {
            return;
        };
        if self
            .memo
            .map
            .get(&fp)
            .is_some_and(|(c, o)| *c == run && *o == outs)
        {
            return;
        }
        self.memo.pending.push(line(&fp, &run, &outs));
        self.memo.map.insert(fp, (run, outs));
    }

    /// Starts recording each tag put ([`Store::trace_built`]).
    pub fn trace_begin(&mut self) {
        self.memo.trace = Some(Vec::new());
    }

    /// Whether [`Store::trace_begin`] is in force.
    pub fn tracing(&self) -> bool {
        self.memo.trace.is_some()
    }

    /// The tags put since [`Store::trace_begin`], in order; tracing stops.
    pub fn trace_end(&mut self) -> Vec<MemoOut> {
        self.memo.trace.take().unwrap_or_default()
    }

    /// Notes a converted tag handed to the store, before it is decided:
    /// its key, inputs hash and stored content's SHA-256. A no-op unless
    /// tracing.
    pub fn trace_built(&mut self, key: &TagKey, inputs: InputsHash, content: [u8; 32]) {
        if let Some(t) = &mut self.memo.trace {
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
            self.memo.rewrite = true;
        }
    }

    /// Drops memo entries recorded under converters other than `converter`.
    pub(crate) fn memo_keep_only(&mut self, converter: &str) {
        let before = self.memo.map.len();
        self.memo.map.retain(|_, (c, _)| c == converter);
        if self.memo.map.len() != before {
            self.memo.rewrite = true;
        }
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
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        f.write_all(self.memo.pending.concat().as_bytes())?;
        self.memo.pending.clear();
        Ok(())
    }
}
