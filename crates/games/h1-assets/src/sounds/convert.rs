//! Halo 1 `snd!` -> Halo 2 `snd!` plus `ugh!` gestalt entries.
//!
//! A Halo 2 `snd!` is 20 bytes of indices into the map's gestalt
//! ([`crate::sounds::gestalt`]). Converting a sound therefore has two halves:
//!
//! 1. [`convert_sound`] reads everything a Halo 2 sound needs from the Halo
//!    1 tag into a [`ConvertedSound`], independent of any map: the header
//!    fields, one playback and one scale element, and per pitch range its
//!    parameters and permutations, each permutation's samples already cut
//!    into chunks.
//! 2. [`ConvertedSound::add_to`] appends those entries to a
//!    [`crate::sounds::SoundGestalt`], adds the chunks to the [`TagSet`] as raw resources,
//!    and returns the `snd!` as a [`map::converted::Converted`] whose indices point at them.
//!    [`install_sounds`] does this for a list of sounds and writes the
//!    gestalt back.
//!
//! Samples are copied as stored. A Halo 1 permutation chain (a permutation
//! and the ones its `next` index continues with) becomes one Halo 2
//! permutation whose chunks are those samples, in order, cut at
//! [`CHUNK_LEN`] (a whole number of blocks for mono and stereo).

use std::collections::{HashMap, HashSet, VecDeque};

use map::build::TagSet;
use map::{FourCC, TagId};

use crate::sounds::h1::{Compression, Sound};
use crate::sounds::{Error, Result, class};

pub use tag_writers::sounds::convert::{
    CHUNK_ALIGN, CHUNK_LEN, ConvertedSound, PermutationOut, Promotion, RangeOut, install_sounds,
    make_index_room, snd,
};
pub(crate) use tag_writers::sounds::convert::{install_named, write_promotion};

/// Decibels from a linear gain; 0 and 1 are 0 dB.
pub fn decibels(linear: f32) -> f32 {
    if linear <= 0.0 || linear == 1.0 {
        0.0
    } else {
        20.0 * linear.log10()
    }
}

/// Cents from a pitch multiplier; 0 and 1 are 0 cents.
pub fn cents(multiplier: f32) -> i16 {
    if multiplier <= 0.0 || multiplier == 1.0 {
        0
    } else {
        (1200.0 * multiplier.log2())
            .round()
            .clamp(-32768.0, 32767.0) as i16
    }
}

