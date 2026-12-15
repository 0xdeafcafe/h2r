//! The own sounds of an imported Vista map, settled into the map's one
//! sound gestalt.
//!
//! A `snd!` is 20 bytes of indices into its map's `ugh!`. A Vista
//! multiplayer map owns a few sounds and a small gestalt of its own that
//! covers only those; the sounds it names in the shared map index the
//! shared gestalt, which the base serves. [`settle`] appends each own
//! sound's rows from the own gestalt to the set's (the base's) with
//! `tag_writers::sounds::repo::RepoSounds`, copies its chunks' resources
//! into the set and rewrites the sound's indices.
//!
//! | `snd!` +5 compression, +4 encoding | Bytes on file | Settled |
//! |---|---|---|
//! | 1, 0 or 1 (Xbox ADPCM, mono or stereo), rate selector 0 to 2 | Xbox ADPCM blocks | yes |
//! | 1 or 4, 2 (codec), first chunk an ASF header | WMA in ASF | yes |
//! | 1 or 4, 2 (codec), first chunk a `MEDIATYPE_Audio` header | WMA packets behind a 0x5c-byte media-type header | refused |
//! | any other | - | refused |
//!
//! See `docs/formats/map/vista-import.md` ("Sounds").
use map::FourCC;
use map::build::{TagPayload, TagSet};
use tag_repo_build::build::SoundAnswer;
use tag_writers::sounds::convert::snd;
use tag_writers::sounds::gestalt::{ChunkPointer, blocks};
use tag_writers::sounds::repo::{Loose, RepoSounds, loose_gestalt};
use tags::bytes::u16_at;
use tags::repo::{Body, Error, LooseTag, Result, TagKey, TagSource};

/// The sound group.
pub const SND: FourCC = FourCC(*b"snd!");

/// The ASF header object's GUID: the first bytes of a WMA stream the
/// engine decodes.
pub const ASF_HEADER: [u8; 16] = [
    0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11, 0xa6, 0xd9, 0x00, 0xaa, 0x00, 0x62, 0xce, 0x6c,
];

/// DirectShow's `MEDIATYPE_Audio` GUID: the first bytes of a Vista codec
/// chunk, a flattened `AM_MEDIA_TYPE` before the WMA packets.
pub const MEDIATYPE_AUDIO: [u8; 16] = [
    0x61, 0x75, 0x64, 0x73, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
];

/// The donor name `RepoSounds` keys the own gestalt by.
const DONOR: &str = "vista map";

/// What [`settle`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settled {
    /// Own sounds whose rows were appended to the set's gestalt.
    pub sounds: usize,
    /// Chunk and extra-info resources copied into the set.
    pub chunks: usize,
    /// Their bytes.
    pub bytes: u64,
}

/// Settle `own_sounds`, each already in `set` with its indices into
/// `own_gestalt`, into the set's gestalt: their rows (playback, scale,
/// pitch ranges, permutations, chunks, custom playback, extra info,
/// promotion, import names) read from `own_gestalt` through `src` and
/// appended, their resources copied, their 20 bytes in `set` rewritten.
///
/// A sound whose bytes this engine does not decode is refused, naming the
/// sound; every refusal is listed, and `set` is unchanged then. A sound
/// the set does not hold or `src` does not serve is an error naming it.
pub fn settle(
    set: &mut TagSet,
    src: &mut dyn TagSource,
    own_gestalt: &TagKey,
    own_sounds: &[TagKey],
) -> Result<Settled> {
    if own_sounds.is_empty() {
        return Ok(Settled::default());
    }
    let held = src.read(own_gestalt)?.ok_or_else(|| {
        Error::Invalid(format!("{own_gestalt}: the map's own sound gestalt is not served"))
    })?;
    let loose = loose_gestalt(&held).map_err(|e| Error::Invalid(format!("{own_gestalt}: {e}")))?;
    let mut sounds: Vec<LooseTag> = Vec::with_capacity(own_sounds.len());
    let mut refused: Vec<String> = Vec::new();
    for key in own_sounds {
        if set.find(SND, &key.path).is_none() {
            return Err(Error::Invalid(format!("{key}: an own sound the built set does not hold")));
        }
        let tag = src
            .read(key)?
            .ok_or_else(|| Error::Invalid(format!("{key}: an own sound the map does not serve")))?;
        let header = header_of(&tag)?;
        match refusal(&header, &loose, src).map_err(|e| Error::Invalid(format!("{key}: {e}")))? {
            Some(why) => refused.push(format!("{key}: {why}")),
            None => sounds.push(tag),
        }
    }
    if !refused.is_empty() {
        return Err(Error::Invalid(format!(
            "{} own sounds do not import:\n{}",
            refused.len(),
            refused.join("\n")
        )));
    }
    let mut answer = RepoSounds::default();
    answer.from_donor(DONOR, own_gestalt.clone());
    for tag in &sounds {
        let out = answer.place(set, &mut *src, tag)?;
        let id = set.find(SND, &tag.key.path).expect("checked above");
        match &mut set.tag_mut(id).expect("found above").payload {
            TagPayload::Built(b) if b.bytes.len() >= snd::LEN && out.len() >= snd::LEN => {
                b.bytes[..snd::LEN].copy_from_slice(&out[..snd::LEN]);
            }
            _ => {
                return Err(Error::Invalid(format!(
                    "{}: the set's sound is not a built 20-byte tag",
                    tag.key
                )));
            }
        }
    }
    answer
        .finish(set)
        .map_err(|e| Error::Invalid(format!("the sound gestalt: {e}")))?;
    Ok(Settled {
        sounds: answer.merged,
        chunks: answer.raw.0,
        bytes: answer.raw.1,
    })
}

