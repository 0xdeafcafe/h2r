//! Halo 3 sounds as Halo 2 sounds for the store (docs/games/h3/sound.md).
//!
//! | Halo 3 | Halo 2 | How |
//! |---|---|---|
//! | `snd!` through `ugh!` ([`h3_map::sound`]) | `snd!` with its gestalt rows as a payload ([`h1_assets::sounds::payload`]) | each permutation's XMA2 decoded ([`xma::decode`]), four and six channels mixed to two, resampled when its rate is 48 kHz, encoded as Xbox ADPCM ([`audio::adpcm::encode`]), cut into [`CHUNK_LEN`] chunks |
//! | `lsnd` | `lsnd` ([`Looping::to_h2`]) | flags, distances, tracks (gain, fades, the five sounds, output effect) and detail sounds; each sound a reference to its `halo3\` key |
//! | `snde` | `snde` | the same `0x48` layout, big-endian to little-endian |
//!
//! The build on load places a stored `snd!` as it places a Halo 1 one
//! (`h1_assets::sounds::store::place`): its rows join the map's gestalt and
//! its chunks the map's raw resources. A Halo 2 sound is mono or stereo
//! Xbox ADPCM at 22,050, 32,000 or 44,100 Hz, so a four-channel sound is
//! mixed down (front and rear of each side averaged) and a 48 kHz one is
//! resampled to 44,100 Hz; each is in the sound's report. A 5.1 sound, a
//! codec other than XMA2, and a class Halo 2 has no name for are named
//! errors.

use std::collections::HashMap;
use std::io::{Read, Seek};

use h1_assets::models::{Converted, SELF_ID};
use h1_assets::sounds::convert::{CHUNK_LEN, ConvertedSound, PermutationOut, RangeOut, snd};
use h1_assets::sounds::mouth::MOST_PERMUTATIONS;
use h1_assets::sounds::looping::{Detail, Looping, SNDE_LEN, Track};
use h1_store::key::Game;
use h1_store::{Built, Inputs, InputsHash, Outcome, Refs};
use h3_map::mouth::{Face, PHONEMES};
use h3_map::resource::{MapSet, Play, Zone};
use h3_map::sound::{Chunk, Gestalt, Permutation, Sound, XMA2, available_samples};
use h3_map::tag::{Struct, Tag, TagRef};
use h3_map::{FourCc, H3Map, TagId};
use map::FourCC;
use map::build::Block;
use tags::repo::TagKey;

use crate::store::{Ctx, Sink, key};
use crate::{Error, Result};

/// ADPCM frames per block: a permutation whose length is not a multiple
/// is padded to one by the encoder.
pub const BLOCK_FRAMES: usize = 64;

/// Raised when a converted sound's bytes change for the same source sound:
/// this module's conversion, the XMA2 decoder (`xma`), the ADPCM encoder
/// (`audio::adpcm`), the payload (`h1_assets::sounds`) or the tag layout
/// (`h1_store::Built`). The import's sound memo keys on it, not on the
/// import's converter version, so a sound met again is not decoded again
/// (docs/games/h3/import.md, "Sound and bitmap memos"). A line's mouths are
/// part of the source, so a sound without them keeps its memo.
pub const OUTPUT_VERSION: u32 = 1;

const SND: FourCC = FourCC(*b"snd!");
const LSND: FourCC = FourCC(*b"lsnd");
const SNDE: FourCC = FourCC(*b"snde");

/// What one permutation became.
#[derive(Debug, Clone, PartialEq)]
pub struct PermutationReport {
    /// Its import name.
    pub name: String,
    /// Channels decoded, and channels stored.
    pub channels: (u16, u16),
    /// Frames stored (per channel), at [`SoundReport::rate`].
    pub frames: usize,
    /// Frames of padding the last ADPCM block took.
    pub padded: usize,
    /// ADPCM bytes.
    pub bytes: usize,
    /// The Halo 3 sample size field (frames at the source rate).
    pub sample_size: u32,
}

/// What a sound became.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SoundReport {
    /// The Halo 3 tag path.
    pub name: String,
    /// The source rate and the stored rate (Hz).
    pub rates: (u32, u32),
    /// Each permutation, pitch range by pitch range.
    pub permutations: Vec<PermutationReport>,
    /// What changed on the way (a mix-down, a resample).
    pub notes: Vec<String>,
}

impl SoundReport {
    /// Bytes over every permutation.
    pub fn bytes(&self) -> usize {
        self.permutations.iter().map(|p| p.bytes).sum()
    }

    /// The longest permutation, milliseconds.
    pub fn longest_ms(&self) -> u64 {
        let rate = u64::from(self.rates.1.max(1));
        self.permutations
            .iter()
            .map(|p| p.frames as u64 * 1000 / rate)
            .max()
            .unwrap_or(0)
    }
}

/// A Halo 3 sound converted.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundOut {
    /// The Halo 2 sound.
    pub sound: ConvertedSound,
    /// What the conversion did.
    pub report: SoundReport,
}

/// The Halo 2 class of a Halo 3 one: Halo 3 numbers its classes as Halo 2
/// does and adds some (the LOD classes, `ambient_stationary` at 35, the
/// unused slots between the families). A number Halo 2 names is kept; a
/// number it has no name for takes the nearest class of its family
/// ([`h2_class_nearest`]); a number past Halo 2's last is a named error.
pub fn h2_class(h3: u8) -> Result<u8> {
    let names = &h1_assets::sounds::class::H2_NAMES;
    if names.get(usize::from(h3)).copied().flatten().is_some() {
        return Ok(h3);
    }
    h2_class_nearest(h3).ok_or_else(|| {
        Error::Unsupported(format!(
            "sound class {h3}: Halo 2 has no class of that number"
        ))
    })
}

