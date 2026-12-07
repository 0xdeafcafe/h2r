//! The bake's memory profile (docs/engine/native-render/lighting/gpu-paths.md,
//! "Memory profiles"): how much a BSP's bake may hold at once, traded for
//! speed. Every profile bakes the same bundle bit for bit; only the page
//! groups, the paths in flight and what overlaps change.
//!
//! | | Low | Balanced | High |
//! |---|---|---|---|
//! | page group ([`Memory::group_bytes`]) | 384 MiB | 768 MiB | 2 GiB |
//! | paths in flight ([`Memory::chunk`], capped by the device) | 512 Ki | 1 Mi | 2 Mi |
//! | path passes submitted ahead of the sums | 1 | 2 | 2 |
//! | a group's shade and finish beside the next group's paths | no | yes | yes |

/// How much a bake holds at once: `low` keeps one 384 MiB page group and
/// runs its steps in turn; `balanced` (the default) and `high` hold a
/// group's shade and finish beside the next group's paths, with larger
/// groups.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Memory {
    Low,
    #[default]
    Balanced,
    High,
}

impl Memory {
    pub const ALL: [Memory; 3] = [Memory::Low, Memory::Balanced, Memory::High];

    /// The word `--memory` and the `lighting.bake_memory` setting take.
    pub const fn name(self) -> &'static str {
        match self {
            Memory::Low => "low",
            Memory::Balanced => "balanced",
            Memory::High => "high",
        }
    }

    pub fn parse(s: &str) -> Option<Memory> {
        Memory::ALL.into_iter().find(|m| m.name().eq_ignore_ascii_case(s.trim()))
    }

    /// The most a page group holds from its paths to its last page's
    /// finish (`bsp::group_bytes`).
    pub const fn group_bytes(self) -> usize {
        match self {
            Memory::Low => 384 << 20,
            Memory::Balanced => 768 << 20,
            Memory::High => 2048 << 20,
        }
    }

    /// Paths in flight at once, before the device's largest storage
    /// binding caps it (`gpu_paths::PathTracer::chunk`): a group's covered
    /// texels stay within it.
    pub const fn chunk(self) -> usize {
        match self {
            Memory::Low => 1 << 19,
            Memory::Balanced => 1 << 20,
            Memory::High => 1 << 21,
        }
    }

    /// Path passes submitted before the CPU sums the oldest one's samples,
    /// each with a read-back buffer of its own. Only a fixed number of
    /// samples a texel (Draft, Standard) runs ahead: under a noise bar the
    /// next pass's texels wait for the sums.
    pub const fn passes_in_flight(self) -> usize {
        match self {
            Memory::Low => 1,
            Memory::Balanced | Memory::High => 2,
        }
    }

    /// Whether a group's shade, sun layers and finish run on a thread of
    /// their own while the next group is rasterised and its paths run, so
    /// the bake holds two groups at its peak.
    pub const fn overlap(self) -> bool {
        !matches!(self, Memory::Low)
    }
}

impl std::fmt::Display for Memory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}
