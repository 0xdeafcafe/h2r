//! Which maps are imported and in what order ("Sources and dedup").
//!
//! Order: the Xbox disc's maps (campaign in level order, then multiplayer by
//! name), then Custom Edition maps by name. A level on both is the disc's.

use std::io::Read;
use std::path::{Path, PathBuf};

use h1map::{CacheType, CE_VERSION, HEADER_LEN, disc, parse_header};

use crate::{Error, Result};

/// Where a map came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SourceKind {
    /// The Xbox disc (cache version 5).
    Disc,
    /// A Custom Edition map (`0x261`).
    CustomEdition,
}

impl SourceKind {
    /// The name written in store files.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disc => "disc",
            Self::CustomEdition => "ce",
        }
    }

    /// From [`SourceKind::as_str`].
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "disc" => Some(Self::Disc),
            "ce" => Some(Self::CustomEdition),
            _ => None,
        }
    }
}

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
    /// Disc or Custom Edition.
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
/// (disc: campaign in level order, then multiplayer by name; CE: by name).
pub fn plan(disc: Vec<Source>, ce: Vec<Source>) -> Plan {
    let mut sources = disc;
    sources.sort_by_key(|s| order_key(s));
    let mut ce = ce;
    ce.sort_by(|a, b| a.stem.cmp(&b.stem));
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
        SourceKind::CustomEdition => (2, 0, s.stem.clone()),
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
const CE_RESOURCE_MAPS: [&str; 3] = ["bitmaps", "sounds", "loc"];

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
        let Some(stem) = lower.strip_suffix(".map") else {
            continue;
        };
        if CE_RESOURCE_MAPS.contains(&stem) {
            continue;
        }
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
        out.push(Source {
            kind: SourceKind::CustomEdition,
            stem: stem.into(),
            level,
            file: Some(path),
        });
    }
    out.sort_by(|a, b| a.stem.cmp(&b.stem));
    Ok(out)
}
