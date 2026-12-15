//! The sound memo: what each Halo 3 sound converted to, kept from import to
//! import in `<store>/halo3/sound-memo` (docs/games/h3/import.md, "Sound
//! memo").
//!
//! A sound's fingerprint (`SoundSource::fingerprint` under
//! [`h3_assets::sounds::OUTPUT_VERSION`]: its gestalt rows, chunk bounds and
//! compressed samples) names the tag its decode, mix and ADPCM encode put.
//! The receipt keeps that tag's key and the SHA-256 of its bytes, so a
//! sound met again is put without decoding:
//!
//! | Receipt | Done |
//! |---|---|
//! | taken under this [`CONVERTER`], the store holds its inputs hash | [`Store::decide`]: reused, as a conversion's put would be |
//! | taken under another converter, or the index lost its line | the stored file with that SHA-256 (main or variant) is put again under this converter, its raw resources present |
//! | neither, or `--force` and not converted in this run | converted |
//!
//! The memo keys on the sounds' own output version, not on [`CONVERTER`]:
//! a converter change elsewhere (a HUD, an object) does not decode every
//! sound of every map again. A change to a sound's bytes raises
//! [`h3_assets::sounds::OUTPUT_VERSION`].
//!
//! ```text
//! <store>/halo3/sound-memo   one line per fingerprint:
//!   fp  path  converter  inputs  content  adpcm-bytes  longest-ms  (note)*
//! ```

use std::collections::BTreeMap;
use std::path::Path;

use h1_store::{Action, Inputs, InputsHash, Outcome, Store};
use map::FourCC;
use sha2::{Digest, Sha256};
use tags::repo::{Body, LooseTag, TagKey};

use crate::h3_store_import::{CONVERTER, StoreSink};

/// The memo's file under `<store>/halo3/`.
pub(crate) const FILE: &str = "sound-memo";

/// The most receipts kept: every Halo 3 sound is well under it.
const MAX_RECEIPTS: usize = 1 << 17;

const SND: FourCC = FourCC(*b"snd!");

/// What one sound's conversion put. Never PCM, samples or a tag tree.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SoundReceipt {
    /// The key it was stored under.
    pub(crate) key: TagKey,
    /// The converter `output` was taken under.
    pub(crate) converter: u32,
    /// Its inputs hash under `converter` (`Store::put_built`'s).
    pub(crate) output: InputsHash,
    /// SHA-256 of the tag's bytes as stored.
    pub(crate) content: [u8; 32],
    /// Xbox ADPCM bytes over its permutations.
    pub(crate) bytes: usize,
    /// Its longest permutation, milliseconds.
    pub(crate) longest_ms: u64,
    /// What changed on the way (a mix-down, a resample).
    pub(crate) notes: Vec<String>,
    /// Converted (or put again) in this run: served even under `--force`.
    pub(crate) fresh: bool,
}

impl SoundReceipt {
    /// The receipt of a sound just converted to the tag bytes `encoded`.
    pub(crate) fn converted(key: TagKey, encoded: &[u8], bytes: usize, longest_ms: u64, notes: Vec<String>) -> Self {
        Self {
            key,
            converter: CONVERTER,
            output: Inputs::new(CONVERTER).source(encoded).finish(),
            content: Sha256::digest(encoded).into(),
            bytes,
            longest_ms,
            notes,
            fresh: true,
        }
    }

    /// Puts what the receipt names under `key` without converting, with
    /// the outcome the conversion's put would have had, and the receipt
    /// to keep when it was put again under this converter. `None` when the
    /// store does not hold it: the caller converts.
    pub(crate) fn reuse(&self, sink: &mut StoreSink<'_>, key: &TagKey) -> h3_assets::Result<Option<(Outcome, Option<SoundReceipt>)>> {
        if self.key != *key {
            return Ok(None);
        }
        if self.converter == CONVERTER {
            let held = match sink.store.decide(key, sink.source, self.output)? {
                Action::Reuse { variant } => Some(Outcome::Reused { variant }),
                Action::DiscWins => Some(Outcome::DiscWins),
                Action::Convert => None,
            };
            if let Some(outcome) = held {
                crate::h3_store_level::note_variant(sink.variants, key, &outcome);
                return Ok(Some((outcome, None)));
            }
        }
        let Some((tag, encoded)) = self.stored(sink.store) else {
            return Ok(None);
        };
        let output = Inputs::new(CONVERTER).source(&encoded).finish();
        let outcome = sink.store.put(sink.source, CONVERTER, &tag, output)?;
        crate::h3_store_level::note_variant(sink.variants, key, &outcome);
        let again = SoundReceipt { converter: CONVERTER, output, fresh: true, ..self.clone() };
        Ok(Some((outcome, Some(again))))
    }