/// The Halo 2 class standing in for a Halo 3-only number below Halo 2's
/// last: the detonation LOD class is a detonation, the 39..=44 slots (Halo
/// 1's first-person damage and scripted dialog) are game events, and every
/// other gap is the nearest named class below it (35, `ambient_stationary`,
/// is `ambient_machinery`).
pub fn h2_class_nearest(h3: u8) -> Option<u8> {
    let names = &h1_assets::sounds::class::H2_NAMES;
    match h3 {
        3 => Some(1),
        39..=44 => Some(50),
        n if usize::from(n) < names.len() => {
            (0..n).rev().find(|&c| names[usize::from(c)].is_some())
        }
        _ => None,
    }
}

/// The Halo 2 rate code and rate a source rate is stored at: 22,050 (0),
/// 32,000 (2) and 44,100 Hz (1) as they are, anything else at the next of
/// those not below it, or 44,100 Hz.
pub fn stored_rate(hz: u32) -> (u8, u32) {
    match hz {
        0..=22_050 => (0, 22_050),
        22_051..=32_000 => (2, 32_000),
        _ => (1, 44_100),
    }
}

/// Mixes interleaved `samples` of `channels` channels to what Halo 2
/// plays: mono and stereo as they are, four channels (front left, front
/// right, rear left, rear right: two stereo streams) to stereo, each side
/// the mean of its front and rear, and 5.1 (six channels: front left, front
/// right, centre, LFE, rear left, rear right) to stereo by the standard
/// downmix, `L + 0.707 C + 0.707 Ls` and `R + 0.707 C + 0.707 Rs` scaled by
/// 1 / 2.414 so full-scale input cannot clip; the LFE is dropped. Anything
/// else is a named error.
pub fn mix_down(samples: &[f32], channels: u16) -> Result<(u16, Vec<f32>)> {
    match channels {
        1 | 2 => Ok((channels, samples.to_vec())),
        4 => Ok((
            2,
            samples
                .chunks_exact(4)
                .flat_map(|f| [(f[0] + f[2]) * 0.5, (f[1] + f[3]) * 0.5])
                .collect(),
        )),
        6 => {
            const K: f32 = std::f32::consts::FRAC_1_SQRT_2;
            const NORM: f32 = 1.0 / (1.0 + 2.0 * K);
            Ok((
                2,
                samples
                    .chunks_exact(6)
                    .flat_map(|f| {
                        [
                            (f[0] + K * f[2] + K * f[4]) * NORM,
                            (f[1] + K * f[2] + K * f[5]) * NORM,
                        ]
                    })
                    .collect(),
            ))
        }
        n => Err(Error::Unsupported(format!(
            "{n} channels: only mono, stereo, four and six channels mix to Halo 2"
        ))),
    }
}

fn to_i16(samples: &[f32]) -> Vec<i16> {
    samples
        .iter()
        .map(|&s| (s * 32768.0).round().clamp(-32768.0, 32767.0) as i16)
        .collect()
}

