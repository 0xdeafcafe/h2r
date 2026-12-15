//! Which system a guest address belongs to, and its name where one is
//! known: the labels of the nested timing by call target
//! (docs/live/sim-bench/sim-attribution.md, "Nested timing by call target").
//!
//! The windows are the owner map of the attribution study: each runs from
//! its start to the next one's, with a confidence (H named anchors inside
//! it, M structural, L neighbourhood). An address can sit in a neighbour's
//! window at the edges. A name comes from [`TARGETS`], the hot rows'
//! callees and type slots, then from the named points
//! (`guest_layout::points::by_base`).

/// One window of the owner map: (start, system, confidence).
pub const WINDOWS: &[(u32, &str, char)] = &[
    (0x012000, "render", 'H'),
    (0x052000, "net", 'M'),
    (0x09b000, "havok_glue", 'L'),
    (0x0a0000, "math", 'L'),
    (0x0a8000, "render", 'L'),
    (0x0b6000, "obj", 'H'),
    (0x0c0b00, "light", 'H'),
    (0x0c4000, "unit", 'H'),
    (0x0d4de0, "dmg", 'H'),
    (0x0dc400, "biped", 'H'),
    (0x0e7000, "unit", 'L'),
    (0x0ee900, "veh", 'H'),
    (0x0f8000, "weap", 'H'),
    (0x0fda00, "weap", 'H'),
    (0x108a00, "obj", 'H'),
    (0x109300, "dev", 'M'),
    (0x10dc70, "unit", 'M'),
    (0x115000, "dev", 'H'),
    (0x11be20, "coll", 'M'),
    (0x11c470, "math", 'M'),
    (0x11e5e0, "coll", 'H'),
    (0x11e900, "math", 'M'),
    (0x120a90, "cache", 'H'),
    (0x123b30, "main", 'H'),
    (0x124800, "input", 'H'),
    (0x1251e0, "sound", 'H'),
    (0x12b0e0, "main", 'H'),
    (0x12c0d0, "cache", 'H'),
    (0x12e900, "render", 'M'),
    (0x131c20, "light", 'M'),
    (0x131ff0, "render", 'M'),
    (0x137bd0, "data", 'M'),
    (0x137c20, "main", 'H'),
    (0x139100, "ui", 'H'),
    (0x13b390, "func", 'H'),
    (0x13bf00, "cache", 'M'),
    (0x13e5c7, "ui", 'L'),
    (0x140000, "math", 'M'),
    (0x141350, "math", 'H'),
    (0x146240, "main", 'H'),
    (0x1476c7, "ui", 'H'),
    (0x14a280, "coll", 'H'),
    (0x14a900, "players", 'H'),
    (0x153870, "players", 'L'),
    (0x1552e0, "camera", 'H'),
    (0x155ea0, "ui", 'M'),
    (0x157450, "gameeng", 'H'),
    (0x165000, "fp", 'H'),
    (0x168800, "coll", 'H'),
    (0x16b570, "data", 'H'),
    (0x16c000, "math", 'L'),
    (0x16e000, "cache", 'H'),
    (0x16eb00, "camera", 'H'),
    (0x173000, "fx", 'H'),
    (0x17b7b0, "fx", 'L'),
    (0x17c900, "func", 'M'),
    (0x17cc60, "fx", 'L'),
    (0x17d220, "fx", 'M'),
    (0x180000, "havok_glue", 'L'),
    (0x183e40, "render", 'L'),
    (0x185ab0, "players", 'H'),
    (0x1887d0, "sound", 'M'),
    (0x18e1f0, "data", 'H'),
    (0x18e700, "main", 'H'),
    (0x18f700, "input", 'L'),
    (0x195000, "gameeng", 'L'),
    (0x19bcd0, "ui", 'L'),
    (0x19f000, "players", 'M'),
    (0x1a0000, "cache", 'H'),
    (0x1a1000, "players", 'M'),
    (0x1a6f70, "ai.behav", 'M'),
    (0x1c2130, "ui", 'L'),
    (0x1c25a0, "havok_glue", 'H'),
    (0x1c6000, "anim", 'H'),
    (0x1c7450, "ai.top", 'M'),
    (0x1cac00, "coll", 'M'),
    (0x1cb000, "anim", 'H'),
    (0x1ce000, "havok_glue", 'M'),
    (0x1d5000, "model", 'M'),
    (0x1da000, "anim", 'H'),
    (0x1de000, "coll", 'H'),
    (0x1df000, "gameeng", 'M'),
    (0x1df5d0, "ai.actors", 'M'),
    (0x1e5500, "havok_glue", 'H'),
    (0x1e6a40, "ui", 'M'),
    (0x1eb550, "gameeng", 'L'),
    (0x1edd00, "havok_glue", 'H'),
    (0x1f0000, "havok_glue", 'H'),
    (0x1f2fe0, "ai.action", 'M'),
    (0x1fa000, "ai.recanim", 'M'),
    (0x1fc000, "ai.action", 'M'),
    (0x200000, "ai.squads", 'M'),
    (0x205400, "veh", 'M'),
    (0x207b00, "sound", 'M'),
    (0x208000, "hs", 'H'),
    (0x20aee0, "gameeng", 'L'),
    (0x20afb0, "ai.dialogue", 'M'),
    (0x210000, "ai.path", 'M'),
    (0x210db0, "coll", 'L'),
    (0x2136c0, "cache", 'H'),
    (0x215690, "input", 'M'),
    (0x2185d0, "sound", 'H'),
    (0x2229d0, "input", 'M'),
    (0x223240, "render", 'H'),
    (0x225700, "main", 'L'),
    (0x2266a0, "havok_glue", 'L'),
    (0x22a000, "ui", 'M'),
    (0x23a000, "camera", 'H'),
    (0x23e000, "fx", 'M'),
    (0x244000, "havok_glue", 'M'),
    (0x246000, "fx", 'H'),
    (0x249d60, "sound", 'L'),
    (0x24a000, "ui", 'L'),
    (0x255b10, "ai.action", 'M'),
    (0x257000, "ai.cs", 'M'),
    (0x25a000, "ai.perception", 'M'),
    (0x25e000, "ai.target", 'M'),
    (0x268000, "ai.clumps", 'M'),
    (0x26c000, "ai.firepos", 'M'),
    (0x26e3d0, "ai.behav", 'M'),
    (0x26f150, "ai.path", 'M'),
    (0x272000, "ai.squads", 'M'),
    (0x276000, "ai.cs", 'M'),
    (0x278000, "havok_glue", 'L'),
    (0x279000, "anim", 'H'),
    (0x28d000, "ai.squads", 'M'),
    (0x296000, "ai.action", 'M'),
    (0x29ed00, "ai.hs", 'L'),
    (0x2ae000, "sound", 'M'),
    (0x2b0000, "ui", 'L'),
    (0x2c0bf0, "ai.path", 'M'),
    (0x2c4e10, "ui", 'L'),
    (0x2d0000, "crt", 'H'),
    (0x2d8000, "havok", 'H'),
    (0x320560, "crt", 'H'),
    (0x338000, "crt", 'M'),
    (0x372000, "crt", 'H'),
    (0x379c60, "sound", 'H'),
    (0x3873a0, "sound", 'H'),
    (0x3a0620, "net", 'H'),
    (0x3e0400, "ui", 'H'),
    (0x3f5240, "render", 'H'),
];