/// The 20 bytes of a `snd!` tag.
fn header_of(tag: &LooseTag) -> Result<Vec<u8>> {
    let bytes = match &tag.body {
        Body::Tree(t) => t.nodes.first().map(|n| n.bytes.clone()).unwrap_or_default(),
        Body::Alias { .. } => Vec::new(),
    };
    if bytes.len() < snd::LEN {
        return Err(Error::Invalid(format!(
            "{}: a sound of {} bytes, not 20",
            tag.key,
            bytes.len()
        )));
    }
    Ok(bytes)
}

/// Why this engine does not decode the sound `header` names in `loose`,
/// or `None` when it does.
fn refusal(header: &[u8], loose: &Loose, src: &mut dyn TagSource) -> Result<Option<String>> {
    let rate = header[snd::SAMPLE_RATE];
    let encoding = header[snd::ENCODING];
    let compression = header[snd::COMPRESSION];
    match (compression, encoding) {
        (1, 0 | 1) if rate <= 2 => Ok(None),
        (1, 0 | 1) => Ok(Some(format!(
            "Xbox ADPCM at sample rate selector {rate}, which this engine does not play"
        ))),
        (1 | 4, 2) => {
            let Some(first) = first_chunk(header, loose, src)? else {
                return Ok(None);
            };
            Ok(if first.starts_with(&ASF_HEADER) {
                None
            } else if first.starts_with(&MEDIATYPE_AUDIO) {
                Some(format!(
                    "a codec sound (compression {compression}, encoding 2) whose chunks are WMA \
                     packets behind a 0x5c-byte media-type header, not ASF; this engine decodes \
                     WMA only in ASF"
                ))
            } else {
                Some(format!(
                    "a codec sound (compression {compression}, encoding 2) whose first chunk is \
                     not ASF; this engine decodes WMA only in ASF"
                ))
            })
        }
        _ => Ok(Some(format!(
            "compression {compression} with encoding {encoding}, which this engine does not decode"
        ))),
    }
}

/// The bytes of the first chunk of the sound's first permutation, or
/// `None` when it has none.
fn first_chunk(header: &[u8], loose: &Loose, src: &mut dyn TagSource) -> Result<Option<Vec<u8>>> {
    let g = &loose.gestalt;
    let bad = |what: String| Error::Invalid(format!("the own gestalt: {what}"));
    if header[snd::PITCH_RANGE_COUNT] == 0 {
        return Ok(None);
    }
    let r = u16_at(header, snd::FIRST_PITCH_RANGE) as usize;
    if r >= g.count(blocks::PITCH_RANGES) {
        return Err(bad(format!("pitch range {r} past its {}", g.count(blocks::PITCH_RANGES))));
    }
    let range = g.element(blocks::PITCH_RANGES, r);
    if u16_at(range, 10) == 0 {
        return Ok(None);
    }
    let p = u16_at(range, 8) as usize;
    if p >= g.count(blocks::PERMUTATIONS) {
        return Err(bad(format!("permutation {p} past its {}", g.count(blocks::PERMUTATIONS))));
    }
    let perm = g.element(blocks::PERMUTATIONS, p);
    if u16_at(perm, 14) == 0 {
        return Ok(None);
    }
    let c = u16_at(perm, 12) as usize;
    let chunk = g
        .chunks
        .get(c)
        .ok_or_else(|| bad(format!("chunk {c} past its {}", g.chunks.len())))?;
    let ChunkPointer::Stored(handle) = chunk.pointer else {
        return Err(bad(format!("chunk {c} is not a stored pointer")));
    };
    if handle >> 30 != 0 {
        return Err(bad(format!(
            "chunk {c} is in a shared cache ({handle:#010x}), which the import does not read for a codec check"
        )));
    }
    let raw = loose
        .raws
        .get(handle as usize)
        .ok_or_else(|| bad(format!("chunk {c} names resource handle {handle}")))?;
    Ok(Some(src.raw(raw)?))
}