fn put_f32(b: &mut [u8], at: usize, v: f32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn put_u16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

/// The Halo 2 `snd!` flags: Halo 3's bit 0 (fit to ADPCM block size, the
/// same bit), the class distances where the sound has none of its own (as
/// the Halo 1 import writes them, `h1_assets::sounds::convert::flags`),
/// and no cone when the cone is the whole sphere (half angles of π).
pub fn h2_flags(s: &Sound) -> u16 {
    let mut f = s.flags & 1;
    let p = s.playback.unwrap_or_default();
    if p.distance[0] <= 0.0 {
        f |= snd::CLASS_MIN_DISTANCE;
    }
    if p.distance[1] <= 0.0 {
        f |= snd::CLASS_MAX_DISTANCE;
    }
    let whole = |a: f32| a >= std::f32::consts::PI - 1e-3;
    if s.playback.is_none() || (whole(p.cone[0]) && whole(p.cone[1])) {
        f |= snd::NO_CONE;
    }
    f
}

/// The Halo 2 playback element (`0x38`): Halo 3's from its `+0xc` (the
/// two layouts match field for field after Halo 3's internal flags and its
/// don't-play and attack distances), little-endian.
pub fn h2_playback(s: &Sound) -> [u8; 0x38] {
    let mut b = [0u8; 0x38];
    let Some(p) = s.playback else { return b };
    put_f32(&mut b, 0x00, p.distance[0]);
    put_f32(&mut b, 0x04, p.distance[1]);
    put_f32(&mut b, 0x08, p.skip_fraction);
    put_f32(&mut b, 0x0c, p.max_bend_per_second);
    put_f32(&mut b, 0x10, p.gain);
    put_f32(&mut b, 0x14, p.gain_variance);
    put_u16(&mut b, 0x18, p.random_pitch[0] as u16);
    put_u16(&mut b, 0x1a, p.random_pitch[1] as u16);
    put_f32(&mut b, 0x1c, p.cone[0]);
    put_f32(&mut b, 0x20, p.cone[1]);
    put_f32(&mut b, 0x24, p.outer_cone_gain);
    b[0x28..0x2c].copy_from_slice(&p.flags.to_le_bytes());
    put_f32(&mut b, 0x2c, p.azimuth);
    put_f32(&mut b, 0x30, p.positional_gain);
    put_f32(&mut b, 0x34, p.first_person_gain);
    b
}

/// The Halo 2 scale element (`0x14`, the same layout): Halo 3's, with a
/// skip fraction modifier of 0 written 1 as the Halo 1 import writes it.
pub fn h2_scale(s: &Sound) -> [u8; 0x14] {
    let mut b = [0u8; 0x14];
    let sc = s.scale.unwrap_or_default();
    put_f32(&mut b, 0x00, sc.gain[0]);
    put_f32(&mut b, 0x04, sc.gain[1]);
    put_u16(&mut b, 0x08, sc.pitch[0] as u16);
    put_u16(&mut b, 0x0a, sc.pitch[1] as u16);
    put_f32(
        &mut b,
        0x0c,
        if sc.skip_fraction[0] == 0.0 {
            1.0
        } else {
            sc.skip_fraction[0]
        },
    );
    put_f32(
        &mut b,
        0x10,
        if sc.skip_fraction[1] == 0.0 {
            1.0
        } else {
            sc.skip_fraction[1]
        },
    );
    b
}

/// Converts `s`, each permutation's bytes from `bytes_of` (its chunks
/// joined, [`Sound::permutation_bytes`]).
pub fn convert(
    s: &Sound,
    bytes_of: impl FnMut(&Permutation) -> Result<Vec<u8>>,
) -> Result<SoundOut> {
    from_pcm(s, decode(s, bytes_of)?)
}

/// Every permutation of `s` as the disc holds it, by pitch range. `bytes_of`
/// is as for [`convert`].
pub fn decode(
    s: &Sound,
    mut bytes_of: impl FnMut(&Permutation) -> Result<Vec<u8>>,
) -> Result<Vec<Vec<xma::Pcm>>> {
    // The campaign Grunt jump has a segment, but every permutation
    // explicitly names a null chunk. There are no take boundaries to
    // read. Do not infer them from the segment or skip a partial table.
    if s.codec.compression == 1
        && s.max_play_time == 0
        && !s.ranges.is_empty()
        && s.ranges.iter().all(|r| {
            !r.permutations.is_empty()
                && r.permutations.iter().all(|p| {
                    p.sample_size == 0
                        && matches!(p.chunks.as_slice(), [Chunk {
                            offset: u32::MAX, size: 0, flags: 0, buffer_start: 0, buffer_end: 0,
                        }])
                })
        })
    {
        return Err(Error::EmptySound("all Xbox ADPCM takes have null chunks and zero samples".into()));
    }
    if s.codec.compression != XMA2 {
        return Err(Error::Unsupported(format!(
            "{}: compression {} (only XMA2, 7, decodes)",
            s.name, s.codec.compression
        )));
    }
    let channels = s.codec.channels()?;
    let rate = s.codec.hz()?;
    // The disc's 22.05 kHz mono XMA2 stores half-rate audio on the
    // 44.1 kHz scale-factor grid. The grid affects the bitstream parse.
    // Playback still consumes one decoded sample per 22.05 kHz tick.
    let half_rate = channels == 1 && rate == 22_050;
    let format = xma::Format {
        channels,
        sample_rate: if half_rate { 2 * rate } else { rate },
    };
    let mut pcm = Vec::with_capacity(s.ranges.len());
    for r in &s.ranges {
        let mut perms = Vec::with_capacity(r.permutations.len());
        for p in &r.permutations {
            let bytes = bytes_of(p)?;
            let invalid = |why: &str| {
                Error::Invalid(format!("{} permutation {:?}: XMA2: {why}", s.name, p.name))
            };
            let start = if half_rate {
                let [chunk] = p.chunks.as_slice() else {
                    return Err(invalid("expected one half-rate chunk"));
                };
                let start = u16::try_from(chunk.buffer_start)
                    .map_err(|_| invalid("invalid half-rate buffer start"))?;
                if p.sample_size == 0
                    || i64::from(chunk.buffer_end) - i64::from(start) != i64::from(p.sample_size)
                {
                    return Err(invalid("inconsistent half-rate sample range"));
                }
                Some(start)
            } else {
                None
            };
            let mut decoded = xma::decode_with_start(&bytes, &format, start)
                .map_err(|e| invalid(&e.to_string()))?;
            if half_rate && decoded.frames() != p.sample_size as usize {
                return Err(invalid(
                    "decoded length disagrees with half-rate sample range",
                ));
            }
            decoded.sample_rate = rate;
            perms.push(decoded);
        }
        pcm.push(perms);
    }
    Ok(pcm)
}

/// A face's shapes as the facial sequence Halo 2 plays
/// (docs/formats/tags/sound.md, "Extra infos and mouth curves"): a track for
/// each phoneme, which is a frame of the speaker's `phonemes` clip
/// (`h3_convert::faces`), with a key wherever its weight changes. Empty for
/// one with more keys than Halo 2 counts.
pub fn facial_sequence(face: &Face) -> Vec<u8> {
    /// The version the engine reads, and its keys' units.
    const VERSION: u16 = 0x96c;
    const SECONDS: f32 = 0.001;
    const WEIGHT: f32 = 10_000.0;
    let (mut tracks, mut keys) = (Vec::new(), Vec::new());
    let mut count = 0usize;
    for phoneme in 0..PHONEMES {
        let weights: Vec<f32> = face.keys.iter().map(|k| k.weight(phoneme)).collect();
        let first = count;
        for (i, key) in face.keys.iter().enumerate() {
            // A key that says none beside others that do is only a longer file.
            let near = &weights[i.saturating_sub(1)..(i + 2).min(weights.len())];
            if near.iter().all(|w| *w == 0.0) {
                continue;
            }
            keys.extend_from_slice(&key.ms.to_le_bytes());
            keys.extend_from_slice(&((weights[i] * WEIGHT).round() as i16).to_le_bytes());
            count += 1;
        }
        let (Ok(own), Ok(first)) = (i16::try_from(count - first), i16::try_from(first)) else { return Vec::new() };
        tracks.extend_from_slice(&own.to_le_bytes());
        tracks.extend_from_slice(&first.to_le_bytes());
    }
    let mut out = (PHONEMES as i16).to_le_bytes().to_vec();
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(&SECONDS.to_le_bytes());
    out.extend_from_slice(&tracks);
    out.extend_from_slice(&keys);
    out
}

/// The Halo 2 sound of `s` from its decoded permutations (`pcm[range][k]`).
pub fn from_pcm(s: &Sound, pcm: Vec<Vec<xma::Pcm>>) -> Result<SoundOut> {
    let what = |w: String| Error::Invalid(format!("{}: {w}", s.name));
    if pcm.len() != s.ranges.len() {
        return Err(what(format!(
            "{} pitch ranges decoded of {}",
            pcm.len(),
            s.ranges.len()
        )));
    }
    if s.ranges.len() > 255 {
        return Err(Error::Unsupported(format!(
            "{}: {} pitch ranges; Halo 2 counts them in a byte",
            s.name,
            s.ranges.len()
        )));
    }
    let takes: usize = s.ranges.iter().map(|r| r.permutations.len()).sum();
    let has_room = takes <= MOST_PERMUTATIONS;
    let source_rate = s.codec.hz()?;
    let (rate_code, rate) = stored_rate(source_rate);
    let mut report = SoundReport {
        name: s.name.clone(),
        rates: (source_rate, rate),
        ..SoundReport::default()
    };
    let mut ranges = Vec::with_capacity(s.ranges.len());
    let mut stored_channels = None;
    for (r, decoded) in s.ranges.iter().zip(pcm) {
        if decoded.len() != r.permutations.len() {
            return Err(what(format!(
                "{} permutations decoded of {}",
                decoded.len(),
                r.permutations.len()
            )));
        }
        let mut parameters = [0u8; 10];
        if let Some(p) = r.parameters
            && s.ranges.len() > 1
        {
            for (k, v) in p[..5].iter().enumerate() {
                put_u16(&mut parameters, 2 * k, *v as u16);
            }
        }
        let mut permutations = Vec::with_capacity(r.permutations.len());
        for (p, d) in r.permutations.iter().zip(decoded) {
            let (channels, mut samples) = mix_down(&d.samples, d.channels)?;
            if d.channels != channels && !report.notes.iter().any(|n| n.starts_with("mixed")) {
                report
                    .notes
                    .push(format!("mixed {} channels to {channels}", d.channels));
            }
            if *stored_channels.get_or_insert(channels) != channels {
                return Err(what("permutations of different channel counts".into()));
            }
            if d.sample_rate != rate {
                samples = audio::resample::resample_sinc(
                    &samples,
                    usize::from(channels),
                    d.sample_rate,
                    rate,
                );
                if !report.notes.iter().any(|n| n.starts_with("resampled")) {
                    report
                        .notes
                        .push(format!("resampled {} Hz to {rate} Hz", d.sample_rate));
                }
            }
            let frames = samples.len() / usize::from(channels);
            let adpcm = audio::adpcm::encode(&to_i16(&samples), usize::from(channels))
                .map_err(|e| what(format!("permutation {:?}: ADPCM: {e}", p.name)))?;
            let padded = frames.div_ceil(BLOCK_FRAMES) * BLOCK_FRAMES - frames;
            report.permutations.push(PermutationReport {
                name: p.name.clone(),
                channels: (d.channels, channels),
                frames,
                padded,
                bytes: adpcm.len(),
                sample_size: p.sample_size,
            });
            permutations.push(PermutationOut {
                name: p.name.clone(),
                skip_fraction: p.skip_fraction,
                gain: p.gain,
                time_ms: u16::try_from(frames as u64 * 1000 / u64::from(rate)).unwrap_or(u16::MAX),
                mouth: if has_room { p.mouth.curve.clone() } else { Vec::new() },
                facial: p.mouth.shapes().filter(|_| has_room).as_ref().map(facial_sequence).unwrap_or_default(),
                chunks: adpcm.chunks(CHUNK_LEN).map(<[u8]>::to_vec).collect(),
            });
        }
        ranges.push(RangeOut {
            name: r.name.clone(),
            parameters,
            permutations,
        });
    }
    if !has_room && s.ranges.iter().flat_map(|r| &r.permutations).any(|p| !p.mouth.is_empty()) {
        report.notes.push(format!("{takes} takes, and Halo 2 moves a mouth for {MOST_PERMUTATIONS}: none of them does"));
    }
    let channels = stored_channels.unwrap_or(match s.codec.channels()? {
        1 => 1,
        _ => 2,
    });
    let mut header = [0u8; snd::LEN];
    put_u16(&mut header, snd::FLAGS, h2_flags(s));
    header[snd::CLASS] = h2_class(s.class)?;
    header[snd::SAMPLE_RATE] = rate_code;
    header[snd::ENCODING] = (channels - 1) as u8;
    header[snd::COMPRESSION] = 1;
    header[snd::PITCH_RANGE_COUNT] = s.ranges.len() as u8;
    header[snd::PROMOTION] = 0xff;
    header[snd::CUSTOM_PLAYBACK] = 0xff;
    put_u16(&mut header, snd::EXTRA_INFO, 0xffff);
    header[snd::MAX_PLAY_TIME..].copy_from_slice(&(report.longest_ms() as u32).to_le_bytes());
    Ok(SoundOut {
        sound: ConvertedSound {
            header,
            playback: h2_playback(s),
            scale: h2_scale(s),
            ranges,
            promotion: None,
        },
        report,
    })
}

/// One stored sound.
#[derive(Debug)]
pub struct StoredSound {
    /// The store key, under `halo3`.
    pub key: TagKey,
    /// What the store did with it.
    pub outcome: Outcome,
    /// What the conversion did.
    pub report: SoundReport,
}

/// A Halo 3 looping sound read: its fields and its sounds by path.
#[derive(Debug, Clone, PartialEq)]
pub struct LoopSource {
    /// The tag path.
    pub name: String,
    /// Looping sound flags.
    pub flags: u32,
    /// Minimum and maximum distance, world units.
    pub distance: [f32; 2],
    /// The continuous damage effect's path, when it names one.
    pub damage: Option<String>,
    /// The tracks.
    pub tracks: Vec<TrackSource>,
    /// The detail sounds.
    pub details: Vec<DetailSource>,
}

/// One track: its flags, gain (dB), fades, sounds (in, loop, out,
/// alternate loop, alternate out), output effect, and the parts Halo 2's
/// converter model does not carry.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackSource {
    /// Track flags.
    pub flags: u32,
    /// Gain, decibels.
    pub gain: f32,
    /// Fade in and fade out durations, seconds.
    pub fades: [f32; 2],
    /// In, loop, out, alternate loop and alternate out sounds.
    pub sounds: [Option<String>; 5],
    /// Output effect (0 none, 1 front speakers, 2 rear speakers, ...).
    pub output_effect: u32,
    /// The alternate transition in and out sounds.
    pub transitions: [Option<String>; 2],
    /// The alternate crossfade and fade out durations.
    pub alternate: [f32; 2],
}

