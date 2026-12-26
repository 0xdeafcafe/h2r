//! Halo 2 retail Xbox (cache v8) reader and writer, with no game data or unsafe code.
//!
//! [`Map::open`] opens a file; [`Map::from_reader`] accepts a seekable stream,
//! and [`Map::from_region`] reads directly from a bounded region of a disc.
//! Only indexes and strings are loaded eagerly. Tag payloads are read on demand.
//! All file offsets are relative to the map, even when it lives inside a disc.
//!
//! See `docs/formats/map/map-format.md` for provenance, addressing rules and limitations.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

/// Whole-cache builder: write a complete map from a set of tags.
pub mod arena;
pub mod build;
/// A converted tag: a block tree and its raw resources, ready to install.
pub mod converted;
/// An invented one-image Halo 2 `bitm` for fixtures.
pub mod flat_bitmap;
/// Engine checksum and streaming checksum state.
pub mod checksum;
mod format;
/// The scenario entry counts the engine keeps state for.
pub mod limits;
mod reader;
/// Converted campaign recording controls shared by the encoder and playback.
pub mod recording;
pub mod scenario_layout;
/// The Halo 2 `sky ` tag decoded into values.
pub mod sky;
/// The engine a cache file is built for, and the bounds it holds a file to.
pub mod target;
/// Pass-through cache writing (not a rebuild) and bounded edits.
pub mod writer;

pub use format::*;
pub use reader::{Map, MapReader, NativeMap};
pub use target::CacheTarget;

