//! Importing a WAV as a `snd!`: what the `sound` builder writes for an item
//! with a `tag` (docs/apps/studio/studio-redesign.md, "The build").
//!
//! A clip of any rate is resampled to the nearest rate the `snd!`'s format
//! field names that is not below it ([`target_rate`]: 22,050, 32,000 or
//! 44,100 Hz), kept mono or stereo, and encoded as Xbox ADPCM
//! (`audio::adpcm::encode`) in whole blocks. The bytes are cut into
//! [`CHUNK_LEN`] chunks that join the map as raw resources, and the sound's
//! rows join the map's one `ugh!` gestalt: a playback, a scale, a pitch
//! range, a permutation and its chunks. The gestalt is read from the set
//! (or started empty), extended and written back in the same slot, so the
//! rows of every sound already in it, and the raw their chunks point at, are
//! kept as they are.
//!
//! [`tag_writers::sounds`] appends the rows and writes the gestalt indices.
//! [`merge_sound`] imports a retail sound and its rows from a donor map.
use audio::resample::resample_sinc;
use tag_writers::sounds::convert::{CHUNK_LEN, PermutationOut, RangeOut, snd};
use tag_writers::sounds::gestalt::{DEFAULT_NAME, SoundGestalt, UGH};
use tag_writers::sounds::mouth::{self, Given};
use tag_writers::sounds::{ConvertedSound, H2_NAMES, install_sounds};
use map::FourCC;
pub use tag_writers::sounds::{MergeMap, merge_sound};
use map::ResourceFile;
use map::build::RawRef;
use tags::repo::TagKey;

use crate::build::Cx;

const SND: FourCC = FourCC(*b"snd!");

/// The class of a `sound` item's `snd!`: it takes the class's distances and
/// plays at full volume anywhere, which suits a sound that is heard rather
/// than placed.
pub const DEFAULT_CLASS: u8 = 51;
/// Its name.
pub const DEFAULT_CLASS_NAME: &str = "ui";

/// The classes of a sound that moves the mouth of who says it: the ones the
/// game's own sound classes have `is_speech` on (`sncl` row `+8`, bit 1).
/// Every line of the disc is in one, and the game reads no mouth for a
/// sound of another.
pub const SPOKEN_CLASSES: [u8; 5] = [19, 45, 46, 47, 48];

/// Whether a sound of `class` moves a mouth with the game's own sound
/// classes.
pub fn speaks(class: u8) -> bool {
    SPOKEN_CLASSES.contains(&class)
}

/// The mouth heard in a line that is added without one: how open its shapes
/// are over time (`sound_edit::mouth`).
pub fn heard(clip: &Clip) -> Result<sound_edit::Mouth, String> {
    let wave = sound_edit::Wave { channels: clip.channels, rate: clip.rate, pcm: clip.pcm.clone() };
    let ticks = sound_edit::lipsync::ticks(clip.frames(), clip.rate);
    sound_edit::mouth::hear(&wave, ticks, &Default::default()).map(|h| sound_edit::Mouth::Keys(h.keys))
}

/// Samples of a clip: 16-bit, interleaved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clip {
    /// 1 or 2.
    pub channels: u16,
    /// Frames per second.
    pub rate: u32,
    pub pcm: Vec<i16>,
}

impl Clip {
    pub fn frames(&self) -> usize {
        self.pcm.len() / usize::from(self.channels.max(1))
    }
}

/// A clip as the game reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Encoded {
    /// `snd!` +3: 0 22,050 Hz, 1 44,100 Hz, 2 32,000 Hz.
    pub rate_code: u8,
    pub rate: u32,
    pub channels: u16,
    /// Frames of the clip at `rate`, before the last block was padded.
    pub frames: usize,
    /// Xbox ADPCM, whole blocks.
    pub adpcm: Vec<u8>,
}

/// The sidecar of a `sound` item whose WAV is `source`: `<stem>.sound.yaml`
/// beside it. It holds `class:` (a name or number) and is a `data` item of
/// the package.
pub fn sidecar_path(source: &str) -> String {
    let stem = match source.rsplit_once('.') {
        Some((stem, ext)) if !ext.contains('/') => stem,
        _ => source,
    };
    format!("{stem}.sound.yaml")
}

/// A 16-bit PCM WAV file as a clip.
pub fn read_wav(bytes: &[u8]) -> Result<Clip, String> {
    crate::sound::read_clip(bytes)
}