/// One detail sound.
#[derive(Debug, Clone, PartialEq)]
pub struct DetailSource {
    /// The sound's path.
    pub sound: Option<String>,
    /// Random period bounds, seconds.
    pub period: [f32; 2],
    /// Gain, decibels.
    pub gain: f32,
    /// Detail flags.
    pub flags: u32,
    /// Yaw bounds, radians.
    pub yaw: [f32; 2],
    /// Pitch bounds, radians.
    pub pitch: [f32; 2],
    /// Distance bounds, world units.
    pub distance: [f32; 2],
}

fn floats2(s: &Struct, name: &str) -> Result<[f32; 2]> {
    s.floats(name)
        .and_then(|f| f.try_into().ok())
        .ok_or_else(|| Error::Invalid(format!("{} has no {name}", s.def.name)))
}

fn number(s: &Struct, name: &str) -> Result<i64> {
    s.int(name)
        .ok_or_else(|| Error::Invalid(format!("{} has no {name}", s.def.name)))
}

fn real(s: &Struct, name: &str) -> Result<f32> {
    s.float(name)
        .ok_or_else(|| Error::Invalid(format!("{} has no {name}", s.def.name)))
}

fn path_of<R: Read + Seek>(
    map: &H3Map<R>,
    r: Option<&TagRef>,
    group: &str,
) -> Result<Option<String>> {
    let Some(r) = r else { return Ok(None) };
    if r.datum.is_none() {
        return Ok(None);
    }
    let got = map.tag_group(r.datum)?;
    if got != FourCc::new(group).expect("fourcc") {
        return Err(Error::Invalid(format!(
            "a reference names a {got}, not a {group}"
        )));
    }
    Ok(Some(
        map.tag_name(r.datum)
            .ok_or(h3_map::Error::TagNotFound)?
            .to_owned(),
    ))
}

