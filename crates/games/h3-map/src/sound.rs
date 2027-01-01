//! Halo 3 sounds: a `snd!` read through the map's `ugh!`
//! (`sound_cache_file_gestalt`) to its codec, pitch ranges, permutations and
//! chunks, and a permutation's bytes cut from the sound's resource.
//!
//! | Step | Fields |
//! |---|---|
//! | `snd!` (`0x20`) | codec index `+0x4`, first pitch range `+0x6`, pitch range count `+0x3`, playback `+0xc`, resource datum `+0x18` |
//! | `ugh!` codec (3 bytes) | sample rate (0 22,050, 1 44,100, 2 32,000, 3 48,000 Hz), encoding (0 mono, 1 stereo, 2 four channels, 3 5.1), compression (7 XMA2) |
//! | `ugh!` pitch range (`0xc`) | name `+0`, parameters `+2`, `u32` `+8`: first permutation (bits 0-19), count (20-25), required count (26-31) |
//! | `ugh!` permutation (`0x10`) | name `+0`, skip fraction `+2`, sample size `+4`, first chunk `+8`, chunk count `+0xc`, gain `+0xe` |
//! | `ugh!` chunk (`0x14`) | offset `+0` in the resource, `u32` `+4`: size (bits 0-23) and flags (24-31), XMA buffer start `+0xc` and end `+0x10` (samples) |
//! | `ugh!` extra info (`0xc`) | count and address of the section its takes' mouths are in ([`crate::mouth`]); the `snd!` names it at `+0x12`, a permutation its take at `+0xf` |
//! | resource | the `snd!`'s zone resource; its segment's bytes, primary then secondary part ([`MapSet::segment_bytes`]) |
//!
//! Layouts from Assembly's Halo 3 sound layouts and plugins (the owner's own
//! 2013 code), with three of its readings corrected on retail data: the
//! chunk size is 24 bits, not 16; the pitch range word is one `u32`, not two
//! `u16` halves; and a permutation's XMA2 bytes are its chunks joined, with
//! no footer added (docs/games/h3/sound.md).

use std::io::{Read, Seek};

use crate::mouth::{self, Mouth};
use crate::resource::{MapSet, Play, ResourceEntry, Segment, Zone};
use crate::tag::{Struct, Tag, Value};
use crate::{Error, FourCc, H3Map, Result, TagId};

/// Codec compression: XMA2.
pub const XMA2: u8 = 7;
/// The `snd!` flag of a line that leaves the mouth alone.
const NO_LIPS: i64 = 1 << 9;

/// The 3-byte codec entry a sound names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Codec {
    /// 0 22,050 Hz, 1 44,100 Hz, 2 32,000 Hz, 3 48,000 Hz.
    pub sample_rate: u8,
    /// 0 mono, 1 stereo, 2 four channels, 3 5.1.
    pub encoding: u8,
    /// 7 is XMA2 ([`XMA2`]).
    pub compression: u8,
}

impl Codec {
    /// The sample rate in Hz.
    pub fn hz(&self) -> Result<u32> {
        match self.sample_rate {
            0 => Ok(22_050),
            1 => Ok(44_100),
            2 => Ok(32_000),
            3 => Ok(48_000),
            r => Err(Error::Unsupported(format!("sample rate index {r}"))),
        }
    }

    /// The channel count.
    pub fn channels(&self) -> Result<u16> {
        match self.encoding {
            0 => Ok(1),
            1 => Ok(2),
            2 => Ok(4),
            3 => Ok(6),
            e => Err(Error::Unsupported(format!("encoding {e}"))),
        }
    }
}

/// One chunk of a permutation's bytes in the sound's resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chunk {
    /// Offset in the resource's bytes.
    pub offset: u32,
    /// Bytes (the low 24 bits of the size word).
    pub size: u32,
    /// The size word's top byte.
    pub flags: u8,
    /// XMA buffer start, samples.
    pub buffer_start: i32,
    /// XMA buffer end, samples.
    pub buffer_end: i32,
}

