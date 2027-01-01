//! Retail Xbox sound extra-info resource. The loader patches the two
//! pointers in the resident header using the data and block locators.
//!
//! `add` writes the one of a sound that is being added. [`give`] gives
//! curves to permutations of a sound the map has, whatever its audio is:
//! its chunks are not touched. Its pitch ranges and permutations are written
//! again at the end of the gestalt, since a row may be another sound's too,
//! with every curve and facial sequence they had.
use crate::sounds::convert::snd;
use crate::sounds::gestalt::{Child, Nested, SoundGestalt, blocks};
use crate::sounds::{Error, Result};
use map::RawPointer;
use map::build::{RawRef, TagSet};
use tags::bytes::{u16_at, u32_at};

/// The most permutations one resource has a mouth for: a permutation names
/// its descriptor with a signed byte.
pub const MOST_PERMUTATIONS: usize = 128;
/// The most ticks in a curve: the game counts them in 16 bits.
pub const MOST_TICKS: usize = i16::MAX as usize + 1;

/// A curve for one permutation of a sound: its pitch range of the sound's,
/// its place in the range, an aperture byte a tick, and the facial sequence
/// beside it, empty for the one it has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Given {
    pub range: usize,
    pub permutation: usize,
    pub curve: Vec<u8>,
    pub facial: Vec<u8>,
}

/// What one descriptor holds, as it is stored.
#[derive(Clone, Copy, Default)]
struct Held<'a> {
    curve: &'a [u8],
    facial: &'a [u8],
}

/// The resource of a new sound's `mouths`: each take's curve and facial
/// sequence, either of them empty for none.
pub(crate) fn add(
    mouths: &[(&[u8], &[u8])],
    gestalt: &mut SoundGestalt,
    set: &mut TagSet,
) -> Result<u16> {
    let held: Vec<_> = mouths
        .iter()
        .map(|&(curve, facial)| Held { curve, facial })
        .collect();
    write(&held, gestalt, set)
}

/// Where the extra-info resource of the sound with the header `header` is,
/// and its length; none when no permutation of it was ever voiced.
pub fn resource(gestalt: &SoundGestalt, header: &[u8]) -> Result<Option<(RawRef, usize)>> {
    let index = u16_at(header, snd::EXTRA_INFO);
    if index == u16::MAX {
        return Ok(None);
    }
    let index = usize::from(index);
    let element = gestalt.nested[blocks::EXTRA_INFOS].get(index);
    let element = element.ok_or_else(|| {
        Error::Invalid(format!(
            "the sound's extra info {index} is not in the gestalt"
        ))
    })?;
    let at = match gestalt.extra_raws.get(&index) {
        Some(raw) => RawRef::Local(*raw),
        None => match RawPointer::decode(u32_at(&element.bytes, 8)) {
            Some(p) => RawRef::External {
                file: p.file,
                offset: p.offset,
            },
            None => {
                return Err(Error::Invalid(format!(
                    "the sound's extra info {index} has no data"
                )));
            }
        },
    };
    Ok(Some((at, u32_at(&element.bytes, 0xc) as usize)))
}

/// What each descriptor of the resource `raw` of `element` holds, by the
/// element's two locators.
fn held<'a>(element: &Nested, raw: &'a [u8]) -> Result<Vec<Held<'a>>> {
    let bad = |what: &str| Error::Invalid(format!("the sound's extra info {what}"));
    if raw.get(..4) != Some(b"hklb") {
        return Err(bad("is not an hklb block"));
    }
    let locators = element
        .children
        .get(1)
        .filter(|c| c.count == 2 && c.bytes.len() == 32);
    let locators = locators.ok_or_else(|| bad("does not have two locators"))?;
    let part = |n: usize| {
        let (size, offset) = (
            u32_at(&locators.bytes, n * 16 + 8) as usize,
            u32_at(&locators.bytes, n * 16 + 12) as usize,
        );
        raw.get(0x18 + offset..0x18 + offset + size)
    };
    let (Some(data), Some(descriptors)) = (part(0), part(1)) else {
        return Err(bad("ends before its data does"));
    };
    let span = |d: &[u8], at: usize| match u32_at(d, at + 4) as usize {
        0 => Some(&data[..0]),
        len => data.get(u32_at(d, at) as usize..u32_at(d, at) as usize + len),
    };
    descriptors
        .chunks_exact(16)
        .map(|d| match (span(d, 0), span(d, 8)) {
            (Some(curve), Some(facial)) => Ok(Held { curve, facial }),
            _ => Err(bad("has a mouth that runs outside its data")),
        })
        .collect()
}