/// Reads the typed `lsnd` `tag` named `name`.
pub fn read_looping<R: Read + Seek>(map: &H3Map<R>, tag: &Tag, name: &str) -> Result<LoopSource> {
    let s = &tag.root;
    let snd = |e: &Struct, f: &str| path_of(map, e.tag_ref(f), "snd!");
    let mut tracks = Vec::new();
    for t in s.block("tracks").unwrap_or_default() {
        tracks.push(TrackSource {
            flags: number(t, "flags")? as u32,
            gain: real(t, "gain")?,
            fades: [real(t, "fade_in_duration")?, real(t, "fade_out_duration")?],
            sounds: [
                snd(t, "in")?,
                snd(t, "loop")?,
                snd(t, "out")?,
                snd(t, "alternate_loop")?,
                snd(t, "alternate_out")?,
            ],
            output_effect: number(t, "output_effect")? as u32,
            transitions: [
                snd(t, "alternate_transition_in")?,
                snd(t, "alternate_transition_out")?,
            ],
            alternate: [
                real(t, "alternate_crossfade_duration")?,
                real(t, "alternate_fade_out_duration")?,
            ],
        });
    }
    let mut details = Vec::new();
    for d in s.block("detail_sounds").unwrap_or_default() {
        details.push(DetailSource {
            sound: snd(d, "sound")?,
            period: floats2(d, "random_period_bounds")?,
            gain: real(d, "detail_gain")?,
            flags: number(d, "flags")? as u32,
            yaw: floats2(d, "yaw_bounds")?,
            pitch: floats2(d, "pitch_bounds")?,
            distance: floats2(d, "distance_bounds")?,
        });
    }
    Ok(LoopSource {
        name: name.to_owned(),
        flags: number(s, "flags")? as u32,
        distance: floats2(s, "distance_bounds")?,
        damage: s
            .tag_ref("continuous_damage_effect")
            .filter(|r| !r.datum.is_none())
            .map(|r| {
                map.tag_name(r.datum)
                    .map_or_else(|| format!("{:?}", r.datum), str::to_owned)
            }),
        tracks,
        details,
    })
}