/// A malformed, unsupported or unreadable cache file.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The backing stream failed.
    #[error("map I/O: {0}")]
    Io(#[from] std::io::Error),
    /// A structural invariant was violated.
    #[error("invalid map: {0}")]
    Invalid(&'static str),
    /// Cache version or platform is outside this reader's scope.
    #[error("unsupported cache: {0}")]
    Unsupported(String),
    /// A file range falls outside the map or a metadata pointer's region.
    #[error("{what} range {offset:#x}+{size:#x} exceeds {limit:#x}")]
    Bounds {
        /// The range's purpose.
        what: &'static str,
        /// Requested offset.
        offset: u64,
        /// Requested byte count.
        size: u64,
        /// Exclusive upper bound.
        limit: u64,
    },
    /// A built map's tag memory (its index, BSP region and metadata,
    /// header `+0x1c`) is over the engine's for its cache type; says by how
    /// much and which tag groups take the most.
    #[error("metadata exceeds the engine's tag memory for this cache type: {0}")]
    TagMemory(String),
    /// The completed file exceeds its cache slot, independently of tag memory.
    #[error("map exceeds the engine's cache size limit ({size} bytes, limit {limit}, {raw} bytes of local resources)")]
    CacheSize {
        /// Finished length including alignment.
        size: u32,
        /// Capacity selected by the caller or cache type.
        limit: u64,
        /// Unpadded payload of the local raw resources.
        raw: u64,
    },
    /// An allocation or configured table-size limit was exceeded.
    #[error("map allocation exceeds supported limits")]
    Limit,
    /// A string is not UTF-8 (retail tables are ASCII).
    #[error("invalid UTF-8 in {0}")]
    Encoding(&'static str),
    /// No live tag matches a query, including its datum salt.
    #[error("tag not found")]
    TagNotFound,
    /// Several groups share the requested name; qualify with a group or ID.
    #[error("ambiguous tag name; use TagQuery::NameInGroup or a TagId")]
    AmbiguousName,
    /// A tag has no local payload, e.g. an unresolved null index address.
    #[error("tag has no payload in this map")]
    NoTagData,
}

/// Result type for this crate.
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod build_tests;

/// Marker in a converted hlmt voice variant's word at +0x24. Its low
/// word is the signed Halo 1 selector. Ordinary model variants opt out.
pub const H1_VOICE_VARIANT: u32 = 0x4831_0000;

/// Marker in a converted udlg source row's word at +0x00, outside the
/// native indexed vocabulary. Its low word is the Halo 1 slot index.
pub const H1_DIALOGUE_SLOT: u32 = 0x4831_0000;

/// Provenance of a native vocalization in a converted dialogue bank.
pub const H1_NATIVE_DIALOGUE_SLOT: u32 = 0x4832_0000;

/// The high word of the original Halo 1 damage category, kept for dialogue
/// in `h1_damage_category`, a field of the Halo 1 extension of a Halo 1
/// `jpt!` (`h1=` in `defs/jpt_.txt`; Halo 2's `stun` at +0x34 is not it).
/// Halo 2's own damage category at +0x12 uses Halo 2's numbering.
pub const H1_DAMAGE_CATEGORY: u32 = 0x4831_0000;

/// Unit death line for the authored Halo 1 damage impulse threshold.
pub const H1_DEATH_FLYING_LINE: usize = 0x140;

/// The periodic query and its reply in Halo 1's wait behaviour.
pub const H1_SEARCH_QUERY_LINE: usize = 0x850;
/// The reply to the periodic search query.
pub const H1_SEARCH_REPLY_LINE: usize = 0x860;

/// Attacker and victim utterances for the original nonlethal damage stimuli.
pub const fn h1_injury_line(offset: usize) -> bool {
    matches!(offset, 0x160 | 0x170 | 0x180 | 0x1e0 | 0x210 | 0x250 | 0x260 | 0x2a0 | 0x2e0)
}

/// Halo 1 kill stimulus 0's attacker lines for damage categories that
/// have no distinct Halo 2 vocalization. The second word is a source
/// udlg byte offset.
pub const H1_WEAPON_KILL_LINES: &[(u16, usize)] = &[
    (5, 0x450),  // sniper rifle
    (8, 0x4c0),  // mounted weapon
    (11, 0x430), // needler
    (12, 0x4a0), // shotgun
];

/// Speaker-independent victim classes used by Halo 1's automatic dialogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum H1DialogueClass {
    /// No other class applies.
    Other = 0,
    /// A player's unit.
    Player = 1,
    /// A human actor.
    Human = 2,
    /// A Covenant actor.
    Covenant = 4,
    /// A Flood combat form.
    CombatForm = 8,
    /// A Flood carrier form.
    Carrier = 16,
    /// A Flood infection form.
    InfectionForm = 32,
    /// A Sentinel.
    Sentinel = 64,
}

impl H1DialogueClass {
    /// H1's actor-kind classification at 0x146089. Halo 2 preserves these
    /// actor type values when installing the converted actor's char.
    pub const fn actor(kind: u16) -> Self {
        match kind {
            0..=5 | 14 => Self::Covenant,
            6..=8 => Self::Human,
            9 => Self::CombatForm,
            10 => Self::InfectionForm,
            11 => Self::Carrier,
            12 | 13 => Self::Sentinel,
            _ => Self::Other,
        }
    }

    /// The attacker's cheer for killing a hostile of this class, as a
    /// source udlg byte offset.
    pub const fn hostile_kill_line(self) -> Option<usize> {
        match self {
            Self::Player => Some(0x380),
            Self::Covenant => Some(0x3a0),
            Self::CombatForm => Some(0x3c0),
            Self::Carrier => Some(0x3e0),
            Self::Sentinel => Some(0x400),
            _ => None,
        }
    }
}

/// Victim-specific attacker cheers that use the generic H2 kill candidate.
pub const fn h1_species_kill_line(offset: usize) -> bool {
    matches!(offset, 0x380 | 0x3a0 | 0x3c0 | 0x3e0 | 0x400)
}
/// Lethal friendly-fire reactions spoken by the attacker.
pub const fn h1_friendly_kill_line(offset: usize) -> bool {
    matches!(offset, 0x320 | 0x340)
}

/// Nearby allies respond after one of these source utterances finishes.
pub const fn h1_allied_reply_line(offset: usize) -> bool {
    matches!(
        offset,
        0x190 | 0x1f0 | 0x330 | 0x350 | 0x370 | 0x390 | 0x3b0 | 0x3d0 | 0x3f0 | 0x410
            | 0x560 | 0x590 | 0x5b0
    )
}

/// Ally-witness remarks, after the engine reports a unit's death.
pub const fn h1_kill_witness_line(offset: usize) -> bool {
    matches!(offset, 0x630 | 0x640 | 0x650 | 0x660 | 0x670 | 0x680 | 0x690)
}

/// The original multikill trigger and the nearby reply to a player.
pub const H1_KILLING_SPREE_LINE: usize = 0x4d0;
/// The nearby reply to a player's killing spree.
pub const H1_KILLING_SPREE_REPLY_LINE: usize = 0x5d0;

/// Exchanges based on perception, cover and group movement.
pub const fn h1_tactical_dialogue_line(offset: usize) -> bool {
    matches!(
        offset,
        0x6e0 | 0x7c0 | 0x7d0 | 0x7e0 | 0x7f0 | 0x800 | 0x810 | 0x820 | 0x830
            | 0x8a0 | 0x8b0 | 0x8f0 | 0x900 | 0x9e0 | 0xa20 | 0xa30
    )
}

/// Notices that lack an authored Halo 2 vocalization or have a separate
/// source remark at the same native event.
pub const fn h1_actor_notice_line(offset: usize) -> bool {
    matches!(offset, 0x720 | 0xa50 | 0xb70)
}

/// Remarks selected by the original firing-burst conditions.
pub const fn h1_firing_line(offset: usize) -> bool {
    matches!(offset, 0x960 | 0x970 | 0x980 | 0x990 | 0x9a0)
}

/// Alerts and involuntary speech driven by the selected grenade danger.
pub const fn h1_grenade_dialogue_line(offset: usize) -> bool {
    matches!(offset, 0x280 | 0x760 | 0x770 | 0x780 | 0x790)
}

/// Remarks and replies spoken during the original combat aftermath.
pub const fn h1_postcombat_line(offset: usize) -> bool {
    matches!(
        offset,
        0xbf0 | 0xc10 | 0xc60 | 0xc70 | 0xc80 | 0xc90 | 0xca0 | 0xcb0 | 0xcc0 | 0xcd0
    )
}

/// Involuntary Flood speech when the unit resumes life.
pub const H1_REVIVAL_LINE: usize = 0xb80;

/// Authored source lines with no selection rule or incoming fallback in the
/// retail executable. Preserve their indices for explicit sound lookup.
pub const fn h1_unselected_dialogue_line(offset: usize) -> bool {
    matches!(offset, 0xa90 | 0xaa0 | 0xb60)
}

/// Marker on rebuilt hlmt tags that carry Halo 1 physical speech rules.
pub const H1_PHYSICAL_DIALOGUE: u32 = 0x4831_0000;
/// Flag: the unit screams while in freefall.
pub const H1_DIALOGUE_CAN_SCREAM_IN_FREEFALL: u32 = 1;
/// Flag: passengers speak while their vehicle is airborne.
pub const H1_DIALOGUE_AIRBORNE_PASSENGERS: u32 = 2;
/// Involuntary speech while falling.
pub const H1_FREEFALL_LINE: usize = 0x0b0;

/// Involuntary speech when damage destroys a collision region.
pub const fn h1_region_dialogue_line(offset: usize) -> bool {
    matches!(offset, 0x0d0 | 0x0e0)
}