fn put_f32(b: &mut [u8], at: usize, v: f32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn put_u16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

/// The Halo 2 `snd!` flags for `sound`: Halo 1's bits 0 and 1 (fit to
/// ADPCM blocks, split into permutations), and the engine's class
/// distance and cone bits. A Halo 1 distance of 0 means the class's
/// default (S); Halo 2 says that with [`snd::CLASS_MIN_DISTANCE`] and
/// [`snd::CLASS_MAX_DISTANCE`], as every retail sound with no distance
/// of its own does. A sound whose cones are the whole sphere (Halo 1's
/// `2π`, the default) gets [`snd::NO_CONE`].
pub fn flags(sound: &Sound) -> u16 {
    let mut f = (sound.flags & 3) as u16;
    if sound.distance[0] <= 0.0 {
        f |= snd::CLASS_MIN_DISTANCE;
    }
    if sound.distance[1] <= 0.0 {
        f |= snd::CLASS_MAX_DISTANCE;
    }
    let whole = |a: f32| a >= std::f32::consts::TAU - 1e-3;
    if whole(sound.cone_angles[0]) && whole(sound.cone_angles[1]) {
        f |= snd::NO_CONE;
    }
    f
}

/// Reads what a Halo 2 sound needs out of `sound`, whose samples are in
/// `file` (the decompressed Halo 1 map, or the [`h1_map::H1Map`], which
/// also finds a Custom Edition map's samples in `sounds.map`).
pub fn convert_sound(
    sound: &Sound,
    file: &(impl crate::sounds::h1::SampleSource + ?Sized),
) -> Result<ConvertedSound> {
    let channels = sound.channels()?;
    // Halo PC's Ogg Vorbis is decoded and stored as Xbox ADPCM, the codec
    // of every other converted sound (`audio::adpcm::encode`, the
    // encoder Studio imports with); ADPCM and PCM are stored as they are.
    let compression = match sound.compression {
        Compression::XboxAdpcm | Compression::Ogg => 1u8,
        Compression::None => 3,
        c => return Err(Error::Unsupported(format!("compression {c:?}"))),
    };
    let block = if compression == 1 {
        36 * channels
    } else {
        2 * channels
    };
    let rate = sound.hz()?;
    if sound.pitch_ranges.len() > 255 {
        return Err(Error::Unsupported(format!(
            "{} pitch ranges; Halo 2 counts them in a byte",
            sound.pitch_ranges.len()
        )));
    }

    let mut header = [0u8; snd::LEN];
    put_u16(&mut header, snd::FLAGS, flags(sound));
    header[snd::CLASS] = class::to_h2(sound.class)?;
    header[snd::SAMPLE_RATE] = sound.sample_rate as u8;
    header[snd::ENCODING] = sound.encoding as u8;
    header[snd::COMPRESSION] = compression;
    header[snd::PITCH_RANGE_COUNT] = sound.pitch_ranges.len() as u8;
    header[snd::PROMOTION] = 0xff;
    header[snd::CUSTOM_PLAYBACK] = 0xff;
    put_u16(&mut header, snd::EXTRA_INFO, 0xffff);

    let mut playback = [0u8; 0x38];
    put_f32(&mut playback, 0x00, sound.distance[0]);
    put_f32(&mut playback, 0x04, sound.distance[1]);
    put_f32(&mut playback, 0x08, sound.skip_fraction);
    put_f32(&mut playback, 0x0c, sound.max_bend_per_second);
    put_f32(&mut playback, 0x10, decibels(sound.gain_modifier));
    put_u16(
        &mut playback,
        0x18,
        cents(sound.random_pitch_bounds[0]) as u16,
    );
    put_u16(
        &mut playback,
        0x1a,
        cents(sound.random_pitch_bounds[1]) as u16,
    );
    // Halo 1 stores whole cone angles (2π: no cone), Halo 2 half angles.
    put_f32(&mut playback, 0x1c, sound.cone_angles[0] / 2.0);
    put_f32(&mut playback, 0x20, sound.cone_angles[1] / 2.0);
    put_f32(&mut playback, 0x24, decibels(sound.outer_cone_gain));

    let [zs, zg, zp] = sound.zero_modifiers;
    let [os, og, op] = sound.one_modifiers;
    let mut scale = [0u8; 0x14];
    put_f32(&mut scale, 0x00, decibels(zg));
    put_f32(&mut scale, 0x04, decibels(og));
    put_u16(&mut scale, 0x08, cents(zp) as u16);
    put_u16(&mut scale, 0x0a, cents(op) as u16);
    put_f32(&mut scale, 0x0c, if zs == 0.0 { 1.0 } else { zs });
    put_f32(&mut scale, 0x10, if os == 0.0 { 1.0 } else { os });

    if sound.promotion_id().is_some() && sound.promotion_name.is_none() {
        return Err(Error::Invalid("unresolved promotion sound datum".into()));
    }
    if sound.promotion_count != 0
        && (sound.promotion_count > i16::MAX as u16
            || sound
                .promotion_millis
                .checked_mul(u32::from(sound.promotion_count) + 1)
                .is_none_or(|v| v > i32::MAX as u32))
    {
        return Err(Error::Invalid("invalid promotion count or duration".into()));
    }
    let promotion =
        (sound.promotion_count != 0 || sound.promotion_name.is_some()).then(|| Promotion {
            count: sound.promotion_count,
            millis: sound.promotion_millis,
            target: sound.promotion_name.clone(),
        });
    let single = sound.pitch_ranges.len() == 1;
    let mut ranges = Vec::with_capacity(sound.pitch_ranges.len());
    for (r, range) in sound.pitch_ranges.iter().enumerate() {
        let mut parameters = [0u8; 10];
        if !single {
            let lo = cents(range.bend_bounds[0]);
            let hi = cents(range.bend_bounds[1]);
            put_u16(&mut parameters, 0, cents(range.natural_pitch) as u16);
            for (i, v) in [lo, hi, lo, hi].into_iter().enumerate() {
                put_u16(&mut parameters, 2 + 2 * i, v as u16);
            }
        }
        let mut permutations = Vec::new();
        for chain in sound.chains(r)? {
            let first = &range.permutations[chain[0]];
            for &i in &chain {
                let p = &range.permutations[i];
                if p.mouth.size as usize != p.mouth_samples.len() {
                    return Err(Error::Invalid(format!(
                        "{}: mouth data length mismatch",
                        p.name
                    )));
                }
            }
            // Retail Xbox dialogue has one envelope per playable permutation.
            // A split sound would need to rebase segment-local sample times.
            if chain.len() > 1 && chain.iter().any(|&i| range.permutations[i].mouth.size > 0) {
                return Err(Error::Unsupported(format!(
                    "{}: mouth data on a split sound",
                    first.name
                )));
            }
            let bytes = if sound.compression == Compression::Ogg {
                let pcm = crate::sounds::decode::chain_pcm(sound, file, r, &chain)?;
                audio::adpcm::encode(&pcm, channels)?
            } else {
                crate::sounds::decode::chain_bytes(sound, file, r, &chain)?
            };
            if bytes.len() % block != 0 {
                return Err(Error::Invalid(format!(
                    "{}: {} bytes is not whole {block}-byte blocks",
                    first.name,
                    bytes.len()
                )));
            }
            let samples = bytes.len() / block * if compression == 1 { 64 } else { 1 };
            permutations.push(PermutationOut {
                time_ms: u16::try_from(samples as u64 * 1000 / u64::from(rate)).unwrap_or(u16::MAX),
                name: first.name.clone(),
                skip_fraction: (first.skip_fraction.clamp(0.0, 1.0) * 32767.0).round() as i16,
                gain: decibels(first.gain).round().clamp(-128.0, 127.0) as i8,
                mouth: first.mouth_samples.clone(),
                // Halo 1 has the curve alone.
                facial: Vec::new(),
                chunks: bytes.chunks(CHUNK_LEN).map(<[u8]>::to_vec).collect(),
            });
        }
        ranges.push(RangeOut {
            name: range.name.clone(),
            parameters,
            permutations,
        });
    }
    let longest = ranges
        .iter()
        .flat_map(|r| &r.permutations)
        .map(|p| p.size() / block * if compression == 1 { 64 } else { 1 })
        .max()
        .unwrap_or(0);
    header[snd::MAX_PLAY_TIME..]
        .copy_from_slice(&((longest as u64 * 1000 / u64::from(rate)) as u32).to_le_bytes());
    Ok(ConvertedSound {
        header,
        playback,
        scale,
        ranges,
        promotion,
    })
}

fn source_tag<'a>(map: &'a h1_map::H1Map, name: &str) -> Result<&'a h1_map::Tag> {
    let mut matching = map
        .tags()
        .iter()
        .filter(|tag| tag.group == crate::sounds::h1::SND && tag.name.eq_ignore_ascii_case(name));
    let invalid = |reason| Error::Invalid(format!("{}: {reason} snd! {name}", map.header().name));
    let tag = matching.next().ok_or_else(|| invalid("missing"))?;
    if matching.next().is_some() {
        return Err(invalid("ambiguous"));
    }
    Ok(tag)
}