/// Halo 2's looping sound bits: flags 0 to 7 (deafening to AIs, not a
/// loop, stops music, always spatialize, synchronize playback and tracks,
/// fake spatialization, combine 3D playback), the same in both games.
pub const LOOP_FLAGS: u32 = 0xff;
/// Track flags 0 to 4, the same in both games.
pub const TRACK_FLAGS: u32 = 0x1f;
/// Detail flags Halo 2 has: 0 to 2 (don't play with or without the
/// alternate, start immediately with the loop).
pub const DETAIL_FLAGS: u32 = 0x7;

/// The Halo 2 looping sound of `src`, naming only the sounds `kept` says
/// are stored (a track's sound that is not is left null, a detail whose
/// sound is not is left out). Returns it with what it lost, named.
pub fn looping(src: &LoopSource, kept: &dyn Fn(&str) -> bool) -> (Looping, Vec<String>) {
    let mut lost = Vec::new();
    let keep = |n: &Option<String>, lost: &mut Vec<String>| -> Option<String> {
        let n = n.as_ref()?;
        if kept(n) {
            Some(n.clone())
        } else {
            lost.push(format!("{n}: did not convert; its reference is left out"));
            None
        }
    };
    if let Some(d) = &src.damage {
        lost.push(format!(
            "continuous damage effect {d}: Halo 2's looping sound names a cdmg; left out"
        ));
    }
    if src.flags & !LOOP_FLAGS != 0 {
        lost.push(format!(
            "flags {:#x}: past Halo 2's eight",
            src.flags & !LOOP_FLAGS
        ));
    }
    let mut tracks = Vec::new();
    for t in &src.tracks {
        if t.transitions.iter().any(Option::is_some) || t.alternate != [0.0, 0.0] {
            lost.push("a track's alternate transitions and crossfade: not carried".into());
        }
        let mut sounds: [Option<String>; 5] = Default::default();
        for (out, s) in sounds.iter_mut().zip(&t.sounds) {
            *out = keep(s, &mut lost);
        }
        tracks.push(Track {
            flags: t.flags & TRACK_FLAGS,
            gain_db: t.gain,
            fade_in: t.fades[0],
            fade_out: t.fades[1],
            sounds,
            output_effect: t.output_effect,
        });
    }
    let mut details = Vec::new();
    for d in &src.details {
        let Some(sound) = keep(&d.sound, &mut lost) else {
            continue;
        };
        if d.flags & !DETAIL_FLAGS != 0 {
            lost.push(format!(
                "{sound}: detail flags {:#x} (inherit scale, stop with loop): Halo 2 has no such bits",
                d.flags & !DETAIL_FLAGS
            ));
        }
        details.push(Detail {
            sound: Some(sound),
            period: d.period,
            gain_db: d.gain,
            flags: d.flags & DETAIL_FLAGS,
            yaw: d.yaw,
            pitch: d.pitch,
            distance: d.distance,
        });
    }
    lost.dedup();
    (
        Looping {
            name: src.name.clone(),
            flags: src.flags & LOOP_FLAGS,
            min_distance: src.distance[0],
            max_distance: src.distance[1],
            tracks,
            details,
            sounds: Vec::new(),
            notes: Vec::new(),
        },
        lost,
    )
}

/// The Halo 2 `snde` of a Halo 3 one: the same `0x48` fields (Halo 2's
/// layout, big-endian; intensities in decibels in both), each word
/// swapped, the two `i16` at `+4` each swapped.
pub fn environment(bytes: &[u8]) -> Result<Converted> {
    let b = bytes
        .get(..SNDE_LEN)
        .ok_or_else(|| Error::Invalid(format!("a sound environment of {} bytes", bytes.len())))?;
    let mut out = vec![0u8; SNDE_LEN];
    for at in (0..SNDE_LEN).step_by(4) {
        if at == 4 {
            out[4..6].copy_from_slice(&[b[5], b[4]]);
            out[6..8].copy_from_slice(&[b[7], b[6]]);
        } else {
            let w = u32::from_be_bytes(b[at..at + 4].try_into().expect("4"));
            out[at..at + 4].copy_from_slice(&w.to_le_bytes());
        }
    }
    Ok(Converted {
        group: SNDE,
        root: Block::new(out),
        raw: Vec::new(),
    })
}

