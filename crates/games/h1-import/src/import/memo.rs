//! Conversions through the store's memo (docs/games/h1/asset-store.md,
//! "Conversion memo").

use std::collections::{BTreeMap, BTreeSet};

use h1_convert::store::Env;
use h1_map::Tag;
use h1_objects::fingerprint::{GLOBALS, SourceIndex, Work};
use h1_store::{Converter, Fingerprint, MemoOut, Need, Outcome, Recipe, Source, Store};
use sha2::{Digest, Sha256};
use tags::repo::TagKey;

use super::{MemoCounts, converter_version, recipe};

/// What a conversion reads of its map.
pub(super) trait Reader {
    /// Its fingerprint by a converter at `version`; `None` when the memo
    /// does not serve it.
    fn fingerprint(&mut self, version: &str) -> Option<Result<Fingerprint, String>>;

    /// The fingerprint an older store has for it, under the one text of its
    /// converters' versions.
    fn shared(&mut self, _versions: &str) -> Option<Fingerprint> {
        None
    }

    /// What the map holds of a need.
    fn holds(&mut self, _what: &str) -> Option<[u8; 32]> {
        None
    }

    /// Starts noting what is read.
    fn begin(&mut self) {}

    /// What was needed since [`Reader::begin`] beside the fingerprint;
    /// `None` when it cannot be told.
    fn end(&mut self) -> Option<Vec<Need>> {
        Some(Vec::new())
    }
}

/// A tag converted from its map.
pub(super) struct TagReader<'i, 'a, 'w> {
    pub index: &'i mut SourceIndex<'a>,
    pub tag: &'a Tag,
    /// `None` for a group that converts every time.
    pub work: Option<Work<'w>>,
}

impl Reader for TagReader<'_, '_, '_> {
    fn fingerprint(&mut self, version: &str) -> Option<Result<Fingerprint, String>> {
        self.work.map(|work| self.index.fingerprint(self.tag, work, version))
    }

    fn shared(&mut self, versions: &str) -> Option<Fingerprint> {
        self.index.shared_fingerprint(self.tag, self.work?, versions).ok()
    }

    fn holds(&mut self, what: &str) -> Option<[u8; 32]> {
        self.index.holds(what)
    }

    fn begin(&mut self) {
        self.index.map().reads_begin();
    }

    fn end(&mut self) -> Option<Vec<Need>> {
        let reads = self.index.map().reads_end();
        self.index.needs(self.tag, self.work?, &reads)
    }
}

/// Puts one source tag's conversion by `converter` through the memo:
///
/// | `reader`'s fingerprint | Done |
/// |---|---|
/// | none (a group the memo does not serve) | `convert` |
/// | an error (a tag it reaches does not read) | `convert`, counted `off` |
/// | known, the map holding what it needed, its keys held from its inputs | the memo's keys decided again, nothing converted (`hit`) |
/// | known to an older store under every converter's version, `converter`'s the same | the same, and kept under this fingerprint |
/// | unknown or stale | `convert`, what it put recorded (`miss`) |
/// | known, with `verify` | `convert`; a difference from the memo is named in `mismatches` |
///
/// A failed conversion records nothing.
#[allow(clippy::too_many_arguments)]
pub(super) fn memoised<R: Reader, E>(
    store: &mut Store,
    source: &Source,
    converter: Converter,
    reader: &mut R,
    verify: bool,
    memo: &mut MemoCounts,
    mismatches: &mut Vec<String>,
    what: &str,
    convert: impl FnOnce(&mut Store, &mut R) -> Result<Vec<(TagKey, Outcome)>, E>,
) -> Result<Vec<(TagKey, Outcome)>, E> {
    let fp = match reader.fingerprint(converter.of(&converter_version())) {
        None => return convert(store, reader),
        Some(Err(_)) => {
            memo.off += 1;
            return convert(store, reader);
        }
        Some(Ok(fp)) => fp,
    };
    if store.memo(converter, &fp, &mut |w| reader.holds(w)).is_none() {
        adopt(store, converter, reader, fp);
    }
    if !verify && let Ok(Some(done)) = store.memo_apply(converter, &fp, source, &mut |w| reader.holds(w)) {
        memo.hit += 1;
        return Ok(done);
    }
    let held: Option<Vec<MemoOut>> =
        store.memo(converter, &fp, &mut |w| reader.holds(w)).map(<[MemoOut]>::to_vec);
    store.trace_begin();
    reader.begin();
    let put = convert(store, reader);
    let needs = reader.end();
    let trace = store.trace_end();
    let put = put?;
    match held.filter(|_| verify) {
        Some(held) => {
            memo.checked += 1;
            if let Some(why) = memo_difference(&held, &trace) {
                memo.mismatched += 1;
                mismatches.push(format!("{}: {what}: {why}", source.stem));
            }
        }
        None => memo.miss += 1,
    }
    if let Some(needs) = needs {
        store.memo_put(converter, fp, needs, trace);
    }
    Ok(put)
}