/// Give the sound with the header `header` the curves `given`. `raw` is the
/// bytes of its [`resource`], when it has one whose other mouths are kept. The rows, the resource and
/// the header's indices are written; the gestalt is left to be installed.
pub fn give(
    gestalt: &mut SoundGestalt,
    set: &mut TagSet,
    header: &mut [u8],
    raw: Option<&[u8]>,
    given: &[Given],
) -> Result<()> {
    let had = match raw {
        None => Vec::new(),
        Some(raw) => {
            let index = usize::from(u16_at(header, snd::EXTRA_INFO));
            let element = gestalt.nested[blocks::EXTRA_INFOS].get(index);
            held(
                element.ok_or_else(|| Error::Invalid("the sound has no extra info".into()))?,
                raw,
            )?
        }
    };
    let row = |gestalt: &SoundGestalt, block: usize, n: usize| -> Result<Vec<u8>> {
        if n >= gestalt.count(block) {
            return Err(Error::Invalid(
                "the sound's rows are not in the gestalt".into(),
            ));
        }
        Ok(gestalt.element(block, n).to_vec())
    };
    let first = usize::from(u16_at(header, snd::FIRST_PITCH_RANGE));
    let mut ranges = Vec::new();
    let mut mouths: Vec<Held> = Vec::new();
    for range in 0..usize::from(header[snd::PITCH_RANGE_COUNT]) {
        let own = row(gestalt, blocks::PITCH_RANGES, first + range)?;
        let (from, count) = (usize::from(u16_at(&own, 8)), usize::from(u16_at(&own, 10)));
        let mut permutations = Vec::new();
        for permutation in 0..count {
            let own = row(gestalt, blocks::PERMUTATIONS, from + permutation)?;
            let descriptor = usize::try_from(own[5] as i8).ok();
            let mut mouth = descriptor
                .and_then(|d| had.get(d))
                .copied()
                .unwrap_or_default();
            if let Some(new) = given
                .iter()
                .find(|g| (g.range, g.permutation) == (range, permutation))
            {
                mouth.curve = &new.curve;
                if !new.facial.is_empty() {
                    mouth.facial = &new.facial;
                }
            }
            mouths.push(mouth);
            permutations.push(own);
        }
        ranges.push((own, permutations));
    }
    let there = |g: &Given| {
        ranges
            .get(g.range)
            .is_some_and(|(_, p)| g.permutation < p.len())
    };
    if let Some(g) = given.iter().find(|g| !there(g)) {
        return Err(Error::Invalid(format!(
            "the sound has no permutation {} in pitch range {}",
            g.permutation, g.range
        )));
    }
    // The game reads both of these signed.
    let rows = [
        (blocks::PITCH_RANGES, ranges.len(), "pitch range"),
        (blocks::PERMUTATIONS, mouths.len(), "permutation"),
    ];
    for (block, more, what) in rows {
        let count = gestalt.count(block) + more;
        if count > MOST_TICKS {
            return Err(Error::Unsupported(format!(
                "the map would have {count} {what} rows: the game counts {MOST_TICKS}"
            )));
        }
    }
    let index = write(&mouths, gestalt, set)?;
    header[snd::EXTRA_INFO..snd::EXTRA_INFO + 2].copy_from_slice(&index.to_le_bytes());
    let mut descriptor = 0;
    let mut moved = Vec::new();
    for (mut range, permutations) in ranges {
        let from = gestalt.count(blocks::PERMUTATIONS) as u16;
        for mut permutation in permutations {
            permutation[5] = descriptor;
            descriptor += 1;
            gestalt.push(blocks::PERMUTATIONS, &permutation, false);
        }
        range[8..10].copy_from_slice(&from.to_le_bytes());
        moved.push(range);
    }
    let from = gestalt.count(blocks::PITCH_RANGES) as u16;
    for range in &moved {
        gestalt.push(blocks::PITCH_RANGES, range, false);
    }
    header[snd::FIRST_PITCH_RANGE..snd::FIRST_PITCH_RANGE + 2].copy_from_slice(&from.to_le_bytes());
    Ok(())
}