/// One permutation.
#[derive(Debug, Clone, PartialEq)]
pub struct Permutation {
    /// Its import name.
    pub name: String,
    /// Encoded skip fraction.
    pub skip_fraction: i16,
    /// Encoded gain.
    pub gain: i8,
    /// Sample size field (samples).
    pub sample_size: u32,
    /// Its chunks, in order; joined they are one XMA2 stream.
    pub chunks: Vec<Chunk>,
    /// What it does to the speaker's mouth, once [`Gestalt::voice`] has read
    /// it: nothing, for a sound nobody says.
    pub mouth: Mouth,
}

/// One pitch range.
#[derive(Debug, Clone, PartialEq)]
pub struct PitchRange {
    /// Its import name.
    pub name: String,
    /// Natural pitch, bend bounds, maximum gain pitch bounds and playback
    /// pitch bounds (cents), when it has a parameters element.
    pub parameters: Option<[i16; 7]>,
    /// Permutations the game must load before playing.
    pub required: u8,
    /// Its permutations.
    pub permutations: Vec<Permutation>,
}

/// A sound's playback element: the fields a Halo 2 sound carries.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Playback {
    /// Minimum and maximum distance (world units).
    pub distance: [f32; 2],
    /// Skip fraction.
    pub skip_fraction: f32,
    /// Maximum bend per second.
    pub max_bend_per_second: f32,
    /// Gain base, decibels.
    pub gain: f32,
    /// Gain variance, decibels.
    pub gain_variance: f32,
    /// Random pitch bounds, cents.
    pub random_pitch: [i16; 2],
    /// Inner and outer cone angle (radians).
    pub cone: [f32; 2],
    /// Outer cone gain, decibels.
    pub outer_cone_gain: f32,
    /// Playback flags.
    pub flags: u32,
    /// Scripted azimuth (radians).
    pub azimuth: f32,
    /// Positional gain, decibels.
    pub positional_gain: f32,
    /// First person gain, decibels.
    pub first_person_gain: f32,
}

/// A sound's scale element: modifiers from input scale 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Scale {
    /// Gain modifier bounds, decibels.
    pub gain: [f32; 2],
    /// Pitch modifier bounds, cents.
    pub pitch: [i16; 2],
    /// Skip fraction modifier bounds.
    pub skip_fraction: [f32; 2],
}

/// A `snd!` as the gestalt describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    /// The tag path.
    pub name: String,
    /// `snd!` flags.
    pub flags: u16,
    /// Sound class (Halo 3's numbering; it matches Halo 2's).
    pub class: u8,
    /// The codec entry.
    pub codec: Codec,
    /// The playback element, if the sound names one.
    pub playback: Option<Playback>,
    /// The scale element, if the sound names one.
    pub scale: Option<Scale>,
    /// Maximum play time, milliseconds.
    pub max_play_time: i32,
    /// The zone resource datum holding the samples.
    pub resource: u32,
    /// Pitch ranges.
    pub ranges: Vec<PitchRange>,
}

/// The map's `ugh!`, read once.
pub struct Gestalt {
    /// The typed tag.
    pub tag: Tag,
}

fn int(s: &Struct, name: &str) -> Result<i64> {
    s.int(name)
        .ok_or_else(|| Error::Invalid(format!("{} has no {name}", s.def.name)))
}

fn block<'a>(s: &'a Struct, name: &str) -> Result<&'a [Struct]> {
    s.block(name)
        .ok_or_else(|| Error::Invalid(format!("{} has no block {name}", s.def.name)))
}

fn ints<const N: usize>(s: &Struct, name: &str) -> Result<[i16; N]> {
    match s.get(name) {
        Some(Value::Ints(v)) => v
            .as_slice()
            .try_into()
            .map_err(|_| Error::Invalid(format!("{name}: {} values", v.len()))),
        _ => Err(Error::Invalid(format!("{} has no {name}", s.def.name))),
    }
}

fn element<'a>(items: &'a [Struct], index: i64, what: &str) -> Result<&'a Struct> {
    usize::try_from(index)
        .ok()
        .and_then(|i| items.get(i))
        .ok_or_else(|| Error::Invalid(format!("{what} {index} past the gestalt's {}", items.len())))
}

