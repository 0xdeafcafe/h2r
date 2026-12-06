//! Which maps are imported and in what order ("Sources and dedup").
//!
//! Order: the Xbox disc's maps (campaign in level order, then multiplayer by
//! name), then the Halo PC maps by name, then the community's Custom Edition
//! maps by name. A level on both is the disc's.

use std::io::Read;
use std::path::{Path, PathBuf};

use h1_map::{CacheType, CE_VERSION, HEADER_LEN, ResourceKind, disc, parse_header};

use crate::{Error, Result};

/// Where a map came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SourceKind {
    /// The Xbox disc (cache version 5).
    Disc,
    /// One of Halo PC's own multiplayer levels ([`PC_LEVELS`]), in Custom
    /// Edition's format (`0x261`): official, like the disc's.
    Pc,
    /// A community Custom Edition map (`0x261`).
    CustomEdition,
}

impl SourceKind {
    /// The name written in store files.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disc => "disc",
            Self::Pc => "pc",
            Self::CustomEdition => "ce",
        }
    }

    /// From [`SourceKind::as_str`].
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "disc" => Some(Self::Disc),
            "pc" => Some(Self::Pc),
            "ce" => Some(Self::CustomEdition),
            _ => None,
        }
    }

    /// A map file in Custom Edition's format (`0x261`): a Halo PC level or
    /// a community map. The disc's keys win over its keys.
    pub fn is_pc_file(self) -> bool {
        matches!(self, Self::Pc | Self::CustomEdition)
    }

    /// An official level (the Xbox disc's or Halo PC's), not the
    /// community's: the map select lists it under Halo: CE, a community
    /// level under Custom Maps.
    pub fn official(self) -> bool {
        matches!(self, Self::Disc | Self::Pc)
    }
}

/// Halo PC's own multiplayer levels, the six the Xbox disc has not. Their
/// Custom Edition files are [`SourceKind::Pc`]; any other Custom Edition
/// map is the community's.
pub const PC_LEVELS: [&str; 6] = [
    "dangercanyon",
    "deathisland",
    "gephyrophobia",
    "icefields",
    "infinity",
    "timberland",
];

/// Campaign or multiplayer level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LevelKind {
    /// A campaign level.
    Campaign,
    /// A multiplayer level.
    Multiplayer,
}

/// One map to import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// Disc, Halo PC or community Custom Edition.
    pub kind: SourceKind,
    /// The map's file stem, lower case: the level's name in the store.
    pub stem: String,
    /// Campaign or multiplayer.
    pub level: LevelKind,
    /// The file, for a Custom Edition map. A disc map is read through the
    /// disc, by its stem.
    pub file: Option<PathBuf>,
}

/// A Custom Edition map skipped because the disc has the level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    /// The skipped map's stem.
    pub stem: String,
    /// What the report says.
    pub why: String,
}

/// The sources in import order, and what was left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Import in this order.
    pub sources: Vec<Source>,
    /// Custom Edition maps whose level the disc has.
    pub skipped: Vec<Skipped>,
}

/// The order of `disc` then `ce`: a Custom Edition map whose stem the disc
/// has is skipped and reported. Each list is put in its own order first
/// (disc: campaign in level order, then multiplayer by name; Custom Edition
/// files: the Halo PC levels by name, then the community's by name).
pub fn plan(disc: Vec<Source>, ce: Vec<Source>) -> Plan {
    let mut sources = disc;
    sources.sort_by_key(order_key);
    let mut ce = ce;
    ce.sort_by_key(order_key);
    let mut skipped = Vec::new();
    for s in ce {
        if sources
            .iter()
            .any(|d| d.kind == SourceKind::Disc && d.stem == s.stem)
        {
            skipped.push(Skipped {
                why: format!("level {} is on the disc; the disc's is used", s.stem),
                stem: s.stem,
            });
        } else {
            sources.push(s);
        }
    }
    Plan { sources, skipped }
}

fn order_key(s: &Source) -> (u8, usize, String) {
    match s.kind {
        SourceKind::Disc => match disc::CAMPAIGN_LEVELS.iter().position(|l| *l == s.stem) {
            Some(i) => (0, i, String::new()),
            None => (1, 0, s.stem.clone()),
        },
        SourceKind::Pc => (2, 0, s.stem.clone()),
        SourceKind::CustomEdition => (3, 0, s.stem.clone()),
    }
}

/// The disc's levels: every campaign level (all must be there), then each
/// other map except the UI map and the shared resource maps, as multiplayer.
pub fn disc_sources(d: &disc::Disc) -> Result<Vec<Source>> {
    let mut out = Vec::new();
    for l in disc::CAMPAIGN_LEVELS {
        if d.map(l).is_none() {
            return Err(Error::NoCampaignMap(l.into()));
        }
        out.push(Source {
            kind: SourceKind::Disc,
            stem: l.into(),
            level: LevelKind::Campaign,
            file: None,
        });
    }
    for e in &d.maps {
        let stem = disc::map_stem(e).to_ascii_lowercase();
        if disc::CAMPAIGN_LEVELS.contains(&stem.as_str())
            || disc::CAMPAIGN_EXTRAS.contains(&stem.as_str())
        {
            continue;
        }
        out.push(Source {
            kind: SourceKind::Disc,
            stem,
            level: LevelKind::Multiplayer,
            file: None,
        });
    }
    out.sort_by_key(order_key);
    Ok(out)
}