/// The class named `text`, or a number, as `snd!` +2.
pub fn class_of(text: &str) -> Result<u8, String> {
    let t = text.trim();
    if let Ok(n) = t.parse::<u8>() {
        return match H2_NAMES.get(usize::from(n)).copied().flatten() {
            Some(_) => Ok(n),
            None => Err(format!("{n} is not a sound class")),
        };
    }
    H2_NAMES
        .iter()
        .position(|n| n.is_some_and(|n| n.eq_ignore_ascii_case(t)))
        .map(|i| i as u8)
        .ok_or_else(|| format!("{t:?} is not a sound class: one of {}", class_names()))
}

/// The name of class `n` (`snd!` +2), if it has one.
pub fn class_name(n: u8) -> Option<&'static str> {
    H2_NAMES.get(usize::from(n)).copied().flatten()
}

/// Every class name, for an error.
pub fn class_names() -> String {
    H2_NAMES
        .iter()
        .flatten()
        .copied()
        .collect::<Vec<_>>()
        .join(", ")
}

/// The rate a clip of `rate` Hz is converted to, with its `snd!` code: the
/// nearest of the three the format holds that is not below it, or the
/// highest.
pub fn target_rate(rate: u32) -> (u8, u32) {
    if rate <= 22_050 {
        (0, 22_050)
    } else if rate <= 32_000 {
        (2, 32_000)
    } else {
        (1, 44_100)
    }
}

/// Resample and encode `clip`.
pub fn encode(clip: &Clip) -> Result<Encoded, String> {
    encode_at(clip, target_rate(clip.rate), clip.channels)
}

/// Encode `clip` at the rate `(code, hz)` with `out_channels` (1 or 2): a
/// mono clip is doubled to stereo when asked, a stereo one is never mixed
/// down.
fn encode_at(clip: &Clip, (rate_code, rate): (u8, u32), out_channels: u16) -> Result<Encoded, String> {
    if !(1..=2).contains(&clip.channels) {
        return Err(format!("{} channels: a sound is mono or stereo", clip.channels));
    }
    if clip.rate == 0 || clip.frames() == 0 {
        return Err("the clip is empty".into());
    }
    if out_channels < clip.channels || out_channels > 2 {
        return Err(format!("{} channels cannot be written as {out_channels}", clip.channels));
    }
    let doubled;
    let clip = if out_channels > clip.channels {
        doubled = Clip {
            channels: 2,
            rate: clip.rate,
            pcm: clip.pcm.iter().flat_map(|&s| [s, s]).collect(),
        };
        &doubled
    } else {
        clip
    };
    let channels = usize::from(clip.channels);
    let pcm: Vec<i16> = if clip.rate == rate {
        clip.pcm.clone()
    } else {
        let src: Vec<f32> = clip.pcm.iter().map(|&s| f32::from(s) / 32768.0).collect();
        resample_sinc(&src, channels, clip.rate, rate)
            .into_iter()
            .map(|v| (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16)
            .collect()
    };
    let frames = pcm.len() / channels;
    if frames == 0 {
        return Err("the clip is shorter than one frame at the sound's rate".into());
    }
    let adpcm = audio::adpcm::encode(&pcm, channels).map_err(|e| e.to_string())?;
    Ok(Encoded {
        rate_code,
        rate,
        channels: clip.channels,
        frames,
        adpcm,
    })
}

/// The sound as the converter's model of one: a `snd!` header with its
/// gestalt indices unset, one pitch range of one permutation, called `name`.
pub fn converted(name: &str, class: u8, e: &Encoded) -> ConvertedSound {
    let millis = e.frames as u64 * 1000 / u64::from(e.rate);
    let mut header = [0u8; snd::LEN];
    let flags = snd::CLASS_MIN_DISTANCE | snd::CLASS_MAX_DISTANCE | snd::NO_CONE;
    header[snd::FLAGS..snd::FLAGS + 2].copy_from_slice(&flags.to_le_bytes());
    header[snd::CLASS] = class;
    header[snd::SAMPLE_RATE] = e.rate_code;
    header[snd::ENCODING] = (e.channels - 1) as u8;
    header[snd::COMPRESSION] = 1;
    header[snd::PITCH_RANGE_COUNT] = 1;
    header[snd::PROMOTION] = 0xff;
    header[snd::CUSTOM_PLAYBACK] = 0xff;
    header[snd::EXTRA_INFO..snd::EXTRA_INFO + 2].copy_from_slice(&0xffffu16.to_le_bytes());
    header[snd::MAX_PLAY_TIME..].copy_from_slice(&(millis as u32).to_le_bytes());
    // Distances come from the class (the flags above); no gain, no bend.
    let playback = [0u8; 0x38];
    let mut scale = [0u8; 0x14];
    scale[0x0c..0x10].copy_from_slice(&1.0f32.to_le_bytes());
    scale[0x10..0x14].copy_from_slice(&1.0f32.to_le_bytes());
    ConvertedSound {
        header,
        playback,
        scale,
        ranges: vec![RangeOut {
            name: String::new(),
            parameters: [0; 10],
            permutations: vec![PermutationOut {
                name: name.to_owned(),
                skip_fraction: 0,
                gain: 0,
                time_ms: u16::try_from(millis).unwrap_or(u16::MAX),
                mouth: Vec::new(),
                facial: Vec::new(),
                chunks: e.adpcm.chunks(CHUNK_LEN).map(<[u8]>::to_vec).collect(),
            }],
        }],
        promotion: None,
    }
}

/// What a sidecar says of how a sound is heard, over what the sound or its
/// class has.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Heard {
    /// At its loudest up to the first, silent past the second, world units.
    pub distance: Option<[f64; 2]>,
    /// How much lower and higher it may play each time, cents.
    pub pitch_cents: Option<[i16; 2]>,
    pub volume_db: Option<[f64; 2]>,
    pub format: Option<sound_edit::GameFormat>,
}