/// Hash the address-free conversion inputs. Resource datums are map-local:
/// the bytes they resolve to and every chunk boundary are part of the key.
/// `Inputs` frames variable-length parts to distinguish names and ranges.
pub(crate) fn sound_fingerprint(s: &Sound, resource: &[u8], converter: u32) -> InputsHash {
    let mut hash = Inputs::new(converter)
        .source(s.name.as_bytes())
        .source(&s.flags.to_le_bytes())
        .source(&[s.class, s.codec.sample_rate, s.codec.encoding, s.codec.compression])
        .source(&s.max_play_time.to_le_bytes())
        .source(&[s.playback.is_some() as u8, s.scale.is_some() as u8])
        .source(&h2_playback(s))
        .source(&h2_scale(s))
        .source(&(s.ranges.len() as u64).to_le_bytes());
    for range in &s.ranges {
        hash = hash.source(range.name.as_bytes()).source(&[range.required, range.parameters.is_some() as u8]);
        if let Some(parameters) = range.parameters {
            for parameter in parameters {
                hash = hash.source(&parameter.to_le_bytes());
            }
        }
        hash = hash.source(&(range.permutations.len() as u64).to_le_bytes());
        for p in &range.permutations {
            hash = hash.source(p.name.as_bytes())
                .source(&p.skip_fraction.to_le_bytes())
                .source(&[p.gain as u8])
                .source(&p.sample_size.to_le_bytes())
                .source(&(p.chunks.len() as u64).to_le_bytes());
            if !p.mouth.is_empty() {
                hash = hash.source(&p.mouth.curve).source(&p.mouth.face.as_ref().map(facial_sequence).unwrap_or_default());
            }
            for c in &p.chunks {
                hash = hash.source(&c.offset.to_le_bytes())
                    .source(&c.size.to_le_bytes())
                    .source(&[c.flags])
                    .source(&c.buffer_start.to_le_bytes())
                    .source(&c.buffer_end.to_le_bytes());
            }
        }
    }
    hash.source(resource).finish()
}

/// A sound's description and compressed bytes, detached from the map's
/// reader and its page cache. Only this input travels to a decode worker.
pub struct SoundSource {
    key: TagKey,
    sound: Sound,
    resource: Vec<u8>,
    /// Why its mouths are left out, when they can't be read.
    mouthless: Option<String>,
}

impl SoundSource {
    /// Read one `snd!` and the sample data shared by its permutations.
    pub fn read<R: Read + Seek>(
        set: &mut MapSet<R>,
        zone: &Zone,
        play: &Play,
        gestalt: &Gestalt,
        id: TagId,
    ) -> Result<Self> {
        let name = set.main.tag_name(id).ok_or(h3_map::Error::TagNotFound)?.to_owned();
        let key = key(SND, &name)?;
        let tag = set.main.read_typed(id)?;
        let mut sound = gestalt.sound(&set.main, &tag, &name)?;
        let resource = available_samples(set, zone, play, id, &sound)
            .map_err(|e| Error::Invalid(format!("{name}: its samples: {e}")))?
            .ok_or_else(|| Error::EmptySound(format!(
                "empty resource {}, no populated entry in the disc index",
                sound.resource & 0xffff
            )))?;
        let mouthless = gestalt.voice(&mut set.main, &tag, &mut sound).err().map(|e| e.to_string());
        Ok(Self { key, sound, resource, mouthless })
    }

    /// Stable across maps when metadata and resolved sample data match.
    pub fn fingerprint(&self, converter: u32) -> InputsHash {
        sound_fingerprint(&self.sound, &self.resource, converter)
    }

    /// What the gestalt says of it.
    pub fn sound(&self) -> &Sound {
        &self.sound
    }

    /// Every permutation as the disc holds it, by pitch range ([`decode`]).
    pub fn pcm(&self) -> Result<Vec<Vec<xma::Pcm>>> {
        decode(&self.sound, |p| Ok(self.sound.permutation_bytes(&self.resource, p)?))
    }

    /// Decode, mix and encode, then pack the Halo 2 tag with its H1SD
    /// payload. Neither the map nor the store is touched here.
    pub fn convert(self) -> Result<PreparedSound> {
        let Self { key, sound, resource, mouthless } = self;
        let mut out = convert(&sound, |p| Ok(sound.permutation_bytes(&resource, p)?))?;
        out.report.notes.extend(mouthless.map(|why| format!("it moves no mouth: {why}")));
        out.prepare(key)
    }
}

impl SoundOut {
    /// Package the converted sound for a single ordered store write.
    pub fn prepare(self, key: TagKey) -> Result<PreparedSound> {
        let built = Built::new_in(
            Game::Halo3,
            key,
            &Block::new(self.sound.header.to_vec()),
            &[],
            None,
            &Refs::new(),
            Some(&self.sound.to_payload()),
        )?;
        Ok(PreparedSound { built, report: self.report })
    }
}

/// A complete sound ready to write, with no decoded PCM retained.
pub struct PreparedSound {
    built: Built,
    report: SoundReport,
}

impl PreparedSound {
    /// The output identity used by `Store::put_built`, including the
    /// payload's digest. A memo hit can repeat its normal store decision.
    pub fn stored_inputs(&self, converter: u32) -> InputsHash {
        Inputs::new(converter).source(&self.encoded()).finish()
    }

    /// The tag's bytes as the store keeps them (what [`Self::stored_inputs`]
    /// hashes).
    pub fn encoded(&self) -> Vec<u8> {
        tags::repo::format::encode(&self.built.tag)
    }

    /// Put the tag and report the sink's actual outcome, including variants.
    pub fn store(self, sink: &mut impl Sink) -> Result<StoredSound> {
        let outcome = sink.put(&self.built)?;
        Ok(StoredSound { key: self.built.tag.key, outcome, report: self.report })
    }
}