/// Splits a pitch range's `u32` at `+8`: first permutation (bits 0-19),
/// count (20-25), required count (26-31).
pub fn split_pitch_range_word(word: u32) -> (u32, u8, u8) {
    (
        word & 0xf_ffff,
        ((word >> 20) & 0x3f) as u8,
        (word >> 26) as u8,
    )
}

impl Gestalt {
    /// Reads the map's one `ugh!`.
    pub fn read<R: Read + Seek>(map: &mut H3Map<R>) -> Result<Self> {
        let id = map.singleton(FourCc::new("ugh!").expect("fourcc"))?;
        Ok(Self {
            tag: map.read_typed(id)?,
        })
    }

    fn name<R: Read + Seek>(&self, map: &H3Map<R>, index: i64) -> Result<String> {
        if index < 0 {
            return Ok(String::new());
        }
        let names = block(&self.tag.root, "import_names")?;
        let id = int(element(names, index, "import name")?, "name")? as u32;
        Ok(map.string_id(id).unwrap_or_default().to_owned())
    }

    /// The sound `snd`, the typed `snd!` named `name`.
    pub fn sound<R: Read + Seek>(&self, map: &H3Map<R>, snd: &Tag, name: &str) -> Result<Sound> {
        let g = &self.tag.root;
        let s = &snd.root;
        let codec_at = int(s, "codec_index")?;
        let c = element(block(g, "codecs")?, codec_at, "codec")?;
        let codec = Codec {
            sample_rate: int(c, "sample_rate")? as u8,
            encoding: int(c, "encoding")? as u8,
            compression: int(c, "compression")? as u8,
        };
        let playback_at = int(s, "playback_index")?;
        let playback = if playback_at < 0 {
            None
        } else {
            let p = element(block(g, "playbacks")?, playback_at, "playback")?;
            let f = |n: &str| {
                p.float(n)
                    .ok_or_else(|| Error::Invalid(format!("playback has no {n}")))
            };
            Some(Playback {
                distance: [f("minimum_distance")?, f("maximum_distance")?],
                skip_fraction: f("skip_fraction")?,
                max_bend_per_second: f("maximum_bend_per_second")?,
                gain: f("gain_base")?,
                gain_variance: f("gain_variance")?,
                random_pitch: ints(p, "random_pitch_bounds")?,
                cone: [f("inner_cone_angle")?, f("outer_cone_angle")?],
                outer_cone_gain: f("outer_cone_gain")?,
                flags: int(p, "flags")? as u32,
                azimuth: f("azimuth")?,
                positional_gain: f("positional_gain")?,
                first_person_gain: f("first_person_gain")?,
            })
        };
        let scale_at = int(s, "scale_index")?;
        let scale = if scale_at < 0 {
            None
        } else {
            let e = element(block(g, "scales")?, scale_at, "scale")?;
            let two = |n: &str| -> Result<[f32; 2]> {
                e.floats(n)
                    .and_then(|v| v.try_into().ok())
                    .ok_or_else(|| Error::Invalid(format!("scale has no {n}")))
            };
            Some(Scale {
                gain: two("gain_modifier")?,
                pitch: ints(e, "pitch_modifier")?,
                skip_fraction: two("skip_fraction_modifier")?,
            })
        };
        let first = int(s, "first_pitch_range_index")?;
        let count = int(s, "pitch_range_count")?;
        let ranges_block = block(g, "pitch_ranges")?;
        let params = block(g, "pitch_range_parameters")?;
        let perms = block(g, "permutations")?;
        let chunks = block(g, "chunks")?;
        let mut ranges = Vec::new();
        for r in 0..count {
            let pr = element(ranges_block, first + r, "pitch range")?;
            let (p0, n, required) =
                split_pitch_range_word(int(pr, "encoded_first_permutation_and_counts")? as u32);
            let param_at = int(pr, "pitch_range_parameter_index")?;
            let parameters = if param_at < 0 {
                None
            } else {
                let e = element(params, param_at, "pitch range parameters")?;
                let [b0, b1] = ints::<2>(e, "bend_bounds")?;
                let [m0, m1] = ints::<2>(e, "maximum_gain_pitch_bounds")?;
                let [q0, q1] = ints::<2>(e, "playback_pitch_bounds")?;
                Some([int(e, "natural_pitch")? as i16, b0, b1, m0, m1, q0, q1])
            };
            let mut permutations = Vec::new();
            for k in 0..i64::from(n) {
                let p = element(perms, i64::from(p0) + k, "permutation")?;
                let c0 = int(p, "first_chunk_index")?;
                let cn = int(p, "chunk_count")?;
                let mut list = Vec::new();
                for j in 0..cn {
                    let e = element(chunks, c0 + j, "chunk")?;
                    let word = int(e, "encoded_size_and_flags")? as u32;
                    list.push(Chunk {
                        offset: int(e, "file_offset")? as u32,
                        size: word & 0xff_ffff,
                        flags: (word >> 24) as u8,
                        buffer_start: int(e, "xma_buffer_start")? as i32,
                        buffer_end: int(e, "xma_buffer_end")? as i32,
                    });
                }
                permutations.push(Permutation {
                    name: self.name(map, int(p, "import_name_index")?)?,
                    skip_fraction: int(p, "encoded_skip_fraction")? as i16,
                    gain: int(p, "encoded_gain")? as i8,
                    sample_size: int(p, "sample_size")? as u32,
                    chunks: list,
                    mouth: Mouth::default(),
                });
            }
            ranges.push(PitchRange {
                name: self.name(map, int(pr, "import_name_index")?)?,
                parameters,
                required,
                permutations,
            });
        }
        Ok(Sound {
            name: name.to_owned(),
            flags: int(s, "flags")? as u16,
            class: int(s, "sound_class")? as u8,
            codec,
            playback,
            scale,
            max_play_time: int(s, "maximum_play_time")? as i32,
            resource: int(s, "zone_asset_datum")? as u32,
            ranges,
        })
    }