    /// The stored tag whose bytes hash to `content` (the main file, else
    /// the variant named by that hash), with its bytes: `None` when no
    /// file has them, they do not read back as the same bytes, or a raw
    /// resource it names is gone.
    fn stored(&self, store: &mut Store) -> Option<(LooseTag, Vec<u8>)> {
        let repo = store.repo();
        let variant = tags::repo::hex(&self.content[..6]);
        let bytes = [None, Some(variant.as_str())]
            .into_iter()
            .filter_map(|v| hostfs::read(repo.path_of(&self.key, v)).ok())
            .find(|b| {
                let sha: [u8; 32] = Sha256::digest(b).into();
                sha == self.content
            })?;
        let tag = tags::repo::format::decode(&bytes).ok()?;
        if tag.key != self.key || tags::repo::format::encode(&tag) != bytes {
            return None;
        }
        if let Body::Tree(tree) = &tag.body
            && !tree.raws.iter().all(|r| repo.has_raw(r))
        {
            return None;
        }
        Some((tag, bytes))
    }

    /// Its line in the file; `None` for a receipt a line cannot hold.
    fn line(&self, fp: &InputsHash) -> Option<String> {
        let plain = |s: &str| !s.contains(['\t', '\n', '\r']);
        if self.key.group != SND || !plain(&self.key.path) || !self.notes.iter().all(|n| plain(n)) {
            return None;
        }
        let mut s = format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}",
            fp.hex(),
            self.key.path,
            self.converter,
            self.output.hex(),
            tags::repo::hex(&self.content),
            self.bytes,
            self.longest_ms
        );
        for n in &self.notes {
            s.push('\t');
            s.push_str(n);
        }
        s.push('\n');
        Some(s)
    }

    fn parse(line: &str) -> Option<(InputsHash, Self)> {
        let mut f = line.split('\t');
        let fp = InputsHash::parse(f.next()?)?;
        let path = f.next()?;
        let converter = f.next()?.parse().ok()?;
        let output = InputsHash::parse(f.next()?)?;
        let content = InputsHash::parse(f.next()?)?.0;
        let bytes = f.next()?.parse().ok()?;
        let longest_ms = f.next()?.parse().ok()?;
        let notes = f.map(str::to_owned).collect();
        let key = TagKey::new(SND, path);
        Some((fp, Self { key, converter, output, content, bytes, longest_ms, notes, fresh: false }))
    }
}

/// Every receipt, by fingerprint.
#[derive(Default)]
pub(crate) struct SoundMemo {
    receipts: BTreeMap<InputsHash, SoundReceipt>,
    /// Serve the receipts read from the file: not under `--force`, which
    /// converts each sound again the first time this run meets it.
    serve_loaded: bool,
}

impl SoundMemo {
    /// The memo in `dir` (`<store>/halo3`); empty when there is none. A
    /// line that does not read is left out.
    pub(crate) fn load(dir: &Path, force: bool) -> Self {
        let mut memo = Self { receipts: BTreeMap::new(), serve_loaded: !force };
        if let Ok(text) = hostfs::read_to_string(dir.join(FILE)) {
            memo.receipts.extend(text.lines().filter_map(SoundReceipt::parse));
        }
        memo
    }

    /// The receipt this run may put `fp` from.
    pub(crate) fn serves(&self, fp: &InputsHash) -> Option<&SoundReceipt> {
        self.receipts.get(fp).filter(|r| self.serve_loaded || r.fresh)
    }

    /// Whether `adding` more receipts fit.
    pub(crate) fn has_room(&self, adding: usize) -> bool {
        self.receipts.len() + adding < MAX_RECEIPTS
    }

    /// Keeps `receipts`, each replacing one of the same fingerprint.
    pub(crate) fn extend(&mut self, receipts: Vec<(InputsHash, SoundReceipt)>) {
        self.receipts.extend(receipts);
    }

    /// Writes the memo to `dir`, replacing the file whole.
    pub(crate) fn save(&self, dir: &Path) -> std::io::Result<()> {
        let text: String = self.receipts.iter().filter_map(|(fp, r)| r.line(fp)).collect();
        hostfs::create_dir_all(dir)?;
        let tmp = dir.join(format!("{FILE}.tmp"));
        hostfs::write(&tmp, text)?;
        hostfs::rename(&tmp, dir.join(FILE))
    }
}