impl Heard {
    pub fn of(doc: &sound_edit::SoundDoc) -> Self {
        Self { distance: doc.distance, pitch_cents: doc.pitch_cents, volume_db: doc.volume_db, format: doc.format }
    }

    /// Written into the sound's playback row: its distances (`+0`, `+4`),
    /// which the flags then no longer take from the class, and the bounds of
    /// its pitch (`+0x18`, `+0x1a`).
    fn put(self, sound: &mut ConvertedSound) {
        if let Some([near, far]) = self.distance {
            sound.playback[..4].copy_from_slice(&(near as f32).to_le_bytes());
            sound.playback[4..8].copy_from_slice(&(far as f32).to_le_bytes());
            let at = snd::FLAGS..snd::FLAGS + 2;
            let flags = u16::from_le_bytes([sound.header[at.start], sound.header[at.start + 1]]);
            let own = flags & !(snd::CLASS_MIN_DISTANCE | snd::CLASS_MAX_DISTANCE);
            sound.header[at].copy_from_slice(&own.to_le_bytes());
        }
        if let Some([low, high]) = self.volume_db {
            sound.playback[0x10..0x14].copy_from_slice(&(low as f32).to_le_bytes());
            sound.playback[0x14..0x18].copy_from_slice(&((high - low) as f32).to_le_bytes());
        }
        if let Some([low, high]) = self.pitch_cents {
            sound.playback[0x18..0x1a].copy_from_slice(&low.to_le_bytes());
            sound.playback[0x1a..0x1c].copy_from_slice(&high.to_le_bytes());
        }
    }
}

/// Write `takes` into the build as the `snd!` at `path`, and its rows into
/// the map's gestalt (made if the map has none). A sound of one take gives it
/// its own name.
pub fn install(cx: &mut Cx<'_>, path: &str, takes: &[Part], class: u8, heard: Heard) -> Result<(), String> {
    let key = Cx::key(SND, path);
    cx.check_free(&key)?;
    let mut sound = made(class, takes, heard.format)?;
    if let [range] = sound.ranges.as_mut_slice()
        && let [only] = range.permutations.as_mut_slice()
    {
        key.path.rsplit('\\').next().unwrap_or(&key.path).clone_into(&mut only.name);
    }
    heard.put(&mut sound);
    // The gestalt this sound joins, as the build first found it.
    let before = SoundGestalt::slot(cx.set).and_then(|slot| {
        let slot = &cx.set.slots[slot];
        Some((slot.tag.as_ref()?.id, slot.name.clone()))
    });
    if let Some((id, _)) = &before {
        cx.touch(*id)?;
    }
    let ids = install_sounds(cx.set, vec![(key.path.clone(), sound)])
        .map_err(|e| format!("writing sound {key}: {e}"))?;
    let id = *ids.first().ok_or("the sound was not installed")?;
    cx.note_added(&key, id);
    match before {
        Some((_, Some(name))) => cx.note_changed(&TagKey::new(UGH, name)),
        Some((_, None)) => {}
        None => {
            if let Some(ugh) = SoundGestalt::slot(cx.set)
                .and_then(|s| cx.set.slots[s].tag.as_ref().map(|t| t.id))
            {
                cx.note_added(&TagKey::new(UGH, DEFAULT_NAME), ugh);
            }
        }
    }
    Ok(())
}