    /// Gives each take of `sound`, read from `snd`, its mouth. They are read
    /// apart from the rest: only who stores or films a line wants them.
    pub fn voice<R: Read + Seek>(
        &self,
        map: &mut H3Map<R>,
        snd: &Tag,
        sound: &mut Sound,
    ) -> Result<()> {
        let g = &self.tag.root;
        let s = &snd.root;
        let info = int(s, "extra_info_index")?;
        if info < 0 || int(s, "flags")? & NO_LIPS != 0 {
            return Ok(());
        }
        let info = element(block(g, "extra_infos")?, info, "extra info")?;
        if int(info, "section_count")? == 0 {
            return Ok(());
        }
        let mouths = mouth::read(map, int(info, "section_address")? as u32)?;
        let first = int(s, "first_pitch_range_index")?;
        for (r, range) in (first..).zip(&mut sound.ranges) {
            let row = element(block(g, "pitch_ranges")?, r, "pitch range")?;
            let word = int(row, "encoded_first_permutation_and_counts")? as u32;
            let (p0, ..) = split_pitch_range_word(word);
            for (p, take) in (i64::from(p0)..).zip(&mut range.permutations) {
                let row = element(block(g, "permutations")?, p, "permutation")?;
                let at = int(row, "encoded_permutation_info_index")?;
                let own = usize::try_from(at).ok().and_then(|at| mouths.get(at));
                take.mouth = own.cloned().unwrap_or_default();
            }
        }
        Ok(())
    }

    /// The mouth of the sound `id`: its first take's that has one.
    pub fn mouth<R: Read + Seek>(&self, map: &mut H3Map<R>, id: TagId) -> Result<Option<Mouth>> {
        let name = map.tag_name(id).unwrap_or_default().to_owned();
        let tag = map.read_typed(id)?;
        let mut sound = self.sound(map, &tag, &name)?;
        self.voice(map, &tag, &mut sound)?;
        let takes = sound.ranges.into_iter().flat_map(|r| r.permutations);
        Ok(takes.map(|p| p.mouth).find(|m| !m.is_empty()))
    }
}