/// Read the distinct source sounds reachable from the named roots, including
/// promotion targets. An already installed source sound owns its entire chain.
pub fn read_source_sounds(
    h1: &h1_map::H1Map,
    names: impl IntoIterator<Item = String>,
    mut installed: impl FnMut(&str) -> bool,
) -> Result<Vec<(String, ConvertedSound)>> {
    let mut pending: VecDeque<_> = names.into_iter().collect();
    let mut seen = HashSet::new();
    let mut sounds = Vec::new();
    while let Some(name) = pending.pop_front() {
        let tag = source_tag(h1, &name)?;
        if !seen.insert(tag.id) || installed(&tag.name) {
            continue;
        }
        let sound = Sound::read(h1, tag)
            .and_then(|s| convert_sound(&s, h1))
            .map_err(|e| Error::Invalid(format!("{}: {name}: {e}", h1.header().name)))?;
        if let Some(target) = sound.promotion.as_ref().and_then(|p| p.target.as_ref()) {
            pending.push_back(target.clone());
        }
        sounds.push((tag.name.clone(), sound));
    }
    Ok(sounds)
}

/// Install the requested source sounds and their promotion targets together.
pub fn install_source_sounds(
    h1: &h1_map::H1Map,
    set: &mut TagSet,
    names: impl IntoIterator<Item = String>,
) -> Result<HashMap<String, TagId>> {
    let snd_group = FourCC(*b"snd!");
    let names: Vec<_> = names.into_iter().collect();
    let sounds = read_source_sounds(h1, names.iter().cloned(), |name| {
        set.converted(snd_group, name).is_some()
    })?;
    install_sounds(set, sounds)?;
    names
        .into_iter()
        .map(|name| {
            let source = source_tag(h1, &name)?;
            let id = set.converted(snd_group, &source.name).ok_or_else(|| {
                Error::Invalid(format!(
                    "{}: missing installed snd! {name}",
                    h1.header().name
                ))
            })?;
            Ok((name, id))
        })
        .collect()
}
