//! Halo 2's own finder: the host game's discs and map folders.
//!
//! | Slug | What | Claimed by |
//! |---|---|---|
//! | `halo2` | the Xbox disc | title ID `0x4D530064` |
//! | `mappack` | the Multiplayer Map Pack disc | its layout |
//! | `dlc` | a folder of retail-build Xbox maps | `daeh`, version 8, the retail build string |
//! | `halo2-vista` | a folder of Halo 2 PC (Vista) maps | `daeh`, version 8, any other build |

use crate::facts::{Disc, Layout, MapFile};
use crate::{Claim, Finder, GameInfo, Mode, Registry};

/// The game's key.
pub const GAME: &str = "halo2";
/// Halo 2's title ID in the XBE certificate.
pub const TITLE_ID: u32 = 0x4D53_0064;
/// The Halo 2 header's build string.
const BUILD_AT: usize = 0x120;
/// The cache type word.
const TYPE_AT: usize = 0x140;

/// Halo 2's finder.
pub struct Halo2;

/// Add Halo 2's finder.
pub fn register(r: &mut Registry) {
    r.register(Box::new(Halo2));
}

fn c_str(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

fn word(head: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(head.get(at..at + 4)?.try_into().ok()?))
}

/// A Halo 2 map's mode from its header's cache type; reserved names are
/// shared whatever the header says.
fn mode_of(m: &MapFile) -> Mode {
    if ["shared", "single_player_shared", "mainmenu"].contains(&m.stem.as_str()) {
        return Mode::Shared;
    }
    match word(&m.head, TYPE_AT) {
        Some(0) => Mode::Campaign,
        Some(1) => Mode::Multiplayer,
        Some(2..=4) => Mode::Shared,
        // A header too short or of a type we do not know: a multiplayer map
        // is the safe place for a map to be found.
        _ => Mode::Multiplayer,
    }
}

/// Whether a head is a Halo 2 cache file (`daeh`, version 8), and its build.
fn halo2_build(head: &[u8]) -> Option<String> {
    (head.get(0..4)? == b"daeh" && word(head, 4)? == 8).then(|| head.get(BUILD_AT..BUILD_AT + 32).map(c_str).unwrap_or_default())
}

impl Finder for Halo2 {
    fn game(&self) -> GameInfo {
        GameInfo { key: GAME, label: "Halo 2", order: 1 }
    }

    fn disc(&self, disc: &Disc) -> Claim {
        match disc.layout {
            Layout::MapPack => Claim::Source("mappack", "Map pack"),
            Layout::Xbox { title_id: TITLE_ID, .. } => Claim::Source("halo2", "Xbox"),
            _ => Claim::Unclaimed,
        }
    }

    fn map(&self, map: &MapFile) -> Claim {
        match halo2_build(&map.head) {
            Some(b) if b == map::build::BUILD_STRING => Claim::Source("dlc", "Xbox DLC"),
            Some(_) => Claim::Source("halo2-vista", "PC"),
            None => Claim::Unclaimed,
        }
    }

    fn mode(&self, map: &MapFile) -> Mode {
        mode_of(map)
    }
}
