//! A Halo 3 structure BSP's acoustics as Halo 2's ambient sound
//! (docs/tools/h3/sound.md, "Clusters").
//!
//! Halo 3 keeps one acoustics palette per BSP (`sbsp +0x108`, `0x54` each:
//! a name, a sound environment with its cutoff and interpolation speed, a
//! background sound, an inside cluster sound, the background's cutoff,
//! scale flags and scales, an interpolation time), and each cluster names
//! one entry (`+0x1c`, `acoustics_index`, -1 none). Halo 2 keeps two
//! palettes, background sounds (`0x64`) and sound environments (`0x48`), in
//! the scenario (`scnr +0x250`, `+0x258`) and the structure (`sbsp +0xd4`,
//! `+0xdc`), and each cluster names one of each (`+0x72`, `+0x74`). So each
//! acoustics entry becomes a background sound element (when it names one)
//! and a sound environment element (when it names one), and each cluster
//! names the elements of its entry. An extra cluster (a full cluster's
//! spill) takes its parent's.
//!
//! | Halo 2 field | From |
//! |---|---|
//! | background `+0x00` name | the entry's name |
//! | background `+0x20` `lsnd` | `background_sound` |
//! | background `+0x44` cutoff distance | `cutoff_distance_3c` |
//! | background `+0x48` scale flags | `scale_flags` (bits 0-3, the same four) |
//! | background `+0x4c`..`+0x54` interior, portal, exterior scale | the same |
//! | background `+0x58` interpolation speed (1/s) | 1 / `interpolation_time` (S) |
//! | environment `+0x00` name | the entry's name |
//! | environment `+0x20` `snde` | `sound_environment` |
//! | environment `+0x28` cutoff distance | `cutoff_distance` |
//! | environment `+0x2c` interpolation speed | `interpolation_speed` |
//!
//! An inside cluster sound (Halo 2's background `+0x28`) is not converted
//! and is named.

use std::io::{Read, Seek};

use h1convert::ambience::{
    BACKGROUND_SOUND, MAX_PALETTE, SOUND_ENVIRONMENT, background_entry, environment_entry,
};
use h3map::tag::Struct;
use h3map::{FourCc, H3Map};
use map::build::Block;
use map::{FourCC, TagId};
use tags::repo::TagKey;

use crate::structure::{block, int, key};
use crate::{Result, invalid};

/// Halo 2's background sound scale flag bits (override default scale, use
/// adjacent cluster as portal scale, as exterior scale, scale with weather
/// intensity): Halo 3's first four.
pub const SCALE_FLAGS: u32 = 0xf;

/// One Halo 3 acoustics palette entry, read.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entry {
    /// Its name.
    pub name: String,
    /// The sound environment's path.
    pub environment: Option<String>,
    /// The environment's cutoff distance and interpolation speed.
    pub environment_fields: [f32; 2],
    /// The background sound's path.
    pub background: Option<String>,
    /// The inside cluster sound's path.
    pub inside: Option<String>,
    /// The background's cutoff distance.
    pub cutoff: f32,
    /// Scale flags.
    pub scale_flags: u32,
    /// Interior, portal and exterior scale.
    pub scales: [f32; 3],
    /// Interpolation time, seconds.
    pub interpolation_time: f32,
}

/// One Halo 2 palette element: its bytes (the reference at `+0x20` a
/// fixup) and the store key it names.
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    /// The `lsnd` or `snde` key.
    pub key: TagKey,
    /// The element, [`BACKGROUND_SOUND`] or [`SOUND_ENVIRONMENT`] bytes.
    pub bytes: Vec<u8>,
}

/// A structure's ambient sound, Halo 2's way.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Acoustics {
    /// The background sound palette.
    pub backgrounds: Vec<Element>,
    /// The sound environment palette.
    pub environments: Vec<Element>,
    /// Per cluster: background sound and sound environment (-1 none).
    pub clusters: Vec<[i16; 2]>,
    /// What did not carry over, named.
    pub lost: Vec<String>,
    /// Per Halo 3 acoustics entry: its name and the clusters naming it.
    pub census: Vec<(String, usize)>,
}

