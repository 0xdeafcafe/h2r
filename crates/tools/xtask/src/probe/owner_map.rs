//! Owner map for sim attribution: which code family a guest function belongs
//! to (docs/live/sim-bench/sim-attribution.md).
//!
//! Research notes only: address ranges and names assigned from the engine map,
//! named points, the lifecycle table and observed callers. No game data.
//! Each entry is (start, family, confidence, note); a range runs to the next
//! start. Confidence: H = named anchors from docs, points.rs or a type table
//! inside the range; M = structural (lifecycle slot, callers); L = neighbourhood.

/// The windows, ascending by start.
pub const R: &[(u32, &str, &str, &str)] = &[
    (0x012000, "render", "H", "rasterizer, render passes, scene (12000-52000)"),
    (0x052000, "net", "M", "network session, transport, simulation replication"),
    (0x09b000, "havok_glue", "L", "C++ wrappers around Havok shapes/phantoms (vtables 4122f0..)"),
    (0x0a0000, "math", "L", "vector validity predicates"),
    (0x0a8000, "render", "L", "misc below objects (unsampled mostly)"),
    (0x0b6000, "obj", "H", "objects core: update walks, hierarchy, functions, markers, spatial marks"),
    (0x0c0b00, "light", "H", "light datums"),
    (0x0c4000, "unit", "H", "units"),
    (0x0d4de0, "dmg", "H", "damage, vitality (lifecycle 57)"),
    (0x0dc400, "biped", "H", "bipeds"),
    (0x0e7000, "unit", "L", "unit/biped helpers before vehicles"),
    (0x0ee900, "veh", "H", "vehicles"),
    (0x0f8000, "weap", "H", "equipment, projectiles"),
    (0x0fda00, "weap", "H", "weapons"),
    (0x108a00, "obj", "H", "object type dispatch, function import"),
    (0x109300, "dev", "M", "scenery, items, devices (lifecycle 28/29)"),
    (0x10dc70, "unit", "M", "unit animation, seats, pose (112070), unit callbacks"),
    (0x115000, "dev", "H", "machines, controls, creatures, crates"),
    (0x11be20, "coll", "M", "scenario location / structure BSP switch (11bed0, 11c1b0)"),
    (0x11c470, "math", "M", "geometry and string helpers (11c920 strcmp, 11d090, 11e5e0 separately)"),
    (0x11e5e0, "coll", "H", "collision geometry test"),
    (0x11e900, "math", "M", "geometry helpers (11eed0..120850)"),
    (0x120a90, "cache", "H", "async io, preferences, fonts, cache tags, animation cache"),
    (0x123b30, "main", "H", "game state arena, checkpoints"),
    (0x124800, "input", "H", "input"),
    (0x1251e0, "sound", "H", "sound manager: sources, listeners, spatial"),
    (0x12b0e0, "main", "H", "main loop"),
    (0x12c0d0, "cache", "H", "texture/geometry caches"),
    (0x12e900, "render", "M", "render visibility, structure render (12e960..137bd0)"),
    (0x131c20, "light", "M", "light/cluster test called only by light record update"),
    (0x131ff0, "render", "M", "lifecycle 14.."),
    (0x137bd0, "data", "M", "tag block accessor"),
    (0x137c20, "main", "H", "game.c: systems, tick"),
    (0x139100, "ui", "H", "HUD state per user"),
    (0x13b390, "func", "H", "tag function evaluator (shared: object functions, particles, lights)"),
    (0x13bf00, "cache", "M", "lruv cache, misc"),
    (0x13e5c7, "ui", "L", "lifecycle 51"),
    (0x140000, "math", "M", "strings/math misc"),
    (0x141350, "math", "H", "real_math: matrices, quaternions, transforms"),
    (0x146240, "main", "H", "game time, rng"),
    (0x1476c7, "ui", "H", "user interface"),
    (0x14a280, "coll", "H", "BSP point-to-leaf, cluster portal walk"),
    (0x14a900, "players", "H", "players"),
    (0x153870, "players", "L", "lifecycle 49"),
    (0x1552e0, "camera", "H", "director"),
    (0x155ea0, "ui", "M", "movies/bink service"),
    (0x157450, "gameeng", "H", "game engine (modes, scoring)"),
    (0x165000, "fp", "H", "first-person weapons"),
    (0x168800, "coll", "H", "object/world collision query"),
    (0x16b570, "data", "H", "data arrays, datums"),
    (0x16c000, "math", "L", "misc geometry (16c110..16d940)"),
    (0x16e000, "cache", "H", "predicted resources"),
    (0x16eb00, "camera", "H", "observer"),
    (0x173000, "fx", "H", "effects: particle inputs, effect update"),
    (0x17b7b0, "fx", "L", "lifecycle 39: object-attached looping effect records"),
    (0x17c900, "func", "M", "periodic function helpers (17c900, 17ca10)"),
    (0x17cc60, "fx", "L", "frame update before decals"),
    (0x17d220, "fx", "M", "decals (lifecycle 37)"),
    (0x180000, "havok_glue", "L", "180000-183e40: physics helpers called from vehicle code (182800), table 453b84"),
    (0x183e40, "render", "L", "lifecycle 34 .. 185ab0"),
    (0x185ab0, "players", "H", "player control (lifecycle 20)"),
    (0x1887d0, "sound", "M", "game sound: object/looping sounds, sound owners (lifecycle 46)"),
    (0x18e1f0, "data", "H", "memory pool"),
    (0x18e700, "main", "H", "game transitions"),
    (0x18f700, "input", "L", "controller/profile"),
    (0x195000, "gameeng", "L", "tick call 195ed0: game results/statistics"),
    (0x19bcd0, "ui", "L", "lifecycle 13"),
    (0x19f000, "players", "M", "player iterator"),
    (0x1a0000, "cache", "H", "locale strings"),
    (0x1a1000, "players", "M", "target tracking / aim assist"),
    (0x1a6f70, "ai.behav", "M", "AI behaviours: descriptors via table 46eeb8, 1a7cc0 update (1a6f70-1c2130)"),
    (0x1c2130, "ui", "L", "UI screens/widgets between the behaviours and physics world setup"),
    (0x1c25a0, "havok_glue", "H", "physics world setup and step driver"),
    (0x1c6000, "anim", "H", "animation manager, channels"),
    (0x1c7450, "ai.top", "M", "AI top: ai_update 1c83c0, player records, kill notices (1c7450-1cac00)"),
    (0x1cac00, "coll", "M", "object cluster partition"),
    (0x1cb000, "anim", "H", "unit/object animation state"),
    (0x1ce000, "havok_glue", "M", "object physics: rigid bodies for objects"),
    (0x1d5000, "model", "M", "models: nodes, markers (1d8f00..1d9470)"),
    (0x1da000, "anim", "H", "animation graph"),
    (0x1de000, "coll", "H", "collision BSP"),
    (0x1df000, "gameeng", "M", "skulls, allegiance, misc game state"),
    (0x1df5d0, "ai.actors", "M", "AI actors: pool, update 1e3b60, scheduler 1e2f50 (1df5d0-1e5500)"),
    (0x1e5500, "havok_glue", "H", "biped physics (1e5000 start moved here: actor code owns 1df5d0-1e5500)"),
    (0x1e6a40, "ui", "M", "lifecycle 21: per-player weapon HUD/targeting state"),
    (0x1eb550, "gameeng", "L", "lifecycle 25, 30"),
    (0x1edd00, "havok_glue", "H", "Halo shapes for Havok: BSP surfaces, MOPP callbacks"),
    (0x1f0000, "havok_glue", "H", "character physics, ground test"),
    (0x1f2fe0, "ai.action", "M", "AI action: look/aim (1f2fe0-1fa000)"),
    (0x1fa000, "ai.recanim", "M", "AI recorded animation playback (1fa000-1fc000)"),
    (0x1fc000, "ai.action", "M", "AI action: fire (1fc000-200000)"),
    (0x200000, "ai.squads", "M", "AI squads, encounters (200000-205400)"),
    (0x205400, "veh", "M", "vehicle physics/suspension (205be0 from vehicle update, 206090)"),
    (0x207b00, "sound", "M", "sound scenery"),
    (0x208000, "hs", "H", "HaloScript"),
    (0x20aee0, "gameeng", "L", "lifecycle 45"),
    (0x20afb0, "ai.dialogue", "M", "AI dialogue, vocalization (20afb0-210000)"),
    (0x210000, "ai.path", "M", "AI path object refs and helpers (210000-210db0)"),
    (0x210db0, "coll", "L", "lifecycle 63, 42: scenario location wrappers (211060 -> 11bed0)"),
    (0x2136c0, "cache", "H", "cache files"),
    (0x215690, "input", "M", "input abstraction, controls"),
    (0x2185d0, "sound", "H", "sound cache, low-level sound, environment"),
    (0x2229d0, "input", "M", "rumble"),
    (0x223240, "render", "H", "render frame"),
    (0x225700, "main", "L", "lifecycle 15,47,66 and tick calls 225730, 226050"),
    (0x2266a0, "havok_glue", "L", "tick call 2268e0 after object finalize: physics-side per-tick"),
    (0x22a000, "ui", "M", "HUD drawing"),
    (0x23a000, "camera", "H", "cameras"),
    (0x23e000, "fx", "M", "particle rendering"),
    (0x244000, "havok_glue", "M", "raycast glue 244980"),
    (0x246000, "fx", "H", "particles"),
    (0x249d60, "sound", "L", "cluster pair distance (sound callers)"),
    (0x24a000, "ui", "L", "24a000-255b10 is UI/render (census sim-r2-ai-census), not AI"),
    (0x255b10, "ai.action", "M", "AI action: 255b10-257000"),
    (0x257000, "ai.cs", "M", "AI command scripts (257000-25a000)"),
    (0x25a000, "ai.perception", "M", "AI perception: props, prop refs, tracking (25a000-25e000)"),
    (0x25e000, "ai.target", "M", "AI targeting (25e000-268000)"),
    (0x268000, "ai.clumps", "M", "AI clumps (268000-26c000)"),
    (0x26c000, "ai.firepos", "M", "AI firing positions (26c000-26e3d0)"),
    (0x26e3d0, "ai.behav", "M", "AI joint behaviours (26e3d0-26f150)"),
    (0x26f150, "ai.path", "M", "AI path build (26f150-272000)"),
    (0x272000, "ai.squads", "M", "AI orders (272000-276000)"),
    (0x276000, "ai.cs", "M", "AI command scripts (276000-278000)"),
    (0x278000, "havok_glue", "L", "278100"),
    (0x279000, "anim", "H", "animation sampling and codecs"),
    (0x28d000, "ai.squads", "M", "AI swarms (28d000-291000), 291000-292000, flocks (292000-296000)"),
    (0x296000, "ai.action", "M", "AI movement (296580-29ed00)"),
    (0x29ed00, "ai.hs", "L", "HS builtins for AI and scripting (29ed00-2a8400, to 2ae000)"),
    (0x2ae000, "sound", "M", "sound streaming"),
    (0x2b0000, "ui", "L", "2b0000-2d0000"),
    (0x2c0bf0, "ai.path", "M", "AI path search (2c0bf0-2c4e10)"),
    (0x2c4e10, "ui", "L", "2b0000-2d0000 after the path search"),
    (0x2d0000, "crt", "H", "XAPI/CRT startup, threads"),
    (0x2d8000, "havok", "H", "Havok library"),
    (0x320560, "crt", "H", "CRT: chkstk, math, printf, memcpy; XAPI"),
    (0x338000, "crt", "M", "XDK libs"),
    (0x372000, "crt", "H", "CRT transcendental"),
    (0x379c60, "sound", "H", "DSOUND section"),
    (0x3873a0, "sound", "H", "WMADEC"),
    (0x3a0620, "net", "H", "XONLINE, XNET"),
    (0x3e0400, "ui", "H", "BINK"),
    (0x3f5240, "render", "H", "D3D, XPP"),
];