/// One permutation of a sound: its name, pitch range, samples, gain (dB,
/// the permutation's `+4`), skip fraction (0 to 1) and mouth curve (30 Hz
/// aperture bytes; empty for an unvoiced line).
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub name: String,
    /// The first is of range 0, and each range follows the one before it.
    pub range: usize,
    pub clip: Clip,
    pub gain_db: f64,
    pub skip_fraction: f64,
    pub mouth: Vec<u8>,
}

impl Part {
    /// `clip` as it is, said by nobody.
    pub fn of(name: &str, clip: Clip) -> Self {
        Part { name: name.to_owned(), range: 0, clip, gain_db: 0.0, skip_fraction: 0.0, mouth: Vec::new() }
    }
}

/// `parts` as the one format every permutation of a sound is written in: the
/// rate the fastest part needs ([`target_rate`]), stereo when any part is.
fn encode_all(parts: &[Part], format: Option<sound_edit::GameFormat>) -> Result<Vec<Encoded>, String> {
    let (rate, channels) = if let Some(format) = format {
        format.check()?;
        (format.rate, format.channels)
    } else {
        let rate = parts.iter().map(|p| p.clip.rate).max().unwrap_or(0);
        let channels = parts.iter().map(|p| p.clip.channels).max().unwrap_or(1);
        (rate, channels)
    };
    let format = target_rate(rate);
    parts
        .iter()
        .map(|p| {
            let clip = &p.clip;
            let mono;
            let clip = if channels == 1 && clip.channels == 2 {
                let pcm = clip.pcm.as_chunks::<2>().0.iter().map(|&[l, r]| ((i32::from(l) + i32::from(r)) / 2) as i16).collect();
                mono = Clip { channels: 1, rate: clip.rate, pcm };
                &mono
            } else {
                clip
            };
            encode_at(clip, format, channels).map_err(|e| format!("{}: {e}", p.name))
        })
        .collect()
}

/// The sound `parts` make, with no more said of it than a new one has: its
/// ranges have no name, and their parameters are zero.
fn made(class: u8, parts: &[Part], format: Option<sound_edit::GameFormat>) -> Result<ConvertedSound, String> {
    let encoded = encode_all(parts, format)?;
    let (first, first_name) = encoded
        .first()
        .zip(parts.first())
        .map(|(e, p)| (e, p.name.as_str()))
        .ok_or("a sound needs one permutation at least")?;
    let mut sound = converted(first_name, class, first);
    sound.ranges.clear();
    let mut longest = 0;
    for (part, e) in parts.iter().zip(&encoded) {
        if part.range == sound.ranges.len() {
            sound.ranges.push(RangeOut { name: String::new(), parameters: [0; 10], permutations: Vec::new() });
        }
        let last = sound.ranges.len();
        let range = sound.ranges.last_mut().filter(|_| part.range + 1 == last);
        let range = range.ok_or_else(|| format!("{}: pitch range {} does not follow the one before it", part.name, part.range))?;
        let millis = e.frames as u64 * 1000 / u64::from(e.rate);
        longest = longest.max(millis);
        range.permutations.push(PermutationOut {
            name: part.name.clone(),
            skip_fraction: (part.skip_fraction.clamp(0.0, 1.0) * 32767.0).round() as i16,
            gain: part.gain_db.round().clamp(-128.0, 127.0) as i8,
            time_ms: u16::try_from(millis).unwrap_or(u16::MAX),
            mouth: part.mouth.clone(),
            facial: Vec::new(),
            chunks: e.adpcm.chunks(CHUNK_LEN).map(<[u8]>::to_vec).collect(),
        });
    }
    let ranges = sound.ranges.len();
    sound.header[snd::PITCH_RANGE_COUNT] =
        u8::try_from(ranges).map_err(|_| format!("{ranges} pitch ranges: a sound has 255 at most"))?;
    sound.header[snd::MAX_PLAY_TIME..snd::MAX_PLAY_TIME + 4].copy_from_slice(&(longest as u32).to_le_bytes());
    Ok(sound)
}