fn path<R: Read + Seek>(
    map: &H3Map<R>,
    s: &Struct,
    field: &str,
    group: &str,
) -> Result<Option<String>> {
    let Some(r) = s.tag_ref(field) else {
        return Ok(None);
    };
    if r.datum.is_none() {
        return Ok(None);
    }
    let got = map.tag_group(r.datum)?;
    if got != FourCc::new(group).expect("fourcc") {
        return Err(invalid(format!(
            "acoustics {field} names a {got}, not a {group}"
        )));
    }
    Ok(Some(
        map.tag_name(r.datum)
            .ok_or_else(|| invalid(format!("acoustics {field}: a tag with no name")))?
            .to_owned(),
    ))
}

/// Reads the acoustics palette and each cluster's entry of the typed
/// `sbsp` root `sbsp`.
pub fn read<R: Read + Seek>(map: &H3Map<R>, sbsp: &Struct) -> Result<(Vec<Entry>, Vec<i16>)> {
    let mut entries = Vec::new();
    for e in sbsp.block("acoustics_palette").unwrap_or_default() {
        let f = |n: &str| {
            e.float(n)
                .ok_or_else(|| invalid(format!("acoustics entry has no {n}")))
        };
        let name = map
            .string_id(int(e, "name")? as u32)
            .unwrap_or_default()
            .to_owned();
        entries.push(Entry {
            name,
            environment: path(map, e, "sound_environment", "snde")?,
            environment_fields: [f("cutoff_distance")?, f("interpolation_speed")?],
            background: path(map, e, "background_sound", "lsnd")?,
            inside: path(map, e, "inside_cluster_sound", "lsnd")?,
            cutoff: f("cutoff_distance_3c")?,
            scale_flags: int(e, "scale_flags")? as u32,
            scales: [
                f("interior_scale")?,
                f("portal_scale")?,
                f("exterior_scale")?,
            ],
            interpolation_time: f("interpolation_time")?,
        });
    }
    let clusters = block(sbsp, "clusters")?
        .iter()
        .map(|c| int(c, "acoustics_index").map(|v| v as i16))
        .collect::<Result<_>>()?;
    Ok((entries, clusters))
}