/// Converts the `snd!` `id` of `ctx.set.main` and puts it as
/// `halo3\<path>.snd!`, its gestalt rows as the stored tag's payload.
pub fn sound_to_store<R: Read + Seek, S: Sink>(
    ctx: &mut Ctx<'_, R, S>,
    gestalt: &Gestalt,
    id: TagId,
) -> Result<StoredSound> {
    SoundSource::read(ctx.set, ctx.zone, ctx.play, gestalt, id)?.convert()?.store(ctx.sink)
}

/// One stored looping sound and what became of its sounds.
#[derive(Debug, Default)]
pub struct StoredLooping {
    /// The looping sound's store key, when it was stored.
    pub key: Option<TagKey>,
    /// What the store did with it.
    pub outcome: Option<Outcome>,
    /// Each of its sounds converted here (a sound another looping sound
    /// converted first is not repeated).
    pub sounds: Vec<StoredSound>,
    /// Each sound that did not convert: its key and why.
    pub failed: Vec<(TagKey, String)>,
    /// What the looping sound lost ([`looping`]).
    pub lost: Vec<String>,
}

impl LoopSource {
    /// Read the loop definition without decoding any of its sounds.
    pub fn read<R: Read + Seek>(map: &mut H3Map<R>, id: TagId) -> Result<Self> {
        let name = map.tag_name(id).ok_or(h3_map::Error::TagNotFound)?.to_owned();
        key(LSND, &name)?;
        let tag = map.read_typed(id)?;
        read_looping(map, &tag, &name)
    }

    /// Track references in slot order, followed by the detail sounds.
    /// The caller skips any path it has already scheduled or attempted.
    pub fn sound_names(&self) -> impl Iterator<Item = &String> {
        self.tracks.iter().flat_map(|t| &t.sounds)
            .chain(self.details.iter().map(|d| &d.sound))
            .flatten()
    }

    /// Write a loop after its sounds. Only successful writes are kept.
    pub fn store(&self, sink: &mut impl Sink, kept: &dyn Fn(&str) -> bool) -> Result<StoredLooping> {
        let key = key(LSND, &self.name)?;
        let (l, lost) = looping(self, kept);
        let mut refs = Refs::new();
        let mut ids = HashMap::new();
        for n in l.sound_names() {
            ids.insert(n.clone(), refs.id(&key_or_prefixed(SND, &n)));
        }
        let c = l.to_h2(&ids);
        let built = Built::new_in(
            Game::Halo3,
            key.clone(),
            &c.root,
            &c.raw,
            Some(SELF_ID),
            &refs,
            None,
        )?;
        Ok(StoredLooping {
            outcome: Some(sink.put(&built)?),
            key: Some(key),
            lost,
            ..StoredLooping::default()
        })
    }
}

/// Converts the `lsnd` `id` and every `snd!` it names, and puts them:
/// `halo3\<path>.lsnd` naming `halo3\<sound path>.snd!`. `done` keeps each
/// sound already tried in this import (path: stored or not), so a sound
/// two looping sounds share converts once.
pub fn looping_to_store<R: Read + Seek, S: Sink>(
    ctx: &mut Ctx<'_, R, S>,
    gestalt: &Gestalt,
    id: TagId,
    done: &mut HashMap<String, bool>,
) -> Result<StoredLooping> {
    let src = LoopSource::read(&mut ctx.set.main, id)?;
    let mut successes = Vec::new();
    let mut failed = Vec::new();
    for n in src.sound_names() {
        if done.contains_key(n) {
            continue;
        }
        let snd_id = ctx
            .set
            .main
            .find_tag(n, FourCc::new("snd!").expect("fourcc"))
            .ok_or(h3_map::Error::TagNotFound)?;
        match sound_to_store(ctx, gestalt, snd_id) {
            Ok(s) => {
                done.insert(n.clone(), true);
                successes.push(s);
            }
            Err(e) => {
                done.insert(n.clone(), false);
                failed.push((key_or_prefixed(SND, n), e.to_string()));
            }
        }
    }
    let mut out = src.store(ctx.sink, &|n| done.get(n) == Some(&true))?;
    out.sounds = successes;
    out.failed = failed;
    Ok(out)
}

/// Converts the `snde` `id` and puts it as `halo3\<path>.snde`.
pub fn environment_to_store<R: Read + Seek, S: Sink>(
    ctx: &mut Ctx<'_, R, S>,
    id: TagId,
) -> Result<(TagKey, Outcome)> {
    let name = ctx
        .set
        .main
        .tag_name(id)
        .ok_or(h3_map::Error::TagNotFound)?
        .to_owned();
    let key = key(SNDE, &name)?;
    let c = environment(&ctx.set.main.read_typed(id)?.root_bytes()?)?;
    let built = Built::new_in(
        Game::Halo3,
        key.clone(),
        &c.root,
        &c.raw,
        Some(SELF_ID),
        &Refs::new(),
        None,
    )?;
    Ok((key.clone(), ctx.sink.put(&built)?))
}

/// The key of Halo 3 path `path` in `group`, or the prefixed path when it
/// is not a valid key (so an error is still recorded under a key).
pub fn key_or_prefixed(group: FourCC, path: &str) -> TagKey {
    key(group, path)
        .unwrap_or_else(|_| TagKey::new(group, format!("{}{path}", crate::store::PREFIX)))
}