impl Sound {
    /// The bytes of permutation `p`: its chunks cut from `resource` (the
    /// sound's resource bytes, [`resource_bytes`]) and joined. A chunk past
    /// the resource is an error.
    pub fn permutation_bytes(&self, resource: &[u8], p: &Permutation) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        for c in &p.chunks {
            let at = c.offset as usize;
            let span = resource
                .get(at..at + c.size as usize)
                .ok_or(Error::Bounds {
                    what: "sound chunk",
                    offset: u64::from(c.offset),
                    size: u64::from(c.size),
                    limit: resource.len() as u64,
                })?;
            out.extend_from_slice(span);
        }
        Ok(out)
    }
}

// The disc assigns different type indices to the same sound resource
// type. Match its zone type GUID, never a map-local slot number.
pub(crate) fn sample_resource(zone: &Zone, e: &ResourceEntry) -> bool {
    const SOUND: [u8; 16] = 0xc0ba15aa_b9cb4b7b_9d98a769_d335c8bbu128.to_be_bytes();
    !e.is_empty()
        && zone
            .types
            .get(e.type_index as usize)
            .is_some_and(|t| t.guid == SOUND)
}

/// A blank zone row or an owned sound with the all-absent play segment
/// may use the typed disc index. Partial segments stay on the local path.
pub fn samples<R: Read + Seek>(
    set: &mut MapSet<R>,
    zone: &Zone,
    play: &Play,
    owner: TagId,
    sound: &Sound,
) -> Result<Vec<u8>> {
    available_samples(set, zone, play, owner, sound)?.ok_or_else(|| {
        Error::NoSamples(format!(
            "{}: empty resource {}, no populated entry in the disc index",
            sound.name, sound.resource & 0xffff
        ))
    })
}

/// Like [`samples`], but distinguish an explicitly absent take with no
/// populated copy on the disc from an unavailable index or a broken copy.
pub fn available_samples<R: Read + Seek>(
    set: &mut MapSet<R>,
    zone: &Zone,
    play: &Play,
    owner: TagId,
    sound: &Sound,
) -> Result<Option<Vec<u8>>> {
    let index = (sound.resource & 0xffff) as usize;
    let absent = zone.resources.get(index).is_some_and(|e| {
        if e.is_empty() {
            return e.is_vacant();
        }
        e.parent == owner
            && sample_resource(zone, e)
            && e.flags == 2
            && usize::try_from(e.segment)
                .ok()
                .and_then(|i| play.segments.get(i))
                .is_some_and(|s| *s == Segment::parse([0xff; 16]))
    });
    if absent {
        if set.main.tag_group(owner)? != FourCc::new("snd!").expect("fourcc")
            || set.main.tag_name(owner) != Some(sound.name.as_str())
        {
            return Err(Error::Invalid(format!(
                "resource {index}: wrong sound owner"
            )));
        }
        let Some(resources) = &set.resources else {
            return Err(Error::NoSamples(format!(
                "{}: empty resource {index}, no disc index",
                sound.name
            )));
        };
        return resources.sound(sound);
    }
    resource_bytes(set, zone, play, owner, sound.resource).map(Some)
}

/// The bytes of the resource `datum` names (its low 16 bits index the
/// zone's table), which must be `owner`'s: its segment's parts, bounded
/// ([`MapSet::segment_bytes`]).
pub fn resource_bytes<R: Read + Seek>(
    set: &mut MapSet<R>,
    zone: &Zone,
    play: &Play,
    owner: TagId,
    datum: u32,
) -> Result<Vec<u8>> {
    let index = (datum & 0xffff) as usize;
    let e = zone.resources.get(index).ok_or_else(|| {
        Error::Invalid(format!(
            "resource {index} past the zone's {}",
            zone.resources.len()
        ))
    })?;
    if e.is_empty() || e.parent != owner {
        return Err(Error::Invalid(format!(
            "resource {index} is not {owner:?}'s"
        )));
    }
    let segment = usize::try_from(e.segment)
        .map_err(|_| Error::NoSamples(format!("resource {index} has no segment")))?;
    set.segment_bytes(play, segment)
}