fn write(mouths: &[Held], gestalt: &mut SoundGestalt, set: &mut TagSet) -> Result<u16> {
    let index = gestalt.count(blocks::EXTRA_INFOS);
    if index > i16::MAX as usize || mouths.len() > MOST_PERMUTATIONS {
        return Err(Error::Unsupported(format!(
            "sound mouth table: extra-info index {index}, {} signed-byte descriptors",
            mouths.len()
        )));
    }
    let mut data = Vec::new();
    let mut descriptors = Vec::new();
    for Held { curve, facial } in mouths {
        if curve.len() > MOST_TICKS {
            return Err(Error::Unsupported(format!(
                "mouth curve has {} ticks",
                curve.len()
            )));
        }
        descriptors.extend_from_slice(&(data.len() as u32).to_le_bytes());
        descriptors.extend_from_slice(&(curve.len() as u32).to_le_bytes());
        data.extend_from_slice(curve);
        let mut at = 0;
        if !facial.is_empty() {
            data.resize(data.len().next_multiple_of(4), 0);
            at = data.len() as u32;
            data.extend_from_slice(facial);
        }
        descriptors.extend_from_slice(&at.to_le_bytes());
        descriptors.extend_from_slice(&(facial.len() as u32).to_le_bytes());
    }

    let block_start = (4 + data.len()).next_multiple_of(4) + 4;
    let resource_size = block_start + descriptors.len();
    let mut raw = b"hklb".to_vec();
    for value in [resource_size, data.len(), 0, mouths.len(), 0] {
        raw.extend_from_slice(&(value as u32).to_le_bytes());
    }
    raw.extend_from_slice(b"crsr");
    raw.extend_from_slice(&data);
    raw.resize(24 + block_start - 4, 0);
    raw.extend_from_slice(b"crsr");
    raw.extend_from_slice(&descriptors);
    raw.extend_from_slice(b"fklb");

    let mut bytes = vec![0; 0x2c];
    for (at, value) in [
        (0xc, raw.len() as u32),
        (0x10, 16),
        (0x14, resource_size as u32),
        (0x24, 0x0100fff8),
        (0x28, u32::MAX),
    ] {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    let mut locators = Vec::new();
    for (locator, size, offset) in [
        ([1, 2, 0, 0, 0, 0, 0xff, 0xff], data.len(), 4),
        ([0, 2, 8, 0, 8, 0, 16, 0], descriptors.len(), block_start),
    ] {
        locators.extend_from_slice(&locator);
        locators.extend_from_slice(&(size as u32).to_le_bytes());
        locators.extend_from_slice(&(offset as u32).to_le_bytes());
    }
    gestalt.nested[blocks::EXTRA_INFOS].push(Nested {
        bytes,
        children: vec![
            Child {
                count: 0,
                bytes: Vec::new(),
            },
            Child {
                count: 2,
                bytes: locators,
            },
        ],
    });
    gestalt
        .extra_raws
        .insert(index, set.add_raw(raw, crate::sounds::convert::CHUNK_ALIGN));
    Ok(index as u16)
}
