//! Halo: Campaign Evolved's finder for the Open level picker
//! (`level_sources::Finder`, docs/dev/multi-game.md, "Level sources").
//!
//! It claims a folder's `.utoc` files by the IoStore magic in their head
//! and groups them into one Windows source. A level container's stem names
//! its level (`510`); the shared pool, the stub containers and the
//! cinematic sit under Shared, told from a level container by its chunk
//! count and flags, both in the head.

use level_sources::{Claim, Disc, Finder, GameInfo, Level, MapFile, Mode, Registry, TocFile};

/// The game's key.
pub const GAME: &str = "campaign-evolved";

/// The slug of the Windows install's Paks folder.
pub const SLUG: &str = "campaign-evolved-windows";

/// The chunk counts a level container holds: the smallest level (510) has
/// 253 and the largest (240) 3,893; the cinematic has 3, the stubs and the
/// global container 1, and the shared pool 122,800.
const LEVEL_CHUNKS: std::ops::RangeInclusive<u32> = 8..=5_000;

/// Campaign Evolved's finder.
pub struct Evolved;

/// Add Campaign Evolved's finder (called once, from the composition root).
pub fn register(r: &mut Registry) {
    r.register(Box::new(Evolved));
}

fn u32_head(head: &[u8], at: usize) -> u32 {
    head.get(at..at + 4).map_or(0, |v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
}

impl Finder for Evolved {
    fn game(&self) -> GameInfo {
        GameInfo { key: GAME, label: "Campaign Evolved", order: 3 }
    }

    fn disc(&self, _disc: &Disc) -> Claim {
        Claim::Unclaimed
    }

    fn map(&self, _map: &MapFile) -> Claim {
        Claim::Unclaimed
    }

    fn mode(&self, _map: &MapFile) -> Mode {
        Mode::Shared
    }

    fn container(&self, toc: &TocFile) -> Claim {
        if toc.head.get(0..16) == Some(&crate::utoc::MAGIC) {
            Claim::Source(SLUG, "Windows")
        } else {
            Claim::Unclaimed
        }
    }

    fn container_level(&self, toc: &TocFile) -> Level {
        let chunks = u32_head(&toc.head, 0x18);
        let flags = toc.head.get(0x50).copied().unwrap_or(0);
        let indexed = flags & 8 != 0;
        let compressed = flags & 1 != 0;
        let mode = if indexed && compressed && LEVEL_CHUNKS.contains(&chunks) {
            Mode::Campaign
        } else {
            Mode::Shared
        };
        Level { stem: toc.stem.clone(), mode }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toc_file(stem: &str, chunks: u32, flags: u8) -> TocFile {
        let mut head = vec![0u8; 0x90];
        head[0..16].copy_from_slice(&crate::utoc::MAGIC);
        head[0x18..0x1c].copy_from_slice(&chunks.to_le_bytes());
        head[0x50] = flags;
        TocFile { stem: stem.into(), head, ..TocFile::default() }
    }

    #[test]
    fn claims_by_the_toc_magic() {
        let f = Evolved;
        assert!(matches!(f.container(&toc_file("pakchunk510-windows", 253, 9)), Claim::Source(SLUG, "Windows")));
        let mut other = toc_file("x", 253, 9);
        other.head[0] = 0;
        assert!(matches!(f.container(&other), Claim::Unclaimed));
    }

    #[test]
    fn splits_levels_from_shared_containers() {
        let f = Evolved;
        assert_eq!(f.container_level(&toc_file("pakchunk510-windows", 253, 9)).mode, Mode::Campaign);
        assert_eq!(f.container_level(&toc_file("pakchunk115-windows", 767, 9)).mode, Mode::Campaign);
        // The cinematic, the stubs, the pool and the global container.
        assert_eq!(f.container_level(&toc_file("pakchunk340-windows", 3, 9)).mode, Mode::Shared);
        assert_eq!(f.container_level(&toc_file("pakchunk1-windows", 1, 8)).mode, Mode::Shared);
        assert_eq!(f.container_level(&toc_file("pakchunk0-windows", 122_800, 9)).mode, Mode::Shared);
        assert_eq!(f.container_level(&toc_file("global", 1, 0)).mode, Mode::Shared);
    }
}