/// The shared resource maps a Custom Edition map reads: not levels.
pub const CE_RESOURCE_MAPS: [&str; 3] = ["bitmaps", "sounds", "loc"];

/// Maps in a Custom Edition folder that are not levels: the resource maps
/// and the UI map.
fn is_ce_support_map(stem: &str) -> bool {
    CE_RESOURCE_MAPS.contains(&stem) || stem == "ui"
}

/// The store's stem of a Custom Edition map file: the file name without
/// `.map`, lower case, every character other than a letter, digit or `_`
/// as `_` (`Yoyorast Island V2.map` is `yoyorast_island_v2`). The stem is a
/// file name in the store (`levels/<stem>.toml`) and a word on the command
/// line (`--only`), so it has no spaces or capitals.
pub fn ce_stem(file_stem: &str) -> String {
    file_stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// The resource maps a map in Custom Edition's format needs in one folder
/// before it is opened: `bitmaps.map` and `sounds.map`, those its tags use
/// (`uses`, `h1_map::H1Map::resource_tags`). Its text tags need no
/// `loc.map` up front: without one they are found by path in the text
/// donors (`h1_map::TextDonor`), each one found nowhere a named error.
pub fn needed_up_front(uses: &[(ResourceKind, usize)]) -> Vec<(ResourceKind, usize)> {
    uses.iter().copied().filter(|&(k, _)| k != ResourceKind::Loc).collect()
}

/// Where a map in Custom Edition's format reads its resource maps, and
/// whether they are borrowed (`h1_map::ResourceMaps::borrowed`): its own
/// folder `own` when it has every map [`needed_up_front`], else the first
/// of `others` that has (Halo PC's, whose tags the map finds by path).
/// None has them: [`Error::NoResourceMaps`], naming each file the map needs
/// and the folders looked in.
pub fn resource_dir(
    file: &str,
    own: &Path,
    others: &[PathBuf],
    uses: &[(ResourceKind, usize)],
) -> Result<(PathBuf, bool)> {
    let needs = needed_up_front(uses);
    let has = |d: &Path| needs.iter().all(|(k, _)| d.join(k.file_name()).is_file());
    if has(own) {
        return Ok((own.to_owned(), false));
    }
    if let Some(d) = others.iter().find(|d| d.as_path() != own && has(d)) {
        return Ok((d.clone(), true));
    }
    let named: Vec<String> = needs
        .iter()
        .map(|&(k, n)| format!("{} ({n} {})", k.file_name(), k.holds()))
        .collect();
    let looked: Vec<String> = std::iter::once(own)
        .chain(others.iter().map(PathBuf::as_path).filter(|d| *d != own))
        .map(|d| d.display().to_string())
        .collect();
    Err(Error::NoResourceMaps {
        file: file.into(),
        needs: named.join(" and "),
        dirs: looked.join(", "),
    })
}

/// The Custom Edition levels in `dir`: every `.map` that is not a resource
/// map or the UI map. A file that is not a Custom Edition map is a named
/// error, not skipped.
pub fn ce_sources(dir: &Path) -> Result<Vec<Source>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        let Some(file_stem) = lower.strip_suffix(".map") else {
            continue;
        };
        if is_ce_support_map(file_stem) {
            continue;
        }
        let stem = ce_stem(file_stem);
        let mut head = vec![0u8; HEADER_LEN];
        std::fs::File::open(&path)?.read_exact(&mut head)?;
        let header = parse_header(&head)?;
        if header.version != CE_VERSION {
            return Err(Error::NotCustomEdition {
                file: name.into(),
                version: header.version,
            });
        }
        let level = match header.cache_type {
            CacheType::Campaign => LevelKind::Campaign,
            CacheType::Multiplayer => LevelKind::Multiplayer,
            _ => continue,
        };
        // A Halo PC level by its file and the name its header carries; any
        // other map, a community one.
        let pc = level == LevelKind::Multiplayer
            && PC_LEVELS.contains(&stem.as_str())
            && header.name.eq_ignore_ascii_case(&stem);
        out.push(Source {
            kind: if pc { SourceKind::Pc } else { SourceKind::CustomEdition },
            stem,
            level,
            file: Some(path),
        });
    }
    out.sort_by(|a, b| a.stem.cmp(&b.stem));
    if let Some(w) = out.windows(2).find(|w| w[0].stem == w[1].stem) {
        return Err(Error::DuplicateStem {
            stem: w[0].stem.clone(),
            a: file_name(&w[0]),
            b: file_name(&w[1]),
        });
    }
    Ok(out)
}

fn file_name(s: &Source) -> String {
    s.file
        .as_ref()
        .and_then(|f| f.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}