/// The import name of row `n` of the gestalt's names, or none where it or
/// its text is not there.
fn import_name(gestalt: &SoundGestalt, strings: &[Option<String>], n: usize) -> String {
    use tag_writers::sounds::gestalt::blocks;
    if n >= gestalt.count(blocks::IMPORT_NAMES) {
        return String::new();
    }
    let id = gestalt.element(blocks::IMPORT_NAMES, n);
    // A string ID: its index is the low 24 bits.
    let index = u32::from_le_bytes([id[0], id[1], id[2], 0]) as usize;
    strings.get(index).cloned().flatten().unwrap_or_default()
}

/// The sound `parts` make, a permutation each in the pitch range it says,
/// over `old`, the `snd!` bytes it replaces: its flags and class are kept
/// (`class` names another), its playback and scale rows are copied from
/// `gestalt` so its gain, pitch and distances stay, and its rate,
/// encoding, compression and length are the parts'. Each range keeps its
/// name (out of `strings`, the map's) and the pitches it plays, and the
/// sound its custom playback. A range that is left out is gone from it, and
/// then so is its promotion, whose rules count its ranges. What a Halo 1 sound
/// says of its promotion past its header is not kept.
pub fn replacement(
    old: &[u8],
    gestalt: &SoundGestalt,
    strings: &[Option<String>],
    parts: &[Part],
    class: Option<u8>,
) -> Result<ConvertedSound, String> {
    replacement_at(old, gestalt, strings, parts, class, None)
}

fn replacement_at(
    old: &[u8],
    gestalt: &SoundGestalt,
    strings: &[Option<String>],
    parts: &[Part],
    class: Option<u8>,
    format: Option<sound_edit::GameFormat>,
) -> Result<ConvertedSound, String> {
    use tag_writers::sounds::gestalt::blocks;
    if old.len() < snd::LEN {
        return Err(format!("the sound it replaces is {} bytes, not a snd!", old.len()));
    }
    let half = |b: &[u8], at: usize| usize::from(u16::from_le_bytes([b[at], b[at + 1]]));
    let mut sound = made(class.unwrap_or(old[snd::CLASS]), parts, format)?;
    sound.header[snd::FLAGS..snd::FLAGS + 2].copy_from_slice(&old[snd::FLAGS..snd::FLAGS + 2]);
    let had = usize::from(old[snd::PITCH_RANGE_COUNT]);
    if sound.ranges.len() > had.max(1) {
        return Err(format!("{} pitch ranges: the sound has {had}", sound.ranges.len()));
    }
    let first = half(old, snd::FIRST_PITCH_RANGE);
    for (n, range) in sound.ranges.iter_mut().enumerate().take(had) {
        if first + n >= gestalt.count(blocks::PITCH_RANGES) {
            break;
        }
        // Its name, then its parameters.
        let row = gestalt.element(blocks::PITCH_RANGES, first + n);
        range.name = import_name(gestalt, strings, half(row, 0));
        let parameters = half(row, 2);
        if parameters < gestalt.count(blocks::PITCH_RANGE_PARAMETERS) {
            range.parameters.copy_from_slice(gestalt.element(blocks::PITCH_RANGE_PARAMETERS, parameters));
        }
    }
    // Both are rows of the gestalt, which keeps them where they are.
    let mut keep = |at: usize, block: usize| {
        if usize::from(old[at]) < gestalt.count(block) {
            sound.header[at] = old[at];
        }
    };
    keep(snd::CUSTOM_PLAYBACK, blocks::CUSTOM_PLAYBACKS);
    if sound.ranges.len() == had {
        keep(snd::PROMOTION, blocks::PROMOTIONS);
    }
    let playback = half(old, snd::PLAYBACK);
    if playback < gestalt.count(blocks::PLAYBACKS) {
        sound.playback.copy_from_slice(gestalt.element(blocks::PLAYBACKS, playback));
    }
    let scale = usize::from(old[snd::SCALE]);
    if scale != 0xff && scale < gestalt.count(blocks::SCALES) {
        sound.scale.copy_from_slice(gestalt.element(blocks::SCALES, scale));
    }
    Ok(sound)
}