/// Single functions the windows place wrongly.
const OVERRIDES: &[(u32, &str)] = &[
    (0x024590, "math"),
    (0x02b400, "math"),
    (0x030bf0, "math"),
    (0x039e50, "camera"),
    (0x03f450, "cache"),
    (0x03f500, "cache"),
    (0x09f550, "havok_glue"),
    (0x11c920, "cache"),
    (0x12dcb0, "cache"),
    (0x146320, "math"),
];

/// The hot rows' callees and the type slots they reach, by address
/// (`tick_phases::object_walks`, `havok_shell::GUEST_CALLS`, the object
/// updates' kernels). Points not listed here are named by the point table.
pub const TARGETS: &[(u32, &str)] = &[
    // The object walks' callees.
    (0x0b83b0, "delete tree"),
    (0x0b8460, "delete finish"),
    (0x0bc470, "object pre update"),
    (0x0bc820, "object post update"),
    (0x0bd090, "node matrices"),
    (0x0bf380, "collector"),
    (0x0fd910, "deferred fire"),
    (0x108c60, "object type update"),
    (0x109580, "early mover wake"),
    (0x109660, "post list visit"),
    // Type slots +40 (update), +44 (post) and the unit pose.
    (0x0c6b30, "unit update"),
    (0x0dd360, "biped update"),
    (0x0dd990, "biped post update"),
    (0x0efde0, "vehicle update"),
    (0x0f8de0, "projectile update"),
    (0x0fdfb0, "weapon update"),
    (0x106790, "device update"),
    (0x10a2f0, "scenery update"),
    (0x10b4d0, "item update"),
    (0x112070, "unit pose"),
    (0x1152e0, "machine update"),
    (0x118700, "creature update"),
    (0x118b80, "creature post update"),
    (0x11bce0, "crate update"),
    // The Havok step's guest calls.
    (0x1c2690, "physics rebuild"),
    (0x1c27a0, "physics teardown"),
    (0x1c4040, "pressure eviction"),
    (0x1c4260, "bodies to objects"),
    (0x1c4a20, "entity body sync"),
    (0x2268e0, "physics activity"),
    (0x278f00, "havok overflow"),
    (0x2797a0, "body iterator next"),
    (0x2d8890, "monitor rewind"),
    (0x2d8910, "monitor reserve"),
    (0x2d8ab0, "monitor flush"),
    (0x31c7d0, "havok solver key"),
    (0x3212c5, "_clearfp"),
    (0x3212d6, "_controlfp"),
    (0x3728c0, "pair manager update"),
];

