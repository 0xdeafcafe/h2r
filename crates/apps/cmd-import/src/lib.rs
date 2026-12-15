//! The import picker displays a caller-supplied [`Scan`]. [`run`] handles
//! plain `h2 import` (docs/apps/cli/import.md), using the caller's
//! [`Installer`] for install state and execution.

use std::path::{Path, PathBuf};

pub mod log;
pub mod schedule;
pub mod ring;
pub mod run;
pub mod ui;

pub use run::{Args, Event, Install, Installer, event_line, parse_args, pick, run, yes_picks};

/// What a source is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// The Halo 2 Xbox disc.
    Halo2Xbox,
    /// The Halo 2 Multiplayer Map Pack disc.
    MapPack,
    /// The Halo: Combat Evolved Xbox disc.
    Halo1Xbox,
    /// The Halo 3 Xbox 360 disc.
    Halo3Xbox,
    /// A folder of Halo PC retail levels and resource maps.
    Halo1Pc,
    /// A folder of Halo Custom Edition (community) maps.
    Halo1Ce,
    /// A folder of Halo 2 Xbox (version 8, retail build) maps, as h2x DLC.
    Halo2XboxDlc,
    /// A folder of Halo 2 Vista maps.
    Halo2Vista,
    /// A folder of loose Halo 3 Xbox 360 (cache version 11) maps, as h3x
    /// DLC: imported with the Halo 3 disc, whose shared maps they read.
    Halo3XboxDlc,
}

/// Whether the installer can take a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// An import exists for it.
    Supported,
    /// Detected, not importable.
    Unsupported,
}

impl Kind {
    /// What the user sees.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Halo2Xbox => "Halo 2 (Xbox disc)",
            Kind::MapPack => "Halo 2 Multiplayer Map Pack (Xbox disc)",
            Kind::Halo1Xbox => "Halo: Combat Evolved (Xbox disc)",
            Kind::Halo3Xbox => "Halo 3 (Xbox 360 disc)",
            Kind::Halo1Pc => "Halo PC levels",
            Kind::Halo1Ce => "Halo Custom Edition maps",
            Kind::Halo2XboxDlc => "Halo 2 Xbox DLC maps",
            Kind::Halo2Vista => "Halo 2 Vista maps",
            Kind::Halo3XboxDlc => "Halo 3 Xbox 360 DLC maps",
        }
    }

    /// Whether the installer takes it.
    pub fn status(self) -> Status {
        match self {
            Kind::Halo2Xbox
            | Kind::MapPack
            | Kind::Halo2XboxDlc
            | Kind::Halo2Vista
            | Kind::Halo1Xbox
            | Kind::Halo1Pc
            | Kind::Halo1Ce
            | Kind::Halo3Xbox
            | Kind::Halo3XboxDlc => Status::Supported,
        }
    }

    /// Every kind.
    pub const ALL: [Kind; 9] = [
        Kind::Halo2Xbox,
        Kind::MapPack,
        Kind::Halo2XboxDlc,
        Kind::Halo2Vista,
        Kind::Halo1Xbox,
        Kind::Halo1Pc,
        Kind::Halo1Ce,
        Kind::Halo3Xbox,
        Kind::Halo3XboxDlc,
    ];

    /// A stable short name: the agent API's (Studio's `content.sources`).
    pub fn slug(self) -> &'static str {
        match self {
            Kind::Halo2Xbox => "halo2",
            Kind::MapPack => "mappack",
            Kind::Halo2XboxDlc => "dlc",
            Kind::Halo2Vista => "halo2-vista",
            Kind::Halo1Xbox => "halo1-xbox",
            Kind::Halo1Pc => "halo1-pc",
            Kind::Halo1Ce => "ce",
            Kind::Halo3Xbox => "halo3",
            Kind::Halo3XboxDlc => "halo3-dlc",
        }
    }

    /// The source ID used by Studio's content and level pickers.
    pub fn source_id(self, path: &Path) -> String {
        format!("{}:{}", self.slug(), path.display())
    }

    /// The kind [`Kind::slug`] names.
    pub fn from_slug(slug: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.slug().eq_ignore_ascii_case(slug))
    }

    /// The game it belongs to.
    pub fn game(self) -> Game {
        match self {
            Kind::Halo2Xbox | Kind::MapPack | Kind::Halo2XboxDlc | Kind::Halo2Vista => Game::Halo2,
            Kind::Halo1Xbox | Kind::Halo1Pc | Kind::Halo1Ce => Game::Halo1,
            Kind::Halo3Xbox | Kind::Halo3XboxDlc => Game::Halo3,
        }
    }
}

/// The game a source belongs to, in the order a list shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Game {
    Halo2,
    Halo1,
    Halo3,
    /// Halo: Campaign Evolved: its level containers, which Studio opens and
    /// imports by themselves (no source kind of this importer).
    CampaignEvolved,
}

impl Game {
    pub const ALL: [Game; 4] = [Game::Halo2, Game::Halo1, Game::Halo3, Game::CampaignEvolved];

    pub fn label(self) -> &'static str {
        match self {
            Game::Halo2 => "Halo 2",
            Game::Halo1 => "Halo 1",
            Game::Halo3 => "Halo 3",
            Game::CampaignEvolved => "Campaign Evolved",
        }
    }

    /// Its key: the level finders' `GameInfo::key` and Studio's Open level
    /// tab (`halo2`, `halo1`, `halo3`, `campaign-evolved`).
    pub fn key(self) -> &'static str {
        match self {
            Game::Halo2 => "halo2",
            Game::Halo1 => "halo1",
            Game::Halo3 => "halo3",
            Game::CampaignEvolved => "campaign-evolved",
        }
    }
}

/// One thing the folder holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub kind: Kind,
    /// The disc image, or the folder of maps.
    pub path: PathBuf,
    /// Map file stems, lower case, sorted.
    pub maps: Vec<String>,
    /// The image's size, or the maps' total.
    pub bytes: u64,
    /// Seconds since the epoch: the image's, or the newest map's.
    pub mtime: u64,
}

/// A file the folder holds that no kind matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unknown {
    pub path: PathBuf,
    pub reason: String,
}

/// The installer rows and diagnostics from a discovery snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scan {
    /// Sorted by path, then kind.
    pub sources: Vec<Source>,
    /// `.iso` and `.map` files no kind matched, sorted by path.
    pub unknown: Vec<Unknown>,
}

impl Scan {
    /// A stable hash of every source's kind, path, size and mtime (FNV-1a;
    /// the same across runs and builds). It changes when a source is added,
    /// removed, resized or touched, and the maps' list is part of the size
    /// and time of a map folder. Studio's content home rescans on a change.
    pub fn fingerprint(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut eat = |b: &[u8]| {
            for &x in b {
                h ^= u64::from(x);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
            h ^= 0xff;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for s in &self.sources {
            eat(format!("{:?}", s.kind).as_bytes());
            eat(s.path.to_string_lossy().as_bytes());
            eat(&s.bytes.to_le_bytes());
            eat(&s.mtime.to_le_bytes());
            eat(&(s.maps.len() as u64).to_le_bytes());
        }
        h
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod ui_tests;