/// Per-function overrides: (address, family, confidence).
const OVR: &[(u32, &str, &str)] = &[
    (0x030bf0, "math", "H"),
    (0x024590, "math", "M"),
    (0x02b400, "math", "M"),
    (0x039e50, "camera", "M"),
    (0x03f500, "cache", "M"),
    (0x03f450, "cache", "M"),
    (0x09f550, "havok_glue", "H"),
    (0x11c920, "cache", "M"),
    (0x12dcb0, "cache", "M"),
    (0x146320, "math", "L"),
];

/// The family and confidence of the function at `addr`.
pub fn owner(addr: u32) -> (&'static str, &'static str) {
    for o in OVR {
        if o.0 == addr {
            return (o.1, o.2);
        }
    }
    let n = R.partition_point(|r| r.0 <= addr);
    if n == 0 {
        ("other", "L")
    } else {
        (R[n - 1].1, R[n - 1].2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ranges ascend with no repeated start.
    #[test]
    fn ranges_ascend() {
        for w in R.windows(2) {
            assert!(w[0].0 < w[1].0, "{:#x} then {:#x}", w[0].0, w[1].0);
        }
    }

    /// AI code has its own owners, one per layer.
    #[test]
    fn ai_layers() {
        let cases: &[(u32, &str)] = &[
            (0x1a7cc0, "ai.behav"),
            (0x1c2120, "ai.behav"),
            (0x26e400, "ai.behav"),
            (0x1c83c0, "ai.top"),
            (0x1e2f50, "ai.actors"),
            (0x1e3b60, "ai.actors"),
            (0x1f3000, "ai.action"),
            (0x1fc160, "ai.action"),
            (0x296600, "ai.action"),
            (0x1fb7e0, "ai.recanim"),
            (0x201c80, "ai.squads"),
            (0x28dab0, "ai.squads"),
            (0x20ba60, "ai.dialogue"),
            (0x210180, "ai.path"),
            (0x270930, "ai.path"),
            (0x2c2060, "ai.path"),
            (0x2c41b0, "ai.path"),
            (0x25a380, "ai.perception"),
            (0x265d30, "ai.target"),
            (0x268510, "ai.clumps"),
            (0x26c180, "ai.firepos"),
            (0x257100, "ai.cs"),
            (0x276050, "ai.cs"),
            (0x29ed00, "ai.hs"),
        ];
        for (addr, want) in cases {
            assert_eq!(owner(*addr).0, *want, "{addr:#x}");
        }
    }

    #[test]
    fn neighbours_are_not_ai() {
        let cases: &[(u32, &str)] = &[
            (0x1a1000, "players"),
            (0x1c25a0, "havok_glue"),
            (0x1c6000, "anim"),
            (0x1e5600, "havok_glue"),
            (0x205be0, "veh"),
            (0x208000, "hs"),
            (0x24a000, "ui"),
            (0x2c4e10, "ui"),
            (0x2d0000, "crt"),
        ];
        for (addr, want) in cases {
            assert_eq!(owner(*addr).0, *want, "{addr:#x}");
        }
    }
}