/// The system that owns `addr`: an override, else the window it falls in,
/// else `other`.
pub fn system(addr: u32) -> &'static str {
    if let Some(&(_, s)) = OVERRIDES.iter().find(|(a, _)| *a == addr) {
        return s;
    }
    let i = WINDOWS.partition_point(|&(start, _, _)| start <= addr);
    if i == 0 { "other" } else { WINDOWS[i - 1].1 }
}

/// A name for `addr`: [`TARGETS`], else the point table's.
pub fn name(addr: u32) -> Option<&'static str> {
    TARGETS
        .iter()
        .find(|(a, _)| *a == addr)
        .map(|&(_, n)| n)
        .or_else(|| guest_layout::points::by_base(addr).map(|p| p.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_ascend_and_targets_are_unique() {
        assert!(WINDOWS.windows(2).all(|w| w[0].0 < w[1].0), "windows in address order");
        assert!(WINDOWS.iter().all(|w| matches!(w.2, 'H' | 'M' | 'L')));
        let mut seen = std::collections::BTreeSet::new();
        assert!(TARGETS.iter().all(|(a, _)| seen.insert(*a)), "one name per target");
    }

    #[test]
    fn an_address_falls_in_the_window_that_starts_at_or_below_it() {
        assert_eq!(system(0xdd360), "biped");
        assert_eq!(system(0x0dc400), "biped", "a window's first address");
        assert_eq!(system(0x0e6fff), "biped", "a window's last address");
        assert_eq!(system(0x1c4a20), "havok_glue");
        assert_eq!(system(0x2e0000), "havok");
        assert_eq!(system(0x09f550), "havok_glue", "an override");
        assert_eq!(system(0x11c920), "cache", "an override inside a math window");
        assert_eq!(system(0x1000), "other", "below every window");
    }

    #[test]
    fn names_come_from_the_targets_then_the_points() {
        assert_eq!(name(0xdd360), Some("biped update"));
        assert_eq!(name(0x0e2d80), Some("BIPED_TIMER_UPDATE"));
        assert_eq!(name(0x0000_0004), None);
        let callees = crate::tick_phases::object_walks::GUEST_CALLS.iter().chain(crate::havok_shell::GUEST_CALLS);
        for addr in callees {
            assert!(name(*addr).is_some(), "hot row callee {addr:#x} has a name");
        }
    }
}