fn put(e: &mut [u8], at: usize, v: f32) {
    e[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// Halo 2's ambient sound of `entries`, whose `clusters` (one per Halo 3
/// cluster) name them, with each extra cluster (`spill_parents`, after the
/// Halo 3 clusters) taking its parent's. Keys are under `prefix`. More than
/// [`MAX_PALETTE`] entries, or a cluster naming an entry past the palette,
/// is an error.
pub fn convert(
    entries: &[Entry],
    clusters: &[i16],
    spill_parents: &[u16],
    prefix: &str,
) -> Result<Acoustics> {
    if entries.len() > MAX_PALETTE {
        return Err(invalid(format!(
            "{} acoustics entries; Halo 2 plays at most {MAX_PALETTE}",
            entries.len()
        )));
    }
    let mut out = Acoustics::default();
    // Per entry: its background and environment element (-1 none).
    let mut of = Vec::new();
    for e in entries {
        let bg = match &e.background {
            Some(p) => {
                let mut b = background_entry(&e.name, TagId::NULL);
                put(&mut b, 0x44, e.cutoff);
                b[0x48..0x4c].copy_from_slice(&(e.scale_flags & SCALE_FLAGS).to_le_bytes());
                for (k, s) in e.scales.iter().enumerate() {
                    put(&mut b, 0x4c + 4 * k, *s);
                }
                // Halo 2 interpolates by a speed; Halo 3 by a time.
                if e.interpolation_time > 0.0 {
                    put(&mut b, 0x58, 1.0 / e.interpolation_time);
                }
                out.backgrounds.push(Element {
                    key: key(prefix, FourCC(*b"lsnd"), p),
                    bytes: b,
                });
                (out.backgrounds.len() - 1) as i16
            }
            None => -1,
        };
        let env = match &e.environment {
            Some(p) => {
                let mut b = environment_entry(&e.name, TagId::NULL);
                put(&mut b, 0x28, e.environment_fields[0]);
                put(&mut b, 0x2c, e.environment_fields[1]);
                out.environments.push(Element {
                    key: key(prefix, FourCC(*b"snde"), p),
                    bytes: b,
                });
                (out.environments.len() - 1) as i16
            }
            None => -1,
        };
        of.push([bg, env]);
        if let Some(p) = &e.inside {
            out.lost
                .push(format!("acoustics {}: inside cluster sound {p}", e.name));
        }
        if e.scale_flags & !SCALE_FLAGS != 0 {
            out.lost.push(format!(
                "acoustics {}: scale flags {:#x}",
                e.name,
                e.scale_flags & !SCALE_FLAGS
            ));
        }
        out.census.push((e.name.clone(), 0));
    }
    let mut source = Vec::with_capacity(clusters.len());
    for (c, &a) in clusters.iter().enumerate() {
        if a < 0 {
            source.push([-1, -1]);
            continue;
        }
        let pair = of.get(a as usize).ok_or_else(|| {
            invalid(format!(
                "cluster {c} names acoustics entry {a} of {}",
                entries.len()
            ))
        })?;
        out.census[a as usize].1 += 1;
        source.push(*pair);
    }
    out.clusters = source.clone();
    for &p in spill_parents {
        out.clusters.push(
            *source
                .get(p as usize)
                .ok_or_else(|| invalid(format!("spill parent {p} is no cluster")))?,
        );
    }
    Ok(out)
}

impl Acoustics {
    /// The palette `elements` as a block of `len`-byte elements, each
    /// element's reference a fixup naming `id(key)`; `None` when empty.
    pub fn palette(
        elements: &[Element],
        len: usize,
        mut id: impl FnMut(&TagKey) -> TagId,
    ) -> Option<(u32, Block)> {
        if elements.is_empty() {
            return None;
        }
        let mut b = Block::new(
            elements
                .iter()
                .flat_map(|e| e.bytes.iter().copied())
                .collect(),
        );
        for (k, e) in elements.iter().enumerate() {
            b.tag_ref((k * len + 0x20) as u32, id(&e.key));
        }
        Some((elements.len() as u32, b))
    }

    /// Both palettes, background sounds then sound environments.
    pub fn palettes(&self, mut id: impl FnMut(&TagKey) -> TagId) -> [Option<(u32, Block)>; 2] {
        [
            Self::palette(&self.backgrounds, BACKGROUND_SOUND, &mut id),
            Self::palette(&self.environments, SOUND_ENVIRONMENT, &mut id),
        ]
    }

    /// The same with only the elements whose key `keep` keeps: the others
    /// are left out (a tag the store does not hold would keep the level
    /// from entering) and each cluster naming one names none instead.
    pub fn keeping(&self, keep: impl Fn(&TagKey) -> bool) -> Acoustics {
        let filter = |list: &[Element]| -> (Vec<Element>, Vec<i16>) {
            let mut kept = Vec::new();
            let mut to = Vec::new();
            for e in list {
                if keep(&e.key) {
                    to.push(kept.len() as i16);
                    kept.push(e.clone());
                } else {
                    to.push(-1);
                }
            }
            (kept, to)
        };
        let (backgrounds, bg) = filter(&self.backgrounds);
        let (environments, env) = filter(&self.environments);
        let remap = |to: &[i16], i: i16| {
            if i < 0 {
                -1
            } else {
                to.get(i as usize).copied().unwrap_or(-1)
            }
        };
        Acoustics {
            backgrounds,
            environments,
            clusters: self
                .clusters
                .iter()
                .map(|&[b, e]| [remap(&bg, b), remap(&env, e)])
                .collect(),
            lost: self.lost.clone(),
            census: self.census.clone(),
        }
    }

    /// Every key the palettes name.
    pub fn keys(&self) -> impl Iterator<Item = &TagKey> {
        self.backgrounds
            .iter()
            .chain(&self.environments)
            .map(|e| &e.key)
    }
}

/// Puts `palettes` (background sounds, sound environments) at `+0xd4` and
/// `+0xdc` of the written `sbsp` root, in place of what the structure
/// writer put there.
pub fn put_structure_palettes(root: &mut Block, palettes: [Option<(u32, Block)>; 2]) {
    root.fixups.retain(|f| f.offset != 0xd4 && f.offset != 0xdc);
    for (at, p) in [0xd4u32, 0xdc].into_iter().zip(palettes) {
        let (count, child) = p.unwrap_or((0, Block::new(Vec::new())));
        root.bytes[at as usize..at as usize + 8].fill(0);
        if count > 0 {
            root.block(at, count, child);
        }
    }
}

#[cfg(test)]
#[path = "acoustics_tests.rs"]
mod tests;