/// Write `parts` over the map's `snd!` at `path`, in place: the tag keeps
/// its datum, so everything that names it plays the new samples. Its rows
/// join the gestalt as an added sound's do ([`install`]); the old rows and
/// raw stay where they were, unused. See [`replacement`] for what is kept.
pub fn replace(cx: &mut Cx<'_>, path: &str, parts: &[Part], class: Option<u8>, heard: Heard) -> Result<(), String> {
    let key = Cx::key(SND, path);
    let id = cx.replace_in_place(&key)?;
    cx.touch(id)?;
    let old = cx.read_block(id)?.bytes;
    let gestalt = SoundGestalt::from_set(cx.set).map_err(|e| format!("the map's sound gestalt: {e}"))?;
    let mut sound = replacement_at(&old, &gestalt, &cx.set.strings, parts, class, heard.format)?;
    heard.put(&mut sound);
    let ugh = SoundGestalt::slot(cx.set).and_then(|slot| {
        let slot = &cx.set.slots[slot];
        Some((slot.tag.as_ref()?.id, slot.name.clone()))
    });
    if let Some((ugh, _)) = &ugh {
        cx.touch(*ugh)?;
    }
    let ids = install_sounds(cx.set, vec![(key.path.clone(), sound)])
        .map_err(|e| format!("replacing sound {key}: {e}"))?;
    if ids.first() != Some(&id) {
        return Err(format!("replacing sound {key}: the sound was written to another tag"));
    }
    cx.note_changed(&key);
    if let Some((_, Some(name))) = ugh {
        cx.note_changed(&TagKey::new(UGH, name));
    }
    let hash = crate::hash::tag_hash(cx.set, id).ok_or("the replaced sound is not in the map")?;
    cx.note_replaced(&key, hash);
    Ok(())
}

/// Give takes of the map's `snd!` at `path` the curves of `mouths`. Its
/// audio, its other takes' curves and every facial sequence stay as they
/// are, and so does its datum: only its rows in the gestalt are written
/// again ([`tag_writers::sounds::mouth::give`]). Of a sound with its mouths
/// in a shared cache the file has them all.
pub fn give_mouths(cx: &mut Cx<'_>, path: &str, mouths: &sound_edit::Mouths) -> Result<(), String> {
    let key = Cx::key(SND, path);
    let id = cx.replace_in_place(&key)?;
    cx.touch(id)?;
    let mut sound = cx.read_block(id)?;
    if sound.bytes.len() < snd::LEN {
        return Err(format!("{key} is {} bytes, not a snd!", sound.bytes.len()));
    }
    let failed = |e: tag_writers::sounds::Error| format!("giving {key} a mouth: {e}");
    let slot = SoundGestalt::slot(cx.set).ok_or("the map has no sound gestalt")?;
    let slot = &cx.set.slots[slot];
    let ugh = slot.tag.as_ref().map(|t| t.id).ok_or("the map has no sound gestalt")?;
    let named = slot.name.clone();
    cx.touch(ugh)?;
    let mut gestalt = SoundGestalt::from_set(cx.set).map_err(failed)?;
    let own = mouth::resource(&gestalt, &sound.bytes).map_err(failed)?;
    let held = match own.filter(|_| !mouths.whole) {
        None => None,
        Some((at, len)) => Some(raw_of(cx, at, len).map_err(|e| format!("reading the mouths {key} has: {e}"))?),
    };
    let given: Vec<Given> = mouths
        .takes
        .iter()
        .map(|t| Given { range: t.range, permutation: t.permutation, curve: t.curve.clone(), facial: t.facial.clone() })
        .collect();
    mouth::give(&mut gestalt, cx.set, &mut sound.bytes, held.as_deref(), &given).map_err(failed)?;
    gestalt.install(cx.set, DEFAULT_NAME).map_err(failed)?;
    cx.write_block(id, &key, sound)?;
    cx.note_set(&key, "mouth");
    if let Some(name) = named {
        cx.note_changed(&TagKey::new(UGH, name));
    }
    Ok(())
}

/// The `len` bytes of a resource of the map.
fn raw_of(cx: &Cx<'_>, at: RawRef, len: usize) -> Result<Vec<u8>, String> {
    match at {
        RawRef::Local(raw) => {
            let bytes = cx.set.raw.get(raw.0).and_then(|r| r.bytes.get(..len));
            bytes.map(<[u8]>::to_vec).ok_or_else(|| "they end before they should".into())
        }
        RawRef::External { file: ResourceFile::Local, offset } => cx.read_prefix(u64::from(offset), len),
        RawRef::External { .. } => Err(
            "they are in a shared cache, which this map does not hold. A file with every mouth of the sound says whole: true".into(),
        ),
        RawRef::Null => Err("there is nothing there".into()),
    }
}