/// Keeps what an older store holds for `reader`'s conversion under `fp`.
/// Such a store had the globals whole in every fingerprint, so that is what
/// the result needs until it is converted again.
fn adopt(store: &mut Store, converter: Converter, reader: &mut impl Reader, fp: Fingerprint) {
    for versions in store.memo_shared(converter) {
        if let Some(old) = reader.shared(&versions)
            && let Some(outs) = store.memo(converter, &old, &mut |_| None).map(<[MemoOut]>::to_vec)
            && let Some(hash) = reader.holds(GLOBALS)
        {
            store.memo_put(converter, fp, vec![Need { what: GLOBALS.to_owned(), hash }], outs);
            return;
        }
    }
}

/// The first difference between what the memo holds and what a
/// conversion put, `None` when they are the same keys, inputs and bytes in
/// the same order.
pub(super) fn memo_difference(held: &[MemoOut], put: &[MemoOut]) -> Option<String> {
    for (i, (h, p)) in held.iter().zip(put).enumerate() {
        if h.key != p.key {
            return Some(format!("key {i} is {} in the memo, {} converted", h.key, p.key));
        }
        if h.content != p.content {
            return Some(format!("{}: the stored bytes differ", h.key));
        }
        if h.inputs != p.inputs {
            return Some(format!("{}: the inputs hash differs", h.key));
        }
    }
    (held.len() != put.len()).then(|| {
        format!("the memo holds {} key(s), the conversion put {}", held.len(), put.len())
    })
}

/// A level's whole asset step as one conversion: everything the level is
/// made from but the object and the level converters, which it does not
/// run, and the disc's tags, of which it reads only which keys it leaves to
/// the disc (`disc`). What the object converter's code works out for a
/// model ([`Env::model_markers`], [`Env::model_rounds`]) is there by value.
pub(super) fn asset_step(recipe: &Recipe, env: &Env, disc: &BTreeSet<TagKey>) -> Option<Fingerprint> {
    let whole = recipe.step(
        "assets",
        &[Converter::Objects.part(), Converter::Level.part(), recipe::DISC_TAGS],
    )?;
    let markers: BTreeMap<_, _> = env.model_markers.iter().collect();
    let rounds: BTreeMap<_, _> = env.model_rounds.iter().collect();
    let mut h = Sha256::new();
    h.update(b"h1 asset step\0");
    h.update(whole.0);
    h.update(format!("{markers:?}\n{rounds:?}\n"));
    for k in disc {
        h.update(format!("{k}\n"));
    }
    Some(Fingerprint(h.finalize().into()))
}

/// The asset step's conversion, whose fingerprint is worked out before.
pub(super) struct StepReader(pub Option<Fingerprint>);

impl Reader for StepReader {
    fn fingerprint(&mut self, _version: &str) -> Option<Result<Fingerprint, String>> {
        self.0.map(Ok)
    }
}
